//! Command line: `fdop locate | detect | mute | fetch | report | runs | doctor | selftest`.

use crate::pipeline::{self, AnalysisWindow, LocateArgs, Log};
use clap::{Args, Parser, Subcommand};
use fdop_core::audio::{self, AudioSelection};
use std::path::PathBuf;

/// Default `--clock-tol` (s). With `--start` the clock window is twice this. The curve match ranks
/// its answer against decoy windows of that width within about +-2 h, and needs
/// `curvematch::MIN_DECOYS` (40) of them to judge, which a window of up to 300 s gets
/// (`curvematch::max_judged_window_s`). The first default, 180 s, gave 34, so a run with a start
/// and no `--clock-tol` could never judge. 120 s is the tolerance the curve match was built and
/// checked on (48 decoys; the benchmark's R2 and R3 inputs), clear of the 150 s edge.
pub const DEFAULT_CLOCK_TOL_S: f64 = 120.0;

#[derive(Parser, Debug)]
#[command(
    name = "fdop",
    version,
    about = "Locate an audio/video recording from the Doppler curves of propeller aircraft flying past, matched against archived ADS-B tracks",
    long_about = "Give it a recording, the date(s) it was made and a coarse US region; it finds the flyovers, fits their Doppler curves, downloads the ADS-B archive for those days, finds the flights and the single place and clock that explain the curves, and writes a report with a map, a confidence radius and the nearest town and ZIP code.\n\nOnly use it on recordings you made or have permission to analyse."
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    /// Full pipeline: media + dates + region -> lat/lon, radius, map, town, ZIP.
    Locate(LocateCli),
    /// Detect and measure flyovers only (no ADS-B); writes events.json, traces and figures.
    Detect(DetectCli),
    /// Export a verified MP4 or a cleaned audio-only M4A.
    Mute {
        /// Local audio or video recording.
        media: PathBuf,
        /// Use the first audio track of this separate local file as the only soundtrack.
        #[arg(long)]
        soundtrack: Option<PathBuf>,
        /// Keep the selected original audio track in full, dropping alternate audio and copied metadata.
        #[arg(long, group = "original_audio_mode", conflicts_with = "soundtrack")]
        keep_audio: bool,
        /// Keep original sound only between START and END seconds (repeatable); silence everything else.
        #[arg(long, group = "original_audio_mode", value_name = "START..END", conflicts_with = "soundtrack")]
        keep_range: Vec<crate::mute::SilenceRange>,
        /// Mute the selected audio track between START and END seconds on the recording clock (repeatable).
        #[arg(long, group = "original_audio_mode", value_name = "START..END", conflicts_with = "soundtrack")]
        silence_range: Vec<crate::mute::SilenceRange>,
        /// Detect flyovers on the retained track and mute each measured span with this much padding on both sides.
        #[arg(long, group = "original_audio_mode", value_name = "PADDING_SECONDS", conflicts_with = "soundtrack", value_parser = parse_padding)]
        silence_detected: Option<f64>,
        /// Original audio track to keep in full or with cuts (zero-based, default 0).
        #[arg(long, value_name = "N", requires = "original_audio_mode")]
        audio_stream: Option<usize>,
        /// Keep only this zero-based channel of the original track as mono, with no downmix.
        #[arg(long, value_name = "N", requires = "original_audio_mode")]
        audio_channel: Option<usize>,
        /// Cover a rectangle in every displayed video frame with solid black pixels (repeatable).
        #[arg(long, value_name = "X,Y,WIDTH,HEIGHT")]
        mask_video: Vec<crate::video_mask::VideoMask>,
        /// Strip H.264/HEVC SEI or Motion JPEG APP1, APP13 and comment segments from the copied video.
        #[arg(long = "strip-video-metadata", visible_alias = "strip-video-sei")]
        strip_video_sei: bool,
        /// Re-audit the finished audio and publish only if every view completes with no measured flyovers.
        #[arg(long)]
        check_audio: bool,
        /// New .mp4 file, or an audio-only .m4a when keeping an original track.
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Download or import and cache ADS-B tracks for dates + region.
    Fetch(FetchCli),
    /// Render a saved locate result as Markdown on stdout, using only the saved JSON.
    Report {
        /// Run directory or path to its result.json.
        result: PathBuf,
        /// Return exit 1 if the saved result lacks a location at this grade or higher.
        #[arg(long, value_enum)]
        min_confidence: Option<ConfidenceGrade>,
    },
    /// List past `locate` runs from the run ledger.
    Runs {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        json: bool,
        /// Cache root holding runs.sqlite (default: $FDOP_CACHE, $FDOP_CACHE_DIR, $XDG_CACHE_HOME/fdop or ~/.cache/fdop).
        #[arg(long)]
        cache: Option<PathBuf>,
    },
    /// Check tools, cache and (optionally) every network service the pipeline uses.
    Doctor {
        /// Also probe the network services (adsb.lol releases, NGS geoid, Census geocoder, tiles).
        #[arg(long)]
        network: bool,
        /// Cache root to check (default: $FDOP_CACHE, $FDOP_CACHE_DIR, $XDG_CACHE_HOME/fdop or ~/.cache/fdop).
        #[arg(long)]
        cache: Option<PathBuf>,
    },
    /// Offline end-to-end test on a synthesised recording with known answer.
    Selftest {
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
}

#[derive(Args, Debug, Clone)]
pub struct Common {
    /// Cache root (ADS-B day stores, terrain, gazetteer, map tiles). Default: $FDOP_CACHE, $FDOP_CACHE_DIR, $XDG_CACHE_HOME/fdop or ~/.cache/fdop.
    #[arg(long, global = false)]
    pub cache: Option<PathBuf>,
    /// Never use the network (cached data only).
    #[arg(long)]
    pub offline: bool,
    /// Also match known jets with stable subsonic tones (experimental; uses a separate ADS-B cache).
    #[arg(long)]
    pub include_jets: bool,
    /// Less progress output on stderr.
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Args, Debug, Clone, Copy)]
pub struct AudioCli {
    /// Zero-based audio-stream ordinal (0 is the first audio track).
    #[arg(long, default_value_t = 0)]
    pub audio_stream: usize,
    /// Zero-based channel within the selected audio stream; otherwise downmix all its channels.
    #[arg(long)]
    pub audio_channel: Option<usize>,
}

impl AudioCli {
    fn selection(self) -> AudioSelection {
        AudioSelection {
            stream: self.audio_stream,
            channel: self.audio_channel,
        }
    }
}

#[derive(Args, Debug, Clone, Copy)]
pub struct AnalysisWindowCli {
    /// Begin analysis this many seconds into the original recording.
    #[arg(long, default_value_t = 0.0, value_name = "SECONDS", value_parser = parse_offset)]
    pub offset: f64,
    /// Analyze at most this many seconds after --offset (default: through the selected track's end).
    #[arg(long, value_name = "SECONDS", value_parser = parse_duration)]
    pub duration: Option<f64>,
}

impl AnalysisWindowCli {
    fn window(self) -> AnalysisWindow {
        AnalysisWindow {
            offset_s: self.offset,
            duration_s: self.duration,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, clap::ValueEnum)]
pub enum ConfidenceGrade {
    Low,
    Medium,
    High,
}

impl ConfidenceGrade {
    fn accepts(self, answer: &fdop_geo::report::Answer) -> bool {
        answer.has_location()
            && <Self as clap::ValueEnum>::from_str(&answer.confidence, false)
                .is_ok_and(|reported| reported >= self)
    }
}

#[derive(Args, Debug)]
pub struct LocateCli {
    /// Audio or video file (anything ffmpeg reads).
    pub media: PathBuf,
    /// Try individual channels when the selected track's mono mix has fewer than two measured aircraft.
    #[arg(long, conflicts_with = "audio_channel")]
    pub auto_channel: bool,
    /// Recover one audio source across tracks and channels when the first mix lacks two measured aircraft.
    #[arg(
        long,
        conflicts_with_all = ["audio_stream", "audio_channel", "auto_channel"]
    )]
    pub auto_audio: bool,
    /// Local date(s) of the recording: YYYY-MM-DD, or a range YYYY-MM-DD..YYYY-MM-DD (also "D0 to D1" or "D0,D1"; YYYY/MM/DD and YYYYMMDD work too). At most 15 days.
    #[arg(long)]
    pub dates: String,
    /// Coarse US region: "NY", "New York", a place "Oyster Bay, NY", a county "Nassau County, NY", a ZIP, "lat,lon[,km]", "S,W,N,E", or "CONUS".
    #[arg(long)]
    pub near: String,
    /// New or empty output directory (default fdop_runs/<name>_<time>).
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// Exact recording start if known (ISO 8601, e.g. 2026-09-08T19:17:30-04:00).
    #[arg(long)]
    pub start: Option<String>,
    /// Finite, nonnegative clock tolerance around --start or the file's creation_time (s). The curve
    /// match can judge a clock window of at most 300 s: with --start, a tolerance of 150 s or less.
    #[arg(long, default_value_t = DEFAULT_CLOCK_TOL_S)]
    pub clock_tol: f64,
    /// Ignore the container's creation_time metadata.
    #[arg(long)]
    pub ignore_metadata_time: bool,
    /// Maximum number of events that drive the pair join (others can still confirm).
    #[arg(long, default_value_t = 12)]
    pub max_events: usize,
    /// Skip the curve match, so the answer comes from the trace search alone.
    #[arg(long)]
    pub no_curve_match: bool,
    /// Return exit 1 if the location falls below this grade. The full report is still written.
    #[arg(long, value_enum)]
    pub min_confidence: Option<ConfidenceGrade>,
    /// Omit this attempt from the run history (runs.sqlite). Run reports and data caches are still written.
    #[arg(long)]
    pub no_history: bool,
    /// Print the result JSON on stdout.
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub audio: AudioCli,
    #[command(flatten)]
    pub window: AnalysisWindowCli,
    #[command(flatten)]
    pub common: Common,
}

#[derive(Args, Debug)]
pub struct DetectCli {
    /// Audio or video file (anything ffmpeg reads).
    pub media: PathBuf,
    /// Audit every audio stream, its mono mix and each channel of multichannel audio.
    #[arg(long, conflicts_with_all = ["audio_stream", "audio_channel", "offset", "duration"])]
    pub all_audio: bool,
    /// Audit the whole file and exit 1 on measured flyovers, location metadata, GPS tracks, captions or cover art, route attachments, or incomplete checks.
    #[arg(long, conflicts_with_all = ["audio_stream", "audio_channel", "offset", "duration"])]
    pub fail_on_findings: bool,
    /// Restrict media probing and decoding to local files and embedded data.
    #[arg(long)]
    pub offline: bool,
    /// Print the recording audit as JSON on stdout.
    #[arg(long)]
    pub json: bool,
    /// New or empty output directory (default: a fresh fdop_runs/detect or fdop_runs/detect-all).
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// Less progress output on stderr.
    #[arg(short, long)]
    pub quiet: bool,
    #[command(flatten)]
    pub audio: AudioCli,
    #[command(flatten)]
    pub window: AnalysisWindowCli,
}

#[derive(Args, Debug)]
pub struct FetchCli {
    /// Local date(s) of the recording: YYYY-MM-DD, or a range YYYY-MM-DD..YYYY-MM-DD (also "D0 to D1" or "D0,D1"; YYYY/MM/DD and YYYYMMDD work too). At most 15 days.
    #[arg(long)]
    pub dates: String,
    /// Coarse US region: "NY", "New York", a place "Oyster Bay, NY", a county "Nassau County, NY", a ZIP, "lat,lon[,km]", "S,W,N,E", or "CONUS".
    #[arg(long)]
    pub near: String,
    /// Extra padding around the region (km).
    #[arg(long, default_value_t = 30.0)]
    pub pad_km: f64,
    /// Import local adsb.lol .tar / split-part archives, or a directory of them, for uncached days (repeatable).
    #[arg(long, value_name = "PATH")]
    pub archive: Vec<PathBuf>,
    #[command(flatten)]
    pub common: Common,
}

/// Add a row to the run ledger; a failure to write it is a warning, not an error.
fn record_run(db: Option<&std::path::Path>, row: &crate::ledger::RunRow) {
    let Some(db) = db else { return };
    if let Err(e) = crate::ledger::record(db, row) {
        eprintln!(
            "fdop: warning: could not record the run in {}: {e}",
            db.display()
        );
    }
}

/// The ledger stores the number from the report without its radius basis.
fn history_location(lat: Option<f64>, lon: Option<f64>, radius: Option<f64>) -> String {
    match (lat, lon, radius) {
        (Some(lat), Some(lon), Some(m)) => {
            format!("{lat:>10.6} {lon:>11.6}  reported radius {m:.0} m (see report for basis)")
        }
        _ => "no location".into(),
    }
}

fn cache_of(c: &Common) -> PathBuf {
    c.cache
        .clone()
        .unwrap_or_else(fdop_types::default_cache_dir)
}

pub fn main() -> i32 {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("fdop: error: {e}");
            2
        }
    }
}

