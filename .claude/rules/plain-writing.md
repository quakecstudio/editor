# Plain writing

Read before writing or changing a Markdown file, a spec statement, a command's description or a
message. The reader is someone new to the project. [`docs/audits/readability.md`](../../docs/audits/readability.md)
records the files of `docs/` read against these rules.

## Sentences

1. **One idea to a sentence.** A second idea is a second sentence. A semicolon that joins two ideas
   is a full stop.
2. **Say who does what, first.** Start with the thing the sentence is about and what it does. A
   reason follows in its own sentence, starting with "So" or "because".
3. **Conditions and exceptions are a list**, not nested clauses. Write the rule, then "with two
   exceptions:" or "when both of these hold:", then one condition to an item. Say whether the
   items are all needed or any one is enough.
4. **Steps in an order are a list in that order.** Say "in order" when the order matters.
5. **Every "it" and "one" has one clear meaning.** When a sentence or the one before it names two
   things, repeat the name.
6. **A term is explained where it is first used**, in a few words or by a link to the statement
   that defines it.
7. **Over 40 words is too long**, unless the sentence is a plain list of names or a quotation of
   source code. Split it.

## What a rewrite must not change

- A statement keeps its ID and what it requires ([`docs/spec/README.md`](../../docs/spec/README.md)).
  A change of meaning is a new statement.
- A quotation of a source stays as it is, byte for byte.
- An ADR changes in wording only, never in its decision.
- A generated file (`docs/commands.md`, `docs/keymap.md`, `docs/compatibility.md`) is changed at
  the text it is generated from.

## Markdown that breaks a sentence

- No wrapped line starts with `- `, `* `, `+ ` or a number and a full stop, or it becomes a list
  item. This happens when a formula such as `a * b` is wrapped.
- A list that belongs to a spec statement is indented under it, and text after the list has a
  blank line before it.

## An example

Before:

> A bot walks a route a place at a time, and when it comes to one that a door stands in it waits,
> unless it is locked, until it opens, or goes round it.

After:

> A bot walks a route a place at a time. At a place where a door stands, the bot does one of these:
>
> - It waits until the door opens, when the door is not locked.
> - It goes round the door, when the door is locked.
