use super::*;
use figcraft_doc::NodeKind;

use crate::present_tests::{Ui, id};

#[test]
fn device_picker_reflows_without_resizing_the_saved_frame_and_can_revert() {
    let mut session = figcraft_engine::Session::new();
    let frame = id(&session.execute("node.create", &json!({"type": "frame", "width": 894, "height": 844})).unwrap());
    let right =
        id(&session.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 804, "y": 20, "width": 80, "height": 40})).unwrap());
    session.execute("node.set", &json!({"id": right, "props": {"constraints": {"horizontal": "right", "vertical": "top"}}})).unwrap();
    let mut ui = Ui::new(session);
    ui.run("proto.present", json!({"start": frame}));

    let mut presenter = ui.app.ui.present.take().unwrap();
    presenter.pan = Some((100.0, 200.0));
    presenter.scroll.insert(frame, (75.0, 50.0));
    choose_device(&mut ui.app, &mut presenter, "iPhone 17");
    assert!(presenter.pan.is_none() && presenter.scroll.is_empty());
    ui.app.ui.present = Some(presenter);
    ui.frame(vec![]);

    let shown = &ui.app.ui.present.as_ref().unwrap().doc.as_ref().unwrap();
    assert_eq!((shown.node(frame).unwrap().width, shown.node(frame).unwrap().height), (402.0, 874.0));
    assert_eq!(shown.world_bounds(right).unwrap().x0, 312.0, "right constraint follows the phone edge");
    assert_eq!(ui.app.inspect()["presenter"]["viewport"], json!([402.0, 874.0]));
    assert_eq!(ui.app.inspect()["presenter"]["scrollRange"], json!([0.0, 0.0]));
    assert_eq!(ui.app.session.doc().unwrap().node(frame).unwrap().width, 894.0, "the saved design keeps its geometry");

    let area = Rect::from_min_max(pos2(0.0, 40.0), pos2(1440.0, 900.0));
    let screen_before = layout(ui.app.ui.present.as_mut().unwrap(), area, FULL).unwrap().screen;
    ui.button(pos2(720.0, 440.0), true);
    ui.frame(vec![egui::Event::PointerMoved(pos2(300.0, 300.0))]);
    ui.button(pos2(300.0, 300.0), false);
    assert_eq!(ui.app.inspect()["presenter"]["scroll"], json!([0.0, 0.0]), "fitted content does not move");
    assert_eq!(layout(ui.app.ui.present.as_mut().unwrap(), area, FULL).unwrap().screen, screen_before);

    let mut presenter = ui.app.ui.present.take().unwrap();
    choose_device(&mut ui.app, &mut presenter, "None");
    ui.app.ui.present = Some(presenter);
    ui.frame(vec![]);
    assert_eq!(ui.app.inspect()["presenter"]["frameSize"], json!([894.0, 844.0]));
    assert_eq!(ui.app.inspect()["presenter"]["responsive"], Value::Null);
}

#[test]
fn device_presets_show_their_screen_at_the_real_resolution_in_their_body() {
    let mut session = figcraft_engine::Session::new();
    let frame = id(&session.execute("node.create", &json!({"type": "frame", "width": 894, "height": 844})).unwrap());
    let mut ui = Ui::new(session);
    ui.run("proto.present", json!({"start": frame}));
    let area = Rect::from_min_max(pos2(0.0, 40.0), pos2(1440.0, 860.0));

    for (name, width, height) in
        [("iPad mini", 744.0, 1133.0), ("MacBook Air", 1280.0, 832.0), ("Desktop", 1440.0, 1024.0), ("iPhone 17", 402.0, 874.0)]
    {
        let mut presenter = ui.app.ui.present.take().unwrap();
        choose_device(&mut ui.app, &mut presenter, name);
        ui.app.ui.present = Some(presenter);
        ui.frame(vec![]);

        let presenter = ui.app.ui.present.as_mut().unwrap();
        let laid = layout(presenter, area, FULL).unwrap();
        assert!(laid.color.is_some(), "{name}: drawn in its body");
        assert!((f64::from(laid.screen.width()) / laid.scale - width).abs() < 0.1, "{name}: width");
        assert!((f64::from(laid.screen.height()) / laid.scale - height).abs() < 0.1, "{name}: height");
        assert_eq!(ui.app.session.doc().unwrap().node(frame).unwrap().width, 894.0);
    }
}

/// A phone shows a frame's content past its screen only as far as the frame's overflow lets it
/// scroll: with "No scrolling" it's clipped, like on every other device.
#[test]
fn a_phone_scrolls_only_what_the_frames_overflow_allows() {
    let on_phone = |overflow: &str| {
        let mut session = figcraft_engine::Session::new();
        let frame = id(&session.execute("node.create", &json!({"type": "frame", "width": 894, "height": 844})).unwrap());
        session.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 650, "y": 1050, "width": 80, "height": 80})).unwrap();
        session.execute("node.set", &json!({"id": frame, "props": {"overflow": overflow}})).unwrap();
        let mut ui = Ui::new(session);
        ui.run("proto.present", json!({"start": frame}));
        let mut presenter = ui.app.ui.present.take().unwrap();
        choose_device(&mut ui.app, &mut presenter, "iPhone 17");
        ui.app.ui.present = Some(presenter);
        ui.frame(vec![]);
        (ui, frame)
    };
    let start = pos2(720.0, 440.0);
    let drag = |ui: &mut Ui, to: Pos2| {
        ui.button(start, true);
        ui.frame(vec![egui::Event::PointerMoved(to)]);
        ui.button(to, false);
        ui.app.inspect()["presenter"].clone()
    };

    let (mut ui, frame) = on_phone("none");
    assert_eq!(ui.app.inspect()["presenter"]["scrollRange"], json!([0.0, 0.0]));
    assert_eq!(drag(&mut ui, start - vec2(100.0, 120.0))["scroll"], json!([0.0, 0.0]), "no scrolling stays clipped");
    assert_eq!(ui.app.session.doc().unwrap().node(frame).unwrap().width, 894.0);

    let (mut ui, frame) = on_phone("both");
    let range = &ui.app.inspect()["presenter"]["scrollRange"];
    assert!(range[0].as_f64().unwrap() > 0.0 && range[1].as_f64().unwrap() > 0.0, "{range}");
    let scroll = drag(&mut ui, start - vec2(100.0, 120.0))["scroll"].clone();
    assert!(scroll[0].as_f64().unwrap() > 0.0 && scroll[1].as_f64().unwrap() > 0.0, "{scroll}");
    assert_eq!(ui.app.session.doc().unwrap().node(frame).unwrap().width, 894.0);

    // The content keeps following a drag after the pointer leaves the screen, while the
    // device itself stays fixed on the stage.
    ui.frames(60, Vec::new);
    let area = Rect::from_min_max(pos2(0.0, 40.0), pos2(1440.0, 900.0));
    let screen_before = layout(ui.app.ui.present.as_mut().unwrap(), area, FULL).unwrap().screen;
    ui.button(start, true);
    ui.frame(vec![egui::Event::PointerMoved(pos2(300.0, 300.0))]);
    let during = ui.app.inspect()["presenter"].clone();
    assert!(during["scroll"][0].as_f64().unwrap() > 0.0, "{during}");
    assert_eq!(layout(ui.app.ui.present.as_mut().unwrap(), area, FULL).unwrap().screen, screen_before);
    ui.button(pos2(300.0, 300.0), false);
}

