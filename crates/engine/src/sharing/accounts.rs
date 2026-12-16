//! Accounts on a figcraft-server: signing in with an email and a password (or making an account
//! with an admin's invite), the files shared with you, opening them under your account's name,
//! publishing a file you own, sharing it with people by email, and, for admins, invites and
//! accounts. The session's token is kept in the preferences, one per server (a password never
//! is); it signs in as you, so it never shows in what commands return or in the links shown.
//!
//! The server does the checking ([`figcraft_collab::message::AccountReq`]); these commands send
//! its requests through the app's link ([`NetRequest::Account`]) and keep what it says.

use figcraft_collab::message::{
    ACCOUNT_TOKEN, Access, AccountAuth, AccountFile, AccountReply, AccountReq, AccountUser, ImageBytes, Member, OrgUser, RecentFile, Seat, TeamInfo,
    VersionInfo,
};
use figcraft_collab::{Change, Replica};
use std::sync::Arc;

use figcraft_doc::Document;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cmd::CommandSpec;
use crate::live::{Live, NetReply, NetRequest, SessionId};
use crate::params::{boolean, num, req_string, string};
use crate::{EngineError, Result, Session, bad, spec};

/// The most servers one is signed in to at once.
pub const MAX_SIGNED_IN: usize = 20;

/// Signed in to a server: its address, the session's token and who.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedIn {
    pub server: String,
    /// The session's token: it signs in as this account (a password, in effect).
    pub token: String,
    pub id: u64,
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub admin: bool,
}

impl std::fmt::Debug for SignedIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignedIn").field("server", &self.server).field("email", &self.email).field("admin", &self.admin).finish_non_exhaustive()
    }
}

impl SignedIn {
    /// What commands show of it (never the token).
    pub fn shown(&self) -> Value {
        json!({"server": self.server, "id": self.id, "email": self.email, "name": self.name, "admin": self.admin})
    }
}

/// Use the session `token` on `server` (an agent token from `figcraft-cli account login`, or
/// `FIGCRAFT_TOKEN`), and make that server the default for `account.*` and `collab.*` commands.
/// Who it is fills in on the first request.
pub fn use_token(prefs: &mut crate::Prefs, server: &str, token: &str) {
    let server = crate::online::plain_server(server);
    prefs.accounts.retain(|a| !crate::online::same_server(&a.server, &server));
    prefs
        .accounts
        .insert(0, SignedIn { server: server.clone(), token: token.to_string(), id: 0, email: String::new(), name: String::new(), admin: false });
    prefs.publish_server = server;
}

/// What asking as nobody says.
const SIGN_IN_FIRST: &str = "sign in to this server first (account.signIn), or make an account with an invite (account.join)";

/// The server a command means: its `server`, else the one in Preferences.
fn server_of(s: &Session, cmd: &str, p: &Value) -> Result<String> {
    let server = string(p, "server").unwrap_or_else(|| s.prefs.publish_server.clone());
    let server = crate::online::plain_server(&server);
    if server.is_empty() {
        return Err(bad(cmd, "give the server's address (`server`, ws:// or wss://), or choose one in Preferences"));
    }
    Ok(server)
}

/// Where one is signed in to `server`.
fn signed_in<'a>(s: &'a Session, server: &str) -> Option<&'a SignedIn> {
    s.prefs.accounts.iter().find(|a| crate::online::same_server(&a.server, server))
}

/// Ask the server at `server` with `auth`: who it says is signed in and its answers to `reqs`.
fn ask(s: &mut Session, server: &str, auth: AccountAuth, reqs: Vec<AccountReq>) -> Result<(AccountUser, String, Vec<AccountReply>)> {
    let req = NetRequest::Account { server: server.to_string(), auth, reqs };
    match s.net(req)?.0 {
        NetReply::Account(Ok((AccountReply::SignedIn { token, user }, replies))) => Ok((user, token, replies)),
        NetReply::Account(Ok((other, _))) => Err(EngineError::Other(format!("the server answered {other:?} instead of signing in"))),
        NetReply::Account(Err(why)) => Err(EngineError::Other(why)),
        _ => Err(EngineError::Other("the server answered something else".into())),
    }
}

/// Keep (or replace) the session for `server`; the preferences are kept at once when it changed.
fn remember(s: &mut Session, server: &str, token: String, user: &AccountUser) {
    let now = SignedIn { server: server.to_string(), token, id: user.id, email: user.email.clone(), name: user.name.clone(), admin: user.admin };
    if s.prefs.accounts.first() == Some(&now) {
        return;
    }
    s.prefs.accounts.retain(|a| !crate::online::same_server(&a.server, server));
    s.prefs.accounts.insert(0, now);
    s.prefs.accounts.truncate(MAX_SIGNED_IN);
    s.prefs_unsaved = true;
}

/// Forget the session for `server` (signed out, or the server ended it); kept at once.
fn forget(s: &mut Session, server: &str) {
    let before = s.prefs.accounts.len();
    s.prefs.accounts.retain(|a| !crate::online::same_server(&a.server, server));
    s.prefs_unsaved |= s.prefs.accounts.len() != before;
}

/// Send `reqs` as the account signed in to the command's server: the replies, each `Failed` turned
/// into an error. A session the server ended is forgotten.
fn as_me(s: &mut Session, cmd: &str, p: &Value, reqs: Vec<AccountReq>) -> Result<(String, Vec<AccountReply>)> {
    let server = server_of(s, cmd, p)?;
    let token = signed_in(s, &server).map(|a| a.token.clone()).ok_or_else(|| bad(cmd, SIGN_IN_FIRST))?;
    match ask(s, &server, AccountAuth::Session { token: token.clone() }, reqs) {
        Ok((user, _, replies)) => {
            // Name or role changes show at once.
            remember(s, &server, token, &user);
            if let Some(AccountReply::Failed { reason }) = replies.iter().find(|r| matches!(r, AccountReply::Failed { .. })) {
                return Err(EngineError::Other(reason.clone()));
            }
            Ok((server, replies))
        }
        Err(e) => {
            // Signed out, disabled, a reset password or an ended token: the session is gone.
            if e.to_string().contains("signed out") {
                forget(s, &server);
            }
            Err(e)
        }
    }
}

fn file_json(f: &AccountFile) -> Value {
    json!({"file": f.file, "name": f.name, "access": f.access.id(), "owner": f.owner, "updated": f.updated})
}

