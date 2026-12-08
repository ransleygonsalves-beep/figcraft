//! Team mode's files on the team's server: a new file goes there and its local draft closes once
//! the server's copy is open (one tab, live), a refusal or a draft changed meanwhile keeps the
//! draft, Save keeps a version on the server (no download) or puts a draft there, closing a live
//! file there asks nothing (its edits are there) and Save on closing a draft sends it, and the Share
//! popover shares by email with no join codes. Without team mode, New and Save are as before.

use std::sync::{Arc, Mutex};

use egui::{Event, Modifiers, PointerButton, Pos2, Shape};
use figcraft_engine::Session;
use figcraft_engine::accounts::{account_file, use_token};
use figcraft_engine::figcraft_collab::message::{AccountAuth, AccountReply, AccountReq, AccountUser, ClientMsg, Member, RecentFile, ServerMsg};
use figcraft_engine::figcraft_collab::{Client, Limits, Outgoing, Server};
use figcraft_engine::live::{Access, Event as LiveEvent, HostOptions, LiveLink, Presence, Role, SessionInfo, Status};
use serde_json::json;

use crate::layers_drag_tests::Ui;
use crate::live_tests::{flat, has_text, text_center};
use crate::sign_in::{Team, enter};
use crate::variables_export_ui_tests::{Browser, Downloads};

const SERVER: &str = "wss://figcraft.example.com/";

/// The team's server as the link reaches it: what it was asked, the session the last join
/// started, the events for it, and a reason to refuse everything.
#[derive(Default)]
struct Script {
    asked: Vec<AccountReq>,
    session: u64,
    events: Vec<LiveEvent>,
    refuse: Option<String>,
    /// What the app sent into the live session (edits), for [`confirm`].
    sent: Vec<ClientMsg>,
    /// A server from before Recents: it can't read their request.
    old: bool,
}

type Shared = Arc<Mutex<Script>>;

/// A link that answers account requests at once (no background thread) and joins whatever it
/// is asked to.
struct TeamServer(Shared);

impl LiveLink for TeamServer {
    fn host(&mut self, _: u64, _: HostOptions) -> Result<SessionInfo, String> {
        Err("not in this test".into())
    }
    fn join(&mut self, session: u64, _: &str, _: &str) -> Result<(), String> {
        self.0.lock().unwrap().session = session;
        Ok(())
    }
    fn account(&mut self, _: &str, _: AccountAuth, reqs: Vec<AccountReq>) -> Result<(AccountReply, Vec<AccountReply>), String> {
        let mut script = self.0.lock().unwrap();
        if let Some(why) = script.refuse.clone() {
            return Err(why);
        }
        if script.old && reqs.iter().any(|r| matches!(r, AccountReq::Recent { .. })) {
            return Err("the server refused: couldn't read the request".into());
        }
        let replies = reqs.iter().map(reply).collect();
        script.asked.extend(reqs);
        let user = AccountUser { id: 1, email: "ada@example.com".into(), name: "Ada".into(), admin: false, disabled: false };
        Ok((AccountReply::SignedIn { token: "a-session".into(), user }, replies))
    }
    fn leave(&mut self, _: u64) {}
    fn presence(&mut self, _: u64, _: &Presence) {}
    fn send(&mut self, _: u64, msg: ClientMsg) {
        self.0.lock().unwrap().sent.push(msg);
    }
    fn poll(&mut self) -> Vec<(u64, LiveEvent)> {
        let mut script = self.0.lock().unwrap();
        let session = script.session;
        std::mem::take(&mut script.events).into_iter().map(|e| (session, e)).collect()
    }
}

