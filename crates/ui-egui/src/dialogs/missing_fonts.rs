//! The Missing fonts window (#752): the fonts a file uses that aren't installed, whose text is
//! drawn in a fallback font. It opens by itself after the user opens a file that has any (once
//! the installed fonts are indexed and any import report is closed), and from Text ▸ Missing fonts.
//!
//! A family the font store has (Google Fonts, Noto) gets a Download button (#754): the first
//! one asks the user to turn downloading on, then `font.download` installs it on a thread of its
//! own, and once it's installed the file's text fits the real font and the family leaves the list.
//!
//! In the browser with a font folder (`figcraft_engine::fonts::web_store`) a Google Fonts family
//! loads by itself as text uses it, so the window lists only the families that can't: those the
//! folder hasn't, those whose download failed, and those over 20 MB, whose Download asks first.

use egui::RichText;
use figcraft_engine::fonts::{Download, Missing, allow_downloads, downloads, downloads_allowed, loads_by_itself, missing, size_to_ask};
use serde_json::{Value, json};

use crate::FigApp;
use crate::i18n::{tr, trf, trn};
use crate::theme::{Tokens, regular};

#[derive(Clone, Debug)]
pub struct Shown {
    /// The document it lists: the window goes when that document closes.
    pub uid: u64,
    pub families: Vec<Missing>,
    /// Asked for before the installed fonts were indexed: the list comes once they are.
    pub indexing: bool,
    /// The family whose Download asks the user to turn downloading fonts on.
    pub consent: Option<String>,
    /// The family whose Download asks the user first because it is large (the browser).
    pub large: Option<String>,
}

impl Shown {
    pub fn new(uid: u64, families: Vec<Missing>, indexing: bool) -> Self {
        Self { uid, families, indexing, consent: None, large: None }
    }

    pub fn inspect(&self) -> Value {
        let mut v = json!({
            "families": self.families.iter().map(|m| json!({"family": m.family, "layers": m.layers, "source": m.source})).collect::<Vec<_>>(),
            "indexing": self.indexing,
            "consent": self.consent,
        });
        // Only the browser asks about a large family: listed only while it does.
        if let Some(large) = &self.large {
            v["large"] = json!(large);
        }
        v
    }
}

/// After the user opened a file, or imported pages into one (results with a `summary`; not a
/// placed image or SVG, a file that was open already, or Clear recent): look for missing fonts in
/// it once that can be told ([`show`]). In the browser only with a font folder: without one it
/// has only its built-in fonts.
pub fn check_later(app: &mut FigApp, command: &str, result: Option<&Value>) {
    if (!cfg!(target_arch = "wasm32") || downloads_allowed())
        && matches!(command, "file.open" | "file.openRecent" | "file.import")
        && result.is_some_and(|r| r.get("summary").is_some())
        && let Ok(ds) = app.session.ds()
    {
        app.ui.font_checks.push(ds.uid);
    }
}

/// The window for document `uid`, listing what it misses (even nothing, when asked for).
fn list(app: &mut FigApp, uid: u64) -> Option<Vec<Missing>> {
    let ds = app.session.docs.iter().find(|d| d.uid == uid)?;
    // A family that loads by itself as text uses it isn't listed, unless its download failed.
    let jobs = downloads();
    let failed = |family: &str| jobs.iter().any(|(f, d)| f.eq_ignore_ascii_case(family) && matches!(d, Download::Failed(_)));
    let families: Vec<Missing> = missing(&ds.doc).into_iter().filter(|m| !loads_by_itself(&m.family) || failed(&m.family)).collect();
    let (consent, large) = app.ui.missing_fonts.as_mut().filter(|m| m.uid == uid).map(|m| (m.consent.take(), m.large.take())).unwrap_or_default();
    app.ui.missing_fonts = Some(Shown { consent, large, ..Shown::new(uid, families.clone(), false) });
    Some(families)
}

/// Text ▸ Missing fonts (`dialog.missingFonts`): the window for the file in front.
pub fn request(app: &mut FigApp) {
    let Ok(uid) = app.session.ds().map(|d| d.uid) else { return };
    if figcraft_text::installed_fonts_known() {
        list(app, uid);
    } else {
        app.ui.missing_fonts = Some(Shown::new(uid, Vec::new(), true));
    }
}

