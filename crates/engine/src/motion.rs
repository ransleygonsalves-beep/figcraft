//! Motion: animating layers over time on a frame's timeline (the keyframes are
//! [`figcraft_doc::motion`]).
//!
//! The timeline is open on one top-level frame (the scene) at a time, with a playhead. The layers
//! in it show their values at the playhead: seeking poses them ([`pose`]), as a change that is no
//! undo step. An edit made then is recorded at the playhead ([`record`]): a property that has
//! keyframes gets one at the playhead with its new value, and with auto-key on, a property that
//! had none gets a track (its old value at 0, the new one at the playhead). Without the timeline
//! open, edits to animated properties are recorded at 0, where closing it leaves the layers.
//! Undo and redo pose the layers at the playhead again ([`repose`]).

use figcraft_doc::motion::{Key, Prop, SAME_TIME, Timeline, Track, Value as Val};
use figcraft_doc::proto::Easing;
use figcraft_doc::{Document, NodeId};
use figcraft_geom::Point;
use serde_json::{Value, json};

use crate::cmd::CommandSpec;
use crate::doc_state::DocState;
use crate::params::{boolean, get, id, num};
use crate::{EngineError, Result, Session, bad, spec};

/// The open timeline of a document (not saved).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionView {
    /// The top-level frame whose layers animate.
    pub scene: NodeId,
    /// The playhead (seconds).
    pub time: f64,
    /// Edits at the playhead add keyframes to properties that have none.
    pub auto_key: bool,
}

/// The properties in the order a pose writes them: the size and rotation move the layer's origin,
/// so its position is written after them.
const POSE_ORDER: [Prop; 8] = [Prop::Width, Prop::Height, Prop::Rotation, Prop::X, Prop::Y, Prop::Opacity, Prop::CornerRadius, Prop::Fill];

/// Where a layer is for its X and Y keyframes: its box's top-left corner as if it weren't
/// rotated (its centre less half its size), in its parent. Turning a layer about its centre keeps
/// it, so rotation and position animate apart: a layer that spins while it moves keeps its centre
/// on the path between its keyframes.
fn position(n: &figcraft_doc::Node) -> Point {
    let c = n.transform * Point::new(n.width / 2.0, n.height / 2.0);
    Point::new(c.x - n.width / 2.0, c.y - n.height / 2.0)
}

/// `prop`'s value on layer `id` (`None`: the layer is gone, or has no solid fill for [`Prop::Fill`]).
pub fn value(doc: &Document, id: NodeId, prop: Prop) -> Option<Val> {
    let n = doc.node(id)?;
    let at = position(n);
    Some(match prop {
        Prop::X => Val::Number(at.x),
        Prop::Y => Val::Number(at.y),
        Prop::Width => Val::Number(n.width),
        Prop::Height => Val::Number(n.height),
        Prop::Rotation => Val::Number(figcraft_geom::rotation_degrees(n.transform)),
        Prop::Opacity => Val::Number(f64::from(n.opacity)),
        Prop::CornerRadius => Val::Number(n.corners.radii[0]),
        Prop::Fill => n.fills.iter().find_map(|p| match p.kind {
            figcraft_doc::color::PaintKind::Solid { color } => Some(Val::Color(color)),
            _ => None,
        })?,
    })
}