fn reply(req: &AccountReq) -> AccountReply {
    match req {
        AccountReq::Publish { .. } => AccountReply::Published { file: "f1".into() },
        AccountReq::SaveVersion { .. } => AccountReply::Versions(vec![]),
        AccountReq::Files => AccountReply::Files(vec![]),
        // Opened five minutes ago.
        AccountReq::Recent { .. } => AccountReply::Recent(vec![RecentFile {
            file: "f1".into(),
            name: "Test-Share".into(),
            access: Access::Edit,
            owner: false,
            updated: 0,
            opened: i64::try_from(figcraft_engine::cmd::comment::now_secs()).unwrap_or(i64::MAX) - 300,
        }]),
        AccountReq::Members { .. } => {
            AccountReply::Members(vec![Member { user: 1, email: "ada@example.com".into(), name: "Ada".into(), access: Access::Edit, owner: true }])
        }
        _ => AccountReply::Done,
    }
}

/// The browser build signed in to the team's server, in team mode or (`team` false) not: no files
/// yet, Save downloads (into the returned list).
fn browser(team: bool) -> (Ui, Shared, Downloads) {
    let mut u = Ui::new(Session::empty());
    let script = Shared::default();
    u.app.session.live.install(Box::new(TeamServer(script.clone())));
    let got = Downloads::default();
    u.app.services = Box::new(Browser { got: got.clone(), deliver: true });
    if team {
        enter(&mut u.app, Team { server: SERVER.into(), brand_name: None, logo_url: None });
    }
    use_token(&mut u.app.session.prefs, SERVER, "a-session");
    u.frame(vec![]);
    (u, script, got)
}

/// How many requests the server got that `is` picks.
fn asked(script: &Shared, is: impl Fn(&AccountReq) -> bool) -> usize {
    script.lock().unwrap().asked.iter().filter(|r| is(r)).count()
}

fn publishes(r: &AccountReq) -> bool {
    matches!(r, AccountReq::Publish { .. })
}

fn texts_now(u: &mut Ui) -> Vec<Shape> {
    flat(&u.frame_output(vec![]).shapes)
}

