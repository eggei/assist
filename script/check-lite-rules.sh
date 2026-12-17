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

# Rule 1: Chat never checks out a branch or runs anything from a PR.
changes='checkout|switch|fetch|pull|reset|restore|clone|worktree|merge|rebase|stash|clean|apply|am|cherry-pick|submodule'
never 1 "git is asked to change a checkout" "(^|[^[:alnum:]])git([^[:alnum:]].*\"|( [^\"]*)? )($changes)([^[:alnum:]-]|$)"
never 1 "the code of a PR is fetched" 'pr"?,? +"?checkout|refs/pull|pull/[^ ]*/head'

# Rule 2: the GitHub token stays in memory and goes only to api.github.com.
never 2 "a secret in the keychain, or a token for other programs" 'SecItem|SecKeychain|kSecClass|GH_TOKEN|GITHUB_TOKEN'
never 2 "the code that holds the token logs or saves something" 'print\(|NSLog|os_log|Logger|UserDefaults|\.write\(|createFile|forWriting' \
  "lite/Sources/AssistLite/GitHub.swift lite/Sources/LiteCore/Requests.swift"

# Rule 3: it only reads from GitHub, never writes.
never 3 "a request that is not a plain GET" 'httpMethod|httpBody|[uU]pload|webSocket|"(POST|PUT|PATCH|DELETE)"'
never 3 "gh is asked for more than the token" '(^|[^[:alnum:]])gh[^[:alnum:]]+(api|pr|issue|repo|release|gist|workflow|label|secret)([^[:alnum:]]|$)'

# Rule 4: it contacts only GitHub, and has no analytics.
never 4 "another way to reach the network" \
  'NWConnection|NWListener|NWBrowser|NSURLConnection|CFSocket|CFStream|CFHTTP|getaddrinfo|[^[:alnum:]_.]socket\(|WebView|AsyncImage|SFSafari'
never 4 "analytics or crash reports" 'Analytics|Telemetry|Crashlytics|Sentry|Mixpanel|Amplitude|PostHog|Firebase'
found=$(grep -rnoHE --include='*.swift' '[a-z]+://[^/"\\ ]+' lite/Sources | grep -vE '://(api\.)?github\.com$')
[ -z "$found" ] || report 4 "an address that is not GitHub's" "$found"

# Rule 5: no third-party packages.
never 5 "Package.swift takes in a package, a binary or flags of its own" '\.package\(|binaryTarget|unsafeFlags'
[ ! -e lite/Package.resolved ] || report 5 "there is a list of downloaded packages" lite/Package.resolved

# Rule 6: it never watches your typing in other apps, and never asks for Accessibility, Input
# Monitoring, Screen Recording or Full Disk Access.
never 6 "keys typed in other apps are read" \
  'addGlobalMonitorForEvents.*(key|flagsChanged|\.any)|EventTap|tapCreate|IOHID|ListenEventAccess|keyState\(|GetKeys\('
never 6 "other apps are controlled, which needs Accessibility" 'AXIsProcessTrusted|AXUIElement|AXObserver|kAXTrusted|PostEventAccess|System Events'
never 6 "the screen is captured, which needs Screen Recording" \
  'ScreenCaptureKit|SCStream|SCShareable|SCScreenshot|CGWindowListCreateImage|CGDisplayCreateImage|CGDisplayStream|ScreenCaptureAccess'
never 6 "a privacy setting is opened or read" 'Privacy_|com\.apple\.TCC|TCC\.db|x-apple\.systempreferences'

[ "$failed" = 0 ] || { echo "See the rules of assist lite in SECURITY.md."; exit 1; }
echo "Nothing on the list of assist lite's rules was found."
