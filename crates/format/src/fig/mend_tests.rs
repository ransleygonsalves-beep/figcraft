//! What the importer mends before the shared mapper reads a `.fig` file: video fills become the
//! videos they name, and curve handles that aren't numbers are put on their points.

use std::io::Write;

use craft_fig::kiwi::{Kv, Schema};
use craft_fig::{network, path};
use figcraft_doc::color::PaintKind;

use super::mend::{mend_network, mend_path};
use super::tests::{SCHEMA, arr, canvas, e, node, o, png, xy};
use super::try_import;

const VIDEO: [u8; 20] = [0x7c; 20];
const POSTER: [u8; 20] = [0x3d; 20];

/// What the archive keeps under the video's name. A real MP4 needs the video codec to write; the
/// importer only carries the bytes over (reading MP4s is the video crate's, tested there), so a
/// picture stands in.
fn clip_bytes() -> Vec<u8> {
    png()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A `.fig` file with one layer filled with a video; `with_video`: the archive holds its MP4.
fn file_with_video(with_video: bool) -> Vec<u8> {
    let text = SCHEMA
        .replacen("enum PaintType SOLID GRADIENT_LINEAR IMAGE EMOJI", "enum PaintType SOLID GRADIENT_LINEAR IMAGE EMOJI VIDEO", 1)
        .replacen("message Paint PaintType type,", "message Paint Image video, PaintType type,", 1);
    let schema = Schema::parse(&text).unwrap();
    let fill = o(vec![
        ("type", e("VIDEO")),
        ("image", o(vec![("hash", Kv::Bytes(POSTER.to_vec()))])),
        ("video", o(vec![("hash", Kv::Bytes(VIDEO.to_vec()))])),
        ("imageScaleMode", e("FILL")),
    ]);
    let nodes = vec![
        node(0, None, "DOCUMENT", "Document", vec![]),
        node(1, Some((0, "!")), "CANVAS", "Page", vec![]),
        node(10, Some((1, "!")), "RECTANGLE", "Clip", vec![("size", xy(320.0, 180.0)), ("fillPaints", arr(vec![fill]))]),
    ];
    let canvas = canvas(&schema, &o(vec![("nodeChanges", arr(nodes))]));
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut members = vec![("canvas.fig".to_string(), canvas)];
    if with_video {
        members.push((format!("videos/{}", hex(&VIDEO)), clip_bytes()));
    }
    for (name, bytes) in members {
        z.start_file(name, stored).unwrap();
        z.write_all(&bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn a_video_fill_imports_as_the_video_it_names() {
    let (doc, warnings) = try_import(&file_with_video(true), "Videos").unwrap().unwrap();
    let clip = doc.nodes().find(|n| n.name == "Clip").unwrap();
    let Some(PaintKind::Image(img)) = clip.fills.first().map(|p| &p.kind) else { panic!("{:?}", clip.fills) };
    assert_eq!(doc.images.get(&img.image).map(|i| i.bytes.as_slice()), Some(clip_bytes().as_slice()), "the fill shows the file the video names");
    assert!(!warnings.iter().any(|w| w.contains("VIDEO")), "{warnings:?}");
}

#[test]
fn a_video_the_file_does_not_carry_is_still_reported() {
    let (_, warnings) = try_import(&file_with_video(false), "Videos").unwrap().unwrap();
    assert!(warnings.iter().any(|w| w.contains("VIDEO paints are not supported")), "{warnings:?}");
}

fn blob(cmds: &[(u8, &[f32])]) -> Vec<u8> {
    let mut b = Vec::new();
    for (c, vals) in cmds {
        b.push(*c);
        for v in *vals {
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    b
}

#[test]
fn curve_handles_that_are_not_numbers_go_on_their_points() {
    let nan = f32::NAN;
    let mut b = blob(&[(1, &[0.0, 0.0]), (4, &[nan, nan, nan, 5.0, 10.0, 10.0]), (0, &[])]);
    assert!(path::decode(&b).is_none(), "the mapper rejects it as it is");
    assert!(mend_path(&mut b));
    let cmds = path::decode(&b).expect("it reads once mended");
    let path::Command::Cubic(c1, _, end) = cmds[1] else { panic!("{cmds:?}") };
    assert_eq!(c1, [0.0, 0.0], "the first handle sits on the point the curve leaves");
    assert_eq!(end, [10.0, 10.0], "the points are kept");
    // A point the path passes through that isn't a number can't be mended.
    let mut lost = blob(&[(1, &[0.0, 0.0]), (2, &[nan, 3.0])]);
    let before = lost.clone();
    assert!(!mend_path(&mut lost));
    assert_eq!(lost, before);
}

#[test]
fn network_tangents_that_are_not_numbers_become_zero() {
    let mut b = Vec::new();
    for n in [2u32, 1, 0] {
        b.extend_from_slice(&n.to_le_bytes());
    }
    for (x, y) in [(0f32, 0f32), (10.0, 0.0)] {
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&x.to_le_bytes());
        b.extend_from_slice(&y.to_le_bytes());
    }
    for v in [
        0u32.to_le_bytes(),
        0u32.to_le_bytes(),
        f32::NAN.to_le_bytes(),
        2f32.to_le_bytes(),
        1u32.to_le_bytes(),
        0f32.to_le_bytes(),
        0f32.to_le_bytes(),
    ] {
        b.extend_from_slice(&v);
    }
    assert!(network::decode(&b).is_none());
    assert!(mend_network(&mut b));
    let net = network::decode(&b).expect("it reads once mended");
    assert_eq!(net.segments[0].ta, (0.0, 2.0));
    assert_eq!((net.vertices[1].x, net.vertices[1].y), (10.0, 0.0), "the vertices are kept");
}
