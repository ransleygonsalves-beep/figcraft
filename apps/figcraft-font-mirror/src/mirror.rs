//! The mirror: the pinned index, the plan of what to download, the downloads, `MANIFEST.txt`, and
//! pruning the font files no kept index lists.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use craft_font_store::{Family, FontFile, GOOGLE_FONTS, Index, IndexPin, SourcesFile, sha256_hex, verify_font};

use crate::fetch::{Fetch, Retry, fetch_checked};
use crate::layout;

/// The largest `sources.json` read (the font store's own limit).
const MAX_SOURCES_BYTES: u64 = 1 << 20;

/// Which families to mirror.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// Family names, matched ignoring case; empty for every family.
    pub families: Vec<String>,
    /// Families with more bytes of font files than this are left out and reported.
    pub max_family_bytes: Option<u64>,
}

/// What a run does.
#[derive(Clone, Debug)]
pub struct Options {
    /// The mirror's folder; needed unless `dry_run`.
    pub out: Option<PathBuf>,
    /// Downloads at a time.
    pub jobs: usize,
    pub selection: Selection,
    /// Print the plan's counts and size, download and write nothing.
    pub dry_run: bool,
    /// After a run without failures, delete the font files no index under `index/` lists.
    pub prune: bool,
    pub retry: Retry,
}

/// The pinned `sources.json` and the indexes it lists, each checked against its sha256.
pub struct Pinned {
    /// `sources.json`, byte for byte.
    pub sources: Vec<u8>,
    /// Each index as `sources.json` names it (the gzipped copy when it lists one) and its bytes.
    pub indexes: Vec<(String, Vec<u8>)>,
    /// The Google Fonts index.
    pub google: Index,
    /// The google/fonts commit it was made from.
    pub google_commit: String,
}

/// Downloads `sources.json` from `pin`'s URLs and checks it against the pinned sha256, then each
/// index it lists against the sha256 listed there.
pub fn load_pinned(fetch: &dyn Fetch, pin: &IndexPin, retry: &Retry) -> Result<Pinned, String> {
    let pinned_sha = |b: &[u8]| if sha256_hex(b) == pin.sha256 { Ok(()) } else { Err("it doesn't match the pinned sha256".to_string()) };
    let sources = fetch_checked(fetch, &pin.urls(), MAX_SOURCES_BYTES, retry, &pinned_sha)
        .map_err(|e| format!("can't download the pinned sources.json: {e}"))?;
    let file = SourcesFile::from_json(&sources).map_err(|e| format!("the pinned sources.json: {e}"))?;
    let mut indexes = Vec::new();
    let mut google = None;
    for entry in &file.indexes {
        let (path, gz, size, sha) = match entry.gz() {
            Some((p, n, h)) => (p, true, n, h),
            None => (entry.path.as_str(), false, entry.size, entry.sha256.as_str()),
        };
        let bytes = fetch_checked(fetch, &pin.file_urls(path), size, retry, &|b| check_bytes(b, size, sha))
            .map_err(|e| format!("can't download the index {path}: {e}"))?;
        if entry.source == GOOGLE_FONTS {
            let index = entry.read(&bytes, gz).map_err(|e| format!("the index {path}: {e}"))?;
            google = Some((index, entry.commit.clone()));
        }
        indexes.push((path.to_string(), bytes));
    }
    let (google, google_commit) = google.ok_or("the pinned sources.json lists no Google Fonts index")?;
    Ok(Pinned { sources, indexes, google, google_commit })
}

/// Size, then sha256: what a licence or an index must match.
fn check_bytes(b: &[u8], size: u64, sha256: &str) -> Result<(), String> {
    if b.len() as u64 != size {
        return Err(format!("{} bytes, not {size}", b.len()));
    }
    if sha256_hex(b) != sha256 {
        return Err("the sha256 doesn't match the index".into());
    }
    Ok(())
}

/// How a download is checked before it is written.
#[derive(Clone, Debug)]
pub enum Check {
    /// [`verify_font`]: size, sha256, and that every face parses and has outlines.
    Font(Box<FontFile>),
    /// Size and sha256.
    License,
}

/// One file to have in the mirror.
#[derive(Clone, Debug)]
pub struct Job {
    pub dest: PathBuf,
    /// Best first.
    pub urls: Vec<String>,
    pub size: u64,
    pub sha256: String,
    pub check: Check,
    /// What the progress lines and the MANIFEST call it: the path in google/fonts.
    pub label: String,
}

