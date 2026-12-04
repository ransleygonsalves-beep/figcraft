//! The team sign-in screen: a page that serves the browser build for one team's server
//! (`<meta name="figcraft-sign-in" content="required">`, see `docs/server.md`) shows it in place of
//! the home screen and the editor until you are signed in to that server. One card signs in, makes
//! an account with an admin's invite, or sets a new password with a reset code; it sends the same
//! `account.*` commands as Home ▸ Online ▸ Your team's server ([`crate::accounts::Form`]), and the
//! server's refusal shows under the fields instead of as a toast. Once signed in, Home ▸ Online
//! shows the team's files; signing out (or a session the server ended) brings the card back.
//!
//! The page may brand the card with its own logo and name (`figcraft-brand-logo`,
//! `figcraft-brand-name`): the browser shell fetches the logo and hands it over with [`set_logo`].

use egui::{Align2, Color32, CornerRadius, Id, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use figcraft_engine::accounts::SignedIn;
use figcraft_engine::online::{same_server, server_host};
use serde_json::{Value, json};

use super::Section;
use crate::FigApp;
use crate::a11y;
use crate::accounts::Form;
use crate::i18n::{tr, tr_noop, trf};
use crate::theme::{Tokens, regular, semibold};

/// The card's width, and the least it shrinks to in a narrow window.
const CARD_W: f32 = 400.0;
const MIN_CARD_W: f32 = 280.0;
/// The card's padding (less in a window narrower than the card).
const PAD: f32 = 40.0;
const NARROW_PAD: f32 = 24.0;
/// Less padding under the last row than around the rest.
const BOTTOM_PAD_LESS: f32 = 8.0;
/// Between the card's groups (logo, title, fields, button, links), and between two fields.
const GROUP_GAP: f32 = 24.0;
const FIELD_GAP: f32 = 16.0;
/// A field's and the button's height.
const INPUT_H: f32 = 36.0;
/// The brand logo's width (its height keeps its proportions, at most `LOGO_MAX_H`).
pub const LOGO_W: f32 = 168.0;
const LOGO_MAX_H: f32 = 96.0;
/// Room kept for the logo while it loads, so the card doesn't jump much when it arrives.
const LOGO_LOADING_H: f32 = 40.0;
/// The footer's row at the bottom of the page.
const FOOTER_H: f32 = 40.0;
/// The largest logo picture read (either side, in pixels) and file (bytes).
const MAX_LOGO_SIDE: u32 = 4096;
pub const MAX_LOGO_BYTES: usize = 4 << 20;
/// The commands the card sends: while one is on its way the button is busy.
const COMMANDS: [&str; 3] = ["account.signIn", "account.join", "account.reset"];

const EMAIL: &str = tr_noop("Email");
const EMAIL_HINT: &str = tr_noop("name@company.com");
const PASSWORD: &str = tr_noop("Password");
const INVITE_CODE: &str = tr_noop("Invite code");
const YOUR_NAME: &str = tr_noop("Your name");
const CHOOSE_PASSWORD: &str = tr_noop("Choose a password");
const RESET_CODE: &str = tr_noop("Reset code");
const NEW_PASSWORD: &str = tr_noop("New password");

/// The team a page signs in to: its server, and how the page brands the card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Team {
    /// The team's server (`ws://` or `wss://`).
    pub server: String,
    /// The page's name for the workspace, under the title ("Kilowott design workspace").
    pub brand_name: Option<String>,
    /// Where the page's logo is (a URL relative to the page), fetched by the browser shell.
    pub logo_url: Option<String>,
}

/// Which form the card shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    SignIn,
    /// Making an account with an admin's invite code.
    Invite,
    /// Choosing a new password with a reset code an admin made.
    Reset,
}

impl Mode {
    /// The form `form` is.
    pub fn of(form: &Form) -> Mode {
        if form.reset {
            Mode::Reset
        } else if form.invite {
            Mode::Invite
        } else {
            Mode::SignIn
        }
    }

    /// The id `ui.inspect` shows.
    pub fn id(self) -> &'static str {
        match self {
            Mode::SignIn => "signIn",
            Mode::Invite => "invite",
            Mode::Reset => "reset",
        }
    }
}

/// The field that takes the keyboard on the next frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    /// The card's first field (it just showed, or switched forms).
    First,
    /// The password (the server refused it).
    Password,
}

