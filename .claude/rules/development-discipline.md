# Development discipline

Read before design, planning, implementation or review work. Adapted from vouch's rules; each one
came from a session that went wrong without it.

## Design

1. **Decisions belong to a person.** A choice between product or workflow models (what is
   automatic and what the modder confirms, what the agent may do unasked) goes to Justin
   with every viable option, including the plain manual one, as a `type:decision` issue and a
   draft ADR (`/prepare-decision`). Recommend and rank; never quietly drop an option.
2. **Lead with prior art.** Before designing something new, say how established tools solve
   it (id's tools, FTEQCC, TrenchBroom, ericw-tools, Zed, rust-analyzer, Roblox Studio) and
   name the model being followed.
3. **Show the concrete thing.** A UI proposal shows the screen, the labels and the exact
   text, matched to the mockups in `docs/design/`. If a question has to be asked twice,
   draw it.
4. **State the cost first.** Before starting, give the expected size and the slimmest
   alternative that still meets the issue.

## Implementation

5. **The issue's deliverable is the contract.** Build exactly what it names, at the paths it
   names. If it is wrong, change the plan (`/plan-change`) rather than delivering something
   else.
6. **Fix the class, not the instance.** When a bug shows an invariant ("every opcode that
   writes a global must ..."), find every code path that touches it and fix them all in one
   change, with a test for each. No bandaids:
   - Before writing a fix, say what the one rule is and where it lives: for a port, the
     upstream function, read whole. A special case for one type inside code that follows an
     upstream switch, or a new table beside one of the same shape, is a patch on a symptom.
   - When a comparison or a review turns up several differences, list them all and group
     them by the rule each comes from before fixing any. Fixing each as it is found is how
     one rule becomes four patches (PR 1048, 2026-11-19).
   - A review's finding is fixed on the branch, in its proper place, before the PR lands. It
     is never written off as "not changed" or "a refactor for its own change": `land.sh`
     refuses such a body unless the item says Justin decided it stays
     (`check-code-review.sh`).
7. **Scripted edits must prove they landed.** A `sed` or `str.replace` that misses its anchor
   changes nothing and reports success. After a scripted edit, search for the new text and
   for the absence of the old. Prefer edit tools that fail on a missed match.
8. **Completion needs evidence.** "Done, tests pass" counts only with the commands run and
   their results. Before reporting, check each claim against output from this session; say
   plainly what was not run.
9. **Never weaken a check to get green.** No skipped, ignored or loosened test, lint, ratchet
   or baseline entry to make CI pass. Fix the cause, or escalate.

## Diagnostics and retries

10. **Diagnostics are read-only.** Inspect with read forms: `git config --get`, not
    `git config <key> <value>`, which writes. The same goes for any tool where read and
    write share a verb.
11. **Three strikes, then re-diagnose.** If a command fails three times, stop retrying and
    check the diagnosis again from scratch; the cause can change while you retry.
12. **Watch, don't sleep.** Never wait on CI or GitHub with a long `sleep` such as
    `sleep 600; gh run view ...`. Use `gh pr checks <pr> --watch --fail-fast --interval 30`
    for a PR's checks and `gh run watch <run-id> --exit-status --interval 60` for a workflow
    run: gh's defaults (every 10 s and every 3 s) trip GitHub's secondary rate limit when
    several agents watch at once. Run long local jobs (cargo-mutants, fuzzing, differential
    runs) in the background with a completion notification instead of sleep-polling them.

## Agents working together

13. **Judge progress by evidence, not silence.** Before calling another agent stuck, look
    at the files: modification times, new commits, `target/` activity.
14. **One writer per working tree.** Parallel agents use separate worktrees. To hand work
    over, stop the first agent and save its diff before the next one starts.

## Plans and premises

Added after the compiler split (ADR-0032, L-110, 2026-12-07): the ADR claimed a set of
diagnostics came only from code generation, nobody checked, and the claim failed three times
partway through the work, each time as a new question to Justin.

15. **Prove every premise before proposing.** An ADR, a plan change or a multi-issue plan
    rests on facts about the code ("only code generation raises these diagnostics", "nothing
    else reads this field"). Before it goes to Justin, check each one with a command and write
    down the command and its result: in an ADR, under "Verified premises". Read every test
    that pins the behaviour, including the cases where it appears next to an error, and check
    whether it changes what the code does next. Measure a cost with a probe; never estimate
    it. A premise that was not checked is labelled unverified.
16. **Inventory before a refactor.** Before moving or deleting code, list every site it
    touches with a script (`rg`, `ast-grep`, the compiler), classify each one, and put the
    list in the issue or the PR. A site found halfway through is a site the plan missed.
17. **Hardest step first.** Before the plan is written, try its riskiest step as a throwaway
    spike. The plan is built on what the spike showed, not on what was expected.
18. **One broken premise means re-check them all.** When a premise fails partway through,
    stop. Check every remaining step for the same kind of problem, then report everything
    found in one message, with the options for each. Never surface blockers one question at
    a time.
19. **Plain words.** Messages, issues and PR bodies for Justin say what the code does in
    ordinary language ("turns the checked code into progs.dat instructions"), not compiler or
    project jargon ("lowering"). Explain a term the reader may not know the first time it is
    used.
