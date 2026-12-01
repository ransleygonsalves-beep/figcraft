//! What one address may do how often: new connections, publishing without the key and messages
//! (only on a server open to the public), and reports, downloads and requests that change the
//! server's files (always, with the server key too). Each is a token
//! bucket per block an address counts in ([`ip_blocks`]: an IPv4 address, or an IPv6 /64 and its
//! /56 and /48 with 2 and 4 times the rate), so a tunnel's /48 doesn't get 65,536 /64s' worth. Publishing has a budget for
//! everyone besides ([`PUBLISHES_ALL`] times one address's). The table keeps at most
//! [`MAX_ADDRESSES`] addresses: when it is full the half used longest ago is forgotten, so a flood
//! of addresses costs bounded memory (and forgotten addresses start with full buckets).
//!
//! Join codes are short, so guessing them is held back three ways: an address may try
//! [`CODES_PER_MINUTE`] codes a minute, [`WRONG_CODES`] wrong ones in a row lock it out of codes for
//! [`CODE_LOCKOUT`] (links still join), and everyone together may get [`WRONG_CODES_PER_HOUR`]
//! wrong an hour (an attacker with many addresses is slowed to that; while it lasts, people join
//! with their links).
//!
//! Passwords are counted per account and address together: [`WRONG_PASSWORDS`] wrong ones in a row
//! for one account from one address lock that account there for [`PASSWORD_LOCKOUT`], so someone
//! elsewhere guessing a person's password can't lock that person out, and one person's typos don't
//! lock the colleagues behind the same office address. An address is locked only after
//! [`WRONG_PASSWORDS_PER_ADDRESS`] for any accounts, and an account everywhere only after
//! [`WRONG_PASSWORDS_PER_ACCOUNT`] from all addresses together (guessing spread over many).
//!
//! That "everywhere" leaves out the addresses the account signed in from in the last [`KNOWN_FOR`]:
//! otherwise anyone with a few dozen addresses could lock a person out on purpose. During such an
//! attack the person keeps signing in from home or the office (where their own [`WRONG_PASSWORDS`]
//! still lock them for a while), and only addresses new to the account are locked.
//!
//! For an account, an address counts as its [`account_block`]: an IPv4 address, or the IPv6 /48 it
//! is in. One provider's allocation holds thousands of /64s; counted apart, each would bring its own
//! [`WRONG_PASSWORDS`], so one customer could act as thousands of addresses. Per address, the limits
//! stay with [`ip_blocks`] (a /64, and its /56 and /48 with 2 and 4 times as many).

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use figcraft_collab_net::hub::{Block, ip_blocks};
use figcraft_collab_net::net::Bucket;

/// Most addresses remembered.
pub const MAX_ADDRESSES: usize = 10_000;

/// Reports one address may send an hour.
pub const REPORTS_PER_HOUR: f64 = 10.0;

/// Bytes one address may download a second (team libraries, plugins), and at once: an IPv6 /48
/// gets four times that, an eighth of everyone's budgets (32 MiB a second, 512 MiB at once). Larger
/// than the burst, a library or plugin is served once the address's budget is full, which it then
/// owes ([`Bucket::take_spread`]): it comes more slowly, never not at all.
pub const DOWNLOAD_RATE: f64 = (1u64 << 20) as f64;
pub const DOWNLOAD_BURST: f64 = (16u64 << 20) as f64;

/// Everyone together may publish without the key this many times what one address may: eight
/// times what the widest block (an IPv6 /48, four addresses' worth) may, so no block takes it all.
pub const PUBLISHES_ALL: f64 = 32.0;

/// Requests that change the server's files (join codes, links, renames, removals, blocks,
/// publishing with the key) one address may make a minute, with the server key or an owner token.
pub const ADMIN_PER_MINUTE: f64 = 60.0;

/// Join codes one address may try a minute (right or wrong).
pub const CODES_PER_MINUTE: f64 = 10.0;
/// Wrong codes in a row (within [`CODE_LOCKOUT`] of each other) that lock an address out of codes.
pub const WRONG_CODES: u32 = 10;
/// How long an address is locked out of join codes.
pub const CODE_LOCKOUT: Duration = Duration::from_secs(15 * 60);
/// Wrong codes everyone together may try an hour.
pub const WRONG_CODES_PER_HOUR: f64 = 1_000.0;

