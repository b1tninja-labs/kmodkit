//! `kmodkit`: print what a `.ko` says, explain version mismatches against a `Module.symvers`, or, as JSON, describe
//! modules and plan what to load from a module folder. Read-only.

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::process::ExitCode;

use kmodkit::{Module, Symvers, crc};

mod json;

const USAGE: &str = "usage: kmodkit info <module.ko>\n       kmodkit explain <module.ko> <Module.symvers>\n       kmodkit info --json <module.ko>...\n       kmodkit plan --json --dir <moduledir> [--module <name>]... [--modalias <string>]...\n       kmodkit --version\n(uncompressed modules only)";

/// Files larger than this are refused before being read.
const MAX_FILE: u64 = 256 << 20;

/// Appends a line to the output buffer, which `main` writes once, so a closed pipe cannot panic half way.
macro_rules! say {
    ($out:expr, $($arg:tt)*) => {
        {
            let _ = writeln!($out, $($arg)*);
        }
    };
}

/// The whole of an open file, refused above `max` bytes. The error does not name the file.
fn read_bounded(file: std::fs::File, max: u64) -> Result<Vec<u8>, String> {
    // The size is not trusted: a pipe or a `/proc` file reports none, so the read itself is bounded.
    let mut data = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > max {
        return Err(format!("larger than {max} bytes"));
    }
    Ok(data)
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::File::open(path)
        .map_err(|e| e.to_string())
        .and_then(|f| read_bounded(f, MAX_FILE))
        .map_err(|e| format!("{path}: {e}"))
}

fn show(v: Option<&str>) -> &str {
    v.unwrap_or("-")
}

fn info(path: &str, out: &mut String) -> Result<(), String> {
    let data = read(path)?;
    let m = Module::parse(&data).map_err(|e| format!("{path}: {e}"))?;
    say!(
        out,
        "class: {:?}  endian: {:?}  machine: {}",
        m.elf.class,
        m.elf.endian,
        m.elf.machine
    );
    if let Some(i) = &m.modinfo {
        say!(out, "name: {}", show(i.name()));
        say!(out, "license: {}", show(i.license()));
        say!(out, "vermagic: {}", show(i.vermagic()));
        say!(out, "srcversion: {}", show(i.srcversion()));
        say!(out, "intree: {}", i.intree());
        say!(
            out,
            "depends: {}",
            i.depends().map_or("-".into(), |d| d.join(","))
        );
        say!(out, "aliases: {}", i.aliases().len());
        for ns in i.import_ns() {
            say!(out, "import_ns: {ns}");
        }
    }
    say!(
        out,
        "versions: {}",
        m.versions.as_ref().map_or(0, |v| v.entries.len())
    );
    say!(
        out,
        "extended versions: {}",
        m.ext_versions.as_ref().map_or(0, Vec::len)
    );
    match &m.signature {
        Some(s) => say!(
            out,
            "signature: {} bytes, id_type {}, violations {:?}",
            s.data.len(),
            s.info.id_type,
            s.info.violations()
        ),
        None => say!(out, "signature: none"),
    }
    match m.exports() {
        Ok(x) => {
            say!(out, "exports: {}", x.entries.len());
            for e in &x.entries {
                say!(
                    out,
                    "export: {} {}{}{}",
                    String::from_utf8_lossy(e.name).escape_debug(),
                    e.crc.map_or("-".into(), |c| format!("{c:#010x}")),
                    if e.gpl_only { " GPL" } else { "" },
                    e.namespace.map_or(String::new(), |n| format!(
                        " ns={}",
                        String::from_utf8_lossy(n).escape_debug()
                    )),
                );
            }
        }
        Err(e) => say!(out, "exports: not read ({e})"),
    }
    for w in &m.warnings {
        say!(out, "warning: {w:?}");
    }
    Ok(())
}

fn explain(ko: &str, symvers: &str, out: &mut String) -> Result<bool, String> {
    let data = read(ko)?;
    let m = Module::parse(&data).map_err(|e| format!("{ko}: {e}"))?;
    let text = String::from_utf8(read(symvers)?).map_err(|_| format!("{symvers}: not UTF-8"))?;
    let kernel = Symvers::parse(&text).map_err(|e| format!("{symvers}: {e}"))?;
    let Some(imports) = m.imports() else {
        say!(out, "{ko}: no version table, nothing to compare");
        return Ok(true);
    };
    if m.ext_versions.is_some() {
        say!(
            out,
            "comparing the extended version table (read by kernels from v6.14)"
        );
    }
    let ex = crc::explain(&imports, &kernel);
    let mut bad = false;
    for f in &ex.findings {
        let name = String::from_utf8_lossy(f.name);
        match f.verdict {
            crc::Verdict::Mismatch { module_crc, export } => {
                bad = true;
                say!(
                    out,
                    "disagrees about version of symbol {name}: module {module_crc:#010x}, kernel {:#010x}",
                    export.crc
                );
            }
            crc::Verdict::NotExported => say!(out, "not exported by this kernel: {name}"),
            _ => {}
        }
    }
    Ok(!bad)
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    // `args` would panic on an argument that is not Unicode.
    let Ok(args) = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect::<Result<Vec<String>, _>>()
    else {
        return usage();
    };
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["info", "--json", files @ ..] => return json::info(files).unwrap_or_else(usage),
        ["plan", "--json", rest @ ..] => return json::plan(rest).unwrap_or_else(usage),
        _ => {}
    }
    let mut out = String::new();
    let r = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["info", ko] => info(ko, &mut out).map(|()| true),
        ["explain", ko, sv] => explain(ko, sv, &mut out),
        ["--version" | "-V"] => {
            let _ = writeln!(out, "kmodkit {}", env!("CARGO_PKG_VERSION"));
            Ok(true)
        }
        ["--help" | "-h"] => {
            let _ = writeln!(out, "{USAGE}");
            Ok(true)
        }
        _ => return usage(),
    };
    // A reader that went away (`| head`) is not an error of ours.
    match std::io::stdout().lock().write_all(out.as_bytes()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            eprintln!("kmodkit: {e}");
            return ExitCode::from(2);
        }
        _ => {}
    }
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("kmodkit: {e}");
            ExitCode::from(2)
        }
    }
}
