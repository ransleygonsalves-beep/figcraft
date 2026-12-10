//! The home screen, as a design tool's file browser has it: Recents (new file, open, the Getting
//! started tips, the open files, then every file you opened, on this computer or on your team's
//! server, as cards or a table: [`crate::home_recents`]), Drafts (your files on the team's server
//! shared with no one) and Team (the files shared among the team, and what you published from
//! this computer: [`crate::online`]). Settings, at the bottom of the sidebar, holds your account,
//! the admin's tools and your team's server ([`crate::settings`]).

use egui::{Align2, Color32, CornerRadius, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;

use crate::FigApp;
use crate::a11y;
use crate::i18n::{tr, tr_noop};
use crate::icons::{self, Icon};
use crate::theme::{ACCENT, Tokens, regular, semibold};
use crate::widgets;
pub mod accounts;
pub mod home_recents;
pub mod online;
pub mod settings;
pub mod sign_in;
pub mod teams;

/// The section the home screen shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Recents,
    Drafts,
    /// The files shared with you that aren't in a team of yours (and, outside team mode, what you
    /// published from this computer).
    Shared,
    /// A team's page: [`Home::team`] says which.
    TeamPage,
    /// Kept at the bottom of the sidebar, above Preferences.
    Settings,
}

impl Section {
    /// The sidebar, top to bottom.
    const ALL: [(Section, Icon, &str); 3] = [
        (Section::Recents, Icon::Clock, tr_noop("Recents")),
        (Section::Drafts, Icon::Page, tr_noop("Drafts")),
        (Section::Shared, Icon::Online, tr_noop("Shared with you")),
    ];

    /// The id `ui.set {homeSection}` and `ui.inspect` use.
    pub fn id(self) -> &'static str {
        match self {
            Section::Recents => "recents",
            Section::Drafts => "drafts",
            Section::Shared => "shared",
            Section::TeamPage => "teamPage",
            Section::Settings => "settings",
        }
    }

    /// `online` and `team`, its ids before it was renamed, still name Shared with you.
    pub fn parse(id: &str) -> Option<Section> {
        let id = if matches!(id, "online" | "team") { "shared" } else { id };
        Section::ALL.into_iter().map(|(section, ..)| section).chain([Section::TeamPage, Section::Settings]).find(|section| section.id() == id)
    }
}

/// The home screen's own state.
#[derive(Default)]
pub struct Home {
    pub section: Section,
    /// Searches the files the home screen knows from its sidebar.
    pub file_query: String,
    /// The recent files: what is known about each, and the selection.
    pub recents: crate::home_recents::Recents,
    pub settings: settings::SettingsUi,
    /// The team whose page shows ([`Section::TeamPage`]): its id.
    pub team: Option<String>,
    pub team_page: teams::PageUi,
}

const SIDEBAR: f32 = 240.0;
/// The Getting started card is as wide as three of these and the gaps between them.
const CARD_W: f32 = 248.0;
const GAP: f32 = 20.0;

/// The Getting started tips: (title, what to do, the command whose shortcut shows).
const TIPS: [(&str, &str, &str); 6] = [
    (tr_noop("Draw a frame"), tr_noop("Pick the Frame tool, then drag on the canvas or choose a device size"), "tool.frame"),
    (tr_noop("Add auto layout"), tr_noop("Select layers and they space themselves as their content changes"), "layout.add"),
    (tr_noop("Make a component"), tr_noop("Turn a layer into a component, reuse it, and change every copy at once"), "component.create"),
    (tr_noop("Prototype"), tr_noop("Link frames on the Prototype tab, then present the flow"), "proto.present"),
    (tr_noop("Share with a code"), tr_noop("Start sharing with the Share button, then pass on the code it gives"), "collab.share"),
    (tr_noop("Export"), tr_noop("Export frames and layers as PNG, JPG, SVG or PDF"), "file.export"),
];

/// A row of the home screen's file lists.
pub(crate) struct FileRow<'a> {
    /// The mark before the name, and its colour.
    pub mark: Option<(Icon, Color32)>,
    pub name: &'a str,
    pub ink: Color32,
    /// What its right end says (a path, where the file is), with its size and colour.
    pub detail: &'a str,
    pub detail_size: f32,
    pub detail_ink: Color32,
}

