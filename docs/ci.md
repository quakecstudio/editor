# CI and the protection of main

CI runs on every pull request (QA-1, PM-4, CONV-7). Nothing reaches `main` except through a
pull request, which merges only when every required check below has passed on it, so a push
to `main` is not checked again. The merge queue is off (since 2026-10-30: it re-ran the full
suite on PRs that were already green). A PR need not be up to date with `main` to merge, so
after each merge the agent merges `main` into any other open branch before landing it. The
`merge_group` triggers stay in the workflows so that turning the queue back on needs only the
ruleset; with it on, every job also runs on each merge group.

## When each run happens

| Run | Ref | What runs | Why |
| --- | --- | --- | --- |
| Pull request | `refs/pull/<n>/merge` | every job; `Test Assets (linux)` runs the deletion checks only when the parser chain changed | finds a problem on every platform before the change merges |
| Merge group, only with the queue on | `refs/heads/gh-readonly-queue/main/...` | every job and every step except `Dependency Review` | checks exactly what lands on `main` |
| Cache run on `main` (`ci.yml` only) | `refs/heads/main` | every job except `Format`, `cargo-deny` and `Dependency Review`, but only the steps that fill a cache: `Unit Tests` builds the tests without running them (`nextest --no-run`) and the oracles without their checks (`oracles build`), and `Test Assets` only fetches and builds what its caches hold; the tests passed on the pull request | fills the caches; see below |

