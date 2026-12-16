#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Stand in for the macOS runners when GitHub has none: run the main commands of CI's macOS jobs
# (Unit Tests, Build and Test Assets) on this Mac, on the merge of a PR's head into main.
# Usage: macos-ci.sh <pr-number> <head-sha> <report-file>
# Exit 0 when every command passed, 1 when one failed or the run could not start. The report,
# Markdown for a PR comment, is written either way once the commands start.
#
# The list is a hand-kept subset of ci.yml, for the rare runs when the runners stay unavailable;
# the worktree is kept between runs at ~/.cache/quakecstudio/macos-ci/tree, with its target/ as
# the build cache.
set -euo pipefail

pr="${1:?usage: macos-ci.sh <pr-number> <head-sha> <report-file>}"
head="${2:?usage: macos-ci.sh <pr-number> <head-sha> <report-file>}"
report="${3:?usage: macos-ci.sh <pr-number> <head-sha> <report-file>}"
tree="$HOME/.cache/quakecstudio/macos-ci/tree"
logs=$(mktemp -d)
export CARGO_BUILD_WARNINGS=deny CARGO_TERM_COLOR=never

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

commands=(
  "cargo nextest run --locked --workspace --all-features"
  "cargo build --profile ci --locked --workspace --target aarch64-apple-darwin"
  "$here/macos-assets.sh"
)

git fetch --quiet origin main
git fetch --quiet origin "refs/pull/$pr/head"
if [ "$(git rev-parse FETCH_HEAD)" != "$head" ]; then
  echo "#$pr's head is no longer $head" >&2
  exit 1
fi
if [ -e "$tree/.git" ]; then
  git -C "$tree" reset --quiet --hard
  git -C "$tree" clean -ffdxq -e /target
  git -C "$tree" checkout --quiet --detach origin/main
else
  git worktree prune
  git worktree add --quiet --detach "$tree" origin/main
fi
git -C "$tree" -c user.name=macos-ci -c user.email=macos-ci@localhost \
  merge --quiet --no-ff --no-edit "$head"
main=$(git -C "$tree" rev-parse HEAD^1)

rows=()
failed=""
for i in "${!commands[@]}"; do
  command=${commands[$i]}
  label=${command#"$here/"}
  if [ -n "$failed" ]; then
    rows+=("| \`$label\` | not run | |")
    continue
  fi
  start=$(date +%s)
  if (cd "$tree" && bash -e -c "$command") >"$logs/$i.log" 2>&1; then
    rows+=("| \`$label\` | passed | $(($(date +%s) - start)) s |")
  else
    rows+=("| \`$label\` | failed | $(($(date +%s) - start)) s |")
    failed=$i
  fi
done

{
  echo "## macOS jobs run on a Mac"
  echo
  echo "GitHub's macOS runners did not pick up #$pr's macOS jobs, so their main commands ran on a" \
    "Mac (\`.claude/skills/work-issue/scripts/macos-ci.sh\`), on \`${head:0:12}\` merged into" \
    "main \`${main:0:12}\`, macOS $(sw_vers -productVersion) $(uname -m)."
  echo
  echo "| Command | Result | Time |"
  echo "| --- | --- | --- |"
  printf '%s\n' "${rows[@]}"
  if [ -n "$failed" ]; then
    echo
    echo '<details><summary>The failed command'"'"'s last 40 lines</summary>'
    echo
    echo '````'
    tail -n 40 "$logs/$failed.log" | sed "s|$HOME|~|g"
    echo '````'
    echo
    echo '</details>'
  fi
} >"$report"
[ -z "$failed" ]
