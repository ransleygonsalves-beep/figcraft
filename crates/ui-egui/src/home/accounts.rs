//! Home ▸ Team ▸ Your team's server: signing in to the server in Preferences with an account
//! (or making one with an admin's invite), the files shared with you (a row opens one under your
//! account's name), sharing a file you own with people by email, tokens for agents (an AI
//! assistant acting for you with limited access), and, for admins, the accounts on the server,
//! invites and password resets. Every action runs an `account.*` command in the background; the
//! server's refusals show as they do for other commands.

use egui::{Id, RichText, Ui};
use figcraft_engine::online::{same_server, server_host};
use serde_json::{Value, json};

use crate::FigApp;
use crate::i18n::{tr, trf, trn};
use crate::theme::{Tokens, regular, semibold};
use crate::widgets;

/// A field's width in the forms.
const FIELD_W: f32 = 280.0;
/// The most files of the team's server Home ▸ Recents lists.
const RECENT_SHOWN: usize = 20;
/// The access levels a member can have, as `account.share` names them.
const LEVELS: [&str; 3] = ["edit", "comment", "view"];

/// The sign-in form: with an invite code (making an account), with a reset code (choosing a new
/// password), or neither.
#[derive(Clone, Debug, Default)]
pub struct Form {
    pub invite: bool,
    pub reset: bool,
    pub server: String,
    pub email: String,
    pub password: String,
    pub code: String,
    pub name: String,
}

impl Form {
    /// Every field the server needs is filled in: the form can be sent.
    pub fn ready(&self) -> bool {
        !self.server.trim().is_empty()
            && !self.password.is_empty()
            && (self.reset || !self.email.trim().is_empty())
            && (!(self.invite || self.reset) || !self.code.trim().is_empty())
    }

    /// The command that sends the form, with its params: a reset code's new password, an invite's
    /// new account, or a sign-in.
    pub fn request(&self) -> (&'static str, Value) {
        let server = self.server.trim();
        if self.reset {
            ("account.reset", json!({"server": server, "code": self.code.trim(), "password": self.password}))
        } else if self.invite {
            (
                "account.join",
                json!({"server": server, "code": self.code.trim(), "email": self.email.trim(), "name": self.name.trim(), "password": self.password}),
            )
        } else {
            ("account.signIn", json!({"server": server, "email": self.email.trim(), "password": self.password}))
        }
    }
}

/// Who may open a file, as its owner or an admin manages them.
#[derive(Clone, Debug, Default)]
pub struct ShareDialog {
    pub file: String,
    pub name: String,
    pub members: Vec<Value>,
    pub email: String,
    pub access: String,
}

/// UI state of the account part of Home ▸ Team.
#[derive(Default)]
pub struct AccountUi {
    /// The files shared with you, as the server last said (`None`: not asked yet).
    pub files: Option<Vec<Value>>,
    pub form: Option<Form>,
    pub share: Option<ShareDialog>,
    /// Settings ▸ Admin ▸ People: the accounts (`None` while asked).
    pub people: Option<Vec<Value>>,
    /// The last invite made: its code and the seat it gives.
    pub invite: Option<(String, Seat)>,
    /// The seat the next invite gives (a viewer's unless the admin picks another).
    pub invite_seat: Seat,
    /// The last password reset code made: whose (name) and the code.
    pub reset: Option<(String, String)>,
    /// Settings ▸ Tokens for agents.
    pub agents: AgentsUi,
    /// Settings ▸ Admin's tab (People, Invites, Files, Activity).
    pub admin_tab: usize,
    /// The People tab's search.
    pub search: String,
    /// The open invites (`None` while asked).
    pub invites: Option<Vec<Value>>,
    /// The server's latest audit events (`None` while asked).
    pub activity: Option<Vec<Value>>,
    /// A file of the team's server being renamed: its id and the name typed.
    pub renaming: Option<(String, String)>,
    /// A file of the team's server waiting for its deletion to be confirmed: its id and name.
    pub deleting: Option<(String, String)>,
    /// Settings ▸ Account ▸ Password, as typed.
    pub password: PasswordForm,
    /// The frame the files were last listed in, and by which section (Drafts or Team): they are
    /// asked for again after a gap or when the other section shows them.
    drawn: Option<u64>,
    drawn_by: Option<&'static str>,
    /// The server (and account) the files were last asked of: another one asks again.
    asked: Option<String>,
    /// The files you opened lately on the team's server, last opened first, for Home ▸ Recents in
    /// team mode (`None`: not asked yet).
    pub recent: Option<Vec<Value>>,
    /// The server (and account) Recents were last asked of: another one asks again.
    recent_asked: Option<String>,
    /// The frame Home ▸ Recents last drew them in (it asks again after a gap: Home shown again).
    recent_drawn: Option<u64>,
    /// Your seat and teams on the team's server (`None`: not asked yet).
    pub org: Option<Org>,
    /// The server (and account) the seat and teams were last asked of, and the frame they were
    /// last drawn in (shown again after a gap, they are asked again).
    org_asked: Option<String>,
    org_drawn: Option<u64>,
    /// A team page's members (`None` while asked), for which team.
    pub team_members: Option<(String, Option<Vec<Value>>)>,
    /// Everyone on the server with their seat, for adding people to a team (`None`: not asked).
    pub org_users: Option<Vec<Value>>,
    /// The New team window: the name typed.
    pub new_team: Option<String>,
    /// A team being renamed (its id and the name typed), or waiting for its deletion to be
    /// confirmed (its id and name).
    pub renaming_team: Option<(String, String)>,
    pub deleting_team: Option<(String, String)>,
}

/// A seat on the team's server: a viewer views and comments, an editor edits and makes files, an
/// admin also manages people, teams and every file. Everyone invited starts as a viewer unless
/// the invite says otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seat {
    #[default]
    View,
    Edit,
    Admin,
}

impl Seat {
    pub const ALL: [Seat; 3] = [Seat::View, Seat::Edit, Seat::Admin];

    /// The id commands use.
    pub fn id(self) -> &'static str {
        match self {
            Seat::View => "view",
            Seat::Edit => "edit",
            Seat::Admin => "admin",
        }
    }

    /// An account as `account.orgUsers` lists it (`seat`), or `account.users` on a server from
    /// before seats (`admin`: everyone else edits).
    pub fn of(user: &Value) -> Seat {
        match user["seat"].as_str() {
            Some(id) => Seat::parse(id),
            None if user["admin"] == true => Seat::Admin,
            None => Seat::Edit,
        }
    }

    /// A seat by its id (an unknown one: a viewer's, the least).
    pub fn parse(id: &str) -> Seat {
        Seat::ALL.into_iter().find(|s| s.id() == id).unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Seat::View => tr("Viewer"),
            Seat::Edit => tr("Editor"),
            Seat::Admin => tr("Admin"),
        }
    }
}

/// Your seat and teams on the team's server, as `account.org` answers.
#[derive(Clone, Debug, Default)]
pub struct Org {
    /// The server knows seats and teams (one from before them answers nothing: no teams shown,
    /// and drafts are your files shared with no one).
    pub supported: bool,
    pub seat: Seat,
    /// `{id, name, members, member, files: [id]}`, by name.
    pub teams: Vec<Value>,
}

