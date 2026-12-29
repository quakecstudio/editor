# qs-acp

Lets you use another agent, such as Claude Code, in the agent panel. The agent is a program of its own. The IDE starts
it, sends it what you write, and shows what it says and does. It uses its own account, so you need no key here.

The two talk in the **Agent Client Protocol**, version 1.

- **Layer:** L6 agent.
- **Spec sections:** none in `docs/spec/`. The protocol is in `specs/acp/v1/`, word for word, and the tests quote it.

This is one of three crates about agents. [`qs-agent`](../qs-agent/README.md) is our own agent, and
[`qs-mcp`](../qs-mcp/README.md) gives our commands to other agents. An agent that runs here gets our commands through
`qs-mcp`.

## How it works

- **`Agent`** starts the program and reads what it writes, one message on a line. The program ends when the `Agent` is
  dropped.
- **`Client`** is the protocol alone, with no program. It writes our messages, and turns each line from the agent into
  `Event`s: a piece of the answer, a tool that it uses, a question to you, or the end.

One conversation goes like this: say hello, start a session, send a prompt, and read events until the turn ends. If the
agent asks for permission, you answer. If you cancel, the questions still open are answered with "cancelled", which the
protocol demands.

`Files` says who reads and writes files. With `ThroughClient` the agent asks us. It then sees what you have not saved,
and what it writes waits for your review. With `AgentsOwn` it uses the disk.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Client` and `Event` |
| `process.rs` | `Agent` |
| `wire.rs` | The agent's messages as they arrive. Unknown parts are passed over, because agents are often newer than we are |

We write the protocol ourselves. We need only a few messages, and the official Rust library changes every week.
