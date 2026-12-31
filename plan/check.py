#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Validate the plan and generate plan/coverage.md.

Fails (exit 1) if:
  - a requirement in requirements.yaml has no issue covering it
  - an issue cites an unknown requirement, label, milestone or dependency
  - an issue lacks a title, deliverable, acceptance criteria or verification
  - an issue has no type:* label, or more than one
  - a type:bug issue lacks the summary or environment that .github/ISSUE_TEMPLATE/bug.yml asks for
  - an issue depends on an issue in a later phase, or dependencies form a cycle
  - a gate issue does not depend on every other issue in its phase
  - a type:decision issue does not name its docs/adr/NNNN-slug.md file in its deliverable
    (NNNN is four digits, or 00NN when the number is taken when the ADR is written; ADR-0001)
  - a type:decision issue is not labelled needs:human
  - a label description is longer than GitHub's 100-character limit
  - a LATER issue is not linked from docs/scope.md as [KEY](https://github.com/quakecstudio/editor/issues/N)
  - docs/risks.md and the design doc's risk table differ in risk, impact or mitigation, or a
    register row lacks an area:* owner, a linked issue or a known status
  - an issue template in .github/ISSUE_TEMPLATE/ (feature, spec, decision, spike, bug) is
    missing, lacks a required deliverable, acceptance, verification or requirements field, or
    does not carry exactly one known type:* label; or .github/pull_request_template.md does not
    list every definition-of-done item from _meta.yaml, or does not ask whether requirements.yaml
    was reviewed against a changed design doc
  - docs/design/design-doc.md changed since requirements.yaml was last reviewed against it: its
    SHA-256 (line endings normalised to LF) differs from design_doc_sha256 in requirements.yaml
  - plan/coverage.md is out of date (run with --write-coverage to refresh it)
Phase order is enforced by adding the previous phase's gate to every issue's dependencies,
unless a person closes that gate (needs:human, as the MVP gate P4-25 is); LATER issues wait
for the MVP gate. Layer order is enforced by adding the lower
layer's readiness issue to every issue that builds on it (docs/testing.md).

Usage: python3 plan/check.py [--write-coverage]
"""

from __future__ import annotations

import hashlib
import re
import sys
from pathlib import Path

import yaml

PLAN = Path(__file__).resolve().parent
REQUIREMENTS = PLAN / "requirements.yaml"
COVERAGE = PLAN / "coverage.md"
SCOPE = PLAN.parent / "docs" / "scope.md"
RISKS = PLAN.parent / "docs" / "risks.md"
DESIGN_DOC = PLAN.parent / "docs" / "design" / "design-doc.md"
ISSUE_TEMPLATES = PLAN.parent / ".github" / "ISSUE_TEMPLATE"
PR_TEMPLATE = PLAN.parent / ".github" / "pull_request_template.md"
TEMPLATE_NAMES = ("feature", "spec", "decision", "spike", "bug")
TEMPLATE_FIELDS = ("deliverable", "acceptance", "verification", "requirements")
DESIGN_HASH_KEY = "design_doc_sha256"
RISK_STATUSES = {"Open", "Mitigating", "Mitigated", "Retired"}
ISSUE_URL = r"https://github\.com/quakecstudio/editor/issues/\d+"
ADR_FILE = re.compile(r"docs/adr/(?!0000-)(\d{4}|00NN)-[a-z0-9-]+\.md")
PHASE_ORDER = ["P0", "P1", "P2", "P3", "P4", "P5", "P6", "P7", "P8", "P9", "P10", "LATER"]


def load_requirements() -> dict[str, dict]:
    data = yaml.safe_load(REQUIREMENTS.read_text())
    reqs: dict[str, dict] = {}
    for section in data["sections"]:
        for r in section["requirements"]:
            if r["id"] in reqs:
                raise SystemExit(f"duplicate requirement id {r['id']}")
            reqs[r["id"]] = {**r, "section": section["title"]}
    return reqs


def load_backlog() -> tuple[dict, list[dict]]:
    meta = yaml.safe_load((PLAN / "backlog" / "_meta.yaml").read_text())
    issues: list[dict] = []
    for path in sorted((PLAN / "backlog").glob("*.yaml")):
        if path.name == "_meta.yaml":
            continue
        data = yaml.safe_load(path.read_text())
        groups = data.get("groups") or [data]
        for g in groups:
            for issue in g["issues"]:
                issue["milestone"] = g.get("milestone")  # a missing one is reported by check()
                issue["_file"] = path.name
                issues.append(issue)
    add_gate_dependencies(issues)
    add_readiness_dependencies(issues)
    return meta, issues


LAYER_RANK = {"c-tools": -1, "L0-formats": 0, "L1-vm": 1, "L2-syntax": 2, "L3-semantics": 3,
              "L4-bridges": 4, "L5-commands": 5, "L6-agent": 6, "L7-ui": 7, "apps": 8}
BUILD_TYPES = {"type:feature", "type:test"}


def layer_of(issue: dict) -> str | None:
    found = [l for l in issue.get("labels", []) if l in LAYER_RANK]
    return found[0] if found else None


def add_readiness_dependencies(issues: list[dict]) -> None:
    """Building on a lower layer waits for that layer's test-suite readiness (docs/testing.md).

    For every feature or test issue X that depends on a feature or test issue D in a lower
    layer (or a C tool), X also depends on the readiness issue for D's layer in D's phase.
    Phase gates depend on every readiness issue in their phase.
    """
    by_key = {i["key"]: i for i in issues}
    # A layer's readiness issues in a phase: the review and its re-reviews, each of which depends
    # on the review (plan/gen_readiness.py). Building on the layer waits for the review, which
    # depends on no other readiness issue of its layer and phase; a gate waits for every one.
    readiness: dict[tuple, list[str]] = {}
    for i in issues:
        if "type:readiness" in i.get("labels", []):
            readiness.setdefault((i["milestone"], layer_of(i)), []).append(i["key"])
    for keys in readiness.values():
        order = list(keys)
        keys.sort(key=lambda k: (any(d in order for d in by_key[k].get("depends", [])), order.index(k)))
    for x in issues:
        lx = layer_of(x)
        if lx is None or not BUILD_TYPES & set(x.get("labels", [])):
            continue
        for d in list(x.get("depends", [])):
            di = by_key.get(d)
            if di is None or not BUILD_TYPES & set(di.get("labels", [])):
                continue
            ld = layer_of(di)
            if ld is None or ld == lx or LAYER_RANK[ld] > LAYER_RANK[lx]:
                continue
            r = readiness.get((di["milestone"], ld), [None])[0]
            # A phase with no readiness issue of any layer, P3 on, has its gate review alone.
            reviewed = any(m == di["milestone"] for (m, _) in readiness)
            if r is None and not reviewed:
                continue
            if r is None:
                x.setdefault("_errors", []).append(
                    f"builds on {d} ({ld}, {di['milestone']}) but no readiness issue exists for that layer and phase; run plan/gen_readiness.py")
            elif r not in x["depends"]:
                x["depends"].append(r)
    for i in issues:
        if "type:gate" in i.get("labels", []):
            for (m, _), keys in readiness.items():
                for r in keys:
                    if m == i["milestone"] and r not in i.setdefault("depends", []):
                        i["depends"].append(r)


def add_gate_dependencies(issues: list[dict]) -> None:
    """Phases run in order: every non-gate issue in phase N depends on the gate of phase N-1."""
    gates = {i["milestone"]: i["key"] for i in issues if "type:gate" in i.get("labels", [])}
    human_gates = {
        i["key"]
        for i in issues
        if "type:gate" in i.get("labels", []) and "needs:human" in i.get("labels", [])
    }
    for i in issues:
        m = i["milestone"]
        if m == "LATER":
            if "P4-25" not in i.setdefault("depends", []):
                i["depends"].append("P4-25")
            continue
        if "type:gate" in i.get("labels", []) or m not in PHASE_ORDER:
            continue
        n = PHASE_ORDER.index(m)
        if n == 0:
            continue
        prev = gates.get(PHASE_ORDER[n - 1])
        # A gate a person closes (the MVP release, P4-25) holds back only people: the next
        # phase's agents start once the layer readiness issues they build on are closed.
        if prev in human_gates:
            continue
        if prev and prev not in i.setdefault("depends", []):
            i["depends"].append(prev)


def check(reqs: dict, meta: dict, issues: list[dict]) -> list[str]:
    errors: list[str] = []
    milestones = {m["key"] for m in meta["milestones"]}
    labels = {l["name"] for group in meta["labels"].values() for l in group}
    layers = {l["name"] for l in meta["labels"]["layer"]}
    sizes = set(meta["sizes"])
    by_key: dict[str, dict] = {}

    for group in meta["labels"].values():
        for l in group:
            if len(l.get("description", "")) > 100:
                errors.append(f"label {l['name']}: description over GitHub's 100-character limit")

    for i in issues:
        k = i.get("key", "?")
        errors.extend(f"{k}: {e}" for e in i.get("_errors", []))
        if k in by_key:
            errors.append(f"{k}: duplicate key")
        by_key[k] = i
        for field in ("title", "deliverable", "acceptance", "verify", "reqs"):
            if not i.get(field):
                errors.append(f"{k}: missing {field}")
        if "type:bug" in i.get("labels", []):
            # The fields of .github/ISSUE_TEMPLATE/bug.yml beyond the ones every issue has.
            for field in ("summary", "environment"):
                if not i.get(field):
                    errors.append(f"{k}: a bug needs {field} (bug.yml)")
        if i["milestone"] not in milestones or i["milestone"] not in PHASE_ORDER:
            errors.append(f"{k}: unknown milestone {i['milestone']}")
        if i.get("size") not in sizes:
            errors.append(f"{k}: size must be one of {sorted(sizes)}")
        for l in i.get("labels", []):
            if l not in labels:
                errors.append(f"{k}: unknown label {l}")
        types = [l for l in i.get("labels", []) if l.startswith("type:")]
        if len(types) != 1:
            errors.append(f"{k}: needs exactly one type:* label, has {types}")
        own_layers = [l for l in i.get("labels", []) if l in layers]
        if len(own_layers) != 1:  # the Project board's Layer field holds one value
            errors.append(f"{k}: needs exactly one layer label, has {own_layers}")
        for r in i.get("reqs", []):
            if r not in reqs:
                errors.append(f"{k}: unknown requirement {r}")

    # An issue in an unknown milestone is reported above and has no phase to compare.
    phase = {k: PHASE_ORDER.index(i["milestone"]) for k, i in by_key.items()
             if i["milestone"] in PHASE_ORDER}
    for k, i in by_key.items():
        for d in i.get("depends", []):
            if d not in by_key:
                errors.append(f"{k}: unknown dependency {d}")
            elif d in phase and k in phase and phase[d] > phase[k]:
                errors.append(f"{k}: depends on {d} from a later phase")

    # cycles
    state: dict[str, int] = {}

    def visit(k: str, stack: list[str]) -> None:
        if state.get(k) == 2:
            return
        if state.get(k) == 1:
            errors.append("dependency cycle: " + " -> ".join(stack + [k]))
            return
        state[k] = 1
        for d in by_key.get(k, {}).get("depends", []):
            if d in by_key:
                visit(d, stack + [k])
        state[k] = 2

    for k in by_key:
        visit(k, [])

    # gates
    for k, i in by_key.items():
        if "type:gate" in i["labels"]:
            same = {o for o, oi in by_key.items() if oi["milestone"] == i["milestone"] and o != k}
            missing = same - set(i.get("depends", []))
            if missing:
                errors.append(f"{k}: gate does not depend on {sorted(missing)}")

    for k, i in by_key.items():
        if "type:decision" in i["labels"] and not any(ADR_FILE.search(d) for d in i.get("deliverable", [])):
            errors.append(f"{k}: decision issue must name a docs/adr/ file (docs/adr/NNNN-slug.md) in its deliverable")

    for k, i in by_key.items():
        if "type:decision" in i["labels"] and "needs:human" not in i["labels"]:
            errors.append(f"{k}: decisions need a person; label it needs:human")

    covered = {r for i in issues for r in i.get("reqs", [])}
    for r in reqs:
        if r not in covered:
            errors.append(f"{r}: requirement not covered by any issue ({reqs[r]['text'][:60]})")
    return errors


def check_scope(issues: list[dict], scope: Path = SCOPE) -> list[str]:
    """Every post-MVP (LATER) issue is linked from docs/scope.md (MVP-3)."""
    if not scope.is_file():
        return [f"{scope}: missing; it must link every LATER issue"]
    text = scope.read_text()
    return [f"{i['key']}: LATER issue not linked from docs/scope.md as [{i['key']}](<issue URL>)"
            for i in issues
            if i["milestone"] == "LATER"
            and not re.search(rf"\[{re.escape(i['key'])}\]\({ISSUE_URL}\)", text)]


def table_rows(text: str, heading: str) -> list[list[str]]:
    """The body rows of the first Markdown table after `heading`, as lists of stripped cells."""
    start = text.find(heading)
    if start < 0:
        return []
    rows: list[list[str]] = []
    for line in text[start + len(heading):].splitlines():
        if line.startswith("|"):
            rows.append([c.strip() for c in line.strip().strip("|").split("|")])
        elif rows:
            break
    return rows[2:]


def check_risks(meta: dict, risks: Path = RISKS, design: Path = DESIGN_DOC) -> list[str]:
    """docs/risks.md holds every design-doc risk with an owner, linked issues and a status (OPEN-5)."""
    if not risks.is_file():
        return [f"{risks}: missing; it must hold every risk in the design doc"]
    designed = {r[0]: r[1:3] for r in table_rows(design.read_text(), "## Risks and open questions")}
    if not designed:
        return [f"{design}: no risk table under '## Risks and open questions'"]
    register = table_rows(risks.read_text(), "## Register")
    areas = {a["name"] for a in meta["labels"]["area"]}
    errors: list[str] = []
    seen: set[str] = set()
    for row in register:
        if len(row) != 7:
            errors.append(f"docs/risks.md: register row needs 7 cells, got {len(row)}: {row[:2]}")
            continue
        rid, risk, impact, mitigation, owner, links, status = row
        seen.add(risk)
        if risk not in designed:
            errors.append(f"{rid}: risk not in the design doc's risk table: {risk}")
        elif [impact, mitigation] != designed[risk]:
            errors.append(f"{rid}: impact or mitigation differs from the design doc")
        if owner not in areas:
            errors.append(f"{rid}: owner must be an area:* label, got {owner!r}")
        if not re.search(ISSUE_URL, links):
            errors.append(f"{rid}: no linked issue")
        if status not in RISK_STATUSES:
            errors.append(f"{rid}: status must be one of {sorted(RISK_STATUSES)}, got {status!r}")
    errors += [f"docs/risks.md: design-doc risk missing from the register: {r}"
               for r in designed if r not in seen]
    return errors


def check_templates(meta: dict, templates: Path = ISSUE_TEMPLATES, pr: Path = PR_TEMPLATE) -> list[str]:
    """The issue forms ask for what every issue needs, and the PR template carries the
    definition of done (PM-5, CONV-13)."""
    errors: list[str] = []
    labels = {l["name"] for group in meta["labels"].values() for l in group}
    for name in TEMPLATE_NAMES:
        path = templates / f"{name}.yml"
        if not path.is_file():
            errors.append(f"{path.name}: issue template missing")
            continue
        form = yaml.safe_load(path.read_text()) or {}
        types = [l for l in form.get("labels", []) if l.startswith("type:")]
        if len(types) != 1 or types[0] not in labels:
            errors.append(f"{path.name}: needs exactly one known type:* label, has {types}")
        fields = {f.get("id"): f for f in form.get("body", []) if isinstance(f, dict)}
        for field in TEMPLATE_FIELDS:
            spec = fields.get(field)
            if spec is None:
                errors.append(f"{path.name}: no {field} field")
            elif not (spec.get("validations") or {}).get("required"):
                errors.append(f"{path.name}: the {field} field is not required")
    if not pr.is_file():
        errors.append(f"{pr.name}: pull request template missing")
    else:
        text = pr.read_text()
        for item in meta["definition_of_done"]:
            if f"- [ ] {item}\n" not in text:
                errors.append(f"{pr.name}: definition-of-done item missing: {item}")
        if DESIGN_HASH_KEY not in text:
            errors.append(f"{pr.name}: does not ask whether requirements.yaml was reviewed "
                          f"against a changed design doc ({DESIGN_HASH_KEY})")
    return errors


def design_doc_sha256(design: Path = DESIGN_DOC) -> str:
    """SHA-256 of the design doc with CRLF line endings normalised, so a Windows checkout agrees."""
    return hashlib.sha256(design.read_bytes().replace(b"\r\n", b"\n")).hexdigest()


def check_design_hash(requirements: Path = REQUIREMENTS, design: Path = DESIGN_DOC) -> list[str]:
    """requirements.yaml was reviewed against the current design doc (PM-6).

    requirements.yaml records the design doc's hash, so a change to the design doc fails the check
    until someone reviews the requirements against it and records the new hash in the same PR.
    """
    if not design.is_file():
        return [f"{design}: missing; it is the source of the requirements"]
    recorded = (yaml.safe_load(requirements.read_text()) or {}).get(DESIGN_HASH_KEY)
    actual = design_doc_sha256(design)
    if recorded == actual:
        return []
    if recorded is None:
        problem = f"{requirements.name} records no {DESIGN_HASH_KEY}"
    else:
        problem = f"{design.name} changed since {requirements.name} was last reviewed against it"
    return [f"{problem}; review the requirements against the design doc, then set "
            f"{DESIGN_HASH_KEY}: {actual}"]


def check_coverage(expected: str, coverage: Path = COVERAGE) -> list[str]:
    """plan/coverage.md matches the plan; it is generated, so a stale copy misleads readers."""
    if coverage.is_file() and coverage.read_text() == expected:
        return []
    return [f"{coverage.name}: out of date; run python3 plan/check.py --write-coverage"]


def coverage_md(reqs: dict, meta: dict, issues: list[dict]) -> str:
    by_req: dict[str, list[str]] = {r: [] for r in reqs}
    for i in issues:
        for r in i["reqs"]:
            by_req.setdefault(r, []).append(i["key"])
    lines = ["# Requirement coverage", "", "Generated by plan/check.py. Do not edit.", ""]
    section = None
    for r, info in reqs.items():
        if info["section"] != section:
            section = info["section"]
            lines += ["", f"## {section}", "", "| ID | Kind | Requirement | Issues |", "| --- | --- | --- | --- |"]
        lines.append(f"| {r} | {info['kind']} | {info['text']} | {', '.join(by_req[r])} |")
    lines += ["", "## Issues per milestone", ""]
    for m in meta["milestones"]:
        n = sum(1 for i in issues if i["milestone"] == m["key"])
        lines.append(f"- {m['title']}: {n} issues")
    return "\n".join(lines) + "\n"


def main() -> int:
    reqs = load_requirements()
    meta, issues = load_backlog()
    coverage = coverage_md(reqs, meta, issues)
    if "--write-coverage" in sys.argv:
        COVERAGE.write_text(coverage)
    errors = (check(reqs, meta, issues) + check_scope(issues) + check_risks(meta)
              + check_templates(meta) + check_design_hash() + check_coverage(coverage))
    if errors:
        print(f"{len(errors)} problem(s):")
        for e in errors:
            print("  " + e)
        return 1
    implied = sum(1 for r in reqs.values() if r["kind"] == "implied")
    print(f"OK: {len(reqs)} requirements ({implied} implied), {len(issues)} issues, all covered")
    return 0


if __name__ == "__main__":
    sys.exit(main())