fn doc_with_two_frames() -> (Document, NodeId, NodeId) {
    let mut d = Document::new("t");
    let page = d.add_page("Page 1");
    let a = d.create(page, NodeKind::Frame, "A", 0.0, 0.0, 200.0, 400.0).unwrap();
    let b = d.create(page, NodeKind::Frame, "B", 300.0, 0.0, 200.0, 400.0).unwrap();
    (d, a, b)
}

#[test]
fn closed_overlays_animate_out_unless_instant() {
    let (_, a, b) = doc_with_two_frames();
    let mut p = Presenter::new(a);
    let ov = |transition, opened| OverlayState {
        id: b,
        position: OverlayPosition::Center,
        close_on_outside: true,
        background: None,
        anchor: None,
        offset: None,
        anchor_to: OverlayAnchor::Screen,
        opened,
        transition,
        dur: 0.3,
        easing: Easing::EaseOut,
    };
    p.overlays.push(ov(Transition::Dissolve, 0.0));
    assert!(p.close_overlay(10.0));
    assert!(p.overlays.is_empty());
    assert_eq!(p.closing.len(), 1);
    assert_eq!(p.closing[0].0, 10.0, "fully open: the reverse starts now");
    // Closed half way through opening: it reverses from there.
    p.overlays.push(ov(Transition::Dissolve, 20.0));
    p.close_overlay(20.15);
    assert!((p.closing[1].0 - 20.0).abs() < 1e-9);
    // Instant overlays just go.
    p.overlays.push(ov(Transition::Instant, 30.0));
    p.close_overlay(31.0);
    assert_eq!(p.closing.len(), 2);
    assert!(!p.close_overlay(32.0), "nothing left to close");
}

#[test]
fn matching_by_name_path() {
    let (mut d, a, b) = doc_with_two_frames();
    let ga = d.create(a, NodeKind::Group, "Card", 0.0, 0.0, 10.0, 10.0).unwrap();
    let ra = d.create(ga, NodeKind::Rectangle, "Box", 0.0, 0.0, 10.0, 10.0).unwrap();
    let ra2 = d.create(ga, NodeKind::Rectangle, "Box", 0.0, 0.0, 10.0, 10.0).unwrap();
    let only_a = d.create(a, NodeKind::Rectangle, "Gone", 0.0, 0.0, 10.0, 10.0).unwrap();
    let gb = d.create(b, NodeKind::Group, "Card", 0.0, 0.0, 10.0, 10.0).unwrap();
    let rb = d.create(gb, NodeKind::Rectangle, "Box", 0.0, 0.0, 10.0, 10.0).unwrap();
    let rb2 = d.create(gb, NodeKind::Rectangle, "Box", 0.0, 0.0, 10.0, 10.0).unwrap();
    // Same name, different parent: no match.
    let _other = d.create(b, NodeKind::Rectangle, "Box", 0.0, 0.0, 10.0, 10.0).unwrap();
    let m = match_layers(&d, a, &d, b);
    assert_eq!(m, vec![(ga, gb), (ra, rb), (ra2, rb2)]);
    assert!(!m.iter().any(|(f, _)| *f == only_a));
    assert_eq!(name_path(&d, a, ra).as_deref(), Some("Card\u{1f}Box"));
    assert_eq!(name_path(&d, b, ra), None);
}

#[test]
fn smart_interpolate_tweens_matched_and_fades_the_rest() {
    let (mut d, a, b) = doc_with_two_frames();
    let ra = d.create(a, NodeKind::Rectangle, "Box", 0.0, 0.0, 20.0, 20.0).unwrap();
    let rb = d.create(b, NodeKind::Rectangle, "Box", 100.0, 200.0, 60.0, 40.0).unwrap();
    {
        let n = d.get_mut(ra).unwrap();
        n.fills = vec![Paint::solid(Color::new(1.0, 0.0, 0.0, 1.0))];
        n.corners.radii = [0.0; 4];
        n.opacity = 1.0;
    }
    {
        let n = d.get_mut(rb).unwrap();
        n.fills = vec![Paint::solid(Color::new(0.0, 0.0, 1.0, 1.0))];
        n.corners.radii = [20.0; 4];
        n.opacity = 0.5;
        // Rotate 90° about its centre.
        let c = (130.0, 220.0);
        n.transform = Affine::translate(c) * Affine::rotate(std::f64::consts::FRAC_PI_2) * Affine::translate((-30.0, -20.0));
    }
    let only_b = d.create(b, NodeKind::Rectangle, "New", 0.0, 0.0, 5.0, 5.0);
    let only_a = d.create(a, NodeKind::Rectangle, "Old", 0.0, 0.0, 5.0, 5.0).unwrap();
    let mid = smart_interpolate(&d, a, &d, b, 0.5);
    let n = mid.node(rb).unwrap();
    assert!((n.width - 40.0).abs() < 1e-9 && (n.height - 30.0).abs() < 1e-9);
    assert!((n.opacity - 0.75).abs() < 1e-6);
    assert!((n.corners.radii[0] - 10.0).abs() < 1e-9);
    let c = n.fills[0].solid_color().unwrap();
    assert!((c.r - 0.5).abs() < 0.02 && (c.b - 0.5).abs() < 0.02, "{c:?}");
    // Centre halfway between (10, 10) and (130, 220) in frame space; rotated 45°.
    let ctr = mid.world_transform(b).inverse() * mid.world_transform(rb) * Point::new(n.width / 2.0, n.height / 2.0);
    assert!((ctr.x - 70.0).abs() < 1e-6 && (ctr.y - 115.0).abs() < 1e-6, "{ctr:?}");
    let [aa, bb, ..] = n.transform.as_coeffs();
    assert!((bb.atan2(aa) - std::f64::consts::FRAC_PI_4).abs() < 1e-6);
    if let Ok(ob) = only_b {
        assert!((mid.node(ob).unwrap().opacity - 0.5).abs() < 1e-6);
    }
    // The source-only layer is copied into the destination frame, half faded.
    let copies: Vec<_> = mid.node(b).unwrap().children.iter().filter_map(|c| mid.node(*c)).filter(|n| n.name == "Old").collect();
    assert_eq!(copies.len(), 1);
    assert!((copies[0].opacity - 0.5).abs() < 1e-6);
    assert_ne!(copies[0].id, only_a);
    // At the end it is exactly the destination.
    let end = smart_interpolate(&d, a, &d, b, 1.0);
    assert_eq!(end.node(rb), d.node(rb));
    assert_eq!(end.node(b).unwrap().children, d.node(b).unwrap().children);
    // At the start the matched layer sits where the source was.
    let start = smart_interpolate(&d, a, &d, b, 0.0);
    let s = start.world_bounds(rb).unwrap();
    let f = start.world_bounds(b).unwrap();
    assert!((s.x0 - f.x0).abs() < 1e-6 && (s.y0 - f.y0).abs() < 1e-6 && (s.width() - 20.0).abs() < 1e-6);
}

