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
}

impl Pictures {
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

    /// The connection started again: nothing asked for is on its way any more.
    pub(crate) fn restart(&mut self) {
        self.asked.clear();
    }

    /// The pictures the server didn't have.
    pub(crate) fn lost(&self) -> usize {
        self.lost.len()
    }
}
