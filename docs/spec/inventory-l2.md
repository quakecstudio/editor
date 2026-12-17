# L2 upstream inventory: from `progs.src` to tokens

This lists every function id's `qcc` and FTEQCC run from opening `progs.src`, or the file a module
compiles, to handing a token to the parser. It includes the C library calls whose behaviour matters
(P2-116). For each it gives:

- the Rust that models it;
- the spec statements that say what it does;
- the differential cases that prove the two agree.

It is the checklist the L2 readiness review (P2-R2) works from: no row may be unported or unproven.

The upstreams, at the commits [`../porting.md`](../porting.md#upstreams) pins:

- id's `qcc`: `qcc/qcc.c`, `qcc/cmdlib.c`, `qcc/pr_lex.c` and the entry of `qcc/pr_comp.c`
  (`PR_CompileFile`), id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`.
- FTEQCC: `engine/qclib/qccmain.c`, `qcc_cmdlib.c`, `qcc_pr_lex.c` and the entry of
  `qcc_pr_comp.c` (`QCC_PR_CompileFile`, `QCC_Include`), with `qcctui.c`'s file callbacks,
  fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`, built as `cargo xtask oracles`
  builds it and run as `fteqcc -Tid` in the directory of `progs.src`.

The parser's helpers (`PR_Expect`, `PR_Check`, `PR_ParseName`, `PR_FindType`, `PR_ParseType`,
`PR_SkipToSemicolon` and FTEQCC's `QCC_PR_CheckToken`, `QCC_PR_ParseName` and the rest) take
tokens rather than make them, and are P2-117's inventory (`inventory-l3.md`).

## How to read it

Each table row is one function. **Rust** names the item that models it. **Statements** lists
the statement IDs (or a section ID, `QC-6`, for a whole section, or a range `FTEF-14.35 to
FTEF-14.70`) of `docs/spec/` that say what it does, each cited by a test. **Differential**
names the case families of `cargo xtask oracles builtins` (`xtask/src/oracles/builtins.rs` and
`builtins/*.rs`) that compile the behaviour with the pinned compiler and compare the outcome
with this project's, or `none` and the reason. **Status** is `ported` (modelled and proven) or
`not modelled` (a deliberate divergence, whose statement gives the reason). The cross-crate test
`inventory` (`crates/qs-tests/tests/it/inventory.rs`) checks that every statement ID resolves to
an active statement, every named case family exists and no row is anything else.

## The lineage

FTEQCC's compiler descends from id's `qcc`; GMQCC was written independently. The evidence, from
the sources themselves:

- fteqw's history of `engine/qclib` starts at commit `7c00f2b1` (Spoike, 2004-08-23, "Initial
  Checkin"), which already holds `qcc_pr_lex.c`, `qcc_pr_comp.c`, `qcc_cmdlib.c` and
  `QccMain.c`. Its `QCC_PR_LexName` is id's `PR_LexName` statement for statement, renamed:
  id's `c = *pr_file_p; do { pr_token[len] = c; len++; pr_file_p++; c = *pr_file_p; } while (
  (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_' || (c >= '0' && c <= '9'));
  pr_token[len] = 0; pr_token_type = tt_name;` is the 2004 body with only white space changed.
  `QCC_PR_LexPunctuation`, `QCC_PR_SimpleGetToken` and `QCC_PR_PrintNextLine` match id's
  likewise, and `qcc_cmdlib.c` keeps id's `DefaultExtension`, `DefaultPath`, `StripFilename`,
  `StripExtension`, `ExtractFilePath`, `ExtractFileBase`, `ExtractFileExtension` and `ParseNum`
  under their own names with their bodies unchanged. Every function of id's `pr_lex.c` has a
  `QCC_`-prefixed counterpart in that commit, and id's globals keep their names and comments
  (`char *pr_line_start; // start of current source line`, `type_t type_void = {ev_void,
  &def_void};` left as the comment `// = {ev_void/*, &def_void*/};`).
- The 2004 files carry no copyright notice; fteqw's `README.md` says "FTEQW is supplied to you
  under the terms of the same license as the original Quake sources", and `engine/qclib/LICENSE`
  is the GPL-2.0 text ([`../porting.md`](../porting.md#upstreams)).
- GMQCC (graphitemaster/gmqcc, first commit `48a95ec`, Dale Weiler, 2012-04-09, "initial
  commit") is MIT-licensed (`LICENSE`: "Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler,
  Wolfgang Bumiller"), and none of its sources holds id's function or global names (`COM_Parse`,
  `PR_Lex`, `pr_file_p`, `LoadFile`, `PR_ParseDefs`) or the text "id software". It shares no
  code with id's `qcc`; this inventory has no GMQCC rows, and the GMQCC dialect reads its files
  as the FTEQCC profile does until its own profile (PRJ-5.15).

So each FTEQCC row below that pairs with an id function is the behavioural difference between
the two bodies: what the FTEQCC profile adds on top of the vanilla port, which is proven against
id's `qcc`. FTEQCC's functions with no id counterpart follow, all of whose behaviour is new, and
then id's functions FTEQCC dropped.

## The run this project models

id's `qcc` is run in the directory of `progs.src`; FTEQCC as `fteqcc -Tid` there, with a `-I`
for each of the module's include directories and a `-D` for each of its defines (FTEF-14.48,
FTEF-14.49). Each is given the module's `options` after, from `quakec.toml` and `quakec-ide build
--` (PRJ-2.18, PRJ-3.5).

## id's `qcc`

| Function | File | On the path | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- | --- |
| `main` | `qcc.c` | Opens `progs.src`, reads the output and then each listed file with `COM_Parse`, compiles them in order and stops after the first file with an error | `qc_project::build_graph` (list form) | QC-23.1, QC-23.3, QC-23.4, QC-23.5, PRJ-4.1, PRJ-4.12, QC-24.5 | `VANILLA_PROGS`, `cases` | ported |
| `LoadFile` | `cmdlib.c` | Reads a whole file and writes a NUL after it, so the text ends at its first NUL | `qc_lexer::lex_with`, `qc_project` `progs_text`, `Cursor::vanilla` | QC-1.1, QC-23.7, PRJ-4.11, PRJ-5.16 | `VANILLA_PROGS`, `cases` | ported |
| `SafeOpenRead`, `filelength`, `SafeRead`, `SafeMalloc`, `Error` | `cmdlib.c` | A file that cannot be opened is fatal, "Error opening %s: %s" | `qc_project::build_graph`, `qc_preproc::Loader` | QCD-5.2, PRJ-4.5, PRJ-6.6 | `VANILLA_PROGS` | ported |
| `COM_Parse` | `cmdlib.c` | Splits `progs.src` into words: white space is a byte `<= ' '` as a signed `char`, so 0x80 to 0xFF too; `//` comments; quoted words, which run across lines; `{ } ( ) ' :` alone | `qc_project` `com_parse_words`, `com_parse_end` | QC-23.2, QC-23.7, QC-23.8, QC-23.9, PRJ-4.11 | `VANILLA_PROGS` | ported |
| `CheckParm` | `cmdlib.c` | `-src`, `-asm`, `-copy`, `-pak`, `-bspmodels`, `-help` | `qc_project` `CompilerOptions::read` (`-src`), `qs_workbench` `build_options` `Around::parm`, `qc_codegen` `Compiled::print_function` | PRJ-2.18, QC-25.8, QC-26.6, QC-26.7 | none: the builtin differential runs no option; `-asm`'s listing is pinned against the pinned id `qcc -asm` in `qc_codegen` `tests::asm`, and the help, `-copy`, `-pak` and `-bspmodels`, which write no compiled output, in `qs_workbench` `build_options::tests` from `qcc.c` | ported |
| `PR_BeginCompilation` | `qcc.c` | Sets up the program's tables for code generation; no part in reading the files | `qc_codegen` `Program::new` | PRJ-3.5, QC-25.1 | none: it reads no file; every program `cargo xtask compiler-diff` compiles starts from these tables | ported |
| `PR_CompileFile` | `pr_comp.c` | Clears the frame macros, counts the first line, lexes the first token, then parses declarations, recovering after an error | `qc_preproc::Preprocessor`, `qc_syntax::parse_with` | QC-8.3, QC-1.2, QC-24.2, QC-24.7 | `cases` | ported |
| `PR_ClearGrabMacros` | `pr_lex.c` | Forgets every frame macro at a file's start | `qc_preproc::Preprocessor` (frame list per file) | QC-8.3 | `frame_cases` | ported |
| `PR_NewLine` | `pr_lex.c` | Counts a line at each LF | `qc_lexer::LineIndex` | QC-1.2, QC-1.5 | `line_pragma_cases` | ported |
| `PR_LexString` | `pr_lex.c` | `"..."` with `\n` and `\"`; "EOF inside quote", "newline inside quote", "Unknown escape char" | `qc_lexer` `Lexer::string` | QC-6, QCD-2.1, QCD-2.2, QCD-2.3 | `VALUES` | ported |
| `PR_LexNumber` | `pr_lex.c` | The first byte, then digits and `.`, read with `atof` | `qc_lexer` `Lexer::number` | QC-4.1, QC-4.2, QC-4.3, QC-4.4 | `VALUES` | ported |
| `PR_LexVector` | `pr_lex.c` | `'x y z'`, three numbers with white space between; "Bad vector" | `qc_lexer` `Lexer::vector` | QC-5, QCD-2.4 | `VALUES` | ported |
| `PR_LexName` | `pr_lex.c` | ASCII letters, `_` and digits | `qc_lexer` `Lexer::name` | QC-3.1 | `VALUES`, `NAME_LENGTHS` | ported |
| `PR_LexPunctuation` | `pr_lex.c` | id's `pr_punctuation` table, first match; "Unknown punctuation" | `qc_lexer` `Lexer::punctuation`, `Punct::ALL` | QC-7.1, QC-7.2, QCD-2.5 | `VALUES` | ported |
| `PR_LexWhitespace` | `pr_lex.c` | Bytes `<= ' '` as a signed `char`, so 0x80 to 0xFF too; `//` and `/* */` comments | `qc_lexer` `Lexer::skip_trivia`, `is_whitespace` | QC-1.3, QC-2 | `VALUES`, `LINES` | ported |
| `PR_FindMacro`, `PR_ParseFrame`, `PR_LexGrab`, `PR_SimpleGetToken` | `pr_lex.c` | `$frame` names and references, the ignored `$` commands, a word up to white space, `,` or `;` | `qc_lexer` `Lexer::dollar`, `qc_preproc` frame list | QC-8, QCD-2.6, QCD-2.7 | `frame_cases` | ported |
| `PR_Lex` | `pr_lex.c` | Picks the token by its first byte: `"`, `'`, a digit or `-` and a digit, a letter or `_`, `$`, else punctuation | `qc_lexer` `Lexer::run` | QC-1, QC-4.1, QC-4.2 | `VALUES` | ported |
| `PR_ParseError` | `pr_lex.c` | Prints `file:line:message` and abandons the declaration | `qc_diag::Diagnostic` | QCD-1.3, QCD-1.4, QC-24.1 | `cases` | ported |

## FTEQCC's counterparts of id's functions

| id | FTEQCC | What FTEQCC adds | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- | --- |
| `main` | `QCC_main`, `QCC_ContinueCompile` | `progs.src` loaded with `QCC_LoadFile`. A `#!` first line passed over. Source form when the first `QCC_COM_Parse` word starts with `#`. In list form, the output read with `QCC_PR_LexWhitespace` and `QCC_PR_SimpleGetToken`, each entry with `QCC_PR_LexWhitespace` (which runs directives) and `QCC_COM_Parse`, found with `QCC_FindBestInclude`. A list with no word is no error | `qc_project::build_graph`, `qc_preproc::FteFileReader::progs`, `skip_script_line` | PRJ-4.6, PRJ-4.9, PRJ-4.10, PRJ-5.13, FTEF-12.18 | `LOADED_PROGS`, `WIDE_PROGS`, `SCRIPT_PROGS`, `FTE_LIST_PROGS`, `progs_cases` | ported |
| `LoadFile` | `QCC_LoadFile`, `QCC_LoadFileHunk` | Decodes a UTF-16 or UTF-32 file after its mark, skips a UTF-8 mark, makes each NUL a space ("file contains null bytes"), writes a line feed after the text | `qc_preproc` `qcc_load_file`, `qcc_load_in_place` | FTEF-14.64, FTEF-14.56, PRJ-4.6 | `LOADED`, `wide_cases`, `LOADED_PROGS`, `WIDE_PROGS` | ported |
| `SafeOpenRead`, `filelength`, `SafeRead` | `QCC_ReadFile`, `QCC_FileSize` (`qcctui.c`) | A file that cannot be read is fatal "Couldn't open file %s" | `qc_preproc::Loader`, `qc_project::build_graph` | QCD-5.2, PRJ-4.5, PRJ-6.6 | `include_cases`, `FTE_LIST_PROGS` | ported |
| `COM_Parse` | `QCC_COM_Parse` | White space is `qcc_iswhite` (space, CR, LF, tab, VT). `/* */` comments are read. `,` is a word of its own and the end of a word, as is `"`. A quoted word takes `\"`, `\\`, `\n`, `\r` and `\t`, and ends at a NUL and at a line break after an escaped quote. A word keeps 1023 bytes | `qc_preproc::com_parse` | PRJ-4.9, FTEF-14.66, FTEF-14.70 | `FTE_LIST_PROGS`, `PRAGMAS` | ported |
| `PR_CompileFile` | `QCC_PR_CompileFile`, `QCC_Include` | `compilingfile` and `s_filen` set; frame macros kept across files and only renumbered; an `#include`d file read as a chunk of the including file, an `#includelist` entry compiled as a unit of its own | `qc_preproc::Preprocessor`, `qc_project::build_graph` | FTEF-14.74, FTEF-14.40, FTEF-14.52, FTEF-18.17, FTEF-18.29, PRJ-5.11 | `include_cases`, `INCLUDE_LISTS` | ported |
| `PR_ClearGrabMacros` | `QCC_PR_ClearGrabMacros` | `newfile` keeps the frame names and resets only the numbering | `qc_preproc` frame list | FTEF-18.16, FTEF-18.17 | `frame_cases` | ported |
| `PR_NewLine` | `QCC_PR_NewLine` | Skips spaces and tabs and runs `QCC_PR_Precompiler` at a `#`, unless in a comment | `qc_preproc` `FteReader` | FTEF-14.52, FTEF-14.45 | `place_cases`, `snippet_cases` | ported |
| `PR_LexString` | `QCC_PR_LexString`, `QCC_PR_LexEscapedCodepoint` | Joins adjacent strings. `R"`, `Q"`, `u"`, `U"`, `L"`, `u8"` prefixes. Every escape. `\s` and `\b` bronze. UTF-8 checking. "Hanging \\" before a lone CR. The `qcfuncs`, `qccx`, `utf8` and `macroinstrings` flags, the `acc` flag only from the command line. 8191 bytes at most | `qc_lexer` `fteqcc_string_bytes`, `Lexer::fte_string`, `Lexer::string_macro` | FTEF-13.7, FTEF-13.8, FTEF-13.9, FTEF-13.10, FTEF-13.11, FTEF-13.20, FTEF-13.21, FTEF-13.22, FTEF-13.25, FTEF-12.12, FTEF-12.24, FTEF-35.2, FTE-20.4, FTE-23.5 | `VALUES`, `LINES`, `BYTE_LINES`, `LENGTHS`, `FLAG_LINES`, `FLAG_BYTE_LINES` | ported |
| `PR_LexNumber` | `QCC_PR_LexNumber`, `QCC_PR_LexInteger`, `QCC_PR_LexFloat` | `0x` and octal bases, `.` fractions, type suffixes, a leading `.`; "A leading 0 is interpreted as base-8.", "numerical overflow", "bad suffix on number"; the `assumeint`, `ILP32` and `qccx` flags; `assumedouble`'s type, the compiler's | `qc_lexer` `Lexer::fteqcc_number`, `integer_suffix` | FTEF-3.1, FTEF-3.2, FTEF-3.3, FTEF-13.5, FTEF-13.6, FTEF-13.17, FTEF-13.19, FTEF-12.12, FTEF-12.24, FTE-20.1, FTE-20.2, FTE-23.2 | `VALUES`, `LINES`, `NUMBERS`, `FLAG_LINES` | ported |
| `PR_LexVector` | `QCC_PR_LexVector` | Character constants, two-component vectors, `QCC_PR_LexFloat` components, the `qccx` character constants | `qc_lexer` `Lexer::vector`, `Lexer::character` | FTEF-13.3, FTEF-13.6, FTEF-13.27, FTEF-13.14, FTEF-13.23, FTEF-12.12 | `VALUES`, `CHARACTER_ESCAPES`, `FLAG_LINES` | ported |
| `PR_LexName` | `QCC_PR_LexName` | A byte of 0x80 or more starts and continues a name, read as UTF-8 by `utf8_check`; an invalid sequence is "Invalid UTF-8 code sequence" | `qc_lexer` `Lexer::fte_name` | FTEF-13.16, QCD-2.9 | `LINES`, `BYTE_LINES` | ported |
| `PR_LexPunctuation` | `QCC_PR_LexPunctuation` | FTEQCC's longer table and its remapping (`->` to `.`, `(+)` to `|=`, `(-)` to `&~=`); `\` and a line break join lines; `**` under the `ssp` flag; "Unknown punctuation: '\x%x'" | `qc_lexer` `Lexer::punctuation`, `Punct::FTEQCC_TABLE` | FTEF-13.1, FTEF-13.2, FTEF-13.15, FTEF-13.24, FTEF-14.53, FTEF-12.12, FTE-5, FTE-6, FTE-7, FTE-8, FTE-19 | `VALUES`, `JOINED`, `LINES`, `FLAG_LINES` | ported |
| `PR_LexWhitespace` | `QCC_PR_LexWhitespace`, `QCC_PR_LexComment` | White space is `qcc_iswhite` only, so a control byte or a byte of 0x80 or more is no white space; a lone CR ends a line; each line ending runs `QCC_PR_NewLine`; "EOF inside comment", "\"/*\" inside comment" | `qc_lexer` `Lexer::skip_trivia`, `qc_preproc` `fte_whitespace`, `whitespace` | FTEF-13.15, FTEF-13.18, FTEF-14.45, FTEF-14.52, FTEF-14.67, QCD-7.55 | `LINES`, `place_cases`, `word_bound_cases` | ported |
| `PR_FindMacro`, `PR_ParseFrame`, `PR_LexGrab`, `PR_SimpleGetToken` | `QCC_PR_FindMacro`, `QCC_PR_ParseFrame`, `QCC_PR_LexGrab`, `QCC_PR_LexMacroName`, `QCC_PR_MacroFrame`, `QCC_PR_ExpandMacro`, `QCC_PR_SimpleGetToken` | `$framesave`, `$flush`, `$frame_reset`, `$framevalue`, `$framerestore`, `$modelname`; case-insensitive and stale lookups; names up to 63 bytes and 8192 macros; a word of at most 1023 bytes ("token exceeds 1023 chars") | `qc_lexer` `Lexer::dollar`, `macro_name`, `qc_preproc` frame list, `simple_get_token` | FTEF-18.13, FTEF-18.14, FTEF-18.16, FTEF-18.21, FTEF-18.29, FTEF-18.30, FTEF-14.66 | `frame_cases`, `FRAME_VALUES`, `FRAME_USES`, `word_bound_cases` | ported |
| `PR_Lex` | `QCC_PR_Lex` | Macros expanded at each name and after `#` (`QCC_PR_CheckCompConst`), only after `#` under `hashonly`; `%5` under `qccx`; a string's prefixes; chunks ended with `QCC_PR_UnInclude`; each token read with the flags of its moment | `qc_preproc::Preprocessor`, `Lexing`, `qc_lexer` `Lexer::run` | FTEF-14.13, FTE-23.10, FTEF-14.17, FTEF-12.12, FTEF-12.13 | `cases`, `FLAG_LINES` | ported |
| `PR_ParseError` | `QCC_PR_ParseError`, `QCC_PR_ParseWarning`, `QCC_PR_Warning`, `QCC_PR_PrintWarning`, `QCC_Error` | Warnings, each ignored, warned or an error as `qccwarningaction` and `#pragma warning` set it; an `ERR_` code given to `QCC_PR_ParseWarning` is an error; `QCC_Error` ends the compile | `qc_diag::Diagnostic`, `qc_preproc::WarningSettings` | QCD-8.14, QCD-8.17, FTEF-14.46, FTEF-14.63, FTE-16 | `evil_cases`, `EVIL_SETTINGS`, `FLAG_LINES` | ported |

## FTEQCC's functions with no id counterpart

P2-116 names `QCC_PR_ConditionCompilation` and `QCC_PR_LexOctal` among these. At the pinned
commit neither is on the path: the first is only a commented-out call in `QCC_PR_Precompiler`'s
`#undef` case (`//		QCC_PR_ConditionCompilation();`), and `engine/qclib` holds no function
of the second name; C's octal escapes are `QCC_PR_LexEscapedCodepoint`'s, without `qcfuncs`
(FTEF-12.12).

| Function | File | Behaviour | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- | --- |
| `QCC_SanitizeCharSet`, `decodeUTF`, `utf8_check` | `qcc_cmdlib.c` | Byte order marks and wide encodings; UTF-8 sequences | `qc_preproc` `decode_utf`, `qc_lexer` `utf8_check` | FTEF-14.64, FTEF-13.8, FTEF-13.14 | `wide_cases`, `WIDE_PROGS` | ported |
| `QCC_COM_Parse2` | `qcc_cmdlib.c` | A macro body's tokens for `#param` and argument copying | `qc_preproc` `parse2` | FTEF-14.20, FTEF-14.25, QC-9.16 | `parse2_uses` | ported |
| `QCC_SetDefaultProperties`, `QCC_PR_CommandLinePrecompilerOptions`, `QCC_PR_CloseProcessor` | `qccmain.c`, `qcc_pr_lex.c` | `FTEQCC` and `__FTEQCC__` defined; `-I` and `-D`; warning settings; flags and keywords at their defaults, then the command line's `-W`, `-F`, `-K`, `-std=` and `-T`, and a Hexen II target's keywords | `qc_preproc` `fte_default_properties`, `FlagSettings`, `CommandLine` | FTEF-14.48, FTEF-14.49, FTEF-12.11, FTEF-14.72, FTEF-20.3, PRJ-3.5, FTEF-14.89 | `DIR_PROJECTS`, `KEYWORD_OPTIONS` | ported |
| `QCC_PR_AddIncludePath` | `qcc_pr_lex.c` | A `/` added; at most 8 directories ("Too many include dirs"); 2048 bytes ("Include path too long."); an empty name `.`; one already listed kept once | `qc_preproc` `add_include_dir` | FTEF-14.70, FTEF-14.49, FTEF-14.91 | `DIR_PROJECTS`, `word_bound_cases` | ported |
| `QCC_JoinPaths`, `QCC_FindBestInclude` | `qcc_pr_lex.c` | Joined after the last `/` or `\` of the file being compiled, then each include directory; none is fatal; `#pragma once` marks compared by name; the name joined is the file's name, opened in the directory FTEQCC runs in | `qc_preproc` `join_paths`, `include_candidates`, `include_dir_name`, `Preprocessor::with_working_dir`; `qc_project::GraphFile::name`; `qc_sema::ModuleInput::names` | FTEF-14.40, FTEF-14.74, FTEF-14.75, PRJ-5.11, PRJ-6.7, PRJ-6.8 | `include_cases`, `NAMED_PROJECTS` | ported |
| `QCC_PR_IncludeChunkEx`, `QCC_PR_IncludeChunk`, `QCC_PR_UnInclude` | `qcc_pr_lex.c` | A macro's expansion and an included file read as chunks, with `s_filen` and the line restored after | `qc_preproc` chunks | FTEF-14.16, FTEF-14.17, FTEF-14.43 | `macro_text_cases` | ported |
| `QCC_PR_Precompiler` | `qcc_pr_lex.c` | Every directive and pragma, its `msg[1024]` among them | `qc_preproc` `fte_directive`, `fte_pragma` | FTEF-12, FTEF-14.35 to FTEF-14.70, FTEF-14.52 | `NAME_FORMS`, `SNIPPETS`, `PRAGMAS`, `pragma_cases`, `word_bound_cases` | ported |
| `ParsePrecompilerIf` | `qcc_pr_lex.c` | `#if` and `#elif` expressions | `qc_preproc::cond` `fte_eval` | FTEF-14.33, FTEF-14.12, FTEF-14.55, FTEF-14.66 | `CONDITIONALS`, `word_bound_cases` | ported |
| `QCC_PR_SkipToEndOfLine` | `qcc_pr_lex.c` | A directive's line end, with `errorifnonwhite` | `qc_preproc` `skip_to_end_of_line` | FTEF-14.35 | `LINE_DIRECTIVES`, `line_end_cases` | ported |
| `QCC_PR_FalsePreProcessorIf` | `qcc_pr_lex.c` | Skipping a side | `qc_preproc` `false_side` | FTEF-14.37, FTEF-14.1 | `CONDITIONALS` | ported |
| `QCC_PR_SimpleGetString` | `qcc_pr_lex.c` | `#output`, `#merge` and `#datafile` strings; "new line inside string" and "token exceeds 1023 chars" | `qc_preproc` `simple_get_string` | FTEF-14.39, FTEF-14.66 | `NAME_FORMS`, `word_bound_cases` | ported |
| `QCC_PR_DefineName`, `QCC_PR_UndefineName`, `QCC_PR_PreProcessor_Define` | `qcc_pr_lex.c` | `#define`, `#append`, `#undef`, `-D`; their errors and warnings | `qc_preproc` `fte_define`, `read_define`, `read_params` | FTEF-14.5, FTEF-14.23, FTEF-14.24, FTEF-14.57, FTEF-14.58, FTEF-14.42, FTEF-14.90, FTEF-14.66 | `name_length_cases`, `OTHER_MACROS`, `word_bound_cases` | ported |
| `QCC_PR_CheckCompConst`, `QCC_PR_ExpandPreProcessorMacro`, `QCC_PR_ExpandStrCat`, `QCC_PR_ExpandStrCatMarkup`, `QCC_PR_CheckCompConstDefined`, `QCC_PR_CheckCompConstString` | `qcc_pr_lex.c` | Macro uses, arguments, `#param`, `##`, `__VA_ARGS__`, `__VA_COUNT__`, nesting of 8; the `hashonly` and `macroinstrings` flags | `qc_preproc` `fte_try_expand`, `fte_scan_arguments`, `qc_lexer` `Lexer::string_macro` | FTEF-14.9, FTEF-14.13, FTEF-14.14, FTEF-14.16, FTEF-14.17, FTEF-14.20, FTEF-14.22, FTEF-14.25, FTEF-14.26, FTEF-14.28, FTEF-14.29, FTEF-14.31, FTEF-12.12, FTEF-12.13 | `MACRO_BODIES`, `argument_uses`, `variadic_uses`, `body_uses`, `parameter_uses`, `FLAG_LINES` | ported |
| `QCC_PR_CheckBuiltinCompConst`, `QCC_CurrentTime`, `QCC_PR_PopenMacro` | `qcc_pr_lex.c` | `__FILE__`, `__LINE__`, `__LINESTR__`, `__FUNC__`, `__NULL__`, `__TIME__`, `__DATE__`, `__RAND__`, `__QCCVER__`; the `__GIT...__` constants, which the pinned build does not compile | `qc_preproc` `fte_builtin`, `builtin_text`, `BuildEnv::builtin_text`, `popen_text` | FTEF-14.82 to FTEF-14.87, FTEF-14.27, FTEF-14.74 | `line_uses`, `file_sources` | ported |
| `QCC_PR_LexComment` | `qcc_pr_lex.c` | Comments before a token kept for documentation; reads white space as `QCC_PR_LexWhitespace` | `qc_lexer` `Lexer::skip_trivia` | FTEF-14.45, FTEF-13.18 | `place_cases`, `LINES` | ported |
| `QCC_RegisterSourceFile` | `qccmain.c` | `#pragma sourcefile` and `-srcfile` programs, each once | `qc_project` `sourcefiles` | FTEF-12.3, PRJ-5.7 | none: the graph's unit tests hold it, as FTEQCC compiles the registered programs one after another | ported |
| `StartNewStyleCompile`, `new_QCC_ContinueCompile` | `qccmain.c` | The source form: `progs.src` read as QuakeC from its first line | `qc_preproc::Preprocessor`, `qc_project`, `qc_syntax::parse_module_source` | PRJ-4.4, PRJ-4.10, PRJ-5.13 | `progs_cases` | ported |
| `QCC_GenerateRelativePath` | `qccmain.c` | A list's output name joined to `progs.src`'s directory | `qc_project` `declared_output` | PRJ-4.12, PRJ-3.7 | none: the declared output changes nothing the graph reads (PRJ-3.7) | ported |
| `QCC_FindQCFiles` | `qccmain.c` | `-Facc` with no `progs.src`: every `.qc` in the directory | `qc_project` `MissingSource::QcFiles` | PRJ-4.16 | none: the pinned FTEQCC lists the files only on Windows, and the oracles run on Linux, where it prints "-Facc is not supported on this platform"; `qc_project` `tests::manifest` pins the Windows order | ported |
| `QCC_ImportProgs`, `QCC_AddFile` | `qccmain.c`, `qcc_cmdlib.c` | `#merge` and `#datafile` read a file into the build: the merged progs's tables and definitions, a data file's bytes, and the zip `WriteSourceFiles` writes after the progs | `qc_preproc` `BuildFile::merged_progs`, `FileRules::open_whole`; `qc_project` `FileGraph::build_files`; `qc_sema` `MergedProgs::of`, `Resolver::run_merge`, `Resolver::claim_merged`; `qc_codegen` `Program::merge`, `Program::claim`, `Embedded::append_to` | FTEF-14.39, FTEF-14.93 to FTEF-14.95 | `SNIPPETS`, `word_bound_cases`: a missing file. Refused by both. A progs merged and a data file embedded have no family, as the builtin differential's cases hold no other file, and the compiler's merge tests hold the pinned FTEQCC's message for each case | ported |
| `QCC_WarningForName`, `QCC_NameForWarning` | `qccmain.c` | Warning names (`F303`, `Q120`, `octal`) for `#pragma warning` | `qc_preproc::FteWarning` | FTEF-14.63, FTEF-14.46 | `EVIL_SETTINGS` | ported |
| `QCC_PR_CheckCompConst`, `QCC_PR_DefineName`, `QCC_PR_UndefineName`, `Hash_GetInsensitive` (`pHash_Get`), `Hash_Remove` | `qcc_pr_lex.c`, `hash.c`, `qccmain.c` | The macro table searched in any case under `-Fcaseinsens`; `#undef` removing only the spelling it names | `qc_preproc` `MacroTable` | FTEF-14.73 | `macro_table_programs` | ported |
| `QC_strcasecmp`, `QC_strlcpy`, `QC_strlcat`, `QC_strnlcpy`, `Q_strlcpy` | `qcc_cmdlib.c`, `qcc_pr_lex.c` | ASCII case-insensitive pragma names; truncation of copies | `qc_preproc` pragma matching | FTEF-14.43 | `PRAGMAS` | ported |

## id's functions FTEQCC dropped or replaced

| id | Replaced by | Status |
| --- | --- | --- |
| `PR_PrintNextLine` | Nothing: id calls it only from a commented-out `pr_dumpasm` line in `PR_NewLine` (`// if (pr_dumpasm) PR_PrintNextLine ();`). The pinned FTEQCC has dropped `QCC_PR_PrintNextLine`, its first commit's copy, and keeps the call commented out in `QCC_PR_NewLine` (`qcc_pr_lex.c`). Neither prints a source line as it reads. The lexer prints none | ported |
| `PR_LexWhitespace` before each token | `QCC_PR_LexComment`, which reads comments for documentation and then calls `QCC_PR_LexWhitespace` | ported |
| `CheckParm` | `QCC_CheckParm` and `QCC_ReadParm` (PRJ-2.18, FTEF-14.89) | ported |

## The keywords

FTEQCC's keyword flags (FTEF-20): every `keyword_*` row of `compiler_flag[]`, its default, the
functions that read it, and the places that set the flags. The keyword family of the builtin
differential (`xtask/src/oracles/builtins/keywords.rs`) turns each one on and off. So a word is read
as a keyword in one program and as a name in another. The unit tests in
`crates/qc-syntax/src/tests/keywords.rs`, `crates/qc-preproc/src/fte_keywords/tests.rs` and the
tests in `crates/qc-sema/src/tests/`, a module per spec section, cite each statement.

| Flag or word | Default | Where FTEQCC reads it | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- | --- |
| `keyword_asm` | on | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_statement`, `Parser::asm_stmt`, `Parser::define`, `Resolver::push_def` | FTEF-20.5, FTEF-20.4, QCD-6.11 | `KEYWORD_PROGRAMS` | ported |
| `keyword_break` | on | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_statement`, `Parser::define`, `Resolver::push_def` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS`, `KEYWORD_WARNINGS` | ported |
| `keyword_case` | on | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::at_case_label`, `Parser::define` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS`, `KEYWORD_WARNINGS` | ported |
| `keyword_class` | on | `QCC_PR_ParseType` (with `qcfuncs`), `QCC_PR_ParseStatement` (`STRCMP`), `QCC_PR_ParseRefValue` | `qc_syntax` `Parser::at_class`, `Parser::starts_local_statement`, `Resolver::resolve_value` | FTEF-20.8, FTEF-20.14, FTEF-20.11 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_accessor` | on | `QCC_PR_ParseType` | `qc_syntax` `Parser::source_file`, `Parser::reserved` | FTEF-20.8 | `KEYWORD_PROGRAMS` | ported |
| `keyword_const` | on | `QCC_PR_ParseType`, `QCC_PR_ParseDefs`, `QCC_PR_ParseStatement` (`STRCMP`), `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_type`, `Parser::decl_qualifier`, `Parser::fte_looks_like_local`, `Parser::define` | FTEF-20.8, FTEF-20.7, FTEF-20.14, FTEF-20.4 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_continue` | on | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_statement`, `Parser::define` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_default` | on | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::at_case_label`, `Parser::define` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_entity` | on | `QCC_PR_ParseStatement` (`STRCMP`), `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_looks_like_local`, `Parser::define` | FTEF-20.14, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_enum` | on | `QCC_PR_ParseType`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::at_enum_keyword`, `Parser::starts_local_statement` | FTEF-20.8, FTEF-20.14, FTEF-20.12 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_enumflags` | on | `QCC_PR_ParseType` | `qc_syntax` `Parser::at_enum_keyword`, `lower::lower_enum` | FTEF-20.8 | `KEYWORD_PROGRAMS` | ported |
| `keyword_extern` | on | `QCC_PR_ParseDefs`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::decl_qualifier`, `Parser::fte_looks_like_local` | FTEF-20.7, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_float` | on | `QCC_PR_ParseType` (the C words), `QCC_PR_ParseStatement` (`STRCMP`), `QCC_PR_DummyDef` | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local`, `Parser::define` | FTEF-20.9, FTEF-20.14, FTEF-20.4 | `KEYWORD_PROGRAMS`, `KEYWORD_WARNINGS`, `KEYWORD_OPTIONS` | ported |
| `keyword_for` | on | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_statement`, `Parser::define`, `Resolver::push_def` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS`, `KEYWORD_WARNINGS`, `KEYWORD_OPTIONS` | ported |
| `keyword_goto` | on | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_statement`, `Parser::define` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_int` | on | `QCC_PR_ParseType` (the C words, `_Bool`), `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.14 | `KEYWORD_OPTIONS` | ported |
| `keyword_integer` | on | `QCC_PR_ParseType` (the C words), `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_double` | off | `QCC_PR_ParseType` (the C words), `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_long` | off | `QCC_PR_ParseType` (the C words), `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.14 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_short` | off | `QCC_PR_ParseType` (the C words), `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_char` | off | `QCC_PR_ParseType` (the C words), `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_signed` | off | `QCC_PR_ParseType` (the C words), `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_unsigned` | on | `QCC_PR_ParseType` (the C words), `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_register` | off | `QCC_PR_ParseType` (a leading word), `QCC_PR_ParseDefs`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `c_scalar::CWord::of`, `CWords::read`, `Parser::decl_qualifier`, `Parser::fte_looks_like_local` | FTEF-20.9, FTEF-20.7, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_volatile` | off | `QCC_PR_ParseType`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::at_volatile`, `Parser::fte_looks_like_local` | FTEF-20.8, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_noref` | on | `QCC_PR_ParseDefs`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::decl_qualifier`, `Parser::fte_looks_like_local` | FTEF-20.7, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_unused` | off | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_used` | off | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_local` | on | `QCC_PR_ParseStatement`, `QCC_PR_ParseAsm`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_statement`, `Parser::asm_instruction`, `Parser::define` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_static` | on | `QCC_PR_ParseDefs`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::decl_qualifier`, `Parser::fte_looks_like_local` | FTEF-20.7, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_nonstatic` | on | `QCC_PR_ParseDefs` (outside a function) | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_ignore` | off | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_auto` | off | `QCC_PR_ParseDefs`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::decl_qualifier`, `Parser::fte_looks_like_local` | FTEF-20.7, FTEF-20.14 | none: a definition `auto` makes needs `memalloc` or `OP_PUSH`, code generation's; the unit tests read it | ported |
| `keyword_nosave` | on | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_inline` | on | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_strip` | on | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_shared` | on | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_state` | off | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::state_stmt`, `Parser::define` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS`, `KEYWORD_WARNINGS`, `KEYWORD_OPTIONS` | ported |
| `keyword_optional` | on | `QCC_PR_ParseFunctionType` | `qc_syntax` `Parser::param_qualifier` | FTEF-20.10 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_inout` | off | `QCC_PR_ParseFunctionType` (`inout`, `out`, `in`) | `qc_syntax` `Parser::param_qualifier` | FTEF-20.10 | `KEYWORD_PROGRAMS` | ported |
| `keyword_string` | on | `QCC_PR_ParseStatement` (`STRCMP`), `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_looks_like_local`, `Parser::define` | FTEF-20.14, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_struct` | on | `QCC_PR_ParseType`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::at_struct_keyword`, `Parser::starts_local_statement` | FTEF-20.8, FTEF-20.14, FTEF-20.12 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_switch` | on | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_statement`, `Parser::define` | FTEF-20.5, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_thinktime` | off | `QCC_PR_ParseStatement`, `QCC_PR_DummyDef`, `QCC_SetDefaultProperties` | `qc_syntax` `Parser::thinktime_stmt`, `Parser::define`, `CommandLine::flags` | FTEF-20.5, FTEF-20.4, FTEF-20.3 | `KEYWORD_PROGRAMS`, `KEYWORD_WARNINGS`, `KEYWORD_OPTIONS` | ported |
| `keyword_until` | off | `QCC_PR_ParseStatement`, `QCC_SetDefaultProperties` | `qc_syntax` `Parser::at_until`, `CommandLine::flags` | FTEF-20.5, FTEF-18.31, FTEF-20.3 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_loop` | off | `QCC_PR_ParseStatement`, `QCC_SetDefaultProperties` | `qc_syntax` `Parser::loop_stmt`, `CommandLine::flags` | FTEF-20.5, FTEF-20.3 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_typedef` | on | `QCC_PR_ParseDefs`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::source_file`, `Parser::fte_statement` | FTEF-20.7, FTEF-20.14 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `keyword_union` | on | `QCC_PR_ParseType`, `QCC_PR_ParseStatement` (`STRCMP`) | `qc_syntax` `Parser::at_struct_keyword`, `Parser::starts_local_statement` | FTEF-20.8, FTEF-20.14 | `KEYWORD_PROGRAMS` | ported |
| `keyword_var` | on | `QCC_PR_ParseDefs`, `QCC_PR_ParseStatement` (`STRCMP`), `QCC_PR_DummyDef` | `qc_syntax` `Parser::decl_qualifier`, `Parser::fte_looks_like_local`, `Parser::define` | FTEF-20.7, FTEF-20.14, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_vector` | on | `QCC_PR_ParseStatement` (`STRCMP`), `QCC_PR_DummyDef` | `qc_syntax` `Parser::fte_looks_like_local`, `Parser::define` | FTEF-20.14, FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `keyword_wrap` | on | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_weak` | on | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_accumulate` | off | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| `keyword_using` | off | `QCC_PR_ParseStatement` (`QCC_PR_ParseStatement_Using`) | `qc_syntax` `Parser::using_stmt`, `Resolver::declare_alias` | FTEF-20.5, QCD-4.13 | `KEYWORD_PROGRAMS` | ported |
| `return`, `if`, `else`, `while`, `do`, `not` | always (`#define`d 1) | `QCC_PR_ParseStatement` | `qc_syntax` `Parser::fte_statement`, `Parser::if_stmt` | FTEF-20.2, FTEF-20.5 | `KEYWORD_PROGRAMS` | ported |
| `_Bool`, `sizeof`, `_length` | always (`QCC_PR_CheckKeyword(true, ...)`) | `QCC_PR_ParseType`, `QCC_PR_RefTerm` | `qc_syntax` `c_scalar::CWord::of`, `Parser::term` | FTEF-20.2, FTEF-20.9 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `deprecated` | never (`QCC_PR_CheckKeyword(false, ...)`) | `QCC_PR_ParseDefs` | `qc_syntax` `Parser::decl_qualifier` | FTEF-20.2, FTEF-20.7 | `KEYWORD_PROGRAMS` | ported |
| a class's member words | always (`QCC_PR_CheckKeyword(1, ...)`) | `QCC_PR_ParseEntClass` | `qc_syntax` `Parser::class_member`, `Parser::member_qualifier` | FTEF-20.11 | `KEYWORD_PROGRAMS`, `KEYWORD_OPTIONS` | ported |
| `get`, `set`, `inline` of an accessor, an enum's `class` | `QCC_PR_CheckName` | `QCC_PR_ParseType`, `QCC_PR_ParseEnum` | `qc_syntax` `Parser::names`, `Parser::accessor_member` | FTEF-20.2 | `KEYWORD_OPTIONS` | ported |
| `keywords_coexist` (`kce`) | on | `QCC_PR_DummyDef` | `qc_preproc` `Keywords::after_definition`, `qc_syntax` `Parser::define` | FTEF-20.4, QCD-7.67 | `KEYWORD_PROGRAMS`, `KEYWORD_WARNINGS`, `KEYWORD_OPTIONS` | ported |
| `flag_caseinsensitive` (`caseinsens`) | off | `QCC_PR_CheckKeyword`, `QCC_PR_CheckName` | `qc_preproc` `Keywords::checks`, `Keywords::names` | FTEF-20.2 | `KEYWORD_OPTIONS` | ported |
| the reacc keywords (`flag_acc`) | off | `QCC_PR_ParseDefs`, `QCC_PR_ParseImmediateStatements`, `QCC_PR_ParseStatement` | `qc_syntax` `Parser::reacc_word`, `Parser::acc_at` | FTEF-35.1, FTEF-35.8, FTEF-35.9 | none: the differentials compile under `-Tid`; pinned against the pinned FTEQCC under `-Facc` in `qc_codegen` `tests::reacc` and `qc_syntax` `tests::keywords` | ported |

| Where FTEQCC sets them | File | Behaviour | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- | --- |
| `compiler_flag[]` | `qccmain.c` | Each keyword's `FLAG_ASDEFAULT` | `qc_preproc` `Keywords::default`, `FlagSettings::keywords` | FTEF-20.17 | `KEYWORD_PROGRAMS` | ported |
| `QCC_PR_Precompiler` (`keyword`, `flag`) | `qcc_pr_lex.c` | The keywords a pragma names, from the token after it | `qc_preproc` `KeywordEdit::of_flags`, `FileOutput::keywords`; `qc_syntax` `Parser::sync_keywords` | FTEF-20.17, FTEF-12.11 | `KEYWORD_PROGRAMS` | ported |
| `QCC_PR_CommandLinePrecompilerOptions` (`-K`, `-F`, `-std=`) | `qccmain.c` | The command line's keywords, in order | `qc_preproc` `CommandLine::flags` | FTEF-14.72, FTEF-20.17 | `KEYWORD_OPTIONS` | ported |
| `QCC_SetDefaultProperties` (a Hexen II target) | `qccmain.c` | `thinktime`, `until` and `loop` on | `qc_preproc` `CommandLine::flags`, `CommandLine::target` | FTEF-20.3, FTEF-14.72 | `KEYWORD_OPTIONS` | ported |
| `QCC_OPCodeSetTargetName` (`#pragma TARGET`, `-T`) | `qcc_pr_comp.c` | The target `QCC_PR_DummyDef` reads for `float` | `qc_preproc` `KeywordEdit::hexen2_target`, `fte_pragma::target_named` | FTEF-20.4, FTEF-12.11 | `KEYWORD_WARNINGS`, `KEYWORD_OPTIONS` | ported |
| `QCC_PR_DummyDef` (`KEYWORD`) | `qcc_pr_comp.c` | A definition named as a keyword turns it off with `kce` off, and warns | `qc_preproc` `Keywords::named_definition`; `qc_syntax` `Parser::define`; `qc_sema` `Resolver::push_def` | FTEF-20.4, QCD-7.67 | `KEYWORD_PROGRAMS`, `KEYWORD_WARNINGS`, `KEYWORD_OPTIONS` | ported |
| `QCC_ImportProgs` (`#merge`) | `qccmain.c` | `wrap` and `weak` on | `qc_preproc` `fte_directive` (`Directive::Merge`), `KeywordEdit::of_flags` | FTEF-14.93, FTEF-20.17 | none: the builtin differential's cases hold no progs to merge; `qc_preproc`'s `merge_turns_wrap_and_weak_on` pins it | ported |

## Where the flags change

These are every place the pinned FTEQCC changes, between two tokens of a file, a flag or a default
that the lexer, the parser or the definitions read (FTEF-21). Then comes each flag a pragma may set
mid-compile, with the functions on the path that read it. The keyword flags, which the same pragmas
set, are the table above. The flag family of the builtin differential
(`xtask/src/oracles/builtins/flags.rs`) changes each flag the path reads and compares the outcome
with the pinned FTEQCC's. The unit tests in `crates/qc-preproc/src/compiler_flags/tests.rs`,
`crates/qc-syntax/src/flags/tests.rs`, `crates/qc-syntax/src/tests/flags.rs` and the tests in
`crates/qc-sema/src/tests/`, a module per spec section, cite each statement.

| Where FTEQCC changes them | File | What changes | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- | --- |
| `QCC_PR_Precompiler` (`flag`, `keyword`) | `qcc_pr_lex.c` | The flags it names, from the token after it, and the priorities when it names `cpriority` (`QCC_PrioritiseOpcodes`) | `qc_preproc` `FlagSettings::apply_pragma`, `FlagEdit::of_flags`, `CompilerFlags`; `qc_syntax` `flags::marks` | FTEF-12.11, FTEF-12.12, FTEF-21.1, FTEF-21.4 | `FLAG_PROGRAMS`, `FLAG_WARNINGS`, `FLAG_LINES` | ported |
| `QCC_PR_Precompiler` (`noref`, `nosave`, `defaultstatic`) | `qcc_pr_lex.c` | The defaults `QCC_PR_ParseDefs` starts each definition with | `qc_preproc` `FlagEdit::of_default`, `PragmaDefault`; `qc_sema` `RawDecl::is_static`, `RawDecl::is_noref`, `typedef_diagnostics` | FTEF-12.6, FTEF-21.14 | `FLAG_PROGRAMS` | ported |
| `QCC_PR_Precompiler` (`warning`) | `qcc_pr_lex.c` | The warning settings | `qc_preproc::WarningSettings` | FTEF-14.63, FTEF-19.22 | `EVIL_SETTINGS` | ported |
| `QCC_PR_Precompiler` (`TARGET`), `QCC_OPCodeSetTarget` | `qcc_pr_lex.c`, `qcc_pr_comp.c` | The target, which `QCC_PR_DummyDef` reads for `float` | `qc_preproc` `KeywordEdit::hexen2_target` | FTEF-20.4, FTEF-12.11 | `KEYWORD_WARNINGS` | ported |
| `QCC_OPCodeSetTarget` (`flag_undefwordsize`), from `#pragma TARGET` and `-T` | `qcc_pr_comp.c`, `qcc_pr_lex.c`, `qccmain.c` | `flag_undefwordsize`, on for the DarkPlaces target only, which the casts read | `qc_preproc` `TargetFormat::undefined_word_size`, the `TARGET` pragma's `FlagEdit`, `CommandLine::flags` | FTEF-22.4 | the cast family (`CAST_PROGRAMS`, `CAST_OPTIONS`) | ported |
| `QCC_OPCodeSetTarget` (`flag_pointerrelocs`) | `qcc_pr_comp.c` | A flag only an initialiser that takes an address reads | `qc_sema` `check::pointer`; `qc_codegen` the address relocations | FTEF-21.36 | none: the builtin differential compares definitions and problems, not code; pinned against the pinned FTEQCC's output in `qc_codegen` `tests::flags` and `qc_sema` `tests::flags` | ported |
| `QCC_PR_Precompiler` (`optimise`, `opcode`) | `qcc_pr_lex.c` | The optimisations and the opcodes, which only the output reads; their warnings | `qc_preproc` `optimise_warnings`, `opcode_warnings` | FTEF-12.11, FTEF-21.42 | `PRAGMAS` | ported |
| `QCC_PR_ParseDefs` (the `extern` string branch) | `qcc_pr_comp.c` | `qcfuncs`, `cpriority`, `assumeint`, `assumedouble`, `assumevar` and `subscope` are saved, set for `"C"` or `"QC"`, and restored after the token that follows the block. Also: the string `strcasecmp` compares, up to its first NUL and as the lexer joined it; the `;`s and the definition each call reads; the call's recursion | `qc_syntax` `Parser::extern_block`, `Parser::defs_start`, `flags::Linkage`, `flags::marks`, `Parser::relexed`; `qc_sema` the `Rendered` marks and `seams`, `Db::analyze_module` | FTEF-21.1, FTEF-21.17, FTEF-21.3, FTEF-18.32 | `FLAG_PROGRAMS`, `FLAG_WARNINGS`, `extern_programs`, `macro_programs`, `qccx_programs` | ported |
| `QCC_PR_BeginCompilation` (`QCC_PrioritiseOpcodes`) | `qccmain.c` | The priorities, once the command line is read | `qc_preproc` `FlagSettings::prioritise` (`Preprocessor::with_command_line`) | FTEF-21.4 | `FLAG_OPTIONS` | ported |
| `QCC_SetDefaultProperties` | `qccmain.c` | Before the second autoprototyping pass, `defaultstatic` off; the flags and the priorities kept | `qc_preproc` `Preprocessor::fte_default_properties` | FTEF-21.14, FTEF-21.4, FTEF-12.11 | none: the second pass is the unit tests', as no case asks for autoprototyping and sets these | ported |
| `QCC_PR_DummyDef` (`KEYWORD`) | `qcc_pr_comp.c` | A keyword a definition is named as, with `kce` off | the keyword table above | FTEF-20.4 | `KEYWORD_PROGRAMS` | ported |
| `QCC_ImportProgs` (`#merge`) | `qccmain.c` | `wrap` and `weak` on | `qc_preproc` `fte_directive` (`Directive::Merge`), `KeywordEdit::of_flags` | FTEF-14.93, FTEF-20.17 | none: the builtin differential's cases hold no progs to merge; `qc_preproc`'s `merge_turns_wrap_and_weak_on` pins it | ported |
| `QCC_LoadFromArray` (`opt_assignments`) | `qcc_pr_comp.c` | An optimisation, off around a call it writes | `qc_codegen` `compile::arrays` | FTEF-31.36 | none: the builtin differential compares definitions and problems, not code; pinned against the pinned FTEQCC's output in `qc_codegen` `tests::fteqcc` | ported |

| Flag | Where the path reads it | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- |
| `qcfuncs` | `QCC_PR_LexEscapedCodepoint`; `QCC_PR_ParseType` (`(`, `class`), `QCC_PR_ParseDefs` (`ignoreptr`, `extern`, a function in a body), `QCC_PR_ParseFunctionType` (`()`, a first parameter, arrays), `QCC_PR_ParseEntClass`, `QCC_PR_ParseStruct` | `qc_lexer` `fte_string`; `qc_syntax` `Parser::fte_type_inner`, `Parser::declarator_head`, `Parser::fte_param`, `Parser::at_class`; `qc_sema` `ty::TypeContext`, `declarator_type`, `RawLocal::global_function` | FTEF-12.12, FTEF-20.8, FTEF-21.7, FTEF-21.8, FTEF-21.10, FTEF-19.28 | `FLAG_PROGRAMS`, `FLAG_OPTIONS`, `KEYWORD_OPTIONS` | ported |
| `qcfuncs` | `QCC_PR_RefTerm` (`*` of a function), `QCC_PR_ParseFunctionType` (`vargtodouble`), `QCC_PR_ParseDefArray` (a dynamic array) | `qc_sema` `ty::TypeContext`, `check::call`; `qc_codegen` `compile` | FTEF-21.37 | none: the builtin differential compares definitions and problems, not code; pinned against the pinned FTEQCC's output in `qc_codegen` `tests::flags` and `qc_sema` `tests::flags` | ported |
| `cpriority` | `QCC_PrioritiseOpcodes`, through `QCC_PR_RefExpression` | `qc_syntax` `Precedence`, `Parser::precedence` | FTEF-21.4, FTEF-21.5, FTEF-21.6 | `FLAG_WARNINGS`, `FLAG_OPTIONS` | ported |
| `assumeint` | `QCC_PR_LexNumber`, `QCC_PR_LexVector`; `QCC_PR_ParseEnum` | `qc_lexer`; `qc_sema` `cast::Literal::of_fteqcc_number`, `lower_enum` | FTEF-12.12, FTEF-19.24, FTEF-21.13 | `FLAG_PROGRAMS`, `FLAG_LINES` | ported |
| `assumeint` | `QCC_PR_Statement` (`&&` and `||` of constants folded) | `qc_sema` `check::fold` | FTEF-21.38 | none: the builtin differential compares definitions and problems, not code; pinned against the pinned FTEQCC's output in `qc_codegen` `tests::flags` | ported |
| `qccx` | `QCC_PR_ParseField` (`e^[f]`, `e[f]` on an entity) | `qc_syntax` (`^` and an index); `qc_sema` `check::member` | FTEF-24.18 | none: the builtin differential compares definitions and problems, not code; pinned against the pinned FTEQCC's output in `qc_codegen` `tests::flags` and `qc_syntax` `tests::dialect_full` | ported |
| `assumedouble` | `QCC_PR_LexNumber` | `qc_sema` `cast::Literal::of_fteqcc_number` | FTEF-19.24 | `FLAG_PROGRAMS` | ported |
| `assumevar` | `QCC_PR_ParseDefs` (`GDF_CONST`) | `qc_sema` `RawDecl::assumevar`, `Resolver::constness` | FTEF-21.11 | `FLAG_PROGRAMS`, `FLAG_OPTIONS` | ported |
| `subscope` | `QCC_PR_ParseStatement` (a block's end), `QCC_PR_GetDef`; `QCC_PR_ParseStatement_For`, `QCC_PR_ParseStatement_Using`, which end their locals either way | `qc_sema` `lower_block`, `ScopedFacts::subscope`, `Resolver::lookup_local` | FTEF-21.12, FTEF-19.19 | `FLAG_PROGRAMS`, `FLAG_OPTIONS` | ported |
| `attributes` | `QCC_PR_ParseDefs` (`[[` outside a function) | `qc_syntax` `Parser::fte_qualifiers_after`, `Parser::attribute_list`; `qc_sema` `attribute_qualifier`, `Resolver::declare_alias_def` | FTEF-21.9 | `FLAG_PROGRAMS`, `FLAG_WARNINGS`, `FLAG_OPTIONS` | ported |
| `qccx`, `utf8`, `ILP32`, `ssp`, `macroinstrings` | `QCC_PR_Lex` and its readers | `qc_lexer::LexFlags` | FTEF-12.12 | `FLAG_LINES`, `FLAG_BYTE_LINES` | ported |
| `hashonly`, `nofileline` | `QCC_PR_Lex`, `QCC_PR_Precompiler` | `qc_preproc` | FTEF-12.13 | `FLAG_LINES` | ported |
| `qccx`, `lax`, `typeexplicit`, `undefwordsize` | `QCC_TryEvaluateCast`, `QCC_EvaluateCast`, `QCC_SupplyConversion` (an initialiser's, a default value's, an enum value's and a state frame's casts) | `qc_preproc::CompilerFlags`; `qc_sema` `cast::Source::cast`, `Source::supply`, `RawValue::cast_flags` | FTEF-22.1, FTEF-22.2, FTEF-22.3, FTEF-22.4, FTEF-22.6 | the cast family (`CAST_PROGRAMS`, `CAST_WARNINGS`, `CAST_OPTIONS`) | ported |
| `qccx`, `lax`, `typeexplicit`, `undefwordsize` | `QCC_PR_Statement`, `QCC_SupplyConversionForAssignment`, `QCC_PR_GenerateLogicalTruth`, `sizeof` (an expression's operators, assignments and conditions) | `qc_sema` `check::assign`, `check::pointer`, `check::reference`, `check::truth`, `check::emulate` | FTEF-19.31, FTEF-22.2, FTEF-22.3, FTEF-22.4, FTEF-29.4, FTEF-29.5, FTEF-30.11, FTEF-31.4, FTEF-31.12, FTEF-31.13 | the cast family (`CAST_PROGRAMS`, `CAST_OPTIONS`) | ported |
| `nullemptystr`, `ifstring`, `iffloat`, `ifvector`, `vectorlogic`, `brokenarray`, `rootconstructor`, `lo`, `fastarrays`, `boundchecks`, `allowuninit`, `reciprocal-math`, `omitinternals`, `embedsrc`, `annotate`, `filetimes` and the `dump` flags | code generation and the output | `qc_codegen` `compile`, `write`, `annotate`, `dump`, `Embedded`; `qc_sema` `check::truth`; `qs_workbench` `build_options::FileTimes` | FTEF-21.29 to FTEF-21.35, FTEF-21.39 to FTEF-21.41, FTEF-21.43, FTEF-21.47, FTEF-30.19, FTEF-30.21 | none: the builtin differential compares definitions and problems, not code or output files; pinned against the pinned FTEQCC's output in `qc_codegen` `tests::flags`, `tests::dumps`, `tests::merge` and `qs_workbench` `build_options::tests` | ported |
| `msvcstyle`, `debugmacros`, `verbose` | what FTEQCC prints | `qc_preproc` `MessageStyle`, `Verbosity`, `Directive::print_message`; `qc_codegen` `WriteReport`, `after_writing`; `qs_workbench` `PlaceForm`; `quakec_ide` `print_problems` | FTEF-12.24, FTEF-21.44 to FTEF-21.46 | none: the builtin differential compares definitions and problems, not what is printed; pinned against the pinned FTEQCC's output in `qs_workbench` `build::tests`, `qc_codegen` `report` and `quakec_ide` `tests` | ported |

## C library calls

`isspace`, `strtol` and `strtod`, which P2-116 names, are called on neither path: both compilers
test white space with their own comparisons (`<= ' '`, `qcc_iswhite`), and `atoi`, which C
defines as `(int)strtol(s, NULL, 10)`, is the row for `strtol`. id's `cmdlib.c` calls `toupper` only in `strupr`, which nothing on the path calls.

| Call | Where | Behaviour that matters | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- | --- |
| `atof` | `PR_LexNumber`, `QCC_PR_LexNumber`, `QCC_PR_LexFloat` | Decimal and, after `0x`, hexadecimal floats, rounded to a `double` then a `float` | `qc_lexer::atof`, `hex_float` | QC-4.1, QC-4.3, FTE-23.2 | `VALUES` | ported |
| `atoi` | `ParsePrecompilerIf`, `QCC_PR_LexInteger`, pragmas, `$framevalue` | `(int)strtol(s, NULL, 10)` of an LP64 host | `qc_preproc::cond::fte_atoi`, `qc_lexer` `c_atoi` | FTEF-14.55, FTEF-12.12 | `CONDITIONALS`, `FRAME_VALUES`, `FLAG_LINES` | ported |
| `strtoul` | `#pragma line` | Base 0, a sign, saturation; low 32 bits kept | `qc_preproc` `strtoul` | FTEF-14.43, FTEF-14.50 | `LINE_PRAGMAS` | ported |
| `strtoull` | `QCC_CurrentTime` | `SOURCE_DATE_EPOCH` | `qc_preproc` `build_env::strtoull`, `BuildTime::of_machine` | FTEF-14.84 | none: the harness runs FTEQCC in a process of its own and its own compile in this one, so only FTEQCC would see the variable; the pinned FTEQCC's text for 1700000000 is FTEF-14.83's | ported |
| `atof` | `#pragma framerate` | The model's frame rate, also `-state-fps=`, `-Femulate-state` and `-std=hcc`; a state at another rate than the engine's written as its stores | `qc_preproc::FrameRate`, `qs_bytes::atof::atof`, `qc_sema` `Checker::state_statement` | FTEF-14.70, FTEF-14.88 | none: the builtin differential runs no state function; `frame_rate_options` and `qc_codegen` `tests::states` are pinned against the pinned FTEQCC | ported |
| `strcmp`, `strncmp`, `strchr` | directive names, pragma arguments | Exact byte comparison; a directive's name matched by its first bytes | `qc_preproc` `fte_directive` | FTEF-14.52 | `NAME_FORMS` | ported |
| `qcc_iswhite`, `qcc_iswhitesameline`, `qcc_islineending` | everywhere | Space, CR, LF, tab, VT; space and tab; LF or a CR not before a LF | `qc_lexer::is_fteqcc_whitespace`, `qc_preproc` `blank`, `line_ending` | FTEF-13.15, FTEF-14.13, FTEF-14.52 | `place_cases`, `LINES` | ported |
| `tolower`, `stricmp`, `strnicmp` | `QC_strcasecmp`, `QCC_PR_FindMacro`, pragma states | ASCII case folding in the C locale | `qc_preproc` | FTEF-14.43, FTEF-18.21 | `PRAGMAS`, `FRAME_USES` | ported |
| `rand` | `__RAND__` | The host C library's number, unseeded | `qc_preproc` `CRandom::draw` | FTEF-14.85 | none: the number is each host's and a recorded outcome is checked on every host; the macOS sequence is FTEF-14.85's, from the pinned FTEQCC | ported |

## Diagnostics on FTEQCC's path

Every `QCC_PR_ParseError`, `QCC_PR_ParseWarning`, `QCC_PR_Warning` and `QCC_Error` FTEQCC can
reach from `progs.src` to a token. **Default** is what `fteqcc -Tid` does with it:
`error` (an `ERR_` code, or `QCC_Error`, which ends the compile), `warning` (on by default) or
`ignored` (off by default, `QCC_SetDefaultProperties`). **Profile** is this project's code, or
`none` and the statement that says why.

| Site | Message | Default | Profile | Statements | Status |
| --- | --- | --- | --- | --- | --- |
| `QCC_PR_AddIncludePath` | "Include path too long." | warning | W0117, against "cmdline": only a `-I` option reaches it | FTEF-14.91, QCD-7.117 | ported |
| `QCC_PR_AddIncludePath` | "Too many include dirs. Ignoring and hoping the stars align." | warning | W0117 | FTEF-14.91, QCD-7.117 | ported |
| `QCC_FindBestInclude` | "Couldn't open file %s" | error | E0111, E0402 | FTEF-14.40, PRJ-4.9, PRJ-6.6 | ported |
| `ParsePrecompilerIf` | "unclosed bracket condition", "unclosed defined condition", "unexpected end-of-line" | error | E0121 | FTEF-14.33 | ported |
| `QCC_PR_SkipToEndOfLine` | "unexpected tokens at end of line" | error | E0121 | FTEF-14.35 | ported |
| `QCC_PR_FalsePreProcessorIf` | "#if with no endif", "malformed #elif" | error | E0110, E0121 | FTEF-14.37 | ported |
| `QCC_PR_Precompiler` | "Hanging # with no directive" | error | E0121 | FTEF-14.52 | ported |
| `QCC_PR_Precompiler` | "Unknown pragma '%s'" (an `#if` form) | warning | W0113 | FTEF-14.57 | ported |
| `QCC_PR_Precompiler` | "#else outside of #if", "unmatched #endif" | error | E0109 | FTEF-14.37 | ported |
| `QCC_PR_Precompiler` | "#Error: %s" | error | E0118 | FTEF-14.38 | ported |
| `QCC_PR_Precompiler` | "#warning: %s" | warning | W0103 | FTEF-14.38 | ported |
| `QCC_PR_Precompiler` | "Copyright message is too long" | warning | none: it cannot be reached | FTEF-14.69, FTEF-14.70 | ported |
| `QCC_PR_Precompiler` | "No more than 5 packs are allowed" | error | E0121 | FTEF-14.39 | ported |
| `QCC_PR_Precompiler` | "eof in includelist" | error | E0406 | FTEF-14.41 | ported |
| `QCC_PR_Precompiler` | "Not a string literal (on a #include)", "#include continued over line boundry" | error | E0113 | FTEF-14.40 | ported |
| `QCC_PR_Precompiler` | "#pragma autoproto must appear before any definitions" | warning | none: it cannot be reached | FTEF-12.18 | ported |
| `QCC_PR_Precompiler` | the `optimise`, `opcode`, `TARGET`, `keyword`, `flag` and `warning` pragma warnings | warning | W0113, W0117 | FTEF-12.1, FTEF-12.11, FTEF-14.63 | ported |
| `QCC_PR_Precompiler` | "Unknown pragma '%s'" | warning | W0113 | FTEF-12.11, FTEF-14.70 | ported |
| `QCC_PR_Precompiler` | a `#pragma` name or text past `msg[1024]`, which the pinned build aborts at | error | E0121 | FTEF-14.66 | ported |
| `QCC_PR_LexEscapedCodepoint` | "EOF inside quote", "Bad character code", "Unknown escape char %c", "Unicode character terminated unexpectedly" | error | E0101, E0103 | FTEF-13.11, FTEF-13.27, FTEF-13.26, FTEF-12.12 | ported |
| `QCC_PR_LexEscapedCodepoint` | "Hanging \\" and a CR | warning | W0123 | FTEF-13.25, QCD-7.66 | ported |
| `QCC_PR_LexString` | "EOF while parsing raw string delimiter", "EOF inside quote", "newline inside quote" | error | E0101, E0102 | FTEF-13.9, QCD-2.1, QCD-2.2 | ported |
| `QCC_PR_LexString` | "char32_t/char16_t/wchar_t strings are not supported, ..." | ignored | W0119 | FTEF-13.8, FTEF-13.22 | ported |
| `QCC_PR_LexString` | "Input string is not valid utf-8", "Unable to mask non-ascii chars. Attempting to mask bytes" | error | E0103 | FTEF-13.10, FTEF-13.21, FTEF-12.12 | ported |
| `QCC_PR_LexString` | "Cannot convert codepoint %#x to quake's charset", "Bad unicode character code - codepoint is above 0x10FFFFu" | ignored | W0119 | FTEF-13.8, FTEF-13.22 | ported |
| `QCC_PR_LexString` | "String length exceeds %u" | error | E0502 | FTEF-13.20, FTEF-12.12 | ported |
| `QCC_PR_LexString` | "Unable to expand string macro %s", "Macro %s expansion in string" | ignored | W0122 | FTEF-12.12, QCD-7.65 | ported |
| `QCC_PR_LexNumber` | "A leading 0 is interpreted as base-8." | warning | W0110 | FTEF-13.19, QCD-7.53 | ported |
| `QCC_PR_LexNumber` | "numerical overflow" | warning | W0111 | FTEF-13.19, FTEF-12.12, QCD-7.54 | ported |
| `QCC_PR_LexNumber` | "bad suffix on number %s" | error | E0124 | FTEF-13.17, QCD-2.10 | ported |
| `QCC_PR_LexVector` | "Bad character constant", "Bad vector" | error | E0104 | FTEF-13.27, QCD-2.4 | ported |
| `QCC_PR_LexVector` | "2d vector" | ignored | W0120 | FTEF-13.3, QCD-7.63 | ported |
| `QCC_PR_LexVector`, `QCC_PR_Lex` | "char constant: denormal", "denormalized immediate" | error | W0121, as E0125 | FTEF-12.12, QCD-7.64 | ported |
| `QCC_PR_LexName` | "Invalid UTF-8 code sequence ..." | error | E0123 | FTEF-13.16, QCD-2.9 | ported |
| `QCC_PR_LexPunctuation` | "** is unsafe around pointers, use *^ instead." | warning | W0118 | FTEF-12.12, QCD-7.61 | ported |
| `QCC_PR_LexPunctuation` | "Unknown punctuation: '\x%x'" | error | E0105 | FTEF-13.15, QCD-2.5 | ported |
| `QCC_PR_LexWhitespace`, `QCC_PR_LexComment` | "EOF inside comment" | error | E0501 | FTEF-13.18, FTEF-14.67, QC-27.2 | ported |
| `QCC_PR_LexWhitespace`, `QCC_PR_LexComment` | "\"/*\" inside comment" | warning | W0112 | FTEF-13.18, QCD-7.55 | ported |
| `QCC_PR_FindMacro`, `QCC_PR_MacroFrame`, `QCC_PR_LexGrab`, `QCC_PR_ExpandMacro` | "Stale macro used", "Case insensitive frame macro", "Duplicate macro defined", "Name for frame macro %s is too long", "Too many frame macros defined", "hanging $", "$modelname name too long", "Unknown frame macro $%s" | warning, error | W0105, W0104, W0106, E0119, E0107, W0107, E0106 | FTEF-18.29, FTEF-18.21, FTEF-18.30, QCD-7.24 to QCD-7.27 | ported |
| `QCC_PR_SimpleGetString`, `QCC_PR_SimpleGetToken`, `QCC_PR_LexMacroName` | "new line inside string", "token exceeds %i chars" | error | E0121, E0502 | FTEF-14.66 | ported |
| `QCC_PR_UndefineName` | "Precompiler constant %s was not defined" | warning | W0114 | FTEF-14.57, QCD-7.57 | ported |
| `QCC_PR_DefineName` | "Compiler constant name length is too long or short" | error | E0121 | FTEF-14.42 | ported |
| `QCC_PR_DefineName` | "Duplicate definition for Precompiler constant %s" | warning | W0207, against "cmdline": only a `-D` option reaches it | FTEF-14.90 | ported |
| `QCC_PR_PreProcessor_Define` | "No name defined for compiler constant", "May not have more than %i parameters to a macro", "parameter name is too long (max %i)", "varadic argument must be last", "duplicate macro paramter name '%s'", "missing ) in macro parameter list" | error | E0114, E0115 | FTEF-14.5, FTEF-14.23, FTEF-14.58 | ported |
| `QCC_PR_PreProcessor_Define` | "different number of macro arguments in macro append", "arguments differ in macro append" | warning | W0115 | FTEF-14.24, FTEF-14.58, QCD-7.58 | ported |
| `QCC_PR_PreProcessor_Define` | "preprocessor directive within preprocessor macro %s" | error | E0122, W0109 | FTEF-14.46 | ported |
| `QCC_PR_PreProcessor_Define` | "EOF inside quote in define %s" | warning | W0115 | FTEF-14.58, QCD-7.58 | ported |
| `QCC_PR_PreProcessor_Define` | "Alternate precompiler definition of %s (%s -> %s)" | warning | W0115 | FTEF-14.58, QCD-7.58 | ported |
| `QCC_PR_PreProcessor_Define` | "Identical precompiler definition of %s" | ignored | W0116 | FTEF-14.58, QCD-7.59 | ported |
| `QCC_PR_ExpandPreProcessorMacro` | "Too many parameters in macro call", "EOF on macro call", "Not enough macro parameters", "__VA_COUNT__ without any variable args" | error | E0116, E0117 | FTEF-14.9, FTEF-14.22, FTEF-14.26 | ported |
| `QCC_PR_ExpandPreProcessorMacro` | "'#%s' is not a macro parameter in %s" | warning | W0117 | FTEF-14.78, QCD-7.117 | ported |
| `QCC_PR_Lex` | "Explicit precompiler usage when not defined %s" | error | E0209 | FTEF-14.52, FTE-23.10 | ported |
| `QCC_LoadFile` | "file contains null bytes" | warning | W0117 | FTEF-14.64, QCD-7.117 | ported |
| `QCC_main` | "No destination filename.  qcc -help for info." | error | none: FTEQCC never reaches it | PRJ-4.9 | ported |

## The type declaration grammar (P2-133)

The functions of fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e` that read a type and the
definitions that follow it, which the first inventory stopped short of (it ended at the token, and
the L3 inventory began at a definition): `QCC_PR_ParseType`, `QCC_PR_ParseStruct`,
`QCC_PR_ParseEntClass`, `QCC_PR_ParseEnum`, `QCC_PR_ParseDefs` and the declaration branches of
`QCC_PR_ParseStatement`, a row for each behaviour, with the source's own words where they decide it.
The programs are the `types` family of the builtin differential
(`xtask/src/oracles/builtins/types.rs`). They cover every position a type stands: file level, a
body, a member list, a `for` initialiser, a parameter list, a cast, `sizeof`. Each is compiled with
no option, with `-Fcaseinsens` and with `qcfuncs` off. The rows that are about a name, a type or a
statement the semantic model checks are in [`inventory-l3.md`](inventory-l3.md), section 4.

| FTEQCC function | Behaviour | Rust | Statements | Differential | Status |
| --- | --- | --- | --- | --- | --- |
| `QCC_PR_ParseType` | `if (QCC_PR_CheckKeyword(keyword_const, "const")) ... silentfail = false;` and `volatile`: read and ignored, `const` with a warning | `Parser::fte_type_inner` | FTEF-2.11 | `TYPE_POSITIONS` | ported |
| `QCC_PR_ParseType` | `...` is a field of field of a type, `..` and `.` field types, `.*T` a field of pointer | `Parser::fte_type_inner` | FTEF-4.1 | `TYPE_POSITIONS` | ported |
| `QCC_PR_ParseType` | `QCC_PR_CheckKeyword (keyword_accessor, "accessor")`: an accessor as a type anywhere, `: type` and a body | `Parser::accessor_type`, `Parser::fte_base_type` | FTEF-10.5 | `TYPE_POSITIONS`, `PROGRAMS` | ported |
| `QCC_PR_ParseType` | `if (flag_qcfuncs && QCC_PR_CheckKeyword (keyword_class, "class")) type = QCC_PR_ParseEntClass();` | `Parser::class_type`, `Parser::fte_base_type` | FTEF-9.8 | `TYPE_POSITIONS`, `CLASS_HEADS`, `PROGRAMS` | ported |
| `QCC_PR_ParseType` | `enum` and `enumflags` call `QCC_PR_ParseEnum`; `union` and `struct` call `QCC_PR_ParseStruct` | `Parser::enum_body`, `Parser::struct_type` | FTEF-6.8, FTEF-8.2 | `TYPE_POSITIONS`, `HEADS` | ported |
| `QCC_PR_ParseType` | `type = QCC_TypeForName(name);` a registered or defined name, in any case under `caseinsens` | `Parser::registered_type` | FTEF-19.33 | `TYPE_POSITIONS`, `PROGRAMS` | ported |
| `QCC_PR_ParseType` | the reacc names `Void`, `Real`, `Vector`, `Object`, `String`, `PFunc` under `flag_acc` | `qc_syntax` `Parser::reacc_type`; `qc_sema` `lower::reacc::reacc_simple_type` | FTEF-35.6 | none: the differentials compile under `-Tid`; pinned against the pinned FTEQCC under `-Facc` in `qc_codegen` `tests::reacc` | ported |
| `QCC_PR_ParseType` | the loop over C type words, `register`, `signed`, `long`, `int`, `short`, `char`, `_Bool`, `float`, `double` | `CWords::read` | FTEF-2.8, FTEF-20.9 | `TYPE_POSITIONS` | ported |
| `QCC_PR_ParseType` | `if (!ignoreptr) while (QCC_PR_CheckToken("*"))` and `if (flag_qcfuncs && QCC_PR_CheckToken ("("))`: pointers, and a parameter list with `qcfuncs` on | `Parser::fte_type_inner` | FTEF-21.7, FTEF-18.32 | `TYPE_POSITIONS` | ported |
| `QCC_PR_ParseFunctionType` | `if (QCC_PR_PeekToken("*")) return NULL;` and a first parameter that names no type: "expected function arg list" with `qcfuncs` on, an `int` named so with it off | `Parser::fte_param`, `Parser::fte_param_list` | FTEF-15.3, FTEF-21.8, FTEF-19.35 | `PROGRAMS` | ported |
| `QCC_PR_ParseStruct` | `if (QCC_PR_CheckToken("{"))` an anonymous struct, else `QCC_PR_ParseName()`, a parent only for a struct, `QCC_PR_Expect("{")` after a parent, a tag alone naming the type | `Parser::struct_type` | FTEF-6.8 | `HEADS`, `PROGRAMS` | ported |
| `QCC_PR_ParseStruct` | `}` ends, `;` closes the type, `,` goes on, a new type with one open is "missing semi-colon" | `Parser::struct_members` | FTEF-6.7 | `MEMBERS`, `PROGRAMS` | ported |
| `QCC_PR_ParseStruct` | `QCC_PR_CheckKeyword(1, "public")`, `private`, `protected`, each `QCC_PR_Expect(":")`, then `static` or `virtual` | `Parser::member_label`, `Parser::struct_member` | FTEF-6.7 | `MEMBERS` | ported |
| `QCC_PR_ParseStruct` | `newparm = QCC_PR_ParseType(false, false, true);` then `while (QCC_PR_CheckToken("*"))`, `//annonymous structs do weird scope stuff`, `(` `*` name `)`, `[`, `(` a parameter list or "expected function arg list" | `Parser::struct_member`, `Parser::struct_declarator` | FTEF-6.7 | `MEMBERS` | ported |
| `QCC_PR_ParseStruct` | `if (QCC_PR_CheckToken(":")) { int bits = QCC_PR_IntConstExpr(); ...` the width, in the parser; its type and size are checked in the semantic model | `Parser::struct_declarator` | FTEF-6.7, FTEF-6.9 | `MEMBERS`, `PROGRAMS` | ported |
| `QCC_PR_ParseStruct` | `if (QCC_PR_CheckToken("=")) { defaultval = QCC_PR_ParseDefaultInitialiser(type); QCC_PR_ParseWarning(ERR_INTERNAL, "TODO: pre-initialised struct members are not implemented yet");` | `Parser::struct_declarator` | FTEF-6.7 | `MEMBERS` | ported |
| `QCC_PR_ParseStruct` | `if (!numparms) QCC_PR_ParseError(ERR_NOTANAME, "%s %s has no members", ...)` | `Parser::struct_members` | FTEF-6.7, QCD-3.43 | `MEMBERS`, `PROGRAMS` | ported |
| `QCC_PR_ParseEntClass` | `parmname = QCC_PR_ParseName();` then `:` and a parent with `QCC_PR_Expect("{")`, else `forwarddeclaration = !QCC_PR_CheckToken("{")` | `Parser::class_type` | FTEF-9.8 | `CLASS_HEADS`, `PROGRAMS` | ported |
| `QCC_PR_ParseEntClass` | `if (pr_scope) QCC_PR_ParseError(ERR_REDECLARATION, "Declaration of class %s%s%s within function"` | `Parser::class_type` | FTEF-9.8, QCD-3.50 | `CLASS_HEADS`, `PROGRAMS` | ported |
| `QCC_PR_ParseEntClass` | the loop over a member's keywords: `nonvirtual`, `static`, `const`, `var`, `virtual`, `ignore`, `strip`, `inline`, `get`, `set`, and, `firstkeyword` only, `public`, `private`, `protected` with `QCC_PR_Expect(":")` (twice for `protected`) | `Parser::class_member` | FTEF-9.2, FTEF-9.9, FTEF-20.11 | `CLASS_MEMBERS` | ported |
| `QCC_PR_ParseEntClass` | `basetype = QCC_PR_ParseType(false, false, false); if (!basetype) ... "In class %s, expected type, found %s"`, so a `;` or a `}` after a label is no member | `Parser::class_member` | FTEF-9.9 | `CLASS_MEMBERS` | ported |
| `QCC_PR_ParseEntClass` | `if (basetype->type == ev_struct || basetype->type == ev_union) ... "Struct or union in class %s"` | `Parser::class_member` | FTEF-9.11, QCD-3.51 | `CLASS_MEMBERS` | ported |
| `QCC_PR_ParseEntClass` | the declarator loop: a constructor `Name(void);`, `parmname`, `[`, `(`, `=` or `{` a body, `,` or `QCC_PR_Expect(";")` | `Parser::class_member`, `Parser::declarators` | FTEF-9.4 | `CLASS_MEMBERS` | ported |
| `QCC_PR_ParseEnum` | `if (!QCC_PR_CheckToken("{"))` `class`, a legacy base type, a name, `:` a base type, `QCC_PR_Expect("{")` | `Parser::enum_head_and_body` | FTEF-8.2, FTEF-19.10 | `PROGRAMS` | ported |
| `QCC_PR_ParseEnum` | `while(1) { name = QCC_PR_ParseName(); ... if (QCC_PR_CheckToken("}")) break; QCC_PR_Expect(","); if (QCC_PR_CheckToken("}")) break; }` | `Parser::enum_head_and_body` | FTEF-19.37 | `PROGRAMS` | ported |
| `QCC_PR_ParseEnum` | `else if (strictenum) QCC_PR_Expect(":");`, and the declarators after the body as after any type | `Parser::enum_head_and_body`, `Parser::enum_decl` | FTEF-8.5 | `PROGRAMS`, `TYPE_POSITIONS` | ported |
| `QCC_PR_ParseDefs` | the loop of storage classes, `typedef` among them any number of times, `extern`, `auto`, `register`, `static`, `shared`, `const`, `var`, `nonstatic`, `unused`, `noref`, `used`, `nosave`, `strip`, `ignore`, `inline`, `wrap`, `weak`, `accumulate`, `deprecated`, `[[` | `Parser::fte_qualifiers` | FTEF-15.1, FTEF-21.9, FTEF-21.14, FTEF-7.4 | `PROGRAMS` | ported |
| `QCC_PR_ParseDefs` | `if (!hadmodifier && pr_token_type == tt_immediate && pr_immediate_type==type_string)`, the `extern "C"` block | `Parser::extern_block` | FTEF-21.17 | `PROGRAMS` | ported |
| `QCC_PR_ParseDefs` | `basetype = QCC_PR_ParseType (false, hadmodifier, !flag_qcfuncs);` and an `int` when a modifier was read and no type | `Parser::fte_decl_type`, `Parser::fte_type_omitted` | FTEF-19.77, FTEF-21.7 | `PROGRAMS` | ported |
| `QCC_PR_ParseDefs` | `do { ... if (QCC_PR_CheckToken (";")) ... } while (QCC_PR_CheckToken (","))`: a `;` right after the type (`typedef;` a warning), `*`s, `(` a parameter list or C's `(*name)`, `::`, the name, `[`, `(` | `Parser::declarators`, `Parser::declarator`, `Parser::declarator_head` | FTEF-15.6, FTEF-15.8, FTEF-20.12, FTEF-21.7, FTEF-9.4 | `TAILS`, `PROGRAMS` | ported |
| `QCC_PR_ParseDefs` | `if (istypedef) {... def = NULL; continue; }`: each declarator of a typedef defines a type, with no initialiser | `Parser::typedef_decl`, `Parser::declarator` | FTEF-7.4, FTEF-19.9 | `PROGRAMS` | ported |
| `QCC_PR_ParseDefs` | `type->type == ev_function` after `QCC_PR_ParseType`: a definition of a typedef'd function type takes a body, state header or builtin | `Parser::declared_function`, `Parser::fte_base_type` | FTEF-7.5 | `PROGRAMS` | ported |
| `QCC_PR_ParseDefs` | the end: `QCC_PR_CheckTokenComment (";"...)` or "Missing semicolon at end of definition", a warning | `Parser::declarators` | FTE-21.3, FTEF-6.7 | `PROGRAMS` | ported |
| `QCC_PR_ParseDefs` | the `flag_acc` branches (`CodeSys`, `var name:`, `function`, `objdata`) and the reacc `function` definition | `qc_syntax` `Parser::reacc_defs`, `Parser::reacc_function`; `qc_sema` `FileDecls::lower_reacc`, `Resolver::force_crcs`; `qc_codegen` `compile::reacc` | FTEF-35.3, FTEF-35.4, FTEF-35.5, FTEF-35.7, FTEF-35.10, FTEF-12.5 | none: the differentials compile under `-Tid`; pinned against the pinned FTEQCC under `-Facc` in `qc_codegen` `tests::reacc` | ported |
| `QCC_PR_ParseStatement` | `{` a block, whose `typedef`s end with it | `Parser::block_inner`, `Parser::ends_at_declaration_line` | FTEF-18.34, FTEF-20.14 | `PROGRAMS` | ported |
| `QCC_PR_ParseStatement` | a statement that starts with `local`, a type's name or one of the 26 words (`var` ... `const`, `class`, `struct`, `union`, `enum`, `extern`, `typedef`) is `QCC_PR_ParseDefs`, `enumflags` and `accessor` not among them | `Parser::fte_statement`, `Parser::fte_looks_like_local` | FTEF-20.14 | `PROGRAMS` | ported |
| `QCC_PR_ParseStatement` | `switch`: `QCC_PR_Expect (")"); ... QCC_PR_ParseStatement ();`, any statement as the body | `Parser::switch_stmt` | FTEF-18.33 | `PROGRAMS` | ported |
| `QCC_PR_ParseType` | after a struct, class, enum or accessor written as a declaration's type: `if (!ignoreptr) while (QCC_PR_CheckToken("*"))` and `if (flag_qcfuncs && QCC_PR_CheckToken ("("))`, before `QCC_PR_ParseDefs`'s declarators | `Parser::type_decl_tail` | FTEF-6.8, FTEF-21.7 | `TAILS`, `TYPE_POSITIONS` | ported |
| `QCC_PR_ParseFunctionType` | `*`s after a parameter's type, a function type's included: `void(void() *a)` | `Parser::fte_param` | FTEF-15.3 | `TYPE_POSITIONS` | ported |
| `QCC_PR_ParseStatement_For` | `type = QCC_PR_ParseType (false, true, false)`: any type starts a declaration in the first clause | `Parser::for_init_declares` | FTEF-16.9 | `TYPE_POSITIONS` | ported |
| `QCC_PR_ParseStruct` | `if (QCC_PR_CheckToken("=") \|\| (type->type == ev_function && QCC_PR_PeekToken("{")))` for a `static` or `virtual` member: a body or value | `Parser::struct_declarator` | FTEF-6.7 | `MEMBERS` | ported |
| `QCC_PR_ParseEntClass` | `!strcmp(parmname, classname)`: the constructor named exactly as the class; `parmname = QCC_PR_ParseName()` after a `,` | `Parser::class_member`, `Parser::declarators` | FTEF-9.13, FTEF-9.9 | `CLASS_MEMBERS` | ported |
| `QCC_PR_ParseStatement` | `case` and `default` outside a `switch`, a repeated `default`: "Duplicated default case", "function contains illegal cases" | `Parser::at_case_label`, `Parser::switch_body` | FTEF-18.10 | `PROGRAMS` | ported |
