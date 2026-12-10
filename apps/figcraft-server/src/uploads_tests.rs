//! A big file goes on the server in parts: its pictures first (`AccountReq::PutPictures`), then
//! the snapshot with stubs, and the new file shows those pictures.

use std::sync::Arc;

use figcraft_collab::message::{AccountAuth, AccountReply, AccountReq, ImageBytes, Seat};
use figcraft_collab::{Change, Replica};
use figcraft_collab_net::hub::Backend;
use figcraft_doc::color::{ImageScaleMode, Paint};
use figcraft_doc::{Document, ImageData, NodeKind};
use sha2::{Digest, Sha256};

use crate::store::Store;
use crate::test_util::{TempDir, config, ip};

fn picture(seed: u32) -> (String, Vec<u8>) {
    let bytes: Vec<u8> = (0..50_000u32).map(|i| (i.wrapping_mul(seed) % 251) as u8).collect();
    (Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect(), bytes)
}

/// A design showing `pictures`, as a snapshot with stubs for them.
fn stubbed(pictures: &[(String, Vec<u8>)]) -> Vec<Change> {
    let mut d = Document::new("Photos");
    let page = d.first_page().unwrap();
    for (key, bytes) in pictures {
        let r = d.create(page, NodeKind::Rectangle, "Photo", 0.0, 0.0, 40.0, 30.0).unwrap();
        d.node_mut(r).unwrap().fills = vec![Paint::image(key.clone(), ImageScaleMode::Fill)];
        d.images.insert(key.clone(), ImageData { bytes: Arc::new(bytes.clone()), width: 40, height: 30 });
    }
    d.repair();
    let mut snapshot = Replica::new(d).snapshot().unwrap();
    figcraft_collab::images::take_out(&mut snapshot, &mut |_, _| Ok(())).unwrap();
    snapshot
}

fn ask(store: &mut Store, user: (u64, String), req: AccountReq) -> AccountReply {
    Backend::account(store, ip("192.0.2.10"), user.0, &user.1, req, &|_: &str| None).reply
}

fn account(store: &mut Store, seat: Seat, email: &str) -> (u64, String) {
    let (_, code) = store.accounts().create_seat_invite(seat).unwrap();
    let auth = AccountAuth::Invite { code, email: email.into(), name: "Someone".into(), password: "a long password".into() };
    let opened = Backend::open_account(store, ip("192.0.2.10"), auth).unwrap();
    (opened.user, opened.session)
}

#[test]
fn pictures_sent_ahead_go_into_the_file_saved_with_their_stubs() {
    let dir = TempDir::new("uploads");
    let mut store = Store::open(dir.path(), config(dir.path()).store()).unwrap();
    let ada = account(&mut store, Seat::Admin, "ada@example.com");
    let (one, two) = (picture(7), picture(13));
    let put = |pics: &[&(String, Vec<u8>)]| AccountReq::PutPictures {
        pictures: pics.iter().map(|(key, bytes)| ImageBytes { key: key.clone(), bytes: bytes.clone() }).collect(),
    };

    // Only one of the two pictures arrived: the save is refused, not kept with a hole.
    assert_eq!(ask(&mut store, ada.clone(), put(&[&one])), AccountReply::Done);
    let both = stubbed(&[one.clone(), two.clone()]);
    let refused = ask(&mut store, ada.clone(), AccountReq::Publish { name: "Photos".into(), snapshot: both.clone() });
    assert!(matches!(&refused, AccountReply::Failed { reason } if reason.contains("didn't reach")), "{refused:?}");

    // A picture whose bytes aren't what its key names is refused.
    let lying = AccountReq::PutPictures { pictures: vec![ImageBytes { key: one.0.clone(), bytes: two.1.clone() }] };
    assert!(matches!(ask(&mut store, ada.clone(), lying), AccountReply::Failed { .. }));

    // The second part arrives and the save goes through, with both pictures in the file.
    assert_eq!(ask(&mut store, ada.clone(), put(&[&two])), AccountReply::Done);
    let AccountReply::Published { file } = ask(&mut store, ada.clone(), AccountReq::Publish { name: "Photos".into(), snapshot: both }) else {
        panic!("not published")
    };
    for (key, bytes) in [&one, &two] {
        assert_eq!(Backend::image(&mut store, &file, key).as_deref(), Some(bytes), "the file shows {key}");
    }
    assert!(store.uploads_dir_is_empty(ada.0), "the pictures moved into the file");

    // A viewer can't send pictures ahead.
    let vic = account(&mut store, Seat::View, "vic@example.com");
    assert!(matches!(ask(&mut store, vic, put(&[&one])), AccountReply::Failed { .. }));
}

/// The app puts a file whose pictures need more than one part on the server: every picture
/// arrives with it.
#[test]
fn the_app_saves_a_file_whose_pictures_take_several_parts() {
    use figcraft_collab::message::{Admin, AdminReply};
    use figcraft_collab_net::{Endpoint, NetLimits, manage};
    use serde_json::json;
    use std::time::Duration;
    let dir = TempDir::new("uploads-app");
    let mut server = crate::start(&config(dir.path())).unwrap();
    let url = format!("ws://{}/", server.addr());
    let endpoint = Endpoint::plain(server.addr().to_string());
    let made = manage::request(
        &endpoint,
        &crate::test_util::key(dir.path()),
        vec![Admin::CreateInvite { admin: true }],
        &NetLimits::default(),
        Duration::from_secs(5),
    );
    let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
    let mut ada = crate::test_util::session("Ada");
    ada.execute("account.join", &json!({"server": url, "code": code, "email": "ada@example.com", "name": "Ada", "password": "a long password"}))
        .unwrap();
    // Two pictures of 10 MB each: more than one part holds.
    let big = |seed: u8| -> (String, Vec<u8>) {
        let bytes: Vec<u8> = (0..10u32 << 20).map(|i| (i as u8).wrapping_mul(seed) ^ (i >> 9) as u8).collect();
        (Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect(), bytes)
    };
    let pictures = [big(3), big(5)];
    {
        let doc = ada.doc_mut().unwrap();
        let page = doc.first_page().unwrap();
        for (key, bytes) in &pictures {
            let r = doc.create(page, NodeKind::Rectangle, "Photo", 0.0, 0.0, 40.0, 30.0).unwrap();
            doc.node_mut(r).unwrap().fills = vec![Paint::image(key.clone(), ImageScaleMode::Fill)];
            doc.images.insert(key.clone(), ImageData { bytes: Arc::new(bytes.clone()), width: 40, height: 30 });
        }
    }
    let file = ada.execute("account.publish", &json!({"server": url, "name": "Big"})).unwrap()["file"].as_str().unwrap().to_string();
    let data = dir.path().join("files").join(&file).join("images");
    for (key, bytes) in &pictures {
        assert_eq!(std::fs::read(data.join(key)).ok().as_ref(), Some(bytes), "picture {key} is in the file");
    }
    server.stop();
}