/// Paint `row` in `r` (highlighted while `resp` is hovered): the name first, the detail in the
/// room left after it, cut at its start; true when either is cut.
pub(crate) fn file_row(ui: &Ui, t: &Tokens, r: Rect, resp: &Response, row: &FileRow) -> bool {
    /// Between the name and the detail.
    const GAP: f32 = 16.0;
    /// A detail with less room than this is left out rather than shown as a bare ellipsis.
    const MIN_DETAIL: f32 = 48.0;
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(5), t.hover);
    }
    if let Some((icon, tint)) = row.mark {
        icons::paint(ui.painter(), Rect::from_min_size(pos2(r.min.x + 8.0, r.center().y - 8.0), vec2(16.0, 16.0)), icon, tint);
    }
    let (name_font, detail_font) = (regular(12.0), regular(row.detail_size));
    let width = |s: &str, font: &egui::FontId| ui.painter().layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    let room = (r.width() - 40.0).max(0.0);
    let name_w = width(row.name, &name_font);
    let detail_w = width(row.detail, &detail_font);
    // When both don't fit, the name keeps at least 60% of the row and the detail gets the rest.
    let name_max = if name_w + GAP + detail_w <= room { name_w } else { name_w.min((room - GAP - detail_w).max(room * 0.6)) };
    let name = widgets::elide_font(ui, row.name, name_max, name_font.clone());
    let detail_room = room - width(&name, &name_font) - GAP;
    let detail = if row.detail.is_empty() || detail_room < MIN_DETAIL {
        String::new()
    } else {
        widgets::elide_start_font(ui, row.detail, detail_room, detail_font.clone())
    };
    let cut = name != row.name || detail != row.detail;
    ui.painter().text(pos2(r.min.x + 32.0, r.center().y), Align2::LEFT_CENTER, name, name_font, row.ink);
    ui.painter().text(pos2(r.max.x - 8.0, r.center().y), Align2::RIGHT_CENTER, detail, detail_font, row.detail_ink);
    cut
}

/// A row of Recents' own lists: laid out in place, named for screen readers, ringed with the
/// keyboard on it; true when chosen.
fn listed(ui: &mut Ui, t: &Tokens, id: Id, height: f32, row: &FileRow) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(640.0), height), Sense::hover());
    let mut resp = ui.interact(r, id, Sense::click());
    a11y::button(&resp, row.name);
    if file_row(ui, t, r, &resp, row) {
        // Cut to fit: in full on hover.
        resp = resp.on_hover_text(format!("{}\n{}", row.name, row.detail));
    }
    focus_ring(ui, t, r, &resp, 5);
    resp.clicked()
}

pub fn show(app: &mut FigApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    dropped(app, ui.ctx());
    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(t.panel)).show(ui, |ui| {
        let rect = ui.max_rect();
        let left = Rect::from_min_size(rect.min, vec2(SIDEBAR, rect.height()));
        ui.painter().line_segment([left.right_top(), left.right_bottom()], Stroke::new(1.0, t.border));
        sidebar(app, ui, &t, left);
        crate::accounts::windows(app, ui.ctx(), &t);
        let paged = matches!(app.ui.home_view.section, Section::Shared | Section::TeamPage | Section::Settings);
        if app.ui.home_view.file_query.trim().is_empty() && paged {
            // The Team and Settings pages lay themselves out in the area (and scroll on their own).
            let area = Rect::from_min_max(pos2(left.max.x + 40.0, rect.min.y + 24.0), rect.max - vec2(40.0, 24.0));
            match app.ui.home_view.section {
                Section::Shared => crate::online::section(app, ui, area, &t),
                Section::TeamPage => teams::page(app, ui, area, &t),
                _ => settings::page(app, ui, area, &t),
            }
            opened_join(app);
            return;
        }
        let main = Rect::from_min_max(pos2(left.max.x, rect.min.y), rect.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(main), |ui| {
            egui::ScrollArea::vertical().id_salt("home").auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin::symmetric(40, 24)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(GAP, 0.0);
                    if app.ui.home_view.file_query.trim().is_empty() {
                        match app.ui.home_view.section {
                            Section::Drafts => drafts(app, ui, &t),
                            _ => recents(app, ui, &t),
                        }
                        if let Some(session) = app.ui.live.home_join {
                            crate::live::join_status(app, ui, &t, session);
                        }
                        opened_join(app);
                    } else {
                        search_results(app, ui, &t);
                        opened_join(app);
                    }
                });
            });
        });
    });
    // The whole window is the drop target, not only the canvas.
    crate::drop_overlay(ui.ctx(), ui.ctx().content_rect(), tr("Drop to open"));
}