/// The brand logo: none named, on its way, ready to draw, or not usable (the FigCraft name shows).
#[derive(Clone, Default)]
pub enum Logo {
    #[default]
    None,
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

/// UI state of the sign-in screen.
pub struct SignInUi {
    /// Team mode: the page asks for a sign-in to this team's server (`None`: the app as usual).
    pub team: Option<Team>,
    /// What is typed in the card; its `server` is the team's.
    pub form: Form,
    /// Why the server said no, shown under the fields.
    pub error: Option<String>,
    pub logo: Logo,
    focus: Option<Focus>,
    /// The card's height last frame (it is centred with it).
    card_h: f32,
    /// The frame the card last drew in (a gap means it shows again: the first field takes the keyboard).
    drawn: Option<u64>,
}

impl Default for SignInUi {
    fn default() -> Self {
        Self { team: None, form: Form::default(), error: None, logo: Logo::None, focus: None, card_h: 440.0, drawn: None }
    }
}

impl SignInUi {
    /// Show form `mode`: the email and name stay, the secrets and the last error go, and its first
    /// field takes the keyboard.
    pub fn switch(&mut self, mode: Mode) {
        self.form.invite = mode == Mode::Invite;
        self.form.reset = mode == Mode::Reset;
        self.form.password.clear();
        self.form.code.clear();
        self.error = None;
        self.focus = Some(Focus::First);
    }
}

/// Whether the sign-in screen shows: in team mode, while none of `accounts` is for the team's
/// server (never signed in, signed out, or a session the server ended, which the engine forgets).
pub fn needed(team: Option<&Team>, accounts: &[SignedIn]) -> bool {
    team.is_some_and(|t| !accounts.iter().any(|a| same_server(&a.server, &t.server)))
}

/// [`needed`] for the app.
pub fn required(app: &FigApp) -> bool {
    needed(app.ui.sign_in.team.as_ref(), &app.session.prefs.accounts)
}

/// The card can be sent: every field the server needs is filled in and nothing is on its way.
pub fn can_send(form: &Form, busy: bool) -> bool {
    !busy && form.ready()
}

/// A sign-in, invite or reset is on its way to the server.
fn busy(app: &FigApp) -> bool {
    COMMANDS.iter().any(|c| app.session.waiting_for(c))
}

/// Put the app in team mode for `team`: the sign-in screen shows until you are signed in to its
/// server, and the home screen opens on Recents, as every launch does. The logo, when the page
/// names one, is on its way ([`set_logo`]).
pub fn enter(app: &mut FigApp, team: Team) {
    app.ui.sign_in.logo = if team.logo_url.is_some() { Logo::Loading } else { Logo::None };
    app.ui.sign_in.form = Form { server: team.server.clone(), ..Form::default() };
    app.ui.home_view.section = Section::Recents;
    app.ui.sign_in.team = Some(team);
}

/// The logo the page named arrived (its file's bytes) or couldn't be fetched (why): it shows on the
/// card, or the FigCraft name shows instead and the reason goes to the log.
pub fn set_logo(app: &mut FigApp, ctx: &egui::Context, got: Result<Vec<u8>, String>) {
    let image = got.and_then(|bytes| logo_image(&bytes, LOGO_W * ctx.pixels_per_point()));
    app.ui.sign_in.logo = match image {
        Ok(image) => Logo::Ready(ctx.load_texture("team-brand-logo", image, egui::TextureOptions::LINEAR)),
        Err(why) => {
            log::warn!("the brand logo isn't shown: {}", why.escape_debug());
            Logo::Failed
        }
    };
    ctx.request_repaint();
}

/// A logo file as a picture: PNG, JPEG, WebP, GIF or BMP as it is, an SVG drawn `width_px` wide.
pub fn logo_image(bytes: &[u8], width_px: f32) -> Result<egui::ColorImage, String> {
    if bytes.len() > MAX_LOGO_BYTES {
        return Err(format!("the logo file is larger than {MAX_LOGO_BYTES} bytes"));
    }
    if std::str::from_utf8(bytes).is_ok_and(figcraft_engine::looks_like_svg) {
        return svg_image(bytes, width_px);
    }
    let (w, h) = reader(bytes)?.into_dimensions().map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || w > MAX_LOGO_SIDE || h > MAX_LOGO_SIDE {
        return Err(format!("the logo is {w} × {h} pixels (at most {MAX_LOGO_SIDE} a side)"));
    }
    let rgba = reader(bytes)?.decode().map_err(|e| e.to_string())?.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

/// A reader of the picture in `bytes`, its format guessed from them.
fn reader(bytes: &[u8]) -> Result<image::ImageReader<std::io::Cursor<&[u8]>>, String> {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())
}

/// An SVG logo drawn `width_px` wide (at most [`MAX_LOGO_SIDE`] tall), through the app's own SVG
/// import and renderer.
fn svg_image(bytes: &[u8], width_px: f32) -> Result<egui::ColorImage, String> {
    use base64::Engine as _;
    let mut session = figcraft_engine::Session::empty();
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    session.execute("file.open", &json!({"name": "logo.svg", "data": data})).map_err(|e| e.to_string())?;
    let doc = session.doc().map_err(|e| e.to_string())?;
    let page = doc.first_page().and_then(|p| doc.node(p)).ok_or("the logo has no page")?;
    let layers = page.children.clone();
    let bounds = layers.iter().filter_map(|id| figcraft_render::export_bounds(doc, *id)).reduce(|a, b| a.union(b)).ok_or("the logo is empty")?;
    if !(bounds.width() > 0.0 && bounds.height() > 0.0) {
        return Err("the logo is empty".into());
    }
    let scale = (f64::from(width_px.max(1.0)) / bounds.width()).min(f64::from(MAX_LOGO_SIDE) / bounds.height());
    let pix = figcraft_render::render_area(doc, &layers, bounds, scale).ok_or("the logo couldn't be drawn")?;
    Ok(crate::render_worker::screen_image(&pix, doc.color_profile))
}

/// The sign-in screen as `ui.inspect` shows it.
pub fn inspect(app: &FigApp) -> Value {
    let s = &app.ui.sign_in;
    let logo = match s.logo {
        Logo::None => "none",
        Logo::Loading => "loading",
        Logo::Ready(_) => "ready",
        Logo::Failed => "failed",
    };
    json!({
        "team": s.team.as_ref().map(|t| t.server.clone()),
        "shown": required(app),
        "mode": Mode::of(&s.form).id(),
        "busy": busy(app),
        "error": s.error,
        "logo": logo,
    })
}

/// The id of field `key` (its English label), for focus.
pub(crate) fn field_id(key: &str) -> Id {
    Id::unique(("team_sign_in", key))
}

/// Draw the sign-in screen over the whole window: the card in the middle of the page, the server at
/// the bottom. It is always dark, whichever theme the app shows ([`crate::theme::on_dark`]).
pub fn show(app: &mut FigApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let t = Tokens::dark();
    let Some(team) = app.ui.sign_in.team.clone() else { return };
    // Shown again (the page opened, or you signed out): the first field takes the keyboard.
    let frame = ctx.cumulative_frame_nr();
    if app.ui.sign_in.drawn.replace(frame).is_none_or(|d| d.saturating_add(1) < frame) {
        app.ui.sign_in.focus = Some(Focus::First);
    }
    if app.ui.sign_in.form.server != team.server {
        app.ui.sign_in.form.server = team.server.clone();
    }
    let footer = trf("FigCraft · {server}", &[("server", &server_host(&team.server))]);
    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(t.canvas)).show(ui, |ui| {
        let page = ui.max_rect();
        let card_w = CARD_W.min(page.width() - 32.0).max(MIN_CARD_W);
        let pad = if card_w < CARD_W { NARROW_PAD } else { PAD };
        // The dark tokens and visuals for everything inside, the fields' own drawing included.
        crate::theme::on_dark(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("team_sign_in").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let top = ui.cursor().min.y;
                let card_h = app.ui.sign_in.card_h;
                ui.add_space(((page.height() - FOOTER_H - card_h) / 2.0).max(GROUP_GAP));
                let slot = Rect::from_min_size(pos2(ui.max_rect().center().x - card_w / 2.0, ui.cursor().min.y), vec2(card_w, card_h.max(1.0)));
                let drawn = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(slot), |ui| {
                        egui::Frame::NONE
                            .fill(t.panel)
                            .stroke(Stroke::new(1.0, t.border))
                            .corner_radius(CornerRadius::same(12))
                            .shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: t.shadow })
                            .inner_margin(egui::Margin { left: pad as i8, right: pad as i8, top: pad as i8, bottom: (pad - BOTTOM_PAD_LESS) as i8 })
                            .show(ui, |ui| {
                                ui.set_width(card_w - 2.0 * pad);
                                card(app, ui, &t, &team);
                            })
                            .response
                            .rect
                    })
                    .inner;
                // Centred with this height from the next frame.
                if (drawn.height() - card_h).abs() > 0.5 {
                    app.ui.sign_in.card_h = drawn.height();
                    ctx.request_repaint();
                }
                // The footer at the bottom of the page, or under the card when the window is too short.
                let below = (top + page.height() - FOOTER_H - ui.cursor().min.y).max(GROUP_GAP);
                ui.add_space(below);
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), FOOTER_H), Sense::hover());
                ui.painter().text(row.center(), Align2::CENTER_CENTER, &footer, regular(11.0), t.text_tertiary);
            });
        });
    });
}

