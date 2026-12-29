# Compatibility matrix

doxinc 0.1.0 against Doxygen 1.18.0, Sphinx 9.2.0 and Breathe 5.1.0. Checked 25 Dec 2026.

- **yes**: output compared with stock Doxygen on a fixture or header set.
- **differs**: accepted, and the output is known to be different.
- **refused**: stops with file and line, exit code 1 or 2, and publishes nothing.

## Will my Doxyfile work unchanged?

Only if it already looks like this. Doxygen's own defaults do **not** pass:

| Needed | Doxygen's default | Why |
|---|---|---|
| `GENERATE_XML = YES` | NO | doxinc only writes XML |
| `GENERATE_HTML = NO`, `GENERATE_LATEX = NO` | YES | the same |
| `XML_PROGRAMLISTING = NO` | YES | source listings are not written |
| `PREDEFINED` names every attribute macro | not needed | the C grammar cannot parse `SDL_DECLSPEC int f(void);` otherwise |

The last row is the one that hurts. Of the three open-source header sets, SDL's own
Doxyfile needed about 25 extra `PREDEFINED` entries. libuv needed one header
excluded, because `uv/unix.h` and `uv/win.h` define the same structs.

## Doxyfile options

| Option | Status |
|---|---|
| INPUT, FILE_PATTERNS, RECURSIVE, EXCLUDE, INCLUDE_PATH, STRIP_FROM_PATH | yes; an INPUT path that does not exist is refused (stock warns) |
| PREDEFINED, MACRO_EXPANSION, EXPAND_ONLY_PREDEF | yes |
| EXTRACT_ALL, EXTRACT_STATIC, JAVADOC_AUTOBRIEF | yes, both values |
| OUTPUT_DIRECTORY, XML_OUTPUT, GENERATE_XML | yes |
| OPTIMIZE_OUTPUT_FOR_C, QUIET, PROJECT_NAME | accepted; they change nothing in this XML |
| NUM_PROC_THREADS | sets the number of threads; the output does not depend on it |
| `+=`, `\` continuation, quotes, comments | yes; a `\` that swallows the next setting is refused |
| Options for HTML, LaTeX, warnings, search and so on | accepted and ignored |
| Any other known option at Doxygen's default value | accepted |
| Any other known option at another value (ALIASES, TAGFILES, OPTIMIZE_OUTPUT_JAVA, ...) | refused |
| INPUT_FILTER, FILTER_PATTERNS, `@INCLUDE`, `$(VARIABLE)`, unknown names | refused; no command is ever run |

## C declarations

| Construct | Status |
|---|---|
| Functions, prototypes, static functions, variables, typedefs, function pointers | yes |
| Structs, unions, enums, nested and unnamed ones, bit fields, forward references | yes |
| Object-like and function-like macros, conditional code, include guards | yes |
| Same static name in two files | yes, each keeps its own id |
| Same struct defined in two input files | refused |
| Attribute macro without a PREDEFINED entry, pointer-to-array declarator, syntax error | refused |
| Comment that never closes, file that is not UTF-8 | refused (stock writes damaged output) |
| C++ | not supported |

## Comments

| Feature | Status |
|---|---|
| `/** */`, `/*! */`, `///`, `//!`, trailing `<` forms | yes |
| `@brief @param[in,out] @return @retval @note @warning @see @since @deprecated @todo @bug @code @verbatim @internal @ref @anchor` and similar | yes |
| `@file @defgroup @addtogroup @ingroup @name @{ @}`, nested groups | yes |
| Collected pages (`deprecated`, `todo`, `bug`, `test`) | yes |
| Automatic links, `#name`, `name()`, `%name`, web and mail addresses | yes |
| Markdown: emphasis, code, fenced and indented code, lists, headings, quotes, links | yes |
| Markdown tables | **differs**: kept as text, with a warning |
| Unknown commands, for example SDL's `\threadsafety` | kept as text with a warning, as stock does |
| `@fn @struct @page @mainpage @copydoc @include @snippet @if @image @dot @cite @link` and about 75 more | refused, because dropping them would lose text |
| Images, HTML lists, HTML tables | refused |

