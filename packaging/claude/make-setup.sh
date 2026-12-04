#!/usr/bin/env bash
# Build the one-click setups for Claude with the team server filled in:
#   FigCraft-for-Claude-Setup.cmd           (Windows: double-click; the PowerShell rides inside)
#   FigCraft-for-Claude-Setup-macos.command (macOS: double-click; opens in Terminal)
#
#   bash packaging/claude/make-setup.sh wss://team.example.com/ws/ OUT_DIR
set -euo pipefail

server=${1:?the team server, wss://...} out=${2:?output folder}
case "$server" in wss://*) ;; *) echo "the server must be a wss:// address" >&2; exit 2 ;; esac
case "$server" in *"'"*|*'"'*|*'`'*|*'$'*|*' '*) echo "the server address has a character it can't have" >&2; exit 2 ;; esac
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"

# Windows: the launcher, then the script, with CRLF line ends (cmd.exe reads its part line by line).
{
  cat "$here/FigCraft-for-Claude-Setup.cmd"
  sed "s|@SERVER@|$server|g" "$here/setup-windows.ps1"
} | sed 's/\r$//; s/$/\r/' > "$out/FigCraft-for-Claude-Setup.cmd"

# macOS: the script as is, with LF line ends and the executable bit.
sed "s|@SERVER@|$server|g; s/\r$//" "$here/setup-macos.command" > "$out/FigCraft-for-Claude-Setup-macos.command"
chmod 755 "$out/FigCraft-for-Claude-Setup-macos.command"

grep -q '@SERVER@' "$out/FigCraft-for-Claude-Setup.cmd" "$out/FigCraft-for-Claude-Setup-macos.command" && { echo "a placeholder was left" >&2; exit 1; }
echo "$out/FigCraft-for-Claude-Setup.cmd"
echo "$out/FigCraft-for-Claude-Setup-macos.command"
