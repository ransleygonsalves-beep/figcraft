//! Accounts: the people who sign in to this server, the one-time invites that make them, and
//! their sessions (`<data>/accounts.json`, owner-only on Unix). A password is kept as an Argon2id
//! hash (its PHC string), an invite code and a session token as their SHA-256; nothing readable
//! that lets anyone in is kept.
//!
//! An admin makes an invite (`figcraft-server invite --admin` makes the first admin's); its
//! one-time code makes an account with an email, a name and a password, and signs it in. A
//! session lasts while it is used at least every [`SESSION_IDLE_SECS`]; disabling an account,
//! changing its password or signing out ends sessions. Which files an account may open is kept
//! with each file (`meta.json`), not here.
//!
//! An account can make tokens for agents (AI assistants acting for it): a session that opens files
//! with at most the access it was made with, may not share, change who opens a file, delete or
//! administer, and ends [`AGENT_SECS`] after it was made whatever its use. An admin can give an
//! account a one-time reset code ([`RESET_SECS`]) to choose a new password with; that ends its
//! sessions and agent tokens.

use std::path::{Path, PathBuf};

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use figcraft_collab::message::{Access, AccountUser, AgentTokenInfo, OrgUser, Seat, TeamInfo};
use serde::{Deserialize, Serialize};

use crate::disk;
use crate::store::{hash, now};

/// The file the accounts are kept in, in the data directory.
pub const ACCOUNTS: &str = "accounts.json";
/// A session not used for this long ends (90 days).
pub const SESSION_IDLE_SECS: u64 = 90 * 24 * 3600;
/// An invite not used within this long stops working (7 days).
pub const INVITE_SECS: u64 = 7 * 24 * 3600;
/// An agent token ends this long after it was made, used or not (30 days).
pub const AGENT_SECS: u64 = 30 * 24 * 3600;
/// A password reset code not used within this long stops working (1 day).
pub const RESET_SECS: u64 = 24 * 3600;
/// The most agent tokens one account keeps.
const MAX_AGENTS: usize = 20;
/// The longest agent token label.
const MAX_LABEL: usize = 40;
/// The shortest password taken.
pub const MIN_PASSWORD: usize = 8;
/// The longest password, email and name taken (characters).
const MAX_PASSWORD: usize = 256;
const MAX_EMAIL: usize = 254;
const MAX_NAME: usize = 64;
/// The most teams kept, and the longest team name (characters).
const MAX_TEAMS: usize = 500;
const MAX_TEAM_NAME: usize = 64;
/// What asking about a team that isn't there says.
const NO_TEAM: &str = "there is no such team (it may have been deleted)";
/// The most accounts, open invites and sessions kept.
const MAX_USERS: usize = 10_000;
const MAX_INVITES: usize = 1_000;
const MAX_SESSIONS: usize = 50_000;
/// A session's last use is written at most this often (seconds), not on every request.
const TOUCH_EVERY: u64 = 3600;

/// What every wrong sign-in says, whichever part was wrong (an address isn't told which emails
/// have accounts).
pub const WRONG: &str = "wrong email or password";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    next_id: u64,
    #[serde(default)]
    users: Vec<User>,
    #[serde(default)]
    invites: Vec<Invite>,
    #[serde(default)]
    sessions: Vec<SessionRec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    resets: Vec<ResetRec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    teams: Vec<TeamRec>,
}

/// A team: a name and the accounts in it. Its files say they are in it (their `meta.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct TeamRec {
    id: String,
    name: String,
    #[serde(default)]
    members: Vec<u64>,
    created: u64,
}

impl TeamRec {
    fn shown(&self, asking: u64) -> TeamInfo {
        let members = u32::try_from(self.members.len()).unwrap_or(u32::MAX);
        TeamInfo { id: self.id.clone(), name: self.name.clone(), members, member: self.members.contains(&asking) }
    }
}

/// A password reset code not used yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ResetRec {
    /// SHA-256 of the code (hex).
    hash: String,
    user: u64,
    expires: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct User {
    id: u64,
    /// Lower case.
    email: String,
    name: String,
    /// Argon2id, as a PHC string.
    password: String,
    #[serde(default)]
    admin: bool,
    #[serde(default)]
    disabled: bool,
    created: u64,
    /// A viewer's seat (views and comments everywhere). Accounts made before seats have none:
    /// they keep editing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    viewer: bool,
}

