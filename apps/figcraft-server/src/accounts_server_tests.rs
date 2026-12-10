//! Accounts on a running server: the key makes the first admin's invite, the admin publishes a
//! file and invites a designer, who can open it only once it is shared with them, joins under
//! their account's name whatever their app calls them, and is disconnected when it stops being
//! shared. Wrong passwords are refused alike, and an accounts-only server refuses share links.

use std::time::Duration;

use figcraft_collab::Replica;
use figcraft_collab::message::{ACCOUNT_TOKEN, Access, AccountAuth, AccountReply, AccountReq, Admin, AdminReply, Seat};
use figcraft_collab_net::{Endpoint, Invite, NetLimits, manage};

use crate::test_util::{TempDir, config, ip, join, key, live, pump};

fn ask(endpoint: &Endpoint, auth: AccountAuth, reqs: Vec<AccountReq>) -> Result<(AccountReply, Vec<AccountReply>), String> {
    manage::account(endpoint, auth, reqs, &NetLimits::default(), Duration::from_secs(10))
}

/// Why `s`'s join failed, once it has.
fn failed(s: &figcraft_engine::Session) -> Option<String> {
    match &s.live().status {
        figcraft_engine::live::Status::Failed { reason } => Some(reason.clone()),
        _ => None,
    }
}

fn signed(reply: AccountReply) -> (String, u64) {
    match reply {
        AccountReply::SignedIn { token, user } => (token, user.id),
        other => panic!("not signed in: {other:?}"),
    }
}

#[test]
fn files_open_to_the_accounts_they_are_shared_with() {
    let dir = TempDir::new("accounts");
    let mut server = crate::start(&config(dir.path())).unwrap();
    let endpoint = Endpoint::plain(server.addr().to_string());
    // The operator's key makes the first admin's invite (`figcraft-server invite --admin`).
    let made = manage::request(&endpoint, &key(dir.path()), vec![Admin::CreateInvite { admin: true }], &NetLimits::default(), Duration::from_secs(5));
    let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!("no invite") };
    let invite = |code: &str, email: &str, name: &str| AccountAuth::Invite {
        code: code.into(),
        email: email.into(),
        name: name.into(),
        password: "a long password".into(),
    };
    // The admin makes their account, publishes a file and invites a designer.
    let mut doc = figcraft_doc::Document::new("Brand");
    doc.add_page("Page 1");
    let snapshot = Replica::new(doc).snapshot().unwrap();
    let (opened, replies) = ask(
        &endpoint,
        invite(&code, "admin@example.com", "Ada"),
        vec![AccountReq::Publish { name: "Brand".into(), snapshot }, AccountReq::CreateSeatInvite { seat: Seat::Edit }],
    )
    .unwrap();
    let (admin_token, _) = signed(opened);
    let AccountReply::Published { file } = replies[0].clone() else { panic!("{:?}", replies[0]) };
    let AccountReply::Invite { code: designer_code, .. } = replies[1].clone() else { panic!("{:?}", replies[1]) };
    let (designer_token, _) = signed(ask(&endpoint, invite(&designer_code, "dee@example.com", "Dee Signer"), vec![]).unwrap().0);
    // Not shared yet: the designer doesn't see it and can't open it.
    let mine = |token: &str| ask(&endpoint, AccountAuth::Session { token: token.into() }, vec![AccountReq::Files]).unwrap().1.remove(0);
    assert_eq!(mine(&designer_token), AccountReply::Files(vec![]));
    let link = |token: &str| Invite { server: endpoint.clone(), file: file.clone(), token: format!("{ACCOUNT_TOKEN}{token}") }.link();
    let mut refused = join(&link(&designer_token), "Dee");
    pump(&mut [&mut refused], "the refusal", |s| failed(s[0]).is_some());
    assert!(failed(&refused).unwrap().contains("isn't shared with your account"), "{:?}", failed(&refused));
    // Shared with edit access: they see it, and join under their account's name.
    let set = |access: Option<Access>| {
        let req = AccountReq::SetMember { file: file.clone(), email: "DEE@example.com".into(), access };
        ask(&endpoint, AccountAuth::Session { token: admin_token.clone() }, vec![req]).unwrap().1.remove(0)
    };
    assert_eq!(set(Some(Access::Edit)), AccountReply::Done);
    match mine(&designer_token) {
        AccountReply::Files(files) => assert!(files.len() == 1 && files[0].access == Access::Edit && !files[0].owner, "{files:?}"),
        other => panic!("{other:?}"),
    }
    let mut ada = join(&link(&admin_token), "Ada");
    let mut dee = join(&link(&designer_token), "Somebody Else");
    pump(&mut [&mut ada, &mut dee], "both in", |s| live(s[0]) && live(s[1]) && s[0].live().peers.len() == 1);
    assert_eq!(ada.live().peers.values().next().map(|p| p.name.as_str()), Some("Dee Signer"), "the account's name, not the app's");
    assert_eq!(dee.live_summary()["access"], "edit");
    // Anyone who may open it sees who else may.
    let theirs = ask(&endpoint, AccountAuth::Session { token: designer_token.clone() }, vec![AccountReq::Members { file: file.clone() }]);
    assert!(matches!(&theirs.unwrap().1[0], AccountReply::Members(m) if m.len() == 2));
    // No longer shared: they are disconnected.
    assert_eq!(set(None), AccountReply::Done);
    pump(&mut [&mut ada, &mut dee], "Dee leaving", |s| !live(s[1]) && s[0].live().peers.is_empty());
    drop((ada, dee, refused));
    server.stop();
}

#[test]
fn wrong_details_are_refused_and_accounts_only_refuses_links() {
    let dir = TempDir::new("accounts-only");
    let mut cfg = config(dir.path());
    cfg.accounts_only = true;
    let mut server = crate::start(&cfg).unwrap();
    let endpoint = Endpoint::plain(server.addr().to_string());
    let made = manage::request(&endpoint, &key(dir.path()), vec![Admin::CreateInvite { admin: true }], &NetLimits::default(), Duration::from_secs(5));
    let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
    let auth = AccountAuth::Invite { code, email: "admin@example.com".into(), name: "Ada".into(), password: "a long password".into() };
    signed(ask(&endpoint, auth, vec![]).unwrap().0);
    let wrong = ask(&endpoint, AccountAuth::Password { email: "admin@example.com".into(), password: "not it".into() }, vec![]).unwrap_err();
    let unknown = ask(&endpoint, AccountAuth::Password { email: "who@example.com".into(), password: "not it".into() }, vec![]).unwrap_err();
    assert!(wrong.contains(crate::accounts::WRONG) && unknown.contains(crate::accounts::WRONG), "{wrong} / {unknown}");
    assert!(ask(&endpoint, AccountAuth::Session { token: "made-up".into() }, vec![]).unwrap_err().contains("signed out"));
    // A share link made with the key exists, but doesn't let anyone in here.
    let mut doc = figcraft_doc::Document::new("Plan");
    doc.add_page("Page 1");
    let snapshot = Replica::new(doc).snapshot().unwrap();
    let opened = ask(
        &endpoint,
        AccountAuth::Password { email: "admin@example.com".into(), password: "a long password".into() },
        vec![AccountReq::Publish { name: "Plan".into(), snapshot }],
    );
    let AccountReply::Published { file } = opened.unwrap().1.remove(0) else { panic!() };
    let made = manage::request(
        &endpoint,
        &key(dir.path()),
        vec![Admin::CreateLink { file: file.clone(), access: Access::View, label: "Old".into() }],
        &NetLimits::default(),
        Duration::from_secs(5),
    );
    let AdminReply::Link(link) = made.unwrap().remove(0) else { panic!() };
    let mut b = join(&Invite { server: endpoint.clone(), file, token: link.token }.link(), "Bo");
    pump(&mut [&mut b], "the refusal", |s| failed(s[0]).is_some());
    assert!(failed(&b).unwrap().contains("accounts only"), "{:?}", failed(&b));
    drop(b);
    server.stop();
}

