# Novelty check

All links and facts checked 2026-12-25. Nothing third-party was built or run; every finding is from reading.

Decisive test: **(a)** takes an actual Doxyfile, **(b)** writes Doxygen-schema XML that Breathe reads, **(c)** recomputes incrementally per file with cross-references kept correct.

## Verdict

No project found passes a, b and c. Each part exists separately:

- **Unchanged XML keeps its timestamp, unchanged inputs skip Doxygen:** already free, in Zephyr's `doxyrunner`, Basilisk's `doxygen_cache` and Cheryl Engine's `build.py`. Not a differentiator.
- **Per-module XML regeneration feeding Breathe:** Basilisk, released, by splitting the code into isolated Doxygen projects.
- **Per-file re-extraction with cross-reference repair from a Doxyfile:** clew, released, but it yields SQLite and is approximate by its own account.

What remains: one Doxyfile, one project, per-file re-extraction, correct cross-references and groups, same ids, Doxygen XML out. The gap is real but narrow, and two facts below (Breathe 5.1.0's lost dependencies, and Sphinx's share of the time) may remove most of its value.

## Table

Level: **code** = the relevant source was read; **docs** = documentation, issues or metadata only.

| Project | Version / commit | Licence | Last activity | (a) Doxyfile | (b) Doxygen XML | (c) Incremental | Level | Evidence |
|---|---|---|---|---|---|---|---|---|
| Doxygen | 1.18.0; master `45213350` | GPL-2.0 | 2026-12-24 | yes | yes | no | code | [xmlgen.cpp:1494][dx-xml], [#8401][dx-8401], [#2138][dx-2138] |
| Zephyr doxyrunner | main `b69a664f` | Apache-2.0 | 2026-12-24 | yes (stock Doxygen) | yes (stock) | no: whole-project rerun. Timestamps kept | code | [doxyrunner.py:18-21, 199-240, 296-340][zy-run] |
| Basilisk doxygen_cache | v2.13.0; develop `3836875b` | ISC | 2026-12-24 | no: own template | yes (stock) | per module, modules isolated | code | [doxygen_cache.py:26, 71, 285-337][bsk] |
| Cheryl Engine `build.py` | `a503c4b5` | MIT | 2026-12-22 | own `Doxyfile.in` | yes (stock) | no: whole-project rerun. Timestamps kept | code, partial | [build.py:238-268][che] |
| clew | 2.9.2 / `2f63e115` | MIT | 2026-12-06 | yes (allowlist) | no: SQLite, `GENERATE_XML = NO` | per file, approximate | code | [doxygen.py:97][cl-dox], [cli.py:1039-1290][cl-cli], [doxygen_splice.py][cl-spl] |
| clangquill | 2.2.0 on GitHub, 2.1.3 on PyPI / `e1782593` | BSD-2-Clause | 2026-12-22 | no | no: MyST | yes, per translation unit | code | [pipeline.py:11-35][cq] |
| Hawkmoth | 0.22.0 / `63b9cc22` | BSD-2-Clause | 2026-09-19 | no | no: Sphinx nodes | per document | code | [\_\_init\_\_.py:73-93][hk] |
| Doxide | 0.10.0 / `9d0e63e9` | Apache-2.0 | 2026-10-12 | no | no: Markdown | live `watch` process only | code | [Driver.cpp:219-278][dd] |
| Argon | `6a3919e6`, no release | none stated | 2026-09-24 | no | no: format name only | no | code | [backend/mod.rs:11-12][ar-be], [main.rs:302-312][ar-main] |
| Docleaf | 0.8.3 / `d2687a19` | Parity 7.0.0 or commercial | 2023-08-04 | no | no: reads it | n/a (replaces Breathe) | code | [doxygen.py:388-452][dl] |
| llvm-native `clang_doc_x86.rs` | 0.1.14 / `fa211745` | Apache-2.0 | 2026-07-17 | no | claimed, does not match the schema | no | code | [lines 18-19, 3710-3785][ln] |
| axl `axl_dox` | `3381d45b` | MIT | 2026-12-17 | none seen | index + compounds, for host languages, not C headers | none seen | code, partial | [axl_dox_Module.cpp:154-165][axl] |
| clang-doc | LLVM main `687bc7ee` | Apache-2.0 with LLVM exception | 2026-12-16 | no | no: md, html, json | not checked | code, partial | [ClangDocMain.cpp:122-130][cd] |
| MrDocs | 2026.11.10 / `b54ecf73` | not detected by GitHub | 2026-12-15 | no use found | no: own `<mrdocs>` schema | not checked | code, partial | [XMLWriter.cpp:151-152][mr] |
| diplodocus | `d1a4b2e0` | Apache-2.0 / MIT | 2026-12-24 | yes (runs stock Doxygen) | consumes it; own site | whole extraction cached | code, partial | [doxygen_native.rs][dp] |
| rules_dx | `07cb952c` | Apache-2.0 | 2026-12-25 | not checked | consumes it; own IR | per Bazel target | code, partial | [aspect.bzl][rdx] |

## 1. Argon, Docleaf, llvm-native

- **Argon.** Reads its own `doc.json`/YAML manifest. `DoxyXML` is one entry in an enum of output formats; no writer exists, and `main` compiles then exits without calling a backend. "Doxyfile" and "compounddef" do not occur in `src`. It shows intent. The [tree-sitter-c][ar-ts] and [pulldown-cmark][ar-pc] forks are parser parts (their diffs were not read).
- **Docleaf.** Replaces Breathe, not Doxygen. Useful idea: when an XML mtime moves it hashes the file and refreshes documents only if the hash changed. Zephyr [adopted it][zy-59570] in 2023-06 and reverted it in 2023-08.
- **llvm-native.** The header claims "Doxygen-compatible XML output". The code writes `<compounddef kind="function">` with `<type>` and `<param>` as direct children. Doxygen 1.18.0's `compound.xsd` has no `function` in `DoxCompoundKind` (1070-1093) and no `type` or `param` in `compounddefType` (17-53). Ids are invented (`func_{name}`). Input is in-memory structs; no caller feeding it C files was found.

## 2. Hawkmoth, Doxide, clangquill

- **Hawkmoth** replaces Doxygen and Breathe together: libclang to Sphinx `c:auto*` directives. It records only the documented file as a dependency, not its includes. [Mesa moved to it][mesa-rel] in 24.0.0 ([MR 24507][mesa-mr], merged 2023-10-26, written by Hawkmoth's author, who says so). Stated reasons: Doxygen is "rather clunky to integrate into the build process"; "incremental build is much faster". Cost: comments rewritten as rST, no `@{ @}` grouping, no automatic cross-references. So a user willing to edit sources and pages already has an answer; the case for this project rests on keeping both unmodified.
- **Doxide** reads `doxide.yaml`, writes Markdown for MkDocs. `watch` re-parses changed files into memory; nothing is saved between runs.
- **clangquill** is the closest engine design: libclang, persistent SQLite, transitive include tracking, per-unit re-parse, changed pages only, stale pages deleted. It needs `compile_commands.json` and emits MyST, so the site must change.

## 3. Zephyr: the strongest cheap alternative

What `doxyrunner.py` (about 400 lines, Apache-2.0) gives for free, with stock Doxygen and a Doxyfile that sets INPUT and FILE_PATTERNS (its option reader does not support `+=`):

- No input changed: Doxygen does not run.
- Anything changed: one full stock Doxygen run into a temporary folder, then only new or different XML files are copied and stale ones deleted. Unchanged files keep their timestamps.
- XML is stock Doxygen's, so ids, schema and semantics are exact.

What it does not give: a run shorter than a full Doxygen pass on any edit. Its cache is a set of content hashes with no file names, covering INPUT x FILE_PATTERNS only; Doxyfile edits, the Doxygen version and headers outside INPUT are not in it (lines 212-238).

Other routes: `SKIP_DOXYGEN` and `make html-minimal` leave Doxygen out altogether, for local previews only ([generation.rst][zy-gen], [PR 112102][zy-112102]). The separate `doxygen-xml` target is a full stock run with HTML off.

Zephyr no longer uses Breathe: [PR 73671][zy-73671] (merged 2024-08-13) removed it because it "doesn't scale well as the project grows". Many downstream repos carry a copy of doxyrunner; their versions were not checked.

**Basilisk** ([PR 1539][bsk-pr], merged 2026-09-05) goes further for Breathe users. Each C/C++ module is its own Doxygen project with a fingerprint of config, Doxygen version and transitive local includes. A changed module is regenerated in staging and synced by content; an interrupted update forces regeneration. Limits: it generates its own Doxyfile; modules using INCLUDE_PATH, TAGFILES, filters or `@include`-style commands are regenerated every time; projects are separate, so Doxygen cannot link or group across them (inference). It is repo infrastructure, not a packaged tool.

## 4. Doxygen itself

- No incremental, cache or partial option in 1.18.0 or master. [#2138][dx-2138], filed in Bugzilla in 2006 and imported to GitHub in 2018, was closed 2023-12-25. On [#8401][dx-8401] a collaborator, describing how adding `file2` can resolve a reference in an unchanged `file1`, wrote "This is fundamentally impossible in doxygen" (2024-05-24). [#11256][dx-11256] is still open.
- Unchanged output is not preserved: each XML file is opened with a truncating stream (`xmlgen.cpp`, `portable.cpp:648-655`), so every mtime moves.
- `NUM_PROC_THREADS` (default 1): "only the input processing can be done using multiple threads", "still an experimental feature" (`config.xml:868-882`). `generateXML()` (`doxygen.cpp:13406`) uses no thread pool. Zephyr [disabled it][zy-126708] on 2026-12-03, reporting that it "leaks macro definitions between input files" and that results flip between runs. Reference XML should be made with one thread.
- No object database persists between runs. `LOOKUP_CACHE_SIZE` is an in-memory symbol cache. "Incremental" in `starting.dox:248` describes a library for reading XML piecemeal.

## 5. clew, the closest to (c)

It runs stock Doxygen on the changed files plus a cross-reference closure, then splices the rows into the previous SQLite database. Its measurements were made on its own Python repository (the id check on one Python file), so they are not evidence about C headers, but they are a warning for any per-file design:

- One changed file alone recovered 0 of 38 cross-file references; adding the one-hop closure in both directions recovered 38 of 38.
- Member ids matched between subset and full runs, 70 of 70.
- A splice "is not bit-identical to a rebuild": one stale call edge in 5168. It forces a full build after 20 splices.

Doing the same with XML plus a doxyrunner-style sync would be a far smaller project than a new extractor. No one was found shipping it (inference that it would work; not tested).

## 6. Breathe 5.1.0 (modified BSD 3-clause text; GitHub shows NOASSERTION)

- Tracking is mtime only: `_getmtime(filename) > old_mtime` ([file_state_cache.py:59][br-fsc]). **Preserved timestamps do matter.**
- **5.1.0 loses most dependencies.** `file_state_cache.update()` sits inside the parse-cache miss (`parser.py:159-162, 176-181`), so only the first document to read an XML file is recorded; there is no `env-merge-info` handler, so `-j N` builds record nothing. Reported upstream as [#1093][br-1093], fix [PR 1092][br-1092], both open since 2026-10-19. `main` is the same. An unmodified 5.1.0 site can keep stale pages after an edit whatever writes the XML. Basilisk ships its own merge handler for the parallel half, naming Breathe 4.36.
- **`index.xml` is a shared dependency.** Every directive reads it. Breathe 4.36 records that for each document, and PR 1092 restores it. `index.xml` holds each member's name and refid, and the refid hashes the declaration and arguments (`memberdef.cpp:4311-4351`). So with correct tracking, adding, renaming, deleting or re-signing one symbol re-reads every Breathe page. Only edits that leave every name and declaration alone, such as comments, stay local (inference from the code).
- Deleting an XML file still on record raises `MTimeError` (lines 27-31, 59), which Sphinx turns into `ExtensionError` (`events.py:443-457`). Basilisk keeps obsolete XML until `make clean` for this reason (`doxygen_cache.py:330-337`); Cheryl Engine puts the XML file list in its render fingerprint because Breathe "cannot stat a removed compound" (`build.py:220-221`). Reproduced here: deleting an XML file stops the next build, so doxinc leaves a small placeholder.

To reproduce the stale pages: four pages each with `.. doxygenfile:: class.h`; build; touch that file's XML; rebuild. #1093 reports that serial re-reads only the first page and `-j 2` re-reads none.

## Is the premise strong?

It depends on the corpus, and the evidence conflicts.

- **Against.** Zephyr, 2019, with Breathe: preserving timestamps alone cut an incremental build "from 75s down to 8s", and Doxygen "doesn't take much time in this codebase" ([52842317][zy-2019]). clangquill's own [benchmark][cq-bench] has full `doxygen-xml` runs at 0.07 to 2.8 s; on Eigen its incremental libclang path takes 1.88 s after a leaf edit against 2.75 s for full Doxygen, about 1.5x, and on the smaller corpora it is slower than full Doxygen. (Weak source: competitor's CI, C++, Doxygen 1.9.8, harness-generated Doxyfile, 3 repeats.)
- **For.** clew's author measured Doxygen at 29.1 s of a 41.9 s refresh, about 70% ([#10][cl-10], 2026-08-20). That is an indexer, not a Sphinx site.

The 3x and 25% gates should be measured against stock Doxygen **plus** a doxyrunner-style sync, not against bare Doxygen.

## Searched, no tool passing a, b and c

Where a search returned more than was read, both numbers are given.

- GitHub code: `"<doxygenindex"` by language (Go, Zig, D, Kotlin, Swift, Ruby, C, PHP, Perl, OCaml: 0; Rust, Haskell, Java, C#, TypeScript, JavaScript, Lua, and C++ with 44: readers, tests, Doxygen copies or projects above; **Python 655, first 60 read**); `"doxygen compatible XML"`, `"doxygen-compatible XML"`; `"compound.xsd"`; `doxyfile parser language:Rust`; `GENERATE_XML INPUT FILE_PATTERNS parse`; `"drop-in replacement for doxygen"`; `"doxygen replacement"` (246, first page read).
- GitHub code, Python, narrowed because most wrappers are Python: `doxygenindex incremental` (5), `doxygenindex mtime` (50, mostly Breathe copies), `compounddef splice` (14), `GENERATE_XML incremental closure` (6), `doxygen "only changed files" xml breathe` (0). Repository and path read for each; the promising ones opened.
- GitHub repos: doxygen + incremental / alternative / replacement / rust / zig / go / cache / compatible / daemon / watch / "xml generator"; `doxyfile`; `breathe doxygen fast`.
- GitHub issues: `doxygen incremental` in titles (5, all covered here); `doxygen incremental xml breathe`; `"replace doxygen" xml breathe libclang`; `"doxygen" "only regenerate" xml` (83, 25 read); `"doxygen xml" "drop-in"` (161, 25 read); `"doxygen-compatible" xml` (116, 25 read); `"doxygen" "slow" "breathe"` since 2025 (7); `doxygen cache xml sphinx` (0).
- crates.io (doxygen, doxyfile, doxygen-xml, breathe, c-documentation); PyPI (all package names filtered).
- Looked at and set aside: DoxyPress (Doxygen fork; code search for "incremental" returned 0), doxpp, udg, sphinx-c-autodoc, csharp-dependency-analyzer (C# only), Flint (Fortran, replaced Doxygen in MOM6 on 2026-12-01), Natron (skips Doxygen when no header is newer). Seen by name only: standardese, hdoc, cxxdox, CastXML.

## Unverified

- The truncated searches above, above all Python's remaining `<doxygenindex` hits.
- Codeberg search failed twice. GitLab hosts were searched by project name only.
- Commercial and internal tools: three web searches, no primary source. Absence is weak evidence.
- Breathe parallel builds (`-j N`) were not tried. The serial half of section 6 was reproduced with both tools: see [compatibility.md](compatibility.md).
- cudf, OpenCV and Nexus build scripts were keyword-searched, not read. Nexus also preserves XML mtimes for identical bytes.
- TAGFILES could split one project while keeping links (`xmlgen.cpp` writes `external=`); how Breathe treats that is unknown.

## What would falsify this

1. A tool, public or commercial, that takes a Doxyfile, writes XML valid against Doxygen's schema, and on a one-header edit re-extracts only that header's closure with references equal to a clean run.
2. clew, or a fork, turning XML on and splicing it.
3. Basilisk's extension, or a copy, accepting a user's Doxyfile and linking across its projects.
4. Argon shipping its `DoxyXML` backend with Doxyfile input.
5. Doxygen merging differential generation.

Separately, the project is **not worth continuing**, novel or not, if on the target SDK a full Doxygen XML run plus content sync is already a small share of the edit-to-page time.

[dx-xml]: https://github.com/doxygen/doxygen/blob/Release_1_18_0/src/xmlgen.cpp#L1494
[dx-8401]: https://github.com/doxygen/doxygen/issues/8401#issuecomment-2129614673
[dx-2138]: https://github.com/doxygen/doxygen/issues/2138
[dx-11256]: https://github.com/doxygen/doxygen/issues/11256
[zy-run]: https://github.com/zephyrproject-rtos/zephyr/blob/b69a664f1e7fbd538dc93ab3b15465ce8b6bebeb/doc/_extensions/zephyr/doxyrunner.py
[zy-gen]: https://github.com/zephyrproject-rtos/zephyr/blob/b69a664f1e7fbd538dc93ab3b15465ce8b6bebeb/doc/contribute/documentation/generation.rst
[zy-59570]: https://github.com/zephyrproject-rtos/zephyr/pull/59570
[zy-73671]: https://github.com/zephyrproject-rtos/zephyr/pull/73671
[zy-112102]: https://github.com/zephyrproject-rtos/zephyr/pull/112102
[zy-126708]: https://github.com/zephyrproject-rtos/zephyr/pull/126708
[zy-2019]: https://github.com/zephyrproject-rtos/zephyr/commit/52842317505f
[bsk]: https://github.com/AVSLab/basilisk/blob/v2.13.0/docs/source/_ext/doxygen_cache.py
[bsk-pr]: https://github.com/AVSLab/basilisk/pull/1539
[che]: https://github.com/sophia-labs-dev/cheryl-engine/blob/a503c4b5dd40bfbc52147c942e2557aa1884e9a9/docs/site/generation/build.py#L238
[mr]: https://github.com/cppalliance/mrdocs/blob/b54ecf73fd881648dc8f4f607ba1f679f35b120d/src/mrdocs/Generators/xml/XMLWriter.cpp#L151
[cl-dox]: https://github.com/tvanfossen/clew/blob/2f63e11559e8994cec958d2f22150d297b75e150/clew/doxygen.py#L97
[cl-cli]: https://github.com/tvanfossen/clew/blob/2f63e11559e8994cec958d2f22150d297b75e150/clew/cli.py#L1039
[cl-spl]: https://github.com/tvanfossen/clew/blob/2f63e11559e8994cec958d2f22150d297b75e150/clew/doxygen_splice.py
[cl-10]: https://github.com/tvanfossen/clew/issues/10
[cq]: https://github.com/clangquill/clangquill/blob/e178259317ad405df4720ae493d85a9089283afd/src/clangquill/pipeline.py#L11
[cq-bench]: https://github.com/clangquill/clangquill/blob/e178259317ad405df4720ae493d85a9089283afd/docs/benchmarks.md
[hk]: https://github.com/jnikula/hawkmoth/blob/63b9cc22e519f85fe8d3ac20eb7cb0d747fe54e9/src/hawkmoth/__init__.py#L73
[mesa-rel]: https://docs.mesa3d.org/relnotes/24.0.0.html
[mesa-mr]: https://gitlab.freedesktop.org/mesa/mesa/-/merge_requests/24507
[dd]: https://github.com/lawmurray/doxide/blob/9d0e63e9ed61db4d4107cfbe8047ab7e5e8e7ab2/src/Driver.cpp#L219
[ar-be]: https://github.com/argon-project/argon/blob/6a3919e66b6ec8d153e5da4550890c140618deb2/src/backend/mod.rs#L11
[ar-main]: https://github.com/argon-project/argon/blob/6a3919e66b6ec8d153e5da4550890c140618deb2/src/main.rs#L302
[ar-ts]: https://github.com/argon-project/tree-sitter-c
[ar-pc]: https://github.com/argon-project/pulldown-cmark
[dl]: https://github.com/docleaf-labs/docleaf/blob/d2687a190e890b2ff3ae1d8990931fb896544a65/src/docleaf/doxygen.py#L388
[ln]: https://github.com/infinityabundance/llvm-native/blob/fa2117458ba8fb5871cd32fe9c4fe7a30134276b/crates/llvm-native-core/src/clang/clang_doc_x86.rs#L3710
[axl]: https://github.com/vovkos/axl/blob/3381d45b1d13e2a995bc77151544b97f5a137e43/src/axl_dox/axl_dox_Module.cpp
[cd]: https://github.com/llvm/llvm-project/blob/687bc7ee0ff0/clang-tools-extra/clang-doc/tool/ClangDocMain.cpp
[dp]: https://github.com/jolars/diplodocus/blob/d1a4b2e0ce7f1aae5ce114f1304e38fec2ab9c6d/src/assembly/doxygen_native.rs
[rdx]: https://github.com/devhusdk/rules_dx/blob/07cb952cd4157585880d3fc78dfbb38b53630552/tools/docs/cc/aspect.bzl
[br-fsc]: https://github.com/breathe-doc/breathe/blob/c0fed72ac073c2471d47d0cf937508b7a7ecab76/breathe/file_state_cache.py#L59
[br-1093]: https://github.com/breathe-doc/breathe/issues/1093
[br-1092]: https://github.com/breathe-doc/breathe/pull/1092
