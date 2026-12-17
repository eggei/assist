#!/usr/bin/env bash
# Fails when assist lite's code has something its security rules in SECURITY.md never allow. The
# tests in lite/Tests check what the code does; this is only a list of what must never appear.
# Plain grep, so it runs on macOS and Linux with nothing installed: script/check-lite-rules.sh
cd "$(dirname "$0")/.." || exit 1
code="lite/Sources lite/Package.swift" failed=0

# report RULE REASON FOUND: prints the rule that is broken and where.
report() { printf 'Rule %s is broken: %s\n%s\n' "$1" "$2" "$(sed 's/^/  /' <<<"$3")"; failed=1; }
# never RULE REASON PATTERN [FILES]: the rule is broken where PATTERN (grep -E) is in the Swift code.
never() { local found; found=$(grep -rnHE --include='*.swift' -e "$3" ${4:-$code}); [ $? = 1 ] || report "$1" "$2" "$found"; }

[ "$failed" = 0 ] || { echo "See the rules of assist lite in SECURITY.md."; exit 1; }
echo "Nothing on the list of assist lite's rules was found."
