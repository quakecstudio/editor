# qs-editor-view

The code editor on the screen: it draws the text and takes the keys and the mouse. It knows nothing of QuakeC. The app
tells it how to colour the text and which lines have problems.

- **Layer:** L7 UI.
- **Spec sections:** none. The plan asks for it as requirements UI-4 and PRIN-5.
- **Decision:** [ADR-0003](../../docs/adr/0003-ui-framework.md) says why we have an editor of our own.

It works like the editors of Zed and VS Code. There can be several carets, and each is a selection with two ends.

## Three words to know

- A **`Buffer`** is the text as lines. Each line has a `LineId`, which changes only when the line's text does.
- An **`EditState`** is the buffer and its carets. Everything that changes the text is here, with no drawing.
- An **`EditorView`** is the widget. It turns keys and clicks into edits, and draws.

## Why it is quick

Only the lines that you can see are laid out and drawn. The `LayoutCache` keeps each line's layout by its `LineId`, so
a key that you press lays out one line again and not the whole file. Keep to this when you add something.

## Where things are

| Place | What is there |
| --- | --- |
| `buffer.rs`, `selection.rs` | `Buffer`, `EditState`, and moving the carets |
| `history.rs` | Undo |
| `view.rs` | `EditorView`: input, drawing, the notes at the end of a line, and hints inside one |
| `layout.rs` | `LayoutCache`, and `Styler`, by which the app gives the colours |
| `fold.rs` | Hiding a block |
| `find.rs` | Find and replace |
| `diff.rs` | Marking what changed |
| `vim.rs` | Vim's keys, for those who turn them on |
| `scrollbar.rs` | The scroll bars |

Vim's keys are the common ones. There are no text objects, no `f` and `t`, no searches, marks or macros, and no Visual
line or block mode.

## Tests

The tests press keys and click in an editor with no window. They also check what the cache lays out again after each
kind of edit, and what a screen reader is told.

`cargo run --release -p qs-editor-view --example bench -- <out-dir>` measures a file of 50,000 lines.