/// Files dropped on the home screen: each one the app opens becomes a document of its own (the
/// editor then shows it), behind an "Opening as a new file" card ([`crate::pending_open`]); anything
/// else is turned away with a toast. A file that fails to open keeps the engine's own error.
fn dropped(app: &mut FigApp, ctx: &egui::Context) {
    let files = ctx.input(|i| i.raw.dropped_files.clone());
    for f in files {
        if !crate::opens(f.path()) {
            app.toast(tr("Drop a .figcraft, .fig, .jam, .sketch, .json, .svg or image file."));
            continue;
        }
        crate::pending_open::open_dropped(app, &f);
    }
}

/// Draw the Home sidebar: app icon and wordmark, file search (Escape clears it), section
/// tabs (choosing one clears the file query), and Settings and Preferences at the bottom.
fn sidebar(app: &mut FigApp, ui: &mut Ui, t: &Tokens, left: Rect) {
    let mut y = left.min.y + 20.0;
    crate::theme::paint_app_icon(ui, Rect::from_min_size(pos2(left.min.x + 12.0, y - 4.0), vec2(32.0, 32.0)));
    crate::theme::paint_wordmark(ui.painter(), pos2(left.min.x + 52.0, y + 12.0), 16.0, t);
    y += 52.0;
    let switch = Rect::from_min_size(pos2(left.min.x + 8.0, y), vec2(SIDEBAR - 16.0, teams::SWITCHER_H));
    if teams::switcher(app, ui, t, switch) {
        y += teams::SWITCHER_H + 10.0;
    }
    let search = Rect::from_min_size(pos2(left.min.x + 8.0, y), vec2(SIDEBAR - 16.0, widgets::FIELD_H));
    ui.scope_builder(egui::UiBuilder::new().max_rect(search), |ui| {
        let response = widgets::text_input(ui, Id::unique("home_file_search"), &mut app.ui.home_view.file_query, search.width(), tr("Search files"));
        a11y::text(&response, tr("Search files"), &app.ui.home_view.file_query);
        if (response.has_focus() || response.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            app.ui.home_view.file_query.clear();
        }
    });
    y += widgets::FIELD_H + 12.0;
    for (section, icon, label) in Section::ALL {
        section_tab(app, ui, t, Rect::from_min_size(pos2(left.min.x + 8.0, y), vec2(SIDEBAR - 16.0, 32.0)), (section, icon, label));
        y += 34.0;
    }
    let pref_y = (left.max.y - 44.0).max(y + 46.0);
    teams::sidebar(app, ui, t, Rect::from_min_max(pos2(left.min.x + 8.0, y + 8.0), pos2(left.max.x - 8.0, pref_y - 48.0)));
    let settings = Rect::from_min_size(pos2(left.min.x + 8.0, pref_y - 34.0), vec2(SIDEBAR - 16.0, 32.0));
    section_tab(app, ui, t, settings, (Section::Settings, Icon::Settings, tr_noop("Settings")));
    if pref_y - 34.0 > y + 12.0 {
        ui.painter().line_segment([pos2(left.min.x + 12.0, pref_y - 40.0), pos2(left.max.x - 12.0, pref_y - 40.0)], Stroke::new(1.0, t.border));
    }
    let r = Rect::from_min_size(pos2(left.min.x + 8.0, pref_y), vec2(SIDEBAR - 16.0, 32.0));
    let mut resp = ui.interact(r, ui.scope_id().with("home_preferences"), Sense::click());
    let current = app.ui.preferences;
    a11y::button(&resp, tr("Preferences"));
    if current || resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(5), if current { t.selected_row } else { t.hover });
    }
    focus_ring(ui, t, r, &resp, 5);
    icons::paint(ui.painter(), Rect::from_min_size(pos2(r.min.x + 10.0, r.center().y - 8.0), vec2(16.0, 16.0)), Icon::Adjust, t.icon);
    ui.painter().text(pos2(r.min.x + 36.0, r.center().y), Align2::LEFT_CENTER, tr("Preferences"), regular(12.0), t.text);
    let key_label = figcraft_engine::keymap::display("Cmd+,", crate::shortcuts::platform());
    ui.painter().text(pos2(r.max.x - 8.0, r.center().y), Align2::RIGHT_CENTER, &key_label, regular(11.0), t.text_secondary);
    resp = resp.on_hover_text(format!("{} ({})", tr("Preferences"), key_label));
    if resp.clicked() {
        app.ui.preferences = !app.ui.preferences;
    }
}

