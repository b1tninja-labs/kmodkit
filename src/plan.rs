//! Which modules to load, and in what order, from the files of one module folder: `modules.dep`, `modules.alias`,
//! `modules.builtin`, `modules.builtin.modinfo` and `modules.softdep` (`docs/facts-modules.md` §9, §11, §13). The caller
//! reads the files; nothing here opens one, and no module file is looked at.
//!
//! `modules.builtin.modinfo` is what tells which device strings a built-in driver serves (its `alias=` strings) and
//! which firmware it names (`firmware=`). A module that has strings there is built in, whether or not
//! `modules.builtin` lists it.
//!
//! The order puts every module after everything its `modules.dep` line lists. A cycle among those lines is an error. A
//! soft dependency is honoured where it does not contradict them: `pre:` names load before the module, `post:` names
//! after it. A soft dependency that would close a cycle still adds the module and drops only the ordering.
//!
//! ```
//! use kmodkit::plan::{Request, Texts, plan};
//!
//! let mut texts = Texts::default();
//! texts.dep = "kernel/a.ko: kernel/b.ko\nkernel/b.ko:\n";
//! texts.alias = "alias usb:v1D6B* a\n";
//! let found = plan(&texts, &[Request::Modalias("usb:v1D6Bp0002")])?;
//! let order: Vec<_> = found.modules.iter().map(|m| m.name.as_str()).collect();
//! assert_eq!(order, ["b", "a"]);
//! # Ok::<(), kmodkit::plan::PlanError>(())
//! ```

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use crate::builtin::{BuiltinModinfo, module_name, parse_builtin};
use crate::index::{parse_alias, parse_dep, parse_softdep};
use crate::index_bin::{MAX_KEY, fnmatch, normalize_alias};

/// The most modules `modules.dep` may list.
pub const MAX_MODULES: usize = 1 << 17;
/// The most dependency entries over all `modules.dep` lines.
pub const MAX_DEPS: usize = 1 << 21;
/// The most lines of `modules.alias`, and separately the most `alias=` strings of `modules.builtin.modinfo`.
pub const MAX_ALIASES: usize = 1 << 19;
/// The most lines of `modules.builtin`.
pub const MAX_BUILTINS: usize = 1 << 17;
/// The most words of `modules.softdep`.
pub const MAX_SOFT_WORDS: usize = 1 << 18;
/// The most requests in one plan.
pub const MAX_REQUESTS: usize = 1 << 13;
/// The most soft dependency orderings checked in one plan.
pub const MAX_SOFT: usize = 1 << 10;
/// The most pattern matching steps in one plan: each pattern tried costs one, plus the steps of matching it.
pub const MAX_MATCH_WORK: u64 = 1 << 28;

/// The contents of the five files; one that does not exist is empty (`modules.dep` must exist, which is the caller's to
/// check).
///
/// Start from [`Default`], which is five empty files, and set the ones that exist.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct Texts<'a> {
    /// `modules.dep`.
    pub dep: &'a str,
    /// `modules.alias`.
    pub alias: &'a str,
    /// `modules.builtin`.
    pub builtin: &'a str,
    /// `modules.builtin.modinfo`, which is not a text file.
    pub builtin_modinfo: &'a [u8],
    /// `modules.softdep`.
    pub softdep: &'a str,
}

/// Something asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Request<'a> {
    /// A module name; `-` and `_` are the same.
    Module(&'a str),
    /// A device's alias string, matched against the patterns of `modules.alias`.
    Modalias(&'a str),
}

/// One module of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Planned {
    /// The module name, with `_` for `-`.
    pub name: String,
    /// The path as `modules.dep` writes it: relative to the folder, `/` separated.
    pub path: String,
}

/// The answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Plan {
    /// What to load, in this order.
    pub modules: Vec<Planned>,
    /// Requested or required names that are built into the kernel.
    pub builtin: Vec<String>,
    /// Requests that matched nothing, as given.
    pub unknown: Vec<String>,
    /// Soft dependency names that are neither a module, a built-in nor an alias here.
    pub softdep_missing: Vec<String>,
    /// The firmware the modules of [`Plan::builtin`] name, in that order, each pair once.
    pub builtin_firmware: Vec<Firmware>,
}