fn write_saved_report(
    path: &std::path::Path,
    min_confidence: Option<ConfidenceGrade>,
    mut output: impl std::io::Write,
) -> Result<i32, String> {
    let path = if path.is_dir() {
        path.join("result.json")
    } else {
        path.to_path_buf()
    };
    let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let report = serde_json::from_reader(std::io::BufReader::new(file))
        .map_err(|e| format!("invalid locate result {}: {e}", path.display()))?;
    output
        .write_all(fdop_geo::report::render_markdown(&report).as_bytes())
        .map_err(|e| format!("writing Markdown report: {e}"))?;
    Ok(i32::from(min_confidence.is_some_and(|grade| !grade.accepts(&report.answer))))
}

fn parse_padding(value: &str) -> Result<f64, String> {
    value.parse::<f64>().ok().filter(|p| p.is_finite() && *p >= 0.0)
        .ok_or_else(|| "padding must be a finite, nonnegative number of seconds".to_owned())
}

fn parse_offset(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s >= 0.0)
        .ok_or_else(|| "offset must be finite and nonnegative".to_owned())
}

fn parse_duration(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s > 0.0)
        .ok_or_else(|| "duration must be finite and positive".to_owned())
}

fn run(cli: Cli) -> Result<i32, String> {
    match cli.cmd {
        Cmd::Locate(l) => {
            let log = Log::new(l.common.quiet);
            let cache = cache_of(&l.common);
            let history_db = (!l.no_history).then(|| cache.join("runs.sqlite"));
            let args = LocateArgs {
                media: l.media.clone(),
                audio_selection: l.audio.selection(),
                analysis_window: l.window.window(),
                auto_channel: l.auto_channel,
                auto_audio: l.auto_audio,
                dates: l.dates.clone(),
                near: l.near.clone(),
                out: l.out.clone(),
                cache,
                offline: l.common.offline,
                include_jets: l.common.include_jets,
                start: l.start.clone(),
                clock_tol_s: l.clock_tol,
                ignore_metadata_time: l.ignore_metadata_time,
                max_events: l.max_events,
                curve_match: !l.no_curve_match,
                sr: 4000,
                quiet: l.common.quiet,
            };
            let (started, t0) = (pipeline::unix_now(), std::time::Instant::now());
            let mut claimed_dir = None;
            let out = match pipeline::locate_recorded(&args, &log, &mut claimed_dir) {
                Ok(o) => o,
                Err(e) => {
                    // Only this run's own partial artifacts belong in its error ledger row.
                    let claimed_dir = claimed_dir
                        .as_ref()
                        .and_then(|owner| owner.partial_output());
                    record_run(
                        history_db.as_deref(),
                        &crate::ledger::RunRow {
                            created_utc: fdop_types::time::iso_utc(started),
                            input_file: l.media.display().to_string(),
                            dates: l.dates.clone(),
                            region: l.near.clone(),
                            confidence: "error".into(),
                            headline: e.clone(),
                            run_dir: claimed_dir
                                .as_ref()
                                .map(|dir| dir.display().to_string())
                                .unwrap_or_default(),
                            total_s: t0.elapsed().as_secs_f64(),
                            ..Default::default()
                        },
                    );
                    // without -o the directory name has a timestamp the user never saw
                    return Err(
                        if l.out.is_none()
                            && let Some(run_dir) = claimed_dir
                        {
                            format!("{e} (partial outputs in {})", run_dir.display())
                        } else {
                            e
                        },
                    );
                }
            };
            let a = &out.report.answer;
            let headline = out
                .report
                .place
                .as_ref()
                .map(|p| p.headline.clone())
                .unwrap_or_default();
            record_run(
                history_db.as_deref(),
                &crate::ledger::RunRow {
                    created_utc: out.report.created_utc.clone(),
                    input_file: out.report.input_file.clone(),
                    dates: out.report.dates.clone(),
                    region: out.report.region.clone(),
                    lat: a.lat.is_finite().then_some(a.lat),
                    lon: a.lon.is_finite().then_some(a.lon),
                    radius_m: a.radius_m.is_finite().then_some(a.radius_m),
                    confidence: a.confidence.clone(),
                    headline: headline.clone(),
                    run_dir: out.run_dir.display().to_string(),
                    total_s: out
                        .report
                        .timings
                        .get("total_s")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                },
            );
            if l.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out.report).unwrap_or_default()
                );
            } else if out.found {
                let zip = out
                    .report
                    .place
                    .as_ref()
                    .and_then(|p| p.zip.clone())
                    .unwrap_or_else(|| "?".into());
                println!("location   {:.6}, {:.6}", a.lat, a.lon);
                println!("{}  ({})", a.radius_status.label(a.radius_m), a.confidence);
                println!("place      {headline}");
                println!("zip        {zip}");
                println!("verdict    {}", a.verdict);
                println!("report     {}", out.run_dir.join("report.html").display());
                if out.report.figures.iter().any(|(_, path)| path == "map.png") {
                    println!("map        {}", out.run_dir.join("map.png").display());
                }
            } else {
                println!("no location: {}", a.verdict);
                println!("report     {}", out.run_dir.join("report.html").display());
            }
            Ok(i32::from(!out.found || l.min_confidence.is_some_and(|grade| !grade.accepts(a))))
        }
        Cmd::Detect(d) => run_detect(d, std::io::stdout().lock()),
        Cmd::Mute {
            media,
            soundtrack,
            keep_audio,
            keep_range,
            silence_range,
            silence_detected,
            check_audio,
            strip_video_sei,
            mask_video,
            audio_stream,
            audio_channel,
            out,
        } => {
            let selected = audio_stream.unwrap_or(0);
            let source = match audio_channel {
                Some(n) => format!("audio stream {selected}, channel {n}"),
                None => format!("audio stream {selected}"),
            };
            let mut media = media;
            let mut ranges = silence_range;
            let mut revision = None;
            if let Some(padding) = silence_detected {
                crate::mute::validate_destination(&out, true)?;
                media = crate::mute::local_media(&media)?;
                revision = Some(crate::mute::SourceRevision::read(&media)?);
                ranges = audited_silence_ranges(&media, selected, audio_channel, padding)?;
            }
            let approved_ranges = keep_range.len();
            crate::mute::export(&media, &out, soundtrack.as_deref(), &ranges, audio_stream, revision.as_ref(),
                crate::mute::ExportChecks {
                    keep_audio,
                    keep_ranges: keep_range,
                    audio_channel,
                    strip_video_sei,
                    video_masks: mask_video,
                    audio_audit: check_audio.then_some(check_exported_audio),
                })?;
            if check_audio {
                println!("Finished audio check passed: no flyovers measured in the exported audio.");
            }
            if silence_detected.is_some() {
                println!("Wrote {} with {} measured interval(s) muted on {source}. Aircraft sound can extend beyond these cuts. Listen to the export before sharing.", out.display(), ranges.len());
            } else if !ranges.is_empty() {
                println!("Wrote {} with the requested intervals muted on {source}. Review the final recording before sharing.", out.display());
            } else if approved_ranges > 0 {
                println!("Wrote {} with original sound from {source} permitted only in {approved_ranges} requested interval(s). Review these passages before sharing.", out.display());
            } else if keep_audio {
                println!("Wrote {} with {source} retained in full. The original sound can still disclose the recording site.", out.display());
            } else if soundtrack.is_some() {
                println!("Wrote {} with one replacement soundtrack and no recognized location tags. Review the video and audit the replacement audio before sharing.", out.display());
            } else {
                println!("Wrote {}. Verified zero audio streams and no recognized location tags. Review the video itself before sharing.", out.display());
            }
            Ok(0)
        }
        Cmd::Fetch(f) => {
            let log = Log::new(f.common.quiet);
            let cache = cache_of(&f.common);
            let ctx = fdop_geo::region::RegionContext::new(cache.clone(), !f.common.offline);
            let region =
                fdop_geo::region::parse_region(&f.near, &ctx).map_err(|e| e.to_string())?;
            let (d0, d1) = pipeline::parse_dates(&f.dates)?;
            let (lo, hi) = pipeline::start_window(d0, d1, region.utc_offset_h);
            let (n, geoid_src) = fdop_data::geoid_height_with_options(
                &cache,
                region.center.0,
                region.center.1,
                f.common.offline,
            );
            if geoid_src != "ngs" {
                eprintln!(
                    "fdop: warning: using default geoid height N = {n:.0} m ({})",
                    if f.common.offline {
                        "no usable cached height in --offline mode"
                    } else {
                        "the NGS GEOID lookup failed"
                    }
                );
            }
            let mut spec = fdop_data::IngestSpec {
                bbox: region.bbox.padded_km(f.pad_km),
                t_start: lo - 1200.0,
                t_end: hi + 4.0 * 3600.0,
                geoid_n_m: n,
                keep_unknown: true,
                include_jets: f.common.include_jets,
            };
            let lg = log.clone();
            let opts = fdop_data::FetchOptions {
                offline: f.common.offline,
                progress: Some(std::sync::Arc::new(move |s: &str| lg.say(s))),
                ..Default::default()
            };
            if !f.archive.is_empty() {
                fdop_data::fetch::import_archives(&f.archive, &spec, &cache, &opts)
                    .map_err(|e| format!("ADS-B archive import: {e}"))?;
            }
            // as in `locate`: fetch the published part, name the UTC days still pending
            let (until, pending) = fdop_data::fetch::published_until_for_region(
                (spec.t_start, spec.t_end),
                spec.bbox,
                spec.include_jets,
                &cache,
                f.common.offline,
                pipeline::unix_now(),
            )
            .map_err(|e| format!("ADS-B availability: {e}"))?;
            if !pending.is_empty() {
                let why = format!(
                    "the ADS-B archive for UTC day(s) {} is not published yet{} (adsb.lol releases each UTC day a few hours after it ends)",
                    pending.join(", "),
                    if f.common.offline {
                        " or not cached"
                    } else {
                        ""
                    }
                );
                if until <= spec.t_start {
                    return Err(format!(
                        "{why}; nothing to fetch for {}: rerun later",
                        f.dates
                    ));
                }
                log.say(&format!(
                    "warning: {why}; fetching up to {} only, rerun after the release for the rest",
                    fdop_types::time::iso_utc(until)
                ));
                spec.t_end = until - 1.0;
            }
            let st = fdop_data::fetch_window(&spec, &cache, &opts).map_err(|e| e.to_string())?;
            println!(
                "{} legs, {} points cached under {}",
                st.legs.len(),
                st.n_points(),
                cache.display()
            );
            Ok(0)
        }
        Cmd::Report { result, min_confidence } => {
            write_saved_report(&result, min_confidence, std::io::stdout().lock())
        }
        Cmd::Runs { limit, json, cache } => {
            let rows = crate::ledger::list(
                &cache
                    .unwrap_or_else(fdop_types::default_cache_dir)
                    .join("runs.sqlite"),
                limit,
            )?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&rows).unwrap_or_default()
                );
            } else {
                for r in rows {
                    println!(
                        "{}  {}  {:<6}  {}  [{} | {} | {}]",
                        r.created_utc,
                        history_location(r.lat, r.lon, r.radius_m),
                        r.confidence,
                        r.headline,
                        r.input_file,
                        r.dates,
                        r.region
                    );
                }
            }
            Ok(0)
        }
        Cmd::Doctor { network, cache } => Ok(crate::doctor::run(
            network,
            &cache.unwrap_or_else(fdop_types::default_cache_dir),
        )),
        Cmd::Selftest { out } => {
            let dir = out.unwrap_or_else(|| PathBuf::from("fdop_runs").join("selftest"));
            let r = crate::selftest::run(&dir, &|s| eprintln!("{s}"))?;
            if let Some(why) = &r.no_answer {
                println!("selftest: FAIL | {why}, {} events", r.n_events);
                return Ok(1);
            }
            println!(
                "selftest: {} | error {:.1} m, radius {:.0} m, clock error {:+.2} s, {} events, flights {:?}",
                if r.ok { "PASS" } else { "FAIL" },
                r.err_m,
                r.radius_m,
                r.clock_err_s,
                r.n_events,
                r.flights
            );
            Ok(if r.ok { 0 } else { 1 })
        }
    }
}

#[derive(serde::Serialize)]
struct MeasuredPassSpan {
    event_id: String,
    first_trace_s: f64,
    last_trace_s: f64,
}

impl MeasuredPassSpan {
    fn from_trace(event_id: &str, times: &[f64]) -> Result<Self, String> {
        let mut first = f64::INFINITY;
        let mut last = f64::NEG_INFINITY;
        for &t in times {
            if !t.is_finite() {
                return Err(format!("nonfinite trace time for measured event {event_id}"));
            }
            first = first.min(t);
            last = last.max(t);
        }
        if times.is_empty() {
            return Err(format!("empty trace for measured event {event_id}"));
        }
        Ok(Self { event_id: event_id.to_owned(), first_trace_s: first, last_trace_s: last })
    }
}

#[derive(serde::Serialize)]
struct AudioAuditSummary {
    audio_stream: usize,
    audio_channel: Option<usize>,
    channels_in_stream: u32,
    audit_limited: bool,
    decoded_duration_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis_window: Option<serde_json::Value>,
    location_tag_detected: bool,
    independent_pass_count: usize,
    independent_event_ids: Vec<String>,
    measured_pass_spans: Vec<MeasuredPassSpan>,
    additional_measured_spans: Vec<MeasuredPassSpan>,
    warnings: Vec<String>,
}

