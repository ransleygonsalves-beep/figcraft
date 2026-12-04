//! Google Fonts in the browser, from the team's own server. The page names a folder on its own
//! origin (`<meta name="figcraft-fonts" content="fonts/">`) holding a mirror of the pinned Google
//! Fonts index and its files; the web layer fetches the index and installs it here ([`set_index`]).
//! From then on the font menu offers its families, and `font.download`, or text in a family the
//! index has ([`wanted`]), queues a family. The web layer takes the queue ([`take_requested`]),
//! fetches and checks the files, loads them and reports back ([`progress`], [`finish`]).
//!
//! The server is the team's own, so nothing asks before a family loads, except one whose files
//! total more than [`ASK_ABOVE`] bytes: text in it doesn't load it, and the app asks the user first.
//! Without the meta tag nothing is installed and the browser keeps its built-in fonts.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use craft_font_store::{Family, Index};
use serde_json::{Value, json};

use super::{Download, Offer};
use crate::cmd::CommandSpec;
use crate::params::{req_string, string};
use crate::{EngineError, Result, Session, bad, spec};

/// A family whose files total more than this many bytes loads only once the user says so.
pub const ASK_ABOVE: u64 = 20 << 20;

/// The index the web layer installed: the page's font folder works.
static INDEX: OnceLock<Index> = OnceLock::new();

#[derive(Default)]
struct Jobs {
    /// Lower-case family → (spelling, download).
    states: BTreeMap<String, (String, Download)>,
    /// Families queued and not yet taken by the web layer, as the index spells them.
    queue: Vec<String>,
}

static JOBS: Mutex<Jobs> = Mutex::new(Jobs { states: BTreeMap::new(), queue: Vec::new() });

fn jobs() -> MutexGuard<'static, Jobs> {
    JOBS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Install the index the page's font folder serves (the first one stays). Returns whether this one
/// was installed.
pub fn set_index(index: Index) -> bool {
    INDEX.set(index).is_ok()
}

/// The installed index, once the web layer fetched it.
pub fn index() -> Option<&'static Index> {
    INDEX.get()
}

/// The name of the source `family` comes from (`Google Fonts`), if the index has it.
pub fn source(family: &str) -> Option<String> {
    super::source_in(index()?, family)
}

/// The families the index has that aren't loaded and whose name contains `query` (ignoring case;
/// blank: every one), by name. None before the index is installed.
pub fn catalog(query: &str) -> Vec<Offer> {
    let Some(index) = index() else { return Vec::new() };
    // The index's names in lower case, made once (the font menu searches them as the user types).
    static KEYS: OnceLock<Vec<String>> = OnceLock::new();
    let keys = KEYS.get_or_init(|| index.families().iter().map(|f| f.family.to_lowercase()).collect());
    super::offers(index, keys, query)
}

/// Fonts load from the page's own server, so there is nothing to turn on: they can once the index
/// is installed.
pub fn downloads_allowed() -> bool {
    index().is_some()
}

/// Nothing to turn on ([`downloads_allowed`]); refused when the page has no font folder.
pub fn allow_downloads() -> std::result::Result<(), String> {
    if downloads_allowed() { Ok(()) } else { Err("this page has no font folder".into()) }
}

/// The downloads of this page: (family, state).
pub fn downloads() -> Vec<(String, Download)> {
    jobs().states.values().cloned().collect()
}

/// Whether a family of `size` bytes is asked for before it loads.
pub fn asks(size: u64) -> bool {
    size > ASK_ABOVE
}

/// The bytes `family` downloads when the user is asked before it loads (more than [`ASK_ABOVE`]).
pub fn size_to_ask(family: &str) -> Option<u64> {
    index()?.family(family.trim()).map(Family::size).filter(|s| asks(*s))
}

/// Whether `family` loads as soon as text uses it: the index has it and it isn't one to ask about.
pub fn loads_by_itself(family: &str) -> bool {
    index().and_then(|i| i.family(family.trim())).is_some_and(|f| !asks(f.size()))
}

/// Queue `found`: it downloads from nothing.
fn queue(jobs: &mut Jobs, found: &Family) {
    jobs.states.insert(found.family.to_lowercase(), (found.family.clone(), Download::Running { done: 0, total: found.size() }));
    jobs.queue.push(found.family.clone());
}

