//! Pictures kept apart from the document. A team server stores each picture's bytes as a file of
//! its own and keeps only a stub ([`ImageData::stub`]: its size, under its content hash) in the
//! session, so a large file's pictures neither fill the server's memory nor travel in every
//! welcome. Clients that announce [`message::IMAGES`](crate::message::IMAGES) ask for the bytes
//! they need ([`ClientMsg::Images`](crate::ClientMsg::Images)); older clients get changes with
//! the bytes put back ([`fill`]).
//!
//! Only content-hash keys go apart: their bytes can be checked against the key when they come
//! back. Other keys (the svg importer's, the REST importer's placeholders) stay in the document.

use std::sync::Arc;

use figcraft_doc::{Document, ImageData};

use crate::Error;
use crate::change::{Change, Entry};
use crate::docprops;
use crate::server::SessionState;

/// Take the bytes out of every image put in `changes` that can go apart: `keep` stores them
/// (`key`, the checked picture) and the change keeps a stub. An image that isn't valid, or that
/// `keep` refuses, is an error (nothing after it is taken out). The number taken out.
pub fn take_out(changes: &mut [Change], keep: &mut dyn FnMut(&str, &ImageData) -> Result<(), String>) -> Result<usize, Error> {
    let mut taken = 0;
    for change in changes {
        let Change::Put { entry: Entry::Image(key), value } = change else { continue };
        if !ImageData::claims_content_hash(key) {
            continue;
        }
        let img = docprops::image_within(key, value, ImageData::MAX_BYTES)?;
        if img.is_stub() {
            continue;
        }
        keep(key, &img).map_err(|e| Error::Invalid(format!("image: {key}: {e}")))?;
        *value = docprops::image_json(&ImageData::stub(img.width, img.height))?;
        taken += 1;
    }
    Ok(taken)
}

/// [`take_out`] for a document before it becomes changes: every picture that can go apart is
/// given to `keep` (`key`, the checked picture, whose bytes stay shared with `doc`'s) and left as
/// a stub, so the snapshot made of `doc` next never carries the bytes, even as base64 text. An
/// image that isn't valid, or that `keep` refuses, is an error. The number taken out.
pub fn take_out_of_document(doc: &mut Document, keep: &mut dyn FnMut(&str, &ImageData) -> Result<(), String>) -> Result<usize, Error> {
    let mut taken = 0;
    for (key, img) in &mut doc.images {
        if !ImageData::claims_content_hash(key) || img.is_stub() {
            continue;
        }
        docprops::check_image(key, img, ImageData::MAX_BYTES)?;
        keep(key, img).map_err(|e| Error::Invalid(format!("image: {key}: {e}")))?;
        *img = ImageData::stub(img.width, img.height);
        taken += 1;
    }
    Ok(taken)
}

/// [`take_out`] over everything a saved session holds: its snapshot and its log.
pub fn take_out_of_state(state: &mut SessionState, keep: &mut dyn FnMut(&str, &ImageData) -> Result<(), String>) -> Result<usize, Error> {
    let mut taken = take_out(&mut state.snapshot, keep)?;
    for batch in &mut state.log {
        taken += take_out(&mut batch.changes, keep)?;
    }
    Ok(taken)
}

/// Put the bytes back into the image stubs in `changes`, from `bytes_of` (for a client that
/// doesn't fetch pictures). A stub whose bytes `bytes_of` hasn't got stays a stub, and such a
/// client refuses it: what was lost can't be sent. The keys left as stubs.
pub fn fill(changes: &mut [Change], bytes_of: &mut dyn FnMut(&str) -> Option<Arc<Vec<u8>>>) -> Result<Vec<String>, Error> {
    let mut missing = Vec::new();
    for change in changes {
        let Change::Put { entry: Entry::Image(key), value } = change else { continue };
        if !ImageData::claims_content_hash(key) {
            continue;
        }
        let img = docprops::image_within(key, value, ImageData::MAX_BYTES)?;
        if !img.is_stub() {
            continue;
        }
        match bytes_of(key) {
            Some(bytes) => *value = docprops::image_json(&ImageData { bytes, width: img.width, height: img.height })?,
            None => missing.push(key.clone()),
        }
    }
    Ok(missing)
}

/// Whether `changes` hold an image stub.
pub fn has_stubs(changes: &[Change]) -> bool {
    changes.iter().any(|c| match c {
        Change::Put { entry: Entry::Image(key), value } => {
            ImageData::claims_content_hash(key) && docprops::image_within(key, value, ImageData::MAX_BYTES).is_ok_and(|img| img.is_stub())
        }
        _ => false,
    })
}

/// The keys of the pictures `changes` hold as stubs (named by content hash, without bytes).
pub fn stub_keys(changes: &[Change]) -> Vec<String> {
    changes
        .iter()
        .filter_map(|c| match c {
            Change::Put { entry: Entry::Image(key), value }
                if ImageData::claims_content_hash(key) && docprops::image_within(key, value, ImageData::MAX_BYTES).is_ok_and(|img| img.is_stub()) =>
            {
                Some(key.clone())
            }
            _ => None,
        })
        .collect()
}

/// Whether a picture under `key` goes apart: a content-hash key.
pub fn goes_apart(key: &str) -> bool {
    ImageData::claims_content_hash(key)
}

/// The largest picture kept or sent.
pub const MAX_PICTURE_BYTES: u64 = ImageData::MAX_BYTES;

/// Whether `bytes` are the picture `key` names (its content hash).
pub fn bytes_match(key: &str, bytes: &[u8]) -> bool {
    ImageData::claims_content_hash(key) && !bytes.is_empty() && docprops::sha256_hex(bytes) == key
}
