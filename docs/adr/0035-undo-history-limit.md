# ADR-0035: Keep undo histories without a limit, as Zed does

- **Status:** Accepted
- **Date:** 2026-12-23
- **Decided by:** Justin
- **Issue:** [#1491](https://github.com/quakecstudio/editor/issues/1491)
- **Requirements:** TEST-13, PRIN-3

## Question

Do the undo histories of the text editor and of the commands have a limit?

## Context

L-263 looked for a limit on every history that grows with use, and found two with none: the text
editor's and the commands', which holds map edits. Justin, 2026-12-23: "we need to follow what Zed
does in their IDE". Zed is a porting upstream for the IDE (ADR-0021).

## Verified premises

Zed is read at `zed-industries/zed@4a6121bb0f10c6e8037b741b7dc0a4cd639ae289`.

| Premise | How it was checked | Result |
| --- | --- | --- |
| Zed's undo has no limit | `struct History` and every use of `undo_stack` in `crates/text/src/text.rs` | `undo_stack: Vec<HistoryEntry>`; an entry goes only by undo, grouping or being emptied, and no setting in `assets/settings/default.json` names undo |
| A step of Zed's holds what changed, not a copy | `struct Transaction` in the same file | `edit_ids: Vec<clock::Lamport>`, the numbers of the edits it made |
| Zed forgets a file's history when the file is closed | `enum OpenBuffer` in `crates/project/src/buffer_store.rs` | The store holds `WeakEntity<Buffer>`, so a buffer that nothing else holds is dropped with its history |
| Our text editor does all three | `crates/qs-editor-view/src/history.rs`; `apps/desktop/src/editors.rs`, `parked.retain` | A step holds the text replaced; an editor whose tab closed is dropped with its history |
| A map edit's step holds a copy of the whole map | `MapStep` in `crates/qs-map-edit/src/lib.rs` | `other: (MapFile, Option<EntityIndex>, Option<MapFile>)` |
| What such a copy costs | A scratch program that counts the bytes of `MapFile::clone` | LibreQuake's e1m1 11.3 MB, e1m4 14.7 MB, e2m5 24.9 MB; a small generated level 0.8 MB |

So a hundred edits of LibreQuake's e2m5 keep about 2.5 GB.

## Options

| Option | Consequences |
| --- | --- |
| No limit, a step holding what changed (chosen) | Nothing a person did is forgotten while the file is open. Map edits' steps are changed to hold what changed. |
| A limit in steps, the oldest forgotten | An edit made earlier the same day may be past taking back. A step of a map still holds a whole map. |
| A limit in bytes, the oldest forgotten | As above, and how far back undo goes depends on the size of the map. |

## Decision

An undo history has no limit. A step holds what the edit changed, never a copy of the document. A
file's history is dropped when the file is closed. The text editor is so already. Map edits are not:
their steps are changed to hold the entities that the edit changed.

## Consequences

- L-266 changes the map edits' steps, and gives them a memory budget (TEST-13).
- The text editor does not change.
- Memory grows with what a person edits, as in Zed, and goes when the file is closed.

## Links

- The decision issue: [#1491](https://github.com/quakecstudio/editor/issues/1491).
- [ADR-0021](0021-zed-porting-upstream.md), Zed as a porting upstream.
- [text.rs](https://github.com/zed-industries/zed/blob/4a6121bb0f10c6e8037b741b7dc0a4cd639ae289/crates/text/src/text.rs)
  and [buffer_store.rs](https://github.com/zed-industries/zed/blob/4a6121bb0f10c6e8037b741b7dc0a4cd639ae289/crates/project/src/buffer_store.rs)
  of Zed.
