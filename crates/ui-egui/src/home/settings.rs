//! Home ▸ Settings, at the bottom of the sidebar: one page for your account and your team's
//! server, in tabs. Account (who you are signed in as, your password, signing out; signing in when
//! you aren't), Admin for admins (people, invites, every file, activity), Tokens for agents, and
//! Server (which server is your team's, and joining a file someone shared with a code). Each tab
//! asks the server what it lists when it shows; Preferences keeps the app's own settings.

use egui::{Align2, Rect, Ui, pos2};
use serde_json::json;

use crate::FigApp;
use crate::i18n::{tr, tr_noop};
use crate::theme::{Tokens, semibold};
use crate::widgets;

/// A tab of the Settings page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Account,
    Admin,
    Agents,
    Server,
}

impl Tab {
    const ALL: [(Tab, &str); 4] = [
        (Tab::Account, tr_noop("Account")),
        (Tab::Admin, tr_noop("Admin")),
        (Tab::Agents, tr_noop("Tokens for agents")),
        (Tab::Server, tr_noop("Server")),
    ];

    /// The id `ui.set {settingsTab}` and `ui.inspect` use.
    pub fn id(self) -> &'static str {
        match self {
            Tab::Account => "account",
            Tab::Admin => "admin",
            Tab::Agents => "agents",
            Tab::Server => "server",
        }
    }

    pub fn parse(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().map(|(tab, _)| tab).find(|tab| tab.id() == id)
    }
}

/// What the Settings page remembers.
#[derive(Default)]
pub struct SettingsUi {
    pub tab: Tab,
    /// The frame the page last drew in: shown again after a gap, its tab asks the server again.
    drawn: Option<u64>,
    /// The tab that last asked.
    asked: Option<Tab>,
}

/// The tabs you have: Admin only for an admin, and Admin and Tokens for agents only signed in.
fn tabs(app: &FigApp) -> Vec<(Tab, &'static str)> {
    let account = crate::accounts::me(app);
    Tab::ALL
        .into_iter()
        .filter(|(tab, _)| match tab {
            Tab::Admin => account.as_ref().is_some_and(|(_, _, admin)| *admin),
            Tab::Agents => account.is_some(),
            _ => true,
        })
        .collect()
}

/// The Settings page, in `main`.
pub fn page(app: &mut FigApp, ui: &mut Ui, main: Rect, t: &Tokens) {
    let ctx = ui.ctx().clone();
    let tabs = tabs(app);
    // A tab you no longer have (signed out, no longer an admin) falls back to Account.
    if !tabs.iter().any(|(tab, _)| *tab == app.ui.home_view.settings.tab) {
        app.ui.home_view.settings.tab = Tab::Account;
    }
    let frame = ctx.cumulative_frame_nr();
    let s = &mut app.ui.home_view.settings;
    let gap = s.drawn.replace(frame).is_none_or(|d| d.saturating_add(1) < frame);
    if gap || s.asked != Some(s.tab) {
        s.asked = Some(s.tab);
        let tab = s.tab;
        crate::accounts::settings_shown(app, &ctx, tab);
    }
    ui.painter().text(main.min, Align2::LEFT_TOP, tr("Settings"), semibold(18.0), t.text);
    let body = Rect::from_min_max(pos2(main.min.x, main.min.y + 40.0), main.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
        let labels: Vec<&str> = tabs.iter().map(|(_, label)| tr(label)).collect();
        let current = tabs.iter().position(|(tab, _)| *tab == app.ui.home_view.settings.tab).unwrap_or(0);
        let picked = ui.scope(|ui| {
            ui.set_max_width(140.0 * labels.len() as f32);
            widgets::segmented_text(ui, &labels, current)
        });
        if let Some(i) = picked.inner
            && let Some((tab, _)) = tabs.get(i)
        {
            app.ui.home_view.settings.tab = *tab;
        }
        ui.add_space(16.0);
        egui::ScrollArea::vertical().id_salt("home_settings").auto_shrink([false, false]).show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.set_max_width(720.0);
            match app.ui.home_view.settings.tab {
                Tab::Account => crate::accounts::account_tab(app, ui, t),
                Tab::Admin => crate::accounts::admin_tab(app, ui, t),
                Tab::Agents => crate::accounts::agents_tab(app, ui, t),
                Tab::Server => server_tab(app, ui, t),
            }
        });
    });
}

/// A heading inside a tab.
pub(crate) fn heading(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.label(egui::RichText::new(text).font(semibold(13.0)).color(t.text));
}

/// Settings ▸ Server: your team's server (fixed in team mode), and joining with a code.
fn server_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    heading(ui, t, tr("Your team's server"));
    if let Some(server) = crate::team::server(app) {
        widgets::label(ui, figcraft_engine::online::server_host(&server), t.text);
        widgets::label(ui, tr("This app works on your team's server: new files go there, and you open them with your account."), t.text_secondary);
    } else {
        widgets::label(ui, tr("Where your team's files are kept and shared. Ask your admin for its address."), t.text_secondary);
        let prefs = &app.session.prefs;
        let usual = prefs.publish_server == figcraft_engine::live::DEFAULT_SERVER;
        let address = prefs.publish_server.clone();
        ui.horizontal(|ui| {
            let name = tr("Server address");
            if let Some(url) = widgets::text_field_named(ui, egui::Id::unique("settings_publish_server"), &address, 320.0, name) {
                app.run("pref.publishServer", json!({"url": url}));
            }
            if widgets::button(ui, tr("Reset"), false, !usual).on_hover_text(tr("Back to the FigCraft server")).clicked() {
                app.run("pref.publishServer", json!({}));
            }
        });
        if app.session.prefs.publish_server.trim().is_empty() {
            widgets::label(ui, tr("Online sharing is off: files are shared on the local network only."), t.text_secondary);
        }
        ui.add_space(20.0);
        heading(ui, t, tr("Join with a code"));
        widgets::label(ui, tr("Someone shared a file with a code or an invite link: enter it to join them."), t.text_secondary);
        crate::live::join_row(app, ui, 260.0);
    }
    if let Some(session) = app.ui.live.home_join {
        crate::live::join_status(app, ui, t, session);
    }
}
