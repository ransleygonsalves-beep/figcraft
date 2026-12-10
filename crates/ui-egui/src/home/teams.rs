//! Teams on your team's server: the team switcher at the top of the Home sidebar (the team you
//! work in, where the files you make go), the Teams list in the Home sidebar (with New team for admins), a
//! team's page with its files, and its Members window (from the ⋯ beside its name). Only admins
//! make, rename and delete teams and choose who is in them; a team's members edit its files. Seats
//! are changed in one place, Settings ▸ Admin ▸ People: the Members window only shows them. Everything is asked of the server in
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

/// What a team's page remembers.
#[derive(Default)]
pub struct PageUi {
    /// The team whose Members window is open: its id and name.
    pub members: Option<(String, String)>,
}

/// The teams the sidebar lists: those you are in (every team for an admin), as (id, name).
fn listed(org: &crate::accounts::Org, admin: bool) -> Vec<(String, String)> {
    org.teams
        .iter()
        .filter(|t| admin || t["member"] == true)
        .filter_map(|t| Some((t["id"].as_str()?.to_string(), t["name"].as_str()?.to_string())))
        .collect()
}

/// How tall the team switcher is.
pub const SWITCHER_H: f32 = 44.0;

/// The team switcher in `r`, at the top of the sidebar: the team you work in (its initial, name and
/// how many are in it) or none, your Drafts; chosen, a menu of your teams (every team for an admin)
/// switches, and its page shows. Nothing (`false`) when not signed in to a server with teams.
pub fn switcher(app: &mut FigApp, ui: &mut Ui, t: &Tokens, r: Rect) -> bool {
    let ctx = ui.ctx().clone();
    let Some(org) = crate::accounts::org(app, &ctx).filter(|o| o.supported) else { return false };
    let admin = crate::accounts::admin(app);
    let teams = listed(&org, admin);
    let current = crate::accounts::current_team(app);
    let members = |id: &str| org.teams.iter().find(|t| t["id"] == id).and_then(|t| t["members"].as_u64()).unwrap_or(0);
    let (title, caption) = match &current {
        Some((id, name)) => (name.clone(), trf("Your team · {n} people", &[("n", &members(id).to_string())])),
        None if teams.is_empty() => (tr("No team yet").to_string(), tr("Your files are in Drafts").to_string()),
        None => (tr("Drafts").to_string(), tr("Choose a team to work in").to_string()),
    };
    let resp = ui.interact(r, ui.scope_id().with("home_team_switcher"), Sense::click());
    a11y::combo(&resp, tr("Team"), &title, a11y::menu_open(&resp));
    let fill = if resp.hovered() { t.hover } else { t.field };
    ui.painter().rect_filled(r, CornerRadius::same(6), fill);
    super::focus_ring(ui, t, r, &resp, 6);
    let mark = Rect::from_min_size(pos2(r.min.x + 8.0, r.center().y - 12.0), vec2(24.0, 24.0));
    if current.is_some() {
        ui.painter().rect_filled(mark, CornerRadius::same(5), t.accent);
        let initial: String = title.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        ui.painter().text(mark.center(), Align2::CENTER_CENTER, initial, semibold(12.0), t.accent_on);
    } else {
        icons::paint(ui.painter(), mark.shrink(4.0), Icon::Page, t.icon_secondary);
    }
    let room = r.width() - 64.0;
    let x = mark.max.x + 8.0;
    let name = widgets::elide_font(ui, &title, room, semibold(12.0));
    ui.painter().text(pos2(x, r.center().y - 7.0), Align2::LEFT_CENTER, name, semibold(12.0), t.text);
    let caption_text = widgets::elide_font(ui, &caption, room, regular(11.0));
    ui.painter().text(pos2(x, r.center().y + 8.0), Align2::LEFT_CENTER, caption_text, regular(11.0), t.text_secondary);
    let chevron = Rect::from_center_size(pos2(r.max.x - 16.0, r.center().y), vec2(12.0, 12.0));
    icons::paint(ui.painter(), chevron, Icon::Chevron, t.icon_secondary);
    let mut chosen: Option<Option<String>> = None;
    let mut new_team = false;
    crate::right::menu_popup(&resp).width(r.width().max(220.0)).show(|ui| {
        if teams.is_empty() {
            widgets::label(ui, tr("You aren't in a team yet: ask an admin to add you."), t.text_secondary);
        }
        for (id, name) in &teams {
            let on = current.as_ref().is_some_and(|(c, _)| c == id);
            if crate::right::menu_check(ui, on, name, &trf("{n} people", &[("n", &members(id).to_string())])) {
                chosen = Some(Some(id.clone()));
                ui.close();
            }
        }
        if !teams.is_empty() {
            ui.separator();
            if crate::right::menu_check(ui, current.is_none(), tr("No team (Drafts)"), "") {
                chosen = Some(None);
                ui.close();
            }
        }
        if admin {
            ui.separator();
            if crate::right::menu_item_beside_checks(ui, tr("New team"), "") {
                new_team = true;
                ui.close();
            }
        }
    });
    if new_team {
        app.ui.account.new_team = Some(String::new());
    }
    match chosen {
        Some(Some(id)) => {
            crate::accounts::use_team(app, Some(&id));
            open(app, &id);
        }
        Some(None) => {
            crate::accounts::use_team(app, None);
            let view = &mut app.ui.home_view;
            view.section = super::Section::Drafts;
            view.file_query.clear();
        }
        None => {}
    }
    true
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
    let title = ui.painter().text(main.min, Align2::LEFT_TOP, &name, semibold(18.0), t.text);
    let more = Rect::from_min_size(pos2(title.max.x + 8.0, main.min.y - 1.0), vec2(24.0, 24.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(more), |ui| team_menu(app, ui, &team, &name));
    let body = Rect::from_min_max(pos2(main.min.x, main.min.y + 12.0), main.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
        egui::ScrollArea::vertical().id_salt(("home_team_page", &team)).auto_shrink([false, false]).show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            files(app, ui, t, &team);
        });
    });
}

