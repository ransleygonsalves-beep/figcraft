//! A file's pictures are kept apart on the server: clients that fetch get stubs and ask for the
//! bytes, older clients get the whole pictures, and files saved before are moved over on open.

use std::sync::Arc;
use std::time::Duration;

use figcraft_collab::message::{Admin, AdminReply, ClientMsg, Hello, ImageBytes, PROTOCOL, ServerMsg};
use figcraft_collab::{CatchUp, Client, Limits, Replica, Server};
use figcraft_collab_net::{Endpoint, NetLimits, manage};
use figcraft_doc::color::{ImageScaleMode, Paint};
use figcraft_doc::{Document, ImageData, NodeKind};
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::test_util::{Raw, TempDir, config};

/// Bytes standing in for a large photo, and their content hash.
fn photo() -> (Vec<u8>, String) {
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let key = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    (bytes, key)
}

/// A design with one rectangle showing the photo.
fn design() -> (Document, String, Vec<u8>) {
    let (bytes, key) = photo();
    let mut d = Document::new("Photos");
    let page = d.first_page().unwrap();
    let r = d.create(page, NodeKind::Rectangle, "Photo", 0.0, 0.0, 400.0, 300.0).unwrap();
    d.node_mut(r).unwrap().fills = vec![Paint::image(key.clone(), ImageScaleMode::Fill)];
    d.images.insert(key.clone(), ImageData { bytes: Arc::new(bytes.clone()), width: 400, height: 300 });
    d.repair();
    (d, key, bytes)
}

fn open(dir: &std::path::Path) -> Config {
    Config { open_publish: true, operator_contact: "abuse@example.com".into(), ..config(dir) }
}

fn publish(addr: std::net::SocketAddr, doc: Document) -> (String, String) {
    let snapshot = Replica::new(doc).snapshot().unwrap();
    let (_, replies) = manage::hosting(
        &Endpoint::plain(addr.to_string()),
        "",
        "",
        vec![Admin::Publish { name: "Photos".into(), snapshot }],
        &NetLimits::default(),
        Duration::from_secs(10),
    )
    .unwrap();
    let Some(AdminReply::Hosted { file, edit, .. }) = replies.into_iter().next() else { panic!("not hosted") };
    (file.id, edit.token)
}

/// The welcome a client gets, joining with `client_version`.
fn welcome(raw: &mut Raw, file: &str, token: &str, client_version: Option<&str>) -> ServerMsg {
    let ClientMsg::Hello(mut h) = Client::hello(file, token, "Ada", "") else { panic!("not a hello") };
    if let Some(v) = client_version {
        h = Hello { client_version: v.into(), protocol: PROTOCOL, ..h };
    }
    raw.send(&ClientMsg::Hello(h));
    loop {
        match raw.next() {
            m @ ServerMsg::Welcome { .. } => return m,
            ServerMsg::Refused { reason } => panic!("refused: {reason}"),
            _ => {}
        }
    }
}

fn stub_of(w: &ServerMsg, key: &str) -> ImageData {
    let ServerMsg::Welcome { catch_up: CatchUp::Snapshot(s), .. } = w else { panic!("no snapshot") };
    Replica::from_snapshot(s.to_vec()).unwrap().document().images[key].clone()
}

#[test]
fn pictures_are_kept_apart_fetched_by_new_apps_and_whole_for_older_ones() {
    let dir = TempDir::new("pictures");
    let mut server = crate::start(&open(dir.path())).unwrap();
    let addr = server.addr();
    let (doc, key, bytes) = design();
    let (file, token) = publish(addr, doc);
    // On disk: the picture beside the file, and a snapshot without its bytes.
    let folder = dir.path().join("files").join(&file);
    assert_eq!(std::fs::read(folder.join("images").join(&key)).unwrap(), bytes);
    assert!(std::fs::metadata(folder.join("snapshot.bin")).unwrap().len() < bytes.len() as u64 / 2, "the snapshot holds a stub");
    // An app that fetches: a stub, then the bytes when asked.
    let mut new = Raw::connect(addr);
    let w = welcome(&mut new, &file, &token, None);
    assert!(stub_of(&w, &key).is_stub());
    new.send(&ClientMsg::Images { keys: vec![key.clone(), "f".repeat(64)] });
    let got = loop {
        if let ServerMsg::Images(i) = new.next() {
            break i;
        }
    };
    assert_eq!(got, vec![ImageBytes { key: key.clone(), bytes: bytes.clone() }, ImageBytes { key: "f".repeat(64), bytes: Vec::new() }]);
    // An older app: the whole picture in its welcome.
    let mut old = Raw::connect(addr);
    let w = welcome(&mut old, &file, &token, Some("0.20.3 signals hosting comments packed"));
    assert_eq!(stub_of(&w, &key).bytes.as_slice(), bytes.as_slice());
    server.stop();
}

#[test]
fn a_file_saved_with_its_pictures_inside_moves_them_out_when_it_opens() {
    let dir = TempDir::new("pictures-old");
    let (doc, key, bytes) = design();
    let (file, token) = {
        let mut server = crate::start(&open(dir.path())).unwrap();
        let ids = publish(server.addr(), doc.clone());
        server.stop();
        ids
    };
    // As a server before pictures went apart left it: the bytes in the snapshot, no folder.
    let folder = dir.path().join("files").join(&file);
    std::fs::remove_dir_all(folder.join("images")).unwrap();
    let state = Server::new(doc, "", Limits::default()).state().unwrap();
    crate::disk::write_atomic(&folder.join("snapshot.bin"), &crate::disk::encode_snapshot(1, &state).unwrap()).unwrap();
    std::fs::write(folder.join("log.bin"), crate::disk::log_header(1)).unwrap();
    let mut server = crate::start(&open(dir.path())).unwrap();
    let mut new = Raw::connect(server.addr());
    let w = welcome(&mut new, &file, &token, None);
    assert!(stub_of(&w, &key).is_stub(), "opened with the picture apart");
    assert_eq!(std::fs::read(folder.join("images").join(&key)).unwrap(), bytes);
    assert!(std::fs::metadata(folder.join("snapshot.bin")).unwrap().len() < bytes.len() as u64 / 2, "its snapshot was rewritten without the bytes");
    server.stop();
}
