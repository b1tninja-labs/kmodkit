# Real-file validation of the depmod indexes (input R5)

Measured 2026-12-16. Nothing from the real system is in this repository: `tools/real_truth_index.py` writes the ground truth to a
directory the caller names, and `tests/real_index.rs` reads it (all five tests are `#[ignore]`).

## Input

- Kernel `6.6.87.2-microsoft-standard-WSL2` (the WSL2 kernel) in an Arch Linux distribution, `/lib/modules/<release>`: 924
  modules, `modules.dep`, `.alias`, `.symbols`, their `.bin` forms, `modules.builtin`, `.bin`, `.alias.bin`,
  `modules.builtin.modinfo`. All dated 2025-06-05, so they are what that kernel build's `depmod` wrote.
- kmod 34.4 (`modprobe -V`, `libkmod.so.2.5.1`), the version `docs/sources.md` pins. Its source was read at tag `v34.4`
  (`libkmod/libkmod-index.c`, `libkmod.c`, `libkmod-module.c`, `libkmod-builtin.c`, `tools/depmod.c`, `tools/modprobe.c`).
- Nothing was written under `/lib/modules`; no `depmod` was run.

## Ground truth

`modprobe -R` prints the module names of `kmod_module_new_from_lookup` (`tools/modprobe.c` `insmod_insert`, `lookup_only`). The
script calls that function through `ctypes` on `libkmod.so.2`, with an empty configuration so no `modprobe.d` alias can answer.
For each binary index it opens a scratch directory holding only that index (the others replaced by the 12-byte empty index,
because `kmod_load_resources` requires all of them), so a lookup cannot be answered by another index. The same code path
as `modprobe` is used (it also calls `kmod_load_resources`, so the mmap reader, not the stream reader). Equivalence with the
command line was checked on 1500 random queries (`modprobe -S <release> -C <empty dir> -R`) and on every module name
(`modprobe --show-depends`, whose output is the module's dependencies in kmod's list order, which is the reverse of the
`modules.dep` line, plus soft dependencies): zero differences.

## What was compared

| Check | Count | Differences |
|---|---|---|
| `parse_dep` / `parse_alias` / `parse_symbols` / `parse_builtin`, no refused line, count equals line count | 924 / 11006 / 6451 / 347 | 0 |
| `modules.dep.bin` `get(module name)` equals the text line(s) of that name | 924 names | 0 |
| `modules.dep.bin` against kmod's dependencies (path and list, reversed) | 929 names (924 + 5 absent) | 0 |
| `modules.symbols.bin` `get` of every `symbol:` key equals `modules.symbols`; `search` finds it | 6451 | 0 |
| `modules.symbols.bin` `search` against kmod: every key, mutations of keys, odd keys | 12135 | 0 |
| `modules.alias.bin` `search` against kmod, order included | 54388 (30653 instances of the 11006 patterns, 4 each, 23720 random mutations, 15 odd) of which 36628 have a result | 0 |
| `modules.alias.bin` `get(normalize(pattern))` returns the module, every line of `modules.alias` | 11006 | 0 |
| `modules.builtin.bin` `get` of every name of `modules.builtin`: one empty value, priority 0 | 347 | 0 |
| `modules.builtin.bin` against kmod (names, mutated names, absent names) | 435 | 0 |
| `modules.builtin.alias.bin` `search` against kmod | 3176 | 0 |
| every `alias=` string of `modules.builtin.modinfo` found by `search` under its module | 281 | 0 |
| `modules.builtin.modinfo`: 2311 strings, all well formed (no string without a module or `=`), none unterminated | 2311 | 0 |
| `BuiltinModinfo::module` against `kmod_module_get_info` (what `modinfo` prints for a built-in module) | 347 modules | 0 |

Instances of a pattern replace `*` with `""`, `0` or `Zz9_`, `?` with `0` or `x`, and a bracket set with its first or last member
(a negated set with a character outside it), as the script's `instantiate` shows. Random queries mutate those (hex runs
replaced, a character changed, truncated, extended, or deleted) and add random prefixed strings. The seed is fixed. Alias keys
containing `-` go through `normalize_alias`, as kmod normalises before it looks up.