pub fn show(app: &mut FigApp, ctx: &egui::Context) {
    finish_downloads(app, ctx);
    list_when_known(app);
    let Some(shown) = &app.ui.missing_fonts else { return };
    let t = Tokens::get(ctx);
    let mut open = true;
    let mut clicks = Clicks::default();
    crate::dialogs::window(tr("Missing fonts"), ctx).open(&mut open).show(ctx, |ui| clicks = body(ui, &t, shown));
    let close = !open || clicks.close;
    act(app, clicks);
    if close {
        app.ui.missing_fonts = None;
    }
}

/// Lists the fonts of a window that waits for the installed fonts to be indexed, and of a file
/// opened since, once they are; a window whose file closed goes.
fn list_when_known(app: &mut FigApp) {
    // Whether the installed fonts are indexed is asked only while a list waits for it.
    let waiting = app.ui.missing_fonts.as_ref().filter(|m| m.indexing).map(|m| m.uid);
    if (waiting.is_some() || !app.ui.font_checks.is_empty()) && figcraft_text::installed_fonts_known() {
        if let Some(uid) = waiting {
            list(app, uid);
        }
        if !app.ui.font_checks.is_empty() && app.ui.import_report.is_none() && app.ui.missing_fonts.is_none() {
            let uid = app.ui.font_checks.remove(0);
            if list(app, uid).is_some_and(|f| f.is_empty()) {
                app.ui.missing_fonts = None;
            }
        }
    }
    if app.ui.missing_fonts.as_ref().is_some_and(|m| !app.session.docs.iter().any(|d| d.uid == m.uid)) {
        app.ui.missing_fonts = None;
    }
}

/// What the user clicked in the window this frame.
#[derive(Default)]
struct Clicks {
    /// The family whose Download (or Try again) was clicked.
    download: Option<String>,
    /// The answer to the consent prompt.
    consent: Option<bool>,
    /// The answer to the large family prompt.
    large: Option<bool>,
    close: bool,
}

fn body(ui: &mut egui::Ui, t: &Tokens, shown: &Shown) -> Clicks {
    let mut clicks = Clicks::default();
    ui.set_width(380.0);
    if shown.indexing {
        ui.label(tr("Checking the fonts installed on this computer…"));
    } else if shown.families.is_empty() {
        ui.label(tr("All the fonts this file uses are installed"));
    } else {
        ui.label(
            RichText::new(tr(
                "This file uses fonts that aren't installed on this computer. Their text is drawn in a fallback font until you install them.",
            ))
            .color(t.text_secondary)
            .font(regular(11.0)),
        );
        ui.add_space(6.0);
        let jobs = downloads();
        egui::ScrollArea::vertical().id_salt("missing_fonts").max_height(260.0).show(ui, |ui| {
            for m in &shown.families {
                let job = jobs.iter().find(|(f, _)| f.eq_ignore_ascii_case(&m.family)).map(|(_, d)| d);
                if row(ui, t, m, job) {
                    clicks.download = Some(m.family.clone());
                }
            }
        });
    }
    if shown.consent.is_some() {
        clicks.consent = consent_prompt(ui, t);
    }
    if let Some(family) = &shown.large {
        clicks.large = large_prompt(ui, t, family, size_to_ask(family).unwrap_or_default());
    }
    ui.add_space(12.0);
    clicks.close = crate::widgets::button(ui, tr("Close"), true, true).clicked();
    clicks
}

/// Download starts at once while downloading is on, else asks the user first; their Allow turns
/// it on (the only place that does) and starts it. A large family (the browser) asks first too.
fn act(app: &mut FigApp, clicks: Clicks) {
    if let Some(family) = clicks.download {
        if size_to_ask(&family).is_some() {
            if let Some(shown) = app.ui.missing_fonts.as_mut() {
                shown.large = Some(family);
            }
        } else if downloads_allowed() {
            start(app, &family);
        } else if let Some(shown) = app.ui.missing_fonts.as_mut() {
            shown.consent = Some(family);
        }
    }
    if let Some(load) = clicks.large
        && let Some(family) = app.ui.missing_fonts.as_mut().and_then(|m| m.large.take())
        && load
    {
        start(app, &family);
    }
    let Some(allow) = clicks.consent else { return };
    let Some(family) = app.ui.missing_fonts.as_mut().and_then(|m| m.consent.take()) else { return };
    if allow {
        match allow_downloads() {
            Ok(()) => start(app, &family),
            Err(e) => app.show_error(e),
        }
    }
}

