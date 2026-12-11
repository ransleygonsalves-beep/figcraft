//! Videos in image fills: an image whose data is an MP4 shows the frame for the render's time
//! (its first frame on the canvas, playing in the presenter as animated GIFs do). Frames come
//! from [`figcraft_video::Player`] (the system's decoder, else Cisco's), with the fill's image
//! adjustments and the document's colour profile, cached a few at a time.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use figcraft_color::{ColorProfile, ImageFilters};
use figcraft_doc::ImageData;
use tiny_skia::Pixmap;

/// Whether `data` is a video (an MP4) rather than a picture.
pub fn is_video(data: Option<&ImageData>) -> bool {
    data.is_some_and(|d| figcraft_video::is_mp4(&d.bytes))
}

/// What video `hash` is (size, length, frame rate), read from its boxes and kept.
pub fn info(hash: &str, data: Option<&ImageData>) -> Option<figcraft_video::Info> {
    static INFO: OnceLock<Mutex<HashMap<String, Option<figcraft_video::Info>>>> = OnceLock::new();
    let cache = INFO.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(i) = cache.lock().unwrap_or_else(PoisonError::into_inner).get(hash) {
        return *i;
    }
    let i = figcraft_video::probe(&data?.bytes).ok();
    cache.lock().unwrap_or_else(PoisonError::into_inner).insert(hash.to_string(), i);
    i
}

/// The frame of video `hash` to show `t` seconds in (looping), adjusted by `filters` and in
/// `profile`. `None` when it can't be played here (the reason: [`why_not`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn frame(hash: &str, data: Option<&ImageData>, filters: &ImageFilters, profile: ColorProfile, t: f64) -> Option<Arc<Pixmap>> {
    let k = clock(hash, data, t)?.0;
    let data = data?;
    if LIVE.with(Cell::get)
        && let Some((_, pm)) = ahead(hash, data, filters, profile).pick(k)
    {
        return Some(pm);
    }
    exact(hash, data, filters, profile, k)
}

/// Frame `k` of video `hash`, decoded now if it isn't kept (an export waits for each frame).
#[cfg(not(target_arch = "wasm32"))]
fn exact(hash: &str, data: &ImageData, filters: &ImageFilters, profile: ColorProfile, k: usize) -> Option<Arc<Pixmap>> {
    type Key = (String, usize, [i32; 7], ColorProfile);
    static FRAMES: OnceLock<Mutex<HashMap<Key, Arc<Pixmap>>>> = OnceLock::new();
    let key = (hash.to_string(), k, crate::images::filters_key(filters), profile);
    let frames = FRAMES.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(p) = frames.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
        return Some(p.clone());
    }
    let pm = Arc::new(decode(hash, data, filters, profile, k)?);
    let mut c = frames.lock().unwrap_or_else(PoisonError::into_inner);
    // A few seconds' frames of a few videos: playback reads ahead one at a time.
    if c.len() >= 48 {
        c.clear();
    }
    c.insert(key, pm.clone());
    Some(pm)
}

/// Decode frame `k` of video `hash` with `filters` in `profile`, ready to draw.
#[cfg(not(target_arch = "wasm32"))]
fn decode(hash: &str, data: &ImageData, filters: &ImageFilters, profile: ColorProfile, k: usize) -> Option<Pixmap> {
    let f = with_player(hash, data, |p| p.frame(k))?;
    let mut pm = Pixmap::from_vec(f.rgba, tiny_skia::IntSize::from_wh(f.width, f.height)?)?;
    crate::images::finish_frame(&mut pm, filters, profile);
    Some(pm)
}

thread_local! {
    /// Whether renders on this thread are playback ([`live`]).
    static LIVE: Cell<bool> = const { Cell::new(false) };
}

/// Run `f` as live playback (the presenter): a video draws the newest of its frames decoded so
/// far, up to the one due, while a thread of its own decodes the next few ahead, so a display
/// frame never waits for the decoder; when it falls behind, the frame before stays a moment
/// longer, as a video player's does. Exports and stills (outside `live`) wait for each exact frame.
pub fn live<R>(f: impl FnOnce() -> R) -> R {
    let before = LIVE.with(|l| l.replace(true));
    let out = f();
    LIVE.with(|l| l.set(before));
    out
}

/// Mark video `hash` as decoded by the GPU canvas itself (straight into its textures): playback
/// then reads none of its frames ahead here, and keys its layers on the frame due.
pub fn served_on_gpu(hash: &str, yes: bool) {
    let mut s = gpu_served().lock().unwrap_or_else(PoisonError::into_inner);
    if yes {
        s.insert(hash.to_string());
    } else {
        s.remove(hash);
    }
}

fn gpu_served() -> &'static Mutex<std::collections::HashSet<String>> {
    static S: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

