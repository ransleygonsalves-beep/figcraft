use super::draw::{Change, change};
use super::scroll::{apply_scroll, clamp_scroll, fit_viewport, page_settings, raise_fixed, viewport};
use super::{Anim, Arc, Document, Easing, NodeId, Presenter, Scroller, Snapshot, Transition, Trigger, Value, Visit, json};

impl Presenter {
    /// Close the top overlay; it animates out with its opening transition reversed.
    pub(super) fn close_overlay(&mut self, now: f64) -> bool {
        let Some(o) = self.overlays.pop() else { return false };
        if !matches!(o.transition, Transition::Instant) && o.dur > 0.0 {
            // An overlay closed mid-opening reverses from where it got to.
            let shown = ((now - o.opened) / o.dur).clamp(0.0, 1.0);
            self.closing.push((now - (1.0 - shown) * o.dur, o));
        }
        self.hovered.clear();
        true
    }

    /// Follow the editor's document: copy it the first time and whenever it changed, keeping the
    /// screen, the overlays and the scroll offsets that still exist (a deleted screen goes back to
    /// the start). Runtime state (variables set, variants changed) starts over from the edit.
    pub fn sync(&mut self, doc: &Arc<Document>, now: f64) {
        if self.source.as_ref().is_some_and(|s| Arc::ptr_eq(s, doc)) {
            return;
        }
        let first = self.source.is_none();
        self.source = Some(doc.clone());
        let copy = Document::clone(doc);
        self.original = Some(copy.clone());
        self.design = Some(copy);
        let before = self.doc.take();
        self.relayout();
        if first {
            self.arrived = now;
            self.motion = self.motion_times(now);
            return;
        }
        if !doc.contains(self.current) {
            if doc.contains(self.start) {
                self.restart(self.start, now);
            }
            return;
        }
        self.history.retain(|v| doc.contains(v.frame));
        self.overlays.retain(|o| doc.contains(o.id));
        self.closing.retain(|(_, o)| doc.contains(o.id));
        // These hold states of the document before the edit.
        self.temp = None;
        // The edit's variants replace the runtime ones: their swap times no longer apply.
        self.swapped.clear();
        // A transition, a Scroll to or a fling plays on unless what it shows changed: in a live
        // session every batch from the server (and the editor's timeline playing) brings a new
        // copy of the document, mostly with nothing new on the screen.
        if before.as_ref().is_none_or(|old| self.shows_change(old)) {
            self.anim = None;
            self.scroll_anim = None;
            self.stop_scrolling();
        }
        self.scroll.retain(|f, _| doc.contains(*f));
        if let Some(laid) = self.doc.as_ref() {
            let clamped: Vec<(NodeId, (f64, f64))> = self.scroll.iter().map(|(f, s)| (*f, clamp_scroll(*s, self.range(laid, *f)))).collect();
            self.scroll.extend(clamped);
        }
        self.rev += 1;
    }

    /// Lay the document out for the screen: `design` with the presented frame resized to `fit`
    /// when the prototype is responsive (its constraints and auto layout respond), instances
    /// playing their variants' interactions and fixed layers on top.
    pub(super) fn relayout(&mut self) {
        let mut d = self.design.clone();
        if let Some(d) = d.as_mut() {
            if let Some(size) = self.fit {
                figcraft_engine::cmd::proto::respond(d, self.current, size);
            }
            figcraft_engine::proto_run::play_interactions(d);
            raise_fixed(d);
        }
        self.uses_pads = d.as_ref().is_some_and(figcraft_doc::proto::uses_gamepad);
        self.doc = d;
        self.rev += 1;
    }

    /// After an action changed layers of `design` (since `before`): text resizes to what it shows,
    /// instances follow and auto layout reflows, as after an edit on the canvas; then
    /// [`relayout`](Self::relayout).
    pub(super) fn settle(&mut self, before: &Document) {
        if let Some(d) = self.design.as_mut() {
            figcraft_engine::normalize(d, before);
        }
        self.relayout();
    }

