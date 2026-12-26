# Status

25 Dec 2026. **Recommendation: stop here. Do not add C++ or more options yet.**

doxinc works, and it is fast. But most of the time a user would save comes from not
rewriting XML files that did not change, and a short script around stock Doxygen does that
too. Next to such a script, doxinc saves about 3 seconds per comment edit on libgit2 and 5 on
SDL, and little on edits that rename a function.

| Gate | Result | Evidence |
|---|---|---|
| 0. Does extraction matter? | **Below the 20% line** with stock Doxygen: 7 to 16% of an edit | below, `docs/bench/` |
| 1. Can Breathe read the output? | Passed on both fixtures. libgit2 and SDL have explained differences | [compatibility.md](docs/compatibility.md) |
| 2. Are incremental results the same as clean ones? | Passed: 8 named edits, a deleted header, 240 random edits, a crash after every write | `crates/doxinc/tests/` |
| 3. Continue? | **Not met as a whole**, see the next table | below |

## Release gate

| Condition | Result |
|---|---|
| No public symbol lost | Met: 0 lost in all four header sets |
| No internal link broken only with doxinc | Met: 0 of 62,391 links |
| Incremental equals clean | Met |
| Extraction at least 3x faster | Met: 4.8x to 8.8x against stock with all cores, 5.5x to 10.8x against stock as shipped |
| Whole edit 25% faster on real headers, comment edit | Met: 37% on libgit2, 37% on SDL, against the best free setup |
| Whole edit 25% faster on real headers, rename | **Failed: 11%.** Sphinx reads all 54 pages again |

## From edit to finished page

Median seconds; Sphinx included.

| Edit | Stock today | Stock + sync script | Stock, all cores + sync | doxinc | Runs each |
|---|---|---|---|---|---|
| libgit2, public comment | 22.2 | 7.6 | 7.0 | **4.4** | 20 or more |
| libgit2, private comment | 20.6 | 5.7 | 6.4 | **2.8** | 5 |
| libgit2, rename | 19.7 | 19.7 | 18.8 | **16.8** | 5 |
| SDL, public comment | 51.2 | 13.1 | 41.4 | **8.3** | 5 |
| Generated SDK, public comment | 34.0 | not run | 7.1 | **5.3** | 5 or more |

The all-cores column is slow on SDL because Doxygen then writes slightly different XML each
time, so Sphinx reads 32 to 77 pages again instead of 1.

**A first build of the whole site gains little**, because Sphinx dominates: on libgit2
21.1 s with stock and 17.7 s with doxinc (1 run each); on SDL and the generated SDK
single runs went both ways, too few to show a difference.

p95 is only given for 20 runs or more. libgit2, public comment: 24.9, 8.5, 8.1 and 4.9 s.

**The most a faster extractor alone could save** is its share of the edit. With stock
today that is 15% on libgit2, 10% on SDL and 7% on the generated SDK. With the sync
script it is 47% of a comment edit on libgit2, 42% on SDL, and 16% of a rename.

## Extraction only

Median seconds (p95), and peak memory. Comment edit in one header, 20 or more runs.

| Header set | Stock | Stock, all cores + sync | doxinc | Cold: stock / doxinc |
|---|---|---|---|---|
| libgit2, 27,242 lines | 3.00 (3.31), 52 MB | 2.44 (2.71), 63 MB | **0.32 (0.35)**, 95 MB | 3.57 / 0.52 |
| SDL, 84,038 lines | 4.92 (5.97), 78 MB | 3.41 (3.99), 96 MB | **0.60 (0.68)**, 200 MB | 5.01 / 0.73 |
| Generated, 22,750 lines | 2.68 (3.20), 43 MB | 2.39 (2.60), 52 MB | **0.27 (0.29)**, 70 MB | 3.02 / 0.40 |

The other edits are in `docs/bench/`: nothing changed, private comment, widely included
header, macro in a widely included header and rename (not timed for SDL). The slowest result for doxinc is the
macro edit, still 4.8x faster. doxinc uses about twice the memory of stock.

How the timings were taken, and their limits: [evidence.md](docs/evidence.md). One machine,
Windows only, not idle. Do not apply these numbers to a larger project.

## What would change the recommendation

Try the free setup on the customer's own SDK first: stock Doxygen with one thread,
[contrib/sync_xml.py](contrib/sync_xml.py) and
[contrib/breathe_dependencies.py](contrib/breathe_dependencies.py). Continue with doxinc
only if stock Doxygen then still takes most of the wait after a comment edit, and the wait
is long enough to bother people.

## Known limits

- **C headers only.** No C++, no HTML output, no input filters.
- About 75 comment commands are refused, among them `@page`, `@copydoc`, `@snippet` and
  `@image`. Refusals name the file and line.
- 6 of 57 libgit2 pages and 22 of 80 SDL pages are not identical to stock.
- An edit to a type or parameter list changes that symbol's anchor, as with stock.
- **Not tested:** Linux and macOS, parallel Sphinx builds, a second consumer besides Breathe.

## To resume

No blockers. Next command:

```powershell
.refs\venv\Scripts\python tools\demo.py
```