/// Set `prop` on layer `id` to `v` (a value of the wrong kind, or a fill on a layer without a
/// solid fill, changes nothing).
pub fn set_value(doc: &mut Document, id: NodeId, prop: Prop, v: Val) -> Result<()> {
    let num = match v {
        Val::Number(x) if x.is_finite() => Some(x),
        _ => None,
    };
    match (prop, num) {
        (Prop::Width | Prop::Height, Some(x)) => {
            let n = doc.get(id)?;
            let (w, h) = if prop == Prop::Width { (x.max(0.0), n.height) } else { (n.width, x.max(0.0)) };
            crate::cmd::props::resize_node(doc, id, w, h)?;
        }
        (Prop::X | Prop::Y, Some(x)) => {
            let n = doc.get_mut(id)?;
            let at = position(n);
            let to = if prop == Prop::X { Point::new(x, at.y) } else { Point::new(at.x, x) };
            n.transform = figcraft_geom::Affine::translate(to - at) * n.transform;
        }
        (Prop::Rotation, Some(x)) => {
            let n = doc.get_mut(id)?;
            n.transform = figcraft_geom::set_rotation_about_center(n.transform, n.width, n.height, x);
        }
        (Prop::Opacity, Some(x)) => doc.get_mut(id)?.opacity = x.clamp(0.0, 1.0) as f32,
        (Prop::CornerRadius, Some(x)) => doc.get_mut(id)?.corners.radii = [x.max(0.0); 4],
        (Prop::Fill, _) => {
            if let Val::Color(c) = v
                && let Some(figcraft_doc::color::PaintKind::Solid { color }) =
                    doc.get_mut(id)?.fills.iter_mut().map(|p| &mut p.kind).find(|k| matches!(k, figcraft_doc::color::PaintKind::Solid { .. }))
            {
                *color = c.with_alpha(color.a);
            }
        }
        _ => {}
    }
    Ok(())
}

/// Show every animated layer in `scene` (and the scene itself) as it is at `time`.
pub fn pose(doc: &mut Document, scene: NodeId, time: f64) -> Result<()> {
    for id in doc.subtree(scene) {
        let Some(n) = doc.node(id) else { continue };
        if n.motion.is_empty() {
            continue;
        }
        let tracks = n.motion.clone();
        for prop in POSE_ORDER {
            let Some(want) = tracks.iter().find(|t| t.prop == prop).and_then(|t| t.value_at(time)) else { continue };
            if value(doc, id, prop).is_some_and(|v| !v.same(want)) {
                set_value(doc, id, prop, want)?;
            }
        }
    }
    Ok(())
}

/// After undo or redo: the layers show the playhead's time again.
pub(crate) fn repose(ds: &mut DocState) {
    let Some(view) = ds.motion else { return };
    if ds.doc.node(view.scene).is_none() {
        ds.motion = None;
        return;
    }
    let mut doc = (*ds.doc).clone();
    if pose(&mut doc, view.scene, view.time).is_ok() {
        ds.doc = std::sync::Arc::new(doc);
    }
}

/// Record an edit (the document was `before`) at the playhead: see the module docs. An edit of a
/// layer's keyframes themselves (the motion commands) isn't recorded again.
pub(crate) fn record(ds: &mut DocState, before: &Document) {
    let view = ds.motion.filter(|v| ds.doc.node(v.scene).is_some());
    let Some(changed) = ds.doc.changed_ids(before, 5000) else { return };
    let mut doc: Option<Document> = None;
    for id in changed {
        let (Some(was), Some(now)) = (before.node(id), ds.doc.node(id)) else { continue };
        if was.motion != now.motion {
            continue;
        }
        let in_scene = view.filter(|v| v.scene == id || ds.doc.is_ancestor(v.scene, id));
        let time = in_scene.map_or(0.0, |v| v.time);
        let auto = in_scene.is_some_and(|v| v.auto_key && v.time > SAME_TIME);
        if now.motion.is_empty() && !auto {
            continue;
        }
        let mut tracks = now.motion.clone();
        for prop in Prop::ALL {
            let (Some(old), Some(new)) = (value(before, id, prop), value(&ds.doc, id, prop)) else { continue };
            if old.same(new) {
                continue;
            }
            match tracks.iter_mut().find(|t| t.prop == prop) {
                Some(t) => t.set(time, new),
                None if auto => {
                    let mut t = Track { prop, keys: Vec::new() };
                    t.set(0.0, old);
                    t.set(time, new);
                    tracks.push(t);
                }
                None => {}
            }
        }
        if tracks != now.motion {
            let d = doc.get_or_insert_with(|| (*ds.doc).clone());
            if let Ok(n) = d.get_mut(id) {
                n.motion = tracks;
            }
            if let Some(v) = in_scene {
                stretch_timeline(d, v.scene, time);
            }
        }
    }
    if let Some(d) = doc {
        ds.doc = std::sync::Arc::new(d);
    }
}

/// The scene has a timeline once something in it animates, long enough for a keyframe at `time`.
fn stretch_timeline(doc: &mut Document, scene: NodeId, time: f64) {
    if let Ok(n) = doc.get_mut(scene) {
        let t = n.timeline.get_or_insert_with(Timeline::default);
        if time > t.duration {
            t.duration = time.min(figcraft_doc::motion::MAX_DURATION);
        }
    }
}