impl Org {
    /// The team `file` is in.
    pub fn team_of(&self, file: &str) -> Option<&str> {
        self.teams.iter().find(|t| t["files"].as_array().is_some_and(|f| f.iter().any(|id| id == file))).and_then(|t| t["id"].as_str())
    }

    /// A team's name.
    pub fn name_of(&self, team: &str) -> Option<&str> {
        self.teams.iter().find(|t| t["id"] == team).and_then(|t| t["name"].as_str())
    }

    /// You may make files and move them (not a viewer).
    pub fn edits(&self) -> bool {
        !self.supported || self.seat != Seat::View
    }
}

/// Settings ▸ Account ▸ Your name: the name others see when you share with a code or join one,
/// and on your comments (on your team's server, files show your account's name).
fn profile(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    crate::settings::heading(ui, t, tr("Your name"));
    note(ui, t, tr("Shown to others in shared files and comments."));
    crate::live::name_field(app, ui, Id::unique("pref_user_name"), FIELD_W);
}

/// The password fields of Settings ▸ Account.
#[derive(Clone, Debug, Default)]
pub struct PasswordForm {
    pub old: String,
    pub new: String,
    pub again: String,
}

/// Settings ▸ Tokens for agents: your tokens (`None` while asked), the next one's label and
/// access, and the token just made (shown once).
#[derive(Clone, Debug, Default)]
pub struct AgentsUi {
    pub list: Option<Vec<Value>>,
    pub label: String,
    pub access: String,
    pub made: Option<String>,
}

/// The server the account part is about: the one in Preferences.
fn server(app: &FigApp) -> String {
    app.session.prefs.publish_server.trim().to_string()
}

/// Signed in to `server`: (name, email, admin).
fn signed_in(app: &FigApp, server: &str) -> Option<(String, String, bool)> {
    app.session.prefs.accounts.iter().find(|a| same_server(&a.server, server)).map(|a| (a.name.clone(), a.email.clone(), a.admin))
}

/// The account you are signed in with on your team's server: (name, email, admin).
pub fn me(app: &FigApp) -> Option<(String, String, bool)> {
    signed_in(app, &server(app))
}

fn refresh(app: &mut FigApp, ctx: &egui::Context) {
    let server = server(app);
    if server.is_empty() || app.session.waiting_for("account.files") {
        return;
    }
    let Some((_, email, _)) = signed_in(app, &server) else { return };
    app.ui.account.asked = Some(format!("{server} {email}"));
    app.run_background(
        ctx,
        "account.files",
        json!({"server": server}),
        Box::new(|app, _, v| app.ui.account.files = Some(v["files"].as_array().cloned().unwrap_or_default())),
    );
}

impl AccountUi {
    /// Forget the files the server listed (shared with you, and your recent ones): signed in or
    /// out, they are asked again.
    pub fn forget_files(&mut self) {
        self.files = None;
        self.recent = None;
        self.recent_asked = None;
        self.org = None;
        self.org_asked = None;
        self.team_members = None;
        self.org_users = None;
    }
}

/// Ask the team's `server` for the files you opened lately (Home ▸ Recents in team mode). A
/// server from before Recents can't read the request: the list is then empty, with no error shown.
fn refresh_recent(app: &mut FigApp, ctx: &egui::Context, server: &str) {
    if app.session.waiting_for("account.recent") {
        return;
    }
    let Some((_, email, _)) = signed_in(app, server) else { return };
    app.ui.account.recent_asked = Some(format!("{server} {email}"));
    app.run_background_or(
        ctx,
        "account.recent",
        json!({"server": server, "limit": RECENT_SHOWN}),
        Box::new(|app, _, v| app.ui.account.recent = Some(v["files"].as_array().cloned().unwrap_or_default())),
        Box::new(|app, _, _| app.ui.account.recent = Some(Vec::new())),
    );
}

/// Whether lists asked for `asked` ("server email") are `now`'s: the same server and account. An
/// account whose email the app learns from the server's first answer (a session from a token)
/// is the same one once it does, so its lists aren't asked for again.
fn same_account(asked: Option<&str>, now: &str) -> bool {
    asked.is_some_and(|a| a == now || (a.ends_with(' ') && now.starts_with(a)))
}

/// Whether a file of the server's list is shared, by its id (`None`: not listed, or the server
/// didn't say).
fn shared_of(app: &FigApp, file: &str) -> Option<bool> {
    app.ui.account.files.iter().flatten().find(|f| f["file"] == file).and_then(|f| f["shared"].as_bool())
}

/// The files you may open on your team's server, for `section` (Drafts or Team), asked again each
/// time a section lists them after something else showed (files made or shared meanwhile show):
/// `None` while you aren't signed in to it (or no server is chosen), else the files the server
/// listed (empty until it answers).
pub fn team_files(app: &mut FigApp, ctx: &egui::Context, section: &'static str) -> Option<Vec<super::home_recents::Shown>> {
    let server = server(app);
    signed_in(app, &server)?;
    let frame = ctx.cumulative_frame_nr();
    let now_for = signed_in(app, &server).map(|(_, email, _)| format!("{server} {email}")).unwrap_or_default();
    let same = same_account(app.ui.account.asked.as_deref(), &now_for);
    let gap = app.ui.account.drawn.replace(frame).is_none_or(|d| d.saturating_add(1) < frame);
    let other = app.ui.account.drawn_by.replace(section) != Some(section);
    if gap || other || !same {
        if !same {
            app.ui.account.files = None;
        }
        refresh(app, ctx);
    }
    Some(app.ui.account.files.iter().flatten().map(|f| super::home_recents::Shown::team(&server, f, None)).collect())
}

/// Your seat and teams on your team's server, asked once per server and account and again each
/// time Home shows them after something else did: `None` while you aren't signed in (or before the
/// first answer).
pub fn org(app: &mut FigApp, ctx: &egui::Context) -> Option<Org> {
    let server = server(app);
    let (_, email, _) = signed_in(app, &server)?;
    let now_for = format!("{server} {email}");
    let frame = ctx.cumulative_frame_nr();
    let gap = app.ui.account.org_drawn.replace(frame).is_none_or(|d| d.saturating_add(1) < frame);
    let same = same_account(app.ui.account.org_asked.as_deref(), &now_for);
    if !same {
        app.ui.account.org = None;
    }
    if (gap || !same) && !app.session.waiting_for("account.org") {
        refresh_org(app, ctx);
    }
    app.ui.account.org.clone()
}

/// Ask the server for your seat and teams again (after something changed them).
pub fn refresh_org(app: &mut FigApp, ctx: &egui::Context) {
    let server = server(app);
    let Some((_, email, _)) = signed_in(app, &server) else { return };
    app.ui.account.org_asked = Some(format!("{server} {email}"));
    app.run_background_or(
        ctx,
        "account.org",
        json!({"server": server}),
        Box::new(|app, _, v| {
            let teams = v["teams"].as_array().cloned().unwrap_or_default();
            app.ui.account.org = Some(Org { supported: true, seat: Seat::parse(v["seat"].as_str().unwrap_or_default()), teams });
        }),
        // A server from before teams: none, quietly.
        Box::new(|app, _, _| app.ui.account.org = Some(Org::default())),
    );
}