#[test]
fn scroll_offsets_fixed_and_sticky() {
    let (mut d, a, _) = doc_with_two_frames();
    d.get_mut(a).unwrap().overflow = Overflow::Vertical;
    let long = d.create(a, NodeKind::Rectangle, "Long", 0.0, 0.0, 200.0, 1000.0).unwrap();
    let fixed = d.create(a, NodeKind::Rectangle, "Bar", 0.0, 350.0, 200.0, 50.0).unwrap();
    let sticky = d.create(a, NodeKind::Rectangle, "Header", 0.0, 100.0, 200.0, 40.0).unwrap();
    d.get_mut(fixed).unwrap().scroll_position = ScrollPosition::Fixed;
    d.get_mut(sticky).unwrap().scroll_position = ScrollPosition::Sticky;
    assert_eq!(scroll_range(&d, a), (0.0, 600.0));
    d.get_mut(a).unwrap().overflow = Overflow::Horizontal;
    assert_eq!(scroll_range(&d, a), (0.0, 0.0));
    d.get_mut(a).unwrap().overflow = Overflow::Vertical;
    let mut s = HashMap::new();
    s.insert(a, (0.0, 50.0));
    let out = apply_scroll(&d, &s);
    let y = |doc: &Document, id| doc.world_bounds(id).unwrap().y0;
    assert_eq!(y(&out, long), -50.0);
    assert_eq!(y(&out, fixed), 350.0);
    assert_eq!(y(&out, sticky), 50.0);
    s.insert(a, (0.0, 300.0));
    let out = apply_scroll(&d, &s);
    assert_eq!(y(&out, long), -300.0);
    assert_eq!(y(&out, sticky), 0.0);
}

/// A page presented on an iPhone 16 (393×852): a tall screen A that scrolls vertically, with a
/// tab bar fixed to its bottom, a nested scrolling list and a layer at its end; screen B.
fn device_doc() -> (Document, NodeId, NodeId, NodeId, NodeId, NodeId) {
    let mut d = Document::new("t");
    let page = d.add_page("Page 1");
    if let NodeKind::Page { prototype, .. } = &mut d.get_mut(page).unwrap().kind {
        prototype.device = "iPhone 16".into();
    }
    let a = d.create(page, NodeKind::Frame, "A", 0.0, 0.0, 393.0, 2000.0).unwrap();
    let b = d.create(page, NodeKind::Frame, "B", 500.0, 0.0, 393.0, 1500.0).unwrap();
    for f in [a, b] {
        d.get_mut(f).unwrap().overflow = Overflow::Vertical;
    }
    let bar = d.create(a, NodeKind::Rectangle, "Tab bar", 0.0, 1940.0, 393.0, 60.0).unwrap();
    let n = d.get_mut(bar).unwrap();
    n.scroll_position = ScrollPosition::Fixed;
    n.constraints.vertical = VConstraint::Bottom;
    let list = d.create(a, NodeKind::Frame, "List", 0.0, 1200.0, 393.0, 300.0).unwrap();
    d.get_mut(list).unwrap().overflow = Overflow::Vertical;
    let item = d.create(list, NodeKind::Rectangle, "Item", 0.0, 700.0, 393.0, 100.0).unwrap();
    (d, a, b, bar, list, item)
}

fn player_on(d: Document, start: NodeId) -> Presenter {
    let mut p = Presenter::new(start);
    p.sync(&Arc::new(d), 0.0);
    p
}

#[test]
fn device_screen_clips_the_frame_and_it_scrolls_through_its_height() {
    let (mut d, a, _, bar, list, _) = device_doc();
    assert_eq!(viewport(&d, a), Some((393.0, 852.0)));
    // On the device the whole frame scrolls; at its own size nothing overflows it.
    assert_eq!(scroll_range_in(&d, a, viewport(&d, a)), (0.0, 1148.0));
    assert_eq!(scroll_range(&d, a), (0.0, 0.0));
    // Nested frames scroll within themselves.
    assert_eq!(scroll_range(&d, list), (0.0, 500.0));
    // The display copy is sized to the screen; the fixed tab bar moves to the screen's bottom.
    let mut p = player_on(d.clone(), a);
    let disp = p.display().unwrap();
    assert_eq!((disp.node(a).unwrap().width, disp.node(a).unwrap().height), (393.0, 852.0));
    assert_eq!(disp.world_bounds(bar).unwrap().y0, 792.0);
    // Scrolled, it stays there while the content moves.
    p.scroll_to(0.0, 400.0);
    let disp = p.display().unwrap();
    assert_eq!(disp.world_bounds(bar).unwrap().y0, 792.0);
    assert_eq!(disp.world_bounds(list).unwrap().y0, 800.0);
    p.scroll_to(0.0, 99_999.0);
    assert_eq!(p.scroll[&a], (0.0, 1148.0), "clamped to the range");
    // A top-level frame taller than the screen scrolls without an overflow setting (its own
    // range still clips nested content); without a device the frame shows whole.
    d.get_mut(a).unwrap().overflow = Overflow::None;
    assert_eq!(scroll_range_in(&d, a, viewport(&d, a)), (0.0, 1148.0));
    assert_eq!(scroll_range(&d, a), (0.0, 0.0));
    if let Some(pg) = d.page_of(a)
        && let NodeKind::Page { prototype, .. } = &mut d.get_mut(pg).unwrap().kind
    {
        prototype.device = "None".into();
    }
    assert_eq!(viewport(&d, a), None);
    // A frame wider than the screen scrolls sideways when it scrolls both ways.
    let (mut d, a, ..) = device_doc();
    let n = d.get_mut(a).unwrap();
    n.width = 800.0;
    n.overflow = Overflow::Both;
    assert_eq!(scroll_range_in(&d, a, viewport(&d, a)), (407.0, 1148.0));
}

#[test]
fn scroll_to_moves_every_scrolling_frame_around_the_layer() {
    let (d, a, _, _, list, item) = device_doc();
    let mut p = player_on(d.clone(), a);
    assert!(p.perform(&Action::ScrollTo { dest: item, offset: [0.0, 0.0] }, item, Transition::Instant, 0.0, Easing::Linear, None, 1.0));
    // The list brings the item to its top (as far as it scrolls), the screen brings the list.
    assert_eq!(p.scroll[&list], (0.0, 500.0));
    assert_eq!(p.scroll[&a], (0.0, 1148.0));
    // Animated, it gets there over the duration.
    let mut p = player_on(d, a);
    assert!(p.perform(&Action::ScrollTo { dest: list, offset: [0.0, 0.0] }, list, Transition::Dissolve, 0.3, Easing::Linear, None, 1.0));
    let anim = p.scroll_anim.as_ref().unwrap();
    assert_eq!(anim.frames, vec![(a, (0.0, 0.0), (0.0, 1148.0))]);
}

#[test]
fn navigating_resets_scroll_unless_it_preserves_it() {
    let (d, a, b, ..) = device_doc();
    let mut p = player_on(d, a);
    p.scroll_to(0.0, 600.0);
    assert!(p.perform(&Action::Navigate { dest: b, preserve_scroll: false }, a, Transition::Instant, 0.0, Easing::Linear, None, 1.0));
    assert_eq!(p.scroll.get(&b), None, "starts at the top");
    p.restart(a, 2.0);
    p.scroll_to(0.0, 1000.0);
    assert!(p.perform(&Action::Navigate { dest: b, preserve_scroll: true }, a, Transition::Instant, 0.0, Easing::Linear, None, 3.0));
    assert_eq!(p.scroll[&b], (0.0, 648.0), "kept, as far as B scrolls");
    // Back starts at the top again.
    assert!(p.perform(&Action::Back, b, Transition::Instant, 0.0, Easing::Linear, None, 4.0));
    assert_eq!((p.current, p.scroll.get(&a)), (a, None));
}

