#!/usr/bin/env bash
# Package figcraft-cli as an MCP Bundle (.mcpb) for Claude Desktop: double-click it and Claude
# installs FigCraft, asking for the team server, a token for agents and whether Remove background
# may download its model (packaging/claude/manifest.json.in). A bundle is a zip with
# manifest.json at its root (https://github.com/modelcontextprotocol/mcpb).
#
#   bash packaging/claude/make-mcpb.sh VERSION win32|darwin PATH/TO/figcraft-cli[.exe] SERVER OUT_DIR
set -euo pipefail

version=${1:?version} platform=${2:?win32 or darwin} cli=${3:?figcraft-cli path} server=${4:-} out=${5:?output folder}
case "$platform" in
  win32) binary=figcraft-cli.exe label=windows ;;
  darwin) binary=figcraft-cli label=macos ;;
  *) echo "platform must be win32 or darwin" >&2; exit 2 ;;
esac
[ -f "$cli" ] || { echo "no figcraft-cli at $cli" >&2; exit 1; }
case "$server" in wss://*|"") ;; *) echo "the server must be a wss:// address" >&2; exit 2 ;; esac

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/server"
cp "$cli" "$work/server/$binary"
chmod +x "$work/server/$binary"
cp "$root/assets/app-icon/figcraft-256.png" "$work/icon.png"
sed -e "s|@VERSION@|$version|g" -e "s|@BINARY@|$binary|g" -e "s|@PLATFORM@|$platform|g" -e "s|@SERVER@|$server|g" \
  "$here/manifest.json.in" > "$work/manifest.json"
python3 -c 'import json,sys; json.load(open(sys.argv[1]))' "$work/manifest.json"

mkdir -p "$out"
file="$(cd "$out" && pwd)/FigCraft-for-Claude-$version-$label.mcpb"
rm -f "$file"
# Python's zipfile, so the packaging needs no zip tool: manifest.json at the root, the binary
# executable (Unix mode 755) for macOS.
python3 - "$work" "$file" <<'PY'
import os, sys, zipfile
work, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for rel in ["manifest.json", "icon.png"] + sorted("server/" + n for n in os.listdir(os.path.join(work, "server"))):
        info = zipfile.ZipInfo(rel, date_time=(2026, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = (0o755 if rel.startswith("server/") else 0o644) << 16
        with open(os.path.join(work, rel), "rb") as f:
            z.writestr(info, f.read())
PY
echo "$file"