/// Whether you are an admin of your team's server (as the app last heard).
/// The team you work in on your team's server, as (id, name): the one `account.useTeam` kept,
/// while it is still one of your teams (any team for an admin). A team deleted, or one you were
/// taken out of, reads as none: your Drafts.
pub fn current_team(app: &FigApp) -> Option<(String, String)> {
    let server = server(app);
    let id = app.session.prefs.current_teams.get(&figcraft_engine::online::plain_server(&server))?;
    let org = app.ui.account.org.as_ref()?;
    let admin = signed_in(app, &server).is_some_and(|(_, _, admin)| admin);
    org.teams
        .iter()
        .find(|t| t["id"] == id.as_str() && (admin || t["member"] == true))
        .and_then(|t| Some((id.clone(), t["name"].as_str()?.to_string())))
}

/// Work in team `team` (none: your Drafts) on your team's server, from now on.
pub fn use_team(app: &mut FigApp, team: Option<&str>) {
    let server = server(app);
    app.run("account.useTeam", json!({"server": server, "team": team}));
}

pub fn admin(app: &FigApp) -> bool {
    me(app).is_some_and(|(_, _, admin)| admin)
}

/// The files of your team's server the app already has, without asking it (the Home search).
pub fn known_files(app: &FigApp) -> Vec<super::home_recents::Shown> {
    let server = server(app);
    if signed_in(app, &server).is_none() {
        return Vec::new();
    }
    app.ui.account.files.iter().flatten().map(|f| super::home_recents::Shown::team(&server, f, None)).collect()
}

/// Tests: signed in to `server` (set as the team's server in Preferences) with `files` as the server
/// listed them, so nothing is asked of it.
#[cfg(test)]
pub fn test_signed_in(app: &mut FigApp, server: &str, files: Vec<Value>) {
    app.session.prefs.publish_server = server.to_string();
    app.session.prefs.accounts = vec![figcraft_engine::accounts::SignedIn {
        server: server.to_string(),
        token: "test-token".into(),
        id: 1,
        email: "ada@example.com".into(),
        name: "Ada".into(),
        admin: false,
    }];
    app.ui.account.asked = Some(format!("{server} ada@example.com"));
    app.ui.account.recent_asked = app.ui.account.asked.clone();
    app.ui.account.files = Some(files);
    app.ui.account.recent = Some(Vec::new());
    // As if just drawn: the lists aren't asked for again.
    app.ui.account.drawn = Some(u64::MAX - 1);
    app.ui.account.drawn_by = None;
    app.ui.account.recent_drawn = Some(u64::MAX - 1);
    app.ui.account.org = Some(Org::default());
    app.ui.account.org_asked = app.ui.account.asked.clone();
    app.ui.account.org_drawn = Some(u64::MAX - 1);
}

/// Tests: the server has seats and teams; yours is `seat`, and `teams` as `account.org` lists them.
#[cfg(test)]
pub fn test_org(app: &mut FigApp, seat: Seat, teams: Vec<Value>) {
    app.ui.account.org = Some(Org { supported: true, seat, teams });
}

/// Whether the server is still being asked for its files.
pub fn asking(app: &FigApp) -> bool {
    app.ui.account.files.is_none() && app.session.waiting_for("account.files")
}

/// Home ▸ Recents in team mode: the files you opened lately on the team's server (yours only),
/// asked once per server and account and again each time Home shows. Without team mode Recents
/// asks no server (Drafts and Team do, when you open them).
pub fn recent_files(app: &mut FigApp, ctx: &egui::Context) -> Vec<super::home_recents::Shown> {
    let Some(server) = crate::team::server(app) else { return Vec::new() };
    let Some((_, email, _)) = signed_in(app, &server) else { return Vec::new() };
    let frame = ctx.cumulative_frame_nr();
    let now_for = format!("{server} {email}");
    let shown_again = app.ui.account.recent_drawn.replace(frame).is_none_or(|d| d.saturating_add(1) < frame);
    let same = same_account(app.ui.account.recent_asked.as_deref(), &now_for);
    if shown_again || !same {
        if !same {
            app.ui.account.recent = None;
        }
        refresh_recent(app, ctx, &server);
        // Drafts and Team come from the file list: ask it too, so Recents can tell which is which.
        if app.ui.account.files.is_none() {
            refresh(app, ctx);
        }
    }
    let files: Vec<Value> = app.ui.account.recent.iter().flatten().take(RECENT_SHOWN).cloned().collect();
    files.iter().map(|f| super::home_recents::Shown::team(&server, f, shared_of(app, f["file"].as_str().unwrap_or_default()))).collect()
}

/// Open the Share window for `file` (named `name`) on your team's server, asking who may open it.
pub fn open_share(app: &mut FigApp, ctx: &egui::Context, file: &str, name: &str) {
    app.ui.account.share = Some(ShareDialog { file: file.to_string(), name: name.to_string(), access: "edit".into(), ..ShareDialog::default() });
    ask_members(app, ctx, file);
}

/// Home ▸ Drafts and Team while you aren't signed in to your team's server: what to do about it.
pub fn sign_in_prompt(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let server = server(app);
    if server.is_empty() {
        widgets::label(ui, tr("Choose your team's server in Settings, under Server, then sign in here."), t.text_secondary);
        ui.add_space(8.0);
        if widgets::button(ui, tr("Open Settings"), false, true).clicked() {
            open_settings(app, crate::settings::Tab::Server);
        }
        return;
    }
    widgets::label(ui, &trf("Sign in to {server} to see your drafts and your team's files.", &[("server", &server_host(&server))]), t.text_secondary);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if widgets::button(ui, tr("Sign in"), true, true).clicked() {
            app.ui.account.form = Some(Form { server: server.clone(), ..Form::default() });
        }
        if widgets::button(ui, tr("I have an invite"), false, true).clicked() {
            app.ui.account.form = Some(Form { invite: true, server: server.clone(), ..Form::default() });
        }
    });
}

/// The account windows (sign in, Share), whichever section of Home opened them.
pub fn windows(app: &mut FigApp, ctx: &egui::Context, t: &Tokens) {
    form(app, ctx, t);
    share_dialog(app, ctx, t);
    rename_dialog(app, ctx);
    delete_dialog(app, ctx, t);
    super::teams::windows(app, ctx, t);
}

/// Move `file` into team `team` (its id), or back to its owner's drafts.
pub fn move_file(app: &mut FigApp, ctx: &egui::Context, file: &str, team: Option<String>) {
    let server = server(app);
    let to = team.as_deref().and_then(|id| app.ui.account.org.as_ref()?.name_of(id)).map(str::to_string);
    app.run_background(
        ctx,
        "account.moveFile",
        json!({"server": server, "file": file, "team": team}),
        Box::new(move |app, ctx, _| {
            match &to {
                Some(name) => app.toast(trf("Moved to {team}", &[("team", name)])),
                None => app.toast(tr("Moved to Drafts")),
            }
            refresh_org(app, ctx);
        }),
    );
}

