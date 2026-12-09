//! A desktop build made for a team opens in team mode; any other build is the app as usual.

use crate::desktop_team;

#[test]
fn a_build_with_a_team_server_opens_in_team_mode_and_others_do_not() {
    let team = desktop_team(Some("wss://team.example.com/ws/"), Some("Example design workspace")).expect("team mode");
    assert_eq!(team.server, "wss://team.example.com/ws/");
    assert_eq!(team.brand_name.as_deref(), Some("Example design workspace"));
    assert!(desktop_team(None, None).is_none(), "a build without a server");
    assert!(desktop_team(Some(""), Some("Name")).is_none(), "a build whose server was left empty");
    assert!(desktop_team(Some("https://team.example.com/"), None).is_none(), "not a live-session address");
    let unnamed = desktop_team(
        Some("wss://team.example.com/"),
        Some(
            "line one
line two",
        ),
    )
    .expect("team mode");
    assert!(unnamed.brand_name.is_none(), "a name that isn't one short line is left out");
}
