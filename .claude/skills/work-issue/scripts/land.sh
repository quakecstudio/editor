#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Wait for CI on a pull request, then squash-merge it.
# Usage: land.sh <pr-number> [timeout-minutes]
# Exit 0 when merged; 1 on a CI failure, a conflict, a removal from the merge queue, a close,
# the timeout, a body that puts a closing keyword in a negated sentence (check-pr-body.sh), or
# a body with no "## Code review" section naming its effort level (check-code-review.sh); the
# reason is printed.
#
# When the only checks that fail are macOS jobs GitHub cancelled after waiting 15 minutes for a
# runner (no runner, no step run), land.sh runs those jobs on this Mac from ci.yml
# (macos-ci.py), comments the result on the PR, and, if every step passed and every other check
# passed on GitHub, merges with --admin, which the default-branch ruleset lets an admin do.
#
# The merge queue on main is off (docs/ci.md, "Protection of main"), so the PR merges as soon as
# its required checks pass on the PR itself. The script also works with the queue on: there the
# same merge command adds the PR to the queue, and the script waits for the queue to merge it.
# The checks wait uses `gh pr checks --watch` at a 30 s refresh, not gh's 10 s, so that several
# sessions landing at once stay under GitHub's secondary rate limit; the queue wait polls once a
# minute.
set -euo pipefail

pr="${1:?usage: land.sh <pr-number> [timeout-minutes]}"
timeout_min="${2:-90}"
deadline=$(($(date +%s) + timeout_min * 60))
poll_seconds=10
queue_poll_seconds=60
repo=$(gh repo view --json nameWithOwner --jq .nameWithOwner)
here=$(dirname "${BASH_SOURCE[0]}")

timed_out() {
  echo "#$pr has not merged after ${timeout_min} minutes ($1): check it with gh pr view $pr --web."
  exit 1
}

# Runs a command, killing it when the deadline passes: gh's watch commands have no timeout.
until_deadline() {
  local left=$((deadline - $(date +%s)))
  if [ "$left" -le 0 ]; then
    return 124
  fi
  perl -e 'alarm shift; exec @ARGV or die "exec $ARGV[0]: $!\n"' "$left" "$@"
}

past_deadline() {
  [ "$(date +%s)" -ge "$deadline" ]
}

# Prints: state, mergeStateStatus, and whether the PR is in the merge queue (queued or -).
pr_status() {
  # shellcheck disable=SC2016 # $owner, $name and $pr are GraphQL variables, not shell ones.
  gh api graphql -F owner="${repo%/*}" -F name="${repo#*/}" -F pr="$pr" -f query='
    query($owner: String!, $name: String!, $pr: Int!) {
      repository(owner: $owner, name: $name) {
        pullRequest(number: $pr) { state mergeStateStatus mergeQueueEntry { position } }
      }
    }' --jq '.data.repository.pullRequest
      | [.state, .mergeStateStatus, (if .mergeQueueEntry then "queued" else "-" end)] | @tsv'
}

# A closing keyword in a negated sentence ("does not close #84") still closes the issue on merge
# (check-pr-body.sh), and a PR lands only with its code review recorded (check-code-review.sh).
# Checked before waiting for CI, to fail fast, and again just before merging, in case the body
# was edited while CI ran.
fail_if_body_closes_wrongly() {
  local body status=0
  body=$(gh pr view "$pr" --json body --jq .body)
  "$here/check-pr-body.sh" <<<"$body" || status=$?
  if [ "$status" = 0 ]; then
    "$here/check-code-review.sh" <<<"$body" || status=$?
  fi
  case "$status" in
  0) ;;
  1)
    echo "#$pr was not merged. Fix its body (gh pr edit $pr --body-file <file>) and run land.sh again."
    exit 1
    ;;
  *)
    echo "A body check failed (exit $status), so #$pr was not merged; its body may be fine."
    exit 1
    ;;
  esac
}

fail_if_conflicting() {
  if [ "$1" = DIRTY ]; then
    echo "#$pr conflicts with main. Merge origin/main into the branch, push and run land.sh again."
    exit 1
  fi
}

# The macOS checks main's ruleset requires, which GitHub's macOS runners sometimes never pick up.
macos_checks='["Unit Tests (macos)","Test Assets (macos)","Build (macos-universal)"]'
# How long GitHub waits for a runner before it cancels a job, less a minute of slack.
starved_seconds=$((14 * 60))

