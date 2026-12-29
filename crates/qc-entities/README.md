# qc-entities

What a map's entities mean to a mod's code. In a map, an entity has a class name, such as `monster_ogre`, and some
keys, such as `angle`. The engine starts an entity by calling the QuakeC function with the class's name. So the code
itself says which classes there are and which keys each one reads.

The map editor uses this crate to list the classes, to offer the right keys, and to check a map.

- **Layer:** L4 bridges. It reads the code that [`qc-codegen`](../qc-codegen/README.md) makes for each function.
- **Spec sections:** MAP-8 of [`map.md`](../../docs/spec/map.md), and EDICT-8 of
  [`edicts.md`](../../docs/spec/edicts.md).

## The classes a mod defines: `entities.rs`

1. `ModuleCode` works out the code of a module's functions once. Everything below reads it.
2. `EntityClass::of_module` finds the functions that start an entity, and gives a class for each. A class has its
   keys, their first values, its flags, its model and its size. The text comes from the comments in the code.
3. `Fgd` writes the classes as an FGD file, which other map editors read.

A `Key` also knows some of what its value is for. It can name other entities to set off, or a map, a model or a sound.
So the editor can offer a list to choose from.

A function with an error in it still gives a class. Only what the broken statement does is missing.

The parts are in `entities/`:

| Place | What is there |
| --- | --- |
| `class.rs` | Finding the classes, and which fields each one's code reads and writes |
| `comment.rs` | The `/*QUAKED*/` comments that describe a class in id's code |
| `call.rs` | The calls that a function makes, and what it passes |
| `key.rs` | What a key's value is for |
| `fgd.rs` | `Fgd` |

## Checking a map: `map_check.rs`

`EntitySchema::of_module` holds what the engine will look for, and `EntitySchema::check` compares a map with it. It
reports these:

- a class name that no function has, or a key that no field has, with the closest name that there is;
- a value that its field cannot hold;
- a target that nothing has, or a target name that nothing uses.

## Tests

`cargo xtask entity-corpus` compares the classes of id's code and the rerelease's with recorded lists.