/// The card: the logo, the title, the form's fields, its button and the links to the other forms.
fn card(app: &mut FigApp, ui: &mut Ui, t: &Tokens, team: &Team) {
    let w = ui.available_width();
    logo(app, ui, t, team, w);
    ui.add_space(GROUP_GAP);
    let mode = Mode::of(&app.ui.sign_in.form);
    let (title, subtitle) = match mode {
        Mode::SignIn => (tr("Sign in to FigCraft"), team.brand_name.clone()),
        Mode::Invite => (tr("Join your team on FigCraft"), Some(tr("Use the invite code your admin sent you.").to_string())),
        Mode::Reset => (tr("Choose a new password"), Some(tr("Ask your admin for a reset code.").to_string())),
    };
    ui.add(egui::Label::new(RichText::new(title).font(semibold(20.0)).color(t.text)).wrap());
    if let Some(subtitle) = &subtitle {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(subtitle).font(regular(13.0)).color(t.text_secondary)).wrap());
    }
    ui.add_space(GROUP_GAP);
    let busy = busy(app);
    let entered = fields(app, ui, t, w, mode);
    if let Some(why) = app.ui.sign_in.error.clone() {
        ui.add_space(12.0);
        let r = ui.add(egui::Label::new(RichText::new(&why).font(regular(12.0)).color(t.danger)).wrap());
        a11y::alert(&r, &why);
    }
    ui.add_space(GROUP_GAP);
    let ready = can_send(&app.ui.sign_in.form, busy);
    let label = match (mode, busy) {
        (Mode::SignIn, false) => tr("Sign in"),
        (Mode::SignIn, true) => tr("Signing in…"),
        (Mode::Invite, false) => tr("Make account"),
        (Mode::Invite, true) => tr("Making your account…"),
        (Mode::Reset, false) => tr("Set password"),
        (Mode::Reset, true) => tr("Setting your password…"),
    };
    if primary_button(ui, t, w, label, ready, busy) || (entered && ready) {
        submit(app, ui.ctx());
    }
    ui.add_space(GROUP_GAP);
    links(app, ui, t, w, mode);
}

