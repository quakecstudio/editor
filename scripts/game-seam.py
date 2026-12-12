#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""List every place a crate branches on the game, for docs/audits/game-seam.md (L-127).

    scripts/game-seam.py [--rows] [--dropped] [--candidates] [<root>]

A game type is an enum outside test code that tells the games or their mission packs apart,
listed in GAME_TYPES; `--candidates` lists every enum with a variant named after one, which
GAME_TYPES and NOT_GAME_TYPES between them must cover; it fails on one neither lists. An accessor in ACCESSORS hands out one
game's state as an `Option`. A branch is a `match` with an arm on a game type's variant, an
`if let`, `while let` or `let ... else` on one, `==` or `!=` against one, a `matches!` naming
one, a call of an accessor, or a read through `self` of a field in OPTION_FIELDS. A `Self::`
variant counts inside an `impl` of the game type.
Test code is left out: `tests.rs`, `tests/` directories and modules under `#[cfg(test)]`.
Needs ast-grep 0.51 or later on the path.

Prints the summary tables; with --rows every site as a Markdown table row too, and with
--dropped the candidate sites that named no game type's variant.
"""
import collections
import functools
import json
import pathlib
import re
import subprocess
import sys
import tomllib

# Each game type by its crate and name, and what its branches decide: a game rule (what the
# server and the QuakeC see, and the formats they read), the look (drawing, sound, menus and
# the feel of the client), or the choice (telling which game is installed or asked for, and
# handing each crate its own type). A type some crates read for one and some for another
# gives its class by crate.
GAME_TYPES = {
    ("qs-bsp", "BspFormat"): "rule",
    ("qs-mdl", "MdlRules"): "rule",
    ("qc-progs", "Definitions"): "rule",
    ("qc-progs", "Game"): "rule",
    ("qc-progs", "TargetFormat"): "rule",
    ("qc-progs", "Format"): "rule",
    ("qs-vfs", "Rules"): "choice",
    ("qs-vfs", "GameEdition"): "choice",
    ("qs-vfs", "MissionPack"): {"qs-sim": "rule", "qs-client": "look", "qs-render": "look",
                                "*": "choice"},
    ("qs-install", "Title"): "choice",
    ("qs-install", "Edition"): "choice",
    ("qs-install", "Release"): "choice",
    ("qs-sim", "Inhibit"): "rule",
    ("qs-sim", "ParseRules"): "rule",
    ("qs-sim", "Lifecycle"): "rule",
    ("qs-sim", "SwimScale"): "rule",
    ("qs-sim", "ProtocolVersion"): "rule",
    ("qs-client", "RefdefBounds"): "look",
    ("qs-client", "Dialect"): "look",
    ("qs-client", "CrossPixmap"): "look",
    ("qs-client", "DriftRules"): "look",
    ("qs-client", "ViewGame"): "look",
    ("qs-client", "ConsoleFont"): "look",
    ("qs-client", "BarLayout"): "look",
    ("qs-client", "MissionPacks"): "look",
    ("qs-client", "MissionPack"): "look",
    ("qs-client", "StyleRates"): "look",
    ("qs-client", "ParticleTexture"): "look",
    ("qs-client", "Link"): "look",
    ("qs-client", "ColorPoint"): "look",
    ("qs-render", "ModelGame"): "look",
    ("qs-render", "Turn"): "look",
    ("qs-render", "SkinUpload"): "look",
    ("qs-render", "GlowingColours"): "look",
    ("qs-render", "Liquids"): "look",
    ("qs-render", "Glyphs"): "look",
    ("qs-render", "Look"): "look",
    ("qs-game", "GameDefinition"): "choice",
    ("qs-game", "LookArg"): "choice",
    ("qs-game", "Played"): "choice",
    ("qs-game", "EntSearch"): "choice",
}

# Enums whose variants name a game but which choose no game's behaviour, and why.
NOT_GAME_TYPES = {
    ("quakec-ide", "TemplateArg"): "a starter project's name",
    ("qs-templates", "Template"): "a starter project's name",
    ("qc-vm", "Instruction"): "an opcode the program holds; Hexen II's are only in its programs",
    ("qs-map-bsp", "Rotation"): "how a map's brushes turn; Hipnotic's entities' way is one",
    ("qs-map-bsp", "Game"): "ericw-tools' `gamedef_t`, Quake its only variant",
    ("qs-vfs", "VfsError"): "an error that names a missing Hexen II file",
    ("qc-project", "Target"): "the engine a module is compiled for, not the game",
    ("qc-lexer", "Output"): "how a string literal is written, `Quake` its plain form",
    ("qs-client", "EffectRun"): "a Hexen II effect; the earthquake is named `Quake`",
    ("qs-client", "Hexen2ParticleType"): "a Hexen II particle's motion",
    ("qc-builtins", "EffectShape"): "a Hexen II effect, `CE_QUAKE` among them",
    ("qc-builtins", "EffectParams"): "a Hexen II effect, `CE_QUAKE` among them",
}

# Accessors that give one game's state, `None` or `false` under any other game, by the crate
# that declares each: a call is a branch in that crate or one that depends on it.
ACCESSORS = {
    "hexen2_state": "qs-client", "hexen2_state_mut": "qs-client",
    "quake_world_state": "qs-client", "hexen2": "qs-sim", "hexen2_mut": "qs-sim",
    "quake_world": "qs-sim", "quake_world_mut": "qs-sim", "is_hexen2": ("qs-client", "qc-progs"),
}

# Fields that hold one game's state, `None` under any other game, by the crate and struct
# that declares them: reading one through `self` in that struct's impl is a branch.
OPTION_FIELDS = {
    ("qs-client", "Client"): ("hexen2", "quake_world"),
    ("qs-sim", "SpawnParms"): ("quakeworld",),
}

# The class of a branch in each crate: the rules run in the formats, the VM, the compiler and
# the server; the look in the client and the renderer. The host (qs-game) reads both kinds of
# type to choose which crate's path runs, so a rule type read there is a choice.
CRATE_CLASS = {"qs-sim": "rule", "qs-client": "look", "qs-render": "look", "qs-game": "choice"}

GAME_VARIANT = r"^(Quake|QuakeWorld|Hexen2|Hexen2V1\d\d|Uhexen2|Hipnotic|Rogue)$"
SCOPED = r"(^|[^\w])(\w+::)*[A-Z]\w*::[A-Z]\w*"
NOT_TEST = {"not": {"inside": {"kind": "mod_item", "stopBy": "end",
                               "follows": {"kind": "attribute_item", "regex": r"cfg\(test\)"}}}}


def rules():
    names = "|".join(sorted({name for _, name in GAME_TYPES}))
    arm = {"kind": "match_block", "has": {"kind": "match_arm", "has": {
        "kind": "match_pattern", "regex": SCOPED}}}
    yield "match", {"kind": "match_expression", "has": arm}
    yield "arm", {"kind": "match_pattern", "regex": SCOPED}
    let_else = {"kind": "let_declaration", "has": {"field": "alternative", "kind": "block"}}
    yield "let", {"any": [{"kind": "let_condition"}, let_else], "regex": SCOPED}
    yield "compare", {"kind": "binary_expression", "has": {"field": "operator",
                                                           "regex": r"^[!=]=$"},
                      "regex": SCOPED}
    yield "matches!", {"kind": "macro_invocation", "regex": r"^matches!"}
    yield "accessor", {"kind": "call_expression", "has": {
        "field": "function", "kind": "field_expression",
        "has": {"field": "field", "regex": rf"^({'|'.join(ACCESSORS)})$"}}}
    yield "made", {"any": [{"kind": "scoped_identifier"}, {"kind": "scoped_type_identifier"}],
                   "regex": rf"(^|::)({names})::[A-Z]\w*$",
                   "not": {"inside": {"stopBy": "end", "any": [
                       {"kind": "match_pattern"}, {"kind": "use_declaration"},
                       {"kind": "let_condition"}, {"kind": "macro_invocation"},
                       {"kind": "binary_expression", "regex": "^[^\\n]*[!=]="},
                       {"kind": "tuple_struct_pattern"}, {"kind": "struct_pattern"}]}}}
    fields = "|".join(sorted({f for names in OPTION_FIELDS.values() for f in names}))
    yield "field", {"kind": "field_expression", "regex": rf"^self\.({fields})$"}
    holders = "|".join(sorted({name for _, name in OPTION_FIELDS}))
    yield "holder", {"kind": "impl_item", "has": {"field": "type", "regex": rf"^({holders})$"}}
    yield "impl", {"kind": "impl_item", "has": {"field": "type", "regex": rf"^({names})$"}}
    yield "enum", {"kind": "enum_item", "has": {"kind": "enum_variant_list", "has": {
        "kind": "enum_variant", "has": {"field": "name", "regex": GAME_VARIANT}}}}


def scan(root):
    """Every hit of every rule: (rule, file, first line, byte range, text)."""
    docs = [json.dumps({"id": f"{kind}-{n}", "language": "rust",
                        "rule": {"all": [rule, NOT_TEST]}})
            for n, (kind, rule) in enumerate(rules())]
    rule_file = root.resolve() / ".game-seam-rules.yml"
    rule_file.write_text("\n---\n".join(docs) + "\n")
    try:
        run = subprocess.run(
            ["ast-grep", "scan", "-r", str(rule_file), "--json=stream", "crates", "apps"],
            cwd=root, check=False, capture_output=True, text=True)
    finally:
        rule_file.unlink()
    if run.returncode != 0:
        sys.exit(run.stderr)
    hits = []
    for line in run.stdout.splitlines():
        hit = json.loads(line)
        file = hit["file"]
        if "/tests/" in file or file.endswith("/tests.rs") or "/benches/" in file:
            continue
        span = hit["range"]["byteOffset"]
        hits.append((hit["ruleId"].rsplit("-", 1)[0], file, hit["range"]["start"]["line"] + 1,
                     (span["start"], span["end"]), hit["text"]))
    return hits


def variants(root):
    """Each game type's variants, read from its declaration in its crate."""
    found = {}
    for crate, name in GAME_TYPES:
        for source in sorted((root / "crates" / crate / "src").rglob("*.rs")):
            body = re.search(rf"\benum {name}\b[^{{]*\{{\n(.*?)\n\}}", source.read_text(), re.S)
            if body:
                found[(crate, name)] = set(re.findall(r"^    (\w+)\b", body.group(1), re.M))
                break
        else:
            sys.exit(f"no enum {name} in {crate}")
    return found


