---
name: work-issue
description: Take one QuakeC Studio GitHub issue from open to merged - read it, check its dependencies, implement it on a branch to its acceptance criteria and the definition of done, open a PR, wait for CI and squash-merge it. Use for any single plan issue.
argument-hint: "[issue-number]"
allowed-tools: Bash(${CLAUDE_SKILL_DIR}/scripts/start.sh *) Bash(${CLAUDE_SKILL_DIR}/scripts/land.sh *) Bash(python3 plan/*) Bash(gh issue view *) Bash(gh issue edit *) Bash(gh issue comment *) Bash(gh pr *)
---

# Work one issue

Issue: #$ARGUMENTS

## 1. Read before touching anything

1. `gh issue view $ARGUMENTS` - the deliverable, acceptance criteria, verification, requirement IDs, dependencies and the definition of done are all in the body.
2. Every dependency in "Depends on" must be closed. If one is open, stop and report it; do not work around it.
3. Look up each requirement ID in `plan/requirements.yaml` and read the matching section of `docs/design/design-doc.md`. For UI work, open the mockups in `docs/design/mockups/` and match them.
4. Check the labels:
   - `needs:human`: do not implement or merge. Use the `prepare-decision` skill (decisions) or prepare what a person needs and comment on the issue (hardware, credentials, legal, the MVP release). Then stop.
   - `escalated`: a person has been asked to resolve something; read the latest comment and stop unless it says the blocker is resolved.
   - `c-tools`: the work is C code in `oracles/` (the oracles, including id's engine as the engine oracle). If it needs a repository that does not exist yet, stop and report it: Justin creates repositories.
   - `type:readiness`: use the `readiness-review` skill instead.
   - `type:gate`: use the `gate-review` skill instead.
5. Never commit Quake game data (pak0/pak1) or QuakeC 1.06, which has no license. Fetch third-party sources and corpora by checksum instead of vendoring them.

## 2. Build it

1. `git switch main && git pull --ff-only`, then `git switch -c <type>/<issue-number>-<short-slug>`, for example `feat/45-qc-types`. Mark the issue In Progress on the project board: `${CLAUDE_SKILL_DIR}/scripts/start.sh $ARGUMENTS` (quiet on success; closing the issue moves it to Done).
2. Before writing code for a refactor, a move or a deletion, list every site it touches with a script (`rg`, `ast-grep`, the compiler) and classify each one; for any other issue, check the claims about the code its summary rests on. If a claim is false, or a site does not fit the plan, stop: re-check every remaining step of the issue for the same kind of problem, then report everything found to Justin in one message, in plain words, with the options for each (`development-discipline.md`, rules 15 to 19). Never ask about blockers one at a time as they turn up.
3. Do exactly what the deliverable says, at the paths it names. Follow `docs/conventions.md`: no panics, `unwrap` or `expect` in shipped crates; a crate depends only on lower layers; every source file starts with the `GPL-3.0-or-later` SPDX line.
   - Write to CONV-17 as you go, not at review (`docs/conventions.md`, "Type design (CONV-17)"): every number but 0, 1 and 2 is a named `const`; an ID or a unit is a newtype, not a raw `usize` or `f32`; behaviour that reads one type is a method on it, not a free function; a closed set of choices is an enum, not a `bool` or a string; a library crate's errors are an enum, not `String`. `cargo xtask conventions` fails on each of these the code adds, and `docs/audits/conv-17-baseline.tsv` never takes an entry for new code: `cargo xtask conv17-baseline` only removes lines, and adding one by hand to get green is weakening a check; the one exception is listed code moved or renamed unchanged, whose lines move with it, each with a comment saying so.
   - Porting from id's source is encouraged (the project is GPL-3.0-or-later, ADR-0002). Keep id's copyright line in the file header, cite the file and function you ported, write the behaviour up in `docs/spec/`, and prove it with a differential test against the oracle, as `docs/porting.md` says.
4. Meet every acceptance criterion with a test or a recorded result. Tests that pin a spec rule cite the spec section.
5. Run the checks. Working alone on the machine: `make ci` (or `cargo xtask ci`), which includes the plan checks and every test. When other agents share the machine: `cargo build --locked`, `cargo clippy --locked --all-targets --all-features -- -D warnings`, `cargo fmt --all --check`, `cargo nextest run -p <crate>` for the crates touched and the plan checks, and let the PR's CI run the rest; several `make ci` at once exhaust the machine.
   For a change to a crate of layers L0 to L3, run cargo-mutants on the diff before opening the PR: `git diff origin/main...HEAD > /tmp/diff.patch && cargo mutants -p <crate> --profile mutants --test-tool nextest --in-diff /tmp/diff.patch`, and kill every survivor with a test or record it in the PR body as equivalent, with its reason (TEST-2, `docs/testing.md`). Finding them here costs minutes; finding them in a review costs a review round.
6. If the work shows the plan is wrong or incomplete, change it with the `plan-change` skill. Plan changes and follow-up issues, doc fixes and small fixes found along the way go in this issue's PR as separate, clearly messaged commits, never in a PR of their own, since every PR runs the full CI matrix. Never leave them in a comment.

## 3. Land it

1. Commit with Conventional Commits. No Co-Authored-By trailers. Plain hyphens, not em or en dashes.
2. Push and open the PR: `gh pr create --title "<conventional title>" --body "<what changed, how each acceptance criterion is met>\n\nCloses #$ARGUMENTS"`.
3. Review the code before it lands; `land.sh` refuses a body without the section this step writes (`check-code-review.sh`). Run the `code-review` skill at high effort on the PR's diff (`/code-review high <pr-number>`), which may start agents of its own (Justin, 2026-12-31), wait for its findings, and check the diff yourself against `docs/conventions.md`, "Type design (CONV-17)". Fix every finding on the branch, in its proper place: `land.sh` refuses a section that leaves one "not changed", "left as it is" or deferred unless the item says Justin decided it (`development-discipline.md`, rule 6). A finding that is wrong is answered with a reason, then append a "Code review" section to the PR body, keeping the rest of it (`Closes #` included): write the current body (`gh pr view <pr-number> --json body --jq .body`) and the new section to one file and pass it to `gh pr edit <pr-number> --body-file <file>`. The section gives the effort level as `/code-review high` (or `effort: high`) and, for each finding, what it was and whether it was fixed (with the commit) or answered (with the reason), or says the review found nothing. This is a self-review by the agent that wrote the code, not an independent review: it catches mistakes before merge, and it does not replace the readiness review of a layer, which needs a reviewer who did not write the code.
4. Land it: `${CLAUDE_SKILL_DIR}/scripts/land.sh <pr-number>`. It waits for CI and squash-merges the PR once its required checks pass (agents may do this themselves); if the merge queue is turned back on, the same command queues the PR and waits for the queue to merge it. When the only checks that did not pass are macOS jobs GitHub cancelled for want of a runner, it never reruns them: it runs the unit tests, the macOS build and the asset checks on this Mac (`scripts/macos-ci.sh`), comments the result on the PR and merges with `--admin` if all passed (`docs/ci.md`, "Protection of main"); a local command that fails stops it like a failing check. After the merge, merge `main` into any other open branch.
5. Never wait on CI or GitHub with a long `sleep` (such as `sleep 600; gh run view ...`). Watch instead: `gh pr checks <pr> --watch --fail-fast --interval 30` for a PR's checks, `gh run watch <run-id> --exit-status --interval 60` for a workflow run. Run long local jobs (cargo-mutants, fuzzing, differential runs) in the background with a completion notification instead of sleep-polling them.
6. If CI fails, fix the cause on the branch and run `land.sh` again. Never skip, disable or loosen a test, a lint or a ratchet to get green.
   If you cannot finish without a person (a missing repository, a credential, a decision the plan does not cover), add the `escalated` label (`gh issue edit $ARGUMENTS --add-label escalated`), comment with exactly what is needed, mention @jplock and stop.
7. When it has merged, confirm the issue closed (`gh issue view $ARGUMENTS --json state`). Report the PR, what it delivered, the code review's outcome and any follow-up issues you filed.
