//! Team mode's sign-in screen: when it shows (team mode on or off, signed in or out, to the team's
//! server or another), the card's forms and when they can be sent, a refusal shown under the fields
//! (not as a toast) with the email kept, Enter sending the card, signing in and out, and the logo.

use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use figcraft_engine::Session;
use figcraft_engine::accounts::{SignedIn, use_token};
use serde_json::json;

use crate::accounts::Form;
use crate::home::Section;
use crate::layers_drag_tests::Ui;
use crate::live_tests::{flat, has_text, text_center};
use crate::sign_in::{Mode, SignInUi, Team, can_send, enter, field_id, logo_image, needed, reason, sentence, signed_in};

const SERVER: &str = "wss://figcraft.example.com/";

fn team() -> Team {
    Team { server: SERVER.into(), brand_name: Some("Example design workspace".into()), logo_url: None }
}

fn account(server: &str) -> SignedIn {
    SignedIn { server: server.into(), token: "a-session".into(), id: 1, email: "ada@example.com".into(), name: "Ada".into(), admin: false }
}

/// The browser build in team mode, as the page opens it: no documents.
fn team_page() -> Ui {
    let mut u = Ui::new(Session::empty());
    enter(&mut u.app, team());
    for _ in 0..3 {
        u.frame(vec![]);
    }
    u
}

fn texts_now(u: &mut Ui) -> Vec<egui::Shape> {
    flat(&u.frame_output(vec![]).shapes)
}

