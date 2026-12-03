//! Google Fonts from the team's own server: the page names a folder on its origin with
//! `<meta name="figcraft-fonts" content="fonts/">` (`query::fonts_folder`), holding a mirror of the
//! font index this build pins (`craft_font_store::PINNED_INDEX`) and the font files it lists:
//!
//! - `<folder>index/<pin commit>/sources.json` and the index files it names (`gz_path`), as in
//!   the index repository at that commit;
//! - `<folder>files/<sha256>`: each font file, named by its sha256 in lowercase hex.
//!
//! At start the index is fetched and checked against the pin, then installed in the engine
//! (`figcraft_engine::fonts::web_store`) and in the font database (its families, not listed until
//! loaded). Each frame the families text uses and those `font.download` queued are fetched, at most
//! [`MAX_FETCHES`] files at once; each file is checked against the index (size, sha256, a font) and
//! kept in the browser's Cache Storage, so the next visit reads it from there. Once every file of a
//! family is in, its faces load under the index's name and the engine hears it is installed; the
//! Missing fonts window's upkeep then runs `font.download` again, which fits the text to it.
//! Without the meta tag nothing here runs.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use craft_font_store::{FontFile, GOOGLE_FONTS, Index, MAX_INDEX_BYTES, PINNED_INDEX, SourcesFile, sha256_hex, verify_font};
use figcraft_engine::fonts::web_store;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Font files fetched at once.
const MAX_FETCHES: usize = 4;
/// The Cache Storage cache the files are kept in. The files never change (they are named by their
/// sha256), so a new name is only needed if what is kept changes shape.
const CACHE_NAME: &str = "figcraft-fonts-v1";
/// The largest `sources.json` read (the font store reads at most 1 MB of it too).
const MAX_SOURCES_BYTES: usize = 1 << 20;

/// One family being fetched: its files' bytes as they come.
struct FamilyJob {
    name: String,
    files: Vec<Option<Vec<u8>>>,
    total: u64,
    done: u64,
    /// Why a file couldn't be had: the family failed, and its files still waiting are skipped.
    failed: bool,
}

type Job = Rc<RefCell<FamilyJob>>;

thread_local! {
    /// The font folder, once the page named one (with its trailing `/`).
    static FOLDER: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Files waiting for a fetch: (family, its file number, the file).
    static WAITING: RefCell<VecDeque<(Job, usize, FontFile)>> = const { RefCell::new(VecDeque::new()) };
    /// Fetches under way.
    static RUNNING: Cell<usize> = const { Cell::new(0) };
}

/// Start with the page's font folder (`<meta name="figcraft-fonts">`), if it names one: fetch
/// and install the index. `ctx` repaints once it is in.
pub fn start(meta: Option<&str>, ctx: egui::Context) {
    let Some(folder) = meta.and_then(crate::query::fonts_folder) else { return };
    FOLDER.with(|f| *f.borrow_mut() = Some(folder.clone()));
    wasm_bindgen_futures::spawn_local(async move {
        match fetch_index(&folder).await {
            Ok(index) => {
                let families: Vec<String> = index.families().iter().map(|f| f.family.clone()).collect();
                log::info!("fonts: {} Google Fonts families in {folder}", families.len());
                web_store::set_index(index);
                figcraft_text::set_remote_families(families);
            }
            Err(e) => log::warn!("fonts: no font index in {folder}: {e}"),
        }
        ctx.request_repaint();
    });
}

/// The pinned Google Fonts index from `folder`, checked: `sources.json` against the pin's sha256,
/// the index against the size and sha256 `sources.json` gives it.
async fn fetch_index(folder: &str) -> Result<Index, String> {
    let base = format!("{folder}index/{}/", PINNED_INDEX.commit);
    let sources = crate::web::fetch_bytes(&format!("{base}sources.json"), MAX_SOURCES_BYTES).await?;
    if sha256_hex(&sources) != PINNED_INDEX.sha256 {
        return Err("sources.json isn't the one this build pins".into());
    }
    let sources = SourcesFile::from_json(&sources).map_err(|e| e.to_string())?;
    let entry = sources.indexes.iter().find(|e| e.source == GOOGLE_FONTS).ok_or("sources.json has no Google Fonts index")?;
    let (path, gz) = match entry.gz() {
        Some((path, _, _)) => (path, true),
        None => (entry.path.as_str(), false),
    };
    let bytes = crate::web::fetch_bytes(&format!("{base}{path}"), MAX_INDEX_BYTES).await?;
    entry.read(&bytes, gz).map_err(|e| e.to_string())
}