/// A sidebar tab in `r` for `section`: chosen, it shows (and the file query clears).
fn section_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens, r: Rect, (section, icon, label): (Section, Icon, &str)) {
    let resp = ui.interact(r, ui.scope_id().with(("home_section", label)), Sense::click());
    let current = app.ui.home_view.file_query.trim().is_empty() && app.ui.home_view.section == section;
    a11y::tab(&resp, tr(label), current);
    if current || resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(5), if current { t.selected_row } else { t.hover });
    }
    focus_ring(ui, t, r, &resp, 5);
    icons::paint(ui.painter(), Rect::from_min_size(pos2(r.min.x + 10.0, r.center().y - 8.0), vec2(16.0, 16.0)), icon, t.icon);
    ui.painter().text(pos2(r.min.x + 36.0, r.center().y), Align2::LEFT_CENTER, tr(label), regular(12.0), t.text);
    if resp.clicked() {
        app.ui.home_view.section = section;
        app.ui.home_view.file_query.clear();
    }
}

fn file_matches(name: &str, location: &str, query: &str) -> bool {
    name.to_lowercase().contains(query) || location.to_lowercase().contains(query)
}

/// One search over the files the home screen knows. It never sends a query or owner token to a
/// server; online files are opened through their existing owner-token command only on click.
fn search_results(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    heading(ui, t, tr("Search results"));
    let query = app.ui.home_view.file_query.trim().to_lowercase();
    let mut count = open_files(app, ui, t, &query);
    count += crate::home_recents::section(app, ui, t, &query);

    let online: Vec<_> = app.session.prefs.online_files.iter().filter(|f| file_matches(&f.name, &f.server, &query)).cloned().collect();
    let mut open_online = None;
    if !online.is_empty() {
        subheading(ui, t, tr("Online files"));
        for f in &online {
            count += 1;
            let host = figcraft_engine::online::server_host(&f.server);
            let icon = crate::online::mark(f.shared.is_some());
            let row = FileRow {
                mark: Some((icon, if f.shared.is_some() { t.success } else { t.icon_secondary })),
                name: &f.name,
                ink: t.text,
                detail: host,
                detail_size: 11.0,
                detail_ink: t.text_secondary,
            };
            if listed(ui, t, ui.scope_id().with(("search_online", &f.server, &f.file)), 36.0, &row) {
                open_online = Some(f.clone());
            }
        }
    }
    // The files on your team's server the home screen already has (no query goes to the server).
    let team: Vec<_> = crate::accounts::known_files(app).into_iter().filter(|f| f.name.to_lowercase().contains(&query)).collect();
    count += crate::home_recents::show(app, ui, t, tr("On your team's server"), team, "");
    if count == 0 {
        ui.label(egui::RichText::new(tr("No files match your search")).font(semibold(13.0)).color(t.text));
        ui.add_space(6.0);
        widgets::label(ui, tr("Try another search."), t.text_secondary);
    }
    if let Some(file) = open_online {
        crate::online::open(app, &file);
    }
}

/// A ring around a card or row that has the keyboard.
pub(super) fn focus_ring(ui: &Ui, t: &Tokens, rect: Rect, resp: &Response, radius: u8) {
    if resp.has_focus() {
        ui.painter().rect_stroke(rect, CornerRadius::same(radius), Stroke::new(2.0, t.focus), StrokeKind::Outside);
    }
}

/// A card's background and border (lit on hover, ringed with the keyboard on it).
fn card_frame(ui: &Ui, t: &Tokens, rect: Rect, resp: &Response) {
    ui.painter().rect_filled(rect, CornerRadius::same(8), if resp.hovered() { t.hover } else { t.panel });
    ui.painter().rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0, t.border), StrokeKind::Inside);
    focus_ring(ui, t, rect, resp, 8);
}

fn heading(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.label(egui::RichText::new(text).font(semibold(18.0)).color(t.text));
    ui.add_space(24.0);
}

fn subheading(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.add_space(28.0);
    ui.label(egui::RichText::new(text).font(semibold(12.0)).color(t.text_secondary));
    ui.add_space(12.0);
}

