//! A team file whose pictures are still arriving says so over the canvas until they are in.

use std::sync::Arc;

use figcraft_engine::doc::ImageData;
use figcraft_engine::doc::color::{ImageScaleMode, Paint};
use figcraft_engine::figcraft_collab::message::{ClientMsg, ImageBytes, ServerMsg};
use figcraft_engine::figcraft_collab::{Client, Limits, Outgoing, Server};
use figcraft_engine::live::{Access, Event as LiveEvent, Role, SessionInfo};
use serde_json::json;

use crate::live_tests::{Harness, has_text};

#[test]
fn the_canvas_says_how_many_pictures_are_still_loading_until_they_arrive() {
    let (mut h, rect) = Harness::new();
    let bytes: Vec<u8> = (0..4_000u32).map(|i| (i % 233) as u8).collect();
    let key = figcraft_format::image_hash(&bytes);
    let mut doc = h.app.session.doc().unwrap().clone();
    doc.node_mut(rect).unwrap().fills = vec![Paint::image(key.clone(), ImageScaleMode::Fill)];
    doc.images.insert(key.clone(), ImageData { bytes: Arc::new(bytes.clone()), width: 20, height: 20 });
    let mut state = Server::new(doc, "", Limits::default()).state().unwrap();
    figcraft_engine::figcraft_collab::images::take_out_of_state(&mut state, &mut |_, _| Ok(())).unwrap();
    let mut server = Server::restore(state, "", Limits::default()).unwrap();
    let ClientMsg::Hello(me) = Client::hello("f", "", "Ada", "") else { panic!("no hello") };
    let (id, outs) = server.join_as(me, Access::Edit).unwrap();
    let w = outs.into_iter().find_map(|o| if let Outgoing::To(_, w @ ServerMsg::Welcome { .. }) = o { Some(w) } else { None }).unwrap();
    h.app.session.execute("collab.join", &json!({"link": "figcraft://join?host=127.0.0.1:47900&file=f&token=AbCdEfGhIjKlMnOpQrStUv"})).unwrap();
    let info = SessionInfo {
        role: Role::Guest,
        me: id,
        name: "Ada".into(),
        color: "#14AE5C".into(),
        file_name: String::new(),
        pages: vec![],
        link: String::new(),
        url: String::new(),
        address: "127.0.0.1:47900".into(),
        network: false,
        access: Access::Edit,
        view: None,
    };
    h.send(vec![LiveEvent::Welcome { info, peers: vec![] }, LiveEvent::Sync(w)]);
    // The welcome, then the note's first (measuring) frame, then it shows.
    let shapes = h.frames(3);
    assert!(has_text(&shapes, "Loading pictures… 1 left"), "the note shows while the picture is on its way");
    h.send(vec![LiveEvent::Sync(ServerMsg::Images(vec![ImageBytes { key, bytes }]))]);
    let shapes = h.frames(3);
    assert!(!has_text(&shapes, "Loading pictures"), "and goes once it arrived");
}