# Prints the names of the starved macOS checks, one per line, once every check has finished,
# when those are the only checks that did not pass and every other check main's rules require
# reported and passed; prints nothing otherwise.
starved_macos_checks() {
  local checks job verdict required starved
  while :; do
    checks=$(gh pr checks "$pr" --json name,bucket,link)
    if ! jq -e 'any(.bucket == "pending")' <<<"$checks" >/dev/null; then
      break
    fi
    if past_deadline; then
      return
    fi
    sleep 30
  done
  if ! jq -e --argjson mac "$macos_checks" '
      [.[] | select(.bucket != "pass" and .bucket != "skipping")]
      | length > 0 and all(.name as $n | $mac | index($n))' <<<"$checks" >/dev/null; then
    return
  fi
  local names=() name link
  while IFS=$'\t' read -r name link; do
    job=${link##*/job/}
    verdict=$(gh api "repos/$repo/actions/jobs/$job" | jq --argjson min "$starved_seconds" '
        .conclusion == "cancelled" and (.runner_name // "") == "" and (.steps | length) == 0
        and ((.completed_at | fromdate) - (.created_at | fromdate)) >= $min')
    if [ "$verdict" != true ]; then
      return
    fi
    names+=("$name")
  done < <(jq -r '.[] | select(.bucket != "pass" and .bucket != "skipping")
    | [.name, .link] | @tsv' <<<"$checks")
  # --admin bypasses every rule, so each check the rules require must have reported and passed,
  # but the starved ones: a required check that never reported blocks the merge as before.
  required=$(gh api "repos/$repo/rules/branches/main" --jq \
    '[.[] | select(.type == "required_status_checks") | .parameters.required_status_checks[].context]')
  starved=$(printf '%s\n' "${names[@]}" | jq -R . | jq -s .)
  if ! jq -e --argjson required "$required" --argjson starved "$starved" '
      . as $checks | all($required[]; . as $r | ($starved | index($r)) != null
        or any($checks[]; .name == $r and (.bucket == "pass" or .bucket == "skipping")))' \
    <<<"$checks" >/dev/null; then
    return
  fi
  printf '%s\n' "${names[@]}"
}

# Runs the starved macOS checks on this Mac, comments the result on the PR and merges it with
# --admin if every step passed; exits otherwise.
land_with_local_macos() {
  local head name status=0 jobs=()
  head=$(gh pr view "$pr" --json headRefOid --jq .headRefOid)
  report=$(mktemp)
  trap 'rm -f "$report"' EXIT
  while IFS= read -r name; do
    jobs+=(--job "$name")
  done <<<"$1"
  echo "GitHub gave #$pr's macOS jobs no runner; running them on this Mac."
  python3 "$here/macos-ci.py" --pr "$pr" --head "$head" --report "$report" "${jobs[@]}" ||
    status=$?
  if [ "$status" = 2 ]; then
    echo "The macOS jobs could not be run here, so #$pr was not merged."
    exit 1
  fi
  gh pr comment "$pr" --body-file "$report" >/dev/null
  if [ "$status" != 0 ]; then
    echo "A macOS step failed on this Mac (see the comment on #$pr). Fix it and run land.sh again."
    exit 1
  fi
  fail_if_body_closes_wrongly
  IFS=$'\t' read -r _ merge_state _ < <(pr_status)
  fail_if_conflicting "$merge_state"
  gh pr merge "$pr" --squash --admin --match-head-commit "$head"
}

fail_if_body_closes_wrongly

# 1. The PR's own checks. A PR that conflicts with main gets no checks, so check for that while
# waiting for them to be reported.
while :; do
  if out=$(until_deadline gh pr checks "$pr" --watch --fail-fast --interval 30 2>&1); then
    break
  fi
  if past_deadline; then
    timed_out "its checks were still running"
  fi
  if ! grep -qi "no checks reported" <<<"$out"; then
    echo "$out"
    echo "CI failed on #$pr. Fix it on the branch and run land.sh again."
    exit 1
  fi
  IFS=$'\t' read -r _ merge_state _ < <(pr_status)
  fail_if_conflicting "$merge_state"
  sleep "$poll_seconds"
done

# 2. The merge. The squash commit takes the PR's title and body. With a merge queue on, the
# same command adds the PR to the queue instead. `gh pr checks --watch` counts a cancelled check
# as done, so a PR whose macOS jobs got no runner reaches here; those run on this Mac instead.
if starved=$(starved_macos_checks) && [ -n "$starved" ]; then
  land_with_local_macos "$starved"
else
  fail_if_body_closes_wrongly
  IFS=$'\t' read -r state merge_state _ < <(pr_status)
  fail_if_conflicting "$merge_state"
  case "$state" in
  CLOSED)
    echo "#$pr was closed without merging."
    exit 1
    ;;
  OPEN) gh pr merge "$pr" --squash ;;
  esac
fi

# 3. Confirm the merge, waiting for the queue if there is one.
queued=false
missing=0
while :; do
  IFS=$'\t' read -r state merge_state in_queue < <(pr_status)
  case "$state" in
  MERGED)
    echo "#$pr merged. Merge origin/main into any other open branch before landing it."
    exit 0
    ;;
  CLOSED)
    echo "#$pr was closed without merging."
    exit 1
    ;;
  esac
  if past_deadline; then
    timed_out "state $state, merge state $merge_state"
  fi
  fail_if_conflicting "$merge_state"
  if [ "$in_queue" = queued ]; then
    queued=true
    missing=0
  elif $queued; then
    # Out of the queue after being in it, and still open: the queue removed it. Seen twice in a
    # row so the moment between leaving the queue and the merge is not mistaken for a removal.
    missing=$((missing + 1))
    if [ "$missing" -ge 2 ]; then
      echo "The merge queue removed #$pr; its runs are listed by gh run list --event merge_group."
      echo "Fix the cause on the branch and run land.sh again."
      exit 1
    fi
  fi
  sleep "$queue_poll_seconds"
done
