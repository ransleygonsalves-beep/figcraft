//! The browser's font store without a browser: the index compiled into the host's build stands in
//! for the one the page's font folder serves, and the tests play the web layer's part. Each test
//! uses families of its own, since the queue and the states are the process's.

use serde_json::json;

use super::{
    ASK_ABOVE, asks, catalog, download, downloads, downloads_allowed, finish, index, loads_by_itself, progress, set_index, size_to_ask, source,
    take_requested, wanted,
};
use crate::fonts::Download;
use crate::{EngineError, Session};

fn installed() {
    if index().is_none() {
        set_index(craft_font_store::Index::bundled().expect("the index compiled in"));
    }
}

fn job(family: &str) -> Option<Download> {
    downloads().into_iter().find(|(f, _)| f.eq_ignore_ascii_case(family)).map(|(_, d)| d)
}

/// Families of the index that aren't installed and load by themselves, skipping the first `skip`
/// (so each test has its own).
fn small(skip: usize) -> String {
    let all = catalog("");
    let mut fitting = all.into_iter().filter(|o| !asks(o.size) && o.source.as_deref() == Some("Google Fonts"));
    fitting.nth(skip).expect("a small family").family
}

#[test]
fn the_index_installed_offers_its_families() {
    installed();
    assert!(downloads_allowed(), "nothing to turn on once the page has a font folder");
    let all = catalog("");
    assert!(!all.is_empty());
    // Nothing installed under its own name is offered. (`has_family` is wider: it also finds a
    // family named with style words, so "Roboto Condensed" counts as Roboto there, but the store's
    // Roboto Condensed is a family of its own and is offered.)
    let installed: Vec<String> = figcraft_text::family_names().iter().map(|f| f.to_lowercase()).collect();
    assert!(all.iter().all(|o| !installed.contains(&o.family.to_lowercase())), "nothing loaded is offered");
    let some = catalog(" SANS ");
    assert!(!some.is_empty() && some.len() < all.len() && some.iter().all(|o| o.family.to_lowercase().contains("sans")));
    let family = small(0);
    assert_eq!(source(&format!(" {} ", family.to_uppercase())).as_deref(), Some("Google Fonts"));
    assert_eq!(source("FigCraft Not A Store Font"), None);
}

#[test]
fn only_families_over_twenty_megabytes_are_asked_about() {
    installed();
    assert!(!asks(ASK_ABOVE) && asks(ASK_ABOVE + 1) && !asks(0));
    let family = small(1);
    assert!(loads_by_itself(&family) && size_to_ask(&family).is_none());
    assert!(!loads_by_itself("FigCraft Not A Store Font") && size_to_ask("FigCraft Not A Store Font").is_none());
    // A large family isn't queued by text that uses it; the app asks, then font.download loads it.
    let Some(large) = index().unwrap().families().iter().find(|f| asks(f.size()) && !figcraft_text::has_family(&f.family)) else {
        eprintln!("skipping: the index has no family over {ASK_ABOVE} bytes");
        return;
    };
    assert_eq!(size_to_ask(&large.family), Some(large.size()));
    assert!(!loads_by_itself(&large.family));
    assert!(!wanted(&large.family), "not loaded unasked");
    assert_eq!(job(&large.family), None);
    let r = download(&mut Session::new(), &json!({"family": large.family})).unwrap();
    assert_eq!(r["state"], "downloading");
    assert!(take_requested().iter().any(|f| f.family == large.family));
}

#[test]
fn text_in_an_index_family_queues_it_once() {
    installed();
    let family = small(2);
    assert!(wanted(&family.to_lowercase()), "any case");
    assert!(!wanted(&family), "once");
    assert!(!wanted("FigCraft Not A Store Font"));
    let total = index().unwrap().family(&family).unwrap().size();
    assert_eq!(job(&family), Some(Download::Running { done: 0, total }));
    let taken = take_requested();
    let ours = taken.iter().find(|f| f.family == family).expect("queued");
    assert!(!ours.files.is_empty() && ours.files.iter().all(|f| f.sha256.len() == 64), "with its files' checksums");
    assert!(!take_requested().iter().any(|f| f.family == family), "taken once");

    // The web layer reports its progress, then that it failed: text doesn't ask again, the user does.
    progress(&family, 10, total);
    assert_eq!(job(&family), Some(Download::Running { done: 10, total }));
    finish(&family, Err("the server answered 404".into()));
    assert_eq!(job(&family), Some(Download::Failed("the server answered 404".into())));
    assert!(!wanted(&family));
    let r = download(&mut Session::new(), &json!({"family": family})).unwrap();
    assert_eq!(r["state"], "downloading", "Try again queues it again");
    assert!(take_requested().iter().any(|f| f.family == family));
}

#[test]
fn a_loaded_family_fits_the_text_and_ends_its_job() {
    installed();
    let family = small(3);
    let mut s = Session::new();
    let r = download(&mut s, &json!({"family": family})).unwrap();
    let total = index().unwrap().family(&family).unwrap().size();
    assert_eq!(r["state"], "downloading");
    assert_eq!(r["total"], total);
    assert_eq!(download(&mut s, &json!({"family": family})).unwrap(), json!({"family": family, "state": "downloading", "done": 0, "total": total}));
    finish(&family, Ok(()));
    assert_eq!(job(&family), Some(Download::Installed));
    assert_eq!(download(&mut s, &json!({"family": family})).unwrap(), json!({"family": family, "state": "installed", "refitted": []}));
    assert_eq!(job(&family), None);

    assert!(matches!(download(&mut s, &json!({})), Err(EngineError::BadParams { .. })));
    let unknown = download(&mut s, &json!({"family": "FigCraft Not A Store Font"})).unwrap_err();
    assert!(unknown.to_string().contains("not in the font index"), "{unknown}");
}
