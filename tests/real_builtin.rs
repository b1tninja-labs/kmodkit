//! `plan` on the built-in files of a real kernel, read in place. Ignored: set `KMODKIT_REAL_BUILTIN_DIR` to a folder
//! holding `modules.builtin` and `modules.builtin.modinfo`.

use kmodkit::BuiltinModinfo;
use kmodkit::plan::{Request, Texts, plan};

fn texts_of<'a>(
    dep: &'a str,
    alias: &'a str,
    builtin: &'a str,
    modinfo: &'a [u8],
    softdep: &'a str,
) -> Texts<'a> {
    let mut texts = Texts::default();
    texts.dep = dep;
    texts.alias = alias;
    texts.builtin = builtin;
    texts.builtin_modinfo = modinfo;
    texts.softdep = softdep;
    texts
}

#[test]
#[ignore = "needs KMODKIT_REAL_BUILTIN_DIR"]
fn real_builtin_plan() {
    let dir = std::path::PathBuf::from(std::env::var_os("KMODKIT_REAL_BUILTIN_DIR").unwrap());
    let builtin = std::fs::read_to_string(dir.join("modules.builtin")).unwrap();
    let file = std::fs::read(dir.join("modules.builtin.modinfo")).unwrap();
    let texts = texts_of("", "", &builtin, &file, "");
    let parsed = BuiltinModinfo::parse(&file).unwrap();
    let (mut aliases, mut pci, mut firmware) = (0, 0, 0);
    for module in parsed.modules() {
        let name = std::str::from_utf8(module).unwrap();
        let info = parsed.module(name).unwrap();
        let canonical = name.replace('-', "_");
        for pattern in info.aliases() {
            // A string the pattern matches: `*` as nothing, `?` as a digit. Brackets are left out.
            if pattern.contains(['[', '\\']) {
                continue;
            }
            let query = pattern.replace('*', "").replace('?', "0");
            let found = plan(&texts, &[Request::Modalias(&query)]).unwrap();
            assert!(found.builtin.contains(&canonical), "{name}: {pattern}");
            assert_eq!(found.unknown.len(), 0, "{pattern}");
            aliases += 1;
            pci += usize::from(pattern.starts_with("pci:"));
        }
        let mut want: Vec<_> = info.all("firmware").collect();
        want.dedup();
        if !want.is_empty() {
            let found = plan(&texts, &[Request::Module(name)]).unwrap();
            let got: Vec<_> = found
                .builtin_firmware
                .iter()
                .map(|f| f.firmware.as_bytes())
                .collect();
            assert_eq!(got, want, "{name}");
            firmware += want.len();
        }
    }
    println!("{aliases} alias patterns ({pci} pci), {firmware} firmware names");
    assert!(aliases > 0);
}
