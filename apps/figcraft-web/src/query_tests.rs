//! `#join=` and `?control` in the page's URL, the server the page names for itself, and team mode
//! with its branding.

use crate::query::{brand_logo, brand_name, control, fonts_folder, join_link, page_server, team};

#[test]
fn the_font_folder_is_on_the_pages_own_server() {
    assert_eq!(fonts_folder("fonts/").as_deref(), Some("fonts/"));
    assert_eq!(fonts_folder(" fonts ").as_deref(), Some("fonts/"), "always ends in /");
    assert_eq!(fonts_folder("/static/fonts/").as_deref(), Some("/static/fonts/"));
    for other in ["", "  ", "https://cdn.example.com/fonts/", "//cdn.example.com/fonts/", "javascript:alert(1)", "../fonts/", "fonts/../../x/"] {
        assert_eq!(fonts_folder(other), None, "{other}");
    }
    assert_eq!(fonts_folder("fonts/?v=1"), None);
    assert_eq!(fonts_folder("my fonts/"), None);
    assert_eq!(fonts_folder(&"f/".repeat(200)), None, "too long");
}

#[test]
fn join_takes_the_rest_of_the_fragment() {
    let link = "figcraft://join?host=192.168.1.20:47900&file=abc&token=AbCdEfGhIjKlMnOpQrStUv";
    assert_eq!(join_link(&format!("#join={link}")), Some(link), "a pasted link keeps its own &s");
    assert_eq!(join_link(&format!("#x=1&join={link}")), Some(link), "after other entries");
    assert_eq!(join_link("#join=figcraft%3A%2F%2Fjoin%3Fhost%3Dh"), Some("figcraft%3A%2F%2Fjoin%3Fhost%3Dh"), "escaped, decoded later");
    assert_eq!(join_link("join=K7M-2QX-9TD"), Some("K7M-2QX-9TD"), "a join code, no leading #");
}

#[test]
fn no_join_without_the_entry() {
    assert_eq!(join_link(""), None);
    assert_eq!(join_link("#"), None);
    assert_eq!(join_link("#join="), None);
    assert_eq!(join_link("#rejoin=x"), None, "only the whole entry name");
    assert_eq!(join_link("#xjoin=x&a=1"), None);
    assert_eq!(join_link("?join=x"), None, "the query isn't read: it goes to the web host");
}

#[test]
fn an_overlong_link_is_ignored() {
    let long = format!("#join=figcraft://join?host=h&file=f&token={}", "a".repeat(7000));
    assert_eq!(join_link(&long), None);
    assert_eq!(join_link(&format!("#join={}", "é".repeat(4000))), None, "length counts bytes");
}

#[test]
fn control_is_opt_in() {
    assert!(control("?control"));
    assert!(control("?webgl&control=1"), "after other entries, with a value");
    assert!(control("control"), "no leading ?");
    assert!(!control(""));
    assert!(!control("?"));
    assert!(!control("?webgl"));
    assert!(!control("?nocontrol&controls"), "only the whole entry name");
}

#[test]
fn a_page_names_its_own_server_without_a_key() {
    assert_eq!(page_server(" wss://figcraft.example/ ").as_deref(), Some("wss://figcraft.example/"));
    assert_eq!(page_server("ws://127.0.0.1:47900/").as_deref(), Some("ws://127.0.0.1:47900/"));
    for bad in
        ["", "https://figcraft.example/", "wss://figcraft.example/?key=secret", "wss://a b/", "wss://x/#y", &format!("wss://{}/", "a".repeat(600))]
    {
        assert_eq!(page_server(bad), None, "{bad:?} is ignored");
    }
}

#[test]
fn team_mode_needs_the_sign_in_meta_and_a_server() {
    let server = Some("wss://figcraft.example.com/");
    let on = team(Some("required"), server, None, None).expect("team mode");
    assert_eq!(on.server, "wss://figcraft.example.com/");
    assert_eq!((on.brand_name, on.logo_url), (None, None));
    assert!(team(Some(" Required "), server, None, None).is_some(), "case and spaces aside");
    assert!(team(None, server, None, None).is_none(), "no meta: the app as before");
    assert!(team(Some("optional"), server, None, None).is_none());
    assert!(team(Some("required"), None, None, None).is_none(), "nowhere to sign in");
    assert!(team(Some("required"), Some("https://figcraft.example.com/"), None, None).is_none(), "not a server address");
    let branded = team(Some("required"), server, Some("brand/logo-white.svg"), Some(" Example design workspace ")).expect("team mode");
    assert_eq!(branded.logo_url.as_deref(), Some("brand/logo-white.svg"));
    assert_eq!(branded.brand_name.as_deref(), Some("Example design workspace"));
}

#[test]
fn a_brand_logo_is_a_relative_path_or_https() {
    for good in ["brand/logo-white.png", "./logo.svg", "/static/logo.png", "https://cdn.example.com/logo.png"] {
        assert_eq!(brand_logo(good).as_deref(), Some(good), "{good:?}");
    }
    for bad in ["", "javascript:alert(1)", "data:image/png;base64,AAAA", "http://x.example/l.png", "//evil.example/l.png", "a b.png", "a\\b.png"] {
        assert_eq!(brand_logo(bad), None, "{bad:?} is ignored");
    }
    assert_eq!(brand_logo(&format!("{}.png", "a".repeat(600))), None, "too long");
}

#[test]
fn a_brand_name_is_one_short_line() {
    assert_eq!(brand_name("  Example design workspace ").as_deref(), Some("Example design workspace"));
    assert_eq!(brand_name(""), None);
    assert_eq!(brand_name("two\nlines"), None);
    assert_eq!(brand_name(&"x".repeat(81)), None);
}
