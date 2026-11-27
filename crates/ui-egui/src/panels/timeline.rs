//! The timeline: under the canvas while a frame's motion is open (`motion.open`). The header plays
//! and pauses, shows the playhead's time, switches repeat and auto-key, sets the length and adds
//! keyframes for the selection; below it each animated layer has a row per property with its
//! keyframes on a time ruler. Click or drag the ruler to move the playhead; click a keyframe to
//! pick it (its easing and Delete are then in the header), drag it, or move it with the arrow keys.
//! Everything goes through the `motion.*` commands.

use egui::{Align2, Color32, CornerRadius, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use figcraft_doc::NodeId;
use figcraft_doc::motion::{Prop, Track};
use figcraft_doc::proto::Easing;
use serde_json::json;

use crate::FigApp;
use crate::i18n::{tr, trf};
use crate::icons::Icon;
use crate::right::{menu_popup, menu_row};
use crate::theme::{Tokens, regular, semibold};
use crate::widgets::{self, FieldEdit, Lead};

/// The panel's height.
pub const HEIGHT: f32 = 210.0;
const HEADER_H: f32 = 36.0;
const RULER_H: f32 = 22.0;
const ROW_H: f32 = 22.0;
const NAMES_W: f32 = 190.0;
/// Keyframe diamonds' half size.
const DIAMOND: f32 = 5.0;
/// The arrow keys move a keyframe by this much (seconds; ten times as much with Shift).
const KEY_STEP: f64 = 0.1;

/// The timeline's own state (the playhead and the keyframes are the engine's).
#[derive(Clone, Copy, Debug, Default)]
pub struct TimelineUi {
    /// Playing: egui's clock and the playhead when play started.
    pub playing: Option<(f64, f64)>,
    /// The picked keyframe: layer, property, time.
    pub key: Option<(NodeId, Prop, f64)>,
}

/// One row of the timeline: a layer's name, or one of its properties with its keyframes.
struct Row {
    node: NodeId,
    name: String,
    track: Option<Track>,
}

pub fn show(app: &mut FigApp, ui: &mut Ui) {
    let Ok(ds) = app.session.ds() else { return };
    let Some(view) = ds.motion else { return };
    let Some(scene) = ds.doc.node(view.scene) else { return };
    let timeline = scene.timeline.unwrap_or_default();
    let len = timeline.length();
    let mut rows = Vec::new();
    for id in ds.doc.subtree(view.scene) {
        let Some(n) = ds.doc.node(id) else { continue };
        if n.motion.is_empty() {
            continue;
        }
        rows.push(Row { node: id, name: n.name.clone(), track: None });
        let mut tracks = n.motion.clone();
        tracks.sort_by_key(|t| t.prop);
        rows.extend(tracks.into_iter().map(|t| Row { node: id, name: tr(t.prop.label()).to_string(), track: Some(t) }));
    }
    let selection: Vec<NodeId> = ds.selection.iter().copied().filter(|i| *i == view.scene || ds.doc.is_ancestor(view.scene, *i)).collect();
    // A picked keyframe that is gone (undone, deleted) is no longer picked.
    if let Some((n, p, time)) = app.ui.timeline.key
        && !rows.iter().any(|r| r.node == n && r.track.as_ref().is_some_and(|t| t.prop == p && t.key_at(time).is_some()))
    {
        app.ui.timeline.key = None;
    }
    tick(app, ui.ctx(), view.time, timeline);

    let t = Tokens::get(ui.ctx());
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, t.panel);
    ui.painter().line_segment([full.left_top(), full.right_top()], Stroke::new(1.0, t.border));
    crate::a11y::container(ui, egui::accesskit::Role::Pane, tr("Timeline"));

    // Header.
    let header = Rect::from_min_size(full.min, vec2(full.width(), HEADER_H));
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(header.shrink2(vec2(8.0, 6.0))).layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            header_row(app, ui, view.time, view.auto_key, len, timeline.repeat, &selection);
        },
    );

    // Ruler and rows.
    let body = Rect::from_min_max(pos2(full.min.x, header.max.y), full.max);
    let lane = Rect::from_min_max(pos2(body.min.x + NAMES_W, body.min.y), pos2(body.max.x - 16.0, body.max.y));
    let x_of = |time: f64| lane.min.x + (time / len).clamp(0.0, 1.0) as f32 * lane.width();
    let time_of = |x: f32| (f64::from((x - lane.min.x) / lane.width().max(1.0)) * len).clamp(0.0, len);
    let ruler = Rect::from_min_max(lane.min, pos2(lane.max.x, lane.min.y + RULER_H));
    ui.painter().line_segment([pos2(body.min.x, ruler.max.y), pos2(body.max.x, ruler.max.y)], Stroke::new(1.0, t.border));
    draw_ruler(ui, ruler, len, &t);
    let rr = ui.interact(ruler, Id::unique("timeline_ruler"), Sense::click_and_drag());
    crate::a11y::slider(&rr, tr("Playhead"), Some(view.time), 0.0, len);
    if (rr.clicked() || rr.dragged())
        && let Some(p) = rr.interact_pointer_pos()
    {
        app.ui.timeline.playing = None;
        app.run("motion.seek", json!({"time": round(time_of(p.x))}));
    }
    if rr.has_focus() {
        let step = ui.input(|i| if i.modifiers.shift { 1.0 } else { KEY_STEP });
        let dir = ui.input(|i| f64::from(i.key_pressed(egui::Key::ArrowRight)) - f64::from(i.key_pressed(egui::Key::ArrowLeft)));
        if dir != 0.0 {
            app.run("motion.seek", json!({"time": round((view.time + dir * step).clamp(0.0, len))}));
        }
    }

    let rows_rect = Rect::from_min_max(pos2(body.min.x, ruler.max.y), body.max);
    if rows.is_empty() {
        let hint = tr("Move the playhead, then change a layer: it animates from where it was. Or add keyframes from the header.");
        ui.painter().text(rows_rect.center(), Align2::CENTER_CENTER, hint, regular(11.0), t.text_secondary);
    }
    let mut edit: Option<(NodeId, Prop, f64, serde_json::Value)> = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rows_rect), |ui| {
        egui::ScrollArea::vertical().id_salt("timeline_rows").auto_shrink([false, false]).show(ui, |ui| {
            for (i, row) in rows.iter().enumerate() {
                let (r, _) = ui.allocate_exact_size(vec2(rows_rect.width(), ROW_H), Sense::hover());
                let picked_row = selection.contains(&row.node);
                if row.track.is_none() && picked_row {
                    ui.painter().rect_filled(r, 0.0, t.selected_row);
                } else if i % 2 == 1 {
                    ui.painter().rect_filled(r, 0.0, t.hover.gamma_multiply(0.35));
                }
                let (font, color, indent) =
                    if row.track.is_none() { (semibold(11.0), t.text, 10.0) } else { (regular(11.0), t.text_secondary, 24.0) };
                let name = widgets::elide_font(ui, &row.name, NAMES_W - indent - 8.0, font.clone());
                ui.painter().text(pos2(r.min.x + indent, r.center().y), Align2::LEFT_CENTER, name, font, color);
                let Some(track) = &row.track else {
                    let resp = ui.interact(
                        Rect::from_min_max(r.min, pos2(r.min.x + NAMES_W, r.max.y)),
                        Id::unique(("timeline_layer", row.node.0)),
                        Sense::click(),
                    );
                    crate::a11y::named_button(&resp, &row.name);
                    if resp.clicked() {
                        app.run("select.set", json!({"ids": [row.node.0]}));
                    }
                    continue;
                };
                // The line between keyframes, then the keyframes.
                let y = r.center().y;
                if let (Some(a), Some(b)) = (track.keys.first(), track.keys.last()) {
                    ui.painter().line_segment([pos2(x_of(a.time), y), pos2(x_of(b.time), y)], Stroke::new(2.0, t.border_strong));
                }
                for k in &track.keys {
                    let at = pos2(x_of(k.time), y);
                    let hit = Rect::from_center_size(at, vec2(DIAMOND * 2.0 + 6.0, ROW_H));
                    let id = Id::unique(("timeline_key", row.node.0, track.prop, (k.time * 1e4).round() as i64));
                    let resp = ui.interact(hit, id, Sense::click_and_drag());
                    let picked = app.ui.timeline.key.is_some_and(|(n, p, tm)| n == row.node && p == track.prop && (tm - k.time).abs() < 1e-4);
                    let label = trf("{prop} keyframe at {time} s", &[("prop", &tr(track.prop.label())), ("time", &format!("{:.2}", k.time))]);
                    crate::a11y::list_item(&resp, &format!("{}, {label}", row.name_of(&rows)), picked);
                    if resp.clicked() || resp.drag_started() {
                        app.ui.timeline.key = Some((row.node, track.prop, k.time));
                        resp.request_focus();
                    }
                    let mut drawn = at;
                    if resp.dragged()
                        && let Some(p) = resp.interact_pointer_pos()
                    {
                        drawn.x = x_of(time_of(p.x));
                    }
                    if resp.drag_stopped()
                        && let Some(p) = resp.interact_pointer_pos()
                    {
                        let to = round(time_of(p.x));
                        if (to - k.time).abs() > 1e-4 {
                            edit = Some((row.node, track.prop, k.time, json!({"to": to})));
                        }
                    }
                    if resp.has_focus() {
                        let step = ui.input(|i| if i.modifiers.shift { KEY_STEP * 10.0 } else { KEY_STEP });
                        let dir = ui.input(|i| f64::from(i.key_pressed(egui::Key::ArrowRight)) - f64::from(i.key_pressed(egui::Key::ArrowLeft)));
                        if dir != 0.0 {
                            edit = Some((row.node, track.prop, k.time, json!({"to": round((k.time + dir * step).clamp(0.0, len))})));
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            app.ui.timeline.playing = None;
                            app.run("motion.seek", json!({"time": k.time}));
                        }
                    }
                    diamond(ui.painter(), drawn, picked || resp.hovered(), picked, &t);
                    if resp.has_focus() {
                        ui.painter().rect_stroke(hit.shrink(1.0), CornerRadius::same(3), Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
                    }
                }
            }
        });
    });
    if let Some((node, prop, time, extra)) = edit {
        let mut p = json!({"id": node.0, "prop": prop.id(), "time": time});
        if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        let to = extra.get("to").and_then(serde_json::Value::as_f64);
        if app.run("motion.setKey", p).is_some()
            && let Some(to) = to
        {
            app.ui.timeline.key = Some((node, prop, to));
        }
    }
    // The playhead, over the ruler and the rows.
    let x = x_of(view.time);
    ui.painter().line_segment([pos2(x, ruler.min.y), pos2(x, body.max.y)], Stroke::new(1.5, t.accent));
    ui.painter().add(Shape::convex_polygon(
        vec![
            pos2(x - 6.0, ruler.min.y + 2.0),
            pos2(x + 6.0, ruler.min.y + 2.0),
            pos2(x + 6.0, ruler.min.y + 10.0),
            pos2(x, ruler.min.y + 16.0),
            pos2(x - 6.0, ruler.min.y + 10.0),
        ],
        t.accent,
        Stroke::NONE,
    ));
    ui.painter().line_segment([pos2(lane.min.x, body.min.y), pos2(lane.min.x, body.max.y)], Stroke::new(1.0, t.border));
}