/// The fields of form `mode`, top to bottom (the Tab order); true when Enter was pressed in one.
fn fields(app: &mut FigApp, ui: &mut Ui, t: &Tokens, w: f32, mode: Mode) -> bool {
    let focus = app.ui.sign_in.focus.take();
    let refused = app.ui.sign_in.error.is_some();
    let form = &mut app.ui.sign_in.form;
    // (label, placeholder, secret, value).
    let rows: Vec<(&str, &str, bool, &mut String)> = match mode {
        Mode::SignIn => vec![(EMAIL, EMAIL_HINT, false, &mut form.email), (PASSWORD, "", true, &mut form.password)],
        Mode::Invite => vec![
            (INVITE_CODE, "", false, &mut form.code),
            (YOUR_NAME, "", false, &mut form.name),
            (EMAIL, EMAIL_HINT, false, &mut form.email),
            (CHOOSE_PASSWORD, "", true, &mut form.password),
        ],
        Mode::Reset => vec![(RESET_CODE, "", false, &mut form.code), (NEW_PASSWORD, "", true, &mut form.password)],
    };
    // Typed in place: Enter in a field sends the form once it is ready.
    let mut entered = false;
    for (i, (key, hint, secret, value)) in rows.into_iter().enumerate() {
        if i > 0 {
            ui.add_space(FIELD_GAP);
        }
        let take = match focus {
            Some(Focus::First) => i == 0,
            Some(Focus::Password) => secret,
            None => false,
        };
        let r = field(ui, t, w, Field { key, hint, secret, danger: secret && refused, take }, value);
        entered |= r.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if secret && mode != Mode::SignIn {
            ui.add_space(6.0);
            ui.label(RichText::new(tr("At least 8 characters.")).font(regular(11.0)).color(t.text_tertiary));
        }
    }
    entered
}

