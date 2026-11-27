use crate::motion::{Key, Prop, Timeline, Track, Value};
use crate::proto::Easing;
use figcraft_color::Color;

fn num(v: Option<Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n,
        other => panic!("not a number: {other:?}"),
    }
}

fn track(keys: &[(f64, f64)]) -> Track {
    let mut t = Track { prop: Prop::X, keys: Vec::new() };
    for (time, v) in keys {
        t.set(*time, Value::Number(*v));
    }
    t
}

#[test]
fn values_hold_before_and_after_the_keys_and_move_between_them() {
    let mut t = track(&[(1.0, 0.0), (3.0, 100.0)]);
    assert_eq!(num(t.value_at(0.0)), 0.0, "before the first key: its value");
    assert_eq!(num(t.value_at(9.0)), 100.0, "after the last key: its value");
    let mid = num(t.value_at(2.0));
    assert!(mid > 0.0 && mid < 100.0, "between keys it moves: {mid}");
    // The easing belongs to the key the stretch starts from.
    t.keys[0].easing = Easing::Linear;
    assert!((num(t.value_at(2.0)) - 50.0).abs() < 1e-9);
    t.keys[0].easing = Easing::EaseIn;
    assert!(num(t.value_at(2.0)) < 50.0, "ease in starts slow");
}

#[test]
fn setting_a_value_keeps_one_key_per_time_in_order() {
    let mut t = track(&[(2.0, 20.0), (0.0, 0.0), (1.0, 10.0)]);
    assert!(t.keys.windows(2).all(|w| w[0].time < w[1].time), "in time order");
    t.set(1.0 + 1e-6, Value::Number(15.0));
    assert_eq!(t.keys.len(), 3, "the same time changes the key there");
    assert_eq!(num(t.value_at(1.0)), 15.0);
    // Moving keys onto each other leaves one.
    t.keys[0].time = 2.0;
    t.sort();
    assert_eq!(t.keys.len(), 2);
}

#[test]
fn colours_mix_and_springs_overshoot_only_numbers() {
    let a = Value::Color(Color { r: 0.0, g: 0.0, b: 1.0, a: 1.0 });
    let b = Value::Color(Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 });
    let Value::Color(m) = a.lerp(b, 0.5) else { panic!("a colour") };
    assert!(m.r > 0.0 && m.r < 1.0 && m.b > 0.0 && m.b < 1.0);
    let Value::Color(over) = a.lerp(b, 1.3) else { panic!("a colour") };
    assert!(over.r <= 1.0 && over.b >= 0.0, "colour channels stay in range");
}

#[test]
fn a_timeline_wraps_when_it_repeats_and_stops_when_not() {
    let looping = Timeline { duration: 2.0, repeat: true };
    assert!((looping.at(2.5) - 0.5).abs() < 1e-9);
    let once = Timeline { duration: 2.0, repeat: false };
    assert_eq!(once.at(5.0), 2.0);
}

#[test]
fn keyframes_and_the_timeline_survive_the_file() {
    let mut n = crate::Node::new(crate::NodeId(7), crate::NodeKind::Rectangle, "Scene", 100.0, 100.0);
    n.motion = vec![track(&[(0.0, 0.0), (1.5, 40.0)])];
    n.motion[0].keys[0].easing = Easing::Bouncy;
    n.motion.push(Track { prop: Prop::Fill, keys: vec![Key { time: 0.5, value: Value::Color(Color::WHITE), easing: Easing::Linear }] });
    n.timeline = Some(Timeline { duration: 4.0, repeat: false });
    let back: crate::Node = serde_json::from_str(&serde_json::to_string(&n).expect("writes")).expect("reads");
    assert_eq!(back.motion, n.motion);
    assert_eq!(back.timeline, n.timeline);
    // A layer that doesn't animate writes nothing for it.
    let plain = serde_json::to_string(&crate::Node::new(crate::NodeId(8), crate::NodeKind::Rectangle, "F", 1.0, 1.0)).expect("writes");
    assert!(!plain.contains("motion") && !plain.contains("timeline"));
}