fn recent_json(f: &RecentFile) -> Value {
    json!({"file": f.file, "name": f.name, "access": f.access.id(), "owner": f.owner, "updated": f.updated, "opened": f.opened})
}

fn member_json(m: &Member) -> Value {
    json!({"user": m.user, "email": m.email, "name": m.name, "access": m.access.id(), "owner": m.owner})
}

fn user_json(u: &AccountUser) -> Value {
    json!({"id": u.id, "email": u.email, "name": u.name, "admin": u.admin, "disabled": u.disabled})
}

/// The join link that opens `file` on `server` with session `token`.
fn account_link(server: &str, file: &str, token: &str) -> String {
    format!("figcraft://join?server={server}&file={file}&token={ACCOUNT_TOKEN}{token}")
}

fn sign_in(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.signIn";
    let server = server_of(s, CMD, p)?;
    let auth = AccountAuth::Password { email: req_string(CMD, p, "email")?, password: req_string(CMD, p, "password")? };
    let (user, token, _) = ask(s, &server, auth, vec![])?;
    remember(s, &server, token, &user);
    Ok(json!({"server": server, "user": user_json(&user)}))
}

fn join_with_invite(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.join";
    let server = server_of(s, CMD, p)?;
    let auth = AccountAuth::Invite {
        code: req_string(CMD, p, "code")?.trim().to_string(),
        email: req_string(CMD, p, "email")?,
        name: req_string(CMD, p, "name")?,
        password: req_string(CMD, p, "password")?,
    };
    let (user, token, _) = ask(s, &server, auth, vec![])?;
    remember(s, &server, token, &user);
    Ok(json!({"server": server, "user": user_json(&user)}))
}

fn sign_out(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.signOut";
    let server = server_of(s, CMD, p)?;
    if signed_in(s, &server).is_none() {
        return Err(bad(CMD, "you aren't signed in to this server"));
    }
    // The server ends the session; it is forgotten here either way.
    let ended = as_me(s, CMD, p, vec![AccountReq::SignOut]).is_ok();
    forget(s, &server);
    Ok(json!({"signedOut": true, "serverEnded": ended}))
}

fn status(s: &mut Session, _: &Value) -> Result<Value> {
    Ok(json!({"accounts": s.prefs.accounts.iter().map(SignedIn::shown).collect::<Vec<_>>()}))
}

/// The files you may open, each with `shared` (someone besides its owner may open it) when the
/// server says who may: Home ▸ Drafts lists your files shared with no one, Team the shared ones.
/// Who may open each file is asked in one more exchange; an account that may not ask (an agent's
/// token), or a file gone in between, leaves `shared` out rather than failing the list.
fn files(s: &mut Session, p: &Value) -> Result<Value> {
    let (server, replies) = as_me(s, "account.files", p, vec![AccountReq::Files])?;
    let Some(AccountReply::Files(files)) = replies.first() else { return Err(EngineError::Other("the server answered something else".into())) };
    let mut out: Vec<Value> = files.iter().map(file_json).collect();
    if !files.is_empty() {
        let asks = files.iter().map(|f| AccountReq::Members { file: f.file.clone() }).collect();
        if let Ok((_, members)) = as_me(s, "account.files", &json!({"server": server}), asks) {
            for (f, reply) in out.iter_mut().zip(&members) {
                if let AccountReply::Members(list) = reply {
                    f["shared"] = json!(list.iter().any(|m| !m.owner));
                }
            }
        }
    }
    Ok(json!({"server": server, "files": out}))
}

/// The files you opened lately on the server, last opened first (your own opens only, an admin's
/// too). A server from before Recents can't read the request: the command fails.
fn recent(s: &mut Session, p: &Value) -> Result<Value> {
    let limit = num(p, "limit").filter(|n| *n >= 1.0).map_or(20, |n| n.min(50.0) as u32);
    let (server, replies) = as_me(s, "account.recent", p, vec![AccountReq::Recent { limit }])?;
    let Some(AccountReply::Recent(files)) = replies.first() else { return Err(EngineError::Other("the server answered something else".into())) };
    Ok(json!({"server": server, "files": files.iter().map(recent_json).collect::<Vec<_>>()}))
}

/// Join `file` on `server` with the session `token` for command `cmd`: the new session, which
/// knows the file it opens before the server answers.
fn join(s: &mut Session, cmd: &str, server: &str, file: &str, token: &str) -> Result<SessionId> {
    // A copy this computer kept opens at once and only what changed since comes from the server.
    let kept = s.live.kept_file(server, file).and_then(|k| {
        figcraft_collab::Client::from_kept(k).map_err(|e| log::warn!("a kept copy of a team file couldn't open ({e}); the server's is used")).ok()
    });
    let resume = kept.as_ref().map(figcraft_collab::Client::resume);
    let id = crate::live::start_join(s, cmd, &account_link(server, file, token), None, None, resume)?;
    if let Some(live) = s.live.sessions_mut().find(|l| l.id == id) {
        live.account = Some((server.to_string(), file.to_string()));
    }
    if let Some(client) = kept {
        s.live_open_kept(id, client);
    }
    Ok(id)
}

/// Bring document `uid` (when it is open) to the front: where it is in the tabs.
fn to_front(s: &mut Session, uid: Option<u64>) -> Option<usize> {
    let document = uid.and_then(|u| s.docs.iter().position(|d| d.uid == u));
    if let Some(d) = document {
        s.active = d;
    }
    document
}