// ---- Commands ----

fn view(s: &Session, cmd: &str) -> Result<MotionView> {
    let ds = s.ds()?;
    ds.motion
        .filter(|v| ds.doc.node(v.scene).is_some())
        .ok_or_else(|| EngineError::Disabled(cmd.into(), "open the timeline on a frame first (motion.open)".into()))
}

fn prop_of(cmd: &str, v: &Value) -> Result<Prop> {
    v.as_str().and_then(Prop::from_id).ok_or_else(|| {
        let ids: Vec<&str> = Prop::ALL.iter().map(|p| p.id()).collect();
        bad(cmd, format!("unknown property (one of: {})", ids.join(", ")))
    })
}

fn time_of(cmd: &str, p: &Value, key: &str) -> Result<Option<f64>> {
    match num(p, key) {
        Some(t) if t.is_finite() && t >= 0.0 => Ok(Some(t.min(figcraft_doc::motion::MAX_DURATION))),
        Some(_) => Err(bad(cmd, format!("`{key}` must be seconds, 0 or more"))),
        None if get(p, key).is_some() => Err(bad(cmd, format!("`{key}` must be seconds"))),
        None => Ok(None),
    }
}

fn val_json(v: Val) -> Value {
    match v {
        Val::Number(n) => json!(n),
        Val::Color(c) => json!(c.to_hex()),
    }
}

/// The open timeline: its frame, playhead, length, and every animated layer's keyframes.
pub fn state(s: &Session) -> Result<Value> {
    let ds = s.ds()?;
    let Some(v) = ds.motion.filter(|v| ds.doc.node(v.scene).is_some()) else { return Ok(json!({"open": false})) };
    let doc = &ds.doc;
    let timeline = doc.node(v.scene).and_then(|n| n.timeline).unwrap_or_default();
    let layers: Vec<Value> = doc
        .subtree(v.scene)
        .into_iter()
        .filter_map(|id| doc.node(id))
        .filter(|n| !n.motion.is_empty())
        .map(|n| {
            let tracks: Vec<Value> = n
                .motion
                .iter()
                .map(|t| {
                    let keys: Vec<Value> = t
                        .keys
                        .iter()
                        .map(|k| json!({"time": k.time, "value": val_json(k.value), "easing": serde_json::to_value(k.easing).unwrap_or(Value::Null)}))
                        .collect();
                    json!({"prop": t.prop.id(), "keys": keys})
                })
                .collect();
            json!({"id": n.id.0, "name": n.name, "tracks": tracks})
        })
        .collect();
    Ok(json!({
        "open": true,
        "scene": v.scene.0,
        "time": v.time,
        "duration": timeline.length(),
        "loop": timeline.repeat,
        "autoKey": v.auto_key,
        "layers": layers,
    }))
}

fn open(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "motion.open";
    let ds = s.ds()?;
    let from = id(p, "id").or_else(|| ds.selection.first().copied());
    let scene = match from {
        Some(i) => ds.doc.top_level_frame(i).ok_or_else(|| bad(cmd, "the layer is not in a frame on the page"))?,
        None => return Err(bad(cmd, "select a frame, or a layer in one, or give `id`")),
    };
    let auto_key = ds.motion.is_none_or(|v| v.auto_key);
    let ds = s.ds_mut()?;
    if let Some(old) = ds.motion.filter(|v| v.scene != scene && ds.doc.node(v.scene).is_some()) {
        pose(ds.doc_mut(), old.scene, 0.0)?;
    }
    ds.motion = Some(MotionView { scene, time: 0.0, auto_key });
    pose(ds.doc_mut(), scene, 0.0)?;
    state(s)
}

fn close(s: &mut Session, _: &Value) -> Result<Value> {
    let ds = s.ds_mut()?;
    let Some(v) = ds.motion.take() else { return Ok(json!({"open": false})) };
    if ds.doc.node(v.scene).is_some() {
        pose(ds.doc_mut(), v.scene, 0.0)?;
    }
    Ok(json!({"open": false}))
}

