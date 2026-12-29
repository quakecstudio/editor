# qs-settings

The settings: reading them, changing them, and the commands that do both.

- **Layer:** L5 commands.
- **Spec sections:** none. The plan asks for it as requirement QA-10.
- **Follows:** Zed and VS Code.

A setting has three possible values, and the last one that is there wins:

1. the default;
2. yours, in `settings.toml` in the app's own folder;
3. the project's, in `.quakec-studio/settings.toml` in the project.

[`docs/settings.md`](../../docs/settings.md) lists every setting. It is written from the code, and a test fails if it is
out of date.

| Command | What it does |
| --- | --- |
| `settings.list` | Every setting, with its value and where the value comes from |
| `settings.get` | One setting |
| `settings.set` | Changes a setting, for you or for the project |
| `settings.reset` | Takes a setting out of the file |

## The file is yours

You can edit the files by hand. So a command changes only the one value that it is about. Comments, empty lines and the
order stay as they are, and what you changed since the app started is kept. A file that cannot be read is an error, and
is not touched. An unknown name is an error too, so that a typing mistake does not go unseen.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Setting`, `SettingsFile` and `SettingsStore` |
| `commands.rs` | The four commands |
| `agent.rs` | The settings of the built-in agent |
| `complete.rs` | What the code editor offers while you write a settings file |

## Adding a setting

1. Add a variant to `Setting`, with its key, its summary and its default. The compiler shows you each place.
2. Add its field to the struct of its table, such as `Editor`.
3. Run the tests, and update `docs/settings.md`.
