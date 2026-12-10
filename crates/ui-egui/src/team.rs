//! Team mode's files live on the team's server (the browser build for one team's server, signed
//! in: [`crate::sign_in`]). A tab in the browser is lost on reload and a Save there only downloads
//! a copy, so once you are signed in to the team's server:
//!
//! - A new design file or board, a template or a file you open goes to the server at once
//!   (`account.publish`): its tab becomes the server's copy, live, so one tab is left (a draft
//!   changed while it was on its way keeps its tab, with the server's copy beside it). While it is on its way a note says so; if the server
//!   says no, the draft stays open (nothing is lost) and Save tries again.
//! - Save on a file from the server keeps a version in its history there (`account.saveVersion`)
//!   instead of a download; on a local draft it puts the draft on the server. File ▸ Save as still
//!   downloads a `.figcraft` copy.
//! - The Share popover shares a file on the server by email (`account.share`, who has access from
//!   `account.members`), or offers to put a draft there: no join codes, which a team's server
//!   with accounts refuses.
//!
//! Every request runs in the background ([`FigApp::run_background`]): the browser can't wait for a
//! server in the middle of a frame. Without team mode nothing here changes what the app does.

use std::sync::Arc;

use egui::{Align2, CornerRadius, Id, Key, RichText, Stroke, Ui, pos2};
use figcraft_doc::Document;
use figcraft_engine::accounts::account_file;
use figcraft_engine::live::{Access, Status, utc_date};
use figcraft_engine::online::same_server;
use serde_json::{Value, json};

use crate::FigApp;
use crate::a11y;
use crate::i18n::{tr, tr_noop, trf};
use crate::sign_in::sentence;
use crate::theme::{Tokens, regular};
use crate::widgets;

const PUBLISH: &str = "account.publish";
const SAVE_VERSION: &str = "account.saveVersion";
const MEMBERS: &str = "account.members";
const SHARE: &str = "account.share";

/// What shows while a file is on its way to the server.
const CREATING: &str = tr_noop("Creating on your team's server…");

/// The levels of access a file can be shared with, as `account.share` names them, most first.
const LEVELS: [(&str, &str); 3] = [("edit", tr_noop("Can edit")), ("comment", tr_noop("Can comment")), ("view", tr_noop("Can view"))];

/// A local draft on its way to the team's server.
pub struct Creating {
    /// The draft's tab (its `DocState::uid`).
    pub draft: u64,
    /// Its name, for what is said about it.
    pub name: String,
    /// The design as it was sent: a draft that changed since stays open beside the server's copy.
    pub doc: Arc<Document>,
    /// The server and file it became, once the server said so (`None` while it is asked).
    pub file: Option<(String, String)>,
}

/// The Share popover's form for a file on the team's server.
#[derive(Default)]
pub struct ShareForm {
    /// The file it is for (another one starts over).
    pub file: String,
    /// Who may open it, as the server last said (`None` while asked).
    pub members: Option<Vec<Value>>,
    /// Why the server didn't say who may open it (only the owner or an admin asks).
    pub note: Option<String>,
    pub email: String,
    /// The access picked, an index in `LEVELS` (edit, comment, view).
    pub access: usize,
    /// Why the server refused the last share.
    pub error: Option<String>,
    /// The last share went to an email with no account: that email and the invite code made for
    /// it, to send on.
    pub invite: Option<(String, String)>,
    /// The frame the form last drew in (a gap means the popover opened again: ask again).
    drawn: Option<u64>,
}

/// UI state of team mode's files.
#[derive(Default)]
pub struct TeamUi {
    pub creating: Vec<Creating>,
    pub share: ShareForm,
}

/// The team's server while team mode is on and you are signed in to it (`None`: the app as usual).
pub fn server(app: &FigApp) -> Option<String> {
    let team = app.ui.sign_in.team.as_ref()?;
    app.session.prefs.accounts.iter().any(|a| same_server(&a.server, &team.server)).then(|| team.server.clone())
}

