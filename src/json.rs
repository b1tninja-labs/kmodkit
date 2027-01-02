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
/// The same for the one line of `plan`.
const MAX_PLAN_LINE: usize = 64 << 20;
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

/// [`string`] for a value of an input: refused once the line would pass `max` bytes, before it is copied out when
/// it cannot fit.
fn value(out: &mut String, s: &str, max: usize) -> Result<(), String> {
    let too_long = || format!("output longer than {max} bytes");
    if out.len().saturating_add(s.len()) > max {
        return Err(too_long());
    }
    string(out, s);
    if out.len() > max {
        return Err(too_long());
    }
    Ok(())
}

/// Appends `,"key":[...]`, stopping with an error once the line is too long.
fn array<'a>(
    out: &mut String,
    key: &str,
    values: impl IntoIterator<Item = &'a str>,
    max: usize,
) -> Result<(), String> {
    let _ = write!(out, ",\"{key}\":[");
    for (i, item) in values.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        value(out, item, max)?;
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
    for (key, found) in [
        ("name", name.filter(|n| !n.is_empty())),
        ("vermagic", values("vermagic")?.first().copied()),
    ] {
        let _ = write!(out, ",\"{key}\":");
        match found {
            Some(v) => value(&mut out, v, MAX_LINE)?,
            None => out.push_str("null"),
        }
    }
    let depends = values("depends")?;
    let depends = depends
        .iter()
        .flat_map(|v| v.split(','))
        .filter(|n| !n.is_empty());
    array(&mut out, "depends", depends, MAX_LINE)?;
    for key in ["softdep", "firmware", "alias"] {
        array(&mut out, key, values(key)?, MAX_LINE)?;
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
fn index_bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(m) if !m.is_file() => return Err("not a regular file".into()),
        Ok(_) => {}
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    read_bounded(file, MAX_INDEX).map(Some)
}

/// The plan's line, or the path at fault and what is wrong.
fn plan_line(dir: &str, requests: &[Request<'_>]) -> Result<String, (String, String)> {
    let at = |name: &str| Path::new(dir).join(name).to_string_lossy().into_owned();
    let bytes = |name: &str| index_bytes(&Path::new(dir).join(name)).map_err(|e| (at(name), e));
    let text = |name: &str| -> Result<Option<String>, (String, String)> {
        bytes(name)?
            .map(|b| String::from_utf8(b).map_err(|_| (at(name), "not UTF-8".to_string())))
            .transpose()
    };
    let dep = text("modules.dep")?.ok_or_else(|| (at("modules.dep"), "missing".to_string()))?;
    let alias = text("modules.alias")?.unwrap_or_default();
    let builtin = text("modules.builtin")?.unwrap_or_default();
    let builtin_modinfo = bytes("modules.builtin.modinfo")?.unwrap_or_default();
    let softdep = text("modules.softdep")?.unwrap_or_default();
    let mut texts = Texts::default();
    texts.dep = &dep;
    texts.alias = &alias;
    texts.builtin = &builtin;
    texts.builtin_modinfo = &builtin_modinfo;
    texts.softdep = &softdep;
    let found = plan::plan(&texts, requests).map_err(|e| (at(e.file), e.message))?;
    render(&found).map_err(|e| (dir.to_string(), e))
}

/// The line of a plan.
fn render(found: &plan::Plan) -> Result<String, String> {
    let max = MAX_PLAN_LINE;
    let mut out = String::from("{\"format\":1,\"modules\":[");
    for (i, m) in found.modules.iter().enumerate() {
        out.push_str(if i > 0 { ",{\"name\":" } else { "{\"name\":" });
        value(&mut out, &m.name, max)?;
        out.push_str(",\"path\":");
        value(&mut out, &m.path, max)?;
        out.push('}');
    }
    out.push(']');
    for (key, list) in [
        ("builtin", &found.builtin),
        ("unknown", &found.unknown),
        ("softdep_missing", &found.softdep_missing),
    ] {
        array(&mut out, key, list.iter().map(String::as_str), max)?;
    }
    out.push_str(",\"builtin_firmware\":[");
    for (i, f) in found.builtin_firmware.iter().enumerate() {
        out.push_str(if i > 0 {
            ",{\"module\":"
        } else {
            "{\"module\":"
        });
        value(&mut out, &f.module, max)?;
        out.push_str(",\"firmware\":");
        value(&mut out, &f.firmware, max)?;
        out.push('}');
    }
    out.push_str("]}");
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
