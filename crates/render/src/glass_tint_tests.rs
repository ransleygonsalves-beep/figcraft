//! A glass layer's fills tint its glass instead of covering it: each paints over the bent backdrop
//! at [`glass::TINT`] of its opacity, under the light, so glass on a new (grey-filled) shape shows.
//! Background blur, hidden glass and the drop shadows the fills cast stay as they were.

use figcraft_color::{Color, Paint};
use figcraft_doc::{Blur, Document, Effect, EffectKind, Glass, NodeId, NodeKind, Shadow};

use super::*;

/// The default fill of a new shape.
const GREY: u8 = 0xD9;

/// A 240 × 160 black clipping frame with white stripes (x 30..60, 90..120, 150..180) and, on top,
/// a pane at 80..200 × 40..120 with `fills` and `effects`: (document, frame).
fn scene(fills: Vec<Paint>, effects: Vec<Effect>) -> (Document, NodeId) {
    let mut d = Document::new("glass tint");
    let p = d.first_page().unwrap();
    let f = d.create(p, NodeKind::Frame, "Frame", 0.0, 0.0, 240.0, 160.0).unwrap();
    d.get_mut(f).unwrap().fills = vec![Paint::solid(Color::BLACK)];
    d.get_mut(f).unwrap().clip = true;
    for x in [30.0, 90.0, 150.0] {
        let s = d.create(f, NodeKind::Rectangle, "Stripe", x, 0.0, 30.0, 160.0).unwrap();
        d.get_mut(s).unwrap().fills = vec![Paint::solid(Color::WHITE)];
    }
    let pane = d.create(f, NodeKind::Rectangle, "Pane", 80.0, 40.0, 120.0, 80.0).unwrap();
    let n = d.get_mut(pane).unwrap();
    n.fills = fills;
    n.effects = effects;
    (d, f)
}

fn grey(alpha: f32) -> Vec<Paint> {
    let g = f32::from(GREY) / 255.0;
    vec![Paint::solid(Color::new(g, g, g, alpha))]
}

fn glass(g: Glass) -> Vec<Effect> {
    vec![Effect { kind: EffectKind::Glass(g), visible: true }]
}

/// Glass that only bends: no frost, colour split or light.
fn bending() -> Glass {
    Glass { frost: 0.0, refraction: 1.0, dispersion: 0.0, light_intensity: 0.0, depth: 16.0, ..Glass::default() }
}

fn render(d: &Document, f: NodeId) -> Pixmap {
    render_node(d, f, 1.0).unwrap()
}

fn px(p: &Pixmap, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * p.width() + x) * 4) as usize;
    [p.data()[i], p.data()[i + 1], p.data()[i + 2], p.data()[i + 3]]
}

/// The pane's pixels, its anti-aliased border left out.
fn inside() -> impl Iterator<Item = (u32, u32)> {
    (41..119).flat_map(|y| (81..199).map(move |x| (x, y)))
}

#[test]
fn an_opaque_fill_tints_the_glass_instead_of_covering_it() {
    let (d, f) = scene(vec![], glass(bending()));
    let clear = render(&d, f);
    let (d, f) = scene(grey(1.0), glass(bending()));
    let tinted = render(&d, f);
    // Every pixel is the clear glass's, bend included, a quarter of the way to the fill.
    for (x, y) in inside() {
        let (c, t) = (px(&clear, x, y), px(&tinted, x, y));
        for i in 0..3 {
            let want = f32::from(c[i]) * (1.0 - glass::TINT) + f32::from(GREY) * glass::TINT;
            assert!((f32::from(t[i]) - want).abs() <= 2.0, "({x}, {y}): {t:?} vs clear {c:?}");
        }
        assert_eq!(t[3], 255);
    }
    // The stripes still read through it: dark over black, light over white.
    let lum: Vec<u8> = inside().map(|(x, y)| px(&tinted, x, y)[1]).collect();
    let (lo, hi) = (lum.iter().min().unwrap(), lum.iter().max().unwrap());
    assert!(*lo <= 60 && *hi >= 240, "{lo}..{hi}");
    // A pane with the fill and no glass is the flat fill.
    let (d, f) = scene(grey(1.0), vec![]);
    assert_eq!(px(&render(&d, f), 140, 80), [GREY, GREY, GREY, 255]);
}