impl User {
    fn shown(&self) -> AccountUser {
        AccountUser { id: self.id, email: self.email.clone(), name: self.name.clone(), admin: self.admin, disabled: self.disabled }
    }

    fn seat(&self) -> Seat {
        if self.admin {
            Seat::Admin
        } else if self.viewer {
            Seat::View
        } else {
            Seat::Edit
        }
    }

    fn org(&self) -> OrgUser {
        OrgUser { id: self.id, email: self.email.clone(), name: self.name.clone(), seat: self.seat(), disabled: self.disabled }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Invite {
    id: String,
    /// SHA-256 of the code (hex).
    hash: String,
    admin: bool,
    created: u64,
    expires: u64,
    /// Made by sharing a file with an email that had no account: only that email makes an
    /// account with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    /// The files shared with that email meanwhile: its account gets them once it is made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shares: Vec<(String, Access)>,
    /// The seat the account gets; without one (invites from before seats, from an app that
    /// doesn't choose, or made by sharing), an admin's invite makes an admin, one made by sharing a
    /// file to edit an editor (the admin who shared chose edit), and any other a viewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seat: Option<Seat>,
}

impl Invite {
    fn seat(&self) -> Seat {
        self.seat.unwrap_or(if self.admin {
            Seat::Admin
        } else if self.shares.iter().any(|(_, a)| *a == Access::Edit) {
            Seat::Edit
        } else {
            Seat::View
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SessionRec {
    /// SHA-256 of the token (hex): the session's id.
    hash: String,
    user: u64,
    created: u64,
    used: u64,
    /// An agent token: what limits it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<AgentRec>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AgentRec {
    /// Shown in listings, to end it with (not the token).
    id: String,
    label: String,
    access: Access,
    expires: u64,
}

impl SessionRec {
    /// Still good at `t`: used lately and, for an agent, not past its end.
    fn lasts(&self, t: u64) -> bool {
        t.saturating_sub(self.used) <= SESSION_IDLE_SECS && self.agent.as_ref().is_none_or(|a| t < a.expires)
    }
}

/// A session as the server acts on it: its id (the token's hash), who, and, for an agent token,
/// what limits it.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub user: AccountUser,
    pub agent: Option<Agent>,
}

/// What an agent token may do: open files with at most `access`; it shows as `label` for the
/// account's name.
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub access: Access,
    pub label: String,
}

/// The accounts, as kept and in memory.
pub struct Accounts {
    path: PathBuf,
    kept: Kept,
}

/// A session that signed in: its token (given once) and who.
#[derive(Clone, Debug, PartialEq)]
pub struct Signed {
    pub token: String,
    /// Its id (the token's hash).
    pub session: String,
    pub user: AccountUser,
    /// The files shared with the account's email before it was made (by its invite): the file
    /// and the access, for the store to grant ([`crate::store::Store::grant_shares`]).
    pub shares: Vec<(String, Access)>,
}

impl Accounts {
    /// The accounts kept under `root` (none yet: an empty file is made on the first change).
    pub fn load(root: &Path) -> Result<Accounts, String> {
        let path = root.join(ACCOUNTS);
        let kept = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{ACCOUNTS} is damaged ({e})"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kept::default(),
            Err(e) => return Err(format!("couldn't read {ACCOUNTS}: {e}")),
        };
        Ok(Accounts { path, kept })
    }

    fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&self.kept).map_err(|e| e.to_string())?;
        disk::write_atomic_private(&self.path, &bytes).map_err(|e| format!("couldn't keep the accounts: {e}"))
    }

    /// Change the accounts with `f`, keeping the change only when `f` went through and it could be
    /// written (otherwise they are as they were).
    fn change<T>(&mut self, f: impl FnOnce(&mut Kept) -> Result<T, String>) -> Result<T, String> {
        let before = self.kept.clone();
        let out = f(&mut self.kept).and_then(|out| self.save().map(|()| out));
        if out.is_err() {
            self.kept = before;
        }
        out
    }

    /// Whether any account exists (the first one is made from an invite the command line prints).
    pub fn is_empty(&self) -> bool {
        self.kept.users.is_empty()
    }

    pub fn user(&self, id: u64) -> Option<AccountUser> {
        self.kept.users.iter().find(|u| u.id == id).map(User::shown)
    }

    /// The account signed in with session token `token`, while it lasts and isn't disabled; using
    /// it keeps it going.
    pub fn session(&mut self, token: &str) -> Option<Session> {
        let h = hash(token);
        let t = now();
        let rec = self.kept.sessions.iter().find(|s| s.hash == h)?;
        if !rec.lasts(t) {
            return None;
        }
        let agent = rec.agent.as_ref().map(|a| Agent { access: a.access, label: a.label.clone() });
        let user = self.kept.users.iter().find(|u| u.id == rec.user && !u.disabled)?.shown();
        if t.saturating_sub(rec.used) > TOUCH_EVERY {
            let _ = self.change(|k| {
                if let Some(s) = k.sessions.iter_mut().find(|s| s.hash == h) {
                    s.used = t;
                }
                Ok(())
            });
        }
        Some(Session { id: h, user, agent })
    }

    /// What limits session `id` (its token's hash), when it is an agent token.
    pub fn agent_of(&self, id: &str) -> Option<Agent> {
        let a = self.kept.sessions.iter().find(|s| s.hash == id)?.agent.as_ref()?;
        Some(Agent { access: a.access, label: a.label.clone() })
    }

    /// A token for an agent acting for account `user`, opening files with at most `access`: its
    /// id, the token (given once) and when it ends.
    pub fn create_agent(&mut self, user: u64, access: Access, label: &str) -> Result<(String, String, u64), String> {
        let label = clean_name(label).chars().take(MAX_LABEL).collect::<String>();
        let label = if label.is_empty() { "Claude".to_string() } else { label };
        let token = figcraft_collab_net::token::secret()?;
        let id = figcraft_collab_net::token::file_id()?;
        let t = now();
        let expires = t + AGENT_SECS;
        let rec = SessionRec { hash: hash(&token), user, created: t, used: t, agent: Some(AgentRec { id: id.clone(), label, access, expires }) };
        self.change(|k| {
            k.sessions.retain(|x| x.lasts(t));
            if k.sessions.iter().filter(|s| s.user == user && s.agent.is_some()).count() >= MAX_AGENTS {
                return Err(format!("an account keeps at most {MAX_AGENTS} agent tokens: end some first"));
            }
            if k.sessions.len() >= MAX_SESSIONS {
                return Err("this server keeps too many sessions right now: try again later".into());
            }
            k.sessions.push(rec);
            Ok(())
        })?;
        Ok((id, token, expires))
    }

    /// Account `user`'s agent tokens that still work.
    pub fn agents(&self, user: u64) -> Vec<AgentTokenInfo> {
        let t = now();
        let secs = |s: u64| i64::try_from(s).unwrap_or(i64::MAX);
        self.kept
            .sessions
            .iter()
            .filter(|s| s.user == user && s.lasts(t))
            .filter_map(|s| {
                let a = s.agent.as_ref()?;
                Some(AgentTokenInfo {
                    id: a.id.clone(),
                    label: a.label.clone(),
                    access: a.access,
                    created: secs(s.created),
                    expires: secs(a.expires),
                })
            })
            .collect()
    }

    /// End account `user`'s agent token `id`: the ended session's id (its hash).
    pub fn revoke_agent(&mut self, user: u64, id: &str) -> Result<String, String> {
        let gone = self
            .kept
            .sessions
            .iter()
            .find(|s| s.user == user && s.agent.as_ref().is_some_and(|a| a.id == id))
            .map(|s| s.hash.clone())
            .ok_or("there's no such agent token")?;
        let g = gone.clone();
        self.change(|k| {
            k.sessions.retain(|s| s.hash != g);
            Ok(())
        })?;
        Ok(gone)
    }

    /// A one-time code that lets account `id` choose a new password, as admin `by` asks; its
    /// sessions and agent tokens end now. The code and when it stops working.
    pub fn reset_code(&mut self, by: u64, id: u64) -> Result<(String, u64), String> {
        if by == id {
            return Err("change your own password with your current one instead".into());
        }
        if !self.kept.users.iter().any(|u| u.id == id) {
            return Err("no such account".into());
        }
        let code = figcraft_collab_net::token::secret()?;
        let t = now();
        let rec = ResetRec { hash: hash(&code), user: id, expires: t + RESET_SECS };
        self.change(|k| {
            // One code at a time per account: a new one replaces the last.
            k.resets.retain(|r| r.user != id && r.expires > t);
            k.resets.push(rec);
            k.sessions.retain(|s| s.user != id);
            Ok(())
        })?;
        Ok((code, t + RESET_SECS))
    }

    /// Whether `code` is a reset code still open (checked before the work of hashing a password).
    pub fn reset_open(&self, code: &str) -> bool {
        let (h, t) = (hash(code), now());
        self.kept.resets.iter().any(|r| r.hash == h && r.expires > t)
    }

    /// Choose a new password with reset `code`, and sign in. The code is used up.
    pub fn reset(&mut self, code: &str, password: &str) -> Result<Signed, String> {
        let (h, t) = (hash(code), now());
        let user = self
            .kept
            .resets
            .iter()
            .find(|r| r.hash == h && r.expires > t)
            .map(|r| r.user)
            .ok_or("this reset code doesn't work: it was used or is too old; ask your admin for a new one")?;
        if self.kept.users.iter().any(|u| u.id == user && u.disabled) {
            return Err("this account is disabled: ask your admin".into());
        }
        check_password(password)?;
        let hashed = hash_password(password)?;
        self.change(|k| {
            let u = k.users.iter_mut().find(|u| u.id == user).ok_or("the account is gone")?;
            u.password = hashed;
            k.resets.retain(|r| r.user != user);
            k.sessions.retain(|s| s.user != user);
            Ok(())
        })?;
        self.new_session(user)
    }

    /// Sign in with `email` and `password`: a new session.
    pub fn sign_in(&mut self, email: &str, password: &str) -> Result<Signed, String> {
        let email = email.trim().to_lowercase();
        let Some(user) = self.kept.users.iter().find(|u| u.email == email).cloned() else {
            // As slow as a real check, so the time taken doesn't tell which emails have accounts.
            let _ = verify(password, dummy_hash());
            return Err(WRONG.into());
        };
        if !verify(password, &user.password) {
            return Err(WRONG.into());
        }
        if user.disabled {
            return Err("this account is disabled: ask your admin".into());
        }
        self.new_session(user.id)
    }

    fn new_session(&mut self, user: u64) -> Result<Signed, String> {
        let token = figcraft_collab_net::token::secret()?;
        let session = hash(&token);
        let t = now();
        let shown = self.user(user).ok_or("the account is gone")?;
        let s = session.clone();
        self.change(|k| {
            k.sessions.retain(|x| x.lasts(t));
            if k.sessions.len() >= MAX_SESSIONS {
                // The least recently used one goes.
                if let Some(i) = k.sessions.iter().enumerate().min_by_key(|(_, x)| x.used).map(|(i, _)| i) {
                    k.sessions.remove(i);
                }
            }
            k.sessions.push(SessionRec { hash: s, user, created: t, used: t, agent: None });
            Ok(())
        })?;
        Ok(Signed { token, session, user: shown, shares: Vec::new() })
    }

    /// End the session `session` (its id).
    pub fn sign_out(&mut self, session: &str) -> Result<(), String> {
        self.change(|k| {
            k.sessions.retain(|s| s.hash != session);
            Ok(())
        })
    }

    /// A one-time code that makes an account (an admin one when `admin`, else a viewer): its id
    /// and the code.
    pub fn create_invite(&mut self, admin: bool) -> Result<(String, String), String> {
        self.create_seat_invite(if admin { Seat::Admin } else { Seat::View })
    }

    /// A one-time code that makes an account with `seat`: its id and the code.
    pub fn create_seat_invite(&mut self, seat: Seat) -> Result<(String, String), String> {
        let admin = seat == Seat::Admin;
        let code = figcraft_collab_net::token::secret()?;
        let id = figcraft_collab_net::token::file_id()?;
        let t = now();
        let (h, i) = (hash(&code), id.clone());
        self.change(|k| {
            k.invites.retain(|x| x.expires > t);
            if k.invites.len() >= MAX_INVITES {
                return Err(format!("there are {MAX_INVITES} invites not used yet: withdraw some first"));
            }
            k.invites.push(Invite { id: i, hash: h, admin, created: t, expires: t + INVITE_SECS, email: None, shares: Vec::new(), seat: Some(seat) });
            Ok(())
        })?;
        Ok((id, code))
    }

    /// An invite for `email`, which has no account yet, made by sharing `file` with it (`access`):
    /// its id and code. Only `email` makes an account with it, and that account gets the file, and
    /// every other file shared with `email` while it had none.
    pub fn create_share_invite(&mut self, email: &str, file: &str, access: Access) -> Result<(String, String), String> {
        let email = check_email(email)?;
        if self.kept.users.iter().any(|u| u.email == email) {
            return Err("there is already an account with that email".into());
        }
        let code = figcraft_collab_net::token::secret()?;
        let id = figcraft_collab_net::token::file_id()?;
        let t = now();
        let (h, i) = (hash(&code), id.clone());
        self.change(|k| {
            k.invites.retain(|x| x.expires > t);
            if k.invites.len() >= MAX_INVITES {
                return Err(format!("there are {MAX_INVITES} invites not used yet: withdraw some first"));
            }
            let shares = vec![(file.to_string(), access)];
            k.invites.push(Invite { id: i, hash: h, admin: false, created: t, expires: t + INVITE_SECS, email: Some(email), shares, seat: None });
            Ok(())
        })?;
        Ok((id, code))
    }

    /// The invites not used yet: (id, admin, created, expires).
    pub fn invites(&self) -> Vec<(String, bool, u64, u64)> {
        let t = now();
        self.kept.invites.iter().filter(|i| i.expires > t).map(|i| (i.id.clone(), i.admin, i.created, i.expires)).collect()
    }

    pub fn revoke_invite(&mut self, id: &str) -> Result<(), String> {
        if !self.kept.invites.iter().any(|i| i.id == id) {
            return Err("no such invite".into());
        }
        self.change(|k| {
            k.invites.retain(|i| i.id != id);
            Ok(())
        })
    }

    /// Whether `code` is an invite still open (checked before the work of making an account).
    pub fn invite_open(&self, code: &str) -> bool {
        let (h, t) = (hash(code), now());
        self.kept.invites.iter().any(|i| i.hash == h && i.expires > t)
    }

    /// Make an account with invite `code` and sign it in. The invite is used up.
    pub fn redeem(&mut self, code: &str, email: &str, name: &str, password: &str) -> Result<Signed, String> {
        let (h, t) = (hash(code), now());
        let Some(invite) = self.kept.invites.iter().find(|i| i.hash == h && i.expires > t).cloned() else {
            return Err("this invite doesn't work: it was used, withdrawn or is too old; ask for a new one".into());
        };
        let email = check_email(email)?;
        let name = clean_name(name);
        if name.is_empty() {
            return Err("give your name: it shows on your cursor and comments".into());
        }
        check_password(password)?;
        if invite.email.as_ref().is_some_and(|for_email| *for_email != email) {
            return Err("this invite is for another email address: use the one it was sent to".into());
        }
        if self.kept.users.iter().any(|u| u.email == email) {
            return Err("there is already an account with that email: sign in instead".into());
        }
        if self.kept.users.len() >= MAX_USERS {
            return Err(format!("this server keeps at most {MAX_USERS} accounts"));
        }
        let password = hash_password(password)?;
        let (id, shares) = self.change(|k| {
            k.next_id = k.next_id.max(k.users.iter().map(|u| u.id).max().unwrap_or(0)) + 1;
            let id = k.next_id;
            // An invite sent to this email brings every file shared with it while it had no
            // account (those invites are used up too). Any other invite brings none: whoever
            // holds one can't claim files by typing someone else's email.
            let for_me = invite.email.is_some();
            let mine = |i: &Invite| i.id == invite.id || (for_me && i.email.as_deref() == Some(email.as_str()));
            let shares: Vec<(String, Access)> = k.invites.iter().filter(|i| mine(i) && i.expires > t).flat_map(|i| i.shares.clone()).collect();
            let seat = invite.seat();
            k.users.push(User {
                id,
                email: email.clone(),
                name,
                password,
                admin: seat == Seat::Admin,
                disabled: false,
                created: t,
                viewer: seat == Seat::View,
            });
            k.invites.retain(|i| !mine(i));
            Ok((id, shares))
        })?;
        log::info!("event=account_made user={id} seat={} shares={}", invite.seat().id(), shares.len());
        let mut signed = self.new_session(id)?;
        signed.shares = shares;
        Ok(signed)
    }

    pub fn users(&self) -> Vec<AccountUser> {
        self.kept.users.iter().map(User::shown).collect()
    }

    /// The account with `email` (any case).
    pub fn by_email(&self, email: &str) -> Option<AccountUser> {
        let email = email.trim().to_lowercase();
        self.kept.users.iter().find(|u| u.email == email).map(User::shown)
    }

    /// Make account `id` an admin or not, or disable or enable it, as admin `by` asks. Disabling
    /// ends its sessions. The last admin can't stop being one, and no admin changes their own.
    pub fn set_user(&mut self, by: u64, id: u64, admin: Option<bool>, disabled: Option<bool>) -> Result<(), String> {
        if by == id {
            return Err("you can't change your own account here".into());
        }
        if !self.kept.users.iter().any(|u| u.id == id) {
            return Err("no such account".into());
        }
        self.change(|k| {
            if let Some(u) = k.users.iter_mut().find(|u| u.id == id) {
                if let Some(a) = admin {
                    u.admin = a;
                }
                if let Some(d) = disabled {
                    u.disabled = d;
                }
            }
            if !k.users.iter().any(|u| u.admin && !u.disabled) {
                return Err("the server needs at least one admin who isn't disabled".into());
            }
            if disabled == Some(true) {
                k.sessions.retain(|s| s.user != id);
            }
            Ok(())
        })
    }

    /// Account `id`'s seat (`None`: no such account).
    pub fn seat(&self, id: u64) -> Option<Seat> {
        self.kept.users.iter().find(|u| u.id == id).map(User::seat)
    }

    /// Every account with its seat.
    pub fn org_users(&self) -> Vec<OrgUser> {
        self.kept.users.iter().map(User::org).collect()
    }

    /// Give account `id` `seat`, as admin `by` asks: not their own, and the server keeps an admin.
    pub fn set_seat(&mut self, by: u64, id: u64, seat: Seat) -> Result<(), String> {
        if by == id {
            return Err("you can't change your own seat: another admin does".into());
        }
        if !self.kept.users.iter().any(|u| u.id == id) {
            return Err("no such account".into());
        }
        self.change(|k| {
            if let Some(u) = k.users.iter_mut().find(|u| u.id == id) {
                (u.admin, u.viewer) = (seat == Seat::Admin, seat == Seat::View);
            }
            if !k.users.iter().any(|u| u.admin && !u.disabled) {
                return Err("the server needs at least one admin who isn't disabled".into());
            }
            Ok(())
        })
    }

    /// The teams `asking` sees: every team for an admin, else the ones they are in; by name.
    pub fn teams(&self, asking: u64, admin: bool) -> Vec<TeamInfo> {
        let mut out: Vec<TeamInfo> = self.kept.teams.iter().filter(|t| admin || t.members.contains(&asking)).map(|t| t.shown(asking)).collect();
        out.sort_by_key(|t| t.name.to_lowercase());
        out
    }

    /// Whether team `team` exists, and whether account `user` is in it.
    pub fn team_has(&self, team: &str, user: u64) -> Option<bool> {
        self.kept.teams.iter().find(|t| t.id == team).map(|t| t.members.contains(&user))
    }

    /// The members of team `team`, with their seats.
    pub fn team_members(&self, team: &str) -> Result<Vec<OrgUser>, String> {
        let t = self.kept.teams.iter().find(|t| t.id == team).ok_or(NO_TEAM)?;
        Ok(self.kept.users.iter().filter(|u| t.members.contains(&u.id)).map(User::org).collect())
    }

    /// Make a team named `name`, with `by` (the admin making it) in it.
    pub fn create_team(&mut self, by: u64, name: &str) -> Result<TeamInfo, String> {
        let name = team_name(name)?;
        let id = figcraft_collab_net::token::file_id()?;
        let rec = TeamRec { id, name, members: vec![by], created: now() };
        let shown = rec.shown(by);
        self.change(|k| {
            if k.teams.len() >= MAX_TEAMS {
                return Err(format!("this server keeps at most {MAX_TEAMS} teams"));
            }
            if k.teams.iter().any(|t| t.name.eq_ignore_ascii_case(&rec.name)) {
                return Err("there is already a team with that name".into());
            }
            k.teams.push(rec);
            Ok(())
        })?;
        Ok(shown)
    }

    pub fn rename_team(&mut self, team: &str, name: &str) -> Result<(), String> {
        let name = team_name(name)?;
        self.change(|k| {
            if k.teams.iter().any(|t| t.id != team && t.name.eq_ignore_ascii_case(&name)) {
                return Err("there is already a team with that name".into());
            }
            let t = k.teams.iter_mut().find(|t| t.id == team).ok_or(NO_TEAM)?;
            t.name = name;
            Ok(())
        })
    }

    pub fn delete_team(&mut self, team: &str) -> Result<(), String> {
        self.change(|k| {
            let before = k.teams.len();
            k.teams.retain(|t| t.id != team);
            if k.teams.len() == before { Err(NO_TEAM.into()) } else { Ok(()) }
        })
    }

    /// Put account `user` in team `team`, or take them out.
    pub fn set_team_member(&mut self, team: &str, user: u64, member: bool) -> Result<(), String> {
        if !self.kept.users.iter().any(|u| u.id == user) {
            return Err("no such account".into());
        }
        self.change(|k| {
            let t = k.teams.iter_mut().find(|t| t.id == team).ok_or(NO_TEAM)?;
            t.members.retain(|m| *m != user);
            if member {
                t.members.push(user);
            }
            Ok(())
        })
    }

    /// Change account `user`'s password; its sessions other than `keep` end.
    pub fn change_password(&mut self, user: u64, keep: &str, old: &str, new: &str) -> Result<(), String> {
        let current = self.kept.users.iter().find(|u| u.id == user).map(|u| u.password.clone()).ok_or("the account is gone")?;
        if !verify(old, &current) {
            return Err("the current password is wrong".into());
        }
        check_password(new)?;
        let hashed = hash_password(new)?;
        self.change(|k| {
            if let Some(u) = k.users.iter_mut().find(|u| u.id == user) {
                u.password = hashed;
            }
            k.sessions.retain(|s| s.user != user || s.hash == keep);
            Ok(())
        })
    }
}

/// An Argon2id hash of a random password nobody has (made once), so a sign-in for an unknown
/// email takes as long as one for a known one.
fn dummy_hash() -> &'static str {
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DUMMY.get_or_init(|| figcraft_collab_net::token::secret().and_then(|p| hash_password(&p)).unwrap_or_default())
}