fn open(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.open";
    let server = server_of(s, CMD, p)?;
    let file = req_string(CMD, p, "file")?.trim().to_string();
    let token = signed_in(s, &server).map(|a| a.token.clone()).ok_or_else(|| bad(CMD, SIGN_IN_FIRST))?;
    let brief = |session: SessionId, status: &str, document: Option<usize>, open: bool| json!({"server": server, "file": file, "session": session, "status": status, "document": document, "alreadyOpen": open});
    let this = |l: &&Live| account_file(l).is_some_and(|(at, f)| f == file && crate::online::same_server(&at, &server));
    // In it already, or on the way: its tab comes to the front (as with `collab.openFile`).
    let open = s.live.iter().filter(this).find(|l| l.status.active()).map(|l| (l.id, l.status.id(), l.doc_uid));
    if let Some((id, status, uid)) = open {
        let document = to_front(s, uid);
        return Ok(brief(id, status, document, true));
    }
    // One that couldn't go on is joined again in its tab, as you are signed in now (what you did
    // there meanwhile goes out); any other that failed gives way to a new join.
    let stale: Vec<(SessionId, bool, Option<u64>)> = s.live.iter().filter(this).map(|l| (l.id, l.rejoinable(), l.doc_uid)).collect();
    let link = account_link(&server, &file, &token);
    let mut again = None;
    for (id, rejoinable, uid) in stale {
        if rejoinable && again.is_none() {
            let document = to_front(s, uid);
            crate::live::rejoin(s, CMD, id, &link)?;
            again = Some((id, document));
        } else {
            s.live.end(id);
        }
    }
    let (session, document) = match again {
        Some(rejoined) => rejoined,
        None => (join(s, CMD, &server, &file, &token)?, None),
    };
    Ok(brief(session, "connecting", document, false))
}

/// How many picture bytes go in one message when a file is put on the server.
const PICTURES_PER_PART: usize = 16 << 20;

/// A file's upload: its snapshot with the pictures taken out (stubs in their place) and the
/// pictures in parts of about [`PICTURES_PER_PART`]. A part or snapshot is left empty once sent:
/// when the command runs again its request is rebuilt from the empty one, which is all it takes to
/// recognise the answer to it.
struct Upload {
    stubbed: Vec<Change>,
    parts: Vec<Vec<(String, Arc<Vec<u8>>)>>,
}

/// Build `doc`'s upload. The pictures are taken out of a copy of `doc` before it becomes changes,
/// and each part holds its pictures' bytes as `doc` shares them: a part is copied into a message
/// only when it is sent, so a file with gigabytes of pictures doesn't hold them a second time (or
/// as base64 text). Still costs about the document's layers again, so a command run in the
/// background builds it once and keeps it for its next runs (`Session::job_cache_put`).
fn build_upload(cmd: &str, doc: &Document) -> Result<Upload> {
    let mut light = doc.clone();
    let mut parts: Vec<Vec<(String, Arc<Vec<u8>>)>> = Vec::new();
    let mut size = PICTURES_PER_PART;
    figcraft_collab::images::take_out_of_document(&mut light, &mut |key, img| {
        if size + img.bytes.len() > PICTURES_PER_PART {
            parts.push(Vec::new());
            size = 0;
        }
        size += img.bytes.len();
        parts.last_mut().into_iter().for_each(|part| part.push((key.to_string(), img.bytes.clone())));
        Ok(())
    })
    .map_err(|e| bad(cmd, e.to_string()))?;
    let stubbed = Replica::new(light).snapshot().map_err(|e| bad(cmd, e.to_string()))?;
    Ok(Upload { stubbed, parts })
}

/// A part's pictures as a message carries them (copied: the part keeps them until the server has
/// taken them, so a part that didn't get through can be sent again).
fn part_message(part: &[(String, Arc<Vec<u8>>)]) -> Vec<ImageBytes> {
    part.iter().map(|(key, bytes)| ImageBytes { key: key.clone(), bytes: bytes.as_ref().clone() }).collect()
}

/// How many times a part of pictures is sent before the upload gives up: a large file sends many
/// parts over minutes, and one dropped connection shouldn't lose all of them. Sending a part again
/// is harmless (the server keeps a picture under its content's hash).
const PART_TRIES: usize = 3;

/// Send `up`'s part `i`, again after a connection that failed; emptied once the server took it.
/// `Some(reason)`: the server refused it (not tried again); an error: the answer is on its way
/// ([`EngineError::Waiting`]), or the connection failed every try.
fn put_part(s: &mut Session, server: &str, token: &str, up: &mut Upload, i: usize) -> Result<Option<String>> {
    let mut tries_left = PART_TRIES;
    loop {
        tries_left -= 1;
        let pictures = part_message(&up.parts[i]);
        match ask(s, server, AccountAuth::Session { token: token.to_string() }, vec![AccountReq::PutPictures { pictures }]) {
            Ok((_, _, replies)) => {
                if let Some(AccountReply::Failed { reason }) = replies.into_iter().find(|r| matches!(r, AccountReply::Failed { .. })) {
                    return Ok(Some(reason));
                }
                up.parts[i].clear();
                return Ok(None);
            }
            Err(EngineError::Waiting) => return Err(EngineError::Waiting),
            Err(e) if tries_left == 0 => return Err(e),
            Err(e) => log::warn!("a part of the file's pictures didn't reach the server ({e}); sending it again"),
        }
    }
}

/// Put `doc` on the server as file `name`: its pictures first, in parts of about
/// [`PICTURES_PER_PART`], then the snapshot with stubs, so no one message carries a big file
/// whole. A server that doesn't answer the first part (one from before parts can't read it) gets
/// the snapshot whole, as before.
fn publish_in_parts(s: &mut Session, cmd: &str, p: &Value, name: String, doc: &Document) -> Result<(String, Vec<AccountReply>)> {
    let mut up = match s.job_cache_take::<Upload>() {
        Some(up) => up,
        None => build_upload(cmd, doc)?,
    };
    let sent = send_upload(s, cmd, p, name, doc, &mut up);
    s.job_cache_put(up);
    sent
}

fn send_upload(s: &mut Session, cmd: &str, p: &Value, name: String, doc: &Document, up: &mut Upload) -> Result<(String, Vec<AccountReply>)> {
    if up.parts.is_empty() {
        return as_me(s, cmd, p, vec![AccountReq::Publish { name, snapshot: std::mem::take(&mut up.stubbed) }]);
    }
    let server = server_of(s, cmd, p)?;
    let token = signed_in(s, &server).map(|a| a.token.clone()).ok_or_else(|| bad(cmd, SIGN_IN_FIRST))?;
    match put_part(s, &server, &token, up, 0) {
        Ok(None) => {}
        Ok(Some(reason)) => return Err(EngineError::Other(reason)),
        Err(EngineError::Waiting) => return Err(EngineError::Waiting),
        // A server from before parts can't take one: it gets the snapshot whole, as before.
        Err(_) => {
            let snapshot = Replica::new(doc.clone()).snapshot().map_err(|e| bad(cmd, e.to_string()))?;
            return as_me(s, cmd, p, vec![AccountReq::Publish { name, snapshot }]);
        }
    }
    for i in 1..up.parts.len() {
        if let Some(reason) = put_part(s, &server, &token, up, i)? {
            return Err(EngineError::Other(reason));
        }
    }
    as_me(s, cmd, p, vec![AccountReq::Publish { name, snapshot: std::mem::take(&mut up.stubbed) }])
}

