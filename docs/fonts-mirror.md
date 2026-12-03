# Serving fonts from your own server

The browser build looks fonts up in the Google Fonts catalogue this build pins
(`craft_font_store::PINNED_INDEX`). `figcraft-font-mirror` (`apps/figcraft-font-mirror`) copies
that catalogue into a folder your web server serves next to the page, so the page loads fonts
from your server instead of a CDN.

## What it writes

```
fonts/
  index/<pin commit>/sources.json                   the pinned sources.json, byte for byte
  index/<pin commit>/indexes/google-fonts.json.gz   the indexes it lists, byte for byte
  index/<pin commit>/indexes/noto.json.gz
  files/<sha256>                                    each Google Fonts file once, by its sha256
  licenses/<family folder>/<licence file>           each family's licence (OFL.txt, LICENSE.txt, ...)
  MANIFEST.txt                                      pin, file count, bytes, skipped and failed
```

- `sources.json` must match the pinned sha256 and each index the sha256 listed in it; every font
  file must match its size and sha256 in the index and parse as a font; every licence its size and
  sha256. A file that doesn't match is never written: each download goes to a hidden `.part` file
  that is renamed into place only after it passed.
- Files the Noto index lists are not mirrored (only its index is copied, as pinned).
- A family whose index entry has no checksummed licence is left out, since the fonts go out with
  their licence; `MANIFEST.txt` lists every family left out and why.
- A second run keeps every file already in place with the right sha256 and downloads only what is
  missing or different, so an interrupted run is resumed by running it again.
- Downloads come from the index's own URLs (jsDelivr first, then raw GitHub), 4 at a time
  (`--jobs`, at most 16), each tried in 4 rounds 2, 4 and 8 seconds apart. jsDelivr doesn't serve
  the largest files; those come from GitHub.

The pinned catalogue (google/fonts `45e3d52`): 2040 families, 3781 files, about 2.40 GB; the
largest file is about 58.7 MB and the median family 224 KB. 12 of those families have no
checksummed licence in the index and are left out, so a full run mirrors 2028 families, 3757
files, 2.37 GB (`--dry-run` prints the current numbers). Plan on 2.5 GB of disk for the mirror,
plus the size of the next pin's new files while two pins are kept (see [updating](#a-new-pin)).

## Options

| Option | |
|---|---|
| `--out DIR` | The mirror's folder (needed unless `--dry-run`). |
| `--jobs N` | Downloads at a time, 1 to 16 (default 4). |
| `--max-family-bytes N` | Leave out families with more font bytes than this; they are listed in `MANIFEST.txt`. |
| `--families a,b` | Only these families (names in any case), for a test run. |
| `--dry-run` | Download the pinned index and print the counts and total size; write nothing. |
| `--prune` | After a run without failures, delete each `files/<sha256>` no pin under `index/` lists. |

It exits non-zero when any file failed; run it again to retry those.

## Building and running it

The mirror is a folder of static files, so the tool doesn't have to run on the web server. The
simplest way is to run it in the Rust container wherever Docker (or Podman, which AlmaLinux 8
has) is, from the repository root, and copy the folder over. Keep `fonts-out/` between runs, so the
next run downloads only what changed:

```sh
docker run --rm -v "$PWD":/src -v "$PWD/fonts-out":/out -w /src rust:1-bookworm \
  cargo run --release --locked -p figcraft-font-mirror -- --out /out
cat fonts-out/MANIFEST.txt
# No --delete: the server keeps older pins' files until you prune them there.
rsync -a fonts-out/ server:/var/www/figcraft/fonts/
```

Options go after `--`: `-- --dry-run`, `-- --out /out --families "Roboto,Lato"` for a small test.

To run it on the server itself instead: AlmaLinux 8 (glibc 2.28) can't run a binary built on
Debian 12 or Ubuntu 22.04, so build a static one (musl, no glibc at all). ring, the TLS
library's crypto, compiles C, so it needs musl's compiler:

```sh
docker run --rm -v "$PWD":/src -w /src rust:1-bookworm bash -c '
  apt-get update -qq && apt-get install -y -qq musl-tools >/dev/null &&
  rustup target add x86_64-unknown-linux-musl &&
  CC_x86_64_unknown_linux_musl=musl-gcc \
  cargo build --release --locked --target x86_64-unknown-linux-musl -p figcraft-font-mirror'
# copy target/x86_64-unknown-linux-musl/release/figcraft-font-mirror to the server, then there:
./figcraft-font-mirror --dry-run                                         # counts and size
./figcraft-font-mirror --out /tmp/fonts-test --families "Roboto,Lato"    # a small test
./figcraft-font-mirror --out /var/www/figcraft/fonts                     # the whole catalogue
```

The tool needs outbound HTTPS to `cdn.jsdelivr.net` and `raw.githubusercontent.com` only; it
checks certificates against the Mozilla roots built into it.

## Serving it

Put the folder at `<web root>/fonts/`, beside the browser build's `index.html`, and tell the page
where it is in that `index.html`:

```html
<meta name="figcraft-fonts" content="fonts/">
```

The content is a path relative to the page (or an `https://` address); it ends with `/`.

Apache (`.htaccess` in `fonts/`, or the same inside a `<Directory>` block). The files under
`files/` and `index/<pin commit>/` never change at the same name, so they can be cached for good;
`MANIFEST.txt` and the licences can change, so they are not marked immutable.

```apache
# fonts/.htaccess
AddType font/ttf .ttf
AddType font/otf .otf
AddType application/gzip .gz
# files/<sha256> has no extension: its folder says what it is (ForceType, not a header, so that
# DEFLATE below sees the type).
<If "%{REQUEST_URI} =~ m#/fonts/files/[0-9a-f]{64}$#">
  ForceType font/ttf
</If>
<IfModule mod_headers.c>
  <If "%{REQUEST_URI} =~ m#/fonts/files/[0-9a-f]{64}$#">
    Header set Cache-Control "public, max-age=31536000, immutable"
  </If>
  <If "%{REQUEST_URI} =~ m#/fonts/index/[0-9a-f]{40}/#">
    Header set Cache-Control "public, max-age=31536000, immutable"
  </If>
  <If "%{REQUEST_URI} =~ m#/fonts/licenses/#">
    Header set Cache-Control "public, max-age=86400"
  </If>
</IfModule>
<IfModule mod_deflate.c>
  # TrueType compresses by about half; OTF/CFF and the .gz indexes are compressed already.
  AddOutputFilterByType DEFLATE font/ttf
</IfModule>
# The index's .json.gz is served as the gzip file it is, never re-encoded.
SetEnvIfNoCase Request_URI "\.gz$" no-gzip
```

A file under `files/` may be an OpenType/CFF font served as `font/ttf`; browsers and the app
read the bytes, not the type, so that is harmless. If the page is served from another origin than
the fonts, add `Header set Access-Control-Allow-Origin "https://your-page-origin"` too.

## A new pin

When a FigCraft release moves `PINNED_INDEX` to a new commit:

1. Run the new build's `figcraft-font-mirror --out <web root>/fonts` again. It adds the folder
   `index/<new commit>/` and downloads only the font files whose sha256 is new; files both pins
   list are kept. `MANIFEST.txt` now describes the new pin.
2. Deploy the new browser build. Pages still open on the old build keep reading
   `index/<old commit>/` and the files it lists, which are all still there.
3. After a grace period (a week covers cached pages and slow updaters), delete
   `index/<old commit>/` and run once more with `--prune`: it deletes each `files/<sha256>` no
   pin left under `index/` lists. Pruning refuses to run when any kept pin's index can't be read,
   and only after a run without failures.

`--dry-run --prune --out <dir>` shows how many files a prune would delete.