/// A card with an icon tile, a title and a line under it; true when chosen.
fn action_card(ui: &mut Ui, t: &Tokens, icon: Icon, title: &str, sub: &str) -> bool {
    let (r, mut resp) = ui.allocate_exact_size(vec2(260.0, 72.0), Sense::click());
    a11y::button(&resp, title);
    // One line each inside the card; a long translation ends with an ellipsis, in full on hover.
    let text_w = r.width() - 72.0;
    let (title_shown, sub_shown) = (widgets::elide_font(ui, title, text_w, semibold(12.0)), widgets::elide(ui, sub, text_w));
    if title_shown != title || sub_shown != sub {
        resp = resp.on_hover_text(format!("{title}\n{sub}"));
    }
    card_frame(ui, t, r, &resp);
    let ir = Rect::from_min_size(pos2(r.min.x + 16.0, r.center().y - 16.0), vec2(32.0, 32.0));
    ui.painter().rect_filled(ir, CornerRadius::same(6), t.accent);
    icons::paint(ui.painter(), ir.shrink(8.0), icon, t.accent_on);
    ui.painter().text(pos2(r.min.x + 60.0, r.center().y - 8.0), Align2::LEFT_CENTER, title_shown, semibold(12.0), t.text);
    ui.painter().text(pos2(r.min.x + 60.0, r.center().y + 9.0), Align2::LEFT_CENTER, sub_shown, regular(11.0), t.text_secondary);
    resp.clicked()
}

fn recents(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    heading(ui, t, tr("Recents"));
    new_and_open(app, ui, t);
    if !app.session.prefs.getting_started_dismissed {
        ui.add_space(28.0);
        getting_started(app, ui, t);
    }
    open_files(app, ui, t, "");
    // Every file you opened lately: on this computer, and on your team's server (drafts and the
    // team's files alike).
    let ctx = ui.ctx().clone();
    let mut files = crate::home_recents::local(app, &ctx, crate::home_recents::SHOWN);
    files.extend(crate::accounts::recent_files(app, &ctx));
    crate::home_recents::show(app, ui, t, tr("Recent files"), files, tr("The files you open, here or on your team's server, show here."));
}

/// New design file, New board and Open file.
fn new_and_open(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let (mut new_file, mut new_board, mut open) = (false, false, false);
    ui.horizontal_wrapped(|ui| {
        new_file = action_card(ui, t, Icon::PenNib, tr("New design file"), tr("Start from a blank canvas"));
        new_board = action_card(ui, t, Icon::Board, tr("New board"), tr("Sticky notes, shapes and connectors"));
        open = action_card(ui, t, Icon::Page, tr("Open file"), tr("Open .figcraft, .svg or images"));
    });
    if new_file || new_board {
        // In team mode the new file goes to the team's server, as a draft of yours.
        crate::team::new_file(app, new_board);
        app.ui.home = false;
    }
    if open {
        app.open_dialog();
    }
}

/// Drafts: your files on your team's server in no team (on a server from before teams, those no one
/// else may open yet).
fn drafts(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    heading(ui, t, tr("Drafts"));
    let ctx = ui.ctx().clone();
    let Some(files) = crate::accounts::team_files(app, &ctx, "drafts") else {
        crate::accounts::sign_in_prompt(app, ui, t);
        return;
    };
    new_and_open(app, ui, t);
    // With teams, your files in no team; on a server from before them, yours shared with no one.
    let org = crate::accounts::org(app, &ctx).filter(|o| o.supported);
    let draft = |e: &crate::home_recents::TeamEntry| match &org {
        Some(org) => e.owner && org.team_of(&e.file).is_none(),
        None => e.draft(),
    };
    let drafts: Vec<_> = files.into_iter().filter(|f| f.team.as_ref().is_some_and(draft)).collect();
    let empty = if crate::accounts::asking(app) {
        tr("Asking the server…")
    } else if org.is_some() {
        tr("No drafts. A new file is a draft of yours until you move it to a team.")
    } else {
        tr("No drafts. A new file is a draft of yours until you share it; then it moves to Team.")
    };
    crate::home_recents::show(app, ui, t, tr("Your drafts"), drafts, empty);
}