/// Ask the server for the files you may open again (after something changed them).
pub fn refresh_files(app: &mut FigApp, ctx: &egui::Context) {
    refresh(app, ctx);
}

/// Ask for a new name for `file` (now `name`) on your team's server.
pub fn ask_rename(app: &mut FigApp, file: &str, name: &str) {
    app.ui.account.renaming = Some((file.to_string(), name.to_string()));
}

/// Ask to confirm deleting `file` (named `name`) from your team's server.
pub fn ask_delete(app: &mut FigApp, file: &str, name: &str) {
    app.ui.account.deleting = Some((file.to_string(), name.to_string()));
}

/// The Rename window: the name, Save (or Enter) and Cancel.
fn rename_dialog(app: &mut FigApp, ctx: &egui::Context) {
    let Some((file, mut typed)) = app.ui.account.renaming.take() else { return };
    let (mut open, mut save, mut cancel) = (true, false, false);
    crate::dialogs::window(tr("Rename file"), ctx).open(&mut open).show(ctx, |ui| {
        ui.set_width(FIELD_W);
        let id = Id::unique(("rename_team_file", &file));
        if let Some(v) = widgets::text_field_named(ui, id, &typed, FIELD_W, tr("File name")) {
            typed = v;
        }
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            save = widgets::button(ui, tr("Save"), true, !typed.trim().is_empty()).clicked() || (enter && !typed.trim().is_empty());
            cancel = widgets::button(ui, tr("Cancel"), false, true).clicked();
        });
    });
    if save {
        admin_act(app, ctx, AdminAct::Rename(file, typed.trim().to_string()));
    } else if open && !cancel {
        app.ui.account.renaming = Some((file, typed));
    }
}

/// Deleting a file from the server, confirmed: it goes for everyone, with its history.
fn delete_dialog(app: &mut FigApp, ctx: &egui::Context, t: &Tokens) {
    let Some((file, name)) = app.ui.account.deleting.take() else { return };
    let (mut open, mut delete, mut cancel) = (true, false, false);
    crate::dialogs::window(tr("Delete file"), ctx).open(&mut open).show(ctx, |ui| {
        ui.set_width(FIELD_W + 40.0);
        widgets::label(ui, &trf("Delete {file} for everyone? Its history goes too, and it can't be undone.", &[("file", &name)]), t.text_secondary);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            delete = widgets::button(ui, &trf("Delete {file}", &[("file", &name)]), true, true).clicked();
            cancel = widgets::button(ui, tr("Cancel"), false, true).clicked();
        });
    });
    if delete {
        admin_act(app, ctx, AdminAct::Delete(file));
    } else if open && !cancel {
        app.ui.account.deleting = Some((file, name));
    }
}

/// A tab of Home ▸ Settings shows (first, or again after something else did): ask the server
/// for what it lists.
pub fn settings_shown(app: &mut FigApp, ctx: &egui::Context, tab: crate::settings::Tab) {
    use crate::settings::Tab;
    let a = &mut app.ui.account;
    (a.invite, a.reset, a.renaming, a.deleting) = (None, None, None, None);
    match tab {
        Tab::Admin => admin_act(app, ctx, AdminAct::Tab(app.ui.account.admin_tab.min(ADMIN_TABS - 1))),
        Tab::Agents => {
            app.ui.account.agents.made = None;
            if app.ui.account.agents.access.is_empty() {
                app.ui.account.agents.access = "edit".into();
            }
            ask_agents(app, ctx);
        }
        Tab::Account | Tab::Server => {}
    }
}

/// The buttons that sign in to `server`, or make an account or a new password with a code.
fn sign_in_buttons(app: &mut FigApp, ui: &mut Ui, server: &str) {
    ui.horizontal(|ui| {
        if widgets::button(ui, tr("Sign in"), true, true).clicked() {
            app.ui.account.form = Some(Form { server: server.to_string(), ..Form::default() });
        }
        if widgets::button(ui, tr("I have an invite"), false, true).clicked() {
            app.ui.account.form = Some(Form { invite: true, server: server.to_string(), ..Form::default() });
        }
        if widgets::button(ui, tr("I have a reset code"), false, true).clicked() {
            app.ui.account.form = Some(Form { reset: true, server: server.to_string(), ..Form::default() });
        }
    });
}

/// The account line of Home ▸ Team: who you are signed in as, with Refresh and Settings; or
/// how to sign in.
pub fn section(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let server = server(app);
    if server.is_empty() {
        widgets::label(ui, tr("Choose your team's server in Settings, under Server, then sign in here."), t.text_secondary);
        if widgets::button(ui, tr("Open Settings"), false, true).clicked() {
            open_settings(app, crate::settings::Tab::Server);
        }
        return;
    }
    let Some((name, ..)) = signed_in(app, &server) else {
        widgets::label(ui, &trf("Sign in to {server} to see the files shared with you.", &[("server", &server_host(&server))]), t.text_secondary);
        sign_in_buttons(app, ui, &server);
        return;
    };
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        let shown = trf("{name} on {server}", &[("name", &name), ("server", &server_host(&server))]);
        ui.label(RichText::new(shown).font(regular(12.0)).color(t.text_secondary));
        if widgets::icon_button(ui, crate::icons::Icon::Reset, tr("Refresh")) {
            refresh(app, &ctx);
        }
        if widgets::icon_button(ui, crate::icons::Icon::Settings, tr("Account and server settings")) {
            open_settings(app, crate::settings::Tab::Account);
        }
    });
}

/// Show Home ▸ Settings at `tab`.
fn open_settings(app: &mut FigApp, tab: crate::settings::Tab) {
    app.ui.home_view.section = crate::home::Section::Settings;
    app.ui.home_view.settings.tab = tab;
    app.ui.home_view.file_query.clear();
}

/// Settings ▸ Account: who you are, your password and signing out; or signing in.
pub fn account_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    profile(app, ui, t);
    ui.add_space(20.0);
    let server = server(app);
    if server.is_empty() {
        widgets::label(ui, tr("Choose your team's server under Server first, then sign in here."), t.text_secondary);
        return;
    }
    let Some((name, email, admin)) = signed_in(app, &server) else {
        crate::settings::heading(ui, t, tr("Sign in"));
        widgets::label(
            ui,
            &trf("Sign in to {server} to see your drafts and your team's files.", &[("server", &server_host(&server))]),
            t.text_secondary,
        );
        sign_in_buttons(app, ui, &server);
        return;
    };
    crate::settings::heading(ui, t, tr("Your account"));
    ui.label(RichText::new(&name).font(semibold(16.0)).color(t.text));
    note(ui, t, &email);
    let role = match app.ui.account.org.as_ref().filter(|o| o.supported) {
        Some(org) => org.seat.label(),
        None if admin => tr("Admin"),
        None => tr("Member"),
    };
    note(ui, t, &format!("{role} · {}", server_host(&server)));
    ui.add_space(20.0);
    password_form(app, ui, t);
    ui.add_space(20.0);
    crate::settings::heading(ui, t, tr("Sign out"));
    note(ui, t, &trf("Signs you out of {server} on this computer.", &[("server", &server_host(&server))]));
    if widgets::button(ui, tr("Sign out"), false, true).clicked() {
        let ctx = ui.ctx().clone();
        app.run_background(&ctx, "account.signOut", json!({"server": server}), Box::new(|app, _, _| app.ui.account.forget_files()));
    }
}

