#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""List every place a crate branches on the game or its engine, for docs/audits/game-seam.md (L-127).

    scripts/game-seam.py [--rows] [--dropped] [--candidates] [--check] [<root>]

A game type is an enum outside test code that tells the games, their mission packs or their engines
apart, listed in GAME_TYPES. It is also the struct in PROFILE, a game with its engine: a value one
of its constructors makes, and a pattern of its fields, count as its variants.
`--candidates` lists every enum with a variant named after one, which GAME_TYPES and
NOT_GAME_TYPES between them must cover; it fails on one neither lists. An accessor in ACCESSORS
hands out one game's state as an `Option`. A branch is a `match` with an arm on a game type's
variant, an `if let`, `while let` or `let ... else` on one, `==` or `!=` against one, a `matches!`
naming one, a call of an accessor, or a read of a field in OPTION_FIELDS (through `self` in its
struct's impl, or used as an `Option` anywhere). A `Self::` variant counts inside an `impl` of the
game type. Test code is left out: `tests.rs`, `tests/` directories, and modules under
`#[cfg(test)]`, inline or in files of their own. Needs Python 3.11 or later (`tomllib`) and
ast-grep 0.51 or later on the path.

Prints the summary tables; with --rows every site as a Markdown table row too, and with
--dropped the candidate sites that named no game type's variant. With --check it prints
nothing but the branches a new game or engine would pass silently (ADR-0033) and fails if there is one:
any site outside its type's own impl that is not a `match`, a `match` with an arm that takes
any value (`_`, a binding or `x @ ...`, guarded or not), and an
enum `--candidates` would refuse. `cargo xtask conventions` runs it. A crate of GAME_TYPES that
is not under <root> has nothing to find.
"""
import collections
import functools
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import tomllib

# Each game type by its crate and name, and what its branches decide: a game rule (what the
# server and the QuakeC see, and the formats they read), the look (drawing, sound, menus and
# the feel of the client), or the choice (telling which game is installed or asked for, and
# handing each crate its own type). A type some crates read for one and some for another
# gives its class by crate.
GAME_TYPES = {
    ("qs-bsp", "BspFormat"): "rule",
    ("qs-sim", "MoveRules"): "rule",
    ("qs-mdl", "MdlRules"): "rule",
    ("qc-progs", "Definitions"): "rule",
    ("qc-progs", "Game"): {"qs-game": "choice", "*": "rule"},
    ("qc-progs", "Engine"): "rule",
    ("qc-progs", "GameProfile"): "rule",
    ("qc-progs", "TargetFormat"): "rule",
    ("qc-progs", "Format"): "rule",
    ("qc-builtins", "BuiltinSet"): "rule",
    ("qs-vfs", "Rules"): "choice",
    ("qs-vfs", "GameEdition"): "choice",
    ("qs-vfs", "MissionPack"): {"qs-sim": "rule", "qs-client": "look", "qs-render": "look",
                                "*": "choice"},
    ("qs-install", "Title"): "choice",
    ("qs-install", "Edition"): "choice",
    ("qs-install", "Release"): "choice",
    ("qs-engine", "Flavour"): "choice",
    ("qs-workbench", "GameName"): "choice",
    ("qs-map-gen", "Roster"): "rule",
    ("qs-map-edit", "PlayerBox"): "rule",
    ("qs-sim", "Inhibit"): "rule",
    ("qs-sim", "ParseRules"): "rule",
    ("qs-sim", "Lifecycle"): "rule",
    ("qs-sim", "KeptLevel"): "rule",
    ("qs-sim", "GameBody"): "rule",
    ("qs-sim", "SwimScale"): "rule",
    ("qs-sim", "ProtocolVersion"): "rule",
    ("qs-sim", "MoveTypes"): "rule",
    ("qs-sim", "MoverSounds"): "rule",
    ("qs-sim", "Monsters"): "rule",
    ("qs-client", "RefdefBounds"): "look",
    ("qs-client", "Dialect"): "look",
    ("qs-client", "CrossPixmap"): "look",
    ("qs-client", "DriftRules"): "look",
    ("qs-client", "ViewGame"): "look",
    ("qs-client", "ConsoleFont"): "look",
    ("qs-client", "BarLayout"): "look",
    ("qs-client", "PlayerReading"): "look",
    ("qs-client", "MissionPacks"): "look",
    ("qs-client", "MissionPack"): "look",
    ("qs-client", "StyleRates"): "look",
    ("qs-client", "ParticleTexture"): "look",
    ("qs-client", "Link"): "look",
    ("qs-client", "ColorPoint"): "look",
    ("qs-client", "GameState"): {"qs-game": "choice", "*": "look"},
    ("qs-client", "GameStateMut"): {"qs-game": "choice", "*": "look"},
    ("qs-client", "MenuLook"): "look",
    ("qs-render", "ModelGame"): "look",
    ("qs-render", "Turn"): "look",
    ("qs-render", "SkinUpload"): "look",
    ("qs-render", "GlowingColours"): "look",
    ("qs-render", "Liquids"): "look",
    ("qs-render", "Glyphs"): "look",
    ("qs-render", "Look"): "look",
    ("qs-game", "LookArg"): "choice",
    ("qs-game", "Played"): "choice",
    ("qs-game", "EntSearch"): "choice",
}

# The game type that is a struct, a game with the engine it runs on.
PROFILE = ("qc-progs", "GameProfile")

# Enums whose variants name a game but which choose no game's behaviour, and why.
NOT_GAME_TYPES = {
    ("quakec-ide", "TemplateArg"): "a starter project's name",
    ("qs-templates", "Template"): "a starter project's name",
    ("qc-vm", "Instruction"): "an opcode the program holds; Hexen II's are only in its programs",
    ("qs-map-bsp", "Rotation"): "how a map's brushes turn; Hipnotic's entities' way is one",
    ("qs-map-bsp", "Game"): "ericw-tools' `gamedef_t`, Quake its only variant",
    ("qs-bytes", "Encoding"): "what a text's bytes are, `Quake` its own characters",
    ("qs-vfs", "VfsError"): "an error that names a missing Hexen II file",
    ("qc-project", "Target"): "the engine a module is compiled for, not the game",
    ("qc-engines", "Layer"): "a part of an engine's builtin table, one game's engine among them",
    ("qc-lexer", "Output"): "how a string literal is written, `Quake` its plain form",
    ("qs-client", "EffectRun"): "a Hexen II effect; the earthquake is named `Quake`",
    ("qs-client", "Hexen2ParticleType"): "a Hexen II particle's motion",
    ("qc-builtins", "MapOrigin"): "whose tools made a map: Half-Life's, or any Quake game's",
    ("qc-builtins", "EffectShape"): "a Hexen II effect, `CE_QUAKE` among them",
    ("qc-builtins", "EffectParams"): "a Hexen II effect, `CE_QUAKE` among them",
}

# Accessors that give one game's state, `None` or `false` under any other game, by the crate
# that declares each: a call is a branch in that crate or one that depends on it.
ACCESSORS = {
    "hexen2_state_mut": "qs-client", "hexen2": ("qs-sim", "qs-client"),
    "hexen2_mut": ("qs-sim", "qs-client"), "quake_world": ("qs-sim", "qs-client"),
    "quake_world_mut": ("qs-sim", "qs-client"), "is_hexen2": ("qs-client", "qc-progs"),
}

# Fields that hold one game's state, `None` under any other game, by the crate and struct
# that declares them. A read is a branch through `self` in that struct's impl, or anywhere the
# crate or one that depends on it uses the read as an `Option` (an `Option` method after it,
# or `Some(..) =` before it).
OPTION_FIELDS = {
}
OPTION_USE_AFTER = re.compile(
    r"\s*\.\s*(as_ref|as_mut|as_deref|as_deref_mut|take|is_some|is_none|is_some_and|is_none_or"
    r"|map|map_or|map_or_else|and_then|filter|ok_or|ok_or_else|unwrap_or|unwrap_or_default"
    r"|unwrap_or_else|iter|replace|insert|get_or_insert_with|zip|or|xor)\b")
OPTION_USE_BEFORE = re.compile(r"Some\([^=]*\)\s*=\s*&?\s*(mut\s+)?$")

# Where a game type is declared, for a crate that declares two enums of its name.
DECLARED_IN = {("qs-bsp", "BspFormat"): "crates/qs-bsp/src/lib.rs"}

# The class of a branch in each crate: the rules run in the formats, the VM, the compiler and
# the server; the look in the client and the renderer. The host (qs-game) reads both kinds of
# type to choose which crate's path runs, so a rule type read there is a choice.
CRATE_CLASS = {"qs-sim": "rule", "qs-client": "look", "qs-render": "look", "qs-game": "choice"}

GAME_VARIANT = r"^(Quake|QuakeWorld|Hexen2|Hexen2V1\d\d|Uhexen2|Hipnotic|Rogue)$"
SCOPED = (r"(^|[^\w])(\w+::)*[A-Z]\w*::[A-Z]\w*"
          rf"|\b{PROFILE[1]}\s*\{{|\b({PROFILE[1]}|Self)::[a-z]\w*")
# An arm's pattern that takes every value, guarded or not: `_`, a binding, or `x @ ...`.
CATCH_ALL = r"^(_|(ref\s+)?(mut\s+)?[a-z_]\w*(\s*@[\s\S]*)?)(\s+if\b[\s\S]*)?$"
NOT_TEST = {"not": {"inside": {"kind": "mod_item", "stopBy": "end",
                               "follows": {"kind": "attribute_item", "regex": r"cfg\(test\)"}}}}


def rules():
    names = "|".join(sorted({name for _, name in GAME_TYPES}))
    arm = {"kind": "match_block", "has": {"kind": "match_arm", "has": {
        "kind": "match_pattern", "regex": SCOPED}}}
    yield "match", {"kind": "match_expression", "has": arm}
    yield "wild", {"kind": "match_expression", "has": {"field": "body", "kind": "match_block",
                   "has": {"kind": "match_arm", "has": {"field": "pattern",
                                                        "regex": CATCH_ALL}}}}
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
    yield "field", {"kind": "field_expression",
                    "has": {"field": "field", "regex": rf"^({fields})$"}}
    yield "testmod", {"kind": "mod_item", "not": {"has": {"kind": "declaration_list"}},
                      "follows": {"kind": "attribute_item", "regex": r"cfg\(test\)"}}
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
    with tempfile.NamedTemporaryFile("w", suffix=".yml") as rule_file:
        rule_file.write("\n---\n".join(docs) + "\n")
        rule_file.flush()
        run = subprocess.run(
            ["ast-grep", "scan", "-r", rule_file.name, "--json=stream",
             *[top for top in ("crates", "apps") if (root / top).is_dir()]],
            cwd=root, check=False, capture_output=True, text=True)
    if run.returncode != 0:
        sys.exit(run.stderr)
    hits = []
    for line in run.stdout.splitlines():
        hit = json.loads(line)
        span = hit["range"]["byteOffset"]
        hits.append((hit["ruleId"].rsplit("-", 1)[0], pathlib.PurePath(hit["file"]).as_posix(),
                     hit["range"]["start"]["line"] + 1, (span["start"], span["end"]),
                     hit["text"]))
    test_files = [module_path(file, re.search(r"\bmod (\w+)", text).group(1))
                  for kind, file, _, _, text in hits if kind == "testmod"]
    return [hit for hit in hits if not is_test(hit[1], test_files)]


def module_path(file, name):
    """The path, without `.rs`, of the out-of-line module `name` that `file` declares."""
    parent = pathlib.PurePosixPath(file)
    folder = parent.parent if parent.name in ("lib.rs", "main.rs", "mod.rs") else (
        parent.parent / parent.stem)
    return str(folder / name)


def is_test(file, test_files):
    """Whether `file` is test code: a test directory or file, or a `#[cfg(test)]` module."""
    if "/tests/" in file or file.endswith("/tests.rs") or "/benches/" in file:
        return True
    return any(file == f"{module}.rs" or file.startswith(f"{module}/") for module in test_files)


def variants(root):
    """Each game type's variants, read from its declaration in its crate."""
    found = {}
    for crate, name in GAME_TYPES:
        if not (root / "crates" / crate).is_dir():
            continue
        if (crate, name) == PROFILE:
            found[PROFILE] = constructors(root)
            continue
        bodies = {}
        for source in sorted((root / "crates" / crate / "src").rglob("*.rs")):
            body = re.search(rf"\benum {name}\b[^{{]*\{{\n(.*?)\n\}}", source.read_text(encoding="utf-8"), re.S)
            if body:
                bodies[source.relative_to(root).as_posix()] = body.group(1)
        declared = DECLARED_IN.get((crate, name))
        if declared is None and len(bodies) != 1:
            sys.exit(f"{crate} declares {len(bodies)} enums {name}: name one in DECLARED_IN")
        body = bodies.get(declared) if declared else next(iter(bodies.values()))
        if body is None:
            sys.exit(f"no enum {name} in {declared or crate}")
        found[(crate, name)] = set(re.findall(r"^    (\w+)\b", body, re.M))
    return found


def constructors(root):
    """The functions of the profile's impls that make one from no other: `new`, `default`."""
    crate, name = PROFILE
    text = "\n".join(source.read_text(encoding="utf-8")
                     for source in sorted((root / "crates" / crate / "src").rglob("*.rs")))
    impls = re.findall(rf"^impl(?: [\w:]+ for)? {name} \{{\n(.*?)\n\}}", text, re.M | re.S)
    made = {function for body in impls for function in re.findall(
        r"\bfn (\w+)\((?!&?self)[^)]*\) -> (?:Result<)?Self\b", body)}
    return made or sys.exit(f"no constructor of {name} in {crate}")


def own_arguments(call):
    """Where the argument list of the call `call` opens: the `(` matching its last `)`."""
    depth = 0
    for at in range(len(call) - 1, -1, -1):
        depth += {")": 1, "(": -1}.get(call[at], 0)
        if depth == 0:
            return at
    return 0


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
        self.layers = tomllib.loads((root / "layers.toml").read_text(encoding="utf-8"))["crates"]
        self.variants = variants(root)
        self.crates = {}

    def crate(self, file):
        top = "/".join(file.split("/")[:2])
        if top not in self.crates:
            manifest = tomllib.loads((self.root / top / "Cargo.toml").read_text(encoding="utf-8"))
            self.crates[top] = manifest["package"]["name"]
        return self.crates[top]

    @functools.cache
    def aliases(self, file):
        """The names `file`'s `use` declarations give types, `use a::Game as GameKind`."""
        text = (self.root / file).read_text(encoding="utf-8")
        return {alias: name for block in re.findall(r"\buse [^;]*;", text)
                for name, alias in re.findall(r"\b(\w+) as (\w+)\b", block)}

    @functools.cache
    def imports(self, file):
        """The crate each type name `file`'s `use` declarations bring in comes from."""
        text = (self.root / file).read_text(encoding="utf-8")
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
                for name in re.findall(r"\benum (\w+)", source.read_text(encoding="utf-8"))}

    def types_in(self, text, owner, file):
        """The game types whose variants `text` names, `Self::` as `owner`'s. A path through a
        crate (`qc_progs::Game::Quake`) is that crate's; a bare name is the crate's that the
        file's `use` declarations bring it from, else the crate's own enum of that name, else
        the one game type of that name with that variant."""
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
        if re.search(rf"\b{PROFILE[1]}\s*\{{", text) or (
                owner == PROFILE and re.search(r"\bSelf\s*\{", text)):
            read.add(PROFILE)
        return read

    def declares_other(self, file, key):
        """Whether `file` declares an enum of `key`'s name that is not the game type."""
        declared = DECLARED_IN.get(key)
        text = (self.root / file).read_text(encoding="utf-8")
        return declared is not None and file != declared and re.search(
            rf"\benum {key[1]}\b", text) is not None

    def field_of(self, file, span, text, holders):
        """The struct whose per-game field the read `text` at `span` of `file` is, if it is
        one and a branch: through `self` in that struct's impl, or used as an `Option`."""
        receiver, field = text.rsplit(".", 1)
        receiver = receiver.strip()
        if receiver == "self":
            holder = innermost(holders, file, span[0])
            return holder if holder and field in OPTION_FIELDS[holder] else None
        source = (self.root / file).read_bytes()
        after = source[span[1]:span[1] + 80].decode(errors="replace")
        before = source[max(0, span[0] - 80):span[0]].decode(errors="replace")
        whole = re.match(r"\s*[.\[(]", after) is None
        if not (OPTION_USE_AFTER.match(after) or whole and OPTION_USE_BEFORE.search(before)):
            return None
        crate = self.crate(file)
        keys = [k for k, names in OPTION_FIELDS.items()
                if field in names and self.declarer(crate, k[0]) is not None]
        return keys[0] if len(keys) == 1 else None

    def declarer(self, crate, declarers):
        """Which of `declarers` `crate` is or depends on, if any."""
        declarers = (declarers,) if isinstance(declarers, str) else declarers
        if crate in declarers:
            return crate
        top = next(t for t, name in self.crates.items() if name == crate)
        manifest = (self.root / top / "Cargo.toml").read_text(encoding="utf-8")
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
                if key in GAME_TYPES and self.declares_other(file, key):
                    continue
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
            if kind in ("arm", "impl", "enum", "made", "holder", "testmod", "wild"):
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
                key = self.field_of(file, span, text, holders)
                if key is not None:
                    rows.append((crate, file, line, kind, f"{key[1]}.{text.rsplit('.', 1)[1]}",
                                 "outside", CRATE_CLASS.get(crate, "rule")))
                continue
            if kind == "accessor":
                name = re.search(r"(\w+)\s*$", text[:own_arguments(text)]).group(1)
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


def silent(inventory, hits):
    """Each branch a new game or engine would pass silently, as `file:line kind reads`."""
    rows, _ = inventory.sites(hits)
    # A `match` in another's scrutinee starts on its line: the line is reported once.
    wild = {(file, line) for kind, file, line, _, _ in hits if kind == "wild"}
    for _, file, line, kind, read, home, _ in rows:
        if home != "outside":
            continue
        if kind != "match":
            yield f"{file}:{line} {kind} {read}"
        elif (file, line) in wild:
            wild.discard((file, line))
            yield f"{file}:{line} {kind} {read} with a `_` arm"
    for found in inventory.candidates(hits):
        if found.endswith("NOT CLASSIFIED"):
            yield f"{found}: add it to GAME_TYPES or NOT_GAME_TYPES"


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    root = pathlib.Path(args[0] if args else ".")
    inventory = Inventory(root)
    hits = scan(root)
    if "--check" in sys.argv:
        found = list(silent(inventory, hits))
        print(*found, sep="\n")
        if found:
            sys.exit(f"{len(found)} branches that a new game or engine would pass silently: make each "
                     "a `match` naming every variant, or a method on the type (ADR-0033)")
        return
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
