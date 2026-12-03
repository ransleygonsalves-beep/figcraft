//! The mirror against a fake pinned index served from memory: no network.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use clap::Parser;
use craft_font_store::{FetchError, IndexPin, is_font, sha256_hex};
use serde_json::json;

use crate::Args;
use crate::fetch::{Fetch, Retry, fetch_checked};
use crate::layout;
use crate::mirror::{Options, Selection, execute, plan, prune};

const PIN_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const GF_COMMIT: &str = "89abcdef0123456789abcdef0123456789abcdef";
const BASE: &str = "https://fonts.example.org/gf/";
const FALLBACK: &str = "https://mirror.example.org/gf/";

/// The smallest file `is_font` accepts: an sfnt whose table directory lists `glyf` and `name`
/// (sorted by tag, as readers binary-search them). `seed` makes files differ.
fn font(seed: u8) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(0x0001_0000u32.to_be_bytes());
    b.extend(2u16.to_be_bytes());
    b.extend(32u16.to_be_bytes());
    b.extend(1u16.to_be_bytes());
    b.extend(0u16.to_be_bytes());
    for (i, tag) in [b"glyf", b"name"].into_iter().enumerate() {
        b.extend(tag);
        b.extend(0u32.to_be_bytes());
        b.extend((44 + 4 * i as u32).to_be_bytes());
        b.extend(4u32.to_be_bytes());
    }
    b.extend([seed; 8]);
    b
}

/// URL -> body, recording every GET.
#[derive(Default)]
struct Fake {
    bodies: HashMap<String, Vec<u8>>,
    gets: Mutex<Vec<String>>,
}

impl Fake {
    fn gets(&self) -> Vec<String> {
        self.gets.lock().unwrap().clone()
    }

    fn font_gets(&self) -> usize {
        self.gets().iter().filter(|u| u.ends_with(".ttf")).count()
    }
}

impl Fetch for Fake {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, FetchError> {
        self.gets.lock().unwrap().push(url.to_string());
        match self.bodies.get(url) {
            Some(b) if b.len() as u64 > max => Err(FetchError::TooLarge { max }),
            Some(b) => Ok(b.clone()),
            None => Err(FetchError::Failed("HTTP 404".into())),
        }
    }
}

/// A pinned index of three families: Alpha (two files), Beta (one file, the same bytes as
/// Alpha's Regular) and Gamma (one file), each with a licence, served at `BASE`.
struct World {
    fetch: Fake,
    pin: IndexPin,
    alpha_regular: Vec<u8>,
    alpha_bold: Vec<u8>,
    gamma: Vec<u8>,
    sources: Vec<u8>,
    index_gz: Vec<u8>,
}

fn family(name: &str, dir: &str, files: &[(&str, &[u8])], fetch: &mut Fake) -> serde_json::Value {
    let licence = format!("{name} licence text").into_bytes();
    let lic_path = format!("ofl/{dir}/OFL.txt");
    let lic = json!({"path": lic_path, "size": licence.len(), "sha256": sha256_hex(&licence)});
    fetch.bodies.insert(format!("{BASE}{lic_path}"), licence);
    let files: Vec<_> = files
        .iter()
        .map(|(file, bytes)| {
            let path = format!("ofl/{dir}/{file}");
            fetch.bodies.insert(format!("{BASE}{path}"), bytes.to_vec());
            json!({"path": path, "size": bytes.len(), "sha256": sha256_hex(bytes), "weight": 400})
        })
        .collect();
    json!({"family": name, "license": "OFL", "license_file": lic, "files": files})
}

fn world() -> World {
    let mut fetch = Fake::default();
    let (alpha_regular, alpha_bold, gamma) = (font(1), font(2), font(3));
    let families = vec![
        family("Alpha", "alpha", &[("Alpha-Bold.ttf", alpha_bold.as_slice()), ("Alpha-Regular.ttf", alpha_regular.as_slice())], &mut fetch),
        family("Beta", "beta", &[("Beta-Regular.ttf", alpha_regular.as_slice())], &mut fetch),
        family("Gamma", "gamma", &[("Gamma-Regular.ttf", gamma.as_slice())], &mut fetch),
    ];
    let index = json!({"version": "1.1", "source": "google/fonts", "commit": GF_COMMIT, "base_url": BASE,
        "fallback_base_url": FALLBACK, "families": families});
    let index = serde_json::to_vec(&index).unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&index).unwrap();
    let index_gz = gz.finish().unwrap();
    let sources = json!({"version": "1.1", "indexes": [{"source": "google/fonts", "name": "Google Fonts", "curated": true,
        "path": "indexes/google-fonts.json", "size": index.len(), "sha256": sha256_hex(&index),
        "gz_path": "indexes/google-fonts.json.gz", "gz_size": index_gz.len(), "gz_sha256": sha256_hex(&index_gz), "commit": GF_COMMIT}]});
    let sources = serde_json::to_vec(&sources).unwrap();
    let pin = IndexPin { repo: "example/font-index", commit: PIN_COMMIT, sha256: Box::leak(sha256_hex(&sources).into_boxed_str()) };
    fetch.bodies.insert(pin.urls()[0].clone(), sources.clone());
    fetch.bodies.insert(pin.file_urls("indexes/google-fonts.json.gz")[0].clone(), index_gz.clone());
    World { fetch, pin, alpha_regular, alpha_bold, gamma, sources, index_gz }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("figcraft-font-mirror-tests-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn options(out: &Path) -> Options {
    Options {
        out: Some(out.to_path_buf()),
        jobs: 2,
        selection: Selection::default(),
        dry_run: false,
        prune: false,
        retry: Retry { attempts: 2, backoff: Duration::ZERO },
    }
}

