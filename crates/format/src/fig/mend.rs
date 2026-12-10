//! Changes to a decoded `.fig` message before the shared mapper reads it, for content FigCraft can
//! show that the mapper would leave out.
//!
//! - **Videos.** A `VIDEO` paint names its MP4 by `video.hash` (`videos/<hash>` in the archive). A
//!   FigCraft video is an image paint whose bytes are the MP4, so a video paint whose file the
//!   archive has becomes an `IMAGE` paint naming that file, and [`video`] reads it.
//! - **Broken curve handles.** Some files hold vector geometry whose curve handles aren't numbers
//!   (`NaN`), which the mapper rejects as damaged: the layer imports empty. A handle that isn't a
//!   number is put on its own point instead (the curve is straight there), as long as every point
//!   of the path is a number.

use std::collections::BTreeSet;

use craft_fig::kiwi::Kv;

/// Most nested values walked in a message (a message the decoder accepted is within it).
const MAX_WALK: usize = 50_000_000;

/// The archive member that holds video `hash` (hex).
pub(super) fn video_member(hash: &str) -> String {
    format!("videos/{hash}")
}

/// Turn every `VIDEO` paint in `msg` whose MP4 `has_video` says the archive holds into an `IMAGE`
/// paint naming that MP4. Returns how many were turned.
pub(super) fn videos_as_image_paints(msg: &mut Kv, has_video: &dyn Fn(&str) -> bool) -> usize {
    let mut turned = 0;
    walk(msg, &mut |v| {
        let Kv::Object(fields) = v else { return };
        if !fields.iter().any(|(k, val)| *k == "type" && matches!(val, Kv::Enum("VIDEO"))) {
            return;
        }
        let Some(hash) = fields.iter().find(|(k, _)| *k == "video").and_then(|(_, val)| val.get("hash")).and_then(Kv::bytes).map(hex) else {
            return;
        };
        if hash.is_empty() || hash.len() > 2 * craft_fig::MAX_IMAGE_HASH || !has_video(&hash) {
            return;
        }
        let bytes = fields
            .iter()
            .find(|(k, _)| *k == "video")
            .and_then(|(_, val)| val.get("hash"))
            .and_then(Kv::bytes)
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        for (k, val) in fields.iter_mut() {
            if *k == "type" {
                *val = Kv::Enum("IMAGE");
            }
        }
        let image = Kv::Object(vec![("hash", Kv::Bytes(bytes))]);
        match fields.iter_mut().find(|(k, _)| *k == "image") {
            Some((_, val)) => *val = image,
            None => fields.push(("image", image)),
        }
        turned += 1;
    });
    turned
}

/// Put each curve handle in `msg`'s vector geometry that isn't a number on its own point (outlines
/// and editable networks). Returns how many blobs were mended.
pub(super) fn broken_handles(msg: &mut Kv) -> usize {
    let mut paths = BTreeSet::new();
    let mut networks = BTreeSet::new();
    walk(msg, &mut |v| {
        let Kv::Object(fields) = v else { return };
        for (k, val) in fields.iter() {
            match *k {
                "fillGeometry" | "strokeGeometry" => {
                    paths.extend(val.list().iter().filter_map(|p| p.get("commandsBlob")).filter_map(index));
                }
                "vectorNetworkBlob" => networks.extend(index(val)),
                _ => {}
            }
        }
    });
    if paths.is_empty() && networks.is_empty() {
        return 0;
    }
    let Kv::Object(fields) = msg else { return 0 };
    let Some((_, Kv::Array(blobs))) = fields.iter_mut().find(|(k, _)| *k == "blobs") else { return 0 };
    let mut mended = 0;
    for (i, blob) in blobs.iter_mut().enumerate() {
        let Kv::Object(f) = blob else { continue };
        let Some((_, Kv::Bytes(bytes))) = f.iter_mut().find(|(k, _)| *k == "bytes") else { continue };
        let fixed = (paths.contains(&i) && mend_path(bytes)) | (networks.contains(&i) && mend_network(bytes));
        mended += usize::from(fixed);
    }
    mended
}