#[test]
fn sync_follows_edits_and_keeps_the_screen() {
    let (mut d, a, b, _, list, _) = device_doc();
    let mut p = player_on(d.clone(), a);
    p.go(b, Transition::Instant, 0.0, Easing::Linear, 1.0, true, false);
    p.scroll_to(0.0, 600.0);
    // The same document again changes nothing.
    let same = Arc::new(d.clone());
    p.sync(&same, 2.0);
    let rev = p.rev;
    p.sync(&same, 2.0);
    assert_eq!(p.rev, rev);
    // An edit is copied; the screen and its scroll stay (clamped to the new range).
    d.get_mut(b).unwrap().height = 1000.0;
    d.get_mut(b).unwrap().name = "B2".into();
    p.sync(&Arc::new(d.clone()), 3.0);
    assert_eq!(p.current, b);
    assert_eq!(p.inspect()["name"], "B2");
    assert_eq!(p.scroll[&b], (0.0, 148.0));
    assert_eq!(p.history.len(), 1);
    // The screen deleted: back to the start.
    d.remove(b).unwrap();
    p.sync(&Arc::new(d.clone()), 4.0);
    assert_eq!(p.current, a);
    assert!(p.history.is_empty() && p.scroll.is_empty());
    // Junk scroll offsets never panic and stay in range.
    p.scroll.insert(list, (f64::NAN, f64::INFINITY));
    p.sync(&Arc::new(d), 5.0);
    assert_eq!(p.scroll[&list], (0.0, 0.0));
}

#[test]
fn transitions_move_the_right_way() {
    let left = transition_frames(Transition::MoveIn { direction: Direction::Left }, 0.0);
    assert_eq!(left.to_off, (1.0, 0.0));
    assert_eq!(transition_frames(Transition::MoveIn { direction: Direction::Left }, 1.0).to_off, (0.0, 0.0));
    let push = transition_frames(Transition::Push { direction: Direction::Top }, 0.5);
    assert_eq!(push.from_off, (0.0, -0.5));
    assert_eq!(push.to_off, (0.0, 0.5));
    let out = transition_frames(Transition::MoveOut { direction: Direction::Right }, 0.25);
    assert!(out.from_on_top);
    assert_eq!(out.from_off, (0.25, 0.0));
    assert_eq!(transition_frames(Transition::Dissolve, 0.3).to_alpha, 0.3);
    assert_eq!(transition_frames(Transition::Instant, 0.0).from_alpha, 0.0);
    let r = Transition::SlideIn { direction: Direction::Bottom }.reversed();
    assert_eq!(r, Transition::SlideOut { direction: Direction::Top });
}

#[test]
fn overlay_positions() {
    let base = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 800.0));
    let size = vec2(200.0, 100.0);
    assert_eq!(overlay_rect(OverlayPosition::Center, base, size, None, None).min, pos2(100.0, 350.0));
    assert_eq!(overlay_rect(OverlayPosition::BottomCenter, base, size, None, None).min, pos2(100.0, 700.0));
    assert_eq!(overlay_rect(OverlayPosition::TopRight, base, size, None, None).min, pos2(200.0, 0.0));
    let anchor = Rect::from_min_size(pos2(30.0, 40.0), vec2(50.0, 20.0));
    assert_eq!(overlay_rect(OverlayPosition::Manual, base, size, Some(anchor), None).min, pos2(30.0, 60.0));
}

/// Smart animate renders a temporary document per animation frame; keep that cheap.
#[test]
fn smart_animate_frame_cost() {
    let (mut d, a, b) = doc_with_two_frames();
    for (f, dx) in [(a, 0.0), (b, 40.0)] {
        for i in 0..40 {
            let r = d.create(f, NodeKind::Rectangle, &format!("Row {i}"), dx + 10.0, 10.0 + f64::from(i) * 9.0, 120.0, 8.0).unwrap();
            d.get_mut(r).unwrap().corners.radii = [4.0; 4];
        }
    }
    let t0 = std::time::Instant::now();
    let n = 10;
    for k in 0..n {
        let tmp = smart_interpolate(&d, a, &d, b, f64::from(k) / f64::from(n));
        assert!(figcraft_render::render_node(&tmp, b, 2.0).is_some());
    }
    let per = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
    eprintln!("smart animate: {per:.2} ms per frame (80 layers, 400x800 px)");
}

#[test]
fn tall_frame_detail_plan_renders_the_view_at_device_scale() {
    use figcraft_geom::Rect as PageRect;
    let bounds = PageRect::new(0.0, 0.0, 1440.0, 9701.0);
    let visible = PageRect::new(0.0, 0.0, 1440.0, 860.0);
    let side = 16382.0;
    assert!(actions::texture_scale_for(bounds, 2.0, side) < 1.1, "the whole frame is capped below device scale");
    let r = actions::detail_plan(bounds, visible, 2.0, side).expect("a capped frame gets a detail");
    assert!(r.x0 <= visible.x0 && r.y0 <= visible.y0 && r.x1 >= visible.x1 && r.y1 >= visible.y1, "covers the view");
    assert!(r.x0 >= bounds.x0 && r.y0 >= bounds.y0 && r.x1 <= bounds.x1 && r.y1 <= bounds.y1, "inside the frame");
    assert!(r.width() * 2.0 <= side && r.height() * 2.0 <= side);
    assert!(r.width() * r.height() * 4.0 <= 16_777_216.0);
    let small = PageRect::new(0.0, 0.0, 1440.0, 900.0);
    assert!(actions::detail_plan(small, PageRect::new(0.0, 0.0, 1440.0, 860.0), 2.0, side).is_none());
}

#[test]
fn presenting_a_tall_frame_on_a_hidpi_display_draws_the_view_at_device_scale() {
    let mut session = figcraft_engine::Session::new();
    let frame = id(&session.execute("node.create", &json!({"type": "frame", "width": 1440, "height": 9701})).unwrap());
    session.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 100, "y": 100, "width": 300, "height": 200})).unwrap();
    let mut ui = Ui::new(session);
    ui.hidpi = Some((2.0, 16_384));
    ui.run("proto.present", json!({"start": frame}));
    ui.app.ui.present.as_mut().unwrap().view.scale = PresentScale::FitWidth;
    ui.frames(2, Vec::new);

    let textures = ui.ctx.tex_manager();
    let textures = textures.read();
    let present: Vec<_> = textures.allocated().filter(|(_, m)| m.name.starts_with("present-")).map(|(_, m)| m.size).collect();
    assert!(!present.is_empty());
    assert!(present.iter().any(|s| s[0] >= 2878), "some texture shows the view at 2 px a unit: {present:?}");
    for s in &present {
        // The scale caps the area; each side then rounds up to a whole pixel.
        assert!(s[0] * s[1] <= 16_777_216 + s[0] + s[1] && s[0] <= 16_384 && s[1] <= 16_384, "{s:?}");
    }
}

