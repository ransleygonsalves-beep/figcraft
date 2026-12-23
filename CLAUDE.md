@AGENTS.md

# This fork

`ransleygonsalves-beep/figcraft` is a fork of `storytold/figcraft` for our own team. The rules in
AGENTS.md still apply; this section adds what is particular to the fork. Keep it and the fork
section at the top of README.md up to date when a feature, branch or release step changes.

## Remotes and branches

- `fork` is our repository (push here); `origin` is upstream `storytold/figcraft` (fetch only;
  never push to it).
- `main` follows upstream. Each feature is a `feat/*` (or `fix/*`) branch from `main`, so it can
  go upstream on its own.
- `combined` merges the feature branches; `designer` merges `combined` and is what ships. Fork-only
  files (this section, README's fork section, `.github/workflows/designer-release.yml`) live on
  `combined`/`designer`, never on a feature branch.
- After a merge, check for conflict markers before committing (`git grep -l -E '^(<<<<<<<|>>>>>>>) '`):
  `crates/ui-egui/locales/en.toml` conflicts often when two branches add strings; keep both
  sides (the catalog test then passes).

## Releases for the designer

1. On `designer`: `cargo xtask version set X.Y.Z`, commit.
2. Tag `vX.Y.Z` and push the branch and the tag to `fork`.
3. `.github/workflows/designer-release.yml` builds unsigned Windows (`.msi`, portable `.zip`), a
   universal macOS `.dmg` and `figcraft-cli` zip (macos-15 runner), the browser build
   (`figcraft-web-<version>.zip`) and the Linux server
   (`figcraft-server-<version>-linux-x86_64.tar.gz`) into a draft release with `SHA256SUMS.txt`;
   publish it on GitHub.

The in-app updater (`UPDATE_APP` in `crates/ui-egui/src/lib.rs`) points at the fork; unsigned
builds get an "update available" notice, not an automatic install. Ask before pushing a tag or
publishing a release.

## What the fork adds

| Feature | Where |
|---|---|
| Team accounts: sign-in, invites, per-file access by email | Server: `apps/figcraft-server/src/accounts.rs`, `store/members.rs`. Protocol: `AccountReq`/`AccountReply` in `crates/collab/src/message.rs`. Engine: `account.*` in `crates/engine/src/sharing/accounts.rs`. UI: `crates/ui-egui/src/home/accounts.rs` |
| Version history on the server, with who edited | Server: `apps/figcraft-server/src/store/versions.rs`. Engine: `account.versions`, `account.saveVersion`, `account.previewVersion`, `account.restoreVersion`… UI: `crates/ui-egui/src/panels/versions.rs` (server history for files from your team's server) |
| Team mode files: new and opened files go to the team's server, Save keeps a version there, Share by email | `crates/ui-egui/src/team.rs` (`new_file`, `adopt`, `settle`, `save`, `share_ui`); all requests through `run_background` (the browser can't wait in a frame). Home ▸ Recents lists the team files you opened: `accounts::team_recents` (UI), `account.recent` (engine), `Store::recent_files` and `Meta::opened_by` (server; agents' opens aren't recorded) |
| Browser sign-in | `crates/collab-net/src/exchange.rs` (`Exchange::account`), `apps/figcraft-web/src/kept.rs` (sessions in local storage) |
| Agent tokens, `figcraft-cli account login` | Server: `apps/figcraft-server/src/accounts.rs` (`create_agent`, `agent_of`), `store/backend.rs` (`agent_may`). CLI: `apps/figcraft-cli/src/account.rs`. Engine: `accounts::use_token` |
| Home ▸ Settings (bottom of the sidebar): Account (password, sign out), Admin (People, Invites, Files, Activity), Tokens for agents, Server (address, join with a code); the Team page keeps one account line | `crates/ui-egui/src/home/settings.rs` (page, tabs, Server), `home/accounts.rs` (`account_tab`, `admin_tab` and its tabs, `agents_tab`, `password_form`); `account.activity` reads the audit log (`Store::activity`) |
| Password reset, audit log, team list off with accounts only | `accounts.rs` (`reset_code`, `reset`), `apps/figcraft-server/src/audit.rs`, `store/team.rs` (`team_access`) |
| Vectorize image, Remove background | `feat/vectorize-image`, `feat/remove-background` |
| Smooth tool (vector edit mode) | `feat/vector-smooth-tool` |
| Several PDFs as one file (export asks) | `feat/pdf-one-file`: `export_panel::export_layers` (`PdfChoice`), `dialogs/pdf_choice.rs` |
| Perspective effect (tilt a layer) | `feat/perspective-effect`: `figcraft_doc::Perspective`, `crates/render/src/perspective.rs` (draw flat, then warp) |
| Presenter scroll/hover fixes, opens at 100% | `fix/present-scroll-hover-actual` |
| Video: place MP4/MOV, play, Export as MP4 | `feat/video` (from `feat/remove-background`): `crates/video` (MP4 boxes; `Player` through the system decoder, else Cisco's OpenH264; `Writer`), `crates/render/src/video.rs` (frames in image fills, presenter clock), `crates/engine/src/video_export.rs` (codec download, export job), `cmd/file/video.rs`, `ui-egui/src/dialogs/mp4_export.rs` |
| Water reminder (easter egg: blue after an hour, water card) | `feat/water-reminder`: `crates/ui-egui/src/water.rs` (clock, `tint`, the card and its water), off switch at the bottom of Help ▸ About (`pref.waterReminder`); kept out of the README on purpose; `ui.set {waterDue}` shows it at once |
| Home like a design tool's file browser: Recents (every file you opened, on this computer or the team's server, as cards or a table; no join field, no templates), Drafts (your team files shared with no one), Team (the shared ones, one account line; now Shared with you, see Seats and teams); Templates and File ▸ New from template… removed from the UI | `crates/ui-egui/src/home.rs` (sections), `home/home_recents.rs` (`Shown::team`, `TeamEntry`, `show`: one grid/list for every section), `home/accounts.rs` (`team_files`, `recent_files`, `windows`), `home/online.rs` (the Team page); `account.files` adds `shared` (one batch of `Members` asks, no server change) |
| Seats and teams: viewer/editor/admin seats (invites start as viewers), any number of teams made by admins, files moved into a team, team members edit its files; Home sidebar ▸ Teams, a team page of its files with a ⋯ menu (Members… window: add people, ⋯ Remove from team, seats shown only, changed in Settings ▸ Admin ▸ People; Rename, Delete for admins), Drafts = your files in no team, Shared with you = others' files outside your teams; Your name moved to Settings ▸ Account and the server field out of Preferences | `feat/teams-seats`. Protocol: `Seat`, `TeamInfo`, `OrgUser`, `AccountReq::{Org, OrgUsers, SetSeat, CreateTeam, …, MoveFile, CreateSeatInvite}`. Server: `accounts.rs` (`Kept.teams`, `User.viewer`), `store/members.rs` (`access_of` capped by seat, `move_file`), `store/backend.rs` (`Store::org_account`). Engine: `account.org` (with each team's file ids), `orgUsers`, `setSeat`, `createTeam`, `renameTeam`, `deleteTeam`, `teamMembers`, `setTeamMember`, `teamFiles`, `moveFile`. UI: `home/teams.rs`, `accounts::{Seat, Org, org, move_file}`, `home_recents::Rights` (Move to) |
| Motion: keyframes and a timeline (View ▸ Panels ▸ Timeline) | `feat/motion`: `figcraft_doc::motion` (tracks, keys, `Timeline`), `crates/engine/src/motion.rs` (pose at the playhead, `record` edits as keyframes from `Session::record`, `repose` after undo; `motion.*` commands), `ui-egui/src/panels/timeline.rs`. Next: play in the presenter/prototypes, export as MP4/GIF |
| Team switcher: the top of the Home sidebar names the team you work in (or Drafts) and switches between your teams (every team for an admin); files you make go into it, and a team that refuses one leaves it in your Drafts and says why | `feat/team-switcher`: `home/teams.rs` (`switcher`), `accounts::{current_team, use_team}`, `team.rs` (`publish` sends `team`). Engine: `account.useTeam` (`Prefs::current_teams`, server → team id), `account.publish {team}` (moves the new file before it opens; `teamError`) |
| Pictures kept apart: the team server stores each picture as `files/<id>/images/<sha256>`, a file opens with stubs and the app fetches the pictures (page in front first, grey placeholder and "Loading pictures… n left" meanwhile), the desktop keeps them in `Cache/pictures`; apps before 0.20.4 still get whole pictures (`images` ability word). A first save sends the pictures ahead in parts of about 16 MB (`AccountReq::PutPictures`, held in the server's `uploads/<account>/` for a day, `store/uploads.rs`), then the snapshot with stubs (`accounts::publish_in_parts`); a server that doesn't answer the first part gets the file whole | `feat/images-apart`. Protocol: `ClientMsg::Images`, `ServerMsg::Images`, `ImageData::stub`, `crates/collab/src/images.rs`. Hub: `Backend::{keeps_images, keep_image, image}`, `Room.whole_pictures`. Server: `store/pictures.rs`, migration in `store/journal.rs`. Engine: `sharing/live/pictures.rs`, `picture_cache.rs`; save/export wait (`refuse_while_loading`). UI: `pictures_note.rs`; placeholder in `render/src/paint.rs` |
| AI agents update the open file in place; new files, copies and "v2" frames only when asked | `INSTRUCTIONS` in `crates/mcp/src/server.rs` and `save_file` in `crates/mcp/src/tools.rs` |

User-facing docs for accounts: `docs/server.md#accounts-and-version-history`.

### Accounts: things to keep

- The collab protocol is postcard (positional): add enum variants only at the end and never add
  fields to an existing message; announce new reading abilities with a `client_version` word.
- A session token is a password in effect: it is kept in the preferences, never shown in what
  commands return, and links shown hide it (`hide_account_token`). Passwords are never stored by
  the app.
- An account joins a file with the token `acct-<session>`; the server's `admit` checks it, and the
  hub uses the account's name, not the name the app sends.
- Version authorship comes from the names of the people whose changes the session accepted
  (`note_editors`); checkpoints happen in `changed` (every 30 minutes), `idle` (everyone left) and
  `stop`.
- An agent token is limited by the server, not the client: `agent_may` decides what it may ask,
  `admit` caps its access and names it "<label> for <name>". Never print a token or write one to
  the audit log; the CLI keeps it only in the owner-only settings file.
- Release builds read the repository variable `FIGCRAFT_DEFAULT_SERVER` (the team's `wss://` URL);
  unset, they have no default server rather than the public one.
- The desktop app built with that variable opens in team mode, as the team's web page does
  (`desktop_team` in `apps/figcraft/src/main.rs`): the sign-in screen for that server, new files on
  the server. `FIGCRAFT_TEAM_NAME` (repository variable) is the name under the sign-in title; the
  desktop card shows the FigCraft logo (the web page's logo isn't fetched). A local build without
  the variable is the app as usual.
- The desktop app keeps a copy of each team file it had open in its settings folder's
  `Cache/files` (`sharing/live/file_cache.rs`, `Client::kept`/`from_kept`): written when the file's
  session ends or the app quits, only with nothing waiting for the server (unsent edits go with
  the recovery copy). `account.open` shows that copy at once and resumes as the same participant,
  so the server's welcome is a delta from its log (10,000 batches / 64 MB, kept through
  compaction and restarts); past that it sends the whole file. Pictures stay stubs in the copy and
  come from `Cache/pictures`.

### Video: things to keep

- Playback uses the operating system's decoder (Windows Media Foundation, macOS AVFoundation): what
  browsers use, so B-frames and HEVC play. Cisco's OpenH264 is for writing MP4s, and plays only
  H.264 without B-frames (the Linux fallback). FFmpeg is out (LGPL/GPL isn't on the licence list).
- **The fork's one exception to `unsafe_code = "forbid"`:** `crates/video` denies it instead, and
  only `src/system_windows.rs` (with its child `system_windows/gpu.rs`, the `gpu` feature: hardware
  decode into shared Direct3D 12 textures for the GPU canvas) and `src/system_macos.rs` allow it (`#![allow(unsafe_code)]`), each
  `unsafe` block with a `// SAFETY:` note. Keep it there; nothing else in the fork uses `unsafe`.
- Cisco's library is downloaded from Cisco only after the user allows it in the app (no command
  allows it); each platform's `.bz2` SHA-256 is pinned in `video_export::codec::BUILD`, and the
  bindings load only builds they know. Its notice must show where the download is offered:
  "OpenH264 Video Codec provided by Cisco Systems, Inc."
- The macOS decoder has only been compiled here, not run: check it on a Mac.

## Testing notes

- The server's tests start real servers: `cargo test -p figcraft-server`. If a running
  `figcraft-server.exe` locks `target/debug`, use another target directory
  (`CARGO_TARGET_DIR=target/srvtest`).
- `figcraft-collab-net`'s `code_tests::a_share_on_every_interface_names_an_address_others_reach`
  hangs on this machine on `main` too (network setup); skip it with `-- --skip a_share_on_every_interface`.
- To try account features in the app: start a server with a scratch `--config` (its own `data`
  folder and port), make an invite with `figcraft-server invite --admin --config …`, run
  `figcraft --control <port>` and drive it with `engine.execute` (`account.join`,
  `account.publish`, …) and `ui.screenshot`. Injected clicks need move, down, up and move as
  separate `ui.input` calls.
- Don't use real people's emails or names in tests or fixtures; use `example.com` addresses.
- Video tests that need the codec read `FIGCRAFT_OPENH264` (the path to Cisco's library, e.g.
  `openh264-2.6.0-win64.dll` unpacked from `http://ciscobinary.openh264.org/openh264-2.6.0-win64.dll.bz2`)
  and skip without it. ffmpeg's `testsrc2` makes synthetic test videos (`-bf 3` for B-frames,
  `libx265 -tag:v hvc1` for HEVC) to compare frames against.