fn toggle(s: &mut Session, p: &Value) -> Result<Value> {
    if s.ds()?.motion.is_some() { close(s, p) } else { open(s, p) }
}

fn seek(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "motion.seek";
    let v = view(s, cmd)?;
    let t = time_of(cmd, p, "time")?.ok_or_else(|| bad(cmd, "`time` (seconds) is required"))?;
    let ds = s.ds_mut()?;
    let len = ds.doc.node(v.scene).and_then(|n| n.timeline).unwrap_or_default().length();
    let t = t.min(len);
    ds.motion = Some(MotionView { time: t, ..v });
    pose(ds.doc_mut(), v.scene, t)?;
    Ok(json!({"time": t}))
}

fn auto_key(s: &mut Session, p: &Value) -> Result<Value> {
    let v = view(s, "motion.autoKey")?;
    let on = boolean(p, "on").unwrap_or(!v.auto_key);
    s.ds_mut()?.motion = Some(MotionView { auto_key: on, ..v });
    Ok(json!({"on": on}))
}

/// Change layer `id`'s keyframes with `f`, then pose the scene at the playhead again.
fn edit_tracks(s: &mut Session, cmd: &str, id: NodeId, f: impl FnOnce(&mut Vec<Track>) -> Result<()>) -> Result<MotionView> {
    let v = view(s, cmd)?;
    let ds = s.ds_mut()?;
    if !(id == v.scene || ds.doc.is_ancestor(v.scene, id)) {
        return Err(bad(cmd, "the layer is not in the frame the timeline is open on"));
    }
    let doc = ds.doc_mut();
    let mut tracks = doc.get(id)?.motion.clone();
    f(&mut tracks)?;
    tracks.retain(|t| !t.keys.is_empty());
    for t in &mut tracks {
        t.sort();
    }
    let last = tracks.iter().filter_map(|t| t.keys.last()).map(|k| k.time).fold(0.0, f64::max);
    doc.get_mut(id)?.motion = tracks;
    stretch_timeline(doc, v.scene, last);
    pose(doc, v.scene, v.time)?;
    Ok(v)
}

fn add_key(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "motion.addKey";
    let v = view(s, cmd)?;
    let time = time_of(cmd, p, "time")?.unwrap_or(v.time);
    let props: Vec<Prop> = match get(p, "props") {
        Some(Value::Array(a)) => a.iter().map(|x| prop_of(cmd, x)).collect::<Result<_>>()?,
        Some(x) => vec![prop_of(cmd, x)?],
        None => return Err(bad(cmd, "`props` is required: the properties to key (x, y, width, …)")),
    };
    let ids = crate::params::req_targets(cmd, s, p)?;
    let mut added = 0;
    for id in ids {
        let doc = &s.ds()?.doc;
        let values: Vec<(Prop, Val)> = props.iter().filter_map(|pr| value(doc, id, *pr).map(|x| (*pr, x))).collect();
        added += values.len();
        edit_tracks(s, cmd, id, |tracks| {
            for (prop, x) in values {
                match tracks.iter_mut().find(|t| t.prop == prop) {
                    Some(t) => t.set(time, x),
                    None => {
                        let mut t = Track { prop, keys: Vec::new() };
                        t.set(time, x);
                        tracks.push(t);
                    }
                }
            }
            Ok(())
        })?;
    }
    if added == 0 {
        return Err(bad(cmd, "none of the layers has those properties"));
    }
    Ok(json!({"keys": added, "time": time}))
}

fn set_key(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "motion.setKey";
    let node = crate::params::req_id(cmd, p, "id")?;
    let prop = prop_of(cmd, get(p, "prop").unwrap_or(&Value::Null))?;
    let time = time_of(cmd, p, "time")?.ok_or_else(|| bad(cmd, "`time` (the keyframe's) is required"))?;
    let to = time_of(cmd, p, "to")?;
    let easing: Option<Easing> = crate::params::parse(cmd, p, "easing")?;
    let value = match get(p, "value") {
        None => None,
        Some(x) => Some(match prop {
            Prop::Fill => Val::Color(crate::params::color_of(x).ok_or_else(|| bad(cmd, "`value` must be a colour"))?),
            _ => Val::Number(crate::params::f64_of(x).ok_or_else(|| bad(cmd, "`value` must be a number"))?),
        }),
    };
    edit_tracks(s, cmd, node, |tracks| {
        let t = tracks.iter_mut().find(|t| t.prop == prop).ok_or_else(|| bad(cmd, "the layer has no keyframes for that property"))?;
        let i = t.key_at(time).ok_or_else(|| bad(cmd, "no keyframe at that time"))?;
        let k: &mut Key = &mut t.keys[i];
        if let Some(e) = easing {
            k.easing = e;
        }
        if let Some(x) = value {
            k.value = x;
        }
        if let Some(to) = to {
            k.time = to;
        }
        Ok(())
    })?;
    Ok(json!({"ok": true}))
}