fn click(u: &mut Ui, p: Pos2) {
    for pressed in [true, false] {
        u.frame(vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
    }
    u.frame(vec![]);
}

fn toast(u: &Ui) -> String {
    u.app.ui.toast.as_ref().map(|t| t.0.clone()).unwrap_or_default()
}

/// The server's copy of the file asked for last opens: its welcome, with the design in the tab in
/// front (as it was sent).
fn arrives(u: &mut Ui, script: &Shared) {
    opens(u, script);
}

/// [`arrives`], keeping the server's side of the session (and the app's id in it) for [`confirm`].
fn opens(u: &mut Ui, script: &Shared) -> (Server, u32) {
    let mut server = Server::new(u.app.session.doc().unwrap().clone(), "", Limits::default());
    let ClientMsg::Hello(me) = Client::hello("f", "", "Ada", "") else { panic!("no hello") };
    let (id, outs) = server.join_as(me, Access::Edit).unwrap();
    let w = outs.into_iter().find_map(|o| if let Outgoing::To(_, w @ ServerMsg::Welcome { .. }) = o { Some(w) } else { None }).unwrap();
    let info = SessionInfo {
        role: Role::Guest,
        me: id,
        name: "Ada".into(),
        color: "#14AE5C".into(),
        file_name: String::new(),
        pages: vec![],
        link: String::new(),
        url: String::new(),
        address: "figcraft.example.com".into(),
        network: false,
        access: Access::Edit,
        view: None,
    };
    script.lock().unwrap().events.extend([LiveEvent::Welcome { info, peers: vec![] }, LiveEvent::Sync(w)]);
    for _ in 0..3 {
        u.frame(vec![]);
    }
    (server, id)
}

/// The server takes in what the app sent and confirms it.
fn confirm(u: &mut Ui, script: &Shared, server: &mut Server, id: u32) {
    let sent = std::mem::take(&mut script.lock().unwrap().sent);
    let back: Vec<LiveEvent> = sent
        .into_iter()
        .flat_map(|m| server.receive(id, m))
        .filter_map(|o| match o {
            Outgoing::To(to, m) if to == id => Some(LiveEvent::Sync(m)),
            Outgoing::All(m) => Some(LiveEvent::Sync(m)),
            _ => None,
        })
        .collect();
    script.lock().unwrap().events.extend(back);
    for _ in 0..3 {
        u.frame(vec![]);
    }
}

/// A new file from the File menu, on the team's server and open there.
fn on_server(u: &mut Ui, script: &Shared) {
    crate::menus::invoke(&mut u.app, "file.new");
    u.app.ui.home = false;
    arrives(u, script);
    assert_eq!(account_file(u.app.session.live()).map(|(_, f)| f).as_deref(), Some("f1"));
}

#[test]
fn a_new_file_goes_to_the_teams_server_and_one_live_tab_is_left() {
    let (mut u, script, _) = browser(true);
    crate::menus::invoke(&mut u.app, "file.new");
    u.app.ui.home = false;
    assert_eq!(asked(&script, publishes), 1, "the new file is sent at once");
    assert_eq!(u.app.session.docs.len(), 1, "the draft stays until the server's copy is open");
    u.frame(vec![]); // a new overlay is measured on its first frame and shown from the next
    assert!(has_text(&texts_now(&mut u), "Creating on your team's server…"), "it says so meanwhile");
    arrives(&mut u, &script);
    assert_eq!(u.app.session.docs.len(), 1, "the draft closed: one tab");
    let live = u.app.session.live();
    assert!(live.syncing() && live.doc_uid == u.app.session.ds().ok().map(|d| d.uid), "the tab left is the server's copy, live");
    assert_eq!(account_file(live).map(|(_, f)| f).as_deref(), Some("f1"));
    assert!(u.app.ui.team.creating.is_empty());
    assert_eq!(toast(&u), "Created Untitled on your team's server");
    assert!(!has_text(&texts_now(&mut u), "Creating on your team's server…"));
}

#[test]
fn a_refusal_keeps_the_draft_and_says_why() {
    let (mut u, script, _) = browser(true);
    script.lock().unwrap().refuse = Some("the server can't be reached".into());
    crate::menus::invoke(&mut u.app, "file.new");
    u.frame(vec![]);
    assert_eq!(u.app.session.docs.len(), 1, "the draft is kept");
    assert_eq!(u.app.session.live().status, Status::Off);
    assert!(u.app.ui.team.creating.is_empty());
    assert!(toast(&u).contains("the server can't be reached"), "{}", toast(&u));
    assert!(u.app.ui.last_error.as_deref().is_some_and(|e| e.contains("save to try again")));
}

#[test]
fn edits_wait_while_a_draft_is_on_its_way_and_its_tab_becomes_the_servers_file() {
    let (mut u, script, _) = browser(true);
    crate::menus::invoke(&mut u.app, "file.new");
    u.app.ui.home = false;
    let uid = u.app.session.ds().unwrap().uid;
    // While it is on its way, the tab says why it can't be edited: nothing drawn is lost.
    let Err(e) = u.app.session.execute("shape.rectangle", &json!({"x": 0, "y": 0, "width": 10, "height": 10})) else {
        panic!("an edit went into a file on its way")
    };
    assert!(e.to_string().contains("being published"), "{e}");
    arrives(&mut u, &script);
    assert_eq!(u.app.session.docs.len(), 1, "one tab");
    assert_eq!(u.app.session.ds().unwrap().uid, uid, "the draft's own tab is the server's file now");
    assert_eq!(u.app.session.live().doc_uid, Some(uid));
    u.app.run("shape.rectangle", json!({"x": 0, "y": 0, "width": 10, "height": 10})).expect("editable once it is there");
}

#[test]
fn save_keeps_a_version_on_the_server_instead_of_a_download() {
    let (mut u, script, got) = browser(true);
    on_server(&mut u, &script);
    u.app.run("shape.rectangle", json!({"x": 0, "y": 0, "width": 10, "height": 10})).expect("an edit in the server's copy");
    assert!(u.app.session.ds().unwrap().is_dirty());
    crate::menus::invoke(&mut u.app, "file.save");
    let saved = |r: &AccountReq| matches!(r, AccountReq::SaveVersion { file, name, .. } if file == "f1" && name.starts_with("Saved "));
    assert_eq!(asked(&script, saved), 1, "a named version of the file on the server");
    assert!(got.lock().unwrap().is_empty(), "no download");
    assert_eq!(toast(&u), "Saved to your team's server");
    assert!(!u.app.session.ds().unwrap().is_dirty(), "nothing is left unsaved");
}

#[test]
fn save_puts_a_local_draft_on_the_teams_server() {
    let (mut u, script, got) = browser(true);
    // A draft made some other way (an agent, or before the file was sent).
    u.app.run("file.new", json!({}));
    u.app.ui.home = false;
    assert_eq!(asked(&script, publishes), 0);
    crate::menus::invoke(&mut u.app, "file.save");
    assert_eq!(asked(&script, publishes), 1);
    assert!(got.lock().unwrap().is_empty(), "no download");
    crate::menus::invoke(&mut u.app, "file.save");
    assert_eq!(asked(&script, publishes), 1, "not sent twice while it is on its way");
    arrives(&mut u, &script);
    assert_eq!(u.app.session.docs.len(), 1);
}

#[test]
fn the_share_popover_shares_by_email_and_offers_no_join_codes() {
    let (mut u, script, _) = browser(true);
    // A draft: only the way to the team's server.
    u.app.run("file.new", json!({}));
    u.app.ui.home = false;
    let s = texts_now(&mut u);
    click(&mut u, text_center(&s, "Share"));
    let s = texts_now(&mut u);
    assert!(has_text(&s, "Publish to your team's server"));
    for code in ["Start sharing", "Join with a code", "Or share it with a code, without accounts:", "Local network", "Your name"] {
        assert!(!has_text(&s, code), "no {code:?} in team mode");
    }
    click(&mut u, text_center(&s, "Publish to your team's server"));
    assert_eq!(asked(&script, publishes), 1);
    arrives(&mut u, &script);
    // On the server: shared by email, with who has access.
    let s = texts_now(&mut u);
    if !has_text(&s, "Share by email") {
        click(&mut u, text_center(&s, "Share"));
    }
    let s = texts_now(&mut u);
    assert!(has_text(&s, "Share by email"));
    assert!(has_text(&s, "Ada (ada@example.com)") && has_text(&s, "Owner"), "who has access, from the server");
    assert!(asked(&script, |r| matches!(r, AccountReq::Members { file } if file == "f1")) >= 1);
    for code in ["Start sharing", "Join with a code", "Leave session"] {
        assert!(!has_text(&s, code), "no {code:?} in team mode");
    }
    u.app.ui.team.share.email = "grace@example.com".into();
    let s = texts_now(&mut u);
    click(&mut u, text_center(&s, "Add"));
    let shared = |r: &AccountReq| matches!(r, AccountReq::SetMember { file, email, access: Some(Access::Edit) } if file == "f1" && email == "grace@example.com");
    assert_eq!(asked(&script, shared), 1);
    assert_eq!(toast(&u), "Shared with grace@example.com");
    assert!(u.app.ui.team.share.email.is_empty(), "the field is ready for the next one");
}

#[test]
fn closing_a_live_file_on_the_server_asks_nothing_and_downloads_nothing() {
    let (mut u, script, got) = browser(true);
    crate::menus::invoke(&mut u.app, "file.new");
    u.app.ui.home = false;
    let (mut server, id) = opens(&mut u, &script);
    u.app.run("shape.rectangle", json!({"x": 0, "y": 0, "width": 10, "height": 10})).expect("an edit in the server's copy");
    u.frame(vec![]);
    let uid = u.app.session.ds().unwrap().uid;
    assert!(!crate::team::on_server(&u.app, uid), "an edit the server hasn't confirmed yet");
    let front = u.app.session.active;
    crate::windows::ask_close_tab(&mut u.app, front);
    assert_eq!(u.app.ui.close_tab, Some(crate::windows::TabClose::Ask(uid)), "so closing asks");
    u.app.ui.close_tab = None;
    confirm(&mut u, &script, &mut server, id);
    assert!(u.app.session.ds().unwrap().is_dirty(), "no version kept since the edit");
    assert!(crate::team::on_server(&u.app, uid), "every edit is on the server");
    let front = u.app.session.active;
    crate::windows::ask_close_tab(&mut u.app, front);
    u.frame(vec![]);
    assert_eq!(u.app.ui.close_tab, None, "no unsaved-changes question");
    assert!(u.app.session.docs.is_empty(), "the tab closed");
    assert!(got.lock().unwrap().is_empty(), "no download");
}

#[test]
fn save_when_closing_a_draft_puts_it_on_the_teams_server_instead_of_a_download() {
    let (mut u, script, got) = browser(true);
    // A draft made some other way (an agent, or before the file was sent), with an edit.
    u.app.run("file.new", json!({}));
    u.app.ui.home = false;
    u.app.run("shape.rectangle", json!({"x": 0, "y": 0, "width": 10, "height": 10})).expect("an edit in the draft");
    let uid = u.app.session.ds().unwrap().uid;
    let front = u.app.session.active;
    crate::windows::ask_close_tab(&mut u.app, front);
    assert_eq!(u.app.ui.close_tab, Some(crate::windows::TabClose::Ask(uid)), "a draft's edits would be lost: it asks");
    // Save was answered.
    u.app.ui.close_tab = Some(crate::windows::TabClose::Save(uid));
    u.frame(vec![]);
    assert_eq!(asked(&script, publishes), 1, "the draft goes to the server");
    assert!(got.lock().unwrap().is_empty(), "no download");
    assert!(u.app.pending_dialog.is_none(), "no Save as");
    arrives(&mut u, &script);
    assert_eq!(u.app.session.docs.len(), 1, "the draft closed once the server's copy was open");
    assert_eq!(account_file(u.app.session.live()).map(|(_, f)| f).as_deref(), Some("f1"));
}

#[test]
fn without_team_mode_new_and_save_are_as_before() {
    // Signed in to the same server, but the page isn't a team's: nothing goes there by itself.
    let (mut u, script, got) = browser(false);
    crate::menus::invoke(&mut u.app, "file.new");
    u.app.ui.home = false;
    u.frame(vec![]);
    assert_eq!(asked(&script, publishes), 0);
    assert_eq!(u.app.session.live().status, Status::Off);
    crate::menus::invoke(&mut u.app, "file.save");
    assert_eq!(got.lock().unwrap().len(), 1, "Save downloads the file");
    // Home asked for your seat and teams while it showed; the file itself went nowhere.
    assert_eq!(asked(&script, |r| !matches!(r, AccountReq::Org)), 0, "nothing else was asked of the server");
    let s = texts_now(&mut u);
    click(&mut u, text_center(&s, "Share"));
    let s = texts_now(&mut u);
    assert!(has_text(&s, "Or share it with a code, without accounts:"), "join codes as before");
    assert!(!has_text(&s, "Share by email"));
}

#[test]
fn the_file_panel_names_where_the_file_is_and_says_drafts_only_for_a_draft() {
    let (mut u, _, _) = browser(false);
    u.app.run("file.new", json!({}));
    u.app.ui.home = false;
    assert!(has_text(&texts_now(&mut u), "Drafts"), "a file only in this tab is a draft");
    let (mut u, script, _) = browser(true);
    on_server(&mut u, &script);
    let s = texts_now(&mut u);
    assert!(!has_text(&s, "Drafts"), "a file on the team's server isn't a draft");
    assert!(has_text(&s, "figcraft.example.com"), "it names the server it is on");
    // A page that names the team's workspace: that name.
    u.app.ui.sign_in.team.as_mut().unwrap().brand_name = Some("Example design workspace".into());
    assert!(has_text(&texts_now(&mut u), "Example design workspace"));
}

#[test]
fn the_team_section_in_team_mode_has_no_hint_about_sharing_from_this_computer() {
    let (mut u, _, _) = browser(true);
    u.app.ui.home = true;
    u.app.ui.home_view.section = crate::home::Section::Shared;
    u.frame(vec![]);
    let s = texts_now(&mut u);
    assert!(has_text(&s, "Team files"), "the section shows");
    assert!(!has_text(&s, "Nothing online yet. Use Share on a file to put it online and it is listed here."));
}

#[test]
fn a_servers_refusal_shows_its_reason_without_the_network_layers_prefix() {
    let (mut u, script, _) = browser(true);
    script.lock().unwrap().refuse = Some("the server refused: this server takes no new files".into());
    crate::menus::invoke(&mut u.app, "file.new");
    u.frame(vec![]);
    assert_eq!(toast(&u), "Couldn't put Untitled on your team's server: this server takes no new files. It stays open here: save to try again.");
}

/// Home ▸ Recents shown in team mode.
fn recents_now(u: &mut Ui) -> Vec<Shape> {
    u.app.ui.home = true;
    u.app.ui.home_view.section = crate::home::Section::Recents;
    for _ in 0..3 {
        u.frame(vec![]);
    }
    texts_now(u)
}

fn asks_recents(r: &AccountReq) -> bool {
    matches!(r, AccountReq::Recent { .. })
}

#[test]
fn team_recents_show_with_the_other_recent_files_and_open_under_your_account() {
    let (mut u, script, _) = browser(true);
    let s = recents_now(&mut u);
    assert!(has_text(&s, "Recent files"));
    assert!(has_text(&s, "Test-Share"), "the file you opened on the server");
    assert!(!has_text(&s, "Join with a code") && !has_text(&s, "Start from a template"));
    assert_eq!(asked(&script, asks_recents), 1, "asked once while Home shows");
    // A click selects its card, Enter opens the file under your account, as Team's cards do.
    click(&mut u, text_center(&s, "Test-Share"));
    for pressed in [true, false] {
        u.frame(vec![Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
    }
    assert!(u.app.ui.live.home_join.is_some(), "its join started");
    // Coming back to Recents (from another section, or to Home) asks again.
    u.app.ui.home_view.section = crate::home::Section::Shared;
    u.frame(vec![]);
    recents_now(&mut u);
    assert_eq!(asked(&script, asks_recents), 2);
}

#[test]
fn a_server_that_cant_list_recents_shows_no_error() {
    let (mut u, script, _) = browser(true);
    script.lock().unwrap().old = true;
    // Asked again of the older server (the first frame already asked the usual one).
    u.app.ui.account.forget_files();
    let s = recents_now(&mut u);
    assert!(!has_text(&s, "Test-Share"));
    assert!(has_text(&s, "The files you open, here or on your team's server, show here."), "nothing to reopen yet");
    assert_eq!(toast(&u), "", "no error for an older server");
}

#[test]
fn recents_ask_no_server_without_team_mode() {
    let (mut u, script, _) = browser(false);
    let s = recents_now(&mut u);
    assert!(!has_text(&s, "Test-Share"));
    assert_eq!(asked(&script, asks_recents), 0);
}

/// Drafts and Team list the same files: showing the other one asks the server again, so a file made
/// or shared meanwhile is where it belongs.
#[test]
fn drafts_and_team_ask_for_the_files_again_when_the_other_shows() {
    let (mut u, script, _) = browser(true);
    let files = |r: &AccountReq| matches!(r, AccountReq::Files);
    u.app.ui.home = true;
    u.app.ui.home_view.section = crate::home::Section::Drafts;
    u.frame(vec![]);
    u.frame(vec![]);
    let first = asked(&script, files);
    assert!(first >= 1, "Drafts asked for the files");
    u.app.ui.home_view.section = crate::home::Section::Shared;
    u.frame(vec![]);
    u.frame(vec![]);
    assert!(asked(&script, files) > first, "Team asked again");
}