/// Mend path blob `b` (see [`craft_fig::path`]): a control point that isn't a number goes on the
/// point the curve leaves (the first) or reaches (the second). Nothing changes when a point the
/// path passes through isn't a number, or the blob doesn't read. True when it changed.
pub(super) fn mend_path(b: &mut [u8]) -> bool {
    // First pass: the blob reads, and every point the path passes through is a number.
    let mut i = 0;
    let mut broken = false;
    while let Some(&cmd) = b.get(i) {
        let points = match cmd {
            0 => 0,
            1 | 2 => 1,
            3 => 2,
            4 => 3,
            _ => return false,
        };
        let Some(end) = i.checked_add(1 + points * 8).filter(|e| *e <= b.len()) else { return false };
        for p in 0..points {
            let ok = point(b, i + 1 + p * 8).is_some();
            let is_anchor = p == points - 1;
            if !ok && is_anchor {
                return false;
            }
            broken |= !ok;
        }
        i = end;
    }
    if !broken {
        return false;
    }
    let (mut i, mut current, mut start) = (0, [0f32; 2], [0f32; 2]);
    while let Some(&cmd) = b.get(i) {
        let at = i + 1;
        match cmd {
            0 => current = start,
            1 => {
                current = point(b, at).unwrap_or(current);
                start = current;
            }
            2 => current = point(b, at).unwrap_or(current),
            3 => {
                let end = point(b, at + 8).unwrap_or(current);
                if point(b, at).is_none() {
                    put(b, at, current);
                }
                current = end;
            }
            4 => {
                let end = point(b, at + 16).unwrap_or(current);
                if point(b, at).is_none() {
                    put(b, at, current);
                }
                if point(b, at + 8).is_none() {
                    put(b, at + 8, end);
                }
                current = end;
            }
            _ => return false,
        }
        i = at + [0, 8, 8, 16, 24][usize::from(cmd)];
    }
    true
}

/// Mend network blob `b` (see [`craft_fig::network`]): a segment tangent that isn't a number
/// becomes zero (the handle on its vertex). Nothing changes when a vertex isn't a number or the
/// counts don't fit the blob. True when it changed.
pub(super) fn mend_network(b: &mut [u8]) -> bool {
    let u = |b: &[u8], at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let (Some(nv), Some(ns)) = (u(b, 0), u(b, 4)) else { return false };
    let segments = 12usize.checked_add(nv.saturating_mul(12));
    let Some(end) = segments.and_then(|s| s.checked_add(ns.saturating_mul(28))).filter(|e| *e <= b.len()) else { return false };
    let segments = 12 + nv * 12;
    if (0..nv).any(|v| point(b, 12 + v * 12 + 4).is_none()) {
        return false;
    }
    let mut changed = false;
    for s in 0..ns {
        let at = segments + s * 28;
        for tangent in [at + 8, at + 12, at + 20, at + 24] {
            if tangent + 4 <= end && !f32::from_le_bytes([b[tangent], b[tangent + 1], b[tangent + 2], b[tangent + 3]]).is_finite() {
                b[tangent..tangent + 4].copy_from_slice(&0f32.to_le_bytes());
                changed = true;
            }
        }
    }
    changed
}

/// The point (two `f32`s) at `at`, when both are numbers.
fn point(b: &[u8], at: usize) -> Option<[f32; 2]> {
    let f = |at: usize| b.get(at..at + 4).map(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]])).filter(|v| v.is_finite());
    Some([f(at)?, f(at + 4)?])
}

fn put(b: &mut [u8], at: usize, p: [f32; 2]) {
    b[at..at + 4].copy_from_slice(&p[0].to_le_bytes());
    b[at + 4..at + 8].copy_from_slice(&p[1].to_le_bytes());
}

fn index(v: &Kv) -> Option<usize> {
    let n = v.f64()?;
    (n >= 0.0 && n.fract() == 0.0 && n < usize::MAX as f64).then_some(n as usize)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Call `f` on every value in `v`, `v` first, at most [`MAX_WALK`] of them.
fn walk(v: &mut Kv, f: &mut dyn FnMut(&mut Kv)) {
    let mut pending: Vec<&mut Kv> = vec![v];
    let mut seen = 0usize;
    while let Some(v) = pending.pop() {
        seen += 1;
        if seen > MAX_WALK {
            return;
        }
        f(v);
        match v {
            Kv::Array(items) => pending.extend(items.iter_mut()),
            Kv::Object(fields) => pending.extend(fields.iter_mut().map(|(_, val)| val)),
            _ => {}
        }
    }
}