/// A file whose layers use pictures it hasn't got (more than FigCraft reads from one file: they
/// stayed in the file on disk) isn't put on the server: its copy there would lose them for good.
fn refuse_missing_pictures(doc: &Document) -> Result<()> {
    let missing = figcraft_doc::used_images(doc).into_iter().filter(|key| !doc.images.contains_key(key)).count();
    if missing == 0 {
        return Ok(());
    }
    Err(EngineError::Other(format!(
        "This file wasn't put on your team's server: {missing} of the pictures it uses weren't loaded (FigCraft reads up to 4 GB of pictures from one file), and the copy there would be missing them. The file on your computer still has them."
    )))
}

fn publish(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.publish";
    let (doc, draft) = s.ds().map(|ds| (ds.doc.clone(), ds.uid))?;
    let name = string(p, "name").unwrap_or_else(|| doc.name.clone());
    let team = string(p, "team").filter(|t| !t.is_empty());
    refuse_missing_pictures(&doc)?;
    let (server, replies) = publish_in_parts(s, CMD, p, name, &doc)?;
    let Some(AccountReply::Published { file }) = replies.first().cloned() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    // Into the team before it opens, so it opens as the team's file. The file is kept either way:
    // a refusal (taken out of the team meanwhile, a viewer's seat) leaves it in your Drafts, and
    // says so (`teamError`) rather than failing a save that happened.
    let moved = team.map(|team| {
        let req = AccountReq::MoveFile { file: file.clone(), team: Some(team.clone()) };
        as_me(s, CMD, &json!({"server": server}), vec![req]).map(|_| team).map_err(|e| e.to_string())
    });
    // The file becomes the server's in its own tab: the server's copy arrives there (with what
    // changed meanwhile merged in), so there is one tab and what anyone changes syncs. A tab
    // closed meanwhile gets the server's copy in a tab of its own.
    let token = signed_in(s, &server).map(|a| a.token.clone()).ok_or_else(|| bad(CMD, SIGN_IN_FIRST))?;
    let id = join(s, CMD, &server, &file, &token)?;
    if s.docs.iter().any(|d| d.uid == draft)
        && let Some(live) = s.live.sessions_mut().find(|l| l.id == id)
    {
        live.doc_uid = Some(draft);
        live.tab = Some(draft);
        live.adopt = Some(doc);
    }
    let mut out = json!({"server": server, "file": file, "document": draft});
    match moved {
        Some(Ok(team)) => out["team"] = json!(team),
        Some(Err(why)) => out["teamError"] = json!(why),
        None => {}
    }
    Ok(out)
}

/// `account.useTeam`: the team you work in on a server (kept in the preferences), or none.
fn use_team(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.useTeam";
    let server = server_of(s, CMD, p)?;
    match string(p, "team").filter(|t| !t.is_empty()) {
        Some(team) => s.prefs.current_teams.insert(server.clone(), team),
        None => s.prefs.current_teams.remove(&server),
    };
    Ok(json!({"server": server, "team": s.prefs.current_teams.get(&server)}))
}

fn members(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.members";
    let file = req_string(CMD, p, "file")?.trim().to_string();
    let (_, replies) = as_me(s, CMD, p, vec![AccountReq::Members { file }])?;
    let Some(AccountReply::Members(m)) = replies.first() else { return Err(EngineError::Other("the server answered something else".into())) };
    Ok(json!({"members": m.iter().map(member_json).collect::<Vec<_>>()}))
}

fn share(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.share";
    let file = req_string(CMD, p, "file")?.trim().to_string();
    let email = req_string(CMD, p, "email")?;
    let access = match req_string(CMD, p, "access")?.trim() {
        "none" | "remove" => None,
        a => Some(Access::parse(a).ok_or_else(|| bad(CMD, "`access` is edit, comment, view or none"))?),
    };
    // An email with no account: an admin's share makes an invite for it (`invite`: its code, to
    // send on), and its account gets the file once it is made.
    as_me(s, CMD, p, vec![AccountReq::SetMember { file: file.clone(), email, access }, AccountReq::Members { file }]).map(|(server, r)| {
        let mut out = match r.get(1) {
            Some(AccountReply::Members(m)) => json!({"members": m.iter().map(member_json).collect::<Vec<_>>()}),
            _ => json!({"done": true}),
        };
        if let Some(AccountReply::Invite { id, code }) = r.first() {
            out["invite"] = json!({"id": id, "code": code, "server": server});
        }
        out
    })
}

fn invite(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.invite";
    // With a seat, the server makes the account with it; without one (and on a server from before
    // seats), an admin's invite makes an admin and any other a viewer.
    let seat = string(p, "seat").map(|v| Seat::parse(&v).ok_or_else(|| bad(CMD, "`seat` is view, edit or admin"))).transpose()?;
    let admin = seat.map_or_else(|| boolean(p, "admin").unwrap_or(false), |seat| seat == Seat::Admin);
    let req = seat.map_or(AccountReq::CreateInvite { admin }, |seat| AccountReq::CreateSeatInvite { seat });
    let (server, replies) = as_me(s, CMD, p, vec![req])?;
    let Some(AccountReply::Invite { id, code }) = replies.first() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    let seat = seat.unwrap_or(if admin { Seat::Admin } else { Seat::View });
    Ok(json!({"server": server, "id": id, "code": code, "admin": admin, "seat": seat.id()}))
}

fn team_json(t: &TeamInfo) -> Value {
    json!({"id": t.id, "name": t.name, "members": t.members, "member": t.member})
}

fn org_user_json(u: &OrgUser) -> Value {
    json!({"id": u.id, "email": u.email, "name": u.name, "seat": u.seat.id(), "disabled": u.disabled})
}

/// An account id param (`key`), as the server's lists give it.
fn account_id(cmd: &str, p: &Value, key: &str) -> Result<u64> {
    num(p, key).filter(|n| *n >= 0.0 && n.fract() == 0.0).map(|n| n as u64).ok_or_else(|| bad(cmd, format!("`{key}` is an account's id")))
}