/// One firmware file a built-in module names.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Firmware {
    /// The built-in module, with `_` for `-`.
    pub module: String,
    /// The `firmware=` string as the file has it. It is not checked: treat it as hostile before making a path of it.
    pub firmware: String,
}

/// Why a folder was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlanError {
    /// The file at fault, such as `modules.dep`.
    pub file: &'static str,
    /// What is wrong with it.
    pub message: String,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.message)
    }
}

impl std::error::Error for PlanError {}

/// The most bytes of a [`PlanError`] message; it can quote a string of the input.
const MAX_MESSAGE: usize = 512;

fn refuse(file: &'static str, message: impl Into<String>) -> PlanError {
    let mut message = message.into();
    if message.len() > MAX_MESSAGE {
        let end = (0..=MAX_MESSAGE)
            .rev()
            .find(|&i| message.is_char_boundary(i));
        message.truncate(end.unwrap_or(0));
        message.push_str("...");
    }
    PlanError { file, message }
}

const DEP: &str = "modules.dep";
const ALIAS: &str = "modules.alias";
const BUILTIN: &str = "modules.builtin";
const MODINFO: &str = "modules.builtin.modinfo";
const SOFTDEP: &str = "modules.softdep";

/// A path that cannot leave the folder, on a Unix or a Windows host.
fn inside(path: &str) -> bool {
    !path
        .chars()
        .any(|c| c.is_control() || c == '\\' || c == ':')
        && path
            .split('/')
            // Windows drops trailing dots and spaces from a component, which turns `.. ` into `..`.
            .all(|c| !c.is_empty() && !c.ends_with(['.', ' ']))
}

fn canonical(name: &str) -> String {
    name.replace('-', "_")
}

/// `modules.dep` as a graph.
struct Graph<'a> {
    paths: Vec<&'a str>,
    names: Vec<String>,
    deps: Vec<Vec<usize>>,
    by_name: BTreeMap<String, usize>,
}

impl<'a> Graph<'a> {
    fn new(text: &'a str) -> Result<Self, PlanError> {
        if text.lines().filter(|l| !l.is_empty()).count() > MAX_MODULES {
            return Err(refuse(DEP, "too many modules"));
        }
        if text.bytes().filter(|&b| b == b' ').count() > MAX_DEPS {
            return Err(refuse(DEP, "too many dependencies"));
        }
        let lines = parse_dep(text).map_err(|e| refuse(DEP, e.to_string()))?;
        let mut by_path = HashMap::new();
        let mut by_name = BTreeMap::new();
        let mut paths = Vec::new();
        let mut names = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let bad = |what: &str| refuse(DEP, format!("{what}: {}", line.path.escape_debug()));
            if !inside(line.path) {
                return Err(bad("a path that is not inside the folder"));
            }
            let name = module_name(line.path);
            if name.is_empty() {
                return Err(bad("a path without a module name"));
            }
            if by_path.insert(line.path, i).is_some() || by_name.insert(name.clone(), i).is_some() {
                return Err(bad("a module listed twice"));
            }
            paths.push(line.path);
            names.push(name);
        }
        let mut deps = Vec::with_capacity(lines.len());
        for line in &lines {
            let mut list = Vec::with_capacity(line.deps.len());
            for &dep in &line.deps {
                // Every dependency has its own line, whose path was checked above.
                let Some(&at) = by_path.get(dep) else {
                    return Err(refuse(
                        DEP,
                        format!(
                            "a dependency with no line of its own: {}",
                            dep.escape_debug()
                        ),
                    ));
                };
                list.push(at);
            }
            deps.push(list);
        }
        Ok(Self {
            paths,
            names,
            deps,
            by_name,
        })
    }
}

/// Alias patterns, normalised as `modprobe` asks for them.
struct Aliases {
    /// The file they came from, for errors.
    file: &'static str,
    /// Pattern, the length of its literal head, module name.
    list: Vec<(String, usize, String)>,
}

impl Aliases {
    fn new(file: &'static str) -> Self {
        Self {
            file,
            list: Vec::new(),
        }
    }

    fn add(&mut self, pattern: &str, module: &str) -> Result<(), PlanError> {
        let pattern = normalize_alias(pattern)
            .map_err(|e| refuse(self.file, format!("{e}: {}", module.escape_debug())))?;
        let head = pattern.find(['*', '?', '[', '\\']).unwrap_or(pattern.len());
        self.list.push((pattern, head, canonical(module)));
        Ok(())
    }

