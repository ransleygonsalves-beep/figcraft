//! A note at the top of the canvas while a team file's pictures are still arriving from its
//! server, so a space waiting for its picture (drawn grey) doesn't read as missing.

use crate::{FigApp, a11y, i18n, theme};

/// Show the note over the canvas while pictures of the file in front are on their way.
pub fn show(app: &FigApp, ui: &egui::Ui) {
    let left = app.session.live_pictures_loading();
    if left == 0 {
        return;
    }
    let t = theme::Tokens::get(ui.ctx());
    let text = i18n::trn("Loading pictures… {n} left", left, &[]);
    let top = app.canvas.rect.center_top() + egui::vec2(0.0, 12.0);
    egui::Area::new(egui::Id::unique("pictures-loading"))
        .fixed_pos(top)
        .pivot(egui::Align2::CENTER_TOP)
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            let resp = egui::Frame::NONE
                .fill(t.panel)
                .stroke(egui::Stroke::new(1.0, t.border))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(12.0).color(t.text_secondary));
                        ui.label(egui::RichText::new(&text).font(theme::regular(12.0)).color(t.text_secondary));
                    });
                })
                .response;
            a11y::status(&resp, &text, i18n::tr("Pictures in this file appear as they arrive from the team's server"));
        });
}
