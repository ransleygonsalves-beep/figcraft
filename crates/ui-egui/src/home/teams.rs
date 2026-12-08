//! Teams on your team's server: the Teams list in the Home sidebar (with New team for admins), and
//! a team's page with its files and its members. Only admins make, rename and delete teams and
//! choose who is in them; a team's members edit its files. Everything is asked of the server in
//! the background (`account.org`, `account.teamMembers`, …); a server from before teams shows none.

use egui::{Align2, CornerRadius, Id, Rect, RichText, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::FigApp;
use crate::a11y;
use crate::accounts::Seat;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::theme::{Tokens, regular, semibold};
use crate::widgets;

/// A tab of a team's page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Files,
    Members,
}

/// What a team's page remembers.
#[derive(Default)]
pub struct PageUi {
    pub tab: Tab,
    /// The frame the page last drew in, and the team and tab that last asked the server: shown
    /// again after a gap, or for another team or tab, it asks again.
    drawn: Option<u64>,
    asked: Option<(String, Tab)>,
}

/// The teams the sidebar lists: those you are in (every team for an admin), as (id, name).
fn listed(org: &crate::accounts::Org, admin: bool) -> Vec<(String, String)> {
    org.teams
        .iter()
        .filter(|t| admin || t["member"] == true)
        .filter_map(|t| Some((t["id"].as_str()?.to_string(), t["name"].as_str()?.to_string())))
        .collect()
}

/// The Teams heading and list in the sidebar, in `area`: nothing on a server from before teams, or
/// for someone in no team who can't make one.
pub fn sidebar(app: &mut FigApp, ui: &mut Ui, t: &Tokens, area: Rect) {
    let ctx = ui.ctx().clone();
    let Some(org) = crate::accounts::org(app, &ctx).filter(|o| o.supported) else { return };
    let admin = crate::accounts::admin(app);
    let teams = listed(&org, admin);
    if (teams.is_empty() && !admin) || area.height() < 28.0 {
        return;
    }
    let head = Rect::from_min_size(area.min, vec2(area.width(), 24.0));
    ui.painter().text(pos2(head.min.x + 10.0, head.center().y), Align2::LEFT_CENTER, tr("Teams"), regular(11.0), t.text_secondary);
    if admin {
        let plus = Rect::from_min_size(pos2(head.max.x - 24.0, head.min.y), vec2(24.0, 24.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(plus), |ui| {
            if icons::button(ui, Icon::Plus, 24.0, false, tr("New team")).clicked() {
                app.ui.account.new_team = Some(String::new());
            }
        });
    }
    let list = Rect::from_min_max(pos2(area.min.x, head.max.y + 2.0), area.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
        egui::ScrollArea::vertical().id_salt("home_teams").auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (id, name) in &teams {
                team_tab(app, ui, t, id, name);
            }
        });
    });
}

/// A team's row in the sidebar: its initial in a square, then its name; chosen, its page shows.
fn team_tab(app: &mut FigApp, ui: &mut Ui, t: &Tokens, id: &str, name: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let view = &app.ui.home_view;
    let current = view.file_query.trim().is_empty() && view.section == super::Section::TeamPage && view.team.as_deref() == Some(id);
    a11y::tab(&resp, name, current);
    if current || resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(5), if current { t.selected_row } else { t.hover });
    }
    super::focus_ring(ui, t, r, &resp, 5);
    let mark = Rect::from_min_size(pos2(r.min.x + 10.0, r.center().y - 8.0), vec2(16.0, 16.0));
    ui.painter().rect_filled(mark, CornerRadius::same(4), t.accent);
    let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    ui.painter().text(mark.center(), Align2::CENTER_CENTER, initial, semibold(10.0), t.accent_on);
    let room = r.max.x - r.min.x - 44.0;
    let label = widgets::elide_font(ui, name, room, regular(12.0));
    ui.painter().text(pos2(r.min.x + 36.0, r.center().y), Align2::LEFT_CENTER, label, regular(12.0), t.text);
    let resp = resp.on_hover_text(name);
    if resp.clicked() {
        open(app, id);
    }
}

/// Show team `id`'s page.
pub fn open(app: &mut FigApp, id: &str) {
    let view = &mut app.ui.home_view;
    view.section = super::Section::TeamPage;
    view.team = Some(id.to_string());
    view.file_query.clear();
}