/// Wrong passwords in a row for one account from one address (within [`PASSWORD_LOCKOUT`] of each
/// other) that lock that account from that address; a right one clears them.
pub const WRONG_PASSWORDS: u32 = 5;
/// How long an account, or an address, is locked out after too many wrong passwords.
pub const PASSWORD_LOCKOUT: Duration = Duration::from_secs(15 * 60);
/// Wrong passwords in a row from one address, for any accounts, that lock the address: enough for
/// an office behind one address, few enough to stop one machine trying many accounts.
pub const WRONG_PASSWORDS_PER_ADDRESS: u32 = 50;
/// Wrong passwords in a row for one account from all addresses together that lock it everywhere
/// (an admin's reset ends it): only guessing spread over many addresses gets there.
pub const WRONG_PASSWORDS_PER_ACCOUNT: u32 = 100;
/// Most accounts, and accounts at an address, whose wrong passwords are remembered; also most
/// accounts at an address remembered as signed in there.
pub const MAX_ACCOUNTS: usize = 10_000;
/// How long an address an account signed in from stays known to it: there, the lockout after
/// [`WRONG_PASSWORDS_PER_ACCOUNT`] doesn't apply.
pub const KNOWN_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The rates (see the server's settings).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AbuseConfig {
    /// Open to the public: connections, publishing and messages are limited.
    pub open: bool,
    pub connects_per_minute: u32,
    pub publishes_per_hour: u32,
    pub messages_per_second: u32,
}

/// What an address does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Connect,
    Publish,
    Message,
    /// Presence (cursors, selections, viewports), cursor chat and pings: twice `messages_per_second`.
    Presence,
    Report,
    /// Downloading this many bytes.
    Download(usize),
    /// Trying a join code.
    Code,
    /// A request that changes the server's files ([`ADMIN_PER_MINUTE`]).
    Admin,
}

struct Address {
    connects: Bucket,
    publishes: Bucket,
    messages: Bucket,
    presence: Bucket,
    reports: Bucket,
    downloads: Bucket,
    codes: Bucket,
    admin: Bucket,
    /// Wrong join codes in a row, and when the last one was.
    wrong: u32,
    wrong_at: Instant,
    /// Locked out of join codes until then.
    locked: Option<Instant>,
    /// Wrong passwords from this address, for any accounts.
    passwords: Strikes,
    used: Instant,
}

/// Wrong tries in a row, when the last one was, and a lockout they led to.
#[derive(Clone, Copy)]
struct Strikes {
    wrong: u32,
    wrong_at: Instant,
    locked: Option<Instant>,
}

impl Strikes {
    fn new(now: Instant) -> Self {
        Self { wrong: 0, wrong_at: now, locked: None }
    }

    /// How long it is still locked, if it is.
    fn left(&self, now: Instant) -> Option<Duration> {
        Some(self.locked?.saturating_duration_since(now)).filter(|d| !d.is_zero())
    }

    /// A wrong try (`ok` false) counts toward `limit`, which locks it for `lockout`; tries further
    /// apart than `lockout` start again, and a right one clears them when `forgive`.
    fn tried(&mut self, ok: bool, forgive: bool, limit: u32, lockout: Duration, now: Instant) {
        if now.saturating_duration_since(self.wrong_at) > lockout || (ok && forgive) {
            self.wrong = 0;
        }
        if !ok {
            self.wrong += 1;
            self.wrong_at = now;
            if self.wrong >= limit {
                self.wrong = 0;
                self.locked = Some(now + lockout);
            }
        }
    }
}

/// The buckets of the addresses seen lately.
pub struct Abuse {
    cfg: AbuseConfig,
    table: HashMap<Block, Address>,
    /// Wrong passwords per account (its email as accounts compare it) from all addresses, and when
    /// last tried.
    accounts: HashMap<String, (Strikes, Instant)>,
    /// Wrong passwords per account from one address (its [`account_block`]).
    at: HashMap<(String, Block), (Strikes, Instant)>,
    /// When each account last signed in from an address (its [`account_block`]).
    known: HashMap<(String, Block), Instant>,
    /// Publishing without the key, everyone together.
    publishes: Bucket,
    /// Wrong join codes, everyone together.
    wrong_codes: Bucket,
}

/// `n` every `period` seconds on average, and all `n` at once at most.
fn bucket(n: f64, period: f64) -> Bucket {
    Bucket::new(n / period, n.max(1.0))
}

impl Abuse {
    pub fn new(cfg: AbuseConfig) -> Self {
        let publishes = bucket(f64::from(cfg.publishes_per_hour) * PUBLISHES_ALL, 3600.0);
        let (accounts, at, known) = (HashMap::new(), HashMap::new(), HashMap::new());
        Self { cfg, table: HashMap::new(), accounts, at, known, publishes, wrong_codes: bucket(WRONG_CODES_PER_HOUR, 3600.0) }
    }