/// Text uses `family` and no font of it is loaded: queue it when it loads by itself and has no
/// download yet (one that failed waits for the user's Try again). Returns whether it was queued.
pub fn wanted(family: &str) -> bool {
    let Some(found) = index().and_then(|i| i.family(family.trim())) else { return false };
    if asks(found.size()) || figcraft_text::has_family(&found.family) {
        return false;
    }
    let mut jobs = jobs();
    if jobs.states.contains_key(&found.family.to_lowercase()) {
        return false;
    }
    queue(&mut jobs, found);
    true
}

/// The families queued since the last call, for the web layer to fetch, each once.
pub fn take_requested() -> Vec<Family> {
    let names = std::mem::take(&mut jobs().queue);
    let Some(index) = index() else { return Vec::new() };
    names.iter().filter_map(|n| index.family(n)).cloned().collect()
}

/// `done` of `total` bytes of `family`'s files are in.
pub fn progress(family: &str, done: u64, total: u64) {
    if let Some(job) = jobs().states.get_mut(&family.to_lowercase()) {
        job.1 = Download::Running { done, total };
    }
}

/// `family`'s download ended: its faces are loaded, or why not.
pub fn finish(family: &str, result: std::result::Result<(), String>) {
    if let Some(job) = jobs().states.get_mut(&family.to_lowercase()) {
        job.1 = match result {
            Ok(()) => Download::Installed,
            Err(e) => Download::Failed(e),
        };
    }
}

fn state_json(family: &str, state: &Download) -> Value {
    match state {
        Download::Running { done, total } => json!({"family": family, "state": "downloading", "done": done, "total": total}),
        Download::Installed => json!({"family": family, "state": "installed"}),
        Download::Failed(error) => json!({"family": family, "state": "failed", "error": error}),
    }
}

/// `font.download` in the browser: queue `family` for the web layer, or report the download under
/// way; a family that is loaded now fits the open document's text to it instead.
pub(crate) fn download(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "font.download";
    let family = req_string(CMD, p, "family")?.trim().to_string();
    let key = family.to_lowercase();
    let state = jobs().states.get(&key).map(|(_, st)| st.clone());
    if let Some(running @ Download::Running { .. }) = &state {
        return Ok(state_json(&family, running));
    }
    if state == Some(Download::Installed) || figcraft_text::has_family(&family) {
        jobs().states.remove(&key);
        let refitted = super::refit_open(s, None, Some(std::slice::from_ref(&family)));
        return Ok(json!({"family": family, "state": "installed", "refitted": refitted}));
    }
    let Some(index) = index() else {
        return Err(EngineError::Disabled(CMD.into(), "this page has no font folder (<meta name=\"figcraft-fonts\">)".into()));
    };
    let found = index.family(&family).ok_or_else(|| bad(CMD, format!("{family} is not in the font index")))?;
    let source = index.source_of(found).map(|src| src.name.clone());
    queue(&mut jobs(), found);
    Ok(json!({"family": found.family, "source": source, "state": "downloading", "done": 0, "total": found.size(), "files": found.files.len()}))
}

/// The font commands of the browser: `font.catalog`, `font.download` and `font.downloads`.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        spec!(
            "font.catalog",
            "Fonts to download",
            "{query? (part of the family name, any case; default: every family)}  the Google Fonts families the page's font folder has that aren't loaded, by name (none when the page has no font folder); font.download loads one → {families: [{family, source, size (bytes to download)}]}",
            false,
            |_, p| {
                let offers = catalog(&string(p, "query").unwrap_or_default());
                let list: Vec<Value> = offers.iter().map(|o| json!({"family": o.family, "source": o.source, "size": o.size})).collect();
                Ok(json!({"families": list}))
            }
        ),
        spec!(
            "font.download",
            "Download font",
            "{family}  loads a Google Fonts family from the page's font folder (the team's server; pinned, checksum-verified files kept in the browser's cache); refused when the page has no font folder. The app asks the user before a family over 20 MB; this command doesn't. Call again to see its progress; once it is loaded, the call fits the open document's text to it (text.refit) → {family, state: downloading|installed, done?, total?, refitted?}",
            true,
            download
        ),
        spec!(
            "font.downloads",
            "Font downloads",
            "{}  this page's font downloads and whether the page has a font folder → {allowed, downloads: [{family, state: downloading|installed|failed, done?, total?, error?}]}",
            false,
            |_, _| {
                let list: Vec<Value> = downloads().iter().map(|(f, st)| state_json(f, st)).collect();
                Ok(json!({"allowed": downloads_allowed(), "downloads": list}))
            }
        ),
    ]
}

#[cfg(test)]
#[path = "web_store_tests.rs"]
mod tests;
