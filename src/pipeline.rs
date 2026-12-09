//! `fdop locate`: media file + dates + coarse US region -> location, radius, map, place.

pub use crate::analysis_window::AnalysisWindow;
use crate::mute::SourceRevision;
use fdop_core::curvematch;
use fdop_core::detect::{self, DetectParams, Detection};
use fdop_core::measure::{self, MeasureParams, MeasuredEvent};
use fdop_core::search::{self, SearchInputs, SearchParams};
use fdop_core::spectro::{Axes, Overlay, Spec, render_png_axes};
use fdop_core::{audio, physics, track};
use fdop_geo::region::{Region, RegionContext, parse_region};
use fdop_geo::report::{
    Answer, CalibRow, CandidateRow, EventRow, Heatmap, MatchRow, RadiusStatus, ReportInput,
};
use fdop_types::time::{iso_utc, parse_date, parse_iso_utc, unix_from_utc};
use fdop_types::{BBox, Elevation};
use rayon::prelude::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct LocateArgs {
    pub media: PathBuf,
    pub audio_selection: audio::AudioSelection,
    pub analysis_window: AnalysisWindow,
    /// Recover a single usable channel before searching, if the downmix has fewer than two aircraft.
    pub auto_channel: bool,
    /// Recover one complete audio source across tracks and channels before searching.
    pub auto_audio: bool,
    /// "YYYY-MM-DD" or "YYYY-MM-DD..YYYY-MM-DD" (local dates at the region).
    pub dates: String,
    /// Coarse region: state, "City, ST", county, ZIP, "lat,lon[,km]", "S,W,N,E", "CONUS".
    pub near: String,
    pub out: Option<PathBuf>,
    pub cache: PathBuf,
    pub offline: bool,
    /// Retain known jets as candidate tonal sources in both searches and their decoys.
    pub include_jets: bool,
    /// Exact recording start (ISO 8601) if known; narrows the clock search.
    pub start: Option<String>,
    pub clock_tol_s: f64,
    /// Ignore the container's creation_time metadata.
    pub ignore_metadata_time: bool,
    pub max_events: usize,
    /// Also score logged flights directly on the spectrogram (see `fdop_core::curvematch`).
    pub curve_match: bool,
    pub sr: u32,
    pub quiet: bool,
}

#[derive(Debug)]
pub struct LocateOutcome {
    pub run_dir: PathBuf,
    pub report: ReportInput,
    pub found: bool,
    /// The trace search's top evidence (nats, the margin gate's "evidence"); None when it found no
    /// candidate. A decoy-clock run hands it back to the run that asked for it.
    pub trace_evidence: Option<f64>,
    /// Fine-grid evidence for the same winner when `trace_evidence` uses its refined score.
    pub trace_evidence_before_refinement: Option<f64>,
}

pub struct Log {
    t0: Instant,
    quiet: bool,
    lines: std::sync::Mutex<Vec<String>>,
}

impl Log {
    pub fn new(quiet: bool) -> Arc<Self> {
        Arc::new(Self {
            t0: Instant::now(),
            quiet,
            lines: Default::default(),
        })
    }
    pub fn say(&self, s: &str) {
        let line = format!("[{:7.1}s] {s}", self.t0.elapsed().as_secs_f64());
        if !self.quiet {
            eprintln!("{line}");
        }
        if let Ok(mut l) = self.lines.lock() {
            l.push(line);
        }
    }
    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

/// A civil date (year, month, day).
pub type Ymd = (i64, u32, u32);
/// Points and colour of an extra curve on an event figure.
type ExtraCurve = (Vec<(f64, f64)>, [u8; 3]);

pub(crate) fn unix_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Parse "D0", "D0..D1", "D0 to D1", "D0,D1" into inclusive local dates.
pub fn parse_dates(s: &str) -> Result<(Ymd, Ymd), String> {
    let t = s.trim();
    let parts: Vec<&str> = if let Some((a, b)) = t.split_once("..") {
        vec![a, b]
    } else if let Some((a, b)) = t.split_once(" to ") {
        vec![a, b]
    } else if let Some((a, b)) = t.split_once(',') {
        vec![a, b]
    } else {
        vec![t]
    };
    let d0 = parse_date(parts[0])?;
    let d1 = if parts.len() > 1 {
        parse_date(parts[1])?
    } else {
        d0
    };
    let u0 = unix_from_utc(d0.0, d0.1, d0.2, 0, 0, 0.0);
    let u1 = unix_from_utc(d1.0, d1.1, d1.2, 0, 0, 0.0);
    if u1 < u0 {
        return Err(format!("date range '{s}' ends before it starts"));
    }
    if u1 - u0 > 14.0 * 86_400.0 {
        return Err(format!(
            "date range '{s}' spans more than 15 days; narrow it"
        ));
    }
    Ok((d0, d1))
}

/// `fdop_runs/<media stem>_<unix seconds>`, the run directory when `-o` is not given.
pub fn default_run_dir(media: &Path) -> PathBuf {
    PathBuf::from("fdop_runs").join(format!("{}_{}", stem(media), unix_now() as u64))
}

/// The claim lives until report publication or an error return. A terminated process
/// can leave the marker in its partial run, which a later invocation must preserve.
#[derive(Debug)]
pub(crate) struct RunDirectory {
    pub(crate) path: PathBuf,
}

impl RunDirectory {
    pub(crate) fn partial_output(&self) -> Option<&Path> {
        std::fs::read_dir(&self.path)
            .ok()?
            .filter_map(Result::ok)
            .any(|entry| entry.file_name() != ".fdop-run")
            .then_some(self.path.as_path())
    }
}

impl Drop for RunDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.path.join(".fdop-run"));
    }
}

/// Claim a new or pre-created empty directory exclusively across fdop processes.
pub(crate) fn reserve_output(
    requested: Option<&Path>,
    default: &Path,
) -> Result<RunDirectory, String> {
    let base = requested.unwrap_or(default);
    let mut dir = base.to_owned();
    let mut suffix = 2_u64;
    loop {
        let claim = || -> std::io::Result<RunDirectory> {
            // Restrict newly created run paths before writing any recording evidence.
            // DirBuilder preserves the permissions of an existing user-selected directory.
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(&dir)?;
            // Check before claiming so a completed run is left entirely untouched.
            if std::fs::read_dir(&dir)?.next().transpose()?.is_some() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            std::fs::File::create_new(dir.join(".fdop-run"))?;
            let owner = RunDirectory { path: dir.clone() };
            // A competing run can finish between the empty check and the exclusive
            // create. Recheck under our claim before writing any artifacts.
            for entry in std::fs::read_dir(&dir)? {
                if entry?.file_name() != ".fdop-run" {
                    return Err(std::io::ErrorKind::AlreadyExists.into());
                }
            }
            Ok(owner)
        };
        match claim() {
            Ok(owner) => return Ok(owner),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if requested.is_some() {
                    return Err(format!(
                        "output directory {} is occupied; choose a new or empty directory",
                        dir.display()
                    ));
                }
                dir = base.with_file_name(format!(
                    "{}-{suffix}",
                    base.file_name().unwrap_or_default().to_string_lossy()
                ));
                suffix += 1;
            }
            Err(e) => {
                return Err(format!(
                    "cannot reserve output directory {}: {e}",
                    dir.display()
                ));
            }
        }
    }
}

/// UTC window for the recording START: local midnight of the first day .. local midnight after
/// the last day, using the region's UTC offset range (DST included).
pub fn start_window(d0: Ymd, d1: Ymd, off: (f64, f64)) -> (f64, f64) {
    let a = unix_from_utc(d0.0, d0.1, d0.2, 0, 0, 0.0) - off.1 * 3600.0;
    let b = unix_from_utc(d1.0, d1.1, d1.2, 0, 0, 0.0) + 86_400.0 - off.0 * 3600.0;
    (a, b)
}

/// An explicit clock constrains every data request, not just the final search. Keep it
/// inside the date window so an inconsistent clock cannot silently search another day.
fn requested_start_window(
    dates: (f64, f64),
    start: Option<f64>,
    tolerance: f64,
) -> Result<(f64, f64), String> {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err("--clock-tol must be finite and nonnegative".into());
    }
    let Some(t) = start else {
        return Ok(dates);
    };
    if !t.is_finite() {
        return Err("--start must be a finite timestamp".into());
    }
    let window = ((t - tolerance).max(dates.0), (t + tolerance).min(dates.1));
    if window.0 > window.1 {
        return Err("--start and --clock-tol do not overlap --dates in the selected region".into());
    }
    Ok(window)
}

/// Container clocks may mark either end of the recording. An unusable hint must not
/// produce an inverted search window; retain the full-date fallback instead.
fn metadata_start_window(
    full: (f64, f64),
    creation: f64,
    duration: f64,
    tolerance: f64,
) -> Option<(f64, f64)> {
    if !full.0.is_finite()
        || !full.1.is_finite()
        || !creation.is_finite()
        || !duration.is_finite()
        || duration < 0.0
        || !tolerance.is_finite()
        || tolerance < 0.0
    {
        return None;
    }
    // Intersect only after accounting for both creation-time conventions and clock
    // error. Even a tag outside the dates can constrain starts near midnight.
    let window = (
        (creation - duration - tolerance).max(full.0),
        (creation + tolerance).min(full.1),
    );
    (window.0 <= window.1).then_some(window)
}

/// The creation tag may mark the container's end even when its selected audio ends earlier.
/// Missing or invalid duration tags cannot shorten the decoded timeline or widen it to infinity.
fn media_metadata_start_window(
    full: (f64, f64),
    info: &audio::MediaInfo,
    decoded_duration: f64,
    tolerance: f64,
) -> Option<(f64, f64)> {
    let creation = info.creation_unix?;
    let duration = if info.duration_s.is_finite() && info.duration_s > 0.0 {
        info.duration_s.max(decoded_duration)
    } else {
        decoded_duration
    };
    metadata_start_window(full, creation, duration, tolerance)
}

fn analysis_metadata_start_window(
    original_window: (f64, f64),
    info: &audio::MediaInfo,
    decoded_duration: f64,
    tolerance: f64,
    window: AnalysisWindow,
) -> Result<Option<(f64, f64)>, String> {
    // A capped decode cannot identify the file's end. Without its original duration,
    // treating a creation tag as the excerpt's end could exclude the true clock.
    if window.duration_s.is_some() && (!info.duration_s.is_finite() || info.duration_s <= 0.0) {
        return Ok(None);
    }
    media_metadata_start_window(
        original_window,
        info,
        window.offset_s + decoded_duration,
        tolerance,
    )
    .map(|clock| window.shift_clock(clock))
    .transpose()
}

const MAX_WIND_GATE_ALLOWANCE_MPS: f64 = 10.0;

fn catalogue_sound_speed(atmo: &dyn fdop_types::atmo::Atmosphere) -> Option<f64> {
    atmo.medium_bounds()
        .filter(|b| {
            b.c[0] > 0.0
                && b.c[1] >= b.c[0]
                && b.c.iter().all(|c| c.is_finite())
                && b.wind_max >= 0.0
                && b.wind_max.is_finite()
        })
        .map(|b| b.c[1])
}

/// Retain the full CPA distance profile plus its existing 15 km of track context, and the
/// farther emission positions needed by long received traces. Expand both from fitted to
/// physical distances using the atmosphere's certified sound-speed bound. Never shrink the
/// original footprint: cold or unknown weather must not discard previously retained tracks.
fn search_data_bounds(region: BBox, events: &[search::SearchEvent], c_max: Option<f64>) -> (f64, BBox) {
    let c_max = c_max.filter(|c| *c > 0.0 && c.is_finite());
    let d_max = events
        .iter()
        .map(|e| {
            if let Some(c) = c_max
                && e.c_fit > 0.0
                && e.c_fit.is_finite()
                && c > e.c_fit
            {
                (e.d_gate[1] * (c / e.c_fit).next_up()).next_up()
            } else {
                e.d_gate[1]
            }
        })
        .fold(5000.0, f64::max);
    let support_km = events
        .iter()
        .filter_map(|e| {
            let fitted = e.catalogue_radius_m()?;
            Some(
                c_max
                    .filter(|c| *c > e.c_fit)
                    .and_then(|c| e.physical_catalogue_radius_m(c))
                    .map_or(fitted, |physical| fitted.max(physical)),
            )
        })
        .map(|radius| radius / 1000.0)
        .fold(d_max / 1000.0 + 15.0, f64::max);
    (d_max, region.padded_km(support_km))
}

/// Earliest source time needed by a retained trace, with the existing 300 s of track
/// context. Keep the original 1200 s padding whenever it already covers the trace.
///
/// In the homogeneous moving-medium transform, R_fit/c_fit = q/a and travel time is
/// (w.r + q)/a, where a = c² - |w|² and q² = (w.r)² + a|r|². Cauchy–Schwarz gives
/// |w.r|/q <= |w|/c < 1, so travel time is less than 2 R_fit/c_fit for any admitted
/// subsonic wind. This uses the same fitted straight-trace envelope as the spatial
/// bound, including the full distance, speed and CPA-time ranges. It does not bound
/// arbitrary curved tracks or spatially varying propagation.
fn trace_catalogue_start(clock_start: f64, events: &[search::SearchEvent]) -> f64 {
    events
        .iter()
        .filter_map(|event| {
            let radius = event.catalogue_radius_m()?;
            let first = event.tr_t.iter().copied().reduce(f64::min)?;
            let travel = (2.0 * (radius / event.c_fit).next_up()).next_up();
            let start =
                (((clock_start + first).next_down() - travel).next_down() - 300.0).next_down();
            start.is_finite().then_some(start)
        })
        .fold(clock_start - 1200.0, f64::min)
}

struct PublishedWindow {
    clock: (f64, f64),
    adsb_end: f64,
    pending: Vec<String>,
    /// (last available start, requested end], in analysis-clock UTC seconds.
    omitted_starts: Option<(f64, f64)>,
}

impl PublishedWindow {
    fn track_spec(
        &self,
        bbox: BBox,
        duration: f64,
        geoid_n_m: f64,
        include_jets: bool,
        events: &[search::SearchEvent],
    ) -> fdop_data::IngestSpec {
        fdop_data::IngestSpec {
            bbox,
            t_start: trace_catalogue_start(self.clock.0, events),
            t_end: (self.clock.1 + duration + 1200.0).min(self.adsb_end),
            geoid_n_m,
            keep_unknown: true,
            include_jets,
        }
    }

    fn weather_span(
        &self,
        bbox: BBox,
        duration: f64,
        curve: Option<&curvematch::MatchParams>,
    ) -> (f64, f64) {
        let mut span = (self.clock.0, self.clock.1 + duration);
        if let Some(p) = curve
            && curve_match_skip_reason(p, bbox, self.clock).is_none()
        {
            let catalog = curve_catalog_span(p, self.clock, duration, self.adsb_end);
            span = (span.0.min(catalog.0), span.1.max(catalog.1));
        }
        // Soundings must bracket the decoys too. Unlike Open-Meteo's whole-day responses,
        // a narrow radiosonde request can otherwise miss the previous 00Z/12Z profile.
        (span.0 - 3600.0, span.1 + 3600.0)
    }

    fn measured_weather_span(
        &self,
        bbox: BBox,
        duration: f64,
        curve: Option<&curvematch::MatchParams>,
        events: &[search::SearchEvent],
    ) -> (f64, f64) {
        let (lo, hi) = self.weather_span(bbox, duration, curve);
        (lo.min(trace_catalogue_start(self.clock.0, events)), hi)
    }
}

/// Check only the clock currently being tried. In particular, a metadata hint must not
/// require the full date range's archive before either search has tried that hint.
fn published_start_window(
    a: &LocateArgs,
    bbox: BBox,
    clock: (f64, f64),
    duration: f64,
    now: f64,
    warnings: &mut Vec<String>,
) -> Result<PublishedWindow, String> {
    let (end, pending) = fdop_data::fetch::published_until_for_region(
        (clock.0 - 1200.0, clock.1 + duration + 1200.0),
        bbox,
        a.include_jets,
        &a.cache,
        a.offline,
        now,
    )
    .map_err(|e| format!("ADS-B availability: {e}"))?;
    if pending.is_empty() {
        return Ok(PublishedWindow {
            clock,
            adsb_end: f64::INFINITY,
            pending,
            omitted_starts: None,
        });
    }
    // The last flyover needs a couple of minutes of track after the recording ends.
    let hi = clock.1.min(end - duration - 300.0);
    let why = format!(
        "the ADS-B archive for UTC day(s) {} is not published yet{} (adsb.lol releases each UTC day a few hours after it ends)",
        pending.join(", "),
        if a.offline { " or not cached" } else { "" }
    );
    if hi < clock.0 {
        return Err(format!(
            "{why}; no published day covers a {:.0} min recording in the requested start window on {}: rerun later",
            duration / 60.0,
            a.dates
        ));
    }
    let omitted_starts = (hi < clock.1).then_some((hi, clock.1));
    if omitted_starts.is_some() {
        warnings.push(format!(
            "{why}: only starts through {} are available; rerun after publication to cover starts through {}",
            iso_utc(hi), iso_utc(clock.1)
        ));
    } else {
        warnings.push(format!("{why}: archive padding is shortened; all requested starts are available"));
    }
    Ok(PublishedWindow {
        clock: (clock.0, hi),
        adsb_end: end - 1.0,
        pending,
        omitted_starts,
    })
}

/// A hint whose day is not published cannot rule out the published part of the dates.
/// An explicit clock arrives here without a metadata window and remains binding.
fn first_published_window(
    a: &LocateArgs,
    bbox: BBox,
    full: (f64, f64),
    metadata: Option<(f64, f64)>,
    duration: f64,
    now: f64,
    warnings: &mut Vec<String>,
) -> Result<(PublishedWindow, bool), String> {
    match published_start_window(a, bbox, metadata.unwrap_or(full), duration, now, warnings) {
        Ok(w) => Ok((w, metadata.is_some())),
        Err(e) if metadata.is_some() => {
            warnings.push(format!(
                "creation_time window could not be searched ({e}); trying the full date window"
            ));
            published_start_window(a, bbox, full, duration, now, warnings).map(|w| (w, false))
        }
        Err(e) => Err(e),
    }
}

/// A change in footprint only needs to alter the running attempt when it changes
/// the available clock, its ADS-B endpoint, or whether the clock is a metadata hint.
#[allow(clippy::too_many_arguments)]
fn recheck_published_window(
    previous: &PublishedWindow,
    a: &LocateArgs,
    bbox: BBox,
    full: (f64, f64),
    metadata: Option<(f64, f64)>,
    duration: f64,
    now: f64,
    warnings: &mut Vec<String>,
) -> Result<Option<(PublishedWindow, bool)>, String> {
    let mut updates = Vec::new();
    let (next, uses_metadata) = first_published_window(
        a, bbox, full, metadata, duration, now, &mut updates,
    )?;
    if next.clock == previous.clock && next.adsb_end == previous.adsb_end
        && uses_metadata == metadata.is_some()
    {
        return Ok(None);
    }
    warnings.extend(updates);
    Ok(Some((next, uses_metadata)))
}

enum WeatherUpdate {
    Fallback(fdop_data::Weather),
    Complete(fdop_data::Weather, f64),
}

/// Keep usable weather while waiting for the final combination. Updates share one wait
/// budget, and a later surface-only result cannot replace already retrieved winds aloft.
fn wait_for_weather(
    rx: &std::sync::mpsc::Receiver<WeatherUpdate>,
    timeout: Duration,
) -> (fdop_data::Weather, f64) {
    let start = Instant::now();
    let mut fallback: Option<fdop_data::Weather> = None;
    let stopped = loop {
        match rx.recv_timeout(timeout.saturating_sub(start.elapsed())) {
            Ok(WeatherUpdate::Complete(weather, elapsed)) => return (weather, elapsed),
            Ok(WeatherUpdate::Fallback(weather)) => {
                if fallback
                    .as_ref()
                    .is_none_or(|old| weather.winds_aloft || !old.winds_aloft)
                {
                    fallback = Some(weather);
                }
            }
            Err(e) => break e,
        }
    };
    let reason = match stopped {
        std::sync::mpsc::RecvTimeoutError::Timeout => "weather services did not all answer in time",
        std::sync::mpsc::RecvTimeoutError::Disconnected => {
            "weather fetch ended before a final result was available"
        }
    };
    let mut weather = fallback.unwrap_or_else(|| fdop_data::Weather {
        atmo: Arc::new(fdop_types::atmo::StandardAtmosphere::new(15.0, 0.0, 0.5)),
        warnings: vec!["no weather profile arrived; using a 15 C standard atmosphere".into()],
        winds_aloft: false,
    });
    weather.warnings.push(format!(
        "{reason}; using the best available profile{}",
        if stopped == std::sync::mpsc::RecvTimeoutError::Timeout {
            " (rerun to use any additional cached profiles once they arrive)"
        } else {
            ""
        },
    ));
    // The selected profile may be ready, but the full fetch has not completed.
    (weather, f64::NAN)
}

type WeatherReceiver = std::sync::mpsc::Receiver<WeatherUpdate>;

/// Use profiles that finished during archive retrieval without waiting a second time.
/// A queued surface fallback cannot displace current winds; a final result remains
/// authoritative, and newer fallbacks of the same quality replace older ones.
fn queued_weather(rx: &WeatherReceiver, current_has_wind: bool) -> Option<(fdop_data::Weather, f64)> {
    let mut fallback: Option<fdop_data::Weather> = None;
    let stopped = loop {
        match rx.try_recv() {
            Ok(WeatherUpdate::Complete(weather, elapsed)) => return Some((weather, elapsed)),
            Ok(WeatherUpdate::Fallback(weather)) => {
                if weather.winds_aloft
                    || !fallback
                        .as_ref()
                        .map_or(current_has_wind, |old| old.winds_aloft)
                {
                    fallback = Some(weather);
                }
            }
            Err(e) => break e,
        }
    };
    let mut weather = fallback?;
    let reason = match stopped {
        std::sync::mpsc::TryRecvError::Empty => "weather services have not all finished",
        std::sync::mpsc::TryRecvError::Disconnected => {
            "weather fetch ended before a final result was available"
        }
    };
    weather.warnings.push(format!(
        "{reason}; using the best available profile{}",
        if stopped == std::sync::mpsc::TryRecvError::Empty {
            " (rerun to use any additional cached profiles once they arrive)"
        } else {
            ""
        },
    ));
    Some((weather, f64::NAN))
}

/// Weather runs alongside audio preparation. Each attempted clock gets its own profiles;
/// wait for that profile before choosing the archive footprint. A wider retry must not
/// extrapolate the metadata window's weather across days.
fn start_weather(
    a: &LocateArgs,
    bbox: BBox,
    window: &PublishedWindow,
    duration: f64,
    curve_params: &curvematch::MatchParams,
    events: &[search::SearchEvent],
) -> WeatherReceiver {
    let (tx, rx) = std::sync::mpsc::channel();
    let (cache, offline) = (a.cache.clone(), a.offline);
    let (w0, w1) = window.measured_weather_span(bbox, duration, a.curve_match.then_some(curve_params), events);
    std::thread::spawn(move || {
        let t = Instant::now();
        let fallback_tx = tx.clone();
        let r = fdop_data::weather::fetch_atmosphere_with_progress(
            &bbox.padded_km(30.0),
            w0,
            w1,
            &cache,
            offline,
            move |weather| {
                let _ = fallback_tx.send(WeatherUpdate::Fallback(weather));
            },
        );
        let _ = tx.send(WeatherUpdate::Complete(r, t.elapsed().as_secs_f64()));
    });
    rx
}

/// serde_json writes non-finite floats as null, so the output is always valid JSON.
fn write_json(path: &Path, v: &impl serde::Serialize) -> Result<(), String> {
    let s = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    std::fs::write(path, s).map_err(|e| format!("{}: {e}", path.display()))
}

/// Below this low-band ratio the input has lost its low band, as a high-pass filter does.
/// Nine outdoor recordings measured +10.0 to +19.5 dB unfiltered; a cam high-passed at about
/// 125 Hz (-3 dB, 24 dB per octave) measured -26.1 dB. Speech-heavy audio, which sits at
/// 150-600 Hz, can read low too.
const LOW_BAND_WARN_DB: f64 = -15.0;

/// Mean power at 45-95 Hz over mean power at 150-600 Hz, in dB, from 1 s Hann frames.
/// A high-pass filter empties this band first. Slower propellers' fundamentals sit in it
/// (two blades at 2400 RPM: 80 Hz); turboprops' (about 95-135 Hz) sit near a typical cut.
/// `None` when the audio is shorter than one frame or the bands fall above Nyquist.
fn low_band_ratio_db(x: &[f32], sr: u32) -> Option<f64> {
    let s = fdop_core::spectro::stft_band_db(x, sr, 1.0, 1.0, 40.0, 650.0, 1.0, 0.0).ok()?;
    let (mut lo, mut n_lo, mut hi, mut n_hi) = (0.0f64, 0usize, 0.0f64, 0usize);
    for (fi, &f) in s.f.iter().enumerate() {
        let (in_lo, in_hi) = ((45.0..=95.0).contains(&f), (150.0..=600.0).contains(&f));
        if !(in_lo || in_hi) {
            continue;
        }
        let p: f64 = s.row(fi).iter().map(|&d| 10f64.powf(d as f64 / 10.0)).sum();
        if in_lo {
            lo += p;
            n_lo += s.nt();
        } else {
            hi += p;
            n_hi += s.nt();
        }
    }
    (n_lo > 0 && n_hi > 0 && hi > 0.0)
        .then(|| 10.0 * ((lo / n_lo as f64) / (hi / n_hi as f64)).log10())
}

/// The warning for audio that has lost its low band: `locate` reports it, `detect` prints it.
pub fn low_band_warning(x: &[f32], sr: u32) -> Option<String> {
    let r = low_band_ratio_db(x, sr).filter(|&r| r < LOW_BAND_WARN_DB)?;
    Some(format!(
        "the audio has little energy below 100 Hz (45-95 Hz is {:.0} dB below 150-600 Hz). A high-pass filter does this; it removes the fundamentals of slower propellers and weakens those near the cut, so expect fewer usable flyovers",
        -r
    ))
}

/// The answer's one-line verdict, shown by the CLI and both reports and stored in `result.json`.
/// A low answer still prints a location and a radius and exits 0, so it says first that it is
/// unconfirmed and which gates failed. The radius comes from the fit around this one candidate,
/// so it cannot say whether the candidate is the right place.
fn verdict_text(confidence: &str, gates: &[(String, bool, String)], matched: &str) -> String {
    let failed = gates
        .iter()
        .filter(|g| !g.1)
        .map(|g| g.0.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    match confidence {
        "low" => format!(
            "unconfirmed, failed: {failed}. This place can be close or far off, and the radius holds only if it is right. {matched}"
        ),
        "medium" => format!("failed: {failed}. {matched}"),
        _ => matched.to_string(),
    }
}

/// Longest recording-clock window the curve match searches. Decoy clocks are windows of the same
/// width, and they have to fit inside the days being fetched.
const CURVE_MAX_CLOCK_S: f64 = 1800.0;
/// Largest grid the curve match searches. Its time and memory go with cells times windows.
const CURVE_MAX_CELLS: usize = 200_000;
/// A trace answer asserted this far from a curve-match answer that stands names another place.
const CURVE_CONFLICT_M: f64 = 3000.0;

/// Check eligibility before building the whole-file harmonic image. A skipped curve match
/// must not spend time and memory preparing a second spectrogram it will never read.
fn curve_match_skip_reason(
    p: &curvematch::MatchParams,
    bbox: BBox,
    clock: (f64, f64),
) -> Option<String> {
    let width = clock.1 - clock.0;
    if width > CURVE_MAX_CLOCK_S {
        return Some(format!(
            "the recording clock is known to {width:.0} s, and it needs {CURVE_MAX_CLOCK_S:.0} s or better"
        ));
    }
    curve_region_skip_reason(p, bbox)
}

fn curve_region_skip_reason(p: &curvematch::MatchParams, bbox: BBox) -> Option<String> {
    let Some(cells) = curvematch::grid_cell_count(p, &bbox) else {
        return Some("the requested region cannot form a finite local curve grid".into());
    };
    (cells > CURVE_MAX_CELLS).then(|| {
        format!("the region needs {cells} cells, and it searches {CURVE_MAX_CELLS} at most")
    })
}

/// Why an answer from the curve match alone is low (`CurveCall::Adopts`), as its verdict says it.
const CURVE_ALONE_LOW: &str = "Graded low: nothing but the curve match supports this place, and its decoy clocks test the recording's clock, not its place, so on the right date a place near the aircraft heard can beat every decoy without being where the recording was made";

/// Metadata is only a hint: a chance trace candidate must not hide the rest of the dates.
/// Judge both searches and the decoy clocks before deciding whether that hint located anything.
fn metadata_needs_fallback(meta_window: bool, confidence: &str) -> bool {
    meta_window && !matches!(confidence, "high" | "medium")
}

/// Where the clock window the curve match searched came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClockSource {
    /// `--start` +- `--clock-tol`.
    Start,
    /// The file's `creation_time`, read as the start or the end, +- `--clock-tol`.
    CreationTime,
    /// The local dates, clipped by the published archive to under `CURVE_MAX_CLOCK_S`.
    Dates,
}

/// Why a curve match that ran cannot judge, and what would let it. It gets fewer than `MIN_DECOYS`
/// decoy windows either because its clock window is wider than `max_judged_window_s`, or, for a
/// narrower one, because its decoys must come from the UTC days the recording needs, before the
/// published archive ends (`curve_catalog_span`), and those end too close to it. The limits are
/// printed rounded down and the width rounded up, so the advice never names a window past the line.
fn too_few_decoys_warning(
    p: &curvematch::MatchParams,
    clock: (f64, f64),
    n_decoys: usize,
    source: ClockSource,
    duration: f64,
) -> Option<String> {
    let need = curvematch::MIN_DECOYS;
    if n_decoys >= need {
        return None;
    }
    let (width, max) = (clock.1 - clock.0, curvematch::max_judged_window_s(p));
    let (shown_width, shown_max, shown_tol) = (width.ceil(), max.floor(), (0.5 * max).floor());
    let span_h = p.decoy_span_s / 3600.0;
    let cause = if width <= max {
        "its decoys come only from the UTC days this recording needs, before the published ADS-B archive ends, and those leave no room for more around this clock".to_string()
    } else {
        match source {
            ClockSource::Start => format!(
                "a {shown_width:.0} s clock window gets no more within about +-{span_h:.0} h, and one of {shown_max:.0} s or less gets {need} (--clock-tol {shown_tol:.0} or less with --start)"
            ),
            ClockSource::CreationTime => format!(
                "the creation_time window is {shown_width:.0} s wide, since it spans the recording's {duration:.0} s as well as the tolerance, and only one of {shown_max:.0} s or less gets {need}"
            ),
            ClockSource::Dates => format!(
                "a {shown_width:.0} s clock window gets no more within about +-{span_h:.0} h, and only one of {shown_max:.0} s or less gets {need} (--start with --clock-tol {shown_tol:.0} or less)"
            ),
        }
    };
    Some(format!(
        "the curve match ran with {n_decoys} decoy clocks, under the {need} it needs to judge: {cause}. It can neither stand nor overrule the trace search's grade"
    ))
}

/// Decoys calibrate one searched clock window. A verdict retained from an earlier metadata
/// attempt remains diagnostic after widening, until the matcher has searched that window too.
fn curve_judges_window(curve_clock: (f64, f64), search_clock: (f64, f64), n_decoys: usize) -> bool {
    curve_clock == search_clock && n_decoys >= curvematch::MIN_DECOYS
}

/// What the curve match does to the trace search's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CurveCall {
    /// No verdict, or one that does not stand, on an answer `Unsupported` does not cover: the trace
    /// search's answer is untouched.
    Silent,
    /// Trace answer asserted, curve match supports its place and recording clock.
    Agrees,
    /// Trace answer asserted, curve match stands elsewhere or at an incompatible clock.
    Conflicts,
    /// Trace answer low, curve match supports its place and clock: medium, trace position.
    Confirms,
    /// Trace answer low or absent, curve match stands elsewhere: its position, at low. Its decoys
    /// are other clocks, and they test the clock, not the place: on the right date the real window
    /// holds real aircraft, so a place near them can beat every decoy clock without being where the
    /// recording was made. On the benchmark's set M this path put Washington Square 5.9 km off at
    /// medium, 0.2 nats over the best of 48 decoys (README "Known issues"). Here nothing else
    /// supports the place, so it is not asserted. `Confirms` has the trace search's place as well.
    Adopts,
    /// Trace answer medium, and the curve match ran with enough decoy clocks to judge but stands
    /// nowhere: lowered to low. The medium grade's margin has no calibrated false-alarm rate, and
    /// it has named wrong-date places (`nd_o31_1101` under 069c971, 9087ec4 and 6914ab7). The curve
    /// match's decoy test has one for a wrong date: the real window is then one of at least
    /// `MIN_DECOYS` + 1 interchangeable clocks, so it stands by chance at most about once in 41,
    /// whatever the trace margin did. With the right date and a wrong place the windows are not
    /// interchangeable (see `Adopts`), so this rate does not cover that case. A high answer passed
    /// every gate and keeps its grade; where
    /// the curve match did not run or had too few decoys, nothing changes.
    Unsupported,
}

fn curve_call(
    trace_confidence: &str,
    trace_at: Option<(f64, f64)>,
    verdict: Option<&curvematch::CurveVerdict>,
    judged: bool,
    supports_trace: bool,
) -> CurveCall {
    let Some(v) = verdict.filter(|v| v.stands) else {
        return if judged && trace_confidence == "medium" {
            CurveCall::Unsupported
        } else {
            CurveCall::Silent
        };
    };
    let apart = trace_at.map(|(la, lo)| fdop_types::geo::haversine_m(la, lo, v.lat, v.lon));
    if matches!(trace_confidence, "high" | "medium") {
        if supports_trace && apart.is_some_and(|d| d <= CURVE_CONFLICT_M) {
            CurveCall::Agrees
        } else {
            CurveCall::Conflicts
        }
    } else if supports_trace && apart.is_some_and(|d| d <= v.radius_m) {
        CurveCall::Confirms
    } else {
        CurveCall::Adopts
    }
}

/// The trace report's observer and admitted joint clock, kept at the same stage of refinement.
fn trace_answer_at(res: &search::SearchResult) -> Option<(f64, f64, f64)> {
    let top = res.candidates.first()?;
    Some(
        res.refine
            .as_ref()
            .map_or((top.lat, top.lon, top.t_start_utc), |r| {
                (r.lat, r.lon, r.t_start_utc)
            }),
    )
}

/// Nearby observers can trade position for recording clock, so compare the actual curves at
/// the trace answer instead of imposing an arbitrary difference between two best clocks.
/// The checkpoint must hear two independent passes, beat the same decoys, and remain inside
/// the curve search's existing evidence tie. It cannot borrow another point's score.
fn curve_support_at(
    (lat, lon, clock): (f64, f64, f64),
    verdict: &curvematch::CurveVerdict,
    checked: Option<&curvematch::MatchMode>,
) -> (bool, String) {
    if !lat.is_finite() || !lon.is_finite() || !clock.is_finite() {
        return (
            false,
            "the trace answer has a nonfinite place or recording start, so no common point can be checked".into(),
        );
    }
    let Some(at) = checked.filter(|m| m.lat == lat && m.lon == lon && m.clock_unix == clock) else {
        return (
            false,
            format!(
                "logged curves could not be scored at the trace answer's place and analysis start {}; the standing curve's analysis start is {}",
                iso_utc(clock),
                iso_utc(verdict.clock_unix),
            ),
        );
    };
    let lead = at.evidence - (verdict.evidence - verdict.margin);
    let gap = verdict.evidence - at.evidence;
    let supported = verdict.stands
        && verdict.n_decoys >= curvematch::MIN_DECOYS
        && at.n_heard >= 2
        && at.evidence.is_finite()
        && lead.is_finite()
        && gap.is_finite()
        && lead > curvematch::ASSERT_MARGIN_NATS
        && gap <= curvematch::TIED_NATS;
    (
        supported,
        format!(
            "logged curves at the trace answer's exact place and analysis start {}: {} independent flyovers (need 2), {:.2} nats, {lead:+.2} over the best decoy (must exceed {:+.1}), {gap:.2} below the best curve match (at most {:.1}); the standing curve's analysis start is {}",
            iso_utc(clock),
            at.n_heard,
            at.evidence,
            curvematch::ASSERT_MARGIN_NATS,
            curvematch::TIED_NATS,
            iso_utc(verdict.clock_unix),
        ),
    )
}

/// Whether the measurement at rank `k`, of detection `d`, is one the old measurement line would not
/// have made: past the strongest `max_measured`, a primary whose detection scored under `thr_db`,
/// one found only on the contrast image, a faster supplemental seed, or a harmonic recovery.
fn past_the_old_line(
    k: usize,
    primary: &Detection,
    measured: &Detection,
    max_measured: usize,
    thr_db: f64,
) -> bool {
    k >= max_measured
        || primary.score < thr_db
        || primary.from_contrast
        || primary.v > detect::PRIMARY_MAX_SPEED_MPS
        || measured.harmonic_of.is_some()
}

/// A trace answer graded medium whose core matches include an event the old measurement line would
/// not have measured, with no curve match able to judge it. Measuring further down the list gives
/// chance alignments more events to use, and the medium margin does not count how many were
/// searched; the curve match's decoy test does, so where it cannot judge, such an answer stays low.
fn leans_on_added(
    trace_confidence: &str,
    call: CurveCall,
    judged: bool,
    core_events: &[&str],
    added: &std::collections::HashSet<String>,
) -> bool {
    trace_confidence == "medium"
        && call == CurveCall::Silent
        && !judged
        && core_events.iter().any(|id| added.contains(*id))
}

/// The same assessment decides whether to keep a metadata clock and grades the final report.
/// Keeping these decisions together prevents a rejected candidate from blocking a wider search.
struct AnswerAssessment {
    trace_confidence: &'static str,
    confidence: &'static str,
    call: CurveCall,
    unchecked: bool,
    lock_ok: bool,
    n_core: usize,
    lat: f64,
    lon: f64,
    radius: f64,
    radius_basis: String,
    radius_status: RadiusStatus,
    evidence: Option<ClockEvidence>,
    curve_support: Option<(bool, String)>,
    decoy_gate: Option<(bool, String)>,
    archive_gate: Option<String>,
}

impl AnswerAssessment {
    fn new(
        res: &search::SearchResult,
        events: &[search::SearchEvent],
        curve: Option<&curvematch::CurveVerdict>,
        curve_check: Option<&curvematch::MatchMode>,
        judged: bool,
        added: &std::collections::HashSet<String>,
    ) -> Self {
        let mut answer = Self {
            trace_confidence: "none",
            confidence: "none",
            call: CurveCall::Silent,
            unchecked: false,
            lock_ok: false,
            n_core: 0,
            lat: f64::NAN,
            lon: f64::NAN,
            radius: f64::NAN,
            radius_basis: "no candidate".into(),
            radius_status: RadiusStatus::Unavailable,
            evidence: None,
            curve_support: None,
            decoy_gate: None,
            archive_gate: None,
        };
        let trace_at = res.candidates.first().map(|top| {
            if let Some(r) = &res.refine {
                (answer.lat, answer.lon, answer.radius) = (r.lat, r.lon, r.radius_m);
                answer.radius_basis = r.radius_basis.clone();
                answer.radius_status = if r.region_cells == 0 {
                    RadiusStatus::Unresolved
                } else if r.radius_lower_bound {
                    RadiusStatus::LowerBound
                } else if let Some((distance, stage)) = res.competing_trace_position() {
                    answer.radius_basis.push_str(&format!(
                        "; a same-assignment candidate {:.0} m from the answer has equal or better evidence at the {stage} stage, outside this local contour. The overall extent is unresolved and the displayed radius describes the local fit",
                        distance
                    ));
                    RadiusStatus::Unresolved
                } else {
                    RadiusStatus::Estimated
                };
            } else {
                (answer.lat, answer.lon, answer.radius) = (top.lat, top.lon, 300.0);
                answer.radius_status = RadiusStatus::Nominal;
                answer.radius_basis =
                    "fine-grid winner (refinement unavailable); nominal 300 m".into();
            }
            answer.n_core = top.events.iter().filter(|m| m.core).count();
            answer.lock_ok = top.events.iter().all(|m| {
                let tol = events
                    .iter()
                    .find(|e| e.id == m.event)
                    .map_or(4.0, search::lock_tol);
                m.dt_free.is_some_and(|d| d.abs() <= tol)
            });
            answer.evidence = Some(ClockEvidence::from_trace(top, &res.margin));
            answer.trace_confidence = if answer.n_core >= 2
                && answer.lock_ok
                && res.margin_passes(6.0)
                && top.unheard_close_passes.is_empty()
                && answer.radius <= 1000.0
                && answer.radius_status == RadiusStatus::Estimated
            {
                "high"
            } else if answer.n_core >= 2 && answer.lock_ok && res.margin_passes(3.0) {
                "medium"
            } else {
                "low"
            };
            (answer.lat, answer.lon)
        });
        answer.curve_support = curve
            .filter(|v| v.stands)
            .zip(trace_answer_at(res))
            .map(|(v, at)| curve_support_at(at, v, curve_check));
        answer.call = curve_call(
            answer.trace_confidence,
            trace_at,
            curve,
            judged,
            answer.curve_support.as_ref().is_some_and(|s| s.0),
        );
        let core_ids: Vec<&str> = res
            .candidates
            .first()
            .into_iter()
            .flat_map(|top| &top.events)
            .filter(|m| m.core)
            .map(|m| m.event.as_str())
            .collect();
        answer.unchecked = leans_on_added(
            answer.trace_confidence,
            answer.call,
            judged,
            &core_ids,
            added,
        );
        answer.confidence = match answer.call {
            // A common point supports this candidate but cannot check an omitted rival.
            CurveCall::Confirms if res.funnel.truncated.is_empty() => "medium",
            CurveCall::Adopts | CurveCall::Conflicts | CurveCall::Unsupported => "low",
            CurveCall::Silent if answer.unchecked => "low",
            _ => answer.trace_confidence,
        };
        answer
    }

    fn check_archive(
        &mut self,
        trace_errors: u64,
        curve_errors: u64,
        omitted_starts: Option<(f64, f64)>,
    ) {
        if self.confidence == "none" {
            return;
        }
        let mut reasons = Vec::new();
        if trace_errors > 0 || curve_errors > 0 {
            reasons.push(format!(
                "unreadable ADS-B trace members (trace catalogue: {trace_errors}, curve catalogue: {curve_errors}); candidate flights or chance competitors may be missing"
            ));
        }
        if let Some((last_searched, requested_end)) = omitted_starts {
            reasons.push(format!(
                "the archive covers analysis starts through {} but the requested interval extends through {}; later candidates could not be compared",
                iso_utc(last_searched), iso_utc(requested_end)
            ));
        }
        if !reasons.is_empty() {
            self.confidence = "low";
            self.archive_gate = Some(reasons.join("; "));
        }
    }

    fn apply_decoys(&mut self, gate: (bool, String)) {
        if !gate.0 {
            self.confidence = "low";
        }
        self.decoy_gate = Some(gate);
    }

    /// Publication clipping can leave the full dates no wider than the metadata attempt.
    /// Repeating that clock without its decoy gate would turn a failed check into an answer.
    fn retries_metadata(
        &self,
        meta_window: bool,
        searched: (f64, f64),
        permitted: (f64, f64),
    ) -> bool {
        metadata_needs_fallback(meta_window, self.confidence)
            && permitted.0 <= permitted.1
            && (permitted.0 < searched.0 || permitted.1 > searched.1)
    }
}

/// Radius of a trace answer the curve match confirms. The curve match's radius is the spread of its
/// tied places around its own best one, so from the trace answer the circle must reach that far
/// beyond the distance between the two.
fn confirmed_radius(trace_radius_m: f64, at: (f64, f64), v: &curvematch::CurveVerdict) -> f64 {
    trace_radius_m.max(v.radius_m + fdop_types::geo::haversine_m(at.0, at.1, v.lat, v.lon))
}

/// The flights the winning curve-match mode heard, for the verdict line.
fn curve_flights(r: &curvematch::MatchResult) -> String {
    r.modes.first().map_or_else(String::new, |m| {
        m.passes
            .iter()
            .filter(|p| p.value >= 1.0)
            .map(|p| {
                format!(
                    "{} {}",
                    if p.reg.is_empty() { &p.icao } else { &p.reg },
                    p.typ
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// The adopted curve has its own observer, clock, aircraft and gate in both adoption paths.
fn curve_only_answer(
    v: &curvematch::CurveVerdict,
    confidence: &str,
    flights: &str,
    trace_summary: &str,
    media_offset_s: f64,
) -> Answer {
    Answer {
        lat: v.lat,
        lon: v.lon,
        radius_m: v.radius_m,
        radius_status: RadiusStatus::Estimated,
        radius_basis: format!(
            "curve match: places within {:.0} nats of the best span {:.0} m (1 km floor, its modes are 1 km apart)",
            curvematch::TIED_NATS, v.radius_m
        ),
        confidence: confidence.into(),
        verdict: format!(
            "from the curve match; {trace_summary}. Logged Doppler curves of {flights} at one place and one recording clock (start {}): {}. {CURVE_ALONE_LOW}",
            iso_utc(v.clock_unix - media_offset_s), v.why
        ),
        gates: vec![("curve match".into(), v.stands, v.why.clone())],
    }
}

/// The catalogue includes the same decoy clocks for ADS-B and weather, including the
/// extra clocks placed on one side near UTC midnight or the published archive's end.
fn curve_catalog_span(
    p: &curvematch::MatchParams,
    clock: (f64, f64),
    duration: f64,
    adsb_end: f64,
) -> (f64, f64) {
    let day = 86_400.0;
    // Fetch windows include both endpoints. End inside the final required UTC day,
    // not at the following midnight, which would demand an unrelated extra store.
    // A real padded endpoint exactly at midnight does require that new day.
    let last_day = ((clock.1 + duration + 1200.0) / day).floor();
    let limits = (
        ((clock.0 - 1200.0) / day).floor() * day,
        ((last_day + 1.0) * day).next_down().min(adsb_end),
    );
    curvematch::catalog_span(p, clock.0, clock.1, duration, limits)
}

/// Failed archive members can contain aircraft anywhere in the requested footprint.
fn catalogue_parse_errors(stats: &serde_json::Value) -> u64 {
    stats["day_stores"].as_array().into_iter().flatten()
        .filter_map(|day| day["stats"]["parse_errors"].as_u64())
        .fold(0, u64::saturating_add)
}

fn require_decoy_catalogue(parse_errors: u64) -> Result<(), String> {
    if parse_errors == 0 {
        Ok(())
    } else {
        Err(format!("shifted ADS-B catalogue has {parse_errors} unreadable trace members; its chance evidence is incomplete"))
    }
}

struct CurveRun {
    result: curvematch::MatchResult,
    trace_check: Option<curvematch::MatchMode>,
}

/// Fetch the flights of the decoy clocks too and run the curve match. Its own ADS-B fetch keeps the
/// trace search's tracks exactly as they were. Returns None when this recording's clock or region
/// is too wide for it, which says nothing about the recording.
#[allow(clippy::too_many_arguments)]
fn run_curve_match(
    a: &LocateArgs,
    p: &curvematch::MatchParams,
    image: &curvematch::CombImage,
    bbox: BBox,
    fetch_box: BBox,
    clock: (f64, f64),
    dur: f64,
    adsb_end: f64,
    geoid_n_m: f64,
    coarse: &dyn fdop_types::Elevation,
    fine: &dyn fdop_types::Elevation,
    atmo: &dyn fdop_types::atmo::Atmosphere,
    log: &Arc<Log>,
    trace_at: Option<(f64, f64, f64)>,
    warnings: &mut Vec<String>,
) -> Result<Option<CurveRun>, String> {
    let (s_lo, s_hi) = clock;
    if let Some(why) = curve_match_skip_reason(p, bbox, clock) {
        log.say(&format!("curve match skipped: {why}"));
        return Ok(None);
    }
    let (t_start, t_end) = curve_catalog_span(p, clock, dur, adsb_end);
    let spec = fdop_data::IngestSpec {
        bbox: fetch_box,
        t_start,
        t_end,
        geoid_n_m,
        keep_unknown: true,
        include_jets: a.include_jets,
    };
    let lg = log.clone();
    let opts = fdop_data::FetchOptions {
        offline: a.offline,
        allow_missing: false,
        progress: Some(Arc::new(move |s: &str| lg.say(s))),
        ..Default::default()
    };
    let store =
        fdop_data::fetch_window(&spec, &a.cache, &opts).map_err(|e| format!("ADS-B fetch: {e}"))?;
    // The independent real/decoy catalogue can have different coverage from the trace
    // catalogue. Keep its limitations in the final report as well as fetch progress.
    if let Some(notes) = store.meta.stats["notes"].as_array() {
        warnings.extend(
            notes
                .iter()
                .filter_map(|n| n.as_str())
                .map(|n| format!("curve match ADS-B {n}")),
        );
    }
    let parse_errors = catalogue_parse_errors(&store.meta.stats);
    let tracks = build_track_models(&store, a.include_jets);
    drop(store);
    let inp = curvematch::MatchInputs {
        image,
        tracks: &tracks,
        region: bbox,
        start_lo: s_lo,
        start_hi: s_hi,
        duration_s: dur,
        catalog: (t_start, t_end),
        dem: coarse,
        fine_dem: fine,
        atmo,
    };
    let lg = log.clone();
    let (mut result, trace_check) =
        curvematch::run_with_check(&inp, p, &move |s: &str| lg.say(s), trace_at);
    result.catalogue_parse_errors = parse_errors;
    Ok(Some(CurveRun {
        result,
        trace_check,
    }))
}

/// Both searches must see the same engine policy, including every decoy clock. Keeping
/// this at the shared catalogue boundary also protects ordinary runs from broader stores.
fn build_track_models(
    store: &fdop_types::store::TrackStore,
    include_jets: bool,
) -> Vec<track::TrackModel> {
    let bp = track::BuildParams::default();
    store
        .legs
        .par_iter()
        .filter(|l| include_jets || l.engine.tonal())
        .flat_map_iter(|l| track::build(l, &bp))
        .collect()
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "recording".into())
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Survey image with detections marked (log-frequency rows).
pub(crate) fn survey_png(
    ls: &detect::LogSpec,
    lin: &Spec,
    dets: &[Detection],
    events: &[MeasuredEvent],
    path: &Path,
) -> Result<(), String> {
    let rows: Vec<f64> = (0..ls.nr()).map(|r| r as f64).collect();
    let spec = Spec {
        t: ls.t.clone(),
        f: rows,
        db: ls.data.clone(),
        meta: lin.meta.clone(),
    };
    let bpo = ls.bins_per_octave as f64;
    let fmin = ls.freqs[0];
    let row = |f: f64| (f / fmin).log2() * bpo;
    let mut ovs = Vec::new();
    for d in dets.iter().filter(|d| d.harmonic_of.is_none()) {
        let t0e = d.t0r - d.d / 343.0;
        let pts: Vec<(f64, f64)> = (-30..=30)
            .map(|k| {
                let t = d.t0r + k as f64 * d.half_s / 30.0;
                (t, row(physics::cv_curve(t, d.f0, d.v, d.d, t0e, 343.0)))
            })
            .collect();
        ovs.push(Overlay {
            points: pts,
            color: [90, 200, 255],
            dots: false,
        });
    }
    for e in events.iter().filter(|e| e.quality.ok) {
        let pts: Vec<(f64, f64)> = e
            .trace
            .t
            .iter()
            .zip(&e.trace.f)
            .step_by(4)
            .map(|(&t, &f)| (t, row(f)))
            .collect();
        ovs.push(Overlay {
            points: pts,
            color: [255, 255, 255],
            dots: true,
        });
    }
    let fmax = ls.freqs[ls.freqs.len() - 1];
    let y_ticks: Vec<(f64, String)> = [25.0, 50.0, 100.0, 200.0, 400.0, 800.0, 1600.0]
        .iter()
        .filter(|&&f| f >= fmin && f <= fmax)
        .map(|&f| (row(f), format!("{f:.0}")))
        .collect();
    let axes = Axes {
        title: "survey (log frequency): detections blue, measured traces white".into(),
        y_ticks: Some(y_ticks),
    };
    render_png_axes(&spec, path, &ovs, -1.0, 6.0, 2400, 480, &axes)
}

/// Event spectrogram with its trace (white), straight-line fit (cyan) and optionally a flight's
/// predicted curve (`extra`, labelled `label`).
pub(crate) fn event_png(
    e: &MeasuredEvent,
    c: f64,
    path: &Path,
    extra: Option<ExtraCurve>,
    label: &str,
) -> Result<(), String> {
    let (Some(sp), Some(f)) = (&e.spec, &e.fit) else {
        return Err("no spectrogram/fit".into());
    };
    let b = f.best;
    let t0e = b.t0r - b.d / c;
    let curve: Vec<(f64, f64)> =
        sp.t.iter()
            .step_by(4)
            .map(|&t| (t, physics::cv_curve(t, b.f0, b.v, b.d, t0e, c)))
            .collect();
    let tr: Vec<(f64, f64)> = e
        .trace
        .t
        .iter()
        .zip(&e.trace.f)
        .map(|(a, b)| (*a, *b))
        .collect();
    let mut ov = vec![
        Overlay {
            points: curve,
            color: [0, 230, 255],
            dots: false,
        },
        Overlay {
            points: tr,
            color: [255, 255, 255],
            dots: true,
        },
    ];
    let has_extra = extra.is_some();
    if let Some((pts, col)) = extra {
        ov.push(Overlay {
            points: pts,
            color: col,
            dots: false,
        });
    }
    let title = format!(
        "{}: trace white, fit cyan (f0 {:.1} Hz, v {:.0} m/s, d {:.0} m){}",
        e.id,
        b.f0,
        b.v,
        b.d,
        if has_extra {
            format!(", {label} magenta")
        } else {
            String::new()
        }
    );
    render_png_axes(
        sp,
        path,
        &ov,
        -3.0,
        25.0,
        1600,
        640,
        &Axes {
            title,
            y_ticks: None,
        },
    )
}

/// Decoy clocks, in [`decoy_unit_s`] steps from the searched clock window's centre, in the order
/// tried; the first [`DECOY_CLOCKS`] whose whole window lies inside the dates are used. Hours
/// apart, no true pass lines up at a decoy, and the traffic is that of the same place and day.
const DECOY_STEPS: [f64; 8] = [-2.0, -1.0, 1.0, 2.0, -3.0, 3.0, -4.0, 4.0];
/// The least gap between a decoy's clock window and the searched one.
const DECOY_GAP_S: f64 = 600.0;
/// Decoy clocks a high or medium trace answer is checked against.
const DECOY_CLOCKS: usize = 4;
/// Nats a high or medium trace answer must lead its best decoy clock by: the medium margin line.
const DECOY_LEAD_NATS: f64 = 3.0;

/// The decoy step for a clock window `centre +- half`: whole hours, at least the window's width
/// plus [`DECOY_GAP_S`], so no decoy window reaches the true start. A `--start` window
/// (`--clock-tol` up to 1500 s) gets 1 h; a creation_time window, which spans the recording, gets
/// more (a one-hour recording's 3840 s window gets 2 h).
fn decoy_unit_s(half: f64) -> f64 {
    3600.0 * ((2.0 * half + DECOY_GAP_S) / 3600.0).ceil().max(1.0)
}

/// Centre and tolerance of the actual primary search after clipping to dates and publication.
fn searched_clock_centre(clock: (f64, f64)) -> (f64, f64) {
    let half = (clock.1 - clock.0) * 0.5;
    (clock.0 + half, half)
}

/// Decoy shifts for a clock window `t0 +- tol`, in the order tried: those whose window
/// `t0 + shift +- tol` fits inside the date window.
fn decoy_shifts(t0: f64, dates: (f64, f64), tol: f64) -> Vec<f64> {
    let unit = decoy_unit_s(tol);
    DECOY_STEPS
        .iter()
        .map(|k| k * unit)
        .filter(|s| t0 + s - tol >= dates.0 && t0 + s + tol <= dates.1)
        .collect()
}

/// The local margin can use refined or fine-grid scores depending on its rival. Across
/// clocks only compare refinement when both margins used it.
#[derive(Clone, Copy, Debug)]
struct ClockEvidence {
    score: f64,
    before_refinement: Option<f64>,
}

impl ClockEvidence {
    fn from_trace(top: &search::Candidate, margin: &serde_json::Value) -> Self {
        if margin["margin_basis"] == "fine_grid" {
            Self { score: top.fine_score.unwrap_or(top.score), before_refinement: None }
        } else {
            Self { score: top.score, before_refinement: top.fine_score }
        }
    }

    fn is_finite(self) -> bool {
        self.score.is_finite() && self.before_refinement.is_none_or(f64::is_finite)
    }

    /// Primary, control and their common basis. An empty search contributes zero at either stage.
    fn compare(self, control: Option<Self>) -> (f64, f64, &'static str) {
        match control {
            None => (self.score, 0.0, "empty"),
            Some(c) if self.before_refinement.is_some() && c.before_refinement.is_some() => {
                (self.score, c.score, "refined")
            }
            Some(c) => (
                self.before_refinement.unwrap_or(self.score),
                c.before_refinement.unwrap_or(c.score),
                "fine grid",
            ),
        }
    }
}

/// The decoy-clock gate. Each run is a shift and the trace search's top evidence there (None when
/// it found no candidate, which adds no evidence). It passes when [`DECOY_CLOCKS`] decoys ran and
/// `evidence` leads the best of them by [`DECOY_LEAD_NATS`].
fn decoy_gate(evidence: ClockEvidence, runs: &[(f64, Option<ClockEvidence>)]) -> (bool, String) {
    let list = runs
        .iter()
        .map(|(s, e)| {
            format!(
                "{:+.0} h {}",
                s / 3600.0,
                e.map_or_else(|| "none".to_string(), |c| {
                    let (primary, control, basis) = evidence.compare(Some(c));
                    format!("{control:.2} ({basis}, primary {primary:.2})")
                })
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    if runs.len() < DECOY_CLOCKS {
        return (
            false,
            format!(
                "only {} of {DECOY_CLOCKS} decoy clocks completed comparable searches inside the dates ({list}); a high or medium answer needs all of them",
                runs.len()
            ),
        );
    }
    // With different bases the largest control score need not be the smallest lead.
    let (primary, best, basis) = runs
        .iter()
        .map(|(_, control)| evidence.compare(*control))
        .min_by(|a, b| (a.0 - a.1).total_cmp(&(b.0 - b.1)))
        .expect("four completed clocks");
    let lead = primary - best;
    (
        lead >= DECOY_LEAD_NATS,
        format!(
            "evidence {primary:.2} nats vs {best:.2} at the closest of {DECOY_CLOCKS} decoy clocks by comparable lead ({basis}), the same search with its clock window moved ({list}): {lead:+.2} nats, needs {DECOY_LEAD_NATS:.1}"
        ),
    )
}

/// Arguments for one decoy-clock run: `a` with the clock window `t0 +- tol` moved by `shift` and
/// given as `--start` and `--clock-tol` (a creation_time window becomes the same window as a start,
/// so the decoy reads no metadata), its own run directory, quiet, and no curve match. The gate
/// reads only the trace search's evidence, which with an explicit start is computed before the
/// curve match and does not read it. Without the curve match that evidence came out identical on
/// four decoys from both development harnesses, at a fifth to a tenth of the time (LOG
/// 2026-11-08T17:51Z).
fn decoy_args(a: &LocateArgs, t0: f64, tol: f64, shift: f64, run_dir: &Path) -> LocateArgs {
    let mut d = a.clone();
    // t0 is the analyzed window's clock; --start remains the original file clock.
    d.start = Some((t0 + shift - a.analysis_window.offset_s).to_string());
    d.clock_tol_s = tol;
    d.out = Some(run_dir.join(format!("decoy_clock_{:+.0}h", shift / 3600.0)));
    d.quiet = true;
    d.curve_match = false;
    d
}

/// Audio measurements use the fixed reference sound speed, independent of the searched clock.
/// Borrow the original observations for decoys; their tracks, atmosphere and speed gates still
/// belong to each shifted clock. In particular, do not clone the per-event spectrograms.
struct PreparedRecording<'a> {
    revision: &'a SourceRevision,
    info: &'a audio::MediaInfo,
    duration_s: f64,
    low_band_warning: Option<&'a str>,
    measurements: &'a AudioMeasurements,
}

const SHORT_RECOVERY_STAGES: [detect::FastRecoveryStage; 6] = [
    detect::FastRecoveryStage::EdgeAndRefused,
    detect::FastRecoveryStage::ShortInterior,
    detect::FastRecoveryStage::OrdinaryShortInterior,
    detect::FastRecoveryStage::OrdinaryEdges,
    detect::FastRecoveryStage::CompactContrast,
    detect::FastRecoveryStage::CompactContrastEdges,
];

#[derive(Clone)]
pub(crate) struct AudioMeasurements {
    detections: Vec<Detection>,
    pub(crate) events: Vec<MeasuredEvent>,
    /// A work budget or a recoverable scan error prevented a complete audio audit.
    pub(crate) audit_limited: bool,
    added: std::collections::HashSet<String>,
    pub(crate) warnings: Vec<String>,
    detect_s: f64,
    measure_s: f64,
    /// The first unattempted short-survey stage and the detector's actual unused
    /// proposal allowance. A later empty catalogue search may resume this work.
    next_recovery_stage: usize,
    remaining_candidates: usize,
}

/// Survey harmonic families are provisional. If they leave a recording short of the two
/// independent aircraft needed for a location, let observed sibling ridges establish whether
/// a family contains separate passes. Preserve the primary result and use the same measured
/// trace grouping as the final search; another harmonic of one aircraft still counts once.
fn measure_missing_family_siblings(
    x: &[f32],
    sr: u32,
    survey: &Spec,
    detections: &[Detection],
    events: &mut Vec<MeasuredEvent>,
    min_score: f64,
    params: &MeasureParams,
) -> std::ops::Range<usize> {
    measure_family_siblings_to_limit(x, sr, survey, detections, events, min_score, params, 2)
}

#[allow(clippy::too_many_arguments)]
fn measure_family_siblings_to_limit(
    x: &[f32],
    sr: u32,
    survey: &Spec,
    detections: &[Detection],
    events: &mut Vec<MeasuredEvent>,
    min_score: f64,
    params: &MeasureParams,
    limit: usize,
) -> std::ops::Range<usize> {
    let first = events.len();
    let mut independent = search::independent_measured_events(events, 0.0).len();
    if independent >= limit {
        return first..first;
    }
    for sibling in measure::unmeasured_family_siblings(detections, events, min_score, params) {
        if independent >= limit {
            break;
        }
        let id = format!("e{}", events.len() + 1);
        let measured =
            measure::measure_independent_sibling(x, sr, survey, sibling, events, &id, params);
        events.push(measured);
        independent = search::independent_measured_events(events, 0.0).len();
    }
    first..events.len()
}

/// A complete failed flight comparison can expose the difference between two
/// acoustic fits and two catalogue-supported passes. Only already detected,
/// unmeasured siblings are eligible; the detector and its allowances do not rerun.
fn deferred_siblings_available(measured: &AudioMeasurements) -> bool {
    search::independent_measured_events(&measured.events, 0.0).len() < measure::MAX_MEASURED
        && !measure::unmeasured_family_siblings(
            &measured.detections,
            &measured.events,
            DetectParams::default().thr_silence_db,
            &MeasureParams::default(),
        )
        .is_empty()
}

/// Append observations after an empty search, retaining every original event and
/// ID. The expanded set is then shared by the real clock and all decoy clocks.
fn measure_deferred_siblings(
    x: &[f32],
    sr: u32,
    measured: &mut AudioMeasurements,
    log: &Arc<Log>,
    survey_path: Option<&Path>,
) -> Result<usize, String> {
    let dp = DetectParams::default();
    let mp = MeasureParams::default();
    let before: std::collections::HashSet<_> =
        search::independent_measured_events(&measured.events, 0.0)
            .into_iter()
            .map(|e| e.id)
            .collect();
    let t = Instant::now();
    let (ls, survey) = detect::survey(x, sr, &dp)?;
    measured.detect_s += t.elapsed().as_secs_f64();
    let t = Instant::now();
    let appended = measure_family_siblings_to_limit(
        x,
        sr,
        &survey,
        &measured.detections,
        &mut measured.events,
        dp.thr_silence_db,
        &mp,
        measure::MAX_MEASURED,
    );
    measured.added.extend(measured.events[appended.clone()].iter().map(|e| e.id.clone()));
    let independent = search::independent_measured_events(&measured.events, 0.0);
    let newly_eligible = independent.iter().filter(|e| !before.contains(&e.id)).count();
    let warning = format!(
        "after a complete empty trace search, measured {} unused detected siblings and retained {newly_eligible} newly eligible independent aircraft observations; original observations and IDs are unchanged, all added measurements use the existing gates and count as measured past the old line",
        appended.len(),
    );
    log.say(&warning);
    measured.warnings.push(warning);
    if independent.len() >= measure::MAX_MEASURED
        && !measure::unmeasured_family_siblings(
            &measured.detections, &measured.events, dp.thr_silence_db, &mp,
        ).is_empty()
    {
        measured.audit_limited = true;
        measured.warnings.push(format!(
            "deferred sibling measurement reached the existing {} independent-event limit; other detected siblings remain unmeasured",
            measure::MAX_MEASURED,
        ));
    }
    measured.measure_s += t.elapsed().as_secs_f64();
    if let Some(path) = survey_path
        && let Err(error) = survey_png(&ls, &survey, &measured.detections, &measured.events, path)
    {
        log.say(&format!("survey.png: {error}"));
    }
    Ok(newly_eligible)
}

fn deferred_surveys_available(measured: &AudioMeasurements) -> bool {
    measured.next_recovery_stage < SHORT_RECOVERY_STAGES.len()
        && measured.remaining_candidates > 0
        && measured.detections.len() < DetectParams::default().max_detections
        && search::independent_measured_events(&measured.events, 0.0).len() < measure::MAX_MEASURED
}

/// Continue the original bounded surveys only after both ordinary observations
/// and any previously detected siblings have left a complete empty comparison.
fn measure_deferred_surveys(
    x: &[f32],
    sr: u32,
    measured: &mut AudioMeasurements,
    log: &Arc<Log>,
    survey_path: Option<&Path>,
) -> Result<usize, String> {
    if !deferred_surveys_available(measured) {
        return Ok(0);
    }
    let before: std::collections::HashSet<_> =
        search::independent_measured_events(&measured.events, 0.0)
            .into_iter()
            .map(|e| e.id)
            .collect();
    let first_stage = measured.next_recovery_stage;
    let first_detection = measured.detections.len();
    let first_event = measured.events.len();
    let t = Instant::now();
    let (ls, survey) = detect::survey(x, sr, &DetectParams::default())?;
    measured.detect_s += t.elapsed().as_secs_f64();
    let t = Instant::now();
    let before_detect_s = measured.detect_s;
    measure_short_recovery_stages(x, sr, &survey, measured, log, measure::MAX_MEASURED);
    let independent = search::independent_measured_events(&measured.events, 0.0);
    let newly_eligible = independent
        .iter()
        .filter(|e| !before.contains(&e.id))
        .count();
    let warning = format!(
        "after a complete empty trace search, resumed remaining short-window surveys from stage {}: {} new detections, {} new measurements and {newly_eligible} newly eligible independent aircraft observations; original observations and IDs are unchanged, every stage keeps the original proposal/detection/event limits, and all added measurements count as measured past the old line",
        first_stage + 1,
        measured.detections.len() - first_detection,
        measured.events.len() - first_event,
    );
    log.say(&warning);
    measured.warnings.push(warning);
    if independent.len() >= measure::MAX_MEASURED
        && measured.next_recovery_stage < SHORT_RECOVERY_STAGES.len()
    {
        measured.audit_limited = true;
        measured.warnings.push(format!(
            "deferred short-window recovery reached the existing {} independent-event limit; remaining surveys were not attempted",
            measure::MAX_MEASURED,
        ));
    }
    if measured.remaining_candidates == 0 {
        measured.audit_limited = true;
        measured.warnings.push("the audio detector exhausted or could not account for its remaining candidate-cell budget; additional flyovers may remain unmeasured".into());
    }
    measured.measure_s +=
        (t.elapsed().as_secs_f64() - (measured.detect_s - before_detect_s)).max(0.0);
    if let Some(path) = survey_path
        && let Err(error) = survey_png(&ls, &survey, &measured.detections, &measured.events, path)
    {
        log.say(&format!("survey.png: {error}"));
    }
    Ok(newly_eligible)
}

/// Run each remaining recovery stage at most once. Ordinary measurement stops at
/// two aircraft; a failed catalogue comparison may continue toward the same
/// existing event cap. Only accepted observed ridges own later-stage evidence.
fn measure_short_recovery_stages(
    x: &[f32],
    sr: u32,
    survey: &Spec,
    measured: &mut AudioMeasurements,
    log: &Arc<Log>,
    target: usize,
) -> usize {
    let dp = DetectParams::default();
    let mp = MeasureParams::default();
    let ordinary_aircraft = search::independent_measured_events(&measured.events, 0.0).len();
    if ordinary_aircraft >= target {
        return 0;
    }
    if measured.detections.len() >= dp.max_detections {
        measured.audit_limited = true;
        measured
            .warnings
            .push("short-window recovery skipped because the detection slots are full".into());
        return 0;
    }
    if measured.remaining_candidates == 0
        || measured.next_recovery_stage >= SHORT_RECOVERY_STAGES.len()
    {
        return 0;
    }
    log.say(&format!(
        "{ordinary_aircraft} independent aircraft measured; checking unclaimed recording edges, refused detections and brief interior passes with shorter surveys"
    ));
    let first_recovery = measured.detections.len();
    let mut recovery_cut = 0;
    let mut interior_incomplete = false;
    let mut sibling_measurements = 0;
    while measured.next_recovery_stage < SHORT_RECOVERY_STAGES.len() {
        let measured_aircraft = search::independent_measured_events(&measured.events, 0.0).len();
        if measured_aircraft >= target {
            break;
        }
        let stage = SHORT_RECOVERY_STAGES[measured.next_recovery_stage];
        measured.next_recovery_stage += 1;
        let owners: Vec<_> = measured
            .events
            .iter()
            .filter(|event| event.is_aircraft_like())
            .map(|event| {
                let detection = &measured.detections[event.detection.id];
                let family = detection.harmonic_of.unwrap_or(detection.id);
                detect::RecoveryOwner {
                    trace: &event.trace,
                    harmonics: measured
                        .detections
                        .iter()
                        .filter(|d| {
                            d.id != detection.id
                                && (d.id == family || d.harmonic_of == Some(family))
                        })
                        .map(|d| d.f0 / detection.f0)
                        .collect(),
                }
            })
            .collect();
        let refused: Vec<_> = measured
            .events
            .iter()
            .filter(|event| !event.is_aircraft_like())
            .map(|event| &measured.detections[event.detection.id])
            .collect();
        let started = Instant::now();
        let recovery = detect::recover_fast_passes_stage_with_owners(
            x,
            sr,
            &dp,
            dp.max_detections - measured.detections.len(),
            measured.remaining_candidates,
            &owners,
            &refused,
            stage,
        );
        measured.detect_s += started.elapsed().as_secs_f64();
        match recovery {
            Ok(batch) => {
                measured.remaining_candidates = batch.remaining_candidates;
                recovery_cut += batch.cut;
                interior_incomplete |= batch.interior_incomplete;
                let mut recovered = batch.detections;
                let first_detection = measured.detections.len();
                for d in &mut recovered {
                    d.id += first_detection;
                    d.harmonic_of = d.harmonic_of.map(|id| id + first_detection);
                }
                measured.detections.extend(recovered);
                let recovery_prim: Vec<&Detection> = measured.detections[first_detection..]
                    .iter()
                    .filter(|d| d.harmonic_of.is_none() && d.score >= dp.thr_db)
                    .collect();
                let first_event = measured.events.len();
                let remaining_events = measure::MAX_MEASURED.saturating_sub(measured_aircraft);
                let mut recovered_events = measure::measure_ranked_counted(
                    recovery_prim.len(),
                    remaining_events,
                    |ranks| {
                        recovery_prim[ranks.clone()]
                            .par_iter()
                            .enumerate()
                            .map(|(i, d)| {
                                measure::measure_family(
                                    x,
                                    sr,
                                    survey,
                                    d,
                                    &measured.detections,
                                    &format!("e{}", first_event + ranks.start + i + 1),
                                    &mp,
                                )
                            })
                            .collect()
                    },
                    |events| search::independent_measured_events(events, 0.0).len(),
                );
                if recovery_prim.len() > recovered_events.len() {
                    measured.audit_limited = true;
                    measured.warnings.push(format!(
                        "short-window recovery measured {} of {} families, reaching the limit of {} independent aircraft events; the rest only mark passes as heard",
                        recovered_events.len(), recovery_prim.len(), measure::MAX_MEASURED,
                    ));
                }
                measured
                    .added
                    .extend(recovered_events.iter().map(|e| e.id.clone()));
                measured.events.append(&mut recovered_events);
                let siblings = measure_family_siblings_to_limit(
                    x,
                    sr,
                    survey,
                    &measured.detections,
                    &mut measured.events,
                    dp.thr_silence_db,
                    &mp,
                    target,
                );
                sibling_measurements += siblings.len();
                measured
                    .added
                    .extend(measured.events[siblings].iter().map(|e| e.id.clone()));
            }
            Err(error) => {
                measured.audit_limited = true;
                measured.warnings.push(format!(
                    "short-window recovery failed: {error}; retaining the measurements collected so far",
                ));
                // The failed stage can have spent work without returning its
                // balance. No later retry may reuse that unknown allowance.
                measured.remaining_candidates = 0;
                measured.next_recovery_stage = SHORT_RECOVERY_STAGES.len();
                break;
            }
        }
    }
    let recovered_count = measured.detections.len() - first_recovery;
    if recovered_count > 0 || ordinary_aircraft == 0 {
        let before = if target == 2 {
            "ordinary measurement"
        } else {
            "measurement before continuation"
        };
        measured.warnings.push(format!(
            "short-window recovery: {before} found {ordinary_aircraft} independent aircraft; the recording's fast edges and refused detections, followed by brief fast and ordinary-speed interior passes, ordinary-speed true edges and short contrast curves through the interior and true edges as needed, supplied {recovered_count} candidates within the remaining detection budget; only accepted measured ridges and harmonic families own evidence between stages; all use the existing measurement gates and count as measured past the old line",
        ));
    }
    measured.audit_limited |= interior_incomplete || recovery_cut > 0;
    if interior_incomplete {
        measured.warnings.push(
            "short-window recovery could not confirm complete coverage within the existing candidate allowance or detection slots; other flyovers may remain undetected".into(),
        );
    }
    if recovery_cut > 0 {
        measured.warnings.push(format!(
            "short-window recovery discarded at least {recovery_cut} candidate curves at the remaining detection limit; discarded curves neither explain events nor mark passes as heard",
        ));
    }
    sibling_measurements
}

fn write_measured_events(
    run_dir: &Path,
    events: &[MeasuredEvent],
    c: f64,
    extras: bool,
) -> Result<(), String> {
    write_json(&run_dir.join("events.json"), &events)?;
    for e in events {
        if e.fit.is_some() {
            if extras {
                let _ = event_png(e, c, &run_dir.join(format!("{}.png", e.id)), None, "");
            }
            let _ = e.trace.write_csv(&run_dir.join(format!("{}_trace.csv", e.id)));
        }
    }
    Ok(())
}

/// The expanded event set gets only the comparison work left by its failed
/// search at this same clock. Its current clouds and distinct pair count remain
/// separate from cumulative quick, fine and confirmation work.
fn search_with_previous_work(
    input: &SearchInputs<'_>,
    params: &SearchParams,
    previous: Option<&search::Funnel>,
    progress: &(dyn Fn(&str) + Sync),
) -> search::SearchResult {
    let Some(work) = previous else {
        return search::run(input, params, progress);
    };
    let mut remaining = params.clone();
    remaining.max_quick = remaining.max_quick.saturating_sub(work.joined);
    remaining.max_fine = remaining.max_fine.saturating_sub(work.fine_scored);
    remaining.max_confirm = remaining.max_confirm.saturating_sub(work.confirmed);
    let mut result = search::run(input, &remaining, progress);
    result.funnel.joined += work.joined;
    result.funnel.quick_passed += work.quick_passed;
    result.funnel.fine_scored += work.fine_scored;
    result.funnel.fine_passed += work.fine_passed;
    result.funnel.confirmed += work.confirmed;
    for cut in &work.truncated {
        if !result.funnel.truncated.contains(cut) {
            result.funnel.truncated.push(cut.clone());
            result.warnings.push(format!(
                "earlier comparison at this clock was truncated: {cut}"
            ));
        }
    }
    result.warnings.push(format!(
        "deferred measurement search retained earlier same-clock work: {} event pairs, {} quick checks, {} fine grids and {} confirmation searches; event_pairs describes the current event set",
        work.event_pairs, work.joined, work.fine_scored, work.confirmed,
    ));
    result
}

/// Publication coverage can change as a larger detection footprint is checked,
/// then return to an earlier clock. Retain each exact window's cumulative work
/// so an intervening window cannot reset its comparison allowances or cuts.
fn search_with_work_history(
    input: &SearchInputs<'_>,
    params: &SearchParams,
    history: &mut Vec<((f64, f64), search::Funnel)>,
    progress: &(dyn Fn(&str) + Sync),
) -> search::SearchResult {
    let clock = (params.start_lo, params.start_hi);
    if !clock.0.is_finite() || !clock.1.is_finite() {
        return search::run(input, params, progress);
    }
    let previous = history.iter().position(|(window, _)| *window == clock);
    let result = search_with_previous_work(
        input,
        params,
        previous.map(|index| &history[index].1),
        progress,
    );
    if let Some(index) = previous {
        history[index].1 = result.funnel.clone();
    } else {
        history.push((clock, result.funnel.clone()));
    }
    result
}

pub(crate) fn measure_recording(
    x: &[f32],
    sr: u32,
    log: &Arc<Log>,
    survey_path: Option<&Path>,
) -> Result<AudioMeasurements, String> {
    let mut warnings = Vec::new();
    let t = Instant::now();
    let dp = DetectParams::default();
    let (ls, lin) = detect::survey(x, sr, &dp)?;
    let (dets, det_cut, remaining_candidates) =
        detect::detect_counted_with_budget(&ls, &dp);
    let n_strong = dets
        .iter()
        .filter(|d| d.score >= dp.thr_db && d.harmonic_of.is_none())
        .count();
    log.say(&format!(
        "detection: {} candidates, {} strong primaries; survey image spread {:.3}",
        dets.len(),
        n_strong,
        ls.scale
    ));
    if ls.gain > 1.0 {
        warnings.push(format!(
            "the survey image's spread is {:.2}, under the {:.2} the detection lines were set at (a recording loud mostly while a pass goes over): its image was raised x{:.2} before detection",
            ls.scale, dp.min_image_scale, ls.gain
        ));
    }
    if det_cut > 0 {
        warnings.push(format!(
            "detection kept the {} strongest of {}{} candidate curves; the weaker ones cannot explain an event or mark a pass as heard",
            dp.max_detections,
            dp.max_detections + det_cut,
            if det_cut >= 2 * dp.max_detections { "+" } else { "" },
        ));
    }
    let detect_s = t.elapsed().as_secs_f64();
    let t = Instant::now();
    let mp = MeasureParams::default();
    // Every primary from the silence line up is measured strongest first. Refused, duplicate
    // and non-aircraft fits leave room for later detections; a family contributes one event.
    let max_measured = measure::MAX_MEASURED;
    let prim: Vec<&Detection> = dets
        .iter()
        .filter(|d| d.harmonic_of.is_none() && d.score >= dp.thr_silence_db)
        .collect();
    let mut events: Vec<MeasuredEvent> = measure::measure_ranked_counted(
        prim.len(),
        max_measured,
        |ranks| {
            prim[ranks.clone()]
                .par_iter()
                .enumerate()
                .map(|(i, d)| {
                    measure::measure_family(
                        x,
                        sr,
                        &lin,
                        d,
                        &dets,
                        &format!("e{}", ranks.start + i + 1),
                        &mp,
                    )
                })
                .collect()
        },
        |events| search::independent_measured_events(events, 0.0).len(),
    );
    let audit_limited = det_cut > 0 || prim.len() > events.len();
    if prim.len() > events.len() {
        warnings.push(format!(
            "measured the {} strongest of {} flyover detections, reaching the limit of {max_measured} independent aircraft events; the rest neither drive nor confirm the answer, though they still count as heard",
            events.len(),
            prim.len(),
        ));
    }
    let mut added_ranks: std::collections::HashSet<String> = (0..events.len())
        .filter(|&k| past_the_old_line(k, prim[k], &events[k].detection, max_measured, dp.thr_db))
        .map(|k| format!("e{}", k + 1))
        .collect();
    let siblings =
        measure_missing_family_siblings(x, sr, &lin, &dets, &mut events, dp.thr_silence_db, &mp);
    let mut sibling_measurements = siblings.len();
    added_ranks.extend(events[siblings].iter().map(|e| e.id.clone()));
    let mut measured = AudioMeasurements {
        detections: dets,
        events,
        audit_limited,
        added: added_ranks,
        warnings,
        detect_s,
        measure_s: 0.0,
        next_recovery_stage: 0,
        remaining_candidates,
    };
    sibling_measurements += measure_short_recovery_stages(x, sr, &lin, &mut measured, log, 2);
    let recovery_detect_s = measured.detect_s - detect_s;
    if measured.remaining_candidates == 0 {
        measured.audit_limited = true;
        measured.warnings.push("the audio detector exhausted its candidate-cell budget; additional flyovers may remain unmeasured".into());
    }
    if sibling_measurements > 0 {
        measured.warnings.push(format!(
            "measured {sibling_measurements} additional detected harmonic siblings while fewer than two independent aircraft were available; coarse survey families can contain separate aircraft, so observed traces decide independence; these measurements use the existing gates and count as measured past the old line",
        ));
    }
    measured.events.sort_by(|p, q| q.quality.score.total_cmp(&p.quality.score));
    let mut added = std::collections::HashSet::new();
    for (k, e) in measured.events.iter_mut().enumerate() {
        let id = format!("e{}", k + 1);
        if measured.added.contains(&e.id) {
            added.insert(id.clone());
        }
        e.id = id;
    }
    measured.added = added;
    log.say(&format!(
        "{} of them measured past the old line (detection score under {:.1}, past the strongest {max_measured}, found only on the contrast image, from the fast bank or shorter recovery survey, or recovered from a harmonic)",
        measured.added.len(),
        dp.thr_db
    ));
    let n_ok = measured.events.iter().filter(|e| e.quality.ok).count();
    let n_independent = search::independent_measured_events(&measured.events, 0.0).len();
    log.say(&format!(
        "measured {} events, {} pass quality gates, {} independent aircraft events",
        measured.events.len(),
        n_ok,
        n_independent
    ));
    for e in &measured.events {
        if let Some(f) = &e.fit {
            log.say(&format!(
                "  {} t_rec={:.2}s f0={:.2} v={:.1} d={:.0} rms={:.2} q={:.0} {}",
                e.id,
                f.best.t0r,
                f.best.f0,
                f.best.v,
                f.best.d,
                f.best.rmse,
                e.quality.score,
                if e.quality.ok {
                    "ok".to_string()
                } else {
                    e.quality.reasons.join("; ")
                }
            ));
        }
    }
    measured.measure_s = (t.elapsed().as_secs_f64() - recovery_detect_s).max(0.0);
    if let Some(path) = survey_path
        && let Err(error) = survey_png(&ls, &lin, &measured.detections, &measured.events, path)
    {
        log.say(&format!("survey.png: {error}"));
    }
    Ok(measured)
}

/// The published archive can cover the requested clock and still lack optional track padding.
fn require_decoy_window(requested: (f64, f64), searched: (f64, f64)) -> Result<(), String> {
    if searched == requested {
        return Ok(());
    }
    Err(format!(
        "archive clipped the shifted clock from [{} .. {}] to [{} .. {}]",
        iso_utc(requested.0), iso_utc(requested.1), iso_utc(searched.0), iso_utc(searched.1)
    ))
}

/// An incomplete search may have missed the strongest chance candidate, even when it found none.
fn require_decoy_comparison(truncated: &[String]) -> Result<(), String> {
    if truncated.is_empty() {
        return Ok(());
    }
    Err(format!("truncated trace comparison: {}", truncated.join("; ")))
}

/// Run additional shifts as needed. Only completed comparisons, including genuine empty
/// results, count toward the existing gate. Keep the rejected controls in the reported reason.
fn judge_decoy_attempts(
    evidence: ClockEvidence,
    attempts: impl Iterator<Item = (f64, Result<Option<ClockEvidence>, String>)>,
) -> (bool, String) {
    if !evidence.is_finite() {
        return (false, "primary trace evidence is nonfinite; the decoy lead cannot be measured".into());
    }
    let mut completed = Vec::new();
    let mut skipped = Vec::new();
    for (shift, result) in attempts {
        match result {
            Ok(Some(score)) if !score.is_finite() => {
                skipped.push(format!("{:+.0} h: nonfinite trace evidence", shift / 3600.0));
            }
            Ok(score) => {
                completed.push((shift, score));
                if completed.len() == DECOY_CLOCKS {
                    break;
                }
            }
            Err(why) => skipped.push(format!("{:+.0} h: {why}", shift / 3600.0)),
        }
    }
    let (passes, mut reason) = decoy_gate(evidence, &completed);
    if !skipped.is_empty() {
        reason.push_str(&format!("; skipped controls ({})", skipped.join("; ")));
    }
    (passes, reason)
}

/// A probe and several FFmpeg decodes can open this pathname independently.
fn recording_revision(path: &Path, expected: Option<&SourceRevision>) -> Result<SourceRevision, String> {
    let current = SourceRevision::regular_file(path)?;
    if let Some(expected) = expected
        && current.as_ref() != Some(expected)
    {
        return Err(format!("input changed during locate: {}", path.display()));
    }
    current.ok_or_else(|| format!("{}: not a file", path.display()))
}

/// Run the whole pipeline.
pub fn locate(a: &LocateArgs, log: &Arc<Log>) -> Result<LocateOutcome, String> {
    locate_recorded(a, log, &mut None)
}

/// Supply the CLI error ledger with the directory actually claimed by this attempt.
pub(crate) fn locate_recorded(
    a: &LocateArgs,
    log: &Arc<Log>,
    claimed_dir: &mut Option<RunDirectory>,
) -> Result<LocateOutcome, String> {
    *claimed_dir = None;
    if !a.curve_match && a.max_events < 2 {
        return Err(format!(
            "--max-events {} cannot seed a pair with --no-curve-match; allow at least 2 events or enable the curve match",
            a.max_events
        ));
    }
    locate_with_clock(a, log, &unix_now, false, None, claimed_dir)
}

/// `decoy` marks a run made by the decoy-clock gate, which checks no decoys of its own.
fn locate_with_clock(
    a: &LocateArgs,
    log: &Arc<Log>,
    now: &dyn Fn() -> f64,
    decoy: bool,
    recording: Option<&PreparedRecording<'_>>,
    claimed_dir: &mut Option<RunDirectory>,
) -> Result<LocateOutcome, String> {
    assert!(
        recording.is_none() || (decoy && !a.curve_match),
        "shared audio is only used for trace-only decoys"
    );
    let t_all = Instant::now();
    let mut timings = serde_json::Map::new();
    let mut warnings: Vec<String> = Vec::new();
    if a.include_jets {
        warnings.push("Experimental --include-jets: known jets are treated as potential tonal sources in both searches and their decoy clocks, including unheard-pass evidence. This still requires stable subsonic tones; broadband jet noise is not modelled, and jet localization has not been validated on field recordings.".into());
    }
    let c = fdop_types::C_SOUND;
    // A decoy run is read only for its trace evidence. It draws no figures or map and asks the
    // Census geocoder nothing, so it writes a few megabytes instead of its answer's hundred-odd
    // and requests no tiles or place names for a place nobody asked about.
    let extras = !decoy;
    // ---- inputs -------------------------------------------------------------------------
    a.analysis_window.validate()?;
    if a.auto_channel && a.audio_selection.channel.is_some() {
        return Err("--auto-channel cannot be combined with --audio-channel".into());
    }
    if a.auto_audio && (a.auto_channel || a.audio_selection != audio::AudioSelection::default()) {
        return Err(
            "--auto-audio cannot be combined with --audio-stream, --audio-channel or --auto-channel"
                .into(),
        );
    }
    let revision = recording_revision(&a.media, recording.map(|r| r.revision))?;
    let verify_source = || recording_revision(&a.media, Some(&revision)).map(|_| ());
    let (mut info, probe, audio_streams) = match recording {
        Some(r) => (r.info.clone(), None, 0),
        None => {
            let (probe, streams) = if a.auto_audio || a.auto_channel {
                if a.offline {
                    audio::AudioProbe::for_offline_recovery(&a.media)
                } else {
                    audio::AudioProbe::for_recovery(&a.media)
                }?
            } else {
                let probe = if a.offline {
                    audio::AudioProbe::open_offline(&a.media)
                } else {
                    audio::AudioProbe::open(&a.media)
                }?;
                (probe, 0)
            };
            (
                probe.selected_info(a.audio_selection)?,
                Some(probe),
                streams,
            )
        }
    };
    log.say(&format!(
        "media: {:.1} s, {} {} Hz x{}, audio stream {}, channel {}, creation_time {:?}",
        info.duration_s,
        info.audio_codec,
        info.sample_rate,
        info.channels,
        info.audio_stream,
        info.audio_channel
            .map_or_else(|| "mix".into(), |c| c.to_string()),
        info.creation_time
    ));
    if info.location_iso6709.is_some() {
        warnings.push("the file carries a location tag. The acoustic search ignores it.".into());
    }
    let ctx = RegionContext::new(a.cache.clone(), !a.offline);
    let region: Region =
        parse_region(&a.near, &ctx).map_err(|e| format!("region '{}': {e}", a.near))?;
    log.say(&format!(
        "region: {} [{:.3},{:.3},{:.3},{:.3}] {:.0} km^2, UTC offsets {:?}",
        region.label,
        region.bbox.south,
        region.bbox.west,
        region.bbox.north,
        region.bbox.east,
        region.bbox.area_km2(),
        region.utc_offset_h
    ));
    let (d0, d1) = parse_dates(&a.dates)?;
    let given_start = a
        .start
        .as_deref()
        .map(parse_iso_utc)
        .transpose()
        .map_err(|e| format!("--start: {e}"))?;
    let original_window = requested_start_window(
        start_window(d0, d1, region.utc_offset_h),
        given_start,
        a.clock_tol_s,
    )?;
    let full_window = a.analysis_window.shift_clock(original_window)?;
    // Archive and weather coverage follow the selected audio, not a longer video or a
    // missing/incorrect duration tag. Decode before publication clipping; weather still
    // overlaps detection and measurement. Metadata retains both start/end conventions.
    let t = Instant::now();
    let mut downmix_error = None;
    let mut x = match probe.as_ref() {
        Some(probe) if !a.auto_audio => match audio::decode_probed(
            probe,
            a.analysis_window.offset_s,
            a.analysis_window.duration_s,
            a.sr,
            a.audio_selection,
        ) {
            Ok(pcm) => pcm,
            Err(error) if a.auto_channel => {
                // The failed mix can still reveal usable microphone channels.
                downmix_error = Some(error);
                Vec::new()
            }
            Err(error) => return Err(error),
        },
        // Automatic source recovery records decode failures and can continue to another track.
        _ => Vec::new(),
    };
    let decode_s = t.elapsed().as_secs_f64();
    let mut source_measurements = None;
    let mut source_trials = Vec::new();
    if (a.auto_channel || a.auto_audio)
        && let Some(probe) = probe.as_ref()
    {
        let started = Instant::now();
        let chosen = if a.auto_audio {
            crate::audio_source::recover_audio(
                probe,
                audio_streams,
                a.analysis_window,
                a.sr,
                log,
            )?
        } else {
            crate::audio_source::recover_channels(
                probe,
                downmix_error.map_or(Ok(x), Err),
                a.audio_selection,
                a.analysis_window,
                a.sr,
                log,
            )?
        };
        x = chosen.pcm;
        info = chosen.info;
        source_measurements = Some(chosen.measurements);
        source_trials = chosen.trials;
        warnings.extend(chosen.warnings);
        // This includes every trial's measurements and additional source decodes.
        // With --auto-audio it also includes the first source decode.
        // The later detection/measurement stage reuses the selected observations.
        timings.insert(
            if a.auto_audio {
                "audio_source_selection_s"
            } else {
                "audio_channel_selection_s"
            }
            .into(),
            json!(started.elapsed().as_secs_f64()),
        );
        log.say(&format!(
            "selected audio stream {}, channel {} for the flight search",
            info.audio_stream,
            info.audio_channel
                .map_or_else(|| "mix".into(), |c| c.to_string()),
        ));
    }
    // Reject mixed probe/PCM/source trials before writing any run artifacts.
    verify_source()?;
    let dur = recording.map_or_else(|| x.len() as f64 / a.sr as f64, |r| r.duration_s);
    if a.analysis_window.is_partial() && dur <= 0.0 {
        return Err("the selected analysis window contains no decoded audio".into());
    }
    if a.analysis_window.is_partial() {
        let notice = a.analysis_window.notice(dur);
        log.say(&notice);
        warnings.push(notice);
    }
    let low_band = match recording {
        Some(r) => r.low_band_warning.map(str::to_owned),
        None => low_band_warning(&x, a.sr),
    };
    warnings.extend(low_band.iter().cloned());
    if recording.is_some() {
        log.say("reusing the original recording's decoded duration, detections and measurements");
        timings.insert("decode_s".into(), json!(0.0));
    } else {
        log.say(&format!("decoded {:.1} s at {} Hz", dur, a.sr));
        timings.insert("decode_s".into(), json!(decode_s));
    }
    let metadata_window = if given_start.is_none() && !a.ignore_metadata_time {
        analysis_metadata_start_window(original_window, &info, dur, a.clock_tol_s, a.analysis_window)?
    } else {
        None
    };
    if a.analysis_window.duration_s.is_some()
        && given_start.is_none()
        && !a.ignore_metadata_time
        && info.creation_unix.is_some()
        && (!info.duration_s.is_finite() || info.duration_s <= 0.0)
    {
        warnings.push("creation_time was not used to narrow this partial analysis: the original media duration is unavailable, so its end-time convention cannot be bounded".into());
    }
    // Measurement and weather can widen this footprint. Even the smallest search
    // needs the normal catalogue padding around the requested observer region.
    let minimum_box = search_data_bounds(region.bbox, &[], None).1;
    let (mut archive, mut meta_window) =
        first_published_window(a, minimum_box, full_window, metadata_window, dur, now(), &mut warnings)?;
    if decoy {
        require_decoy_window(full_window, archive.clock)?;
    }
    let mut checked_box = minimum_box;
    let mut metadata_fallback = metadata_window.is_some() && !meta_window;
    let clock_label = if a.analysis_window.is_partial() {
        "analysis window"
    } else {
        "recording"
    };
    let describe_window = |w: &PublishedWindow, metadata: bool, fallback: bool| {
        let (lo, hi) = w.clock;
        let mut note = if metadata {
            format!(
                "{clock_label} start in [{}, {}] from the file's creation_time {} (start or end convention, +-{:.0} s); full-day fallback if neither search finds an answer",
                iso_utc(lo),
                iso_utc(hi),
                iso_utc(info.creation_unix.unwrap()),
                a.clock_tol_s
            )
        } else if let Some(t) = given_start {
            format!(
                "{clock_label} start between {} and {} (--start {} +- {:.0} s for the original file, within local dates {})",
                iso_utc(lo),
                iso_utc(hi),
                iso_utc(t),
                a.clock_tol_s,
                a.dates
            )
        } else if fallback {
            format!(
                "{clock_label} start between {} and {} (full date window after the creation_time window could not locate the recording)",
                iso_utc(lo),
                iso_utc(hi)
            )
        } else {
            format!(
                "{clock_label} start between {} and {} (original file's local dates {} at UTC{:+}..{:+})",
                iso_utc(lo),
                iso_utc(hi),
                a.dates,
                region.utc_offset_h.0,
                region.utc_offset_h.1
            )
        };
        if !w.pending.is_empty() {
            let clipped = if w.omitted_starts.is_some() {
                "recording starts clipped to the published ADS-B archive"
            } else {
                "all requested starts available with shorter ADS-B padding"
            };
            note.push_str(&format!("; {clipped} ({} pending)", w.pending.join(", ")));
        }
        note
    };
    log.say(&describe_window(&archive, meta_window, metadata_fallback));
    let curve_params = curvematch::MatchParams::default();
    let output = reserve_output(a.out.as_deref(), &default_run_dir(&a.media))?;
    let run_dir = output.path.clone();
    *claimed_dir = Some(output);
    if a.analysis_window.is_partial() {
        write_json(
            &run_dir.join("analysis_window.json"),
            &a.analysis_window.summary(dur),
        )?;
    }
    let mut weather_rx = start_weather(a, region.bbox, &archive, dur, &curve_params, &[]);
    let mut curve_clock = archive.clock;
    // whether `curve_clock` is the creation_time window; it stays so if a wider retry keeps the
    // metadata attempt's curve match
    let mut curve_from_metadata = meta_window;
    let curve_skip = curve_match_skip_reason(&curve_params, region.bbox, curve_clock);
    if a.curve_match
        && let Some(why) = &curve_skip
    {
        log.say(&format!("curve match skipped: {why}"));
    }
    let t = Instant::now();
    let mut curve_image = if a.curve_match && curve_skip.is_none() {
        match curvematch::build_image(&x, a.sr, &curve_params) {
            Ok(im) => Some(im),
            Err(e) => {
                warnings.push(format!("curve match skipped: {e}"));
                None
            }
        }
    } else {
        None
    };
    let mut image_skipped_for_window = a.curve_match && curve_skip.is_some();
    let curve_image_s = t.elapsed().as_secs_f64();
    // Main attempts own their observations; decoys borrow the final immutable set.
    let source_measurements_used = source_measurements.is_some();
    let mut measurements = match (recording, source_measurements.take()) {
        (Some(r), _) => std::borrow::Cow::Borrowed(r.measurements),
        (None, Some(measurements)) => {
            if extras {
                let rendered =
                    detect::survey(&x, a.sr, &DetectParams::default()).and_then(|(ls, lin)| {
                        survey_png(
                            &ls,
                            &lin,
                            &measurements.detections,
                            &measurements.events,
                            &run_dir.join("survey.png"),
                        )
                    });
                if let Err(error) = rendered {
                    log.say(&format!("survey.png: {error}"));
                }
            }
            std::borrow::Cow::Owned(measurements)
        }
        (None, None) => {
            let survey_path = run_dir.join("survey.png");
            std::borrow::Cow::Owned(measure_recording(
                &x, a.sr, log, extras.then_some(survey_path.as_path()),
            )?)
        }
    };
    drop(x);
    warnings.extend(measurements.warnings.iter().cloned());
    timings.insert(
        "detect_s".into(),
        json!(if recording.is_some() || source_measurements_used {
            0.0
        } else {
            measurements.detect_s
        }),
    );
    timings.insert(
        "measure_s".into(),
        json!(if recording.is_some() || source_measurements_used {
            0.0
        } else {
            measurements.measure_s
        }),
    );
    let dets = &measurements.detections;
    let mut events = &measurements.events;
    let mut added = &measurements.added;
    let max_measured = measure::MAX_MEASURED;
    write_json(&run_dir.join("detections.json"), dets)?;
    write_measured_events(&run_dir, events, c, extras)?;
    // Wind changes speed gates, not event eligibility, order, distance gates or grouping.
    // The catalogue must cover the largest speed allowance of either weather outcome.
    // Select the capped event IDs once; rebuild their speed gates for each attempted atmosphere.
    let mut base_events = search::independent_measured_events(events, MAX_WIND_GATE_ALLOWANCE_MPS);
    let mut excluded_by_event_limit: std::collections::HashSet<String> = base_events
        .iter()
        .skip(max_measured)
        .map(|e| e.id.clone())
        .collect();
    if base_events.len() > max_measured {
        warnings.push(format!(
            "measurement produced {} independent aircraft events after regrouping; the {max_measured} strongest were searched and {} omitted by the event limit",
            base_events.len(),
            base_events.len() - max_measured,
        ));
        base_events.truncate(max_measured);
    }
    log.say(&format!(
        "{} aircraft-like events go to the search",
        base_events.len()
    ));
    let source_start = trace_catalogue_start(archive.clock.0, &base_events);
    let weather_start = archive
        .weather_span(region.bbox, dur, a.curve_match.then_some(&curve_params))
        .0;
    if source_start < weather_start {
        log.say(
            "the measured traces require earlier source positions; extending the weather window",
        );
        weather_rx = start_weather(a, region.bbox, &archive, dur, &curve_params, &base_events);
    }
    let mut heard: Vec<f64> = dets.iter().map(|d| d.t0r).collect();
    // No clock can supply a second measured trace. Keep clock-dependent curve eligibility
    // out of this shortcut: publication clipping can make a broad clock searchable later.
    let audio_refusal = !decoy && base_events.len() < 2
        && (!a.curve_match || curve_region_skip_reason(&curve_params, region.bbox).is_some());
    let t = Instant::now();
    let geoid = (!audio_refusal).then(|| {
        let (geoid_n, geoid_src) =
            fdop_data::geoid_height_with_options(&a.cache, region.center.0, region.center.1, a.offline);
        if geoid_src != "ngs" {
            warnings.push(format!(
                "geoid height N = {geoid_n:.0} m is a default ({}); across CONUS N runs from about -10 to -35 m, so ADS-B GNSS altitudes can be off by up to about 20 m",
                if a.offline {
                    "--offline and no valid cached NGS height"
                } else {
                    "the NGS GEOID lookup failed"
                }
            ));
        }
        (geoid_n, geoid_src)
    });
    let mut adsb_s = t.elapsed().as_secs_f64();
    let lg = log.clone();
    let opts = fdop_data::FetchOptions {
        offline: a.offline,
        allow_missing: false,
        progress: Some(Arc::new(move |s: &str| lg.say(s))),
        ..Default::default()
    };
    // Terrain is the same for both clocks and is shared across the attempts.
    let t = Instant::now();
    let coarse = fdop_data::TerrariumDem::new(&a.cache, 10)
        .with_offline(a.offline)
        .with_fallback(0.0);
    let fine = fdop_data::TerrariumDem::new(&a.cache, 13)
        .with_offline(a.offline)
        .with_fallback(0.0);
    let mut terrain_range_m = 0.0;
    let mut tracks_terrain_s = t.elapsed().as_secs_f64();
    let (mut weather_fetch_s, mut weather_wait_s, mut search_s) = (0.0, 0.0, 0.0);
    let mut curve_match_s = curve_image_s;
    let mut curve = None;
    let mut curve_check = None;
    let mut deferred_attempted = [false; 2];
    let mut search_work = Vec::new();
    let mut retained_weather = None;
    let (tracks, atmo, has_wind, sevs, res, assessment) = 'attempt: loop {
        // ---- atmosphere and physical catalogue coverage for this attempt ----------------
        let t = Instant::now();
        let (mut wx, mut fetch_s) = retained_weather.take().unwrap_or_else(|| {
            wait_for_weather(&weather_rx, fdop_data::weather::FETCH_WAIT_TIMEOUT)
        });
        weather_wait_s += t.elapsed().as_secs_f64();
        let Some((geoid_n, geoid_src)) = geoid else {
            weather_fetch_s += fetch_s;
            warnings.extend(wx.warnings);
            let sevs = search::independent_measured_events(
                events,
                if wx.winds_aloft { 3.0 } else { MAX_WIND_GATE_ALLOWANCE_MPS },
            );
            let res = search::SearchResult::insufficient_events(search::Funnel {
                events_used: sevs.len(),
                ..Default::default()
            });
            let assessment = AnswerAssessment::new(&res, &sevs, None, None, false, added);
            log.say("skipping flight archives and terrain: too few independent flyovers for a trace pair and no eligible curve search in this region");
            break (Vec::new(), wx.atmo, wx.winds_aloft, sevs, res, assessment);
        };
        let (mut d_max, mut fetch_box) = search_data_bounds(
            region.bbox,
            &base_events,
            catalogue_sound_speed(&*wx.atmo),
        );
        // The first availability check used the minimum footprint. A recent cache
        // can cover that region while missing this measured attempt's
        // required track support. Resolve that before issuing the multi-day fetch.
        if !checked_box.contains(fetch_box.south, fetch_box.west)
            || !checked_box.contains(fetch_box.north, fetch_box.east)
        {
            checked_box = fetch_box;
            if let Some((next, uses_metadata)) = recheck_published_window(
                &archive, a, fetch_box, full_window, metadata_window.filter(|_| meta_window),
                dur, now(), &mut warnings,
            )? {
                if decoy {
                    require_decoy_window(full_window, next.clock)?;
                }
                let weather_span = |w: &PublishedWindow| {
                    w.measured_weather_span(region.bbox, dur, a.curve_match.then_some(&curve_params), &base_events)
                };
                let refresh_weather = weather_span(&next) != weather_span(&archive);
                metadata_fallback |= meta_window && !uses_metadata;
                meta_window = uses_metadata;
                archive = next;
                log.say(&describe_window(&archive, meta_window, metadata_fallback));
                if refresh_weather {
                    weather_rx = start_weather(a, region.bbox, &archive, dur, &curve_params, &base_events);
                    continue;
                }
            }
        }
        // ---- ADS-B for this attempt ------------------------------------------------------
        let spec = archive.track_spec(fetch_box, dur, geoid_n, a.include_jets, &base_events);
        log.say(&format!(
            "ADS-B: {} .. {} over [{:.2},{:.2},{:.2},{:.2}] (geoid N {geoid_n:.2} m, {geoid_src})",
            iso_utc(spec.t_start),
            iso_utc(spec.t_end),
            fetch_box.south,
            fetch_box.west,
            fetch_box.north,
            fetch_box.east
        ));
        let t = Instant::now();
        let fetched = fdop_data::fetch_window(&spec, &a.cache, &opts);
        adsb_s += t.elapsed().as_secs_f64();
        let mut store = match fetched {
            Ok(s) => s,
            Err(e) if meta_window => {
                let why = format!(
                    "creation_time window could not load ADS-B data ({e}); trying the full date window"
                );
                log.say(&why);
                warnings.push(why);
                meta_window = false;
                metadata_fallback = true;
                archive = published_start_window(a, fetch_box, full_window, dur, now(), &mut warnings)?;
                checked_box = fetch_box;
                weather_rx =
                    start_weather(a, region.bbox, &archive, dur, &curve_params, &base_events);
                log.say(&describe_window(&archive, false, true));
                continue;
            }
            Err(e) => return Err(format!("ADS-B fetch: {e}")),
        };
        // A timed-out weather job can finish during the archive download. Poll once,
        // without another wait budget, and never score its profile against a smaller
        // catalogue. A failed expansion keeps the usable original profile and tracks.
        if !fetch_s.is_finite()
            && let Some((late, elapsed)) = queued_weather(&weather_rx, wx.winds_aloft)
        {
            let (late_d, late_box) = search_data_bounds(
                region.bbox,
                &base_events,
                catalogue_sound_speed(&*late.atmo),
            );
            let covered = fetch_box.contains(late_box.south, late_box.west)
                && fetch_box.contains(late_box.north, late_box.east);
            let expanded = if covered {
                Ok(None)
            } else {
                log.say("weather arrived during ADS-B loading; expanding the flight catalogue");
                let t = Instant::now();
                let spec = archive.track_spec(late_box, dur, geoid_n, a.include_jets, &base_events);
                let expanded = fdop_data::fetch_window(&spec, &a.cache, &opts).map(Some);
                adsb_s += t.elapsed().as_secs_f64();
                expanded
            };
            match expanded {
                Ok(expanded) => {
                    if let Some(expanded) = expanded {
                        store = expanded;
                        fetch_box = late_box;
                    }
                    d_max = d_max.max(late_d);
                    wx = late;
                    fetch_s = elapsed;
                }
                Err(e) => warnings.push(format!(
                    "late weather required a wider ADS-B catalogue, but loading it failed ({e}); retaining the earlier atmosphere and its existing catalogue"
                )),
            }
        }
        weather_fetch_s += fetch_s;
        let fdop_data::Weather {
            atmo,
            warnings: wwarn,
            winds_aloft: has_wind,
        } = wx;
        for w in &wwarn {
            log.say(&format!("weather: {w}"));
        }
        warnings.extend(wwarn);
        if catalogue_sound_speed(&*atmo).is_none() {
            let warning = "atmosphere has no certified sound-speed bound; ADS-B selection retains its fitted-coordinate footprint and may omit physical track support";
            log.say(warning);
            warnings.push(warning.into());
        }
        if d_max > terrain_range_m {
            let t = Instant::now();
            match coarse.prefetch_bbox(&region.bbox.padded_km(d_max / 1000.0 + 2.0), 4000) {
                Ok(n) => log.say(&format!("terrain: {n} coarse tiles ready (z10)")),
                Err(e) => warnings.push(format!(
                    "terrain prefetch: {e}; queried positions use cached terrain when available and otherwise fall back to 0 m"
                )),
            }
            terrain_range_m = d_max;
            tracks_terrain_s += t.elapsed().as_secs_f64();
        }
        let wind = if has_wind {
            3.0
        } else {
            MAX_WIND_GATE_ALLOWANCE_MPS
        };
        let mut sevs = search::independent_measured_events(events, wind);
        sevs.truncate(max_measured);
        log.say(&format!(
            "ADS-B: {} legs, {} points",
            store.legs.len(),
            store.n_points()
        ));
        // A lesser feed can lack aircraft: neither matches nor unheard close passes.
        if let Some(notes) = store.meta.stats["notes"].as_array() {
            warnings.extend(
                notes
                    .iter()
                    .filter_map(|n| n.as_str())
                    .map(|n| format!("ADS-B {n}")),
            );
        }
        let t = Instant::now();
        let trace_errors = catalogue_parse_errors(&store.meta.stats);
        if decoy {
            require_decoy_catalogue(trace_errors)?;
        }
        let tracks = build_track_models(&store, a.include_jets);
        let n_jets = store.legs.iter().filter(|l| !l.engine.tonal()).count();
        log.say(&format!(
            "track models: {} ({} {} jet legs)",
            tracks.len(),
            if a.include_jets {
                "included"
            } else {
                "excluded"
            },
            n_jets
        ));
        drop(store);
        tracks_terrain_s += t.elapsed().as_secs_f64();
        // ---- search ---------------------------------------------------------------------
        let t = Instant::now();
        let mut sp = SearchParams::new(archive.clock.0, archive.clock.1, dur, region.bbox);
        sp.c = c;
        sp.tonal_only = !a.include_jets;
        sp.max_events = a.max_events;
        (sp.max_hyp_per_event, sp.max_hyp_total) = search::hyp_budget(search::physical_memory());
        let inp = SearchInputs {
            events: sevs.clone(),
            tracks: &tracks,
            heard_times: heard.clone(),
            coarse_dem: &coarse,
            fine_dem: &fine,
            atmo: &*atmo,
        };
        let res = search_with_work_history(&inp, &sp, &mut search_work, &|s: &str| log.say(s));
        search_s += t.elapsed().as_secs_f64();
        if decoy {
            require_decoy_comparison(&res.funnel.truncated)?;
        }
        // The curve matcher still loads its own decoy-clock catalogue. A narrow verdict
        // remains diagnostic after a wider retry unless that wider clock is eligible too.
        // Publication clipping can make a previously broad clock eligible. Reopen
        // exactly the selected stream/channel only on that transition, after the PCM
        // used for measurement was released. Decoy runs always disable curve matching.
        if image_skipped_for_window
            && curve_match_skip_reason(&curve_params, region.bbox, archive.clock).is_none()
            && let Some(probe) = probe.as_ref()
        {
            image_skipped_for_window = false;
            let t = Instant::now();
            let selection = audio::AudioSelection { stream: info.audio_stream, channel: info.audio_channel };
            let pcm = audio::decode_probed(probe, a.analysis_window.offset_s, a.analysis_window.duration_s, a.sr, selection);
            verify_source()?;
            match pcm.and_then(|pcm| curvematch::build_image(&pcm, a.sr, &curve_params))
            {
                Ok(im) => curve_image = Some(im),
                Err(e) => warnings.push(format!("curve match skipped: {e}")),
            }
            curve_match_s += t.elapsed().as_secs_f64();
        }
        if let Some(im) = &curve_image
            && curve_match_skip_reason(&curve_params, region.bbox, archive.clock).is_none()
        {
            let t = Instant::now();
            curve_clock = archive.clock;
            curve_from_metadata = meta_window;
            let checked = match run_curve_match(
                a,
                &curve_params,
                im,
                region.bbox,
                fetch_box,
                curve_clock,
                dur,
                archive.adsb_end,
                geoid_n,
                &coarse,
                &fine,
                &*atmo,
                log,
                trace_answer_at(&res),
                &mut warnings,
            ) {
                Ok(r) => r,
                Err(e) => {
                    warnings.push(format!("curve match skipped: {e}"));
                    None
                }
            };
            (curve, curve_check) = checked.map_or((None, None), |r| (Some(r.result), r.trace_check));
            curve_match_s += t.elapsed().as_secs_f64();
        }
        if !meta_window {
            // This attempt cannot retry. Release the whole-recording images before the
            // trace-only decoys, as the report path did before grading moved into this loop.
            curve_image = None;
        }
        let verdict = curve.as_ref().and_then(curvematch::verdict);
        let curve_judged = curve
            .as_ref()
            .is_some_and(|r| r.catalogue_parse_errors == 0
                && curve_judges_window(curve_clock, archive.clock, r.decoys.len()));
        let mut assessment = AnswerAssessment::new(
            &res,
            &sevs,
            verdict.as_ref().filter(|_| curve_clock == archive.clock),
            curve_check.as_ref().filter(|_| curve_clock == archive.clock),
            curve_judged,
            added,
        );
        let curve_errors = curve.as_ref()
            .filter(|r| curve_judges_window(curve_clock, archive.clock, r.decoys.len()))
            .map_or(0, |r| r.catalogue_parse_errors);
        assessment.check_archive(trace_errors, curve_errors, archive.omitted_starts);
        if let Some((false, why)) = &assessment.curve_support {
            let warning = format!("the curve match does not corroborate the trace answer: {why}");
            log.say(&warning);
            warnings.push(warning);
        }
        // Grade the metadata attempt completely before accepting its clock. Decoys can
        // reject a provisional high answer too, and must then leave the full dates available.
        if !decoy
            && (given_start.is_some() || meta_window)
            && assessment.call != CurveCall::Adopts
            && matches!(assessment.confidence, "high" | "medium")
            && let Some(evidence) = assessment.evidence
        {
            let t = Instant::now();
            // Move the actual searched interval, including when publication or the dates
            // narrowed the explicitly requested start. The controls need the same width.
            let (centre, tol) = searched_clock_centre(archive.clock);
            let dates = a.analysis_window.shift_clock(start_window(d0, d1, region.utc_offset_h))?;
            let recording = PreparedRecording {
                revision: &revision,
                info: &info,
                duration_s: dur,
                low_band_warning: low_band.as_deref(),
                measurements: measurements.as_ref(),
            };
            let attempts = decoy_shifts(centre, dates, tol).into_iter().map(|shift| {
                let d = decoy_args(a, centre, tol, shift, &run_dir);
                let result = locate_with_clock(&d, &Log::new(true), now, true, Some(&recording), &mut None)
                    .map(|o| o.trace_evidence.map(|score| ClockEvidence {
                        score, before_refinement: o.trace_evidence_before_refinement,
                    }));
                match &result {
                    Ok(score) => log.say(&format!(
                        "decoy clock {:+.0} h: top evidence {}",
                        shift / 3600.0,
                        score.map_or_else(|| "none".to_string(), |e| format!("{:.2} nats", e.score))
                    )),
                    Err(e) => log.say(&format!("decoy clock {:+.0} h skipped: {e}", shift / 3600.0)),
                }
                (shift, result)
            });
            let gate = judge_decoy_attempts(evidence, attempts);
            timings.insert("decoy_clocks_s".into(), json!(t.elapsed().as_secs_f64()));
            log.say(&format!("decoy clocks: {}", gate.1));
            assessment.apply_decoys(gate);
        }
        if metadata_needs_fallback(meta_window, assessment.confidence) {
            // Say so before the wider dates are fetched: that fetch can take long, or fail
            // (an offline cache without those days), and the log must show why they were asked for.
            log.say(&format!(
                "creation_time window gave {} confidence; widening to the full date window if it adds recording start times",
                assessment.confidence
            ));
            let mut fallback_warnings = Vec::new();
            let fallback =
                published_start_window(a, fetch_box, full_window, dur, now(), &mut fallback_warnings)?;
            if assessment.retries_metadata(meta_window, archive.clock, fallback.clock) {
                let why = format!(
                    "creation_time window gave {} confidence{}; the full date window was searched. A curve match in the metadata window does not judge the wider search",
                    assessment.confidence,
                    assessment
                        .decoy_gate
                        .as_ref()
                        .map_or_else(String::new, |(_, why)| {
                            format!(" after the decoy-clock check ({why})")
                        }),
                );
                log.say(&why);
                warnings.push(why);
                warnings.extend(fallback_warnings);
                meta_window = false;
                metadata_fallback = true;
                archive = fallback;
                checked_box = fetch_box;
                weather_rx =
                    start_weather(a, region.bbox, &archive, dur, &curve_params, &base_events);
                log.say(&describe_window(&archive, false, true));
                continue;
            }
            let why = format!(
                "creation_time window gave {} confidence; the available full date window adds no recording start times, so the existing checks and grade were kept",
                assessment.confidence
            );
            log.say(&why);
            warnings.push(why);
        }
        // Finish every ordinary clock attempt before expanding its acoustic
        // evidence. A recovered sibling gets its own comparison before any
        // remaining survey is opened. Decoys borrow the final observations.
        if !decoy
            && a.max_events >= 2
            && res.candidates.is_empty()
            && res.funnel.truncated.is_empty()
            && trace_errors == 0
            && assessment.call != CurveCall::Adopts
            && !verdict.as_ref().is_some_and(|v| v.stands && curve_clock == archive.clock)
            && let Some(probe) = probe.as_ref()
        {
            for (phase, surveys) in [false, true].into_iter().enumerate() {
                if deferred_attempted[phase] {
                    continue;
                }
                // An unavailable earlier phase is finished too: newly detected
                // siblings are measured by their own survey stage, not retried later.
                deferred_attempted[phase] = true;
                let available = if surveys {
                    deferred_surveys_available(&measurements)
                } else {
                    deferred_siblings_available(&measurements)
                };
                if !available {
                    continue;
                }
                let old_weather_span = archive.measured_weather_span(
                    region.bbox, dur, a.curve_match.then_some(&curve_params), &base_events,
                );
                let old_events = events.len();
                let old_detections = measurements.detections.len();
                let old_warnings = measurements.warnings.len();
                let old_detect_s = measurements.detect_s;
                let old_measure_s = measurements.measure_s;
                let phase_name = if surveys { "remaining short-window survey" } else { "detected-sibling" };
                log.say(&format!(
                    "the complete trace search found no pair; starting {phase_name} recovery on the selected audio source"
                ));
                let started = Instant::now();
                let pcm = audio::decode_probed(
                    probe,
                    a.analysis_window.offset_s,
                    a.analysis_window.duration_s,
                    a.sr,
                    audio::AudioSelection {
                        stream: info.audio_stream,
                        channel: info.audio_channel,
                    },
                );
                let elapsed = timings["decode_s"].as_f64().unwrap_or(0.0)
                    + started.elapsed().as_secs_f64();
                timings.insert("decode_s".into(), json!(elapsed));
                verify_source()?;
                let recovered = (|| -> Result<usize, String> {
                    let pcm = pcm?;
                    if pcm.len() != (dur * a.sr as f64).round() as usize {
                        return Err("the selected audio timeline changed on the recovery decode".into());
                    }
                    let survey_path = run_dir.join("survey.png");
                    let newly_eligible = if surveys {
                        measure_deferred_surveys(
                            &pcm, a.sr, measurements.to_mut(), log,
                            extras.then_some(survey_path.as_path()),
                        )?
                    } else {
                        measure_deferred_siblings(
                            &pcm, a.sr, measurements.to_mut(), log,
                            extras.then_some(survey_path.as_path()),
                        )?
                    };
                    if newly_eligible > 0 && a.curve_match {
                        // A previous empty trace has no curve checkpoint for its
                        // recovered answer. Rebuild the released image to check it.
                        image_skipped_for_window =
                            curve_match_skip_reason(&curve_params, region.bbox, archive.clock).is_some();
                        if !image_skipped_for_window {
                            let started = Instant::now();
                            curve_image = match curvematch::build_image(&pcm, a.sr, &curve_params) {
                                Ok(image) => Some(image),
                                Err(error) => {
                                    warnings.push(format!("curve match after measurement recovery skipped: {error}"));
                                    None
                                }
                            };
                            curve_match_s += started.elapsed().as_secs_f64();
                            curve = None;
                            curve_check = None;
                        }
                    }
                    Ok(newly_eligible)
                })();
                events = &measurements.events;
                added = &measurements.added;
                warnings.extend(measurements.warnings[old_warnings..].iter().cloned());
                for (key, extra) in [
                    ("detect_s", measurements.detect_s - old_detect_s),
                    ("measure_s", measurements.measure_s - old_measure_s),
                ] {
                    let elapsed = timings[key].as_f64().unwrap_or(0.0) + extra;
                    timings.insert(key.into(), json!(elapsed));
                }
                if measurements.detections.len() > old_detections {
                    write_json(&run_dir.join("detections.json"), &measurements.detections)?;
                    heard = measurements.detections.iter().map(|d| d.t0r).collect();
                }
                if events.len() > old_events {
                    write_measured_events(&run_dir, events, c, extras)?;
                }
                match recovered {
                    Ok(newly_eligible) if newly_eligible > 0 => {
                        base_events = search::independent_measured_events(events, MAX_WIND_GATE_ALLOWANCE_MPS);
                        excluded_by_event_limit = base_events.iter().skip(max_measured)
                            .map(|e| e.id.clone()).collect();
                        if base_events.len() > max_measured {
                            warnings.push(format!(
                                "measurement recovery produced {} independent aircraft events after regrouping; the {max_measured} strongest were searched and {} omitted by the event limit",
                                base_events.len(), base_events.len() - max_measured,
                            ));
                            base_events.truncate(max_measured);
                        }
                        warnings.extend(res.warnings.iter().cloned());
                        let new_weather_span = archive.measured_weather_span(
                            region.bbox, dur, a.curve_match.then_some(&curve_params), &base_events,
                        );
                        if new_weather_span.0 < old_weather_span.0 || new_weather_span.1 > old_weather_span.1 {
                            weather_rx = start_weather(a, region.bbox, &archive, dur, &curve_params, &base_events);
                        } else {
                            retained_weather = Some((fdop_data::Weather {
                                atmo: Arc::clone(&atmo), warnings: Vec::new(), winds_aloft: has_wind,
                            }, if fetch_s.is_finite() { 0.0 } else { fetch_s }));
                        }
                        // Recompute spatial and emission-time support before the
                        // new comparison; its exact clock retrieves cumulative work.
                        continue 'attempt;
                    }
                    Ok(_) => {}
                    Err(error) => {
                        warnings.push(format!(
                            "deferred {phase_name} recovery failed: {error}; retaining the completed search and its original observations",
                        ));
                        break;
                    }
                }
            }
        }
        break (tracks, atmo, has_wind, sevs, res, assessment);
    };
    verify_source()?;
    drop(curve_image);
    let curve_verdict = curve.as_ref().and_then(curvematch::verdict);
    let (s_lo, s_hi) = archive.clock;
    let window_note = if audio_refusal {
        format!("no flight comparison attempted for recording starts {} through {}",
            iso_utc(s_lo), iso_utc(s_hi))
    } else {
        describe_window(&archive, meta_window, metadata_fallback)
    };
    let mid = 0.5 * (s_lo + s_hi) + 0.5 * dur;
    let (clat, clon) = region.center;
    let m1 = atmo.medium(clat, clon, mid, 10.0, 1500.0);
    let m5 = atmo.medium(clat, clon, mid, 10.0, 5000.0);
    log.say(&format!(
        "atmosphere: {}; mid-window at region centre: c(0-1.5 km) {:.1} m/s, c(0-5 km) {:.1} m/s, wind(0-5 km) {:.1} m/s",
        atmo.describe(), m1.c, m5.c, m5.wind_e.hypot(m5.wind_n)
    ));
    let atmo_text = format!(
        "{}. At the region centre mid-window: path-mean sound speed {:.1} m/s (0-1.5 km), {:.1} m/s (0-5 km); mean wind (0-5 km) {:.1} m/s from {:.0} deg.{}",
        atmo.describe(),
        m1.c,
        m5.c,
        m5.wind_e.hypot(m5.wind_n),
        (m5.wind_e.atan2(m5.wind_n).to_degrees() + 180.0).rem_euclid(360.0),
        if has_wind {
            ""
        } else {
            " No wind data: speed gates are widened by 10 m/s."
        }
    );
    timings.insert("weather_wait_s".into(), json!(weather_wait_s));
    timings.insert("weather_fetch_s".into(), json!(weather_fetch_s));
    timings.insert("adsb_s".into(), json!(adsb_s));
    timings.insert("tracks_terrain_s".into(), json!(tracks_terrain_s));
    timings.insert("search_s".into(), json!(search_s));
    timings.insert("curve_match_s".into(), json!(curve_match_s));
    warnings.extend(res.warnings.iter().cloned());
    // the curve match ran and had decoy clocks enough to judge, whether or not it found a place
    // Its narrow clock test says nothing about a trace answer found only after widening.
    let curve_judged = curve
        .as_ref()
        .is_some_and(|r| r.catalogue_parse_errors == 0
            && curve_judges_window(curve_clock, (s_lo, s_hi), r.decoys.len()));
    let curve_source = if a.start.is_some() {
        ClockSource::Start
    } else if curve_from_metadata {
        ClockSource::CreationTime
    } else {
        ClockSource::Dates
    };
    if let Some(r) = &curve
        && let Some(w) = too_few_decoys_warning(
            &curve_params,
            curve_clock,
            r.decoys.len(),
            curve_source,
            dur,
        )
    {
        warnings.push(w);
    }
    if let Some(r) = &curve
        && let Err(e) = write_json(&run_dir.join("curvematch.json"), r)
    {
        // the curve match is optional: losing its record must not lose the answer
        warnings.push(format!("curvematch.json not written: {e}"));
    }
    if let Some(v) = &curve_verdict {
        log.say(&format!(
            "curve match {}: {}",
            if v.stands { "stands" } else { "does not stand" },
            v.why
        ));
    }
    // A cached child supplies only its own footprint inside a missing requested tile.
    // Distinguish finer recovery, parent resolution loss and actual zero-height fallbacks.
    for (dem, stage) in [(&coarse, "coarse"), (&fine, "fine")] {
        let recovered = dem.recovered_tiles();
        if recovered > 0 {
            warnings.push(format!(
                "terrain: {recovered} {stage} (z{}) tiles used lower-resolution cached parent elevations down to z{} because the requested tiles could not be loaded",
                dem.zoom(),
                dem.lowest_used_zoom(),
            ));
        }
        let finer = dem.recovered_finer_tiles();
        if finer > 0 {
            warnings.push(format!(
                "terrain: {finer} cached higher-resolution tiles supplied queried {stage} (z{}) positions because the requested tiles and cached parents could not be loaded",
                dem.zoom(),
            ));
        }
    }
    let (lost_coarse, lost_fine) = (coarse.failures(), fine.failures());
    if lost_coarse + lost_fine > 0 {
        warnings.push(format!(
            "terrain: queried positions in {lost_coarse} coarse (z10) and {lost_fine} fine (z13) tiles had no usable requested, cached parent or cached finer terrain{}; ground elevation at those positions was taken as 0 m",
            if a.offline {
                " (--offline)"
            } else {
                ""
            }
        ));
    }
    write_json(&run_dir.join("search.json"), &res.dump())?;
    // ---- answer -------------------------------------------------------------------------
    let t = Instant::now();
    let net = if a.offline {
        None
    } else {
        fdop_http::Net::new().ok()
    };
    let gaz = fdop_geo::gazetteer::Gazetteer::new(a.cache.clone(), !a.offline);
    let mut report = ReportInput {
        tool: "fdop".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        created_utc: iso_utc(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0),
        ),
        input_file: a.media.display().to_string(),
        dates: a.dates.clone(),
        region: region.label.clone(),
        ..Default::default()
    };
    report.events = events
        .iter()
        .map(|e| {
            let f = e.fit.as_ref();
            EventRow {
                id: e.id.clone(),
                t_rec: e.t_rec(),
                f0: f.map_or(e.detection.f0, |f| f.best.f0),
                v: f.map_or(e.detection.v, |f| f.best.v),
                d: f.map_or(e.detection.d, |f| f.best.d),
                rmse: f.map_or(f64::NAN, |f| f.best.rmse),
                quality: if e.quality.ok {
                    format!("ok (q {:.0})", e.quality.score)
                } else {
                    e.quality.reasons.join("; ")
                },
                matched: res
                    .candidates
                    .first()
                    .and_then(|c| c.events.iter().find(|m| m.event == e.id))
                    .map(|m| {
                        format!(
                            "{} {} ({}, chi {:.2}, {:.1} nats)",
                            if m.reg.is_empty() { &m.icao } else { &m.reg },
                            m.typ,
                            m.role,
                            m.chi,
                            m.nats
                        )
                    })
                    .unwrap_or_else(|| {
                        if sevs.iter().any(|s| s.id == e.id) {
                            String::new()
                        } else if excluded_by_event_limit.contains(&e.id) {
                            format!("not searched ({max_measured}-event limit)")
                        } else {
                            "not searched (not an independent aircraft event)".into()
                        }
                    }),
                figure: f.filter(|_| extras).map(|_| format!("{}.png", e.id)),
            }
        })
        .collect();
    let mut found = !res.candidates.is_empty();
    let mut curve_used = CurveCall::Silent;
    let mut discarded_trace = None;
    let draw_map = |report: &mut ReportInput,
                    warnings: &mut Vec<String>,
                    headline: String,
                    (lat, lon, radius): (f64, f64, f64),
                    markers: Vec<(f64, f64)>| {
        if !extras {
            return;
        }
        let mopts = fdop_geo::staticmap::StaticMapOptions {
            cache_dir: a.cache.clone(),
            // A copied map must carry the final grade even when a long place name is clipped.
            headline: Some(format!("{} confidence - {headline}", report.answer.confidence)),
            radius_status: report.answer.radius_status,
            markers,
            ..Default::default()
        };
        match fdop_geo::staticmap::static_map(net.as_ref(), lat, lon, radius, &run_dir, &mopts) {
            Ok(m) => {
                report.figures.push((
                    format!("Map: {}", report.answer.radius_status.label(radius)),
                    "map.png".into(),
                ));
                if m.offline {
                    warnings
                        .push("map basemap tiles unavailable; map shows the circle only".into());
                }
            }
            Err(e) => warnings.push(format!("map: {e}")),
        }
    };
    if found {
        let top = &res.candidates[0];
        let trace_clock = trace_answer_at(&res).expect("a trace candidate is present").2;
        let (lat, lon, radius) = (assessment.lat, assessment.lon, assessment.radius);
        let (basis, radius_unresolved) = (
            assessment.radius_basis.clone(),
            assessment.radius_status != RadiusStatus::Estimated,
        );
        let margin_nats = res.margin.get("margin_nats").and_then(|v| v.as_f64());
        let alt_km = res.margin.get("next_distinct_km").and_then(|v| v.as_f64());
        let (lock_ok, n_core) = (assessment.lock_ok, assessment.n_core);
        let gates = vec![
            (
                "core matches".to_string(),
                n_core >= 2,
                format!(
                    "{n_core} of {} matches locate the observer ({}): {}",
                    top.n_explained,
                    search::core_match_rule(),
                    top.events
                        .iter()
                        .map(|m| format!(
                            "{} chi {:.2} trace {:.1} nats ({})",
                            m.event, m.chi, m.trace_nats, m.core_basis.label()
                        ))
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
            ),
            (
                "clock lock".to_string(),
                lock_ok,
                top.events
                    .iter()
                    .map(|m| match m.dt_free.filter(|dt| dt.is_finite()) {
                        Some(dt) => format!("{} dt_free {dt:+.1}s", m.event),
                        None => format!("{} independent clock unavailable", m.event),
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            (
                "margin".to_string(),
                res.margin_passes(6.0),
                match margin_nats {
                    Some(m) => {
                        let flights = res
                            .margin
                            .get("next_distinct_flights")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str())
                                    .collect::<Vec<_>>()
                                    .join(" + ")
                            })
                            .unwrap_or_default();
                        let rival = match alt_km {
                            Some(k) => format!(" ({flights}, {k:.1} km away)"),
                            None if !flights.is_empty() => format!(" ({flights})"),
                            None => String::new(),
                        };
                        let qualifier = if res.funnel.truncated.is_empty() {
                            String::new()
                        } else {
                            format!(
                                "; provisional, comparison truncated ({})",
                                res.funnel.truncated.join("; ")
                            )
                        };
                        let compared = |key: &str, otherwise: f64| {
                            res.margin
                                .get(key)
                                .and_then(|v| v.as_f64())
                                .unwrap_or(otherwise)
                        };
                        let basis = match res.margin.get("margin_basis").and_then(|v| v.as_str()) {
                            Some("fine_grid") => {
                                "; both at their fine-grid cells, because one could not be refined"
                            }
                            _ => "",
                        };
                        format!(
                            "evidence {:.2} nats vs {:.2} for the best evaluated different explanation{rival}: {m:.2} nats{basis}{qualifier}",
                            compared("margin_top_score", top.score),
                            compared("margin_rival_score", top.score - m),
                        )
                    }
                    None if !res.margin_passes(6.0) => format!(
                        "evidence {:.1} nats; no verified margin: {}",
                        top.score,
                        if res.funnel.truncated.is_empty() {
                            "margin data unavailable".to_string()
                        } else {
                            format!("comparison truncated ({})", res.funnel.truncated.join("; "))
                        }
                    ),
                    None => format!(
                        "evidence {:.1} nats; no distinct alternative survived",
                        top.score
                    ),
                },
            ),
            (
                "no unheard close pass".to_string(),
                top.unheard_close_passes.is_empty(),
                if top.unheard_close_passes.is_empty() {
                    "every much-closer tonal pass left a detection".into()
                } else {
                    top.unheard_close_passes.join("; ")
                },
            ),
            (
                "radius".to_string(),
                radius <= 1000.0 && !radius_unresolved,
                format!(
                    "Trace search: {}. A high trace grade requires a resolved radius of at most 1000 m.",
                    assessment.radius_status.label(radius)
                ),
            ),
        ];
        // The curve match is a second reading of the recording. Corroboration requires actual
        // curve support at the trace observer and clock, as well as nearby best places.
        let trace_confidence = assessment.trace_confidence;
        let call = assessment.call;
        curve_used = call;
        let on_trace = call != CurveCall::Adopts;
        let standing = curve_verdict
            .as_ref()
            .filter(|v| v.stands && curve_clock == archive.clock);
        let mut gates = gates;
        if let Some(reason) = &assessment.archive_gate {
            gates.push(("ADS-B archive completeness".into(), false, reason.clone()));
        }
        if let Some(v) = standing.filter(|_| on_trace) {
            let apart = fdop_types::geo::haversine_m(lat, lon, v.lat, v.lon);
            gates.push((
                "curve match".to_string(),
                call != CurveCall::Conflicts,
                if call == CurveCall::Conflicts {
                    format!(
                        "the standing curve match is {:.1} km away and does not corroborate one place and recording clock: {}; {}",
                        apart / 1000.0,
                        assessment.curve_support.as_ref().map_or("no common-point score", |s| s.1.as_str()),
                        v.why
                    )
                } else if matches!(call, CurveCall::Agrees | CurveCall::Confirms) {
                    format!(
                        "{}; {}",
                        v.why,
                        assessment.curve_support.as_ref().map_or("no common-point score", |s| s.1.as_str()),
                    )
                } else {
                    v.why.clone()
                },
            ));
        }
        if call == CurveCall::Unsupported {
            gates.push((
                "curve match".to_string(),
                false,
                format!(
                    "a medium answer needs the curve match to stand where it ran, and it does not: {}",
                    curve_verdict
                        .as_ref()
                        .map_or_else(|| "it found no place".to_string(), |v| v.why.clone())
                ),
            ));
        }
        let core_ids: Vec<&str> = top
            .events
            .iter()
            .filter(|m| m.core)
            .map(|m| m.event.as_str())
            .collect();
        if assessment.unchecked {
            let on: Vec<&str> = core_ids
                .iter()
                .copied()
                .filter(|id| added.contains(*id))
                .collect();
            gates.push((
                "measurement line".to_string(),
                false,
                format!(
                    "a medium answer rests on {}, measured past the old line or found only on the contrast image, and no curve match ran with enough decoy clocks to check it",
                    on.join(", ")
                ),
            ));
        }
        if let Some((passes, why)) = &assessment.decoy_gate {
            gates.push(("decoy clocks".to_string(), *passes, why.clone()));
        }
        let confidence = assessment.confidence;
        let (answer, matched_count) = if let (CurveCall::Adopts, Some(v), Some(r)) =
            (call, standing, curve.as_ref())
        {
            discarded_trace = Some(json!({
                "lat": lat, "lon": lon, "recording_start_utc": iso_utc(trace_clock - a.analysis_window.offset_s),
                "confidence": trace_confidence, "gates": gates,
            }));
            let trace_note = format!(
                "the trace search graded its own candidate {trace_confidence} {:.1} km away",
                fdop_types::geo::haversine_m(lat, lon, v.lat, v.lon) / 1000.0
            );
            (
                curve_only_answer(v, confidence, &curve_flights(r), &trace_note, a.analysis_window.offset_s),
                v.n_heard,
            )
        } else {
            let (radius, basis, radius_status) = if let (CurveCall::Confirms, Some(v)) = (call, standing)
            {
                // The curve radius is measured from the curve's own best place. Kept at the trace
                // answer, the circle must still reach every place the curve could not rule out.
                let apart = fdop_types::geo::haversine_m(lat, lon, v.lat, v.lon);
                let r = confirmed_radius(radius, (lat, lon), v);
                (
                    r,
                    format!(
                        "trace answer confirmed by the curve match {apart:.0} m away; radius {r:.0} m covers every place within {:.0} nats of the curve match's best ({:.0} m from it). Trace radius basis: {basis}",
                        curvematch::TIED_NATS,
                        v.radius_m
                    ),
                    if radius_unresolved {
                        RadiusStatus::Unresolved
                    } else {
                        RadiusStatus::Estimated
                    },
                )
            } else {
                (radius, basis, assessment.radius_status)
            };
            let verdict = verdict_text(
                confidence,
                &gates,
                &format!(
                    "{} flyovers matched to {} at one location and one recording clock (start {})",
                    top.n_explained,
                    top.events
                        .iter()
                        .map(|m| format!(
                            "{} {}",
                            if m.reg.is_empty() { &m.icao } else { &m.reg },
                            m.typ
                        ))
                        .collect::<Vec<_>>()
                        .join(", "),
                    iso_utc(trace_clock - a.analysis_window.offset_s)
                ),
            );
            (
                Answer {
                    lat,
                    lon,
                    radius_m: radius,
                    radius_basis: basis,
                    radius_status,
                    confidence: confidence.into(),
                    verdict,
                    gates,
                },
                top.n_explained,
            )
        };
        let (lat, lon, radius) = (answer.lat, answer.lon, answer.radius_m);
        log.say(&format!(
            "winner {lat:.6},{lon:.6} {}, {matched_count} events, confidence {confidence}",
            answer.radius_status.label(radius)
        ));
        report.answer = answer;
        let place =
            fdop_geo::geocode::describe_location(net.as_ref().filter(|_| extras), &gaz, lat, lon);
        log.say(&format!("place: {}", place.headline));
        if let Some(w) =
            region.outside_states_warning(place.state_abbr.as_deref(), place.source == "census-api")
        {
            warnings.push(w);
        }
        if !on_trace {
            // the events and candidates below are the trace search's, not this answer's
            for e in &mut report.events {
                e.matched.clear();
            }
            warnings.push("The answer comes from the curve match. The candidates table lists what the trace search found on its own, and none of it supports this answer.".into());
        }
        report.place = Some(place.clone());
        report.candidates = res
            .candidates
            .iter()
            .take(25)
            .enumerate()
            .map(|(k, cnd)| CandidateRow {
                rank: k + 1,
                lat: cnd.lat,
                lon: cnd.lon,
                km_from_top: fdop_types::geo::haversine_m(cnd.lat, cnd.lon, top.lat, top.lon)
                    / 1000.0,
                evidence_nats: cnd.score,
                n_explained: cnd.n_explained,
                unheard: cnd.unheard_close_passes.len(),
                recording_start_utc: iso_utc(cnd.t_start_utc - a.analysis_window.offset_s),
                matches: cnd
                    .events
                    .iter()
                    .map(|m| MatchRow {
                        event: m.event.clone(),
                        role: m.role.clone(),
                        flight: m.flight.clone(),
                        reg: m.reg.clone(),
                        typ: m.typ.clone(),
                        chi: m.chi,
                        nats: m.nats,
                        core_basis: m.core_basis,
                        d_m: m.d,
                        speed_mps: m.speed,
                        alt_m: m.alt_m,
                        dt_free_s: m.dt_free,
                        cpa_heard_utc: iso_utc(m.t_cpa_heard_utc),
                        c_path: m.c_path,
                        wind_along: m.wind_along,
                        f0: m.f0,
                        f0_after: m.f0_change.map(|c| c.1),
                    })
                    .collect(),
            })
            .collect();
        if let (true, Some(r)) = (on_trace, &res.refine) {
            report.heatmap = Some(Heatmap {
                lats: r.lats.clone(),
                lons: r.lons.clone(),
                scores: r
                    .dchi2
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|v| {
                                if v.is_finite() {
                                    -v.min(60.0)
                                } else {
                                    f64::NAN
                                }
                            })
                            .collect()
                    })
                    .collect(),
            });
        }
        // map
        draw_map(
            &mut report,
            &mut warnings,
            place.headline.clone(),
            (lat, lon, radius),
            if on_trace {
                res.candidates.iter().skip(1).take(5).map(|c| (c.lat, c.lon)).collect()
            } else {
                Vec::new()
            },
        );
        // event figures with the winning flights' predicted curves
        let drawn: &[search::EventMatch] = if on_trace && extras { &top.events } else { &[] };
        for m in drawn {
            if let Some(e) = events.iter().find(|e| e.id == m.event)
                && let Some(tm) = tracks.iter().find(|t| t.key == m.flight)
                && let Some(sp) = &e.spec
            {
                let z = fine.elev_m(lat, lon);
                let xo = fdop_types::geo::geodetic_to_ecef(lat, lon, z + fdop_types::MIC_HEIGHT_M);
                let t_cpa_e = m.cpa_emission_utc();
                let (_, _, h) = fdop_types::geo::ecef_to_geodetic(tm.pos_at(t_cpa_e));
                let enu_o = fdop_types::geo::Enu::new(lat, lon, z + fdop_types::MIC_HEIGHT_M);
                let prop = track::Prop::from_medium(
                    &atmo.medium(lat, lon, t_cpa_e, z + fdop_types::MIC_HEIGHT_M, h),
                    &enu_o,
                );
                let mut pts = Vec::new();
                let mut warm = None;
                for &tr in sp.t.iter().step_by(4) {
                    let tu = trace_clock + tr;
                    if let Some((te, _, ratio)) = tm.solve_emission_p(tu, xo, &prop, warm) {
                        warm = Some(te);
                        let f0 = match m.f0_change {
                            Some((t_brk, f_after)) if tr >= t_brk => f_after,
                            _ => m.f0,
                        };
                        pts.push((tr, f0 * ratio));
                    } else {
                        warm = None;
                    }
                }
                let ac = format!(
                    "{} {}",
                    if m.reg.is_empty() { &m.icao } else { &m.reg },
                    m.typ
                );
                let _ = event_png(
                    e,
                    c,
                    &run_dir.join(format!("{}_match.png", e.id)),
                    Some((pts, [255, 60, 200])),
                    &format!("{ac} ADS-B prediction"),
                );
                report.figures.push((format!("{}: trace (white), straight-line fit (cyan), ADS-B prediction for {ac} ({}, {}) at the answer (magenta)", e.id, m.flight, m.role), format!("{}_match.png", e.id)));
            }
        }
    } else if let (CurveCall::Adopts, Some(v), Some(r)) =
        (assessment.call, curve_verdict.as_ref(), curve.as_ref())
    {
        found = true;
        curve_used = CurveCall::Adopts;
        log.say(&format!(
            "winner {:.6},{:.6} {} from the curve match alone, confidence {}",
            v.lat,
            v.lon,
            RadiusStatus::Estimated.label(v.radius_m),
            assessment.confidence
        ));
        let place = fdop_geo::geocode::describe_location(
            net.as_ref().filter(|_| extras),
            &gaz,
            v.lat,
            v.lon,
        );
        log.say(&format!("place: {}", place.headline));
        if let Some(w) =
            region.outside_states_warning(place.state_abbr.as_deref(), place.source == "census-api")
        {
            warnings.push(w);
        }
        report.answer = curve_only_answer(
            v,
            assessment.confidence,
            &curve_flights(r),
            &format!("the trace search found no candidate ({} usable flyover events)", sevs.len()),
            a.analysis_window.offset_s,
        );
        report.place = Some(place.clone());
        draw_map(
            &mut report,
            &mut warnings,
            place.headline.clone(),
            (v.lat, v.lon, v.radius_m),
            vec![],
        );
    } else {
        report.answer = Answer {
            lat: f64::NAN,
            lon: f64::NAN,
            radius_m: f64::NAN,
            radius_status: RadiusStatus::Unavailable,
            radius_basis: "no candidate".into(),
            confidence: "none".into(),
            verdict: format!(
                "no location found: {} usable flyover events; {}",
                sevs.len(),
                if a.max_events < 2 {
                    "the trace pair search was disabled by --max-events below 2 and the curve match supplied no location"
                } else if sevs.len() < 2 {
                    "need at least two clear tonal aircraft flyovers"
                } else if !res.funnel.truncated.is_empty() {
                    "the trace comparison stopped at a search budget; a matching flight pair may remain unchecked (see funnel.truncated)"
                } else {
                    "the configured search found no ADS-B flight pair explaining two events at one place and clock (check dates/region or archive coverage)"
                }
            ),
            gates: vec![],
        };
        log.say(&report.answer.verdict);
    }
    if curve_used == CurveCall::Adopts && let Some(reason) = &assessment.archive_gate {
        report.answer.gates.push(("ADS-B archive completeness".into(), false, reason.clone()));
    }
    if extras {
        report.figures.insert(
            0,
            (
                "Survey spectrogram (log frequency): detections (blue), measured traces (white)"
                    .into(),
                "survey.png".into(),
            ),
        );
        for e in events {
            if e.fit.is_some() {
                report.figures.push((
                    format!("{} spectrogram, trace and fit", e.id),
                    format!("{}.png", e.id),
                ));
            }
        }
    }
    report.funnel = serde_json::to_value(&res.funnel).unwrap_or_default();
    if let Some(h) = report.funnel.get_mut("hypotheses") {
        // None = the event's cloud was over budget: it can only confirm, not drive the join
        *h = json!(
            res.funnel
                .hypotheses
                .iter()
                .map(|(e, n)| (
                    e.clone(),
                    n.map_or_else(|| json!("confirmer only"), |v| json!(v))
                ))
                .collect::<Vec<_>>()
        );
    }
    report.calibration = res
        .nulls
        .iter()
        .map(|n| CalibRow {
            event: n.event.clone(),
            hypotheses: n.cloud,
            gate_nats: n.gate_nats,
            chi_null_p05: n.chi_null_p05,
            chi_null_median: n.chi_null_median,
            n_null: n.n_null,
        })
        .collect();
    report.atmosphere = atmo_text;
    report.margin = res.margin.clone();
    warnings.push("Use only on recordings you made or have permission to analyse; the answer is a cluster centre and radius, not an address.".into());
    report.warnings = warnings;
    timings.insert("answer_s".into(), json!(t.elapsed().as_secs_f64()));
    timings.insert("total_s".into(), json!(t_all.elapsed().as_secs_f64()));
    report.timings = serde_json::Value::Object(timings);
    report.extra = json!({
        "window": window_note,
        "media": {"duration_s": info.duration_s, "decoded_duration_s": dur, "codec": info.audio_codec, "sample_rate": info.sample_rate, "creation_time": info.creation_time, "audio_stream": info.audio_stream, "audio_channel": info.audio_channel},
        "region_bbox": region.bbox.as_array(),
        "include_jets": a.include_jets,
        "atmosphere": {"source": atmo.describe(), "c_0_1500m": m1.c, "c_0_5000m": m5.c, "wind_0_5000m": [m5.wind_e, m5.wind_n]},
        "search_events": sevs,
        "audio_analysis_reused": recording.is_some(),
        "curve_match": curve_verdict.as_ref().map(|v| json!({
            "call": format!("{curve_used:?}"),
            "clock_window": [curve_clock.0, curve_clock.1],
            "judged_search_window": curve_judged,
            "verdict": v,
            "flights": curve.as_ref().map(curve_flights),
        })),
        "log": log.lines(),
    });
    if !audio_refusal {
        report.extra["archive_clock_coverage"] = json!({
            "requested_start_unix_s": [archive.clock.0, archive.omitted_starts.map_or(archive.clock.1, |(_, end)| end)],
            "searched_start_unix_s": archive.clock,
            "complete": archive.omitted_starts.is_none(),
            "pending_utc_days": &archive.pending,
        });
    }
    if a.analysis_window.is_partial() {
        report.extra["analysis_window"] = a.analysis_window.summary(dur);
    }
    if audio_refusal {
        report.extra["flight_search_skipped"] = json!("insufficient independent flyovers and no eligible curve search");
    }
    if let Some(diagnostic) = discarded_trace {
        report.extra["discarded_trace"] = diagnostic;
    }
    if a.auto_channel || a.auto_audio {
        let selection_key = if a.auto_audio {
            "audio_source_selection"
        } else {
            "audio_channel_selection"
        };
        report.extra[selection_key] = json!({
            "trials": source_trials,
            "analysis_reused": recording.is_some(),
        });
    }
    publish_report(&run_dir, &report, verify_source)?;
    log.say(&format!("report: {}", run_dir.join("report.html").display()));
    Ok(LocateOutcome {
        run_dir,
        report,
        found,
        trace_evidence: assessment.evidence.map(|e| e.score),
        trace_evidence_before_refinement: assessment.evidence.and_then(|e| e.before_refinement),
    })
}

/// Publish the machine-readable answer only after all mandatory report formats exist.
fn publish_report(
    run_dir: &Path,
    report: &ReportInput,
    verify_source: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    verify_source()?;
    let staged = tempfile::tempdir_in(run_dir).map_err(|e| format!("staging reports: {e}"))?;
    std::fs::write(
        staged.path().join("report.md"),
        fdop_geo::report::render_markdown(report),
    )
    .map_err(|e| format!("report.md: {e}"))?;
    fdop_geo::report::write_candidates_csv(report, &staged.path().join("candidates.csv"))
        .map_err(|e| format!("candidates.csv: {e}"))?;
    fdop_geo::report::render_html(report, staged.path()).map_err(|e| format!("report.html: {e}"))?;
    let partial = run_dir.join("result.json.partial");
    write_json(&partial, report)?;
    // Keep final report names unpublished if the recording changed during rendering.
    verify_source()?;
    let formats = ["report.md", "candidates.csv", "report.html"];
    for name in formats {
        std::fs::rename(staged.path().join(name), run_dir.join(name))
            .map_err(|e| format!("{name}: {e}"))?;
    }
    if let Err(error) = verify_source() {
        for name in formats {
            std::fs::rename(run_dir.join(name), staged.path().join(name))
                .map_err(|e| format!("{error}; cannot withdraw {name}: {e}"))?;
        }
        return Err(error);
    }
    std::fs::rename(partial, run_dir.join("result.json")).map_err(|e| format!("result.json: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast_edge_recording((f0, v, d, t0r): (f64, f64, f64, f64), amplitude: f64) -> Vec<f32> {
        fast_recording(30, (f0, v, d, t0r), amplitude)
    }

    fn fast_recording(
        duration_s: usize,
        (f0, v, d, t0r): (f64, f64, f64, f64),
        amplitude: f64,
    ) -> Vec<f32> {
        let (sr, c) = (4000.0, 343.0);
        let t0e = t0r - d / c;
        let mut seed = 4242u64;
        (0..duration_s * 4000)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let t = i as f64 / sr;
                let tau = physics::retarded_tau(t, t0e, v, d, c);
                let range = physics::cv_radial(tau, v, d).0;
                let source = amplitude * d / range * (std::f64::consts::TAU * f0 * tau).sin();
                let noise = 0.3 * (2.0 * seed as f64 / u64::MAX as f64 - 1.0);
                (source + noise + 0.03 * (std::f64::consts::TAU * 250.0 * t).sin()) as f32
            })
            .collect()
    }

    fn assert_measurement_bookkeeping(measured: &AudioMeasurements) {
        assert!(measured.detections.len() <= DetectParams::default().max_detections);
        assert!(
            search::independent_measured_events(&measured.events, 0.0).len()
                <= measure::MAX_MEASURED
        );
        for (id, detection) in measured.detections.iter().enumerate() {
            assert_eq!(detection.id, id);
            if let Some(parent) = detection.harmonic_of {
                assert!(parent < id);
                assert!(measured.detections[parent].harmonic_of.is_none());
            }
        }
        for (k, event) in measured.events.iter().enumerate() {
            assert_eq!(event.id, format!("e{}", k + 1));
            assert!(event.detection.id < measured.detections.len());
        }
        assert!(
            measured
                .added
                .iter()
                .all(|id| measured.events.iter().any(|event| &event.id == id))
        );
        assert!(measured.detect_s.is_finite() && measured.detect_s >= 0.0);
        assert!(measured.measure_s.is_finite() && measured.measure_s >= 0.0);
    }

    #[test]
    fn harmonic_sibling_recovery_supplies_a_missing_aircraft() {
        // The quieter pair needs its grouped sibling. In the loud control, another
        // ordinary seed already recovers that aircraft, so no additional work is needed.
        for (amplitude, original_count) in [(0.075, 1), (0.6, 2)] {
            let (sr, c, distance, t0r) = (4000.0, 343.0, 1492.4421390996094, 80.0);
            let mut seed = 1789u64;
            let x: Vec<f32> = (0..160 * 4000)
                .map(|i| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let t = i as f64 / sr;
                    let mut sample = 0.3 * (2.0 * seed as f64 / u64::MAX as f64 - 1.0);
                    for (f0, v) in [(200.0, 88.0), (400.0, 100.0)] {
                        let tau = physics::retarded_tau(t, t0r - distance / c, v, distance, c);
                        let range = physics::cv_radial(tau, v, distance).0;
                        sample +=
                            amplitude * distance / range * (std::f64::consts::TAU * f0 * tau).sin();
                    }
                    sample as f32
                })
                .collect();
            let dp = DetectParams::default();
            let mp = MeasureParams::default();
            let (ls, survey) = detect::survey(&x, 4000, &dp).unwrap();
            let detections = detect::detect(&ls, &dp);
            let original: Vec<_> = detections
                .iter()
                .filter(|d| d.harmonic_of.is_none() && d.score >= dp.thr_silence_db)
                .enumerate()
                .map(|(i, d)| {
                    measure::measure_family(
                        &x,
                        4000,
                        &survey,
                        d,
                        &detections,
                        &format!("e{}", i + 1),
                        &mp,
                    )
                })
                .collect();
            assert_eq!(
                search::independent_measured_events(&original, 0.0).len(),
                original_count
            );

            let mut measured = measure_recording(&x, 4000, &Log::new(true), None).unwrap();
            assert_eq!(
                search::independent_measured_events(&measured.events, 0.0).len(),
                2
            );
            assert_eq!(
                serde_json::to_value(&measured.detections).unwrap(),
                serde_json::to_value(&detections).unwrap(),
            );
            for old in &original {
                let kept = measured
                    .events
                    .iter()
                    .find(|m| m.detection.id == old.detection.id)
                    .unwrap();
                let mut expected = serde_json::to_value(old).unwrap();
                expected["id"] = serde_json::json!(kept.id);
                assert_eq!(expected, serde_json::to_value(kept).unwrap());
                assert_eq!(
                    old.spec.as_ref().unwrap().db,
                    kept.spec.as_ref().unwrap().db
                );
            }
            if original_count < 2 {
                let recovered = measured
                    .events
                    .iter()
                    .find(|m| m.detection.harmonic_of.is_some())
                    .unwrap();
                assert!(recovered.is_aircraft_like(), "{:?}", recovered.quality);
                assert!(measured.added.contains(&recovered.id));
            } else {
                assert_eq!(measured.events.len(), original.len());
            }
            assert_eq!(
                measured
                    .warnings
                    .iter()
                    .any(|w| w.contains("additional detected harmonic siblings")),
                original_count < 2,
            );
            assert_measurement_bookkeeping(&measured);

            let before = measured.events.len();
            let mut more = detections.clone();
            more.push(Detection {
                id: more.len(),
                ..detections
                    .iter()
                    .find(|d| d.harmonic_of.is_some())
                    .unwrap()
                    .clone()
            });
            assert!(
                !measure::unmeasured_family_siblings(
                    &more,
                    &measured.events,
                    dp.thr_silence_db,
                    &mp,
                )
                .is_empty()
            );
            let attempts = measure_missing_family_siblings(
                &x,
                4000,
                &survey,
                &more,
                &mut measured.events,
                dp.thr_silence_db,
                &mp,
            );
            assert!(
                attempts.is_empty(),
                "two independent aircraft need no sibling retry"
            );
            assert_eq!(measured.events.len(), before);
        }
    }

    #[test]
    fn short_window_recovery_adds_ordinary_speed_interior_pass_and_provenance() {
        let pass = (450.0, 88.0, 250.0, 60.13);
        let x = fast_recording(120, pass, 0.08);
        let log = Log::new(true);
        let measured = measure_recording(&x, 4000, &log, None).unwrap();
        let independent = search::independent_measured_events(&measured.events, 0.0);
        assert_eq!(independent.len(), 1, "{:?}", log.lines());
        let event = measured
            .events
            .iter()
            .find(|event| event.id == independent[0].id)
            .unwrap();
        let best = event.fit.as_ref().unwrap().best;
        assert!((best.f0 - pass.0).abs() < 0.3, "{best:?}");
        assert!((best.v - pass.1).abs() < 4.0, "{best:?}");
        assert!((best.d / pass.2 - 1.0).abs() < 0.08, "{best:?}");
        assert!((best.t0r - pass.3).abs() < 0.3, "{best:?}");
        let seed = &measured.detections[event.detection.id];
        assert!(seed.v <= detect::PRIMARY_MAX_SPEED_MPS);
        assert_eq!(seed.half_s, DetectParams::default().edge_half_s);
        assert!(measured.added.contains(&event.id));
        assert!(
            measured
                .warnings
                .iter()
                .all(|warning| !warning.contains("could not confirm complete coverage"))
        );
        assert_measurement_bookkeeping(&measured);
    }

    #[test]
    fn short_contrast_recovery_reaches_recording_measurement() {
        let (f0, v, d, t0r) = (450.0, 88.0, 250.0, 60.13);
        let mut seed = 4242u64;
        let x: Vec<f32> = (0..120 * 4000)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let t = i as f64 / 4000.0;
                let tau = physics::retarded_tau(t, t0r - d / 343.0, v, d, 343.0);
                let range = physics::cv_radial(tau, v, d).0;
                let source = 0.10 * d / range * (std::f64::consts::TAU * f0 * tau).sin();
                let noise = 0.3 * (2.0 * seed as f64 / u64::MAX as f64 - 1.0);
                let swell = 10.0f64.powf((-0.5 * ((t - t0r) / 26.4).powi(2)).exp());
                (swell * (source + noise)) as f32
            })
            .collect();
        let dp = DetectParams::default();
        let (ls, _) = detect::survey(&x, 4000, &dp).unwrap();
        assert!(detect::detect(&ls, &dp).is_empty());
        let log = Log::new(true);
        let measured = measure_recording(&x, 4000, &log, None).unwrap();
        let independent = search::independent_measured_events(&measured.events, 0.0);
        assert_eq!(independent.len(), 1, "{:?}", log.lines());
        let event = measured
            .events
            .iter()
            .find(|event| event.id == independent[0].id)
            .unwrap();
        let best = event.fit.as_ref().unwrap().best;
        eprintln!("short contrast recording: {best:?}, {:?}", event.quality);
        assert!((best.f0 - f0).abs() < 0.3, "{best:?}");
        assert!((best.v - v).abs() < 4.0, "{best:?}");
        assert!((best.d / d - 1.0).abs() < 0.08, "{best:?}");
        assert!((best.t0r - t0r).abs() < 0.3, "{best:?}");
        let detection = &measured.detections[event.detection.id];
        assert!(detection.from_contrast);
        assert!(detection.score >= dp.thr_db);
        assert_eq!(detection.half_s, dp.edge_half_s);
        assert!(measured.added.contains(&event.id));
        assert_measurement_bookkeeping(&measured);
    }

    #[test]
    fn short_contrast_edges_reach_recording_measurement() {
        let (f0, v, d) = (450.0, 88.0, 250.0);
        for t0r in [9.13, 110.87] {
            let mut seed = 4242u64;
            let x: Vec<f32> = (0..120 * 4000)
                .map(|i| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let t = i as f64 / 4000.0;
                    let tau = physics::retarded_tau(t, t0r - d / 343.0, v, d, 343.0);
                    let range = physics::cv_radial(tau, v, d).0;
                    let source = 0.16 * d / range * (std::f64::consts::TAU * f0 * tau).sin();
                    let noise = 0.3 * (2.0 * seed as f64 / u64::MAX as f64 - 1.0);
                    let swell = 10.0f64.powf((-0.5 * ((t - t0r) / 26.4).powi(2)).exp());
                    (swell * (source + noise)) as f32
                })
                .collect();
            let dp = DetectParams::default();
            let (ls, _) = detect::survey(&x, 4000, &dp).unwrap();
            assert!(detect::detect(&ls, &dp).is_empty());
            let log = Log::new(true);
            let measured = measure_recording(&x, 4000, &log, None).unwrap();
            let independent = search::independent_measured_events(&measured.events, 0.0);
            assert_eq!(independent.len(), 1, "{t0r}: {:?}", log.lines());
            let event = measured
                .events
                .iter()
                .find(|event| event.id == independent[0].id)
                .unwrap();
            let best = event.fit.as_ref().unwrap().best;
            eprintln!(
                "contrast edge recording at {t0r}: {best:?}, {:?}",
                event.quality
            );
            assert!((best.f0 - f0).abs() < 0.3, "{best:?}");
            assert!((best.v - v).abs() < 4.0, "{best:?}");
            assert!((best.d / d - 1.0).abs() < 0.08, "{best:?}");
            assert!((best.t0r - t0r).abs() < 0.3, "{best:?}");
            let detection = &measured.detections[event.detection.id];
            assert!(detection.from_contrast);
            assert!(detection.score >= dp.thr_db);
            assert_eq!(detection.half_s, dp.edge_half_s);
            assert!(measured.added.contains(&event.id));
            assert_measurement_bookkeeping(&measured);
        }
    }

    #[test]
    fn short_window_recovery_marks_ordinary_edge_measurements_as_added() {
        let dp = DetectParams::default();
        for t0r in [9.13, 110.87] {
            let pass = (450.0, 88.0, 250.0, t0r);
            let mut recovered = 0;
            for quieter_db in (0..=12).step_by(3) {
                let amplitude = 0.32 * 10.0f64.powf(-(quieter_db as f64) / 20.0);
                let x = fast_recording(120, pass, amplitude);
                let (ls, _) = detect::survey(&x, 4000, &dp).unwrap();
                let original = detect::detect(&ls, &dp);
                let measured = measure_recording(&x, 4000, &Log::new(true), None).unwrap();
                assert_eq!(
                    serde_json::to_value(&measured.detections[..original.len()]).unwrap(),
                    serde_json::to_value(&original).unwrap()
                );
                let independent = search::independent_measured_events(&measured.events, 0.0);
                assert!(independent.len() <= 1);
                for event in measured.events.iter().filter(|event| {
                    event.is_aircraft_like()
                        && event.detection.id >= original.len()
                        && measured.detections[event.detection.id].v
                            <= detect::PRIMARY_MAX_SPEED_MPS
                }) {
                    let best = event.fit.as_ref().unwrap().best;
                    assert!((best.f0 - pass.0).abs() < 0.3, "{t0r}/{quieter_db}: {best:?}");
                    assert!((best.v - pass.1).abs() < 4.0, "{t0r}/{quieter_db}: {best:?}");
                    assert!(
                        (best.d / pass.2 - 1.0).abs() < 0.08,
                        "{t0r}/{quieter_db}: {best:?}"
                    );
                    assert!((best.t0r - pass.3).abs() < 0.3, "{t0r}/{quieter_db}: {best:?}");
                    assert_eq!(
                        measured.detections[event.detection.id].half_s,
                        dp.edge_half_s
                    );
                    assert!(measured.added.contains(&event.id));
                    recovered += 1;
                }
                assert_measurement_bookkeeping(&measured);
            }
            assert!(recovered > 0, "no ordinary edge recovery reached the pipeline at {t0r}");
        }
    }

    #[test]
    fn short_window_recovery_retains_fast_edge_passes_and_provenance() {
        let dp = DetectParams::default();
        let mp = MeasureParams::default();
        for t0r in [19.37, 19.75] {
            let x = fast_edge_recording((83.0, 245.0, 700.0, t0r), 0.32);
            let (ls, lin) = detect::survey(&x, 4000, &dp).unwrap();
            let ordinary = detect::detect(&ls, &dp);
            let ordinary_events: Vec<_> = ordinary
                .iter()
                .filter(|d| d.harmonic_of.is_none() && d.score >= dp.thr_silence_db)
                .map(|d| measure::measure_family(&x, 4000, &lin, d, &ordinary, "ordinary", &mp))
                .collect();
            assert!(ordinary_events.iter().all(|e| !e.is_aircraft_like()));
            assert!(search::independent_measured_events(&ordinary_events, 0.0).is_empty());

            let log = Log::new(true);
            let measured = measure_recording(&x, 4000, &log, None).unwrap();
            let independent = search::independent_measured_events(&measured.events, 0.0);
            assert_eq!(
                independent.len(),
                1,
                "late pass at {t0r}: {:?}",
                log.lines()
            );
            let event = measured
                .events
                .iter()
                .find(|event| event.id == independent[0].id)
                .unwrap();
            let best = event.fit.as_ref().unwrap().best;
            eprintln!(
                "short-window recovery at {t0r}: f0={:.9} Hz, speed={:.9} m/s, distance={:.9} m, heard CPA={:.9} s; detection={}, event={}, added={}",
                best.f0,
                best.v,
                best.d,
                best.t0r,
                event.detection.id,
                event.id,
                measured.added.contains(&event.id),
            );
            assert!((best.f0 - 83.0).abs() < 0.3, "{best:?}");
            assert!((best.t0r - t0r).abs() < 0.3, "{best:?}");
            assert!((best.v - 245.0).abs() < 4.0, "{best:?}");
            assert!((best.d / 700.0 - 1.0).abs() < 0.08, "{best:?}");
            assert!(event.detection.id >= ordinary.len());
            assert!(measured.added.contains(&event.id));
            assert!(
                measured
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("short-window recovery"))
            );
            assert_measurement_bookkeeping(&measured);
        }
    }

    #[test]
    fn short_window_recovery_leaves_accepted_measurements_on_the_original_path() {
        let x = fast_edge_recording((118.0, 215.0, 900.0, 10.13), 0.32);
        let dp = DetectParams::default();
        let (ls, _) = detect::survey(&x, 4000, &dp).unwrap();
        let original_detections = detect::detect(&ls, &dp);
        let measured = measure_recording(&x, 4000, &Log::new(true), None).unwrap();
        let independent = search::independent_measured_events(&measured.events, 0.0);
        assert_eq!(independent.len(), 1);
        assert_eq!(
            serde_json::to_value(&measured.detections).unwrap(),
            serde_json::to_value(original_detections).unwrap()
        );
        assert!(
            measured
                .warnings
                .iter()
                .all(|warning| !warning.contains("short-window recovery"))
        );
        let event = measured
            .events
            .iter()
            .find(|event| event.id == independent[0].id)
            .unwrap();
        let best = event.fit.as_ref().unwrap().best;
        eprintln!("unchanged early accepted control: {best:?}");
        assert!((best.f0 - 118.0).abs() < 0.3, "{best:?}");
        assert!((best.t0r - 10.13).abs() < 0.3, "{best:?}");
        assert!((best.v - 215.0).abs() < 4.0, "{best:?}");
        assert!((best.d / 900.0 - 1.0).abs() < 0.08, "{best:?}");
        assert_measurement_bookkeeping(&measured);
    }

    #[test]
    fn short_window_recovery_releases_refused_legacy_evidence() {
        let x = fast_recording(
            180,
            (350.0, 215.0, 900.0, 80.13),
            0.32 * 10.0_f64.powf(-3.0 / 20.0),
        );
        let log = Log::new(true);
        let measured = measure_recording(&x, 4000, &log, None).unwrap();
        let independent = search::independent_measured_events(&measured.events, 0.0);
        assert_eq!(independent.len(), 1, "{:?}", log.lines());
        let event = measured
            .events
            .iter()
            .find(|event| event.id == independent[0].id)
            .unwrap();
        let best = event.fit.as_ref().unwrap().best;
        eprintln!("short recovery after a refused legacy seed: {best:?}");
        assert!((best.f0 - 350.0).abs() < 0.3, "{best:?}");
        assert!((best.v - 215.0).abs() < 4.0, "{best:?}");
        assert!((best.d / 900.0 - 1.0).abs() < 0.08, "{best:?}");
        assert!((best.t0r - 80.13).abs() < 0.3, "{best:?}");
        assert_eq!(measured.detections[event.detection.id].half_s, 10.0);
        assert!(measured.added.contains(&event.id));
        // The failed full-template retry remains counted and reported, but cannot hide
        // this shorter candidate or make it a child that is never independently measured.
        let legacy = measured
            .events
            .iter()
            .find(|earlier| {
                !earlier.is_aircraft_like()
                    && earlier.detection.id < event.detection.id
                    && measured.detections[earlier.detection.id].v > 175.0
                    && measured.detections[earlier.detection.id].half_s >= 24.0
            })
            .expect("the refused legacy recovery must still consume its detection slot");
        assert!(measured.added.contains(&legacy.id));
        assert!(
            measured.detections[event.detection.id]
                .harmonic_of
                .is_none()
        );
        assert!(
            measured
                .warnings
                .iter()
                .all(|warning| !warning.contains("could not confirm complete coverage"))
        );
        assert_measurement_bookkeeping(&measured);
    }

    #[test]
    fn leading_digital_silence_preserves_two_physical_aircraft() {
        let mut samples = fast_recording(30, (83.0, 245.0, 700.0, 19.37), 0.32);
        for (i, sample) in samples.iter_mut().enumerate() {
            let t = i as f64 / 4000.0;
            let tau = physics::retarded_tau(t, 9.13 - 900.0 / 343.0, 90.0, 900.0, 343.0);
            let range = physics::cv_radial(tau, 90.0, 900.0).0;
            *sample += (0.08 * 900.0 / range * (std::f64::consts::TAU * 450.0 * tau).sin()) as f32;
        }
        // This is the unchanged compact fast/weak pair. Add only exact digital silence,
        // as the decoder does for a delayed track; retain its original recording clock.
        for prefix_s in [0, 5] {
            let mut pcm = vec![0.0_f32; prefix_s * 4000];
            pcm.extend_from_slice(&samples);
            let log = Log::new(true);
            let measured = measure_recording(&pcm, 4000, &log, None).unwrap();
            let independent = search::independent_measured_events(&measured.events, 0.0);
            assert_eq!(independent.len(), 2, "prefix {prefix_s}: {:?}", log.lines());
            assert!(!measured.audit_limited, "{:?}", measured.warnings);
            for (tone, speed, distance, heard) in
                [(83.0, 245.0, 700.0, 19.37), (450.0, 90.0, 900.0, 9.13)]
            {
                let selected = independent
                    .iter()
                    .find(|event| (event.f0 - tone).abs() < 0.3)
                    .expect("both original physical aircraft must remain independent");
                let event = measured
                    .events
                    .iter()
                    .find(|event| event.id == selected.id)
                    .unwrap();
                let best = event.fit.as_ref().unwrap().best;
                assert!((best.f0 - tone).abs() < 0.3, "{best:?}");
                assert!((best.v - speed).abs() < 4.0, "{best:?}");
                assert!((best.d / distance - 1.0).abs() < 0.08, "{best:?}");
                assert!(
                    (best.t0r - heard - prefix_s as f64).abs() < 0.3,
                    "prefix {prefix_s} changed the container-relative clock: {best:?}"
                );
                let seed = &measured.detections[event.detection.id];
                if seed.v > detect::PRIMARY_MAX_SPEED_MPS
                    || seed.from_contrast
                    || event.detection.harmonic_of.is_some()
                {
                    assert!(measured.added.contains(&event.id));
                }
            }
            assert_measurement_bookkeeping(&measured);
        }
    }

    #[test]
    fn short_window_recovery_supplies_a_missing_second_aircraft() {
        let dp = DetectParams::default();
        let mp = MeasureParams::default();
        // A separate, slower aircraft is audible above the fast pass's entire frequency
        // range. The existing bank measures it; the fast pass still needs the shorter
        // survey at a true recording edge, a refused interior detection, or a brief
        // interior pass that cannot illuminate the full template's longer halves.
        for (duration, fast, ordinary_heard, ordinary_amplitude) in [
            (30, (83.0, 245.0, 700.0, 19.37), 9.13, 0.08),
            (30, (83.0, 245.0, 700.0, 19.37), 9.13, 0.04),
            (180, (118.0, 215.0, 900.0, 80.13), 40.13, 0.08),
            (180, (83.0, 245.0, 700.0, 79.37), 40.13, 0.04),
        ] {
            let mut x = fast_recording(duration, fast, 0.32);
            for (i, sample) in x.iter_mut().enumerate() {
                let t = i as f64 / 4000.0;
                let tau =
                    physics::retarded_tau(t, ordinary_heard - 900.0 / 343.0, 90.0, 900.0, 343.0);
                let range = physics::cv_radial(tau, 90.0, 900.0).0;
                *sample += (ordinary_amplitude * 900.0 / range
                    * (std::f64::consts::TAU * 450.0 * tau).sin())
                    as f32;
            }
            let (ls, lin) = detect::survey(&x, 4000, &dp).unwrap();
            let ordinary = detect::detect(&ls, &dp);
            let ordinary_events: Vec<_> = ordinary
                .iter()
                .filter(|d| d.harmonic_of.is_none() && d.score >= dp.thr_silence_db)
                .enumerate()
                .map(|(i, d)| {
                    measure::measure_family(
                        &x,
                        4000,
                        &lin,
                        d,
                        &ordinary,
                        &format!("e{}", i + 1),
                        &mp,
                    )
                })
                .collect();
            assert_eq!(
                search::independent_measured_events(&ordinary_events, 0.0).len(),
                1
            );
            let original = ordinary_events
                .iter()
                .find(|event| event.is_aircraft_like())
                .unwrap();
            let b = original.fit.as_ref().unwrap().best;
            assert!(
                (b.f0 - 450.0).abs() < 0.3
                    && (b.v - 90.0).abs() < 4.0
                    && (b.d / 900.0 - 1.0).abs() < 0.08
                    && (b.t0r - ordinary_heard).abs() < 0.3,
                "{b:?}"
            );

            let measured = measure_recording(&x, 4000, &Log::new(true), None).unwrap();
            let independent = search::independent_measured_events(&measured.events, 0.0);
            assert_eq!(
                independent.len(),
                2,
                "amplitude {ordinary_amplitude}: {:?}",
                measured.warnings
            );
            // Existing detections, fits, quality and spectra remain unchanged. Final event
            // IDs are reassigned by the established quality sort after appending recovery.
            assert_eq!(
                serde_json::to_value(&measured.detections[..ordinary.len()]).unwrap(),
                serde_json::to_value(&ordinary).unwrap()
            );
            for original in &ordinary_events {
                let kept = measured
                    .events
                    .iter()
                    .find(|event| event.detection.id == original.detection.id)
                    .unwrap();
                let mut expected = serde_json::to_value(original).unwrap();
                expected["id"] = serde_json::json!(kept.id);
                assert_eq!(expected, serde_json::to_value(kept).unwrap());
                let (old_spec, kept_spec) =
                    (original.spec.as_ref().unwrap(), kept.spec.as_ref().unwrap());
                assert_eq!(old_spec.t, kept_spec.t);
                assert_eq!(old_spec.f, kept_spec.f);
                assert_eq!(old_spec.db, kept_spec.db);
            }
            let recovered = measured
                .events
                .iter()
                .find(|event| event.is_aircraft_like() && event.detection.id >= ordinary.len())
                .unwrap();
            let b = recovered.fit.as_ref().unwrap().best;
            eprintln!("second aircraft, ordinary amplitude {ordinary_amplitude}: {b:?}");
            assert!((b.f0 - fast.0).abs() < 0.3, "{b:?}");
            assert!((b.v - fast.1).abs() < 4.0, "{b:?}");
            assert!((b.d / fast.2 - 1.0).abs() < 0.08, "{b:?}");
            assert!((b.t0r - fast.3).abs() < 0.3, "{b:?}");
            assert!(measured.added.contains(&recovered.id));
            assert!(measured.warnings.iter().any(|warning| {
                warning.contains("ordinary measurement found 1 independent aircraft")
            }));
            assert_measurement_bookkeeping(&measured);
            if duration == 180 || ordinary_amplitude == 0.08 {
                // The recovered event must actually make the recording locatable. These
                // orthogonal tracks have the exact geometry used to synthesize both tones.
                let (lat, lon, start) = (40.876466, -73.524951, 1_788_895_000.0);
                let enu = fdop_types::geo::Enu::new(lat, lon, fdop_types::MIC_HEIGHT_M);
                let mut tracks = Vec::new();
                for (key, speed, distance, heard, northbound) in [
                    ("ordinary", 90.0f64, 900.0f64, ordinary_heard, false),
                    ("recovered", fast.1, fast.2, fast.3, true),
                ] {
                    let lateral = (distance * distance - 500.0f64.powi(2)).sqrt();
                    let (position, velocity) = if northbound {
                        ([lateral, 0.0, 500.0], [0.0, speed, 0.0])
                    } else {
                        ([0.0, lateral, 500.0], [speed, 0.0, 0.0])
                    };
                    let mut track = fdop_core::track::straight_track(
                        &enu,
                        position,
                        velocity,
                        start + heard - distance / 343.0,
                        start - 100.0,
                        start + duration as f64 + 100.0,
                        2.0,
                    );
                    track.key = key.into();
                    track.icao = key.into();
                    tracks.push(track);
                }
                let dem = fdop_types::FlatElevation(0.0);
                let atmo =
                    fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
                let params = search::SearchParams::new(
                    start,
                    start,
                    duration as f64,
                    fdop_types::BBox::new(lat - 0.01, lon - 0.01, lat + 0.01, lon + 0.01),
                );
                let located = search::run(
                    &search::SearchInputs {
                        events: independent,
                        tracks: &tracks,
                        heard_times: measured.detections.iter().map(|d| d.t0r).collect(),
                        coarse_dem: &dem,
                        fine_dem: &dem,
                        atmo: &atmo,
                    },
                    &params,
                    &|message| eprintln!("second-aircraft search: {message}"),
                );
                let best = located
                    .candidates
                    .first()
                    .expect("both measured passes must locate");
                for key in ["ordinary", "recovered"] {
                    assert!(
                        best.events
                            .iter()
                            .any(|event| event.flight == key && event.core),
                        "{:?}",
                        best.events
                    );
                }
                let refined = located
                    .refine
                    .as_ref()
                    .expect("two-pass location must refine");
                let error = fdop_types::geo::haversine_m(lat, lon, refined.lat, refined.lon);
                eprintln!(
                    "second-aircraft location error={error:.6} m, clock error={:.9} s",
                    refined.t_start_utc - start
                );
                assert!(error <= 75.0, "{error} m");
                assert!((refined.t_start_utc - start).abs() <= 0.2);
                assert!(located.funnel.truncated.is_empty(), "{:?}", located.funnel);
            }
        }
    }

    #[test]
    fn short_window_recovery_never_recounts_an_accepted_partial_fast_ridge() {
        let dp = DetectParams::default();
        let mp = MeasureParams::default();
        // These ordinary accepted fits have incorrect geometry. The observed ridge must
        // nevertheless retain ownership, so an accurate fast-bank fit cannot count twice.
        for attenuation in [3, 6] {
            let x = fast_edge_recording(
                (83.0, 245.0, 700.0, 19.37),
                0.32 * 10.0f64.powf(-f64::from(attenuation) / 20.0),
            );
            let (ls, lin) = detect::survey(&x, 4000, &dp).unwrap();
            let ordinary = detect::detect(&ls, &dp);
            let baseline: Vec<_> = ordinary
                .iter()
                .filter(|d| d.harmonic_of.is_none() && d.score >= dp.thr_silence_db)
                .enumerate()
                .map(|(i, d)| {
                    measure::measure_family(
                        &x,
                        4000,
                        &lin,
                        d,
                        &ordinary,
                        &format!("e{}", i + 1),
                        &mp,
                    )
                })
                .collect();
            assert_eq!(search::independent_measured_events(&baseline, 0.0).len(), 1);
            assert!(baseline.iter().any(|event| event.is_aircraft_like()
                && (event.fit.as_ref().unwrap().best.v - 245.0).abs() > 4.0));
            let measured = measure_recording(&x, 4000, &Log::new(true), None).unwrap();
            assert_eq!(
                search::independent_measured_events(&measured.events, 0.0).len(),
                1
            );
            assert_eq!(
                serde_json::to_value(&measured.detections).unwrap(),
                serde_json::to_value(&ordinary).unwrap()
            );
            let mut baseline = baseline;
            baseline.sort_by(|a, b| b.quality.score.total_cmp(&a.quality.score));
            for (i, event) in baseline.iter_mut().enumerate() {
                event.id = format!("e{}", i + 1);
            }
            assert_eq!(
                serde_json::to_value(&measured.events).unwrap(),
                serde_json::to_value(&baseline).unwrap()
            );
            assert_measurement_bookkeeping(&measured);
        }
    }

    #[test]
    fn short_window_recovery_keeps_an_accepted_harmonic_family_as_one_aircraft() {
        let dp = DetectParams::default();
        let mp = MeasureParams::default();
        let mut x = fast_edge_recording((150.0, 90.0, 900.0, 9.13), 0.16);
        for (i, sample) in x.iter_mut().enumerate() {
            let t = i as f64 / 4000.0;
            let tau = physics::retarded_tau(t, 9.13 - 900.0 / 343.0, 90.0, 900.0, 343.0);
            let range = physics::cv_radial(tau, 90.0, 900.0).0;
            *sample += (0.08 * 900.0 / range * (std::f64::consts::TAU * 300.0 * tau).sin()) as f32;
        }
        let (ls, lin) = detect::survey(&x, 4000, &dp).unwrap();
        let ordinary = detect::detect(&ls, &dp);
        assert!(ordinary.iter().any(|d| d.harmonic_of.is_some()));
        let baseline: Vec<_> = ordinary
            .iter()
            .filter(|d| d.harmonic_of.is_none() && d.score >= dp.thr_silence_db)
            .enumerate()
            .map(|(i, d)| {
                measure::measure_family(&x, 4000, &lin, d, &ordinary, &format!("e{}", i + 1), &mp)
            })
            .collect();
        assert_eq!(baseline.len(), 1);
        assert!(baseline[0].is_aircraft_like());
        let b = baseline[0].fit.as_ref().unwrap().best;
        assert!(
            (b.f0 - 150.0).abs() < 0.3
                && (b.v - 90.0).abs() < 4.0
                && (b.d / 900.0 - 1.0).abs() < 0.08
                && (b.t0r - 9.13).abs() < 0.3,
            "{b:?}"
        );
        let measured = measure_recording(&x, 4000, &Log::new(true), None).unwrap();
        assert_eq!(
            search::independent_measured_events(&measured.events, 0.0).len(),
            1
        );
        assert_eq!(
            serde_json::to_value(&measured.detections).unwrap(),
            serde_json::to_value(&ordinary).unwrap()
        );
        let kept = measured
            .events
            .iter()
            .find(|event| event.detection.id == baseline[0].detection.id)
            .expect("the original accepted primary must be preserved");
        let mut expected = serde_json::to_value(&baseline[0]).unwrap();
        expected["id"] = serde_json::json!(kept.id);
        assert_eq!(serde_json::to_value(kept).unwrap(), expected);
        let (old_spec, kept_spec) = (
            baseline[0].spec.as_ref().unwrap(),
            kept.spec.as_ref().unwrap(),
        );
        assert_eq!(old_spec.t, kept_spec.t);
        assert_eq!(old_spec.f, kept_spec.f);
        assert_eq!(old_spec.db, kept_spec.db);
        let family = baseline[0]
            .detection
            .harmonic_of
            .unwrap_or(baseline[0].detection.id);
        let extra: Vec<_> = measured
            .events
            .iter()
            .filter(|event| event.id != kept.id)
            .collect();
        assert!(!extra.is_empty(), "the known sibling must be inspected");
        assert!(
            extra.iter().any(|event| event.is_aircraft_like()),
            "an accepted harmonic must still count as only one aircraft",
        );
        for event in extra {
            assert_eq!(event.detection.harmonic_of, Some(family));
            assert!(measured.added.contains(&event.id));
        }
        assert_measurement_bookkeeping(&measured);
    }

    #[test]
    fn short_window_recovery_does_not_invent_aircraft_from_null_audio() {
        let pass = (83.0, 245.0, 700.0, 19.37);
        let noise = fast_edge_recording(pass, 0.0);
        let tone: Vec<_> = noise
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                x + (0.4 * (std::f64::consts::TAU * 118.0 * i as f64 / 4000.0).sin()) as f32
            })
            .collect();
        let mut reversed = fast_edge_recording(pass, 0.32);
        reversed.reverse();
        for (label, x) in [
            ("noise", noise),
            ("steady tone", tone),
            ("reversed", reversed),
        ] {
            let log = Log::new(true);
            let measured = measure_recording(&x, 4000, &log, None).unwrap();
            eprintln!(
                "short-window null {label}: {} detections, {} independent aircraft",
                measured.detections.len(),
                search::independent_measured_events(&measured.events, 0.0).len(),
            );
            assert!(
                measured
                    .events
                    .iter()
                    .all(|event| !event.is_aircraft_like()),
                "{label}: {:?}",
                log.lines()
            );
            assert!(
                search::independent_measured_events(&measured.events, 0.0).is_empty(),
                "{label}"
            );
            assert_measurement_bookkeeping(&measured);
        }
    }

    fn test_weather(source: &str, t_c: f64, winds_aloft: bool) -> fdop_data::Weather {
        use fdop_types::atmo::{GriddedAtmosphere, standard_levels};
        fdop_data::Weather {
            atmo: Arc::new(
                GriddedAtmosphere::new(
                    vec![0.0],
                    vec![0.0],
                    0.0,
                    3600.0,
                    &[standard_levels(t_c, 0.0, 0.5, 1.0, 2.0)],
                    source.into(),
                )
                .unwrap(),
            ),
            warnings: vec![source.into()],
            winds_aloft,
        }
    }

    #[test]
    fn weather_deadline_keeps_available_surface_profile() {
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(
            tx.send(WeatherUpdate::Fallback(test_weather(
                "cold surface",
                -10.0,
                false,
            )))
            .is_ok()
        );
        // The sender remains alive, representing a blocked radiosonde request.
        let (weather, elapsed) = wait_for_weather(&rx, Duration::ZERO);
        drop(tx);
        let expected = test_weather("cold surface", -10.0, false);
        for z in [0.0, 1000.0, 5000.0] {
            assert_eq!(
                weather.atmo.medium(0.0, 0.0, 0.0, 0.0, z),
                expected.atmo.medium(0.0, 0.0, 0.0, 0.0, z)
            );
        }
        assert!(!weather.winds_aloft);
        assert!(elapsed.is_nan(), "the full fetch has not completed");
        assert_eq!(weather.warnings[0], "cold surface");
        assert!(weather.warnings[1].contains("did not all answer in time"));
        assert!(!weather.warnings.iter().any(|w| w.contains("15 C")));
    }

    #[test]
    fn weather_deadline_keeps_winds_in_either_arrival_order() {
        for surface_first in [true, false] {
            let (tx, rx) = std::sync::mpsc::channel();
            let surface = WeatherUpdate::Fallback(test_weather("surface", -10.0, false));
            let sounding = WeatherUpdate::Fallback(test_weather("soundings", 18.0, true));
            let updates = if surface_first {
                [surface, sounding]
            } else {
                [sounding, surface]
            };
            for update in updates {
                assert!(tx.send(update).is_ok());
            }
            let (weather, _) = wait_for_weather(&rx, Duration::ZERO);
            drop(tx);
            let expected = test_weather("soundings", 18.0, true);
            assert_eq!(weather.atmo.describe(), expected.atmo.describe());
            assert_eq!(
                weather.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0),
                expected.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0)
            );
            assert!(weather.winds_aloft);
        }
    }

    #[test]
    fn weather_completion_replaces_provisional_profiles() {
        let (tx, rx) = std::sync::mpsc::channel();
        for update in [
            WeatherUpdate::Fallback(test_weather("surface", -10.0, false)),
            WeatherUpdate::Fallback(test_weather("soundings", 18.0, true)),
            WeatherUpdate::Complete(test_weather("combined", 8.0, true), 42.0),
        ] {
            assert!(tx.send(update).is_ok());
        }
        let (weather, elapsed) = wait_for_weather(&rx, Duration::ZERO);
        let expected = test_weather("combined", 8.0, true);
        assert_eq!(weather.atmo.describe(), expected.atmo.describe());
        assert_eq!(
            weather.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0),
            expected.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0)
        );
        assert_eq!(weather.warnings, ["combined"]);
        assert!(weather.winds_aloft);
        assert_eq!(elapsed, 42.0);
    }

    #[test]
    fn weather_without_profiles_uses_standard_and_reports_why() {
        use fdop_types::atmo::{Atmosphere, StandardAtmosphere};
        for disconnected in [false, true] {
            let (tx, rx) = std::sync::mpsc::channel();
            let tx = (!disconnected).then_some(tx);
            let (weather, elapsed) = wait_for_weather(&rx, Duration::ZERO);
            drop(tx);
            let expected = StandardAtmosphere::new(15.0, 0.0, 0.5);
            assert_eq!(
                weather.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0),
                expected.medium(0.0, 0.0, 0.0, 0.0, 2000.0)
            );
            assert!(!weather.winds_aloft);
            assert!(elapsed.is_nan());
            assert!(weather.warnings[0].contains("using a 15 C standard atmosphere"));
            if disconnected {
                assert!(weather.warnings[1].contains("ended before a final result"));
                assert!(!weather.warnings[1].contains("rerun"));
            } else {
                assert!(weather.warnings[1].contains("did not all answer in time"));
            }
        }
    }

    #[test]
    fn weather_disconnect_keeps_a_received_profile() {
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(
            tx.send(WeatherUpdate::Fallback(test_weather(
                "surface", -10.0, false
            )))
            .is_ok()
        );
        drop(tx);
        let (weather, elapsed) = wait_for_weather(&rx, Duration::ZERO);
        let expected = test_weather("surface", -10.0, false);
        assert_eq!(
            weather.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0),
            expected.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0)
        );
        assert!(!weather.winds_aloft);
        assert!(elapsed.is_nan());
        assert!(weather.warnings[1].contains("ended before a final result"));
    }

    #[test]
    fn queued_weather_promotes_late_winds_and_keeps_the_newest_sounding() {
        for disconnected in [false, true] {
            let (tx, rx) = std::sync::mpsc::channel();
            assert!(
                tx.send(WeatherUpdate::Fallback(test_weather("surface", -10.0, false)))
                    .is_ok()
            );
            let (initial, elapsed) = wait_for_weather(&rx, Duration::ZERO);
            assert!(!initial.winds_aloft && elapsed.is_nan());

            // These profiles arrive while the caller retrieves its first archive.
            // A later surface fallback must not hide either sounding, and the
            // newest sounding must replace the earlier one at the same quality.
            for update in [
                test_weather("first sounding", 18.0, true),
                test_weather("later surface", -8.0, false),
                test_weather("latest sounding", 8.0, true),
                test_weather("last surface", -6.0, false),
            ] {
                assert!(tx.send(WeatherUpdate::Fallback(update)).is_ok());
            }
            let tx = (!disconnected).then_some(tx);
            let (weather, elapsed) = queued_weather(&rx, initial.winds_aloft).unwrap();
            drop(tx);
            let expected = test_weather("latest sounding", 8.0, true);
            assert_eq!(weather.atmo.describe(), expected.atmo.describe());
            assert_eq!(
                weather.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0),
                expected.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0)
            );
            assert!(weather.winds_aloft && elapsed.is_nan());
            assert_eq!(weather.warnings.len(), 2);
            assert_eq!(weather.warnings[0], "latest sounding");
            if disconnected {
                assert!(weather.warnings[1].contains("ended before a final result"));
                assert!(!weather.warnings[1].contains("rerun"));
            } else {
                assert!(weather.warnings[1].contains("have not all finished"));
            }
        }
    }

    #[test]
    fn queued_surface_weather_cannot_displace_existing_winds() {
        for current_has_wind in [false, true] {
            let (tx, rx) = std::sync::mpsc::channel();
            for weather in [
                test_weather("first surface", -10.0, false),
                test_weather("latest surface", -8.0, false),
            ] {
                assert!(tx.send(WeatherUpdate::Fallback(weather)).is_ok());
            }
            let update = queued_weather(&rx, current_has_wind);
            drop(tx);
            if current_has_wind {
                assert!(update.is_none());
            } else {
                let (weather, elapsed) = update.unwrap();
                let expected = test_weather("latest surface", -8.0, false);
                assert_eq!(weather.atmo.describe(), expected.atmo.describe());
                assert_eq!(
                    weather.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0),
                    expected.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0)
                );
                assert!(!weather.winds_aloft && elapsed.is_nan());
                assert_eq!(weather.warnings[0], "latest surface");
            }
        }
    }

    #[test]
    fn queued_weather_completion_replaces_provisional_profiles() {
        for winds_aloft in [false, true] {
            let (tx, rx) = std::sync::mpsc::channel();
            for update in [
                WeatherUpdate::Fallback(test_weather("soundings", 18.0, true)),
                WeatherUpdate::Complete(test_weather("combined", 8.0, winds_aloft), 42.0),
            ] {
                assert!(tx.send(update).is_ok());
            }
            let (weather, elapsed) = queued_weather(&rx, true).unwrap();
            let expected = test_weather("combined", 8.0, winds_aloft);
            assert_eq!(weather.atmo.describe(), expected.atmo.describe());
            assert_eq!(
                weather.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0),
                expected.atmo.medium(0.0, 0.0, 0.0, 0.0, 2000.0)
            );
            assert_eq!(weather.warnings, ["combined"]);
            assert_eq!(weather.winds_aloft, winds_aloft);
            assert_eq!(elapsed, 42.0);
        }
    }

    #[test]
    fn queued_weather_without_update_leaves_the_current_profile_available() {
        for disconnected in [false, true] {
            for winds_aloft in [false, true] {
                let (tx, rx) = std::sync::mpsc::channel();
                let tx = (!disconnected).then_some(tx);
                let current = test_weather("current", 8.0, winds_aloft);
                assert!(queued_weather(&rx, current.winds_aloft).is_none());
                drop(tx);
                assert_eq!(current.warnings, ["current"]);
                assert_eq!(current.winds_aloft, winds_aloft);
            }
        }
    }

    fn fine_evidence(score: f64) -> ClockEvidence {
        ClockEvidence { score, before_refinement: None }
    }

    fn scalar_decoy_gate(primary: f64, runs: &[(f64, Option<f64>)]) -> (bool, String) {
        let controls = runs.iter().map(|&(shift, s)| (shift, s.map(fine_evidence))).collect::<Vec<_>>();
        decoy_gate(fine_evidence(primary), &controls)
    }

    fn judge_scalar_decoys(
        primary: f64,
        attempts: impl Iterator<Item = (f64, Result<Option<f64>, String>)>,
    ) -> (bool, String) {
        judge_decoy_attempts(fine_evidence(primary), attempts.map(|(s, r)| (s, r.map(|v| v.map(fine_evidence)))))
    }

    #[test]
    fn shifted_clocks_compete_at_their_shared_score_basis() {
        let mut top = search::Candidate::default();
        top.score = 24.0;
        top.fine_score = Some(15.0);
        let primary = ClockEvidence::from_trace(&top, &json!({"margin_basis": "refined"}));
        // The highest raw control is seven nats behind at equal refinement. A different
        // control defeats the gate at the fine cells: its own local rival could not refine.
        top.score = 17.0;
        top.fine_score = Some(14.0);
        let refined = ClockEvidence::from_trace(&top, &json!({}));
        let fine = ClockEvidence::from_trace(&top, &json!({"margin_basis": "fine_grid"}));
        let check = |p, a, b| judge_decoy_attempts(p, [
            (-7200.0, Ok(Some(a))), (-3600.0, Ok(Some(b))), (3600.0, Ok(None)), (7200.0, Ok(None)),
        ].into_iter());
        let (pass, why) = check(primary, refined, fine);
        assert!(!pass && why.contains("15.00 nats vs 14.00") && why.contains("+1.00 nats"), "{why}");
        assert!(check(primary, refined, refined).0);
        // Reverse the bases and also cover a genuinely unrefined winner with no local rival.
        top.fine_score = None;
        let unrefined = ClockEvidence::from_trace(&top, &json!({}));
        let (pass, why) = check(unrefined, primary, fine);
        assert!(!pass && why.contains("17.00 nats vs 15.00"), "{why}");
    }

    #[test]
    fn decoy_gate_reads_rows_from_real_runs() {
        // c2c7578 on the Mac, xdet/dclock_c2c7578 (LOG 2026-11-08T15:48Z): the wrong date
        // nd_o02_1031 graded high, and right answers with their own four decoy clocks.
        let shifts = [-7_200.0, -3_600.0, 3_600.0, 7_200.0];
        let runs = |e: [Option<f64>; 4]| shifts.iter().copied().zip(e).collect::<Vec<_>>();
        let (pass, why) = scalar_decoy_gate(
            18.41,
            &runs([Some(15.99), Some(17.34), Some(14.70), Some(14.99)]),
        );
        assert!(
            !pass && why.contains("vs 17.34") && why.contains("+1.07 nats"),
            "{why}"
        );
        let (pass, why) = scalar_decoy_gate(
            26.31,
            &runs([Some(11.69), Some(12.64), Some(11.12), Some(6.31)]),
        );
        assert!(pass && why.contains("+13.67 nats"), "{why}");
        // a decoy where the search found no candidate adds no evidence (a_ref at +2 h)
        let (pass, why) = scalar_decoy_gate(29.58, &runs([Some(13.32), Some(11.80), Some(13.56), None]));
        assert!(
            pass && why.contains("+2 h none") && why.contains("vs 13.56"),
            "{why}"
        );
        // the line is the medium margin line, and it is inclusive
        assert!(scalar_decoy_gate(DECOY_LEAD_NATS, &runs([None; 4])).0);
        assert!(!scalar_decoy_gate(DECOY_LEAD_NATS - 0.01, &runs([None; 4])).0);
        // three decoys cannot clear a high or medium answer, however far it leads
        let (pass, why) = scalar_decoy_gate(
            84.81,
            &runs([Some(14.88), Some(14.64), Some(14.91), Some(16.88)])[..3],
        );
        assert!(!pass && why.contains("only 3 of 4"), "{why}");
    }

    #[test]
    fn empty_decoys_compete_at_zero_and_invalid_scores_do_not_count() {
        let runs = |scores: [Option<f64>; 4]| {
            [-7200.0, -3600.0, 3600.0, 7200.0].into_iter().zip(scores)
        };
        let mixed = [None, Some(-4.0), Some(-5.0), Some(-6.0)];
        let check = |primary, scores| {
            judge_scalar_decoys(primary, runs(scores).map(|(shift, score)| (shift, Ok(score))))
        };
        let (pass, why) = check(1.0, mixed);
        assert!(!pass && why.contains("vs 0.00") && why.contains("+1.00 nats"), "{why}");
        assert!(check(3.0, mixed).0);
        // When all four controls find candidates, the measured best can itself be negative.
        assert!(check(-1.0, [Some(-4.0), Some(-5.0), Some(-6.0), Some(-7.0)]).0);
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let attempts = runs([Some(invalid), None, Some(-2.0), Some(-3.0)]);
            let (pass, why) = judge_scalar_decoys(
                3.0, attempts.clone().map(|(s, score)| (s, Ok(score))),
            );
            assert!(!pass && why.contains("only 3 of 4") && why.contains("nonfinite trace evidence"), "{why}");
            let (pass, why) = judge_scalar_decoys(
                3.0, attempts.chain([(10800.0, Some(2.0))]).map(|(s, score)| (s, Ok(score))),
            );
            assert!(!pass && why.contains("vs 2.00") && why.contains("+3 h 2.00"), "{why}");
            assert!(!judge_scalar_decoys(invalid, std::iter::once_with(|| panic!("no finite primary evidence"))).0);
        }
    }

    #[test]
    fn missing_archive_members_prevent_assertion_and_do_not_change_a_refusal() {
        let stats = json!({"day_stores": [
            {"stats": {"parse_errors": 2}}, {"stats": {"parse_errors": 3}}, {"stats": {}}
        ]});
        assert_eq!(catalogue_parse_errors(&stats), 5);
        assert_eq!(catalogue_parse_errors(&json!({"day_stores": [{"stats": {}}]})), 0);
        let attempts = [(1.0, 0), (2.0, 5), (3.0, 0), (4.0, 0)]
            .map(|(shift, errors)| (shift * 3600.0, require_decoy_catalogue(errors).map(|()| None)));
        let (passed, reason) = judge_scalar_decoys(15.0, attempts.clone().into_iter());
        assert!(!passed && reason.contains("only 3 of 4") && reason.contains("unreadable trace members"));
        let replacement = (18000.0, Ok(Some(14.0)));
        let (passed, reason) = judge_scalar_decoys(15.0, attempts.into_iter().chain([replacement]));
        assert!(!passed && reason.contains("vs 14.00"));
        let empty = search::SearchResult {
            funnel: Default::default(), nulls: vec![], candidates: vec![],
            refine: None, margin: json!({}), warnings: vec![],
        };
        for (trace, curve) in [(5, 0), (0, 5), (5, 5)] {
            let mut assessment = AnswerAssessment::new(&empty, &[], None, None, false, &Default::default());
            assessment.check_archive(trace, curve, None);
            assert_eq!(assessment.confidence, "none");
            for prior in ["medium", "high"] {
                assessment.confidence = prior;
                assessment.check_archive(0, 0, None);
                assert_eq!(assessment.confidence, prior);
                assessment.check_archive(trace, curve, None);
                assert_eq!(assessment.confidence, "low");
                assert!(assessment.archive_gate.as_deref().unwrap().contains("unreadable ADS-B"));
            }
        }
    }

    #[test]
    fn omitted_clock_tail_limits_candidates_and_preserves_both_archive_reasons() {
        let empty = search::SearchResult {
            funnel: Default::default(), nulls: vec![], candidates: vec![],
            refine: None, margin: json!({}), warnings: vec![],
        };
        for prior in ["none", "low", "medium", "high"] {
            for errors in [0, 2] {
                let mut assessment = AnswerAssessment::new(&empty, &[], None, None, false, &Default::default());
                assessment.confidence = prior;
                assessment.check_archive(errors, 0, Some((1000.0, 2000.0)));
                if prior == "none" {
                    assert_eq!(assessment.confidence, "none");
                    assert!(assessment.archive_gate.is_none());
                } else {
                    assert_eq!(assessment.confidence, "low");
                    let reason = assessment.archive_gate.unwrap();
                    assert!(reason.contains(&iso_utc(2000.0)));
                    assert_eq!(reason.contains("unreadable ADS-B"), errors > 0);
                }
            }
        }
    }

    #[test]
    fn decoy_gate_replaces_clipped_and_truncated_controls_and_counts_complete_empty_ones() {
        let complete = (10.0, 20.0);
        let check = |clock, cuts: &[String], score| {
            require_decoy_window(complete, clock)?;
            require_decoy_comparison(cuts)?;
            Ok(score)
        };
        let cut = vec!["fine search budget".to_string()];
        let attempts = [
            (-7200.0, check((10.0, 19.0), &[], None)),
            (-3600.0, check(complete, &cut, None)),
            (3600.0, check(complete, &cut, Some(1.0))),
            (-14400.0, Err("ADS-B temporarily unavailable".to_string())),
            (7200.0, check(complete, &[], None)),
            (10800.0, check(complete, &[], Some(4.0))),
            (-10800.0, check(complete, &[], None)),
            (14400.0, check(complete, &[], Some(17.0))),
        ];
        let (pass, why) = judge_scalar_decoys(18.0, attempts[..7].iter().cloned());
        assert!(!pass && why.contains("only 3 of 4"), "{why}");
        assert!(why.contains("archive clipped") && why.contains("fine search budget") && why.contains("ADS-B temporarily unavailable"), "{why}");
        // The fourth complete comparison exposes a rival that the cheaper controls missed.
        let (pass, why) = judge_scalar_decoys(18.0, attempts.iter().cloned());
        assert!(!pass && why.contains("vs 17.00"), "{why}");
        let (pass, why) = judge_scalar_decoys(20.0, attempts.into_iter().chain(std::iter::once_with(|| {
            panic!("four completed decoys already judged the clock")
        })));
        assert!(pass && why.contains("+2 h none"), "{why}");
    }

    #[test]
    fn decoy_runs_move_only_the_start_and_skip_the_curve_match() {
        let mut a = offline_test_args("decoy-args");
        a.curve_match = true;
        a.include_jets = true;
        a.quiet = false;
        a.start = Some("2026-09-08T20:17:00Z".into());
        let t0 = parse_iso_utc("2026-09-08T20:17:00Z").unwrap();
        let d = decoy_args(&a, t0, a.clock_tol_s, -7_200.0, Path::new("/runs/x"));
        assert_eq!(
            parse_iso_utc(d.start.as_deref().unwrap()).unwrap(),
            parse_iso_utc("2026-09-08T18:17:00Z").unwrap()
        );
        assert_eq!(d.out.as_deref(), Some(Path::new("/runs/x/decoy_clock_-2h")));
        assert!(d.quiet && !d.curve_match);
        assert!(
            d.include_jets,
            "decoys must search the same aircraft population"
        );
        assert_eq!(
            (
                &d.media,
                &d.dates,
                &d.near,
                &d.cache,
                d.offline,
                d.clock_tol_s,
                d.max_events,
                d.sr
            ),
            (
                &a.media,
                &a.dates,
                &a.near,
                &a.cache,
                a.offline,
                a.clock_tol_s,
                a.max_events,
                a.sr
            )
        );
        let d = decoy_args(&a, t0, a.clock_tol_s, 3_600.0, Path::new("/runs/x"));
        assert_eq!(d.out.as_deref(), Some(Path::new("/runs/x/decoy_clock_+1h")));
        let submillisecond = t0 + 0.0002;
        let shifted = decoy_args(&a, submillisecond, 0.0, 3600.0, Path::new("/runs/x"));
        assert_eq!(parse_iso_utc(shifted.start.as_deref().unwrap()).unwrap(), submillisecond + 3600.0);
        // The requested tolerance crosses the date edge: controls reproduce the admitted
        // asymmetric interval around its actual midpoint, not the nominal start and tolerance.
        let dates = (t0, t0 + 86_400.0);
        let real = requested_start_window(dates, Some(t0 + 20.0), 120.0).unwrap();
        let (centre, half) = searched_clock_centre(real);
        assert_eq!((centre, half), (t0 + 70.0, 70.0));
        let shift = decoy_shifts(centre, dates, half)[0];
        let shifted = decoy_args(&a, centre, half, shift, Path::new("/runs/x"));
        let start = parse_iso_utc(shifted.start.as_deref().unwrap()).unwrap();
        assert_eq!((start - shifted.clock_tol_s, start + shifted.clock_tol_s), (real.0 + shift, real.1 + shift));
        // A creation_time window (no --start) becomes the same window as a start: its centre
        // moved, and its half-width as the tolerance.
        a.start = None;
        let (lo, hi) = (t0 - 3_720.0, t0 + 120.0);
        let d = decoy_args(
            &a,
            0.5 * (lo + hi),
            0.5 * (hi - lo),
            7_200.0,
            Path::new("/runs/x"),
        );
        let start = parse_iso_utc(d.start.as_deref().unwrap()).unwrap();
        assert_eq!(
            (start - d.clock_tol_s, start + d.clock_tol_s),
            (lo + 7_200.0, hi + 7_200.0)
        );
        assert_eq!(d.out.as_deref(), Some(Path::new("/runs/x/decoy_clock_+2h")));
    }

    #[test]
    fn decoy_shifts_keep_each_clock_window_inside_the_dates() {
        let day = (0.0, 86_400.0);
        let midday = decoy_shifts(43_200.0, day, 120.0);
        assert_eq!(midday.len(), DECOY_STEPS.len());
        assert_eq!(
            midday[..DECOY_CLOCKS],
            [-7_200.0, -3_600.0, 3_600.0, 7_200.0]
        );
        // 00:30: no decoy window may open before the dates, so later clocks stand in
        assert_eq!(
            decoy_shifts(1_800.0, day, 120.0),
            [3_600.0, 7_200.0, 10_800.0, 14_400.0]
        );
        // 23:30
        assert_eq!(
            decoy_shifts(84_600.0, day, 120.0),
            [-7_200.0, -3_600.0, -10_800.0, -14_400.0]
        );
        // the tolerance counts: at 01:01 an hour earlier leaves 60 s, under 120 s
        assert!(!decoy_shifts(3_660.0, day, 120.0).contains(&-3_600.0));
        assert!(decoy_shifts(3_660.0, day, 60.0).contains(&-3_600.0));
        // a one-hour recording's creation_time window (3840 s) steps by 2 h
        assert_eq!(
            decoy_shifts(43_200.0, day, 1_920.0)[..DECOY_CLOCKS],
            [-14_400.0, -7_200.0, 7_200.0, 14_400.0]
        );
    }

    #[test]
    fn decoy_windows_stay_clear_of_the_searched_window() {
        // whole hours, 1 h for any --start window up to 1500 s each side
        assert_eq!(decoy_unit_s(0.0), 3_600.0);
        assert_eq!(decoy_unit_s(120.0), 3_600.0);
        assert_eq!(decoy_unit_s(1_500.0), 3_600.0);
        assert_eq!(decoy_unit_s(1_501.0), 7_200.0);
        assert_eq!(decoy_unit_s(1_920.0), 7_200.0);
        // Metamorphic: whatever the window, every decoy window keeps DECOY_GAP_S from the
        // searched one, so none can hold the true start; and no step is wider than it needs to be.
        let mut half = 0.0;
        while half <= 20_000.0 {
            let unit = decoy_unit_s(half);
            assert!(unit - 2.0 * half >= DECOY_GAP_S, "half {half}: unit {unit}");
            assert!(
                unit == 3_600.0 || unit - 3_600.0 < 2.0 * half + DECOY_GAP_S,
                "half {half}: unit {unit}"
            );
            for s in decoy_shifts(5.0 * 86_400.0, (0.0, 10.0 * 86_400.0), half) {
                assert!(
                    s.abs() - 2.0 * half >= DECOY_GAP_S,
                    "half {half}: shift {s}"
                );
            }
            half += 37.5;
        }
    }

    fn offline_test_args(name: &str) -> LocateArgs {
        let dir = std::env::temp_dir().join(format!(
            "fdop-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        LocateArgs {
            media: dir.join("recording.mka"),
            audio_selection: audio::AudioSelection::default(),
            analysis_window: AnalysisWindow::default(),
            auto_channel: false,
            auto_audio: false,
            dates: "2026-09-07..2026-09-09".into(),
            near: "40.8765,-73.5250,20".into(),
            out: Some(dir.join("run")),
            cache: dir.join("cache"),
            offline: true,
            include_jets: false,
            start: None,
            clock_tol_s: 60.0,
            ignore_metadata_time: false,
            max_events: 12,
            curve_match: false,
            sr: 4000,
            quiet: true,
        }
    }

    #[test]
    fn locate_checks_that_a_search_is_enabled_before_opening_media() {
        let mut args = offline_test_args("disabled-search");
        let log = Log::new(true);
        // A missing input distinguishes preflight rejection from a configuration
        // that still has a search method and proceeds to the normal media check.
        for cap in [0, 1, 2] {
            args.max_events = cap;
            for curves in [false, true] {
                args.curve_match = curves;
                let error = locate(&args, &log).unwrap_err();
                if cap < 2 && !curves {
                    assert!(error.contains("--no-curve-match"), "{error}");
                    assert!(error.contains(&format!("--max-events {cap}")), "{error}");
                } else {
                    assert!(error.contains("not a file"), "{error}");
                }
            }
        }
        assert!(!args.out.as_ref().unwrap().exists());
    }

    #[test]
    fn analysis_window_preserves_original_dates_metadata_and_decoy_clocks() {
        let mut args = offline_test_args("selected-window-clocks");
        args.analysis_window = AnalysisWindow {
            offset_s: 7200.25,
            duration_s: Some(120.0),
        };
        let day = unix_from_utc(2026, 9, 8, 0, 0, 0.0);
        // The file begins before midnight and the selected audio falls on the next day.
        let original = day + 23.0 * 3600.0;
        let dates = (day, day + 86_400.0);
        let full = requested_start_window(dates, Some(original), 60.0).unwrap();
        let selected = args.analysis_window.shift_clock(full).unwrap();
        assert_eq!(selected, (original + 7140.25, original + 7260.25));
        assert!(selected.0 > dates.1);
        let info = audio::MediaInfo {
            creation_unix: Some(original + 10_000.0),
            duration_s: 10_000.0,
            ..Default::default()
        };
        let metadata =
            analysis_metadata_start_window(dates, &info, 120.0, 60.0, args.analysis_window)
                .unwrap()
                .unwrap();
        assert_eq!(metadata.0, original - 60.0 + args.analysis_window.offset_s);
        assert_eq!(metadata.1, dates.1 + args.analysis_window.offset_s);
        let unknown = audio::MediaInfo {
            duration_s: f64::NAN,
            ..info.clone()
        };
        assert!(
            analysis_metadata_start_window(dates, &unknown, 120.0, 60.0, args.analysis_window)
                .unwrap()
                .is_none()
        );

        let centre = original + args.analysis_window.offset_s;
        let decoy = decoy_args(&args, centre, 60.0, 3600.0, Path::new("run"));
        let decoy_original = parse_iso_utc(decoy.start.as_deref().unwrap()).unwrap();
        assert_eq!(decoy_original, original + 3600.0);
        assert_eq!(
            decoy
                .analysis_window
                .shift_clock((decoy_original, decoy_original))
                .unwrap()
                .0,
            centre + 3600.0,
            "a recursive control must not apply the offset twice"
        );
    }

    #[test]
    fn invalid_analysis_windows_fail_before_opening_media() {
        let mut args = offline_test_args("invalid-analysis-window");
        for (auto_channel, auto_audio) in [(false, false), (true, false), (false, true)] {
            args.auto_channel = auto_channel;
            args.auto_audio = auto_audio;
            for offset in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY, -1.0] {
                args.analysis_window = AnalysisWindow {
                    offset_s: offset,
                    duration_s: None,
                };
                let error = locate(&args, &Log::new(true)).unwrap_err();
                assert!(error.contains("--offset"), "{error}");
            }
            for duration in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY, 0.0, -1.0] {
                args.analysis_window = AnalysisWindow {
                    offset_s: 30.0,
                    duration_s: Some(duration),
                };
                let error = locate(&args, &Log::new(true)).unwrap_err();
                assert!(error.contains("--duration"), "{error}");
            }
            args.analysis_window = AnalysisWindow {
                offset_s: f64::MAX,
                duration_s: Some(f64::MAX),
            };
            let error = locate(&args, &Log::new(true)).unwrap_err();
            assert!(error.contains("--duration"), "{error}");
            args.analysis_window = AnalysisWindow {
                offset_s: 30.0,
                duration_s: Some(60.0),
            };
            let error = locate(&args, &Log::new(true)).unwrap_err();
            assert!(error.contains("not a file"), "{error}");
        }
        assert!(!args.out.as_ref().unwrap().exists());
    }

    #[cfg(unix)]
    #[test]
    fn new_run_directories_are_private_and_existing_modes_are_preserved() {
        use std::os::unix::fs::PermissionsExt;

        let shared = offline_test_args("output-permissions").out.unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o750)).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;

        let existing = reserve_output(Some(&shared), &shared).unwrap();
        assert_eq!(mode(&existing.path), 0o750);
        drop(existing);

        let parent = shared.join("new");
        let base = parent.join("run");
        let first = reserve_output(Some(&base), &base).unwrap();
        let second = reserve_output(None, &base).unwrap();
        assert_ne!(first.path, second.path);
        for path in [&parent, &first.path, &second.path] {
            assert_eq!(mode(path) & 0o077, 0, "{}", path.display());
        }
        assert_eq!(mode(&shared), 0o750);
    }

    #[test]
    fn locate_outputs_belong_to_one_attempt() {
        let base = offline_test_args("exclusive-output").out.unwrap();
        std::fs::create_dir_all(&base).unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let claimant = || {
                barrier.wait();
                reserve_output(Some(&base), &base)
            };
            let other = scope.spawn(claimant);
            let this = claimant();
            assert_ne!(this.is_ok(), other.join().unwrap().is_ok());
        });
        assert!(!base.join(".fdop-run").exists());
        std::fs::write(base.join("result.json"), "prior answer").unwrap();
        assert!(reserve_output(Some(&base), &base).is_err());
        assert_eq!(
            std::fs::read_to_string(base.join("result.json")).unwrap(),
            "prior answer"
        );
        let other = reserve_output(None, &base).unwrap();
        assert_ne!(other.path, base);
        assert_eq!(other.partial_output(), None);
        std::fs::write(other.path.join("partial"), "").unwrap();
        assert_eq!(other.partial_output(), Some(other.path.as_path()));
        assert_ne!(reserve_output(None, &base).unwrap().path, other.path);
    }

    #[test]
    fn publish_result_only_after_required_reports() {
        let base = offline_test_args("report-commit").out.unwrap();
        for artifact in [
            "report.md",
            "report.html",
            "candidates.csv",
            "result.json.partial",
        ] {
            let dir = base.join(artifact);
            std::fs::create_dir_all(dir.join(artifact)).unwrap();
            let error = publish_report(&dir, &ReportInput::default(), || Ok(())).unwrap_err();
            assert!(error.contains(artifact), "{error}");
            assert!(!dir.join("result.json").exists());
        }
        let output = reserve_output(None, &base.join("complete")).unwrap();
        let dir = &output.path;
        publish_report(dir, &ReportInput::default(), || Ok(())).unwrap();
        let result: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("result.json")).unwrap()).unwrap();
        assert!(result["answer"].is_object());
        assert!(!dir.join("result.json.partial").exists());
    }

    #[test]
    fn source_change_during_report_publication_withholds_all_completed_formats() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("recording.wav");
        for (phase, witness) in [("rendering", "result.json.partial"), ("installing", "report.html")] {
            std::fs::write(&source, b"original recording").unwrap();
            let expected = recording_revision(&source, None).unwrap();
            let out = root.path().join(phase);
            std::fs::create_dir(&out).unwrap();
            let error = publish_report(&out, &ReportInput::default(), || {
                if out.join(witness).exists() {
                    std::fs::write(&source, b"changed").unwrap();
                }
                recording_revision(&source, Some(&expected)).map(|_| ())
            }).unwrap_err();
            assert!(error.contains("input changed during locate"), "{error}");
            for name in ["result.json", "report.md", "report.html", "candidates.csv"] {
                assert!(!out.join(name).exists(), "{phase}: {name}");
            }
        }
    }

    fn cache_test_day(
        a: &LocateArgs,
        bbox: BBox,
        day: Ymd,
        legs: Vec<fdop_types::store::FlightLeg>,
    ) {
        use fdop_types::store::{StoreMeta, TrackStore};
        let (bbox, key) = fdop_data::fetch::bbox_key(&bbox);
        let start = unix_from_utc(day.0, day.1, day.2, 0, 0, 0.0);
        TrackStore {
            meta: StoreMeta {
                version: 1,
                bbox,
                t_start: start - 3600.0,
                t_end: start + 86_400.0 + 3600.0,
                geoid_n_m: fdop_data::geoid::DEFAULT_GEOID_M,
                sources: vec!["synthetic".into()],
                stats: json!({"include_jets": a.include_jets}),
                created_unix: start,
            },
            legs,
        }
        .save(
            &a.cache
                .join("adsb")
                .join(format!("{:04}-{:02}-{:02}", day.0, day.1, day.2))
                .join(format!(
                    "prod+mlatonly{}_{key}.fdtrk",
                    if a.include_jets { "+jets" } else { "" }
                )),
        )
        .unwrap();
    }

    #[test]
    fn cached_catalogue_retains_a_turn_entering_between_outside_reports() {
        use fdop_types::geo::{Enu, geodetic_to_ecef};
        use fdop_types::store::{FlightLeg, TrackPoint, alt_src};

        let a = offline_test_args("corner-turn-catalogue");
        let enu = Enu::new(0.0, 0.0, 0.0);
        let region = BBox::new(0.0, 0.0, 0.01, 0.01);
        let start = unix_from_utc(2026, 9, 8, 12, 0, 0.0);
        let duration = 900.0 * std::f64::consts::FRAC_PI_2 / 50.0;
        // A quarter-circle around (-500,-500) enters the region, but its
        // endpoint chord x+y=-100 misses the corner. Supply observed tangents;
        // the ordinary track builder must independently accept their motion.
        let points = [
            (0.0, [-500.0, 400.0, 1000.0], [50.0, 0.0, 0.0]),
            (duration, [400.0, -500.0, 1000.0], [0.0, -50.0, 0.0]),
        ]
        .into_iter()
        .map(|(dt, position, velocity)| {
            let (lat, lon, height) = enu.to_geodetic(position);
            let local_velocity =
                Enu::new(lat, lon, 0.0).vec_from_ecef(enu.vec_to_ecef(velocity));
            TrackPoint {
                t: start + dt,
                lat,
                lon,
                alt_m: height as f32,
                gs_mps: local_velocity[0].hypot(local_velocity[1]) as f32,
                track_deg: local_velocity[0]
                    .atan2(local_velocity[1])
                    .to_degrees()
                    .rem_euclid(360.0) as f32,
                vrate_mps: local_velocity[2] as f32,
                alt_src: alt_src::GEOM,
                flags: 0,
            }
        })
        .collect::<Vec<_>>();
        assert!(points.iter().all(|p| !region.contains(p.lat, p.lon)));
        assert!(!region.intersects_timed_segment(
            (points[0].t, points[0].lat, points[0].lon),
            (points[1].t, points[1].lat, points[1].lon),
            (start, start + duration),
        ));
        let leg = FlightLeg {
            key: "synthetic-corner-turn".into(),
            icao: "000001".into(),
            reg: String::new(),
            typ: "C172".into(),
            source: "synthetic".into(),
            engine: fdop_types::engine::EngineClass::Piston,
            points,
        };
        cache_test_day(
            &a,
            BBox::new(-0.05, -0.05, 0.05, 0.05),
            (2026, 9, 8),
            vec![leg.clone()],
        );
        let middle = start + duration / 2.0;
        for (t_start, t_end) in [
            (start, start + duration),
            (middle - 0.5, middle + 0.5),
            (middle, middle),
        ] {
            let spec = fdop_data::IngestSpec {
                bbox: region,
                t_start,
                t_end,
                geoid_n_m: fdop_data::geoid::DEFAULT_GEOID_M,
                keep_unknown: true,
                include_jets: false,
            };
            let opts = fdop_data::FetchOptions {
                offline: true,
                ..Default::default()
            };
            // Reuse a wider processed day, then apply the final exact request crop.
            let store = fdop_data::fetch_window(&spec, &a.cache, &opts).unwrap();
            assert_eq!(store.legs.len(), 1);
            assert_eq!(store.legs[0].points, leg.points);
            let models = build_track_models(&store, false);
            assert_eq!(models.len(), 1);
            let model = &models[0];
            assert_eq!(model.reported_vel_frac, 1.0);
            let local = enu.from_ecef(model.pos_at(middle));
            let expected = -50.0 + 50.0 * duration / 8.0;
            assert!((local[0] - expected).abs() < 0.01, "{local:?}");
            assert!((local[1] - expected).abs() < 0.01, "{local:?}");
            let (lat, lon, _) = fdop_types::geo::ecef_to_geodetic(model.pos_at(middle));
            assert!(region.contains(lat, lon));
            let observer = geodetic_to_ecef(lat, lon, fdop_types::MIC_HEIGHT_M);
            let cpa = model.cpa_near(observer, middle, duration).unwrap();
            assert!(cpa.interior);
            assert!((cpa.t_e - middle).abs() < 0.01);
            assert!(
                model.gap_at(cpa.t_e)
                    <= SearchParams::new(start, start, duration, region).max_gap_s
            );
            let prop = track::Prop::still(343.0);
            let received = cpa.t_e + prop.travel(cpa.rv, cpa.d);
            let (emitted, distance, ratio) =
                model.solve_emission_p(received, observer, &prop, None).unwrap();
            assert!((emitted - cpa.t_e).abs() < 1e-5);
            assert!((distance - cpa.d).abs() < 0.01);
            assert!((ratio - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn archive_catalogue_expands_for_retarded_trace_support() {
        let region = BBox::new(40.875466, -73.525951, 40.877466, -73.523951);
        let mut event = search::SearchEvent {
            id: "archive-support".into(),
            t_rec: 400.0,
            t_tol: 3.0,
            v_gate: [190.0, 210.0 + MAX_WIND_GATE_ALLOWANCE_MPS],
            d_gate: [12_000.0, 18_750.0],
            f0: 112.0,
            f0_tol: 4.5,
            sigma_hz: 0.25,
            n_eff: 50.0,
            quality: 100.0,
            misfit: false,
            c_fit: 343.0,
            tr_t: vec![390.0, 410.0],
            tr_f: vec![115.0, 109.0],
            q_t: Vec::new(),
            q_f: Vec::new(),
        };
        let old = region.padded_km(33.75);
        assert_eq!(
            search_data_bounds(region, std::slice::from_ref(&event), Some(343.0)),
            (18_750.0, old)
        );
        event.tr_t = vec![100.0, 700.0];
        let radius = event.catalogue_radius_m().unwrap();
        let (distance, bbox) =
            search_data_bounds(region, std::slice::from_ref(&event), Some(343.0));
        assert_eq!(distance, 18_750.0, "terrain keeps its CPA footprint");
        assert_eq!(bbox, region.padded_km(radius / 1000.0));
        assert!(radius > 100_000.0 && bbox.south < old.south && bbox.east > old.east);
        // A synthetic origin keeps one-ULP padding changes observable. Outward
        // rounding of an immediately colder certificate must not enlarge the
        // nonempty trace's existing catalogue or alter its cache footprint.
        let origin = BBox::new(-0.001, -0.001, 0.001, 0.001);
        let original = (distance, origin.padded_km(radius / 1000.0));
        for c_max in [None, Some(300.0), Some(343.0_f64.next_down()), Some(343.0)] {
            assert_eq!(
                search_data_bounds(origin, std::slice::from_ref(&event), c_max),
                original
            );
        }
        event.v_gate[1] -= MAX_WIND_GATE_ALLOWANCE_MPS;
        assert!(radius > event.catalogue_radius_m().unwrap());
        event.tr_t.push(f64::NAN);
        assert_eq!(
            search_data_bounds(region, std::slice::from_ref(&event), Some(343.0)),
            (18_750.0, old)
        );
    }

    #[test]
    fn archive_catalogue_retains_sources_before_the_fixed_time_padding() {
        use fdop_types::geo::Enu;
        use fdop_types::store::{FlightLeg, TrackPoint, alt_src};

        let (lat, lon) = (40.876466, -73.524951);
        let region = BBox::new(lat - 0.001, lon - 0.001, lat + 0.001, lon + 0.001);
        let enu = Enu::new(lat, lon, fdop_types::MIC_HEIGHT_M);
        let day = unix_from_utc(2026, 9, 8, 0, 0, 0.0);
        let start = day + 1300.0;
        let (c, speed, distance, centre) = (343.0_f64, 300.0_f64, 15_000.0_f64, 300.0);
        let offsets = [-1800.0, -1200.0, -600.0, 0.0, 600.0];
        let mut event = search::SearchEvent {
            id: "early-emission".into(),
            t_rec: centre + distance / c,
            t_tol: 3.0,
            v_gate: [280.0, 320.0],
            d_gate: [12_000.0, 18_750.0],
            f0: 112.0,
            f0_tol: 4.5,
            sigma_hz: 0.25,
            n_eff: 20.0,
            quality: 10.0,
            misfit: false,
            c_fit: c,
            tr_t: offsets
                .iter()
                .map(|&tau| centre + tau + distance.hypot(speed * tau) / c)
                .collect(),
            tr_f: Vec::new(),
            q_t: Vec::new(),
            q_f: Vec::new(),
        };
        assert!(event.tr_t.iter().all(|&t| (0.0..1500.0).contains(&t)));
        let (_, bbox) = search_data_bounds(region, std::slice::from_ref(&event), Some(c));
        let window = PublishedWindow {
            clock: (start, start),
            adsb_end: f64::INFINITY,
            pending: Vec::new(),
            omitted_starts: None,
        };
        let spec = window.track_spec(
            bbox,
            1500.0,
            fdop_data::geoid::DEFAULT_GEOID_M,
            false,
            std::slice::from_ref(&event),
        );
        let source = start + centre + offsets[0];
        assert!(source < start - 1200.0);
        assert!(spec.t_start < source - 300.0);
        assert_eq!(
            fdop_data::fetch::utc_days(spec.t_start, spec.t_end),
            vec![(2026, 9, 7), (2026, 9, 8)]
        );
        let legacy = fdop_data::IngestSpec {
            t_start: start - 1200.0,
            ..spec
        };
        let leg = FlightLeg {
            key: "early-emission".into(),
            icao: "000001".into(),
            reg: String::new(),
            typ: "C172".into(),
            source: "synthetic".into(),
            engine: fdop_types::engine::EngineClass::Piston,
            points: (0..=150)
                .map(|i| {
                    let tau = -2100.0 + 20.0 * f64::from(i);
                    let cross_track = (distance * distance - 1000.0_f64.powi(2)).sqrt();
                    let (lat, lon, alt) = enu.to_geodetic([speed * tau, cross_track, 1000.0]);
                    TrackPoint {
                        t: start + centre + tau,
                        lat,
                        lon,
                        alt_m: alt as f32,
                        gs_mps: f32::NAN,
                        track_deg: f32::NAN,
                        vrate_mps: f32::NAN,
                        alt_src: alt_src::GEOM,
                        flags: 0,
                    }
                })
                .collect(),
        };
        let a = offline_test_args("early-emission-catalogue");
        cache_test_day(&a, bbox, (2026, 9, 8), vec![leg]);
        let opts = fdop_data::FetchOptions {
            offline: true,
            ..Default::default()
        };
        let old = fdop_data::fetch_window(&legacy, &a.cache, &opts).unwrap();
        assert!(
            !old.legs
                .iter()
                .flat_map(|l| &l.points)
                .any(|p| p.t == source)
        );
        // The earlier day is required by the actual fetch, not just its log message.
        let missing = fdop_data::fetch_window(&spec, &a.cache, &opts).unwrap_err();
        assert!(
            missing
                .to_string()
                .contains("2026-09-07 (offline, not cached)")
        );
        cache_test_day(&a, bbox, (2026, 9, 7), Vec::new());
        let retained = fdop_data::fetch_window(&spec, &a.cache, &opts).unwrap();
        assert!(
            retained
                .legs
                .iter()
                .flat_map(|l| &l.points)
                .any(|p| p.t == source)
        );

        // The ordinary footprint and invalid/unbounded-trace fallback are unchanged.
        assert_eq!(trace_catalogue_start(start, &[]), start - 1200.0);
        event.tr_t = vec![event.t_rec - 10.0, event.t_rec + 10.0];
        assert_eq!(
            trace_catalogue_start(start, std::slice::from_ref(&event)),
            start - 1200.0
        );
        event.tr_t.push(f64::NAN);
        assert_eq!(
            trace_catalogue_start(start, std::slice::from_ref(&event)),
            start - 1200.0
        );
    }

    #[test]
    fn archive_catalogue_scales_each_fit_without_shrinking_existing_coverage() {
        let region = BBox::new(40.875466, -73.525951, 40.877466, -73.523951);
        let event = search::SearchEvent {
            id: "catalogue-medium".into(),
            t_rec: 180.0,
            t_tol: 3.0,
            v_gate: [90.0, 110.0],
            d_gate: [200.0, 6000.0],
            f0: 112.0,
            f0_tol: 4.5,
            sigma_hz: 0.25,
            n_eff: 20.0,
            quality: 10.0,
            misfit: false,
            c_fit: 343.0,
            tr_t: Vec::new(),
            tr_f: Vec::new(),
            q_t: Vec::new(),
            q_f: Vec::new(),
        };
        let original = (6000.0, region.padded_km(21.0));
        for c_max in [
            None,
            Some(300.0),
            Some(343.0),
            Some(0.0),
            Some(-1.0),
            Some(f64::NAN),
            Some(f64::INFINITY),
        ] {
            assert_eq!(
                search_data_bounds(region, std::slice::from_ref(&event), c_max),
                original
            );
        }
        for c_fit in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let mut invalid = event.clone();
            invalid.c_fit = c_fit;
            assert_eq!(
                search_data_bounds(region, std::slice::from_ref(&invalid), Some(365.0)),
                original
            );
        }
        assert_eq!(
            search_data_bounds(region, &[], Some(365.0)),
            (5000.0, region.padded_km(20.0))
        );

        // A smaller fitted range can require the larger physical footprint when
        // the events were fitted at different sound speeds. Scale before taking maxima.
        let mut colder_fit = event.clone();
        colder_fit.c_fit = 300.0;
        colder_fit.d_gate[1] = 5500.0;
        let events = [event, colder_fit];
        let (distance, bbox) = search_data_bounds(region, &events, Some(365.0));
        let expected = 5500.0 * 365.0 / 300.0;
        assert!((distance - expected).abs() < 1e-8);
        assert!(distance > 6000.0 * 365.0 / 343.0);
        assert_eq!(bbox, region.padded_km(distance / 1000.0 + 15.0));
        assert_eq!(search_data_bounds(region, &events, Some(300.0)), original);
    }

    #[test]
    fn archive_catalogue_retains_physical_sources_in_a_warmer_medium() {
        assert_warm_catalogue_retains_sources(365.0, Some(365.0));
    }

    #[test]
    fn recovered_hourly_weather_retains_physical_catalogue_support() {
        let day = fdop_types::time::unix_from_utc(2026, 9, 8, 0, 0, 0.0);
        let cache = offline_test_args("hourly-catalogue").cache;
        std::fs::create_dir_all(cache.join("weather")).unwrap();
        let mut vars = "temperature_2m,relative_humidity_2m,wind_speed_10m,wind_direction_10m,surface_pressure".to_string();
        let mut hourly = json!({
            "time": [day as i64, day as i64 + 3600],
            "temperature_2m": [45.0, 45.0],
            "relative_humidity_2m": [30.0, 30.0],
            "surface_pressure": [1013.0, 1013.0],
            "wind_speed_10m": [0.0, 0.0],
            "wind_direction_10m": [270.0, 270.0],
        });
        for p in [925, 850, 700, 500, 300] {
            vars.push_str(&format!(
                ",temperature_{p}hPa,wind_speed_{p}hPa,wind_direction_{p}hPa"
            ));
            hourly[format!("temperature_{p}hPa")] = json!([45.0, 45.0]);
            hourly[format!("wind_speed_{p}hPa")] = json!([0.0, 0.0]);
            hourly[format!("wind_direction_{p}hPa")] = json!([270.0, 270.0]);
        }
        // Every cell is incomplete, but each hourly bracket has two observed
        // columns. Constant thermodynamics give an independent physical speed.
        let cells: Vec<_> = (0..4)
            .map(|i| {
                let mut cell = json!({"elevation": 0.0, "hourly": hourly.clone()});
                cell["hourly"]["temperature_2m"][i % 2] = serde_json::Value::Null;
                cell
            })
            .collect();
        let url = format!(
            "{}?latitude=-0.001,-0.001,0.001,0.001&longitude=-0.001,0.001,-0.001,0.001&start_date=2026-09-08&end_date=2026-09-08&hourly={vars}&wind_speed_unit=ms&timeformat=unixtime&timezone=GMT",
            fdop_data::weather::OM_HIST_FORECAST,
        );
        let key = url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        std::fs::write(
            cache.join("weather").join(format!("{key:016x}.json")),
            serde_json::to_vec(&cells).unwrap(),
        )
        .unwrap();
        let weather = fdop_data::fetch_atmosphere(
            &BBox::new(-0.001, -0.001, 0.001, 0.001),
            day + 900.0,
            day + 2700.0,
            &cache,
            true,
        );
        assert!(weather.winds_aloft);
        assert!(weather.atmo.describe().contains("partial hourly grid"));
        let c = fdop_types::atmo::sound_speed(45.0, 0.3);
        let medium = weather.atmo.medium(0.0, 0.0, day + 1800.0, 1.5, 1000.0);
        assert!((medium.c - c).abs() < 1e-10);
        assert_warm_catalogue_retains_sources(c, catalogue_sound_speed(&*weather.atmo));
    }

    fn assert_warm_catalogue_retains_sources(c: f64, c_max: Option<f64>) {
        use fdop_types::geo::Enu;
        use fdop_types::store::{FlightLeg, StoreMeta, TrackPoint, TrackStore, alt_src};

        let (lat, lon) = (0.0, 0.0);
        let region = BBox::new(lat - 0.001, lon - 0.001, lat + 0.001, lon + 0.001);
        let enu = Enu::new(lat, lon, fdop_types::MIC_HEIGHT_M);
        let (c_fit, speed, distance, height) = (343.0, 200.0, 15_000.0_f64, 1000.0_f64);
        let cross_track = (distance * distance - height * height).sqrt();
        let emission_offsets = [-600.0, -300.0, -80.0, 0.0, 80.0, 300.0, 600.0];
        let mut event = search::SearchEvent {
            id: "warm-catalogue".into(),
            t_rec: 1000.0 + distance / c,
            t_tol: 0.0,
            v_gate: [speed * c_fit / c; 2],
            d_gate: [distance * c_fit / c; 2],
            f0: 112.0,
            f0_tol: 4.5,
            sigma_hz: 0.25,
            n_eff: 20.0,
            quality: 10.0,
            misfit: false,
            c_fit,
            tr_t: Vec::new(),
            tr_f: Vec::new(),
            q_t: Vec::new(),
            q_f: Vec::new(),
        };
        // Emit from physical positions, then propagate to the observer. Uniform
        // still-air scaling gives an exact fit at c_fit without using a fitted
        // inverse-time root to manufacture the required archive positions.
        for tau in emission_offsets {
            let range = distance.hypot(speed * tau);
            event.tr_t.push(1000.0 + tau + range / c);
            event
                .tr_f
                .push(112.0 / (1.0 + speed * speed * tau / (c * range)));
        }
        let (_, old_box) =
            search_data_bounds(region, std::slice::from_ref(&event), Some(c_fit));
        let (physical_cpa, warm_box) =
            search_data_bounds(region, std::slice::from_ref(&event), c_max);
        assert!((physical_cpa - distance).abs() < 1e-8);

        let full = TrackStore {
            meta: StoreMeta {
                version: 1,
                bbox: region.padded_km(250.0),
                t_start: 0.0,
                t_end: 2000.0,
                geoid_n_m: 0.0,
                sources: vec!["synthetic".into()],
                stats: json!({}),
                created_unix: 0.0,
            },
            legs: vec![FlightLeg {
                key: "warm-catalogue".into(),
                icao: "000001".into(),
                reg: String::new(),
                typ: "C172".into(),
                source: "synthetic".into(),
                engine: fdop_types::engine::EngineClass::Piston,
                points: (0..=700)
                    .map(|i| {
                        let tau = -700.0 + 2.0 * f64::from(i);
                        let (lat, lon, altitude) =
                            enu.to_geodetic([speed * tau, cross_track, height]);
                        TrackPoint {
                            t: 1000.0 + tau,
                            lat,
                            lon,
                            alt_m: altitude as f32,
                            gs_mps: f32::NAN,
                            track_deg: f32::NAN,
                            vrate_mps: f32::NAN,
                            alt_src: alt_src::GEOM,
                            flags: 0,
                        }
                    })
                    .collect(),
            }],
        };
        let old = full.filtered(&old_box, 0.0, 2000.0);
        let retained = full.filtered(&warm_box, 0.0, 2000.0);
        assert_eq!(old.legs.len(), 1);
        assert_eq!(retained.legs.len(), 1);
        for tau in emission_offsets {
            let (lat, lon, _) = enu.to_geodetic([speed * tau, cross_track, height]);
            assert!(warm_box.contains(lat, lon));
            assert!(retained.legs[0].points.iter().any(|p| p.t == 1000.0 + tau));
            if tau.abs() == 600.0 {
                assert!(!old_box.contains(lat, lon));
                assert!(
                    !old.legs[0].points.iter().any(|p| p.t == 1000.0 + tau),
                    "even interpolation neighbours cannot restore the cropped source"
                );
            }
        }
    }

    #[test]
    fn archive_catalogue_keeps_wide_distance_gates_and_track_support() {
        use fdop_types::geo::{Enu, geodetic_to_ecef};
        use fdop_types::store::{FlightLeg, TrackPoint, alt_src};

        let (lat, lon) = (40.876466, -73.524951);
        let region = BBox::new(lat - 0.001, lon - 0.001, lat + 0.001, lon + 0.001);
        let mut event = search::SearchEvent {
            id: "synthetic".into(),
            t_rec: 180.0,
            t_tol: 3.0,
            v_gate: [90.0, 110.0],
            d_gate: [200.0, 5000.0],
            f0: 100.0,
            f0_tol: 4.0,
            sigma_hz: 0.12,
            n_eff: 20.0,
            quality: 100.0,
            misfit: false,
            c_fit: 343.0,
            tr_t: Vec::new(),
            tr_f: Vec::new(),
            q_t: Vec::new(),
            q_f: Vec::new(),
        };
        assert_eq!(
            search_data_bounds(region, &[], Some(343.0)),
            (5000.0, region.padded_km(20.0))
        );
        // Ordinary requests retain the previous minimum range and padding exactly.
        for upper in [3000.0, 9000.0, 15_000.0] {
            event.d_gate[1] = upper;
            let distance = upper.max(5000.0);
            assert_eq!(
                search_data_bounds(region, std::slice::from_ref(&event), Some(343.0)),
                (distance, region.padded_km(distance / 1000.0 + 15.0))
            );
        }

        // A quality-passing 25 km fit has at least a 31.25 km generous upper gate; a
        // severe model warning raises that floor to 43.75 km. Neither is a 30 km gate.
        for upper in [31_250.0, 43_750.0] {
            event.d_gate[1] = upper;
            let (distance, fetch_box) =
                search_data_bounds(region, std::slice::from_ref(&event), Some(343.0));
            assert_eq!(distance, upper);
            assert_eq!(fetch_box, region.padded_km(upper / 1000.0 + 15.0));
            let a = offline_test_args("wide-distance-catalogue");
            let day = unix_from_utc(2026, 9, 8, 0, 0, 0.0);
            let start = day + 43_200.0;
            let cpa_time = start + 60.0;
            let enu = Enu::new(lat, lon, fdop_types::MIC_HEIGHT_M);
            let leg = |icao: &str, north: f64| FlightLeg {
                key: format!("synthetic_{icao}"),
                icao: icao.into(),
                reg: String::new(),
                typ: "C172".into(),
                source: "synthetic".into(),
                engine: fdop_types::engine::EngineClass::Piston,
                points: [-60.0, 0.0, 60.0]
                    .into_iter()
                    .map(|dt| {
                        let (lat, lon, alt) = enu.to_geodetic([100.0 * dt, north, 1000.0]);
                        TrackPoint {
                            t: cpa_time + dt,
                            lat,
                            lon,
                            alt_m: alt as f32,
                            gs_mps: f32::NAN,
                            track_deg: f32::NAN,
                            vrate_mps: f32::NAN,
                            alt_src: alt_src::GEOM,
                            flags: 0,
                        }
                    })
                    .collect(),
            };
            let near = leg("000001", upper - 250.0);
            cache_test_day(
                &a,
                region.padded_km(100.0),
                (2026, 9, 8),
                vec![near, leg("000002", 80_000.0)],
            );
            let window = PublishedWindow {
                clock: (start, start),
                adsb_end: day + 86_400.0,
                pending: Vec::new(),
                omitted_starts: None,
            };
            let spec = window.track_spec(
                fetch_box,
                300.0,
                fdop_data::geoid::DEFAULT_GEOID_M,
                false,
                &[],
            );
            let opts = fdop_data::FetchOptions {
                offline: true,
                ..Default::default()
            };
            // Exercise cache scanning, aircraft selection, final slicing and interpolation.
            let store = fdop_data::fetch_window(&spec, &a.cache, &opts).unwrap();
            assert_eq!(
                store.legs.len(),
                1,
                "the distant control must remain excluded"
            );
            assert_eq!(store.legs[0].icao, "000001");
            let models = track::build(&store.legs[0], &track::BuildParams::default());
            assert_eq!(models.len(), 1);
            assert_eq!(
                models[0].t,
                vec![cpa_time - 60.0, cpa_time, cpa_time + 60.0]
            );
            let observer = geodetic_to_ecef(lat, lon, fdop_types::MIC_HEIGHT_M);
            let cpa = models[0].cpa_near(observer, cpa_time, 60.0).unwrap();
            assert!(cpa.interior);
            assert!(cpa.d > 30_000.0 && cpa.d <= event.d_gate[1], "{cpa:?}");
            assert!(
                models[0].gap_at(cpa.t_e)
                    <= SearchParams::new(start, start, 300.0, region).max_gap_s
            );
            let legacy = fdop_data::IngestSpec {
                bbox: region.padded_km(30.0),
                ..spec
            };
            assert!(
                fdop_data::fetch_window(&legacy, &a.cache, &opts)
                    .unwrap()
                    .legs
                    .is_empty(),
                "the old catalogue bound discarded this permitted pass"
            );
        }
    }

    fn catalogue_hidden_short_pass_case(
        start: f64,
    ) -> (Vec<f32>, Vec<track::TrackModel>, SearchParams) {
        use fdop_types::atmo::{Atmosphere, StandardAtmosphere};
        use fdop_types::geo::{Enu, ecef_to_geodetic, m_per_deg};

        // This brief interior fast pass and its quiet 450 Hz companion are the
        // existing short-window second-aircraft case. The separate 650 Hz pass
        // is audible but absent from the catalogue: its accepted ordinary fit
        // stops early recovery before the useful short survey is attempted.
        let fast = (83.0, 245.0, 700.0, 79.37);
        let ordinary = (450.0, 90.0, 900.0, 40.13);
        let mut x = fast_recording(180, fast, 0.32);
        for (i, sample) in x.iter_mut().enumerate() {
            let t = i as f64 / 4000.0;
            for (f0, speed, distance, heard, amplitude) in [
                (ordinary.0, ordinary.1, ordinary.2, ordinary.3, 0.04),
                (650.0, 90.0, 900.0, 130.13, 0.12),
            ] {
                let tau =
                    physics::retarded_tau(t, heard - distance / 343.0, speed, distance, 343.0);
                let range = physics::cv_radial(tau, speed, distance).0;
                *sample += (amplitude * distance / range * (std::f64::consts::TAU * f0 * tau).sin())
                    as f32;
            }
        }
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, fdop_types::MIC_HEIGHT_M);
        let atmo = StandardAtmosphere::new(15.0, 0.0, 0.5);
        let mut tracks = Vec::new();
        for (index, (key, pass)) in [("ordinary", ordinary), ("short", fast)]
            .into_iter()
            .enumerate()
        {
            let height = 500.0;
            let mut cross = (pass.2 * pass.2 - height * height).sqrt();
            let mut c = 343.0;
            for _ in 0..4 {
                let p0 = if index == 0 {
                    [0.0, cross, height]
                } else {
                    [cross, 0.0, height]
                };
                let (_, _, z) = ecef_to_geodetic(enu.to_ecef(p0));
                c = atmo.medium(lat, lon, start, fdop_types::MIC_HEIGHT_M, z).c;
                cross = ((pass.2 * c / 343.0).powi(2) - height * height).sqrt();
            }
            let (position, velocity) = if index == 0 {
                ([0.0, cross, height], [pass.1 * c / 343.0, 0.0, 0.0])
            } else {
                ([cross, 0.0, height], [0.0, pass.1 * c / 343.0, 0.0])
            };
            let mut tr = track::straight_track(
                &enu,
                position,
                velocity,
                start + pass.3 - pass.2 / 343.0,
                start - 200.0,
                start + 380.0,
                2.0,
            );
            tr.key = key.into();
            tr.icao = format!("00001{index}");
            tracks.push(tr);
        }
        let (mlat, mlon) = m_per_deg(lat);
        let p = SearchParams::new(
            start,
            start,
            180.0,
            BBox::new(
                lat - 40.0 / mlat,
                lon - 40.0 / mlon,
                lat + 40.0 / mlat,
                lon + 40.0 / mlon,
            ),
        );
        (x, tracks, p)
    }

    #[test]
    fn unused_short_survey_supplies_a_catalogued_pair() {
        use fdop_types::atmo::StandardAtmosphere;
        use fdop_types::geo::haversine_m;

        let (x, tracks, p) = catalogue_hidden_short_pass_case(0.0);
        let dp = DetectParams::default();
        let (ls, _) = detect::survey(&x, 4000, &dp).unwrap();
        let (ordinary_detections, cut, proposals) = detect::detect_counted_with_budget(&ls, &dp);
        drop(ls);
        assert_eq!(cut, 0);
        let mut measured = measure_recording(&x, 4000, &Log::new(false), None).unwrap();
        assert_eq!(
            serde_json::to_value(&measured.detections).unwrap(),
            serde_json::to_value(&ordinary_detections).unwrap()
        );
        assert!(
            measured
                .detections
                .iter()
                .all(|d| (d.f0 / 83.0).ln().abs() > 0.12 || (d.t0r - 79.37).abs() > 20.0),
            "{:?}",
            measured.detections
        );
        let before = search::independent_measured_events(&measured.events, 10.0);
        assert_eq!(before.len(), 2, "{before:?}");
        for f0 in [450.0, 650.0] {
            assert!(before.iter().any(|e| (e.f0 - f0).abs() < 0.3), "{before:?}");
        }
        assert_eq!(measured.next_recovery_stage, 0);
        assert_eq!(measured.remaining_candidates, proposals);
        let atmo = StandardAtmosphere::new(15.0, 0.0, 0.5);
        let dem = fdop_types::FlatElevation(0.0);
        let input = |events, detections: &[Detection]| SearchInputs {
            events,
            tracks: &tracks,
            heard_times: detections.iter().map(|d| d.t0r).collect(),
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let mut history = Vec::new();
        let refused = search_with_work_history(
            &input(before, &measured.detections),
            &p,
            &mut history,
            &|_| {},
        );
        assert!(refused.candidates.is_empty());
        assert!(refused.funnel.truncated.is_empty());
        if deferred_siblings_available(&measured) {
            assert_eq!(
                measure_deferred_siblings(&x, 4000, &mut measured, &Log::new(false), None).unwrap(),
                0
            );
        }
        assert_eq!(
            search::independent_measured_events(&measured.events, 10.0).len(),
            2
        );
        let old_events = serde_json::to_value(&measured.events).unwrap();
        let old_detections = serde_json::to_value(&measured.detections).unwrap();
        let first_event = measured.events.len();
        let first_detection = measured.detections.len();
        assert!(deferred_surveys_available(&measured));
        {
            // A real missed pass does not authorize restarting the detector's
            // original proposal allowance after it has been consumed.
            let mut exhausted = measured.clone();
            exhausted.remaining_candidates = 0;
            assert_eq!(
                measure_deferred_surveys(&x, 4000, &mut exhausted, &Log::new(true), None).unwrap(),
                0
            );
            assert_eq!(exhausted.next_recovery_stage, 0);
            assert_eq!(exhausted.remaining_candidates, 0);
            assert_eq!(serde_json::to_value(&exhausted.events).unwrap(), old_events);
            assert_eq!(
                serde_json::to_value(&exhausted.detections).unwrap(),
                old_detections
            );
        }
        assert!(
            measure_deferred_surveys(&x, 4000, &mut measured, &Log::new(false), None).unwrap() > 0
        );
        assert_eq!(measured.next_recovery_stage, SHORT_RECOVERY_STAGES.len());
        assert!(measured.remaining_candidates < proposals);
        assert!(!deferred_surveys_available(&measured));
        assert!(!measured.audit_limited, "{:?}", measured.warnings);
        assert!(measured.detections.len() <= dp.max_detections);
        assert_eq!(
            serde_json::to_value(&measured.events[..first_event]).unwrap(),
            old_events
        );
        assert_eq!(
            serde_json::to_value(&measured.detections[..first_detection]).unwrap(),
            old_detections
        );
        assert!(
            measured.events[first_event..]
                .iter()
                .all(|e| measured.added.contains(&e.id))
        );
        let expanded = search::independent_measured_events(&measured.events, 10.0);
        assert_eq!(expanded.len(), 3, "{expanded:?}");
        assert!(expanded.len() <= measure::MAX_MEASURED);
        let recovered = search_with_work_history(
            &input(expanded.clone(), &measured.detections),
            &p,
            &mut history,
            &|_| {},
        );
        let winner = recovered
            .candidates
            .first()
            .expect("the unused short survey restores the pair");
        let short_match = winner
            .events
            .iter()
            .find(|event| event.flight == "short")
            .unwrap();
        let short = measured
            .events
            .iter()
            .find(|event| event.id == short_match.event)
            .unwrap();
        assert_eq!(short.win_s, 1.0);
        assert_eq!(short.spec.as_ref().unwrap().meta.win_s, short.win_s);
        assert_eq!(short.fit.as_ref().unwrap().warnings.iter().filter(|warning| {
            warning.starts_with("raw-frequency calibration used a 1.00 s main window after the original 0.50 s calibration lacked observation coverage;")
        }).count(), 1);
        assert!(haversine_m(40.876466, -73.524951, winner.lat, winner.lon) < 30.0);
        assert!(winner.t_start_utc.abs() < 0.1);
        assert!(recovered.funnel.truncated.is_empty());
        assert!(recovered.funnel.joined <= p.max_quick);
        assert!(recovered.funnel.fine_scored <= p.max_fine);
        assert!(recovered.funnel.confirmed > 0 && recovered.funnel.confirmed <= p.max_confirm);
        let first_window = history[0].1.clone();
        let mut wrong = p.clone();
        wrong.start_lo += 30.0;
        wrong.start_hi += 30.0;
        let wrong_input = input(expanded.clone(), &measured.detections);
        let fresh_wrong = search::run(&wrong_input, &wrong, &|_| {});
        assert!(fresh_wrong.candidates.is_empty());
        let intervening = search_with_work_history(&wrong_input, &wrong, &mut history, &|_| {});
        assert_eq!(
            serde_json::to_value(&intervening.dump()).unwrap(),
            serde_json::to_value(&fresh_wrong.dump()).unwrap()
        );
        assert_eq!(history.len(), 2);
        assert_eq!(
            serde_json::to_value(&history[0].1).unwrap(),
            serde_json::to_value(&first_window).unwrap()
        );

        // Publication checks can revisit a previous exact clock after another
        // window. Its already spent confirmation allowance must still be spent.
        let mut exhausted = p.clone();
        exhausted.max_confirm = first_window.confirmed;
        let revisit = search_with_work_history(
            &input(expanded.clone(), &measured.detections),
            &exhausted,
            &mut history,
            &|_| {},
        );
        assert_eq!(revisit.funnel.confirmed, first_window.confirmed);
        assert!(
            revisit
                .funnel
                .truncated
                .iter()
                .any(|cut| cut.starts_with("confirmers: ") && cut.ends_with(" -> 0"))
        );
        assert!(!revisit.margin_passes(0.0));
        assert!(revisit.funnel.joined <= exhausted.max_quick);
        assert!(revisit.funnel.fine_scored <= exhausted.max_fine);
        assert!(revisit.funnel.confirmed <= exhausted.max_confirm);
        // A later attempt which has no new pair work cannot erase the earlier
        // incomplete comparison, nor add its cumulative work a second time.
        let no_pairs = input(Vec::new(), &measured.detections);
        let fresh_empty = search::run(&no_pairs, &p, &|_| {});
        assert!(fresh_empty.funnel.truncated.is_empty());
        let retained = search_with_work_history(&no_pairs, &p, &mut history, &|_| {});
        assert!(retained.candidates.is_empty());
        assert_eq!(retained.funnel.joined, revisit.funnel.joined);
        assert_eq!(retained.funnel.fine_scored, revisit.funnel.fine_scored);
        assert_eq!(retained.funnel.confirmed, revisit.funnel.confirmed);
        assert_eq!(retained.funnel.truncated, revisit.funnel.truncated);
        assert!(!retained.margin_passes(0.0));
        assert_eq!(history.len(), 2);
        for key in ["ordinary", "short"] {
            assert!(
                winner
                    .events
                    .iter()
                    .any(|e| e.flight == key && e.chi < 1.0 && e.coverage == 1.0),
                "{key}: {:?}",
                winner.events
            );
        }
    }

    fn catalogue_hidden_sibling_case(
        start: f64,
    ) -> (Vec<f32>, Vec<track::TrackModel>, SearchParams) {
        use fdop_types::atmo::{Atmosphere, StandardAtmosphere};
        use fdop_types::geo::{Enu, ecef_to_geodetic, m_per_deg};

        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, fdop_types::MIC_HEIGHT_M);
        let atmo = StandardAtmosphere::new(15.0, 0.0, 0.5);
        let mut tracks = Vec::new();
        // The stronger 200 Hz source is a real pass absent from the supplied catalogue.
        // Its near-integer tone ratio with the 400 Hz pass puts those distinct
        // observed motions in one coarse survey family, as in the earlier
        // harmonic-sibling regression. The clear third pass supplies the second
        // ordinary event, which previously prevented any sibling measurement.
        let sources = [
            (200.0, 88.0, 1492.4421390996094, 80.0, 0.15),
            (400.0, 100.0, 1492.4421390996094, 80.0, 0.075),
            (650.0, 90.0, 1000.0, 120.0, 0.25),
        ];
        let mut seed = 1789_u64;
        let x = (0..160 * 4000)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let t = i as f64 / 4000.0;
                let mut value = 0.3 * (2.0 * seed as f64 / u64::MAX as f64 - 1.0);
                for (f0, v, d, t0r, amplitude) in sources {
                    let tau = physics::retarded_tau(t, t0r - d / 343.0, v, d, 343.0);
                    let range = physics::cv_radial(tau, v, d).0;
                    value += amplitude * d / range * (std::f64::consts::TAU * f0 * tau).sin();
                }
                value as f32
            })
            .collect();
        for (index, &(_, speed, distance, t0r, _)) in sources.iter().enumerate().skip(1) {
            let height = 600.0;
            let mut cross = (distance * distance - height * height).sqrt();
            let mut c = 343.0;
            // Scaling v, d and c together preserves the synthesized retarded
            // curve exactly. Match the real offline atmosphere at this track's
            // CPA height instead of substituting a weather mock in locate.
            for _ in 0..4 {
                let p0 = if index == 1 { [0.0, cross, height] } else { [cross, 0.0, height] };
                let (_, _, z) = ecef_to_geodetic(enu.to_ecef(p0));
                c = atmo.medium(lat, lon, start, fdop_types::MIC_HEIGHT_M, z).c;
                cross = ((distance * c / 343.0).powi(2) - height * height).sqrt();
            }
            let (position, velocity) = if index == 1 {
                ([0.0, cross, height], [speed * c / 343.0, 0.0, 0.0])
            } else {
                ([cross, 0.0, height], [0.0, speed * c / 343.0, 0.0])
            };
            let mut tr = track::straight_track(
                &enu,
                position,
                velocity,
                start + t0r - distance / 343.0,
                start - 200.0,
                start + 360.0,
                2.0,
            );
            tr.key = format!("synthetic-{index}");
            tr.icao = format!("00000{index}");
            tracks.push(tr);
        }
        let (mlat, mlon) = m_per_deg(lat);
        let p = SearchParams::new(
            start,
            start,
            160.0,
            BBox::new(
                lat - 40.0 / mlat,
                lon - 40.0 / mlon,
                lat + 40.0 / mlat,
                lon + 40.0 / mlon,
            ),
        );
        (x, tracks, p)
    }

    #[test]
    fn unused_detected_sibling_supplies_a_catalogued_pair() {
        use fdop_types::atmo::StandardAtmosphere;
        use fdop_types::geo::haversine_m;

        let (x, tracks, p) = catalogue_hidden_sibling_case(0.0);
        let atmo = StandardAtmosphere::new(15.0, 0.0, 0.5);
        let dem = fdop_types::FlatElevation(0.0);
        let mut measured = measure_recording(&x, 4000, &Log::new(false), None).unwrap();
        let before = search::independent_measured_events(&measured.events, 10.0);
        assert_eq!(before.len(), 2, "{before:?}");
        for f0 in [200.0, 650.0] {
            assert!(before.iter().any(|event| (event.f0 - f0).abs() < 1.0), "{before:?}");
        }
        let heard: Vec<_> = measured.detections.iter().map(|d| d.t0r).collect();
        let input = |events| SearchInputs {
            events,
            tracks: &tracks,
            heard_times: heard.clone(),
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let refused = search::run(&input(before), &p, &|_| {});
        assert!(refused.candidates.is_empty(), "{:?}", refused.candidates);
        assert!(refused.funnel.truncated.is_empty());
        assert!(refused.funnel.joined > 0);
        let old = serde_json::to_value(&measured.events).unwrap();
        let first = measured.events.len();
        assert!(deferred_siblings_available(&measured));
        assert!(measure_deferred_siblings(&x, 4000, &mut measured, &Log::new(true), None).unwrap() > 0);
        assert_eq!(serde_json::to_value(&measured.events[..first]).unwrap(), old);
        assert!(measured.events[first..].iter().all(|event| measured.added.contains(&event.id)));
        assert!(!deferred_siblings_available(&measured));
        let expanded = search::independent_measured_events(&measured.events, 10.0);
        assert!(expanded.len() > 2, "{expanded:?}");
        assert!(expanded.len() <= measure::MAX_MEASURED);
        let recovered = search_with_previous_work(
            &input(expanded.clone()), &p, Some(&refused.funnel), &|_| {},
        );
        let winner = recovered.candidates.first().expect("the observed sibling restores the pair");
        assert!(haversine_m(40.876466, -73.524951, winner.lat, winner.lon) < 30.0);
        assert!(winner.t_start_utc.abs() < 0.1);
        for key in ["synthetic-1", "synthetic-2"] {
            assert!(winner.events.iter().any(|e| e.flight == key && e.chi < 1.0 && e.coverage == 1.0));
        }
        assert!(recovered.funnel.truncated.is_empty());
        assert!(recovered.funnel.joined <= p.max_quick);
        assert!(recovered.funnel.fine_scored <= p.max_fine);
        for quick in [true, false] {
            let mut exhausted = p.clone();
            if quick {
                exhausted.max_quick = refused.funnel.joined;
            } else {
                exhausted.max_fine = refused.funnel.fine_scored;
            }
            let limited = search_with_previous_work(
                &input(expanded.clone()), &exhausted, Some(&refused.funnel), &|_| {},
            );
            assert!(limited.candidates.is_empty());
            assert!(!limited.funnel.truncated.is_empty());
            assert!(!limited.margin_passes(0.0));
            assert!(limited.funnel.joined <= exhausted.max_quick);
            assert!(limited.funnel.fine_scored <= exhausted.max_fine);
        }
        let mut wrong = p.clone();
        wrong.start_lo += 30.0;
        wrong.start_hi += 30.0;
        assert!(search::run(&input(expanded), &wrong, &|_| {}).candidates.is_empty());
    }

    #[test]
    #[ignore = "requires ffmpeg, ffprobe and the complete offline location search"]
    fn offline_empty_search_recovers_an_unused_detected_sibling() {
        use fdop_types::geo::{Enu, ecef_to_geodetic, haversine_m};
        use fdop_types::store::{FlightLeg, TrackPoint, alt_src};
        use std::io::Write;

        let start = 1_788_895_000.0;
        let (x, tracks, p) = catalogue_hidden_sibling_case(start);
        let mut a = offline_test_args("deferred-sibling");
        a.media.set_extension("wav");
        a.dates = "2026-09-08".into();
        a.start = Some(start.to_string());
        a.clock_tol_s = 0.0;
        a.near = format!("{},{},{},{}", p.region.south, p.region.west, p.region.north, p.region.east);
        std::fs::create_dir_all(a.media.parent().unwrap()).unwrap();
        let mut wav = std::io::BufWriter::new(std::fs::File::create(&a.media).unwrap());
        let bytes = u32::try_from(x.len() * 4).unwrap();
        wav.write_all(b"RIFF").unwrap();
        wav.write_all(&(36 + bytes).to_le_bytes()).unwrap();
        wav.write_all(b"WAVEfmt ").unwrap();
        wav.write_all(&16_u32.to_le_bytes()).unwrap();
        wav.write_all(&3_u16.to_le_bytes()).unwrap();
        wav.write_all(&1_u16.to_le_bytes()).unwrap();
        wav.write_all(&4000_u32.to_le_bytes()).unwrap();
        wav.write_all(&16000_u32.to_le_bytes()).unwrap();
        wav.write_all(&4_u16.to_le_bytes()).unwrap();
        wav.write_all(&32_u16.to_le_bytes()).unwrap();
        wav.write_all(b"data").unwrap();
        wav.write_all(&bytes.to_le_bytes()).unwrap();
        for value in x { wav.write_all(&value.to_le_bytes()).unwrap(); }
        wav.flush().unwrap();
        drop(wav);
        let legs = tracks.iter().map(|tr| FlightLeg {
            key: tr.key.clone(), icao: tr.icao.clone(), reg: String::new(),
            typ: tr.typ.clone(), source: "synthetic".into(), engine: tr.engine,
            points: tr.t.iter().zip(&tr.pos).zip(&tr.vel).map(|((&t, &position), &velocity)| {
                let (lat, lon, altitude) = ecef_to_geodetic(position);
                let v = Enu::new(lat, lon, 0.0).vec_from_ecef(velocity);
                TrackPoint {
                    t, lat, lon, alt_m: altitude as f32,
                    gs_mps: v[0].hypot(v[1]) as f32,
                    track_deg: v[0].atan2(v[1]).to_degrees().rem_euclid(360.0) as f32,
                    vrate_mps: v[2] as f32, alt_src: alt_src::GEOM, flags: 0,
                }
            }).collect(),
        }).collect();
        cache_test_day(&a, p.region.padded_km(100.0), (2026, 9, 8), legs);
        let outcome = locate(&a, &Log::new(true)).unwrap();
        assert!(outcome.found, "{:?}", outcome.report.funnel);
        let answer = &outcome.report.answer;
        assert!(haversine_m(40.876466, -73.524951, answer.lat, answer.lon) < 30.0);
        let best = outcome.report.candidates.first().expect("recovered trace candidate");
        assert!((parse_iso_utc(&best.recording_start_utc).unwrap() - start).abs() < 0.1);
        assert!(outcome.report.warnings.iter().any(|w| w.contains("detected sibling") && w.contains("empty")));
    }

    #[test]
    fn offline_metadata_locates_with_only_its_archive_day() {
        offline_location_with_selected_audio(false, false, false, false, false);
    }

    #[test]
    fn selected_audio_does_not_require_the_longer_videos_unpublished_day() {
        offline_location_with_selected_audio(true, false, false, false, false);
    }

    #[test]
    fn offline_tonal_jets_locate_with_expanded_catalogue() {
        // Synthetic harmonic flyovers with jet-labelled tracks exercise policy wiring,
        // not a jet-specific acoustic model or evidence of real-recording performance.
        offline_location_with_selected_audio(false, true, false, false, false);
    }

    #[test]
    #[ignore = "requires ffmpeg, ffprobe and the complete offline location search"]
    fn offline_selected_window_recovers_original_recording_clock() {
        offline_location_with_selected_audio(false, false, true, false, false);
    }

    #[test]
    #[ignore = "requires ffmpeg, ffprobe and the complete offline location search"]
    fn offline_selected_window_with_auto_audio_recovers_original_recording_clock() {
        offline_location_with_selected_audio(false, false, true, true, false);
    }

    #[test]
    #[ignore = "requires ffmpeg, ffprobe and the complete offline location search"]
    fn offline_selected_window_recovers_location_after_downmix_failure() {
        offline_location_with_selected_audio(false, false, true, false, true);
    }

    fn offline_location_with_selected_audio(
        long_video: bool,
        include_jets: bool,
        selected_window: bool,
        auto_audio: bool,
        auto_channel: bool,
    ) {
        use fdop_types::geo::{Enu, ecef_to_geodetic, haversine_m};
        use fdop_types::store::{FlightLeg, TrackPoint, alt_src};
        assert!(!(long_video && selected_window));
        assert!(!auto_audio || selected_window);
        assert!(!auto_channel || (selected_window && !auto_audio));
        let mut a = offline_test_args(if auto_channel {
            "selected-window-failed-downmix"
        } else if auto_audio {
            "selected-window-auto-audio"
        } else if selected_window {
            "selected-window"
        } else if include_jets {
            "tonal-jets"
        } else if long_video {
            "selected-audio"
        } else {
            "metadata-locate"
        });
        a.include_jets = include_jets;
        a.auto_audio = auto_audio;
        a.auto_channel = auto_channel;
        // Generate in exactly the atmosphere an uncached offline run will use. The selftest
        // itself keeps its warm/windy atmosphere and otherwise uses this same synthesis.
        let atmo = fdop_types::atmo::StandardAtmosphere::new(15.0, 0.0, 0.5);
        let fixture =
            crate::selftest::synthesize(a.media.parent().unwrap(), &atmo, &|_| {}).unwrap();
        let original_start = if selected_window {
            a.analysis_window = AnalysisWindow {
                offset_s: 60.5,
                duration_s: Some(fixture.duration),
            };
            let start = fixture.start - a.analysis_window.offset_s;
            a.start = Some(start.to_string());
            start
        } else {
            fixture.start
        };
        let mut mux = std::process::Command::new("ffmpeg");
        mux.args(["-nostdin", "-v", "error", "-i"])
            .arg(&fixture.wav);
        let creation = if long_video {
            a.media.set_extension("mkv");
            a.start = Some(iso_utc(fixture.start));
            // Eight sparse black video frames extend into the next UTC day. The actual
            // audio remains the same 1300-second known-answer recording, copied losslessly.
            mux.args([
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=16x16:r=1/3600:d=28800",
                "-map",
                "0:a:0",
                "-map",
                "1:v:0",
                "-c:v",
                "ffv1",
            ]);
            fixture.start + 28_800.0
        } else {
            original_start
        };
        if selected_window {
            // Move only the media's origin. The original physical waveforms and
            // UTC flight tracks remain unchanged, and PCM encoding is lossless.
            if auto_channel {
                // Preserve the physical signal in channel zero, while a corrupt
                // alternate channel makes every mixed sample non-finite.
                mux.args([
                    "-af",
                    "adelay=60500:all=1,aeval=val(0)|0/0:c=stereo",
                    "-c:a",
                    "pcm_f32le",
                ]);
            } else {
                mux.args(["-af", "adelay=60500:all=1", "-c:a", "pcm_s16le"]);
            }
        } else {
            mux.args(["-c:a", "copy"]);
        }
        let mux = mux
            .arg("-metadata")
            .arg(format!("creation_time={}", iso_utc(creation)))
            .arg(&a.media)
            .output()
            .expect("ffmpeg is required by locate and the selftest");
        assert!(
            mux.status.success(),
            "{}",
            String::from_utf8_lossy(&mux.stderr)
        );
        let info = audio::probe(&a.media).unwrap();
        assert_eq!(info.creation_unix, Some(creation));
        if selected_window {
            assert!((info.duration_s - fixture.duration - 60.5).abs() < 0.001);
            let selection = if auto_channel {
                assert!(
                    audio::decode_with_selection(
                        &a.media,
                        a.analysis_window.offset_s,
                        a.analysis_window.duration_s,
                        a.sr,
                        a.audio_selection,
                    )
                    .is_err(),
                    "the downmix must fail before channel recovery"
                );
                audio::AudioSelection {
                    stream: 0,
                    channel: Some(0),
                }
            } else {
                a.audio_selection
            };
            let selected = audio::decode_with_selection(
                &a.media,
                a.analysis_window.offset_s,
                a.analysis_window.duration_s,
                a.sr,
                selection,
            )
            .unwrap();
            assert_eq!(
                selected,
                audio::decode(&fixture.wav, 0.0, None, a.sr).unwrap(),
                "selecting the delayed physical fixture must preserve every audio sample"
            );
        }
        if long_video {
            let midnight = unix_from_utc(2026, 9, 9, 0, 0, 0.0);
            assert!(fixture.start + info.duration_s > midnight, "{info:?}");
        }
        let legs = fixture
            .tracks
            .iter()
            .map(|tr| FlightLeg {
                key: tr.key.clone(),
                icao: tr.icao.clone(),
                reg: tr.reg.clone(),
                typ: if include_jets {
                    "C25B".into()
                } else {
                    tr.typ.clone()
                },
                source: "synthetic".into(),
                engine: if include_jets {
                    fdop_types::engine::EngineClass::Jet
                } else {
                    tr.engine
                },
                points: tr
                    .t
                    .iter()
                    .zip(&tr.pos)
                    .zip(&tr.vel)
                    .map(|((&t, &p), &v)| {
                        let (lat, lon, h) = ecef_to_geodetic(p);
                        let vel = Enu::new(lat, lon, 0.0).vec_from_ecef(v);
                        TrackPoint {
                            t,
                            lat,
                            lon,
                            alt_m: h as f32,
                            gs_mps: vel[0].hypot(vel[1]) as f32,
                            track_deg: vel[0].atan2(vel[1]).to_degrees().rem_euclid(360.0) as f32,
                            vrate_mps: vel[2] as f32,
                            alt_src: alt_src::GEOM,
                            flags: 0,
                        }
                    })
                    .collect(),
            })
            .collect();
        let region = parse_region(&a.near, &RegionContext::new(a.cache.clone(), false)).unwrap();
        let bbox = region.bbox.padded_km(30.0);
        cache_test_day(&a, bbox, (2026, 9, 8), legs);
        let (d0, d1) = parse_dates(&a.dates).unwrap();
        let full = PublishedWindow {
            clock: start_window(d0, d1, region.utc_offset_h),
            adsb_end: f64::INFINITY,
            pending: Vec::new(),
            omitted_starts: None,
        };
        // Prove that the old eager full-date request really cannot run from this cache.
        let full_error = fdop_data::fetch_window(
            &full.track_spec(
                bbox,
                fixture.duration,
                fdop_data::geoid::DEFAULT_GEOID_M,
                include_jets,
                &[],
            ),
            &a.cache,
            &fdop_data::FetchOptions {
                offline: true,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(
            full_error
                .to_string()
                .contains("2026-09-07 (offline, not cached)")
        );
        let outcome = if long_video {
            let now = parse_iso_utc("2026-09-09T01:00:00Z").unwrap();
            let clock = (fixture.start - a.clock_tol_s, fixture.start + a.clock_tol_s);
            // At this fixed clock the cached day has finished, but the next UTC day has
            // not. The former container-duration request really would reject the input.
            let error = published_start_window(&a, bbox, clock, info.duration_s, now, &mut Vec::new())
                .err()
                .expect("the longer container reaches an unpublished day");
            assert!(error.contains("no published day covers"), "{error}");
            locate_with_clock(&a, &Log::new(true), &|| now, false, None, &mut None).unwrap()
        } else {
            locate(&a, &Log::new(true)).unwrap()
        };
        assert_eq!(
            outcome.report.extra["media"]["decoded_duration_s"],
            json!(fixture.duration)
        );
        assert_eq!(
            outcome.report.extra["media"]["duration_s"],
            json!(info.duration_s)
        );
        assert_eq!(outcome.report.extra["audio_analysis_reused"], json!(false));
        assert_eq!(outcome.report.extra["include_jets"], json!(include_jets));
        if auto_audio {
            assert_eq!(
                outcome.report.extra["media"]["creation_time"],
                json!(info.creation_time)
            );
            assert_eq!(outcome.report.extra["media"]["audio_stream"], json!(0));
            assert_eq!(outcome.report.extra["media"]["audio_channel"], json!(null));
            let selection = &outcome.report.extra["audio_source_selection"];
            assert_eq!(selection["analysis_reused"], json!(false));
            let trials = selection["trials"].as_array().unwrap();
            assert_eq!(trials.len(), 1, "one mono source should need one assessment");
            assert_eq!(trials[0]["error"], json!(null));
            assert!(trials[0]["independent_events"].as_u64().unwrap() >= 2);
        }
        if auto_channel {
            assert_eq!(outcome.report.extra["media"]["audio_stream"], json!(0));
            assert_eq!(outcome.report.extra["media"]["audio_channel"], json!(0));
            assert_eq!(
                outcome.report.extra["media"]["creation_time"],
                json!(info.creation_time)
            );
            let selection = &outcome.report.extra["audio_channel_selection"];
            assert_eq!(selection["analysis_reused"], json!(false));
            let trials = selection["trials"].as_array().unwrap();
            assert_eq!(trials.len(), 2);
            assert_eq!(trials[0]["independent_events"], json!(null));
            assert!(trials[0]["error"].as_str().is_some());
            assert!(trials[1]["independent_events"].as_u64().unwrap() >= 2);
            assert_eq!(trials[1]["audio_channel"], json!(0));
            assert_eq!(trials[1]["error"], json!(null));
        }
        if selected_window {
            let summary = &outcome.report.extra["analysis_window"];
            assert_eq!(summary["offset_s"], 60.5);
            assert_eq!(summary["requested_duration_s"], fixture.duration);
            assert_eq!(summary["decoded_duration_s"], fixture.duration);
            assert_eq!(summary["end_s"], fixture.duration + 60.5);
            assert_eq!(summary["relative_time_origin"], "analysis_window_start");
            let saved: serde_json::Value = serde_json::from_slice(
                &std::fs::read(outcome.run_dir.join("analysis_window.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(&saved, summary);
        }
        assert_eq!(
            outcome
                .report
                .warnings
                .iter()
                .any(|w| w.starts_with("Experimental --include-jets")),
            include_jets
        );
        assert!(outcome.found, "{}", outcome.report.answer.verdict);
        let answer = &outcome.report.answer;
        // Metamorphic: moved by hours, the clock lines up no true pass, so the known answer must
        // lead its decoy clocks, whether its clock window came from --start (the long video
        // or selected window) or the file's creation_time (1300 s of audio +- 60 s, so 1 h steps).
        let decoys = answer.gates.iter().find(|g| g.0 == "decoy clocks");
        assert!(
            decoys.is_some_and(|g| g.1),
            "{} {:?}: {}",
            answer.confidence,
            decoys,
            answer.verdict
        );
        // Each decoy writes its result but no figure or map; the answer keeps its figures.
        let mut results = 0;
        for dir in std::fs::read_dir(&outcome.run_dir).unwrap() {
            let dir = dir.unwrap().path();
            if !dir
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("decoy_clock_"))
            {
                continue;
            }
            results += usize::from(dir.join("result.json").is_file());
            let report: serde_json::Value =
                serde_json::from_slice(&std::fs::read(dir.join("result.json")).unwrap()).unwrap();
            assert_eq!(report["extra"]["audio_analysis_reused"], json!(true));
            assert_eq!(report["extra"]["include_jets"], json!(include_jets));
            if auto_audio || auto_channel {
                let selection = &report["extra"][if auto_audio {
                    "audio_source_selection"
                } else {
                    "audio_channel_selection"
                }];
                assert_eq!(selection["analysis_reused"], json!(true));
                assert!(selection["trials"].as_array().unwrap().is_empty());
                assert_eq!(
                    report["extra"]["media"]["audio_channel"],
                    json!(auto_channel.then_some(0))
                );
            }
            if selected_window {
                assert_eq!(
                    report["extra"]["analysis_window"], outcome.report.extra["analysis_window"],
                    "a decoy must reuse the same selected media interval"
                );
            }
            for stage in ["decode_s", "detect_s", "measure_s"] {
                assert_eq!(report["timings"][stage], json!(0.0), "{stage}");
            }
            for file in ["detections.json", "events.json"] {
                assert_eq!(
                    std::fs::read(dir.join(file)).unwrap(),
                    std::fs::read(outcome.run_dir.join(file)).unwrap(),
                    "a shifted clock must retain the same {file}"
                );
            }
            let images: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|f| f.unwrap().path())
                .filter(|p| p.extension().is_some_and(|x| x == "png" || x == "svg"))
                .collect();
            assert!(images.is_empty(), "{}: {images:?}", dir.display());
        }
        assert_eq!(results, DECOY_CLOCKS);
        assert!(outcome.run_dir.join("survey.png").is_file());
        let svg = std::fs::read_to_string(outcome.run_dir.join("map.svg")).unwrap();
        assert!(svg.contains(&format!(">{} confidence - ", answer.confidence)));

        if long_video {
            // A borrowed recording must also reproduce a nonempty, correct search. The four
            // shifted clocks above have no true flights, so they alone cannot prove this.
            let pcm =
                audio::decode_with_selection(&a.media, 0.0, None, a.sr, a.audio_selection).unwrap();
            let measurements = measure_recording(&pcm, a.sr, &Log::new(true), None).unwrap();
            let low_band = low_band_warning(&pcm, a.sr);
            let revision = recording_revision(&a.media, None).unwrap();
            let recording = PreparedRecording {
                revision: &revision,
                info: &info,
                duration_s: pcm.len() as f64 / a.sr as f64,
                low_band_warning: low_band.as_deref(),
                measurements: &measurements,
            };
            drop(pcm);
            let mut replay = a.clone();
            replay.out = Some(a.media.parent().unwrap().join("reused-audio-control"));
            let reused = locate_with_clock(
                &replay,
                &Log::new(true),
                &unix_now,
                true,
                Some(&recording),
                &mut None,
            )
            .unwrap();
            assert!(reused.found, "{}", reused.report.answer.verdict);
            assert_eq!(reused.trace_evidence, outcome.trace_evidence);
            for file in ["detections.json", "events.json", "search.json"] {
                assert_eq!(
                    std::fs::read(reused.run_dir.join(file)).unwrap(),
                    std::fs::read(outcome.run_dir.join(file)).unwrap(),
                    "fresh and reused audio must produce identical {file}"
                );
            }
            assert_eq!(
                reused.report.extra["search_events"],
                outcome.report.extra["search_events"]
            );
            assert_eq!(reused.report.atmosphere, outcome.report.atmosphere);

            // Conversely, a fresh shifted run must equal the shared decoy, including its
            // clock-specific catalogue, atmosphere and empty search result.
            let mut fresh_decoy =
                decoy_args(&a, fixture.start, a.clock_tol_s, -7_200.0, &outcome.run_dir);
            let shared_dir = fresh_decoy.out.clone().unwrap();
            fresh_decoy.out = Some(a.media.parent().unwrap().join("fresh-decoy-control"));
            let fresh = locate_with_clock(
                &fresh_decoy,
                &Log::new(true),
                &unix_now,
                true,
                None,
                &mut None,
            )
            .unwrap();
            assert_eq!(
                std::fs::read(fresh.run_dir.join("search.json")).unwrap(),
                std::fs::read(shared_dir.join("search.json")).unwrap()
            );
            let shared: serde_json::Value =
                serde_json::from_slice(&std::fs::read(shared_dir.join("result.json")).unwrap())
                    .unwrap();
            assert_eq!(
                fresh.report.extra["search_events"],
                shared["extra"]["search_events"]
            );
            assert_eq!(json!(fresh.report.atmosphere), shared["atmosphere"]);
            assert_eq!(json!(fresh.report.warnings), shared["warnings"]);
        }
        let error = haversine_m(
            answer.lat,
            answer.lon,
            fixture.observer.0,
            fixture.observer.1,
        );
        assert!(
            error <= answer.radius_m.max(100.0),
            "{error} m, radius {} m",
            answer.radius_m
        );
        let best = &outcome.report.candidates[0];
        let clock = parse_iso_utc(&best.recording_start_utc).unwrap();
        assert!(
            (clock - original_start).abs() < 2.0,
            "clock offset {} s",
            clock - original_start
        );
        if selected_window {
            let raw: serde_json::Value = serde_json::from_slice(
                &std::fs::read(outcome.run_dir.join("search.json")).unwrap(),
            )
            .unwrap();
            let raw_clock = raw["candidates"][0]["t_start_utc"].as_f64().unwrap();
            assert!((raw_clock - fixture.start).abs() < 2.0);
            assert!(
                (raw_clock - a.analysis_window.offset_s - clock).abs() <= 0.001,
                "raw search time must name the window start, reported time the original file"
            );
            let answer_clock = raw["refine"]["t_start_utc"].as_f64().unwrap_or(raw_clock)
                - a.analysis_window.offset_s;
            assert!((answer_clock - original_start).abs() < 2.0);
            assert!(
                answer
                    .verdict
                    .contains(&format!("start {}", iso_utc(answer_clock))),
                "the answer must report the original recording clock: {}",
                answer.verdict
            );
        }
        // Unlike the direct selftest, this path reloads a merged day store, whose flight
        // keys are canonical {lowercase ICAO}_{UTC date}_{leg number} identities.
        for flight in ["a1dfeb_20260908_0", "ace391_20260908_0"] {
            assert!(
                best.matches.iter().any(|m| m.flight == flight),
                "missing {flight}"
            );
        }
        assert!(outcome.report.extra["window"].as_str().unwrap().contains(
            if long_video || selected_window {
                "--start"
            } else {
                "creation_time"
            }
        ));
        assert!(
            !outcome
                .report
                .warnings
                .iter()
                .any(|w| w.contains("full date window"))
        );
    }

    #[test]
    fn measured_footprint_rechecks_clipped_clocks_and_unavailable_metadata() {
        let a = offline_test_args("measured-footprint");
        let small = BBox::new(40.8, -73.6, 40.9, -73.5);
        let large = small.padded_km(30.0);
        cache_test_day(&a, large, (2026, 9, 8), Vec::new());
        cache_test_day(&a, small, (2026, 9, 9), Vec::new());
        let midnight = unix_from_utc(2026, 9, 9, 0, 0, 0.0);
        let full = (midnight - 1800.0, midnight + 3600.0);
        let metadata = (midnight + 2400.0, midnight + 2700.0);
        let now = midnight + 90_000.0;
        let duration = 600.0;
        let mut warnings = Vec::new();

        for hint in [None, Some(metadata)] {
            let (early, _) = first_published_window(&a, small, full, hint, duration, now, &mut warnings).unwrap();
            assert_eq!(early.clock, hint.unwrap_or(full));
            let (actual, uses_hint) = recheck_published_window(
                &early, &a, large, full, hint, duration, now, &mut warnings,
            ).unwrap().unwrap();
            assert!(!uses_hint);
            assert_eq!(actual.clock, (full.0, midnight - duration - 300.0));
            assert_eq!(actual.adsb_end, midnight - 1.0);
            assert_eq!(actual.omitted_starts, Some((actual.clock.1, full.1)));
            assert!(require_decoy_window(full, actual.clock).is_err());
            assert!(curve_match_skip_reason(&curvematch::MatchParams::default(), small, actual.clock).is_none());
            assert!(recheck_published_window(
                &actual, &a, large, full, None, duration, now, &mut warnings,
            ).unwrap().is_none());
        }
        // Only the extra catalogue padding extends into the missing day.
        let before_cutoff = (full.0, midnight - duration - 301.0);
        let padded = published_start_window(&a, large, before_cutoff, duration, now, &mut warnings).unwrap();
        assert!(!padded.pending.is_empty());
        assert_eq!(padded.clock, before_cutoff);
        assert_eq!(padded.omitted_starts, None);
        assert!(warnings.iter().any(|w| w.contains("creation_time window could not be searched")));
        let (explicit, _) = first_published_window(&a, small, metadata, None, duration, now, &mut warnings).unwrap();
        assert!(recheck_published_window(
            &explicit, &a, large, metadata, None, duration, now, &mut warnings,
        ).is_err());
    }

    #[test]
    fn unavailable_metadata_tries_published_dates_but_explicit_clocks_do_not() {
        let a = offline_test_args("metadata-pending");
        let bbox = BBox::new(40.8, -73.6, 40.9, -73.5);
        cache_test_day(&a, bbox, (2026, 9, 8), Vec::new());
        let lo = parse_iso_utc("2026-09-08T12:00:00Z").unwrap();
        let hint = parse_iso_utc("2026-09-10T12:00:00Z").unwrap();
        let now = parse_iso_utc("2026-09-10T01:00:00Z").unwrap();
        let mut warnings = Vec::new();
        let (w, metadata) = first_published_window(
            &a,
            bbox,
            (lo, hint + 60.0),
            Some((hint - 60.0, hint + 60.0)),
            600.0,
            now,
            &mut warnings,
        )
        .unwrap();
        assert!(!metadata);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("creation_time window could not be searched"))
        );
        let opts = fdop_data::FetchOptions {
            offline: true,
            ..Default::default()
        };
        let store = fdop_data::fetch_window(
            &w.track_spec(bbox, 600.0, -30.0, false, &[]),
            &a.cache,
            &opts,
        )
        .unwrap();
        assert_eq!(store.meta.stats["days"], json!(["2026-09-08"]));
        assert!(
            first_published_window(
                &a,
                bbox,
                (hint - 60.0, hint + 60.0),
                None,
                600.0,
                now,
                &mut Vec::new(),
            )
            .is_err(),
            "an explicit clock cannot widen to the earlier cached day"
        );
        // Required midnight coverage remains strict even though the next day is not cached.
        let late = parse_iso_utc("2026-09-08T23:50:00Z").unwrap();
        let w = PublishedWindow {
            clock: (late - 60.0, late + 60.0),
            adsb_end: f64::INFINITY,
            pending: Vec::new(),
            omitted_starts: None,
        };
        let error = fdop_data::fetch_window(
            &w.track_spec(bbox, 3600.0, -30.0, false, &[]),
            &a.cache,
            &opts,
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("2026-09-09 (offline, not cached)")
        );
    }

    #[test]
    fn empty_audio_skips_archives_only_when_an_independent_curve_search_is_impossible() {
        let mut a = offline_test_args("metadata-empty");
        std::fs::create_dir_all(a.media.parent().unwrap()).unwrap();
        let mux = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=4000:cl=mono",
                "-t",
                "12",
                "-c:a",
                "pcm_s16le",
                "-metadata",
                "creation_time=2026-09-08T19:16:40Z",
            ])
            .arg(&a.media)
            .output()
            .expect("ffmpeg is required by locate");
        assert!(
            mux.status.success(),
            "{}",
            String::from_utf8_lossy(&mux.stderr)
        );
        // An old, published date with an empty cache would fail if we requested any flights.
        let original_out = a.out.clone();
        let root = a.media.parent().unwrap().to_path_buf();
        let near = a.near.clone();
        for (curve_match, region, output) in [(false, near.as_str(), "trace-only"), (true, "NY", "state")] {
            a.curve_match = curve_match;
            a.near = region.into();
            a.out = Some(root.join(output));
            let outcome = locate(&a, &Log::new(true)).unwrap();
            assert!(!outcome.found);
            assert_eq!(outcome.report.answer.confidence, "none");
            assert_eq!(outcome.report.funnel["events_used"], 0);
            assert!(outcome.report.extra["flight_search_skipped"].is_string());
            for file in ["result.json", "search.json", "report.md", "report.html", "candidates.csv"] {
                assert!(outcome.run_dir.join(file).is_file(), "{file}");
            }
        }

        // A small region can still locate from the spectrogram without a measured trace pair.
        // Retain the metadata trial and full-date fallback when that search is enabled.
        a.curve_match = true;
        a.near = near;
        a.out = original_out;
        let region = parse_region(&a.near, &RegionContext::new(a.cache.clone(), false)).unwrap();
        cache_test_day(&a, region.bbox.padded_km(30.0), (2026, 9, 8), Vec::new());
        let log = Log::new(true);
        let error = locate(&a, &log).unwrap_err();
        assert!(
            error.contains("2026-09-07 (offline, not cached)"),
            "{error}"
        );
        assert!(
            log.lines()
                .iter()
                .any(|s| s.contains("widening to the full date window"))
        );

        // Swap a valid file of different duration into the input path after
        // decoding. The first recording's observations must not become a
        // completed report or successful ledger outcome for the second one.
        let replacement = root.join("replacement.mka");
        let generated = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "sine=r=4000:d=1", "-c:a", "pcm_s16le"])
            .arg(&replacement).output().unwrap();
        assert!(generated.status.success(), "{}", String::from_utf8_lossy(&generated.stderr));
        let previous = root.join("previous.mka");
        a.curve_match = false;
        let interrupted = root.join("source-replaced");
        a.out = Some(interrupted.clone());
        let replace_after_decode = || {
            if replacement.exists() {
                std::fs::rename(&a.media, &previous).unwrap();
                std::fs::rename(&replacement, &a.media).unwrap();
            }
            unix_now()
        };
        let error = locate_with_clock(
            &a, &Log::new(true), &replace_after_decode, false, None, &mut None,
        ).unwrap_err();
        assert!(previous.is_file());
        assert!(error.contains("input changed during locate"), "{error}");
        assert!(!interrupted.join("result.json").exists());

    }

    #[test]
    fn dates_and_windows() {
        let (d0, d1) = parse_dates("2026-09-08").unwrap();
        assert_eq!(d0, d1);
        let (a, b) = start_window(d0, d1, (-5.0, -4.0));
        assert_eq!(iso_utc(a), "2026-09-08T04:00:00Z");
        assert_eq!(iso_utc(b), "2026-09-09T05:00:00Z");
        let (d0, d1) = parse_dates("2026-09-08..2026-09-10").unwrap();
        assert_eq!((d0.2, d1.2), (8, 10));
        assert!(parse_dates("2026-09-10..2026-09-08").is_err());
    }

    /// A tone mix with power below 100 Hz reads well above zero; the same mix through a
    /// 110 Hz high-pass (the low tones removed) reads far below the warning bar.
    #[test]
    fn low_band_ratio_flags_high_passed_audio() {
        let sr = 4000u32;
        let n = (sr * 20) as usize;
        let tone = |f: f64, a: f64, i: usize| {
            a * (2.0 * std::f64::consts::PI * f * i as f64 / sr as f64).sin()
        };
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        };
        let full: Vec<f32> = (0..n)
            .map(|i| {
                (tone(70.0, 0.5, i) + tone(85.0, 0.3, i) + tone(300.0, 0.1, i) + 0.01 * noise())
                    as f32
            })
            .collect();
        let passed: Vec<f32> = (0..n)
            .map(|i| (tone(300.0, 0.1, i) + 0.01 * noise()) as f32)
            .collect();
        let r_full = low_band_ratio_db(&full, sr).expect("ratio");
        let r_hp = low_band_ratio_db(&passed, sr).expect("ratio");
        assert!(r_full > 0.0, "{r_full}");
        assert!(r_hp < LOW_BAND_WARN_DB, "{r_hp}");
        assert!(low_band_warning(&full, sr).is_none());
        let warning = low_band_warning(&passed, sr).expect("warning");
        assert!(
            warning.contains(&format!("{:.0} dB below", -r_hp)),
            "{warning}"
        );
        assert!(
            low_band_ratio_db(&full[..1000], sr).is_none(),
            "shorter than one frame"
        );
        let silent = vec![0f32; n];
        assert!(
            low_band_ratio_db(&silent, sr).is_some_and(|r| r.abs() < 1e-6),
            "silence is not high-passed"
        );
    }

    /// A low answer prints a location and a radius, so its verdict must say it is unconfirmed and
    /// name only the gates that failed. A high answer keeps the bare match.
    #[test]
    fn verdict_says_when_an_answer_is_unconfirmed() {
        let gates = |failed: &[&str]| -> Vec<(String, bool, String)> {
            ["core matches", "clock lock", "margin", "radius"]
                .iter()
                .map(|g| (g.to_string(), !failed.contains(g), String::new()))
                .collect()
        };
        let matched = "2 flyovers matched to AAA C172, BBB PA28 at one location";
        assert_eq!(verdict_text("high", &gates(&[]), matched), matched);
        assert_eq!(
            verdict_text("medium", &gates(&["margin"]), matched),
            format!("failed: margin. {matched}")
        );
        let low = verdict_text("low", &gates(&["core matches", "margin"]), matched);
        assert!(
            low.starts_with("unconfirmed, failed: core matches, margin. "),
            "{low}"
        );
        assert!(low.contains("close or far off"), "{low}");
        assert!(low.ends_with(matched), "{low}");
        assert!(!low.contains("clock lock"), "{low}");
    }

    #[test]
    fn known_clock_requests_only_its_archive_day() {
        let (d0, d1) = parse_dates("2026-09-07..2026-09-09").unwrap();
        let dates = start_window(d0, d1, (-5.0, -4.0));
        let start = parse_iso_utc("2026-09-08T16:17:30-04:00").unwrap();
        let requested = requested_start_window(dates, Some(start), 180.0).unwrap();
        assert_eq!(requested, (start - 180.0, start + 180.0));
        // The availability check, weather and store load all use this outer window.
        // Even with a one-hour recording and track padding, no adjacent UTC day is needed.
        assert_eq!(
            fdop_data::fetch::utc_days(requested.0 - 1200.0, requested.1 + 3600.0 + 1200.0),
            vec![(2026, 9, 8)]
        );
        assert!(fdop_data::fetch::utc_days(dates.0 - 1200.0, dates.1 + 4800.0).len() > 1);
        assert_eq!(requested_start_window(dates, None, 180.0).unwrap(), dates);
    }

    #[test]
    fn known_clock_keeps_midnight_track_coverage() {
        let (d0, d1) = parse_dates("2026-09-08").unwrap();
        let dates = start_window(d0, d1, (-5.0, -4.0));
        let start = parse_iso_utc("2026-09-08T23:50:00Z").unwrap();
        let (lo, hi) = requested_start_window(dates, Some(start), 60.0).unwrap();
        assert_eq!(
            fdop_data::fetch::utc_days(lo - 1200.0, hi + 3600.0 + 1200.0),
            vec![(2026, 9, 8), (2026, 9, 9)]
        );
    }

    #[test]
    fn known_clock_stays_inside_dates_and_rejects_bad_inputs() {
        let dates = (1000.0, 2000.0);
        assert_eq!(
            requested_start_window(dates, Some(1050.0), 180.0).unwrap(),
            (1000.0, 1230.0)
        );
        assert_eq!(
            requested_start_window(dates, Some(1950.0), 180.0).unwrap(),
            (1770.0, 2000.0)
        );
        assert_eq!(
            requested_start_window(dates, Some(1500.0), 0.0).unwrap(),
            (1500.0, 1500.0)
        );
        assert!(requested_start_window(dates, Some(3000.0), 180.0).is_err());
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(requested_start_window(dates, Some(bad), 180.0).is_err());
            assert!(requested_start_window(dates, Some(1500.0), bad).is_err());
            assert!(requested_start_window(dates, None, bad).is_err());
        }
        assert!(requested_start_window(dates, None, -1.0).is_err());
    }

    #[test]
    fn metadata_uses_decoded_duration_and_keeps_container_end_tags() {
        let full = (0.0, 20_000.0);
        let mut info = audio::MediaInfo {
            creation_unix: Some(10_000.0),
            duration_s: 7200.0,
            ..Default::default()
        };
        // A container-end tag must still include the real start when audio is shorter.
        assert_eq!(
            media_metadata_start_window(full, &info, 1300.0, 60.0),
            Some((2740.0, 10_060.0))
        );
        // Missing, understated and nonfinite probe values cannot omit the decoded start.
        for duration in [0.0, 12.0, -1.0, f64::NAN, f64::INFINITY] {
            info.duration_s = duration;
            assert_eq!(
                media_metadata_start_window(full, &info, 1300.0, 60.0),
                Some((8640.0, 10_060.0)),
                "container duration {duration}"
            );
        }
        info.creation_unix = None;
        assert!(media_metadata_start_window(full, &info, 1300.0, 60.0).is_none());
    }

    #[test]
    fn metadata_hints_support_both_conventions_without_inverting_the_window() {
        let full = (1000.0, 2000.0);
        // The timestamp can mark the start or end of this 300-second recording.
        assert_eq!(
            metadata_start_window(full, 1500.0, 300.0, 10.0),
            Some((1190.0, 1510.0))
        );
        assert_eq!(
            metadata_start_window(full, 2200.0, 300.0, 10.0),
            Some((1890.0, 2000.0))
        );
        // A creation time before the earliest allowed start used to produce lo > hi.
        assert_eq!(metadata_start_window(full, 800.0, 300.0, 10.0), None);
        assert_eq!(
            metadata_start_window(full, f64::INFINITY, 300.0, 10.0),
            None
        );
        assert_eq!(metadata_start_window(full, f64::NAN, 300.0, 10.0), None);
    }

    #[test]
    fn metadata_clock_tolerance_reaches_across_either_date_boundary() {
        let full = (1000.0, 2000.0);
        // A start tag may precede the first midnight by the clock tolerance.
        // An end tag may follow the last by the duration plus that tolerance.
        for (tag, expected) in [
            (879.0, None),
            (880.0, Some((1000.0, 1000.0))),
            (950.0, Some((1000.0, 1070.0))),
            (2125.0, Some((1995.0, 2000.0))),
            (2130.0, Some((2000.0, 2000.0))),
            (2131.0, None),
        ] {
            assert_eq!(metadata_start_window(full, tag, 10.0, 120.0), expected);
        }
        for invalid in [-1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(metadata_start_window(full, 1500.0, invalid, 120.0), None);
            assert_eq!(metadata_start_window(full, 1500.0, 10.0, invalid), None);
        }
        for dates in [(f64::NAN, 2000.0), (1000.0, f64::INFINITY), (2000.0, 1000.0)] {
            assert_eq!(metadata_start_window(dates, 1500.0, 10.0, 120.0), None);
        }
    }

    fn stands_at(lat: f64, lon: f64, stands: bool) -> curvematch::CurveVerdict {
        curvematch::CurveVerdict {
            stands,
            lat,
            lon,
            clock_unix: 0.0,
            radius_m: 1000.0,
            evidence: 20.0,
            margin: 10.0,
            n_decoys: 48,
            p: 0.02,
            n_heard: 3,
            why: String::new(),
        }
    }

    #[test]
    fn adopted_curve_answer_uses_its_own_gate_location_and_aircraft() {
        let mut v = stands_at(0.0, 0.0, true);
        v.why = "synthetic standing curve".into();
        let a = curve_only_answer(&v, "low", "curve-flight", "trace candidate 5 km away", 0.0);
        assert_eq!((a.lat, a.lon, a.radius_m), (v.lat, v.lon, v.radius_m));
        assert_eq!(a.gates, vec![("curve match".into(), true, v.why)]);
        assert_eq!(a.confidence, "low");
        assert!(a.verdict.contains("curve-flight"));
    }

    fn assessment_result() -> search::SearchResult {
        let mut candidate = search::Candidate::default();
        candidate.lat = 40.876466;
        candidate.lon = -73.524951;
        candidate.score = 24.0;
        candidate.n_explained = 2;
        candidate.events = ["e1", "e2"]
            .into_iter()
            .map(|id| search::EventMatch {
                event: id.into(),
                core: true,
                dt_free: Some(0.0),
                ..Default::default()
            })
            .collect();
        search::SearchResult {
            funnel: Default::default(),
            nulls: Vec::new(),
            refine: Some(search::RefineResult {
                lat: candidate.lat,
                lon: candidate.lon,
                t_start_utc: 0.0,
                radius_m: 500.0,
                radius_basis: "synthetic known contour".into(),
                step_m: 25.0,
                lats: Vec::new(),
                lons: Vec::new(),
                dchi2: Vec::new(),
                radius_lower_bound: false,
                region_cells: 1,
            }),
            candidates: vec![candidate],
            margin: json!({"margin_nats": 8.0, "margin_top_score": 24.0}),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn equal_evidence_at_another_local_site_cannot_certify_a_small_high_radius() {
        let mut result = assessment_result();
        result.candidates[0].fine_score = Some(20.0);
        for (k, matched) in result.candidates[0].events.iter_mut().enumerate() {
            matched.flight = format!("aircraft-{k}");
        }
        let grade = |r: &search::SearchResult| {
            AnswerAssessment::new(r, &[], None, None, false, &Default::default())
        };
        assert_eq!(grade(&result).confidence, "high");
        let mut alternate = result.candidates[0].clone();
        alternate.lat += 0.025;
        result.candidates.push(alternate);
        let answer = grade(&result);
        assert_eq!(answer.confidence, "medium");
        assert_eq!(answer.radius_status, RadiusStatus::Unresolved);
        assert_eq!(answer.radius, 500.0);
        assert_eq!(answer.lat, result.candidates[0].lat);
        assert!(answer.radius_basis.contains("same-assignment candidate"));
        assert!(answer.radius_basis.contains("refined"));
        result.candidates[1].score -= 1.0;
        assert_eq!(grade(&result).confidence, "high");
    }

    fn checked_at_trace(
        result: &search::SearchResult,
        verdict: &curvematch::CurveVerdict,
    ) -> Option<curvematch::MatchMode> {
        trace_answer_at(result).map(|(lat, lon, clock_unix)| curvematch::MatchMode {
            lat,
            lon,
            clock_unix,
            coarse: 0.0,
            evidence: verdict.evidence,
            r50_m: 2000.0,
            n_heard: verdict.n_heard,
            n_unheard_close: 0,
            passes: Vec::new(),
        })
    }

    #[test]
    fn a_standing_curve_match_on_an_empty_metadata_trace_search_is_low_and_widens() {
        let good = stands_at(40.876466, -73.524951, true);
        let weak = stands_at(40.876466, -73.524951, false);
        let mut empty = assessment_result();
        empty.candidates.clear();
        empty.refine = None;
        let added = std::collections::HashSet::new();
        // A usable metadata clock must reach the independent matcher even when no trace
        // survived measurement. Standing alone, its place is graded low (`CurveCall::Adopts`),
        // so the metadata attempt has located nothing and the full date window is searched.
        let alone = AnswerAssessment::new(&empty, &[], Some(&good), None, true, &added);
        assert_eq!(alone.call, CurveCall::Adopts);
        assert_eq!(alone.confidence, "low");
        assert!(metadata_needs_fallback(true, alone.confidence));
        for curve in [None, Some(&weak)] {
            let absent = AnswerAssessment::new(&empty, &[], curve, None, true, &added);
            assert!(metadata_needs_fallback(true, absent.confidence));
            // An explicit --start never widens, whether or not either search succeeded.
            assert!(!metadata_needs_fallback(false, absent.confidence));
        }
        // A negative curve test inside the old metadata window cannot veto a medium
        // trace answer that was found only after widening to the full date window.
        let judged = curve_judges_window((1000.0, 1200.0), (0.0, 86_400.0), weak.n_decoys);
        assert_eq!(
            curve_call("medium", Some((40.876466, -73.524951)), Some(&weak), judged, false),
            CurveCall::Silent
        );
    }

    /// A low trace answer confirmed at its place and clock is raised to medium: two readings
    /// of the recording agree. Where the curve match stands somewhere the trace search
    /// does not support, or the trace search found nothing, its place is reported at low.
    #[test]
    fn only_a_place_the_trace_search_supports_is_raised_to_medium() {
        let added = std::collections::HashSet::new();
        let mut low = assessment_result();
        low.candidates[0].events[1].core = false;
        let mut empty = assessment_result();
        empty.candidates.clear();
        empty.refine = None;
        let here = stands_at(40.876466, -73.524951, true);
        let away = stands_at(40.876466, -73.3, true);
        let grade = |r: &search::SearchResult, v: &curvematch::CurveVerdict| {
            let checked = checked_at_trace(r, v);
            let a = AnswerAssessment::new(r, &[], Some(v), checked.as_ref(), true, &added);
            (a.call, a.confidence)
        };
        assert_eq!(
            AnswerAssessment::new(&low, &[], None, None, true, &added).confidence,
            "low"
        );
        assert_eq!(grade(&low, &here), (CurveCall::Confirms, "medium"));
        assert_eq!(grade(&low, &away), (CurveCall::Adopts, "low"));
        assert_eq!(grade(&empty, &here), (CurveCall::Adopts, "low"));
        // Even two agreeing readings cannot establish the lead over an unsearched rival.
        let mut incomplete = assessment_result();
        incomplete
            .funnel
            .truncated
            .push("hypotheses: budget exhausted".into());
        assert_eq!(grade(&incomplete, &here), (CurveCall::Confirms, "low"));
    }

    #[test]
    fn common_curve_evidence_keeps_supported_clocks_and_reopens_full_dates() {
        let added = std::collections::HashSet::new();
        let mut low = assessment_result();
        low.candidates[0].events[1].core = false;
        let (lat, lon, clock) = trace_answer_at(&low).unwrap();
        let mut curve = stands_at(lat + 2400.0 / fdop_types::geo::m_per_deg(lat).0, lon, true);
        curve.radius_m = 3000.0;
        curve.clock_unix = clock + 40.0;
        let mut checked = checked_at_trace(&low, &curve).unwrap();
        checked.evidence -= curvematch::TIED_NATS;
        let assess = |result: &search::SearchResult, check: Option<&curvematch::MatchMode>| {
            AnswerAssessment::new(result, &[], Some(&curve), check, true, &added)
        };
        // The core checkpoint test supplies an actual parallel-flight example of this
        // position/clock trade. Pipeline grading must use its evidence, not reject a
        // supported shared hypothesis merely because the two best clocks differ by 40 s.
        let supported = assess(&low, Some(&checked));
        assert_eq!(
            (supported.call, supported.confidence),
            (CurveCall::Confirms, "medium")
        );
        assert!(!metadata_needs_fallback(true, supported.confidence));
        assert!(supported.curve_support.unwrap().0);

        let mut high = assessment_result();
        for medium in [false, true] {
            if medium {
                high.margin["margin_nats"] = json!(4.0);
            }
            let supported = assess(&high, Some(&checked));
            assert_eq!(supported.call, CurveCall::Agrees);
            assert_eq!(supported.confidence, if medium { "medium" } else { "high" });
        }
        for defect in [
            "unheard",
            "decoy_tie",
            "excluded_clock",
            "wrong_point",
            "wrong_clock",
            "nonfinite",
            "missing",
        ] {
            let mut bad = checked.clone();
            match defect {
                "unheard" => bad.n_heard = 1,
                "decoy_tie" => bad.evidence = curve.evidence - curve.margin,
                "excluded_clock" => bad.evidence = curve.evidence - curvematch::TIED_NATS - 0.01,
                "wrong_point" => bad.lat += 0.0001,
                "wrong_clock" => bad.clock_unix += 0.5,
                "nonfinite" => bad.evidence = f64::NAN,
                "missing" => {}
                _ => unreachable!(),
            }
            let checkpoint = (defect != "missing").then_some(&bad);
            for (result, call) in [(&low, CurveCall::Adopts), (&high, CurveCall::Conflicts)] {
                let rejected = assess(result, checkpoint);
                assert_eq!(
                    (rejected.call, rejected.confidence),
                    (call, "low"),
                    "{defect}"
                );
                assert!(
                    rejected.retries_metadata(true, (0.0, 240.0), (0.0, 86_400.0)),
                    "{defect}"
                );
                assert!(
                    !rejected.retries_metadata(false, (0.0, 240.0), (0.0, 86_400.0)),
                    "an explicit start stays binding: {defect}"
                );
                let support = rejected.curve_support.unwrap();
                assert!(!support.0);
                assert!(support.1.contains("recording start"), "{}", support.1);
            }
        }
        // The reopened attempt can retain a valid full-date answer. A narrow curve check
        // is not carried into its assessment, as at the production window boundary.
        let mut recovered = assessment_result();
        recovered.candidates[0].t_start_utc = 10_000.0;
        recovered.refine.as_mut().unwrap().t_start_utc = 10_000.0;
        let recovered = AnswerAssessment::new(&recovered, &[], None, None, false, &added);
        assert_eq!(recovered.confidence, "high");
        assert_eq!(recovered.call, CurveCall::Silent);
    }

    #[test]
    fn curve_check_uses_the_refined_place_and_clock_together() {
        let added = std::collections::HashSet::new();
        let mut result = assessment_result();
        result.candidates[0].t_start_utc = 100.0;
        let r = result.refine.as_mut().unwrap();
        r.lat += 0.001;
        r.lon -= 0.001;
        r.t_start_utc = 140.0;
        let point = (r.lat, r.lon, r.t_start_utc);
        assert_eq!(trace_answer_at(&result), Some(point));
        let mut curve = stands_at(point.0, point.1, true);
        curve.clock_unix = point.2;
        let mut check = checked_at_trace(&result, &curve).unwrap();
        let assess = |check: &curvematch::MatchMode| {
            AnswerAssessment::new(&result, &[], Some(&curve), Some(check), true, &added)
        };
        assert_eq!(assess(&check).call, CurveCall::Agrees);
        check.clock_unix = result.candidates[0].t_start_utc;
        assert_eq!(assess(&check).call, CurveCall::Conflicts);
        result.refine = None;
        assert_eq!(
            trace_answer_at(&result),
            Some((result.candidates[0].lat, result.candidates[0].lon, 100.0))
        );
    }

    #[test]
    fn reported_trace_radius_distinguishes_unresolved_and_nominal_values() {
        let mut res = assessment_result();
        let added = std::collections::HashSet::new();
        let status = |r: &search::SearchResult| {
            AnswerAssessment::new(r, &[], None, None, false, &added).radius_status
        };
        assert_eq!(status(&res), RadiusStatus::Estimated);
        res.refine.as_mut().unwrap().radius_lower_bound = true;
        assert_eq!(status(&res), RadiusStatus::LowerBound);
        res.refine.as_mut().unwrap().region_cells = 0;
        assert_eq!(status(&res), RadiusStatus::Unresolved);
        res.refine = None;
        assert_eq!(status(&res), RadiusStatus::Nominal);
        res.candidates.clear();
        assert_eq!(status(&res), RadiusStatus::Unavailable);
    }

    #[test]
    fn metadata_retries_candidates_rejected_by_the_report_gates() {
        let base = assessment_result();
        let added = std::collections::HashSet::new();
        let assess =
            |r: &search::SearchResult| AnswerAssessment::new(r, &[], None, None, false, &added);
        let high = assess(&base);
        assert_eq!(high.confidence, "high");
        assert!(!metadata_needs_fallback(true, high.confidence));
        for defect in ["core", "lock", "missing_clock", "invalid_clock", "margin", "truncated"] {
            let mut r = base.clone();
            match defect {
                "core" => r.candidates[0].events[1].core = false,
                "lock" => r.candidates[0].events[1].dt_free = Some(4.1),
                // Two valid core clocks cannot supply the independent lock of a third match.
                "missing_clock" | "invalid_clock" => r.candidates[0].events.push(search::EventMatch {
                    event: "unchecked confirmer".into(),
                    dt_free: (defect == "invalid_clock").then_some(f64::NAN),
                    ..Default::default()
                }),
                "margin" => r.margin["margin_nats"] = json!(2.9),
                "truncated" => r.funnel.truncated.push("synthetic comparison cut".into()),
                _ => unreachable!(),
            }
            let rejected = assess(&r);
            assert_eq!(rejected.confidence, "low", "{defect}");
            assert!(
                metadata_needs_fallback(true, rejected.confidence),
                "{defect}"
            );
            assert!(
                !metadata_needs_fallback(false, rejected.confidence),
                "{defect}"
            );
        }
        let mut medium = base.clone();
        medium.margin["margin_nats"] = json!(4.0);
        assert_eq!(assess(&medium).confidence, "medium");
        assert!(!metadata_needs_fallback(true, assess(&medium).confidence));
        // The two high-only gates must not accidentally become conditions for keeping
        // a medium metadata answer when the shared assessment replaces report-local grading.
        for unresolved in [false, true] {
            let mut r = base.clone();
            if unresolved {
                r.refine.as_mut().unwrap().radius_lower_bound = true;
            } else {
                r.candidates[0]
                    .unheard_close_passes
                    .push("unheard synthetic pass".into());
            }
            let accepted = assess(&r);
            assert_eq!(accepted.confidence, "medium");
            assert!(!metadata_needs_fallback(true, accepted.confidence));
        }
        let added = ["e2".to_string()].into();
        let unchecked = AnswerAssessment::new(&medium, &[], None, None, false, &added);
        assert!(unchecked.unchecked);
        assert!(metadata_needs_fallback(true, unchecked.confidence));
        let weak = stands_at(40.876466, -73.524951, false);
        let unsupported = AnswerAssessment::new(&medium, &[], Some(&weak), None, true, &added);
        assert_eq!(unsupported.call, CurveCall::Unsupported);
        assert!(metadata_needs_fallback(true, unsupported.confidence));
        let conflict = stands_at(40.876466, -73.3, true);
        let conflict = AnswerAssessment::new(&base, &[], Some(&conflict), None, true, &added);
        assert_eq!(conflict.call, CurveCall::Conflicts);
        assert!(metadata_needs_fallback(true, conflict.confidence));
        // Even a provisional high must retry if the decoys explain it by chance. Applying
        // the same gate to an explicit clock may lower its grade but cannot widen that clock.
        let mut demoted = high;
        demoted.apply_decoys(scalar_decoy_gate(24.0, &[(0.0, Some(23.0)); 4]));
        assert_eq!(demoted.confidence, "low");
        assert!(metadata_needs_fallback(true, demoted.confidence));
        assert!(!metadata_needs_fallback(false, demoted.confidence));
    }

    #[test]
    fn metadata_retry_keeps_failed_decoys_when_no_new_clock_is_available() {
        let mut answer = AnswerAssessment::new(
            &assessment_result(),
            &[],
            None,
            None,
            false,
            &std::collections::HashSet::new(),
        );
        let failed = scalar_decoy_gate(24.0, &[(0.0, Some(23.0)); 4]);
        answer.apply_decoys(failed.clone());
        assert!(metadata_needs_fallback(true, answer.confidence));

        // A 12-hour recording near the archive's latest midnight leaves fewer than 12
        // hours of available start times. Both requests clip to the same permitted clock.
        let full = (0.0, 86_400.0);
        let duration = 43_200.0;
        let hint = metadata_start_window(full, 43_000.0, duration, 60.0).unwrap();
        let published_last_start = 86_400.0 - duration - 300.0;
        let searched = (hint.0, hint.1.min(published_last_start));
        let permitted = (full.0, full.1.min(published_last_start));
        assert_eq!(searched, permitted);
        for no_new_clock in [
            permitted,
            (permitted.0 + 1.0, permitted.1),
            (permitted.0, permitted.1 - 1.0),
            (permitted.0 + 1.0, permitted.1 - 1.0),
        ] {
            assert!(
                !answer.retries_metadata(true, searched, no_new_clock),
                "{no_new_clock:?} adds no search coverage"
            );
        }
        // Keeping this attempt keeps both the low grade and the failed gate's explanation.
        assert_eq!(answer.confidence, "low");
        assert_eq!(answer.decoy_gate, Some(failed));
        for wider in [
            (searched.0 - 1.0, searched.1),
            (searched.0, searched.1 + 1.0),
            full,
        ] {
            assert!(answer.retries_metadata(true, searched, wider));
            assert!(!answer.retries_metadata(false, searched, wider));
        }
    }

    #[test]
    fn only_a_new_curve_attempt_can_judge_the_widened_clock() {
        let narrow = (1000.25, 1100.25);
        let wider = (900.25, 1200.25);
        assert!(curve_judges_window(narrow, narrow, 40));
        assert!(!curve_judges_window(narrow, narrow, 39));
        assert!(!curve_judges_window(narrow, wider, 48));
        assert!(curve_judges_window(wider, wider, 48));
        // A rerun that failed or had too few decoys has no authority to grade it.
        assert!(!curve_judges_window(wider, wider, 0));
        assert!(!curve_judges_window(wider, wider, 39));
        assert!(!curve_judges_window(narrow, (1001.25, 1101.25), 48));
    }

    #[test]
    fn a_curve_match_short_of_decoys_says_why_and_what_would_judge() {
        let p = curvematch::MatchParams::default();
        let need = curvematch::MIN_DECOYS;
        let warn = |clock, n, source| too_few_decoys_warning(&p, clock, n, source, 600.0);
        assert!(warn((1000.0, 1240.0), need, ClockSource::Start).is_none());
        // +-180 s around --start: the old default
        let w = warn((1000.0, 1360.0), 34, ClockSource::Start).unwrap();
        assert!(w.contains("34 decoy clocks"), "{w}");
        assert!(w.contains("360 s clock window"), "{w}");
        assert!(w.contains("--clock-tol 150 or less with --start"), "{w}");
        // a creation_time window holds the recording's length too
        let w = warn((1000.0, 1840.0), 16, ClockSource::CreationTime).unwrap();
        assert!(w.contains("creation_time window is 840 s wide"), "{w}");
        assert!(!w.contains("--clock-tol"), "{w}");
        // a date window clipped by the archive is neither of those
        let w = warn((1000.0, 2500.0), 8, ClockSource::Dates).unwrap();
        assert!(w.contains("1500 s clock window"), "{w}");
        assert!(!w.contains("creation_time"), "{w}");
        // a window narrow enough, short only because its UTC days or the archive end
        let w = warn((1000.0, 1240.0), 30, ClockSource::Start).unwrap();
        assert!(w.contains("leave no room"), "{w}");
        // limits that are not whole seconds are rounded down, and the width up, so the advice
        // stays inside the line: 7230 / 20 - 60 = 301.5 s, a tolerance of 150.75 s
        let odd = curvematch::MatchParams {
            decoy_span_s: 7230.0,
            ..Default::default()
        };
        assert_eq!(curvematch::max_judged_window_s(&odd), 301.5);
        let w =
            too_few_decoys_warning(&odd, (1000.0, 1301.75), 38, ClockSource::Start, 600.0).unwrap();
        assert!(w.contains("302 s clock window"), "{w}");
        assert!(w.contains("one of 301 s or less"), "{w}");
        assert!(w.contains("--clock-tol 150 or less"), "{w}");
    }

    #[test]
    fn curve_image_is_only_needed_inside_the_clock_and_region_limits() {
        let p = curvematch::MatchParams::default();
        let small = BBox::new(40.8, -73.6, 40.9, -73.5);
        assert!(curve_match_skip_reason(&p, small, (1000.0, 1000.0)).is_none());
        assert!(curve_match_skip_reason(&p, small, (1000.0, 2800.0)).is_none());
        assert!(
            curve_match_skip_reason(&p, small, (1000.0, 2800.1))
                .unwrap()
                .contains("recording clock")
        );
        assert!(
            curve_match_skip_reason(&p, small, (0.0, 86_400.0))
                .unwrap()
                .contains("recording clock")
        );
        let large = BBox::new(40.0, -74.0, 42.0, -72.0);
        assert!(
            curve_match_skip_reason(&p, large, (1000.0, 1000.0))
                .unwrap()
                .contains("cells")
        );
    }

    #[test]
    fn metadata_weather_brackets_curve_decoys_across_the_sounding_boundary() {
        let day = unix_from_utc(2026, 9, 8, 0, 0, 0.0);
        let p = curvematch::MatchParams::default();
        let bbox = BBox::new(40.8, -73.6, 40.9, -73.5);
        let duration = 120.0;
        // A 13:05 creation time gives [13:02, 13:06]. Its 48 decoys include 11:02,
        // which needs the 00Z sounding as well as 12Z, not a clamp to the noon profile.
        let clock = metadata_start_window(
            (day, day + 86_400.0),
            day + (13.0 * 60.0 + 5.0) * 60.0,
            duration,
            60.0,
        )
        .unwrap();
        let w = PublishedWindow {
            clock,
            adsb_end: f64::INFINITY,
            pending: Vec::new(),
            omitted_starts: None,
        };
        let catalog = curve_catalog_span(&p, clock, duration, w.adsb_end);
        assert_eq!(
            catalog,
            (
                day + (10.0 * 60.0 + 42.0) * 60.0,
                day + (15.0 * 60.0 + 28.0) * 60.0
            )
        );
        let weather = w.weather_span(bbox, duration, Some(&p));
        assert_eq!(weather, (catalog.0 - 3600.0, catalog.1 + 3600.0));
        let trace_only = w.weather_span(bbox, duration, None);
        assert_eq!(trace_only, (clock.0 - 3600.0, clock.1 + duration + 3600.0));
        assert_eq!((trace_only.0 / 43_200.0).floor() * 43_200.0, day + 43_200.0);
        assert_eq!((weather.0 / 43_200.0).floor() * 43_200.0, day);
        assert!(
            weather.0 > day && weather.1 < day + 86_400.0,
            "not the whole requested date range"
        );
        // Neither disabling curve matching nor exceeding either eligibility limit should
        // request decoy weather for a matcher that will not run.
        let wide = PublishedWindow {
            clock: (clock.0, clock.0 + 1801.0),
            adsb_end: w.adsb_end,
            pending: Vec::new(),
            omitted_starts: None,
        };
        assert_eq!(
            wide.weather_span(bbox, duration, Some(&p)),
            wide.weather_span(bbox, duration, None)
        );
        let large = BBox::new(40.0, -74.0, 42.0, -72.0);
        assert_eq!(w.weather_span(large, duration, Some(&p)), trace_only);
    }

    #[test]
    fn curve_weather_covers_one_sided_decoys_at_archive_edges() {
        let day = unix_from_utc(2026, 9, 8, 0, 0, 0.0);
        let p = curvematch::MatchParams::default();
        let bbox = BBox::new(40.8, -73.6, 40.9, -73.5);
        // Near midnight the missing earlier decoys move later; near publication's end,
        // later decoys move earlier. Expected catalogues include the existing track padding.
        for (clock, end, expected) in [
            (
                (day + 30.0 * 60.0, day + 34.0 * 60.0),
                f64::INFINITY,
                (day, day + (4.0 * 60.0 + 31.0) * 60.0),
            ),
            (
                (
                    day + (23.0 * 60.0 + 10.0) * 60.0,
                    day + (23.0 * 60.0 + 14.0) * 60.0,
                ),
                day + 86_400.0 - 1.0,
                (day + (19.0 * 60.0 + 30.0) * 60.0, day + 86_400.0 - 1.0),
            ),
        ] {
            let w = PublishedWindow {
                clock,
                adsb_end: end,
                pending: Vec::new(),
                omitted_starts: None,
            };
            let catalog = curve_catalog_span(&p, clock, 120.0, end);
            assert_eq!(catalog, expected);
            assert_eq!(
                w.weather_span(bbox, 120.0, Some(&p)),
                (expected.0 - 3600.0, expected.1 + 3600.0)
            );
            assert!(catalog.1 <= end);
        }
    }

    #[test]
    fn late_curve_match_uses_one_cached_day_and_keeps_all_decoys() {
        late_curve_match_catalogue(false);
    }

    #[test]
    fn jet_curve_match_uses_expanded_catalogue_for_every_decoy() {
        late_curve_match_catalogue(true);
    }

    fn late_curve_match_catalogue(include_jets: bool) {
        use fdop_types::store::{FlightLeg, TrackPoint, alt_src};
        let mut a = offline_test_args("late-curve-catalog");
        a.curve_match = true;
        a.include_jets = include_jets;
        let day = unix_from_utc(2026, 9, 8, 0, 0, 0.0);
        let midnight = day + 86_400.0;
        let clock = (day + 23.0 * 3600.0 + 600.0, day + 23.0 * 3600.0 + 840.0);
        let duration = 120.0;
        let (lat, lon) = (40.876466, -73.524951);
        let bbox = BBox::new(lat - 0.001, lon - 0.001, lat + 0.001, lon + 0.001);
        let fetch_box = bbox.padded_km(30.0);
        let leg = FlightLeg {
            key: "synthetic-evening".into(),
            icao: "000001".into(),
            reg: String::new(),
            typ: if include_jets { "C25B" } else { "C172" }.into(),
            source: "synthetic".into(),
            engine: if include_jets {
                fdop_types::engine::EngineClass::Jet
            } else {
                fdop_types::engine::EngineClass::Piston
            },
            points: [(clock.0 + 80.0, lon - 0.01), (clock.0 + 100.0, lon + 0.01)]
                .into_iter()
                .map(|(t, lon)| TrackPoint {
                    t,
                    lat,
                    lon,
                    alt_m: 1000.0,
                    gs_mps: f32::NAN,
                    track_deg: f32::NAN,
                    vrate_mps: f32::NAN,
                    alt_src: alt_src::GEOM,
                    flags: 0,
                })
                .collect(),
        };
        cache_test_day(&a, fetch_box, (2026, 9, 8), vec![leg]);
        let (_, key) = fdop_data::fetch::bbox_key(&fetch_box);
        let policy = if include_jets { "+jets" } else { "" };
        let cache_path = a
            .cache
            .join("adsb/2026-09-08")
            .join(format!("prod+mlatonly{policy}_{key}.fdtrk"));
        // A real partial-feed cache makes fetch_window generate its coverage warning.
        std::fs::rename(
            &cache_path,
            cache_path.with_file_name(format!("prod{policy}_{key}.fdtrk")),
        )
        .unwrap();
        // Only the spectral bank is reduced; production clock and decoy parameters stay
        // unchanged. This runs the actual cache fetch, track builder and curve matcher.
        let p = curvematch::MatchParams {
            v_grid: vec![84.0],
            d_grid: vec![1000.0],
            f0_lo: 100.0,
            f0_hi: 105.0,
            ..Default::default()
        };
        let catalog = curve_catalog_span(&p, clock, duration, f64::INFINITY);
        assert_eq!(catalog, (day + 19.5 * 3600.0, midnight.next_down()));
        assert!(catalog.0 <= clock.0 - 1200.0);
        assert!(catalog.1 >= clock.1 + duration + 1200.0);
        // The old inclusive midnight limit really requires an unavailable second store.
        let error = fdop_data::fetch_window(
            &fdop_data::IngestSpec {
                bbox: fetch_box,
                t_start: catalog.0,
                t_end: midnight,
                geoid_n_m: -30.0,
                keep_unknown: true,
                include_jets,
            },
            &a.cache,
            &fdop_data::FetchOptions {
                offline: true,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("2026-09-09 (offline, not cached)")
        );
        let image = curvematch::build_image(&vec![0.0; 120 * 4000], 4000, &p).unwrap();
        let dem = fdop_types::FlatElevation(0.0);
        let atmo = fdop_types::atmo::StandardAtmosphere::new(15.0, 0.0, 0.5);
        let mut warnings = vec!["prior pipeline warning".into()];
        let result = run_curve_match(
            &a,
            &p,
            &image,
            bbox,
            fetch_box,
            clock,
            duration,
            f64::INFINITY,
            -30.0,
            &dem,
            &dem,
            &atmo,
            &Log::new(true),
            None,
            &mut warnings,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            warnings,
            [
                "prior pipeline warning",
                "curve match ADS-B 2026-09-08: no mlatonly data in this catalogue, so aircraft located only by multilateration (transponders without ADS-B Out) are missing"
            ]
        );
        assert!(result.trace_check.is_none());
        assert_eq!(result.result.n_tracks, 1);
        assert_eq!(result.result.decoys.len(), 48);
        let mut shifts: Vec<_> = result.result.decoys.iter().map(|d| d.shift_s).collect();
        shifts.sort_by(f64::total_cmp);
        assert_eq!(
            shifts,
            (-40..=8)
                .filter(|&k| k != 0)
                .map(|k| k as f64 * 300.0)
                .collect::<Vec<_>>()
        );
        for shift in std::iter::once(0.0).chain(shifts) {
            // catalogue_span clips its preferred 1200 s padding at day boundaries;
            // every real/decoy recording must still retain its required 60 s guard.
            assert!(
                clock.0 + shift - catalog.0 >= 60.0,
                "start at shift {shift}"
            );
            assert!(
                catalog.1 - (clock.1 + shift + duration) >= 60.0,
                "end at shift {shift}"
            );
        }
    }

    #[test]
    fn curve_catalog_keeps_required_midnight_timestamps_and_crossings() {
        let a = offline_test_args("curve-midnight-coverage");
        let day = unix_from_utc(2026, 9, 8, 0, 0, 0.0);
        let midnight = day + 86_400.0;
        let bbox = BBox::new(40.8, -73.6, 40.9, -73.5);
        cache_test_day(&a, bbox, (2026, 9, 8), Vec::new());
        let p = curvematch::MatchParams::default();
        let duration = 120.0;
        let hi_at_midnight_padding = midnight - duration - 1200.0;
        for (hi, needs_next_day) in [
            (hi_at_midnight_padding.next_down(), false),
            (hi_at_midnight_padding, true),
            (hi_at_midnight_padding.next_up(), true),
            // The recording itself crosses midnight, independent of the extra padding.
            (midnight + 180.0, true),
        ] {
            let clock = (hi - 240.0, hi);
            let catalog = curve_catalog_span(&p, clock, duration, f64::INFINITY);
            assert!(catalog.0 <= clock.0 - 1200.0);
            assert!(catalog.1 >= clock.1 + duration + 1200.0);
            let result = fdop_data::fetch_window(
                &fdop_data::IngestSpec {
                    bbox,
                    t_start: catalog.0,
                    t_end: catalog.1,
                    geoid_n_m: -30.0,
                    keep_unknown: true,
                    include_jets: false,
                },
                &a.cache,
                &fdop_data::FetchOptions {
                    offline: true,
                    ..Default::default()
                },
            );
            if needs_next_day {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("2026-09-09 (offline, not cached)")
                );
            } else {
                assert_eq!(result.unwrap().meta.stats["days"], json!(["2026-09-08"]));
            }
        }
    }

    /// Every combination of the trace grade and where the curve match stands. km east of 40 N.
    #[test]
    fn curve_call_table() {
        let east = |km: f64| -73.5 + km / (111.2 * 40f64.to_radians().cos());
        let v = stands_at(40.0, east(0.0), true);
        let at = |km: f64| Some((40.0, east(km)));
        // does not stand, or no verdict: where the curve match could not judge, whatever the trace
        // search said holds; where it could, only a medium answer is lowered
        let weak = stands_at(40.0, east(50.0), false);
        for conf in ["high", "medium", "low", "none"] {
            for verdict in [Some(&weak), None] {
                assert_eq!(curve_call(conf, at(0.0), verdict, false, true), CurveCall::Silent);
                let judged = if conf == "medium" {
                    CurveCall::Unsupported
                } else {
                    CurveCall::Silent
                };
                assert_eq!(curve_call(conf, at(0.0), verdict, true, true), judged, "{conf}");
            }
        }
        // asserted answers, judged or not: standing settles them
        for judged in [false, true] {
            for conf in ["high", "medium"] {
                assert_eq!(
                    curve_call(conf, at(0.5), Some(&v), judged, true),
                    CurveCall::Agrees
                );
                assert_eq!(
                    curve_call(conf, at(2.9), Some(&v), judged, true),
                    CurveCall::Agrees
                );
                assert_eq!(
                    curve_call(conf, at(3.1), Some(&v), judged, true),
                    CurveCall::Conflicts
                );
            }
            // a low answer inside the curve match's radius is confirmed, outside it is replaced
            assert_eq!(
                curve_call("low", at(0.9), Some(&v), judged, true),
                CurveCall::Confirms
            );
            assert_eq!(
                curve_call("low", at(1.1), Some(&v), judged, true),
                CurveCall::Adopts
            );
            assert_eq!(
                curve_call("low", at(100.0), Some(&v), judged, true),
                CurveCall::Adopts
            );
            // the trace search found nothing
            assert_eq!(
                curve_call("none", None, Some(&v), judged, true),
                CurveCall::Adopts
            );
        }
    }

    /// The old line measured the strongest `max_measured` primaries scoring `thr_db` or more on the
    /// survey image; anything else, including contrast finds and harmonic recoveries, is added.
    #[test]
    fn contrast_and_harmonic_recoveries_are_measured_past_the_old_line() {
        let det = |score: f64, from_contrast: bool| Detection {
            id: 0,
            t0r: 30.0,
            f0: 200.0,
            v: 60.0,
            d: 900.0,
            score,
            score_approach: score,
            score_recede: score,
            half_s: 30.0,
            harmonic_of: None,
            harmonics: Vec::new(),
            from_contrast,
        };
        let primary_only = |rank, d: Detection| past_the_old_line(rank, &d, &d, 24, 4.5);
        assert!(!primary_only(0, det(6.0, false)));
        assert!(!primary_only(23, det(4.5, false)));
        assert!(primary_only(24, det(9.0, false)));
        assert!(primary_only(0, det(4.4, false)));
        assert!(primary_only(0, det(9.0, true)));
        let mut fast = det(9.0, false);
        fast.v = detect::PRIMARY_MAX_SPEED_MPS;
        assert!(!primary_only(0, fast.clone()));
        fast.v += 1.0;
        // Provenance belongs to the coarse seed even if refinement later lowers its speed.
        assert!(past_the_old_line(0, &fast, &det(9.0, false), 24, 4.5));

        let primary = det(9.0, false);
        let mut measured = primary.clone();
        // Refinement replaces the survey score with a different statistic. A normal primary
        // is still judged by its original score, not the refined one.
        measured.score = 1.0;
        assert!(!past_the_old_line(0, &primary, &measured, 24, 4.5));
        measured.id = 3;
        measured.harmonic_of = Some(primary.id);
        let added = if past_the_old_line(0, &primary, &measured, 24, 4.5) {
            ["e1".to_string()].into()
        } else {
            std::collections::HashSet::new()
        };
        assert!(leans_on_added(
            "medium",
            CurveCall::Silent,
            false,
            &["e1"],
            &added
        ));
        assert!(!leans_on_added(
            "medium",
            CurveCall::Agrees,
            true,
            &["e1"],
            &added
        ));
    }

    /// Events measured past the old line hold up a medium answer only where the curve match judged it.
    #[test]
    fn a_medium_on_events_past_the_old_line_needs_a_curve_match_that_judged() {
        let added: std::collections::HashSet<String> = ["e7".to_string()].into();
        // rests on an added event and nothing judged it: lowered
        assert!(leans_on_added(
            "medium",
            CurveCall::Silent,
            false,
            &["e1", "e7"],
            &added
        ));
        // only events the old line measured: kept
        assert!(!leans_on_added(
            "medium",
            CurveCall::Silent,
            false,
            &["e1", "e2"],
            &added
        ));
        assert!(!leans_on_added(
            "medium",
            CurveCall::Silent,
            false,
            &[],
            &added
        ));
        // the curve match judged it: it stands and agrees, or `Unsupported` already lowered it
        for call in [CurveCall::Agrees, CurveCall::Unsupported] {
            assert!(!leans_on_added("medium", call, true, &["e1", "e7"], &added));
        }
        // high and low answers are not this rule's
        for conf in ["high", "low", "none"] {
            assert!(!leans_on_added(
                conf,
                CurveCall::Silent,
                false,
                &["e7"],
                &added
            ));
        }
    }

    /// A confirmed trace answer 0.9 km west of the curve match's best place, with a place 4 km east
    /// of that best still tied: the circle around the trace answer must reach 4.9 km.
    #[test]
    fn a_confirmed_answer_keeps_every_tied_curve_place_inside_its_radius() {
        let east = |km: f64| -73.5 + km / (111.2 * 40f64.to_radians().cos());
        let mut v = stands_at(40.0, east(0.0), true);
        v.radius_m = 4000.0;
        let trace = (40.0, east(-0.9));
        assert_eq!(
            curve_call("low", Some(trace), Some(&v), true, true),
            CurveCall::Confirms
        );
        let r = confirmed_radius(250.0, trace, &v);
        let far = fdop_types::geo::haversine_m(trace.0, trace.1, 40.0, east(4.0));
        assert!(r >= far - 1.0, "radius {r} m, tied place {far} m away");
        // a trace radius already wider is kept
        assert_eq!(confirmed_radius(9000.0, trace, &v), 9000.0);
    }
}