/// The links to the other forms, in a row `w` wide: from signing in, to an invite (at its start)
/// and to a reset code (at its end); from those, back to signing in.
fn links(app: &mut FigApp, ui: &mut Ui, t: &Tokens, w: f32, mode: Mode) {
    let (row, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    let back = match mode {
        Mode::SignIn => {
            if link(ui, t, row, tr("I have an invite"), t.accent_text, false) {
                app.ui.sign_in.switch(Mode::Invite);
            }
            if link(ui, t, row, tr("Forgot password?"), t.text_secondary, true) {
                app.ui.sign_in.switch(Mode::Reset);
            }
            return;
        }
        Mode::Invite => link(ui, t, row, tr("I already have an account"), t.accent_text, false),
        Mode::Reset => link(ui, t, row, tr("Back to sign in"), t.accent_text, false),
    };
    if back {
        app.ui.sign_in.switch(Mode::SignIn);
    }
}

/// The page's logo at the start of a row `w` wide, or FigCraft's icon and name.
fn logo(app: &FigApp, ui: &mut Ui, t: &Tokens, team: &Team, w: f32) {
    match &app.ui.sign_in.logo {
        Logo::Ready(texture) => {
            let size = texture.size_vec2();
            let mut shown = vec2(LOGO_W, LOGO_W * size.y / size.x.max(1.0));
            if shown.y > LOGO_MAX_H {
                shown *= LOGO_MAX_H / shown.y;
            }
            let (row, resp) = ui.allocate_exact_size(vec2(w, shown.y), Sense::hover());
            a11y::image(&resp, team.brand_name.as_deref().unwrap_or(tr("Logo")));
            let at = Rect::from_min_size(row.min, shown);
            ui.painter().image(texture.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        Logo::Loading => {
            ui.add_space(LOGO_LOADING_H);
        }
        Logo::None | Logo::Failed => {
            const ICON: f32 = 32.0;
            const NAME: f32 = 22.0;
            let (row, resp) = ui.allocate_exact_size(vec2(w, ICON + 8.0), Sense::hover());
            a11y::image(&resp, "FigCraft");
            let left = row.min.x;
            crate::theme::paint_app_icon(ui, Rect::from_min_size(pos2(left, row.center().y - ICON / 2.0), Vec2::splat(ICON)));
            crate::theme::paint_wordmark(ui.painter(), pos2(left + ICON + 8.0, row.center().y), NAME, t);
        }
    }
}

/// One of the card's fields.
struct Field<'a> {
    /// Its label in English (the catalog key), also its id.
    key: &'a str,
    /// What it shows while empty.
    hint: &'a str,
    /// It shows dots (a password).
    secret: bool,
    /// The server refused what was typed: edged in red.
    danger: bool,
    /// It takes the keyboard.
    take: bool,
}

/// A labelled field `w` wide: the label above, the editor (dots for a secret) in a box that is lit
/// with the accent while it has the keyboard, or edged in red when the server refused it.
fn field(ui: &mut Ui, t: &Tokens, w: f32, f: Field, value: &mut String) -> Response {
    let Field { key, hint, secret, danger, take } = f;
    let label = tr(key);
    ui.label(RichText::new(label).font(regular(12.0)).color(t.text_secondary));
    ui.add_space(6.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, INPUT_H), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(5), t.field);
    let r = crate::widgets::field_editor_font(ui, rect, field_id(key), value, tr(hint), secret, regular(13.0));
    a11y::text(&r, label, if secret { "" } else { value });
    if take {
        r.request_focus();
    }
    let edge = if danger {
        Some(t.danger)
    } else if r.has_focus() {
        Some(crate::theme::ACCENT)
    } else if ui.rect_contains_pointer(rect) {
        Some(t.field_hover_border)
    } else {
        None
    };
    if let Some(edge) = edge {
        ui.painter().rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, edge), StrokeKind::Inside);
    }
    r
}

