//! Pictures a team server keeps apart from the document (`figcraft_collab::images`): the welcome
//! names them as stubs, and the session asks for their bytes a few at a time, so a file with many
//! large pictures opens at once and its pictures appear as they arrive.

use std::collections::BTreeSet;

use figcraft_collab::ClientMsg;
use figcraft_collab::message::{ImageBytes, MAX_IMAGE_KEYS};

/// Most pictures asked for and not answered yet.
const IN_FLIGHT: usize = 2 * MAX_IMAGE_KEYS;

/// What a session asked for and what the server didn't have.
#[derive(Default)]
pub(crate) struct Pictures {
    asked: BTreeSet<String>,
    lost: BTreeSet<String>,
    /// Looked for in this computer's cache already.
    looked: BTreeSet<String>,
}

impl Pictures {
    /// The `missing` pictures this computer keeps in `cache` (each key looked for once).
    pub(crate) fn kept_here(&mut self, cache: Option<&std::path::Path>, missing: &[String]) -> Vec<ImageBytes> {
        let Some(dir) = cache else { return Vec::new() };
        let fresh: Vec<String> = missing.iter().filter(|k| self.looked.insert((*k).clone())).cloned().collect();
        super::picture_cache::read(dir, &fresh)
    }

    /// Requests for the `missing` pictures not asked for yet (or lost), keeping at most
    /// [`IN_FLIGHT`] unanswered.
    pub(crate) fn requests(&mut self, missing: Vec<String>) -> Vec<ClientMsg> {
        let room = IN_FLIGHT.saturating_sub(self.asked.len());
        let fresh: Vec<String> = missing.into_iter().filter(|k| !self.asked.contains(k) && !self.lost.contains(k)).take(room).collect();
        self.asked.extend(fresh.iter().cloned());
        fresh.chunks(MAX_IMAGE_KEYS).map(|keys| ClientMsg::Images { keys: keys.to_vec() }).collect()
    }

    /// The server answered for `images`, and `filled` of them were filled in: the rest are lost
    /// (not asked for again).
    pub(crate) fn arrived(&mut self, images: &[ImageBytes], filled: &[String]) {
        for img in images {
            self.asked.remove(&img.key);
            if !filled.contains(&img.key) {
                self.lost.insert(img.key.clone());
            }
        }
    }

    /// How many of `missing` are still on their way (the server had the rest).
    pub(crate) fn loading(&self, missing: &[String]) -> usize {
        missing.iter().filter(|k| !self.lost.contains(*k)).count()
    }

    /// The connection started again: nothing asked for is on its way any more.
    pub(crate) fn restart(&mut self) {
        self.asked.clear();
    }
}

/// `missing` with the pictures `page` shows first, so the page in front fills in before the rest.
pub(crate) fn page_first(doc: &figcraft_doc::Document, page: Option<figcraft_doc::NodeId>, mut missing: Vec<String>) -> Vec<String> {
    let Some(page) = page else { return missing };
    let mut shown = BTreeSet::new();
    for n in doc.subtree(page).into_iter().filter_map(|id| doc.node(id)) {
        figcraft_doc::node_images(n, &mut shown);
    }
    missing.sort_by_key(|k| !shown.contains(k));
    missing
}

/// The pictures `doc`'s layers show whose bytes haven't arrived from the team's server yet.
pub fn pictures_pending(doc: &figcraft_doc::Document) -> usize {
    figcraft_doc::used_images(doc).iter().filter(|k| doc.images.get(*k).is_some_and(figcraft_doc::ImageData::is_stub)).count()
}

/// Refuse `what` (a save or an export) while pictures `doc` shows are still on their way: it
/// would leave them out without a word.
pub(crate) fn refuse_while_loading(doc: &figcraft_doc::Document, what: &str) -> crate::Result<()> {
    match pictures_pending(doc) {
        0 => Ok(()),
        n => Err(crate::EngineError::Other(format!(
            "{what} waits for the pictures: {n} haven't arrived from the team's server yet. Try again in a moment; if they never come, the server is missing them."
        ))),
    }
}