/// Tab `uid` is a file on the team's server, live, with every edit confirmed there: closing it
/// loses nothing, so it asks no unsaved-changes question (whose Save would only download a copy).
/// An edit the server hasn't confirmed yet (offline, reconnecting) still asks.
pub fn on_server(app: &FigApp, uid: u64) -> bool {
    if server(app).is_none() {
        return false;
    }
    let live = app.session.live_of(uid);
    live.doc_uid == Some(uid)
        && account_file(live).is_some()
        && matches!(live.status, Status::Live)
        && live.client().is_some_and(|c| c.pending() == 0)
}

/// The file in front is only in this tab: not in a live session (on a server or shared), not a
/// branch, and not on its way to the server already.
fn is_draft(app: &FigApp) -> bool {
    let Ok(ds) = app.session.ds() else { return false };
    let live = app.session.live();
    ds.branch_of.is_none() && !live.status.active() && account_file(live).is_none() && !app.ui.team.creating.iter().any(|c| c.draft == ds.uid)
}

/// File ▸ New design file (`board`: New board), from the menu, the home screen or the tab bar: in
/// team mode the new file goes to the team's server at once.
pub fn new_file(app: &mut FigApp, board: bool) {
    if app.run(if board { "file.newBoard" } else { "file.new" }, json!({})).is_some() {
        adopt(app);
    }
}

/// In team mode, put the file in front on the team's server when it is a local draft (one just
/// made, opened or started from a template). Nothing otherwise.
pub fn adopt(app: &mut FigApp) {
    if server(app).is_some() && is_draft(app) {
        publish(app);
    }
}

/// Put the file in front, a local draft, on the team's server as a new file of yours: its copy
/// there opens in a tab of its own and the draft closes once it is open ([`settle`]); a refusal
/// says why and keeps the draft.
pub fn publish(app: &mut FigApp) {
    let Some(server) = server(app) else { return };
    let Ok(ds) = app.session.ds() else { return };
    let (draft, name, doc) = (ds.uid, ds.doc.name.clone(), ds.doc.clone());
    // One at a time: a second request would call off the first.
    if app.session.waiting_for(PUBLISH) {
        app.toast(tr("Another file is on its way to your team's server: try again in a moment."));
        return;
    }
    app.ui.team.creating.retain(|c| c.draft != draft);
    app.ui.team.creating.push(Creating { draft, name, doc, file: None });
    let ctx = app.ui_context.clone().unwrap_or_default();
    // Into the team you work in (Home's switcher); a viewer makes no files there.
    let edits = app.ui.account.org.as_ref().is_none_or(crate::accounts::Org::edits);
    let team = crate::accounts::current_team(app).filter(|_| edits).map(|(id, _)| id);
    app.run_background_or(
        &ctx,
        PUBLISH,
        json!({"server": server, "team": team}),
        Box::new(move |app, _, v| published(app, draft, &v)),
        Box::new(move |app, _, why| refused(app, draft, &why)),
    );
}

/// The server keeps draft `draft` as `v`'s file: its copy is on the way to a tab of its own.
fn published(app: &mut FigApp, draft: u64, v: &Value) {
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    if let Some(c) = app.ui.team.creating.iter_mut().find(|c| c.draft == draft) {
        c.file = Some((text("server"), text("file")));
    }
    if let Some(why) = v["teamError"].as_str() {
        let name = app.ui.team.creating.iter().find(|c| c.draft == draft).map(|c| c.name.clone()).unwrap_or_default();
        app.show_error(trf(
            "{name} is on your team's server, in your Drafts: it couldn't go into your team ({why}).",
            &[("name", &name), ("why", &why)],
        ));
    }
}

/// The server didn't take draft `draft`: it stays open, and says why.
fn refused(app: &mut FigApp, draft: u64, why: &str) {
    let name = app.ui.team.creating.iter().find(|c| c.draft == draft).map(|c| c.name.clone()).unwrap_or_default();
    app.ui.team.creating.retain(|c| c.draft != draft);
    app.show_error(trf(
        "Couldn't put {name} on your team's server: {why}. It stays open here: save to try again.",
        &[("name", &name), ("why", &why)],
    ));
}