/// What a level of access is called.
fn level(access: &str) -> String {
    match access {
        "edit" => tr("Can edit").to_string(),
        "comment" => tr("Can comment").to_string(),
        _ => tr("Can view").to_string(),
    }
}

fn ask_members(app: &mut FigApp, ctx: &egui::Context, file: &str) {
    let params = json!({"server": server(app), "file": file});
    app.run_background(
        ctx,
        "account.members",
        params,
        Box::new(|app, _, v| {
            if let Some(d) = app.ui.account.share.as_mut() {
                d.members = v["members"].as_array().cloned().unwrap_or_default();
            }
        }),
    );
}

fn ask_agents(app: &mut FigApp, ctx: &egui::Context) {
    let params = json!({"server": server(app)});
    app.run_background(
        ctx,
        "account.agentTokens",
        params,
        Box::new(|app, _, v| app.ui.account.agents.list = Some(v["tokens"].as_array().cloned().unwrap_or_default())),
    );
}

/// Days from now until `expires` (Unix seconds), at least 0. The engine's clock: `std`'s panics in
/// the browser build (Admin ▸ Invites stopped the page there).
fn days_left(expires: i64) -> i64 {
    let now = i64::try_from(figcraft_engine::cmd::comment::now_secs()).unwrap_or(i64::MAX);
    (expires.saturating_sub(now)).max(0) / 86_400
}

/// Settings ▸ Tokens for agents: what a token lets an agent do, yours with End, and making one.
pub fn agents_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let ctx = ui.ctx().clone();
    let ctx = &ctx;
    let mut a = std::mem::take(&mut app.ui.account.agents);
    let mut end = None;
    widgets::label(
        ui,
        tr(
            "A token lets an AI agent, such as Claude, work in your files for you: it opens them with at most the access you choose, shows as acting for you, can't share, manage people or delete, and ends after 30 days.",
        ),
        t.text_secondary,
    );
    ui.add_space(6.0);
    match &a.list {
        None => widgets::label(ui, tr("Asking the server…"), t.text_secondary),
        Some(list) if list.is_empty() => widgets::label(ui, tr("You have no tokens for agents."), t.text_secondary),
        Some(list) => {
            for tok in list {
                let (id, label) = (tok["id"].as_str().unwrap_or_default(), tok["label"].as_str().unwrap_or_default());
                let ends = trf(
                    "{access} · ends in {days} days",
                    &[
                        ("access", &level(tok["access"].as_str().unwrap_or_default())),
                        ("days", &days_left(tok["expires"].as_i64().unwrap_or(0)).to_string()),
                    ],
                );
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).color(t.text));
                    ui.label(RichText::new(ends).font(regular(11.0)).color(t.text_secondary));
                    if widgets::button(ui, &trf("End {name}", &[("name", &label)]), false, true).clicked() {
                        end = Some(id.to_string());
                    }
                });
            }
        }
    }
    ui.add_space(20.0);
    crate::settings::heading(ui, t, tr("Make a token"));
    ui.horizontal(|ui| {
        if let Some(v) = widgets::text_field_named(ui, Id::unique("agent_label"), &a.label, FIELD_W - 60.0, tr("Name (Claude)")) {
            a.label = v;
        }
        let options: Vec<String> = LEVELS.iter().map(|l| level(l)).collect();
        if let Some(picked) = widgets::combo_field(ui, Id::unique("agent_access"), &level(&a.access), 130.0, &options)
            && let Some(i) = options.iter().position(|o| *o == picked)
        {
            a.access = LEVELS[i].to_string();
        }
    });
    let make = widgets::button(ui, tr("Make a token"), true, true).clicked();
    if let Some(token) = &a.made {
        ui.add_space(6.0);
        widgets::label(
            ui,
            tr("Copy it now: it isn't shown again. Give it to your agent as FIGCRAFT_TOKEN, with this server as FIGCRAFT_SERVER."),
            t.text_secondary,
        );
        ui.horizontal(|ui| {
            if widgets::button(ui, tr("Copy token"), true, true).clicked() {
                ui.ctx().copy_text(token.clone());
            }
        });
    }
    ui.add_space(6.0);
    widgets::label(
        ui,
        tr("On the computer the agent runs on, figcraft-cli account login makes one and keeps it for figcraft-cli mcp, without showing it."),
        t.text_secondary,
    );
    // Put back before the requests: their answers land in it.
    app.ui.account.agents = a.clone();
    if let Some(id) = end {
        app.run_background(ctx, "account.revokeAgentToken", json!({"server": server(app), "id": id}), Box::new(|app, ctx, _| ask_agents(app, ctx)));
    }
    if make {
        let label = if a.label.trim().is_empty() { "Claude".to_string() } else { a.label.trim().to_string() };
        let params = json!({"server": server(app), "access": a.access, "label": label});
        app.run_background(
            ctx,
            "account.agentToken",
            params,
            Box::new(|app, ctx, v| {
                app.ui.account.agents.made = v["token"].as_str().map(str::to_string);
                ask_agents(app, ctx);
            }),
        );
    }
}

/// Everyone on the server with their seat (`account.orgUsers`); a server from before seats lists
/// them with `account.users` (admins and editors).
fn ask_people(app: &mut FigApp, ctx: &egui::Context) {
    let params = json!({"server": server(app)});
    if !seats(app) {
        return app.run_background(ctx, "account.users", params, Box::new(|app, _, v| app.ui.account.people = v["users"].as_array().cloned()));
    }
    app.run_background(ctx, "account.orgUsers", params, Box::new(|app, _, v| app.ui.account.people = v["users"].as_array().cloned()));
}

/// Whether your team's server knows seats and teams (as `account.org` last answered).
pub fn seats(app: &FigApp) -> bool {
    app.ui.account.org.as_ref().is_some_and(|o| o.supported)
}