/// Each frame: queue the families text asked for and those `font.download` queued, and start
/// fetching their files. `ctx` repaints as each file comes.
pub fn load_wanted(ctx: &egui::Context) {
    let Some(folder) = FOLDER.with(|f| f.borrow().clone()) else { return };
    for family in figcraft_text::take_wanted_remote() {
        web_store::wanted(&family);
    }
    for family in web_store::take_requested() {
        if family.files.is_empty() {
            web_store::finish(&family.family, Err("the index lists no files for it".into()));
            continue;
        }
        let job = Rc::new(RefCell::new(FamilyJob {
            name: family.family.clone(),
            files: vec![None; family.files.len()],
            total: family.size(),
            done: 0,
            failed: false,
        }));
        WAITING.with(|w| w.borrow_mut().extend(family.files.iter().cloned().enumerate().map(|(i, f)| (job.clone(), i, f))));
    }
    while RUNNING.with(Cell::get) < MAX_FETCHES {
        let Some((job, i, file)) = WAITING.with(|w| w.borrow_mut().pop_front()) else { break };
        if job.borrow().failed {
            continue;
        }
        RUNNING.with(|r| r.set(r.get() + 1));
        let (folder, ctx) = (folder.clone(), ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let got = font_file(&folder, &file).await;
            RUNNING.with(|r| r.set(r.get().saturating_sub(1)));
            settle(&job, i, &file, got);
            ctx.request_repaint();
        });
    }
}

/// File `i` of `job` came, or didn't: once all of them are in, the family's faces load.
fn settle(job: &Job, i: usize, file: &FontFile, got: Result<Vec<u8>, String>) {
    let mut j = job.borrow_mut();
    if j.failed {
        return;
    }
    let bytes = match got {
        Ok(bytes) => bytes,
        Err(e) => {
            j.failed = true;
            log::warn!("fonts: {} ({}): {e}", j.name, file.path);
            web_store::finish(&j.name, Err(format!("{}: {e}", file.file_name())));
            return;
        }
    };
    j.done = j.done.saturating_add(file.size);
    if let Some(slot) = j.files.get_mut(i) {
        *slot = Some(bytes);
    }
    web_store::progress(&j.name, j.done, j.total);
    if j.files.iter().any(Option::is_none) {
        return;
    }
    let files: Vec<Vec<u8>> = j.files.iter_mut().filter_map(Option::take).collect();
    if figcraft_text::load_remote_family(&j.name, files) {
        web_store::finish(&j.name, Ok(()));
    } else {
        web_store::finish(&j.name, Err("its files aren't fonts this app can read".into()));
    }
}

/// `file`'s bytes, checked against the index: from Cache Storage when kept there, else from the
/// font folder (then kept).
async fn font_file(folder: &str, file: &FontFile) -> Result<Vec<u8>, String> {
    let url = format!("{folder}files/{}", file.sha256);
    let cache = open_cache().await;
    if let Some(cache) = &cache
        && let Some(bytes) = cached(cache, &url).await
    {
        // A kept copy that no longer checks out is fetched again (and replaced).
        if verify_font(file, &bytes).is_ok() {
            return Ok(bytes);
        }
    }
    let size = usize::try_from(file.size).map_err(|_| "it is too large".to_string())?;
    let mut bytes = crate::web::fetch_bytes(&url, size).await?;
    verify_font(file, &bytes).map_err(|e| e.to_string())?;
    if let Some(cache) = &cache {
        keep(cache, &url, &mut bytes).await;
    }
    Ok(bytes)
}

/// The page's font cache; `None` where the browser keeps none (a page not served over `https://`
/// or from this computer, or storage turned off): the files are then fetched each visit, which
/// the server's caching headers make cheap.
async fn open_cache() -> Option<web_sys::Cache> {
    let caches = web_sys::window()?.caches().ok()?;
    JsFuture::from(caches.open(CACHE_NAME)).await.ok()?.dyn_into().ok()
}

/// The bytes kept under `url`, if any.
async fn cached(cache: &web_sys::Cache, url: &str) -> Option<Vec<u8>> {
    let found = JsFuture::from(cache.match_with_str(url)).await.ok()?;
    let response: web_sys::Response = found.dyn_into().ok()?;
    if !response.ok() {
        return None;
    }
    let buffer = JsFuture::from(response.array_buffer().ok()?).await.ok()?;
    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// Keep `bytes` under `url` (a failure, such as a full quota, only means the next visit fetches it).
async fn keep(cache: &web_sys::Cache, url: &str, bytes: &mut [u8]) {
    if let Err(e) = put(cache, url, bytes).await {
        log::info!("fonts: couldn't keep {url} in the browser: {e:?}");
    }
}

async fn put(cache: &web_sys::Cache, url: &str, bytes: &mut [u8]) -> Result<JsValue, JsValue> {
    let response = web_sys::Response::new_with_opt_u8_array(Some(bytes))?;
    JsFuture::from(cache.put_with_str(url, &response)).await
}