/// A team's page, in `main`: its name (with Rename and Delete for admins), then Files and Members.
pub fn page(app: &mut FigApp, ui: &mut Ui, main: Rect, t: &Tokens) {
    let ctx = ui.ctx().clone();
    let org = crate::accounts::org(app, &ctx);
    let team = app.ui.home_view.team.clone().unwrap_or_default();
    let Some(name) = org.as_ref().and_then(|o| o.name_of(&team)).map(str::to_string) else {
        // Not listed (yet, or any more: deleted, or you were taken out).
        let text = if org.is_none() { tr("Asking the server…") } else { tr("This team isn't there any more.") };
        ui.painter().text(main.min, Align2::LEFT_TOP, text, regular(12.0), t.text_secondary);
        return;
    };
    let admin = crate::accounts::admin(app);
    let frame = ctx.cumulative_frame_nr();
    let p = &mut app.ui.home_view.team_page;
    let gap = p.drawn.replace(frame).is_none_or(|d| d.saturating_add(1) < frame);
    let now = (team.clone(), p.tab);
    if gap || p.asked.as_ref() != Some(&now) {
        p.asked = Some(now);
        if p.tab == Tab::Members {
            ask_members(app, &ctx, &team, admin);
        }
    }
    let title = ui.painter().text(main.min, Align2::LEFT_TOP, &name, semibold(18.0), t.text);
    if admin {
        let more = Rect::from_min_size(pos2(title.max.x + 8.0, main.min.y - 1.0), vec2(24.0, 24.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(more), |ui| team_menu(app, ui, &team, &name));
    }
    let body = Rect::from_min_max(pos2(main.min.x, main.min.y + 40.0), main.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
        let labels = [tr("Files"), tr("Members")];
        let current = usize::from(app.ui.home_view.team_page.tab == Tab::Members);
        let picked = ui.scope(|ui| {
            ui.set_max_width(140.0 * labels.len() as f32);
            widgets::segmented_text(ui, &labels, current)
        });
        if let Some(i) = picked.inner {
            app.ui.home_view.team_page.tab = if i == 1 { Tab::Members } else { Tab::Files };
        }
        egui::ScrollArea::vertical().id_salt(("home_team_page", &team)).auto_shrink([false, false]).show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            match app.ui.home_view.team_page.tab {
                Tab::Files => files(app, ui, t, &team),
                Tab::Members => {
                    ui.add_space(16.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.set_max_width(720.0);
                    members(app, ui, t, &team, admin);
                }
            }
        });
    });
}

/// The ⋯ menu beside a team's name (admins): Rename team… and Delete team….
fn team_menu(app: &mut FigApp, ui: &mut Ui, team: &str, name: &str) {
    let more = icons::button(ui, Icon::Dots, 24.0, false, &trf("Actions for {name}", &[("name", &name)]));
    crate::right::menu_popup(&more).width(200.0).show(|ui| {
        if crate::right::menu_item(ui, tr("Rename team…"), "") {
            app.ui.account.renaming_team = Some((team.to_string(), name.to_string()));
            ui.close();
        }
        ui.separator();
        if crate::right::menu_item(ui, tr("Delete team…"), "") {
            app.ui.account.deleting_team = Some((team.to_string(), name.to_string()));
            ui.close();
        }
    });
}

