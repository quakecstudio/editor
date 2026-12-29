# qc-diag

What an error or a warning in QuakeC code is. Every stage of the front end reports problems with the one type
here, from the lexer to the semantic model. So an error that you see while you type is the same value that a build
reports.

The crate holds only the vocabulary. The rules that find a problem are in the crate that reports it.

- **Layer:** L0 formats. It depends on no other crate.
- **Spec sections:** QCD-1 of [`language-diagnostics.md`](../../docs/spec/language-diagnostics.md). The same file
  lists every code and when it is reported.

## What is here

| Type | What it is |
| --- | --- |
| `Diagnostic` | One problem: its code, its message, and the place in the file that it is about |
| `Code` | Which problem it is. `Code::as_str` gives the written form, such as `E0101` |
| `Severity` | Whether a code is an error or a warning |
| `Span` | A range of bytes in one file |
| `LineIndex` | Finds the line that a byte is on. Only a line feed ends a line, as in id's `qcc` |

`Code` and `Severity` are in `code.rs`, and `LineIndex` is in `lines.rs`.

## Adding a code

1. Add it to [`language-diagnostics.md`](../../docs/spec/language-diagnostics.md). A code is never used again for
   another problem.
2. Add it to the list in `code.rs`, in the order of the numbers. The rest of `Code` is made from that list.
3. Report it from the stage that finds the problem, with a test there that cites the statement.