/// A tall frame on a 2x display, presented, and the page area its detail texture shows.
fn tall_hidpi(side: usize) -> Ui {
    let mut session = figcraft_engine::Session::new();
    let frame = id(&session.execute("node.create", &json!({"type": "frame", "width": 1440, "height": 9701})).unwrap());
    session.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 100, "y": 100, "width": 300, "height": 200})).unwrap();
    let mut ui = Ui::new(session);
    ui.hidpi = Some((2.0, side));
    ui.run("proto.present", json!({"start": frame}));
    ui.app.ui.present.as_mut().unwrap().view.scale = PresentScale::FitWidth;
    ui.frames(2, Vec::new);
    ui
}

fn detail_bounds(ui: &Ui) -> Option<figcraft_geom::Rect> {
    ui.app.ui.present.as_ref().and_then(|p| p.detail.as_ref().map(|(_, d)| d.bounds))
}

#[test]
fn the_detail_is_kept_while_nothing_changes_and_redrawn_when_the_frame_does() {
    let mut ui = tall_hidpi(16_384);
    let tex_id = |ui: &Ui| ui.app.ui.present.as_ref().and_then(|p| p.detail.as_ref().map(|(_, d)| d.tex.id()));
    let first = tex_id(&ui).expect("a detail is drawn");
    let bounds = detail_bounds(&ui).unwrap();
    assert!(
        bounds.x0 == 0.0 && bounds.y0 == 0.0 && bounds.x1 == 1440.0 && bounds.y1 > 860.0 && bounds.y1 < 9701.0,
        "the view and a margin: {bounds:?}"
    );
    ui.frames(5, Vec::new);
    assert_eq!(tex_id(&ui), Some(first), "the same view makes no new render");
    let rect = ui.app.session.doc().unwrap().node(ui.app.session.doc().unwrap().first_page().unwrap()).unwrap().children[0];
    let child = ui.app.session.doc().unwrap().node(rect).unwrap().children[0];
    ui.run("node.set", json!({"id": child, "props": {"x": 120}}));
    ui.frames(3, Vec::new);
    // A small edit redraws its own area into the same texture.
    let shows = ui.app.ui.present.as_ref().and_then(|p| p.detail.as_ref().and_then(|(_, d)| d.src.world_bounds(child)));
    assert_eq!(shows, ui.app.session.doc().unwrap().world_bounds(child), "the detail shows the edit");
}

/// A change to a small part of a frame redraws only that part, into the frame's texture: the
/// pixels it renders are the ones a render of the whole frame has there.
#[test]
fn a_patched_area_lines_up_with_the_whole_frames_pixels() {
    let mut s = figcraft_engine::Session::new();
    let frame = id(&s.execute("node.create", &json!({"type": "frame", "width": 1440, "height": 3000, "props": {"fill": "#FFFFFF"}})).unwrap());
    let button = id(&s
        .execute(
            "node.create",
            &json!({"type": "ellipse", "parent": frame, "x": 101.3, "y": 207.7, "width": 90.5, "height": 41.2, "props": {"fill": "#3366FF"}}),
        )
        .unwrap());
    let from = s.doc().unwrap().clone();
    s.execute("node.set", &json!({"id": button, "props": {"fill": "#FF3300", "x": 113.9}})).unwrap();
    let to = s.doc().unwrap().clone();
    let draw::Change::Area(area) = draw::change(&from, &to, frame) else { panic!("a small change") };
    let bounds = figcraft_render::export_bounds(&to, frame).unwrap();
    let scale = 0.731;
    let whole = figcraft_render::render_node(&to, frame, scale).unwrap();
    let size = [whole.width() as usize, whole.height() as usize];
    let (pos, snapped) = actions::snap(area, bounds, scale, size).unwrap();
    let part = figcraft_render::render_area_at(&to, &[frame], snapped, scale, 0.0).unwrap();
    let (w, h) = (((snapped.x1 - snapped.x0) * scale).round() as usize, ((snapped.y1 - snapped.y0) * scale).round() as usize);
    let mut worst = 0u8;
    for y in 0..h {
        for x in 0..w {
            let a = part.pixel(x as u32, y as u32).unwrap();
            let b = whole.pixel((pos[0] + x) as u32, (pos[1] + y) as u32).unwrap();
            for (p, q) in [(a.red(), b.red()), (a.green(), b.green()), (a.blue(), b.blue()), (a.alpha(), b.alpha())] {
                worst = worst.max(p.abs_diff(q));
            }
        }
    }
    assert!(worst <= 2, "the patch differs from the whole render by {worst}");
}

#[test]
fn a_view_a_rounding_error_past_the_frame_keeps_its_detail() {
    let mut ui = tall_hidpi(16_384);
    let ctx = ui.ctx.clone();
    let doc = ui.app.session.doc().unwrap().clone();
    let now = ui.time;
    let p = ui.app.ui.present.as_mut().unwrap();
    let id = p.current;
    let whole = figcraft_geom::Rect::new(0.0, 0.0, 1440.0, 9701.0);
    // The screen-to-page round trip can put the view a hair outside the frame.
    let view = figcraft_geom::Rect::new(-1e-9, 0.0, 1440.0 + 1e-9, 860.0);
    let first = p.detail_texture(&ctx, &doc, id, 2.0, whole, view, false, now).expect("a detail").tex.id();
    let again = p.detail_texture(&ctx, &doc, id, 2.0, whole, view, false, now).expect("a detail").tex.id();
    assert_eq!(again, first, "the same view reuses its detail instead of rendering a new one");
}

/// While the view moves, the detail is drawn only while it covers the whole view: past its edge
/// the capped whole-frame texture shows alone, so no sharp/soft boundary crosses the view, and
/// once the view settles a detail for it is rendered.
#[test]
fn a_moving_view_past_its_detail_shows_the_capped_frame_alone_until_it_settles() {
    use figcraft_geom::Rect as R;
    let mut ui = tall_hidpi(16_384);
    let ctx = ui.ctx.clone();
    let doc = ui.app.session.doc().unwrap().clone();
    let now = ui.time;
    let p = ui.app.ui.present.as_mut().unwrap();
    let id = p.current;
    let whole = R::new(0.0, 0.0, 1440.0, 9701.0);
    let covers = |b: R, v: R| b.x0 <= v.x0 && b.y0 <= v.y0 && b.x1 >= v.x1 && b.y1 >= v.y1;
    let first = p.detail_texture(&ctx, &doc, id, 2.0, whole, R::new(0.0, 0.0, 1440.0, 860.0), false, now).expect("a detail");
    // Moving within the detail's margin: it is reused.
    let shift = (first.bounds.y1 - 860.0) / 2.0;
    assert!(shift > 0.0, "{:?}", first.bounds);
    let inside = R::new(0.0, shift, 1440.0, 860.0 + shift);
    let moved = p.detail_texture(&ctx, &doc, id, 2.0, whole, inside, true, now).expect("still covered");
    assert_eq!(moved.tex.id(), first.tex.id());
    // Moving past its edge: no detail, the capped texture shows alone.
    let past = R::new(0.0, first.bounds.y1 - 430.0, 1440.0, first.bounds.y1 + 430.0);
    assert!(!covers(first.bounds, past));
    assert!(p.detail_texture(&ctx, &doc, id, 2.0, whole, past, true, now).is_none(), "the old detail is not drawn over part of the view");
    // Settled there: a new detail for that view.
    let settled = p.detail_texture(&ctx, &doc, id, 2.0, whole, past, false, now).expect("a new detail");
    assert_ne!(settled.tex.id(), first.tex.id());
    assert!(covers(settled.bounds, past), "{:?} covers {past:?}", settled.bounds);
}

