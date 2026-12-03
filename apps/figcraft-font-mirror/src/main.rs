//! `figcraft-font-mirror`: copies the Google Fonts catalogue this build pins
//! (`craft_font_store::PINNED_INDEX`) into a folder a web server serves next to the browser build,
//! so the page loads fonts from our own server. Every file is checked against the pinned index
//! before it is written; a second run downloads only what is missing or changed. The layout is in
//! `layout.rs`; setup in docs/fonts-mirror.md.

mod fetch;
mod layout;
mod mirror;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

use crate::fetch::{Http, Retry};
use crate::mirror::{Options, Selection};

/// Mirror the pinned Google Fonts catalogue (font files, licences, index) for FigCraft's browser
/// build.
#[derive(Parser, Debug)]
#[command(name = "figcraft-font-mirror", version)]
struct Args {
    /// The mirror's folder, served as `<web root>/fonts/`. Needed unless --dry-run.
    #[arg(long, value_name = "DIR", required_unless_present = "dry_run")]
    out: Option<PathBuf>,
    /// Downloads at a time.
    #[arg(long, value_name = "N", default_value_t = 4, value_parser = clap::value_parser!(u16).range(1..=16))]
    jobs: u16,
    /// Leave out (and report) families with more bytes of font files than this.
    #[arg(long, value_name = "N")]
    max_family_bytes: Option<u64>,
    /// Print the counts and total size only; download and write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Only these families (comma-separated names, any case), for a test run.
    #[arg(long, value_name = "A,B", value_delimiter = ',')]
    families: Vec<String>,
    /// After a run without failures, delete the font files that no pin kept under `index/` lists.
    #[arg(long)]
    prune: bool,
}

impl Args {
    fn options(self) -> Options {
        Options {
            out: self.out,
            jobs: usize::from(self.jobs),
            selection: Selection { families: self.families, max_family_bytes: self.max_family_bytes },
            dry_run: self.dry_run,
            prune: self.prune,
            retry: Retry::default(),
        }
    }
}

fn main() -> ExitCode {
    let opts = Args::parse().options();
    match mirror::execute(&opts, &Http::default(), &craft_font_store::PINNED_INDEX) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("figcraft-font-mirror: {e}");
            ExitCode::FAILURE
        }
    }
}