## Output that differs from stock

| What | Where seen |
|---|---|
| A comment with an unbalanced backtick: stock treats the following declarations as comment text and loses them; doxinc keeps them | libgit2: `git_odb_hashfile`, `git_tag_foreach`, `GIT_SORT_TOPOLOGICAL`; SDL_keycode.h |
| doxinc lists 9 Windows-only symbols of SDL_main.h and SDL_system.h that stock leaves out, such as `SDL_RegisterApp`. Stock forgets a header's macros the second time that header is included, if it found it by name only, without a matching INCLUDE_PATH. **To avoid it, add `INCLUDE_PATH = inc` to the Doxyfile**: on SDL both tools then list the same 4,618 symbols (without it, stock 4,609 and doxinc 4,618) | SDL |
| Markdown tables | libgit2 git_checkout, SDL_Folder |
| Paragraph breaks where two comments of one symbol are joined | SDL_test |
| `'%'` and `'%s'` in quotes: stock drops the `%` | SDL_stdinc.h |
| `[Name](Name)` links inside parentheses: stock prints the brackets | SDL |
| Location columns of some declarations | about 5% of compared facts; Breathe does not use them |
| Include graphs, `Doxyfile.xml`, syntax colours in code blocks, schema files | not written; Breathe does not use them |

Measured on the last code version, `tools/compare.py`:

| Header set | Pages identical | Symbols lost | Links broken only with doxinc | Old anchors that still work |
|---|---|---|---|---|
| c99lib fixture, warnings fatal | 6 of 6 | 0 | 0 of 291 | 98 of 98 |
| Generated, 60 headers, warnings fatal | 64 of 64 | 0 | 0 of 19,184 | 5,138 of 5,138 |
| libgit2 v2.0.0 | 51 of 57 | 0 | 0 of 9,899 | 4,084 of 4,084 |
| SDL 3.4.22 | 58 of 80 | 0 | 0 of 33,017 (5 broken in both) | 12,074 of 12,074 |

libuv (undocumented headers) was compared as XML only: the symbols are the same
except `UV_LOOP_USE_IO_URING_SQPOLL`, which stock leaves out of its index.

## Ids and bookmarks

Ids follow Doxygen's recipe, so existing URLs keep working after the swap. An id
contains a hash of the declaration. If a type or parameter list changes, the anchor
changes, and it changes to the same value with both tools. In the demo edit, 4 of
98 anchors move.

## Downstream facts that matter more than the extractor

- **Breathe 5.1.0 leaves pages out of date**, whichever tool writes the XML. It
  notes an XML file only for the first page that loads it. With ten pages on one
  header, a comment edit left 9 of them old with stock and with doxinc. The optional
  [contrib/breathe_dependencies.py](../contrib/breathe_dependencies.py) fixes it for
  both: 0 pages left old. Upstream: [#1093](https://github.com/breathe-doc/breathe/issues/1093).
- **With that extension on, every Breathe page depends on `index.xml`.** Adding,
  renaming, removing or re-typing one symbol changes that file, so Sphinx reads every
  page again. Only edits that keep all declarations, such as comments, stay local.
  Without the extension, Breathe notes `index.xml` only for the first page that loads
  it. A rename then reads fewer pages, but others that show the same header can stay
  out of date. All site timings here were taken with the extension on.
- **Deleting an XML file stops the next Sphinx build** with Breathe 5.1.0. doxinc
  leaves a small empty file in its place; `--clean` removes those.
- **Sphinx 9.2.0 reports false duplicates** when it reads a page with
  `c:namespace-push` again. This happens with stock too, so `-W` is only usable for
  clean builds of such a site.