/// Follow the drafts on their way to the server: once a draft's copy is open there, the draft
/// closes (it is on the server as it was sent); a draft changed meanwhile stays open beside it. A
/// copy that couldn't open (the engine says why) leaves its draft open.
pub fn settle(app: &mut FigApp) {
    if app.ui.team.creating.is_empty() {
        return;
    }
    for c in std::mem::take(&mut app.ui.team.creating) {
        let Some((server, file)) = c.file.clone() else {
            app.ui.team.creating.push(c);
            continue;
        };
        let this = |l: &&figcraft_engine::live::Live| account_file(l).is_some_and(|(at, f)| f == file && same_server(&at, &server));
        let state =
            app.session.live.iter().filter(this).max_by_key(|l| l.id).map(|l| (l.status.active(), l.syncing().then_some(l.doc_uid).flatten()));
        match state {
            // The draft's own tab took the server's copy: it is the file on the server now.
            Some((_, Some(uid))) if uid == c.draft => {
                app.toast(trf("Created {name} on your team's server", &[("name", &c.name)]));
            }
            // It changed on its way: the server's copy opened beside it.
            Some((_, Some(_))) => replace_draft(app, &c),
            Some((true, None)) => app.ui.team.creating.push(c),
            _ => {}
        }
    }
}

/// The server's copy of draft `c` is open: close the draft, unless it changed since it was sent.
fn replace_draft(app: &mut FigApp, c: &Creating) {
    let Some(i) = app.session.docs.iter().position(|d| d.uid == c.draft) else { return };
    let unchanged = app.session.docs.get(i).is_some_and(|d| Arc::ptr_eq(&d.doc, &c.doc));
    if !unchanged {
        app.toast(trf(
            "{name} is on your team's server now. Your draft stays open beside it: it changed while the file was being created.",
            &[("name", &c.name)],
        ));
        return;
    }
    if app.run("file.close", json!({"index": i, "force": true})).is_some() {
        app.toast(trf("Created {name} on your team's server", &[("name", &c.name)]));
    }
}

/// Save in team mode: a file from the server keeps a version in its history there, a local draft
/// goes to the server. False when the app saves as usual (no team mode, or another kind of tab).
pub fn save(app: &mut FigApp) -> bool {
    if server(app).is_none() {
        return false;
    }
    let Ok(uid) = app.session.ds().map(|d| d.uid) else { return false };
    let live = app.session.live();
    let on_server = account_file(live).filter(|_| live.doc_uid == Some(uid));
    if let Some((at, file)) = on_server {
        save_version(app, uid, &at, &file);
        return true;
    }
    if app.ui.team.creating.iter().any(|c| c.draft == uid) {
        app.toast(tr("This file is on its way to your team's server."));
        return true;
    }
    if is_draft(app) {
        publish(app);
        return true;
    }
    false
}

/// Keep `file` on `server` (open in tab `uid`) in its history there, named for when it was saved.
/// Its edits reach the server as they are made, so the tab then has nothing unsaved.
fn save_version(app: &mut FigApp, uid: u64, server: &str, file: &str) {
    let time = utc_date(figcraft_engine::cmd::comment::now_secs());
    let name = trf("Saved {time}", &[("time", &time)]);
    let ctx = app.ui_context.clone().unwrap_or_default();
    app.run_background(
        &ctx,
        SAVE_VERSION,
        json!({"server": server, "file": file, "name": name}),
        Box::new(move |app, _, _| {
            mark_saved(app, uid);
            app.toast(tr("Saved to your team's server"));
        }),
    );
}

/// Clear the unsaved changes of tab `uid` (`file.markSaved` acts on the tab in front).
fn mark_saved(app: &mut FigApp, uid: u64) {
    let Some(i) = app.session.docs.iter().position(|d| d.uid == uid) else { return };
    let front = app.session.active;
    app.session.active = i;
    let _ = app.session.execute("file.markSaved", &json!({}));
    app.session.active = front;
}

/// What a file is on its way to the server says, over the window while it is.
pub fn busy(app: &FigApp, ctx: &egui::Context) {
    if app.ui.team.creating.is_empty() {
        return;
    }
    let t = Tokens::get(ctx);
    let screen = ctx.content_rect();
    egui::Area::new(Id::unique("team_creating"))
        .fixed_pos(pos2(screen.center().x, screen.min.y + 56.0))
        .pivot(Align2::CENTER_TOP)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(t.panel)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0));
                        let r = ui.label(RichText::new(tr(CREATING)).font(regular(12.0)).color(t.text));
                        a11y::alert(&r, tr(CREATING));
                    });
                });
        });
}