fn click(u: &mut Ui, p: Pos2) {
    for pressed in [true, false] {
        u.frame(vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
    }
    u.frame(vec![]);
}

#[test]
fn the_screen_shows_only_in_team_mode_while_signed_out_of_the_teams_server() {
    let t = team();
    assert!(!needed(None, &[]), "no team mode: never");
    assert!(!needed(None, &[account("wss://other.example.com/")]));
    assert!(needed(Some(&t), &[]), "team mode, signed out");
    assert!(needed(Some(&t), &[account("wss://other.example.com/")]), "signed in elsewhere only");
    assert!(!needed(Some(&t), &[account(SERVER)]));
    assert!(!needed(Some(&t), &[account("WSS://FigCraft.Example.com")]), "the same server written another way");
}

#[test]
fn switching_forms_keeps_the_email_and_drops_the_secrets() {
    let mut s = SignInUi::default();
    s.form.server = SERVER.into();
    s.form.email = "ada@example.com".into();
    s.form.password = "secret-1".into();
    s.error = Some("Wrong email or password".into());
    s.switch(Mode::Invite);
    assert_eq!(Mode::of(&s.form), Mode::Invite);
    assert_eq!(s.form.email, "ada@example.com");
    assert!(s.form.password.is_empty() && s.error.is_none());
    s.form.code = "INVITE".into();
    s.switch(Mode::Reset);
    assert_eq!(Mode::of(&s.form), Mode::Reset);
    assert!(s.form.code.is_empty(), "a code is for one form");
    s.switch(Mode::SignIn);
    assert_eq!(Mode::of(&s.form), Mode::SignIn);
}

#[test]
fn each_form_is_ready_once_the_server_has_what_it_needs_and_not_twice() {
    let mut f = Form { server: SERVER.into(), email: "ada@example.com".into(), ..Form::default() };
    assert!(!can_send(&f, false), "no password yet");
    f.password = "secret-1".into();
    assert!(can_send(&f, false));
    assert!(!can_send(&f, true), "already on its way");
    assert_eq!(f.request().0, "account.signIn");
    assert_eq!(f.request().1["email"], "ada@example.com");
    f.invite = true;
    assert!(!can_send(&f, false), "an invite needs its code");
    f.code = " INVITE ".into();
    assert!(can_send(&f, false));
    assert_eq!(f.request().0, "account.join");
    assert_eq!(f.request().1["code"], "INVITE");
    f.invite = false;
    f.reset = true;
    f.email.clear();
    assert!(can_send(&f, false), "a reset needs no email");
    assert_eq!(f.request().0, "account.reset");
}

#[test]
fn the_servers_reasons_read_as_sentences() {
    assert_eq!(sentence("wrong email or password"), "Wrong email or password.");
    assert_eq!(sentence("  "), "");
    // The network layer's "the server refused: " only says a reason follows: the reason is shown.
    assert_eq!(
        sentence("the server refused: this invite doesn't work: it was used, withdrawn or is too old; ask for a new one"),
        "This invite doesn't work: it was used, withdrawn or is too old; ask for a new one."
    );
    assert_eq!(sentence("Already a sentence."), "Already a sentence.");
    assert_eq!(reason("the server refused: wrong email or password"), "wrong email or password");
    assert_eq!(reason("the server can't be reached"), "the server can't be reached");
}

#[test]
fn the_card_replaces_the_home_screen_and_the_desktop_app_is_unchanged() {
    let mut plain = Ui::new(Session::empty());
    let s = texts_now(&mut plain);
    assert!(!has_text(&s, "Sign in to FigCraft"), "no team mode: the home screen as before");
    assert!(has_text(&s, "Recents"));
    let mut u = team_page();
    let s = texts_now(&mut u);
    assert!(has_text(&s, "Sign in to FigCraft") && has_text(&s, "Example design workspace"));
    assert!(!has_text(&s, "Recents"), "the home screen waits for the sign-in");
    assert_eq!(u.app.inspect()["signIn"]["shown"], true);
    click(&mut u, text_center(&s, "I have an invite"));
    let s = texts_now(&mut u);
    assert!(has_text(&s, "Join your team on FigCraft"));
    assert_eq!(u.app.inspect()["signIn"]["mode"], "invite");
}

#[test]
fn a_refusal_shows_under_the_fields_and_keeps_the_email() {
    let mut u = team_page();
    u.app.ui.sign_in.form.email = "ada@example.com".into();
    u.app.ui.sign_in.form.password = "secret-1".into();
    let s = texts_now(&mut u);
    // No network in a test: the server can't be reached, and that is the refusal.
    click(&mut u, text_center(&s, "Sign in"));
    let error = u.app.ui.sign_in.error.clone().expect("the refusal is kept for the card");
    assert!(has_text(&texts_now(&mut u), &error), "shown on the card");
    assert!(u.app.ui.toast.is_none(), "not as a toast");
    assert!(u.app.ui.last_error.is_some(), "kept for ui.inspect too");
    assert_eq!(u.app.ui.sign_in.form.email, "ada@example.com");
    assert!(u.app.ui.sign_in.form.password.is_empty(), "the password isn't kept");
    assert_eq!(u.app.session.prefs.publish_server, SERVER, "the team's server is the one in Preferences");
}

#[test]
fn enter_in_a_field_sends_a_ready_card() {
    let mut u = team_page();
    u.app.ui.sign_in.form.email = "ada@example.com".into();
    u.app.ui.sign_in.form.password = "secret-1".into();
    u.ctx.memory_mut(|m| m.request_focus(field_id("Password")));
    u.frame(vec![]);
    u.frame(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    u.frame(vec![]);
    assert!(u.app.ui.sign_in.error.is_some(), "sent (and refused: no network here)");
}

#[test]
fn signing_in_lands_on_recents_and_signing_out_brings_the_card_back() {
    let mut u = team_page();
    use_token(&mut u.app.session.prefs, SERVER, "a-session");
    let s = texts_now(&mut u);
    assert!(!has_text(&s, "Sign in to FigCraft"));
    assert_eq!(u.app.ui.home_view.section, Section::Recents, "Recents, as every launch, not Online");
    assert!(u.app.session.docs.is_empty(), "and no new untitled file");
    assert_eq!(u.app.inspect()["signIn"]["shown"], false);
    u.app.run("account.signOut", json!({"server": SERVER}));
    let s = texts_now(&mut u);
    assert!(has_text(&s, "Sign in to FigCraft"), "signed out: the card again");
}

#[test]
fn the_servers_yes_to_the_card_lands_on_recents_not_online() {
    let mut u = team_page();
    u.app.ui.home_view.section = Section::Shared;
    let ctx = u.ctx.clone();
    signed_in(&mut u.app, &ctx, json!({}));
    assert_eq!(u.app.ui.home_view.section, Section::Recents);
    assert!(u.app.ui.home);
    assert!(u.app.session.docs.is_empty(), "no new untitled file");
}

#[test]
fn a_logo_is_read_as_png_or_drawn_from_svg_and_junk_is_refused() {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(4, 2, image::Rgba([0, 135, 95, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a PNG");
    let image = logo_image(&png, 168.0).expect("a PNG logo");
    assert_eq!(image.size, [4, 2]);
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#00875f"/></svg>"##;
    let image = logo_image(svg.as_bytes(), 168.0).expect("an SVG logo");
    assert!(image.size[0] > image.size[1], "keeps its proportions: {:?}", image.size);
    assert!(image.size[0] > 40, "drawn at the card's size, not the file's");
    assert!(logo_image(b"not a picture", 168.0).is_err());
}
