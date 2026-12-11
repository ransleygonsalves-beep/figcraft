//! Live playback reads a video's frames ahead on a thread of its own: once it has caught up it
//! draws the frame due, the same pixels an export (which waits for each frame) draws, and while it
//! is behind it draws an earlier frame, never a later one. Skips where the video can't play (no
//! system decoder and no codec).

#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use figcraft_color::{ColorProfile, ImageFilters};
use figcraft_doc::ImageData;

use crate::video::{frame, live, shown_index, why_not};

const CLIP: &[u8] = include_bytes!("testdata/counter-96x64-24fps.mp4");
const FPS: f64 = 24.0;

fn clip() -> ImageData {
    ImageData { bytes: Arc::new(CLIP.to_vec()), width: 96, height: 64 }
}

/// The middle of frame `k`'s time.
fn at(k: usize) -> f64 {
    (k as f64 + 0.5) / FPS
}

#[test]
fn a_playing_video_draws_the_frame_due_once_caught_up_and_never_a_later_one() {
    let (hash, data, filters, profile) = ("video-ahead-test", clip(), ImageFilters::default(), ColorProfile::Srgb);
    if let Some(why) = why_not(hash, Some(&data)) {
        eprintln!("skipped: {why}");
        return;
    }
    let exact = |k: usize| frame(hash, Some(&data), &filters, profile, at(k)).expect("an export's frame");
    let playing = |k: usize| live(|| (shown_index(hash, Some(&data), &filters, profile, k), frame(hash, Some(&data), &filters, profile, at(k))));

    // Caught up: the frame due, as an export draws it.
    let mut drawn = None;
    for _ in 0..1000 {
        if let (10, f) = playing(10) {
            drawn = f;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let drawn = drawn.expect("the read-ahead reached frame 10");
    assert_eq!(drawn.data(), exact(10).data(), "frame 10 as an export draws it");

    // Jumping ahead: until it catches up it draws a frame between the last one and the one due.
    let (i, f) = playing(20);
    assert!((10..=20).contains(&i), "drew frame {i} when 20 was due after 10");
    assert_eq!(f.expect("a frame").data(), exact(i).data(), "the frame it says it draws");
}

/// A layer kept between display frames under its frame's key draws nothing, so asking for the key
/// alone must move playback on: else a kept video stands still on its first frame for good.
#[test]
fn asking_which_frame_shows_moves_a_kept_video_on() {
    let (hash, data, filters, profile) = ("video-ahead-key-test", clip(), ImageFilters::default(), ColorProfile::Srgb);
    if let Some(why) = why_not(hash, Some(&data)) {
        eprintln!("skipped: {why}");
        return;
    }
    let key = |k: usize| live(|| shown_index(hash, Some(&data), &filters, profile, k));
    // Playing at frame 2 (drawn, so the read-ahead holds frames from there).
    let mut playing = false;
    for _ in 0..1000 {
        live(|| frame(hash, Some(&data), &filters, profile, at(2)));
        if key(2) == 2 {
            playing = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(playing, "the read-ahead reached frame 2");
    // Then only keys are asked for, as when the layer is kept (for less than the read-ahead's idle
    // time: a stopped one starts over and reports the frame due).
    let mut reached = false;
    for _ in 0..300 {
        if key(15) == 15 {
            reached = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(reached, "the key reached frame 15 with no frame drawn");
}
