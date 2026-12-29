# qs-paths

Says where files belong on macOS, Windows and Linux: our settings, data, caches and logs, and the folders of game
shops and fonts. No other crate works out a path in the user's home folder.

- **Layer:** L0 formats. It depends on no other crate here.
- **Spec sections:** PRJ-4.15 of [`project-file.md`](../../docs/spec/project-file.md).
- **Decision:** [ADR-0011](../../docs/adr/0011-app-directories.md) says which folders we use.

| Ask | For | File |
| --- | --- | --- |
| `current` | Our own folders, as `AppDirs` | `lib.rs` |
| `AppDirs::app_socket` | Where a running app listens for commands from another program | `lib.rs` |
| `current_store_dirs` | Where Steam, GOG and Heroic keep games | `stores.rs` |
| `current_font_dirs` | Where the system keeps its fonts | `fonts.rs` |
| `lexical`, `lies_under` | Working out `..` in a path, and whether a path stays inside a folder | `lib.rs` |
| `read_regular_file` | Reading a file that a project names. It refuses a device, which could be read for ever | `read.rs` |
| `collect_paths`, `absolute_paths` | The paths in a command's parameters, so that an agent's rights can be checked | `arguments.rs` |

The functions that start with `current` ask the system that you are on. Beneath them are functions that are told the
system, and the tests use those to check all three on any computer.