/// The card's button, `w` wide: the accent when it can be pressed, grey until the form is filled
/// in, and saying so while the form is on its way (`busy`), when it can't be pressed again.
fn primary_button(ui: &mut Ui, t: &Tokens, w: f32, label: &str, enabled: bool, busy: bool) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, INPUT_H), sense);
    a11y::button(&resp, label);
    if !enabled {
        a11y::disabled(&resp);
    }
    let (fill, ink) = match (busy, enabled, resp.hovered()) {
        (true, _, _) => (t.accent, t.accent_on),
        (false, false, _) => (t.field, t.text_tertiary),
        (false, true, false) => (t.accent, t.accent_on),
        (false, true, true) => (t.accent_hover, t.accent_on),
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, semibold(13.0), ink);
    ring(ui, t, rect, &resp);
    resp.clicked()
}

/// A text link in `row`, at its start or (`end`) its end; true when chosen.
fn link(ui: &mut Ui, t: &Tokens, row: Rect, label: &str, color: Color32, end: bool) -> bool {
    let galley = ui.painter().layout_no_wrap(label.to_string(), regular(12.0), color);
    let size = galley.size();
    let x = if end { row.max.x - size.x } else { row.min.x };
    let rect = Rect::from_min_size(pos2(x, row.center().y - size.y / 2.0), size);
    let resp = ui.interact(rect, Id::unique(("team_sign_in_link", label)), Sense::click());
    a11y::link(&resp, label);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, color));
    }
    ui.painter().galley(rect.min, galley, color);
    ring(ui, t, rect.expand(2.0), &resp);
    resp.clicked()
}

/// The keyboard ring around a control that has the keyboard.
fn ring(ui: &Ui, t: &Tokens, rect: Rect, resp: &Response) {
    if resp.has_focus() {
        ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(2.0, t.focus), StrokeKind::Outside);
    }
}

/// Send the card: the server answers in the background; a yes signs you in (the card goes and Home
/// ▸ Recents shows; the team's files are under Online), a no shows under the fields with the email
/// kept.
fn submit(app: &mut FigApp, ctx: &egui::Context) {
    let s = &mut app.ui.sign_in;
    let (cmd, params) = s.form.request();
    s.error = None;
    // The password goes with the request and isn't kept in the card.
    s.form.password.clear();
    let server = s.form.server.trim().to_string();
    // The server in Preferences is the team's, so Home ▸ Online shows what you signed in to.
    if !same_server(&app.session.prefs.publish_server, &server) {
        app.run("pref.publishServer", json!({"url": server}));
    }
    app.run_background_or(ctx, cmd, params, Box::new(signed_in), Box::new(refused));
}

pub(crate) fn signed_in(app: &mut FigApp, _: &egui::Context, _: Value) {
    app.ui.sign_in.switch(Mode::SignIn);
    app.ui.sign_in.focus = None;
    app.ui.account.forget_files();
    app.ui.home = true;
    app.ui.home_view.section = Section::Recents;
    app.ui.home_view.file_query.clear();
}

fn refused(app: &mut FigApp, _: &egui::Context, why: String) {
    app.ui.sign_in.error = Some(sentence(&why));
    app.ui.sign_in.focus = Some(Focus::Password);
}

/// How the network layer starts an error when the server said no (`figcraft-collab-net`'s
/// `REFUSED`, which it reads back to tell a refusal from a server it couldn't reach).
const REFUSED: &str = "the server refused: ";

/// The server's own reason in error `msg`, without the network layer's "the server refused: ",
/// which only says that a reason follows. Logs keep the whole error.
pub(crate) fn reason(msg: &str) -> &str {
    msg.strip_prefix(REFUSED).unwrap_or(msg)
}

/// The server's reason `s` as a sentence: a capital first letter and a full stop (the server's
/// reasons start in lower case and end without one).
pub(crate) fn sentence(s: &str) -> String {
    let mut chars = reason(s.trim()).trim().chars();
    let Some(first) = chars.next() else { return String::new() };
    let mut s: String = first.to_uppercase().chain(chars).collect();
    if !s.ends_with(['.', '!', '?']) {
        s.push('.');
    }
    s
}