/// What a run would download: one job per distinct font file and per licence.
#[derive(Debug, Default)]
pub struct Plan {
    pub jobs: Vec<Job>,
    /// Families mirrored.
    pub families: usize,
    /// Families left out, with why.
    pub skipped: Vec<(String, String)>,
    pub font_files: usize,
    pub font_bytes: u64,
    pub largest_file: u64,
    pub license_files: usize,
}

/// The jobs for the families `selection` picks from the Google Fonts families of `index`, font
/// files deduplicated by sha256, largest first (so the long downloads don't start last). An
/// unknown family name is an error; a family that is too large or has no checksummed licence is
/// skipped and reported.
pub fn plan(index: &Index, out: &Path, selection: &Selection) -> Result<Plan, String> {
    let all: Vec<&Family> = index.families().iter().filter(|f| f.source == GOOGLE_FONTS).collect();
    let chosen = if selection.families.is_empty() { all } else { pick(&all, &selection.families)? };
    let mut plan = Plan::default();
    let mut seen = BTreeSet::new();
    for fam in chosen {
        let jobs = match family_jobs(index, fam, out, selection.max_family_bytes) {
            Ok(jobs) => jobs,
            Err(reason) => {
                plan.skipped.push((fam.family.clone(), reason));
                continue;
            }
        };
        plan.families += 1;
        for job in jobs {
            if let Check::Font(_) = job.check {
                if !seen.insert(job.sha256.clone()) {
                    continue;
                }
                plan.font_files += 1;
                plan.font_bytes += job.size;
                plan.largest_file = plan.largest_file.max(job.size);
            } else {
                plan.license_files += 1;
            }
            plan.jobs.push(job);
        }
    }
    plan.jobs.sort_by_key(|job| std::cmp::Reverse(job.size));
    Ok(plan)
}

/// The families named, in the order given, each once.
fn pick<'a>(all: &[&'a Family], names: &[String]) -> Result<Vec<&'a Family>, String> {
    let mut chosen: Vec<&Family> = Vec::new();
    let mut unknown = Vec::new();
    for name in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
        match all.iter().find(|f| f.family.eq_ignore_ascii_case(name)) {
            Some(f) if !chosen.iter().any(|c| c.family == f.family) => chosen.push(f),
            Some(_) => {}
            None => unknown.push(name),
        }
    }
    if !unknown.is_empty() {
        return Err(format!("the Google Fonts index has no family named {}", unknown.join(", ")));
    }
    Ok(chosen)
}

/// A family's licence and font files, or why the family is left out.
fn family_jobs(index: &Index, fam: &Family, out: &Path, max_bytes: Option<u64>) -> Result<Vec<Job>, String> {
    let size = fam.size();
    if let Some(max) = max_bytes.filter(|&max| size > max) {
        return Err(format!("{size} bytes of font files, over --max-family-bytes {max}"));
    }
    // The fonts are redistributed with their licence, so no licence means no fonts.
    let Some(lic) = &fam.license_file else { return Err("the index lists no licence file with a checksum".into()) };
    let dest = layout::license_file(out, fam.dir(), lic.file_name())
        .ok_or_else(|| format!("folder `{}` or licence `{}` isn't a plain name", fam.dir(), lic.file_name()))?;
    let mut jobs = vec![Job {
        dest,
        urls: index.license_urls(fam),
        size: lic.size,
        sha256: lic.sha256.clone(),
        check: Check::License,
        label: format!("{}/{}", fam.dir(), lic.file_name()),
    }];
    for f in &fam.files {
        let dest = layout::font_file(out, &f.sha256).ok_or_else(|| format!("{} has a bad sha256", f.path))?;
        let urls = index.file_urls(fam, f);
        jobs.push(Job { dest, urls, size: f.size, sha256: f.sha256.clone(), check: Check::Font(Box::new(f.clone())), label: f.path.clone() });
    }
    Ok(jobs)
}

/// What the downloads did.
#[derive(Debug, Default)]
pub struct Outcome {
    pub fetched: usize,
    pub fetched_bytes: u64,
    /// Already in the mirror with the right sha256.
    pub kept: usize,
    /// Label and error of each file that couldn't be had.
    pub failed: Vec<(String, String)>,
}