/// The sign-in (or make an account) window.
fn form(app: &mut FigApp, ctx: &egui::Context, t: &Tokens) {
    let Some(mut f) = app.ui.account.form.take() else { return };
    let mut open = true;
    let mut submit = false;
    let title = if f.reset {
        tr("Choose a new password")
    } else if f.invite {
        tr("Make your account")
    } else {
        tr("Sign in")
    };
    crate::dialogs::window(title, ctx).open(&mut open).show(ctx, |ui| {
        ui.set_width(FIELD_W + 20.0);
        // Typed in place: the form follows every keystroke (the button lights as the last field
        // is filled), and Enter in a field submits once the form is ready.
        let mut entered = false;
        let mut field = |ui: &mut Ui, label: &str, value: &mut String, secret: bool| {
            widgets::label(ui, label, t.text_secondary);
            let id = Id::unique(("account_form", label));
            let r = if secret { widgets::secret_input(ui, id, value, FIELD_W, "") } else { widgets::text_input(ui, id, value, FIELD_W, "") };
            crate::a11y::text(&r, label, if secret { "" } else { value });
            entered |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        };
        field(ui, tr("Server"), &mut f.server, false);
        if f.reset {
            field(ui, tr("Reset code"), &mut f.code, false);
        } else if f.invite {
            field(ui, tr("Invite code"), &mut f.code, false);
            field(ui, tr("Your name"), &mut f.name, false);
        }
        if !f.reset {
            field(ui, tr("Email"), &mut f.email, false);
        }
        let new_password = f.invite || f.reset;
        field(ui, if new_password { tr("Choose a password (at least 8 characters)") } else { tr("Password") }, &mut f.password, true);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ready = f.ready();
            let go = if f.reset {
                tr("Set password")
            } else if f.invite {
                tr("Make account")
            } else {
                tr("Sign in")
            };
            submit = widgets::button(ui, go, true, ready).clicked() || (entered && ready);
            let other = if f.invite || f.reset { tr("I already have an account") } else { tr("I have an invite") };
            if widgets::button(ui, other, false, true).clicked() {
                f.invite = !(f.invite || f.reset);
                f.reset = false;
            }
        });
        ui.label(
            RichText::new(tr("Your password goes only to this server; this computer keeps a sign-in for it, not the password."))
                .font(regular(11.0))
                .color(t.text_secondary),
        );
    });
    if submit {
        let (cmd, params) = f.request();
        // The server in Preferences becomes this one, so the section shows what you signed in to.
        let server = f.server.trim().to_string();
        app.run("pref.publishServer", json!({"url": server}));
        app.run_background(
            ctx,
            cmd,
            params,
            Box::new(|app, ctx, _| {
                app.ui.account.form = None;
                app.ui.account.forget_files();
                refresh(app, ctx);
            }),
        );
        // The form stays (its password cleared) until the server says yes; a refusal shows why.
        f.password.clear();
    }
    if open {
        app.ui.account.form = Some(f);
    }
}

/// Who may open a file, with what; add people by email.
fn share_dialog(app: &mut FigApp, ctx: &egui::Context, t: &Tokens) {
    let Some(mut d) = app.ui.account.share.take() else { return };
    let mut open = true;
    let mut change: Option<(String, String)> = None;
    crate::dialogs::window(&trf("Share {file}", &[("file", &d.name)]), ctx).open(&mut open).show(ctx, |ui| {
        ui.set_width(FIELD_W + 160.0);
        widgets::label(ui, tr("People with access"), t.text);
        let options: Vec<String> = LEVELS.iter().map(|l| level(l)).collect();
        for m in &d.members {
            let (email, name) = (m["email"].as_str().unwrap_or_default(), m["name"].as_str().unwrap_or_default());
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{name} ({email})")).color(t.text));
                if m["owner"] == true {
                    ui.label(RichText::new(tr("Owner")).color(t.text_secondary));
                    return;
                }
                let current = level(m["access"].as_str().unwrap_or_default());
                if let Some(picked) = widgets::combo_field(ui, Id::unique(("member_access", email)), &current, 130.0, &options)
                    && let Some(i) = options.iter().position(|o| *o == picked)
                {
                    change = Some((email.to_string(), LEVELS[i].to_string()));
                }
                if widgets::button(ui, &trf("Remove {name}", &[("name", &name)]), false, true).clicked() {
                    change = Some((email.to_string(), "none".into()));
                }
            });
        }
        ui.add_space(8.0);
        widgets::label(ui, tr("Add someone by the email of their account"), t.text_secondary);
        ui.horizontal(|ui| {
            if let Some(v) = widgets::text_field_named(ui, Id::unique("share_email"), &d.email, FIELD_W - 60.0, tr("Email")) {
                d.email = v;
            }
            let current = level(&d.access);
            if let Some(picked) = widgets::combo_field(ui, Id::unique("share_access"), &current, 130.0, &options)
                && let Some(i) = options.iter().position(|o| *o == picked)
            {
                d.access = LEVELS[i].to_string();
            }
            if widgets::button(ui, tr("Add"), true, !d.email.trim().is_empty()).clicked() {
                change = Some((d.email.trim().to_string(), d.access.clone()));
            }
        });
        ui.label(
            RichText::new(tr("They need an account on this server first: an admin invites them from the Admin window's Invites tab."))
                .font(regular(11.0))
                .color(t.text_secondary),
        );
    });
    if let Some((email, access)) = change {
        let params = json!({"server": server(app), "file": d.file, "email": email, "access": access});
        app.run_background(
            ctx,
            "account.share",
            params,
            Box::new(|app, _, v| {
                let members = v["members"].as_array().cloned().unwrap_or_default();
                // Shared with someone now (or with no one again): it moves between Drafts and Team.
                let shared = members.iter().any(|m| m["owner"] != true);
                if let Some(d) = app.ui.account.share.as_mut() {
                    for f in app.ui.account.files.iter_mut().flatten().filter(|f| f["file"] == d.file.as_str()) {
                        f["shared"] = json!(shared);
                    }
                    d.members = members;
                    d.email.clear();
                }
            }),
        );
    }
    if open {
        app.ui.account.share = Some(d);
    }
}

/// The admin panel's tabs.
const ADMIN_TABS: usize = 4;

/// Settings ▸ Admin: People (find someone; make them an admin, disable them, reset their
/// password), Invites (make one; the open ones, to withdraw), Files (every file on the server:
/// open, share, rename, delete) and Activity (the server's audit log).
pub fn admin_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let list = app.ui.account.people.clone();
    let mut act: Option<AdminAct> = None;
    let me = signed_in(app, &server(app)).map(|(_, email, _)| email).unwrap_or_default();
    let tabs = [tr("People"), tr("Invites"), tr("Files"), tr("Activity")];
    if let Some(i) = widgets::segmented_text(ui, &tabs, app.ui.account.admin_tab.min(ADMIN_TABS - 1)) {
        act = Some(AdminAct::Tab(i));
    }
    ui.add_space(12.0);
    match app.ui.account.admin_tab {
        0 => people_tab(app, ui, t, list.as_deref(), &me, &mut act),
        1 => invites_tab(app, ui, t, &mut act),
        2 => files_tab(app, ui, t, &mut act),
        _ => activity_tab(app, ui, t, &mut act),
    }
    if let Some(a) = act {
        admin_act(app, &ui.ctx().clone(), a);
    }
}

/// What the admin window asks for.
enum AdminAct {
    Tab(usize),
    SetUser(Value),
    SetSeat(u64, Seat),
    Reset(u64, String),
    Invite,
    Withdraw(String),
    Rename(String, String),
    Delete(String),
    Refresh,
}