/// The app's commands, as the UI and agents use them: make accounts, publish, share by email,
/// open under the account's name; the session's token never shows in what they return.
#[test]
fn the_apps_account_commands_sign_in_share_and_open() {
    let dir = TempDir::new("account-commands");
    let mut server = crate::start(&config(dir.path())).unwrap();
    let url = format!("ws://{}/", server.addr());
    let endpoint = Endpoint::plain(server.addr().to_string());
    let invite = |admin: bool| {
        let made = manage::request(
            &endpoint,
            &key(dir.path()),
            vec![Admin::CreateSeatInvite { seat: if admin { Seat::Admin } else { Seat::Edit } }],
            &NetLimits::default(),
            Duration::from_secs(5),
        );
        let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
        code
    };
    let mut ada = crate::test_util::session("Ada");
    let code = invite(true);
    let joined = ada
        .execute(
            "account.join",
            &serde_json::json!({"server": url, "code": code, "email": "ada@example.com", "name": "Ada", "password": "a long password"}),
        )
        .unwrap();
    assert_eq!(joined["user"]["admin"], true);
    assert!(!serde_json::to_string(&ada.execute("account.status", &serde_json::json!({})).unwrap()).unwrap().contains(&ada.prefs.accounts[0].token));
    ada.execute("shape.rectangle", &serde_json::json!({"x": 0, "y": 0, "width": 50, "height": 50})).unwrap();
    let published = ada.execute("account.publish", &serde_json::json!({"server": url, "name": "Brand"})).unwrap();
    let file = published["file"].as_str().unwrap().to_string();
    pump(&mut [&mut ada], "Ada in her file", |s| live(s[0]));
    let link = ada.live_summary()["link"].as_str().unwrap_or_default().to_string();
    assert!(!link.contains(&ada.prefs.accounts[0].token), "the shown link hides the session: {link}");
    // Ada invites Dee from the app.
    let code = ada.execute("account.invite", &serde_json::json!({"server": url})).unwrap()["code"].as_str().unwrap().to_string();
    let mut dee = crate::test_util::session("Dee");
    dee.execute(
        "account.join",
        &serde_json::json!({"server": url, "code": code, "email": "dee@example.com", "name": "Dee", "password": "another password"}),
    )
    .unwrap();
    assert_eq!(dee.execute("account.files", &serde_json::json!({"server": url})).unwrap()["files"], serde_json::json!([]));
    // Shared with no one yet: Ada's draft.
    let mine = ada.execute("account.files", &serde_json::json!({"server": url})).unwrap();
    assert_eq!(mine["files"][0]["shared"], false, "{mine}");
    let shared =
        ada.execute("account.share", &serde_json::json!({"server": url, "file": file, "email": "dee@example.com", "access": "comment"})).unwrap();
    assert_eq!(shared["members"].as_array().unwrap().len(), 2, "{shared}");
    let files = dee.execute("account.files", &serde_json::json!({"server": url})).unwrap();
    assert_eq!(files["files"][0]["access"], "comment", "{files}");
    // Shared now, for its owner and for whoever it was shared with: the team's.
    assert_eq!(files["files"][0]["shared"], true, "{files}");
    let mine = ada.execute("account.files", &serde_json::json!({"server": url})).unwrap();
    assert_eq!(mine["files"][0]["shared"], true, "{mine}");
    dee.execute("account.open", &serde_json::json!({"server": url, "file": file})).unwrap();
    pump(&mut [&mut ada, &mut dee], "Dee in", |s| live(s[1]) && !s[0].live().peers.is_empty());
    assert_eq!(dee.live_summary()["access"], "comment");
    // Dee isn't an admin: admin requests are refused with a reason.
    let e = dee.execute("account.users", &serde_json::json!({"server": url})).unwrap_err().to_string();
    assert!(e.contains("only an admin"), "{e}");
    // Signing out forgets the session here and ends it on the server.
    assert_eq!(dee.execute("account.signOut", &serde_json::json!({"server": url})).unwrap()["serverEnded"], true);
    assert!(dee.prefs.accounts.is_empty());
    drop((ada, dee));
    server.stop();
}

