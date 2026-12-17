# A mod's descript.ion and bindlist.lst

Prefix: `MODF` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes two small files a mod ships that several engines read, and what QuakeC Studio writes
to them from the project file (L-98, QA-12, QA-15): `descript.ion`, the mod's name in the Mods
menu, and `bindlist.lst`, the mod's own actions in the key setup menu. The readers are
andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd (`Quake/host_cmd.c`, the Mods
menu's list; `Quake/menu.c`, `M_Keys_LoadBindList`, `M_Keys_AddCustomEntry`,
`M_Keys_Populate`, `default_keybinds`) and QuakeSpasm-Spiked,
Shpoike/Quakespasm@4c0c55f7830715cf8670f586c7be01ebce262d23 (`Quake/menu.c`,
`M_Keys_Populate`, `quakebindnames`). vkQuake 1.37.0 took Ironwail's key setup entries ("Added
mod-defined actions to the key bindings menu (from Ironwail)"). Implemented by `qs-workbench`
(`mod_files.rs`); the project's `title` and `[[action]]` tables are PRJ-2.15 and PRJ-2.16.

## MODF-1 descript.ion

**Source:** Ironwail `host_cmd.c`, the Mods menu's list.

### Behaviour

- **MODF-1.1** Ironwail looks for `descript.ion` in the mod's folder under each base directory
  ("`q_snprintf (path, sizeof (path), "%s/%s/descript.ion", com_basedirs[i], name)`"). It takes its
  first non-empty line as the mod's full name ("look for descript.ion file in mod dir and use first
  non-empty line as full name"). White space at the start is skipped (`while (q_isspace
  (*description)) ++description;`). The name ends at the first newline (`end = strchr (description,
  '\n');`). A file whose name is then empty names nothing. "local descript.ion file takes precedence
  add-on server data".
- **MODF-1.2** The project's `title` (PRJ-2.15) is written as the file's whole text, followed
  by one newline, so MODF-1.1 reads it back as the title. A title has no line break and is not
  blank, so the first line is the title and is not empty.

## MODF-2 bindlist.lst

**Source:** Ironwail `menu.c`, `M_Keys_LoadBindList`, `M_Keys_AddCustomEntry`,
`M_Keys_Populate`, `default_keybinds`; QSS `menu.c`, `M_Keys_Populate`, `quakebindnames`.

### Behaviour

- **MODF-2.1** Both engines read the file a line at a time and split each line as a console command
  (`Cmd_TokenizeString (line)`). The first token is the command a key runs (`Cmd_Argv(0)`) and the
  second what the menu calls it (`Cmd_Argv(1)`). A line with no command is skipped. A token in
  double quotes is read up to the next double quote, so a command or a label with a space is written
  in quotes and neither can hold a `"`. QSS reads each line into 1024 bytes (`char line[1024]`,
  `fgets(line, sizeof(line), file)`).
- **MODF-2.2** QSS's list is the file's entries alone, in its order: it adds every line with a
  command (`if (*cmd)`), and only when the file gives none does it list its own
  `quakebindnames` (`if (!numbindnames)`). Those are `+attack`, `impulse 10`, `impulse 12`,
  `+jump`, `+forward`, `+back`, `+left`, `+right`, `+speed`, `+moveleft`, `+moveright`,
  `+strafe`, `+lookup`, `+lookdown`, `centerview`, `+mlook`, `+klook`, `+moveup`, `+movedown`
  and `+voip`.