fn hash_password(password: &str) -> Result<String, String> {
    let salt = figcraft_collab_net::token::secret()?;
    let salt = SaltString::encode_b64(salt.as_bytes()).map_err(|e| e.to_string())?;
    Argon2::default().hash_password(password.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| format!("couldn't keep the password: {e}"))
}

fn verify(password: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

fn check_password(password: &str) -> Result<(), String> {
    let n = password.chars().count();
    if n < MIN_PASSWORD {
        return Err(format!("choose a password of at least {MIN_PASSWORD} characters"));
    }
    if n > MAX_PASSWORD {
        return Err(format!("choose a password of at most {MAX_PASSWORD} characters"));
    }
    Ok(())
}

/// `email` in lower case, when it looks like one.
fn check_email(email: &str) -> Result<String, String> {
    let email = email.trim().to_lowercase();
    let ok = email.len() <= MAX_EMAIL
        && !email.chars().any(|c| c.is_whitespace() || c.is_control())
        && email.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.'));
    if ok { Ok(email) } else { Err("give an email address such as name@example.com".into()) }
}

/// A person's name: one line, no control characters, at most [`MAX_NAME`] characters.
/// A team's name as kept: trimmed, without control characters, not empty, cut short.
fn team_name(name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(MAX_TEAM_NAME).collect();
    if name.is_empty() { Err("give the team a name".into()) } else { Ok(name) }
}

fn clean_name(name: &str) -> String {
    let one: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    one.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect()
}
