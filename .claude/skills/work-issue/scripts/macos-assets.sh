#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The commands of CI's Test Assets (macos) job, run from the root of the tree they check.
# Usage: macos-assets.sh
# The assets are kept between runs at ~/.cache/quakecstudio/macos-ci/assets.
set -euo pipefail

assets="$HOME/.cache/quakecstudio/macos-ci/assets"
mkdir -p "$assets"
scratch=$(mktemp -d)
# id's engine refuses a long -basedir, so it is given a short link to the assets.
links=$(mktemp -d /tmp/qsta.XXXXXX)
trap 'rm -f "$links/a"; rmdir "$links"' EXIT
ln -s "$assets" "$links/a"
export QS_TEST_ASSETS="$links/a"
base="$QS_TEST_ASSETS/librequake-lite"

(cd corpus && python3 -m unittest test_language_coverage.py)
cargo xtask corpus verify
cargo xtask assets fetch
cargo xtask assets precache
cargo xtask oracles engine oracles/engine/routes/start.route "$scratch/start.trace" \
  --expect oracles/engine/routes/start.expected.jsonl -- -basedir "$base"
cargo xtask corpus fetch quakeworld
cargo xtask oracles engine --game quakeworld oracles/qwsv/routes/start.route \
  "$scratch/qw-start.trace" --expect oracles/qwsv/routes/start.expected.jsonl -- -basedir "$base"
cargo xtask codegen-corpus --game quakeworld "$QS_TEST_ASSETS/codebase/quakeworld"
cargo xtask sim-diff --game quakeworld oracles/qwsv/routes/start.route -- -basedir "$base"
for route in start console coop deathmatch; do
  cargo xtask sim-diff "oracles/engine/routes/$route.route" -- -basedir "$base"
done
cargo xtask corpus fetch rerelease
cli="$scratch/rerelease-cli"
cp -R "$QS_TEST_ASSETS/codebase/rerelease" "$cli"
cargo run --locked -p quakec-ide -- build "$cli" --dialect fteqcc
test -s "$cli/build/rerelease-cli/progs.dat"
test -s "$cli/build/rerelease-cli/progs.lno"
project=(--project "$cli" --dialect fteqcc)
compiled=$(cargo run --locked -p quakec-ide -- run project.compile "${project[@]}")
grep -q '"clean": true' <<<"$compiled"
symbols=$(cargo run --locked -p quakec-ide -- run project.symbols \
  '{"query":"PlayerPreThink"}' "${project[@]}")
grep -q '"name": "PlayerPreThink"' <<<"$symbols"