/// Runs `jobs` on `workers` threads. A file already in place with the right sha256 is kept; any
/// other is downloaded, checked and only then written.
pub fn download(fetch: &dyn Fetch, jobs: &[Job], workers: usize, retry: &Retry) -> Outcome {
    let next = AtomicUsize::new(0);
    let outcome = Mutex::new(Outcome::default());
    let total = jobs.len();
    std::thread::scope(|s| {
        for _ in 0..workers.clamp(1, total.max(1)) {
            s.spawn(|| {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let result = one(fetch, job, retry);
                    let mut o = outcome.lock().unwrap_or_else(PoisonError::into_inner);
                    let done = o.fetched + o.kept + o.failed.len() + 1;
                    match result {
                        Ok(None) => o.kept += 1,
                        Ok(Some(n)) => {
                            o.fetched += 1;
                            o.fetched_bytes += n;
                            eprintln!("[{done}/{total}] {} ({})", job.label, human(n));
                        }
                        Err(e) => {
                            eprintln!("[{done}/{total}] FAILED {}: {e}", job.label);
                            o.failed.push((job.label.clone(), e));
                        }
                    }
                }
            });
        }
    });
    let mut outcome = outcome.into_inner().unwrap_or_else(PoisonError::into_inner);
    outcome.failed.sort();
    outcome
}

/// `Ok(None)` when the file is in place already, else the bytes downloaded.
fn one(fetch: &dyn Fetch, job: &Job, retry: &Retry) -> Result<Option<u64>, String> {
    if layout::has(&job.dest, job.size, &job.sha256) {
        return Ok(None);
    }
    let check = |b: &[u8]| match &job.check {
        Check::Font(f) => verify_font(f, b).map_err(|e| e.to_string()),
        Check::License => check_bytes(b, job.size, &job.sha256),
    };
    let bytes = fetch_checked(fetch, &job.urls, job.size, retry, &check)?;
    layout::write_atomic(&job.dest, &bytes)?;
    Ok(Some(bytes.len() as u64))
}

/// Writes the pinned indexes, then `sources.json` (so a page that finds `sources.json` finds what
/// it lists), each only when what is there differs.
pub fn write_index(out: &Path, pin: &IndexPin, pinned: &Pinned) -> Result<(), String> {
    let dir = layout::index_dir(out, pin.commit).ok_or_else(|| format!("pin commit `{}` is not 40 hex digits", pin.commit))?;
    let files = pinned.indexes.iter().map(|(p, b)| (p.as_str(), b)).chain([("sources.json", &pinned.sources)]);
    for (rel, bytes) in files {
        let dest = layout::join_relative(&dir, rel).ok_or_else(|| format!("index path `{rel}` isn't a plain relative path"))?;
        if !layout::has(&dest, bytes.len() as u64, &sha256_hex(bytes)) {
            layout::write_atomic(&dest, bytes)?;
        }
    }
    Ok(())
}

