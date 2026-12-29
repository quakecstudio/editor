# quakec-ide

QuakeC Studio in a terminal. It builds, checks and tests a mod, and it can run every command of the IDE that does not
need the window. It is also how outside agents reach us.

- **Layer:** apps.
- **Spec sections:** none of its own.

```text
quakec-ide new id1 mymod       make a new project
quakec-ide build mymod         compile it
quakec-ide check mymod         only list the errors
quakec-ide test mymod          compile it and run its tests
quakec-ide commands            list every command
quakec-ide run <id> [<json>]   run one of them
quakec-ide mcp mymod           serve the commands to an agent
quakec-ide doctor              check this installation
```

`quakec-ide help <name>` has the options of each. Without a project, it takes the folder that you are in.

A project with no `quakec.toml` is read as id's own QuakeC. For the rerelease's code, add `--dialect fteqcc`.

## The result

An error looks like this, so that editors can find the place:

```text
<path>:<line>:<column>: error <code>: <message>
```

| Exit status | What it means |
| --- | --- |
| 0 | All went well |
| 1 | The mod has errors, or a test or a check of `doctor` failed |
| 2 | The command line is wrong, there is no project, or a command failed |

## How it works

Each subcommand runs one or two commands of [`qs-workbench`](../../crates/qs-workbench/README.md) and prints what they
return. `build`, for example, is `project.open` and then `project.build`. So the terminal and the window always give the
same result.

| Place | What is there |
| --- | --- |
| `lib.rs` | The subcommands |
| `doctor.rs` | `doctor`: are there games, does our game program start, can a key be stored? It runs no command |
| `main.rs` | Only the start |

[`docs/mcp.md`](../../docs/mcp.md) has more about `mcp`, and [`docs/commands.md`](../../docs/commands.md) lists the
commands.

## Adding something

Most often you want a command and not a subcommand. A command is there for `run` at once, with nothing to do here. Add a
subcommand only for what people type often.