/// Version history on the server, through the app's commands: a version saved by name says who
/// saved it and who edited since; a designer views and restores it for everyone in the file; and
/// when everyone has left, the server keeps a checkpoint naming who changed the file since.
#[test]
fn the_servers_version_history_says_who_edited_and_restores_for_everyone() {
    use serde_json::json;
    let dir = TempDir::new("account-history");
    let mut server = crate::start(&config(dir.path())).unwrap();
    let url = format!("ws://{}/", server.addr());
    let endpoint = Endpoint::plain(server.addr().to_string());
    let invite = |admin: bool| {
        let made = manage::request(
            &endpoint,
            &key(dir.path()),
            vec![Admin::CreateSeatInvite { seat: if admin { Seat::Admin } else { Seat::Edit } }],
            &NetLimits::default(),
            Duration::from_secs(5),
        );
        let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
        code
    };
    let account = |name: &str, admin: bool| {
        let mut s = crate::test_util::session(name);
        let email = format!("{}@example.com", name.to_lowercase());
        s.execute("account.join", &json!({"server": url, "code": invite(admin), "email": email, "name": name, "password": "a long password"}))
            .unwrap();
        s
    };
    let mut ada = account("Ada", true);
    let mut dee = account("Dee", false);
    ada.execute("shape.rectangle", &json!({"x": 0, "y": 0, "width": 50, "height": 50})).unwrap();
    let file = ada.execute("account.publish", &json!({"server": url, "name": "Brand"})).unwrap()["file"].as_str().unwrap().to_string();
    ada.execute("account.share", &json!({"server": url, "file": file, "email": "dee@example.com", "access": "edit"})).unwrap();
    dee.execute("account.open", &json!({"server": url, "file": file})).unwrap();
    pump(&mut [&mut ada, &mut dee], "both in", |s| live(s[0]) && live(s[1]) && !s[0].live().peers.is_empty());
    let layers = |s: &figcraft_engine::Session| s.doc().unwrap().node(s.page().unwrap()).unwrap().children.len();
    // Both edit, then Ada saves a version (the open tab's file: no `file` needed).
    dee.execute("shape.ellipse", &json!({"x": 100, "y": 0, "width": 40, "height": 40})).unwrap();
    pump(&mut [&mut ada, &mut dee], "Dee's ellipse", |s| layers(s[0]) == 2);
    ada.execute("shape.rectangle", &json!({"x": 0, "y": 100, "width": 20, "height": 20})).unwrap();
    pump(&mut [&mut ada, &mut dee], "Ada's rectangle", |s| layers(s[1]) == 3);
    let saved = ada.execute("account.saveVersion", &json!({"name": "Review"})).unwrap();
    let v = &saved["versions"][0];
    assert_eq!((v["name"].as_str(), v["by"].as_str(), v["auto"].as_bool()), (Some("Review"), Some("Ada"), Some(false)), "{saved}");
    let editors: Vec<&str> = v["editors"].as_array().unwrap().iter().filter_map(|e| e.as_str()).collect();
    assert!(editors.contains(&"Ada") && editors.contains(&"Dee"), "{saved}");
    let id = v["id"].as_str().unwrap().to_string();
    // Dee changes more, looks at the version, and restores it: Ada sees it too.
    dee.execute("shape.rectangle", &json!({"x": 200, "y": 0, "width": 20, "height": 20})).unwrap();
    pump(&mut [&mut ada, &mut dee], "Dee's second layer", |s| layers(s[0]) == 4);
    assert_eq!(dee.execute("account.versions", &json!({})).unwrap()["versions"].as_array().unwrap().len(), 1);
    dee.execute("account.previewVersion", &json!({"id": id})).unwrap();
    assert!(dee.ds().unwrap().preview.is_some());
    dee.execute("account.restoreVersion", &json!({"id": id})).unwrap();
    assert!(dee.ds().unwrap().preview.is_none());
    assert_eq!(layers(&dee), 3);
    pump(&mut [&mut ada, &mut dee], "the restore reaching Ada", |s| layers(s[0]) == 3);
    // Only the owner or an admin deletes versions.
    assert!(dee.execute("account.deleteVersion", &json!({"id": id})).is_err());
    // Everyone leaves: the server keeps a checkpoint of what changed since, naming who.
    drop((ada, dee));
    let admin = AccountAuth::Password { email: "ada@example.com".into(), password: "a long password".into() };
    let start = std::time::Instant::now();
    let history = loop {
        let reply = ask(&endpoint, admin.clone(), vec![AccountReq::Versions { file: file.clone() }]).unwrap().1.remove(0);
        let AccountReply::Versions(list) = reply else { panic!("{reply:?}") };
        if list.len() == 2 || start.elapsed() > Duration::from_secs(20) {
            break list;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(history.len(), 2, "{history:?}");
    assert!(history[0].auto && history[0].editors == vec!["Dee".to_string()], "{history:?}");
    server.stop();
}

/// Someone in with an account is shown by the account's name: a client asking the server to call it
/// something else (a changed app) is ignored, so nobody shows up as someone else.
#[test]
fn an_account_join_keeps_the_accounts_name() {
    use figcraft_collab::message::{ACCOUNT_TOKEN, ClientMsg, Signal};
    use serde_json::json;
    let dir = TempDir::new("account-name");
    let mut server = crate::start(&config(dir.path())).unwrap();
    let url = format!("ws://{}/", server.addr());
    let endpoint = Endpoint::plain(server.addr().to_string());
    let made = manage::request(&endpoint, &key(dir.path()), vec![Admin::CreateInvite { admin: true }], &NetLimits::default(), Duration::from_secs(5));
    let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
    let mut ada = crate::test_util::session("Ada");
    ada.execute("account.join", &json!({"server": url, "code": code, "email": "ada@example.com", "name": "Ada", "password": "a long password"}))
        .unwrap();
    ada.execute("shape.rectangle", &json!({"x": 0, "y": 0, "width": 50, "height": 50})).unwrap();
    let file = ada.execute("account.publish", &json!({"server": url, "name": "Brand"})).unwrap()["file"].as_str().unwrap().to_string();
    pump(&mut [&mut ada], "Ada in her file", |s| live(s[0]));
    let code = ada.execute("account.invite", &json!({"server": url, "seat": "edit"})).unwrap()["code"].as_str().unwrap().to_string();
    let mut dee = crate::test_util::session("Dee");
    dee.execute("account.join", &json!({"server": url, "code": code, "email": "dee@example.com", "name": "Dee", "password": "another password"}))
        .unwrap();
    ada.execute("account.share", &json!({"server": url, "file": file, "email": "dee@example.com", "access": "edit"})).unwrap();
    // Dee's session, joined by a client that isn't the app, asks to be called "Ada (Admin)".
    let token = format!("{ACCOUNT_TOKEN}{}", dee.prefs.accounts[0].token);
    let mut raw = crate::test_util::Raw::connect(server.addr());
    raw.send(&figcraft_collab::Client::hello(&file, &token, "Ada (Admin)", ""));
    pump(&mut [&mut ada], "Dee in", |s| s[0].live().peers.values().any(|p| p.name == "Dee"));
    raw.send(&ClientMsg::Signal(Signal { kind: Signal::NAME.into(), text: "Ada (Admin)".into() }));
    let names = |s: &figcraft_engine::Session| s.live().peers.values().map(|p| p.name.clone()).collect::<Vec<_>>();
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        pump(&mut [&mut ada], "a moment", |_| true);
        assert_eq!(names(&ada), ["Dee"], "shown by the account's name, whatever it asks to be called");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop((ada, dee, raw));
    server.stop();
}

/// Going live with accounts only: an agent's token opens files with at most its access, shows as
/// acting for its account (its comments too), can't share, is in a file once however often it opens
/// it, and is disconnected for good when ended (a new token joins again in the same tab); an admin's
/// reset code lets a designer choose a new password (their sessions end); the team list shows
/// nothing; and the audit log notes all of it without a password, code or token.
#[test]
fn agent_tokens_resets_and_the_audit_log_with_accounts_only() {
    use figcraft_collab::message::{ClientMsg, OpenHosting, PROTOCOL, ServerMsg};
    use serde_json::json;
    let dir = TempDir::new("account-golive");
    let cfg = crate::config::Config { accounts_only: true, team_files: "edit".into(), ..config(dir.path()) };
    let mut server = crate::start(&cfg).unwrap();
    let url = format!("ws://{}/", server.addr());
    let endpoint = Endpoint::plain(server.addr().to_string());
    let invite = |admin: bool| {
        let made = manage::request(
            &endpoint,
            &key(dir.path()),
            vec![Admin::CreateSeatInvite { seat: if admin { Seat::Admin } else { Seat::Edit } }],
            &NetLimits::default(),
            Duration::from_secs(5),
        );
        let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
        code
    };
    let account = |name: &str, admin: bool| {
        let mut s = crate::test_util::session(name);
        let email = format!("{}@example.com", name.to_lowercase());
        s.execute("account.join", &json!({"server": url, "code": invite(admin), "email": email, "name": name, "password": "a long password"}))
            .unwrap();
        s
    };
    let mut ada = account("Ada", true);
    let mut dee = account("Dee", false);
    let file = ada.execute("account.publish", &json!({"server": url, "name": "Brand"})).unwrap()["file"].as_str().unwrap().to_string();
    ada.execute("account.share", &json!({"server": url, "file": file, "email": "dee@example.com", "access": "edit"})).unwrap();
    // Dee makes a token for an agent that may only comment.
    let made = dee.execute("account.agentToken", &json!({"server": url, "access": "comment"})).unwrap();
    let token = made["token"].as_str().unwrap().to_string();
    let mut agent = crate::test_util::session("Whatever");
    figcraft_engine::accounts::use_token(&mut agent.prefs, &url, &token);
    let files = agent.execute("account.files", &json!({})).unwrap();
    assert_eq!(files["files"][0]["access"], "comment", "at most the token's access: {files}");
    assert!(files["files"][0].get("shared").is_none(), "an agent may not ask who may open a file: the list comes without it: {files}");
    let e = agent.execute("account.share", &json!({"file": file, "email": "ada@example.com", "access": "view"})).unwrap_err().to_string();
    assert!(e.contains("agent's token"), "{e}");
    pump(&mut [&mut ada], "Ada in", |s| live(s[0]));
    let opened = agent.execute("account.open", &json!({"file": file})).unwrap();
    // Opening it again while it is on its way, or once in, joins it once: its tab comes to the front.
    let again = agent.execute("account.open", &json!({"file": file})).unwrap();
    assert_eq!((&again["alreadyOpen"], &again["session"], &again["status"]), (&json!(true), &opened["session"], &json!("connecting")), "{again}");
    pump(&mut [&mut ada, &mut agent], "the agent in", |s| live(s[1]) && !s[0].live().peers.is_empty());
    let tab = agent.active;
    agent.active = 0;
    let again = agent.execute("account.open", &json!({"file": file})).unwrap();
    assert_eq!((&again["alreadyOpen"], &again["session"], &again["document"]), (&json!(true), &opened["session"], &json!(tab)), "{again}");
    assert_eq!(agent.active, tab);
    assert_eq!(agent.live_summary()["access"], "comment");
    // Its comments are signed with the name the server shows it by, not its client's.
    agent.execute_as(Some("viewer"), "comment.add", &json!({"x": 10, "y": 10, "text": "Looks good"})).unwrap();
    let signed = |s: &figcraft_engine::Session| s.doc().ok().and_then(|d| d.comments.first().map(|c| c.first.author.clone()));
    pump(&mut [&mut ada, &mut agent], "the agent's comment", |s| signed(s[0]).is_some());
    assert_eq!(signed(&ada).as_deref(), Some("Claude for Dee"));
    let names: Vec<&str> = ada.live().peers.values().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Claude for Dee"], "in once, as acting for Dee");
    // Ending the token disconnects the agent for good, saying why.
    let id = made["id"].as_str().unwrap();
    dee.execute("account.revokeAgentToken", &json!({"server": url, "id": id})).unwrap();
    pump(&mut [&mut ada, &mut agent], "the agent gone", |s| failed(s[1]).is_some() && s[0].live().peers.is_empty());
    assert!(failed(&agent).unwrap().contains("agent token was ended"), "{:?}", failed(&agent));
    // With a new token, opening the file joins it again in the same tab.
    let (session, tabs) = (agent.live().id, agent.docs.len());
    let made = dee.execute("account.agentToken", &json!({"server": url, "access": "comment"})).unwrap();
    figcraft_engine::accounts::use_token(&mut agent.prefs, &url, made["token"].as_str().unwrap());
    agent.active = 0;
    let again = agent.execute("account.open", &json!({"file": file})).unwrap();
    assert_eq!((&again["alreadyOpen"], &again["session"], &again["document"]), (&json!(false), &json!(session), &json!(tab)), "{again}");
    pump(&mut [&mut ada, &mut agent], "the agent back", |s| live(s[1]) && !s[0].live().peers.is_empty());
    assert_eq!((agent.live().id, agent.docs.len(), ada.live().peers.len()), (session, tabs, 1));
    // Ada resets Dee's password: Dee is signed out, and the code sets a new one.
    let users = ada.execute("account.users", &json!({"server": url})).unwrap();
    let dee_id = users["users"].as_array().unwrap().iter().find(|u| u["email"] == "dee@example.com").unwrap()["id"].clone();
    let code = ada.execute("account.resetPassword", &json!({"server": url, "id": dee_id})).unwrap()["code"].as_str().unwrap().to_string();
    assert!(dee.execute("account.files", &json!({"server": url})).is_err());
    assert!(dee.prefs.accounts.is_empty(), "a session the server ended is forgotten");
    pump(&mut [&mut agent], "the agent signed out", |s| failed(s[0]).is_some());
    assert!(failed(&agent).unwrap().contains("signed out"), "{:?}", failed(&agent));
    let mut again = crate::test_util::session("Dee");
    again.execute("account.reset", &json!({"server": url, "code": code, "password": "a new password"})).unwrap();
    assert!(again.execute("account.reset", &json!({"server": url, "code": code, "password": "another one!"})).is_err(), "used once");
    again.execute("account.signIn", &json!({"server": url, "email": "dee@example.com", "password": "a new password"})).unwrap();
    // The team list is off with accounts only, though team_files is set.
    let mut raw = crate::test_util::Raw::connect(server.addr());
    raw.send(&ClientMsg::OpenHosting(OpenHosting { protocol: PROTOCOL, client_version: "test".into(), file: String::new(), owner: String::new() }));
    assert!(matches!(raw.next(), ServerMsg::Hosting(_)));
    raw.send(&ClientMsg::Admin(Admin::Team));
    assert!(matches!(raw.next(), ServerMsg::Admin(r) if matches!(*r, AdminReply::Failed { .. })));
    // The audit log has it all, and no secret.
    let log = std::fs::read_to_string(dir.path().join(crate::audit::AUDIT)).unwrap();
    for event in ["signed_in", "member_changed", "agent_token_made", "agent_token_ended", "password_reset_issued", "file_published"] {
        assert!(log.contains(&format!("\"event\":\"{event}\"")), "{event} missing:\n{log}");
    }
    for secret in [token.as_str(), code.as_str(), "a long password", "a new password"] {
        assert!(!log.contains(secret), "a secret in the audit log");
    }
    // Admins read it in the app (newest first, with who by name); others can't.
    let seen = ada.execute("account.activity", &json!({"server": url, "limit": 50})).unwrap();
    let events = seen["events"].as_array().unwrap();
    assert_eq!(events[0]["event"], "signed_in", "the latest first: Dee's sign-in with the new password");
    assert!(events.iter().any(|e| e["event"] == "password_reset_issued" && e["who"].as_str().is_some_and(|w| w.starts_with("Ada"))));
    assert!(again.execute("account.activity", &json!({"server": url})).unwrap_err().to_string().contains("only an admin"));
    drop((ada, dee, agent, again, raw));
    server.stop();
}

/// A team behind one office address: one person's wrong passwords lock their own account, and
/// everyone else at the same address still signs in.
#[test]
fn wrong_passwords_lock_the_account_not_the_shared_address() {
    let dir = TempDir::new("password-lockout");
    let mut cfg = config(dir.path());
    cfg.accounts_only = true;
    let mut server = crate::start(&cfg).unwrap();
    let endpoint = Endpoint::plain(server.addr().to_string());
    let made = manage::request(&endpoint, &key(dir.path()), vec![Admin::CreateInvite { admin: true }], &NetLimits::default(), Duration::from_secs(5));
    let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
    let auth = AccountAuth::Invite { code, email: "admin@example.com".into(), name: "Ada".into(), password: "a long password".into() };
    let (opened, replies) = ask(&endpoint, auth, vec![AccountReq::CreateSeatInvite { seat: Seat::Edit }]).unwrap();
    signed(opened);
    let AccountReply::Invite { code: dee_code, .. } = replies[0].clone() else { panic!("{:?}", replies[0]) };
    let auth = AccountAuth::Invite { code: dee_code, email: "dee@example.com".into(), name: "Dee".into(), password: "dee's password".into() };
    let (_, dee_id) = signed(ask(&endpoint, auth, vec![]).unwrap().0);
    let password = |email: &str, password: &str| AccountAuth::Password { email: email.into(), password: password.into() };
    // Dee mistypes until her account locks (the email's case doesn't make it another account).
    for i in 0..crate::abuse::WRONG_PASSWORDS {
        let email = if i % 2 == 0 { "dee@example.com" } else { " DEE@Example.com" };
        let why = ask(&endpoint, password(email, "typo"), vec![]).unwrap_err();
        assert!(why.contains(crate::accounts::WRONG), "try {i}: {why}");
    }
    let locked = ask(&endpoint, password("dee@example.com", "dee's password"), vec![]).unwrap_err();
    assert!(locked.contains("too many wrong passwords for this account"), "even the right password waits: {locked}");
    // Ada, at the same address, isn't locked out, and resets Dee's password.
    let (_, replies) = ask(&endpoint, password("admin@example.com", "a long password"), vec![AccountReq::ResetPassword { id: dee_id }]).unwrap();
    let AccountReply::ResetCode { code: reset, .. } = replies[0].clone() else { panic!("{:?}", replies[0]) };
    // The reset code signs Dee in with a new password and ends her lockout.
    signed(ask(&endpoint, AccountAuth::Reset { code: reset, password: "dee's new password".into() }, vec![]).unwrap().0);
    signed(ask(&endpoint, password("dee@example.com", "dee's new password"), vec![]).unwrap().0);
    server.stop();
}

/// Raising someone's access while they are in the file takes effect at once: their connection
/// closes to reconnect, their app joins again by itself with what they may do now, and their edits
/// reach everyone. An agent capped below the new level isn't reconnected.
#[test]
fn raised_access_reaches_an_open_session_without_rejoining() {
    use serde_json::json;
    let dir = TempDir::new("raised-access");
    let mut server = crate::start(&config(dir.path())).unwrap();
    let url = format!("ws://{}/", server.addr());
    let endpoint = Endpoint::plain(server.addr().to_string());
    let made = manage::request(&endpoint, &key(dir.path()), vec![Admin::CreateInvite { admin: true }], &NetLimits::default(), Duration::from_secs(5));
    let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
    let mut ada = crate::test_util::session("Ada");
    ada.execute("account.join", &json!({"server": url, "code": code, "email": "ada@example.com", "name": "Ada", "password": "a long password"}))
        .unwrap();
    ada.execute("shape.rectangle", &json!({"x": 0, "y": 0, "width": 50, "height": 50})).unwrap();
    let file = ada.execute("account.publish", &json!({"server": url, "name": "Brand"})).unwrap()["file"].as_str().unwrap().to_string();
    pump(&mut [&mut ada], "Ada in her file", |s| live(s[0]));
    let code = ada.execute("account.invite", &json!({"server": url, "seat": "edit"})).unwrap()["code"].as_str().unwrap().to_string();
    let mut dee = crate::test_util::session("Dee");
    dee.execute("account.join", &json!({"server": url, "code": code, "email": "dee@example.com", "name": "Dee", "password": "another password"}))
        .unwrap();
    ada.execute("account.share", &json!({"server": url, "file": file, "email": "dee@example.com", "access": "comment"})).unwrap();
    dee.execute("account.open", &json!({"server": url, "file": file})).unwrap();
    pump(&mut [&mut ada, &mut dee], "Dee in with comment access", |s| live(s[1]) && s[1].live_summary()["access"] == "comment");
    // Dee's agent, capped at comment, joins too.
    let token = dee.execute("account.agentToken", &json!({"server": url, "access": "comment"})).unwrap()["token"].as_str().unwrap().to_string();
    let mut agent = crate::test_util::session("Agent");
    agent.prefs.accounts.push(figcraft_engine::accounts::SignedIn {
        server: url.clone(),
        token,
        id: 0,
        email: "dee@example.com".into(),
        name: "Dee".into(),
        admin: false,
    });
    agent.execute("account.open", &json!({"server": url, "file": file})).unwrap();
    pump(&mut [&mut ada, &mut dee, &mut agent], "the agent in", |s| live(s[2]));
    assert_eq!(agent.live_summary()["access"], "comment");
    // Ada raises Dee to edit while she is in the file: Dee's app reconnects with edit by itself.
    ada.execute("account.share", &json!({"server": url, "file": file, "email": "dee@example.com", "access": "edit"})).unwrap();
    pump(&mut [&mut ada, &mut dee, &mut agent], "Dee back with edit access", |s| live(s[1]) && s[1].live_summary()["access"] == "edit");
    let made = dee.execute("shape.rectangle", &json!({"x": 100, "y": 0, "width": 40, "height": 40})).unwrap();
    let rect = figcraft_doc::NodeId(made["id"].as_u64().unwrap());
    pump(&mut [&mut ada, &mut dee, &mut agent], "Dee's rectangle at Ada", |s| s[0].doc().unwrap().contains(rect));
    // The agent stays capped at comment, and stayed in the session.
    assert!(live(&agent));
    assert_eq!(agent.live_summary()["access"], "comment");
    drop((ada, dee, agent));
    server.stop();
}

/// The counting itself: wrong passwords lock an account at the address they came from, not
/// elsewhere (so nobody can lock someone else out from another address); a right password clears
/// the count; an address is locked after many wrong passwords across accounts; guessing spread over
/// many addresses locks the account everywhere; lockouts end and a reset clears them.
#[test]
fn password_strikes_count_per_account_address_and_overall() {
    use crate::abuse::{Abuse, AbuseConfig, WRONG_PASSWORDS, WRONG_PASSWORDS_PER_ACCOUNT, WRONG_PASSWORDS_PER_ADDRESS};
    let cfg = AbuseConfig { open: false, connects_per_minute: 30, publishes_per_hour: 10, messages_per_second: 200 };
    let mut abuse = Abuse::new(cfg);
    let ip = |s: &str| -> std::net::IpAddr { s.parse().unwrap() };
    let (office, attacker, home) = (ip("203.0.113.7"), ip("198.51.100.9"), ip("192.0.2.44"));
    let now = std::time::Instant::now();
    // One short of the lockout, then the right password: the count starts again.
    for _ in 1..WRONG_PASSWORDS {
        abuse.password_tried(office, "dee@example.com", false, now);
    }
    abuse.password_tried(office, "dee@example.com", true, now);
    for _ in 1..WRONG_PASSWORDS {
        abuse.password_tried(office, "dee@example.com", false, now);
    }
    assert!(abuse.account_locked("dee@example.com", office, now).is_none(), "a right password clears the count");
    // An attacker elsewhere locks Dee out only from the attacker's address.
    for _ in 0..WRONG_PASSWORDS {
        abuse.password_tried(attacker, "dee@example.com", false, now);
    }
    assert!(abuse.account_locked("dee@example.com", attacker, now).is_some(), "locked where the guesses came from");
    assert!(abuse.account_locked("dee@example.com", office, now).is_none(), "Dee still signs in at the office");
    assert!(abuse.account_locked("ada@example.com", attacker, now).is_none(), "other accounts aren't locked");
    // The address: many accounts' wrong passwords, short of its own limit, don't lock it ...
    let sprayer = ip("198.51.100.200");
    for i in 1..WRONG_PASSWORDS_PER_ADDRESS {
        abuse.password_tried(sprayer, &format!("guess{i}@example.com"), false, now);
    }
    assert!(abuse.password_address_locked(sprayer, now).is_none());
    // ... and the limit does, without touching other addresses.
    abuse.password_tried(sprayer, "one-more@example.com", false, now);
    assert!(abuse.password_address_locked(sprayer, now).is_some());
    assert!(abuse.password_address_locked(office, now).is_none());
    // Guessing one account from many addresses, a few each, locks it everywhere.
    let per = WRONG_PASSWORDS - 1;
    for n in 0..WRONG_PASSWORDS_PER_ACCOUNT.div_ceil(per) {
        let [.., c, d] = n.to_be_bytes();
        let from = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 1, c, d));
        for _ in 0..per {
            abuse.password_tried(from, "ada@example.com", false, now);
        }
    }
    assert!(abuse.account_locked("ada@example.com", home, now).is_some(), "spread guessing locks the account everywhere");
    // Lockouts end, and a reset clears an account's at once.
    let later = now + crate::abuse::PASSWORD_LOCKOUT + Duration::from_secs(1);
    assert!(abuse.account_locked("dee@example.com", attacker, later).is_none() && abuse.password_address_locked(sprayer, later).is_none());
    abuse.forgive_account("ada@example.com");
    assert!(abuse.account_locked("ada@example.com", home, now).is_none(), "a reset ends the lockout");
}

