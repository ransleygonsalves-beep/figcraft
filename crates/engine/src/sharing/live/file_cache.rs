//! This computer's copy of the team files it had open (`<cache>/<hash of server and file>`): the
//! design as the server last confirmed it, and who this app was in the file's session
//! ([`figcraft_collab::KeptClient`]). Opening the file again shows that copy at once and asks the
//! server only for what changed since; pictures come from the picture cache
//! ([`super::picture_cache`]). A copy is written when the file's session ends (its tab closed, Leave,
//! the app quitting) with nothing waiting for the server: unsent edits go with the recovery copy.
//! The desktop app says where it is ([`Lives::set_file_cache`](super::Lives::set_file_cache)); the
//! browser keeps none. The cache is the app's own folder, so automation roots don't confine it.

use std::path::{Path, PathBuf};

use figcraft_collab::KeptClient;
use figcraft_collab::message;

use crate::automation::file_access::{self as fa, app_owned};

/// The largest copy read back: a file's layers (without its pictures) as large as the app takes
/// from a server (`NetLimits::max_document`, 4 GiB).
const MAX_BYTES: u64 = 4 << 30;

/// Where the copy of `file` on `server` is kept in `dir`.
fn path(dir: &Path, server: &str, file: &str) -> PathBuf {
    let server = server.trim().trim_end_matches('/').to_ascii_lowercase();
    dir.join(format!("{}.bin", figcraft_format::image_hash(format!("{server}\n{file}").as_bytes())))
}

/// The copy of `file` on `server` this computer keeps, if it can be read.
pub(crate) fn read(dir: &Path, server: &str, file: &str) -> Option<KeptClient> {
    app_owned(|| {
        let p = path(dir, server, file);
        let bytes = fa::read_capped(&p, MAX_BYTES).ok()?;
        match message::decode::<KeptClient>(&bytes, bytes.len()) {
            Ok(k) => Some(k),
            Err(e) => {
                log::warn!("a kept copy of a team file couldn't be read ({e}); the server's is used");
                None
            }
        }
    })
}

/// Keep `kept` as the copy of `file` on `server` (written whole or not at all).
pub(crate) fn write(dir: &Path, server: &str, file: &str, kept: &KeptClient) {
    let bytes = match message::encode(kept) {
        Ok(b) => b,
        Err(e) => return log::warn!("a team file's copy couldn't be kept: {e}"),
    };
    app_owned(|| {
        if let Err(e) = fa::create_dir_all(dir).and_then(|()| fa::write(path(dir, server, file), &bytes)) {
            log::warn!("a team file's copy couldn't be kept: {e}");
        }
    });
}