impl Row {
    /// The layer's name, for a property row's keyframes.
    fn name_of<'a>(&'a self, rows: &'a [Row]) -> &'a str {
        rows.iter().find(|r| r.node == self.node && r.track.is_none()).map_or(&self.name, |r| &r.name)
    }
}

/// While playing: move the playhead with the clock, and stop at the end of a timeline that
/// doesn't repeat.
fn tick(app: &mut FigApp, ctx: &egui::Context, now_time: f64, timeline: figcraft_doc::motion::Timeline) {
    let Some((started, from)) = app.ui.timeline.playing else { return };
    let elapsed = ctx.input(|i| i.time) - started;
    let at = timeline.at(from + elapsed);
    if (at - now_time).abs() > 1e-6 {
        app.run("motion.seek", json!({"time": at}));
    }
    if !timeline.repeat && at >= timeline.length() {
        app.ui.timeline.playing = None;
    } else {
        ctx.request_repaint();
    }
}

fn header_row(app: &mut FigApp, ui: &mut Ui, time: f64, auto_key: bool, len: f64, repeat: bool, selection: &[NodeId]) {
    let t = Tokens::get(ui.ctx());
    ui.spacing_mut().item_spacing.x = 8.0;
    let playing = app.ui.timeline.playing.is_some();
    let (icon, tip) = if playing { (Icon::Pause, tr("Pause")) } else { (Icon::Play, tr("Play")) };
    if widgets::icon_button(ui, icon, tip) {
        toggle_play(app, ui.ctx(), time, len, repeat);
    }
    ui.label(egui::RichText::new(format!("{time:.2} s")).font(semibold(11.0)).color(t.text));
    ui.label(egui::RichText::new(format!("/ {len:.2} s")).font(regular(11.0)).color(t.text_secondary));
    if let Some(FieldEdit::Set(v) | FieldEdit::Scrub(v, true)) =
        widgets::number_field(ui, Id::unique("timeline_length"), Lead::Named(tr("Length")), Some(len), "s", 64.0, 0.5)
    {
        app.run("motion.setTimeline", json!({"duration": v}));
    }
    if chip(ui, tr("Repeat"), repeat) {
        app.run("motion.setTimeline", json!({"loop": !repeat}));
    }
    if chip(ui, tr("Auto-key"), auto_key) {
        app.run("motion.autoKey", json!({"on": !auto_key}));
    }
    ui.separator();
    let add = widgets::dropdown(ui, tr("Add keyframe"), 120.0, None);
    menu_popup(&add).show(|ui| {
        for prop in Prop::ALL {
            let enabled = !selection.is_empty();
            if menu_row(ui, tr(prop.label()), "", 0.0, |_, _, _| {}).clicked() && enabled {
                let ids: Vec<u64> = selection.iter().map(|i| i.0).collect();
                app.run("motion.addKey", json!({"ids": ids, "props": [prop.id()]}));
                ui.close();
            }
        }
    });
    if let Some((node, prop, key_time)) = app.ui.timeline.key {
        let easing = app
            .session
            .doc()
            .ok()
            .and_then(|d| d.node(node))
            .and_then(|n| n.motion.iter().find(|tr| tr.prop == prop))
            .and_then(|tr| tr.key_at(key_time).map(|i| tr.keys[i].easing))
            .unwrap_or(figcraft_doc::motion::Key::default_easing());
        let resp = widgets::dropdown(ui, tr(easing.label()), 150.0, None);
        menu_popup(&resp).width(220.0).show(|ui| {
            for e in Easing::ALL {
                let clicked = menu_row(ui, tr(e.label()), "", 32.0, |p, r, col| {
                    crate::proto_panel::curve(
                        p,
                        Rect::from_min_size(pos2(r.max.x - 32.0, r.min.y + 4.0), vec2(26.0, r.height() - 8.0)),
                        e,
                        col,
                        None,
                    );
                })
                .clicked();
                if clicked {
                    app.run("motion.setKey", json!({"id": node.0, "prop": prop.id(), "time": key_time, "easing": e}));
                    ui.close();
                }
            }
        });
        if widgets::button(ui, tr("Delete keyframe"), false, true).clicked() {
            app.run("motion.removeKey", json!({"id": node.0, "prop": prop.id(), "time": key_time}));
            app.ui.timeline.key = None;
        }
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if widgets::icon_button(ui, Icon::Close, tr("Close timeline")) {
            app.ui.timeline = TimelineUi::default();
            app.run("motion.close", json!({}));
        }
    });
}