    /// How long `account` (an email, compared as accounts compare it) is still locked out after
    /// wrong passwords for someone at `ip`, if it is: from that address, or everywhere unless the
    /// account signed in from that address within [`KNOWN_FOR`].
    pub fn account_locked(&self, account: &str, ip: IpAddr, now: Instant) -> Option<Duration> {
        let key = (account.to_string(), account_block(ip));
        let here = self.at.get(&key).and_then(|(s, _)| s.left(now));
        if self.known.get(&key).is_some_and(|&at| now.saturating_duration_since(at) <= KNOWN_FOR) {
            return here;
        }
        let everywhere = self.accounts.get(account).and_then(|(s, _)| s.left(now));
        here.max(everywhere)
    }

    /// `account` signed in from `ip` (with its password, an invite or a reset code): the address is
    /// known to it for [`KNOWN_FOR`]. At most [`MAX_ACCOUNTS`] are kept: when full, the half signed in
    /// longest ago is forgotten.
    pub fn signed_in(&mut self, account: &str, ip: IpAddr, now: Instant) {
        let key = (account.to_string(), account_block(ip));
        if !self.known.contains_key(&key) && self.known.len() >= MAX_ACCOUNTS {
            let mut at: Vec<Instant> = self.known.values().copied().collect();
            at.sort_unstable();
            if let Some(&cut) = at.get(at.len() / 2) {
                self.known.retain(|_, t| *t > cut);
            }
        }
        self.known.insert(key, now);
    }

    /// Clears `account`'s wrong passwords and lockouts (it chose a new password with a reset code).
    /// The addresses it signed in from stay known: they are the person's, not the guesser's.
    pub fn forgive_account(&mut self, account: &str) {
        self.accounts.remove(account);
        self.at.retain(|(a, _), _| a.as_str() != account);
    }

    /// How long `ip` is still locked out of passwords (in any block it is in), if it is.
    pub fn password_address_locked(&self, ip: IpAddr, now: Instant) -> Option<Duration> {
        ip_blocks(ip).into_iter().filter_map(|(k, _)| self.table.get(&k)?.passwords.left(now)).max()
    }

    /// `ip` tried a password for `account`, right (`ok`) or wrong. A wrong one counts toward the
    /// account's lockout at that address ([`WRONG_PASSWORDS`]) and everywhere
    /// ([`WRONG_PASSWORDS_PER_ACCOUNT`]), the address's ([`WRONG_PASSWORDS_PER_ADDRESS`]) and
    /// everyone's ([`WRONG_CODES_PER_HOUR`]); a right one clears the account's counts only and makes
    /// the address known to the account ([`Abuse::signed_in`]).
    pub fn password_tried(&mut self, ip: IpAddr, account: &str, ok: bool, now: Instant) {
        if !ok {
            self.wrong_codes.take(now);
        }
        for (k, times) in ip_blocks(ip) {
            let a = self.address(k, f64::from(times), now);
            a.passwords.tried(ok, false, WRONG_PASSWORDS_PER_ADDRESS.saturating_mul(times), PASSWORD_LOCKOUT, now);
        }
        strike(&mut self.at, (account.to_string(), account_block(ip)), ok, WRONG_PASSWORDS, now);
        strike(&mut self.accounts, account.to_string(), ok, WRONG_PASSWORDS_PER_ACCOUNT, now);
        if ok {
            self.signed_in(account, ip, now);
        }
    }

    /// How long `ip` is still locked out of join codes (in any block it is in), if it is.
    pub fn code_locked(&self, ip: IpAddr, now: Instant) -> Option<Duration> {
        let until = ip_blocks(ip).into_iter().filter_map(|(k, _)| self.table.get(&k)?.locked).max()?;
        Some(until.saturating_duration_since(now)).filter(|d| !d.is_zero())
    }

    /// Everyone together has wrong codes left to try (see [`WRONG_CODES_PER_HOUR`]).
    pub fn codes_open(&mut self, now: Instant) -> bool {
        let open = self.wrong_codes.take(now);
        if open {
            self.wrong_codes.give(1.0);
        }
        open
    }

    /// `ip` tried a join code that was right (`ok`) or wrong: a right one doesn't forgive the wrong
    /// ones before it (they only decay with time); enough wrong ones lock the address out.
    pub fn code_tried(&mut self, ip: IpAddr, ok: bool, now: Instant) {
        if !ok {
            self.wrong_codes.take(now);
        }
        for (k, times) in ip_blocks(ip) {
            let a = self.address(k, f64::from(times), now);
            if now.saturating_duration_since(a.wrong_at) > CODE_LOCKOUT {
                a.wrong = 0;
            }
            if !ok {
                a.wrong += 1;
                a.wrong_at = now;
                if a.wrong >= WRONG_CODES.saturating_mul(times) {
                    a.wrong = 0;
                    a.locked = Some(now + CODE_LOCKOUT);
                }
            }
        }
    }