/// Wrong passwords for `account` from `ip` as the server counts them: refused without counting once
/// the account is locked there. Whether the try was counted.
fn guess(abuse: &mut crate::abuse::Abuse, ip: std::net::IpAddr, account: &str, now: std::time::Instant) -> bool {
    if abuse.account_locked(account, ip, now).is_some() {
        return false;
    }
    abuse.password_tried(ip, account, false, now);
    true
}

/// Guessing `account` from many IPv4 addresses, a few each, until it is locked everywhere.
fn lock_everywhere(abuse: &mut crate::abuse::Abuse, account: &str, now: std::time::Instant) {
    use crate::abuse::{WRONG_PASSWORDS, WRONG_PASSWORDS_PER_ACCOUNT};
    let per = WRONG_PASSWORDS - 1;
    for n in 0..WRONG_PASSWORDS_PER_ACCOUNT.div_ceil(per) {
        let [.., c, d] = n.to_be_bytes();
        for _ in 0..per {
            guess(abuse, std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 9, c, d)), account, now);
        }
    }
}

/// Guessing spread over many addresses locks an account everywhere except where it signed in
/// lately: there the person keeps signing in (their own typos still lock them there for a while),
/// a reset keeps those addresses, and one unused for longer than `KNOWN_FOR` is new again.
#[test]
fn addresses_an_account_signed_in_from_stay_open_when_it_is_locked_everywhere() {
    use crate::abuse::{Abuse, AbuseConfig, KNOWN_FOR, WRONG_PASSWORDS};
    let mut abuse = Abuse::new(AbuseConfig { open: true, connects_per_minute: 30, publishes_per_hour: 10, messages_per_second: 200 });
    let ip = |s: &str| -> std::net::IpAddr { s.parse().unwrap() };
    let (home, cafe, stranger) = (ip("192.0.2.44"), ip("2001:db8:1:2::9"), ip("198.51.100.1"));
    let now = std::time::Instant::now();
    abuse.password_tried(home, "dee@example.com", true, now);
    abuse.signed_in("dee@example.com", cafe, now);
    lock_everywhere(&mut abuse, "dee@example.com", now);
    lock_everywhere(&mut abuse, "ada@example.com", now);
    assert!(abuse.account_locked("dee@example.com", stranger, now).is_some(), "an address new to the account is locked");
    assert!(abuse.account_locked("dee@example.com", home, now).is_none(), "Dee still signs in at home");
    assert!(abuse.account_locked("dee@example.com", ip("2001:db8:1:ff::1"), now).is_none(), "and anywhere in the café's /48");
    assert!(abuse.account_locked("ada@example.com", home, now).is_some(), "an address is known to the accounts signed in there lately only");
    // Dee's own typos at home still lock her there.
    for _ in 0..WRONG_PASSWORDS {
        abuse.password_tried(home, "dee@example.com", false, now);
    }
    assert!(abuse.account_locked("dee@example.com", home, now).is_some(), "the lock per address applies at known addresses too");
    // A reset ends the locks and keeps her addresses known.
    abuse.forgive_account("dee@example.com");
    lock_everywhere(&mut abuse, "dee@example.com", now);
    assert!(abuse.account_locked("dee@example.com", home, now).is_none() && abuse.account_locked("dee@example.com", stranger, now).is_some());
    // Unused for longer than KNOWN_FOR, home is new again.
    let later = now + KNOWN_FOR + Duration::from_secs(1);
    lock_everywhere(&mut abuse, "dee@example.com", later);
    assert!(abuse.account_locked("dee@example.com", home, later).is_some(), "home unused for long is locked like any address");
}

