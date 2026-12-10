//! Who may open a file with an account: its owner (the account that published it), the members
//! added to it (each with edit, comment or view), the members of the team it is in (edit), and
//! every admin; each capped by their seat (a viewer at most comments). Kept in the file's
//! `meta.json`; the accounts and teams themselves are in [`crate::accounts`].
//!
//! As in Figma, anyone who may edit a file may share it: add people, change their access or
//! remove them (never the owner). Anyone who may open it sees who else may. Sharing with an email
//! that has no account makes an invite for that email when an admin shares; its account gets the
//! file once it is made ([`Store::grant_shares`]).

use figcraft_collab::Change;
use figcraft_collab::message::{AccountFile, AccountUser, Member, RecentFile, Seat};

use super::{Access, META, Store, write_json};

/// What asking about a file one doesn't manage says.
const NOT_YOURS: &str = "only the file's owner or an admin can do that";
/// The most recently opened files an account reads at once ([`Store::recent_files`]).
const MAX_RECENT: u32 = 50;
/// What sharing a file one may only view or comment on says.
const NOT_EDITOR: &str = "only someone who can edit this file can share it";

/// What sharing a file did ([`Store::set_member`]).
#[derive(Debug, PartialEq, Eq)]
pub enum Shared {
    /// An account's access changed.
    Member,
    /// The email had no account: an invite for it was made (its id and one-time code), and its
    /// account gets the file once it is made.
    Invited { id: String, code: String },
}

impl Store {
    /// What account `user` may do in `file` now, or `None` when it may not open it.
    pub fn access_of(&self, user: &AccountUser, file: &str) -> Option<Access> {
        let e = self.files.get(file)?;
        if user.disabled {
            return None;
        }
        let seat = self.accounts.seat(user.id)?;
        if user.admin || e.meta.account_owner == Some(user.id) {
            return Some(seat.cap());
        }
        let in_team = e.meta.team.as_deref().is_some_and(|t| self.accounts.team_has(t, user.id) == Some(true));
        let shared = e.meta.members.get(&user.id).copied();
        let access = if in_team { Some(Access::Edit) } else { shared };
        access.map(|a| a.at_most(seat.cap()))
    }

    /// Account `user`'s seat (a viewer's when the account is gone).
    pub fn seat_of(&self, user: &AccountUser) -> Seat {
        self.accounts.seat(user.id).unwrap_or_default()
    }

    /// The files of team `team`, as `user` (a member or an admin) asks.
    pub fn team_files(&self, user: &AccountUser, team: &str) -> Result<Vec<AccountFile>, String> {
        match self.accounts.team_has(team, user.id) {
            None => return Err("there is no such team (it may have been deleted)".into()),
            Some(false) if !user.admin => return Err("you aren't in this team".into()),
            _ => {}
        }
        let mut files = self.account_files(user);
        files.retain(|f| self.files.get(&f.file).is_some_and(|e| e.meta.team.as_deref() == Some(team)));
        Ok(files)
    }

    /// Move `file` into team `team`, or (`None`) back to its owner's drafts, as `user` asks: its
    /// owner or an admin, an editor, into a team they are in unless an admin.
    pub fn move_file(&mut self, user: &AccountUser, file: &str, team: Option<&str>) -> Result<(), String> {
        self.manages(user, file)?;
        if self.seat_of(user) == Seat::View {
            return Err("a viewer can't move files: ask an admin for an editor's seat".into());
        }
        if let Some(t) = team {
            match self.accounts.team_has(t, user.id) {
                None => return Err("there is no such team (it may have been deleted)".into()),
                Some(false) if !user.admin => return Err("you can only move files into a team you are in".into()),
                _ => {}
            }
        }
        self.set_team(file, team.map(str::to_string))
    }

    /// Note that `file` is in `team` (or none) in its `meta.json`.
    pub(crate) fn set_team(&mut self, file: &str, team: Option<String>) -> Result<(), String> {
        let path = self.dir(file).join(META);
        let entry = self.entry(file)?;
        let before = std::mem::replace(&mut entry.meta.team, team);
        if let Err(e) = write_json(&path, &entry.meta) {
            entry.meta.team = before;
            return Err(format!("couldn't move the file: {e}"));
        }
        Ok(())
    }

    /// The files in team `team` (to move back to drafts when it is deleted).
    pub(crate) fn files_in_team(&self, team: &str) -> Vec<String> {
        self.files.iter().filter(|(_, e)| e.meta.team.as_deref() == Some(team)).map(|(id, _)| id.clone()).collect()
    }

    /// Whether `user` manages `file` (its owner, or an admin).
    fn manages(&self, user: &AccountUser, file: &str) -> Result<(), String> {
        let e = self.files.get(file).ok_or("this file isn't on the server (it may have been removed)")?;
        if user.admin || e.meta.account_owner == Some(user.id) { Ok(()) } else { Err(NOT_YOURS.into()) }
    }