/// Play from the playhead (from the start when it is at the end), or pause.
pub fn toggle_play(app: &mut FigApp, ctx: &egui::Context, time: f64, len: f64, repeat: bool) {
    if app.ui.timeline.playing.take().is_some() {
        return;
    }
    let from = if !repeat && time >= len - 1e-6 { 0.0 } else { time };
    app.ui.timeline.playing = Some((ctx.input(|i| i.time), from));
    ctx.request_repaint();
}

/// A small switch with a text label: accent when on.
fn chip(ui: &mut Ui, label: &str, on: bool) -> bool {
    let t = Tokens::get(ui.ctx());
    let galley = ui.painter().layout_no_wrap(label.to_string(), regular(11.0), t.text);
    let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + 18.0, 22.0), Sense::click());
    crate::a11y::toggle(&resp, label, on);
    let (fill, text) = if on {
        (t.accent, t.accent_on)
    } else if resp.hovered() {
        (t.hover, t.text)
    } else {
        (Color32::TRANSPARENT, t.text)
    };
    ui.painter().rect_filled(r, CornerRadius::same(5), fill);
    if !on {
        ui.painter().rect_stroke(r, CornerRadius::same(5), Stroke::new(1.0, t.border_strong), egui::StrokeKind::Inside);
    }
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, regular(11.0), text);
    resp.clicked()
}

