use figcraft_engine::fonts::{Offer, catalog};

use super::{Align2, CornerRadius, Icon, Id, Rect, Sense, Tokens, Ui, icons, pos2, regular, semibold, tr, trf, vec2, widgets};

// ---- Font picker ----

const RECENT_KEY: &str = "figcraft_recent_fonts";

const ROW: f32 = 26.0;

/// The font list's tallest (it scrolls past that).
const LIST_HEIGHT: f32 = 380.0;

/// Return the persisted list of recently used font families.
fn recent_families(ctx: &egui::Context) -> Vec<String> {
    ctx.data_mut(|d| d.get_persisted::<Vec<String>>(Id::unique(RECENT_KEY))).unwrap_or_default()
}

/// Remember a font family at the front of the recent list, removing an earlier
/// case-insensitive match and keeping at most eight entries.
pub(crate) fn remember_family(ctx: &egui::Context, family: &str) {
    ctx.data_mut(|d| {
        let v = d.get_persisted_mut_or_default::<Vec<String>>(Id::unique(RECENT_KEY));
        v.retain(|f| !f.eq_ignore_ascii_case(family));
        v.insert(0, family.to_string());
        v.truncate(8);
    });
}

enum PickRow {
    Header(&'static str),
    Family(String),
    /// A family the font store has that isn't installed: picking it downloads it.
    Offer(Offer),
}

impl PickRow {
    /// The family a row picks or downloads (Up and Down step over the rest).
    fn family(&self) -> Option<&str> {
        match self {
            Self::Family(f) => Some(f),
            Self::Offer(o) => Some(&o.family),
            Self::Header(_) => None,
        }
    }