/// For an account, an IPv6 /48 is one address: guesses from its /64s count together toward the lock
/// there, so one customer's many /64s don't add up to the lock everywhere.
#[test]
fn an_ipv6_48_is_one_address_to_an_account() {
    use crate::abuse::{Abuse, AbuseConfig, WRONG_PASSWORDS};
    let mut abuse = Abuse::new(AbuseConfig { open: true, connects_per_minute: 30, publishes_per_hour: 10, messages_per_second: 200 });
    let in_48 = |n: u16| std::net::IpAddr::V6(std::net::Ipv6Addr::new(0x2001, 0xdb8, 0x77, n, 0, 0, 0, 1));
    let now = std::time::Instant::now();
    // 30 /64s with 4 tries each: only the first WRONG_PASSWORDS are counted, then the /48 is locked.
    let counted = (0..30).flat_map(|n| [n; 4]).filter(|&n| guess(&mut abuse, in_48(n), "dee@example.com", now)).count();
    assert_eq!(counted, WRONG_PASSWORDS as usize, "tries from any of the /48's /64s count together");
    assert!(abuse.account_locked("dee@example.com", in_48(4000), now).is_some(), "the whole /48 is locked");
    assert!(abuse.account_locked("dee@example.com", "2001:db8:78::1".parse().unwrap(), now).is_none(), "the next /48 isn't");
    assert!(abuse.account_locked("dee@example.com", "192.0.2.44".parse().unwrap(), now).is_none(), "nor is the account everywhere");
}