    /// Whether `user` may share `file`: change who may open it (anyone who may edit it).
    fn may_share(&self, user: &AccountUser, file: &str) -> Result<(), String> {
        self.files.get(file).ok_or("this file isn't on the server (it may have been removed)")?;
        if self.access_of(user, file) == Some(Access::Edit) { Ok(()) } else { Err(NOT_EDITOR.into()) }
    }

    /// The files `user` may open, most recently changed first.
    pub fn account_files(&self, user: &AccountUser) -> Vec<AccountFile> {
        let mut out: Vec<AccountFile> = self
            .files
            .iter()
            .filter_map(|(id, e)| {
                let access = self.access_of(user, id)?;
                let owner = e.meta.account_owner == Some(user.id);
                Some(AccountFile {
                    file: id.clone(),
                    name: e.meta.name.clone(),
                    access,
                    owner,
                    updated: i64::try_from(e.meta.updated).unwrap_or(i64::MAX),
                })
            })
            .collect();
        out.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.name.cmp(&b.name)));
        out
    }

    /// The files `user` opened lately and may still open, last opened first (then by name): at
    /// most `limit`, and never more than [`MAX_RECENT`]. Only the account's own opens count,
    /// an admin's too.
    pub fn recent_files(&self, user: &AccountUser, limit: u32) -> Vec<RecentFile> {
        let mut out: Vec<RecentFile> = self
            .files
            .iter()
            .filter_map(|(id, e)| {
                let opened = *e.meta.opened_by.get(&user.id)?;
                let access = self.access_of(user, id)?;
                Some(RecentFile {
                    file: id.clone(),
                    name: e.meta.name.clone(),
                    access,
                    owner: e.meta.account_owner == Some(user.id),
                    updated: i64::try_from(e.meta.updated).unwrap_or(i64::MAX),
                    opened: i64::try_from(opened).unwrap_or(i64::MAX),
                })
            })
            .collect();
        out.sort_by(|a, b| b.opened.cmp(&a.opened).then_with(|| a.name.cmp(&b.name)));
        out.truncate(limit.min(MAX_RECENT) as usize);
        out
    }

    /// Who may open `file` (its owner first), as `user` asks: anyone who may open it.
    pub fn members(&self, user: &AccountUser, file: &str) -> Result<Vec<Member>, String> {
        self.files.get(file).ok_or("this file isn't on the server (it may have been removed)")?;
        if self.access_of(user, file).is_none() {
            return Err("you don't have access to this file".into());
        }
        let e = self.files.get(file).ok_or("the file vanished")?;
        let shown =
            |id: u64, access: Access, owner: bool| self.accounts.user(id).map(|u| Member { user: u.id, email: u.email, name: u.name, access, owner });
        let owner = e.meta.account_owner.and_then(|id| shown(id, Access::Edit, true));
        Ok(owner.into_iter().chain(e.meta.members.iter().filter_map(|(id, a)| shown(*id, *a, false))).collect())
    }

    /// Let the account with `email` open `file` with `access`, or (`None`) no longer, as `user`
    /// asks (someone who may edit it). An email with no account gets an invite when an admin asks.
    pub fn set_member(&mut self, user: &AccountUser, file: &str, email: &str, access: Option<Access>) -> Result<Shared, String> {
        self.may_share(user, file)?;
        let Some(target) = self.accounts.by_email(email) else {
            let Some(access) = access else { return Err("there is no account with that email".into()) };
            if !user.admin {
                return Err("there is no account with that email yet: ask an admin to share the file with them, which invites them".into());
            }
            let (id, code) = self.accounts.create_share_invite(email, file, access)?;
            log::info!("event=share_invite file={file} invite={id} access={}", access.id());
            return Ok(Shared::Invited { id, code });
        };
        let path = self.dir(file).join(META);
        let entry = self.entry(file)?;
        if entry.meta.account_owner == Some(target.id) {
            return Err("that's the file's owner: they always have edit access".into());
        }
        let before = entry.meta.members.clone();
        let opened_before = entry.meta.opened_by.get(&target.id).copied();
        match access {
            Some(a) => {
                entry.meta.members.insert(target.id, a);
            }
            // It leaves their Recents too.
            None => {
                entry.meta.members.remove(&target.id);
                entry.meta.opened_by.remove(&target.id);
            }
        }
        if let Err(e) = write_json(&path, &entry.meta) {
            entry.meta.members = before;
            if let Some(t) = opened_before {
                entry.meta.opened_by.insert(target.id, t);
            }
            return Err(format!("couldn't change who may open the file: {e}"));
        }
        log::info!("event=member file={file} user={} access={}", target.id, access.map_or("none", Access::id));
        Ok(Shared::Member)
    }

    /// Give account `user` the files shared with its email before it was made (from its invite):
    /// the files it got. One that is gone meanwhile is skipped, and so is one it has access to
    /// already at that level or above.
    pub fn grant_shares(&mut self, user: u64, shares: &[(String, Access)]) -> Vec<String> {
        let mut got = Vec::new();
        for (file, access) in shares {
            let path = self.dir(file).join(META);
            let Ok(entry) = self.entry(file) else { continue };
            if entry.meta.account_owner == Some(user) || entry.meta.members.get(&user).is_some_and(|a| a.covers(*access)) {
                continue;
            }
            let before = entry.meta.members.insert(user, *access);
            if let Err(e) = write_json(&path, &entry.meta) {
                match before {
                    Some(a) => entry.meta.members.insert(user, a),
                    None => entry.meta.members.remove(&user),
                };
                log::warn!("event=share_grant_failed file={file} user={user} error={e}");
                continue;
            }
            log::info!("event=member file={file} user={user} access={} via=invite", access.id());
            got.push(file.clone());
        }
        got
    }

    /// Keep a new file, owned by account `user`: its id.
    pub fn publish_account(&mut self, user: &AccountUser, name: &str, snapshot: &[Change]) -> Result<String, String> {
        if self.seat_of(user) == Seat::View {
            return Err("a viewer can't put new files on the server: ask an admin for an editor's seat".into());
        }
        let (info, ..) = self.publish_with_waiting(user.id, name, snapshot)?;
        let path = self.dir(&info.id).join(META);
        let entry = self.entry(&info.id)?;
        entry.meta.account_owner = Some(user.id);
        if let Err(e) = write_json(&path, &entry.meta) {
            let _ = self.remove(&info.id);
            return Err(format!("couldn't keep the file: {e}"));
        }
        log::info!("event=published file={} by=account user={}", info.id, user.id);
        Ok(info.id)
    }

    /// The account signed in with session token `token`: the session's id, who, and what limits it.
    pub fn account_session(&mut self, token: &str) -> Option<crate::accounts::Session> {
        self.accounts.session(token)
    }

    pub fn accounts(&mut self) -> &mut crate::accounts::Accounts {
        &mut self.accounts
    }

    /// Whether `user` may rename or remove `file` (its owner, or an admin).
    pub fn account_manages(&self, user: &AccountUser, file: &str) -> Result<(), String> {
        self.manages(user, file)
    }

    /// Run a password check for `email` from `ip`: too many wrong ones for that account from that
    /// address lock the account there for a while (elsewhere it still signs in), many more from one
    /// address lock the address, and very many from everywhere lock the account everywhere but at
    /// the addresses it signed in from lately (see [`crate::abuse::WRONG_PASSWORDS`]). People sharing
    /// an office address don't lock each other out, and nobody can lock someone else out of the
    /// addresses they use. A locked account is refused even with the right password.
    pub fn guessed_password<T>(
        &mut self,
        ip: std::net::IpAddr,
        email: &str,
        check: impl FnOnce(&mut Store) -> Result<T, String>,
    ) -> Result<T, String> {
        let now = std::time::Instant::now();
        let account = email.trim().to_lowercase();
        let minutes = |left: std::time::Duration| left.as_secs() / 60 + 1;
        if let Some(left) = self.abuse.account_locked(&account, ip, now) {
            return Err(format!("too many wrong passwords for this account: try again in {} minutes, or ask your admin to reset it", minutes(left)));
        }
        if let Some(left) = self.abuse.password_address_locked(ip, now) {
            return Err(format!("too many wrong passwords from your address: try again in {} minutes", minutes(left)));
        }
        if !self.abuse.allow(ip, crate::abuse::Action::Code, now) {
            return Err("too many tries from your address: wait a minute and try again".into());
        }
        if !self.abuse.codes_open(now) {
            return Err("sign-in is paused on this server for a while (too many wrong tries): try again later".into());
        }
        let out = check(self);
        self.abuse.password_tried(ip, &account, out.is_ok(), now);
        out
    }

    /// Run an invite or reset code check for `ip`, counted like a join code: too many wrong ones
    /// from an address lock it out for a while, and too many from everyone pause them for all.
    pub fn guessed<T>(&mut self, ip: std::net::IpAddr, check: impl FnOnce(&mut Store) -> Result<T, String>) -> Result<T, String> {
        let now = std::time::Instant::now();
        if let Some(left) = self.abuse.code_locked(ip, now) {
            return Err(format!("too many wrong tries from your address: try again in {} minutes", left.as_secs() / 60 + 1));
        }
        if !self.abuse.allow(ip, crate::abuse::Action::Code, now) {
            return Err("too many tries from your address: wait a minute and try again".into());
        }
        if !self.abuse.codes_open(now) {
            return Err("sign-in is paused on this server for a while (too many wrong tries): try again later".into());
        }
        let out = check(self);
        self.abuse.code_tried(ip, out.is_ok(), now);
        out
    }

    /// Whether the server lets people in with their accounts only (share links are refused).
    pub fn accounts_only(&self) -> bool {
        self.cfg.hosting.accounts_only
    }
}