/// One missing family: its name, where the file uses it, and for a family the font store has,
/// where it comes from and its Download button (its progress while it downloads, and why it
/// failed). Returns whether Download was clicked.
fn row(ui: &mut egui::Ui, t: &Tokens, m: &Missing, job: Option<&Download>) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(&m.family).strong());
        let used = if m.layers == 0 { tr("only in a text style or variable").to_string() } else { trn("{n} text layers", m.layers, &[]) };
        ui.label(RichText::new(used).color(t.text_secondary));
        let Some(source) = &m.source else { return };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            match job {
                Some(Download::Running { done, total }) => {
                    let percent = if *total == 0 { 0 } else { done.saturating_mul(100) / total };
                    ui.label(RichText::new(trf("Downloading… {percent}%", &[("percent", &percent)])).color(t.text_secondary));
                }
                Some(Download::Installed) => {}
                Some(Download::Failed(_)) => clicked = crate::widgets::button(ui, tr("Try again"), false, true).clicked(),
                None => clicked = crate::widgets::button(ui, tr("Download"), false, true).clicked(),
            }
            ui.label(RichText::new(source).color(t.text_tertiary).font(regular(11.0)));
        });
    });
    if let Some(Download::Failed(error)) = job {
        ui.add(egui::Label::new(RichText::new(error).color(t.danger).font(regular(11.0))).wrap());
    }
    clicked
}

/// Asks the user to turn downloading fonts on (the setting every Craft app shares): `Some(true)`
/// when they allow it, `Some(false)` for Not now.
pub(crate) fn consent_prompt(ui: &mut egui::Ui, t: &Tokens) -> Option<bool> {
    ui.add_space(10.0);
    crate::widgets::separator(ui);
    ui.add_space(6.0);
    ui.label(RichText::new(tr("Allow downloading fonts?")).strong());
    ui.add(
        egui::Label::new(
            RichText::new(tr(
                "Free fonts come from Google Fonts and Noto, through jsDelivr and GitHub. Each file is checked against the font index before it is installed into the font folder the Craft apps share. Nothing is downloaded until you allow it.",
            ))
            .color(t.text_secondary)
            .font(regular(11.0)),
        )
        .wrap(),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if crate::widgets::button(ui, tr("Allow and download"), true, true).clicked() {
            Some(true)
        } else if crate::widgets::button(ui, tr("Not now"), false, true).clicked() {
            Some(false)
        } else {
            None
        }
    })
    .inner
}

/// Asks the user before a family over 20 MB loads (the browser, where nothing else asks):
/// `Some(true)` when they load it, `Some(false)` for Not now.
pub(crate) fn large_prompt(ui: &mut egui::Ui, t: &Tokens, family: &str, size: u64) -> Option<bool> {
    ui.add_space(10.0);
    crate::widgets::separator(ui);
    ui.add_space(6.0);
    ui.label(RichText::new(trf("Load {family}?", &[("family", &family)])).strong());
    let size = crate::widgets::byte_size(size);
    ui.add(
        egui::Label::new(
            RichText::new(trf(
                "Its files total {size}, from your team's server. They are kept in this browser, so the next time it loads at once.",
                &[("size", &size)],
            ))
            .color(t.text_secondary)
            .font(regular(11.0)),
        )
        .wrap(),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if crate::widgets::button(ui, tr("Load font"), true, true).clicked() {
            Some(true)
        } else if crate::widgets::button(ui, tr("Not now"), false, true).clicked() {
            Some(false)
        } else {
            None
        }
    })
    .inner
}

fn start(app: &mut FigApp, family: &str) {
    app.run("font.download", json!({"family": family}));
}

/// A download that finished fits the open file's text to its font (`font.download` again) and
/// leaves the list; one under way repaints the window as it progresses.
fn finish_downloads(app: &mut FigApp, ctx: &egui::Context) {
    let jobs = downloads();
    for (family, _) in jobs.iter().filter(|(_, d)| *d == Download::Installed) {
        start(app, family);
        if let Some(uid) = app.ui.missing_fonts.as_ref().filter(|m| !m.indexing).map(|m| m.uid) {
            list(app, uid);
        }
    }
    if jobs.iter().any(|(_, d)| matches!(d, Download::Running { .. })) {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}
