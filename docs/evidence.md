# Evidence

Everything here was checked on 25 Dec 2026 on one Windows 11 machine.

## Reference tools

| Tool | Version | Source | Licence | Use |
|---|---|---|---|---|
| Doxygen | 1.18.0 (`8e760943e5d9581a444cf327f43a0b4d20d29482`) | [Windows x64 zip](https://github.com/doxygen/doxygen/releases/download/Release_1_18_0/doxygen-1.18.0.windows.x64.bin.zip), SHA-256 `e84f54cfd49ef06b0b16536056dbec0c496323de28abcce53a4269463de35eaf` | GPL-2.0 | reference only |
| Doxygen source | 1.18.0 | [release page](https://github.com/doxygen/doxygen/releases/tag/Release_1_18_0), tar SHA-256 `a1deed70a6785bbec95a2b2a9e419dc7f7b223a9d74a8644ae611c8e2dcdd354` | GPL-2.0 | read for behaviour, see below |
| Sphinx | 9.2.0 | [PyPI](https://pypi.org/project/Sphinx/9.2.0/) | BSD-2-Clause | consumer |
| Breathe | 5.1.0 | [PyPI](https://pypi.org/project/breathe/5.1.0/) | BSD-3-Clause text | consumer |
| Python | 3.14 | python.org | PSF | runs the comparison tools |

All Python packages are pinned in [tools/requirements.txt](../tools/requirements.txt).
Manuals consulted: [Doxygen configuration](https://www.doxygen.nl/manual/config.html),
[Breathe](https://breathe.readthedocs.io/en/latest/).

**doxinc never calls Doxygen.** It has no code that starts another program.

### What was taken from Doxygen's source

Doxygen's source (GPL-2.0) was read to learn behaviour the manual does not
describe: how ids are built, how comments split into words and paragraphs, and when
includes are skipped. No code was copied. `crates/doxinc/src/doxyfile_defaults.txt`
holds option names and default values from Doxygen's own option list. For that reason
doxinc uses Doxygen's licence, GPL-2.0.

## Build

Rust 1.96.0 (MSVC), edition 2024, `Cargo.lock` included.

| Direct dependency | Version | Licence |
|---|---|---|
| serde, serde_json | 1.0.230, 1.0.157 | MIT or Apache-2.0 |
| tree-sitter | 0.27.3 | MIT |
| tree-sitter-c | 0.24.2 | MIT |

**Native code:** `tree-sitter` and `tree-sitter-c` contain C sources that the `cc`
crate compiles, so building needs a C compiler. The finished program has no extra
runtime library. tree-sitter parses the declarations; preprocessing, symbols, comments, links and XML are
Rust in this repository. No declaration is parsed with regular expressions.

## Header sets

| Set | Commit | Licence | Headers used | Left out |
|---|---|---|---|---|
| [libgit2](https://github.com/libgit2/libgit2) v2.0.0 | `b12839275d3de04acc82014fd689c507afd8d416` | GPL-2.0 with linking exception | 93, 27,242 lines | none |
| [SDL](https://github.com/libsdl-org/SDL) release-3.4.22 | `4efb4a0d95e8187a77f2574d197e6843e483c5bf` | Zlib | 94, 84,038 lines | `build_config` and nine OpenGL/EGL headers, as in SDL's own Doxyfile |
| [libuv](https://github.com/libuv/libuv) v1.53.0 | `840404ce8ba7cc0204be52389a6cfff9f2c90fb6` | MIT | 14, 4,588 lines | `uv/win.h` |
| Generated | `gen_sdk.py --headers 60 --functions-per-header 25 --seed 7` | ours | 61 | none |

Flags are in `corpora/<name>/Doxyfile`; exclusions and the timed edits are in
[corpora/corpora.json](../corpora/corpora.json). Both tools read the same file. No header is
stored here: `tools/bootstrap.py` fetches them by commit. None of these projects has
endorsed this work.

## Commands

```powershell
py -3.14 tools/bootstrap.py
```
```powershell
cargo build --release --locked
```
```powershell
.refs\venv\Scripts\python tools\demo.py
```
```powershell
.refs\venv\Scripts\python tools\compare.py
```
```powershell
.refs\venv\Scripts\python tools\compare.py --corpus libgit2
```
```powershell
.refs\venv\Scripts\python tools\bench.py libgit2 --no-extract --site-cycles 20 --noise 0.25 --json docs\bench\libgit2-site.json
```
```powershell
.refs\venv\Scripts\python tools\bench.py libgit2 --cycles 20 --cold 5 --arms stock,mt-sync,doxinc --noise 0.25 --json docs\bench\libgit2-extraction.json
```
```powershell
.refs\venv\Scripts\python tools\bench.py libgit2 --no-extract --site-cycles 5 --site-edits private-comment,rename --noise 0.25 --json docs\bench\libgit2-other-edits.json
```
```powershell
.refs\venv\Scripts\python tools\bench.py generated --cycles 20 --cold 5 --site-cycles 5 --arms stock,mt-sync,doxinc --noise 0.25 --json docs\bench\generated.json
```
```powershell
.refs\venv\Scripts\python tools\bench.py SDL --cycles 20 --cold 5 --site-cycles 5 --arms stock,mt-sync,doxinc --noise 0.25 --json docs\bench\sdl.json
```
```powershell
.refs\venv\Scripts\python tools\bench.py SDL --no-extract --site-cycles 5 --noise 0.25 --json docs\bench\sdl-site.json
```

## How the timings were taken

`tools/bench.py` explains the method at its top. In short:

- One program runs at a time and the order of the tools rotates. Each edit is undone by
  the next cycle, so every cycle is a real edit.
- "Cold" means no XML and no doxinc cache. The file cache of Windows was warm throughout.
- **The machine was not idle.** A virus scanner and monitoring tools used 6 to 20% of the
  32 logical CPUs all the time. The load during each sample is in the JSON files. Samples
  above 25% were left out and taken again. Runs shorter than 0.3 s, which are most
  doxinc runs, are too short for this check and are never marked.
- doxinc uses all cores unless told otherwise. Stock Doxygen uses one, as `stock` and
  `stock-sync`, or all of them, as `mt-sync`. The fair opponent is the faster of the two
  `sync` arms. Doxygen's all-cores mode is experimental: two runs on
  the same SDL headers wrote 37 different files, two runs with one thread wrote none. Sphinx
  then reads pages again that did not change.
- The times of the `sync` arms include copying the changed files.
- The timed program is build `source 9bba1c253a4dc069`. Only unit tests were added to the
  program after it. The final build, `source f019178ea89ec105`, writes the same XML for all
  four header sets, file by file.
- **The time to start a program is in none of the numbers.** From 15:54, Windows needed
  10.0 s to create any process, even `whoami`; the cause was not found. The script
  therefore creates each program in advance, paused, and times it from its release. The
  delay went away during the first set (`libgit2-site`), and a start then took about 0.02 s.
  An earlier run that included the delay was thrown away.
- Peak memory is the peak working set that Windows reports for the process.

## Independence of the fixtures

`fixtures/` was written separately, from the Doxygen manual and stock output,
before doxinc could write XML. `fixtures/c99lib/truth.json` is a hand-written table of
symbols, parameters, groups and links; `tools/check_truth.py` checks any XML against
it. `fixtures/edits/edits.json` records what stock does for each edit. No fixture is
generated from doxinc's output.

## Tests

| Command | Result |
|---|---|
| `cargo fmt --check` | clean |
| `cargo clippy --locked --all-targets -- -D warnings` | clean |
| `cargo test --locked` | 48 passed: 34 unit, 6 edits, 5 recovery, 2 negative, 1 random (240 edits); none skipped |

| Test file | What it proves |
|---|---|
| `tests/edits.rs` | 8 edits, each equal to a clean rebuild, with the same changed files stock gives; unchanged run; deleted header; includes that loop or multiply |
| `tests/random_edits.rs` | 8 random walks of 30 edits, each step equal to a clean rebuild |
| `tests/recovery.rs` | a crash after every single write, damaged caches, files changed by others, two runs at once |
| unit tests | parsing rules, among them wording that stock Doxygen printed for the same text |
| `tests/negative.rs` | ten malformed projects: refused with file and line, earlier output untouched |

## Novelty

See [novelty.md](novelty.md). No tool was found that reads a Doxyfile, writes
Doxygen's XML and updates it per file. Eight sources behind the main claims were opened a second
time: Zephyr's doxyrunner, Basilisk's cache, clew, Argon (two files),
llvm-native, Breathe PR 1092 and the Mesa 24.0.0 notes. They say what the document says.
No competitor was built or run.
