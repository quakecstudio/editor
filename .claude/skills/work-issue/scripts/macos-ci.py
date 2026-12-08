#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run CI's macOS jobs on this Mac, for a pull request whose macOS jobs never got a runner.

Usage: macos-ci.py --pr <n> --report <file> [--head <sha>] [--job <check name>]... [--dry-run]

The steps come from .github/workflows/ci.yml itself, so the run follows the workflow: every
`run:` step of each named job (by default the three macOS checks main's ruleset requires) whose
`if:` holds for a macOS pull-request run, with the workflow's, the job's and the step's `env:`
and the shell Actions would use. The `changes` job's outputs come from running its classify
step. `uses:` steps are left to this machine: the checkout is a worktree kept between runs,
reset to the merge of the PR's head into main, as CI tests it, and cleaned of everything but its
target/, which holds the build and the oracles as CI's caches do; the tools (rustup,
cargo-nextest, python3 standing in for setup-python's python) are the ones installed here,
without the machine's own cargo and rustc settings. One run at a time: a second stops while the
first holds the lock.

Writes a Markdown report to --report, for a PR comment, and exits 0 when every step passed,
1 when one failed, 2 when the run could not start or ci.yml asks for something this runner
cannot do.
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
# The `changes` job's step whose outputs the macOS jobs read.
CLASSIFY = ("changes", "Classify the changed files")
# The worktree kept between runs and its lock.
STATE = Path.home() / ".cache" / "quakecstudio" / "macos-ci"
# A `uses:` step's result: this machine stands in for the action, and the report leaves it out.
USES = "this machine's own (uses:)"
# The lines of a failed step's output the report quotes.
TAIL_LINES = 40
# The machine's own settings that would change what cargo builds; a runner has none of them.
DROPPED_ENV = re.compile(r"^(?:CARGO_(?!HOME$)\w*|RUST\w*FLAGS|RUSTC\w*|RUSTUP_TOOLCHAIN)$")
# Actions' shells: `bash -e {0}` when none is named, `bash --noprofile --norc -eo pipefail {0}`
# for `shell: bash` (workflow syntax, "jobs.<job_id>.steps[*].shell").
DEFAULT_SHELL = ["bash", "-e", "-c"]
NAMED_BASH = ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c"]


class RunnerError(Exception):
    """Something in ci.yml or on this machine this runner cannot follow."""


TOKEN = re.compile(
    r"\s*(?:(?P<str>'(?:[^']|'')*')|(?P<op>&&|\|\||==|!=|!|\(|\))|(?P<name>[A-Za-z_][\w.-]*))"
)


class Expression:
    """An Actions expression (workflow docs, "Evaluate expressions"): literals, names from the
    context, the status functions as the job stands (`job.failed`), `!`, `==` and `!=`
    (strings compared ignoring case, as GitHub does), `&&`, `||` and parentheses. Anything
    else raises, so a step this runner cannot judge stops the run rather than being guessed."""

    def __init__(self, text: str, context: dict[str, object]) -> None:
        self.text = text
        self.context = context
        self.tokens: list[tuple[str, str]] = []
        at = 0
        while at < len(text.rstrip()):
            match = TOKEN.match(text, at)
            if not match or match.end() == at:
                raise RunnerError(f"cannot read {text[at:]!r} in {text!r}")
            kind = match.lastgroup or ""
            self.tokens.append((kind, match.group(kind)))
            at = match.end()
        self.at = 0

    def value(self) -> object:
        result = self.either()
        if self.at != len(self.tokens):
            raise RunnerError(f"unexpected {self.tokens[self.at][1]!r} in {self.text!r}")
        return result

    def peek(self) -> str | None:
        return self.tokens[self.at][1] if self.at < len(self.tokens) else None

    def take(self) -> tuple[str, str]:
        if self.at >= len(self.tokens):
            raise RunnerError(f"{self.text!r} ends early")
        self.at += 1
        return self.tokens[self.at - 1]

    def either(self) -> object:
        left = self.both()
        while self.peek() == "||":
            self.take()
            right = self.both()
            left = left if truthy(left) else right
        return left

    def both(self) -> object:
        left = self.compare()
        while self.peek() == "&&":
            self.take()
            right = self.compare()
            left = right if truthy(left) else left
        return left

    def compare(self) -> object:
        left = self.unary()
        if self.peek() in ("==", "!="):
            op = self.take()[1]
            same = equal(left, self.unary(), self.text)
            return same if op == "==" else not same
        return left

    def unary(self) -> object:
        if self.peek() == "!":
            self.take()
            return not truthy(self.unary())
        return self.primary()

    def primary(self) -> object:
        kind, token = self.take()
        if kind == "str":
            return token[1:-1].replace("''", "'")
        if token == "(":
            inner = self.either()
            if self.take()[1] != ")":
                raise RunnerError(f"unclosed ( in {self.text!r}")
            return inner
        if kind != "name":
            raise RunnerError(f"unexpected {token!r} in {self.text!r}")
        if self.peek() == "(":
            self.take()
            if self.take()[1] != ")":
                raise RunnerError(f"{token} takes no arguments here, in {self.text!r}")
            failed = bool(self.context.get("job.failed"))
            status = {"success": not failed, "always": True, "failure": failed, "cancelled": False}
            if token not in status:
                raise RunnerError(f"unknown function {token} in {self.text!r}")
            return status[token]
        if token in ("true", "false"):
            return token == "true"
        if token == "null":
            return None
        if token not in self.context:
            raise RunnerError(f"unknown name {token} in {self.text!r}")
        return self.context[token]


def truthy(value: object) -> bool:
    return value not in (False, 0, "", None)


def equal(left: object, right: object, text: str) -> bool:
    if isinstance(left, str) and isinstance(right, str):
        return left.casefold() == right.casefold()
    if type(left) is not type(right):
        raise RunnerError(
            f"comparing a {type(left).__name__} with a {type(right).__name__} in {text!r}"
        )
    return left == right


def substitute(value: object, context: dict[str, object]) -> str:
    """`value` with each `${{ expression }}` replaced by its value."""

    def one(match: re.Match[str]) -> str:
        result = Expression(match.group(1), context).value()
        if isinstance(result, bool):
            return str(result).lower()
        return "" if result is None else str(result)

    return re.sub(r"\$\{\{(.*?)\}\}", one, str(value))


def condition(step_or_job: dict, context: dict[str, object]) -> bool:
    raw = step_or_job.get("if")
    if raw is None:
        return True
    raw = str(raw).strip()
    if raw.startswith("${{") and raw.endswith("}}"):
        raw = raw[3:-2]
    return truthy(Expression(raw, context).value())


def git(*args: str, cwd: Path | None = None) -> str:
    return subprocess.run(
        ["git", *args], cwd=cwd, check=True, capture_output=True, text=True
    ).stdout.strip()


def gh_json(*args: str) -> dict:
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


def read_env_file(path: Path) -> dict[str, str]:
    """A GITHUB_ENV or GITHUB_OUTPUT file: `NAME=value` lines and `NAME<<DELIMITER` blocks."""
    values: dict[str, str] = {}
    lines = iter(path.read_text().splitlines())
    for line in lines:
        if "<<" in line and ("=" not in line or line.index("<<") < line.index("=")):
            name, delimiter = line.split("<<", 1)
            body: list[str] = []
            for inner in lines:
                if inner == delimiter:
                    break
                body.append(inner)
            else:
                raise RunnerError(f"{path.name}: {name} has no closing {delimiter}")
            values[name] = "\n".join(body)
        elif "=" in line:
            name, value = line.split("=", 1)
            values[name] = value
    return values


@dataclass
class Machine:
    """What a run's steps see of this machine."""

    tree: Path
    temp: Path
    logs: Path
    dry_run: bool
    # Kept over what a step writes to GITHUB_ENV: the asset cache, which CI points into the
    # runner's temporary directory and fills each run.
    kept: dict[str, str]
    # setup-python's `python`, as a link to python3.
    shims: Path

    def environment(self, step_env: dict[str, str], path_prefix: list[str]) -> dict[str, str]:
        own = {k: v for k, v in os.environ.items() if not DROPPED_ENV.match(k)}
        path = os.pathsep.join([*path_prefix, str(self.shims), own.get("PATH", "")])
        return {
            **own,
            **step_env,
            "PATH": path,
            "CI": "true",
            "GITHUB_ACTIONS": "true",
            "RUNNER_TEMP": str(self.temp),
            **self.kept,
        }

    def run(self, script: str, shell: list[str], cwd: Path, env: dict[str, str], log: Path) -> int:
        with log.open("w") as out:
            return subprocess.run(
                [*shell, script],
                cwd=cwd,
                env=env,
                stdout=out,
                stderr=subprocess.STDOUT,
                check=False,
            ).returncode


def step_shell(raw: dict, default: str | None) -> list[str]:
    shell = raw.get("shell") or default
    if shell is None:
        return DEFAULT_SHELL
    if shell == "bash":
        return NAMED_BASH
    raise RunnerError(f"step {raw.get('name')!r} runs in {shell}, not bash")


def classify(workflow: dict, machine: Machine, main_tip: str) -> dict[str, str]:
    """The `changes` job's outputs, from running its classify step on the merge commit."""
    job, name = CLASSIFY
    steps = [s for s in workflow["jobs"][job]["steps"] if s.get("name") == name]
    if len(steps) != 1:
        raise RunnerError(f"ci.yml's {job} job has no step {name!r}")
    output = machine.temp / "classify-output"
    output.write_text("")
    env = machine.environment({"EVENT": "pull_request", "GITHUB_OUTPUT": str(output)}, [])
    log = machine.logs / "classify.log"
    shell = step_shell(steps[0], None)
    if machine.run(steps[0]["run"], shell, machine.tree, env, log):
        raise RunnerError(f"the classify step failed: {log}")
    outputs = read_env_file(output)
    if git("rev-parse", "HEAD^1", cwd=machine.tree) != main_tip:
        raise RunnerError("the merge commit's first parent is not main")
    return outputs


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
            raise RunnerError(f"ci.yml has no job named {name!r}")
    return found


def run_job(
    key: str,
    job: dict,
    entry: dict[str, str],
    workflow: dict,
    base: dict[str, object],
    machine: Machine,
) -> list[Step]:
    context = dict(base)
    context.update({f"matrix.{k}": v for k, v in entry.items()})
    title = substitute(job.get("name", key), context)
    if not condition(job, context):
        return [Step(title, "(the whole job)", "skipped by its if:")]
    env: dict[str, str] = {}
    for source in (workflow.get("env") or {}, job.get("env") or {}):
        for name, value in source.items():
            env[name] = substitute(value, context)
            context[f"env.{name}"] = env[name]
    shell_default = ((job.get("defaults") or workflow.get("defaults") or {}).get("run") or {}).get(
        "shell"
    )
    steps: list[Step] = []
    path_prefix: list[str] = []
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
        # as Actions applies `success()` to it.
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
            raise RunnerError(f"step {name!r} puts an expression in its script")
        shell = step_shell(raw, shell_default)
        if machine.dry_run:
            step.status = "would run"
            continue
        files = {
            k: machine.temp / f"{k.lower()}-{key}-{index}"
            for k in ("GITHUB_ENV", "GITHUB_OUTPUT", "GITHUB_PATH", "GITHUB_STEP_SUMMARY")
        }
        for path in files.values():
            path.write_text("")
        process_env = machine.environment(
            {**step_env, **{k: str(v) for k, v in files.items()}}, path_prefix
        )
        log = machine.logs / f"{key}-{index:02}.log"
        started = time.monotonic()
        code = machine.run(
            script, shell, machine.tree / raw.get("working-directory", "."), process_env, log
        )
        step.seconds = time.monotonic() - started
        if code:
            step.status = f"failed (exit {code})"
            step.tail = log.read_text(errors="replace").splitlines()[-TAIL_LINES:]
            failed = True
            continue
        step.status = "passed"
        for env_name, value in read_env_file(files["GITHUB_ENV"]).items():
            if env_name not in machine.kept:
                env[env_name] = value
                context[f"env.{env_name}"] = value
        path_prefix = [*reversed(files["GITHUB_PATH"].read_text().split()), *path_prefix]
    return steps


def quoted(lines: list[str]) -> list[str]:
    """`lines` as a fenced block that no backtick run inside them closes, home paths as `~`."""
    home = str(Path.home())
    text = [line.replace(home, "~") for line in lines]
    longest = max((len(run) for line in text for run in re.findall(r"`+", line)), default=0)
    fence = "`" * max(3, longest + 1)
    return [fence, *text, fence]


def report(pr: int, head: str, main: str, steps: list[Step]) -> str:
    passed = all(not s.status.startswith(("failed", "not run")) for s in steps)
    if any(s.status == "would run" for s in steps):
        result = "a dry run; no step ran"
    else:
        result = "every step passed" if passed else "a step failed"
    jobs = ", ".join(f"`{c}`" for c in sorted({s.job for s in steps}))
    lines = [
        "## macOS jobs run locally",
        "",
        (
            f"GitHub gave {jobs} no macOS runner, so they ran on a Mac instead "
            "(`.claude/skills/work-issue/scripts/macos-ci.py`), "
            f"on #{pr}'s head `{head[:12]}` merged into main `{main[:12]}`, "
            f"macOS {platform.mac_ver()[0]} {platform.machine()}."
        ),
        "",
        f"**Result: {result}.**",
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
            summary = f"{s.job}: {s.name}".replace("<", "&lt;")
            lines += [
                "",
                f"<details><summary>{summary}</summary>",
                "",
                *quoted(s.tail),
                "",
                "</details>",
            ]
    return "\n".join(lines) + "\n"


def prepare_tree(top: Path, head: str, main_tip: str) -> Path:
    """The kept worktree at the merge of `head` into `main_tip`, main its first parent as in
    CI's merge commit. target/ stays a directory inside it, not a link out: tests check that a
    path under it is inside the source tree (xtask's corpus cache tests)."""
    tree = STATE / "tree"
    if (tree / ".git").exists():
        git("reset", "--quiet", "--hard", cwd=tree)
        git("clean", "-ffdxq", "-e", "/target", cwd=tree)
        git("checkout", "--quiet", "--detach", main_tip, cwd=tree)
    else:
        git("worktree", "prune", cwd=top)
        git("worktree", "add", "--quiet", "--detach", str(tree), main_tip, cwd=top)
    merged = subprocess.run(
        [
            "git",
            "-c",
            "user.name=macos-ci",
            "-c",
            "user.email=macos-ci@localhost",
            "merge",
            "--quiet",
            "--no-ff",
            "--no-edit",
            head,
        ],
        cwd=tree,
        capture_output=True,
        text=True,
        check=False,
    )
    if merged.returncode:
        raise RunnerError(f"the head does not merge with main cleanly:\n{merged.stderr}")
    return tree


def run(args: argparse.Namespace) -> int:
    pr = gh_json(
        "pr", "view", str(args.pr), "--repo", REPO, "--json", "headRefOid,baseRefName,state"
    )
    if pr["state"] != "OPEN":
        raise RunnerError(f"#{args.pr} is {pr['state']}")
    top = Path(git("rev-parse", "--show-toplevel"))
    git("fetch", "--quiet", "origin", f"refs/pull/{args.pr}/head", pr["baseRefName"], cwd=top)
    head = pr["headRefOid"]
    if args.head and args.head != head:
        raise RunnerError(f"#{args.pr}'s head is {head}, not {args.head}")
    if git("rev-parse", "FETCH_HEAD", cwd=top) != head:
        raise RunnerError(f"#{args.pr}'s head moved while it was fetched; run again")
    main_tip = git("rev-parse", f"origin/{pr['baseRefName']}", cwd=top)
    temp = Path(tempfile.mkdtemp(prefix=f"macos-ci-{args.pr}-"))
    shims = temp / "bin"
    shims.mkdir()
    python3 = subprocess.run(["which", "python3"], capture_output=True, text=True, check=True)
    (shims / "python").symlink_to(python3.stdout.strip())
    machine = Machine(
        tree=prepare_tree(top, head, main_tip),
        temp=temp,
        logs=temp / "logs",
        dry_run=args.dry_run,
        kept={
            "QS_TEST_ASSETS": os.environ.get(
                "QS_TEST_ASSETS", str(Path.home() / ".cache/quakecstudio/test-assets")
            )
        },
        shims=shims,
    )
    machine.logs.mkdir()
    workflow = yaml.safe_load((machine.tree / WORKFLOW).read_text())
    outputs = classify(workflow, machine, main_tip)
    base: dict[str, object] = {
        "github.event_name": "pull_request",
        "github.ref": f"refs/pull/{args.pr}/merge",
        "github.event.merge_group.base_sha": "",
        "runner.os": "macOS",
        "runner.arch": "ARM64" if platform.machine() == "arm64" else "X64",
        "runner.temp": str(temp),
        **{f"needs.changes.outputs.{k}": v for k, v in outputs.items()},
    }
    steps: list[Step] = []
    for key, job, entry in macos_jobs(workflow, args.job or list(MACOS_CHECKS)):
        steps += run_job(key, job, entry, workflow, base, machine)
    args.report.write_text(report(args.pr, head, main_tip, steps))
    print(f"macos-ci.py: logs in {machine.logs}", file=sys.stderr)
    return 1 if any(s.status.startswith("failed") for s in steps) else 0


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
    STATE.mkdir(parents=True, exist_ok=True)
    with (STATE / "lock").open("w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print("another macos-ci.py run holds the lock", file=sys.stderr)
            return 2
        try:
            return run(args)
        except (
            RunnerError,
            subprocess.CalledProcessError,
            OSError,
            KeyError,
            yaml.YAMLError,
        ) as error:
            detail = getattr(error, "stderr", "") or ""
            print(f"macos-ci.py could not run: {error} {detail}".rstrip(), file=sys.stderr)
            return 2


if __name__ == "__main__":
    sys.exit(main())