fn draw_ruler(ui: &Ui, ruler: Rect, len: f64, t: &Tokens) {
    // A label every second (every 5 or 10 on long timelines), ticks between.
    let major = if len > 60.0 {
        10.0
    } else if len > 20.0 {
        5.0
    } else {
        1.0
    };
    let minor = major / if major == 1.0 { 4.0 } else { 5.0 };
    let mut s = 0.0;
    while s <= len + 1e-9 {
        let x = ruler.min.x + (s / len) as f32 * ruler.width();
        let is_major = (s / major - (s / major).round()).abs() < 1e-6;
        let h = if is_major { 8.0 } else { 4.0 };
        ui.painter().line_segment([pos2(x, ruler.max.y - h), pos2(x, ruler.max.y)], Stroke::new(1.0, t.border_strong));
        if is_major {
            ui.painter().text(pos2(x + 3.0, ruler.min.y + 3.0), Align2::LEFT_TOP, format!("{s:.0}s"), regular(10.0), t.text_secondary);
        }
        s += minor;
    }
}

fn diamond(p: &egui::Painter, at: Pos2, hot: bool, picked: bool, t: &Tokens) {
    let d = DIAMOND + if hot { 1.0 } else { 0.0 };
    let pts = vec![pos2(at.x, at.y - d), pos2(at.x + d, at.y), pos2(at.x, at.y + d), pos2(at.x - d, at.y)];
    let fill = if picked { t.accent } else { t.text_secondary };
    p.add(Shape::convex_polygon(pts, fill, Stroke::new(1.0, t.panel)));
}

/// Times snap to hundredths of a second.
fn round(s: f64) -> f64 {
    (s * 100.0).round() / 100.0
}
