//! The page's URL: the invite link its fragment names, and the flags its query sets; and what the
//! page says of itself in its `<meta>` tags: its server, its font folder, and team mode with its
//! branding.

use figcraft_ui_egui::sign_in::Team;

/// The invite link in `#join=<link>` (`fragment` is `location.hash`, with or without its `#`), still
/// escaped. The fragment, unlike the query, never leaves the browser, so the link's secret stays out
/// of the web host's logs and `Referer` headers. `join` takes the rest of the fragment, so a pasted
/// `figcraft://join?host=…&file=…&token=…` keeps its own `&`s. Anything longer than an escaped invite
/// link can be is ignored; what is left is checked by `collab.join` like a link the desktop app is
/// opened with.
pub fn join_link(fragment: &str) -> Option<&str> {
    // An invite link is at most 2 KiB; every byte of it escaped is three.
    const MAX: usize = 3 * 2048;
    let fragment = fragment.strip_prefix('#').unwrap_or(fragment);
    let start = if fragment.starts_with("join=") { 0 } else { fragment.find("&join=")? + 1 };
    fragment.get(start + "join=".len()..).filter(|link| !link.is_empty() && link.len() <= MAX)
}

/// The server a page names for itself in `<meta name="figcraft-server" content="wss://…/">` (a
/// host serving the browser build beside its own `figcraft-server`): the page's default for online
/// sharing, join codes and the team list. Only a `ws://` or `wss://` address without a query (no
/// key can ride in it), at most 512 characters; anything else is ignored.
pub fn page_server(content: &str) -> Option<String> {
    let c = content.trim();
    let scheme = c.starts_with("wss://") || c.starts_with("ws://");
    (scheme && c.len() <= 512 && !c.contains(|ch: char| ch.is_whitespace() || ch.is_control() || ch == '?' || ch == '#')).then(|| c.to_string())
}

/// The font folder a page names in `<meta name="figcraft-fonts" content="fonts/">`: a path on the
/// page's own server, relative to the page (`fonts/`) or from its root (`/fonts/`), always ending
/// in `/`; at most 256 characters. Another origin (a scheme or `//host`), `..`, a query or fragment,
/// spaces and control characters are ignored, as is an empty folder: the page then has no font
/// folder and keeps its built-in fonts.
pub fn fonts_folder(content: &str) -> Option<String> {
    let c = content.trim();
    let bad = |ch: char| ch.is_whitespace() || ch.is_control() || matches!(ch, '?' | '#' | ':' | '\\' | '%');
    if c.is_empty() || c.len() > 256 || c.starts_with("//") || c.contains(bad) || c.split('/').any(|part| part == "..") {
        return None;
    }
    Some(if c.ends_with('/') { c.to_string() } else { format!("{c}/") })
}

/// Whether `search` (`location.search`, with or without its `?`) has a `control` entry (`?control`,
/// or `?control=…` with any value): the page's control channel, `window.figcraft`, is installed only
/// when it is asked for.
pub fn control(search: &str) -> bool {
    search.strip_prefix('?').unwrap_or(search).split('&').any(|entry| entry.split('=').next() == Some("control"))
}

/// Team mode, from the page's `<meta>` contents: `figcraft-sign-in` is `required` and
/// `figcraft-server` names a server ([`page_server`]), so the page shows a sign-in screen for that
/// server until you are signed in. `figcraft-brand-logo` and `figcraft-brand-name` brand it
/// ([`brand_logo`], [`brand_name`]). `None` without either required meta: the app as usual.
pub fn team(sign_in: Option<&str>, server: Option<&str>, logo: Option<&str>, name: Option<&str>) -> Option<Team> {
    if !sign_in.is_some_and(|s| s.trim().eq_ignore_ascii_case("required")) {
        return None;
    }
    let server = server.and_then(page_server)?;
    Some(Team { server, brand_name: name.and_then(brand_name), logo_url: logo.and_then(brand_logo) })
}

/// The logo a page names for its sign-in screen: a path relative to the page (`brand/logo.png`) or
/// an `https://` address, at most 512 characters. Other schemes (`javascript:`, `data:`, plain
/// `http://`) and addresses with spaces or control characters are ignored.
pub fn brand_logo(content: &str) -> Option<String> {
    let c = content.trim();
    let bad = c.is_empty() || c.len() > 512 || c.contains(|ch: char| ch.is_whitespace() || ch.is_control() || ch == '\\');
    let scheme = c.split_once(':').is_some_and(|(head, _)| !head.contains('/'));
    let allowed = if scheme { c.starts_with("https://") } else { !c.starts_with("//") };
    (!bad && allowed).then(|| c.to_string())
}

/// The name a page gives its workspace (under the sign-in title): one line of at most 80
/// characters, without control characters.
pub fn brand_name(content: &str) -> Option<String> {
    let c = content.trim();
    (!c.is_empty() && c.chars().count() <= 80 && !c.contains(char::is_control)).then(|| c.to_string())
}