/// Your seat and teams, each with the ids of its files (one more batch of asks, so Home can tell
/// your drafts and the files shared with you from the teams' files).
fn org(s: &mut Session, p: &Value) -> Result<Value> {
    let (server, replies) = as_me(s, "account.org", p, vec![AccountReq::Org])?;
    let Some(AccountReply::Org { seat, teams }) = replies.first() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    let mut out: Vec<Value> = teams.iter().map(team_json).collect();
    if !teams.is_empty() {
        let asks = teams.iter().map(|t| AccountReq::TeamFiles { team: t.id.clone() }).collect();
        let (_, lists) = as_me(s, "account.org", &json!({"server": server}), asks)?;
        for (t, reply) in out.iter_mut().zip(&lists) {
            if let AccountReply::Files(files) = reply {
                t["files"] = json!(files.iter().map(|f| f.file.clone()).collect::<Vec<_>>());
            }
        }
    }
    Ok(json!({"server": server, "seat": seat.id(), "teams": out}))
}

/// The accounts a request lists (`account.orgUsers`, `account.teamMembers`).
fn org_users(s: &mut Session, cmd: &str, p: &Value, req: AccountReq) -> Result<Value> {
    let (server, replies) = as_me(s, cmd, p, vec![req])?;
    let Some(AccountReply::OrgUsers(list)) = replies.first() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    Ok(json!({"server": server, "users": list.iter().map(org_user_json).collect::<Vec<_>>()}))
}

fn set_seat(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.setSeat";
    let id = account_id(CMD, p, "id")?;
    let seat = string(p, "seat").and_then(|v| Seat::parse(&v)).ok_or_else(|| bad(CMD, "`seat` is view, edit or admin"))?;
    simple(s, CMD, p, AccountReq::SetSeat { user: id, seat })
}

fn create_team(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.createTeam";
    let name = req_string(CMD, p, "name")?;
    let (server, replies) = as_me(s, CMD, p, vec![AccountReq::CreateTeam { name }])?;
    let Some(AccountReply::Team(team)) = replies.first() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    Ok(json!({"server": server, "team": team_json(team)}))
}

fn team_files(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.teamFiles";
    let team = req_string(CMD, p, "team")?;
    let (server, replies) = as_me(s, CMD, p, vec![AccountReq::TeamFiles { team: team.clone() }])?;
    let Some(AccountReply::Files(files)) = replies.first() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    Ok(json!({"server": server, "team": team, "files": files.iter().map(file_json).collect::<Vec<_>>()}))
}

fn move_file(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.moveFile";
    let file = req_string(CMD, p, "file")?;
    let team = string(p, "team").filter(|t| !t.is_empty());
    simple(s, CMD, p, AccountReq::MoveFile { file, team })
}

fn invites(s: &mut Session, p: &Value) -> Result<Value> {
    let (_, replies) = as_me(s, "account.invites", p, vec![AccountReq::Invites])?;
    let Some(AccountReply::Invites(list)) = replies.first() else { return Err(EngineError::Other("the server answered something else".into())) };
    Ok(json!({"invites": list.iter().map(|i| json!({"id": i.id, "admin": i.admin, "created": i.created, "expires": i.expires})).collect::<Vec<_>>()}))
}

fn users(s: &mut Session, p: &Value) -> Result<Value> {
    let (_, replies) = as_me(s, "account.users", p, vec![AccountReq::Users])?;
    let Some(AccountReply::Users(list)) = replies.first() else { return Err(EngineError::Other("the server answered something else".into())) };
    Ok(json!({"users": list.iter().map(user_json).collect::<Vec<_>>()}))
}

fn set_user(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.setUser";
    let id = num(p, "id").filter(|n| *n >= 0.0 && n.fract() == 0.0).ok_or_else(|| bad(CMD, "`id` is an account's id (account.users)"))? as u64;
    let (admin, disabled) = (boolean(p, "admin"), boolean(p, "disabled"));
    if admin.is_none() && disabled.is_none() {
        return Err(bad(CMD, "say `admin` or `disabled` (true or false)"));
    }
    as_me(s, CMD, p, vec![AccountReq::SetUser { id, admin, disabled }]).map(|_| json!({"done": true}))
}

/// What a version preview of the server's history is called (its id follows): the version panel
/// restores it with `account.restoreVersion`, not from the file's own history.
pub const SERVER_VERSION: &str = "server:";

/// The server and file the active tab was opened from with an account, if it was.
pub fn active_file(s: &Session) -> Option<(String, String)> {
    linked_file(s.live())
}

/// The server and file session `live` joined with an account, as the server's welcome says.
fn linked_file(live: &Live) -> Option<(String, String)> {
    let info = live.info.as_ref()?;
    let query = info.link.split_once('?')?.1;
    let field = |key: &str| query.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('=')).map(str::to_string);
    field("token").filter(|t| t.starts_with(ACCOUNT_TOKEN))?;
    // The session's own address is the server's (the link may name its host only).
    Some((crate::online::plain_server(&info.url), field("file")?))
}

/// The server and file session `live` opens with an account, if it does: from the start for one
/// `account.open` or `account.publish` started, else once the server welcomed it.
pub fn account_file(live: &Live) -> Option<(String, String)> {
    live.account.clone().or_else(|| linked_file(live))
}

/// Who you are in the active document's session when it was opened with an account: the name its
/// server gave you there (the account's, or "<label> for <name>" for an agent token), whatever
/// Preferences or an AI agent's client call you. `None` in any other session, or none.
pub fn account_name(s: &Session) -> Option<String> {
    let live = s.live();
    account_file(live)?;
    live.info.as_ref().map(|i| i.name.trim().to_string()).filter(|n| !n.is_empty())
}

/// The file a history command means: its `server` and `file`, else the active tab's.
fn history_of(s: &Session, cmd: &str, p: &Value) -> Result<(Value, String)> {
    if let Some(file) = string(p, "file") {
        return Ok((json!({"server": server_of(s, cmd, p)?}), file.trim().to_string()));
    }
    let (server, file) =
        active_file(s).ok_or_else(|| bad(cmd, "open a file from your team's server (account.open), or give its `server` and `file`"))?;
    Ok((json!({"server": server}), file))
}