- **MODF-2.3** Ironwail merges the file's entries with its own list ("we merge the entries in
  bindlist.lst files with the engine-defined ones, whereas QSS/FTE complete replace theirs"):
  - A command `-` is a separator ("bindlist format uses "-" as separator").
  - `+klook` and `+mlook` are skipped ("skip deprecated entries").
  - An entry whose command is one of its own in the movement or the miscellaneous section is
    dropped.
  - The rest are listed where its list's first `*` stands, after the movement section. An entry
    already listed is listed once.

  It ignores the whole file unless every entry it marks `MBF_REQUIRED` is in it ("To avoid having
  bind list files that break QSS/FTE, we mark certain keybinds as required and ignore files without
  them"; "ignoring incomplete bindlist.lst"). The required entries, in its order, are `+forward`
  "Move forward", `+back` "Move backward", `+moveleft` "Move left", `+moveright` "Move right",
  `+jump` "Jump / swim up", `+moveup` "Swim up", `+movedown` "Swim down", `+speed` "Run", `+strafe`
  "Sidestep", `+left` "Turn left", `+right` "Turn right", `+lookup` "Look up", `+lookdown` "Look
  down", `centerview` "Center view", `messagemode` "Text chat" and `+voip` "Voice chat". An entry
  whose command the engine does not have is not shown (`if (!Cmd_Exists (com_token) &&
  !Cmd_AliasExists (com_token)) return;`).
- **MODF-2.4** So that the file works in both, QuakeC Studio writes, one entry a line as `"command"
  "label"`: The entries are, in order:
  - Ironwail's required entries of MODF-2.3 with its labels, in its order;
  - `+attack` "Attack", `impulse 10` "Next weapon" and `impulse 12` "Previous weapon". These are the
    entries of QSS's own list that are neither required nor deprecated, so QSS still lists them;
  - the separator `"-" ""`;
  - each of the project's actions (PRJ-2.16) in the order declared.

  Ironwail reads it whole, every required entry being there, and shows the actions after its
  movement section; QSS shows the file's list as it is.

## MODF-3 Where they are written

**Source:** this project; ADR-0008 (the build output's folder).

### Behaviour

- **MODF-3.1** **Withdrawn** (L-173, #1358): it wrote the files beside a server program with its
  own `output`, which is no longer the folder Play runs (PRJ-3.11). Replaced by MODF-3.4.
- **MODF-3.2** `project.export` packs each of the two files the build output holds into the
  mod's folder of the zip, beside the programs, and neither when the project gives nothing
  for them.
- **MODF-3.3** The check runs after a build whose server program was written. An action whose
  impulse no QuakeC of the project tests gives a warning, because a key bound to it sends an impulse
  the mod does nothing with. The warning is on the action's `[[action]]` table's line of
  `quakec.toml`, counted in the text the project was read from. Each function of the program is read
  in statement order, following the globals that hold a value of the `impulse` field:
  - A `LOAD_F` of the field makes its result one.
  - A plain store (`STORE_*`) of one makes its destination one, and a plain store of anything else
    makes it not.
  - Any other statement that writes a global makes it not.
  - A call passing one as an argument makes the callee's parameter one on entry, followed from call
    to call until nothing changes.

  An impulse is tested in any of these cases:
  - Such a value is compared equal or not equal to it (`EQ_F`, `NE_F`).
  - It lies between a lower bound (`GE` or `GT`) and an upper bound (`LE` or `LT`) that one function
    compares such a value with, on either side of the comparison. id's `ImpulseCommands` tests so:
    `if (self.impulse >= 1 && self.impulse <= 8)`.
  - It is a `CASE`, or within a `CASERANGE`, of the case table a `SWITCH_F` on such a value jumps
    to.

  The other side of a comparison counts only when it is a constant: a global past the reserved ones
  (`RESERVED_OFS`, 28) that no statement writes and no call passes a parameter in. A value of the
  field compared with anything else may test any impulse, so then nothing is warned of. The program
  is read whatever its header CRC, which a mod's own system definitions change (PROGS-15.8). A
  program with no `impulse` field tests none. This is the project's own reading of the program, not
  an engine's rule: no engine checks it.
- **MODF-3.4** `project.build` writes two files into the mod's folder, `build/<mod>/`:
  - `descript.ion`, when the project has a `title`;
  - `bindlist.lst`, when it has one or more actions.

  That is the folder Play runs (PRJ-3.11) and the export packs (MODF-3.2), whatever `output` its
  server module sets (PRJ-3.7). A file the project gives nothing for is not written, and one left
  there by an earlier build is removed, so the folder never holds a stale file.

### Constants

| Constant | Value | Source |
| --- | --- | --- |
| `QSS_LINE_BUFFER` | 1024 | QSS `menu.c`, `M_Keys_Populate` (`char line[1024]`) |