/// `MANIFEST.txt`: the pin, what is mirrored, and what was left out and why.
pub fn manifest(pin: &IndexPin, pinned: &Pinned, plan: &Plan, outcome: &Outcome) -> String {
    let mut s = String::new();
    let in_index = pinned.google.families().iter().filter(|f| f.source == GOOGLE_FONTS).count();
    let _ = writeln!(s, "FigCraft font mirror (figcraft-font-mirror {})", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(s, "pin: {}@{}", pin.repo, pin.commit);
    let _ = writeln!(s, "sources.json sha256: {}", pin.sha256);
    let _ = writeln!(s, "google fonts: google/fonts@{}, {in_index} families in the index", pinned.google_commit);
    let _ = writeln!(s, "families: {} mirrored, {} skipped", plan.families, plan.skipped.len());
    let _ = writeln!(s, "font files: {}", plan.font_files);
    let _ = writeln!(s, "font bytes: {} ({})", plan.font_bytes, human(plan.font_bytes));
    let _ = writeln!(s, "largest file: {} ({})", plan.largest_file, human(plan.largest_file));
    let _ = writeln!(s, "licence files: {}", plan.license_files);
    let _ = writeln!(
        s,
        "this run: {} downloaded ({}), {} already present, {} failed",
        outcome.fetched,
        human(outcome.fetched_bytes),
        outcome.kept,
        outcome.failed.len()
    );
    for (title, list) in [("skipped families", &plan.skipped), ("failed files", &outcome.failed)] {
        if !list.is_empty() {
            let _ = writeln!(s, "\n{title}:");
            for (name, why) in list {
                let _ = writeln!(s, "  {name}: {why}");
            }
        }
    }
    s
}

/// The sha256s of every font file of the Google Fonts index of each pin kept under `index/`. Any
/// pin folder that can't be read is an error, so pruning never deletes a file a kept pin needs.
fn referenced(out: &Path) -> Result<BTreeSet<String>, String> {
    let index = out.join("index");
    let fail = |p: &Path, e: &dyn std::fmt::Display| format!("{}: {e}", p.display());
    let mut shas = BTreeSet::new();
    let mut pins = 0usize;
    for entry in fs::read_dir(&index).map_err(|e| fail(&index, &e))? {
        let dir = entry.map_err(|e| fail(&index, &e))?.path();
        if !dir.is_dir() {
            continue;
        }
        let sources_path = dir.join("sources.json");
        let sources = fs::read(&sources_path).map_err(|e| fail(&sources_path, &e))?;
        let file = SourcesFile::from_json(&sources).map_err(|e| fail(&sources_path, &e))?;
        for entry in file.indexes.iter().filter(|e| e.source == GOOGLE_FONTS) {
            let (rel, gz) = entry.gz().map_or((entry.path.as_str(), false), |(p, _, _)| (p, true));
            let path = layout::join_relative(&dir, rel).ok_or_else(|| format!("index path `{rel}` isn't a plain relative path"))?;
            let bytes = fs::read(&path).map_err(|e| fail(&path, &e))?;
            let index = entry.read(&bytes, gz).map_err(|e| fail(&path, &e))?;
            shas.extend(index.families().iter().flat_map(|f| f.files.iter().map(|x| x.sha256.clone())));
        }
        pins += 1;
    }
    if pins == 0 {
        return Err(format!("no pin under {}; nothing is pruned", index.display()));
    }
    Ok(shas)
}

/// Deletes (or with `dry_run` only counts) each `files/<sha256>` that no index under `index/`
/// lists. Other names in `files/` are left alone. Returns the files and bytes.
pub fn prune(out: &Path, dry_run: bool) -> Result<(usize, u64), String> {
    let keep = referenced(out)?;
    let files = layout::files_dir(out);
    let rd = match fs::read_dir(&files) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((0, 0)),
        Err(e) => return Err(format!("{}: {e}", files.display())),
    };
    let (mut count, mut bytes) = (0usize, 0u64);
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !layout::is_sha256(&name) || keep.contains(&name) {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if !dry_run {
            fs::remove_file(entry.path()).map_err(|e| format!("can't delete {}: {e}", entry.path().display()))?;
        }
        count += 1;
        bytes += size;
    }
    Ok((count, bytes))
}

/// The whole run: the pinned index, the plan, the downloads, the index folder, `MANIFEST.txt`,
/// then pruning when asked. `Ok(false)` when some file failed (the MANIFEST lists them).
pub fn execute(opts: &Options, fetch: &dyn Fetch, pin: &IndexPin) -> Result<bool, String> {
    let pinned = load_pinned(fetch, pin, &opts.retry)?;
    let out = opts.out.as_deref();
    let plan = plan(&pinned.google, out.unwrap_or(Path::new("")), &opts.selection)?;
    println!("pin {}@{} (google/fonts@{})", pin.repo, pin.commit, pinned.google_commit);
    println!(
        "{} families ({} skipped), {} font files, {} ({} bytes), largest file {}, {} licence files",
        plan.families,
        plan.skipped.len(),
        plan.font_files,
        human(plan.font_bytes),
        plan.font_bytes,
        human(plan.largest_file),
        plan.license_files
    );
    for (name, why) in &plan.skipped {
        println!("  skipped {name}: {why}");
    }
    if opts.dry_run {
        if let (true, Some(out)) = (opts.prune, out) {
            let (n, bytes) = prune(out, true)?;
            println!("--prune would delete {n} font files ({})", human(bytes));
        }
        return Ok(true);
    }
    let Some(out) = out else { return Err("--out is needed unless --dry-run".into()) };
    let outcome = download(fetch, &plan.jobs, opts.jobs, &opts.retry);
    write_index(out, pin, &pinned)?;
    layout::write_atomic(&layout::manifest(out), manifest(pin, &pinned, &plan, &outcome).as_bytes())?;
    println!(
        "{} downloaded ({}), {} already present, {} failed; see {}",
        outcome.fetched,
        human(outcome.fetched_bytes),
        outcome.kept,
        outcome.failed.len(),
        layout::manifest(out).display()
    );
    if !outcome.failed.is_empty() {
        // A pin with missing files is not a reason to delete the files of the pins before it.
        return Ok(false);
    }
    if opts.prune {
        let (n, bytes) = prune(out, false)?;
        println!("pruned {n} font files ({}) no kept index lists", human(bytes));
    }
    Ok(true)
}

/// Bytes in decimal units, as download sizes are usually given.
pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.1} KB", b / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", b / 1e6),
        _ => format!("{:.2} GB", b / 1e9),
    }
}
