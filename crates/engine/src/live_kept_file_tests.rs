//! A team file kept on this computer opens from it at once and catches up with only what changed.

use figcraft_collab::message::{CatchUp, ClientMsg, ServerMsg};
use figcraft_collab::{Client, Limits, NoRecompute, Outgoing, Server};
use figcraft_doc::{Document, NodeKind};
use serde_json::json;

use crate::live::{Event, Role};
use crate::live_tests::{info, push, relay, session};

const SERVER: &str = "wss://team.example.com/";

fn welcome(out: Vec<Outgoing>) -> ServerMsg {
    out.into_iter().find_map(|o| if let Outgoing::To(_, w @ ServerMsg::Welcome { .. }) = o { Some(w) } else { None }).expect("a welcome")
}

fn names(doc: &Document) -> Vec<String> {
    let mut n: Vec<String> = doc.nodes().map(|n| n.name.clone()).filter(|n| n.starts_with("Shape")).collect();
    n.sort();
    n
}

#[test]
fn a_kept_team_file_opens_at_once_and_catches_up_with_only_what_changed() {
    let dir = std::env::temp_dir().join(format!("figcraft-kept-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut s, script) = session();
    s.live.set_file_cache(dir.clone());
    s.prefs.accounts.push(crate::accounts::SignedIn {
        server: SERVER.into(),
        token: "t".into(),
        id: 1,
        email: "ada@example.com".into(),
        name: "Ada".into(),
        admin: false,
    });
    let mut doc = Document::new("Team file");
    doc.repair();
    let mut server = Server::new(doc, "", Limits::default());
    // The first open: the whole file comes from the server.
    s.execute("account.open", &json!({"server": SERVER, "file": "f1"})).unwrap();
    assert!(script.lock().unwrap().resumed.is_none(), "nothing kept yet");
    let ClientMsg::Hello(h) = Client::hello("f1", "", "Ada", "") else { panic!("a hello") };
    let (ada, out) = server.join(h).unwrap();
    push(&script, vec![Event::Welcome { info: info(Role::Guest, ada), peers: vec![] }, Event::Sync(welcome(out))]);
    s.live_poll();
    s.execute("shape.rectangle", &json!({"x": 0, "y": 0, "width": 10, "height": 10, "name": "Shape A"})).unwrap();
    s.live_sync();
    let back = relay(&script, &mut server, ada);
    push(&script, back);
    s.live_poll();
    // Leaving keeps the file on this computer.
    s.execute("collab.leave", &json!({})).unwrap();
    server.leave(ada);
    assert!(std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0) == 1, "one team file kept");
    // Someone else works on it meanwhile.
    let ClientMsg::Hello(h) = Client::hello("f1", "", "Bo", "") else { panic!("a hello") };
    let (bo, out) = server.join(h).unwrap();
    let mut b = Client::join(welcome(out)).unwrap();
    let mut d = b.document().clone();
    let page = d.first_page().unwrap();
    d.create(page, NodeKind::Rectangle, "Shape B", 20.0, 0.0, 10.0, 10.0).unwrap();
    let batch = b.edit(&d).unwrap().expect("a batch");
    for o in server.receive(bo, batch) {
        if let Outgoing::To(_, m) | Outgoing::All(m) = o {
            let _ = b.receive(m, &NoRecompute);
        }
    }
    server.leave(bo);
    // Opening it again shows the kept copy before the server answers, and resumes as Ada.
    let before = s.docs.len();
    s.execute("account.open", &json!({"server": SERVER, "file": "f1"})).unwrap();
    assert_eq!(s.docs.len(), before + 1, "its tab opens at once");
    assert_eq!(names(s.doc().unwrap()), ["Shape A"], "from this computer's copy");
    let resume = script.lock().unwrap().resumed.expect("resumes as the participant it was");
    assert_eq!(resume.client_id, ada);
    let ClientMsg::Hello(h) = Client::hello("f1", "", "Ada", "") else { panic!("a hello") };
    let (again, out) = server.join(figcraft_collab::Hello { resume: Some(resume), ..h }).unwrap();
    assert_eq!(again, ada);
    let w = welcome(out);
    assert!(matches!(&w, ServerMsg::Welcome { catch_up: CatchUp::Delta(d), .. } if d.len() == 1), "only Bo's change comes");
    push(&script, vec![Event::Welcome { info: info(Role::Guest, ada), peers: vec![] }, Event::Sync(w)]);
    s.live_poll();
    assert_eq!(names(s.doc().unwrap()), ["Shape A", "Shape B"], "caught up");
    // And it goes on as usual: an edit reaches the server.
    s.execute("shape.rectangle", &json!({"x": 40, "y": 0, "width": 10, "height": 10, "name": "Shape C"})).unwrap();
    s.live_sync();
    relay(&script, &mut server, ada);
    assert_eq!(names(server.document()), ["Shape A", "Shape B", "Shape C"]);
    let _ = std::fs::remove_dir_all(&dir);
}
