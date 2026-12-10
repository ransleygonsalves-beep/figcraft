//! Pictures sent ahead of a file's first save ([`AccountReq::PutPictures`]): a big file's pictures
//! come in parts, so no one message (and no one buffer here) carries the whole file. Each account
//! has a folder `uploads/<account>/` of pictures named by content hash; the save that names them
//! with stubs moves them into the new file's `images/`, and what no save claimed within a day is
//! removed by the sweep.
//!
//! [`AccountReq::PutPictures`]: figcraft_collab::message::AccountReq::PutPictures

use std::path::PathBuf;
use std::time::Duration;

use figcraft_collab::images::{MAX_PICTURE_BYTES, bytes_match};
use figcraft_collab::message::ImageBytes;

use super::{Store, disk, fs};

/// The folder of every account's waiting pictures.
pub(super) const UPLOADS: &str = "uploads";

/// How long a picture waits for the save that names it.
const WAIT: Duration = Duration::from_secs(24 * 3600);

impl Store {
    /// The folder of account `user`'s waiting pictures.
    pub(super) fn uploads_of(&self, user: u64) -> PathBuf {
        self.root.join(UPLOADS).join(user.to_string())
    }

    /// Keep `pictures` for account `user`'s next save: each checked against its key, and all of
    /// the account's waiting pictures within what one file may hold.
    pub(super) fn put_pictures(&mut self, user: u64, pictures: &[ImageBytes]) -> Result<(), String> {
        if let Some(bad) = pictures.iter().find(|p| p.bytes.len() as u64 > MAX_PICTURE_BYTES || !bytes_match(&p.key, &p.bytes)) {
            return Err(format!("the picture {} isn't what its key names", bad.key));
        }
        if let Some(why) = self.low_disk() {
            return Err(why);
        }
        let dir = self.uploads_of(user);
        let waiting: u64 = fs::read_dir(&dir).map(|d| d.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0);
        let adding: u64 = pictures.iter().filter(|p| !dir.join(&p.key).exists()).map(|p| p.bytes.len() as u64).sum();
        if waiting.saturating_add(adding) > self.cfg.max_file_bytes {
            return Err(format!("the file's pictures pass the {} MiB this server keeps in a file", self.cfg.max_file_bytes >> 20));
        }
        fs::create_dir_all(&dir).map_err(|e| format!("couldn't keep the picture: {e}"))?;
        for p in pictures {
            let path = dir.join(&p.key);
            if !path.exists() {
                disk::write_atomic(&path, &p.bytes).map_err(|e| format!("couldn't keep the picture: {e}"))?;
            }
        }
        Ok(())
    }

    /// The waiting pictures of account `user` that `keys` name, with their sizes: an error naming
    /// how many didn't arrive.
    pub(super) fn waiting_pictures(&self, user: u64, keys: &[String]) -> Result<Vec<(String, PathBuf, u64)>, String> {
        let dir = self.uploads_of(user);
        let mut found = Vec::with_capacity(keys.len());
        let mut missing = 0;
        for key in keys {
            let path = dir.join(key);
            match fs::metadata(&path) {
                Ok(m) if m.is_file() && figcraft_collab::images::goes_apart(key) => found.push((key.clone(), path, m.len())),
                _ => missing += 1,
            }
        }
        if missing > 0 {
            return Err(format!("{missing} of the file's pictures didn't reach the server: save again"));
        }
        Ok(found)
    }

    /// Remove the waiting pictures no save claimed in time, and the folders left empty.
    pub(super) fn sweep_uploads(&mut self) {
        let Ok(accounts) = fs::read_dir(self.root.join(UPLOADS)) else { return };
        for account in accounts.flatten() {
            let Ok(pictures) = fs::read_dir(account.path()) else { continue };
            for p in pictures.flatten() {
                let old = p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > WAIT);
                if old {
                    let _ = fs::remove_file(p.path());
                }
            }
            // Only an empty folder goes; one still holding pictures stays.
            let _ = fs::remove_dir(account.path());
        }
    }

    /// Whether account `user` has no pictures waiting (tests).
    #[cfg(test)]
    pub fn uploads_dir_is_empty(&self, user: u64) -> bool {
        fs::read_dir(self.uploads_of(user)).map_or(true, |mut d| d.next().is_none())
    }
}
