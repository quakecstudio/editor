#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run CI's macOS jobs on this Mac, for a pull request whose macOS jobs never got a runner.

Usage: macos-ci.py --pr <n> --report <file> [--head <sha>] [--job <check name>]... [--dry-run]

The steps come from .github/workflows/ci.yml itself, so the run follows the workflow: every
`run:` step of each named job (by default the three macOS checks main's ruleset requires) whose
`if:` holds for a macOS pull-request run, with the job's and the step's `env:`. `uses:` steps
are left to this machine: the checkout is a worktree kept between runs, reset to the PR's head
with main merged in, as CI tests the merge, and cleaned of everything but its target/, which
holds the build and the oracles as CI's caches do; the tools (rustup, cargo-nextest, Python)
are the ones installed here. One run at a time: a second stops while the first holds the lock.

Writes a Markdown report to --report, for a PR comment, and exits 0 when every step passed,
1 when one failed, 2 when the run could not start.
"""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import platform
import re
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass, field
from pathlib import Path

import yaml

MACOS_CHECKS = ("Unit Tests (macos)", "Test Assets (macos)", "Build (macos-universal)")
REPO = "quakecstudio/editor"
WORKFLOW = Path(".github/workflows/ci.yml")
# The worktree kept between runs and its lock.
STATE = Path.home() / ".cache" / "quakecstudio" / "macos-ci"
# A `uses:` step's result: this machine stands in for the action, and the report leaves it out.
USES = "this machine's own (uses:)"
# The lines of a failed step's output the report quotes.
TAIL_LINES = 40


class ExpressionError(Exception):
    """An `${{ }}` expression this runner does not read."""


TOKEN = re.compile(
    r"\s+|(?P<str>'(?:[^']|'')*')|(?P<op>&&|\|\||==|!=|!|\(|\))|(?P<name>[A-Za-z_][\w.-]*)"
)


def evaluate(expression: str, context: dict[str, object]) -> object:
    """An Actions expression's value: names from `context`, the status functions as the job
    stands (`job.failed` in `context`), `&&`, `||`, `!`, `==`, `!=` and parentheses. Anything else raises,
    so a step this runner cannot judge stops the run rather than being guessed."""
    out: list[str] = []
    at = 0
    text = expression.strip()
    while at < len(text):
        match = TOKEN.match(text, at)
        if not match:
            raise ExpressionError(f"cannot read {text[at:]!r} in {expression!r}")
        at = match.end()
        if match.group("str") is not None:
            out.append(repr(match.group("str")[1:-1].replace("''", "'")))
        elif match.group("op") is not None:
            out.append(
                {"&&": " and ", "||": " or ", "!": " not "}.get(
                    match.group("op"), match.group("op")
                )
            )
        elif match.group("name") is not None:
            name = match.group("name")
            if text[at:].lstrip().startswith("("):
                failed = bool(context.get("job.failed"))
                status = {
                    "success": not failed,
                    "always": True,
                    "failure": failed,
                    "cancelled": False,
                }
                if name not in status:
                    raise ExpressionError(f"unknown function {name} in {expression!r}")
                out.append(repr(status[name]))
                at = text.index("(", at) + 1
                if not text[at:].lstrip().startswith(")"):
                    raise ExpressionError(f"{name} takes no arguments in {expression!r}")
                at = text.index(")", at) + 1
            elif name in ("true", "false"):
                out.append(repr(name == "true"))
            elif name in context:
                out.append(repr(context[name]))
            else:
                raise ExpressionError(f"unknown name {name} in {expression!r}")
    return eval(
        "".join(out), {"__builtins__": {}}, {}
    )  # built from the tokens above, names as values


def substitute(value: object, context: dict[str, object]) -> str:
    """`value` with each `${{ expression }}` replaced by its value."""

    def one(match: re.Match[str]) -> str:
        result = evaluate(match.group(1), context)
        return str(result).lower() if isinstance(result, bool) else str(result)

    return re.sub(r"\$\{\{(.*?)\}\}", one, str(value))


def condition(step_or_job: dict, context: dict[str, object]) -> bool:
    raw = step_or_job.get("if")
    if raw is None:
        return True
    raw = str(raw).strip()
    if raw.startswith("${{") and raw.endswith("}}"):
        raw = raw[3:-2]
    return bool(evaluate(raw, context))


def git(*args: str, cwd: Path | None = None) -> str:
    return subprocess.run(
        ["git", *args], cwd=cwd, check=True, capture_output=True, text=True
    ).stdout.strip()


def gh_json(*args: str) -> object:
    return json.loads(
        subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout
    )


@dataclass
class Step:
    job: str
    name: str
    status: str = "not run"
    seconds: float = 0.0
    tail: list[str] = field(default_factory=list)


def classify(tree: Path, base: str) -> dict[str, str]:
    """The `changes` job's outputs, from the same script and paths it reads."""
    verdict = subprocess.run(
        ["bash", "scripts/ci-changes.sh", "diff", base, "HEAD"],
        cwd=tree,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()

    def changed(*paths: str) -> str:
        quiet = subprocess.run(
            ["git", "diff", "--quiet", base, "HEAD", "--", *paths], cwd=tree, check=False
        )
        return "true" if quiet.returncode else "false"

    return {
        "full": "false" if verdict == "light" else "true",
        "oracles": changed(
            "oracles", "xtask/src/oracles.rs", "xtask/src/oracles", "xtask/fixtures/oracles"
        ),
        "parser": changed(
            "crates/qc-diag",
            "crates/qc-lexer",
            "crates/qc-preproc",
            "crates/qc-syntax",
            "xtask/src/parse_corpus.rs",
            "xtask/src/lex_corpus.rs",
            "corpus/manifest.toml",
            "Cargo.lock",
        ),
    }


def matrix_entry(job: dict) -> dict[str, str]:
    """The job's macOS matrix entry, or none for a job with no matrix."""
    include = job.get("strategy", {}).get("matrix", {}).get("include", [])
    for entry in include:
        if str(entry.get("runner", "")).startswith("macos"):
            return {k: str(v) for k, v in entry.items()}
    return {}


def macos_jobs(workflow: dict, names: list[str]) -> list[tuple[str, dict, dict[str, str]]]:
    """Each named check's job and matrix entry."""
    found = []
    for name in names:
        for key, job in workflow["jobs"].items():
            entry = matrix_entry(job)
            title = re.sub(
                r"\$\{\{\s*matrix\.name\s*\}\}", entry.get("name", ""), str(job.get("name", key))
            )
            if title == name:
                found.append((key, job, entry))
                break
        else:
            raise SystemExit(f"ci.yml has no job named {name!r}")
    return found


def run_job(
    key: str,
    job: dict,
    entry: dict[str, str],
    base: dict[str, object],
    tree: Path,
    temp: Path,
    logs: Path,
    dry_run: bool,
    kept: dict[str, str],
) -> list[Step]:
    context = dict(base)
    context.update({f"matrix.{k}": v for k, v in entry.items()})
    title = substitute(job.get("name", key), context)
    if not condition(job, context):
        return [Step(title, "(the whole job)", "skipped by its if:")]
    env: dict[str, str] = {}
    for name, value in (job.get("env") or {}).items():
        env[name] = substitute(value, context)
        context[f"env.{name}"] = env[name]
    shell_default = (job.get("defaults") or {}).get("run", {}).get("shell")
    steps: list[Step] = []
    failed = False
    for index, raw in enumerate(job.get("steps", [])):
        name = substitute(
            raw.get("name") or raw.get("uses") or raw.get("run", "").split("\n")[0], context
        )
        step = Step(title, name)
        steps.append(step)
        if "uses" in raw:
            step.status = USES
            continue
        step_context = dict(context)
        step_env = dict(env)
        for env_name, value in (raw.get("env") or {}).items():
            step_env[env_name] = substitute(value, step_context)
        step_context.update({f"env.{k}": v for k, v in step_env.items()})
        # A step whose if: names no status function runs only while the job has not failed,
        # as Actions adds `success() &&` to it.
        step_context["job.failed"] = failed
        own_status = re.search(
            r"\b(?:success|always|failure|cancelled)\s*\(", str(raw.get("if", ""))
        )
        if not condition(raw, step_context):
            step.status = "skipped by its if:"
            continue
        if failed and not own_status:
            step.status = "not run: an earlier step failed"
            continue
        script = raw["run"]
        if "${{" in script:
            raise ExpressionError(f"step {name!r} puts an expression in its script")
        if dry_run:
            step.status = "would run"
            continue
        shell = raw.get("shell") or shell_default or "bash"
        if shell != "bash":
            raise ExpressionError(f"step {name!r} runs in {shell}, not bash")
        files = {
            k: temp / f"{k.lower()}-{key}-{index}"
            for k in ("GITHUB_ENV", "GITHUB_OUTPUT", "GITHUB_PATH", "GITHUB_STEP_SUMMARY")
        }
        for path in files.values():
            path.write_text("")
        process_env = {
            **os.environ,
            **step_env,
            **{k: str(v) for k, v in files.items()},
            "CI": "true",
            "GITHUB_ACTIONS": "true",
            "RUNNER_TEMP": str(temp),
            **kept,
        }
        cwd = tree / raw.get("working-directory", ".")
        log = logs / f"{key}-{index:02}.log"
        started = time.monotonic()
        with log.open("w") as out:
            done = subprocess.run(
                ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script],
                cwd=cwd,
                env=process_env,
                stdout=out,
                stderr=subprocess.STDOUT,
                check=False,
            )
        step.seconds = time.monotonic() - started
        if done.returncode:
            step.status = f"failed (exit {done.returncode})"
            step.tail = log.read_text(errors="replace").splitlines()[-TAIL_LINES:]
            failed = True
            continue
        step.status = "passed"
        for line in files["GITHUB_ENV"].read_text().splitlines():
            if "=" in line:
                env_name, value = line.split("=", 1)
                if env_name not in kept:
                    env[env_name] = value
                    context[f"env.{env_name}"] = value
    return steps


def report(pr: int, head: str, main: str, steps: list[Step], logs: Path) -> str:
    passed = all(not s.status.startswith(("failed", "not run")) for s in steps)
    dry = any(s.status == "would run" for s in steps)
    lines = [
        "## macOS jobs run locally",
        "",
        (
            f"GitHub gave {', '.join(f'`{c}`' for c in sorted({s.job for s in steps}))} no "
            "macOS runner, so they ran on a Mac instead "
            "(`.claude/skills/work-issue/scripts/macos-ci.py`), "
            f"on #{pr}'s head `{head[:12]}` with main `{main[:12]}` merged in, "
            f"macOS {platform.mac_ver()[0]} {platform.machine()}."
        ),
        "",
        f"**Result: {'a dry run; no step ran' if dry else 'every step passed' if passed else 'a step failed'}.**",
        "",
        "| Job | Step | Result | Time |",
        "| --- | --- | --- | --- |",
    ]
    for s in steps:
        if s.status == USES:
            continue
        took = f"{s.seconds:.0f} s" if s.seconds else ""
        lines.append(f"| {s.job} | {s.name.replace('|', '/')} | {s.status} | {took} |")
    for s in steps:
        if s.tail:
            lines += [
                "",
                f"<details><summary>{s.job}: {s.name}</summary>",
                "",
                "```",
                *s.tail,
                "```",
                "",
                "</details>",
            ]
    lines += ["", f"Full logs on the Mac: `{logs}`."]
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--pr", type=int, required=True)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument(
        "--job", action="append", help="a check name; the three macOS ones by default"
    )
    parser.add_argument(
        "--head", help="the head commit the run must test; it stops if the PR has moved past it"
    )
    parser.add_argument("--dry-run", action="store_true", help="list the steps, run none")
    args = parser.parse_args()
    if platform.system() != "Darwin":
        print("macos-ci.py runs on macOS only", file=sys.stderr)
        return 2
    pr = gh_json(
        "pr", "view", str(args.pr), "--repo", REPO, "--json", "headRefOid,baseRefName,state"
    )
    if pr["state"] != "OPEN":
        print(f"#{args.pr} is {pr['state']}", file=sys.stderr)
        return 2
    top = Path(git("rev-parse", "--show-toplevel"))
    git("fetch", "--quiet", "origin", f"refs/pull/{args.pr}/head", pr["baseRefName"], cwd=top)
    head = pr["headRefOid"]
    if args.head and args.head != head:
        print(f"#{args.pr}'s head is {head}, not {args.head}", file=sys.stderr)
        return 2
    if git("rev-parse", "FETCH_HEAD", cwd=top) != head:
        print(f"#{args.pr}'s head moved while it was fetched; run again", file=sys.stderr)
        return 2
    main_tip = git("rev-parse", f"origin/{pr['baseRefName']}", cwd=top)
    STATE.mkdir(parents=True, exist_ok=True)
    lock = (STATE / "lock").open("w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        print("another macos-ci.py run holds the lock", file=sys.stderr)
        return 2
    temp = Path(tempfile.mkdtemp(prefix=f"macos-ci-{args.pr}-"))
    logs = temp / "logs"
    logs.mkdir()
    # target/ stays a directory inside the tree, not a link out of it: tests check that a path
    # under it is inside the source tree (xtask's corpus cache tests).
    tree = STATE / "tree"
    if (tree / ".git").exists():
        git("reset", "--quiet", "--hard", cwd=tree)
        git("clean", "-ffdxq", "-e", "/target", cwd=tree)
        git("checkout", "--quiet", "--detach", head, cwd=tree)
    else:
        git("worktree", "prune", cwd=top)
        git("worktree", "add", "--quiet", "--detach", str(tree), head, cwd=top)
        # The build directory of a run before the kept tree, when there is one.
        if (STATE / "target").is_dir():
            (STATE / "target").rename(tree / "target")
    try:
        merged = subprocess.run(
            [
                "git",
                "-c",
                "user.name=macos-ci",
                "-c",
                "user.email=macos-ci@localhost",
                "merge",
                "--quiet",
                "--no-edit",
                main_tip,
            ],
            cwd=tree,
            capture_output=True,
            text=True,
            check=False,
        )
        if merged.returncode:
            print(f"#{args.pr} does not merge with main cleanly:\n{merged.stderr}", file=sys.stderr)
            return 2
        outputs = classify(tree, main_tip)
        base: dict[str, object] = {
            "github.event_name": "pull_request",
            "github.ref": f"refs/pull/{args.pr}/merge",
            "runner.os": "macOS",
            "runner.arch": "ARM64" if platform.machine() == "arm64" else "X64",
            "runner.temp": str(temp),
            **{f"needs.changes.outputs.{k}": v for k, v in outputs.items()},
        }
        # Kept from this machine over what a step writes to GITHUB_ENV: the asset cache, which
        # CI points into the runner's temporary directory and fills each run.
        kept = {
            "QS_TEST_ASSETS": os.environ.get(
                "QS_TEST_ASSETS", str(Path.home() / ".cache/quakecstudio/test-assets")
            )
        }
        workflow = yaml.safe_load((tree / WORKFLOW).read_text())
        steps: list[Step] = []
        for key, job, entry in macos_jobs(workflow, args.job or list(MACOS_CHECKS)):
            steps += run_job(key, job, entry, base, tree, temp, logs, args.dry_run, kept)
        text = report(args.pr, head, main_tip, steps, logs)
        args.report.write_text(text)
        print(text)
        return 1 if any(s.status.startswith("failed") for s in steps) else 0
    except ExpressionError as error:
        print(f"macos-ci.py cannot follow ci.yml: {error}", file=sys.stderr)
        return 2
    finally:
        lock.close()


if __name__ == "__main__":
    sys.exit(main())
