//! Families of the font index the page serves (the browser's Google Fonts): known by name but not
//! listed, asked for once when text uses one, and drawn under the index's name once their files
//! come.

use super::{CRAFT_FONTS, FontDb};

fn offered() -> FontDb {
    let mut db = FontDb::default();
    db.set_remote(["Index Sans".to_string(), "Index Serif".to_string(), " ".to_string()]);
    db
}

#[test]
fn index_families_are_not_listed_and_are_asked_for_once_by_text() {
    let mut db = offered();
    assert!(db.families().is_empty(), "not installed");
    assert!(!db.has_family("Index Sans"), "still missing");
    assert!(db.find("index sans", "Bold").is_none());
    assert!(db.find("Index Sans", "Regular").is_none());
    assert_eq!(db.wanted_remote, ["Index Sans"], "once, as the index spells it");
    // A fallback lookup doesn't ask, nor does a family the index hasn't.
    assert!(db.find_one("Index Serif", "Regular").is_none());
    assert!(db.find("Not An Index Font", "Regular").is_none());
    assert_eq!(db.wanted_remote, ["Index Sans"]);
}

#[test]
fn an_index_family_draws_under_the_index_name_once_its_files_come() {
    let mut db = offered();
    db.find("Index Sans", "Regular");
    assert_eq!(db.load_remote("Index Sans", vec![b"not a font".to_vec()]), 0);
    assert!(!db.has_family("Index Sans"));
    db.find("Index Sans", "Regular");
    assert_eq!(db.wanted_remote, ["Index Sans"], "files that weren't fonts aren't asked for again");
    // An embedded font stands in for the index's file (CI builds have craft-fonts).
    let Some(bytes) = CRAFT_FONTS.first().map(|f| f.bytes.to_vec()) else {
        eprintln!("skipping: no embedded font to stand in for an index file");
        return;
    };
    assert!(db.load_remote("index sans", vec![bytes]) > 0);
    let face = db.find("Index Sans", "Regular").expect("the face");
    assert_eq!(face.family, "Index Sans", "the index's name, whatever the file's own");
    assert_eq!(db.families(), ["Index Sans"]);
    assert!(db.has_family("index sans"));
}
