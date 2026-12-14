//! A note at the bottom of the canvas while a file is being saved on a thread of its own (Save,
//! auto-save), with a bar that fills as it's written, so a large file's save isn't a mystery.

use crate::{FigApp, a11y, i18n, theme};

/// Show the note over the canvas while a file of this window is being saved.
pub fn show(app: &FigApp, ui: &egui::Ui) {
    let Some(saving) = app.ui.saving.iter().find(|s| app.shows(s.uid)) else { return };
    let t = theme::Tokens::get(ui.ctx());
    let fraction = saving.progress.fraction();
    let text = match fraction {
        Some(f) => i18n::trf("Saving {name}… {percent}%", &[("name", &saving.name), ("percent", &((f * 100.0).floor() as u32))]),
        None => i18n::trf("Saving {name}…", &[("name", &saving.name)]),
    };
    let bottom = app.canvas.rect.center_bottom() - egui::vec2(0.0, 72.0);
    egui::Area::new(egui::Id::unique("saving-note"))
        .fixed_pos(bottom)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            let resp = egui::Frame::NONE
                .fill(t.panel)
                .stroke(egui::Stroke::new(1.0, t.border))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(260.0);
                    ui.label(egui::RichText::new(&text).font(theme::regular(12.0)).color(t.text));
                    ui.add_space(6.0);
                    // Before anything is written (the thumbnail comes first), or with no size to go
                    // by, the bar only says it's busy.
                    let bar = egui::ProgressBar::new(fraction.unwrap_or(0.0)).desired_height(6.0).fill(t.accent).animate(fraction.is_none());
                    ui.add(bar);
                })
                .response;
            a11y::status(&resp, &text, i18n::tr("The file is being saved; you can keep working"));
        });
}