fn remove_key(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "motion.removeKey";
    let node = crate::params::req_id(cmd, p, "id")?;
    let prop = prop_of(cmd, get(p, "prop").unwrap_or(&Value::Null))?;
    let time = time_of(cmd, p, "time")?;
    edit_tracks(s, cmd, node, |tracks| {
        let t = tracks.iter_mut().find(|t| t.prop == prop).ok_or_else(|| bad(cmd, "the layer has no keyframes for that property"))?;
        match time {
            Some(time) => {
                let i = t.key_at(time).ok_or_else(|| bad(cmd, "no keyframe at that time"))?;
                t.keys.remove(i);
            }
            None => t.keys.clear(),
        }
        Ok(())
    })?;
    Ok(json!({"ok": true}))
}

fn set_timeline(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "motion.setTimeline";
    let v = view(s, cmd)?;
    let duration = time_of(cmd, p, "duration")?;
    let repeat = boolean(p, "loop");
    let ds = s.ds_mut()?;
    let n = ds.doc_mut().get_mut(v.scene)?;
    let t = n.timeline.get_or_insert_with(Timeline::default);
    if let Some(d) = duration {
        t.duration = d.max(0.1);
    }
    if let Some(r) = repeat {
        t.repeat = r;
    }
    let t = *t;
    if v.time > t.length() {
        ds.motion = Some(MotionView { time: t.length(), ..v });
        pose(ds.doc_mut(), v.scene, t.length())?;
    }
    Ok(json!({"duration": t.length(), "loop": t.repeat}))
}

fn state_cmd(s: &mut Session, _: &Value) -> Result<Value> {
    state(s)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        spec!(
            "motion.open",
            "Open timeline",
            "{id? (a frame, or a layer in one; default: the selection's)} → as motion.state  opens the timeline on that top-level frame, the playhead at 0",
            false,
            open
        ),
        spec!("motion.toggle", "Timeline", "{id?}  opens the timeline (as motion.open) or closes it", false, toggle),
        spec!("motion.close", "Close timeline", "{}  the layers go back to how they are at 0", false, close),
        spec!(
            "motion.state",
            "Timeline state",
            "{} → {open, scene, time, duration, loop, autoKey, layers: [{id, name, tracks: [{prop, keys: [{time, value, easing}]}]}]}",
            false,
            state_cmd
        ),
        spec!("motion.seek", "Move playhead", "{time (seconds)}  the layers show their values at that time", false, seek),
        spec!(
            "motion.autoKey",
            "Auto-key",
            "{on?}  with it on, changing a property at the playhead (past 0) adds keyframes to properties that have none",
            false,
            auto_key
        ),
        spec!(
            "motion.addKey",
            "Add keyframe",
            "{ids?, props: [x|y|width|height|rotation|opacity|cornerRadius|fill], time? (default: the playhead)}  keyframes holding the layers' current values",
            true,
            add_key
        ),
        spec!(
            "motion.setKey",
            "Edit keyframe",
            "{id, prop, time (the keyframe's), value?, easing? (as prototype animations: \"easeInOut\", \"linear\", \"bouncy\", {\"customBezier\": {…}}…), to? (move it to this time)}",
            true,
            set_key
        ),
        spec!("motion.removeKey", "Delete keyframe", "{id, prop, time? (omit: every keyframe of the property)}", true, remove_key),
        spec!("motion.setTimeline", "Timeline length", "{duration? (seconds), loop?}  the frame's timeline", true, set_timeline),
    ]
}
