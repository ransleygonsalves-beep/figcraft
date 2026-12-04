#!/bin/bash
# FigCraft for Claude: one-click setup for macOS (double-click this file; it opens in Terminal).
#
# Gets figcraft-cli from the latest release (its checksum checked against the release's
# SHA256SUMS.txt), signs in to the team's server once (the password is typed here and never kept:
# the CLI keeps a 30-day token for agents, readable only by you), and adds FigCraft to the Claude
# desktop app and to Claude Code, whichever are installed. Safe to run again.
#
# The first time, macOS may refuse to open it: right-click the file, choose Open, then Open.
set -euo pipefail

SERVER='@SERVER@'
REPO='ransleygonsalves-beep/figcraft'
ROOT="$HOME/Library/Application Support/FigCraft/claude"
CLI="$ROOT/figcraft-cli"

say() { printf '\033[36m%s\033[0m\n' "$1"; }
fail() { printf '\n\033[31mSetup stopped: %s\033[0m\n' "$1"; exit 1; }
trap 'echo; read -r -p "Press Return to close." _' EXIT

echo
echo "FigCraft for Claude"
echo "Team server: $SERVER"
echo

say "1/4  Getting FigCraft for Claude..."
# The newest published release that has a Mac build (a release's Mac build can come later than its
# other files), and the checksums of that same release.
releases=$(curl -fsSL -H 'User-Agent: figcraft-setup' "https://api.github.com/repos/$REPO/releases?per_page=10") \
  || fail "couldn't reach GitHub to find the latest FigCraft."
zip_url=$(printf '%s' "$releases" | grep -o '"browser_download_url": *"[^"]*/figcraft-cli-[^"]*-macos-universal\.zip"' | head -1 | sed 's/.*"\(https[^"]*\)"/\1/')
[ -n "$zip_url" ] || fail "no release has a Mac build yet. Try again later."
sums_url="${zip_url%/*}/SHA256SUMS.txt"
work=$(mktemp -d)
trap 'rm -rf "$work"; echo; read -r -p "Press Return to close." _' EXIT
zip="$work/$(basename "$zip_url")"
curl -fsSL -o "$zip" "$zip_url" || fail "the download didn't finish."
want=$(curl -fsSL "$sums_url" | awk -v f="$(basename "$zip_url")" '{ n=$2; sub(/^\*/, "", n) } n == f { print tolower($1) }')
got=$(shasum -a 256 "$zip" | awk '{ print tolower($1) }')
[ -n "$want" ] || fail "SHA256SUMS.txt doesn't list $(basename "$zip_url")."
[ "$want" = "$got" ] || fail "the download doesn't match its checksum. Nothing was installed."
unzip -q -o "$zip" -d "$work/x"
found=$(find "$work/x" -type f -name figcraft-cli | head -1)
[ -n "$found" ] || fail "the release's zip has no figcraft-cli."
mkdir -p "$ROOT"
cp "$found" "$CLI"
chmod 755 "$CLI"
xattr -d com.apple.quarantine "$CLI" 2>/dev/null || true
echo "     Installed at $CLI"

say "2/4  Signing in to your team's FigCraft server..."
# Exit code 1: not signed in, or the token ended (30 days) or stopped working.
if "$CLI" account status >/dev/null 2>&1; then
  echo "     Already signed in."
else
  echo "     Use your FigCraft email and password (the password is not shown as you type)."
  "$CLI" account login --server "$SERVER" || fail "signing in didn't work. Check your email and password, then run this setup again."
fi

say "3/4  One question"
read -r -p "     Let Claude remove image backgrounds? It downloads a 214 MB model once. [y/N] " answer
allow=0
case "$answer" in [yY]|[yY][eE][sS]) allow=1 ;; esac

say "4/4  Connecting Claude..."
desktop="$HOME/Library/Application Support/Claude"
if [ -d "$desktop" ]; then
  config="$desktop/claude_desktop_config.json"
  [ -f "$config" ] && cp "$config" "$config.before-figcraft"
  # JavaScript for Automation reads and writes the JSON: it is on every Mac (python3 may not be).
  osascript -l JavaScript - "$config" "$CLI" "$allow" <<'JS'
ObjC.import('Foundation');
function run(argv) {
  const [path, cli, allow] = argv;
  let config = {};
  if ($.NSFileManager.defaultManager.fileExistsAtPath(path)) {
    const text = ObjC.unwrap($.NSString.stringWithContentsOfFileEncodingError(path, $.NSUTF8StringEncoding, null));
    if (text && text.trim()) config = JSON.parse(text);
  }
  config.mcpServers = config.mcpServers || {};
  const env = {};
  if (allow === '1') env.FIGCRAFT_ALLOW_REMOVE_BACKGROUND = '1';
  config.mcpServers.figcraft = { command: cli, args: ['mcp'], env: env };
  $(JSON.stringify(config, null, 2)).writeToFileAtomicallyEncodingError(path, true, $.NSUTF8StringEncoding, null);
}
JS
  echo "     Claude desktop app: added."
else
  echo "     Claude desktop app: not found (skipped)."
fi

if command -v claude >/dev/null 2>&1; then
  claude mcp remove figcraft -s user >/dev/null 2>&1 || true
  if [ "$allow" = 1 ]; then
    claude mcp add figcraft -s user -e FIGCRAFT_ALLOW_REMOVE_BACKGROUND=1 -- "$CLI" mcp >/dev/null
  else
    claude mcp add figcraft -s user -- "$CLI" mcp >/dev/null
  fi
  echo "     Claude Code: added (for all your projects)."
else
  echo "     Claude Code: not found (skipped)."
fi

echo
printf '\033[32m%s\033[0m\n' 'Done. Quit and reopen Claude, then ask: "List my FigCraft files".'
echo "Your sign-in lasts 30 days; run this setup again to renew it or to update FigCraft."