/// A team's files: those of the server's list that are in it.
fn files(app: &mut FigApp, ui: &mut Ui, t: &Tokens, team: &str) {
    let ctx = ui.ctx().clone();
    let Some(all) = crate::accounts::team_files(app, &ctx, "teamPage") else {
        return crate::accounts::sign_in_prompt(app, ui, t);
    };
    let org = app.ui.account.org.clone().unwrap_or_default();
    let shown: Vec<_> = all.into_iter().filter(|f| f.team.as_ref().is_some_and(|e| org.team_of(&e.file) == Some(team))).collect();
    let empty = if crate::accounts::asking(app) {
        tr("Asking the server…")
    } else if org.edits() {
        tr("No files in this team yet. Use Move to on a file's menu to put one here; everyone in the team can then edit it.")
    } else {
        tr("No files in this team yet.")
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    crate::home_recents::show(app, ui, t, tr("Files"), shown, empty);
}

/// Ask for team `team`'s members, and (for an admin) everyone on the server to add from.
fn ask_members(app: &mut FigApp, ctx: &egui::Context, team: &str, admin: bool) {
    let server = app.session.prefs.publish_server.trim().to_string();
    app.ui.account.team_members = Some((team.to_string(), None));
    let id = team.to_string();
    app.run_background(
        ctx,
        "account.teamMembers",
        json!({"server": server, "team": team}),
        Box::new(move |app, _, v| app.ui.account.team_members = Some((id, v["users"].as_array().cloned()))),
    );
    if admin {
        app.run_background(
            ctx,
            "account.orgUsers",
            json!({"server": server}),
            Box::new(|app, _, v| app.ui.account.org_users = v["users"].as_array().cloned()),
        );
    }
}

/// What an admin changes on a member's row.
enum Change {
    /// Add (`true`) or take out of the team.
    Member(u64, bool),
    /// Their seat, on the whole server.
    Seat(u64, Seat),
}

/// A team's members, a row each. An admin adds people from everyone on the server, takes them out
/// (⋯) and sets their seat (a seat is theirs on the whole server; their own seat another admin
/// changes).
fn members(app: &mut FigApp, ui: &mut Ui, t: &Tokens, team: &str, admin: bool) {
    let list = match &app.ui.account.team_members {
        Some((id, Some(list))) if id == team => list.clone(),
        _ => return widgets::label(ui, tr("Asking the server…"), t.text_secondary),
    };
    let me = crate::accounts::me(app).map(|(_, email, _)| email).unwrap_or_default();
    let mut change: Option<Change> = None;
    if admin {
        add_row(app, ui, t, &list, &mut change);
        ui.add_space(8.0);
    }
    let note = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).font(regular(11.0)).color(t.text_secondary));
    note(ui, &trf("In this team: {count}", &[("count", &list.len())]));
    note(ui, tr("Members edit the team's files, except viewers, who view and comment."));
    if admin {
        note(ui, tr("A seat is someone's on the whole server: changing it here changes it everywhere."));
    }
    if list.is_empty() {
        ui.add_space(4.0);
        widgets::label(ui, tr("No one is in this team yet."), t.text_secondary);
    }
    let width = ui.available_width();
    for u in &list {
        let (id, name, email) = (u["id"].as_u64().unwrap_or(0), u["name"].as_str().unwrap_or_default(), u["email"].as_str().unwrap_or_default());
        widgets::separator(ui);
        ui.horizontal(|ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(name).color(t.text));
                note(ui, email);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let seat = Seat::of(u);
                if !admin {
                    note(ui, seat.label());
                    return;
                }
                let more = icons::button(ui, Icon::Dots, 24.0, false, &trf("Actions for {name}", &[("name", &name)]));
                crate::right::menu_popup(&more).width(200.0).show(|ui| {
                    if crate::right::menu_item(ui, tr("Remove from team"), "") {
                        change = Some(Change::Member(id, false));
                        ui.close();
                    }
                });
                if email == me {
                    note(ui, seat.label()).on_hover_text(tr("Your own account: another admin changes it."));
                } else if let Some(s) = crate::accounts::seat_dropdown(ui, seat, name, true) {
                    change = Some(Change::Seat(id, s));
                }
            });
        });
    }
    let ctx = ui.ctx().clone();
    match change {
        Some(Change::Member(id, member)) => set_member(app, &ctx, team, id, member),
        Some(Change::Seat(id, seat)) => set_seat(app, &ctx, team, id, seat),
        None => {}
    }
}

/// Add people (admins): a dropdown of everyone on the server who isn't in the team.
fn add_row(app: &FigApp, ui: &mut Ui, t: &Tokens, list: &[Value], change: &mut Option<Change>) {
    let others: Vec<&Value> =
        app.ui.account.org_users.iter().flatten().filter(|u| u["disabled"] != true && !list.iter().any(|m| m["id"] == u["id"])).collect();
    ui.horizontal(|ui| {
        let resp = widgets::dropdown(ui, tr("Add people"), 200.0, None);
        crate::right::menu_popup(&resp).width(280.0).show(|ui| {
            if others.is_empty() {
                ui.label(RichText::new(tr("Everyone is in this team.")).font(regular(11.0)).color(t.text_secondary));
            }
            for u in &others {
                let label = format!("{} · {}", u["name"].as_str().unwrap_or_default(), u["email"].as_str().unwrap_or_default());
                if crate::right::menu_item(ui, &label, "") {
                    *change = u["id"].as_u64().map(|id| Change::Member(id, true));
                    ui.close();
                }
            }
        });
    });
}

fn set_member(app: &mut FigApp, ctx: &egui::Context, team: &str, id: u64, member: bool) {
    let server = app.session.prefs.publish_server.trim().to_string();
    let again = team.to_string();
    app.run_background(
        ctx,
        "account.setTeamMember",
        json!({"server": server, "team": team, "id": id, "member": member}),
        Box::new(move |app, ctx, _| {
            ask_members(app, ctx, &again, true);
            crate::accounts::refresh_org(app, ctx);
        }),
    );
}

