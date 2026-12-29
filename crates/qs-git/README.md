# qs-git

Git, for the app's window: what has changed, and staging, committing, switching branches and settling conflicts.

It runs your own `git` program and reads what it prints, as Zed and VS Code do. So the window agrees with
`git status`.

- **Layer:** L0 formats.
- **Spec sections:** none. The plan asks for it as requirement UI-19.

| Place | What is there |
| --- | --- |
| `lib.rs` | `Repo`: `status`, `stage`, `commit`, `branches`, `log`, `blame` and the rest. `Repo::discover` finds the repository that a folder is in |
| `diff.rs` | `FileDiff` and its `Hunk`s. A hunk is one run of changed lines, and you can stage one alone |
| `conflict.rs` | The marks that git leaves in a file when two changes meet, and keeping one side or both |

## Tests

The tests run git in repositories that they make for themselves, and compare `Repo::status` with what `git status`
says.