fn me(s: &mut Session, p: &Value) -> Result<Value> {
    let (server, _) = as_me(s, "account.me", p, vec![AccountReq::Me])?;
    let shown = signed_in(s, &server).map(SignedIn::shown).unwrap_or(Value::Null);
    Ok(json!({"server": server, "user": shown}))
}

fn agent_token(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.agentToken";
    let access = match string(p, "access") {
        Some(a) => Access::parse(&a).ok_or_else(|| bad(CMD, "`access` is edit, comment or view"))?,
        None => Access::Edit,
    };
    let label = string(p, "label").unwrap_or_default();
    let (server, replies) = as_me(s, CMD, p, vec![AccountReq::CreateAgentToken { access, label }])?;
    let Some(AccountReply::AgentToken { id, token, expires }) = replies.first() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    Ok(json!({"server": server, "id": id, "token": token, "access": access.id(), "expires": expires}))
}

fn agent_tokens(s: &mut Session, p: &Value) -> Result<Value> {
    let (_, replies) = as_me(s, "account.agentTokens", p, vec![AccountReq::AgentTokens])?;
    let Some(AccountReply::AgentTokens(list)) = replies.first() else { return Err(EngineError::Other("the server answered something else".into())) };
    let shown = |t: &figcraft_collab::message::AgentTokenInfo| json!({"id": t.id, "label": t.label, "access": t.access.id(), "created": t.created, "expires": t.expires});
    Ok(json!({"tokens": list.iter().map(shown).collect::<Vec<_>>()}))
}

fn reset_password(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.resetPassword";
    let id = num(p, "id").filter(|n| *n >= 0.0 && n.fract() == 0.0).ok_or_else(|| bad(CMD, "`id` is an account's id (account.users)"))? as u64;
    let (server, replies) = as_me(s, CMD, p, vec![AccountReq::ResetPassword { id }])?;
    let Some(AccountReply::ResetCode { code, expires }) = replies.first() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    Ok(json!({"server": server, "id": id, "code": code, "expires": expires}))
}

fn activity(s: &mut Session, p: &Value) -> Result<Value> {
    let limit = num(p, "limit").filter(|n| *n >= 1.0).map_or(100, |n| n.min(500.0) as u32);
    let (_, replies) = as_me(s, "account.activity", p, vec![AccountReq::Activity { limit }])?;
    let Some(AccountReply::Activity(list)) = replies.first() else { return Err(EngineError::Other("the server answered something else".into())) };
    let shown = |e: &figcraft_collab::message::ActivityEntry| json!({"time": e.time, "event": e.event, "who": e.who, "ip": e.ip, "detail": e.detail});
    Ok(json!({"events": list.iter().map(shown).collect::<Vec<_>>()}))
}

fn reset_with_code(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.reset";
    let server = server_of(s, CMD, p)?;
    let auth = AccountAuth::Reset { code: req_string(CMD, p, "code")?.trim().to_string(), password: req_string(CMD, p, "password")? };
    let (user, token, _) = ask(s, &server, auth, vec![])?;
    remember(s, &server, token, &user);
    Ok(json!({"server": server, "user": user_json(&user)}))
}

fn version_json(v: &VersionInfo) -> Value {
    json!({"id": v.id, "name": v.name, "description": v.description, "time": v.time, "auto": v.auto, "by": v.by, "editors": v.editors})
}

fn history_json(server: &Value, file: &str, replies: &[AccountReply]) -> Result<Value> {
    let Some(AccountReply::Versions(list)) = replies.last() else { return Err(EngineError::Other("the server answered something else".into())) };
    Ok(json!({"server": server["server"], "file": file, "versions": list.iter().map(version_json).collect::<Vec<_>>()}))
}

fn versions(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.versions";
    let (server, file) = history_of(s, CMD, p)?;
    let (_, replies) = as_me(s, CMD, &server, vec![AccountReq::Versions { file: file.clone() }])?;
    history_json(&server, &file, &replies)
}

fn save_server_version(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.saveVersion";
    let (server, file) = history_of(s, CMD, p)?;
    let name = string(p, "name").map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or_else(|| bad(CMD, "give the version a `name`"))?;
    let description = string(p, "description").unwrap_or_default();
    let req = AccountReq::SaveVersion { file: file.clone(), name, description };
    let (_, replies) = as_me(s, CMD, &server, vec![req])?;
    history_json(&server, &file, &replies)
}

fn change_server_version(s: &mut Session, cmd: &str, p: &Value, rename: bool) -> Result<Value> {
    let (server, file) = history_of(s, cmd, p)?;
    let id = req_string(cmd, p, "id")?;
    let req = if rename {
        let name = req_string(cmd, p, "name")?;
        AccountReq::RenameVersion { file: file.clone(), id, name, description: string(p, "description").unwrap_or_default() }
    } else {
        AccountReq::DeleteVersion { file: file.clone(), id }
    };
    let (_, replies) = as_me(s, cmd, &server, vec![req])?;
    history_json(&server, &file, &replies)
}

/// A version of the active tab's file from the server: what it says of it and its design.
fn fetch_version(s: &mut Session, cmd: &str, p: &Value) -> Result<(VersionInfo, std::sync::Arc<crate::Document>)> {
    let (server, file) = active_file(s).ok_or_else(|| bad(cmd, "open a file from your team's server first (account.open)"))?;
    let id = req_string(cmd, p, "id")?;
    let mut reqs = vec![AccountReq::Version { file: file.clone(), id: id.clone() }];
    // A restore is noted in the server's audit log.
    if cmd == "account.restoreVersion" {
        reqs.push(AccountReq::Restored { file, id });
    }
    let (_, replies) = as_me(s, cmd, &json!({"server": server}), reqs)?;
    let Some(AccountReply::Version { info, snapshot }) = replies.into_iter().next() else {
        return Err(EngineError::Other("the server answered something else".into()));
    };
    let replica = Replica::from_snapshot(snapshot).map_err(|e| EngineError::Other(format!("the version can't be read: {e}")))?;
    let mut doc = replica.document().clone();
    // The server keeps pictures apart: the ones the open file has already arrived fill the
    // version's stubs (one only an older version shows arrives once it is restored).
    if let Ok(open) = s.doc() {
        for (key, img) in doc.images.iter_mut().filter(|(_, i)| i.is_stub()) {
            if let Some(have) = open.images.get(key).filter(|h| !h.is_stub()) {
                *img = have.clone();
            }
        }
    }
    Ok((info, std::sync::Arc::new(doc)))
}

