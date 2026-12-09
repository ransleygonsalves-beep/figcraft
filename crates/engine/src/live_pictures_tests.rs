//! A team file's pictures kept apart: the session asks for them, saving waits, and they fill in.

use std::collections::HashMap;
use std::sync::Arc;

use figcraft_collab::message::{ClientMsg, ImageBytes, ServerMsg};
use figcraft_collab::{Client, Limits, Outgoing, Server};
use figcraft_doc::color::{ImageScaleMode, Paint};
use figcraft_doc::{Document, ImageData, NodeKind};
use serde_json::json;

use crate::live::{Event, Role};
use crate::live_tests::{info, push, relay, session};

#[test]
fn a_team_files_pictures_arrive_after_it_opens_and_saving_waits_for_them() {
    let bytes: Vec<u8> = (0..5_000u32).map(|i| (i % 251) as u8).collect();
    let key = figcraft_format::image_hash(&bytes);
    let mut doc = Document::new("Photos");
    let page = doc.first_page().unwrap();
    let r = doc.create(page, NodeKind::Rectangle, "Photo", 0.0, 0.0, 40.0, 30.0).unwrap();
    doc.node_mut(r).unwrap().fills = vec![Paint::image(key.clone(), ImageScaleMode::Fill)];
    doc.images.insert(key.clone(), ImageData { bytes: Arc::new(bytes.clone()), width: 40, height: 30 });
    doc.repair();
    // The server keeps the picture apart.
    let mut state = Server::new(doc, "", Limits::default()).state().unwrap();
    let mut kept = HashMap::new();
    figcraft_collab::images::take_out_of_state(&mut state, &mut |k, img| {
        kept.insert(k.to_string(), img.bytes.clone());
        Ok(())
    })
    .unwrap();
    let mut server = Server::restore(state, "", Limits::default()).unwrap();
    let ClientMsg::Hello(h) = Client::hello("f", "", "Ada", "") else { panic!("no hello") };
    let (ada, outs) = server.join(h).unwrap();
    let w = outs.into_iter().find_map(|o| if let Outgoing::To(_, w @ ServerMsg::Welcome { .. }) = o { Some(w) } else { None }).unwrap();

    let (mut s, script) = session();
    s.execute("collab.join", &json!({"link": "figcraft://join?host=a:1&file=f&token=t"})).unwrap();
    push(&script, vec![Event::Welcome { info: info(Role::Guest, ada), peers: vec![] }, Event::Sync(w)]);
    s.live_poll();
    assert!(s.doc().unwrap().images[&key].is_stub(), "the file opens before its picture");
    assert_eq!(crate::live::pictures_pending(s.doc().unwrap()), 1);
    assert_eq!(s.live_pictures_loading(), 1, "the note says one is on its way");
    assert_eq!(s.live_summary()["picturesLoading"], 1);
    let asked: Vec<ClientMsg> = script.lock().unwrap().msgs.clone();
    assert!(asked.contains(&ClientMsg::Images { keys: vec![key.clone()] }), "it asked for the picture: {asked:?}");
    let e = s.execute("file.saveAs", &json!({"data": true})).unwrap_err().to_string();
    assert!(e.contains("pictures"), "a copy waits for the pictures: {e}");
    // The picture arrives: filled in, and the copy can be saved.
    script.lock().unwrap().msgs.clear();
    push(&script, vec![Event::Sync(ServerMsg::Images(vec![ImageBytes { key: key.clone(), bytes: kept[&key].as_ref().clone() }]))]);
    s.live_poll();
    assert_eq!(s.doc().unwrap().images[&key].bytes.as_slice(), bytes.as_slice());
    assert_eq!(crate::live::pictures_pending(s.doc().unwrap()), 0);
    assert_eq!(s.live_pictures_loading(), 0, "the note goes once it arrived");
    assert!(s.execute("file.saveAs", &json!({"data": true})).is_ok());
    // An edit after it sends no picture back.
    s.execute("shape.ellipse", &json!({"x": 0, "y": 0, "width": 10, "height": 10})).unwrap();
    s.live_sync();
    let sent: Vec<ClientMsg> = script.lock().unwrap().msgs.clone();
    assert!(sent.iter().all(|m| !matches!(m, ClientMsg::Changes { changes, .. } if changes.iter().any(|c| matches!(c, figcraft_collab::Change::Put { entry: figcraft_collab::Entry::Image(_), .. })))));
    relay(&script, &mut server, ada);
    assert!(server.document().images[&key].is_stub(), "the server still holds only the stub");
}