/// In [`live`] playback, which frame video `hash` draws when frame `k` is due (the key for
/// layers kept between frames, so a late frame is drawn again when it arrives); `k` elsewhere.
/// It asks for frame `k` too: a layer kept under its key draws nothing, and the read-ahead must
/// still move on for the key to change.
pub fn shown_index(hash: &str, data: Option<&ImageData>, filters: &ImageFilters, profile: ColorProfile, k: usize) -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    if LIVE.with(Cell::get)
        && !gpu_served().lock().unwrap_or_else(PoisonError::into_inner).contains(hash)
        && let Some(data) = data
        && let Some((i, _)) = ahead(hash, data, filters, profile).due(k).peek(k)
    {
        return i;
    }
    let _ = (hash, data, filters, profile);
    k
}

/// Frames decoded ahead of playback (counting the one due).
#[cfg(not(target_arch = "wasm32"))]
const AHEAD: usize = 4;

/// A read-ahead thread stops after this long with no frame asked for.
#[cfg(not(target_arch = "wasm32"))]
const IDLE: Duration = Duration::from_secs(5);

/// One video's read-ahead (with one set of adjustments, in one colour profile).
#[cfg(not(target_arch = "wasm32"))]
struct Ahead {
    state: Mutex<AheadState>,
    wake: Condvar,
}

#[cfg(not(target_arch = "wasm32"))]
struct AheadState {
    /// The frame due last asked for, and when.
    want: usize,
    asked: Instant,
    /// Decoded frames, from the one due on.
    ready: BTreeMap<usize, Arc<Pixmap>>,
    /// The frame drawn last (shown again while the next is decoding).
    shown: Option<(usize, Arc<Pixmap>)>,
}

#[cfg(not(target_arch = "wasm32"))]
type AheadKey = (String, [i32; 7], ColorProfile);

#[cfg(not(target_arch = "wasm32"))]
fn aheads() -> &'static Mutex<HashMap<AheadKey, Arc<Ahead>>> {
    static A: OnceLock<Mutex<HashMap<AheadKey, Arc<Ahead>>>> = OnceLock::new();
    A.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Video `hash`'s read-ahead, started on first use.
#[cfg(not(target_arch = "wasm32"))]
fn ahead(hash: &str, data: &ImageData, filters: &ImageFilters, profile: ColorProfile) -> Arc<Ahead> {
    let key = (hash.to_string(), crate::images::filters_key(filters), profile);
    let mut all = aheads().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(a) = all.get(&key) {
        return a.clone();
    }
    let a = Arc::new(Ahead {
        state: Mutex::new(AheadState { want: 0, asked: Instant::now(), ready: BTreeMap::new(), shown: None }),
        wake: Condvar::new(),
    });
    let (frames, fps) = info(hash, Some(data)).map_or((1, 24.0), |i| ((i.frames as usize).max(1), i.fps));
    // Half a second of frames: a step the decoder reads on through without seeking.
    let step = ((fps / 2.0).floor() as usize).max(1);
    let (worker, k, data, filters) = (a.clone(), key.clone(), data.clone(), *filters);
    let started = std::thread::Builder::new().name("figcraft-video-ahead".into()).spawn(move || worker.run(&k, &data, &filters, (frames, step)));
    // Without a thread the frames are decoded when due (see `pick`).
    if started.is_ok() {
        all.insert(key, a.clone());
    }
    a
}

#[cfg(not(target_arch = "wasm32"))]
impl Ahead {
    fn lock(&self) -> std::sync::MutexGuard<'_, AheadState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The frame to draw when frame `k` is due: `k` when decoded, else the newest decoded one
    /// before it, else the one drawn last. `None` before any is decoded.
    fn peek(&self, k: usize) -> Option<(usize, Arc<Pixmap>)> {
        let s = self.lock();
        if let Some(pm) = s.ready.get(&k) {
            return Some((k, pm.clone()));
        }
        s.ready.range(..k).next_back().map(|(i, pm)| (*i, pm.clone())).or_else(|| s.shown.clone())
    }

    /// Ask the thread for the frames from `k` on.
    fn due(&self, k: usize) -> &Self {
        {
            let mut s = self.lock();
            s.want = k;
            s.asked = Instant::now();
        }
        self.wake.notify_one();
        self
    }

    /// [`Ahead::peek`] after [`Ahead::due`], remembering the pick.
    fn pick(&self, k: usize) -> Option<(usize, Arc<Pixmap>)> {
        let out = self.due(k).peek(k)?;
        self.lock().shown = Some(out.clone());
        Some(out)
    }

