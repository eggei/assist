#!/usr/bin/env bash
# Looks for obvious breaks of assist lite's security rules, which are in SECURITY.md. It reads the
# code as text, so it is no proof. It runs on macOS and Linux and needs nothing installed.
#
#   script/check-lite-rules.sh
#
# When ordinary work trips a check, such as a call written in another way, change the check with it.
# A rule itself changes only when the maintainer says so.
set -euo pipefail
export LC_ALL=C

cd "$(dirname "$0")/.."
APP=lite/Sources/AssistLite

# Every line of code as file:line:text, without the lines that are only a comment.
code=$(grep -rnaE --include='*.swift' '' lite/Sources | grep -avE '^[^:]*:[0-9]+:[[:space:]]*//')
failed=0

rule() { echo "Rule $1: $2"; }

# found PATTERN [ALLOWED]: the lines with PATTERN, once every ALLOWED piece is taken out as <ok>.
found() {
  if [[ -n "${2:-}" ]]; then sed -E "s~$2~<ok>~g" <<<"$code"; else cat <<<"$code"; fi | grep -aE -- "$1" || true
}

# Of those lines, the ones that are not in these files.
outside() {
  local lines file
  lines=$(cat)
  for file in "$@"; do lines=$(grep -avF "$file:" <<<"$lines" || true); done
  echo "$lines"
}

# none MESSAGE LINES: the rule is broken if there are any lines.
none() {
  [[ -n "$2" ]] || return 0
  failed=1
  echo "  BROKEN: $1"
  sed 's/^/    /' <<<"$2"
}

# needs FILE TEXT: the rule is broken if this line of code is gone.
needs() {
  [[ $(grep -aF "$1:" <<<"$code") == *"$2"* ]] || none "this is missing in $1" "$2"
}

if ((failed)); then
  echo "A rule of assist lite is broken. The rules are in SECURITY.md."
  exit 1
fi
echo "No broken rule found."