fn preview_server_version(s: &mut Session, p: &Value) -> Result<Value> {
    let (info, doc) = fetch_version(s, "account.previewVersion", p)?;
    let time = u64::try_from(info.time).unwrap_or(0);
    s.ds_mut()?.start_preview(&format!("{SERVER_VERSION}{}", info.id), &info.name, time, doc);
    Ok(version_json(&info))
}

fn restore_server_version(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "account.restoreVersion";
    // Refused before anything is asked or kept.
    if let Some(why) = s.live_read_only(s.ds()?.uid) {
        return Err(EngineError::Disabled(CMD.into(), why.into()));
    }
    let (info, doc) = fetch_version(s, CMD, p)?;
    let ds = s.ds_mut()?;
    // Restoring never loses work: the design as it was goes into this computer's history first,
    // and the server keeps it in its own as it would any edit.
    crate::cmd::file::keep_in_history(ds);
    crate::cmd::file::replace_design(ds, doc);
    Ok(version_json(&info))
}

fn simple(s: &mut Session, cmd: &str, p: &Value, req: AccountReq) -> Result<Value> {
    as_me(s, cmd, p, vec![req]).map(|_| json!({"done": true}))
}

/// The account commands.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        spec!(
            "account.signIn",
            "Sign in",
            "{server? (ws:// or wss://; default the server in Preferences), email, password}  signs in to the server's accounts and keeps the session (never the password) in the preferences: {server, user: {id, email, name, admin, disabled}}",
            false,
            sign_in
        ),
        spec!(
            "account.join",
            "Make an account with an invite",
            "{server?, code (the one-time invite code an admin gave you), email, name, password (at least 8 characters)}  makes your account and signs in: {server, user}",
            false,
            join_with_invite
        ),
        spec!("account.signOut", "Sign out", "{server?}  ends the session on the server and forgets it here", false, sign_out),
        spec!(
            "account.status",
            "Accounts signed in",
            "{}  the servers you are signed in to: {accounts: [{server, id, email, name, admin}]}",
            false,
            status
        ),
        spec!(
            "account.files",
            "Your files on the server",
            "{server?}  the files shared with your account (an admin: every file), most recently changed first: {server, files: [{file, name, access (edit|comment|view), owner, updated, shared? (someone besides its owner may open it; left out when the account may not ask who may, such as an agent)}]}",
            false,
            files
        ),
        spec!(
            "account.recent",
            "Your recent files on the server",
            "{server?, limit? (default 20, at most 50)}  the files you opened lately with your account (yours only, an admin's too), last opened first: {server, files: [{file, name, access (edit|comment|view), owner, updated, opened}]}",
            false,
            recent
        ),
        spec!(
            "account.open",
            "Open a file with your account",
            "{server?, file}  joins the file's session under your account's name, with what it may do there: {server, file, session, status, document, alreadyOpen}; a file open already (or on its way) comes to the front instead (alreadyOpen: true), and one whose session ended is joined again in its tab",
            false,
            open
        ),
        spec!(
            "account.publish",
            "Publish to your server",
            "{server?, name? (default the file's), team? (a team's id: the file goes into it)}  keeps a copy of the open file on the server, owned by your account, and opens it (in a tab of its own, live): {server, file, team?} (a team that refused the file: {teamError}, and the file stays in your drafts)",
            false,
            publish
        ),
        spec!(
            "account.members",
            "People with access",
            "{server?, file}  who may open the file (its owner first): {members: [{user, email, name, access, owner}]} (its owner or an admin asks)",
            false,
            members
        ),
        spec!(
            "account.share",
            "Share a file with someone",
            "{server?, file, email, access (edit|comment|view|none)}  lets the account with that email open the file with that access, or (none) no longer; whoever loses access is disconnected. Returns {members} (its owner or an admin asks)",
            false,
            share
        ),
        spec!("account.renameFile", "Rename a file on the server", "{server?, file, name} (its owner or an admin)", false, |s, p| {
            let req =
                AccountReq::RenameFile { file: req_string("account.renameFile", p, "file")?, name: req_string("account.renameFile", p, "name")? };
            simple(s, "account.renameFile", p, req)
        }),
        spec!(
            "account.removeFile",
            "Delete a file from the server",
            "{server?, file}  deletes it for everyone (its owner or an admin)",
            false,
            |s, p| {
                let req = AccountReq::RemoveFile { file: req_string("account.removeFile", p, "file")? };
                simple(s, "account.removeFile", p, req)
            }
        ),
        spec!("account.changePassword", "Change your password", "{server?, old, new}  your other sessions end", false, |s, p| {
            let req = AccountReq::ChangePassword {
                old: req_string("account.changePassword", p, "old")?,
                new: req_string("account.changePassword", p, "new")?,
            };
            simple(s, "account.changePassword", p, req)
        }),
        spec!(
            "account.invite",
            "Invite someone",
            "{server?, seat? (view|edit|admin: the account's seat), admin? (bool, without seat: an admin, else a viewer)}  a one-time code that makes an account, good for 7 days: {server, id, code, admin, seat} (admins)",
            false,
            invite
        ),
        spec!(
            "account.invites",
            "Open invites",
            "{server?}  the invites not used yet: {invites: [{id, admin, created, expires}]} (admins)",
            false,
            invites
        ),
        spec!("account.revokeInvite", "Withdraw an invite", "{server?, id} (admins)", false, |s, p| {
            let req = AccountReq::RevokeInvite { id: req_string("account.revokeInvite", p, "id")? };
            simple(s, "account.revokeInvite", p, req)
        }),
        spec!(
            "account.users",
            "Accounts on the server",
            "{server?}  every account: {users: [{id, email, name, admin, disabled}]} (admins)",
            false,
            users
        ),
        spec!(
            "account.setUser",
            "Change an account",
            "{server?, id, admin? (bool), disabled? (bool)}  makes an account an admin or not, or disables it (its sessions end) or enables it again; not your own, and the server keeps one admin (admins)",
            false,
            set_user
        ),
        spec!(
            "account.me",
            "Who you are on the server",
            "{server?}  checks the session with the server: {server, user: {server, id, email, name, admin}}",
            false,
            me
        ),
        spec!(
            "account.agentToken",
            "Make a token for an agent",
            "{server?, access? (edit|comment|view; default edit), label? (default Claude)}  a token an AI agent signs in with for you: it opens your files with at most that access, can't share, manage people, delete or administer, shows as \"<label> for <your name>\", and ends after 30 days. Returns {server, id, token (shown once), access, expires}",
            false,
            agent_token
        ),
        spec!(
            "account.agentTokens",
            "Your agent tokens",
            "{server?}  {tokens: [{id, label, access, created, expires}]} (never the tokens)",
            false,
            agent_tokens
        ),
        spec!("account.revokeAgentToken", "End an agent token", "{server?, id}  whoever uses it is disconnected", false, |s, p| {
            let req = AccountReq::RevokeAgentToken { id: req_string("account.revokeAgentToken", p, "id")? };
            simple(s, "account.revokeAgentToken", p, req)
        }),
        spec!(
            "account.resetPassword",
            "Reset someone's password",
            "{server?, id}  a one-time code (good for a day) that lets the account choose a new password (account.reset); its sessions and agent tokens end now. Returns {server, id, code, expires} (admins)",
            false,
            reset_password
        ),
        spec!(
            "account.activity",
            "Server activity",
            "{server?, limit? (default 100, at most 500)}  the latest events of the server's audit log, newest first: {events: [{time, event (signed_in, sign_in_refused, member_changed, file_deleted, …), who (name and email), ip, detail}]} (admins)",
            false,
            activity
        ),
        spec!(
            "account.reset",
            "Choose a new password with a reset code",
            "{server?, code (from your admin), password (at least 8 characters)}  sets your password and signs in: {server, user}",
            false,
            reset_with_code
        ),
        spec!(
            "account.versions",
            "Version history on the server",
            "{server?, file? (default the open tab's file, when it came from your team's server)}  the file's history on the server, newest first: {server, file, versions: [{id, name, description, time (Unix seconds), auto (a checkpoint the server kept), by (who saved it), editors (who changed the file since the version before)}]}",
            false,
            versions
        ),
        spec!(
            "account.saveVersion",
            "Save a version on the server",
            "{server?, file?, name, description?}  keeps the file as everyone sees it now in its history on the server, saved by you (you may edit it); returns the history like account.versions",
            false,
            save_server_version
        ),
        spec!(
            "account.renameVersion",
            "Rename a version on the server",
            "{server?, file?, id, name, description?}  a checkpoint given a name is kept for good (its owner or an admin); returns the history",
            false,
            |s, p| change_server_version(s, "account.renameVersion", p, true)
        ),
        spec!(
            "account.deleteVersion",
            "Delete a version on the server",
            "{server?, file?, id}  (its owner or an admin); returns the history",
            false,
            |s, p| change_server_version(s, "account.deleteVersion", p, false)
        ),
        spec!(
            "account.previewVersion",
            "View a version from the server",
            "{id}  shows a version of the open tab's file from its history on the server in place of the design (read-only; account.restoreVersion keeps it, version.exitPreview goes back)",
            false,
            preview_server_version
        ),
        spec!(
            "account.restoreVersion",
            "Restore a version from the server",
            "{id}  puts a version of the open tab's file from its history on the server in place of the design, for everyone in it (one undo step; comments stay; the design as it was is kept in this computer's history first)",
            true,
            restore_server_version
        ),
        spec!(
            "account.org",
            "Your seat and teams",
            "{server?}  your seat on the server (view: views and comments; edit: edits and makes files; admin: also manages people, teams and every file) and the teams you are in (an admin: every team), with their files' ids: {server, seat, teams: [{id, name, members, member, files: [id]}]}",
            false,
            org
        ),
        spec!(
            "account.orgUsers",
            "Everyone on the server",
            "{server?}  every account with its seat: {server, users: [{id, email, name, seat, disabled}]} (admins)",
            false,
            |s, p| org_users(s, "account.orgUsers", p, AccountReq::OrgUsers)
        ),
        spec!("account.setSeat", "Change someone's seat", "{server?, id, seat (view|edit|admin)}  not your own (admins)", false, set_seat),
        spec!(
            "account.createTeam",
            "Make a team",
            "{server?, name}  you are in it: {server, team: {id, name, members, member}} (admins)",
            false,
            create_team
        ),
        spec!("account.renameTeam", "Rename a team", "{server?, team, name} (admins)", false, |s, p| {
            const CMD: &str = "account.renameTeam";
            let req = AccountReq::RenameTeam { team: req_string(CMD, p, "team")?, name: req_string(CMD, p, "name")? };
            simple(s, CMD, p, req)
        }),
        spec!("account.deleteTeam", "Delete a team", "{server?, team}  its files go back to their owners' drafts (admins)", false, |s, p| {
            let req = AccountReq::DeleteTeam { team: req_string("account.deleteTeam", p, "team")? };
            simple(s, "account.deleteTeam", p, req)
        }),
        spec!(
            "account.teamMembers",
            "A team's members",
            "{server?, team}  {server, users: [{id, email, name, seat, disabled}]} (admins and the team's members)",
            false,
            |s, p| {
                let req = AccountReq::TeamMembers { team: req_string("account.teamMembers", p, "team")? };
                org_users(s, "account.teamMembers", p, req)
            }
        ),
        spec!("account.setTeamMember", "Add someone to a team or take them out", "{server?, team, id, member (bool)} (admins)", false, |s, p| {
            const CMD: &str = "account.setTeamMember";
            let member = boolean(p, "member").ok_or_else(|| bad(CMD, "say `member` (true or false)"))?;
            let req = AccountReq::SetTeamMember { team: req_string(CMD, p, "team")?, user: account_id(CMD, p, "id")?, member };
            simple(s, CMD, p, req)
        }),
        spec!(
            "account.teamFiles",
            "A team's files",
            "{server?, team}  {server, team, files: [{file, name, access, owner, updated}]} (admins and the team's members)",
            false,
            team_files
        ),
        spec!(
            "account.moveFile",
            "Move a file to a team",
            "{server?, file, team? (a team's id; none: back to its owner's drafts)}  (its owner or an admin; into a team you are in unless an admin)",
            false,
            move_file
        ),
        spec!(
            "account.useTeam",
            "Switch team",
            "{server?, team? (a team's id; none: no team, your drafts)}  the team you work in on the server, kept in the preferences: Home's switcher shows it and the files you make go into it → {server, team}",
            false,
            use_team
        ),
    ]
}