#[test]
fn a_fill_at_zero_opacity_leaves_the_glass_clear() {
    let (d, f) = scene(vec![], glass(Glass::default()));
    let clear = render(&d, f);
    let (d, f) = scene(grey(0.0), glass(Glass::default()));
    assert!(clear.data() == render(&d, f).data());
}

/// The light is added over the tint: the rim brightens by as much as over the clear glass, not by
/// the three quarters of it a tint drawn over the light would leave.
#[test]
fn the_light_stays_on_top_of_the_tint() {
    let unlit = Glass { refraction: 0.0, ..bending() };
    let lit = Glass { light_intensity: 0.3, ..unlit.clone() };
    let renders = |fills: Vec<Paint>| {
        let (d, f) = scene(fills.clone(), glass(unlit.clone()));
        let (dl, fl) = scene(fills, glass(lit.clone()));
        (render(&d, f), render(&dl, fl))
    };
    let (clear, clear_lit) = renders(vec![]);
    let (tinted, tinted_lit) = renders(grey(1.0));
    let mut checked = 0;
    // The rim: the pane's top row and left column (whole pixels, fully covered).
    let rim = (80..200).map(|x| (x, 40)).chain((40..120).map(|y| (80, y)));
    for (x, y) in rim {
        let (c0, c1, t0, t1) = (px(&clear, x, y), px(&clear_lit, x, y), px(&tinted, x, y), px(&tinted_lit, x, y));
        // Where the light shows and nothing clips at white.
        if c1[1] < 250 && t1[1] < 250 && c1[1].abs_diff(c0[1]) > 10 {
            for i in 0..3 {
                let (dc, dt) = (i32::from(c1[i]) - i32::from(c0[i]), i32::from(t1[i]) - i32::from(t0[i]));
                assert!((dc - dt).abs() <= 2, "({x}, {y}) channel {i}: light {dt} over the tint vs {dc} clear");
            }
            checked += 1;
        }
    }
    assert!(checked > 20, "{checked}");
}

#[test]
fn background_blur_with_an_opaque_fill_still_covers_it() {
    let blur = vec![Effect { kind: EffectKind::BackgroundBlur(Blur::uniform(12.0)), visible: true }];
    let (d, f) = scene(grey(1.0), blur);
    let out = render(&d, f);
    assert!(inside().all(|(x, y)| px(&out, x, y) == [GREY, GREY, GREY, 255]));
}

#[test]
fn a_hidden_glass_leaves_the_fill_opaque() {
    let (d, f) = scene(grey(1.0), vec![Effect { kind: EffectKind::Glass(bending()), visible: false }]);
    let out = render(&d, f);
    assert!(inside().all(|(x, y)| px(&out, x, y) == [GREY, GREY, GREY, 255]));
}

/// The fills cast the drop shadow as before (the glass hidden): it isn't the tint's faint one.
#[test]
fn a_tinted_glass_casts_its_drop_shadow_as_its_fill_did() {
    let shadow = Effect {
        kind: EffectKind::DropShadow(Shadow { color: Color::new(1.0, 0.0, 0.0, 1.0), offset: (0.0, 30.0), radius: 0.0, ..Shadow::default() }),
        visible: true,
    };
    let fx = |visible: bool| vec![shadow.clone(), Effect { kind: EffectKind::Glass(bending()), visible }];
    let (d, f) = scene(grey(1.0), fx(true));
    let with = render(&d, f);
    let (d, f) = scene(grey(1.0), fx(false));
    let hidden = render(&d, f);
    for y in 122..148 {
        for x in 81..199 {
            assert_eq!(px(&with, x, y), px(&hidden, x, y), "({x}, {y})");
        }
    }
    assert_eq!(px(&with, 140, 140), [255, 0, 0, 255]);
}