#[derive(serde::Serialize)]
struct DetectionAudit {
    #[serde(flatten)]
    summary: AudioAuditSummary,
    events: Vec<fdop_core::measure::MeasuredEvent>,
}

fn measure_audio_source(
    probe: &audio::AudioProbe<'_>,
    info: &audio::MediaInfo,
    selection: AudioSelection,
    out: Option<&std::path::Path>,
    log: &std::sync::Arc<Log>,
) -> Result<DetectionAudit, String> {
    measure_audio_window(probe, info, selection, out, log, AnalysisWindow::default())
}

fn measure_audio_window(
    probe: &audio::AudioProbe<'_>,
    info: &audio::MediaInfo,
    selection: AudioSelection,
    out: Option<&std::path::Path>,
    log: &std::sync::Arc<Log>,
    window: AnalysisWindow,
) -> Result<DetectionAudit, String> {
    window.validate()?;
    log.say(&format!(
        "audio: stream {}, {}, {} {} Hz x{}",
        selection.stream,
        selection
            .channel
            .map_or_else(|| "mono downmix".to_string(), |n| format!("channel {n}")),
        info.audio_codec,
        info.sample_rate,
        info.channels
    ));
    if let Some(dir) = out {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let x = audio::decode_probed(probe, window.offset_s, window.duration_s, 4000, selection)?;
    if window.is_partial() && x.is_empty() {
        return Err("the selected analysis window contains no decoded audio".into());
    }
    let decoded_duration_s = x.len() as f64 / 4000.0;
    let analysis_window = window
        .is_partial()
        .then(|| window.summary(decoded_duration_s));
    if let (Some(out), Some(summary)) = (out, analysis_window.as_ref()) {
        std::fs::write(
            out.join("analysis_window.json"),
            serde_json::to_vec_pretty(summary).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    let low_band = pipeline::low_band_warning(&x, 4000);
    if let Some(w) = &low_band {
        eprintln!("fdop: warning: {w}");
    }
    // Use exactly the observations `locate` would search, including its bounded
    // recovery after ordinary measurement finds no aircraft and its final event IDs.
    let survey = out.map(|dir| dir.join("survey.png"));
    let measured = pipeline::measure_recording(&x, 4000, log, survey.as_deref())?;
    drop(x);
    for warning in &measured.warnings {
        eprintln!("fdop: warning: {warning}");
    }
    let mut warnings = measured.warnings;
    warnings.extend(low_band);
    if window.is_partial() {
        let notice = window.notice(decoded_duration_s);
        log.say(&notice);
        warnings.push(notice);
    }
    let location_tag_detected = info.location_iso6709.is_some();
    if location_tag_detected {
        let note = "the media carries a location tag that could disclose where it was recorded, even after audible flyovers are removed";
        eprintln!("fdop: warning: {note}");
        warnings.push(note.to_string());
    }
    let evs = measured.events;
    if let Some(out) = out {
        std::fs::write(
            out.join("events.json"),
            serde_json::to_string_pretty(&evs).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        for e in evs.iter().filter(|e| e.fit.is_some()) {
            let _ = pipeline::event_png(
                e,
                fdop_types::C_SOUND,
                &out.join(format!("{}.png", e.id)),
                None,
                "",
            );
            let _ = e.trace.write_csv(&out.join(format!("{}_trace.csv", e.id)));
        }
    }
    // A fitted harmonic can pass quality alongside another fit of the same flyover.
    // Use the search's physical eligibility and grouping for the audit count.
    let passes = fdop_core::search::independent_measured_events(&evs, 0.0);
    let ids: Vec<_> = passes.iter().map(|p| p.id.clone()).collect();
    let measured_pass_spans = passes.iter()
        .map(|pass| MeasuredPassSpan::from_trace(&pass.id, &pass.tr_t))
        .collect::<Result<_, _>>()?;
    let additional_measured_spans = additional_measured_spans(&evs, &ids)?;
    log.say(&format!(
        "{} independent aircraft passes on the selected audio{}",
        ids.len(),
        if ids.is_empty() {
            String::new()
        } else {
            format!(" ({})", ids.join(", "))
        }
    ));
    Ok(DetectionAudit {
        summary: AudioAuditSummary {
            audio_stream: selection.stream,
            audio_channel: selection.channel,
            channels_in_stream: probe.selected_info(selection)?.channels,
            audit_limited: measured.audit_limited,
            decoded_duration_s,
            analysis_window,
            location_tag_detected,
            independent_pass_count: ids.len(),
            independent_event_ids: ids,
            measured_pass_spans,
            additional_measured_spans,
            warnings,
        },
        events: evs,
    })
}

// A harmonic or duplicate fit can trace the same aircraft beyond its highest-ranked
// observation. Preserve that measured audio for editing without counting a new pass.
fn additional_measured_spans(
    events: &[fdop_core::measure::MeasuredEvent],
    independent_ids: &[String],
) -> Result<Vec<MeasuredPassSpan>, String> {
    events.iter()
        .filter(|event| event.is_aircraft_like() && !independent_ids.contains(&event.id))
        .map(|event| MeasuredPassSpan::from_trace(&event.id, &event.trace.t))
        .collect()
}

#[derive(serde::Serialize)]
struct SourceAudit {
    #[serde(flatten)]
    summary: AudioAuditSummary,
    events_file: PathBuf,
}

#[derive(Debug, PartialEq, serde::Serialize)]
struct MeasuredRange {
    start_s: f64,
    end_s: f64,
}

#[derive(serde::Serialize)]
struct TrackRanges {
    audio_stream: usize,
    measured_ranges: Vec<MeasuredRange>,
}

fn measured_ranges<'a>(
    views: impl Iterator<Item = &'a AudioAuditSummary>,
    padding_s: f64,
) -> Result<Vec<MeasuredRange>, String> {
    if !padding_s.is_finite() || padding_s < 0.0 {
        return Err("padding must be a finite, nonnegative number of seconds".into());
    }
    let mut ranges = Vec::new();
    for view in views {
        let duration = view.decoded_duration_s;
        if !duration.is_finite() || duration < 0.0
            || view.measured_pass_spans.len() != view.independent_pass_count
        {
            return Err(format!("incomplete measured timeline for audio stream {}", view.audio_stream));
        }
        for span in view.measured_pass_spans.iter().chain(&view.additional_measured_spans) {
            let first = span.first_trace_s;
            let last = span.last_trace_s;
            if !first.is_finite() || !last.is_finite() || first < 0.0 || last < first
                || first >= duration || last > duration
            {
                return Err(format!("invalid measured span for stream {} event {}", view.audio_stream, span.event_id));
            }
            // Trace timestamps include the last observation. The export uses
            // half-open intervals, so include its 4 kHz sample before padding.
            ranges.push(MeasuredRange {
                start_s: (first - padding_s).max(0.0),
                end_s: (last + 1.0 / 4000.0 + padding_s).min(duration),
            });
        }
    }
    ranges.sort_unstable_by(|a, b| a.start_s.total_cmp(&b.start_s));
    let mut merged = Vec::<MeasuredRange>::new();
    for range in ranges {
        if let Some(prev) = merged.last_mut() && range.start_s <= prev.end_s {
            prev.end_s = prev.end_s.max(range.end_s);
        } else {
            merged.push(range);
        }
    }
    Ok(merged)
}

fn measure_track_views(
    probe: &audio::AudioProbe<'_>,
    info: &audio::MediaInfo,
    out: Option<&std::path::Path>,
    log: &std::sync::Arc<Log>,
) -> Result<Vec<(String, AudioAuditSummary)>, String> {
    let mut views = Vec::new();
    let mut visit = |channel: Option<usize>| -> Result<u32, String> {
        let selection = AudioSelection { stream: info.audio_stream, channel };
        let name = match channel {
            Some(n) => format!("stream-{}-channel-{n}", selection.stream),
            None => format!("stream-{}-mix", selection.stream),
        };
        let dir = out.map(|dir| dir.join(&name));
        let audit = measure_audio_source(probe, info, selection, dir.as_deref(), log)
            .map_err(|e| format!("incomplete audio audit at {name}: {e}"))?;
        let channels = audit.summary.channels_in_stream;
        views.push((name, audit.summary));
        Ok(channels)
    };
    // The mix can cancel opposite-polarity channels. Its full decode also
    // discovers channel layouts that only occur after the stream header.
    let channels = visit(None)?;
    if channels > 1 {
        for channel in 0..channels as usize {
            visit(Some(channel))?;
        }
    }
    Ok(views)
}

/// Measure the exact local track that will be retained; all other original
/// tracks are dropped by the exporter. Keep only one view's audio in memory.
fn audited_silence_ranges(
    media: &std::path::Path,
    stream: usize,
    channel: Option<usize>,
    padding_s: f64,
) -> Result<Vec<crate::mute::SilenceRange>, String> {
    if !padding_s.is_finite() || padding_s < 0.0 {
        return Err("padding must be a finite, nonnegative number of seconds".into());
    }
    let (probe, inventory) = audio::AudioProbe::for_offline_audit(media)?;
    let info = inventory.streams.get(stream)
        .ok_or_else(|| format!("audio stream {stream} is absent ({} audio streams)", inventory.streams.len()))?;
    let log = Log::new(false);
    let views = if let Some(n) = channel {
        let selection = AudioSelection { stream, channel };
        let info = probe.selected_info(selection)?;
        let audit = measure_audio_source(&probe, &info, selection, None, &log)?;
        vec![(format!("stream-{stream}-channel-{n}"), audit.summary)]
    } else {
        measure_track_views(&probe, info, None, &log)?
    };
    detected_silence_ranges(&views, stream, padding_s)
}

fn detected_silence_ranges(
    views: &[(String, AudioAuditSummary)],
    stream: usize,
    padding_s: f64,
) -> Result<Vec<crate::mute::SilenceRange>, String> {
    if let Some((name, _)) = views.iter().find(|(_, view)| view.audit_limited) {
        return Err(format!(
            "incomplete flyover audit of {name}; cannot select automatic silence ranges; see measurement warnings"
        ));
    }
    let ranges = measured_ranges(views.iter().map(|(_, view)| view), padding_s)?;
    if ranges.is_empty() {
        return Err(format!("no measured aircraft spans on audio stream {stream}; cannot select any intervals to mute"));
    }
    let duration = views.iter().map(|(_, v)| v.decoded_duration_s).fold(0.0, f64::max);
    Ok(ranges.into_iter().map(|r| {
        crate::mute::SilenceRange::measured(r.start_s, r.end_s, r.end_s == duration)
    }).collect())
}

/// Apply the same measurement and channel coverage as the publication audit to the
/// staged, encoded file. Its stream IDs start at zero regardless of the source track.
fn check_exported_audio(
    probe: &audio::AudioProbe<'_>,
    streams: &[audio::MediaInfo],
) -> Result<(), String> {
    let log = Log::new(false);
    for info in streams {
        for (name, view) in measure_track_views(probe, info, None, &log)? {
            require_clear_audio_view(&name, &view)?;
        }
    }
    Ok(())
}

fn require_clear_audio_view(name: &str, view: &AudioAuditSummary) -> Result<(), String> {
    let ranges = measured_ranges(std::iter::once(view), 0.0)?;
    if !ranges.is_empty() {
        let times = ranges.iter()
            .map(|r| format!("{}..{}", r.start_s, r.end_s))
            .collect::<Vec<_>>().join(", ");
        return Err(format!("finished audio still contains measured flyover sound in {name} at {times} seconds; export withheld"));
    }
    if view.audit_limited {
        return Err(format!("incomplete flyover check of {name} in finished audio; see measurement warnings; export withheld"));
    }
    Ok(())
}

fn run_all_audio(d: DetectCli, mut stdout: impl std::io::Write) -> Result<i32, String> {
    let revision = crate::mute::SourceRevision::regular_file(&d.media)?;
    let (probe, inventory) = if d.offline {
        audio::AudioProbe::for_offline_audit(&d.media)
    } else {
        audio::AudioProbe::for_audit(&d.media)
    }?;
    let streams = inventory.streams;
    let location_tag_detected = inventory.location_tag_detected;
    let log = Log::new(d.quiet);
    let default = PathBuf::from("fdop_runs").join("detect-all");
    let reservation = pipeline::reserve_output(d.out.as_deref(), &default)?;
    let out = &reservation.path;
    let mut sources = Vec::new();
    let mut tracks = Vec::new();
    for info in &streams {
        let views = measure_track_views(&probe, info, Some(out), &log)
            .map_err(|e| format!("{e} (partial outputs in {})", out.display()))?;
        tracks.push(TrackRanges {
            audio_stream: info.audio_stream,
            measured_ranges: measured_ranges(views.iter().map(|(_, view)| view), 0.0)?,
        });
        sources.extend(views.into_iter().map(|(name, summary)| SourceAudit {
            summary,
            events_file: out.join(name).join("events.json"),
        }));
    }
    let subtitle_tracks = probe.audit_subtitles()?;
    let cover_art = probe.audit_cover_art()?;
    let mjpeg_streams = crate::jpeg_metadata::audit(&d.media, &probe.motion_jpeg_streams()?, d.offline);
    // Each decoder reopens the supplied path. Check that path (including any
    // symlink) before issuing a single verdict across those separate reads.
    if revision != crate::mute::SourceRevision::regular_file(&d.media)? {
        return Err(format!("input changed during the whole-file audit; partial outputs in {}", out.display()));
    }
    let review_required = location_tag_detected
        || inventory.embedded_xmp_detected
        || subtitle_tracks.iter().any(audio::SubtitleAudit::requires_review)
        || cover_art.iter().any(audio::CoverArtAudit::requires_review)
        || mjpeg_streams.iter().any(|s| s.status != crate::jpeg_metadata::Status::NoTargetMarkers)
        || !inventory.possible_location_telemetry.is_empty()
        || !inventory.possible_location_attachments.is_empty()
        || tracks.iter().any(|track| !track.measured_ranges.is_empty())
        || sources.iter().any(|source| source.summary.audit_limited);
    if d.json {
        #[derive(serde::Serialize)]
        struct WholeFileAudit {
            review_required: bool,
            audio_stream_count: usize,
            location_tag_detected: bool,
            embedded_xmp_detected: bool,
            possible_location_telemetry: Vec<audio::TelemetryTrack>,
            possible_location_attachments: Vec<audio::LocationAttachment>,
            subtitle_tracks: Vec<audio::SubtitleAudit>,
            cover_art: Vec<audio::CoverArtAudit>,
            mjpeg_streams: Vec<crate::jpeg_metadata::MjpegAudit>,
            tracks: Vec<TrackRanges>,
            sources: Vec<SourceAudit>,
        }
        let report = WholeFileAudit {
            review_required,
            audio_stream_count: streams.len(),
            location_tag_detected,
            embedded_xmp_detected: inventory.embedded_xmp_detected,
            possible_location_telemetry: inventory.possible_location_telemetry,
            possible_location_attachments: inventory.possible_location_attachments,
            subtitle_tracks,
            cover_art,
            mjpeg_streams,
            tracks,
            sources,
        };
        serde_json::to_writer_pretty(&mut stdout, &report).map_err(|e| e.to_string())?;
        writeln!(stdout).map_err(|e| e.to_string())?;
    } else {
        if streams.is_empty() {
            let metadata = if location_tag_detected {
                "recognized location tag detected"
            } else {
                "no recognized location tag detected"
            };
            writeln!(stdout, "no audio streams; {metadata}").map_err(|e| e.to_string())?;
        }
        if location_tag_detected && !streams.is_empty() {
            writeln!(stdout, "recognized location tag detected").map_err(|e| e.to_string())?;
        }
        if inventory.embedded_xmp_detected {
            writeln!(stdout, "embedded XMP metadata may contain a place or GPS coordinates and requires review").map_err(|e| e.to_string())?;
        }
        for subtitle in subtitle_tracks {
            let finding = match subtitle.status {
                audio::SubtitleStatus::CoordinatesDetected => "GPS coordinates detected",
                audio::SubtitleStatus::NoRecognizedCoordinates => "no recognized GPS coordinates",
                audio::SubtitleStatus::Uninspected => "subtitle content could not be fully checked; review required",
            };
            writeln!(stdout, "subtitle stream {} ({}): {finding}", subtitle.stream_index, subtitle.codec)
                .map_err(|e| e.to_string())?;
        }
        for stream in mjpeg_streams {
            use crate::jpeg_metadata::Status;
            let finding = match stream.status {
                Status::MetadataDetected => "embedded APP1, APP13 or comment metadata requires review",
                Status::Uninspected => "video metadata could not be fully checked",
                Status::NoTargetMarkers => "no APP1, APP13 or comment metadata found",
            };
            writeln!(stdout, "Motion JPEG stream {}: {finding}", stream.stream_index)
                .map_err(|e| e.to_string())?;
        }
        for cover in cover_art {
            let finding = match cover.status {
                audio::CoverArtStatus::GpsTagDetected => "embedded GPS tag detected",
                audio::CoverArtStatus::NoRecognizedGpsTag => "no recognized embedded GPS tag",
                audio::CoverArtStatus::Uninspected => "image metadata could not be fully checked; review required",
            };
            writeln!(stdout, "cover art stream {} ({}): {finding}", cover.stream_index, cover.codec)
                .map_err(|e| e.to_string())?;
        }
        for attachment in inventory.possible_location_attachments {
            writeln!(stdout, "attachment stream {} ({}) may contain route or location data",
                attachment.stream_index, attachment.format).map_err(|e| e.to_string())?;
        }
        for track in inventory.possible_location_telemetry {
            writeln!(
                stdout,
                "warning: data stream {} ({}) may contain location telemetry; GPS samples were not inspected",
                track.stream_index, track.codec_tag
            )
            .map_err(|e| e.to_string())?;
        }
        for track in tracks {
            writeln!(stdout, "stream {}: {} unpadded measured range(s) across all channels (start inclusive, end exclusive)",
                track.audio_stream, track.measured_ranges.len()).map_err(|e| e.to_string())?;
            for range in track.measured_ranges {
                writeln!(stdout, "  {}..{} s", range.start_s, range.end_s).map_err(|e| e.to_string())?;
            }
        }
        for source in sources {
            let s = source.summary;
            let view = s
                .audio_channel
                .map_or_else(|| "mix".to_string(), |n| format!("channel {n}"));
            writeln!(
                stdout,
                "stream {} {view}: {} independent pass(es) [{}]",
                s.audio_stream,
                s.independent_pass_count,
                source.events_file.display()
            )
            .map_err(|e| e.to_string())?;
            if s.audit_limited {
                writeln!(stdout, "  incomplete flyover coverage for this view")
                    .map_err(|e| e.to_string())?;
            }
            for pass in s.measured_pass_spans {
                writeln!(
                    stdout,
                    "  {} measured trace: {:.3} to {:.3} s into recording",
                    pass.event_id, pass.first_trace_s, pass.last_trace_s
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(i32::from(d.fail_on_findings && review_required))
}

fn run_detect(d: DetectCli, mut stdout: impl std::io::Write) -> Result<i32, String> {
    let window = d.window.window();
    window.validate()?;
    if d.all_audio || d.fail_on_findings {
        if window.is_partial() {
            return Err("whole-file audio audits cannot be restricted with --offset or --duration".into());
        }
        return run_all_audio(d, stdout);
    }
    let log = Log::new(d.quiet);
    let selection = d.audio.selection();
    let probe = if d.offline {
        audio::AudioProbe::open_offline(&d.media)
    } else {
        audio::AudioProbe::open(&d.media)
    }?;
    let info = probe.selected_info(selection)?;
    let default = PathBuf::from("fdop_runs").join("detect");
    let reservation = pipeline::reserve_output(d.out.as_deref(), &default)?;
    let out = &reservation.path;
    let audit = measure_audio_window(&probe, &info, selection, Some(out), &log, window)?;
    log.say(&format!("wrote {}", out.join("events.json").display()));
    if d.json {
        serde_json::to_writer_pretty(&mut stdout, &audit).map_err(|e| e.to_string())?;
        writeln!(stdout).map_err(|e| e.to_string())?;
        return Ok(0);
    }
    if window.is_partial() {
        writeln!(stdout, "analysis window {}..{} s; t_rec is relative to this window (add {} s for original media time)",
            window.offset_s, window.offset_s + audit.summary.decoded_duration_s, window.offset_s)
            .map_err(|e| e.to_string())?;
    }
    for e in &audit.events {
        match &e.fit {
            Some(f) => writeln!(
                stdout,
                "{:<4} t_rec {:9.2} s  f0 {:7.2} Hz  v {:6.1} m/s  d {:6.0} m  rms {:.2}  {}",
                e.id,
                f.best.t0r,
                f.best.f0,
                f.best.v,
                f.best.d,
                f.best.rmse,
                if e.quality.ok {
                    "ok".to_string()
                } else {
                    e.quality.reasons.join("; ")
                }
            ),
            None => writeln!(
                stdout,
                "{:<4} no fit: {}",
                e.id,
                e.quality.reasons.join("; ")
            ),
        }
        .map_err(|e| e.to_string())?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn history_shows_the_reported_radius_and_omits_absent_coordinates() {
        assert!(
            super::history_location(Some(0.0), Some(0.0), Some(300.0))
                .contains("reported radius 300 m (see report for basis)")
        );
        assert_eq!(super::history_location(None, None, None), "no location");
    }

    use super::*;

    #[test]
    fn mute_accepts_repeated_display_masks_with_audio_edits() {
        let cli = Cli::try_parse_from(["fdop", "mute", "in.mov", "--mask-video", "3,5,11,13",
            "--mask-video", "20,2,2,9", "--silence-range", "1..2", "-o", "out.mp4"]).unwrap();
        assert!(matches!(cli.cmd, Cmd::Mute { mask_video, silence_range, .. }
            if mask_video.len() == 2 && silence_range.len() == 1));
    }

    #[test]
    fn mute_accepts_both_video_metadata_option_names() {
        for flag in ["--strip-video-metadata", "--strip-video-sei"] {
            let cli = Cli::try_parse_from(["fdop", "mute", "in.mov", flag, "-o", "out.mp4"]).unwrap();
            assert!(matches!(cli.cmd, Cmd::Mute { strip_video_sei: true, .. }));
        }
    }

    #[test]
    fn media_analysis_windows_keep_defaults_and_reject_partial_audits() {
        for command in ["locate", "detect"] {
            let mut args = vec!["fdop", command, "recording.mkv"];
            if command == "locate" {
                args.extend(["--dates", "2026-09-08", "--near", "NY"]);
            }
            let window = |parsed: Cli| match parsed.cmd {
                Cmd::Locate(l) => l.window.window(),
                Cmd::Detect(d) => d.window.window(),
                _ => panic!("expected an audio analysis command"),
            };
            assert_eq!(
                window(Cli::try_parse_from(&args).unwrap()),
                AnalysisWindow::default()
            );
            let mut selected = args.clone();
            selected.extend([
                "--offset",
                "3600.000125",
                "--duration",
                "600",
                "--audio-stream",
                "1",
                "--audio-channel",
                "0",
            ]);
            assert_eq!(
                window(Cli::try_parse_from(selected).unwrap()),
                AnalysisWindow {
                    offset_s: 3600.000125,
                    duration_s: Some(600.0),
                }
            );
            for (flag, values) in [
                ("--offset", vec!["-1", "NaN", "inf", "-inf"]),
                ("--duration", vec!["0", "-1", "NaN", "inf", "-inf"]),
            ] {
                for value in values {
                    let mut invalid = args.clone();
                    invalid.extend([flag, value]);
                    assert!(
                        Cli::try_parse_from(invalid).is_err(),
                        "{command} {flag} {value}"
                    );
                }
            }
            let modes = if command == "locate" {
                ["--auto-audio", "--auto-channel"]
            } else {
                ["--all-audio", "--fail-on-findings"]
            };
            for mode in modes {
                for (flags, expected) in [
                    (
                        &["--offset", "1"][..],
                        AnalysisWindow {
                            offset_s: 1.0,
                            ..AnalysisWindow::default()
                        },
                    ),
                    (
                        &["--duration", "30"][..],
                        AnalysisWindow {
                            duration_s: Some(30.0),
                            ..AnalysisWindow::default()
                        },
                    ),
                    (
                        &["--offset", "3600.000125", "--duration", "600"][..],
                        AnalysisWindow {
                            offset_s: 3600.000125,
                            duration_s: Some(600.0),
                        },
                    ),
                ] {
                    let mut selected = args.clone();
                    selected.extend_from_slice(flags);
                    selected.push(mode);
                    let parsed = Cli::try_parse_from(selected);
                    if command == "locate" {
                        assert_eq!(window(parsed.unwrap()), expected, "{mode} {flags:?}");
                    } else {
                        assert!(parsed.is_err(), "{command} {flags:?} {mode}");
                    }
                }
            }
        }
    }

    #[test]
    fn report_reads_saved_results_without_the_original_media() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result.json");
        let result = serde_json::json!({
            "tool": "fdop", "version": "historical", "created_utc": "2026-01-02T00:00:00Z",
            "input_file": "absent-recording.m4a", "dates": "2026-01-01", "region": "NY",
            "answer": {"lat": null, "lon": null, "radius_m": null, "confidence": "none"},
            "heatmap": {"lats": [40.0], "lons": [-74.0], "scores": [[null]]},
            "warnings": ["No usable flyovers"]
        });
        std::fs::write(&path, result.to_string()).unwrap();
        let mut by_file = Vec::new();
        let mut by_dir = Vec::new();
        assert_eq!(write_saved_report(&path, None, &mut by_file).unwrap(), 0);
        let cmd = Cli::try_parse_from(["fdop", "report", dir.path().to_str().unwrap()]).unwrap();
        let Cmd::Report { result, min_confidence } = cmd.cmd else { panic!("expected report") };
        assert_eq!(write_saved_report(&result, min_confidence, &mut by_dir).unwrap(), 0);
        assert_eq!(by_file, by_dir);
        let markdown = std::str::from_utf8(&by_file).unwrap();
        assert!(markdown.contains("No location found"));
        assert!(markdown.contains("No usable flyovers"));
        assert!(markdown.contains("absent-recording.m4a"));

        std::fs::write(&path, r#"{"tool":"fdop"}"#).unwrap();
        let mut output = Vec::new();
        assert!(write_saved_report(&path, None, &mut output).unwrap_err().contains("invalid locate result"));
        assert!(output.is_empty());
    }

    #[test]
    fn saved_report_and_live_locate_use_the_final_answer_grade() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("result.json");
        let Cmd::Locate(live) = Cli::try_parse_from([
            "fdop", "locate", "absent.wav", "--near", "NY", "--dates", "2026-09-08",
            "--min-confidence", "medium",
        ]).unwrap().cmd else { panic!("expected locate") };
        let minimum = live.min_confidence.unwrap();
        assert!(matches!(minimum, ConfidenceGrade::Medium));
        let Cmd::Report { result, min_confidence } = Cli::try_parse_from([
            "fdop", "report", path.to_str().unwrap(), "--min-confidence", "medium",
        ]).unwrap().cmd else { panic!("expected report") };
        assert!(matches!(min_confidence, Some(ConfidenceGrade::Medium)));
        for (grade, lat, expected) in [
            ("high", Some(40.0), 0), ("medium", Some(40.0), 0),
            ("low", Some(40.0), 1), ("none", None, 1),
            ("high", None, 1), ("unknown", Some(40.0), 1),
        ] {
            let data = serde_json::json!({
                "tool": "fdop", "version": "test", "created_utc": "", "input_file": "absent.wav",
                "dates": "", "region": "NY",
                "answer": { "lat": lat, "lon": -74.0, "radius_m": 100.0, "confidence": grade },
                "extra": { "discarded_trace": { "confidence": "high" } }
            });
            let answer = serde_json::from_value(data["answer"].clone()).unwrap();
            assert_eq!(minimum.accepts(&answer), expected == 0);
            std::fs::write(&result, data.to_string()).unwrap();
            let mut output = Vec::new();
            assert_eq!(write_saved_report(&result, min_confidence, &mut output).unwrap(), expected);
            assert!(std::str::from_utf8(&output).unwrap().contains("absent.wav"));
        }
    }

    #[test]
    fn locate_no_history_leaves_new_and_existing_ledgers_untouched() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let db = cache.join("runs.sqlite");
        let attempt = |name: &str, no_history: bool| {
            let media = root.path().join(name);
            let mut args = vec![
                "fdop", "locate", media.to_str().unwrap(), "--dates", "2026-09-08",
                "--near", "NY", "--offline", "--cache", cache.to_str().unwrap(),
            ];
            if no_history {
                args.push("--no-history");
            }
            let err = run(Cli::try_parse_from(args).unwrap()).unwrap_err();
            assert!(err.contains("not a file"), "{err}");
        };

        attempt("first-private.wav", true);
        assert!(!db.exists());

        attempt("recorded.wav", false);
        let rows = crate::ledger::list(&db, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].confidence, "error");
        assert!(std::path::Path::new(&rows[0].input_file).ends_with("recorded.wav"));

        attempt("second-private.wav", true);
        let after = crate::ledger::list(&db, 10).unwrap();
        assert_eq!(serde_json::to_value(after).unwrap(), serde_json::to_value(rows).unwrap());
    }

    #[test]
    fn fetch_accepts_repeatable_local_archives_without_network() {
        let Cmd::Fetch(f) = Cli::try_parse_from([
            "fdop", "fetch", "--dates", "2026-09-08", "--near", "NY",
            "--archive", "downloads", "--archive", "v2026.09.08-planes-readsb-prod-0.tar.aa",
            "--offline", "--include-jets",
        ]).unwrap().cmd else { panic!("expected fetch") };
        assert_eq!(f.archive, [
            PathBuf::from("downloads"),
            PathBuf::from("v2026.09.08-planes-readsb-prod-0.tar.aa"),
        ]);
        assert!(f.common.offline && f.common.include_jets);
        assert_eq!(f.dates, "2026-09-08");
    }

    #[test]
    fn jet_catalogue_is_explicit_for_locate_and_fetch() {
        for subcommand in ["locate", "fetch"] {
            let mut args = vec!["fdop", subcommand];
            if subcommand == "locate" {
                args.push("clip.wav");
            }
            args.extend(["--dates", "2026-09-08", "--near", "NY"]);
            for include_jets in [false, true] {
                let actual = match Cli::try_parse_from(&args).unwrap().cmd {
                    Cmd::Locate(l) => l.common.include_jets,
                    Cmd::Fetch(f) => f.common.include_jets,
                    _ => panic!("expected catalogue command"),
                };
                assert_eq!(actual, include_jets);
                args.push("--include-jets");
            }
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn detect_uses_locates_recovered_aircraft_and_event_ids() {
        use fdop_core::{detect, measure, physics, search};
        use std::process::Command;

        let dir = std::env::temp_dir().join(format!(
            "fdop-detect-recovery-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // The complete 30 s late-pass case from the recording-measurement regression.
        // Float PCM preserves the exact samples across both test containers.
        for (label, amplitude, n_aircraft) in [("fast", 0.32, 1), ("noise", 0.0, 0)] {
            let mut seed = 4242u64;
            let pcm: Vec<f32> = (0..30 * 4000)
                .map(|i| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let t = i as f64 / 4000.0;
                    let tau = physics::retarded_tau(t, 19.37 - 700.0 / 343.0, 245.0, 700.0, 343.0);
                    let range = physics::cv_radial(tau, 245.0, 700.0).0;
                    let tone =
                        amplitude * 700.0 / range * (std::f64::consts::TAU * 83.0 * tau).sin();
                    let noise = 0.3 * (2.0 * seed as f64 / u64::MAX as f64 - 1.0);
                    (tone + noise + 0.03 * (std::f64::consts::TAU * 250.0 * t).sin()) as f32
                })
                .collect();
            let raw = dir.join(format!("{label}.f32le"));
            // Matroska carries arbitrary per-stream text tags through FFmpeg.
            let tagged = label == "noise";
            let extension = if tagged { "mka" } else { "wav" };
            let media = dir.join(format!("{label}.{extension}"));
            let out = dir.join(label);
            std::fs::write(
                &raw,
                pcm.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>(),
            )
            .unwrap();
            let mut encoder = Command::new("ffmpeg");
            encoder
                .args([
                    "-nostdin", "-v", "error", "-f", "f32le", "-ar", "4000", "-ac", "1", "-i",
                ])
                .arg(&raw)
                .args(["-c:a", "pcm_f32le"]);
            if tagged {
                encoder.args(["-metadata:s:a:0", "location=private-place-marker"]);
            }
            let encoded = encoder
                .arg(&media)
                .output()
                .expect("ffmpeg is required for the media command regression");
            assert!(
                encoded.status.success(),
                "{}",
                String::from_utf8_lossy(&encoded.stderr)
            );
            let decoded = audio::decode(&media, 0.0, None, 4000).unwrap();
            assert_eq!(decoded, pcm);

            // The separate detector path formerly used by this command misses the pass.
            let dp = detect::DetectParams::default();
            let (ls, lin) = detect::survey(&decoded, 4000, &dp).unwrap();
            let ordinary = detect::detect(&ls, &dp);
            let original_events: Vec<_> = ordinary
                .iter()
                .filter(|d| d.harmonic_of.is_none() && d.score >= dp.thr_silence_db)
                .map(|d| {
                    measure::measure_family(
                        &decoded,
                        4000,
                        &lin,
                        d,
                        &ordinary,
                        "original",
                        &measure::MeasureParams::default(),
                    )
                })
                .collect();
            assert!(search::independent_measured_events(&original_events, 0.0).is_empty());

            let expected =
                pipeline::measure_recording(&decoded, 4000, &Log::new(true), None).unwrap();
            let selected = search::independent_measured_events(&expected.events, 0.0);
            assert_eq!(selected.len(), n_aircraft, "{label}");
            if n_aircraft > 0 {
                let best = expected
                    .events
                    .iter()
                    .find(|e| e.id == selected[0].id)
                    .unwrap()
                    .fit
                    .as_ref()
                    .unwrap()
                    .best;
                assert!((best.f0 - 83.0).abs() < 0.3, "{best:?}");
                assert!((best.v - 245.0).abs() < 4.0, "{best:?}");
                assert!((best.d / 700.0 - 1.0).abs() < 0.08, "{best:?}");
                assert!((best.t0r - 19.37).abs() < 0.3, "{best:?}");
            }
            let cli = Cli::try_parse_from([
                "fdop",
                "detect",
                media.to_str().unwrap(),
                "-o",
                out.to_str().unwrap(),
                "--quiet",
                "--json",
            ])
            .unwrap();
            let Cmd::Detect(d) = cli.cmd else {
                unreachable!()
            };
            let mut stdout = Vec::new();
            assert_eq!(run_detect(d, &mut stdout).unwrap(), 0);
            let audit: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
            assert_eq!(audit["independent_pass_count"], n_aircraft);
            assert_eq!(
                audit["independent_event_ids"],
                serde_json::json!(selected.iter().map(|pass| &pass.id).collect::<Vec<_>>())
            );
            let spans = audit["measured_pass_spans"].as_array().unwrap();
            assert_eq!(spans.len(), n_aircraft);
            let expected_extra: Vec<_> = expected.events.iter()
                .filter(|e| e.is_aircraft_like() && !selected.iter().any(|pass| pass.id == e.id))
                .map(|e| e.id.as_str()).collect();
            let extra: Vec<_> = audit["additional_measured_spans"].as_array().unwrap().iter()
                .map(|span| span["event_id"].as_str().unwrap()).collect();
            assert_eq!(extra, expected_extra, "refused fits must not extend redaction");
            for (span, pass) in spans.iter().zip(&selected) {
                assert_eq!(span["event_id"], pass.id);
                assert!((span["first_trace_s"].as_f64().unwrap() - pass.tr_t[0]).abs() < 1e-9);
                assert!((span["last_trace_s"].as_f64().unwrap() - pass.tr_t.last().unwrap()).abs() < 1e-9);
            }
            assert_eq!(audit["audio_stream"], 0);
            assert!(audit["audio_channel"].is_null());
            assert_eq!(audit["channels_in_stream"], 1);
            assert_eq!(audit["decoded_duration_s"], 30.0);
            assert_eq!(audit["location_tag_detected"], tagged);
            assert_eq!(
                audit["warnings"].as_array().unwrap().iter().any(|w| {
                    w.as_str()
                        .is_some_and(|w| w.contains("carries a location tag"))
                }),
                tagged
            );
            let audit_text = std::str::from_utf8(&stdout).unwrap();
            assert!(!audit_text.contains("private-place-marker"));
            let actual = std::fs::read_to_string(out.join("events.json")).unwrap();
            assert_eq!(
                audit["events"],
                serde_json::from_str::<serde_json::Value>(&actual).unwrap()
            );
            assert_eq!(
                actual,
                serde_json::to_string_pretty(&expected.events).unwrap(),
                "{label}"
            );
            assert!(out.join("survey.png").is_file());
            for event in expected.events.iter().filter(|e| e.fit.is_some()) {
                assert!(out.join(format!("{}.png", event.id)).is_file());
                assert!(out.join(format!("{}_trace.csv", event.id)).is_file());
            }
            if label == "fast" {
                // Analyze the same physical pass inside a longer file. The submillisecond
                // offset is exactly one 4 kHz sample beyond 2.5 s; excluded audio must
                // neither alter the observations nor move their window-relative clock.
                let mut padded = vec![0.2_f32; 10_001];
                padded.extend_from_slice(&pcm);
                padded.resize(padded.len() + 12_000, 0.9);
                let raw_window = dir.join("padded.f32le");
                let media_window = dir.join("padded.wav");
                let out_window = dir.join("selected-window");
                std::fs::write(&raw_window, padded.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>()).unwrap();
                let encoded = Command::new("ffmpeg")
                    .args(["-nostdin", "-v", "error", "-f", "f32le", "-ar", "4000", "-ac", "1", "-i"])
                    .arg(&raw_window).args(["-c:a", "pcm_f32le"]).arg(&media_window)
                    .output().unwrap();
                assert!(encoded.status.success(), "{}", String::from_utf8_lossy(&encoded.stderr));
                let cli = Cli::try_parse_from([
                    "fdop", "detect", media_window.to_str().unwrap(), "--offset", "2.50025",
                    "--duration", "30", "--offline", "--quiet", "--json", "-o", out_window.to_str().unwrap(),
                ]).unwrap();
                let Cmd::Detect(selected_cli) = cli.cmd else { unreachable!() };
                let mut selected_stdout = Vec::new();
                assert_eq!(run_detect(selected_cli, &mut selected_stdout).unwrap(), 0);
                let selected_audit: serde_json::Value = serde_json::from_slice(&selected_stdout).unwrap();
                assert_eq!(selected_audit["events"], audit["events"]);
                assert_eq!(selected_audit["independent_pass_count"], 1);
                assert_eq!(selected_audit["decoded_duration_s"], 30.0);
                assert_eq!(selected_audit["analysis_window"]["offset_s"], 2.50025);
                assert_eq!(selected_audit["analysis_window"]["end_s"], 32.50025);
                let saved: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(out_window.join("analysis_window.json")).unwrap()
                ).unwrap();
                assert_eq!(saved, selected_audit["analysis_window"]);
            }
        }

        // Reusing the positive recording's directory for a different recording would
        // leave old event figures and traces beside the new recording's event list.
        let occupied = dir.join("fast");
        let before = std::fs::read(occupied.join("events.json")).unwrap();
        let second_media = dir.join("noise.mka");
        let cli = Cli::try_parse_from([
            "fdop", "detect", second_media.to_str().unwrap(),
            "-o", occupied.to_str().unwrap(), "--json",
        ]).unwrap();
        let Cmd::Detect(d) = cli.cmd else { unreachable!() };
        let mut output = Vec::new();
        assert!(run_detect(d, &mut output).unwrap_err().contains("occupied"));
        assert!(output.is_empty());
        assert_eq!(std::fs::read(occupied.join("events.json")).unwrap(), before);

        // The first track is the negative control. The second contains the known pass
        // on both channels with opposite polarity, so it disappears in a mono mix.
        let multi = dir.join("multi.mka");
        let encoded = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(dir.join("noise.mka"))
            .arg("-i")
            .arg(dir.join("fast.wav"))
            .args([
                "-filter_complex",
                "[1:a]pan=stereo|c0=c0|c1=-1*c0[st]",
                "-map",
                "0:a:0",
                "-map",
                "[st]",
                "-c:a",
                "pcm_f32le",
            ])
            .arg(&multi)
            .output()
            .unwrap();
        assert!(
            encoded.status.success(),
            "{}",
            String::from_utf8_lossy(&encoded.stderr)
        );
        let output = dir.join("whole-file");
        let cli = Cli::try_parse_from([
            "fdop",
            "detect",
            multi.to_str().unwrap(),
            "--offline",
            "--fail-on-findings",
            "--json",
            "--quiet",
            "-o",
            output.to_str().unwrap(),
        ])
        .unwrap();
        let Cmd::Detect(opts) = cli.cmd else {
            unreachable!()
        };
        let mut stdout = Vec::new();
        assert_eq!(run_detect(opts, &mut stdout).unwrap(), 1);
        let report: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
        assert_eq!(report["review_required"], true);
        assert_eq!(report["audio_stream_count"], 2);
        assert!(report.get("independent_pass_count").is_none());
        let views = report["sources"].as_array().unwrap();
        assert_eq!(views.len(), 4);
        let tracks = report["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0], serde_json::json!({"audio_stream": 0, "measured_ranges": []}));
        assert_eq!(tracks[1]["audio_stream"], 1);
        let ranges = tracks[1]["measured_ranges"].as_array().unwrap();
        assert_eq!(ranges.len(), 1, "one shared interval across opposite-polarity channels");
        let observations = |k: &str| views[2..].iter()
            .flat_map(|view| view["measured_pass_spans"].as_array().unwrap().iter()
                .chain(view["additional_measured_spans"].as_array().unwrap()))
            .map(|span| span[k].as_f64().unwrap())
            .collect::<Vec<_>>();
        let first = observations("first_trace_s").into_iter().fold(f64::INFINITY, f64::min);
        let last = observations("last_trace_s").into_iter().fold(0.0, f64::max);
        assert!((ranges[0]["start_s"].as_f64().unwrap() - first).abs() < 1e-9);
        assert!((ranges[0]["end_s"].as_f64().unwrap() - last - 1.0 / 4000.0).abs() < 1e-9);
        // A live export audit sees the same antiphase-only observation on the retained
        // track, applies padding on the recording clock and refuses an empty selection.
        let checked = dir.join("checked.m4a");
        let check_cut = |range: &str| {
            run(Cli::try_parse_from([
                "fdop", "mute", multi.to_str().unwrap(), "--audio-stream", "1",
                "--silence-range", range, "--check-audio", "-o", checked.to_str().unwrap(),
            ]).unwrap())
        };
        let remaining = check_cut("0..0.1").unwrap_err();
        assert!(remaining.contains("finished audio still contains measured flyover"), "{remaining}");
        assert!(remaining.contains("stream-0-channel-"), "{remaining}");
        assert!(!checked.exists());
        assert_eq!(check_cut("0..30").unwrap(), 0);
        assert!(audio::probe_audio_inventory(&checked).unwrap().single_audio_without_chapters);

        let edited = dir.join("measured.m4a");
        let apply = |stream: &str, destination: &std::path::Path| {
            run(Cli::try_parse_from([
                "fdop", "mute", multi.to_str().unwrap(), "--silence-detected", "2",
                "--audio-stream", stream, "-o", destination.to_str().unwrap(),
            ]).unwrap())
        };
        assert_eq!(apply("1", &edited).unwrap(), 0);
        let start = ((first - 2.0).max(0.0) * 4000.0).floor() as usize;
        let end = ((last + 1.0 / 4000.0 + 2.0).min(30.0) * 4000.0).ceil() as usize;
        for channel in [Some(0), Some(1)] {
            let original = audio::decode_with_selection(&multi, 0.0, None, 4000,
                AudioSelection { stream: 1, channel }).unwrap();
            let actual = audio::decode_with_selection(&edited, 0.0, None, 4000,
                AudioSelection { stream: 0, channel }).unwrap();
            assert_eq!(actual.len(), original.len());
            assert!(original[start..end].iter().any(|x| x.abs() > 0.001));
            assert!(actual[start..end].iter().all(|&x| x == 0.0));
            for (i, (&a, &b)) in actual.iter().zip(&original).enumerate() {
                if !(start..end).contains(&i) {
                    assert!((a - b.clamp(-1.0, 1.0)).abs() < 0.0001, "sample {i}");
                }
            }
        }
        let single = dir.join("one-channel.m4a");
        assert_eq!(run(Cli::try_parse_from([
            "fdop", "mute", multi.to_str().unwrap(), "--silence-detected", "2",
            "--audio-stream", "1", "--audio-channel", "1", "-o", single.to_str().unwrap(),
        ]).unwrap()).unwrap(), 0);
        let source = audio::probe_audio_inventory(&single).unwrap();
        assert_eq!(source.streams.len(), 1);
        assert_eq!(source.streams[0].channels, 1);
        let selected = audio::decode_with_selection(&single, 0.0, None, 4000,
            AudioSelection { stream: 0, channel: None }).unwrap();
        let trace = &views[3]["measured_pass_spans"][0];
        let lo = (trace["first_trace_s"].as_f64().unwrap() * 4000.0).ceil() as usize;
        let hi = (trace["last_trace_s"].as_f64().unwrap() * 4000.0).floor() as usize;
        assert!(hi > lo && selected[lo..=hi].iter().all(|&sample| sample == 0.0));
        let refused = dir.join("no-detection.m4a");
        assert!(apply("0", &refused).unwrap_err().contains("no measured aircraft spans"));
        assert!(!refused.exists());
        assert!(apply("2", &refused).is_err());
        assert!(!refused.exists());
        for (view, (stream, channel, passes, view_dir)) in views.iter().zip([
            (0, None, 0, "stream-0-mix"),
            (1, None, 0, "stream-1-mix"),
            (1, Some(0), 1, "stream-1-channel-0"),
            (1, Some(1), 1, "stream-1-channel-1"),
        ]) {
            assert_eq!(view["audio_stream"], stream);
            assert_eq!(view["audio_channel"], serde_json::json!(channel));
            assert_eq!(view["independent_pass_count"], passes);
            let spans = view["measured_pass_spans"].as_array().unwrap();
            assert_eq!(spans.len(), passes as usize);
            for span in spans {
                assert_eq!(span["event_id"], view["independent_event_ids"][0]);
                assert!(span["last_trace_s"].as_f64().unwrap() > span["first_trace_s"].as_f64().unwrap());
            }
            let events_path = output.join(view_dir).join("events.json");
            assert_eq!(view["events_file"], events_path.to_str().unwrap());
            assert!(events_path.is_file());
        }
    }

    #[test]
    #[ignore = "requires ffmpeg 7.1+ and ffprobe"]
    fn whole_file_audit_covers_a_stereo_interval_between_mono_sections() {
        use std::process::Command;

        let dir = tempfile::tempdir().unwrap();
        let mut bytes = Vec::new();
        let mono = "anullsrc=r=48000:cl=mono";
        let stereo = "aevalsrc=0.25*sin(2*PI*220*t)|-0.25*sin(2*PI*220*t):s=48000";
        for (index, source) in [mono, stereo, mono].iter().enumerate() {
            let part = dir.path().join(format!("part-{index}.ts"));
            let encoded = Command::new("ffmpeg")
                .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", source])
                .args(["-frames:a", "500", "-c:a", "mp2", "-threads", "1", "-b:a", "384k"])
                .args(["-mpegts_flags", "+initial_discontinuity", "-muxdelay", "0"])
                .arg("-output_ts_offset")
                .arg((12 + 12 * index).to_string())
                .arg(&part)
                .output().unwrap();
            assert!(encoded.status.success(), "{}", String::from_utf8_lossy(&encoded.stderr));
            bytes.extend(std::fs::read(part).unwrap());
        }
        let path = dir.path().join("changing.ts");
        std::fs::write(&path, bytes).unwrap();
        let (probe, inventory) = audio::AudioProbe::for_offline_audit(&path).unwrap();
        assert_eq!(inventory.streams[0].channels, 1, "stream descriptor misses the stereo interval");
        let mut length = None;
        for channel in [None, Some(0), Some(1)] {
            let selection = AudioSelection { stream: 0, channel };
            let pcm = audio::decode_probed(&probe, 0.0, None, 4000, selection).unwrap();
            assert_eq!(pcm.len(), *length.get_or_insert(pcm.len()));
            let peak = |range: std::ops::Range<usize>| pcm[range].iter()
                .map(|x| x.abs()).fold(0.0_f32, f32::max);
            assert!(peak(8_000..40_000) < 0.001 && peak(104_000..120_000) < 0.001);
            if channel.is_some() {
                assert!(peak(60_000..80_000) > 0.2);
            } else {
                assert!(peak(60_000..80_000) < 0.01, "antiphase audio should cancel in the mix");
            }
        }

        let output = dir.path().join("audit");
        let args = ["fdop", "detect", path.to_str().unwrap(), "--all-audio", "--offline",
                    "--quiet", "--json", "-o", output.to_str().unwrap()];
        let Cmd::Detect(opts) = Cli::try_parse_from(args).unwrap().cmd else { unreachable!() };
        let mut stdout = Vec::new();
        assert_eq!(run_detect(opts, &mut stdout).unwrap(), 0);
        let report: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
        let views = report["sources"].as_array().unwrap();
        assert_eq!(views.len(), 3);
        for (view, channel) in views.iter().zip([None, Some(0), Some(1)]) {
            assert_eq!(view["audio_channel"], serde_json::json!(channel));
            assert_eq!(view["channels_in_stream"], 2);
            assert_eq!(view["decoded_duration_s"], length.unwrap() as f64 / 4000.0);
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn publication_audit_checks_late_coordinates_in_alternate_captions() {
        let root = tempfile::tempdir().unwrap();
        let ordinary = root.path().join("dialogue.srt");
        let gps = root.path().join("telemetry.srt");
        std::fs::write(&ordinary, "1\n00:00:00,000 --> 00:00:01,000\nOrdinary captions.\n").unwrap();
        // mov_text uses microsecond ticks; a two-hour gap between packets
        // overflows FFmpeg's MP4 sample-duration limit and collapses the gap.
        std::fs::write(&gps, concat!(
            "1\n00:00:00,000 --> 00:00:01,000\nTakeoff\n\n",
            "2\n00:30:00,000 --> 00:30:01,000\nCruising\n\n",
            "3\n01:00:00,000 --> 01:00:01,000\nCruising\n\n",
            "4\n01:30:00,000 --> 01:30:01,000\nCruising\n\n",
            "5\n02:00:00,000 --> 02:00:01,000\n[latitude: 42.1234]\n[longitude: -72.4321]\n",
        )).unwrap();
        for (extension, codec) in [("mp4", "mov_text"), ("mkv", "subrip")] {
            for include_gps in [false, true] {
                let stem = format!("{extension}-{include_gps}");
                let media = root.path().join(format!("{stem}.{extension}"));
                let out = root.path().join(stem);
                let mut mux = std::process::Command::new("ffmpeg");
                mux.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=16x16:d=1", "-i"])
                    .arg(&ordinary);
                if include_gps {
                    mux.arg("-i").arg(&gps);
                }
                mux.args(["-map", "0:v:0", "-map", "1:s:0"]);
                if include_gps {
                    mux.args(["-map", "2:s:0"]);
                }
                let made = mux.args(["-c:v", "mpeg4", "-c:s", codec]).arg(&media).output().unwrap();
                assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
                if include_gps {
                    let packets = std::process::Command::new("ffprobe")
                        .args(["-v", "error", "-select_streams", "s:1", "-show_packets",
                               "-show_entries", "packet=pts_time", "-of", "csv=p=0"])
                        .arg(&media).output().unwrap();
                    assert!(packets.status.success() && packets.stderr.is_empty());
                    assert!(String::from_utf8(packets.stdout).unwrap().lines().any(|t| {
                        t.trim().parse::<f64>().ok() == Some(7200.0)
                    }), "alternate track lost its two-hour cue in {extension}");
                }

                let args = ["fdop", "detect", media.to_str().unwrap(), "--fail-on-findings", "--offline",
                            "--quiet", "--json", "-o", out.to_str().unwrap()];
                let Cmd::Detect(opts) = Cli::try_parse_from(args).unwrap().cmd else { unreachable!() };
                let mut stdout = Vec::new();
                assert_eq!(run_detect(opts, &mut stdout).unwrap(), i32::from(include_gps));
                let report: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
                assert_eq!(report["review_required"], include_gps);
                let tracks = report["subtitle_tracks"].as_array().unwrap();
                assert_eq!(tracks.len(), 1 + usize::from(include_gps));
                assert_eq!(tracks[0]["stream_index"], 1);
                assert_eq!(tracks[0]["status"], "no_recognized_coordinates");
                if include_gps {
                    assert_eq!(tracks[1]["stream_index"], 2);
                    assert_eq!(tracks[1]["status"], "coordinates_detected");
                }
                let text = String::from_utf8(stdout).unwrap();
                for private in ["42.1234", "-72.4321", "Ordinary captions.", "Takeoff"] {
                    assert!(!text.contains(private));
                }
            }
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn publication_audit_checks_later_frames_in_an_alternate_motion_jpeg_track() {
        use std::process::Command;
        let root = tempfile::tempdir().unwrap();
        let picture = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "color=s=32x32:r=1",
                "-frames:v", "1", "-c:v", "mjpeg", "-threads:v", "1", "-flags:v", "+bitexact",
                "-f", "image2pipe", "pipe:1"])
            .output().unwrap();
        assert!(picture.status.success(), "{}", String::from_utf8_lossy(&picture.stderr));
        assert_eq!(&picture.stdout[..2], &[0xff, 0xd8]);
        for tagged in [false, true] {
            let mut frames = picture.stdout.clone();
            frames.extend([0xff, 0xd8]);
            if tagged {
                frames.extend_from_slice(b"\xff\xed\x00\x0eprivate-site");
            }
            frames.extend_from_slice(&picture.stdout[2..]);
            let jpeg = root.path().join(format!("frames-{tagged}.mjpeg"));
            std::fs::write(&jpeg, frames).unwrap();
            let media = root.path().join(format!("camera-{tagged}.mkv"));
            let made = Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", "color=s=32x32:r=1:d=2",
                    "-f", "mjpeg", "-framerate", "1", "-i"]).arg(jpeg)
                .args(["-map", "0:v", "-map", "1:v", "-c:v:0", "mpeg4", "-c:v:1", "copy"])
                .arg(&media).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let out = root.path().join(format!("audit-{tagged}"));
            let args = ["fdop", "detect", media.to_str().unwrap(), "--fail-on-findings",
                "--offline", "--quiet", "--json", "-o", out.to_str().unwrap()];
            let Cmd::Detect(opts) = Cli::try_parse_from(args).unwrap().cmd else { unreachable!() };
            let mut stdout = Vec::new();
            assert_eq!(run_detect(opts, &mut stdout).unwrap(), i32::from(tagged));
            let report: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
            assert_eq!(report["mjpeg_streams"], serde_json::json!([{
                "stream_index": 1, "status": if tagged { "metadata_detected" } else { "no_target_markers" }
            }]));
            assert_eq!(report["review_required"], tagged);
            assert!(!String::from_utf8(stdout).unwrap().contains("private-site"));
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn publication_audit_checks_gps_inside_attached_cover_art() {
        use std::process::Command;
        let root = tempfile::tempdir().unwrap();
        for (name, codec, expected) in [
            ("plain", "mjpeg", "no_recognized_gps_tag"),
            ("tagged", "mjpeg", "gps_tag_detected"),
            ("unsupported", "png", "uninspected"),
        ] {
            let image = Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i",
                "color=s=32x32:r=1", "-frames:v", "1", "-threads:v", "1", "-c:v", codec,
                "-f", "image2pipe", "pipe:1"]).output().unwrap();
            assert!(image.status.success(), "{}", String::from_utf8_lossy(&image.stderr));
            let mut bytes = image.stdout;
            if name == "tagged" {
                assert_eq!(&bytes[..2], &[0xff, 0xd8]);
                // Big-endian TIFF IFD0 -> GPS IFD -> GPSLatitude = 42°17′9″.
                let exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x88\x25\0\x04\0\0\0\x01\0\0\0\x1a\0\0\0\0\
                             \0\x01\0\x02\0\x05\0\0\0\x03\0\0\0\x2c\0\0\0\0\
                             \0\0\0\x2a\0\0\0\x01\0\0\0\x11\0\0\0\x01\0\0\0\x09\0\0\0\x01";
                let mut app1 = vec![0xff, 0xe1];
                app1.extend(((exif.len() + 2) as u16).to_be_bytes());
                app1.extend(exif);
                bytes.splice(2..2, app1);
            }
            let art = root.path().join(format!("{name}.{}", if codec == "mjpeg" { "jpg" } else { "png" }));
            std::fs::write(&art, bytes).unwrap();
            let media = root.path().join(format!("{name}.mp4"));
            let made = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-f", "lavfi",
                "-i", "color=s=32x32:r=1:d=1", "-i"]).arg(&art)
                .args(["-map", "0:v", "-map", "1:v", "-c:v:0", "mpeg4", "-c:v:1", "copy",
                    "-disposition:v:1", "attached_pic"]).arg(&media).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let out = root.path().join(name);
            let args = ["fdop", "detect", media.to_str().unwrap(), "--fail-on-findings",
                "--offline", "--quiet", "--json", "-o", out.to_str().unwrap()];
            let Cmd::Detect(opts) = Cli::try_parse_from(args).unwrap().cmd else { unreachable!() };
            let mut stdout = Vec::new();
            assert_eq!(run_detect(opts, &mut stdout).unwrap(), i32::from(name != "plain"));
            let report: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
            assert_eq!(report["location_tag_detected"], false);
            assert_eq!(report["audio_stream_count"], 0);
            assert_eq!(report["review_required"], name != "plain");
            assert_eq!(report["cover_art"], serde_json::json!([
                {"stream_index": 1, "codec": codec, "status": expected}
            ]));
            assert!(!String::from_utf8(stdout).unwrap().contains("42:1"));
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn publication_audit_flags_attached_routes_on_a_silent_video() {
        let root = tempfile::tempdir().unwrap();
        let gpx = root.path().join("private-trail.gpx");
        let note = root.path().join("private-notes.txt");
        std::fs::write(&gpx, r#"<gpx><wpt lat="42.1234" lon="-72.4321"/></gpx>"#).unwrap();
        std::fs::write(&note, "private ordinary attachment content").unwrap();
        for route in [false, true] {
            let media = root.path().join(format!("{route}.mkv"));
            let mut mux = std::process::Command::new("ffmpeg");
            mux.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=16x16:d=0.2",
                      "-map", "0:v:0", "-c:v", "ffv1", "-attach"]).arg(&note)
                .args(["-metadata:s:t:0", "mimetype=text/plain"]);
            if route {
                mux.arg("-attach").arg(&gpx).args(["-metadata:s:t:1", "mimetype=application/gpx+xml"]);
            }
            let made = mux.arg(&media).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            for (flag, json) in [("--fail-on-findings", true), ("--all-audio", false)] {
                let out = root.path().join(format!("{route}-{json}"));
                let mut args = vec!["fdop", "detect", media.to_str().unwrap(), flag, "--offline",
                                    "--quiet", "-o", out.to_str().unwrap()];
                if json { args.push("--json"); }
                let Cmd::Detect(opts) = Cli::try_parse_from(args).unwrap().cmd else { unreachable!() };
                let mut stdout = Vec::new();
                assert_eq!(run_detect(opts, &mut stdout).unwrap(), i32::from(route && json));
                let output = String::from_utf8(stdout).unwrap();
                if json {
                    let report: serde_json::Value = serde_json::from_str(&output).unwrap();
                    assert_eq!(report["audio_stream_count"], 0);
                    assert_eq!(report["review_required"], route);
                    let expected = if route {
                        serde_json::json!([{"stream_index":2,"format":"GPX"}])
                    } else {
                        serde_json::json!([])
                    };
                    assert_eq!(report["possible_location_attachments"], expected);
                } else {
                    assert_eq!(output.contains("attachment stream 2 (GPX)"), route);
                }
                for private in ["private-trail", "private-notes", "private ordinary", "42.1234", "-72.4321"] {
                    assert!(!output.contains(private));
                }
            }
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn whole_file_audit_checks_tags_after_audio_removal() {
        let root = std::env::temp_dir().join(format!(
            "fdop-muted-audit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let run = |media: &std::path::Path, json: bool, strict: bool, out: &std::path::Path| {
            let flag = if strict { "--fail-on-findings" } else { "--all-audio" };
            let mut args = vec!["fdop", "detect", media.to_str().unwrap(), flag, "--quiet",
                "-o", out.to_str().unwrap()];
            if json { args.push("--json"); }
            let Cmd::Detect(opts) = Cli::try_parse_from(args).unwrap().cmd else { unreachable!() };
            let mut stdout = Vec::new();
            let status = run_detect(opts, &mut stdout);
            (status, String::from_utf8(stdout).unwrap())
        };
        for tagged in [false, true] {
            let media = root.join(format!("{tagged}.mkv"));
            let mut cmd = std::process::Command::new("ffmpeg");
            cmd.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=16x16:d=0.2", "-an", "-c:v", "ffv1"]);
            if tagged { cmd.args(["-metadata:s:v:0", "location=private-place-marker"]); }
            assert!(cmd.arg(&media).status().unwrap().success());
            let (status, stdout) = run(&media, true, true, &root.join(format!("json-{tagged}")));
            assert_eq!(status.unwrap(), i32::from(tagged));
            let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            assert_eq!(report["review_required"], tagged);
            assert_eq!(report["audio_stream_count"], 0);
            assert_eq!(report["possible_location_telemetry"], serde_json::json!([]));
            assert_eq!(report["sources"], serde_json::json!([]));
            assert_eq!(report["tracks"], serde_json::json!([]));
            assert_eq!(report["location_tag_detected"], tagged);
            assert!(!stdout.contains("private-place-marker"));
            let (status, stdout) = run(&media, false, false, &root.join(format!("text-{tagged}")));
            assert_eq!(status.unwrap(), 0);
            let expected = if tagged { "recognized location tag detected" } else { "no recognized location tag detected" };
            assert_eq!(stdout.trim(), format!("no audio streams; {expected}"));
            assert!(audio::probe(&media).is_err());
        }
        let bad = root.join("broken.mkv");
        std::fs::write(&bad, b"not a media container").unwrap();
        let (status, stdout) = run(&bad, true, true, &root.join("failed"));
        assert!(status.is_err());
        assert!(stdout.is_empty());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn measured_muting_covers_a_longer_harmonic_without_counting_another_pass() {
        use fdop_core::physics;
        use std::process::Command;

        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("tones.f32");
        let media = dir.path().join("tones.wav");
        let mut seed = 4242_u64;
        let samples: Vec<f32> = (0..30 * 4000).map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let t = i as f64 / 4000.0;
            let tau = physics::retarded_tau(t, 9.13 - 900.0 / 343.0, 90.0, 900.0, 343.0);
            let range = physics::cv_radial(tau, 90.0, 900.0).0;
            let phase = std::f64::consts::TAU * 150.0 * tau;
            // The stronger fundamental fades first on the receding side. Its
            // second harmonic continues on the same Doppler curve to the end.
            let fade = (22.0 - t).clamp(0.0, 1.0);
            let noise = 0.3 * (2.0 * seed as f64 / u64::MAX as f64 - 1.0);
            (900.0 / range * (0.32 * fade * phase.sin() + 0.09 * (2.0 * phase).sin())
                + noise + 0.03 * (std::f64::consts::TAU * 250.0 * t).sin()) as f32
        }).collect();
        std::fs::write(&raw, samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<_>>()).unwrap();
        assert!(Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-f", "f32le",
            "-ar", "4000", "-ac", "1", "-i"]).arg(raw).args(["-c:a", "pcm_f32le"])
            .arg(&media).status().unwrap().success());

        let audit_dir = dir.path().join("audit");
        let Cmd::Detect(args) = Cli::try_parse_from(["fdop", "detect", media.to_str().unwrap(),
            "--all-audio", "--offline", "--quiet", "--json", "-o", audit_dir.to_str().unwrap()
        ]).unwrap().cmd else { unreachable!() };
        let mut json = Vec::new();
        run_detect(args, &mut json).unwrap();
        let audit: serde_json::Value = serde_json::from_slice(&json).unwrap();
        let view = &audit["sources"][0];
        assert_eq!(view["independent_pass_count"], 1);
        let primary = &view["measured_pass_spans"][0];
        let observations = view["additional_measured_spans"].as_array().unwrap();
        let last = observations.iter().map(|p| p["last_trace_s"].as_f64().unwrap())
            .fold(f64::NEG_INFINITY, f64::max);
        let primary_end = primary["last_trace_s"].as_f64().unwrap();
        assert!(last > primary_end + 1.0, "primary {primary}, additional {observations:?}");
        let ranges = audit["tracks"][0]["measured_ranges"].as_array().unwrap();
        assert_eq!(ranges.len(), 1);
        let start = ranges[0]["start_s"].as_f64().unwrap();
        let end = ranges[0]["end_s"].as_f64().unwrap();
        assert!((end - last - 1.0 / 4000.0).abs() < 1e-9);

        let out = dir.path().join("redacted.m4a");
        run(Cli::try_parse_from(["fdop", "mute", media.to_str().unwrap(),
            "--silence-detected", "0", "-o", out.to_str().unwrap()]).unwrap()).unwrap();
        let edited = audio::decode(&out, 0.0, None, 4000).unwrap();
        let lo = (start * 4000.0).floor() as usize;
        let hi = (end * 4000.0).ceil() as usize;
        assert_eq!(edited.len(), samples.len());
        assert!(samples[(primary_end * 4000.0).ceil() as usize + 1..hi].iter().any(|x| x.abs() > 0.05));
        assert!(edited[lo..hi].iter().all(|&x| x == 0.0));
        for i in (0..lo).chain(hi..samples.len()) {
            assert!((edited[i] - samples[i]).abs() < 1e-5);
        }
    }

    #[test]
    fn measured_ranges_merge_channel_observations_on_the_recording_clock() {
        fn summary(spans: &[(f64, f64)]) -> AudioAuditSummary {
            AudioAuditSummary {
                audio_stream: 0,
                audio_channel: None,
                channels_in_stream: 1,
                audit_limited: false,
                decoded_duration_s: 10.0,
                analysis_window: None,
                location_tag_detected: false,
                independent_pass_count: spans.len(),
                independent_event_ids: vec![],
                measured_pass_spans: spans.iter().map(|&(first_trace_s, last_trace_s)| MeasuredPassSpan {
                    event_id: "e1".into(), first_trace_s, last_trace_s,
                }).collect(),
                additional_measured_spans: vec![],
                warnings: vec![],
            }
        }
        let views = [summary(&[]), summary(&[(6.5, 9.9), (0.5, 1.0)]), summary(&[(2.0, 3.0)])];
        require_clear_audio_view("stream-0-mix", &views[0]).unwrap();
        let residual = require_clear_audio_view("stream-0-channel-1", &views[1]).unwrap_err();
        assert!(residual.contains("stream-0-channel-1") && residual.contains("0.5..1.00025"));

        let mut limited = summary(&[]);
        limited.audit_limited = true;
        assert!(require_clear_audio_view("stream-0-mix", &limited).unwrap_err()
            .contains("incomplete flyover check"));
        // A completed mix with a known pass does not cover an incomplete
        // channel. The channel may also contain measurements of its own.
        for partial in [vec![], vec![(4.0, 5.0)]] {
            let mut channel = summary(&partial);
            channel.audit_limited = true;
            let mut named = [
                ("stream-0-mix".to_owned(), summary(&[(1.0, 2.0)])),
                ("stream-0-channel-0".to_owned(), channel),
            ];
            let error = detected_silence_ranges(&named, 0, 1.0).unwrap_err();
            assert!(error.contains("incomplete") && error.contains("stream-0-channel-0"));
            // The standalone audit may still report its partial observations.
            assert!(!measured_ranges(named.iter().map(|(_, v)| v), 0.0).unwrap().is_empty());
            named[1].1.audit_limited = false;
            assert!(!detected_silence_ranges(&named, 0, 1.0).unwrap().is_empty());
        }
        let ranges = measured_ranges(views.iter(), 1.0).unwrap();
        assert_eq!(ranges, [
            MeasuredRange { start_s: 0.0, end_s: 3.0 + 1.0 / 4000.0 + 1.0 },
            MeasuredRange { start_s: 5.5, end_s: 10.0 },
        ]);
        let one = [summary(&[(2.0, 2.0)])];
        let range = measured_ranges(one.iter(), 0.0).unwrap();
        assert_eq!(range, [MeasuredRange { start_s: 2.0, end_s: 2.0 + 1.0 / 4000.0 }]);
        let mut overlapping = summary(&[(3.0, 5.0)]);
        overlapping.additional_measured_spans.push(
            MeasuredPassSpan::from_trace("harmonic", &[8.0, 4.0, 2.0]).unwrap()
        );
        assert_eq!(overlapping.independent_pass_count, 1);
        assert_eq!(measured_ranges([overlapping].iter(), 0.0).unwrap(),
            [MeasuredRange { start_s: 2.0, end_s: 8.0 + 1.0 / 4000.0 }]);
        assert!(MeasuredPassSpan::from_trace("missing", &[]).is_err());
        assert!(MeasuredPassSpan::from_trace("invalid", &[1.0, f64::NAN]).is_err());
        for padding in [-0.01, f64::NAN, f64::INFINITY] {
            assert!(measured_ranges(one.iter(), padding).is_err());
        }
        for invalid in [(0.2, 0.1), (0.1, f64::NAN), (8.0, 11.0)] {
            assert!(measured_ranges([summary(&[invalid])].iter(), 0.0).is_err());
        }
        let mut incomplete = summary(&[]);
        incomplete.independent_pass_count = 1;
        assert!(measured_ranges([incomplete].iter(), 1.0).is_err());
    }

    #[test]
    fn selective_muting_accepts_multiple_intervals_and_excludes_replacement_audio() {
        let mut args = vec![
            "fdop", "mute", "source.mov", "-o", "edited.mp4",
            "--silence-range", "0..2.5", "--silence-range", "7..10",
        ];
        let Cmd::Mute { silence_range, .. } = Cli::try_parse_from(&args).unwrap().cmd else {
            panic!("expected mute command");
        };
        assert_eq!(silence_range.len(), 2);
        args.extend(["--audio-stream", "1"]);
        assert!(matches!(
            Cli::try_parse_from(&args).unwrap().cmd,
            Cmd::Mute { audio_stream: Some(1), .. }
        ));
        assert!(Cli::try_parse_from([
            "fdop", "mute", "clip.mov", "-o", "out.mp4", "--audio-stream", "1",
        ]).is_err());
        args.extend(["--soundtrack", "voice.wav"]);
        assert!(Cli::try_parse_from(args).is_err());
    }

    #[test]
    fn approved_audio_windows_repeat_and_exclude_other_audio_modes() {
        let base = ["fdop", "mute", "interview.mov", "-o", "clean.m4a", "--keep-range", "1..3"];
        let parse = |tail: &[&str]| Cli::try_parse_from(base.iter().chain(tail));
        assert!(matches!(parse(&["--keep-range", "8..10", "--audio-channel", "1", "--check-audio"]).unwrap().cmd,
            Cmd::Mute { keep_range, audio_channel: Some(1), check_audio: true, .. } if keep_range.len() == 2));
        for flags in [&["--keep-audio"][..], &["--silence-range", "1..2"], &["--silence-detected", "0"],
            &["--soundtrack", "voice.wav"]] {
            assert!(parse(flags).is_err());
        }
    }

    #[test]
    fn whole_track_export_selects_one_track_and_excludes_other_audio_modes() {
        let base = ["fdop", "mute", "source.mov", "-o", "out.m4a", "--keep-audio"];
        let parse = |tail: &[&str]| Cli::try_parse_from(base.iter().chain(tail));
        assert!(matches!(parse(&["--audio-stream", "1", "--audio-channel", "0", "--check-audio"]).unwrap().cmd,
            Cmd::Mute { keep_audio: true, audio_stream: Some(1), audio_channel: Some(0), check_audio: true, .. }));
        assert!(Cli::try_parse_from(["fdop", "mute", "clip.mov", "-o", "out.mp4", "--audio-channel", "1"]).is_err());
        for mode in [["--silence-range", "0..1"], ["--silence-detected", "1"], ["--soundtrack", "voice.wav"]] {
            assert!(parse(&mode).is_err(), "{mode:?}");
        }
    }

    #[test]
    fn detected_muting_requires_explicit_padding_and_accepts_one_track() {
        let base = ["fdop", "mute", "source.mov", "-o", "out.m4a", "--silence-detected"];
        let parse = |tail: &[&str]| Cli::try_parse_from(base.iter().chain(tail));
        assert!(matches!(parse(&["0", "--audio-stream", "1"]).unwrap().cmd,
            Cmd::Mute { silence_detected: Some(p), audio_stream: Some(1), .. } if p == 0.0));
        for tail in [&[][..], &["NaN"], &["inf"], &["-1"], &["2", "--soundtrack", "voice.wav"],
            &["2", "--silence-range", "1..3"]] {
            assert!(parse(tail).is_err(), "{tail:?}");
        }
    }

    #[test]
    fn whole_file_audit_cannot_select_only_one_audio_source() {
        assert!(Cli::try_parse_from(["fdop", "detect", "clip.mkv", "--all-audio"]).is_ok());
        for flag in ["--audio-channel", "--audio-stream"] {
            for mode in ["--all-audio", "--fail-on-findings"] {
                assert!(Cli::try_parse_from(["fdop", "detect", "clip.mkv", mode, flag, "0"]).is_err());
            }
        }
    }

    #[test]
    fn automatic_audio_recovery_is_explicit_and_excludes_source_overrides() {
        let mut args = vec![
            "fdop",
            "locate",
            "clip.mkv",
            "--dates",
            "2026-09-08",
            "--near",
            "NY",
        ];
        let Cmd::Locate(default) = Cli::try_parse_from(&args).unwrap().cmd else {
            panic!("expected locate");
        };
        assert!(!default.auto_audio);
        assert!(!default.auto_channel);
        args.push("--auto-audio");
        let Cmd::Locate(selected) = Cli::try_parse_from(&args).unwrap().cmd else {
            panic!("expected locate");
        };
        assert!(selected.auto_audio);
        assert_eq!(selected.audio.selection(), AudioSelection::default());
        for flags in [
            &["--audio-stream", "0"][..],
            &["--audio-stream", "1"][..],
            &["--audio-channel", "0"][..],
            &["--auto-channel"][..],
        ] {
            let mut conflicting = args.clone();
            conflicting.extend_from_slice(flags);
            assert!(Cli::try_parse_from(conflicting).is_err(), "{flags:?}");
        }
    }

    #[test]
    fn automatic_channel_recovery_is_explicit_and_keeps_track_selection() {
        let mut args = vec![
            "fdop",
            "locate",
            "clip.mkv",
            "--dates",
            "2026-09-08",
            "--near",
            "NY",
        ];
        let Cmd::Locate(default) = Cli::try_parse_from(&args).unwrap().cmd else {
            panic!("expected locate");
        };
        assert!(!default.auto_channel);
        args.extend(["--auto-channel", "--audio-stream", "1"]);
        let Cmd::Locate(selected) = Cli::try_parse_from(&args).unwrap().cmd else {
            panic!("expected locate");
        };
        assert!(selected.auto_channel);
        assert_eq!(
            selected.audio.selection(),
            AudioSelection {
                stream: 1,
                channel: None
            }
        );
        args.extend(["--audio-channel", "0"]);
        assert!(Cli::try_parse_from(args).is_err());
    }

    #[test]
    fn media_commands_accept_audio_selection_and_keep_defaults() {
        for subcommand in ["locate", "detect"] {
            let mut args = vec!["fdop", subcommand, "clip.mkv"];
            if subcommand == "locate" {
                args.extend(["--dates", "2026-09-08", "--near", "NY"]);
            }
            for expected in [
                AudioSelection::default(),
                AudioSelection {
                    stream: 2,
                    channel: Some(1),
                },
            ] {
                let parsed = match Cli::try_parse_from(&args).unwrap().cmd {
                    Cmd::Locate(l) => l.audio.selection(),
                    Cmd::Detect(d) => d.audio.selection(),
                    _ => panic!("expected media command"),
                };
                assert_eq!(parsed, expected);
                args.extend(["--audio-stream", "2", "--audio-channel", "1"]);
            }
        }
        assert!(
            Cli::try_parse_from(["fdop", "detect", "clip.mkv", "--audio-channel", "-1"]).is_err()
        );
    }

    /// A run with `--start` and the default tolerance must get enough decoy clocks for the curve
    /// match to judge it. The first default, 180 s, did not.
    #[test]
    fn the_default_clock_tolerance_lets_the_curve_match_judge() {
        let args = [
            "fdop",
            "locate",
            "clip.m4a",
            "--dates",
            "2026-09-08",
            "--near",
            "NY",
            "--start",
            "2026-09-08T15:17:30-04:00",
        ];
        let tol = match Cli::try_parse_from(args).unwrap().cmd {
            Cmd::Locate(l) => l.clock_tol,
            _ => panic!("expected locate"),
        };
        assert_eq!(tol, DEFAULT_CLOCK_TOL_S);
        let p = fdop_core::curvematch::MatchParams::default();
        assert!(
            2.0 * tol < fdop_core::curvematch::max_judged_window_s(&p),
            "a +-{tol} s window is not clear of the {} s the decoys allow",
            fdop_core::curvematch::max_judged_window_s(&p)
        );
    }
}