fn set_seat(app: &mut FigApp, ctx: &egui::Context, team: &str, id: u64, seat: Seat) {
    let server = app.session.prefs.publish_server.trim().to_string();
    let again = team.to_string();
    app.run_background(
        ctx,
        "account.setSeat",
        json!({"server": server, "id": id, "seat": seat.id()}),
        Box::new(move |app, ctx, _| ask_members(app, ctx, &again, true)),
    );
}

/// The team windows: New team, Rename team and Delete team.
pub fn windows(app: &mut FigApp, ctx: &egui::Context, t: &Tokens) {
    new_dialog(app, ctx);
    rename_dialog(app, ctx);
    delete_dialog(app, ctx, t);
}

const FIELD_W: f32 = 280.0;

/// A window with a name field, an OK button and Cancel: the name to use once OK (or Enter) is
/// pressed, else the name typed while it stays open (`None` once closed).
fn name_window(ctx: &egui::Context, title: &str, id: Id, typed: String, ok: &str) -> (Option<String>, Option<String>) {
    let (mut open, mut done, mut cancel, mut typed) = (true, false, false, typed);
    crate::dialogs::window(title, ctx).open(&mut open).show(ctx, |ui| {
        ui.set_width(FIELD_W);
        if let Some(v) = widgets::text_field_named(ui, id, &typed, FIELD_W, tr("Team name")) {
            typed = v;
        }
        let ready = !typed.trim().is_empty();
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            done = widgets::button(ui, ok, true, ready).clicked() || (enter && ready);
            cancel = widgets::button(ui, tr("Cancel"), false, true).clicked();
        });
    });
    if done {
        (Some(typed.trim().to_string()), None)
    } else if open && !cancel {
        (None, Some(typed))
    } else {
        (None, None)
    }
}

fn new_dialog(app: &mut FigApp, ctx: &egui::Context) {
    let Some(typed) = app.ui.account.new_team.take() else { return };
    let (done, still) = name_window(ctx, tr("New team"), Id::unique("new_team_name"), typed, tr("Make team"));
    app.ui.account.new_team = still;
    let Some(name) = done else { return };
    let server = app.session.prefs.publish_server.trim().to_string();
    app.run_background(
        ctx,
        "account.createTeam",
        json!({"server": server, "name": name}),
        Box::new(|app, ctx, v| {
            if let Some(id) = v["team"]["id"].as_str() {
                open(app, id);
            }
            crate::accounts::refresh_org(app, ctx);
        }),
    );
}

fn rename_dialog(app: &mut FigApp, ctx: &egui::Context) {
    let Some((team, typed)) = app.ui.account.renaming_team.take() else { return };
    let (done, still) = name_window(ctx, tr("Rename team"), Id::unique(("rename_team", &team)), typed, tr("Save"));
    app.ui.account.renaming_team = still.map(|typed| (team.clone(), typed));
    let Some(name) = done else { return };
    let server = app.session.prefs.publish_server.trim().to_string();
    app.run_background(
        ctx,
        "account.renameTeam",
        json!({"server": server, "team": team, "name": name}),
        Box::new(|app, ctx, _| crate::accounts::refresh_org(app, ctx)),
    );
}

/// Deleting a team, confirmed: its files go back to their owners' drafts.
fn delete_dialog(app: &mut FigApp, ctx: &egui::Context, t: &Tokens) {
    let Some((team, name)) = app.ui.account.deleting_team.take() else { return };
    let (mut open, mut delete, mut cancel) = (true, false, false);
    crate::dialogs::window(tr("Delete team"), ctx).open(&mut open).show(ctx, |ui| {
        ui.set_width(FIELD_W + 40.0);
        widgets::label(
            ui,
            &trf("Delete {team}? Its files aren't deleted: they go back to their owners' drafts.", &[("team", &name)]),
            t.text_secondary,
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            delete = widgets::button(ui, &trf("Delete {team}", &[("team", &name)]), true, true).clicked();
            cancel = widgets::button(ui, tr("Cancel"), false, true).clicked();
        });
    });
    if delete {
        let server = app.session.prefs.publish_server.trim().to_string();
        app.run_background(
            ctx,
            "account.deleteTeam",
            json!({"server": server, "team": team}),
            Box::new(|app, ctx, _| {
                app.ui.home_view.section = super::Section::Recents;
                app.ui.home_view.team = None;
                app.toast(tr("Team deleted. Its files went back to their owners' drafts."));
                crate::accounts::refresh_org(app, ctx);
                crate::accounts::refresh_files(app, ctx);
            }),
        );
    } else if open && !cancel {
        app.ui.account.deleting_team = Some((team, name));
    }
}