    /// Those of `modules.alias`.
    fn text(text: &str) -> Result<Self, PlanError> {
        if text.lines().count() > MAX_ALIASES {
            return Err(refuse(ALIAS, "too many lines"));
        }
        let mut out = Self::new(ALIAS);
        for line in parse_alias(text).map_err(|e| refuse(ALIAS, e.to_string()))? {
            out.add(line.pattern, line.module)?;
        }
        Ok(out)
    }

    /// The modules whose patterns match `query`, in file order, each once. `spent` is the plan's matching work.
    fn matching(&self, query: &str, spent: &mut u64) -> Result<Vec<String>, PlanError> {
        // A string `modprobe` could not ask for matches nothing.
        if query.len() >= MAX_KEY {
            return Ok(Vec::new());
        }
        let Ok(query) = normalize_alias(query) else {
            return Ok(Vec::new());
        };
        let query = query.as_bytes();
        let mut found = Vec::new();
        let mut seen = BTreeSet::new();
        for (pattern, head, module) in &self.list {
            // Counted and checked for every pattern, whether or not its literal head fits.
            *spent += 1;
            let (literal, rest) = pattern.as_bytes().split_at(*head);
            let hit = match query.strip_prefix(literal) {
                Some(tail) => {
                    fnmatch(rest, tail, spent).map_err(|e| refuse(self.file, e.to_string()))?
                }
                None => false,
            };
            if *spent > MAX_MATCH_WORK {
                return Err(refuse(self.file, "too much pattern matching"));
            }
            if hit && seen.insert(module.as_str()) {
                found.push(module.clone());
            }
        }
        Ok(found)
    }
}

/// What `modules.builtin.modinfo` says about built-in modules.
struct Modinfo {
    /// Every module that has a string there.
    names: BTreeSet<String>,
    aliases: Aliases,
    /// The `firmware=` strings by module, in file order.
    firmware: BTreeMap<String, Vec<String>>,
}

impl Modinfo {
    fn new(file: &[u8]) -> Result<Self, PlanError> {
        let parsed = BuiltinModinfo::parse(file).map_err(|e| refuse(MODINFO, e.to_string()))?;
        // As kmod does; a file of something else would otherwise pass as one that says nothing.
        if parsed.without_module > 0 {
            return Err(refuse(MODINFO, "a string without a module name"));
        }
        let text = |bytes| {
            std::str::from_utf8(bytes).map_err(|_| refuse(MODINFO, "a string that is not UTF-8"))
        };
        let mut out = Self {
            names: BTreeSet::new(),
            aliases: Aliases::new(MODINFO),
            firmware: BTreeMap::new(),
        };
        for e in parsed.entries() {
            let module = canonical(text(e.module)?);
            match e.entry.key {
                b"alias" => {
                    if out.aliases.list.len() >= MAX_ALIASES {
                        return Err(refuse(MODINFO, "too many aliases"));
                    }
                    out.aliases.add(text(e.entry.value)?, &module)?;
                }
                b"firmware" => out
                    .firmware
                    .entry(module.clone())
                    .or_default()
                    .push(text(e.entry.value)?.to_string()),
                _ => {}
            }
            out.names.insert(module);
        }
        Ok(out)
    }
}

/// A list that keeps the first occurrence of each string.
#[derive(Default)]
struct Unique {
    list: Vec<String>,
    seen: BTreeSet<String>,
}

impl Unique {
    fn push(&mut self, s: &str) {
        if self.seen.insert(s.to_string()) {
            self.list.push(s.to_string());
        }
    }
}

/// Every node in `roots`, each after everything it has an edge to; `Err` gives a node on a cycle. No recursion, so a
/// long chain cannot overflow the stack.
fn order(edges: &[Vec<usize>], roots: &[usize]) -> Result<Vec<usize>, usize> {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        New,
        Open,
        Done,
    }
    let mut state = vec![State::New; edges.len()];
    let mut out = Vec::new();
    for &root in roots {
        if state[root] != State::New {
            continue;
        }
        state[root] = State::Open;
        let mut stack = vec![(root, 0)];
        while let Some((node, next)) = stack.last_mut() {
            let node = *node;
            if let Some(&to) = edges[node].get(*next) {
                *next += 1;
                let reached = state[to];
                match reached {
                    State::New => {
                        state[to] = State::Open;
                        stack.push((to, 0));
                    }
                    State::Open => return Err(to),
                    State::Done => {}
                }
            } else {
                stack.pop();
                state[node] = State::Done;
                out.push(node);
            }
        }
    }
    Ok(out)
}