Teeth: the test fails when the final sort of `search` is removed (3708 differences), or when bracket ranges are reduced to
their first byte (134). Removing the final `reverse` does not fail it, because in this file equal priorities occur only between
values that are the same module name (one module's several aliases), so the tie order cannot be told apart by name.

## Differences found

None. No kmodkit bug was found, so no source file changed and there is no regression test.

Observations that are not differences:

- `modules.builtin` lists 347 module names and `modules.builtin.modinfo` has strings of 396 modules: 49 modules carry modinfo but
  are not in `modules.builtin` (kmod's `kmod_module_get_info` is only asked for the 347 that `modules.builtin.bin` lists). The alias index is
  built from the modinfo, not from the list, and it matched.
- kmod's `kmod_builtin_get_modinfo` stops at the first run of strings of a module that is followed by another module's string
  (`libkmod-builtin.c` `get_strings`); `BuiltinModinfo::module` returns all of a module's strings wherever they are. In this file
  every module's strings are one run, so both agree. A file with a split run would differ (kmodkit returns more).
- `modules.dep.bin` stores the module name as key and the whole line as value; two modules of one name would give two values.
  No such name exists here.

## Time and budget headroom

- Release build, over a `\\wsl$` share: all 54388 alias lookups take 0.37 s (7 microseconds each); the 12135 symbol lookups 5 ms.
  The debug build takes 11 s for the alias lookups. Parsing the 535 KB alias index (`Index::parse`) is one node read.
- Caps, measured by lowering them in a scratch copy and rerunning all five tests: `MAX_NODES` (2^20) first trips at 2^8
  (at 2^9 every real lookup passes), so the real alias index needs at most 512 nodes per lookup: headroom at least 2048 times.
  `MAX_WORK` (2^26) first trips at 2^14 (passes at 2^16), so the headroom is at least 1024 times. `MAX_KEY`, `MAX_VALUE`,
  `MAX_MATCHES` were not measured; no lookup in the run hit them.

## R5 and the rows

R5 asks for a real `modules.dep`, `.alias`, `.symbols`, the `.bin` forms, `modules.builtin` and `modules.builtin.modinfo`
from `/lib/modules/<release>/`. This satisfies all of it for one x86-64 WSL2 kernel (6.6.87.2, kmod 34.4):

- `real.index` (parse of the three text files with no refused line): satisfied, and also the `.bin` forms.
- `index.bin`, `index.wild`: checked on real files (54388 + 12135 + 3176 wildcard lookups, 929 + 6451 + 347 exact), not only
  on synthetic ones.
- `modinfo.builtin`, `builtin.list`: checked on a real file, including against kmod's own reading of it.

Not covered: a distribution kernel (Arch, Fedora, Debian) with compressed module paths (`.ko.zst`, `.xz`, `.gz`) in
`modules.dep`; `modules.dep` lines with `kernel/updates` or `extra` modules or `depmod.d` overrides; duplicate module names;
a minor index version other than 1; a 32-bit or big-endian host (the format is the same bytes); any file larger than 535 KB;
`modules.weakdep`, `modules.softdep`, `modules.devname`, `modules.order` (no reader); `modules.builtin.ranges` (no such file
at this kernel). The WSL kernel has no module signing and no compression, so the paths all end `.ko`.

## Reproducing

    wsl -e python3 tools/real_truth_index.py /lib/modules/<release> /tmp/truth     # run inside the distribution
    KMODKIT_REAL_KERNEL_DIR=<the /lib/modules/<release> directory, as the test host sees it>
    KMODKIT_REAL_TRUTH=<the truth directory>
    cargo test --test real_index -- --ignored --nocapture

On Windows the share is `\\wsl$\<distro>`, and `/lib` is a link to `/usr/lib` that the share does not follow: use
`\\wsl$\archlinux\usr\lib\modules\<release>`.
