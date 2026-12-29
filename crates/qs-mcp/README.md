# qs-mcp

Gives our commands to other agents. An agent such as Claude Code can then build the mod, edit a map or play the game with
QuakeC Studio, from its own window.

The two talk in the **Model Context Protocol**. `quakec-ide mcp` starts the server, and
[`docs/mcp.md`](../../docs/mcp.md) says how to set up an agent for it.

- **Layer:** L6 agent.
- **Spec sections:** none in `docs/spec/`. The protocol is in `specs/mcp/`, word for word. The library `rmcp`, from the
  people who make the protocol, speaks it for us.

## How it works

Every command is offered as a tool, with a note that says whether it only reads. There are two places where they can run,
and both are the trait `Commands`:

- **A session of the server's own**, with no window.
- **The app that you have open** (`Connected`). You see what the agent does while it does it.

A call goes through these steps:

1. Paths that are not absolute are taken from the project.
2. Each path must be in a folder that the agent may read or write. Those folders are given when the server starts.
3. The command runs on a thread of its own, because our analysis of the code cannot move between threads.
4. The result goes back. If the command failed, the agent gets the reason and can try again.

The built-in agent is not offered every command, but an outside agent is. The folders hold it back, and so does its own
program, which can ask you first.

Everything is in `lib.rs`.
