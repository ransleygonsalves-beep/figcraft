//! Motion: the timeline poses layers at the playhead, edits there become keyframes, and undo and
//! closing the timeline leave the layers where they belong.

use figcraft_doc::NodeId;
use figcraft_doc::motion::Prop;
use serde_json::{Value, json};

use crate::Session;
use crate::motion::value;
use crate::params::id_of;

fn id(v: Value) -> NodeId {
    id_of(&v["id"]).unwrap()
}

/// A frame with a 20×20 square at (10, 10) in it, the timeline open on the frame.
fn scene() -> (Session, NodeId, NodeId) {
    let mut s = Session::new();
    let f = id(s.execute("frame.create", &json!({"x": 0, "y": 0, "width": 400, "height": 300})).unwrap());
    let r = id(s.execute("node.create", &json!({"type": "rectangle", "parent": f, "x": 10, "y": 10, "width": 20, "height": 20})).unwrap());
    s.execute("motion.open", &json!({"id": r})).unwrap();
    (s, f, r)
}

fn x(s: &Session, id: NodeId) -> f64 {
    match value(s.doc().unwrap(), id, Prop::X) {
        Some(figcraft_doc::motion::Value::Number(n)) => n,
        other => panic!("no x: {other:?}"),
    }
}

#[test]
fn an_edit_at_the_playhead_becomes_a_keyframe_and_the_layer_moves_between_them() {
    let (mut s, f, r) = scene();
    assert_eq!(s.execute("motion.state", &json!({})).unwrap()["scene"], json!(f.0), "the timeline is on the frame");
    // Auto-key: moving the square at 2 s keys its old place at 0 and the new one at 2 s.
    s.execute("motion.seek", &json!({"time": 2.0})).unwrap();
    s.execute("node.set", &json!({"ids": [r], "props": {"x": 210}})).unwrap();
    let st = s.execute("motion.state", &json!({})).unwrap();
    let keys = &st["layers"][0]["tracks"][0]["keys"];
    assert_eq!(keys.as_array().map(Vec::len), Some(2), "{st}");
    // The playhead between them: the square is on its way.
    s.execute("motion.seek", &json!({"time": 1.0})).unwrap();
    let mid = x(&s, r);
    assert!(mid > 10.0 && mid < 210.0, "{mid}");
    s.execute("motion.seek", &json!({"time": 0.0})).unwrap();
    assert_eq!(x(&s, r), 10.0);
    // Seeking is no undo step: undo takes the keyframes away and the square stays posed at the playhead.
    s.undo().unwrap();
    assert_eq!(s.execute("motion.state", &json!({})).unwrap()["layers"], json!([]));
    assert_eq!(x(&s, r), 10.0);
}

#[test]
fn without_auto_key_only_animated_properties_get_keyframes() {
    let (mut s, _, r) = scene();
    s.execute("motion.autoKey", &json!({"on": false})).unwrap();
    s.execute("motion.seek", &json!({"time": 1.0})).unwrap();
    s.execute("node.set", &json!({"ids": [r], "props": {"x": 50}})).unwrap();
    assert_eq!(s.execute("motion.state", &json!({})).unwrap()["layers"], json!([]), "a plain edit");
    // Keyed by hand at 0 and 3 s, then edited at 1 s: a keyframe goes in there.
    s.execute("motion.addKey", &json!({"ids": [r], "props": ["opacity"], "time": 0})).unwrap();
    s.execute("motion.addKey", &json!({"ids": [r], "props": ["opacity"], "time": 3})).unwrap();
    s.execute("node.set", &json!({"ids": [r], "props": {"opacity": 0.5}})).unwrap();
    let st = s.execute("motion.state", &json!({})).unwrap();
    let keys = st["layers"][0]["tracks"][0]["keys"].as_array().cloned().unwrap_or_default();
    assert_eq!(keys.len(), 3, "{st}");
    assert_eq!(keys[1]["time"], json!(1.0));
}

#[test]
fn closing_the_timeline_leaves_the_layers_at_the_start_and_later_edits_change_it() {
    let (mut s, _, r) = scene();
    s.execute("motion.seek", &json!({"time": 2.0})).unwrap();
    s.execute("node.set", &json!({"ids": [r], "props": {"x": 210}})).unwrap();
    s.execute("motion.close", &json!({})).unwrap();
    assert_eq!(x(&s, r), 10.0, "back at 0");
    // With the timeline closed the layer shows its start: moving it moves the start.
    s.execute("node.set", &json!({"ids": [r], "props": {"x": 30}})).unwrap();
    s.execute("motion.open", &json!({"id": r})).unwrap();
    assert_eq!(x(&s, r), 30.0);
    s.execute("motion.seek", &json!({"time": 2.0})).unwrap();
    assert_eq!(x(&s, r), 210.0, "the end stays");
}