#[test]
fn a_still_view_keeps_its_detail_at_fractional_scales() {
    // Frame widths that give fractional fit-width scales: the view's page rect then comes back
    // from the screen with rounding, a hair past the frame's edge.
    let mut with_detail = 0;
    for w in [1001.3, 1111.1, 1234.5, 1337.7, 1440.9, 1555.5, 1666.6, 1777.7, 1888.8, 1999.9, 2345.6] {
        let mut session = figcraft_engine::Session::new();
        let frame = id(&session.execute("node.create", &json!({"type": "frame", "width": w, "height": 9701})).unwrap());
        session.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 100, "y": 100, "width": 300, "height": 200})).unwrap();
        let mut ui = Ui::new(session);
        ui.hidpi = Some((2.0, 16_384));
        ui.run("proto.present", json!({"start": frame}));
        ui.app.ui.present.as_mut().unwrap().view.scale = PresentScale::FitWidth;
        ui.frames(2, Vec::new);
        let tex_id = |ui: &Ui| ui.app.ui.present.as_ref().and_then(|p| p.detail.as_ref().map(|(_, d)| d.tex.id()));
        let Some(first) = tex_id(&ui) else { continue };
        with_detail += 1;
        ui.frames(4, Vec::new);
        assert_eq!(tex_id(&ui), Some(first), "width {w}: a still view keeps its detail");
    }
    assert!(with_detail >= 3, "most of these widths need a detail texture: {with_detail}");
}

#[test]
fn detail_plan_edge_cases() {
    use figcraft_geom::Rect as R;
    let bounds = R::new(0.0, 0.0, 1440.0, 9701.0);
    let side = 16382.0;
    // Nothing in view, an empty or invalid view, a bad scale: no detail.
    for v in [R::new(0.0, 10_000.0, 1440.0, 11_000.0), R::new(0.0, 100.0, 0.0, 100.0)] {
        assert!(actions::detail_plan(bounds, v, 2.0, side).is_none(), "{v:?}");
    }
    for px in [0.0, -1.0, f64::NAN] {
        assert!(actions::detail_plan(bounds, R::new(0.0, 0.0, 1440.0, 860.0), px, side).is_none(), "{px}");
    }
    // Partly outside: the part inside.
    let r = actions::detail_plan(bounds, R::new(0.0, -500.0, 1440.0, 360.0), 2.0, side).unwrap();
    assert!(r.y0 == 0.0 && r.y1 >= 360.0, "{r:?}");
    // A view whose quarter margin passes the pixel cap gets a smaller margin that fits.
    let r = actions::detail_plan(bounds, R::new(0.0, 3000.0, 1440.0, 5000.0), 2.0, side).unwrap();
    assert!(r.height() > 2000.0 && r.height() < 3000.0 && r.width() * r.height() * 4.0 <= 16_777_216.0, "{r:?}");
    // A view past the caps by itself is returned as it is.
    let tall = R::new(0.0, 1000.0, 1440.0, 5000.0);
    assert_eq!(actions::detail_plan(bounds, tall, 2.0, side), Some(tall));
    // A small texture limit: the view alone is over it, so it is the view.
    let view = R::new(0.0, 0.0, 1440.0, 860.0);
    assert_eq!(actions::detail_plan(bounds, view, 2.0, 2048.0), Some(view));
}

#[test]
fn the_detail_replaces_the_whole_frame_texture_instead_of_drawing_over_it() {
    // A frame with no fill holding a 50% rectangle: both textures start from a transparent pixmap,
    // so drawn over each other the rectangle would count twice (75%, not 50%).
    let mut session = figcraft_engine::Session::new();
    let frame = id(&session.execute("node.create", &json!({"type": "frame", "width": 1440, "height": 9701, "props": {"fills": []}})).unwrap());
    let r =
        id(&session.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 0, "y": 0, "width": 1440, "height": 9701})).unwrap());
    session.execute("node.set", &json!({"id": r, "props": {"fill": "#ff0000", "opacity": 0.5}})).unwrap();
    let mut ui = Ui::new(session);
    ui.hidpi = Some((2.0, 16_384));
    ui.run("proto.present", json!({"start": frame}));
    ui.app.ui.present.as_mut().unwrap().view.scale = PresentScale::FitWidth;
    ui.frames(2, Vec::new);

    // The pixel's alpha is the rectangle's 0.5 in the whole-frame render and in the detail render.
    let doc = ui.app.session.doc().unwrap();
    let alpha = |pix: &figcraft_render::Pixmap| pix.data()[3];
    let whole = figcraft_render::render_node_at(doc, frame, 0.5, 0.0).unwrap();
    let detail = figcraft_render::render_area_at(doc, &[frame], figcraft_geom::Rect::new(0.0, 0.0, 100.0, 100.0), 2.0, 0.0).unwrap();
    assert!((i32::from(alpha(&whole)) - 128).abs() <= 1 && (i32::from(alpha(&detail)) - 128).abs() <= 1);

    // On screen, no whole-frame texture is drawn under the detail: one texture covers its centre.
    let out = ui.frame_output(Vec::new());
    let prims = ui.ctx.tessellate(out.shapes, 2.0);
    let names: std::collections::HashMap<egui::TextureId, String> =
        ui.ctx.tex_manager().read().allocated().map(|(id, m)| (*id, m.name.clone())).collect();
    let mut present: Vec<(String, egui::Rect, egui::Rect)> = Vec::new();
    for prim in &prims {
        if let egui::epaint::Primitive::Mesh(m) = &prim.primitive
            && let Some(n) = names.get(&m.texture_id).filter(|n| n.starts_with("present-"))
        {
            let bbox = m.vertices.iter().fold(egui::Rect::NOTHING, |r, v| r.union(egui::Rect::from_min_max(v.pos, v.pos)));
            present.push((n.clone(), bbox, prim.clip_rect));
        }
    }
    let (_, dbox, dclip) = present.iter().find(|(n, ..)| n.starts_with("present-detail-")).expect("the detail is drawn");
    let centre = dbox.intersect(*dclip).center();
    let covering: Vec<_> = present.iter().filter(|(_, b, c)| b.contains(centre) && c.contains(centre)).map(|(n, ..)| n.as_str()).collect();
    assert_eq!(covering.len(), 1, "only the detail covers the view's centre:: {covering:?}");
}

#[test]
fn base_parts_leave_the_hole_out() {
    use egui::{Rect, pos2};
    let clip = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
    assert_eq!(draw::base_parts(clip, None), vec![clip]);
    let hole = Rect::from_min_max(pos2(10.0, 20.0), pos2(60.0, 70.0));
    let parts = draw::base_parts(clip, Some(hole));
    assert_eq!(parts.len(), 4);
    let area: f32 = parts.iter().map(|r| r.width() * r.height()).sum();
    assert_eq!(area, 100.0 * 100.0 - 50.0 * 50.0);
    assert!(parts.iter().all(|r| !r.intersects(hole.shrink(0.01))));
    assert!(draw::base_parts(clip, Some(clip)).is_empty());
}

