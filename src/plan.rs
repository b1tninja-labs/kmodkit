//! Which modules to load, and in what order, from the text files of one module folder: `modules.dep`, `modules.alias`,
//! `modules.builtin` and `modules.softdep` (`docs/facts-modules.md` §9, §13). The caller reads the files; nothing here
//! opens one, and no module file is looked at.
//!
//! The order puts every module after everything its `modules.dep` line lists. A cycle among those lines is an error. A
//! soft dependency is honoured where it does not contradict them: `pre:` names load before the module, `post:` names
//! after it. A soft dependency that would close a cycle still adds the module and drops only the ordering.
//!
//! ```
//! use kmodkit::plan::{Request, Texts, plan};
//!
//! let texts = Texts {
//!     dep: "kernel/a.ko: kernel/b.ko\nkernel/b.ko:\n",
//!     alias: "alias usb:v1D6B* a\n",
//!     builtin: "",
//!     softdep: "",
//! };
//! let found = plan(&texts, &[Request::Modalias("usb:v1D6Bp0002")])?;
//! let order: Vec<_> = found.modules.iter().map(|m| m.name.as_str()).collect();
//! assert_eq!(order, ["b", "a"]);
//! # Ok::<(), kmodkit::plan::PlanError>(())
//! ```

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use crate::builtin::{module_name, parse_builtin};
use crate::index::{parse_alias, parse_dep, parse_softdep};
use crate::index_bin::{MAX_KEY, fnmatch, normalize_alias};

/// The most modules `modules.dep` may list.
pub const MAX_MODULES: usize = 1 << 17;
/// The most dependency entries over all `modules.dep` lines.
pub const MAX_DEPS: usize = 1 << 21;
/// The most lines of `modules.alias`.
pub const MAX_ALIASES: usize = 1 << 19;
/// The most requests in one plan.
pub const MAX_REQUESTS: usize = 1 << 13;
/// The most soft dependency orderings checked in one plan.
pub const MAX_SOFT: usize = 1 << 10;
/// The most pattern matching steps in one plan.
pub const MAX_MATCH_WORK: u64 = 1 << 28;

/// The contents of the four files; one that does not exist is the empty string (`modules.dep` must exist, which is the
/// caller's to check).
#[derive(Debug, Clone, Copy)]
pub struct Texts<'a> {
    /// `modules.dep`.
    pub dep: &'a str,
    /// `modules.alias`.
    pub alias: &'a str,
    /// `modules.builtin`.
    pub builtin: &'a str,
    /// `modules.softdep`.
    pub softdep: &'a str,
}

/// Something asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'a> {
    /// A module name; `-` and `_` are the same.
    Module(&'a str),
    /// A device's alias string, matched against the patterns of `modules.alias`.
    Modalias(&'a str),
}

/// One module of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// The module name, with `_` for `-`.
    pub name: String,
    /// The path as `modules.dep` writes it: relative to the folder, `/` separated.
    pub path: String,
}

/// The answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// What to load, in this order.
    pub modules: Vec<Planned>,
    /// Requested or required names that are built into the kernel.
    pub builtin: Vec<String>,
    /// Requests that matched nothing, as given.
    pub unknown: Vec<String>,
    /// Soft dependency names that are neither a module, a built-in nor an alias here.
    pub softdep_missing: Vec<String>,
}

/// Why a folder was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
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

fn refuse(file: &'static str, message: impl Into<String>) -> PlanError {
    PlanError {
        file,
        message: message.into(),
    }
}

const DEP: &str = "modules.dep";
const ALIAS: &str = "modules.alias";
const BUILTIN: &str = "modules.builtin";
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

/// The patterns of `modules.alias`, normalised as `modprobe` asks for them.
struct Aliases {
    /// Pattern, the length of its literal head, module name.
    list: Vec<(String, usize, String)>,
    spent: u64,
}

impl Aliases {
    fn new(text: &str) -> Result<Self, PlanError> {
        if text.lines().count() > MAX_ALIASES {
            return Err(refuse(ALIAS, "too many lines"));
        }
        let mut list = Vec::new();
        for line in parse_alias(text).map_err(|e| refuse(ALIAS, e.to_string()))? {
            let pattern = normalize_alias(line.pattern)
                .map_err(|e| refuse(ALIAS, format!("{e}: {}", line.module.escape_debug())))?;
            let head = pattern.find(['*', '?', '[', '\\']).unwrap_or(pattern.len());
            list.push((pattern, head, canonical(line.module)));
        }
        Ok(Self { list, spent: 0 })
    }

    /// The modules whose patterns match `query`, in file order, each once.
    fn matching(&mut self, query: &str) -> Result<Vec<String>, PlanError> {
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
            self.spent += 1;
            let (literal, rest) = pattern.as_bytes().split_at(*head);
            let Some(tail) = query.strip_prefix(literal) else {
                continue;
            };
            let hit =
                fnmatch(rest, tail, &mut self.spent).map_err(|e| refuse(ALIAS, e.to_string()))?;
            if self.spent > MAX_MATCH_WORK {
                return Err(refuse(ALIAS, "too much pattern matching"));
            }
            if hit && seen.insert(module.as_str()) {
                found.push(module.clone());
            }
        }
        Ok(found)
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
        let names = self.aliases.matching(query)?;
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
        Ok(!names.is_empty())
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

/// `modules.softdep` by module name: each name wanted, and whether it loads after.
fn soft_by_module(text: &str) -> Result<BTreeMap<String, Vec<(String, bool)>>, PlanError> {
    let mut soft: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    for line in parse_softdep(text).map_err(|e| refuse(SOFTDEP, e.to_string()))? {
        let list = soft.entry(canonical(line.module)).or_default();
        list.extend(line.pre.iter().map(|n| ((*n).to_string(), false)));
        list.extend(line.post.iter().map(|n| ((*n).to_string(), true)));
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
    let aliases = Aliases::new(texts.alias)?;
    let built = parse_builtin(texts.builtin)
        .map_err(|e| refuse(BUILTIN, e.to_string()))?
        .into_iter()
        .map(module_name)
        .collect();
    let soft = soft_by_module(texts.softdep)?;
    let mut chooser = Chooser {
        is_chosen: vec![false; graph.paths.len()],
        graph,
        aliases,
        built,
        chosen: Vec::new(),
        builtin: Unique::default(),
    };
    let unknown = chooser.requested(requests)?;
    let (orderings, softdep_missing) = chooser.close(&soft)?;
    Ok(Plan {
        modules: chooser.ordered(&orderings)?,
        builtin: chooser.builtin.list,
        unknown,
        softdep_missing,
    })
}