#[test]
fn pictures_kept_on_this_computer_open_with_the_file_and_damaged_ones_are_fetched_again() {
    let bytes: Vec<u8> = (0..3_000u32).map(|i| (i % 241) as u8).collect();
    let key = figcraft_format::image_hash(&bytes);
    let other: Vec<u8> = (0..2_000u32).map(|i| (i % 239) as u8).collect();
    let damaged = figcraft_format::image_hash(&other);
    let dir = std::env::temp_dir().join(format!("figcraft-picture-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    crate::live::picture_cache_write_for_tests(&dir, &[ImageBytes { key: key.clone(), bytes: bytes.clone() }]);
    std::fs::write(dir.join(&damaged), b"not the picture").unwrap();

    let mut doc = Document::new("Photos");
    let page = doc.first_page().unwrap();
    for (k, b) in [(&key, &bytes), (&damaged, &other)] {
        let r = doc.create(page, NodeKind::Rectangle, "Photo", 0.0, 0.0, 40.0, 30.0).unwrap();
        doc.node_mut(r).unwrap().fills = vec![Paint::image(k.clone(), ImageScaleMode::Fill)];
        doc.images.insert(k.clone(), ImageData { bytes: Arc::new(b.clone()), width: 40, height: 30 });
    }
    doc.repair();
    let mut state = Server::new(doc, "", Limits::default()).state().unwrap();
    figcraft_collab::images::take_out_of_state(&mut state, &mut |_, _| Ok(())).unwrap();
    let mut server = Server::restore(state, "", Limits::default()).unwrap();
    let ClientMsg::Hello(h) = Client::hello("f", "", "Ada", "") else { panic!("no hello") };
    let (ada, outs) = server.join(h).unwrap();
    let w = outs.into_iter().find_map(|o| if let Outgoing::To(_, w @ ServerMsg::Welcome { .. }) = o { Some(w) } else { None }).unwrap();

    let (mut s, script) = session();
    s.live.set_picture_cache(dir.clone());
    s.execute("collab.join", &json!({"link": "figcraft://join?host=a:1&file=f&token=t"})).unwrap();
    push(&script, vec![Event::Welcome { info: info(Role::Guest, ada), peers: vec![] }, Event::Sync(w)]);
    s.live_poll();
    assert_eq!(s.doc().unwrap().images[&key].bytes.as_slice(), bytes.as_slice(), "the kept picture opens with the file");
    assert!(s.doc().unwrap().images[&damaged].is_stub(), "a damaged copy isn't shown");
    let asked: Vec<ClientMsg> = script.lock().unwrap().msgs.clone();
    assert!(asked.contains(&ClientMsg::Images { keys: vec![damaged.clone()] }), "only the damaged one is asked for: {asked:?}");
    // It arrives and is kept for next time.
    push(&script, vec![Event::Sync(ServerMsg::Images(vec![ImageBytes { key: damaged.clone(), bytes: other.clone() }]))]);
    s.live_poll();
    assert_eq!(std::fs::read(dir.join(&damaged)).unwrap(), other);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_page_in_front_asks_for_its_pictures_first() {
    let mut doc = Document::new("Pages");
    let first = doc.first_page().unwrap();
    let second = doc.add_page("Second");
    let mut keys = Vec::new();
    for (i, page) in [first, second].into_iter().enumerate() {
        let b = vec![i as u8; 100];
        let key = figcraft_format::image_hash(&b);
        let r = doc.create(page, NodeKind::Rectangle, "Photo", 0.0, 0.0, 10.0, 10.0).unwrap();
        doc.node_mut(r).unwrap().fills = vec![Paint::image(key.clone(), ImageScaleMode::Fill)];
        keys.push(key);
    }
    let missing = keys.clone();
    assert_eq!(crate::live::page_first(&doc, Some(second), missing.clone())[0], keys[1]);
    assert_eq!(crate::live::page_first(&doc, Some(first), missing)[0], keys[0]);
}