    /// Responsive prototypes: resize the presented frame to a screen of `size` (None: frames
    /// keep their size). Lays out again only when it changes.
    pub(super) fn respond_to(&mut self, size: Option<(f64, f64)>) {
        if self.fit != size {
            self.fit = size;
            self.relayout();
        }
    }

    /// The player's document with its animated layers posed ([`step_motion`](Self::step_motion)),
    /// scroll offsets applied and the presented frame sized to the device's screen (cached per
    /// revision).
    pub(crate) fn display(&mut self) -> Option<Document> {
        if let Some((r, d)) = &self.display
            && *r == self.rev
        {
            return Some(d.clone());
        }
        let laid = self.doc.as_ref()?;
        // Posed before scrolling: a pose sets a layer's position in its parent outright.
        let posed = (!self.motion.is_empty()).then(|| {
            let mut d = laid.clone();
            for (scene, t) in &self.motion {
                // A pose only fails on a layer that is gone, which then shows as it is.
                let _ = figcraft_engine::motion::pose(&mut d, *scene, *t);
            }
            d
        });
        let doc = posed.as_ref().unwrap_or(laid);
        let mut d = apply_scroll(doc, &self.scroll);
        if let Some(vp) = self.screen(doc) {
            fit_viewport(&mut d, self.current, vp);
        }
        self.display = Some((self.rev, d.clone()));
        Some(d)
    }

