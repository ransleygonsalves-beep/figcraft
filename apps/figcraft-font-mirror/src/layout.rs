//! Where each part of the mirror lives under `--out`. The browser build reads this layout, so it
//! changes only together with the page:
//!
//! - `index/<pin commit>/sources.json` and the indexes it lists (`indexes/google-fonts.json.gz`,
//!   ...), byte for byte as pinned;
//! - `files/<sha256>`: each font file of the Google Fonts index once, named by its sha256;
//! - `licenses/<family folder>/<licence file>`: each family's licence;
//! - `MANIFEST.txt`: what the last run mirrored and left out.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use craft_font_store::sha256_hex;

/// The folder of one pin's `sources.json` and indexes; `None` unless `commit` is 40 hex digits.
pub fn index_dir(out: &Path, commit: &str) -> Option<PathBuf> {
    (commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit())).then(|| out.join("index").join(commit))
}

/// The folder of the content-addressed font files.
pub fn files_dir(out: &Path) -> PathBuf {
    out.join("files")
}

/// A font file's place; `None` unless `sha256` is 64 lowercase hex digits.
pub fn font_file(out: &Path, sha256: &str) -> Option<PathBuf> {
    is_sha256(sha256).then(|| files_dir(out).join(sha256))
}

/// A family's licence file's place; `None` when the folder or the name isn't a plain relative
/// path.
pub fn license_file(out: &Path, family_dir: &str, name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        return None;
    }
    join_relative(&join_relative(&out.join("licenses"), family_dir)?, name)
}

/// The MANIFEST's place.
pub fn manifest(out: &Path) -> PathBuf {
    out.join("MANIFEST.txt")
}

/// 64 lowercase hex digits.
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `base` joined with a `/`-separated relative path, or `None` when a segment is empty, `.`,
/// `..`, hidden, or has a character that means something else on some platform. The index is
/// checked already; this keeps a bad entry from ever naming a place outside `--out`.
pub fn join_relative(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut path = base.to_path_buf();
    for segment in rel.split('/') {
        let ok = !segment.is_empty()
            && !segment.starts_with('.')
            && segment.len() <= 200
            && segment.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-[],.+".contains(&b));
        if !ok {
            return None;
        }
        path.push(segment);
    }
    Some(path)
}

/// Whether `path` is a file of exactly `size` bytes with this sha256: a finished download a new
/// run keeps.
pub fn has(path: &Path, size: u64, sha256: &str) -> bool {
    match fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() == size => fs::read(path).is_ok_and(|b| sha256_hex(&b) == sha256),
        _ => false,
    }
}

/// Writes `bytes` to a hidden temporary file beside `dest`, flushes it to disk and renames it
/// over `dest`, so `dest` is either absent, the old file or the whole new one; never a part.
pub fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("can't write {}: {e}", dest.display());
    let (Some(dir), Some(name)) = (dest.parent(), dest.file_name()) else { return Err(format!("{} is not a file path", dest.display())) };
    fs::create_dir_all(dir).map_err(fail)?;
    let tmp = dir.join(format!(".{}.{}.part", name.to_string_lossy(), std::process::id()));
    let written = write_then_rename(&tmp, dest, bytes);
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written.map_err(fail)
}

fn write_then_rename(tmp: &Path, dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = fs::File::create(tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(tmp, dest)
}