/// Through the server's sign-in: the address an account was made from (its invite) and the one a
/// reset code was used from keep signing in after guessing from many addresses locks it everywhere.
#[test]
fn invite_and_reset_addresses_keep_signing_in_when_locked_everywhere() {
    use figcraft_collab_net::hub::Backend;
    let dir = TempDir::new("known-addresses");
    let mut store = crate::store::Store::open(dir.path(), config(dir.path()).store()).unwrap();
    let (home, laptop, stranger) = (ip("192.0.2.44"), ip("2001:db8:5:6::7"), ip("203.0.113.50"));
    let invite =
        |code: String, email: &str| AccountAuth::Invite { code, email: email.into(), name: "Someone".into(), password: "a long password".into() };
    let (_, code) = store.accounts().create_invite(true).unwrap();
    let ada = Backend::open_account(&mut store, ip("198.51.100.2"), invite(code, "ada@example.com")).unwrap().user;
    let (_, code) = store.accounts().create_invite(false).unwrap();
    let dee = Backend::open_account(&mut store, home, invite(code, "dee@example.com")).unwrap().user;
    let (reset, _) = store.accounts().reset_code(ada, dee).unwrap();
    Backend::open_account(&mut store, laptop, AccountAuth::Reset { code: reset, password: "dee's new password".into() }).unwrap();
    // Guesses from many addresses, a few each, lock Dee everywhere ...
    let per = crate::abuse::WRONG_PASSWORDS - 1;
    for n in 0..crate::abuse::WRONG_PASSWORDS_PER_ACCOUNT.div_ceil(per) {
        let [.., c, d] = n.to_be_bytes();
        let from = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 9, c, d));
        for _ in 0..per {
            let wrong = AccountAuth::Password { email: "dee@example.com".into(), password: "a guess".into() };
            assert!(Backend::open_account(&mut store, from, wrong).is_err());
        }
    }
    let right = || AccountAuth::Password { email: "dee@example.com".into(), password: "dee's new password".into() };
    let Err(why) = Backend::open_account(&mut store, stranger, right()) else { panic!("a new address is locked") };
    assert!(why.contains("too many wrong passwords for this account"), "{why}");
    // ... but where she made her account and where she reset her password, she still signs in.
    assert!(Backend::open_account(&mut store, home, right()).is_ok(), "the invite's address");
    assert!(Backend::open_account(&mut store, ip("2001:db8:5:99::1"), right()).is_ok(), "the reset's /48");
}

/// Sharing as in Figma: anyone who may edit a file shares it (never changing its owner), a viewer
/// can't, and everyone with access sees who else has it. An admin sharing with an email that has no
/// account makes an invite only that email can use, and its account gets every file shared with it
/// meanwhile; another invite used with that email gets none of them.
#[test]
fn editors_share_and_an_admin_sharing_with_a_new_email_invites_it() {
    use figcraft_collab_net::hub::Backend;
    let dir = TempDir::new("share-invite");
    let mut store = crate::store::Store::open(dir.path(), config(dir.path()).store()).unwrap();
    let from = ip("192.0.2.10");
    let invite =
        |code: String, email: &str| AccountAuth::Invite { code, email: email.into(), name: "Someone".into(), password: "a long password".into() };
    let make = |store: &mut crate::store::Store, admin: bool, email: &str| {
        let (_, code) = store.accounts().create_seat_invite(if admin { Seat::Admin } else { Seat::Edit }).unwrap();
        let opened = Backend::open_account(store, from, invite(code, email)).unwrap();
        (opened.user, opened.session)
    };
    let (ada, ada_s) = make(&mut store, true, "ada@example.com");
    let (dee, dee_s) = make(&mut store, false, "dee@example.com");
    let (vic, vic_s) = make(&mut store, false, "vic@example.com");
    let (_, _) = make(&mut store, false, "eve@example.com");
    let snapshot = Replica::new(figcraft_doc::Document::new("Plan")).snapshot().unwrap();
    let ada_user = store.accounts().user(ada).unwrap();
    let file = store.publish_account(&ada_user, "Plan", &snapshot).unwrap();
    let second = store.publish_account(&ada_user, "Moodboard", &snapshot).unwrap();
    let ask = |store: &mut crate::store::Store, user: u64, session: &str, req: AccountReq| {
        Backend::account(store, from, user, session, req, &|_: &str| None).reply
    };
    let set = |file: &str, email: &str, access: Option<Access>| AccountReq::SetMember { file: file.into(), email: email.into(), access };
    // Ada (owner) makes Dee an editor; Dee shares on with Vic as a viewer.
    assert_eq!(ask(&mut store, ada, &ada_s, set(&file, "dee@example.com", Some(Access::Edit))), AccountReply::Done);
    assert_eq!(ask(&mut store, dee, &dee_s, set(&file, "vic@example.com", Some(Access::View))), AccountReply::Done, "an editor shares");
    // Vic sees who has access but can't share, and nobody changes the owner.
    assert!(matches!(ask(&mut store, vic, &vic_s, AccountReq::Members { file: file.clone() }), AccountReply::Members(m) if m.len() == 3));
    let AccountReply::Failed { reason } = ask(&mut store, vic, &vic_s, set(&file, "eve@example.com", Some(Access::View))) else {
        panic!("a viewer shared")
    };
    assert!(reason.contains("only someone who can edit"), "{reason}");
    assert!(
        matches!(ask(&mut store, dee, &dee_s, set(&file, "ada@example.com", Some(Access::View))), AccountReply::Failed { .. }),
        "the owner stays"
    );
    // An editor who isn't an admin can't invite a new email.
    let AccountReply::Failed { reason } = ask(&mut store, dee, &dee_s, set(&file, "new@example.com", Some(Access::Edit))) else { panic!("invited") };
    assert!(reason.contains("ask an admin"), "{reason}");
    // The admin can: an invite for that email, which brings both files shared with it.
    let AccountReply::Invite { code, .. } = ask(&mut store, ada, &ada_s, set(&file, "New@Example.com", Some(Access::Edit))) else {
        panic!("no invite")
    };
    let AccountReply::Invite { code: code2, .. } = ask(&mut store, ada, &ada_s, set(&second, "new@example.com", Some(Access::Comment))) else {
        panic!("no invite")
    };
    // Someone else holding a generic invite types that email: they get no files.
    let (_, generic) = store.accounts().create_invite(false).unwrap();
    // The email-bound invite refuses another email.
    let wrong = Backend::open_account(&mut store, from, invite(code.clone(), "other@example.com"));
    assert!(wrong.is_err_and(|e| e.contains("another email")));
    let taker = Backend::open_account(&mut store, from, invite(generic, "new@example.com")).unwrap();
    let taker_user = store.accounts().user(taker.user).unwrap();
    assert!(store.account_files(&taker_user).is_empty(), "a generic invite claims no shared files");
    drop((code, code2));
    // A fresh email: the invite is used by its owner and brings both files.
    let AccountReply::Invite { code, .. } = ask(&mut store, ada, &ada_s, set(&file, "grace@example.com", Some(Access::Edit))) else {
        panic!("no invite")
    };
    let AccountReply::Invite { .. } = ask(&mut store, ada, &ada_s, set(&second, "grace@example.com", Some(Access::Comment))) else {
        panic!("no invite")
    };
    let grace = Backend::open_account(&mut store, from, invite(code, "grace@example.com")).unwrap();
    let grace_user = store.accounts().user(grace.user).unwrap();
    let mut got: Vec<(String, Access)> = store.account_files(&grace_user).into_iter().map(|f| (f.file, f.access)).collect();
    got.sort();
    let mut want = vec![(file.clone(), Access::Edit), (second.clone(), Access::Comment)];
    want.sort();
    assert_eq!(got, want);
}

