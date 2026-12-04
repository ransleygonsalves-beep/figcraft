//! The toolbar's Motion mode: it opens the timeline on the selection's frame and lights while the
//! timeline shows with the Design panel; pressed again it closes it. The other modes leave the
//! timeline as it is.

use egui::accesskit::{Role, Toggled};
use figcraft_engine::Session;
use serde_json::json;

use crate::RightTab;
use crate::layers_drag_tests::Ui;
use crate::pen_mode_tests::{click, mode_button};

/// A frame on the page, selected or not.
fn page(selected: bool) -> Ui {
    let mut s = Session::new();
    let f = s.execute("frame.create", &json!({"x": 0, "y": 0, "width": 400, "height": 300})).unwrap()["id"].clone();
    s.execute(if selected { "select.set" } else { "select.none" }, &json!({"ids": [f]})).unwrap();
    Ui::new(s)
}

fn open(u: &Ui) -> bool {
    u.app.session.ds().unwrap().motion.is_some()
}

/// The mode button named `label` reads as pressed.
fn lit(u: &mut Ui, label: &str) -> bool {
    u.ctx.enable_accesskit();
    u.frame(vec![]);
    let out = u.frame_output(vec![]);
    let nodes = out.platform_output.accesskit_update.expect("an AccessKit update").nodes;
    let n = nodes.iter().map(|(_, n)| n).find(|n| n.role() == Role::Button && n.label() == Some(label)).expect(label);
    n.toggled() == Some(Toggled::True)
}

fn press(u: &mut Ui, label: &str) {
    let at = mode_button(u, label);
    click(u, at);
}

#[test]
fn motion_with_a_frame_selected_opens_the_timeline_and_pressed_again_closes_it() {
    let mut u = page(true);
    assert!(lit(&mut u, "Design") && !lit(&mut u, "Motion"));
    press(&mut u, "Motion");
    assert!(open(&u), "the timeline opens");
    assert_eq!(u.app.ui.right_tab, RightTab::Design, "keyframes are set from the Design panel");
    assert!(lit(&mut u, "Motion") && !lit(&mut u, "Design"), "Motion is the mode");
    press(&mut u, "Motion");
    assert!(!open(&u), "the timeline closes");
    assert!(lit(&mut u, "Design") && !lit(&mut u, "Motion"), "back to Design");
}

#[test]
fn motion_with_nothing_selected_says_why_and_changes_nothing() {
    let mut u = page(false);
    u.app.ui.right_tab = RightTab::Prototype;
    press(&mut u, "Motion");
    assert!(!open(&u));
    assert!(u.app.ui.toast.as_ref().is_some_and(|t| t.0.contains("select a frame")), "{:?}", u.app.ui.toast.as_ref().map(|t| &t.0));
    assert_eq!(u.app.ui.right_tab, RightTab::Prototype, "the mode stays");
    assert!(lit(&mut u, "Prototype") && !lit(&mut u, "Motion"));
}

#[test]
fn other_modes_leave_the_timeline_open_and_motion_comes_back_to_it() {
    let mut u = page(true);
    press(&mut u, "Motion");
    press(&mut u, "Prototype");
    assert_eq!(u.app.ui.right_tab, RightTab::Prototype);
    assert!(open(&u), "Prototype keeps the timeline");
    assert!(lit(&mut u, "Prototype") && !lit(&mut u, "Motion"));
    // Motion over an open timeline returns to it rather than closing it.
    press(&mut u, "Motion");
    assert!(open(&u), "still open");
    assert_eq!(u.app.ui.right_tab, RightTab::Design);
    assert!(lit(&mut u, "Motion"));
}