#[test]
fn keyframes_can_be_moved_eased_and_deleted() {
    let (mut s, _, r) = scene();
    s.execute("motion.seek", &json!({"time": 2.0})).unwrap();
    s.execute("node.set", &json!({"ids": [r], "props": {"x": 210}})).unwrap();
    s.execute("motion.setKey", &json!({"id": r, "prop": "x", "time": 0, "easing": "linear"})).unwrap();
    s.execute("motion.seek", &json!({"time": 1.0})).unwrap();
    assert!((x(&s, r) - 110.0).abs() < 1e-6, "linear: halfway at half time");
    // Moving the end key later slows it down; the playhead's pose follows at once.
    s.execute("motion.setKey", &json!({"id": r, "prop": "x", "time": 2, "to": 4})).unwrap();
    assert!((x(&s, r) - 60.0).abs() < 1e-6, "{}", x(&s, r));
    let st = s.execute("motion.state", &json!({})).unwrap();
    assert!(st["duration"].as_f64().unwrap() >= 4.0, "the timeline grows to hold it");
    s.execute("motion.removeKey", &json!({"id": r, "prop": "x"})).unwrap();
    assert_eq!(s.execute("motion.state", &json!({})).unwrap()["layers"], json!([]));
    assert!(s.execute("motion.setKey", &json!({"id": r, "prop": "nope", "time": 0})).is_err());
}

#[test]
fn rotating_and_resizing_at_the_playhead_play_back() {
    let (mut s, _, r) = scene();
    s.execute("motion.seek", &json!({"time": 1.0})).unwrap();
    s.execute("node.set", &json!({"ids": [r], "props": {"rotation": 90, "width": 60}})).unwrap();
    let at = |s: &Session| {
        let n = s.doc().unwrap().node(r).unwrap().clone();
        (figcraft_geom::rotation_degrees(n.transform), n.width)
    };
    let (rot, w) = at(&s);
    assert!((rot - 90.0).abs() < 1e-6 && (w - 60.0).abs() < 1e-6);
    s.execute("motion.seek", &json!({"time": 0.0})).unwrap();
    let (rot0, w0) = at(&s);
    assert!(rot0.abs() < 1e-6 && (w0 - 20.0).abs() < 1e-6);
    s.execute("motion.seek", &json!({"time": 1.0})).unwrap();
    let (rot1, w1) = at(&s);
    assert!((rot1 - 90.0).abs() < 1e-6 && (w1 - 60.0).abs() < 1e-6, "back where it was keyed");
}

/// Dragging the layer on the canvas at the playhead keys it as a command would.
#[test]
fn a_drag_on_the_canvas_is_recorded_at_the_playhead() {
    use crate::tools::{PointerEvent, PointerKind};
    let (mut s, _, r) = scene();
    s.execute("motion.seek", &json!({"time": 1.5})).unwrap();
    s.execute("select.set", &json!({"ids": [r]})).unwrap();
    for (k, x) in [(PointerKind::Down, 20.0), (PointerKind::Move, 60.0), (PointerKind::Move, 120.0), (PointerKind::Up, 120.0)] {
        s.pointer(&PointerEvent::at(k, x, 20.0, 1.0)).unwrap();
    }
    assert!((x(&s, r) - 110.0).abs() < 1.0, "dragged: {}", x(&s, r));
    s.execute("motion.seek", &json!({"time": 0.0})).unwrap();
    assert_eq!(x(&s, r), 10.0, "the start stays");
    s.execute("motion.seek", &json!({"time": 1.5})).unwrap();
    assert!((x(&s, r) - 110.0).abs() < 1.0, "and the drag is keyed at 1.5 s");
}

/// Turning a layer at the playhead keys its rotation only: its place is its unturned box, so a
/// layer that spins while it moves keeps its centre on the straight path.
#[test]
fn rotating_keeps_the_position_and_a_spinning_layer_moves_straight() {
    let (mut s, _, r) = scene();
    s.execute("motion.seek", &json!({"time": 2.0})).unwrap();
    s.execute("node.set", &json!({"ids": [r], "props": {"rotation": 180}})).unwrap();
    let st = s.execute("motion.state", &json!({})).unwrap();
    let props: Vec<&str> = st["layers"][0]["tracks"].as_array().unwrap().iter().filter_map(|t| t["prop"].as_str()).collect();
    assert_eq!(props, ["rotation"], "{st}");
    s.execute("motion.addKey", &json!({"ids": [r], "props": ["x"], "time": 0})).unwrap();
    s.execute("motion.setKey", &json!({"id": r, "prop": "x", "time": 0, "easing": "linear"})).unwrap();
    s.execute("motion.addKey", &json!({"ids": [r], "props": ["x"], "time": 2})).unwrap();
    s.execute("motion.setKey", &json!({"id": r, "prop": "x", "time": 2, "value": 210})).unwrap();
    for time in [0.5, 1.0, 1.5] {
        s.execute("motion.seek", &json!({"time": time})).unwrap();
        let n = s.doc().unwrap().node(r).unwrap().clone();
        let c = n.transform * figcraft_geom::Point::new(n.width / 2.0, n.height / 2.0);
        assert!((c.y - 20.0).abs() < 1e-6, "the centre stays on the line at {time}: {c:?}");
    }
}