/// Recents: an account sees the files it opened itself, last opened first and at most as many as
/// it asks for. An admin, who may open every file, sees only their own opens too; an agent's token
/// records none; a file no longer shared with someone leaves their Recents for good. They are kept
/// across a restart, and a `meta.json` from before Recents loads.
#[test]
fn recents_list_only_the_files_an_account_opened_itself() {
    use figcraft_collab_net::hub::Backend;
    let dir = TempDir::new("recents");
    let mut store = crate::store::Store::open(dir.path(), config(dir.path()).store()).unwrap();
    let from = ip("192.0.2.10");
    let invite =
        |code: String, email: &str| AccountAuth::Invite { code, email: email.into(), name: "Someone".into(), password: "a long password".into() };
    let make = |store: &mut crate::store::Store, admin: bool, email: &str| {
        let (_, code) = store.accounts().create_seat_invite(if admin { Seat::Admin } else { Seat::Edit }).unwrap();
        let opened = Backend::open_account(store, from, invite(code, email)).unwrap();
        let (token, _) = signed(opened.reply);
        (opened.user, opened.session, token)
    };
    let (ada, ada_s, ada_t) = make(&mut store, true, "ada@example.com");
    let (dee, dee_s, dee_t) = make(&mut store, false, "dee@example.com");
    let snapshot = Replica::new(figcraft_doc::Document::new("Plan")).snapshot().unwrap();
    let ada_user = store.accounts().user(ada).unwrap();
    let zed = store.publish_account(&ada_user, "Zed", &snapshot).unwrap();
    let plan = store.publish_account(&ada_user, "Plan", &snapshot).unwrap();
    let moodboard = store.publish_account(&ada_user, "Moodboard", &snapshot).unwrap();
    let untouched = store.publish_account(&ada_user, "Untouched", &snapshot).unwrap();
    let ask = |store: &mut crate::store::Store, user: u64, session: &str, req: AccountReq| {
        Backend::account(store, from, user, session, req, &|_: &str| None).reply
    };
    let recent = |store: &mut crate::store::Store, user: u64, session: &str, limit: u32| {
        let AccountReply::Recent(files) = ask(store, user, session, AccountReq::Recent { limit }) else { panic!("no recents") };
        files
    };
    let ids = |files: Vec<figcraft_collab::message::RecentFile>| files.into_iter().map(|f| f.file).collect::<Vec<_>>();
    let admit = |store: &mut crate::store::Store, file: &str, token: &str| {
        Backend::admit(store, file, &format!("{ACCOUNT_TOKEN}{token}")).unwrap();
    };
    let set = |file: &str, access: Option<Access>| AccountReq::SetMember { file: file.into(), email: "dee@example.com".into(), access };
    for f in [&plan, &moodboard] {
        assert_eq!(ask(&mut store, ada, &ada_s, set(f, Some(Access::Edit))), AccountReply::Done);
    }
    assert!(recent(&mut store, dee, &dee_s, 20).is_empty(), "nothing opened yet");
    // Dee opens Plan, and Moodboard later; Ada opens Zed only.
    admit(&mut store, &plan, &dee_t);
    store.age(&plan, 100);
    admit(&mut store, &moodboard, &dee_t);
    admit(&mut store, &zed, &ada_t);
    let got = recent(&mut store, dee, &dee_s, 20);
    assert_eq!(ids(got.clone()), [moodboard.clone(), plan.clone()], "last opened first");
    assert_eq!((got[0].name.as_str(), got[0].access, got[0].owner), ("Moodboard", Access::Edit, false));
    assert!(got[0].opened > got[1].opened);
    assert_eq!(ids(recent(&mut store, dee, &dee_s, 1)), std::slice::from_ref(&moodboard), "at most as many as asked");
    let mine = recent(&mut store, ada, &ada_s, 20);
    assert_eq!(ids(mine.clone()), std::slice::from_ref(&zed), "an admin sees only their own opens");
    assert!(mine[0].owner);
    // An agent acting for Ada opens Plan: that isn't one of Ada's opens. It reads her Recents with
    // at most its token's access.
    let (_, agent_t, _) = store.accounts().create_agent(ada, Access::View, "Claude").unwrap();
    let agent_s = store.account_session(&agent_t).unwrap().id;
    admit(&mut store, &plan, &agent_t);
    let seen = recent(&mut store, ada, &agent_s, 20);
    assert_eq!(ids(seen.clone()), std::slice::from_ref(&zed), "an agent's opens aren't recorded");
    assert_eq!(seen[0].access, Access::View, "an agent sees at most its token's access");
    // Plan stops being shared with Dee: it leaves her Recents, and sharing it again doesn't bring
    // the old open back.
    assert_eq!(ask(&mut store, ada, &ada_s, set(&plan, None)), AccountReply::Done);
    assert_eq!(ids(recent(&mut store, dee, &dee_s, 20)), std::slice::from_ref(&moodboard));
    assert_eq!(ask(&mut store, ada, &ada_s, set(&plan, Some(Access::View))), AccountReply::Done);
    assert_eq!(ids(recent(&mut store, dee, &dee_s, 20)), std::slice::from_ref(&moodboard), "the open was forgotten");
    // Kept across a restart; a file nobody opened has no `opened_by` and loads as before.
    let meta = |f: &str| std::fs::read_to_string(dir.path().join(crate::store::FILES).join(f).join(crate::disk::META)).unwrap();
    assert!(!meta(&untouched).contains("opened_by"), "{}", meta(&untouched));
    Backend::stop(&mut store, Vec::new());
    drop(store);
    assert!(meta(&moodboard).contains("opened_by"), "written when the server stops");
    let mut store = crate::store::Store::open(dir.path(), config(dir.path()).store()).unwrap();
    assert_eq!(ids(recent(&mut store, dee, &dee_s, 20)), std::slice::from_ref(&moodboard));
    assert_eq!(ids(recent(&mut store, ada, &ada_s, 20)), std::slice::from_ref(&zed));
    let ada_user = store.accounts().user(ada).unwrap();
    assert!(store.account_files(&ada_user).iter().any(|f| f.file == untouched), "the old meta.json loads");
}

/// The address the seat and team tests ask from.
const ORG_IP: &str = "192.0.2.20";

/// An account made with an invite for `seat` (`None`: a plain invite, as from an app before
/// seats): its id and session.
fn org_account(store: &mut crate::store::Store, seat: Option<Seat>, email: &str) -> (u64, String) {
    use figcraft_collab_net::hub::Backend;
    let (_, code) = match seat {
        Some(seat) => store.accounts().create_seat_invite(seat),
        None => store.accounts().create_invite(false),
    }
    .unwrap();
    let auth = AccountAuth::Invite { code, email: email.into(), name: "Someone".into(), password: "a long password".into() };
    let opened = Backend::open_account(store, ip(ORG_IP), auth).unwrap();
    (opened.user, opened.session)
}