/// Every file under `dir` whose name marks an unfinished write.
fn parts(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.to_string_lossy().ends_with(".part") {
                found.push(p);
            }
        }
    }
    found
}

#[test]
fn the_fake_font_passes_the_font_check() {
    // The end-to-end tests below rely on verify_font accepting these bytes.
    assert!(is_font(&font(1)));
}

#[test]
fn layout_keeps_every_path_inside_out() {
    let out = Path::new("out");
    let sha = sha256_hex(b"x");
    assert_eq!(layout::font_file(out, &sha), Some(out.join("files").join(&sha)));
    assert_eq!(layout::font_file(out, &sha.to_uppercase()), None, "file names are lowercase hex");
    assert_eq!(layout::font_file(out, "../../etc/passwd"), None);
    assert_eq!(layout::index_dir(out, PIN_COMMIT), Some(out.join("index").join(PIN_COMMIT)));
    assert_eq!(layout::index_dir(out, "main"), None);
    assert_eq!(layout::license_file(out, "roboto", "OFL.txt"), Some(out.join("licenses").join("roboto").join("OFL.txt")));
    for (dir, name) in [("..", "OFL.txt"), ("a/../b", "OFL.txt"), ("roboto", "../x"), ("roboto", ".htaccess"), ("ro\\bo", "OFL.txt"), ("", "OFL.txt")]
    {
        assert_eq!(layout::license_file(out, dir, name), None, "{dir}/{name}");
    }
    assert_eq!(layout::join_relative(out, "indexes/google-fonts.json.gz"), Some(out.join("indexes").join("google-fonts.json.gz")));
}

#[test]
fn a_written_file_is_kept_only_while_its_size_and_sha256_match() {
    let dir = scratch("has");
    let dest = dir.join("files").join("f");
    layout::write_atomic(&dest, b"hello").unwrap();
    assert!(layout::has(&dest, 5, &sha256_hex(b"hello")));
    assert!(!layout::has(&dest, 6, &sha256_hex(b"hello")), "another size");
    assert!(!layout::has(&dest, 5, &sha256_hex(b"hellO")), "same size, other bytes");
    assert!(!layout::has(&dir.join("missing"), 5, &sha256_hex(b"hello")));
    assert!(parts(&dir).is_empty());
}

#[test]
fn a_bad_copy_on_one_url_falls_through_to_the_next() {
    let mut fetch = Fake::default();
    fetch.bodies.insert("https://a.example/f".into(), b"bad".to_vec());
    fetch.bodies.insert("https://b.example/f".into(), b"good".to_vec());
    let urls = vec!["https://a.example/f".to_string(), "https://b.example/f".to_string()];
    let retry = Retry { attempts: 3, backoff: Duration::ZERO };
    let good = |b: &[u8]| if b == b"good" { Ok(()) } else { Err("mismatch".to_string()) };
    assert_eq!(fetch_checked(&fetch, &urls, 100, &retry, &good).unwrap(), b"good");
    let never = |_: &[u8]| Err::<(), _>("mismatch".to_string());
    let err = fetch_checked(&fetch, &urls, 100, &retry, &never).unwrap_err();
    assert!(err.contains("mismatch"));
    // Two from the first call, then every URL in every round.
    assert_eq!(fetch.gets().len(), 2 + 3 * urls.len());
}

#[test]
fn options_parse_with_their_defaults_and_limits() {
    let a = Args::try_parse_from(["m", "--out", "/srv/fonts", "--families", "Roboto,Lato"]).unwrap().options();
    assert_eq!(a.jobs, 4);
    assert_eq!(a.selection.families, ["Roboto", "Lato"]);
    assert_eq!(a.selection.max_family_bytes, None);
    assert!(!a.dry_run && !a.prune);
    let b = Args::try_parse_from(["m", "--dry-run", "--jobs", "2", "--max-family-bytes", "1000000"]).unwrap().options();
    assert!(b.dry_run && b.out.is_none());
    assert_eq!((b.jobs, b.selection.max_family_bytes), (2, Some(1_000_000)));
    assert!(Args::try_parse_from(["m"]).is_err(), "--out is needed for a real run");
    assert!(Args::try_parse_from(["m", "--out", "x", "--jobs", "0"]).is_err());
    assert!(Args::try_parse_from(["m", "--out", "x", "--jobs", "64"]).is_err(), "polite: at most 16 at a time");
}