/// The ⋯ menu beside a team's name: Members… for everyone, and Rename team… and Delete team… for
/// admins.
fn team_menu(app: &mut FigApp, ui: &mut Ui, team: &str, name: &str) {
    let admin = crate::accounts::admin(app);
    let more = icons::button(ui, Icon::Dots, 24.0, false, &trf("Actions for {name}", &[("name", &name)]));
    let mut members = false;
    crate::right::menu_popup(&more).width(200.0).show(|ui| {
        if crate::right::menu_item(ui, tr("Members…"), "") {
            members = true;
            ui.close();
        }
        if !admin {
            return;
        }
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
    if members {
        open_members(app, ui.ctx(), team, name);
    }
}

/// Open team `team`'s Members window, asking the server for them.
pub fn open_members(app: &mut FigApp, ctx: &egui::Context, team: &str, name: &str) {
    app.ui.home_view.team_page.members = Some((team.to_string(), name.to_string()));
    let admin = crate::accounts::admin(app);
    ask_members(app, ctx, team, admin);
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

/// A team's members, a row each with their seat. An admin adds people from everyone on the server
/// and takes them out (⋯); seats are changed in Settings ▸ Admin ▸ People (`people` is then set).
fn members(app: &mut FigApp, ui: &mut Ui, t: &Tokens, team: &str, people: &mut bool) {
    let admin = crate::accounts::admin(app);
    let list = match &app.ui.account.team_members {
        Some((id, Some(list))) if id == team => list.clone(),
        _ => return widgets::label(ui, tr("Asking the server…"), t.text_secondary),
    };
    let mut change: Option<(u64, bool)> = None;
    if admin {
        add_row(app, ui, t, &list, &mut change);
        ui.add_space(8.0);
    }
    let note = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).font(regular(11.0)).color(t.text_secondary));
    note(ui, &trf("In this team: {count}", &[("count", &list.len())]));
    note(ui, tr("Members edit the team's files, except viewers, who view and comment."));
    if admin {
        ui.horizontal(|ui| {
            note(ui, tr("Seats are changed for the whole server in Settings."));
            if widgets::button(ui, tr("Change seats…"), false, true).clicked() {
                *people = true;
            }
        });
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
                if admin {
                    let more = icons::button(ui, Icon::Dots, 24.0, false, &trf("Actions for {name}", &[("name", &name)]));
                    crate::right::menu_popup(&more).width(200.0).show(|ui| {
                        if crate::right::menu_item(ui, tr("Remove from team"), "") {
                            change = Some((id, false));
                            ui.close();
                        }
                    });
                }
                note(ui, Seat::of(u).label());
            });
        });
    }
    if let Some((id, member)) = change {
        let ctx = ui.ctx().clone();
        set_member(app, &ctx, team, id, member);
    }
}

/// Add people (admins): a dropdown of everyone on the server who isn't in the team.
fn add_row(app: &FigApp, ui: &mut Ui, t: &Tokens, list: &[Value], change: &mut Option<(u64, bool)>) {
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
                    *change = u["id"].as_u64().map(|id| (id, true));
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

/// The team windows: Members, New team, Rename team and Delete team.
pub fn windows(app: &mut FigApp, ctx: &egui::Context, t: &Tokens) {
    members_dialog(app, ctx, t);
    new_dialog(app, ctx);
    rename_dialog(app, ctx);
    delete_dialog(app, ctx, t);
}

const FIELD_W: f32 = 280.0;

/// The Members window of a team: its members (an admin adds and removes them), Close.
fn members_dialog(app: &mut FigApp, ctx: &egui::Context, t: &Tokens) {
    let Some((team, name)) = app.ui.home_view.team_page.members.clone() else { return };
    let (mut open, mut close, mut people) = (true, false, false);
    let title = trf("Members of {team}", &[("team", &name)]);
    crate::dialogs::window(&title, ctx).open(&mut open).show(ctx, |ui| {
        ui.set_width(MEMBERS_W);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        egui::ScrollArea::vertical().id_salt(("team_members", &team)).max_height(420.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            members(app, ui, t, &team, &mut people);
        });
        ui.add_space(8.0);
        close = widgets::button(ui, tr("Close"), false, true).clicked();
    });
    if people {
        // Seats live in one place: Settings ▸ Admin ▸ People.
        let view = &mut app.ui.home_view;
        (view.section, view.settings.tab) = (super::Section::Settings, crate::settings::Tab::Admin);
        app.ui.account.admin_tab = 0;
    }
    if !open || close || people {
        app.ui.home_view.team_page.members = None;
    }
}

const MEMBERS_W: f32 = 460.0;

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
