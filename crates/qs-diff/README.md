# qs-diff

Finds what changed between two lists of lines. The editor shows changes with it, and the changes that an agent
proposes are cut into pieces with it. So you accept or refuse exactly the pieces that you see.

- **Layer:** L0 formats. It depends on no other crate here.
- **Spec sections:** none.

Both functions are in `src/lib.rs`:

- `script` gives the shortest list of steps from one list to the other: keep, remove or add a line. It uses Myers'
  method, as git does. When two texts differ too much, it stops looking for the shortest, so that you never wait.
- `hunks` gathers the steps into runs of changed lines.

It knows nothing of files. A line can be any type that can be compared.

## Tests

For random lists, the steps turn the first into the second, and no list of steps is shorter. Putting in each hunk's
new lines gives the second list.