#[test]
fn the_plan_dedupes_files_and_reports_what_it_leaves_out() {
    let w = world();
    let pinned = crate::mirror::load_pinned(&w.fetch, &w.pin, &Retry { attempts: 1, backoff: Duration::ZERO }).unwrap();
    let all = plan(&pinned.google, Path::new("out"), &Selection::default()).unwrap();
    assert_eq!((all.families, all.font_files, all.license_files), (3, 3, 3), "Beta's file is Alpha's Regular");
    assert_eq!(all.font_bytes, (w.alpha_regular.len() + w.alpha_bold.len() + w.gamma.len()) as u64);
    let small = Selection { families: vec![], max_family_bytes: Some(w.gamma.len() as u64) };
    let small = plan(&pinned.google, Path::new("out"), &small).unwrap();
    assert_eq!(small.skipped.len(), 1);
    assert_eq!(small.skipped[0].0, "Alpha");
    let some = Selection { families: vec!["gamma".into(), " Beta".into(), "GAMMA".into()], max_family_bytes: None };
    assert_eq!(plan(&pinned.google, Path::new("out"), &some).unwrap().families, 2);
    let unknown = Selection { families: vec!["Gamma".into(), "Nope".into()], max_family_bytes: None };
    assert!(plan(&pinned.google, Path::new("out"), &unknown).unwrap_err().contains("Nope"));
}

#[test]
fn a_run_writes_the_layout_and_a_second_run_downloads_no_fonts() {
    let w = world();
    let out = scratch("run");
    assert!(execute(&options(&out), &w.fetch, &w.pin).unwrap());
    for f in [&w.alpha_regular, &w.alpha_bold, &w.gamma] {
        assert_eq!(&std::fs::read(out.join("files").join(sha256_hex(f))).unwrap(), f);
    }
    assert_eq!(std::fs::read_dir(out.join("files")).unwrap().count(), 3);
    assert_eq!(std::fs::read(out.join("licenses/beta/OFL.txt")).unwrap(), b"Beta licence text");
    let index = out.join("index").join(PIN_COMMIT);
    assert_eq!(std::fs::read(index.join("sources.json")).unwrap(), w.sources);
    assert_eq!(std::fs::read(index.join("indexes/google-fonts.json.gz")).unwrap(), w.index_gz);
    let manifest = std::fs::read_to_string(out.join("MANIFEST.txt")).unwrap();
    assert!(manifest.contains(PIN_COMMIT) && manifest.contains("font files: 3"));
    assert_eq!(w.fetch.font_gets(), 3);

    // Resumed: nothing to fetch. Then a damaged file is fetched again, and only it.
    assert!(execute(&options(&out), &w.fetch, &w.pin).unwrap());
    assert_eq!(w.fetch.font_gets(), 3);
    std::fs::write(out.join("files").join(sha256_hex(&w.gamma)), b"damaged").unwrap();
    assert!(execute(&options(&out), &w.fetch, &w.pin).unwrap());
    assert_eq!(w.fetch.font_gets(), 4);
    assert_eq!(std::fs::read(out.join("files").join(sha256_hex(&w.gamma))).unwrap(), w.gamma);
    assert!(parts(&out).is_empty());
}

#[test]
fn a_file_that_does_not_match_the_index_is_never_written() {
    let mut w = world();
    let url = format!("{BASE}ofl/gamma/Gamma-Regular.ttf");
    w.fetch.bodies.insert(url.clone(), font(9));
    w.fetch.bodies.insert(url.replace(BASE, FALLBACK), font(9));
    let out = scratch("mismatch");
    assert!(!execute(&options(&out), &w.fetch, &w.pin).unwrap(), "a failed file fails the run");
    assert!(!out.join("files").join(sha256_hex(&w.gamma)).exists());
    assert!(!out.join("files").join(sha256_hex(&font(9))).exists());
    assert!(out.join("files").join(sha256_hex(&w.alpha_bold)).exists(), "the other files still come");
    assert!(std::fs::read_to_string(out.join("MANIFEST.txt")).unwrap().contains("Gamma-Regular.ttf"));
    assert!(parts(&out).is_empty());
}

#[test]
fn a_dry_run_writes_nothing() {
    let w = world();
    let out = scratch("dry");
    let opts = Options { dry_run: true, ..options(&out) };
    assert!(execute(&opts, &w.fetch, &w.pin).unwrap());
    assert!(!out.exists());
    assert_eq!(w.fetch.font_gets(), 0);
}

#[test]
fn prune_deletes_only_files_no_kept_index_lists() {
    let w = world();
    let out = scratch("prune");
    let stale = out.join("files").join(sha256_hex(b"an older pin's font"));
    let other = out.join("files").join("README");
    assert!(prune(&out, false).is_err(), "no index yet: nothing may be deleted");
    layout::write_atomic(&stale, b"old").unwrap();
    layout::write_atomic(&other, b"not a font file name").unwrap();
    let opts = Options { prune: true, ..options(&out) };
    assert!(execute(&opts, &w.fetch, &w.pin).unwrap());
    assert!(!stale.exists());
    assert!(other.exists(), "only sha256 names are pruned");
    assert!(out.join("files").join(sha256_hex(&w.gamma)).exists());
}
