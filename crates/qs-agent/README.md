# qs-agent

The built-in agent. You give it a task, and it reads the project, changes code, compiles and tests until the task is
done. You then look at its changes and accept or reject each one.

The thinking is done by an AI model, which this crate knows only as the trait `Model`.
[`qs-models`](../qs-models/README.md) connects real ones. What the agent does, it does with the same commands as you.

- **Layer:** L6 agent.
- **Spec sections:** none. The plan asks for it as requirements AGT-1, AGT-5, PRIN-2, PRIN-4, UI-8 and UI-9.
- **Follows:** Claude Code and Zed's agent, with one difference: the agent cannot say by itself that it is done.

## One task

1. **Start.** `Run::start` records a checkpoint, so that everything can be undone. Then it writes the **brief**: the
   task, the project's `AGENTS.md`, what the project is made of, and what does not compile or pass now.
2. **Ask.** `Run::request` is what to send to the model.
3. **Act.** `Run::answer` runs the commands that the model asks for, and gives it the results. Steps 2 and 3 repeat.
4. **Check.** When the model says that it is finished, the run compiles and tests the project itself. If something
   fails, the model is told and must go on.
5. **End.** `Run::finish` gives a `RunReport`. The changes wait for you. No source file has been written.

A run also ends when it has used up its turns. `RunConfig::run` does all of this in one call. The window takes the steps
one by one instead, so that it never stops to wait for the model.

## What the agent may do

Some commands are never offered to it. They are in `DENIED`: accepting its own changes, saving files, going back to a
checkpoint, and moving your window about.

For the rest, you choose a **profile**:

| Profile | What it may do |
| --- | --- |
| Ask | Only read |
| Write | Read, change code and build. It asks you before anything else |
| Full | Everything, without asking |

You can add rules for single commands and files. `Permissions` decides, in this order: a rule that denies, one that asks,
one that allows, the defaults, and then the profile. When a call must be asked about, the run stops at `Run::asking`
until `Run::permit` has your answer.

## Long conversations

A model can read only so much at once. When the conversation comes near that limit, the model writes a summary, and the
run goes on from the brief and the summary.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Run`, `Model`, the brief, and names such as `@file:` in a task, which attach what they name |
| `permissions.rs` | The profiles and the rules |
| `history.rs` | Old conversations, kept in `.quakec-studio/threads/` |
| [`docs/agent-reference/`](../../docs/agent-reference/README.md) | What the model is taught about QuakeC and maps |

## Tests

A made-up model with fixed answers works on a real project. `src/snapshots/brief.txt` holds the brief, so a change to it
shows up in review. `cargo xtask evals` has whole tasks with a way to check each.
