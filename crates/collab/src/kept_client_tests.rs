//! A client kept between runs comes back as itself and gets only what it missed.

use std::sync::Arc;

use figcraft_doc::{ImageData, NodeKind};

use crate::image_tests::sha256_hex;
use crate::message::{CatchUp, ClientMsg, ServerMsg};
use crate::sim_tests::base;
use crate::{Client, KeptClient, Limits, NoRecompute, Outgoing, Server};

fn hello(name: &str) -> crate::Hello {
    let ClientMsg::Hello(h) = Client::hello("f", "", name, "") else { panic!("not a hello") };
    h
}

fn welcome(out: Vec<Outgoing>) -> ServerMsg {
    out.into_iter().find_map(|o| if let Outgoing::To(_, w @ ServerMsg::Welcome { .. }) = o { Some(w) } else { None }).expect("a welcome")
}

/// `client` makes a rectangle and the server takes it; the server's answers are applied.
fn draw(client: &mut Client, id: u32, server: &mut Server, name: &str) {
    let mut doc = client.document().clone();
    let page = doc.first_page().unwrap();
    doc.create(page, NodeKind::Rectangle, name, 0.0, 0.0, 10.0, 10.0).unwrap();
    let msg = client.edit(&doc).unwrap().expect("a batch");
    for o in server.receive(id, msg) {
        if let Outgoing::To(to, m) | Outgoing::Others(to, m) = &o
            && *to == id
        {
            client.receive(m.clone(), &NoRecompute).unwrap();
        }
        if let Outgoing::All(m) = o {
            client.receive(m, &NoRecompute).unwrap();
        }
    }
}

#[test]
fn a_kept_client_comes_back_as_itself_and_gets_only_what_changed() {
    let bytes = b"a photo's bytes".to_vec();
    let key = sha256_hex(&bytes);
    let mut doc = base();
    doc.images.insert(key.clone(), ImageData { bytes: Arc::new(bytes), width: 4, height: 3 });
    let mut server = Server::new(doc, "", Limits::default());
    let (ada, out) = server.join(hello("Ada")).unwrap();
    let mut a = Client::join(welcome(out)).unwrap();
    draw(&mut a, ada, &mut server, "Ada's");
    // Ada closes the app: what she keeps has the picture as a stub (it is in the picture cache).
    let kept: KeptClient = a.kept().unwrap().expect("nothing waits");
    let encoded = crate::message::encode(&kept).unwrap();
    assert!(!encoded.windows(b"a photo".len()).any(|w| w == b"a photo"), "the picture's bytes aren't kept with the design");
    server.leave(ada);
    // Someone else works meanwhile.
    let (bo, out) = server.join(hello("Bo")).unwrap();
    let mut b = Client::join(welcome(out)).unwrap();
    draw(&mut b, bo, &mut server, "Bo's");
    // Ada opens the file again from what she kept: only Bo's change comes.
    let kept: KeptClient = crate::message::decode(&encoded, encoded.len()).unwrap();
    let mut back = Client::from_kept(kept).unwrap();
    let ClientMsg::Hello(h) = back.reconnect(hello("Ada")) else { panic!("a hello") };
    let (again, out) = server.join(h).unwrap();
    assert_eq!(again, ada, "the same participant");
    let w = welcome(out);
    assert!(matches!(&w, ServerMsg::Welcome { catch_up: CatchUp::Delta(d), .. } if d.len() == 1), "only what changed: {w:?}");
    back.receive(w, &NoRecompute).unwrap();
    let names = |c: &Client| c.document().nodes().map(|n| n.name.clone()).filter(|n| n.ends_with("'s")).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names(&back), names(&b), "the same document as everyone else");
    // A batch waiting for the server isn't kept (the recovery copy has it).
    let mut doc = back.document().clone();
    let page = doc.first_page().unwrap();
    doc.create(page, NodeKind::Rectangle, "unsent", 0.0, 0.0, 5.0, 5.0).unwrap();
    back.edit(&doc).unwrap();
    assert!(back.kept().unwrap().is_none());
}