/// Whether `from` leads to `to` along the edges.
fn reaches(edges: &[Vec<usize>], from: usize, to: usize) -> bool {
    let mut seen = vec![false; edges.len()];
    let mut stack = vec![from];
    while let Some(node) = stack.pop() {
        if node == to {
            return true;
        }
        if !std::mem::replace(&mut seen[node], true) {
            stack.extend(edges[node].iter().filter(|&&n| !seen[n]));
        }
    }
    false
}

/// Soft orderings, each as (first, second) node, and the soft dependency names that matched nothing.
type Closed = (Vec<(usize, usize)>, Vec<String>);

/// What has been chosen so far, over the four files.
struct Chooser<'a> {
    graph: Graph<'a>,
    aliases: Aliases,
    builtin_aliases: Aliases,
    spent: u64,
    built: BTreeSet<String>,
    /// The chosen modules in the order they were found.
    chosen: Vec<usize>,
    is_chosen: Vec<bool>,
    builtin: Unique,
}

impl Chooser<'_> {
    fn choose(&mut self, at: usize) {
        if !std::mem::replace(&mut self.is_chosen[at], true) {
            self.chosen.push(at);
        }
    }

    /// Chooses what the patterns matching `query` name; each must be a module or a built-in. False when none matched.
    fn by_alias(&mut self, query: &str, into: &mut Vec<usize>) -> Result<bool, PlanError> {
        let names = self.aliases.matching(query, &mut self.spent)?;
        for name in &names {
            if let Some(&at) = self.graph.by_name.get(name) {
                into.push(at);
            } else if self.built.contains(name) {
                self.builtin.push(name);
            } else {
                return Err(refuse(
                    ALIAS,
                    format!("names a module not in modules.dep: {}", name.escape_debug()),
                ));
            }
        }
        // A built-in driver is never loaded, whatever `modules.dep` says of its name.
        let built_in = self.builtin_aliases.matching(query, &mut self.spent)?;
        for name in &built_in {
            self.builtin.push(name);
        }
        Ok(!names.is_empty() || !built_in.is_empty())
    }

    /// Chooses what was asked for and returns the requests that matched nothing.
    fn requested(&mut self, requests: &[Request<'_>]) -> Result<Vec<String>, PlanError> {
        let mut unknown = Unique::default();
        let mut asked = BTreeSet::new();
        for &request in requests {
            match request {
                Request::Module(text) => {
                    let name = canonical(text);
                    if let Some(&at) = self.graph.by_name.get(&name) {
                        self.choose(at);
                    } else if self.built.contains(&name) {
                        self.builtin.push(&name);
                    } else {
                        unknown.push(text);
                    }
                }
                Request::Modalias(text) => {
                    if !asked.insert(text) {
                        continue;
                    }
                    let mut found = Vec::new();
                    if !self.by_alias(text, &mut found)? {
                        unknown.push(text);
                    }
                    for at in found {
                        self.choose(at);
                    }
                }
            }
        }
        Ok(unknown.list)
    }

    /// Closes the choice over hard and soft dependencies.
    fn close(&mut self, soft: &BTreeMap<String, Vec<(String, bool)>>) -> Result<Closed, PlanError> {
        let mut orderings = Vec::new();
        let mut missing = Unique::default();
        let mut resolved: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        let mut i = 0;
        // `chosen` grows while it is walked.
        while let Some(&at) = self.chosen.get(i) {
            i += 1;
            for d in 0..self.graph.deps[at].len() {
                self.choose(self.graph.deps[at][d]);
            }
            for (want, post) in soft.get(&self.graph.names[at]).into_iter().flatten() {
                if !resolved.contains_key(want.as_str()) {
                    let name = canonical(want);
                    let mut found = Vec::new();
                    if let Some(&to) = self.graph.by_name.get(&name) {
                        found.push(to);
                    } else if self.built.contains(&name) {
                        self.builtin.push(&name);
                    } else if !self.by_alias(want, &mut found)? {
                        missing.push(want);
                    }
                    resolved.insert(want, found);
                }
                for &to in &resolved[want.as_str()] {
                    self.choose(to);
                    if to == at {
                        continue;
                    }
                    if orderings.len() >= MAX_SOFT {
                        return Err(refuse(SOFTDEP, "too many soft dependencies"));
                    }
                    orderings.push(if *post { (at, to) } else { (to, at) });
                }
            }
        }
        Ok((orderings, missing.list))
    }

    /// The chosen modules in load order.
    fn ordered(&self, orderings: &[(usize, usize)]) -> Result<Vec<Planned>, PlanError> {
        let graph = &self.graph;
        let cycle = |at: usize| {
            refuse(
                DEP,
                format!(
                    "dependency cycle through {}",
                    graph.paths[at].escape_debug()
                ),
            )
        };
        // An edge leads from a module to what must be loaded before it.
        let mut edges = vec![Vec::new(); graph.paths.len()];
        for &at in &self.chosen {
            edges[at].clone_from(&graph.deps[at]);
        }
        order(&edges, &self.chosen).map_err(cycle)?;
        for &(first, second) in orderings {
            if !reaches(&edges, first, second) {
                edges[second].push(first);
            }
        }
        Ok(order(&edges, &self.chosen)
            .map_err(cycle)?
            .into_iter()
            .map(|at| Planned {
                name: graph.names[at].clone(),
                path: graph.paths[at].to_string(),
            })
            .collect())
    }
}

