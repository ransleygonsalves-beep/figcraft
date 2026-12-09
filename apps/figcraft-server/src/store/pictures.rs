//! Pictures kept apart from the documents (`figcraft_collab::images`): each file's pictures are
//! files of their own in `files/<id>/images/<key>`, named by their content hash, so a file's
//! session holds only stubs and its snapshot stays small. A picture is written once and kept as
//! long as its file: versions may still show it.
//!
//! Files saved before pictures went apart have them in their snapshot and log; they are taken out
//! when the file next opens, and its snapshot is rewritten without them.

use std::sync::Arc;

use figcraft_collab::images::{MAX_PICTURE_BYTES, goes_apart};
use figcraft_collab::{Journal, SessionState};

use super::{Store, disk, fs};

/// The folder of a file's pictures.
pub(super) const IMAGES: &str = "images";

impl Store {
    fn image_path(&self, file: &str, key: &str) -> std::path::PathBuf {
        self.dir(file).join(IMAGES).join(key)
    }

    /// Keep picture `key` of `file` (bytes already checked against it). Kept already: nothing to
    /// do, the same key is the same bytes.
    pub(super) fn keep_image(&mut self, file: &str, key: &str, bytes: &[u8]) -> Result<(), String> {
        if !figcraft_collab::images::bytes_match(key, bytes) {
            return Err("the picture isn't what its key names".into());
        }
        let path = self.image_path(file, key);
        if path.exists() {
            return Ok(());
        }
        if let Some(why) = self.low_disk() {
            return Err(why);
        }
        let dir = self.dir(file).join(IMAGES);
        fs::create_dir_all(&dir).map_err(|e| format!("couldn't keep the picture: {e}"))?;
        disk::write_atomic(&path, bytes).map_err(|e| format!("couldn't keep the picture: {e}"))?;
        if let Some(e) = self.files.get_mut(file) {
            e.images = e.images.saturating_add(bytes.len() as u64);
        }
        Ok(())
    }

    /// The bytes of picture `key` of `file`, checked against the key (a damaged copy is as good as
    /// lost, and said so in the log).
    pub(super) fn image(&self, file: &str, key: &str) -> Option<Arc<Vec<u8>>> {
        if !goes_apart(key) || !self.files.contains_key(file) {
            return None;
        }
        let bytes = disk::read_capped(&self.image_path(file, key), MAX_PICTURE_BYTES).ok()?;
        if !figcraft_collab::images::bytes_match(key, &bytes) {
            log::warn!("event=picture_damaged file={file} key={key}");
            return None;
        }
        Some(Arc::new(bytes))
    }

    /// Take the pictures out of a saved session of `file` (one saved before pictures went apart):
    /// how many.
    pub(super) fn take_images_out(&mut self, file: &str, state: &mut SessionState) -> Result<usize, String> {
        figcraft_collab::images::take_out_of_state(state, &mut |key, img| self.keep_image(file, key, &img.bytes)).map_err(|e| e.to_string())
    }

    /// [`take_images_out`](Self::take_images_out) for one entry of a log.
    pub(super) fn take_images_out_of_entry(&mut self, file: &str, entry: &mut Journal) -> Result<usize, String> {
        let Journal::Accepted(acc) = entry else { return Ok(0) };
        figcraft_collab::images::take_out(&mut acc.changes, &mut |key, img| self.keep_image(file, key, &img.bytes)).map_err(|e| e.to_string())
    }
}

/// The bytes of the pictures kept in the folder of a file at `dir`.
pub(super) fn images_bytes(dir: &std::path::Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir.join(IMAGES)) else { return 0 };
    entries.flatten().filter_map(|e| e.metadata().ok()).filter(std::fs::Metadata::is_file).map(|m| m.len()).sum()
}
