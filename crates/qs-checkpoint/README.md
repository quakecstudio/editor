# qs-checkpoint

Keeps copies of a project, so that you can go back to one. The built-in agent makes one before it changes your files.

A checkpoint is a git commit, in a repository of its own. Your project's history does not show it, and `git gc` in
your project does not remove it. It works for a project that does not use git, too.

- **Layer:** L0 formats.
- **Spec sections:** none. The plan asks for it as requirement AGT-4.

Everything is in `src/lib.rs`. A `Store` holds one project's checkpoints:

- `Store::create` copies every file of the project, but not `.git`, `.quakec-studio` or `build/`.
- `Store::restore` makes the project as it was. It also **removes** each file that the checkpoint does not have.
- `Store::list` lists them.

The store is in `.git/quakec-studio/checkpoints`, or in `.quakec-studio/checkpoints` when there is no git. Git can
read it:

```bash
git --git-dir .git/quakec-studio/checkpoints log refs/checkpoints/1
```

The commands that people and agents use are `checkpoint.*`, in [`qs-workbench`](../qs-workbench/README.md).

## Tests

For random files, going back gives exactly the files that there were. `git fsck` finds nothing wrong with a store.