/// `modules.softdep` by module name: each name wanted, and whether it loads after. Only a module's first line counts
/// (`docs/facts-modules.md` §13).
fn soft_by_module(text: &str) -> Result<BTreeMap<String, Vec<(String, bool)>>, PlanError> {
    // Each word becomes an allocation several times its size.
    if text.split_ascii_whitespace().nth(MAX_SOFT_WORDS).is_some() {
        return Err(refuse(SOFTDEP, "too many words"));
    }
    let mut soft: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    for line in parse_softdep(text).map_err(|e| refuse(SOFTDEP, e.to_string()))? {
        soft.entry(canonical(line.module)).or_insert_with(|| {
            let pre = line.pre.iter().map(|n| ((*n).to_string(), false));
            let post = line.post.iter().map(|n| ((*n).to_string(), true));
            pre.chain(post).collect()
        });
    }
    Ok(soft)
}

/// Works out what `requests` need and in what order to load it.
///
/// # Errors
///
/// [`PlanError`] for a file that cannot be read as what it should be, a path that leaves the folder, a dependency
/// without its own line, a dependency cycle, an alias or soft dependency that names a module nothing lists, or a cap.
pub fn plan(texts: &Texts<'_>, requests: &[Request<'_>]) -> Result<Plan, PlanError> {
    if requests.len() > MAX_REQUESTS {
        return Err(refuse(DEP, "too many requests"));
    }
    let graph = Graph::new(texts.dep)?;
    let aliases = Aliases::text(texts.alias)?;
    if texts.builtin.lines().count() > MAX_BUILTINS {
        return Err(refuse(BUILTIN, "too many lines"));
    }
    let mut built: BTreeSet<String> = parse_builtin(texts.builtin)
        .map_err(|e| refuse(BUILTIN, e.to_string()))?
        .into_iter()
        .map(module_name)
        .collect();
    let mut modinfo = Modinfo::new(texts.builtin_modinfo)?;
    built.append(&mut modinfo.names);
    let soft = soft_by_module(texts.softdep)?;
    let mut chooser = Chooser {
        is_chosen: vec![false; graph.paths.len()],
        graph,
        aliases,
        builtin_aliases: modinfo.aliases,
        spent: 0,
        built,
        chosen: Vec::new(),
        builtin: Unique::default(),
    };
    let unknown = chooser.requested(requests)?;
    let (orderings, softdep_missing) = chooser.close(&soft)?;
    let modules = chooser.ordered(&orderings)?;
    let builtin = chooser.builtin.list;
    let mut builtin_firmware = Vec::new();
    for name in &builtin {
        let mut seen = BTreeSet::new();
        for firmware in modinfo.firmware.get(name).into_iter().flatten() {
            if seen.insert(firmware) {
                builtin_firmware.push(Firmware {
                    module: name.clone(),
                    firmware: firmware.clone(),
                });
            }
        }
    }
    Ok(Plan {
        modules,
        builtin,
        unknown,
        softdep_missing,
        builtin_firmware,
    })
}
