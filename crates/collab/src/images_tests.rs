//! Pictures kept apart: a server keeps stubs and clients fill them with checked bytes.

use std::collections::HashMap;
use std::sync::Arc;

use figcraft_doc::{ImageData, NodeKind};

use crate::image_tests::sha256_hex;
use crate::images::{fill, has_stubs, take_out_of_state};
use crate::message::{CatchUp, ClientMsg, ImageBytes, ServerMsg, image_parts};
use crate::sim_tests::base;
use crate::{Client, Limits, NoRecompute, Outgoing, Replica, Server};

const PICTURE: &[u8] = b"pretend these are the bytes of a large photo";

fn with_picture() -> (figcraft_doc::Document, String) {
    let mut doc = base();
    let key = sha256_hex(PICTURE);
    doc.images.insert(key.clone(), ImageData { bytes: Arc::new(PICTURE.to_vec()), width: 40, height: 30 });
    (doc, key)
}

fn welcome(out: Vec<Outgoing>) -> ServerMsg {
    out.into_iter().find_map(|o| if let Outgoing::To(_, w @ ServerMsg::Welcome { .. }) = o { Some(w) } else { None }).expect("a welcome")
}

fn hello() -> crate::Hello {
    let ClientMsg::Hello(h) = Client::hello("f", "", "Ada", "") else { panic!("not a hello") };
    h
}

/// A server whose saved state had its pictures taken out (into `kept`).
fn apart() -> (Server, String, HashMap<String, Vec<u8>>) {
    let (doc, key) = with_picture();
    let mut state = Server::new(doc, "", Limits::default()).state().unwrap();
    let mut kept = HashMap::new();
    let taken = take_out_of_state(&mut state, &mut |k, img| {
        kept.insert(k.to_string(), img.bytes.as_ref().clone());
        Ok(())
    })
    .unwrap();
    assert_eq!(taken, 1);
    assert!(has_stubs(&state.snapshot), "the snapshot keeps a stub");
    (Server::restore(state, "", Limits::default()).unwrap(), key, kept)
}

#[test]
fn a_session_with_pictures_apart_welcomes_with_stubs_and_the_client_fills_them() {
    let (mut server, key, kept) = apart();
    assert_eq!(kept[&key], PICTURE, "the bytes were kept");
    assert!(server.document().images[&key].is_stub(), "the server holds no bytes");
    let (id, out) = server.join(hello()).unwrap();
    let mut c = Client::join(welcome(out)).unwrap();
    assert_eq!(c.missing_images(), vec![key.clone()]);
    // Bytes that aren't what the key hashes to are ignored.
    assert!(c.fill_images(vec![ImageBytes { key: key.clone(), bytes: b"something else".to_vec() }]).is_empty());
    assert!(c.fill_images(vec![ImageBytes { key: key.clone(), bytes: PICTURE.to_vec() }]) == vec![key.clone()]);
    assert!(c.missing_images().is_empty() && c.document().images[&key].bytes.as_slice() == PICTURE);
    // Filling isn't an edit, and an edit sends no picture.
    let mut d = c.document().clone();
    let page = d.first_page().unwrap();
    d.create(page, NodeKind::Rectangle, "R", 0.0, 0.0, 10.0, 10.0).unwrap();
    let Some(ClientMsg::Changes { changes, base_seq, batch_id }) = c.edit(&d).unwrap() else { panic!("no batch") };
    assert!(!changes.iter().any(crate::Change::is_image), "the batch carries no picture: {changes:?}");
    // The confirmed batch comes back: the picture stays filled.
    for o in server.receive(id, ClientMsg::Changes { base_seq, batch_id, changes }) {
        if let Outgoing::All(m) | Outgoing::To(_, m) = o {
            c.receive(m, &NoRecompute).unwrap();
        }
    }
    assert!(c.document().images[&key].bytes.as_slice() == PICTURE, "kept through later changes");
}

#[test]
fn older_clients_get_the_bytes_put_back_and_lost_ones_are_named() {
    let (mut server, key, kept) = apart();
    let ServerMsg::Welcome { catch_up: CatchUp::Snapshot(mut snapshot), .. } = welcome(server.join(hello()).unwrap().1) else {
        panic!("no snapshot")
    };
    let mut lost = snapshot.clone();
    assert!(fill(&mut snapshot, &mut |k| kept.get(k).map(|b| Arc::new(b.clone()))).unwrap().is_empty());
    let back = Replica::from_snapshot(snapshot.clone()).unwrap();
    assert!(back.document().images[&key].bytes.as_slice() == PICTURE, "an older client reads the whole picture");
    assert_eq!(fill(&mut lost, &mut |_| None).unwrap(), vec![key]);
}

#[test]
fn a_server_answers_from_the_pictures_it_holds_in_parts() {
    let (doc, key) = with_picture();
    let mut server = Server::new(doc, "", Limits::default());
    let (id, _) = server.join(hello()).unwrap();
    let unknown = sha256_hex(b"never added");
    let out = server.receive(id, ClientMsg::Images { keys: vec![key.clone(), unknown.clone()] });
    let got: Vec<ImageBytes> = out.into_iter().flat_map(|o| if let Outgoing::To(_, ServerMsg::Images(i)) = o { i } else { Vec::new() }).collect();
    assert_eq!(got, vec![ImageBytes { key, bytes: PICTURE.to_vec() }, ImageBytes { key: unknown, bytes: Vec::new() }]);
    // Parts stay under the size, a picture larger than it goes alone.
    let big = |n: usize| ImageBytes { key: n.to_string(), bytes: vec![0; n] };
    let parts = image_parts([big(4), big(4), big(10), big(1)], 8);
    assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), vec![2, 1, 1]);
}

#[test]
fn only_a_content_hash_key_may_be_a_stub() {
    let stub = |key: &str| crate::change::Change::Put {
        entry: crate::Entry::Image(key.into()),
        value: crate::Json::from(serde_json::json!({"width": 1, "height": 1})),
    };
    let mut doc = base();
    assert!(crate::docprops::apply(&mut doc, &stub("svg-image-1")).is_err());
    assert!(crate::docprops::apply(&mut doc, &stub(&sha256_hex(PICTURE))).is_ok());
}