    /// Motion: the frames showing that have a timeline (the presented frame, the overlays and the
    /// ones closing), each at the time `now` is on it. A frame plays it from when it arrived, an
    /// overlay from when it opened, so each visit starts it again.
    fn motion_times(&self, now: f64) -> Vec<(NodeId, f64)> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        let overlays = self.overlays.iter().chain(self.closing.iter().map(|(_, o)| o)).map(|o| (o.id, o.opened));
        std::iter::once((self.current, self.arrived))
            .chain(overlays)
            .filter_map(|(id, since)| Some((id, doc.node(id)?.timeline?.at(now - since))))
            .collect()
    }

    /// Play the frames' timelines on to `now` (a new revision when the time shown on one moves);
    /// true while one still plays, so the player draws again (a timeline that doesn't repeat stops
    /// at its end, posed there).
    pub(super) fn step_motion(&mut self, now: f64) -> bool {
        let times = self.motion_times(now);
        if times != self.motion {
            self.motion = times;
            self.rev += 1;
        }
        let Some(doc) = self.doc.as_ref() else { return false };
        self.motion.iter().any(|(id, t)| doc.node(*id).and_then(|n| n.timeline).is_some_and(|tl| tl.repeat || *t < tl.length()))
    }

    /// Whether the frames showing (the presented one, the overlays and the ones closing) look any
    /// different in the player's document than in `old`, an earlier layout of it. Animated layers
    /// count as their timelines start them: the player poses them on its own clock, whatever the
    /// editor's playhead posed them at.
    fn shows_change(&self, old: &Document) -> bool {
        let Some(new) = self.doc.as_ref() else { return true };
        let at_start = |d: &Document, f: NodeId| {
            let mut d = d.clone();
            let _ = figcraft_engine::motion::pose(&mut d, f, 0.0);
            d
        };
        let overlays = self.overlays.iter().chain(self.closing.iter().map(|(_, o)| o)).map(|o| o.id);
        std::iter::once(self.current).chain(overlays).any(|f| {
            let animated = [old, new].iter().any(|d| d.node(f).is_some_and(|n| n.timeline.is_some()));
            let diff = if animated { change(&at_start(old, f), &at_start(new, f), f) } else { change(old, new, f) };
            diff != Change::Nothing
        })
    }

    /// The player's state for `ui.inspect`.
    pub fn inspect(&self) -> Value {
        let doc = self.doc.as_ref();
        let pan = self.offset(Scroller::View);
        json!({
            "current": self.current,
            "name": doc.and_then(|d| d.node(self.current)).map(|n| n.name.as_str()),
            "start": self.start,
            "history": self.history.iter().map(|v| v.frame).collect::<Vec<_>>(),
            "overlays": self.overlays.iter().map(|o| o.id).collect::<Vec<_>>(),
            "scroll": self.scroll.get(&self.current).map_or([0.0, 0.0], |s| [s.0, s.1]),
            "scrollRange": doc.map(|d| { let r = self.range(d, self.current); [r.0, r.1] }),
            "device": doc.and_then(|d| page_settings(d, self.current).device()).map(|d| d.name),
            "landscape": doc.is_some_and(|d| page_settings(d, self.current).landscape()),
            "viewport": doc.and_then(|d| viewport(d, self.current)).map(|v| [v.0, v.1]),
            "scale": self.view.scale.id(),
            "deviceFrame": self.view.device_frame,
            "comments": self.view.comments,
            "hotspotHints": self.view.hotspot_hints,
            "hotspots": self.hot.iter().map(|(id, r)| json!({"id": id, "rect": [r.min.x, r.min.y, r.max.x, r.max.y]})).collect::<Vec<_>>(),
            "hotspotFlash": self.flash_until > self.clock,
            "waiting": self.waiting.len(),
            "inspect": self.view.inspect,
            "inspected": self.inspected,
            "hideUi": self.view.hide_ui,
            "deviceColor": doc.and_then(|d| page_settings(d, self.current).device_color()).map(|c| c.name),
            "responsive": self.fit.map(|f| [f.0, f.1]),
            "frameSize": doc.and_then(|d| d.node(self.current)).map(|n| [n.width, n.height]),
            "pan": [pan.0, pan.1],
            "panRange": [self.pan_range.0, self.pan_range.1],
            "zoom": self.zoom,
            "flinging": self.fling.is_some(),
            // How long the last display frame's drawing took, and whether the GPU canvas drew it.
            "renderMs": self.render_ms,
            "gpu": self.gpu_state(),
            "gamepad": self.uses_pads,
            "linkNotice": self.link_notice.as_ref().map(|(url, ..)| url),
        })
    }

    /// The GPU canvas for `ui.inspect`: off, on (`refused` says why the last frame went to the
    /// CPU, when it did).
    fn gpu_state(&self) -> Value {
        #[cfg(not(target_arch = "wasm32"))]
        if self.gpu.is_some() {
            return json!({"on": true, "refused": figcraft_gpu::canvas::last_refusal()});
        }
        json!({"on": false})
    }

    pub(super) fn snapshot(&self) -> Option<Snapshot> {
        Some(Snapshot {
            current: self.current,
            doc: self.design.clone()?,
            overlays: self.overlays.clone(),
            history: self.history.clone(),
            scroll: self.scroll.clone(),
            swapped: self.swapped.clone(),
            delays_fired: self.delays_fired.clone(),
        })
    }

    /// Start a transition from the state as it is now; call before changing the state.
    pub(super) fn begin(&mut self, transition: Transition, dur: f64, easing: Easing, now: f64) {
        let Some(from_doc) = self.display() else { return };
        let from_tex = self.textures.get(&self.current).cloned();
        self.anim = if matches!(transition, Transition::Instant) || dur <= 0.0 {
            None
        } else {
            Some(Anim { from_doc, from_frame: self.current, from_tex, transition, start: now, dur, easing, follow: None, region: None })
        };
    }

    fn arrive(&mut self, now: f64) {
        if let Some(doc) = self.doc.as_ref() {
            figcraft_engine::proto_run::remember_sections(doc, self.current, &mut self.sections);
        }
        self.arrived = now;
        // The frame shows its timeline's start straight away (a transition to it ends there).
        self.motion = self.motion_times(now);
        self.delays_fired.clear();
        self.swapped.clear();
        self.waiting.clear();
        self.hovered.clear();
        self.rev += 1;
    }

    /// Show `frame`. It starts scrolled to the top unless `preserve` keeps the scroll position of
    /// the frame being left (as far as `frame` can scroll).
    pub(super) fn go(&mut self, frame: NodeId, transition: Transition, dur: f64, easing: Easing, now: f64, remember: bool, preserve: bool) {
        self.begin(transition, dur, easing, now);
        if remember {
            self.history.push(Visit { frame: self.current, transition, dur, easing });
        }
        let kept = self.scroll.get(&self.current).copied().filter(|_| preserve);
        self.overlays.clear();
        self.scroll.clear();
        self.scroll_anim = None;
        self.stop_scrolling();
        self.pan = None;
        self.temp = None;
        self.current = frame;
        self.relayout();
        if let Some(s) = kept
            && let Some(doc) = self.doc.as_ref()
        {
            let to = clamp_scroll(s, self.range(doc, frame));
            self.scroll.insert(frame, to);
        }
        self.arrive(now);
    }

    /// Start over at `start` with the document as the editor has it.
    pub fn restart(&mut self, start: NodeId, now: f64) {
        self.start = start;
        self.current = start;
        self.sections.clear();
        self.history.clear();
        self.overlays.clear();
        self.scroll.clear();
        self.scroll_anim = None;
        self.stop_scrolling();
        self.pan = None;
        self.anim = None;
        self.temp = None;
        self.design = self.original.clone();
        self.relayout();
        self.arrive(now);
    }

    pub(super) fn revert(&mut self, now: f64) {
        let Some(t) = self.temp.take() else { return };
        // The delays fired during the temporary change: inside an instance it changed the variant
        // of, a key names the temporary variant's interaction, not the restored one's, so drop it;
        // keep the others, and put back the ones the change cleared.
        let changed: Vec<NodeId> = self.swapped.iter().filter(|(i, at)| t.snap.swapped.get(*i) != Some(*at)).map(|(i, _)| *i).collect();
        let restored = &t.snap.doc;
        let during: Vec<(NodeId, usize)> = self.delays_fired.difference(&t.snap.delays_fired).copied().collect();
        let mut fired = t.snap.delays_fired.clone();
        fired.extend(during.into_iter().filter(|(id, _)| !changed.iter().any(|i| i == id || restored.is_ancestor(*i, *id))));
        // A layer the temporary change added is gone again (and its id may be issued anew).
        fired.retain(|(id, _)| restored.contains(*id));
        self.begin(t.transition.reversed(), t.dur, t.easing, now);
        self.current = t.snap.current;
        self.design = Some(t.snap.doc);
        self.relayout();
        self.overlays = t.snap.overlays;
        self.history = t.snap.history;
        self.scroll = t.snap.scroll;
        self.swapped = t.snap.swapped;
        self.delays_fired = fired;
        self.stop_scrolling();
        self.hovered.clear();
        self.rev += 1;
    }
}

/// The soonest "after delay" interaction in `root`'s subtree that hasn't fired yet, and the seconds
/// until it's due (zero or less: due now). Timers start when the screen arrives, an overlay's when
/// it opens.
pub(crate) fn next_delay(p: &Presenter, doc: &Document, root: NodeId, now: f64) -> Option<((NodeId, usize), f64)> {
    let since = p.overlays.last().filter(|o| o.id == root).map_or(p.arrived, |o| o.opened);
    let mut next: Option<((NodeId, usize), f64)> = None;
    for id in doc.subtree(root) {
        let Some(n) = doc.node(id) else { continue };
        for (k, it) in n.interactions.iter().enumerate() {
            if let Trigger::AfterDelay { ms } = it.trigger
                && !p.delays_fired.contains(&(id, k))
            {
                // Inside an instance that changed variant, the timer starts when it did.
                let from = p.swapped.iter().filter(|(inst, _)| doc.is_ancestor(**inst, id)).fold(since, |a, (_, t)| a.max(*t));
                let due = from + f64::from(ms) / 1000.0 - now;
                if next.is_none_or(|(_, d)| due < d) {
                    next = Some(((id, k), due));
                }
            }
        }
    }
    next
}