That is the full path. A pull request or merge group that changes only documentation, the
plan or agent files takes the light path instead ([below](#light-changes)).

The single-token deletion checks of id 1.01 (`cargo xtask parse-corpus --deletions`, P1-21) and of
the rerelease under the FTEQCC profile (`--fteqcc --deletions`, P2-51) reparse each file once per
token and are the steps that take minutes. They say something new only when the parser chain they
exercise changes. So `Classify the change` sets a `parser` output in two cases:

- the diff touches `qc-diag`, `qc-lexer`, `qc-preproc`, `qc-syntax`, the xtask code that drives them
  (`parse_corpus.rs`, `lex_corpus.rs`), `corpus/manifest.toml` or `Cargo.lock`;
- there is no diff to compare (the weekly and manual runs).

The checks run on such a pull request, on those runs, and in every merge group when the queue is on;
never in a cache run on `main`. In a run that does them, the `Test Assets (linux)` job builds xtask
at `opt-level` 3 (`CARGO_PROFILE_DEV_OPT_LEVEL`), once for all its steps, with debug assertions and
overflow checks still on. A step skipped this way still lets its job report success, so the required
check names never change.

### Light changes

A pull request or merge group that changes only documentation, the plan or agent files
takes the light path: every required check still reports success under its exact name, but
only the checks that read those files do any work. The first job of `ci.yml`,
`Classify the change` (not a required check), runs
[`scripts/ci-changes.sh`](../scripts/ci-changes.sh) on the run's diff, and every other job
needs it:

| Event | Diff |
| --- | --- |
| Pull request | the merge commit against its first parent, the base branch |
| Merge group (queue on) | `merge_group.base_sha` against the group's head |
| Push to `main` | `before` against the pushed commit; every path in the push filter is full, so this run is always full |
| Schedule, `workflow_dispatch` | none: full |

A change is light when every changed file is on this allowlist, and full otherwise. An empty
diff, a diff that cannot be computed (an unknown or unfetchable base, an all-zero `before`)
and a failed `Classify the change` job are all full. Renames count both paths.

| Light | Why only `cargo xtask ci` and xtask's tests read it |
| --- | --- |
| `docs/**`, except `docs/spec/**` and `docs/agent-reference/**` | read by `cargo xtask` `adr`, `conventions`, `citations`, `licenses` (and `docs/porting.md` through it), `attribution`, `contrast` (`docs/design/tokens.toml`) and `commands` (`docs/commands.md`), and by xtask's tests: the same checks on the repository, the porting-header rules and the benchmark budgets (`docs/perf-budgets.md`) |
| `plan/**` | read by the `plan`, `plan-tests` and `citations` steps of `cargo xtask ci` |
| `.claude/**`, `.kiro/**` | read only by `cargo xtask citations`, `licenses` and its test, and by xtask's tests of `.claude/skills/work-issue/scripts/check-pr-body.sh` |
| `*.md` at the root (`README.md`, `CLAUDE.md`, `AGENTS.md`, `ATTRIBUTION.md`, ...) | read only by `cargo xtask citations`, `licenses` and `attribution` and their tests |

Never light, whatever directory they are in:

- `docs/spec/**`: the spec-citation ratchet in `qs-tests` (`spec_coverage.rs`), the test
  vectors several crates read, and `corpus/language_coverage.py` in `Test Assets (linux)`.
- `docs/agent-reference/**`: `qs-workbench` embeds each topic for `project.reference`, and
  its tests check that the reference names only commands there are (L-45).
- Any `.rs` file: `qs-tests` reads every `.rs` file in the tree for spec citations.
- Everything else, including `.github/**`, `specs/**`, `scripts/**`, crate READMEs and any
  path the script does not know.

No crate but xtask reads a light path in its tests or build: the only repository files the
other crates' tests open or embed with `include_str!` and `include_bytes!` are under
`docs/spec/` and `docs/agent-reference/`, and no crate has a build script. On the light path:

| Check | What it does |
| --- | --- |
| `cargo xtask ci` | everything, as on a full run: the plan checks, cached specs, conventions, ADRs, layers, licenses, citations, attribution, contrast, the command engine's release-build guard check, the command reference check and both fixture checks |
| `Unit Tests (linux)`, `(macos)`, `(windows)` | `cargo nextest run --locked -p xtask --all-features` on each OS instead of the whole workspace, still with Python and ast-grep, and no oracles |
| `Format`, `Clippy`, `cargo-deny`, `Build (macos-universal)` | the job is skipped by its `if:`, which reports success |
| `Build (linux-x86_64)` and the other build entries, `Test Assets (linux)`, `(macos)`, `(windows)` | every step is skipped, so the job reports success under its matrix name |
| `Dependency Review` | unchanged; `.github/**` is never light |

GitHub's [troubleshooting page for required status checks](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks#handling-skipped-but-required-checks)
decides the shape: "If a workflow is skipped due to path filtering, branch filtering or a
commit message, then checks associated with that workflow will remain in a "Pending" state.
A pull request that requires those checks to be successful will be blocked from merging."
and "If, however, a job within a workflow is skipped due to a conditional, it will report
its status as "Success"." So `ci.yml` has no `paths:` filter on pull requests or merge
groups. The same page warns: "When a job fails, any jobs that depend on the failed job are
skipped and do not report a failure." Every job that needs `Classify the change` therefore
has `!cancelled()` in its `if:` and treats an empty output as full, so a failed
classification runs everything rather than skipping it. The page does not say what name a
matrix job skipped by its `if:` reports, so the matrix jobs skip their steps instead and
each entry reports its own name.

The script's tests are `xtask/src/ci/changes_tests.rs` (each category, the unknown-path
fallback, renames, an empty diff and an unknown base); they run with xtask's tests, so on
the light path too.

### Caches

A cache is scoped to the ref of the run that saves it, and a run can restore only caches of its own
ref, of `main` and, for a pull request, of its base branch ([GitHub's dependency caching
reference](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#restrictions-for-accessing-a-cache)).
A merge group runs on its own temporary branch, so a cache saved there can be restored by no pull
request and no later group. Every cache in `ci.yml` is therefore saved only by a run on `main`
(`save-if` for `Swatinem/rust-cache`, `actions/cache/save` with an `if` for the others) and only
restored elsewhere. A cache changes only when its key does. So `ci.yml` runs on a push to `main`
only when a file that a key depends on changes: `Cargo.lock`, any `Cargo.toml`,
`.cargo/config.toml`, `rust-toolchain.toml`, `oracles/`, the xtask oracle code,
`corpus/manifest.toml` or `ci.yml` itself, whose `env` is part of the Rust cache keys. It also runs
weekly, so a cache evicted after seven days unused or one whose key changed with the runner image is
refilled, and on demand (`workflow_dispatch`); those two runs test in full. The push paths must list
every input of every cache key.

### Stopping at the first failure

A run stops as soon as one test fails, at two levels (P2-146):

- Within a job, `Unit Tests` runs the workspace with [cargo-nextest](https://nexte.st/): `cargo
  nextest run`, installed through `taiki-e/install-action` at a pinned version. By default it stops
  scheduling tests after the first failure. So the job ends at that test instead of running every
  binary to the end. The light path's xtask-only step uses the same command. nextest runs no doc
  tests, and the workspace has none: every rustdoc code block is `text`.
- Across a matrix, `Unit Tests` and `Build` set
  `fail-fast: true`, so the first OS or target that fails cancels its siblings and frees
  their runners. A cancelled job shows as cancelled, not failed: the failure to read is the
  one that was not cancelled.

## Workflows

[`.github/workflows/ci.yml`](../.github/workflows/ci.yml):

| Check | Runs on | What it does |
| --- | --- | --- |
| `Format` | Linux | `cargo fmt --all --check` |
| `Clippy` | Linux | `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, after installing ALSA's headers (`libasound2-dev`) |
| `Unit Tests (linux)`, `Unit Tests (macos)`, `Unit Tests (windows)` | each OS | Runs `cargo nextest run --locked --workspace --all-features` with cargo-nextest 0.9.152. Python 3.12 and ast-grep are installed for xtask's conventions test, which runs `scripts/game-seam.py`. On Linux it first installs ALSA's headers, `libasound2-dev`, which the preview host's sound output links, and Mesa's software Vulkan driver, `mesa-vulkan-drivers`, for the UI snapshot harness, which renders through wgpu. A failing run keeps the snapshots that did not match as the `snapshots-<os>` artifact.<br><br>Then runs `cargo xtask oracles`. It fetches id's and FTEQCC's sources by checksum, and builds the VM oracle, id's qcc and FTEQCC with the system C compiler. It runs every VM vector through the VM oracle ([`oracles/README.md`](../oracles/README.md)). The fetched sources and binaries are cached, keyed on `oracles/` and the xtask code that builds them.<br><br>The builtin differential, FTEQCC and qcc on 78870 cases, takes half an hour on a runner. It runs live only when the change touches `oracles/`, `xtask/src/oracles.rs`, `xtask/src/oracles/` or `xtask/fixtures/oracles/`, or when the base is unknown. Otherwise `cargo xtask oracles --recorded` checks against recordings, in about a minute. It checks the profiles and the project graph against the outcomes `xtask/fixtures/oracles/builtin-outcomes.json` records. It checks the FTEQCC profile against the 1000 grammar programs and outcomes `xtask/fixtures/oracles/grammar-outcomes.json` records (DIFF-13). The nightly `Differential` workflow runs the live check on `main` |
| `Build (linux-x86_64)`, `Build (linux-aarch64)` | x86_64 and arm64 Linux runners | after installing ALSA's headers, `cargo build --profile ci --locked --workspace` for `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` |
| `Build (windows-x86_64)`, `Build (windows-aarch64)` | Windows | the same for `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` (cross-compiled) |
| `Build (macos-universal)` | macOS | builds `aarch64-apple-darwin`, the one macOS target (Apple silicon), and keeps the preview host with its SHA-256 as the `quakec-engine-macos-arm64` artifact; every build job keeps the preview host and its SHA-256 as the `quakec-engine-<target>` artifact for seven days (P3-02). The job keeps the name the default-branch ruleset requires |
| `cargo xtask ci` | Linux | Runs the command `make ci` runs, less the steps another job runs with the same command (`cargo xtask ci --skip`, [below](#which-job-runs-each-step-of-cargo-xtask-ci)):<br>- The plan checks: `plan/check.py` and its tests, with PyYAML installed.<br>- The cached specifications: `scripts/refresh-specs.sh --verify`, offline. It fails naming any file under `specs/` whose SHA-256 differs from `specs/manifest.tsv`, that is listed but missing, or that has no row.<br>- The conventions, with ast-grep installed for `scripts/game-seam.py --check`: every branch on a game is a `match` that names every variant (ADR-0033).<br>- ADRs, layers, licenses, attribution and contrast.<br>- The citations: each upstream source fetched at its commit from GitHub, and every name and quotation of it looked up ([porting.md](porting.md#the-rule-cargo-xtask-citations-enforces)).<br>- The `qs-commands` `release_guard` example, built and run under `--profile release`. It shows that the command guard catches a panic in a release build (P2-12). A test target would not show it, because Cargo builds tests with unwind whatever the profile says.<br>- The `commands` check: `docs/commands.md` matches the command registry.<br>- On a cache run on `main`, fmt and cargo-deny too |
| `cargo-deny` | Linux | `cargo deny --locked --all-features check advisories bans licenses sources` with cargo-deny 0.22.0, the version the `cargo xtask ci` job installs |
| `Dependency Review` | Linux | `dependency-review-action` on pull requests; skipped on merge groups and cache runs, which a required check accepts |
| `Test Assets (linux)`, `Test Assets (macos)`, `Test Assets (windows)` | each OS | **On each OS, in order:**<br>- The `language_coverage.py` tests, then `cargo xtask corpus verify`, then `cargo xtask assets fetch` and `precache` ([test-assets.md](test-assets.md)).<br>- `cargo xtask oracles engine` on `oracles/engine/routes/start.route`. It builds the oracles and plays the route twice through id's server on LibreQuake's start map. The two traces must agree and match `start.expected.jsonl` in canonical form, so the run is the same on every OS (P3-23, [`oracles/README.md`](../oracles/README.md#the-engine-oracle)).<br>- `cargo xtask corpus fetch quakeworld` and `cargo xtask oracles engine --game quakeworld` on `oracles/qwsv/routes/start.route`. It signs a client on to id's QuakeWorld server, qwsv, and plays the same moves twice with id's `qwprogs.dat` over LibreQuake's `id1`. The traces and signon schedules must agree and match `start.expected.jsonl` and `start.expected.signon` (L-93, [`oracles/README.md`](../oracles/README.md#the-quakeworld-server-oracle)).<br>- `cargo xtask sim-diff --game quakeworld` on the same route. It plays the route through qwsv and `qs-sim`, their packets to the client and the rate choke included. It fails on the first frame whose globals or edict fields differ (QW-5 to QW-13).<br>- `cargo xtask sim-diff` on the engine oracle's start route. It plays the route through `qs-sim` too, and fails on the first frame whose globals or edict fields differ from id's server's (P3-25, [DIFF-16](spec/differential.md)). It does the same on `console.route`, `coop.route` (two players in coop) and `deathmatch.route` (four in deathmatch on LibreQuake's `lqdm11`, L-85, DIFF-16.7).<br><br>**On Linux only, in order:**<br>- `cargo xtask engines --check`. It fetches the engine-target database's fact sources by checksum, and fails when `crates/qc-engines/src/tables.rs` or `crates/qc-builtins/src/fte/table.rs` differs from what they give ([engine-targets.md](spec/engine-targets.md), ENGT-1.2).<br>- `cargo xtask corpus fetch id-1.01`, which writes id 1.01 to the cache by checksum.<br>- `corpus/language_coverage.py`, which checks that [`docs/spec/language.md`](spec/language.md) covers every construct id's QuakeC 1.01 uses.<br>- `cargo xtask lex-corpus`, which lexes every `.qc` file and preprocesses the files `progs.src` lists with no errors.<br>- `cargo xtask oracles id101` on the same files. It compiles them with id's qcc, checks the progs.dat's SHA-256 and traces two scenarios with the VM oracle.<br>- `cargo xtask parse-corpus`. It parses id 1.01 with no errors, and checks that every file of the rerelease, Copper and Arcane Dimensions round-trips through the syntax tree.<br>- When the parser chain changed ([above](#when-each-run-happens)), `cargo xtask parse-corpus --deletions`. It deletes each token of id 1.01 in turn to check that recovery stays local. With `--fteqcc` it does the same on the rerelease under the FTEQCC profile.<br>- `cargo xtask oracles rerelease` on the six rerelease codebases. It compiles each with FTEQCC to a version 6 progs.dat with vanilla opcodes only and a `.lno`. It checks both against recorded SHA-256 digests and keeps them in `target/oracles/rerelease`, cached on `oracles/`, the xtask oracle code and `corpus/manifest.toml`.<br>- `cargo xtask corpus build`, which checks that every progs.dat those oracles build round-trips through `qc-progs` byte for byte.<br>- `cargo xtask differential --fast`. It runs id 1.01 end to end in the VM oracle and QuakeC Studio's runner, and fails on any divergence DIFF-10.1 does not list. This is the differential VM suite QA-1 names. The full corpus runs nightly ([below](#differential)).<br>- `cargo xtask compiler-diff --fast`. It compiles id 1.01 with id's qcc and with `qc-codegen`, and calls every function of each progs in `qc-vm` 32 times. It fails on any divergence, or when less than 90% of qcc's statements ran. This is the compiler differential ([DIFF-12](spec/differential.md)). 128 rounds run nightly.<br>- `cargo xtask corpus fetch` of every map in the manifest and `cargo xtask map-corpus`, which checks that each reads and writes back through `qs-map` byte for byte.<br>- The `qs-vfs` `walk` example on the LibreQuake lite asset, which loads every BSP, `.lit`, alias model, sprite and sound in it.<br><br>**Then on every OS:**<br>- `cargo xtask bridge-client` on the same asset. It builds the preview host and runs `qs-engine`'s client against it headless, launched through a run root whose `id1` is a link (P3-06).<br>- `cargo xtask scenario` on `xtask/fixtures/scenarios/start.scenario`. It plays the scenario in `qs-sim` on LibreQuake's start map ten times, and fails unless every run passes with the same result (P3-19, SCN-2.5).<br>- On Linux, `cargo xtask bot-match` on `bots-deathmatch.scenario` in the same folder. It plays four bots until each has moved around the level, one has killed another, and one that died has brought itself back and moved again. It fails when the scenario's frames run out first, or when a second match goes another way (L-87).<br>- On Linux, `cargo xtask scenario` on `bots-coop.scenario`, twice. A bot follows the player and kills a monster (L-87).<br>- On macOS, whose file system ignores case as FreeCS needs, `quakec-ide run project.build` on FreeCS and `cargo xtask scenario` on `freecs-rules.scenario` with what it built. The server program adds its game rule, which is a program of its own, and the rule makes the player one of its class (P9-17, FTEVM-24).<br>- On Linux, `cargo xtask bench soak`. It runs twenty rounds of each soak in [perf-budgets.md](perf-budgets.md), and fails when one grows past its row, or when one that leaks on purpose does not (TEST-13).<br><br>The download cache holds the asset archives and the repository archives that `corpus fetch` reads. It is keyed on the SHA-256 of `corpus/manifest.toml` and saved after the last fetch |

### Which job runs each step of cargo xtask ci

`make ci` runs every step of `cargo xtask ci` (`xtask/src/ci.rs`). In CI, five of them have a
job of their own that runs the same command, so the `cargo xtask ci` job leaves them out with
`--skip` and each runs once per CI run. A run on `main` skips `Format` and `cargo-deny`, so
there the `cargo xtask ci` job runs fmt and deny itself.

| Step (`--skip` name) | Command | Pull request and merge group | Cache run on `main` |
| --- | --- | --- | --- |
| `fmt` | `cargo fmt --all --check` | `Format` | `cargo xtask ci` |
| `plan` | `python3 plan/check.py` | `cargo xtask ci` | `cargo xtask ci` |
| `plan-tests` | `python3 -m unittest discover -s plan -p test_*.py` | `cargo xtask ci` | `cargo xtask ci` |
| `specs` | `bash scripts/refresh-specs.sh --verify` | `cargo xtask ci` | `cargo xtask ci` |
| `conventions`, `adr`, `layers`, `licenses`, `citations`, `attribution`, `contrast` | `cargo xtask <name>` | `cargo xtask ci` | `cargo xtask ci` |
| `clippy` | `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | `Clippy` | `Clippy` |
| `nextest` | `cargo nextest run --locked --workspace --all-features` | `Unit Tests (linux)` (and macOS and Windows) | `Unit Tests (linux)` |
| `run` | `cargo run --locked -p qs-commands --profile release --example release_guard` | `cargo xtask ci` | `cargo xtask ci` |
| `commands` | `cargo xtask commands --check` | `cargo xtask ci` | `cargo xtask ci` |
| `keymap` | `cargo xtask keymap --check` | `cargo xtask ci` | `cargo xtask ci` |
| `deny` | `cargo deny --locked --all-features check advisories bans licenses sources` | `cargo-deny` | `cargo xtask ci` |
| `fuzz-build` | `cargo check --manifest-path fuzz/Cargo.toml --locked` | `cargo xtask ci` | `cargo xtask ci` |
| `differential` | `cargo xtask differential --fast` | `Test Assets (linux)` | `Test Assets (linux)` |
| `soak` | `cargo xtask bench soak` | `Test Assets (linux)` | `Test Assets (linux)` |

The skipped steps are the `SKIP` value of the `cargo xtask ci` job in `ci.yml`. An xtask test
(`every_step_ci_skips_runs_in_another_job_with_the_same_command`) fails unless each one is a
`run:` line of `ci.yml` with the step's exact command, and `cargo xtask ci --skip` fails on a
name no step has. Every job here is a required check, so a skipped step still has to pass
before a change merges.

The `fuzz-build` step builds the cargo-fuzz targets in [`fuzz/`](../fuzz) with `cargo check` on the
pinned stable toolchain, without running them. The fuzz crate is outside the workspace with its own
lock file, so the `clippy` and `test` steps never build it. A struct or API change can then break a
target, and nobody notices until the nightly `Fuzz` run. It happened on 2026-10-22, when a new
`ResolveOptions` field broke `fuzz/fuzz_targets/qc_sema.rs`. `cargo check` catches that class of
error, a type error, without the sanitizer instrumentation `cargo xtask fuzz` needs nightly for.

[`.github/workflows/secure_workflows.yml`](../.github/workflows/secure_workflows.yml) runs only
on a pull request that changes `.github/`, and its checks are not required:

| Check | What it does |
| --- | --- |
| `Locked Actions` | `gh actions-lock --verify`: fails when `.github/workflows/actions.lock`, which records the commit of every action's version tag, is out of step with the workflows or a locked commit no longer verifies upstream |
| `zizmor` | audits every workflow with zizmor and fails on any finding |

[`.github/workflows/bench.yml`](../.github/workflows/bench.yml) runs weekly and on demand
(`workflow_dispatch`), never on pull requests or in the merge queue, and is **not** a required
check:

| Check | Runs on | What it does |
| --- | --- | --- |
| `Benchmarks` | Linux | `cargo xtask bench` against the history saved from `main`, then uploads the history as the `bench-history` artifact ([perf-budgets.md](perf-budgets.md#in-ci)) |

[`.github/workflows/release.yml`](../.github/workflows/release.yml) runs on demand
(`workflow_dispatch`, a dry run), on a pushed `v*` tag, and as a dry run on a pull request that
changes `packaging/` or either release workflow; it is **not** a required check ([releasing.md](releasing.md)). It calls the reusable
[`.github/workflows/reusable-build.yml`](../.github/workflows/reusable-build.yml), the only
workflow that reads the Apple and Azure signing secrets, which builds, signs and attests every
package, so each attestation names the reusable workflow as its signer:

| Check | Runs on | What it does |
| --- | --- | --- |
| `Fetch LibreQuake for the install tests` | Linux | `cargo xtask assets fetch`, then uploads LibreQuake lite for the install jobs' `quakec-ide doctor` |
| `Build / Signing secrets are set` | Linux | fails naming each signing secret that is not set, printing no value |
| `Build / Version` | Linux | reads the workspace version and fails a tag that does not name it |
| `Build / Package, sign and notarize on macOS` | macOS | builds for Apple silicon, makes the app, signs it with the hardened runtime from `build.keychain`, notarizes and staples it, makes the installer package, signs it as the Developer ID Installer identity, notarizes and staples it, and attests it |
| `Build / Package on Windows (x64, arm64)` | Windows | on a tag, signs the four executables with aas-sign (Azure Artifact Signing over OIDC) and checks each signature; makes the zip and the MSI; on a tag, signs the MSI with Azure/artifact-signing-action after azure/login and checks its signature; attests them |
| `Build / Package on Linux (x86_64, aarch64)` | Linux | makes the deb, rpm, AppImage and Flatpak, signs the rpm with the key of packages.quakecstudio.com and attests them |
| `Install on macOS`, `Install on Windows (x64, arm64)`, `Install on Linux (x86_64, aarch64)` | each | installs each package on a clean runner and checks it with `quakec-ide doctor` |
| `Checksums and publish` | Linux | writes `SHA256SUMS`; on a tag, publishes the GitHub release |
| `Add to packages.quakecstudio.com` | Linux | adds the debs and rpms to a checkout of `quakecstudio/packages` and writes and signs its metadata, and writes the release feed `latest.json` the app's update check reads (not for a pre-release); on a tag with no `-`, pushes it |
| `Update the Homebrew tap` | Linux | writes the cask into a checkout of `quakecstudio/homebrew-tap`; on a tag with no `-`, pushes it |
| `Submit to winget` | Linux | only on a tag with no `-`: opens a pull request against `microsoft/winget-pkgs` with komac; its failure does not fail the run |
| `Regenerate the compatibility list` | Linux | writes `docs/compatibility.md` from the corpus and fails a tag whose list is out of date |

[`.github/workflows/evals.yml`](../.github/workflows/evals.yml) runs the agent's evals on a real
model (`cargo xtask evals --run`, [`evals/README.md`](../evals/README.md)). It runs weekly and on
demand, never on pull requests, and is **not** a required check. Each run stops at 2 US dollars.
Without the `QS_EVAL_API_KEY`
secret it does nothing:

| Check | Runs on | What it does |
| --- | --- | --- |
| `Agent evals` | Linux | fetches the starters' QuakeC and LibreQuake; runs each task within its cost cap; adds each run to the history kept in the Actions cache; writes the report to the job summary; uploads the report and the history |

On every full CI run, Test Assets (linux) runs `cargo xtask evals --check`. Each task's scenario
must fail at the task's start and pass with its reference solution.

It also runs `cargo xtask offline` over id 1.01 and LibreQuake (P4-16, PRIN-9). With no model
provider set up, each step runs with the network denied and traced: the CLI's `new` from a local
copy, `build`, `check` and `test`, an MCP session, and the desktop app's headless session. A
control step (`new` from GitHub) must fail and show its request in the trace.
[`docs/privacy.md`](privacy.md) lists every request the app can make.

### Nightly runs

`Fuzz` and `Differential` run on a schedule (`timezone: "America/New_York"`), `Fuzz` at 15:43
and `Differential` at 16:47; GitHub starts scheduled runs late under load, through November
2026 six to nine hours after their cron times, so they run in the evening. Every job has its
own `timeout-minutes`, about three times what the job last took: the longest, CRMod 7's
per-function run, took 58 minutes (run 44402847936), and the whole run under an hour.

Most of `Differential`'s runner time is the compiler differentials: generated programs, each
codebase's 128 rounds, and each codebase's functions on their own. They prove the compiler and the
VM against the oracles, so the same inputs give the same result. The `Compiler changes` job hashes
those inputs: the `qc-*` crates, the VM side's simulation and format crates, `qs-differential`,
xtask, the oracles, the corpus pins, `Cargo.lock`, the toolchain and the workflow. It then looks for
the marker `Compiler differentials passed`. `main` saves that marker once every one of them has
passed on those inputs. With the marker found, the compiler differentials are skipped; a run started
by hand (`workflow_dispatch`) runs them anyway. The jobs that only need the oracles' programs run
`cargo xtask oracles build`; the oracles' own vectors and differentials run once, in the
`Differential` job.

[`.github/workflows/fuzz.yml`](../.github/workflows/fuzz.yml) runs nightly and on demand
(`workflow_dispatch`), never on pull requests or in the merge queue, and is **not** a required
check:

| Check | Runs on | What it does |
| --- | --- | --- |
| `Fuzz the oracles` | Linux | `cargo xtask oracles fuzz all --time 600`: the VM oracle's own libFuzzer targets (scenario, init, progs) for 10 minutes each with clang 18; on a crash, uploads the crashing inputs |
| `Fuzz` | Linux | Runs `cargo xtask fuzz --time 10m`: every cargo-fuzz target in `fuzz/` for 10 minutes on nightly Rust. The `parser` target is seeded with the `.qc` files of id 1.01 and the rerelease (`cargo xtask corpus fetch`). The `qc-vm` target runs against the id VM oracle, so well-formed random progs are compared in both VMs (FND-10). `cargo xtask oracles` builds that oracle and `QS_VM_ORACLE` points at it. On a crash, the job uploads `fuzz/artifacts/` as the `fuzz-artifacts` artifact |

### Differential

[`.github/workflows/differential.yml`](../.github/workflows/differential.yml) runs nightly and on
demand (`workflow_dispatch`), never on pull requests or in the merge queue. It is **not** a required
check (docs/ci.md). The full corpus takes minutes, and the fast subset (id 1.01, zero divergences)
runs on every change in the `Test Assets (linux)` job above.

| Check | Runs on | What it does |
| --- | --- | --- |
| `Compiler changes` | Linux | Hashes the compiler differentials' inputs, and looks for the marker that is saved when they last all passed on `main` on those inputs. The compiler and per-function jobs below run only without the marker, or on a run started by hand. The run's summary says which ([Nightly runs](#nightly-runs)) |
| `Differential` | Linux | Once a night it runs `cargo xtask oracles`, the oracles' own vectors and the live builtin and grammar differentials. The pull requests that change no oracle code check these against their recordings.<br><br>Then `cargo xtask differential --full` builds the oracles, compiles the rerelease with FTEQCC and builds the corpus progs. It runs every oracle-built codebase (id 1.01 and the six rerelease codebases) in the VM oracle and QuakeC Studio's runner. It compares the traces (DIFF-9) and measures statement coverage (DIFF-11). It enforces zero divergences, and reports statement coverage without gating on it ([ADR-0013](adr/0013-differential-coverage-bar.md), TEST-6).<br><br>Then a `Compiler differential` job for each codebase runs, in parallel, only when `Compiler changes` finds no marker. Each runs `cargo xtask oracles build` and `cargo xtask compiler-diff --full <codebase>`: the compiler differential with 128 rounds of calls. It compares id 1.01 against qcc, and each rerelease codebase and corpus mod at the bar against the pinned FTEQCC (DIFF-12, DIFF-12.30, DIFF-12.18). The run's summary publishes each job's results table |
| `Compiler differential (<codebase>)` | Linux | only when `Compiler changes` finds no marker, `cargo xtask oracles build`, `cargo xtask corpus fetch <codebase>` and `cargo xtask compiler-diff --full <codebase>`: the job per codebase the `Differential` row describes |
| `Compiler differential (generated programs)` | Linux | only when `Compiler changes` finds no marker, `cargo xtask oracles build` and `cargo xtask compiler-diff --generated 10000 --seed 1`: 10,000 programs made from a seed, each compiled by our compiler and the pinned FTEQCC and the two run on the same calls (DIFF-14) |
| `Per-function differential (<codebase>)` | Linux | only when `Compiler changes` finds no marker, `cargo xtask oracles build` and `cargo xtask compiler-diff --functions <codebase>`: each function of a codebase the pinned FTEQCC compiles, cut into a program with others of its group and called alone, held to zero divergences and to DIFF-15.6's coverage bar (DIFF-15). Arcane Dimensions is the longest, over an hour of calls on one runner, so it runs as four `Per-function differential (arcane-dimensions, shard <k>/4)` jobs, `--shard <k>/4`, each uploading the statements it reached, and a `Per-function differential (arcane-dimensions, coverage)` job holds them together to the bar with `--merge` (DIFF-15.10) |
| `Compiler differentials passed` | Linux | on `main`, once `Differential` and every compiler and per-function job passed on inputs with no marker yet, saves the marker `Compiler changes` looks for |
| `Map tool oracles` | Linux | `cargo xtask oracles maps` fetches id's qbsp, vis and light from qutils and a pinned ericw-tools, by checksum, and builds them. ericw-tools needs CMake, TBB and Embree 4, which the job installs. Each compiles `oracles/maps/room.map` to BSP29 (P6-03).<br><br>Then `cargo xtask oracles models` builds id's modelgen from the same pins. It compares the models that modelgen and `qs-mdl` write from 1000 generated scripts (L-47, MDL-8). The job takes 30 minutes at most |
| `View differential (<os>)` | Linux, macOS | `cargo xtask assets fetch`, then `cargo xtask view-diff` with `--map` for each of LibreQuake lite's ten maps: the preview host's frames and sound against id's whole engine (VIEWDIFF) |
| `Simulation differential (<os>)` | Linux, macOS, Windows | `cargo xtask assets fetch`, then `cargo xtask sim-diff` on `oracles/engine/routes/start.route` with `--map` for each of LibreQuake lite's ten maps: `qs-sim` and id's server must have the same state after the map loads and after every frame (P3-25, DIFF-16.5) |

Every action is named by its version tag and locked to that tag's commit in
`.github/workflows/actions.lock`. `gh actions-lock` rewrites that file after a workflow changes. A
tag moved upstream does not change what runs: "The locked commit is what runs when the workflow
executes" (GitHub's Workflow dependency lockfiles, https://gh.io/actions-lockfile, fetched
2026-11-16). Every job has least-privilege `permissions`, and every checkout sets
`persist-credentials: false`.

**Differs from vouch:** vouch skips its build matrix in merge groups and reports a stand-in
check instead. Here every job runs on the pull request (and in the merge group when the queue
is on), so what merges has been built for every target.

## Protection of main

The `default-branch` ruleset ([settings](https://github.com/quakecstudio/editor/rules/25187180))
applies to `main`:

- **Pull request required**, with squash as the only merge method. No approving review is
  required: agents squash-merge their own PRs once CI passes, except `needs:human` issues.
- **No merge queue** since 2026-10-30. The ruleset lives in `quakecstudio/infra`
  (`environments/github/main.tf`, `merge_queue`); turning the queue back on is that one
  change, and `land.sh` then queues the PR instead of merging it.
- **Required status checks**: every check in the `ci.yml` table above (not `Benchmarks`), by the exact name it
  reports. A required check whose name never reports blocks every merge,
  so a job is renamed, added or removed in the same change as the ruleset.
- **No force pushes** and **no deletion**. Organization admins and the repository admin role can
  bypass the ruleset. Agents do so only in one case (Justin, 2026-12-08): GitHub cancels the
  required macOS jobs without a runner, and every other check passed. `land.sh` then does this:
  - It runs the unit tests, the macOS build and the asset checks on the Mac it runs on
    (`.claude/skills/work-issue/scripts/macos-ci.sh`), on the PR's head with `main` merged in.
  - It comments the result on the PR.
  - It merges with `--admin` only if all passed.

  It never reruns the cancelled jobs on GitHub (Justin, 2026-12-16).

The repository allows squash merges only and deletes branches after merging.

To see the live ruleset:

```bash
gh api repos/quakecstudio/editor/rulesets/25187180
```

## Pre-commit hooks

[`.pre-commit-config.yaml`](../.pre-commit-config.yaml) runs with
[prek](https://github.com/j178/prek). `prek install` installs it for pre-commit (file
hygiene, private keys, `cargo fmt`, shellcheck, shfmt, actionlint, zizmor) and pre-push
(clippy and the tests). The hooks are a fast local copy of the CI checks, not a
replacement for them.