    /// The read-ahead thread: decode the frames from the one due up to [`AHEAD`] on, drop those
    /// passed but the newest, and stop after [`IDLE`] without a request. Far behind the frame due
    /// (more than `step` frames), it decodes on toward it `step` frames at a time instead of
    /// jumping there, as a video player catches up: a jump is a seek, which costs up to a second
    /// on a video with key frames seconds apart, by which time the frame due has moved on again.
    fn run(&self, key: &AheadKey, data: &ImageData, filters: &ImageFilters, (frames, step): (usize, usize)) {
        let (hash, _, profile) = key;
        let mut last: Option<usize> = None;
        loop {
            let next = {
                let mut s = self.lock();
                loop {
                    if s.asked.elapsed() > IDLE {
                        break None;
                    }
                    let want = s.want;
                    // Behind by more than a step (not a loop back to the start: that seeks to 0).
                    if let Some(l) = last
                        && want > l + step
                    {
                        break Some(l + step);
                    }
                    let window: Vec<usize> = (0..AHEAD).map(|d| (want + d) % frames).collect();
                    // The newest frame before the one due stays: it is what shows while the due one
                    // decodes (dropped at once, a decoder a moment behind never had a frame shown).
                    let behind = s.ready.range(..want).next_back().map(|(i, _)| *i);
                    s.ready.retain(|i, _| window.contains(i) || Some(*i) == behind);
                    if let Some(k) = window.into_iter().find(|i| !s.ready.contains_key(i)) {
                        break Some(k);
                    }
                    s = self.wake.wait_timeout(s, IDLE).map_or_else(|e| e.into_inner().0, |r| r.0);
                }
            };
            let Some(k) = next else { break };
            last = Some(k);
            let Some(pm) = decode(hash, data, filters, *profile, k) else { break };
            self.lock().ready.insert(k, Arc::new(pm));
        }
        let mut all = aheads().lock().unwrap_or_else(PoisonError::into_inner);
        if all.get(key).is_some_and(|a| std::ptr::eq(Arc::as_ptr(a), self)) {
            all.remove(key);
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn frame(_: &str, _: Option<&ImageData>, _: &ImageFilters, _: ColorProfile, _: f64) -> Option<Arc<Pixmap>> {
    None
}

/// Why video `hash` doesn't play here, when it doesn't (no codec, a codec the system lacks).
#[cfg(not(target_arch = "wasm32"))]
pub fn why_not(hash: &str, data: Option<&ImageData>) -> Option<String> {
    let data = data?;
    let mut why = None;
    let played = with_player_err(hash, data, &mut why);
    if played { None } else { why }
}

#[cfg(target_arch = "wasm32")]
pub fn why_not(_: &str, _: Option<&ImageData>) -> Option<String> {
    Some("videos play in the desktop app for now".into())
}

#[cfg(not(target_arch = "wasm32"))]
type Players = HashMap<String, Result<Arc<Mutex<figcraft_video::Player>>, String>>;

#[cfg(not(target_arch = "wasm32"))]
fn players() -> &'static Mutex<Players> {
    static P: OnceLock<Mutex<Players>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Run `f` on video `hash`'s player, opened on first use (one per video: playback reads on from
/// the last frame). A video that can't open is remembered, until [`forget_failures`].
#[cfg(not(target_arch = "wasm32"))]
fn with_player<T>(hash: &str, data: &ImageData, f: impl FnOnce(&mut figcraft_video::Player) -> Result<T, String>) -> Option<T> {
    let player = open(hash, data).ok()?;
    let mut p = player.lock().unwrap_or_else(PoisonError::into_inner);
    f(&mut p).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn with_player_err(hash: &str, data: &ImageData, why: &mut Option<String>) -> bool {
    match open(hash, data) {
        Ok(_) => true,
        Err(e) => {
            *why = Some(e);
            false
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn open(hash: &str, data: &ImageData) -> Result<Arc<Mutex<figcraft_video::Player>>, String> {
    let mut all = players().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(r) = all.get(hash) {
        return r.clone();
    }
    let r = figcraft_video::Clip::open(data.bytes.clone()).and_then(figcraft_video::Player::new).map(|p| Arc::new(Mutex::new(p)));
    // Too many open at once: start over (each holds a decoder).
    if all.len() >= 32 {
        all.clear();
    }
    all.insert(hash.to_string(), r.clone());
    r
}

/// Try again the videos that couldn't open (the codec arrived since).
pub fn forget_failures() {
    #[cfg(not(target_arch = "wasm32"))]
    players().lock().unwrap_or_else(PoisonError::into_inner).retain(|_, r| r.is_ok());
}

/// For the presenter's clock: the frame video `hash` shows `t` seconds in (as a key) and the
/// seconds until the next one.
pub fn clock(hash: &str, data: Option<&ImageData>, t: f64) -> Option<(usize, f64)> {
    let i = info(hash, data)?;
    let t = if t.is_finite() && t > 0.0 { t % i.duration } else { 0.0 };
    let k = (t * i.fps).floor().clamp(0.0, f64::from(i.frames.saturating_sub(1)));
    // The last frame shows until the video starts over, which can be after its frame's own time.
    let next = if k + 1.0 >= f64::from(i.frames) { i.duration - t } else { (k + 1.0) / i.fps - t };
    Some((k as usize, next.max(0.001)))
}
