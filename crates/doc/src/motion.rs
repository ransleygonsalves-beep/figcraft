//! Motion: layers animated over time on a frame's timeline. A layer keeps a track of keyframes for
//! each property it animates (position, size, rotation, opacity, corner radius, fill colour); a
//! keyframe holds the value at a time and the easing to the next one. The frame the layers are in
//! (the top-level frame) has the [`Timeline`]: how long the animation is and whether it repeats.
//! What the values are at a time is [`Track::value_at`]; reading and writing them on layers is the
//! engine's.

use figcraft_color::Color;
use serde::{Deserialize, Serialize};

use crate::proto::Easing;

/// The properties a layer can animate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Prop {
    X,
    Y,
    Width,
    Height,
    Rotation,
    Opacity,
    CornerRadius,
    /// The colour of the layer's first solid fill.
    Fill,
}

impl Prop {
    pub const ALL: [Prop; 8] = [Prop::X, Prop::Y, Prop::Width, Prop::Height, Prop::Rotation, Prop::Opacity, Prop::CornerRadius, Prop::Fill];

    /// The name commands and files use (`x`, `cornerRadius`, …).
    pub fn id(self) -> &'static str {
        match self {
            Prop::X => "x",
            Prop::Y => "y",
            Prop::Width => "width",
            Prop::Height => "height",
            Prop::Rotation => "rotation",
            Prop::Opacity => "opacity",
            Prop::CornerRadius => "cornerRadius",
            Prop::Fill => "fill",
        }
    }

    /// The name the timeline shows.
    pub fn label(self) -> &'static str {
        match self {
            Prop::X => "X",
            Prop::Y => "Y",
            Prop::Width => "Width",
            Prop::Height => "Height",
            Prop::Rotation => "Rotation",
            Prop::Opacity => "Opacity",
            Prop::CornerRadius => "Corner radius",
            Prop::Fill => "Fill",
        }
    }

    pub fn from_id(s: &str) -> Option<Prop> {
        Prop::ALL.into_iter().find(|p| p.id().eq_ignore_ascii_case(s))
    }
}

/// A keyframe's value: a number, or a colour for [`Prop::Fill`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(f64),
    Color(Color),
}

impl Value {
    /// The value `k` of the way from `self` to `to` (0: `self`, 1: `to`; beyond for easings that
    /// overshoot). Colours mix channel by channel; a number and a colour don't mix (`self` stays).
    pub fn lerp(self, to: Value, k: f64) -> Value {
        match (self, to) {
            (Value::Number(a), Value::Number(b)) => Value::Number(a + (b - a) * k),
            (Value::Color(a), Value::Color(b)) => {
                let m = |x: f32, y: f32| (f64::from(x) + (f64::from(y) - f64::from(x)) * k).clamp(0.0, 1.0) as f32;
                Value::Color(Color { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) })
            }
            _ => self,
        }
    }

    /// Whether two values are the same, give or take float noise.
    pub fn same(self, other: Value) -> bool {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => (a - b).abs() < 1e-6,
            (Value::Color(a), Value::Color(b)) => [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)].iter().all(|(x, y)| (x - y).abs() < 1e-4),
            _ => false,
        }
    }
}

/// A value at a time, and how the value moves on to the next keyframe.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    /// Seconds from the start of the timeline.
    pub time: f64,
    pub value: Value,
    /// The curve from this keyframe to the next.
    #[serde(default = "Key::default_easing")]
    pub easing: Easing,
}

impl Key {
    pub fn default_easing() -> Easing {
        Easing::EaseInOut
    }
}

/// One property's keyframes, by time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub prop: Prop,
    pub keys: Vec<Key>,
}

/// Two keyframes closer than this (seconds) are at the same time.
pub const SAME_TIME: f64 = 1e-4;

/// The longest timeline (seconds).
pub const MAX_DURATION: f64 = 600.0;

impl Track {
    /// The value at `time`: the first keyframe's before it, the last one's after it, and between
    /// two keyframes the first one's easing from one value to the other.
    pub fn value_at(&self, time: f64) -> Option<Value> {
        let first = self.keys.first()?;
        if time.partial_cmp(&first.time) != Some(std::cmp::Ordering::Greater) {
            return Some(first.value);
        }
        let next = self.keys.iter().position(|k| k.time > time);
        match next {
            None => self.keys.last().map(|k| k.value),
            Some(i) => {
                let (a, b) = (self.keys[i - 1], self.keys[i]);
                let span = b.time - a.time;
                let k = if span > SAME_TIME { a.easing.eval((time - a.time) / span) } else { 1.0 };
                Some(a.value.lerp(b.value, k))
            }
        }
    }

    /// Set the value at `time`: the keyframe there changes, or a new one goes in, in time order.
    /// A new keyframe takes the easing of the one before it (the default easing when first).
    pub fn set(&mut self, time: f64, value: Value) {
        if let Some(k) = self.keys.iter_mut().find(|k| (k.time - time).abs() < SAME_TIME) {
            k.value = value;
            return;
        }
        let at = self.keys.iter().position(|k| k.time > time).unwrap_or(self.keys.len());
        let easing = at.checked_sub(1).map_or_else(Key::default_easing, |i| self.keys[i].easing);
        self.keys.insert(at, Key { time, value, easing });
    }

    /// The keyframe at `time`, if there is one.
    pub fn key_at(&self, time: f64) -> Option<usize> {
        self.keys.iter().position(|k| (k.time - time).abs() < SAME_TIME)
    }

    /// Put the keyframes back in time order, one per time (the later one in the list wins).
    pub fn sort(&mut self) {
        self.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut out: Vec<Key> = Vec::with_capacity(self.keys.len());
        for k in self.keys.drain(..) {
            match out.last_mut() {
                Some(last) if (k.time - last.time).abs() < SAME_TIME => *last = k,
                _ => out.push(k),
            }
        }
        self.keys = out;
    }
}

/// A frame's timeline: how long its animation is and whether it starts again at the end.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    /// Seconds.
    pub duration: f64,
    #[serde(default, rename = "loop")]
    pub repeat: bool,
}

impl Default for Timeline {
    fn default() -> Self {
        Timeline { duration: 3.0, repeat: true }
    }
}

impl Timeline {
    /// The duration, kept to a sensible range.
    pub fn length(&self) -> f64 {
        if self.duration.is_finite() { self.duration.clamp(0.1, MAX_DURATION) } else { 3.0 }
    }

    /// The time on the timeline `elapsed` seconds after it started playing: it wraps when it
    /// repeats, else it stops at the end.
    pub fn at(&self, elapsed: f64) -> f64 {
        let len = self.length();
        let e = if elapsed.is_finite() { elapsed.max(0.0) } else { 0.0 };
        if self.repeat { e % len } else { e.min(len) }
    }
}
