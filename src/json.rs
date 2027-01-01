//! The `--json` commands of `kmodkit`: one object to a line, each with `"format":1`. Exit 0 when every input was read,
//! 1 when one was refused (its line has `path` and `error`), 2 for a usage error.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use kmodkit::plan::{self, Request, Texts};
use kmodkit::{Class, Endian, Module};

use crate::{MAX_FILE, read_bounded};

/// An `info` line longer than this is refused rather than written.
const MAX_LINE: usize = 8 << 20;
/// An index file larger than this is refused.
const MAX_INDEX: u64 = 32 << 20;

/// Appends `s` as a JSON string.
fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' || c == '\u{7f}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Appends `,"key":[...]`, stopping with an error once the line is too long.
fn array<'a>(
    out: &mut String,
    key: &str,
    values: impl IntoIterator<Item = &'a str>,
) -> Result<(), String> {
    let _ = write!(out, ",\"{key}\":[");
    for (i, value) in values.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        string(out, value);
        if out.len() > MAX_LINE {
            return Err(format!("output longer than {MAX_LINE} bytes"));
        }
    }
    out.push(']');
    Ok(())
}

fn refusal(path: &str, error: &str) -> String {
    let mut out = String::from("{\"format\":1,\"path\":");
    string(&mut out, path);
    out.push_str(",\"error\":");
    string(&mut out, error);
    out.push('}');
    out
}

/// Writes one line; false when there is no one left to write to, or writing failed.
fn emit(mut line: String, failed: &mut bool) -> bool {
    line.push('\n');
    match std::io::stdout().lock().write_all(line.as_bytes()) {
        Ok(()) => true,
        Err(e) => {
            // A reader that went away (`| head`) is not an error of ours.
            if e.kind() != std::io::ErrorKind::BrokenPipe {
                eprintln!("kmodkit: {e}");
                *failed = true;
            }
            false
        }
    }
}

fn module_line(path: &str) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let data = read_bounded(file, MAX_FILE)?;
    let m = Module::parse(&data).map_err(|e| e.to_string())?;
    let values = |key: &'static str| -> Result<Vec<&str>, String> {
        m.modinfo
            .iter()
            .flat_map(|i| i.all(key))
            .map(|v| std::str::from_utf8(v).map_err(|_| format!("a {key} value is not UTF-8")))
            .collect()
    };
    let mut name = values("name")?.first().copied();
    if name.is_none() {
        // As the loader does: without the tag, the name in `struct module`.
        name = m
            .this_module_name()
            .ok()
            .flatten()
            .and_then(|n| std::str::from_utf8(n).ok());
    }
    let mut out = String::from("{\"format\":1,\"path\":");
    string(&mut out, path);
    let _ = write!(
        out,
        ",\"class\":{},\"endian\":\"{}\",\"machine\":{}",
        match m.elf.class {
            Class::Elf32 => 32,
            Class::Elf64 => 64,
        },
        match m.elf.endian {
            Endian::Little => "little",
            Endian::Big => "big",
        },
        m.elf.machine
    );
    for (key, value) in [
        ("name", name.filter(|n| !n.is_empty())),
        ("vermagic", values("vermagic")?.first().copied()),
    ] {
        let _ = write!(out, ",\"{key}\":");
        match value {
            Some(v) => string(&mut out, v),
            None => out.push_str("null"),
        }
    }
    let depends = values("depends")?;
    let depends = depends
        .iter()
        .flat_map(|v| v.split(','))
        .filter(|n| !n.is_empty());
    array(&mut out, "depends", depends)?;
    for key in ["softdep", "firmware", "alias"] {
        array(&mut out, key, values(key)?)?;
    }
    out.push('}');
    Ok(out)
}

/// `info --json FILE...`; `None` is a usage error. `--` ends the options.
pub fn info(args: &[&str]) -> Option<ExitCode> {
    let files = match args {
        ["--", files @ ..] => files,
        files if files.iter().any(|f| f.starts_with("--")) => return None,
        files => files,
    };
    if files.is_empty() {
        return None;
    }
    let (mut refused, mut failed) = (false, false);
    for path in files {
        let line = module_line(path).unwrap_or_else(|e| {
            refused = true;
            refusal(path, &e)
        });
        if !emit(line, &mut failed) {
            break;
        }
    }
    Some(ExitCode::from(if failed { 2 } else { u8::from(refused) }))
}

/// One index file: `None` when it does not exist. Only a regular file is read, so that a link cannot lead out of the
/// folder and a pipe cannot block.
fn index_file(path: &Path) -> Result<Option<String>, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(m) if !m.is_file() => return Err("not a regular file".into()),
        Ok(_) => {}
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    String::from_utf8(read_bounded(file, MAX_INDEX)?)
        .map(Some)
        .map_err(|_| "not UTF-8".into())
}

/// The plan's line, or the path at fault and what is wrong.
fn plan_line(dir: &str, requests: &[Request<'_>]) -> Result<String, (String, String)> {
    let at = |name: &str| Path::new(dir).join(name).to_string_lossy().into_owned();
    let text = |name: &str| index_file(Path::new(&at(name))).map_err(|e| (at(name), e));
    let dep = text("modules.dep")?.ok_or_else(|| (at("modules.dep"), "missing".to_string()))?;
    let alias = text("modules.alias")?.unwrap_or_default();
    let builtin = text("modules.builtin")?.unwrap_or_default();
    let softdep = text("modules.softdep")?.unwrap_or_default();
    let texts = Texts {
        dep: &dep,
        alias: &alias,
        builtin: &builtin,
        softdep: &softdep,
    };
    let found = plan::plan(&texts, requests).map_err(|e| (at(e.file), e.message))?;
    let mut out = String::from("{\"format\":1,\"modules\":[");
    for (i, m) in found.modules.iter().enumerate() {
        out.push_str(if i > 0 { ",{\"name\":" } else { "{\"name\":" });
        string(&mut out, &m.name);
        out.push_str(",\"path\":");
        string(&mut out, &m.path);
        out.push('}');
    }
    out.push(']');
    for (key, list) in [
        ("builtin", &found.builtin),
        ("unknown", &found.unknown),
        ("softdep_missing", &found.softdep_missing),
    ] {
        let _ = write!(out, ",\"{key}\":[");
        for (i, value) in list.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            string(&mut out, value);
        }
        out.push(']');
    }
    out.push('}');
    Ok(out)
}

/// `plan --json --dir MODULEDIR [--module NAME]... [--modalias STRING]...`; `None` is a usage error.
pub fn plan(mut args: &[&str]) -> Option<ExitCode> {
    let mut dir = None;
    let mut requests = Vec::new();
    while let [option, value, rest @ ..] = args {
        match *option {
            "--dir" if dir.is_none() && !value.is_empty() => dir = Some(*value),
            "--module" => requests.push(Request::Module(value)),
            "--modalias" => requests.push(Request::Modalias(value)),
            _ => return None,
        }
        args = rest;
    }
    if !args.is_empty() || requests.len() > plan::MAX_REQUESTS {
        return None;
    }
    let dir = dir?;
    let mut refused = false;
    let line = plan_line(dir, &requests).unwrap_or_else(|(path, error)| {
        refused = true;
        refusal(&path, &error)
    });
    let mut failed = false;
    emit(line, &mut failed);
    Some(ExitCode::from(if failed { 2 } else { u8::from(refused) }))
}
