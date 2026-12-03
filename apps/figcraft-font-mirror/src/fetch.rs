//! Downloads: one GET behind a trait (so the tests serve a fake index without a network), and
//! the retries around it.

use std::time::Duration;

use craft_font_store::{Cancel, Client, FetchError, Timeouts};

/// One GET of at most `max` bytes.
pub trait Fetch: Sync {
    /// The body of `url`; more than `max` bytes is an error, not a truncated body.
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, FetchError>;
}

/// The font store's HTTPS client: rustls with built-in roots, timeouts sized for the largest
/// Google Fonts file, a User-Agent naming only the crate.
pub struct Http {
    client: Client,
    cancel: Cancel,
}

impl Default for Http {
    /// A client with the font store's default timeouts.
    fn default() -> Self {
        Self { client: Client::new(Timeouts::default()), cancel: Cancel::new() }
    }
}

impl Fetch for Http {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, FetchError> {
        self.client.get(url, max, &self.cancel, &mut |_| {})
    }
}

/// How often and how patiently a download is tried.
#[derive(Clone, Copy, Debug)]
pub struct Retry {
    /// Rounds over every URL of a file.
    pub attempts: u32,
    /// The pause before the second round; it doubles each round after.
    pub backoff: Duration,
}

impl Default for Retry {
    /// Four rounds, 2, 4 and 8 seconds apart: a CDN hiccup or a rate limit passes, a missing file
    /// fails within about 15 seconds.
    fn default() -> Self {
        Self { attempts: 4, backoff: Duration::from_secs(2) }
    }
}

/// The first body from `urls` (tried in order, round after round) that `check` accepts. A body
/// `check` refuses counts as a failed try of that URL, so a bad copy on one CDN falls through to
/// the next. The error names the last URL's problem.
pub fn fetch_checked(
    fetch: &dyn Fetch,
    urls: &[String],
    max: u64,
    retry: &Retry,
    check: &dyn Fn(&[u8]) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    let mut last = String::from("no URL to download from");
    for round in 0..retry.attempts.max(1) {
        if round > 0 {
            std::thread::sleep(retry.backoff.saturating_mul(1 << (round - 1).min(16)));
        }
        for url in urls {
            match fetch.get(url, max).map_err(|e| e.to_string()).and_then(|bytes| check(&bytes).map(|()| bytes)) {
                Ok(bytes) => return Ok(bytes),
                Err(e) => last = format!("{url}: {e}"),
            }
        }
        if urls.is_empty() {
            break;
        }
    }
    Err(last)
}
