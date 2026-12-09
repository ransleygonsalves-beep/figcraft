//! This computer's copy of the pictures it got from team servers (`<cache>/<content hash>`), so
//! opening a team file again reads them from disk instead of downloading them. A picture is named
//! by its content hash, so a copy is checked when read (a damaged one is removed and fetched
//! again) and the same picture is kept once for every file and server. The oldest kept go first
//! when the cache passes [`MAX_BYTES`]. The desktop app says where it is
//! ([`Lives::set_picture_cache`](super::Lives::set_picture_cache)); the browser keeps none. The
//! cache is the app's own folder, so automation roots don't confine it.

use std::path::Path;
use std::time::SystemTime;

use figcraft_collab::images::{MAX_PICTURE_BYTES, bytes_match, goes_apart};
use figcraft_collab::message::ImageBytes;

use crate::automation::file_access::{self as fa, app_owned};

/// The most the cache keeps.
pub const MAX_BYTES: u64 = 4 << 30;

/// The pictures of `keys` this computer keeps, checked.
pub(crate) fn read(dir: &Path, keys: &[String]) -> Vec<ImageBytes> {
    app_owned(|| {
        keys.iter()
            .filter(|k| goes_apart(k))
            .filter_map(|key| {
                let path = dir.join(key);
                let bytes = fa::read_capped(&path, MAX_PICTURE_BYTES).ok()?;
                if !bytes_match(key, &bytes) {
                    let _ = fa::remove_file(&path);
                    return None;
                }
                Some(ImageBytes { key: key.clone(), bytes })
            })
            .collect()
    })
}

/// Keep `images` (already checked), each written whole or not at all.
pub(crate) fn write(dir: &Path, images: &[ImageBytes]) {
    if images.is_empty() {
        return;
    }
    app_owned(|| {
        if fa::create_dir_all(dir).is_err() {
            return;
        }
        for img in images.iter().filter(|i| goes_apart(&i.key) && !i.bytes.is_empty()) {
            let path = dir.join(&img.key);
            if !fa::exists(&path) {
                let _ = fa::write(&path, &img.bytes);
            }
        }
    });
}

/// Remove the oldest pictures until the cache at `dir` holds at most `max` bytes.
pub fn prune(dir: &Path, max: u64) {
    app_owned(|| {
        let Ok(paths) = fa::read_dir(dir) else { return };
        let mut kept: Vec<(SystemTime, u64, std::path::PathBuf)> = paths
            .into_iter()
            .filter_map(|p| {
                let m = fa::metadata(&p).ok().filter(std::fs::Metadata::is_file)?;
                Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), p))
            })
            .collect();
        let mut total: u64 = kept.iter().map(|(_, n, _)| n).sum();
        kept.sort_by_key(|(t, _, _)| *t);
        for (_, n, path) in kept {
            if total <= max {
                break;
            }
            if fa::remove_file(&path).is_ok() {
                total = total.saturating_sub(n);
            }
        }
    });
}