fn admin_act(app: &mut FigApp, ctx: &egui::Context, a: AdminAct) {
    let server = server(app);
    match a {
        AdminAct::Tab(i) => {
            app.ui.account.admin_tab = i;
            match i {
                0 => ask_people(app, ctx),
                1 => ask_invites(app, ctx),
                2 => refresh(app, ctx),
                _ => ask_activity(app, ctx),
            }
        }
        AdminAct::Refresh => admin_act(app, ctx, AdminAct::Tab(app.ui.account.admin_tab)),
        AdminAct::SetUser(mut p) => {
            p["server"] = json!(server);
            app.run_background(ctx, "account.setUser", p, Box::new(|app, ctx, _| ask_people(app, ctx)));
        }
        AdminAct::SetSeat(id, seat) => {
            // A server from before seats has two roles: an admin and an editor.
            let (cmd, p) = if seats(app) {
                ("account.setSeat", json!({"server": server, "id": id, "seat": seat.id()}))
            } else {
                ("account.setUser", json!({"server": server, "id": id, "admin": seat == Seat::Admin}))
            };
            app.run_background(ctx, cmd, p, Box::new(|app, ctx, _| ask_people(app, ctx)));
        }
        AdminAct::Reset(id, name) => app.run_background(
            ctx,
            "account.resetPassword",
            json!({"server": server, "id": id}),
            Box::new(move |app, _, v| app.ui.account.reset = v["code"].as_str().map(|c| (name, c.to_string()))),
        ),
        AdminAct::Invite => {
            let seat = app.ui.account.invite_seat;
            let params =
                if seats(app) { json!({"server": server, "seat": seat.id()}) } else { json!({"server": server, "admin": seat == Seat::Admin}) };
            app.run_background(
                ctx,
                "account.invite",
                params,
                Box::new(move |app, ctx, v| {
                    app.ui.account.invite = v["code"].as_str().map(|c| (c.to_string(), seat));
                    ask_invites(app, ctx);
                }),
            );
        }
        AdminAct::Withdraw(id) => {
            app.run_background(ctx, "account.revokeInvite", json!({"server": server, "id": id}), Box::new(|app, ctx, _| ask_invites(app, ctx)))
        }
        AdminAct::Rename(file, name) => {
            app.ui.account.renaming = None;
            app.run_background(
                ctx,
                "account.renameFile",
                json!({"server": server, "file": file, "name": name}),
                Box::new(|app, ctx, _| refresh(app, ctx)),
            );
        }
        AdminAct::Delete(file) => {
            app.ui.account.deleting = None;
            app.run_background(
                ctx,
                "account.removeFile",
                json!({"server": server, "file": file}),
                Box::new(|app, ctx, _| {
                    app.toast(tr("File deleted from the server"));
                    refresh(app, ctx);
                }),
            );
        }
    }
}

fn ask_invites(app: &mut FigApp, ctx: &egui::Context) {
    let params = json!({"server": server(app)});
    app.run_background(ctx, "account.invites", params, Box::new(|app, _, v| app.ui.account.invites = v["invites"].as_array().cloned()));
}

fn ask_activity(app: &mut FigApp, ctx: &egui::Context) {
    let params = json!({"server": server(app), "limit": 200});
    app.run_background(ctx, "account.activity", params, Box::new(|app, _, v| app.ui.account.activity = v["events"].as_array().cloned()));
}

/// A small, secondary line of text.
fn note(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.label(RichText::new(text).font(regular(11.0)).color(t.text_secondary));
}

/// A seat dropdown in a row: `seat` now; the seat picked, when one is. A server from before seats
/// offers Editor and Admin only (`viewers` false).
fn seat_dropdown(ui: &mut Ui, seat: Seat, name: &str, viewers: bool) -> Option<Seat> {
    let resp = widgets::dropdown(ui, seat.label(), SEAT_W, None).on_hover_text(trf("Seat of {name}", &[("name", &name)]));
    let mut picked = None;
    crate::right::menu_popup(&resp).width(SEAT_W + 40.0).show(|ui| {
        for s in Seat::ALL.into_iter().filter(|s| viewers || *s != Seat::View) {
            if crate::right::menu_check(ui, s == seat, s.label(), "") {
                picked = (s != seat).then_some(s);
                ui.close();
            }
        }
    });
    picked
}

/// The seat dropdown's width.
const SEAT_W: f32 = 110.0;

fn people_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens, list: Option<&[Value]>, me: &str, act: &mut Option<AdminAct>) {
    let Some(users) = list else { return widgets::label(ui, tr("Asking the server…"), t.text_secondary) };
    if let Some(v) = widgets::text_field(ui, Id::unique("admin_search"), &app.ui.account.search, FIELD_W, tr("Search people")) {
        app.ui.account.search = v;
    }
    let q = app.ui.account.search.trim().to_lowercase();
    let found: Vec<&Value> = users
        .iter()
        .filter(|u| q.is_empty() || [&u["name"], &u["email"]].iter().any(|f| f.as_str().is_some_and(|s| s.to_lowercase().contains(&q))))
        .collect();
    note(ui, t, &trf("{shown} of {total} people", &[("shown", &found.len()), ("total", &users.len())]));
    let viewers = seats(app);
    if viewers {
        note(ui, t, tr("Viewers view and comment. Editors edit and make files. Admins also manage people, teams and every file."));
    } else {
        note(ui, t, tr("Editors edit the files shared with them. Admins edit every file and manage people."));
    }
    ui.add_space(8.0);
    let width = ui.available_width();
    for u in found {
        let (id, name, email) = (u["id"].as_u64().unwrap_or(0), u["name"].as_str().unwrap_or_default(), u["email"].as_str().unwrap_or_default());
        let (seat, disabled, mine) = (Seat::of(u), u["disabled"] == true, email == me);
        widgets::separator(ui);
        ui.horizontal(|ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    let ink = if disabled { t.text_secondary } else { t.text };
                    ui.label(RichText::new(name).color(ink));
                    let tags: Vec<&str> =
                        [(mine, tr("You")), (disabled, tr("Disabled"))].into_iter().filter(|(on, _)| *on).map(|(_, tag)| tag).collect();
                    if !tags.is_empty() {
                        note(ui, t, &tags.join(" · "));
                    }
                });
                note(ui, t, email);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if mine {
                    // Your own account: another admin changes it (no menu, no dropdown).
                    ui.add_space(28.0);
                    ui.label(RichText::new(seat.label()).font(regular(11.0)).color(t.text_secondary))
                        .on_hover_text(tr("Your own account: another admin changes it."));
                    return;
                }
                let more = crate::icons::button(ui, crate::icons::Icon::Dots, 24.0, false, &trf("Actions for {name}", &[("name", &name)]));
                crate::right::menu_popup(&more).width(200.0).show(|ui| {
                    if crate::right::menu_item(ui, tr("Reset password…"), "") {
                        *act = Some(AdminAct::Reset(id, name.to_string()));
                        ui.close();
                    }
                    let toggle = if disabled { tr("Enable account") } else { tr("Disable account") };
                    if crate::right::menu_item(ui, toggle, "") {
                        *act = Some(AdminAct::SetUser(json!({"id": id, "disabled": !disabled})));
                        ui.close();
                    }
                });
                if let Some(s) = seat_dropdown(ui, seat, name, viewers) {
                    *act = Some(AdminAct::SetSeat(id, s));
                }
            });
        });
    }
    if let Some((name, code)) = &app.ui.account.reset {
        widgets::separator(ui);
        ui.add_space(6.0);
        widgets::label(
            ui,
            &trf(
                "{name} was signed out everywhere. This code lets them choose a new password once, within a day. Send it to them:",
                &[("name", name)],
            ),
            t.text_secondary,
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new(code).monospace().color(t.text));
            if widgets::button(ui, tr("Copy"), false, true).clicked() {
                ui.ctx().copy_text(code.clone());
            }
        });
        widgets::label(ui, tr("In FigCraft they open Home, choose Team, then I have a reset code."), t.text_secondary);
    }
}