    /// Whether `ip` may do `what` now (counting it, in every block it is in, when it may).
    pub fn allow(&mut self, ip: IpAddr, what: Action, now: Instant) -> bool {
        if !self.cfg.open && matches!(what, Action::Connect | Action::Publish | Action::Message | Action::Presence) {
            return true;
        }
        let keys: Vec<(Block, f64)> = ip_blocks(ip).into_iter().map(|(k, times)| (k, f64::from(times))).collect();
        // Every block must have room before any is charged.
        if !keys.iter().all(|&(k, times)| self.room(k, times, what, now)) {
            return false;
        }
        if what == Action::Publish && !self.publishes.take(now) {
            return false;
        }
        for &(k, times) in &keys {
            let (b, n) = Self::pick(self.address(k, times, now), what);
            b.take_spread(now, n);
        }
        true
    }

    /// The address's buckets, made when it is new (forgetting the oldest half when full).
    fn address(&mut self, ip: Block, times: f64, now: Instant) -> &mut Address {
        if !self.table.contains_key(&ip) && self.table.len() >= MAX_ADDRESSES {
            self.forget_oldest_half();
        }
        let c = self.cfg;
        let a = self.table.entry(ip).or_insert_with(|| Address {
            connects: bucket(f64::from(c.connects_per_minute) * times, 60.0),
            publishes: bucket(f64::from(c.publishes_per_hour) * times, 3600.0),
            // A burst of four seconds' worth (a big paste, a quick drag).
            messages: Bucket::new(f64::from(c.messages_per_second) * times, f64::from(c.messages_per_second) * times * 4.0),
            presence: Bucket::new(f64::from(c.messages_per_second) * times * 2.0, f64::from(c.messages_per_second) * times * 8.0),
            reports: bucket(REPORTS_PER_HOUR * times, 3600.0),
            downloads: Bucket::new(DOWNLOAD_RATE * times, DOWNLOAD_BURST * times),
            codes: bucket(CODES_PER_MINUTE * times, 60.0),
            admin: bucket(ADMIN_PER_MINUTE * times, 60.0),
            wrong: 0,
            wrong_at: now,
            locked: None,
            passwords: Strikes::new(now),
            used: now,
        });
        a.used = now;
        a
    }

    fn pick(a: &mut Address, what: Action) -> (&mut Bucket, f64) {
        match what {
            Action::Connect => (&mut a.connects, 1.0),
            Action::Publish => (&mut a.publishes, 1.0),
            Action::Message => (&mut a.messages, 1.0),
            Action::Presence => (&mut a.presence, 1.0),
            Action::Report => (&mut a.reports, 1.0),
            Action::Download(n) => (&mut a.downloads, n as f64),
            Action::Code => (&mut a.codes, 1.0),
            Action::Admin => (&mut a.admin, 1.0),
        }
    }

    /// The block has `what`'s tokens now (nothing is spent).
    fn room(&mut self, ip: Block, times: f64, what: Action, now: Instant) -> bool {
        let (b, n) = Self::pick(self.address(ip, times, now), what);
        if b.take_spread(now, n) {
            b.give(n);
            return true;
        }
        false
    }

    /// Addresses remembered.
    pub fn len(&self) -> usize {
        self.table.len()
    }

    /// None remembered.
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    fn forget_oldest_half(&mut self) {
        let mut used: Vec<Instant> = self.table.values().map(|a| a.used).collect();
        used.sort_unstable();
        let Some(&cut) = used.get(used.len() / 2) else { return };
        self.table.retain(|_, a| a.used > cut);
    }
}

/// The block an address counts as for an account's wrong passwords and known addresses: an IPv4
/// address, or the IPv6 /48 it is in (the widest of [`ip_blocks`]), so one IPv6 customer's thousands
/// of /64s are one address to an account.
pub fn account_block(ip: IpAddr) -> Block {
    ip_blocks(ip).last().map_or((ip, 128), |(b, _)| *b)
}

/// Counts a password try in `table` under `key` toward `limit` (a right one clears the count), at
/// most [`MAX_ACCOUNTS`] keys: when full, the half tried longest ago is forgotten, keeping every
/// key still locked out.
fn strike<K: std::hash::Hash + Eq>(table: &mut HashMap<K, (Strikes, Instant)>, key: K, ok: bool, limit: u32, now: Instant) {
    if !table.contains_key(&key) && table.len() >= MAX_ACCOUNTS {
        let mut used: Vec<Instant> = table.values().map(|(_, u)| *u).collect();
        used.sort_unstable();
        if let Some(&cut) = used.get(used.len() / 2) {
            table.retain(|_, (s, u)| *u > cut || s.left(now).is_some());
        }
    }
    let (strikes, used) = table.entry(key).or_insert((Strikes::new(now), now));
    strikes.tried(ok, true, limit, PASSWORD_LOCKOUT, now);
    *used = now;
}
