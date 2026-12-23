//! Cmd/Ctrl+V with another frame selected keeps the copy's position within its frame, wherever the
//! two frames are on the page.

use serde_json::{Value, json};

use crate::Session;
use crate::params::id_of;
use figcraft_doc::NodeId;

fn make(s: &mut Session, cmd: &str, p: &Value) -> NodeId {
    id_of(&s.execute(cmd, p).unwrap()["id"]).unwrap()
}

fn frame(s: &mut Session, x: f64, y: f64, w: f64, h: f64) -> NodeId {
    make(s, "frame.create", &json!({"x": x, "y": y, "width": w, "height": h}))
}

/// A 40 × 20 rectangle at `x`, `y` in `parent`.
fn rect(s: &mut Session, parent: NodeId, x: f64, y: f64) -> NodeId {
    make(s, "shape.rectangle", &json!({"parent": parent, "x": x, "y": y, "width": 40, "height": 20}))
}

/// Paste with `selected` selected: each copy's parent and position in it.
fn paste(s: &mut Session, selected: NodeId) -> Vec<(Option<NodeId>, f64, f64)> {
    s.set_selection(vec![selected]);
    let r = s.execute("edit.paste", &json!({})).unwrap();
    let doc = s.doc().unwrap();
    let at = |i: NodeId| {
        let n = doc.node(i).unwrap();
        let [.., x, y] = n.transform.as_coeffs();
        (n.parent, x, y)
    };
    r["ids"].as_array().unwrap().iter().filter_map(id_of).map(at).collect()
}

#[test]
fn a_copy_pasted_into_another_frame_keeps_its_place_in_the_frame() {
    let mut s = Session::new();
    let (a, b) = (frame(&mut s, 0.0, 0.0, 400.0, 300.0), frame(&mut s, 500.0, 300.0, 400.0, 300.0));
    let (one, two) = (rect(&mut s, a, 30.0, 50.0), rect(&mut s, a, 200.0, 90.0));
    s.execute("edit.copy", &json!({"ids": [one, two]})).unwrap();
    assert_eq!(paste(&mut s, b), [(Some(b), 30.0, 50.0), (Some(b), 200.0, 90.0)]);
}

#[test]
fn a_copy_keeps_its_place_next_to_a_layer_selected_in_another_frame() {
    let mut s = Session::new();
    let (a, b) = (frame(&mut s, 0.0, 0.0, 400.0, 300.0), frame(&mut s, 500.0, 300.0, 400.0, 300.0));
    let (one, other) = (rect(&mut s, a, 30.0, 50.0), rect(&mut s, b, 300.0, 200.0));
    s.execute("edit.copy", &json!({"ids": [one]})).unwrap();
    assert_eq!(paste(&mut s, other), [(Some(b), 30.0, 50.0)]);
}

#[test]
fn a_cut_layer_and_one_in_a_group_keep_their_place_in_the_frame() {
    let mut s = Session::new();
    let (a, b) = (frame(&mut s, 0.0, 0.0, 400.0, 300.0), frame(&mut s, 500.0, 300.0, 400.0, 300.0));
    let (one, two) = (rect(&mut s, a, 30.0, 50.0), rect(&mut s, a, 200.0, 90.0));
    s.execute("object.group", &json!({"ids": [one, two]})).unwrap();
    s.execute("edit.cut", &json!({"ids": [two]})).unwrap();
    assert_eq!(paste(&mut s, b), [(Some(b), 200.0, 90.0)]);
}

#[test]
fn a_copy_that_does_not_fit_there_in_a_smaller_frame_goes_to_its_middle() {
    let mut s = Session::new();
    let (a, b) = (frame(&mut s, 0.0, 0.0, 400.0, 300.0), frame(&mut s, 500.0, 300.0, 100.0, 100.0));
    let past = rect(&mut s, a, 300.0, 200.0);
    s.execute("edit.copy", &json!({"ids": [past]})).unwrap();
    assert_eq!(paste(&mut s, b), [(Some(b), 30.0, 40.0)]);
}

#[test]
fn a_copy_whose_place_is_scrolled_out_of_view_lands_where_the_frame_shows() {
    let mut s = Session::new();
    let a = frame(&mut s, 0.0, 0.0, 400.0, 5000.0);
    let b = frame(&mut s, 500.0, 0.0, 400.0, 5000.0);
    let top = rect(&mut s, a, 30.0, 50.0);
    s.execute("edit.copy", &json!({"ids": [top]})).unwrap();
    let view = &mut s.ds_mut().unwrap().view;
    (view.cx, view.cy) = (700.0, 4000.0);
    let at = paste(&mut s, b);
    assert_eq!(at, [(Some(b), 180.0, 3990.0)], "in the middle of what shows of the frame");
}