/// The preview pane's 24 pt bar buttons paint their glyphs at 16 pt (#2238).
#[test]
fn pane_bar_buttons_paint_16pt() {
    use super::layout::Chrome;
    use super::player::player;
    use crate::header_icon_size_tests::{painted_rects, paints_icon_at_button_size};
    use crate::icons::Icon;
    let (d, a, ..) = device_doc();
    let mut p = player_on(d, a);
    let pane = Chrome { pane: true, bar_h: 32.0, pad: 12.0, round: 8, keys: false };
    let painted = painted_rects(None, |ui| {
        let _ = player(&mut p, ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 500.0)), 0.0, pane);
    });
    for icon in [Icon::Close, Icon::Export, Icon::Play, Icon::Reset] {
        assert!(paints_icon_at_button_size(&painted, icon), "{icon:?} is not 16 pt");
    }
}

#[test]
fn without_a_device_fixed_and_sticky_layers_keep_to_the_window_to_the_end_of_the_page() {
    // Fixed (#2430): without a device, a frame taller than the window scrolled its content, then
    // panned whole through the window, taking a fixed header and a sticky bar off its top.
    let mut session = figcraft_engine::Session::new();
    let frame =
        id(&session.execute("node.create", &json!({"type": "frame", "width": 1440, "height": 1200, "props": {"overflow": "vertical"}})).unwrap());
    let mut layer = |y: f64, height: f64, position: &str| {
        let r = id(&session
            .execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 0, "y": y, "width": 1440, "height": height}))
            .unwrap());
        session.execute("node.set", &json!({"id": r, "props": {"scrollPosition": position}})).unwrap();
        r
    };
    let page = layer(0.0, 4000.0, "scrolls");
    let header = layer(0.0, 80.0, "fixed");
    let sticky = layer(300.0, 40.0, "sticky");
    let mut ui = Ui::new(session);
    ui.run("proto.present", json!({"start": frame}));
    ui.app.ui.present.as_mut().unwrap().view.scale = PresentScale::FitWidth;
    ui.frames(2, Vec::new);
    let wheel = || {
        vec![
            egui::Event::PointerMoved(pos2(720.0, 500.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Unknown,
                delta: vec2(0.0, -1000.0),
                phase: egui::TouchPhase::Move,
                modifiers: Default::default(),
            },
        ]
    };
    ui.frames(20, wheel);
    ui.frames(60, Vec::new);
    // The full-window player's area, under its bar.
    let area = Rect::from_min_max(pos2(0.0, 40.0), pos2(1440.0, 900.0));
    let l = layout(ui.app.ui.present.as_mut().unwrap(), area, FULL).unwrap();
    let on_screen = |id| l.place.rect(l.disp.world_bounds(id).unwrap());
    assert!(on_screen(page).min.y < area.min.y - 3000.0, "scrolled to the end of the page: {:?}", on_screen(page));
    assert!((on_screen(header).min.y - area.min.y).abs() < 1.0, "the fixed header stays at the window's top: {:?}", on_screen(header));
    assert!((on_screen(sticky).min.y - area.min.y).abs() < 1.0, "the sticky bar holds at the window's top: {:?}", on_screen(sticky));
}

/// A Smart Animate inside a tall frame renders only the area it changes (#ticker lag), never more
/// than it needs and never past the frame; a change to the frame itself, or to most of it, draws
/// the whole frame.
#[test]
fn a_change_inside_a_frame_touches_only_its_own_area() {
    let mut s = figcraft_engine::Session::new();
    let frame = id(&s.execute("node.create", &json!({"type": "frame", "width": 1440, "height": 7000})).unwrap());
    let strip =
        id(&s.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 0, "y": 3000, "width": 1440, "height": 60})).unwrap());
    let card =
        id(&s.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 100, "y": 200, "width": 300, "height": 200})).unwrap());
    let from = s.doc().unwrap().clone();
    s.execute("node.set", &json!({"id": strip, "props": {"x": -400, "fill": "#FF0000"}})).unwrap();
    let to = s.doc().unwrap().clone();

    let area = draw::changed_area(&from, &to, frame).expect("a strip is a small part of the page");
    let whole = to.world_render_bounds(frame).unwrap();
    let (before, after) = (from.world_render_bounds(strip).unwrap(), to.world_render_bounds(strip).unwrap());
    let inside = |r: figcraft_geom::Rect, a: figcraft_geom::Rect| a.x0 <= r.x0 && a.y0 <= r.y0 && a.x1 >= r.x1 && a.y1 >= r.y1;
    assert!(inside(before.intersect(whole), area) && inside(after.intersect(whole), area), "covers where it was and where it is");
    assert!(inside(area, whole), "never past the frame");
    assert!(area.intersect(to.world_render_bounds(card).unwrap()).area() == 0.0, "leaves the unchanged card out");
    assert!(area.area() < whole.area() / 10.0);

    assert_eq!(draw::changed_area(&to, &to, frame), None, "nothing changed");
    s.execute("node.set", &json!({"id": frame, "props": {"fill": "#00FF00"}})).unwrap();
    assert_eq!(draw::changed_area(&to, s.doc().unwrap(), frame), None, "the frame itself changed");
    let mut big = to.clone();
    let card_node = big.get_mut(card).unwrap();
    (card_node.width, card_node.height) = (1440.0, 6000.0);
    // Most of the frame is still an area: a transition renders the part of it on screen.
    let most = draw::changed_area(&to, &big, frame).expect("most of the frame is an area too");
    assert!(inside(big.world_render_bounds(card).unwrap().intersect(whole), most), "covers the grown card");
}

/// A Smart Animate whose changes are spread over a tall page (one near its top, one near its
/// bottom) renders only what is on screen each display frame, not the whole page: on a
/// 12,000 px page with a 10 s animation that was a second a display frame.
#[test]
fn a_transition_spread_over_a_tall_page_renders_only_what_is_on_screen() {
    let mut s = figcraft_engine::Session::new();
    let frame = id(&s.execute("node.create", &json!({"type": "frame", "width": 1440, "height": 7000})).unwrap());
    let top = id(&s.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 0, "y": 100, "width": 300, "height": 60})).unwrap());
    let bottom =
        id(&s.execute("node.create", &json!({"type": "rectangle", "parent": frame, "x": 0, "y": 6800, "width": 300, "height": 60})).unwrap());
    let mut ui = Ui::new(s);
    ui.run("proto.present", json!({"start": frame}));
    ui.frames(2, Vec::new);
    let from = ui.app.session.doc().unwrap().clone();
    for r in [top, bottom] {
        ui.run("node.set", json!({"id": r, "props": {"x": 600}}));
    }
    ui.frames(2, Vec::new);
    let start = ui.time;
    let p = ui.app.ui.present.as_mut().unwrap();
    p.anim = Some(Anim {
        from_doc: from,
        from_frame: frame,
        from_tex: None,
        transition: Transition::SmartAnimate,
        start,
        dur: 10.0,
        easing: figcraft_doc::proto::Easing::Linear,
        follow: None,
        region: None,
    });
    ui.frames(2, Vec::new);
    let p = ui.app.ui.present.as_ref().unwrap();
    assert!(p.anim.is_some(), "still playing");
    let drawn = p.anim_tex.as_ref().expect("the transition drew").size();
    // The window is 900 points tall at one pixel a point; the page is 7,000.
    assert!(drawn[1] <= 900, "rendered {drawn:?}: no taller than the window");
}