/// The Open files list: the documents whose name or path has `query` (lower case; all for ""), a
/// row each; choosing one shows its tab. How many are listed.
fn open_files(app: &mut FigApp, ui: &mut Ui, t: &Tokens, query: &str) -> usize {
    let hit = |d: &&figcraft_engine::DocState| file_matches(&d.doc.name, d.path.as_deref().unwrap_or_default(), query);
    let count = app.session.docs.iter().filter(hit).count();
    if count == 0 {
        return 0;
    }
    subheading(ui, t, tr("Open files"));
    let mut switch = None;
    for (i, d) in app.session.docs.iter().enumerate().filter(|(_, d)| hit(d)) {
        let detail = d.path.as_deref().unwrap_or_default();
        let row = FileRow {
            mark: Some((icons::file_mark(d.doc.kind), ACCENT)),
            name: &d.doc.name,
            ink: t.text,
            detail,
            detail_size: 11.0,
            detail_ink: t.text_secondary,
        };
        if listed(ui, t, ui.scope_id().with(("open", d.uid)), 36.0, &row) {
            switch = Some(i);
        }
    }
    if let Some(i) = switch {
        app.run("doc.switch", json!({"index": i}));
        app.ui.home = false;
    }
    count
}

/// The file joined from the home screen (a code, or one of your online files) opened in a tab of
/// its own: show it. (A join that was left is forgotten.)
fn opened_join(app: &mut FigApp) {
    match app.ui.live.home_join.map(|id| app.session.live.get(id).map(figcraft_engine::live::Live::syncing)) {
        Some(Some(true)) => {
            app.ui.live.home_join = None;
            app.ui.home = false;
        }
        Some(None) => app.ui.live.home_join = None,
        _ => {}
    }
}

/// The Getting started card: short tips with their shortcuts as the keymap has them now, and a
/// button that puts the card away (Help ▸ Getting started brings it back).
fn getting_started(app: &mut FigApp, ui: &mut Ui, t: &Tokens) {
    let width = ui.available_width().min(3.0 * CARD_W + 2.0 * GAP);
    let columns = if width >= 720.0 { 3 } else { 1 };
    let (cell_w, cell_h) = ((width - 32.0) / columns as f32, 62.0);
    let rows = TIPS.len().div_ceil(columns);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 52.0 + rows as f32 * cell_h + 8.0), Sense::hover());
    a11y::container_bounds(ui, rect);
    ui.painter().rect_filled(rect, CornerRadius::same(8), t.field);
    ui.painter().text(rect.min + vec2(16.0, 24.0), Align2::LEFT_CENTER, tr("Getting started"), semibold(13.0), t.text);
    let close = Rect::from_min_size(pos2(rect.max.x - 36.0, rect.min.y + 12.0), vec2(24.0, 24.0));
    if widgets::icon_button_at(
        ui,
        ui.scope_id().with("tips_close"),
        close,
        Icon::Close,
        tr("Hide these tips (Getting started in the Help menu shows them again)"),
    ) {
        app.run("help.gettingStarted", json!({"show": false}));
        app.services.save_prefs(&mut app.session.prefs);
    }
    for (i, (title, line, command)) in TIPS.into_iter().enumerate() {
        let cell = Rect::from_min_size(
            rect.min + vec2(16.0 + (i % columns) as f32 * cell_w, 48.0 + (i / columns) as f32 * cell_h),
            vec2(cell_w - 16.0, cell_h),
        );
        let badge = Rect::from_min_size(cell.min + vec2(0.0, 2.0), vec2(20.0, 20.0));
        ui.painter().rect_filled(badge, CornerRadius::same(10), t.panel);
        ui.painter().text(badge.center(), Align2::CENTER_CENTER, (i + 1).to_string(), semibold(10.0), t.text_secondary);
        let x = cell.min.x + 30.0;
        let title_end = ui.painter().text(pos2(x, cell.min.y + 12.0), Align2::LEFT_CENTER, tr(title), semibold(12.0), t.text).max.x;
        if let Some(key) = shortcut(command) {
            ui.painter().text(pos2(title_end + 8.0, cell.min.y + 12.0), Align2::LEFT_CENTER, key, regular(11.0), t.text_tertiary);
        }
        let galley = lines(ui, tr(line), regular(11.0), t.text_secondary, cell.max.x - x, 2);
        ui.painter().galley(pos2(x, cell.min.y + 24.0), galley, t.text_secondary);
    }
}

/// A command's shortcut as this platform writes it, as the keymap has it now.
pub(crate) fn shortcut(command: &str) -> Option<String> {
    crate::shortcuts::shortcut(command).map(|key| figcraft_engine::keymap::display(key, crate::shortcuts::platform()))
}

/// `text` wrapped at `width`, at most `rows` lines (the last one ends with an ellipsis).
fn lines(ui: &Ui, text: &str, font: egui::FontId, color: Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, width.max(1.0));
    job.wrap.max_rows = rows;
    ui.fonts_mut(|f| f.layout_job(job))
}
