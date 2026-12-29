# qc-sema

The part of the QuakeC compiler that understands a program. It reads a module's files and works out what each
name means, what type each expression has, and what is wrong with the code. A module is the set of files that make
one `progs.dat`.

The editor, the language server and the compiler all ask this crate. So the errors that you see while you type are
the errors that a build reports. It writes no code: [`qc-codegen`](../qc-codegen/README.md) turns its answers into
a `progs.dat`.

It follows three compilers, and a project says which one it is written for:

- id's `qcc`, which Quake was built with. The code calls this the vanilla profile.
- FTEQCC, which most mods use today and which adds a lot to the language.
- GMQCC, in the places where it differs from FTEQCC.

Much of the code follows those compilers' C. A file that does so names the C functions in its header, and a comment
such as `FTEF-32.9` names the statement in [`docs/spec/`](../../docs/spec/README.md) that the code carries out.

- **Layer:** L3 semantics.
- **Spec sections:** QC-9 to QC-19 of [`language.md`](../../docs/spec/language.md), the diagnostics of
  [`language-diagnostics.md`](../../docs/spec/language-diagnostics.md), and the FTEQCC and GMQCC forms of both in the
  [`dialect-*.md`](../../docs/spec/README.md) files. [`inventory-l3.md`](../../docs/spec/inventory-l3.md) lists each C
  function and the file here that does its work.
- **Design:** [`semantic-model.md`](../../docs/design/semantic-model.md) says why the crate has this shape.

## Three words to know

- A **`Db`** holds the text of every file and remembers what it worked out about each. Other crates start here.
- A **`ModuleIndex`** is the answer for one module: its definitions, what each name refers to, and the problems found.
- A **`TypedBody`** is one function's code after it is checked, as a tree. Each expression in it has its type, the
  definition that it names, and the engine instruction chosen for it.

## From a file to an answer

You type a letter in `weapons.qc`:

1. The editor gives the new text to `Db::set_file` and calls `Db::analyze_module`.
2. `expand.rs` runs the preprocessor over the module's files in order, because a macro in one file changes the files
   after it. It keeps a map from the expanded text back to each source file.
3. Each file whose expanded text changed is parsed again. `lower/` turns its syntax tree into a plain list of what
   the file declares, `FileDecls`. The other files keep their old lists.
4. `resolve/` goes through every file's list in order, as the compilers do, and adds each definition to the
   `ModuleIndex`. A name means what was declared before it. The file `resolve/resolver.rs` has this walk,
   `Resolver::pass`.
5. When the walk meets a function's body, `resolve_body` in `resolve/body.rs` finds what the body's names refer to.
   Then `check_body` in `check/mod.rs` types each expression and checks each statement. The result is the
   function's `TypedBody`.
6. Every problem found on the way is a `FileDiagnostic` at a place in a source file, and `ModuleAnalysis` holds them
   all.

FTEQCC can read a module twice, so that a function may be used above the line that declares it. `resolve/sources.rs`
decides that, and `Pass` names the two readings.

## Where things are

| Place | What is there |
| --- | --- |
| `db.rs` | `Db`: the files, what is remembered of each, and `analyze_module` |
| `expand.rs` | Running the preprocessor, and finding the way back to the source |
| `lower/` | What one file declares, before any name is looked up |
| `lower/decl.rs`, `lower/types.rs`, `lower/body.rs` | Its declarations, its types (structs, classes, enums), and its functions' bodies |
| `resolve/mod.rs`, `resolve/resolver.rs` | Reading a module's files in order |
| `resolve/index.rs` | `ModuleIndex`, the result |
| `resolve/global.rs`, `resolve/init.rs` | Declaring a name outside a function, declaring it again, and its first value |
| `resolve/body.rs` | A body's parameters, locals and names |
| `resolve/scope.rs` | Looking a name up |
| `resolve/types/` | The types that a module makes, and how big each one is |
| `resolve/profile.rs` | Each rule that `qcc` and FTEQCC disagree on, as a named question |
| `resolve/check_env.rs` | What the checks may ask of the resolver |
| `check/` | Checking a body as FTEQCC does, a file for each kind of expression and for statements |
| `check/vanilla.rs` | Checking a body as id's `qcc` does |
| `check/fold.rs` | Working out an expression of constants |
| `check/emulate.rs` | What FTEQCC writes when the engine has no instruction for an operation, as far as its warnings need |
| `cast.rs` | Turning a value of one type into another |
| `tree.rs`, `ty.rs`, `symbol.rs` | The typed tree, types, and definitions |
| `order.rs` | A file's declarations as `qc-codegen` reads them |
| `nav.rs` | Go to definition and find references |
| `intrinsic.rs`, `resolve/generation.rs` | GMQCC's own functions, and the warnings that it gives as it writes code |

## Where to add things

| To add | Go to |
| --- | --- |
| A check that needs an expression's type | The file for that kind of expression in `check/` |
| A check of a declaration | `resolve/global.rs`, or `resolve/types/` for a type |
| A rule that differs between the compilers | A question on `Profile`, in `resolve/profile.rs` |
| A kind of declaration | `lower/decl.rs` or `lower/types.rs`, then its part of `resolve/` |
| A function that the compiler works out itself | `check/call/intrinsic.rs` |

Find the C function first, and its row in [`inventory-l3.md`](../../docs/spec/inventory-l3.md). Then write the spec
statement, the test and the code, in that order.

## What it does not do

- It writes no `progs.dat` and gives nothing a place in memory.
- It does not follow every expression that FTEQCC accepts. A body with one that it cannot follow has an `Omission`,
  which says what the expression is.

## Tests

- The unit tests are in `src/tests/`, with a folder for each spec file. The cases recorded from the real FTEQCC are
  `.jsonl` files beside the test that reads them.
- Two rules are tested on random programs: every problem is at a place in a source file, and an edit gives the same
  answer as reading everything again.
- `cargo xtask sema-corpus` compares whole codebases with recorded answers and with the progs of the real compilers.
- `cargo xtask fuzz qc-sema` feeds it random bytes.

GMQCC's MIT notice is in [`LICENSE-gmqcc.txt`](LICENSE-gmqcc.txt).