/// At 100% without a device, a page taller than the window pans to the window's edges: scrolled to
/// its end it meets the window's bottom, with no band of padding under it.
#[test]
fn a_page_taller_than_the_window_pans_to_the_window_edges() {
    use super::layout::{FULL, layout};
    let mut d = Document::new("t");
    let page = d.add_page("Page 1");
    let a = d.create(page, NodeKind::Frame, "Long", 0.0, 0.0, 800.0, 4000.0).unwrap();
    let mut p = player_on(d, a);
    p.view.scale = PresentScale::Actual;
    let area = Rect::from_min_max(pos2(0.0, 40.0), pos2(1440.0, 900.0));
    let l = layout(&mut p, area, FULL).unwrap();
    assert!((l.screen.min.y - area.min.y).abs() < 1.0, "at the start the page meets the window's top: {:?}", l.screen);
    assert!(l.screen.min.x > area.min.x + FULL.pad, "a page narrower than the window keeps its sides centred");
    p.pan = Some((0.0, f64::MAX));
    let l = layout(&mut p, area, FULL).unwrap();
    assert!((l.screen.max.y - area.max.y).abs() < 1.0, "at the end the page meets the window's bottom: {:?}", l.screen);
}

/// A frame with a Motion timeline plays it when presented: its layers move on the player's clock
/// from when the frame arrived, a timeline that doesn't repeat stops at its end, one that repeats
/// starts again, and each visit plays it from the start.
#[test]
fn a_presented_frame_plays_its_motion_timeline() {
    use figcraft_doc::motion::{Key, Prop, Timeline, Track, Value as Val};
    let mut d = Document::new("t");
    let page = d.add_page("Page 1");
    let a = d.create(page, NodeKind::Frame, "A", 0.0, 0.0, 400.0, 400.0).unwrap();
    let ball = d.create(a, NodeKind::Rectangle, "Ball", 0.0, 100.0, 40.0, 40.0).unwrap();
    let key = |time, x| Key { time, value: Val::Number(x), easing: Easing::Linear };
    d.get_mut(ball).unwrap().motion = vec![Track { prop: Prop::X, keys: vec![key(0.0, 0.0), key(2.0, 200.0)] }];
    d.get_mut(a).unwrap().timeline = Some(Timeline { duration: 2.0, repeat: false });
    let x = |p: &mut Presenter| p.display().unwrap().world_bounds(ball).unwrap().x0;

    let mut p = player_on(d.clone(), a);
    assert_eq!(x(&mut p), 0.0, "it arrives at the start");
    assert!(p.step_motion(1.0), "still playing");
    assert!((x(&mut p) - 100.0).abs() < 1e-6, "halfway at 1 s: {}", x(&mut p));
    assert!(!p.step_motion(5.0), "done: nothing more to draw");
    assert!((x(&mut p) - 200.0).abs() < 1e-6, "it stays at the end");
    assert_eq!(p.doc.as_ref().unwrap().world_bounds(ball).unwrap().x0, 0.0, "the player's design is left as it was");
    p.restart(a, 6.0);
    assert_eq!(x(&mut p), 0.0, "a new visit starts it again");

    d.get_mut(a).unwrap().timeline = Some(Timeline { duration: 2.0, repeat: true });
    let mut p = player_on(d, a);
    assert!(p.step_motion(2.5), "a repeating timeline keeps playing");
    assert!((x(&mut p) - 50.0).abs() < 1e-6, "round again at 2.5 s: {}", x(&mut p));
}

/// A transition plays on through a new copy of a document that shows the same (a live session's
/// batches from the server), and through an edit to another frame; it stops when the frame it
/// shows really changes.
#[test]
fn a_transition_survives_a_new_copy_of_the_same_document() {
    let mut d = Document::new("t");
    let page = d.add_page("Page 1");
    let a = d.create(page, NodeKind::Frame, "A", 0.0, 0.0, 400.0, 400.0).unwrap();
    let b = d.create(page, NodeKind::Frame, "B", 500.0, 0.0, 400.0, 400.0).unwrap();
    let card = d.create(b, NodeKind::Rectangle, "Card", 20.0, 20.0, 100.0, 100.0).unwrap();
    let c = d.create(page, NodeKind::Frame, "C", 1000.0, 0.0, 400.0, 400.0).unwrap();
    let mut p = player_on(d.clone(), a);
    p.go(b, Transition::Dissolve, 0.3, Easing::Linear, 1.0, true, false);
    assert!(p.anim.is_some());

    p.sync(&Arc::new(d.clone()), 1.05);
    assert!(p.anim.is_some(), "the same document again");
    d.get_mut(c).unwrap().name = "C2".into();
    p.sync(&Arc::new(d.clone()), 1.1);
    assert!(p.anim.is_some(), "an edit to a frame not showing");
    assert_eq!(p.current, b);

    d.get_mut(card).unwrap().width = 200.0;
    p.sync(&Arc::new(d), 1.15);
    assert!(p.anim.is_none(), "the frame showing changed");
    assert_eq!(p.current, b);
}

/// A moving picture's next frame redraws its own area into the frame's texture, not the whole
/// frame: on a tall page a whole render per video frame took seconds and the presenter froze.
#[test]
fn an_animated_picture_moving_on_patches_the_frame_texture_instead_of_rendering_it_whole() {
    use base64::Engine as _;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, RgbaImage};
    let mut gif = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut gif);
        enc.set_repeat(Repeat::Infinite).unwrap();
        let frame = |c: [u8; 4]| Frame::from_parts(RgbaImage::from_pixel(8, 8, image::Rgba(c)), 0, 0, Delay::from_numer_denom_ms(100, 1));
        enc.encode_frames([frame([255, 0, 0, 255]), frame([0, 255, 0, 255])]).unwrap();
    }
    let mut session = figcraft_engine::Session::new();
    let frame = id(&session.execute("node.create", &json!({"type": "frame", "width": 1440, "height": 9701})).unwrap());
    let data = base64::engine::general_purpose::STANDARD.encode(&gif);
    session.execute("image.place", &json!({"data": data, "parent": frame, "x": 100, "y": 100, "width": 300, "height": 200})).unwrap();
    let mut ui = Ui::new(session);
    ui.run("proto.present", json!({"start": frame}));
    ui.frames(2, Vec::new);
    let ctx = ui.ctx.clone();
    let doc = ui.app.session.doc().unwrap().clone();
    let p = ui.app.ui.present.as_mut().unwrap();
    let (id, arrived) = (p.current, p.arrived);
    let view = figcraft_geom::Rect::new(0.0, 0.0, 1440.0, 860.0);
    let red = p.texture(&ctx, &doc, id, 1.0, arrived + 0.02, Some(view)).expect("a texture");
    let green = p.texture(&ctx, &doc, id, 1.0, arrived + 0.12, Some(view)).expect("a texture");
    assert_ne!(green.key, red.key, "the picture moved on");
    assert_eq!(green.tex.id(), red.tex.id(), "its area was drawn into the same texture, not a new whole render");
}
