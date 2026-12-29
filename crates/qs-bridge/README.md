# qs-bridge

The messages that the IDE and the running game send each other. The game may be a program of its own, so they talk
over a local connection. Both sides use this crate, and so they cannot disagree about a message.

[`qs-engine`](../qs-engine/README.md) is the IDE's side. [`qs-game`](../qs-game/README.md) is the game's.

- **Layer:** L4 bridges.
- **Spec sections:** [`bridge-protocol.md`](../../docs/spec/bridge-protocol.md), and AGPLAY-1, AGPLAY-3 and AGPLAY-4 of
  [`agent-play.md`](../../docs/spec/agent-play.md).

A message is JSON, in the form called JSON-RPC 2.0. Its length goes before it, as in the Language Server Protocol.
There are three kinds: a request, its response, and a notification, which wants no answer.

## Where things are

| Place | What is there |
| --- | --- |
| `framing.rs` | `read_frame` and `write_frame`: one message on the connection |
| `message.rs` | `Message`, and the errors that an answer can carry |
| `session.rs` | `Session`, the game's side. It checks each request and gives it to a `Host`, which does the work |
| `schemas.rs` | What each request and answer must look like, from [`bridge-schema/`](../../docs/spec/bridge-schema/) |
| `input.rs` | What an agent can ask of the player: keys to press, a place to walk to, and what to wait for |
| `base64.rs` | Pictures as text |

## Adding a request

1. Write it in `bridge-protocol.md`, with a schema in `bridge-schema/`.
2. Add it to `schemas.rs`.
3. Do the work in the `Host` of `qs-game`, and add a method to the `Client` of `qs-engine`.
