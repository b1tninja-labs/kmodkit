//! The text files `depmod` writes (`docs/facts-modules.md` §9): `modules.dep`, `modules.alias`, `modules.symbols`.
//!
//! The man page calls the text format human-only and subject to change, so these readers report the lines they cannot
//! read instead of guessing.

use crate::error::{Error, Result};

/// One `modules.dep` line: a module path and its sorted transitive dependencies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepLine<'a> {
    /// The module's path as installed (with its compression suffix, if any).
    pub path: &'a str,
    /// The dependency paths.
    pub deps: Vec<&'a str>,
}

/// Parses `modules.dep`: `path:` followed by ` dep` for each dependency.
///
/// # Errors
///
/// [`Error::BadLine`] for a line without a `:` or with an empty path. Blank lines are skipped.
pub fn parse_dep(text: &str) -> Result<Vec<DepLine<'_>>> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let (path, rest) = line
            .split_once(':')
            .ok_or(Error::BadLine(i + 1, "no ':'"))?;
        if path.is_empty() {
            return Err(Error::BadLine(i + 1, "empty path"));
        }
        out.push(DepLine {
            path,
            deps: rest.split(' ').filter(|d| !d.is_empty()).collect(),
        });
    }
    Ok(out)
}

/// One `alias <pattern> <module>` line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AliasLine<'a> {
    /// The alias pattern (`pci:v...` or, in `modules.symbols`, `symbol:<name>`).
    pub pattern: &'a str,
    /// The module name.
    pub module: &'a str,
}

/// Each line with its 1-based number. `depmod` does not escape the pattern, which may hold spaces; a module name cannot.
fn parse_aliases(text: &str) -> Result<Vec<(usize, AliasLine<'_>)>> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line
            .strip_prefix("alias ")
            .and_then(|rest| rest.rsplit_once(' '))
        {
            Some((pattern, module)) if !pattern.is_empty() && !module.is_empty() => {
                out.push((i + 1, AliasLine { pattern, module }));
            }
            _ => return Err(Error::BadLine(i + 1, "not `alias <pattern> <module>`")),
        }
    }
    Ok(out)
}

/// Parses `modules.alias`; comment lines start with `#`.
///
/// # Errors
///
/// [`Error::BadLine`] for any other line that is not `alias <pattern> <module>`.
pub fn parse_alias(text: &str) -> Result<Vec<AliasLine<'_>>> {
    Ok(parse_aliases(text)?.into_iter().map(|(_, l)| l).collect())
}

/// Parses `modules.symbols`: `alias symbol:<name> <module>`; the `symbol:` prefix is removed from the returned pattern.
///
/// # Errors
///
/// [`Error::BadLine`] for a line that is not an alias line or whose pattern lacks the `symbol:` prefix.
pub fn parse_symbols(text: &str) -> Result<Vec<AliasLine<'_>>> {
    parse_aliases(text)?
        .into_iter()
        .map(|(n, mut l)| {
            l.pattern = l
                .pattern
                .strip_prefix("symbol:")
                .ok_or(Error::BadLine(n, "pattern lacks `symbol:`"))?;
            Ok(l)
        })
        .collect()
}
