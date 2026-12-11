//! The full-window presenter on the GPU canvas (`figcraft-gpu`, Preferences ▸ Draw the canvas on
//! the GPU): the part of the presented frame in view is drawn on the graphics card, its videos and
//! animated GIFs at the presenter's clock, so a video moving on costs a frame upload and a
//! composite, not a CPU render of every layer over it. A frame the GPU can't draw exactly (or a
//! transition, an overlay, the presenter pane) is drawn from the CPU textures as before.

use figcraft_render::View;

use super::layout::Layout;
use super::transition::smart_interpolate;
use super::{Presenter, Rect, Transition};

/// What the presenter needs to show GPU frames: the window's wgpu state, and the egui ids the GPU
/// canvas's two buffers are registered under (buffer, generation, size).
pub(crate) struct Out {
    state: egui_wgpu::RenderState,
    ids: [Option<Registered>; 2],
}

/// A GPU canvas buffer registered with egui: its generation, egui's id and its size.
type Registered = (u64, egui::TextureId, (u32, u32));

impl Out {
    /// The GPU canvas for the presenter, when it is on and the window's GPU runs it.
    pub(crate) fn new(on: bool, state: Option<&egui_wgpu::RenderState>) -> Option<Self> {
        if !(on && figcraft_gpu::canvas::installed()) {
            return None;
        }
        Some(Self { state: state?.clone(), ids: [None, None] })
    }

    fn texture(&mut self, frame: &figcraft_gpu::canvas::Frame) -> egui::TextureId {
        let slot = usize::from(frame.slot).min(1);
        if let Some(Some((generation, id, size))) = self.ids.get(slot).copied()
            && generation == frame.generation
            && size == frame.texture_size
        {
            return id;
        }
        let mut renderer = self.state.renderer.write();
        if let Some(Some((_, old, _))) = self.ids.get(slot).copied() {
            renderer.free_texture(&old);
        }
        let id = renderer.register_native_texture(&self.state.device, &frame.texture, wgpu::FilterMode::Linear);
        if let Some(s) = self.ids.get_mut(slot) {
            *s = Some((frame.generation, id, frame.texture_size));
        }
        id
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        let mut renderer = self.state.renderer.write();
        for (_, id, _) in self.ids.iter().flatten() {
            renderer.free_texture(id);
        }
    }
}

/// Draw the part of frame `p.current` on screen with the GPU canvas: `true` when it drew it (the
/// CPU textures aren't needed this display frame). A Smart Animate inside the frame (a Change to,
/// a looping animation) is drawn as it is now, every display frame; other transitions are left to
/// the CPU textures.
pub(super) fn draw(p: &mut Presenter, painter: &egui::Painter, ctx: &egui::Context, l: &Layout, now: f64) -> bool {
    if p.gpu.is_none() {
        return false;
    }
    let between;
    let doc = match &p.anim {
        None => &l.disp,
        Some(a) if matches!(a.transition, Transition::SmartAnimate) && a.from_frame == p.current => {
            let raw = ((now - a.start) / a.dur.max(1e-3)).clamp(0.0, 1.0);
            if raw >= 1.0 {
                return false;
            }
            between = smart_interpolate(&a.from_doc, a.from_frame, &l.disp, p.current, a.easing.eval(raw));
            &between
        }
        Some(_) => return false,
    };
    let Some(page) = doc.page_of(p.current) else { return false };
    let Some(bounds) = figcraft_render::export_bounds(doc, p.current) else { return false };
    let shown = l.clip.intersect(l.place.rect(bounds));
    if !shown.is_positive() {
        return false;
    }
    let ppp = ctx.pixels_per_point();
    // Whole device pixels, so the texture lands on the screen's own pixels.
    let snap = |v: f32| (v * ppp).round() / ppp;
    let shown = Rect::from_min_max(egui::pos2(snap(shown.min.x), snap(shown.min.y)), egui::pos2(snap(shown.max.x), snap(shown.max.y)));
    let (w, h) = ((shown.width() * ppp).round() as u32, (shown.height() * ppp).round() as u32);
    if w == 0 || h == 0 {
        return false;
    }
    let at = l.place.page(shown.min);
    let view = View { origin: (at.x, at.y), scale: l.scale * f64::from(ppp), width: w, height: h };
    // Only the presented frame, and only what reaches the screen: the page's other frames and the
    // frame's layers wholly off screen (a tall page's other sections, their videos) are left out.
    let mut solo = doc.clone();
    if let Some(pg) = solo.node_mut(page) {
        pg.children = vec![p.current];
    }
    let b = l.place.page(shown.max);
    hide_off_screen(&mut solo, p.current, figcraft_geom::Rect::new(at.x, at.y, b.x, b.y));
    let (t, _) = p.frame_clock(ctx, doc, p.current, now);
    let t0 = std::time::Instant::now();
    let Some(frame) = figcraft_gpu::canvas::present_at(&solo, page, &view, (w, h), t) else { return false };
    p.render_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let Some(out) = p.gpu.as_mut() else { return false };
    let id = out.texture(&frame);
    let uv = Rect::from_min_max(egui::pos2(frame.uv[0], frame.uv[1]), egui::pos2(frame.uv[2], frame.uv[3]));
    painter.with_clip_rect(l.clip).image(id, shown, uv, egui::Color32::WHITE);
    true
}

/// Hide the layers under `root` that draw nothing inside `view` (page units), shadows and blurs
/// counted: a hidden layer's subtree is skipped whole, and a layer partly in view is looked into.
fn hide_off_screen(doc: &mut figcraft_doc::Document, root: figcraft_doc::NodeId, view: figcraft_geom::Rect) {
    let mut hide = Vec::new();
    let mut pending = doc.node(root).map(|n| n.children.clone()).unwrap_or_default();
    while let Some(id) = pending.pop() {
        let Some(n) = doc.node(id) else { continue };
        if !n.visible {
            continue;
        }
        match figcraft_render::export_bounds(doc, id) {
            Some(b) if b.intersect(view).area() > 0.0 => pending.extend(n.children.iter().copied()),
            // Nothing in view (or nothing drawn at all).
            _ => hide.push(id),
        }
    }
    for id in hide {
        if let Some(n) = doc.node_mut(id) {
            n.visible = false;
        }
    }
}
