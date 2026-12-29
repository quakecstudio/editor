# qs-commands

The command engine. Everything that you can do in QuakeC Studio is a **command** with a name, such as `project.build`
or `map.set_key`. The window, the command line, the built-in agent and outside agents all run the same commands, so each
can do what the others can.

This crate knows how commands work and has almost none of its own. [`qs-workbench`](../qs-workbench/README.md),
[`qs-map-edit`](../qs-map-edit/README.md) and others have them.

- **Layer:** L5 commands. It uses no other crate of ours.
- **Spec sections:** none in `docs/spec/`. A command's name and parameters follow the rules for tools of the Model Context
  Protocol, in `specs/mcp/2026-07-28/`, because every command is also such a tool.
- **Follows:** Zed, where a command's parameters are a Rust type, and VS Code, where a command is run by its name.

## Four words to know

- A **`Command`** has an id, one sentence about what it does, parameters, and a `run`.
- The **context** is what a command works on, such as the open project. It is the type `C` in `Command<C>`, and each
  program brings its own.
- The **`Registry`** holds all the commands, by id.
- The **`Session`** holds the context, the registry and the undo history. It runs the commands.

## What happens when a command runs

`Session::execute` takes an id and the parameters as JSON. In order:

1. It finds the command.
2. It checks that the command can run now. A command lists what it needs in `PRECONDITIONS`, such as an open map. The
   window shows a command that cannot run as disabled, with the reason.
3. It turns the JSON into the command's own type, which checks it.
4. It runs the command, and catches a panic.
5. If the command gave an `UndoStep`, that goes on the undo history.

| What goes wrong | The error | What happens to the undo history |
| --- | --- | --- |
| No such command | `Unknown` | Nothing |
| It cannot run now | `PreconditionUnmet` | Nothing |
| The parameters are wrong | `ParamsNotObject`, `InvalidParams` | Nothing |
| The command says no | `Failed` | Nothing |
| It panics | `Panicked` | It is cleared, because nobody knows how much was changed |

So a bug makes one command fail, and not the whole app. This needs `panic = "unwind"` in `Cargo.toml`. A test cannot
prove it for the release build, so `cargo xtask ci` runs the example `release_guard`.

## Writing a command

```rust
use qs_commands::{BoxError, Command, Outcome, UndoStep};

/// The context: whatever state the session owns.
struct Doc {
    text: String,
}

/// Undoes an append by cutting the text off again, and redoes it by appending it again.
struct Truncate {
    text: String,
}

impl UndoStep<Doc> for Truncate {
    fn undo(&mut self, doc: &mut Doc) -> Result<(), BoxError> {
        let keep = doc.text.len().saturating_sub(self.text.len());
        doc.text.truncate(keep);
        Ok(())
    }

    fn redo(&mut self, doc: &mut Doc) -> Result<(), BoxError> {
        doc.text.push_str(&self.text);
        Ok(())
    }
}

/// The parameters of `doc.append`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppendParams {
    /// The text to add at the end.
    text: String,
}

struct Append;

impl Command<Doc> for Append {
    const ID: &'static str = "doc.append";
    const SUMMARY: &'static str = "Appends text to the document.";
    type Params = AppendParams;
    type Output = usize;
    type Error = !;

    fn run(&self, doc: &mut Doc, params: AppendParams) -> Result<Outcome<usize, Doc>, !> {
        doc.text.push_str(&params.text);
        let len = doc.text.len();
        Ok(Outcome::undoable(len, Truncate { text: params.text }))
    }
}
```

Some rules:

- **The id never changes** once it is released. People's keys and scripts use it.
- **The parameters are always a struct**, with a comment on each field. The comments become the help text. A command
  with none uses `NoParams`.
- **A command that fails must change nothing.**
- **A command keeps nothing in itself.** What it changes is in the context, where undo can reach it.
- **Say whether it only reads.** `ACCESS` is `Write` unless you say so, and a read-only session refuses it.

Then run `cargo xtask commands`, which writes [`docs/commands.md`](../../docs/commands.md) again.

## Where things are

| Place | What is there |
| --- | --- |
| `command.rs`, `id.rs` | `Command`, `Outcome`, `UndoStep`, and ids |
| `registry.rs`, `session.rs`, `error.rs` | `Registry`, `Session`, and the errors |
| `builtin.rs` | The three commands that every registry has: `commands.list`, `edit.undo` and `edit.redo` |
| `palette.rs` | Searching for a command by a few letters |
| `params.rs` | The parameters as a form to fill in |
| `line.rs` | The command line in the window, which asks for each parameter in turn, as AutoCAD's does |
| `remote.rs` | Running commands in the open app from another program. [`docs/mcp.md`](../../docs/mcp.md) describes it |
