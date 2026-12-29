# quakec-lsp

The QuakeC language server. It gives VS Code, Zed, Neovim and other editors what our own editor has: errors while you
type, going to a definition, renaming, completion and more.

It is a small program around [`qc-ide`](../../crates/qc-ide/README.md), which has all the answers. This crate only
speaks the protocol.

- **Layer:** apps.
- **Spec sections:** none in `docs/spec/`. The Language Server Protocol 3.18 is in `specs/lsp/3.18/`, word for word, and
  the tests quote it.
- **Follows:** rust-analyzer, which is split in the same way.

## How it works

The editor writes messages to the server's input and reads its output. The server takes one message at a time and
answers it before the next:

1. `transport.rs` reads a message.
2. `server.rs` finds the method that answers it, and turns the editor's place in the text into ours. An editor counts
   lines and characters, and we count bytes.
3. `qc-ide` answers.
4. The answer is turned back and written.

## What it can do

| In the editor | The request |
| --- | --- |
| Errors and warnings | `textDocument/publishDiagnostics` |
| Go to definition, find every use | `definition`, `references` |
| Rename. It asks first about a name that maps may use ([ADR-0019](../../docs/adr/0019-confirm-renames-of-map-names.md)) | `prepareRename`, `rename` |
| What is this? | `hover` |
| Completion | `completion` |
| Colours by meaning, and parameter names in calls | `semanticTokens/full`, `inlayHint` |
| Quick fixes, and formatting | `codeAction`, `formatting` |

## Settings

A `quakec.toml` in the project says which dialect of QuakeC it is written in, and for which engine. Without that file, the
editor can say it in `initializationOptions`:

```json
{ "dialect": "fteqcc", "target": "rerelease", "autoproto": false }
```

With neither, the project is read as id's own QuakeC.

## Where things are

| Place | What is there |
| --- | --- |
| `server.rs` | The server, with a method for each request |
| `proto.rs` | The protocol's messages as Rust types |
| `transport.rs`, `lines.rs`, `uri.rs` | Reading messages, places in the text, and file names |
| `render.rs` | The text of a hover |

## Adding a request

1. Give `qc-ide` a method that answers it.
2. Add its messages to `proto.rs`, and the method and its capability to `server.rs`.
3. Write a test in `src/tests/` that quotes the protocol.

## Tests

The tests talk to a whole server in memory. `cargo xtask lsp-corpus <folder>` asks for everything in the rerelease's code
and compares the answers with the recorded ones.