fn org_ask(store: &mut crate::store::Store, (user, session): (u64, &str), req: AccountReq) -> AccountReply {
    use figcraft_collab_net::hub::Backend;
    Backend::account(store, ip(ORG_IP), user, session, req, &|_: &str| None).reply
}

fn org_failed(r: AccountReply) -> bool {
    matches!(r, AccountReply::Failed { .. })
}

/// What `who` may do in `file`, as their file list says.
fn org_access(store: &mut crate::store::Store, who: (u64, &str), file: &str) -> Option<Access> {
    match org_ask(store, who, AccountReq::Files) {
        AccountReply::Files(files) => files.into_iter().find(|f| f.file == file).map(|f| f.access),
        other => panic!("{other:?}"),
    }
}

fn org_publish(store: &mut crate::store::Store, who: (u64, &str), name: &str) -> AccountReply {
    let snapshot = Replica::new(figcraft_doc::Document::new(name)).snapshot().unwrap();
    org_ask(store, who, AccountReq::Publish { name: name.into(), snapshot })
}

/// Seats: a plain invite makes a viewer, who opens shared files at most to comment and puts no
/// files on the server; only an admin changes seats (not their own), and lists everyone.
#[test]
fn a_viewers_seat_caps_their_access_until_an_admin_raises_it() {
    let dir = TempDir::new("seats");
    let mut store = crate::store::Store::open(dir.path(), config(dir.path()).store()).unwrap();
    let (ada, ada_s) = org_account(&mut store, Some(Seat::Admin), "ada@example.com");
    let (dee, dee_s) = org_account(&mut store, Some(Seat::Edit), "dee@example.com");
    let (vic, vic_s) = org_account(&mut store, None, "vic@example.com");
    let (ada, dee, vic) = ((ada, ada_s.as_str()), (dee, dee_s.as_str()), (vic, vic_s.as_str()));
    let AccountReply::Org { seat, teams } = org_ask(&mut store, vic, AccountReq::Org) else { panic!("no org") };
    assert!(seat == Seat::View && teams.is_empty());
    assert!(org_failed(org_publish(&mut store, vic, "Mine")), "a viewer publishes nothing");
    let AccountReply::Published { file: plan } = org_publish(&mut store, dee, "Plan") else { panic!("an editor publishes") };
    let share = AccountReq::SetMember { file: plan.clone(), email: "vic@example.com".into(), access: Some(Access::Edit) };
    assert_eq!(org_ask(&mut store, dee, share), AccountReply::Done);
    assert_eq!(org_access(&mut store, vic, &plan), Some(Access::Comment), "capped by the viewer's seat");
    assert!(org_failed(org_ask(&mut store, dee, AccountReq::SetSeat { user: vic.0, seat: Seat::Edit })));
    assert!(org_failed(org_ask(&mut store, ada, AccountReq::SetSeat { user: ada.0, seat: Seat::Edit })), "not your own seat");
    assert_eq!(org_ask(&mut store, ada, AccountReq::SetSeat { user: vic.0, seat: Seat::Edit }), AccountReply::Done);
    assert_eq!(org_access(&mut store, vic, &plan), Some(Access::Edit));
    assert!(matches!(org_ask(&mut store, ada, AccountReq::OrgUsers), AccountReply::OrgUsers(u) if u.len() == 3));
    assert!(org_failed(org_ask(&mut store, dee, AccountReq::OrgUsers)), "only admins list everyone");
}

/// Teams: only admins make them and choose who is in them; a team's members edit its files and
/// see them listed, others don't; a file's owner moves it into a team they are in; deleting a team
/// sends its files back to their owners' drafts.
#[test]
fn team_members_edit_their_teams_files_and_a_deleted_team_returns_them() {
    let dir = TempDir::new("teams");
    let mut store = crate::store::Store::open(dir.path(), config(dir.path()).store()).unwrap();
    let (ada, ada_s) = org_account(&mut store, Some(Seat::Admin), "ada@example.com");
    let (dee, dee_s) = org_account(&mut store, Some(Seat::Edit), "dee@example.com");
    let (vic, vic_s) = org_account(&mut store, Some(Seat::Edit), "vic@example.com");
    let (ada, dee, vic) = ((ada, ada_s.as_str()), (dee, dee_s.as_str()), (vic, vic_s.as_str()));
    let brand = AccountReq::CreateTeam { name: "Brand".into() };
    assert!(org_failed(org_ask(&mut store, dee, brand.clone())), "only admins make teams");
    let AccountReply::Team(brand) = org_ask(&mut store, ada, brand) else { panic!("no team") };
    assert!(org_failed(org_ask(&mut store, ada, AccountReq::CreateTeam { name: "brand".into() })), "names are unique");
    let join = |user: u64, member: bool| AccountReq::SetTeamMember { team: brand.id.clone(), user, member };
    assert!(org_failed(org_ask(&mut store, dee, join(dee.0, true))));
    assert_eq!(org_ask(&mut store, ada, join(dee.0, true)), AccountReply::Done);
    let AccountReply::Published { file: logo } = org_publish(&mut store, dee, "Logo") else { panic!() };
    let team_files = AccountReq::TeamFiles { team: brand.id.clone() };
    let into = AccountReq::MoveFile { file: logo.clone(), team: Some(brand.id.clone()) };
    assert!(org_failed(org_ask(&mut store, vic, team_files.clone())), "not in the team");
    assert!(org_failed(org_ask(&mut store, vic, into.clone())), "not theirs");
    assert_eq!(org_ask(&mut store, dee, into), AccountReply::Done);
    assert!(matches!(org_ask(&mut store, dee, team_files), AccountReply::Files(f) if f.len() == 1 && f[0].file == logo));
    assert_eq!(org_access(&mut store, vic, &logo), None, "outside the team, not shared");
    assert_eq!(org_ask(&mut store, ada, join(vic.0, true)), AccountReply::Done);
    assert_eq!(org_access(&mut store, vic, &logo), Some(Access::Edit), "a member edits the team's files");
    let AccountReply::Org { teams, .. } = org_ask(&mut store, vic, AccountReq::Org) else { panic!() };
    assert!(teams.len() == 1 && teams[0].member && teams[0].members == 3, "{teams:?}");
    assert_eq!(org_ask(&mut store, ada, AccountReq::DeleteTeam { team: brand.id.clone() }), AccountReply::Done);
    assert_eq!(org_access(&mut store, vic, &logo), None);
    assert_eq!(org_access(&mut store, dee, &logo), Some(Access::Edit), "still the owner's");
}

/// The app makes a file straight into the team you work in (`account.publish {team}`). A team
/// that refuses it leaves the file, kept, in your drafts, and the answer says so.
#[test]
fn the_app_makes_a_file_in_your_team_or_says_why_it_stayed_in_drafts() {
    use serde_json::json;
    let dir = TempDir::new("publish-team");
    let mut server = crate::start(&config(dir.path())).unwrap();
    let url = format!("ws://{}/", server.addr());
    let made = manage::request(
        &Endpoint::plain(server.addr().to_string()),
        &key(dir.path()),
        vec![Admin::CreateInvite { admin: true }],
        &NetLimits::default(),
        Duration::from_secs(5),
    );
    let AdminReply::Invite { code, .. } = made.unwrap().remove(0) else { panic!() };
    let mut ada = crate::test_util::session("Ada");
    ada.execute("account.join", &json!({"server": url, "code": code, "email": "ada@example.com", "name": "Ada", "password": "a long password"}))
        .unwrap();
    let team = ada.execute("account.createTeam", &json!({"server": url, "name": "Brand"})).unwrap()["team"]["id"].as_str().unwrap().to_string();
    let into = ada.execute("account.publish", &json!({"server": url, "name": "Logo", "team": team})).unwrap();
    assert_eq!(into["team"], json!(team));
    let listed = ada.execute("account.teamFiles", &json!({"server": url, "team": team})).unwrap();
    assert!(listed.to_string().contains(into["file"].as_str().unwrap()), "in the team: {listed}");
    let kept = ada.execute("account.publish", &json!({"server": url, "name": "Draft", "team": "no-such-team"})).unwrap();
    assert!(kept["teamError"].is_string() && kept["file"].is_string(), "{kept}");
    server.stop();
}
