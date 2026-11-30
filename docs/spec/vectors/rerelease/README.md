# Rerelease vectors

Vectors for [`../../engine/rerelease.md`](../../engine/rerelease.md).

## Word wrap (RRE-5.3, RRE-5.4)

[`word-wrap.tsv`](word-wrap.tsv) has one call of `COM_WordWrap` a line, tab-separated: a name,
`maxcols`, `dstsize`, the text and the bytes left in `dst` up to its zero. In the last two a
newline is `\n`, a tab `\t`, a backslash `\\` and a byte outside printable ASCII `\xNN`. For
`dstsize` 0, where `COM_WordWrap` leaves `dst` alone, `dst` was zeroed before the call, so the
vector shows nothing.

| Vectors | What they pin |
| --- | --- |
| `empty`, `short`, `exactly-40` | a text that fits is kept as it is |
| `41-one-space`, `long-sentence`, `mg3-style`, `leading-spaces`, `high-bytes` | a line ends before the word that would pass the columns, the space before it kept |
| `no-wrap-cols-0`, `no-wrap-cols-negative`, `plain-copy-cut` | `maxcols` at or below 0 is `q_strlcpy` |
| `word-longer-than-line`, `word-of-exactly-40`, `word-80`, `space-then-long-word` | a word longer than the columns is cut at them, counted from the line's head |
| `kept-newlines`, `newline-at-40`, `newline-at-39`, `blank-lines`, `trailing-newline` | the text's own newlines are kept and used up |
| `space-at-40`, `two-spaces-at-wrap`, `many-spaces`, `tab-is-space` | one space after a full line is used up; the others stay |
| `cols-1`, `cols-5` | other column counts |
| `dst-0`, `dst-1`, `dst-2`, `dst-cut-mid-line`, `dst-cut-at-break`, `dst-cut-newline-edge`, `dst-cut-newline-edge-2`, `full-1024` | the room: a line cut to it, and the newline left out one byte before it runs out |

**Checked:** on 2026-11-30 each line was written by QuakeSpasm's own `COM_WordLength`,
`COM_AdvanceLineWrapped` and `COM_WordWrap`, lines 1459 to 1562 of `Quake/common.c` copied
unchanged from sezero/quakespasm@`c9c8ee9895961669c4674e8f8ca8c64cc43e38b5` (SHA-256
`dcbb5c24f0530c9e2201ee845b8910e0e282bc5b7a8ea4f8d2a7e4e82e506fb4`), with its
`Quake/q_ctype.h` (SHA-256
`62b370f551a97772e60db986aca96903ff4b6373784fe235f859b232e0a4bbe1`) included for `q_isspace`.
The harness around them defines `q_min` as the smaller of its two arguments and a `q_strlcpy` that copies at
most `siz - 1` bytes and a zero, reads each call from its input, and prints the line. It was
built with `cc -O1 -w -I Quake` (Apple clang 21.0.0, arm64). None of QuakeSpasm's C is in this
repository. `crates/qs-client/src/word_wrap/tests.rs` reads the file and holds the port to
every line.