/// The Share popover in team mode: a file on the server is shared by email; a draft is offered to
/// go there first. No join codes (a team's server with accounts refuses them).
pub fn share_ui(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let live = app.session.live();
    let on_server = account_file(live).filter(|_| matches!(live.status, Status::Live | Status::Reconnecting { .. }));
    let on_its_way = account_file(live).is_some() && live.status == Status::Connecting;
    let creating = app.session.ds().is_ok_and(|d| app.ui.team.creating.iter().any(|c| c.draft == d.uid));
    if let Some((server, file)) = on_server {
        share_form(app, ui, t, &server, &file);
        return;
    }
    if creating || on_its_way {
        widgets::label(ui, tr(CREATING), t.text_secondary);
        return;
    }
    if !is_draft(app) {
        // Another kind of session (its line above says what it is doing).
        return;
    }
    widgets::label(ui, tr("This file isn't on your team's server yet: until it is, it is kept only in this tab."), t.text_secondary);
    let busy = app.session.waiting_for(PUBLISH);
    if widgets::button(ui, if busy { tr(CREATING) } else { tr("Publish to your team's server") }, true, !busy).clicked() {
        publish(app);
    }
}

/// Share `file` on `server` by email: the address, what they may do, Add; then who has access.
fn share_form(app: &mut FigApp, ui: &mut Ui, t: &Tokens, server: &str, file: &str) {
    let ctx = ui.ctx().clone();
    let frame = ctx.cumulative_frame_nr();
    if app.ui.team.share.file != file {
        app.ui.team.share = ShareForm { file: file.to_string(), ..ShareForm::default() };
    }
    // Asked when the popover opens (it was closed the frame before).
    if app.ui.team.share.drawn.replace(frame).is_none_or(|d| d.saturating_add(1) < frame) {
        ask_members(app, &ctx, server, file);
    }
    // As in Figma, whoever may edit the file shares it; everyone else sees who has access.
    let editor = app.session.live().client().is_some_and(|c| c.access() == Access::Edit);
    if editor {
        add_form(app, ui, t, &ctx, server, file);
    }
    ui.add_space(4.0);
    widgets::label(ui, tr("People with access"), t.text);
    let options: Vec<String> = LEVELS.iter().map(|&(_, l)| tr(l).to_string()).collect();
    let mut change: Option<(String, &'static str)> = None;
    match (app.ui.team.share.members.clone(), app.ui.team.share.note.clone()) {
        (Some(members), _) => {
            for m in &members {
                let (name, email) = (m["name"].as_str().unwrap_or_default(), m["email"].as_str().unwrap_or_default());
                let owner = m["owner"] == true;
                let current = if owner { tr("Owner") } else { level(m["access"].as_str().unwrap_or_default()) };
                ui.horizontal(|ui| {
                    widgets::label(ui, &format!("{name} ({email})"), t.text_secondary);
                    if owner || !editor {
                        widgets::label(ui, current, t.text_tertiary);
                        return;
                    }
                    if let Some(picked) = widgets::combo_field(ui, Id::unique(("team_member_access", email)), current, 110.0, &options)
                        && let Some(i) = options.iter().position(|o| *o == picked)
                    {
                        change = Some((email.to_string(), LEVELS[i].0));
                    }
                    if widgets::button(ui, &trf("Remove {name}", &[("name", &name)]), false, true).clicked() {
                        change = Some((email.to_string(), "none"));
                    }
                });
            }
        }
        (None, Some(note)) => widgets::label(ui, &note, t.text_secondary),
        (None, None) => widgets::label(ui, tr("Asking the server…"), t.text_secondary),
    }
    if let Some((email, access)) = change {
        share(app, &ctx, server, file, &email, access);
    }
    if !editor {
        widgets::label(ui, tr("Only people who can edit this file can share it."), t.text_tertiary);
    }
}

/// Add someone by email: the address, what they may do, Add; an invite to send on when the email
/// has no account yet.
fn add_form(app: &mut FigApp, ui: &mut Ui, t: &Tokens, ctx: &egui::Context, server: &str, file: &str) {
    widgets::label(ui, tr("Share by email"), t.text);
    let mut email = std::mem::take(&mut app.ui.team.share.email);
    let w = ui.available_width();
    let r = widgets::text_input(ui, Id::unique("team_share_email"), &mut email, w, tr("name@company.com"));
    a11y::text(&r, tr("Email"), &email);
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let filled = !email.trim().is_empty();
    app.ui.team.share.email = email;
    let labels: Vec<&str> = LEVELS.iter().map(|&(_, l)| tr(l)).collect();
    if let Some(i) = widgets::segmented_text(ui, &labels, app.ui.team.share.access) {
        app.ui.team.share.access = i;
    }
    let busy = app.session.waiting_for(SHARE);
    let ready = filled && !busy;
    if widgets::button(ui, if busy { tr("Sharing…") } else { tr("Add") }, true, ready).clicked() || (entered && ready) {
        let f = &app.ui.team.share;
        let (email, access) = (f.email.trim().to_string(), LEVELS.get(f.access).map_or("edit", |&(id, _)| id));
        share(app, ctx, server, file, &email, access);
    }
    if let Some(why) = app.ui.team.share.error.clone() {
        widgets::label(ui, &why, t.danger);
    }
    if let Some((email, code)) = app.ui.team.share.invite.clone() {
        ui.add_space(4.0);
        widgets::label(
            ui,
            &trf(
                "{email} has no account yet. Send them this invite code: it works once, within 7 days, for {email} only, and opens this file for them.",
                &[("email", &email)],
            ),
            t.text_secondary,
        );
        let mut copied = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&code).monospace().color(t.text));
            if widgets::button(ui, tr("Copy"), false, true).clicked() {
                ui.ctx().copy_text(code.clone());
                copied = true;
            }
        });
        if copied {
            app.toast(tr("Invite code copied"));
        }
        widgets::label(ui, tr("They open FigCraft, choose I have an invite, and sign up with that email."), t.text_tertiary);
    }
}

