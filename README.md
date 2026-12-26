# doxinc

**Rebuilds Doxygen's XML for C headers in about a third of a second after an edit.**

If your C library's docs are built with Doxygen, Breathe and Sphinx, doxinc takes the
place of the `doxygen` command. Your Doxyfile, comments and pages stay as they are.
Written in Rust.

![Time to rebuild libgit2's docs after one comment is edited: Doxygen 22.2 s, Doxygen with a small script 7.0 s, doxinc 4.4 s](docs/media/edit-race.png)

## Do you need it?

Maybe not. Sphinx takes most of the time, and it takes that long because Doxygen rewrites
every XML file on every run. **Try [contrib/sync_xml.py](contrib/sync_xml.py) first.** It
is a small script that works with stock Doxygen and copies only the files that changed.

Median seconds from edit to finished page, Sphinx included:

| Edit | Doxygen today | Doxygen + script | doxinc |
|---|---|---|---|
| One comment, libgit2 | 22.2 | 7.0 | **4.4** |
| One comment, SDL | 51.2 | 13.1 | **8.3** |
| Rename a function, libgit2 | 19.7 | 18.8 | **16.8** |

The script column shows the faster of one Doxygen thread and all cores. The XML step alone is
about 9 times faster than Doxygen on libgit2 and 8 times on SDL. One Windows PC, 5 to 22 runs
each. [All results](STATUS.md), [method](docs/evidence.md), [raw timings](docs/bench).

## What it supports

- **C headers only.** No C++ and no HTML output.
- A [subset of Doxyfile options and comment commands](docs/compatibility.md). It refuses the rest
  with file and line, so nothing goes missing quietly.
- The output was compared with Doxygen 1.18.0. No symbol was lost, and no link broke that works
  with Doxygen. 51 of 57
  libgit2 pages and 58 of 80 SDL pages are identical, and the
  [differences are explained](docs/compatibility.md).
- Tested on Windows only.

## Use it

Needs Rust 1.90 or newer and a C compiler.

```sh
cargo build --release --locked
target/release/doxinc Doxyfile
```

Add `--explain` to see why each file was read, written or skipped. The list of affected files is
always in `<OUTPUT_DIRECTORY>/.doxinc/last-run.json`.

To go back, run `doxygen Doxyfile` in the same folder. Nothing needs cleaning up.

If two Sphinx pages show the same header, add
[contrib/breathe_dependencies.py](contrib/breathe_dependencies.py) to `conf.py`. Breathe 5.1.0
leaves such pages out of date, with Doxygen too.

## Demo and tests

The demo swaps the executable on a small Sphinx site, edits one header, checks every link and
rolls back. The first command downloads the pinned Doxygen, Sphinx, Breathe and header sets into
`.refs/`. It needs Python 3.14 and Windows.

```powershell
py -3.14 tools/bootstrap.py
.refs\venv\Scripts\python tools\demo.py
.refs\venv\Scripts\python tools\compare.py --corpus libgit2
cargo test --locked
```

`compare.py` builds the same site with both tools and prints every difference. For libgit2 it
exits with 1, because of the known ones.

## How an edit is handled

1. A header is parsed again only if it, a macro it uses or a setting changed.
2. All symbols are linked again in memory.
3. An XML file is rendered again only if its symbols changed, or a name it mentions now leads
   somewhere else.
4. A file is replaced only if its bytes changed, so Sphinx sees correct timestamps. An
   interrupted run is repaired by the next one.

## Documents

[Results](STATUS.md) · [Compatibility](docs/compatibility.md) ·
[Method, versions and licences](docs/evidence.md) · [Similar projects](docs/novelty.md)

## Licence

GPL-2.0, the same as Doxygen. Doxygen's source was read to learn undocumented behaviour; no code
was copied. doxinc is not affiliated with Doxygen, Sphinx, Breathe, libgit2 or SDL.
