//! The seekable on-disk reader uses the same format and recovery behavior as the byte reader.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use figcraft_doc::{Document, NodeKind};

use super::*;

fn png(red: u8) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([red, 0, 0, 255]));
    let mut bytes = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    bytes
}

#[test]
fn seekable_reader_matches_byte_reader_for_history_and_branch_archives() {
    let mut document = Document::new("Current");
    let current_image = add_image(&mut document, png(10)).unwrap().0;

    let mut older = Document::new("Older");
    let old_image = add_image(&mut older, png(20)).unwrap().0;
    let version = Version::new("v1", "Before", "", 1, Arc::new(older.clone()));

    let mut head = document.clone();
    let page = head.first_page().unwrap();
    head.create(page, NodeKind::Rectangle, "Branch shape", 1.0, 2.0, 3.0, 4.0).unwrap();
    add_image(&mut head, png(30)).unwrap();
    let branch = Branch {
        id: "b1".into(),
        name: "Explore".into(),
        time: 2,
        client: 4,
        state: BranchState::Active,
        base: Arc::new(document.clone()),
        versions: vec![Version::new("v2", "Branch base", "", 3, Arc::new(document.clone()))],
        head: Arc::new(head),
    };

    let (versions, branches) = ([version], [branch]);
    let bytes = save_bytes_with_history(&document, None, &versions, &branches).unwrap();
    // Saving writes the archive straight to the file as it is encoded: the same file.
    let progress = std::sync::atomic::AtomicU64::new(0);
    let streamed = save_with_history_to(std::io::Cursor::new(Vec::new()), &document, None, &versions, &branches, &progress).unwrap().into_inner();
    assert!(streamed == bytes, "an archive written to a destination matches the one built in memory");
    // The progress of the save ends where the estimate from the saved file's directory says.
    let expected = unpacked_size(std::io::Cursor::new(&streamed)).unwrap();
    assert_eq!(progress.into_inner(), expected, "a save counts the bytes the estimate counts");
    let from_bytes = load_bytes_with_versions(&bytes).unwrap();
    assert_eq!(from_bytes.versions.len(), 1);
    assert_eq!(from_bytes.branches.len(), 1);
    assert!(from_bytes.doc.images.contains_key(&current_image));
    assert!(from_bytes.versions[0].images().contains_key(&old_image));

    let path = std::env::temp_dir().join(format!("figcraft-stream-reader-{}.figcraft", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    let from_file = load_file(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    // Opening reads the archive from the file, a member at a time: the same file as from bytes.
    let streamed = load_native_archive(std::io::Cursor::new(&bytes), bytes.len() as u64).unwrap().unwrap();
    assert_eq!(from_file, (from_bytes.doc.clone(), from_bytes.issues.clone()));
    assert_eq!(streamed.doc, from_bytes.doc);
    assert_eq!(streamed.issues, from_bytes.issues);
    assert_eq!(streamed.images_past_budget, from_bytes.images_past_budget);
    let ids = |l: &Loaded| (l.versions.iter().map(|v| v.id.clone()).collect::<Vec<_>>(), l.branches.iter().map(|b| b.id.clone()).collect::<Vec<_>>());
    assert_eq!(ids(&streamed), ids(&from_bytes), "the history and branches come along");
}

#[test]
fn other_formats_in_a_zip_are_left_to_the_byte_readers() {
    let zip = |names: &[&str]| zip_files(names.iter().map(|n| (*n, b"{}".as_slice()))).unwrap();
    for other in [zip(&["canvas.fig"]), zip(&["document.json", "meta.json"]), zip(&["images/x"]), b"{\"format\":\"figcraft\"}".to_vec()] {
        assert!(load_native_archive(std::io::Cursor::new(&other), other.len() as u64).is_none());
    }
}

#[test]
fn seekable_reader_keeps_newer_document_error_precedence() {
    let bytes = crate::zip_files([("document.json", br#"{"version":999,"document":["malformed"]}"#.as_slice())]).unwrap();
    let path = std::env::temp_dir().join(format!("figcraft-stream-newer-{}.figcraft", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let result = load_file(&path);
    let _ = std::fs::remove_file(&path);
    assert!(matches!(result, Err(FormatError::Newer(999))));
}