    /// What picking the row does.
    fn pick(&self) -> Option<FontPick> {
        match self {
            Self::Family(f) => Some(FontPick { picked: Some(f.clone()), ..FontPick::default() }),
            Self::Offer(o) => Some(FontPick { download: Some(o.family.clone()), ..FontPick::default() }),
            Self::Header(_) => None,
        }
    }
}

/// What the family list did this frame.
#[derive(Default)]
pub(crate) struct FontPick {
    /// The family clicked, or the one Enter picked.
    pub picked: Option<String>,
    /// The not-installed family clicked, or the one Enter picked: the caller downloads it.
    pub download: Option<String>,
    /// The family Up and Down are on (Enter picks it).
    pub highlighted: Option<String>,
    /// The family the pointer is over (the caller previews it on the canvas).
    pub hovered: Option<String>,
}

/// The most the font menu is tall (its search field and the "Apply variable" row above the list
/// included); the list scrolls past that.
const MENU_HEIGHT: f32 = LIST_HEIGHT + 40.0;

/// What the menu's header worked out for its list.
#[derive(Default)]
struct Header {
    rows: Vec<PickRow>,
    /// The row Up and Down are on.
    hi: Option<usize>,
    /// The rows Up and Down moved this frame (the list scrolls to the row they are on).
    step: i64,
    /// What Enter picked.
    entered: Option<FontPick>,
}

/// The searchable family menu under `anchor`: click a family, or step through it with Up and Down
/// and press Enter. Hovering a family previews it on the canvas (closing without picking restores
/// the original). `before_search` draws the rows above the search field and returns true when one
/// of them handled the menu (it closed it). None while the menu is closed.
///
/// The search field and those rows stay in place; only the list scrolls. Headers ("Recent",
/// "All fonts") are as tall as family rows, so the list is uniform and virtualised.
///
/// With `offers`, the families the font store has that aren't installed follow under "Google
/// Fonts and Noto"; picking one reports it as [`FontPick::download`].
pub(crate) fn font_picker(
    ui: &Ui,
    anchor: &egui::Response,
    current: Option<&str>,
    width: f32,
    offers: bool,
    before_search: impl FnOnce(&mut Ui) -> bool,
) -> Option<FontPick> {
    let t = Tokens::get(ui.ctx());
    let just_opened = anchor.clicked();
    let hi_id = Id::unique("font_highlight");
    let q_id = Id::unique("font_query");
    let search_id = Id::unique("font_search");
    craft_ui::combo::Menu::new(ui, anchor)
        .height(MENU_HEIGHT)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .style(crate::right::menu_style)
        .show_rows_with_header(
            |ui| {
                // The menu is at least `width` wide, even under a narrower field.
                ui.set_min_width(width);
                if before_search(ui) {
                    return Header::default();
                }
                let mut q: String = ui.data(|d| d.get_temp(q_id)).unwrap_or_default();
                if just_opened {
                    q.clear();
                    ui.data_mut(|d| d.remove::<(String, usize)>(hi_id));
                }
                // Taken before the search field sees them (it would move its cursor).
                let step = ui.input_mut(|i| {
                    i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) as i64
                        - i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) as i64
                });
                let (field, _) = ui.allocate_exact_size(vec2(ui.available_width(), widgets::FIELD_H), egui::Sense::hover());
                let search = widgets::search_box(ui, field, search_id, &mut q, tr("Search fonts"));
                if just_opened {
                    search.request_focus();
                }
                ui.data_mut(|d| d.insert_temp(q_id, q.clone()));
                let ql = q.trim().to_lowercase();
                let all = figcraft_text::family_names();
                let matches: Vec<String> = all.iter().filter(|f| ql.is_empty() || f.to_lowercase().contains(&ql)).cloned().collect();
                let mut rows: Vec<PickRow> = Vec::new();
                if ql.is_empty() {
                    let recent: Vec<String> =
                        recent_families(ui.ctx()).into_iter().filter(|f| all.iter().any(|a| a.eq_ignore_ascii_case(f))).collect();
                    if !recent.is_empty() {
                        rows.push(PickRow::Header(tr("Recent")));
                        rows.extend(recent.into_iter().map(PickRow::Family));
                        rows.push(PickRow::Header(tr("All fonts")));
                    }
                }
                let offered = if offers { catalog(&ql) } else { Vec::new() };
                if matches.is_empty() && offered.is_empty() {
                    widgets::label(ui, tr("No fonts match"), t.text_tertiary);
                    return Header::default();
                }
                rows.extend(matches.into_iter().map(PickRow::Family));
                if !offered.is_empty() {
                    // The browser offers only Google Fonts (the page's font folder).
                    let header = if cfg!(target_arch = "wasm32") { tr("Google Fonts") } else { tr("Google Fonts and Noto") };
                    rows.push(PickRow::Header(header));
                    rows.extend(offered.into_iter().map(PickRow::Offer));
                }
                let family = |i: usize| rows.get(i).and_then(PickRow::family);
                // A new search starts again; the first step starts from the current family.
                let mut hi = ui.data(|d| d.get_temp::<(String, usize)>(hi_id)).filter(|(hq, _)| *hq == q).map(|(_, i)| i);
                if step != 0 {
                    let next = |i: usize| if step > 0 { i.checked_add(1) } else { i.checked_sub(1) };
                    let mut from = hi
                        .or_else(|| rows.iter().rposition(|r| matches!(r, PickRow::Family(f) if current.is_some_and(|c| c.eq_ignore_ascii_case(f)))));
                    for _ in 0..step.unsigned_abs() {
                        let mut at = match from {
                            Some(i) => next(i),
                            None if step > 0 => Some(0),
                            None => rows.len().checked_sub(1),
                        };
                        // Past the headers; at either end it stays where it was.
                        while let Some(i) = at.filter(|i| *i < rows.len() && family(*i).is_none()) {
                            at = next(i);
                        }
                        if let Some(i) = at.filter(|i| family(*i).is_some()) {
                            from = Some(i);
                            hi = Some(i);
                        }
                    }
                }
                match hi {
                    Some(i) => ui.data_mut(|d| {
                        d.insert_temp(hi_id, (q.clone(), i));
                    }),
                    None => ui.data_mut(|d| d.remove::<(String, usize)>(hi_id)),
                }
                let mut entered = None;
                if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    entered = hi.and_then(|i| rows.get(i)).and_then(PickRow::pick).or_else(|| rows.iter().find_map(PickRow::pick));
                    ui.close();
                }
                Header { rows, hi, step, entered }
            },
            ROW,
            |h| h.rows.len(),
            |ui, range, h| {
                if let Some(pick) = h.entered {
                    return pick;
                }
                if let (Some(i), true) = (h.hi, h.step != 0) {
                    // Scrolled just enough to show the row Up or Down moved to; it may be out of
                    // the range laid out, so its rect comes from the list's top.
                    let stride = ROW + ui.spacing().item_spacing.y;
                    let top = ui.max_rect().top() - range.start as f32 * stride + i as f32 * stride;
                    ui.scroll_to_rect(Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(ui.max_rect().width(), ROW)), None);
                }
                let mut budget = 4;
                let mut picked = None;
                let mut download = None;
                let mut hovered_family = None;
                let hi = h.hi;
                for (i, r) in h.rows.iter().enumerate().skip(range.start).take(range.len()) {
                    let w = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW), if r.family().is_some() { Sense::click() } else { Sense::hover() });
                    match r {
                        PickRow::Header(label) => {
                            ui.painter().text(pos2(rect.min.x + 8.0, rect.center().y), Align2::LEFT_CENTER, *label, semibold(10.5), t.text_secondary);
                        }
                        PickRow::Family(f) => {
                            let hovered = resp.hovered() || hi == Some(i);
                            if hovered {
                                ui.painter().rect_filled(rect, CornerRadius::same(5), t.accent);
                            }
                            let col = if hovered { t.accent_on } else { t.text };
                            if current.is_some_and(|c| c.eq_ignore_ascii_case(f)) {
                                icons::paint(
                                    ui.painter(),
                                    Rect::from_center_size(pos2(rect.min.x + 10.0, rect.center().y), vec2(12.0, 12.0)),
                                    Icon::Check,
                                    col,
                                );
                            }
                            let text_min = pos2(rect.min.x + 22.0, rect.min.y);
                            match crate::font_preview::family(ui.ctx(), f, 13.0, &mut budget) {
                                Some(tex) => {
                                    crate::font_preview::paint(
                                        ui.painter(),
                                        &tex,
                                        pos2(text_min.x, rect.center().y),
                                        rect.max.x - text_min.x - 6.0,
                                        ROW,
                                        col,
                                    );
                                }
                                None => {
                                    ui.painter().text(pos2(text_min.x, rect.center().y), Align2::LEFT_CENTER, f, regular(12.0), col);
                                }
                            }
                            if resp.clicked() {
                                picked = Some(f.clone());
                                ui.close();
                            }
                            if resp.hovered() {
                                hovered_family = Some(f.clone());
                            }
                        }
                        // Not installed: its name in the UI font (there's no face to preview it
                        // in) and what it costs to download; hovering previews nothing.
                        PickRow::Offer(o) => {
                            let hovered = resp.hovered() || hi == Some(i);
                            if hovered {
                                ui.painter().rect_filled(rect, CornerRadius::same(5), t.accent);
                            }
                            let size = widgets::byte_size(o.size);
                            let name_clip = Rect::from_min_max(rect.min, pos2(rect.max.x - 64.0, rect.max.y));
                            ui.painter().with_clip_rect(name_clip).text(
                                pos2(rect.min.x + 22.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                &o.family,
                                regular(12.0),
                                if hovered { t.accent_on } else { t.text },
                            );
                            ui.painter().text(
                                pos2(rect.max.x - 8.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                &size,
                                regular(11.0),
                                if hovered { t.accent_on } else { t.text_secondary },
                            );
                            let source = o.source.clone().unwrap_or_default();
                            resp.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    true,
                                    trf("{family}: download {size} from {source}", &[("family", &o.family), ("size", &size), ("source", &source)]),
                                )
                            });
                            if resp.clicked() {
                                download = Some(o.family.clone());
                                ui.close();
                            }
                        }
                    }
                }
                let highlighted = hi.and_then(|i| match h.rows.get(i) {
                    Some(PickRow::Family(f)) => Some(f.clone()),
                    _ => None,
                });
                FontPick { highlighted, picked, download, hovered: hovered_family }
            },
        )
}