/// What access level `id` (`edit`, `comment`, `view`) is called.
fn level(id: &str) -> &'static str {
    LEVELS.iter().find(|(l, _)| *l == id).map_or(tr(LEVELS[2].1), |&(_, label)| tr(label))
}

/// Ask who may open `file` (its owner or an admin may ask; anyone else sees why not).
fn ask_members(app: &mut FigApp, ctx: &egui::Context, server: &str, file: &str) {
    let (for_file, failed_for) = (file.to_string(), file.to_string());
    app.run_background_or(
        ctx,
        MEMBERS,
        json!({"server": server, "file": file}),
        Box::new(move |app, _, v| {
            let f = &mut app.ui.team.share;
            if f.file == for_file {
                f.members = Some(v["members"].as_array().cloned().unwrap_or_default());
                f.note = None;
            }
        }),
        Box::new(move |app, _, why| {
            let f = &mut app.ui.team.share;
            if f.file == failed_for {
                f.note = Some(sentence(&why));
            }
        }),
    );
}

/// Let the account with `email` open `file` with `access` (`edit`, `comment`, `view`), or
/// (`none`) no longer. An email with no account gets an invite when an admin shares.
fn share(app: &mut FigApp, ctx: &egui::Context, server: &str, file: &str, email: &str, access: &'static str) {
    let f = &mut app.ui.team.share;
    f.error = None;
    f.invite = None;
    let shown = email.to_string();
    app.run_background_or(
        ctx,
        SHARE,
        json!({"server": server, "file": file, "email": email, "access": access}),
        Box::new(move |app, _, v| {
            let f = &mut app.ui.team.share;
            if let Some(m) = v["members"].as_array() {
                f.members = Some(m.clone());
            }
            f.email.clear();
            let invited = v["invite"]["code"].as_str().map(str::to_string);
            let said = match (&invited, access) {
                (Some(_), _) => trf("Invited {email}", &[("email", &shown)]),
                (None, "none") => trf("Removed {email}", &[("email", &shown)]),
                (None, _) => trf("Shared with {email}", &[("email", &shown)]),
            };
            app.ui.team.share.invite = invited.map(|code| (shown.clone(), code));
            app.toast(said);
        }),
        Box::new(|app, _, why| app.ui.team.share.error = Some(sentence(&why))),
    );
}
