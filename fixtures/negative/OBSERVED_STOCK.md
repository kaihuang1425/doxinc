# What stock Doxygen 1.18.0 does with these cases

Observed on 25 Dec 2026 with the pinned Windows x64 `doxygen.exe`
(`--version`: 1.18.0, 8e760943e5d9581a444cf327f43a0b4d20d29482). Each case was
copied to a scratch directory and run there as `doxygen Doxyfile`.

`EXPECT` is not a record of stock behaviour. It proposes what a strict
replacement should do, as `reject: <reason>` (non-zero exit, nothing published)
or `warn: <reason>` (output published, message printed).

**Stock exits 0 in every case**, so the exit code tells a build nothing.

| Case | Messages | XML output |
|---|---|---|
| unterminated-comment | `warning: Reached end of file while still inside a (nested) comment` | Written. `bad_after` is missing. |
| unbalanced-brace | none | Written. `struct bad_open` and `bad_after` are both missing. |
| input-filter | none | Written, and **the filter ran**: `FILTER_RAN.marker` appears. The filter printed nothing, so `ok_add` is missing. |
| aliases | none | Written. `@success` becomes a return section, "Zero on success." |
| unknown-key | `warning: ignoring unsupported tag 'GENERATE_XLM'` | Written in full. |
| missing-input | two warnings that `include/gone` does not exist or is not readable | Written for the input that exists. |
| broken-ref | a warning for `@ref ref_gone` and one for `#ref_gone_too`; none for `ref_gone_three()` | Written. All three stay as plain text; the second keeps its `#`. |
| dangling-continuation-eof | none | Written, but `DC_ON=1` is lost, so `cond_on` is missing. |
| dangling-continuation-next-key | `error: Illegal PREDEFINED format '='`, then `warning: No output formats selected!` | **None.** The continuation swallows `GENERATE_XML = YES`. |
| non-utf8 | none | Written, but `latin1_8h.xml` declares UTF-8 and holds raw Latin-1 bytes, so XML parsers reject it. |
