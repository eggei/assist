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

rule 1 "Chat never checks out a branch or runs anything from a PR"
none "git does more than read the remotes and the folder of a checkout" "$(
  found '[^A-Za-z]git\(|/git"|["&;|] *git [a-z-]' \
    'func git\(|git\(folder, "(config", "--get-regexp|rev-parse", "--show-toplevel)"|CLI\.run\("/usr/bin/git", \["-C", folder\] \+ arguments\)'
)"
# gh_commands: every use of gh but asking for the token, looking for gh, and the commands the list shows to people without a login.
gh_commands() {
  found '["&;|] *gh [a-z]|[/ "(]gh[",]' \
    'run\(gh, \["auth", "token", "--hostname", "github\.com"\]\)|"command -v gh"|let usual = \[[^]]*\]|"brew install gh"|"gh auth login"'
}
none "gh does more than give the token" "$(gh_commands)"
none "a program is started outside CLI in GitHub.swift" "$(
  found '[^A-Za-z]Process\(|NSUser[A-Za-z]*Task|NSAppleScript|OSAScript|posix_spawn|popen\(|[^A-Za-z.]system\(|[^A-Za-z.]exec[lv][a-zA-Z]*\(|do shell script' |
    outside $APP/GitHub.swift
)"
none "a new program is started" "$(found '"[^" ]*/s?bin/[^"]*"' '"/usr/bin/(git|osascript)"|"/bin/zsh"|let usual = \[[^]]*\]')"
none "a shell runs something new" "$(
  found '\["-[a-z]*c"| -l?i?c \\\(' \
    '\["-lc", ("command -v gh"|terminalCommand\(own, script: script\.path\))\]|\\\(shellQuoted\(shell\)\) -lic \\\(shellQuoted\(\$0\)\)'
)"

rule 2 "The GitHub token stays in memory and goes only to api.github.com"
none "the token is used outside GitHub.swift" "$(found 'CLI\.token|Authorization|Bearer|"token"' | outside $APP/GitHub.swift)"
header=$(found 'Authorization')
[[ $(grep -c . <<<"$header") -le 1 ]] || none "the token is sent from more than one place" "$header"
none "GitHub.swift, which holds the token, saves or prints something" "$(
  found 'UserDefaults|\.write\(|createFile|forWriting|print\(|NSLog|Logger|os_log|SecItem' | grep -aF "$APP/GitHub.swift:" || true
)"
needs $APP/GitHub.swift 'private var token: String?'
needs $APP/GitHub.swift 'guard let url, url.host == "api.github.com" else { throw'
needs $APP/GitHub.swift 'let config = URLSessionConfiguration.ephemeral'
needs $APP/GitHub.swift 'config.urlCache = nil'
needs $APP/GitHub.swift 'session = URLSession(configuration: config)'
none "a session can keep answers on disk" "$(found 'URLSession\.shared|URLSessionConfiguration\.(default|background)' | grep -aF "$APP/GitHub.swift:" || true)"

rule 3 "It only reads from GitHub, never writes"
none "a request is not a plain GET" "$(found 'httpMethod|httpBody|[uU]pload(Task)?\(|webSocketTask')"
none "gh does more than give the token" "$(gh_commands)"

rule 4 "It contacts only GitHub, and has no analytics"
none "an address that is not GitHub's" "$(found '[a-z]://' 'https://(api\.)?github\.com["/]|hasPrefix\("https://"\)')"
none "a request outside GitHub.swift and Avatars.swift" "$(found 'URLSession|URLRequest' | outside $APP/GitHub.swift $APP/Avatars.swift)"
none "another way to reach the network" "$(
  found 'NWConnection|NWListener|NWBrowser|NSURLConnection|CFSocket|CFStream|CFHTTP|getaddrinfo|[^A-Za-z.]socket\(|WKWebView|AsyncImage|contentsOf: *URL\(string:'
)"
needs $APP/Avatars.swift 'guard let url, url.scheme == "https", url.host?.hasSuffix(".githubusercontent.com") == true'

rule 5 "No third-party packages"
none "lite/Package.swift takes in a package or a binary" "$(grep -nE '\.(package|product|binaryTarget|plugin)\(' lite/Package.swift || true)"
none "there is a list of downloaded packages" "$(ls lite/Package.resolved 2>/dev/null || true)"
# A framework of macOS that is new here can be added to the list.
none "an import that is not a known framework of macOS" "$(
  found '^[^:]*:[0-9]+:[[:space:]]*(@[^ ]+ +)*([a-z]+ +)?import ' \
    'import (Accessibility|AppKit|Carbon\.HIToolbox|CoreGraphics|Foundation|LiteCore|Network|Observation|ServiceManagement|SwiftUI|UniformTypeIdentifiers)$'
)"

rule 6 "It never watches your typing in other apps, and never asks for Accessibility, Input Monitoring, Screen Recording or Full Disk Access"
none "events of other apps that are not clicks" "$(
  found 'addGlobalMonitorForEvents' 'addGlobalMonitorForEvents\(matching: \[(\.(left|right|other)Mouse(Down|Up)(, )?)+\]\)'
)"
none "a way to read keys anywhere, which can need Input Monitoring" "$(found 'CGEventTap|tapCreate|ListenEventAccess|IOHID|keyState\(|[^A-Za-z.]GetKeys\(')"
none "a way to control other apps, which needs Accessibility" "$(found 'AXIsProcessTrusted|AXUIElement|AXObserver|PostEventAccess|System Events')"
none "a way to see the screen, which needs Screen Recording" "$(
  found 'ScreenCapture|SCStream|SCShareableContent|SCScreenshotManager|CGWindowListCreateImage|CGDisplayCreateImage|CGDisplayStream'
)"
none "a request for a permission in System Settings" "$(found 'Privacy_(Accessibility|ListenEvent|ScreenCapture|AllFiles)|com\.apple\.TCC')"

if ((failed)); then
  echo "A rule of assist lite is broken. The rules are in SECURITY.md."
  exit 1
fi
echo "No broken rule found."