fn invites_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens, act: &mut Option<AdminAct>) {
    crate::settings::heading(ui, t, tr("Invite someone"));
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Seat")).font(regular(12.0)).color(t.text_secondary));
        let viewers = seats(app);
        // A server from before seats has no viewers: its plain invite makes an editor.
        if !viewers && app.ui.account.invite_seat == Seat::View {
            app.ui.account.invite_seat = Seat::Edit;
        }
        if let Some(s) = seat_dropdown(ui, app.ui.account.invite_seat, tr("the invited person"), viewers) {
            app.ui.account.invite_seat = s;
        }
        if widgets::button(ui, tr("Make an invite code"), true, true).clicked() {
            *act = Some(AdminAct::Invite);
        }
    });
    if let Some((code, seat)) = &app.ui.account.invite {
        ui.add_space(6.0);
        let kind = match seat {
            Seat::Admin => tr("an admin account"),
            Seat::Edit => tr("an editor's account"),
            Seat::View => tr("a viewer's account"),
        };
        widgets::label(ui, &trf("This code makes {kind} once, within 7 days. Send it to them:", &[("kind", &kind)]), t.text_secondary);
        ui.horizontal(|ui| {
            ui.label(RichText::new(code).monospace().color(t.text));
            if widgets::button(ui, tr("Copy"), false, true).clicked() {
                ui.ctx().copy_text(code.clone());
            }
        });
        let address = server(app);
        let host = server_host(&address);
        widgets::label(
            ui,
            &trf("In FigCraft they open Home, choose Team, then I have an invite, and enter the server {server}.", &[("server", &host)]),
            t.text_secondary,
        );
    }
    ui.add_space(10.0);
    widgets::separator(ui);
    ui.add_space(6.0);
    widgets::label(ui, tr("Open invites"), t.text);
    match &app.ui.account.invites {
        None => widgets::label(ui, tr("Asking the server…"), t.text_secondary),
        Some(list) if list.is_empty() => note(ui, t, tr("Every invite was used or has ended.")),
        Some(list) => {
            for i in list {
                let kind = if i["admin"] == true { tr("Admin invite") } else { tr("Invite") };
                let made = crate::comments::ago_long(i["created"].as_u64().unwrap_or(0));
                let ends = trf("ends in {days} days", &[("days", &days_left(i["expires"].as_i64().unwrap_or(0)))]);
                let id = i["id"].as_str().unwrap_or_default().to_string();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(kind).color(t.text));
                    note(ui, t, &format!("{made} · {ends}"));
                    if widgets::button(ui, tr("Withdraw"), false, true).clicked() {
                        *act = Some(AdminAct::Withdraw(id));
                    }
                });
            }
        }
    }
}

/// Every file on the server as cards (or a table), each with its menu: open, share, rename,
/// delete.
fn files_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens, _act: &mut Option<AdminAct>) {
    let server = server(app);
    let Some(files) = app.ui.account.files.clone() else { return widgets::label(ui, tr("Asking the server…"), t.text_secondary) };
    let shown: Vec<_> = files.iter().map(|f| super::home_recents::Shown::team(&server, f, f["shared"].as_bool())).collect();
    let title = trn("{n} files on the server", files.len(), &[]);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        super::home_recents::show(app, ui, t, &title, shown, tr("There are no files on the server yet."));
    });
}

fn activity_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens, act: &mut Option<AdminAct>) {
    ui.horizontal(|ui| {
        note(ui, t, tr("Sign-ins, sharing, deletions and resets on this server, newest first."));
        if widgets::button(ui, tr("Refresh"), false, true).clicked() {
            *act = Some(AdminAct::Refresh);
        }
    });
    ui.add_space(4.0);
    match &app.ui.account.activity {
        None => widgets::label(ui, tr("Asking the server…"), t.text_secondary),
        Some(list) if list.is_empty() => note(ui, t, tr("Nothing has happened on this server yet.")),
        Some(list) => {
            for e in list {
                let event = e["event"].as_str().unwrap_or_default().replace('_', " ");
                let who = e["who"].as_str().filter(|w| !w.is_empty()).map_or_else(|| tr("not signed in").to_string(), str::to_string);
                let when = crate::comments::ago_long(e["time"].as_u64().unwrap_or(0));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(event).font(semibold(11.0)).color(t.text));
                    note(ui, t, &format!("{when} · {who} · {}", e["ip"].as_str().unwrap_or_default()));
                });
                if let Some(d) = e["detail"].as_str().filter(|d| !d.is_empty()) {
                    note(ui, t, d);
                }
                ui.add_space(4.0);
            }
        }
    }
}

/// Changing your own password: the current one, then the new one twice. Your other sign-ins end.
fn password_form(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let mut f = std::mem::take(&mut app.ui.account.password);
    crate::settings::heading(ui, t, tr("Change your password"));
    for (label, value) in
        [(tr("Current password"), &mut f.old), (tr("New password (at least 8 characters)"), &mut f.new), (tr("New password again"), &mut f.again)]
    {
        widgets::label(ui, label, t.text_secondary);
        if let Some(v) = widgets::secret_field_named(ui, Id::unique(("change_password", label)), value, FIELD_W, label) {
            *value = v;
        }
    }
    let matches = f.new == f.again;
    if !f.again.is_empty() && !matches {
        note(ui, t, tr("The new passwords don't match."));
    }
    ui.add_space(4.0);
    let submit = widgets::button(ui, tr("Change password"), true, !f.old.is_empty() && f.new.chars().count() >= 8 && matches).clicked();
    note(ui, t, tr("Your other sign-ins on this server end, including tokens for agents."));
    if submit {
        let params = json!({"server": server(app), "old": f.old, "new": f.new});
        let ctx = ui.ctx().clone();
        app.run_background(
            &ctx,
            "account.changePassword",
            params,
            Box::new(|app, _, _| {
                app.ui.account.password = PasswordForm::default();
                app.toast(tr("Password changed"));
            }),
        );
        f.old.clear();
    }
    app.ui.account.password = f;
}
