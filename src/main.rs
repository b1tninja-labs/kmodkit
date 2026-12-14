//! `kmodkit`: print what a `.ko` says, or explain version mismatches against a `Module.symvers`. Read-only.

use std::process::ExitCode;

use kmodkit::{Module, Symvers, crc};

/// Files larger than this are refused before being read.
const MAX_FILE: u64 = 256 << 20;

fn read(path: &str) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path)
        .map_err(|e| format!("{path}: {e}"))?
        .len();
    if len > MAX_FILE {
        return Err(format!("{path}: larger than {MAX_FILE} bytes"));
    }
    std::fs::read(path).map_err(|e| format!("{path}: {e}"))
}

fn show(v: Option<&str>) -> &str {
    v.unwrap_or("-")
}

fn info(path: &str) -> Result<(), String> {
    let data = read(path)?;
    let m = Module::parse(&data).map_err(|e| format!("{path}: {e}"))?;
    println!(
        "class: {:?}  endian: {:?}  machine: {}",
        m.elf.class, m.elf.endian, m.elf.machine
    );
    if let Some(i) = &m.modinfo {
        println!("name: {}", show(i.name()));
        println!("license: {}", show(i.license()));
        println!("vermagic: {}", show(i.vermagic()));
        println!("srcversion: {}", show(i.srcversion()));
        println!("intree: {}", i.intree());
        println!(
            "depends: {}",
            i.depends().map_or("-".into(), |d| d.join(","))
        );
        println!("aliases: {}", i.aliases().len());
        for ns in i.import_ns() {
            println!("import_ns: {ns}");
        }
    }
    println!(
        "versions: {}",
        m.versions.as_ref().map_or(0, |v| v.entries.len())
    );
    println!(
        "extended versions: {}",
        m.ext_versions.as_ref().map_or(0, Vec::len)
    );
    match &m.signature {
        Some(s) => println!(
            "signature: {} bytes, id_type {}, violations {:?}",
            s.data.len(),
            s.info.id_type,
            s.info.violations()
        ),
        None => println!("signature: none"),
    }
    match m.exports() {
        Ok(x) => {
            println!("exports: {}", x.entries.len());
            for e in &x.entries {
                println!(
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
        Err(e) => println!("exports: not read ({e})"),
    }
    for w in &m.warnings {
        println!("warning: {w:?}");
    }
    Ok(())
}

fn explain(ko: &str, symvers: &str) -> Result<bool, String> {
    let data = read(ko)?;
    let m = Module::parse(&data).map_err(|e| format!("{ko}: {e}"))?;
    let text = String::from_utf8(read(symvers)?).map_err(|_| format!("{symvers}: not UTF-8"))?;
    let kernel = Symvers::parse(&text).map_err(|e| format!("{symvers}: {e}"))?;
    let Some(imports) = m.imports() else {
        println!("{ko}: no version table, nothing to compare");
        return Ok(true);
    };
    if m.ext_versions.is_some() {
        println!("comparing the extended version table (read by kernels from v6.14)");
    }
    let ex = crc::explain(&imports, &kernel);
    let mut bad = false;
    for f in &ex.findings {
        let name = String::from_utf8_lossy(f.name);
        match f.verdict {
            crc::Verdict::Mismatch { module_crc, export } => {
                bad = true;
                println!(
                    "disagrees about version of symbol {name}: module {module_crc:#010x}, kernel {:#010x}",
                    export.crc
                );
            }
            crc::Verdict::NotExported => println!("not exported by this kernel: {name}"),
            crc::Verdict::Match(_) => {}
        }
    }
    Ok(!bad)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["info", ko] => info(ko).map(|()| true),
        ["explain", ko, sv] => explain(ko, sv),
        _ => {
            eprintln!(
                "usage: kmodkit info <module.ko>\n       kmodkit explain <module.ko> <Module.symvers>\n(uncompressed modules only)"
            );
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("kmodkit: {e}");
            ExitCode::from(2)
        }
    }
}