def innermost(spans, file, at):
    """The value of the innermost of `spans` (file, range, value) holding byte `at` of `file`."""
    best = None
    for span_file, (start, end), value in spans:
        if span_file == file and start <= at < end and (best is None or start > best[0]):
            best = (start, value)
    return best[1] if best else None


class Inventory:
    def __init__(self, root):
        self.root = root
        self.layers = tomllib.loads((root / "layers.toml").read_text())["crates"]
        self.variants = variants(root)
        self.crates = {}

    def crate(self, file):
        top = "/".join(file.split("/")[:2])
        if top not in self.crates:
            manifest = tomllib.loads((self.root / top / "Cargo.toml").read_text())
            self.crates[top] = manifest["package"]["name"]
        return self.crates[top]

    @functools.cache
    def aliases(self, file):
        """The names `file`'s `use` declarations give types, `use a::Game as GameKind`."""
        text = (self.root / file).read_text()
        return {alias: name for block in re.findall(r"\buse [^;]*;", text)
                for name, alias in re.findall(r"\b(\w+) as (\w+)\b", block)}

    @functools.cache
    def imports(self, file):
        """The crate each type name `file`'s `use` declarations bring in comes from."""
        text = (self.root / file).read_text()
        found = {}
        for root, rest in re.findall(r"\buse (\w+)::([^;]*);", text):
            home = root.replace("_", "-")
            if home not in self.layers:
                home = self.crate(file)
            for name in re.findall(r"\b([A-Z]\w*)\b", rest):
                found[name] = home
        return found

    @functools.cache
    def enums(self, crate):
        """The names of the enums `crate` declares."""
        top = next(t for t, name in self.crates.items() if name == crate)
        return {name for source in (self.root / top / "src").rglob("*.rs")
                for name in re.findall(r"\benum (\w+)", source.read_text())}

    def types_in(self, text, owner, file):
        """The game types whose variants `text` names, `Self::` as `owner`'s. A name is the
        crate's own enum when it declares one, else the game type of that name and variant;
        a path through a crate (`qc_progs::Game::Quake`) is that crate's."""
        read = set()
        crate = self.crate(file)
        aliases = self.aliases(file)
        for path, name, variant in re.findall(r"(?<![\w:])((?:\w+::)*?)(\w+)::(\w+)\b(?!::)",
                                              text):
            name = aliases.get(name, name)
            if name == "Self":
                if owner and variant in self.variants[owner]:
                    read.add(owner)
                continue
            through = path.split("::")[0].replace("_", "-") if path else None
            if through in ("crate", "super", "self"):
                through = crate
            elif through not in self.layers:
                through = self.imports(file).get(name)
                if through is None and name in self.enums(crate):
                    through = crate
            keys = [k for k in self.variants if k[1] == name and variant in self.variants[k]
                    and (through is None or k[0] == through)]
            if len(keys) == 1:
                read.add(keys[0])
        return read

    def declarer(self, crate, declarers):
        """Which of `declarers` `crate` is or depends on, if any."""
        declarers = (declarers,) if isinstance(declarers, str) else declarers
        if crate in declarers:
            return crate
        top = next(t for t, name in self.crates.items() if name == crate)
        manifest = (self.root / top / "Cargo.toml").read_text()
        return next((d for d in declarers if re.search(rf"^{d}\s*=", manifest, re.M)), None)

    @staticmethod
    def klass(key, crate):
        value = GAME_TYPES[key]
        return value.get(crate, value["*"]) if isinstance(value, dict) else value

    def sites(self, hits):
        impls = []
        for kind, file, _, span, text in hits:
            if kind == "impl":
                name = re.match(r"impl(?:<[^>]*>)?\s+(?:[\w:<>]+\s+for\s+)?(\w+)", text)
                key = (self.crate(file), name.group(1)) if name else None
                if key in GAME_TYPES:
                    impls.append((file, span, key))
        holders = []
        for kind, file, _, span, text in hits:
            if kind == "holder":
                name = re.match(r"impl(?:<[^>]*>)?\s+(?:[\w:<>]+\s+for\s+)?(\w+)", text)
                key = (self.crate(file), name.group(1)) if name else None
                if key in OPTION_FIELDS:
                    holders.append((file, span, key))
        matches = [(file, span, []) for kind, file, _, span, _ in hits if kind == "match"]
        for kind, file, _, span, text in hits:
            if kind == "arm":
                home = innermost(matches, file, span[0])
                if home is not None:
                    home.append(text)
        rows, dropped = [], []
        for kind, file, line, span, text in hits:
            if kind in ("arm", "impl", "enum", "made", "holder"):
                continue
            crate = self.crate(file)
            if self.layers.get(crate) in ("tests", "tooling"):
                continue
            owner = innermost(impls, file, span[0])
            whole = text
            if kind == "match":
                text = "\n".join(innermost(matches, file, span[0]) or [])
            elif kind == "let":
                text = re.split(r"\s=\s", text, maxsplit=1)[0]
            if kind == "field":
                holder = innermost(holders, file, span[0])
                field = text.split(".", 1)[1]
                if holder is None or field not in OPTION_FIELDS[holder]:
                    continue
                rows.append((crate, file, line, kind, f"{holder[1]}.{field}", "outside",
                             CRATE_CLASS.get(crate, "rule")))
                continue
            if kind == "accessor":
                name = re.findall(rf"\.({'|'.join(ACCESSORS)})\s*\(", text)[-1]
                home = self.declarer(crate, ACCESSORS[name])
                if home is None:
                    dropped.append(f"{file}:{line} {kind}")
                    continue
                klass = CRATE_CLASS.get(crate, CRATE_CLASS.get(home, "rule"))
                rows.append((crate, file, line, kind, f"{name}()", "outside", klass))
                continue
            read = self.types_in(text, owner, file)
            if not read:
                if kind != "matches!":
                    dropped.append(f"{file}:{line} {kind}")
                continue
            first = owner if owner in read else sorted(read, key=lambda k: k[1])[0]
            names = [first[1]] + sorted(k[1] for k in read if k != first)
            home = "impl" if owner == first else "outside"
            made = sorted(k[1] for k in self.types_in(whole, owner, file) - read
                          if kind == "match")
            klass = self.klass(first, crate)
            if klass == "rule" and CRATE_CLASS.get(crate) == "choice":
                klass = "choice"
            if made:
                names.append("to " + ", ".join(made))
            rows.append((crate, file, line, kind, ", ".join(names), home, klass))
        rows.sort(key=lambda r: (self.layers.get(r[0], "?"), r[0], r[1], r[2]))
        return rows, dropped

    def made(self, hits):
        """Where each game type's variants are built: in its own impl, elsewhere in its own
        crate, and in another crate."""
        impls = []
        for kind, file, _, span, text in hits:
            if kind == "impl":
                name = re.match(r"impl(?:<[^>]*>)?\s+(?:[\w:<>]+\s+for\s+)?(\w+)", text)
                key = (self.crate(file), name.group(1)) if name else None
                if key in GAME_TYPES:
                    impls.append((file, span, key))
        counts = collections.defaultdict(collections.Counter)
        for kind, file, _, span, text in hits:
            crate = self.crate(file)
            if kind != "made" or self.layers.get(crate) in ("tests", "tooling"):
                continue
            owner = innermost(impls, file, span[0])
            for key in self.types_in(text, owner, file):
                where = ("impl" if owner == key else "crate" if crate == key[0] else crate)
                counts[key][where] += 1
        return counts

    def candidates(self, hits):
        for kind, file, line, _, text in hits:
            if kind == "enum":
                name = re.search(r"\benum (\w+)", text).group(1)
                key = (self.crate(file), name)
                state = ("game type" if key in GAME_TYPES
                         else NOT_GAME_TYPES.get(key, "NOT CLASSIFIED"))
                yield f"{file}:{line} {name}: {state}"


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    root = pathlib.Path(args[0] if args else ".")
    inventory = Inventory(root)
    hits = scan(root)
    if "--candidates" in sys.argv:
        found = list(inventory.candidates(hits))
        print(*found, sep="\n")
        if any(line.endswith("NOT CLASSIFIED") for line in found):
            sys.exit("an enum with a game-named variant is in neither list")
        return
    rows, dropped = inventory.sites(hits)
    layer = inventory.layers.get
    by_class = collections.Counter(r[6] for r in rows)
    print(f"{len(rows)} branch sites in {len({r[0] for r in rows})} crates: "
          + ", ".join(f"{n} {c}" for c, n in sorted(by_class.items())))
    print()
    print("| Layer | Crate | Sites | In the type's own impl | Rule | Look | Choice |")
    print("| --- | --- | --- | --- | --- | --- | --- |")
    per_crate = collections.defaultdict(list)
    for r in rows:
        per_crate[r[0]].append(r)
    for crate, sites in sorted(per_crate.items(), key=lambda kv: (layer(kv[0], "?"), kv[0])):
        count = collections.Counter(s[6] for s in sites)
        inside = sum(1 for s in sites if s[5] == "impl")
        print(f"| {layer(crate, '?')} | {crate} | {len(sites)} | {inside} | {count['rule']} | "
              f"{count['look']} | {count['choice']} |")
    print()
    print("| Type or accessor | Sites | Outside its impl | Crates that branch on it |")
    print("| --- | --- | --- | --- |")
    per_type = collections.defaultdict(list)
    for r in rows:
        per_type[r[4].split(", ")[0]].append(r)
    for name, sites in sorted(per_type.items(), key=lambda kv: (-len(kv[1]), kv[0])):
        outside = sum(1 for s in sites if s[5] == "outside")
        crates = ", ".join(sorted({s[0] for s in sites}))
        print(f"| `{name}` | {len(sites)} | {outside} | {crates} |")
    print()
    print("| Type | Built in its own crate | Built in other crates |")
    print("| --- | --- | --- |")
    for (crate, name), where in sorted(inventory.made(hits).items(), key=lambda kv: kv[0][1]):
        others = ", ".join(f"{c} {n}" for c, n in sorted(where.items())
                           if c not in ("impl", "crate"))
        print(f"| `{name}` ({crate}) | {where['crate']} | {others or 0} |")
    if "--dropped" in sys.argv:
        print("\nNamed no game type's variant:", *dropped, sep="\n")
    if "--rows" in sys.argv:
        print()
        print("| Layer | Crate | Site | Branch | Reads | Where | Class |")
        print("| --- | --- | --- | --- | --- | --- | --- |")
        for crate, file, line, kind, read, home, klass in rows:
            print(f"| {layer(crate, '?')} | {crate} | `{file}:{line}` | {kind} | `{read}` | "
                  f"{home} | {klass} |")


if __name__ == "__main__":
    main()
