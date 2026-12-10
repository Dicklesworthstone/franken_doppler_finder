//! Fetch the tracks for a search window: per UTC day, use a cached day store whose bbox
//! covers the request, otherwise stream the day's adsb.lol release(s) and cache the result.
//!
//! Cache layout: `<cache>/adsb/<YYYY-MM-DD>/<feedset>_<S>_<W>_<N>_<E>.fdtrk` (bbox rounded
//! outward to 0.1 degree; the whole UTC day is kept, the window is applied at load) and
//! `<cache>/adsb/<YYYY-MM-DD>/releases.json` (or `releases-main.json` for main-only discovery).
//! Day stores are always built with unknown types
//! kept; `keep_unknown = false` is applied after cross-day metadata reconciliation.
//! Explicit jet catalogues append `+jets` to the feedset and certify `include_jets` in
//! their metadata. Ordinary stores cannot satisfy an expanded catalogue request.
//! Completed raw feeds are checkpointed under each day's raw/ directory before cross-feed
//! reconciliation, so retries download only missing releases for an identical ingest policy.

use crate::DataError;
use crate::adsblol::{
    DayRelease, Feed, find_day_releases_for_fetch_cached, find_staging_release_for_fetch_cached,
};
use crate::build::{build_day_store, merge_regional_stores, merge_stores};
use crate::ingest::{
    DayContext, IngestProgress, IngestSpec, IngestStats, RawAircraft, ingest_release_day_reader,
};
use fdop_types::BBox;
use fdop_types::engine::EngineClass;
use fdop_types::store::{FlightLeg, StoreMeta, TrackPoint, TrackStore, alt_src};
use fdop_types::time::{civil_from_days, days_from_civil};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::Seek;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Legs of one aircraft in consecutive day stores closer than this are joined (s).
pub const DAY_JOIN_GAP_S: f64 = 300.0;
const DAY_CACHE_PAD_S: f64 = 3600.0;

fn day_context(day: (i64, u32, u32)) -> DayContext {
    DayContext::new(
        days_from_civil(day.0, day.1, day.2) as f64 * 86_400.0,
        DAY_JOIN_GAP_S,
        DAY_CACHE_PAD_S,
    )
}

pub type ProgressFn = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct FetchOptions {
    /// Also ingest the MLAT-only release of each day (recommended: adds aircraft without ADS-B out).
    pub include_mlat: bool,
    /// Concurrent release streams.
    pub parallel: usize,
    /// Never touch the network: use cached day stores or completed raw feeds.
    pub offline: bool,
    /// Skip days without a release (or without a cache when offline) instead of failing.
    pub allow_missing: bool,
    /// Receives human-readable progress lines (roughly every 5 s per stream).
    pub progress: Option<ProgressFn>,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            include_mlat: true,
            parallel: 3,
            offline: false,
            allow_missing: false,
            progress: None,
        }
    }
}

impl FetchOptions {
    fn say(&self, s: &str) {
        if let Some(p) = &self.progress {
            p(s);
        }
    }
}

/// UTC days (y, m, d) overlapping `[t0, t1]`.
pub fn utc_days(t0: f64, t1: f64) -> Vec<(i64, u32, u32)> {
    let a = (t0 / 86_400.0).floor() as i64;
    let b = (t1 / 86_400.0).floor() as i64;
    (a..=b.max(a)).map(civil_from_days).collect()
}

/// Bbox rounded outward to 0.1 degree, and its cache-key string `S_W_N_E`.
pub fn bbox_key(b: &BBox) -> (BBox, String) {
    let r = BBox::new(
        (b.south * 10.0 + 1e-6).floor() / 10.0,
        (b.west * 10.0 + 1e-6).floor() / 10.0,
        (b.north * 10.0 - 1e-6).ceil() / 10.0,
        (b.east * 10.0 - 1e-6).ceil() / 10.0,
    );
    let key = format!("{:.1}_{:.1}_{:.1}_{:.1}", r.south, r.west, r.north, r.east);
    (r, key)
}

fn covers(outer: &BBox, inner: &BBox) -> bool {
    outer.south <= inner.south + 1e-9
        && outer.west <= inner.west + 1e-9
        && outer.north >= inner.north - 1e-9
        && outer.east >= inner.east - 1e-9
}

fn cache_feedset(feedset: &str, include_jets: bool) -> String {
    format!("{feedset}{}", if include_jets { "+jets" } else { "" })
}

fn valid_cache_bbox(b: &BBox) -> bool {
    (-90.0..=90.0).contains(&b.south)
        && (b.south..=90.0).contains(&b.north)
        && (-180.0..=180.0).contains(&b.west)
        && (b.west..=180.0).contains(&b.east)
}

/// Parse `<feedset>_<S>_<W>_<N>_<E>.fdtrk`.
pub fn parse_cache_name(name: &str) -> Option<(String, BBox)> {
    let stem = name.strip_suffix(".fdtrk")?;
    let (feedset, rest) = stem.split_once('_')?;
    let v: Vec<f64> = rest
        .split('_')
        .map(|x| x.parse::<f64>())
        .collect::<Result<_, _>>()
        .ok()?;
    let [south, west, north, east]: [f64; 4] = v.try_into().ok()?;
    let bbox = BBox::new(south, west, north, east);
    valid_cache_bbox(&bbox).then(|| (feedset.to_string(), bbox))
}

fn day_dir(cache: &Path, (y, m, d): (i64, u32, u32)) -> PathBuf {
    cache.join("adsb").join(format!("{y:04}-{m:02}-{d:02}"))
}

/// Prime the ordinary day cache from complete local adsb.lol archives, without HTTP.
/// A path names one canonical tar/split family, or a directory of release families.
/// Only requested UTC days and enabled feeds are imported; complete processed cache
/// hits are reused just as in `fetch_window`. Returns the number of newly ingested feeds.
///
/// Imports retain the full padded UTC day and raw feed reports, so later offline
/// requests use the same cross-feed, midnight and altitude reconciliation as downloads.
/// A failed archive never publishes a checkpoint; earlier completed imports survive.
pub fn import_archives(
    paths: &[PathBuf],
    spec: &IngestSpec,
    cache_dir: &Path,
    opts: &FetchOptions,
) -> Result<usize, DataError> {
    if paths.is_empty() {
        return Ok(0);
    }
    let days = utc_days(spec.t_start, spec.t_end);
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for archive in crate::archive::local_releases(paths, &days, opts.include_mlat)? {
        groups.entry(archive.day).or_default().push(archive);
    }
    if groups.is_empty() {
        return Err(DataError(
            "no local archives match the requested UTC days and enabled feeds".into(),
        ));
    }
    let (bbox, key) = bbox_key(&spec.bbox);
    let desired = if opts.include_mlat { "prod+mlatonly" } else { "prod" };
    let mut imported = 0;
    for (day, archives) in groups {
        let label = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
        let dir = day_dir(cache_dir, day);
        let context = day_context(day);
        let sp = IngestSpec {
            bbox,
            t_start: context.day_start - DAY_CACHE_PAD_S,
            t_end: context.day_start + 86_400.0 + DAY_CACHE_PAD_S,
            keep_unknown: true,
            ..*spec
        };
        let repairing_day = if let Some((_, cached)) = find_cached(&dir, desired, &sp, &label, opts, Some(context))
            && matches_day_releases(&cached.meta.sources, day, desired)
            && DayContext::from_stats(&cached.meta.stats)
                .is_some_and(|coverage| coverage.includes(context))
        {
            if cached.meta.stats["parse_errors"].as_u64().unwrap_or(0) == 0 {
                opts.say(&format!(
                    "[adsb] {label}: complete {desired} catalogue already cached; local archives not read"
                ));
                continue;
            }
            opts.say(&format!(
                "[adsb] {label}: cached {desired} catalogue has unreadable trace members; repairing from local feeds"
            ));
            true
        } else {
            false
        };
        let mut releases = Vec::new();
        for archive in archives {
            let rel = &archive.release;
            let cached_errors = match crate::raw_cache::load(&dir, rel, &sp, context) {
                Ok(part) => part.map(|(_, stats)| stats.parse_errors),
                Err(error) => {
                    opts.say(&format!(
                        "[adsb] WARNING {}: raw checkpoint unreadable ({error}); importing local archive",
                        rel.tag
                    ));
                    None
                }
            };
            if cached_errors == Some(0) {
                opts.say(&format!("[adsb] {}: reused completed raw feed", rel.tag));
            } else {
                opts.say(&format!(
                    "[adsb] importing {} from local archives ({:.0} MiB)",
                    rel.tag,
                    mib(rel.total_bytes())
                ));
                let progress = |p: &IngestProgress| {
                    opts.say(&format!(
                        "[adsb] {}: {:.0}/{:.0} MiB, {} members, {} kept, {:.0}s",
                        rel.tag,
                        mib(p.bytes),
                        mib(rel.total_bytes()),
                        p.members,
                        p.kept_aircraft,
                        p.elapsed_s
                    ));
                };
                let part = archive.ingest(&sp, context, &progress)
                    .map_err(|error| DataError(format!("{}: {error}", rel.tag)))?;
                // A repair is published only when the replacement parsed completely.
                // Keep a usable checkpoint if another copy still has damaged members.
                if part.1.parse_errors != 0
                    && (repairing_day || cached_errors.is_some()
                        || crate::raw_cache::path(&dir, rel, &sp).is_file())
                {
                    return Err(DataError(format!(
                        "{}: replacement still has {} unreadable trace members; existing catalogue retained",
                        rel.tag, part.1.parse_errors
                    )));
                }
                // Unlike a streaming fetch, the caller will subsequently reload these
                // reports. A checkpoint failure must not claim the import succeeded.
                crate::raw_cache::save(&dir, rel, &sp, context, &part)
                    .map_err(|error| DataError(format!("{}: saving imported feed: {error}", rel.tag)))?;
                imported += 1;
            }
            releases.push(archive.release);
        }
        let recovered = crate::raw_cache::recovery_releases(
            &dir, &releases, context, opts.include_mlat,
        );
        releases.extend(recovered);
        if let Some((main, mlat, store)) = crate::raw_cache::rebuild_day(
            &dir,
            &releases,
            &sp,
            context,
            opts.include_mlat,
            None,
            |rel, error| opts.say(&format!(
                "[adsb] WARNING {}: completed raw feed unavailable during import assembly ({error})",
                rel.tag
            )),
        ) {
            let feedset = feedset_name(main, mlat);
            let path = dir.join(format!("{}_{key}.fdtrk", cache_feedset(&feedset, spec.include_jets)));
            if (repairing_day && feedset != desired)
                || ((repairing_day || path.is_file()) && store.meta.stats["parse_errors"] != 0)
            {
                return Err(DataError(format!(
                    "{label}: repairing the {desired} catalogue requires fully parsed reports for every original feed; completed imports are cached, existing catalogue retained"
                )));
            }
            publish_day(store, &path, &label, opts)?;
        } else if repairing_day {
            return Err(DataError(format!(
                "{label}: repairing the {desired} catalogue still requires a complete main feed; completed imports are cached, existing catalogue retained"
            )));
        } else {
            opts.say(&format!(
                "[adsb] {label}: saved MLAT-only reports; a complete prod or staging raw feed is still needed to build a day catalogue"
            ));
        }
    }
    Ok(imported)
}

/// A conservative envelope of every report for one aircraft. Whole-aircraft selection
/// preserves leg joins and key counters, including legs outside the final requested slice.
#[derive(Clone)]
struct AircraftBounds {
    t0: f64,
    t1: f64,
    bbox: BBox,
    uncertain: bool,
    max_motion_mps: f64,
    overlapping_stores: bool,
    // Original boundaries describe disjoint-store joins and identify overlap
    // where duplicate reconciliation can also restore an interior turn.
    // Retain two reports per leg, not its full point arrays.
    starts: Vec<TrackPoint>,
    ends: Vec<TrackPoint>,
}

impl Default for AircraftBounds {
    fn default() -> Self {
        Self {
            t0: f64::INFINITY,
            t1: f64::NEG_INFINITY,
            bbox: BBox::new(
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            uncertain: false,
            max_motion_mps: 0.0,
            overlapping_stores: false,
            starts: Vec::new(),
            ends: Vec::new(),
        }
    }
}

impl AircraftBounds {
    fn extend(&mut self, other: &Self) {
        self.overlapping_stores = self.overlapping_stores
            || other.overlapping_stores
            || overlapping_flight_spans(&self.starts, &self.ends, &other.starts, &other.ends);
        self.max_motion_mps = self.max_motion_mps.max(other.max_motion_mps);
        self.t0 = self.t0.min(other.t0);
        self.t1 = self.t1.max(other.t1);
        self.bbox = self.bbox.union(&other.bbox);
        self.uncertain |= other.uncertain;
        // A newly joined turn may leave both stores' existing coordinate boxes.
        // Keep either chronological ordering; final merge/crop still decides
        // whether these original legs actually share uninterrupted support.
        extend_boundary_turns(&mut self.bbox, &self.ends, &other.starts);
        extend_boundary_turns(&mut self.bbox, &other.ends, &self.starts);
        self.starts.extend_from_slice(&other.starts);
        self.ends.extend_from_slice(&other.ends);
    }

    fn overlaps(&self, spec: &IngestSpec) -> bool {
        let mut bbox = self.bbox;
        if self.overlapping_stores && self.max_motion_mps > 0.0 {
            // Duplicate selection can replace stale positions or recover a missing
            // velocity inside either leg. The resulting short-turn adjacency need
            // not be an original endpoint pair. Bound every eligible Bezier control
            // by the same <30 s * speed / 3 envelope as reported_turn_bounds, using
            // its conservative WGS84 degree and poleward longitude conversion.
            // Compute this only for selection: nested unions must never compound it.
            let pad = (30.0 * self.max_motion_mps / 3.0 / 110_000.0).next_up();
            bbox.south = (bbox.south - pad).next_down().max(-90.0);
            bbox.north = (bbox.north + pad).next_up().min(90.0);
            let poleward = bbox.south.abs().max(bbox.north.abs());
            let lon_pad = pad / poleward.to_radians().cos();
            if poleward >= 90.0 || lon_pad >= 180.0 {
                (bbox.west, bbox.east) = (-180.0, 180.0);
            } else {
                bbox.west = (bbox.west - lon_pad).next_down();
                bbox.east = (bbox.east + lon_pad).next_up();
            }
        }
        self.uncertain
            || (bounds_overlap_axis(self.t0, self.t1, spec.t_start, spec.t_end)
                && bounds_overlap_axis(
                    bbox.south,
                    bbox.north,
                    spec.bbox.south,
                    spec.bbox.north,
                )
                // A short segment can wrap across the dateline instead of taking the
                // ordinary longitude interval. Keep that aircraft at any longitude.
                && (bbox.east - bbox.west > 180.0
                    || [-360.0, 0.0, 360.0].into_iter().any(|shift| {
                        bounds_overlap_axis(
                            bbox.west,
                            bbox.east,
                            spec.bbox.west + shift,
                            spec.bbox.east + shift,
                        )
                    })))
    }
}

/// Only actual leg spans can reconcile, not the empty time between separate visits.
/// Prefix maxima allow overlaps to be checked without a quadratic visit comparison.
fn overlapping_flight_spans(
    starts: &[TrackPoint],
    ends: &[TrackPoint],
    other_starts: &[TrackPoint],
    other_ends: &[TrackPoint],
) -> bool {
    if starts.is_empty() || other_starts.is_empty() {
        return false;
    }
    let mut spans: Vec<_> = other_starts
        .iter()
        .zip(other_ends)
        .filter(|(a, b)| a.t.is_finite() && b.t.is_finite() && a.t <= b.t)
        .map(|(a, b)| (a.t, b.t))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = f64::NEG_INFINITY;
    for span in &mut spans {
        end = end.max(span.1);
        span.1 = end;
    }
    starts.iter().zip(ends).any(|(a, b)| {
        if !a.t.is_finite() || !b.t.is_finite() || a.t > b.t {
            return false;
        }
        let hi = spans.partition_point(|s| s.0 <= b.t + crate::build::DEDUPE_S);
        hi > 0 && spans[hi - 1].1 >= a.t - crate::build::DEDUPE_S
    })
}

fn reported_turn_bounds(a: &TrackPoint, b: &TrackPoint) -> Option<BBox> {
    use fdop_types::store::pt_flags;
    if (a.flags | b.flags) & pt_flags::STALE != 0
        || a.flags & pt_flags::NEW_LEG_AFTER != 0
        || b.flags & pt_flags::NEW_LEG != 0
    {
        return None;
    }
    BBox::reported_turn_bounds(
        (a.t, a.lat, a.lon),
        (b.t, b.lat, b.lon),
        (a.gs_mps as f64, b.gs_mps as f64),
        (a.track_deg as f64, b.track_deg as f64),
    )
}

fn extend_boundary_turns(bbox: &mut BBox, ends: &[TrackPoint], starts: &[TrackPoint]) {
    if ends.is_empty() || starts.is_empty() {
        return;
    }
    // The shared reported-turn bound admits only intervals shorter than 30 s.
    // Sorting references avoids comparing every visit against every other day.
    let mut starts: Vec<_> = starts.iter().filter(|p| p.t.is_finite()).collect();
    starts.sort_by(|a, b| a.t.total_cmp(&b.t));
    for a in ends.iter().filter(|p| p.t.is_finite()) {
        let lo = starts.partition_point(|b| b.t <= a.t);
        let hi = starts.partition_point(|b| b.t - a.t < 30.0);
        for b in &starts[lo..hi] {
            // The merger recomputes leg hints and may join these sub-30 s
            // boundaries. Preserve that candidate; its final merge and crop
            // remain responsible for actual flight continuity.
            let mut end = *a;
            let mut start = **b;
            end.flags &= !fdop_types::store::pt_flags::NEW_LEG_AFTER;
            start.flags &= !fdop_types::store::pt_flags::NEW_LEG;
            if let Some(turn) = reported_turn_bounds(&end, &start) {
                *bbox = bbox.union(&turn);
            }
        }
    }
}

/// A conservative prefilter for the existing floating-point segment clip. Its endpoint
/// subtraction and division can round an intersection onto an endpoint just outside the
/// exact envelope. Expand only this prefilter by a few arithmetic ulps; the final filter
/// remains authoritative. Include both intervals' magnitudes (and shifted longitudes).
fn bounds_overlap_axis(lo: f64, hi: f64, query_lo: f64, query_hi: f64) -> bool {
    if lo > hi {
        return false;
    }
    let scale = lo
        .abs()
        .max(hi.abs())
        .max(query_lo.abs())
        .max(query_hi.abs())
        .max(1.0);
    let roundoff = 8.0 * f64::EPSILON * scale;
    lo - roundoff <= query_hi && hi + roundoff >= query_lo
}

fn include_leg_bounds(bounds: &mut HashMap<String, AircraftBounds>, leg: &FlightLeg) {
    let b = bounds.entry(leg.icao.clone()).or_default();
    for p in &leg.points {
        if ![p.t, p.lat, p.lon].into_iter().all(f64::is_finite) {
            b.uncertain = true;
            continue;
        }
        b.t0 = b.t0.min(p.t);
        b.t1 = b.t1.max(p.t);
        b.bbox.south = b.bbox.south.min(p.lat);
        b.bbox.north = b.bbox.north.max(p.lat);
        b.bbox.west = b.bbox.west.min(p.lon);
        b.bbox.east = b.bbox.east.max(p.lon);
        if p.flags & fdop_types::store::pt_flags::STALE == 0
            && p.gs_mps.is_finite()
            && p.gs_mps > 0.0
            && p.gs_mps as f64 <= fdop_types::C_SOUND
            && p.track_deg.is_finite()
        {
            b.max_motion_mps = b.max_motion_mps.max(p.gs_mps as f64);
        }
    }
    // The deferred read must retain the same reported turns as the final store
    // crop. Endpoint-only summaries would discard their aircraft before loading.
    for pair in leg.points.windows(2) {
        if let Some(turn) = reported_turn_bounds(&pair[0], &pair[1]) {
            b.bbox = b.bbox.union(&turn);
        }
    }
    b.starts.extend(leg.points.first().copied());
    b.ends.extend(leg.points.last().copied());
}

enum CachedDaySource {
    File { file: File, path: PathBuf },
    Regions(Vec<CachedDay>),
}

struct CachedDay {
    source: CachedDaySource,
    meta: StoreMeta,
    leg_count: usize,
    bounds: HashMap<String, AircraftBounds>,
}

impl CachedDay {
    /// Summarize a freshly built day before releasing its point arrays. Saving returns
    /// the actual published inode, so a concurrent replacement cannot change the data
    /// behind these bounds. The later selected-aircraft read checks the completed gzip.
    fn publish(store: TrackStore, path: &Path) -> std::io::Result<Self> {
        let mut bounds = HashMap::new();
        for leg in &store.legs {
            include_leg_bounds(&mut bounds, leg);
        }
        let file = store.save_open(path)?;
        Ok(Self {
            source: CachedDaySource::File {
                file,
                path: path.to_path_buf(),
            },
            leg_count: store.legs.len(),
            meta: store.meta,
            bounds,
        })
    }

    fn scan(path: &Path) -> std::io::Result<Self> {
        let mut file = File::open(path)?;
        let mut bounds = HashMap::new();
        let mut leg_count = 0;
        let meta = TrackStore::read_legs(&mut file, path, |leg| {
            leg_count += 1;
            include_leg_bounds(&mut bounds, &leg);
        })?;
        if let (Some(files), Some(errors)) = (
            meta.stats["files"].as_u64(),
            meta.stats["parse_errors"].as_u64(),
        ) {
            crate::ingest::validate_trace_counts(files, errors)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        }
        Ok(Self {
            source: CachedDaySource::File {
                file,
                path: path.to_path_buf(),
            },
            meta,
            leg_count,
            bounds,
        })
    }

    /// Keep a union virtual: no new cache file can overstate the rectangular
    /// coverage or hide the original regional altitude corrections and boundaries.
    fn regions(stores: Vec<Self>, want: &IngestSpec, context: DayContext) -> Self {
        let mut meta = stores[0].meta.clone();
        meta.bbox = want.bbox;
        meta.geoid_n_m = want.geoid_n_m;
        meta.t_start = stores
            .iter()
            .map(|s| s.meta.t_start)
            .fold(f64::NEG_INFINITY, f64::max);
        meta.t_end = stores
            .iter()
            .map(|s| s.meta.t_end)
            .fold(f64::INFINITY, f64::min);
        meta.stats = serde_json::json!({
            "midnight_context": context,
            "include_jets": want.include_jets,
            "parse_errors": 0,
            "regional_cache_files": stores.iter().filter_map(|s| match &s.source {
                CachedDaySource::File { path, .. } => Some(path.to_string_lossy()),
                CachedDaySource::Regions(_) => None,
            }).collect::<Vec<_>>(),
        });
        let mut bounds: HashMap<String, AircraftBounds> = HashMap::new();
        for store in &stores {
            for (id, b) in &store.bounds {
                bounds.entry(id.clone()).or_default().extend(b);
            }
        }
        Self {
            leg_count: stores.iter().map(|s| s.leg_count).sum(),
            source: CachedDaySource::Regions(stores),
            meta,
            bounds,
        }
    }

    fn load_selected(self, selected: &HashSet<String>) -> std::io::Result<TrackStore> {
        let needed = self.bounds.keys().any(|id| selected.contains(id));
        drop(self.bounds);
        let mut legs = Vec::new();
        match self.source {
            CachedDaySource::File { mut file, path } => {
                if needed {
                    file.rewind()?;
                    TrackStore::read_legs(&mut file, &path, |leg| {
                        if selected.contains(&leg.icao) {
                            legs.push(leg);
                        }
                    })?;
                }
            }
            CachedDaySource::Regions(stores) => {
                let stores = stores
                    .into_iter()
                    .map(|store| {
                        let mut store = store.load_selected(selected)?;
                        adjust_geoid(&mut store, self.meta.geoid_n_m);
                        Ok(store)
                    })
                    .collect::<std::io::Result<Vec<_>>>()?;
                let mut merged = merge_regional_stores(stores, DAY_JOIN_GAP_S);
                // Independently witnessed spans may reconnect clipped visits.
                // Search treats separate models as independent aircraft: refuse
                // every overlap whose provenance could not prove that connection.
                let mut ends = HashMap::new();
                for leg in &merged.legs {
                    if let Some(end) = ends.insert(leg.icao.as_str(), leg.t1())
                        && leg.t0() <= end
                    {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!(
                                "regional cache union contains overlapping flight legs for aircraft {}; refusing ambiguous aircraft models",
                                leg.icao,
                            ),
                        ));
                    }
                }
                // The bounding rectangle of the input regions can contain uncovered
                // space. Only the requested rectangle and common time interval were
                // certified. Preserve per-part statistics and reconciled boundaries.
                merged.meta.bbox = self.meta.bbox;
                merged.meta.t_start = self.meta.t_start;
                merged.meta.t_end = self.meta.t_end;
                merged.meta.geoid_n_m = self.meta.geoid_n_m;
                for (key, value) in self.meta.stats.as_object().unwrap() {
                    merged.meta.stats[key] = value.clone();
                }
                return Ok(merged);
            }
        }
        // Keep even empty stores and their original metadata: store indices, source
        // attribution, per-day statistics and altitude references must not change.
        Ok(TrackStore {
            meta: self.meta,
            legs,
        })
    }
}

/// Combine all day summaries before selecting aircraft: a new cross-day segment can
/// cross the requested box even though neither day's separate leg does. Retain all of
/// each chosen aircraft, then leave the existing merge and final filter authoritative.
fn load_selected_stores(
    stores: Vec<CachedDay>,
    spec: &IngestSpec,
) -> Result<Vec<TrackStore>, DataError> {
    let mut bounds: HashMap<String, AircraftBounds> = HashMap::new();
    for store in &stores {
        for (id, b) in &store.bounds {
            bounds.entry(id.clone()).or_default().extend(b);
        }
    }
    let selected: HashSet<String> = bounds
        .into_iter()
        .filter_map(|(id, b)| b.overlaps(spec).then_some(id))
        .collect();
    stores
        .into_iter()
        .map(|store| store.load_selected(&selected).map_err(DataError::from))
        .collect()
}

/// Current day stores list one canonical release tag per ingested feed. Older or
/// externally prepared stores may have only descriptive labels. Never promote a
/// contradictory tag, duplicate revision, or mixed manifest to an unlabelled legacy hit.
fn has_release_tags(sources: &[String]) -> bool {
    sources.iter().any(|tag| tag.contains("-planes-readsb-"))
}

fn matches_day_releases(sources: &[String], day: (i64, u32, u32), feedset: &str) -> bool {
    feedset.split('+').count() == sources.len()
        && feedset.split('+').all(|word| {
            let feed = match word {
                "prod" => Feed::Prod,
                "staging" => Feed::Staging,
                "mlatonly" => Feed::Mlatonly,
                _ => return false,
            };
            (0..4).any(|n| sources.contains(&crate::adsblol::tag_for(day.0, day.1, day.2, feed, n)))
        })
}

/// Prefer a fully parsed, identified catalogue. Within each coverage class, keep
/// the smallest compatible cache covering the requested day slice.
fn find_cached(
    dir: &Path,
    feedset: &str,
    want: &IngestSpec,
    label: &str,
    opts: &FetchOptions,
    required_context: Option<DayContext>,
) -> Option<(PathBuf, CachedDay)> {
    let day = fdop_types::time::parse_date(label).ok()?;
    let rd = std::fs::read_dir(dir).ok()?;
    let mut candidates = Vec::new();
    let cache_feedset = cache_feedset(feedset, want.include_jets);
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some((fs, bb)) = parse_cache_name(&name)
            && fs == cache_feedset
            && covers(&bb, &want.bbox)
        {
            candidates.push((bb.area_km2(), e.path()));
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut fallback = None;
    for (_, p) in candidates {
        match CachedDay::scan(&p) {
            Ok(s)
                if covers(&s.meta.bbox, &want.bbox)
                    && s.meta.t_start <= want.t_start
                    && s.meta.t_end >= want.t_end =>
            {
                let policy = s.meta.stats.get("include_jets");
                if policy.is_some_and(|v| v.as_bool() != Some(want.include_jets))
                    || (policy.is_none() && want.include_jets)
                {
                    opts.say(&format!("[adsb] {label}: cache {} lacks compatible jet coverage; checking other cached stores", p.display()));
                    continue;
                }
                let identified = has_release_tags(&s.meta.sources);
                if identified && !matches_day_releases(&s.meta.sources, day, feedset) {
                    opts.say(&format!(
                        "[adsb] {label}: release tags in {} disagree with its day or {feedset} feedset; checking other cached stores",
                        p.display()
                    ));
                    continue;
                }
                let verified_context = required_context.is_none_or(|required| {
                    DayContext::from_stats(&s.meta.stats).is_some_and(|c| c.includes(required))
                });
                if !verified_context && !opts.offline {
                    opts.say(&format!("[adsb] {label}: cache {} lacks verified midnight coverage; rebuilding for this multi-day window", p.display()));
                    continue;
                }
                let fully_parsed = s.meta.stats["parse_errors"].as_u64() == Some(0);
                if identified && verified_context && fully_parsed {
                    return Some((p, s));
                }
                // Provenance and midnight support retain precedence. Within those
                // constraints, prefer known-complete parsing; keep the first (smallest)
                // equally qualified fallback. A closed gzip alone proves no trace counts.
                let quality = (identified, verified_context, fully_parsed);
                if fallback.as_ref().is_none_or(|(best, _)| quality > *best) {
                    fallback = Some((quality, (p, s)));
                }
            }
            Ok(_) => opts.say(&format!(
                "[adsb] {label}: cache {} does not cover the requested region and time window; checking other cached stores",
                p.display()
            )),
            Err(e) => opts.say(&format!(
                "[adsb] {label}: unreadable cache {} ({e}); checking other cached stores",
                p.display()
            )),
        }
    }
    find_cached_regions(dir, feedset, want, label, opts, required_context)
        .or_else(|| fallback.map(|(_, hit)| hit))
}

/// Combine complete regional catalogues only when their actual ingest rectangles
/// cover every requested position for the whole requested time interval. A shared
/// release identity and current retained-boundary policy are required: filenames,
/// overlapping bounding envelopes or a patchwork of different hours are not proof.
fn find_cached_regions(
    dir: &Path,
    feedset: &str,
    want: &IngestSpec,
    label: &str,
    opts: &FetchOptions,
    required_context: Option<DayContext>,
) -> Option<(PathBuf, CachedDay)> {
    let day = fdop_types::time::parse_date(label).ok()?;
    let context = required_context.unwrap_or_else(|| day_context(day));
    if context.day_start != day_context(day).day_start
        || !want.geoid_n_m.is_finite()
        || want.geoid_n_m.abs() > 120.0
        || !want.t_start.is_finite()
        || !want.t_end.is_finite()
        || want.t_start > want.t_end
    {
        return None;
    }
    let cache_feedset = cache_feedset(feedset, want.include_jets);
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name();
        let Some((fs, bbox)) = parse_cache_name(&name.to_string_lossy()) else {
            continue;
        };
        if fs == cache_feedset
            // A single covering store has already been checked above.
            && !covers(&bbox, &want.bbox)
            && bbox.south <= want.bbox.north
            && bbox.north >= want.bbox.south
            && bbox.west <= want.bbox.east
            && bbox.east >= want.bbox.west
            && crate::raw_cache::covers_union(&[bbox], bbox)
        {
            candidates.push((bbox, entry.path()));
        }
    }
    // Check the cheap filename envelope before decompressing any regional files.
    if !crate::raw_cache::covers_union(
        &candidates.iter().map(|(bbox, _)| *bbox).collect::<Vec<_>>(),
        want.bbox,
    ) {
        return None;
    }
    candidates.sort_by(|a, b| {
        b.0.area_km2()
            .total_cmp(&a.0.area_km2())
            .then_with(|| a.1.cmp(&b.1))
    });
    let mut groups: BTreeMap<Vec<String>, Vec<CachedDay>> = BTreeMap::new();
    for (bbox, path) in candidates {
        let store = match CachedDay::scan(&path) {
            Ok(store) => store,
            Err(error) => {
                opts.say(&format!("[adsb] {label}: unreadable regional cache {} ({error}); checking other cached stores", path.display()));
                continue;
            }
        };
        let meta = &store.meta;
        if meta.version != 1
            || meta.bbox != bbox
            || !meta.t_start.is_finite()
            || meta.t_start > want.t_start
            || !meta.t_end.is_finite()
            || meta.t_end < want.t_end
            || !meta.geoid_n_m.is_finite()
            || meta.geoid_n_m.abs() > 120.0
            || meta.stats["include_jets"].as_bool() != Some(want.include_jets)
            || meta.stats["parse_errors"].as_u64() != Some(0)
            || !DayContext::from_stats(&meta.stats).is_some_and(|c| c.includes(context))
            || !matches_day_releases(&meta.sources, day, feedset)
        {
            continue;
        }
        let mut sources = meta.sources.clone();
        sources.sort();
        let group = groups.entry(sources).or_default();
        group.push(store);
        if crate::raw_cache::covers_union(
            &group.iter().map(|s| s.meta.bbox).collect::<Vec<_>>(),
            want.bbox,
        ) {
            opts.say(&format!(
                "[adsb] {label}: combining {} complete regional {feedset} caches for the requested area",
                group.len(),
            ));
            return Some((
                dir.to_path_buf(),
                CachedDay::regions(std::mem::take(group), want, context),
            ));
        }
    }
    None
}

fn cache_context_note(
    label: &str,
    store: &CachedDay,
    required: Option<DayContext>,
) -> Option<String> {
    required.filter(|required| !DayContext::from_stats(&store.meta.stats)
        .is_some_and(|context| context.includes(*required)))
        .map(|_| format!("{label}: legacy day cache lacks verified midnight coverage; cross-midnight flights may be missing or discontinuous; rerun online to rebuild this day"))
}

/// Cache feedset name of a day store built from `main` (prod or staging) plus optional mlatonly.
fn feedset_name(main: Feed, mlat: bool) -> String {
    format!("{}{}", main.tag_word(), if mlat { "+mlatonly" } else { "" })
}

/// Feedset of completed release tags. MLAT alone cannot stand in for a main feed.
fn feedset_of_tags(tags: &[String]) -> Option<String> {
    let has = |f: Feed| {
        tags.iter()
            .any(|t| t.contains(&format!("-{}-", f.tag_word())))
    };
    let main = if has(Feed::Prod) {
        Feed::Prod
    } else if has(Feed::Staging) {
        Feed::Staging
    } else {
        return None;
    };
    Some(feedset_name(main, has(Feed::Mlatonly)))
}

/// Best feedset obtainable from `rels` (None without a prod or staging release).
fn feedset_available(rels: &[DayRelease], include_mlat: bool) -> Option<String> {
    let main = if rels.iter().any(|r| r.feed == Feed::Prod) {
        Feed::Prod
    } else if rels.iter().any(|r| r.feed == Feed::Staging) {
        Feed::Staging
    } else {
        return None;
    };
    Some(feedset_name(
        main,
        include_mlat && rels.iter().any(|r| r.feed == Feed::Mlatonly),
    ))
}

const NO_MLATONLY: &str = "no mlatonly data in this catalogue, so aircraft located only by multilateration \
                           (transponders without ADS-B Out) are missing";

/// What a day built from feedset `fs` lacks, for warnings (`label` is the day).
fn feedset_gaps(label: &str, fs: &str, include_mlat: bool) -> Vec<String> {
    let mut gaps = Vec::new();
    if fs.starts_with("staging") {
        gaps.push(format!("{label}: prod feed unavailable, using staging"));
    }
    if include_mlat && !fs.contains("mlatonly") {
        gaps.push(format!("{label}: {NO_MLATONLY}"));
    }
    gaps
}

/// Lesser feedsets that can stand in for `want` when the day lacks a release.
fn partial_feedsets(want: &str) -> &'static [&'static str] {
    if want == "prod+mlatonly" {
        &["prod", "staging+mlatonly", "staging"]
    } else {
        &["staging"]
    }
}

/// adsb.lol publishes a UTC day's archive some hours after the day ends; a missing day younger
/// than this may still appear, an older one never will.
pub const PUBLISH_LAG_S: f64 = 2.0 * 86_400.0;

/// A cached listing must describe the requested day and the feed it claims to contain.
pub(crate) fn release_for_day(release: &DayRelease, day: (i64, u32, u32)) -> bool {
    crate::adsblol::release_repos(day).any(|repo| repo == release.repo)
        && (0..4)
            .any(|n| release.tag == crate::adsblol::tag_for(day.0, day.1, day.2, release.feed, n))
}

/// End of the usable ADS-B archive for `[t0, t1]` at time `now`, and the labels of the trailing
/// UTC days that are pending: not over yet, or over for less than [`PUBLISH_LAG_S`] with neither
/// a cached day store nor a prod/staging release (offline: no store or completed main raw feed).
/// Returns `(t1, [])`
/// when the last day is usable. Older missing days are not pending; `fetch_window` reports them.
pub fn published_until(
    t0: f64,
    t1: f64,
    cache_dir: &Path,
    offline: bool,
    now: f64,
) -> Result<(f64, Vec<String>), DataError> {
    published_until_scoped(t0, t1, cache_dir, offline, now, None)
}

/// Check recent archive availability for this search footprint and catalogue policy.
/// Filenames can rule out an unrelated cache without opening a large day store.
/// The fetch still checks the selected stores' contents and raw release identities.
pub fn published_until_for_region(
    window: (f64, f64),
    bbox: BBox,
    include_jets: bool,
    cache_dir: &Path,
    offline: bool,
    now: f64,
) -> Result<(f64, Vec<String>), DataError> {
    if !valid_cache_bbox(&bbox) {
        return Err(DataError("invalid bounding box for ADS-B availability".into()));
    }
    published_until_scoped(window.0, window.1, cache_dir, offline, now, Some((bbox, include_jets)))
}

// Regional stores can cover a request together. Only combine files that the
// loader can use together: processed catalogues with the same feedset, or raw
// pieces of one main feed. Ordinary recovery can filter raw jet checkpoints.
fn cached_main_footprint(
    directory: &Path,
    raw_releases: Option<&[DayRelease]>,
    scope: Option<(BBox, bool)>,
) -> bool {
    let Ok(entries) = std::fs::read_dir(directory) else { return false };
    let raw = raw_releases.is_some();
    let mut groups: BTreeMap<String, Vec<BBox>> = BTreeMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let parsed = if raw {
            name.strip_suffix(".fdopraw.gz")
                .and_then(|stem| parse_cache_name(&format!("{stem}.fdtrk")))
        } else {
            parse_cache_name(&name)
        };
        let Some((label, area)) = parsed else { continue };
        let feed = label.strip_suffix("+jets").unwrap_or(&label);
        if !matches!(feed, "prod" | "staging" | "prod+mlatonly" | "staging+mlatonly")
            || raw_releases.is_some_and(|rels| !rels.iter().any(|r| r.feed.tag_word() == feed))
            || !entry.path().is_file()
        {
            continue;
        }
        let Some((want, jets)) = scope else { return true };
        let has_jets = label.ends_with("+jets");
        if jets != has_jets && (!raw || jets) {
            continue;
        }
        if covers(&area, &want) {
            return true;
        }
        groups.entry(feed.to_string()).or_default().push(area);
    }
    scope.is_some_and(|(want, _)| {
        groups.values().any(|areas| crate::raw_cache::covers_union(areas, want))
    })
}

fn published_until_scoped(
    t0: f64,
    t1: f64,
    cache_dir: &Path,
    offline: bool,
    now: f64,
    scope: Option<(BBox, bool)>,
) -> Result<(f64, Vec<String>), DataError> {
    let mut until = t1;
    let mut pending = Vec::new();
    let mut net: Option<fdop_http::Net> = None;
    for day in utc_days(t0, t1).into_iter().rev() {
        let start = days_from_civil(day.0, day.1, day.2) as f64 * 86_400.0;
        let end = start + 86_400.0;
        let label = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
        let is_pending = if end > now {
            true
        } else if end + PUBLISH_LAG_S > now {
            let dir = day_dir(cache_dir, day);
            let cached = cached_main_footprint(&dir, None, scope);
            // Like the processed-cache check, this is only an availability preflight.
            // Full raw identity and integrity are verified by fetch_window, which has
            // the requested bbox, geoid and policy. Never count metadata by itself.
            let raw_cached = if cached {
                false
            } else {
                let mut rels = find_day_releases_for_fetch_cached(
                    None, day.0, day.1, day.2, &dir, true, false,
                )?
                .releases;
                let recovered =
                    crate::raw_cache::recovery_releases(&dir, &rels, day_context(day), false);
                rels.extend(recovered);
                rels.retain(|rel| matches!(rel.feed, Feed::Prod | Feed::Staging) && release_for_day(rel, day));
                let raw_scope = scope.map(|(bbox, jets)| (bbox_key(&bbox).0, jets));
                cached_main_footprint(&dir.join("raw"), Some(&rels), raw_scope)
            };
            if cached || raw_cached {
                false
            } else if offline {
                true
            } else {
                if net.is_none() {
                    net = Some(fdop_http::Net::new()?);
                }
                let rels = find_day_releases_for_fetch_cached(
                    net.as_ref(),
                    day.0,
                    day.1,
                    day.2,
                    &dir,
                    false,
                    false,
                )?
                .releases;
                !rels
                    .iter()
                    .any(|r| matches!(r.feed, Feed::Prod | Feed::Staging))
            }
        } else {
            false
        };
        if !is_pending {
            break;
        }
        until = start;
        pending.push(label);
    }
    pending.reverse();
    Ok((until.min(t1), pending))
}

/// Re-reference GNSS-derived heights from the store's geoid value to `n_target`.
pub fn adjust_geoid(store: &mut TrackStore, n_target: f64) {
    let d = (store.meta.geoid_n_m - n_target) as f32;
    if d.abs() < 0.01 {
        return;
    }
    for leg in &mut store.legs {
        for p in &mut leg.points {
            if p.alt_src != alt_src::BARO_RAW {
                p.alt_m += d;
            }
        }
    }
    store.meta.geoid_n_m = n_target;
}

fn mib(b: u64) -> f64 {
    b as f64 / 1_048_576.0
}

struct Job {
    day_idx: usize,
    day: (i64, u32, u32),
    rel: DayRelease,
}

type Part = (Vec<RawAircraft>, IngestStats);
type JobResult = (usize, String, Result<Part, DataError>);

/// Reuse only a complete raw ingest, before the day builder reconciles feeds. Opening
/// the archive belongs inside the callback so a cache hit does no archive I/O.
fn ingest_cached_release(
    dir: &Path,
    release: &DayRelease,
    spec: &IngestSpec,
    context: DayContext,
    opts: &FetchOptions,
    ingest: impl FnOnce() -> Result<Part, DataError>,
) -> Result<Part, DataError> {
    let mut partial = None;
    match crate::raw_cache::load(dir, release, spec, context) {
        Ok(Some(part)) if opts.offline || part.1.parse_errors == 0 => {
            opts.say(&format!(
                "[adsb] {}: reused completed raw feed ({} aircraft, {} points)",
                release.tag,
                part.0.len(),
                part.1.points_kept
            ));
            return Ok(part);
        }
        Ok(Some(part)) => {
            opts.say(&format!(
                "[adsb] WARNING {}: retrying known-incomplete ADS-B feed ({} unreadable trace members); may redownload {:.0} MiB",
                release.tag, part.1.parse_errors, mib(release.total_bytes())
            ));
            partial = Some(part);
        }
        Ok(None) => {}
        Err(e) => opts.say(&format!(
            "[adsb] WARNING {}: raw checkpoint unreadable ({e}); fetching the feed again",
            release.tag
        )),
    }
    let part = match ingest().and_then(|part| {
        crate::ingest::validate_trace_counts(part.1.members, part.1.parse_errors)?;
        Ok(part)
    }) {
        Ok(part) => {
            if part.1.parse_errors != 0
                && let Some(previous) = partial
            {
                opts.say(&format!(
                    "[adsb] WARNING {}: replacement still has {} unreadable trace members; retaining previously usable raw feed",
                    release.tag, part.1.parse_errors
                ));
                return Ok(previous);
            }
            part
        }
        Err(error) => {
            if let Some(previous) = partial {
                opts.say(&format!(
                    "[adsb] WARNING {}: trace repair failed ({error}); retaining previously usable raw feed",
                    release.tag
                ));
                return Ok(previous);
            }
            return Err(error);
        }
    };
    if let Err(e) = crate::raw_cache::save(dir, release, spec, context, &part) {
        // Checkpointing saves work on a retry; it must not discard a successfully
        // ingested feed. Final day-store publication retains its existing policy.
        opts.say(&format!(
            "[adsb] WARNING {}: could not checkpoint raw feed ({e}); using the completed ingest",
            release.tag
        ));
    }
    Ok(part)
}

#[derive(Debug, Default)]
struct StreamedDayFailures {
    feeds: Vec<(usize, String)>,
    caches: Vec<(usize, String)>,
    /// Optional failures whose day already has a completely ingested, published main feed.
    recovered_mlat: Vec<(usize, String)>,
}

impl StreamedDayFailures {
    fn report(&self, opts: &FetchOptions, notes: &mut Vec<String>) -> Result<(), DataError> {
        if !self.feeds.is_empty() || !self.caches.is_empty() {
            let msg = format!(
                "ADS-B fetch failed (rerun to retry incomplete feeds or caches): {}",
                self.feeds
                    .iter()
                    .chain(&self.caches)
                    .map(|(_, e)| e.as_str())
                    .collect::<Vec<_>>()
                    .join("; ")
            );
            // Missing main data keeps the existing strict policy. A cache write failure
            // remains fatal even when incomplete archive coverage is explicitly allowed.
            if !opts.allow_missing || !self.caches.is_empty() {
                return Err(DataError(msg));
            }
            opts.say(&format!("[adsb] WARNING {msg}"));
            notes.push(msg);
        }
        for (_, error) in &self.recovered_mlat {
            let note = format!(
                "MLAT-only fetch failed; using the completed main-feed catalogue; rerun online to retry the missing feed: {error}"
            );
            opts.say(&format!("[adsb] WARNING {note}"));
            notes.push(note);
        }
        Ok(())
    }
}

/// Publish completed feeds after every requested feed for the day has finished. Preserve
/// a successful main feed when MLAT fails, but never publish an MLAT-only remainder as a
/// main catalogue. The caller drains a bounded channel while workers are still running.
fn collect_streamed_days(
    results: impl IntoIterator<Item = JobResult>,
    mut remaining: Vec<usize>,
    mut finish: impl FnMut(usize, Vec<Part>, Vec<String>, String) -> Result<(), DataError>,
) -> StreamedDayFailures {
    let mut pending: BTreeMap<usize, (Vec<Part>, Vec<String>)> = BTreeMap::new();
    let mut failures = StreamedDayFailures::default();
    let mut failed_mlat = Vec::new();
    let mut published_main = HashSet::new();
    for (di, tag, result) in results {
        remaining[di] -= 1;
        match result {
            Ok(part) => {
                let (parts, tags) = pending.entry(di).or_default();
                parts.push(part);
                tags.push(tag);
            }
            Err(e) if tag.contains("-mlatonly-") => failed_mlat.push((di, e.0)),
            Err(e) => failures.feeds.push((di, e.0)),
        }
        if remaining[di] == 0
            && let Some((parts, mut tags)) = pending.remove(&di)
            && let Some(feedset) = feedset_of_tags(&tags)
        {
            tags.sort();
            if let Err(e) = finish(di, parts, tags, feedset) {
                failures.caches.push((di, e.0));
            } else {
                published_main.insert(di);
            }
        }
    }
    for (di, error) in failed_mlat {
        if published_main.contains(&di) {
            failures.recovered_mlat.push((di, error));
        } else {
            failures.feeds.push((di, error));
        }
    }
    failures
}

/// Publish rebuilt days identically whether their raw inputs came from disk or a stream.
fn publish_day(
    store: TrackStore,
    path: &Path,
    label: &str,
    opts: &FetchOptions,
) -> Result<CachedDay, DataError> {
    let (legs, points) = (store.legs.len(), store.n_points());
    let published = CachedDay::publish(store, path).map_err(|e| {
        DataError(format!(
            "could not cache completed day {}: {e}",
            path.display()
        ))
    })?;
    opts.say(&format!(
        "[adsb] {label}: built {legs} legs / {points} points -> {}",
        path.display()
    ));
    Ok(published)
}

/// A repaired raw feed can survive an interrupted day publication. Do not let the
/// older, readable-but-incomplete processed catalogue hide those recovered aircraft.
/// Original release identities retain priority. Offline requests may also use
/// validated completed replacements of the same day and feed; every original feed
/// must parse completely before normal atomic day publication replaces anything.
fn recover_parsed_day(
    dir: &Path,
    day: (i64, u32, u32),
    feedset: &str,
    spec: &IngestSpec,
    cached: &CachedDay,
    opts: &FetchOptions,
    notes: &mut Vec<String>,
) -> Option<(PathBuf, CachedDay)> {
    let errors = cached.meta.stats["parse_errors"].as_u64().filter(|&n| n > 0)?;
    if !matches_day_releases(&cached.meta.sources, day, feedset) {
        return None;
    }
    let context = day_context(day);
    let include_mlat = feedset.contains("mlatonly");
    let mut releases = crate::raw_cache::recovery_releases(dir, &[], context, include_mlat);
    releases.retain(|release| cached.meta.sources.contains(&release.tag));
    let main = if feedset.starts_with("prod") {
        Feed::Prod
    } else {
        Feed::Staging
    };
    let rebuilt = crate::raw_cache::rebuild_day(
        dir,
        &releases,
        spec,
        context,
        include_mlat,
        include_mlat.then_some(main),
        |release, error| {
            opts.say(&format!(
                "[adsb] WARNING {}: raw checkpoint unavailable during trace repair ({error}); retaining the processed catalogue",
                release.tag,
            ));
        },
    );
    let mut expected_sources = cached.meta.sources.clone();
    expected_sources.sort();
    let store = match rebuilt {
        Some((_, _, store))
            if store.meta.sources == expected_sources
                && store.meta.stats["parse_errors"].as_u64() == Some(0) =>
        {
            store
        }
        // A failed multi-feed repair can leave complete replacement checkpoints
        // beside an older incomplete day. Offline reads may reuse those bytes,
        // while online requests still let live discovery choose replacement tags.
        _ if opts.offline => {
            return retry_parsed_day(
                (dir, day, feedset),
                spec,
                cached,
                &[],
                opts,
                notes,
                |_, _, _, _| {
                    Err(DataError::new(
                        "offline trace repair cannot download a release",
                    ))
                },
            );
        }
        _ => return None,
    };
    let label = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
    let (_, key) = bbox_key(&spec.bbox);
    let path = dir.join(format!("{}_{key}.fdtrk", cache_feedset(feedset, spec.include_jets)));
    let restored = match publish_day(store, &path, &label, opts) {
        Ok(restored) => restored,
        Err(error) => {
            // This repair is optional: the caller still holds the checked original
            // inode. Preserve its usable aircraft and original parse-error warning.
            let note = format!(
                "{label}: could not publish the fully parsed local repair ({error}); retaining the incomplete processed catalogue"
            );
            opts.say(&format!("[adsb] WARNING {note}"));
            notes.push(note);
            return None;
        }
    };
    let note = format!(
        "{label}: recovered fully parsed ADS-B coverage after {errors} unreadable trace member(s) in the processed catalogue; rebuilt all original feeds from complete local raw checkpoints"
    );
    opts.say(&format!("[adsb] {note}"));
    notes.push(note);
    Some((path, restored))
}

/// Repair the original feed set of an identified, known-incomplete day. Prefer
/// complete original reports, then a validated replacement of that same feed/day.
/// Local identities can reuse complete reports but never authorize downloads.
/// Offline repair requires every selected feed to be complete before proceeding.
fn retry_parsed_day(
    (dir, day, feedset): (&Path, (i64, u32, u32), &str),
    spec: &IngestSpec,
    cached: &CachedDay,
    live_releases: &[DayRelease],
    opts: &FetchOptions,
    notes: &mut Vec<String>,
    ingest: impl Fn(
        &DayRelease,
        &IngestSpec,
        DayContext,
        &(dyn Fn(&IngestProgress) + Sync),
    ) -> Result<Part, DataError>,
) -> Option<(PathBuf, CachedDay)> {
    let unreadable = cached.meta.stats["parse_errors"]
        .as_u64()
        .filter(|&n| n > 0)?;
    if !matches_day_releases(&cached.meta.sources, day, feedset) {
        return None;
    }
    let live_releases = if opts.offline { &[][..] } else { live_releases };
    let context = day_context(day);
    let valid = |release: &DayRelease| {
        release_for_day(release, day)
            && crate::adsblol::valid_archive_parts(&release.tag, &release.parts)
    };
    let local_releases = if cached.meta.sources.iter().any(|tag| {
        !live_releases
            .iter()
            .any(|release| release.tag == *tag && valid(release))
    }) {
        crate::raw_cache::recovery_releases(dir, &[], context, feedset.contains("mlatonly"))
    } else {
        Vec::new()
    };
    let selected: Option<Vec<_>> = cached
        .meta
        .sources
        .iter()
        .map(|tag| {
            if let Some(release) = live_releases
                .iter()
                .find(|release| release.tag == *tag && valid(release))
            {
                return Some((tag.clone(), release, true, None));
            }
            let feed = [Feed::Prod, Feed::Staging, Feed::Mlatonly]
                .into_iter()
                .find(|&feed| {
                    (0..4).any(|n| *tag == crate::adsblol::tag_for(day.0, day.1, day.2, feed, n))
                })?;
            let original = local_releases
                .iter()
                .find(|release| release.tag == *tag && valid(release));
            // A changed live tag must not force a healthy original feed to be
            // downloaded again merely because another feed lost trace members.
            if let Some(release) = original
                && let Ok(Some(part)) = crate::raw_cache::load(dir, release, spec, context)
                && part.1.parse_errors == 0
            {
                return Some((tag.clone(), release, false, Some(part)));
            }
            if let Some(release) = live_releases
                .iter()
                .find(|release| release.feed == feed && valid(release))
            {
                // Discovery already chose the usable advertised tag. Its numeric
                // pod suffix is not a chronological version or a freshness policy.
                return Some((tag.clone(), release, true, None));
            }
            // A completed replacement can outlive another feed's failed repair.
            // A later lookup outage may reuse it locally, but cannot retry it.
            for release in local_releases
                .iter()
                .filter(|release| release.feed == feed && release.tag != *tag && valid(release))
            {
                if let Ok(Some(part)) = crate::raw_cache::load(dir, release, spec, context)
                    && part.1.parse_errors == 0
                {
                    return Some((tag.clone(), release, false, Some(part)));
                }
            }
            if opts.offline {
                None
            } else {
                original.map(|release| (tag.clone(), release, false, None))
            }
        })
        .collect();
    let selected = selected?;
    let replacements: Vec<_> = selected
        .iter()
        .filter(|(tag, release, _, _)| *tag != release.tag)
        .map(|(tag, release, _, _)| format!("{tag} -> {}", release.tag))
        .collect();
    let label = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
    let repair_source = if opts.offline { "local" } else { "online" };
    opts.say(&format!(
        "[adsb] WARNING {label}: repairing {unreadable} unreadable trace member(s) using required feeds {}; {}",
        selected.iter().map(|(_, release, _, _)| release.tag.as_str()).collect::<Vec<_>>().join(", "),
        if opts.offline {
            "reusing completed local raw checkpoints without downloads"
        } else {
            "may redownload missing or incomplete feeds once"
        },
    ));
    let mut parts = Vec::with_capacity(selected.len());
    let mut tags = Vec::with_capacity(selected.len());
    let mut failures = Vec::new();
    for (original_tag, release, live, retained) in selected {
        tags.push(release.tag.clone());
        let result = if let Some(part) = retained {
            Ok(part)
        } else if live {
            let progress = |p: &IngestProgress| {
                opts.say(&format!(
                    "[adsb] {} repair: {:.0}/{:.0} MiB, {} members, {} kept, {:.0}s",
                    release.tag,
                    mib(p.bytes),
                    mib(release.total_bytes()),
                    p.members,
                    p.kept_aircraft,
                    p.elapsed_s
                ));
            };
            ingest_cached_release(dir, release, spec, context, opts, || {
                let part = ingest(release, spec, context, &progress)?;
                if release.tag != original_tag && part.1.parse_errors != 0 {
                    // Raw filenames are feed/region keyed, not tag keyed. An
                    // incomplete new identity must not overwrite usable old bytes.
                    return Err(DataError::new(format!(
                        "replacement release still has {} unreadable trace member(s)",
                        part.1.parse_errors
                    )));
                }
                Ok(part)
            })
        } else {
            crate::raw_cache::load(dir, release, spec, context).and_then(|part| {
                part.ok_or_else(|| DataError::new("original raw feed is unavailable locally"))
            })
        };
        match result {
            Ok(part) if part.1.parse_errors == 0 => parts.push(part),
            Ok(part) => failures.push(format!(
                "{} still has {} unreadable trace member(s){}",
                release.tag,
                part.1.parse_errors,
                if live {
                    ""
                } else {
                    " and has no live release identity for a retry"
                }
            )),
            Err(error) => failures.push(format!("{}: {error}", release.tag)),
        }
    }
    if !failures.is_empty() {
        let note = format!(
            "{label}: {repair_source} trace repair remains incomplete ({}); retaining the previously usable processed catalogue",
            failures.join("; ")
        );
        opts.say(&format!("[adsb] WARNING {note}"));
        notes.push(note);
        return None;
    }
    tags.sort();
    let store = build_day_store(parts, spec, tags, context);
    let (_, key) = bbox_key(&spec.bbox);
    let path = dir.join(format!(
        "{}_{key}.fdtrk",
        cache_feedset(feedset, spec.include_jets)
    ));
    let restored = match publish_day(store, &path, &label, opts) {
        Ok(restored) => restored,
        Err(error) => {
            let note = format!(
                "{label}: could not publish the fully parsed {repair_source} repair ({error}); retaining the previously usable processed catalogue"
            );
            opts.say(&format!("[adsb] WARNING {note}"));
            notes.push(note);
            return None;
        }
    };
    let identity_note = if replacements.is_empty() {
        String::new()
    } else {
        format!(
            "; replacement release identities {}",
            replacements.join(", ")
        )
    };
    let method = if opts.offline {
        "rebuilt required feeds from complete local raw checkpoints without downloads"
    } else {
        "repaired required feeds online and reused complete raw checkpoints"
    };
    let note = format!(
        "{label}: recovered fully parsed ADS-B coverage after {unreadable} unreadable trace member(s); {method}{identity_note}"
    );
    opts.say(&format!("[adsb] {note}"));
    notes.push(note);
    Some((path, restored))
}

/// Tracks for `spec` (bbox + window), downloading and caching whole UTC days as needed.
pub fn fetch_window(
    spec: &IngestSpec,
    cache_dir: &Path,
    opts: &FetchOptions,
) -> Result<TrackStore, DataError> {
    fetch_window_with_discovery(
        spec,
        cache_dir,
        opts,
        find_day_releases_for_fetch_cached,
        find_staging_release_for_fetch_cached,
    )
}

fn fetch_window_with_discovery(
    spec: &IngestSpec,
    cache_dir: &Path,
    opts: &FetchOptions,
    discover: impl FnMut(
        Option<&fdop_http::Net>,
        i64,
        u32,
        u32,
        &Path,
        bool,
        bool,
    ) -> Result<crate::adsblol::ReleaseDiscovery, DataError>,
    staging: impl FnMut(
        Option<&fdop_http::Net>,
        i64,
        u32,
        u32,
        &Path,
    ) -> Result<Option<DayRelease>, DataError>,
) -> Result<TrackStore, DataError> {
    fetch_window_with_sources(
        spec,
        cache_dir,
        opts,
        discover,
        |rel, sp, context, progress| {
            let reader = crate::stream::BigStreamReader::open_sized(
                rel.parts.iter().map(|p| (p.url.clone(), p.size)).collect(),
            );
            ingest_release_day_reader(reader, rel, sp, progress, context)
        },
        staging,
    )
}

/// Share discovery, durable feed checkpoints and day assembly across archive sources.
fn fetch_window_with_sources(
    spec: &IngestSpec,
    cache_dir: &Path,
    opts: &FetchOptions,
    mut discover: impl FnMut(
        Option<&fdop_http::Net>,
        i64,
        u32,
        u32,
        &Path,
        bool,
        bool,
    ) -> Result<crate::adsblol::ReleaseDiscovery, DataError>,
    ingest: impl Fn(
        &DayRelease,
        &IngestSpec,
        DayContext,
        &(dyn Fn(&IngestProgress) + Sync),
    ) -> Result<Part, DataError>
    + Sync,
    mut staging: impl FnMut(
        Option<&fdop_http::Net>,
        i64,
        u32,
        u32,
        &Path,
    ) -> Result<Option<DayRelease>, DataError>,
) -> Result<TrackStore, DataError> {
    let feedset = if opts.include_mlat {
        "prod+mlatonly"
    } else {
        "prod"
    };
    let (rbox, key) = bbox_key(&spec.bbox);
    let day_spec = |day: (i64, u32, u32)| IngestSpec {
        bbox: rbox,
        t_start: days_from_civil(day.0, day.1, day.2) as f64 * 86_400.0 - DAY_CACHE_PAD_S,
        t_end: days_from_civil(day.0, day.1, day.2) as f64 * 86_400.0 + 86_400.0 + DAY_CACHE_PAD_S,
        geoid_n_m: spec.geoid_n_m,
        keep_unknown: true,
        include_jets: spec.include_jets,
    };
    let days = utc_days(spec.t_start, spec.t_end);
    let mut day_stores: Vec<Option<CachedDay>> = (0..days.len()).map(|_| None).collect();
    // Preserve an open, checked legacy file as a last resort for its UTC day.
    // Its filename cannot reserve a main feed or establish that MLAT is present.
    let mut unverified: Vec<_> = (0..days.len()).map(|_| None).collect();
    let mut day_releases = vec![Vec::new(); days.len()];
    let mut prod_lookup_failures = vec![None; days.len()];
    let mut mlat_discovery_outages = vec![false; days.len()];
    let mut notes: Vec<String> = Vec::new();
    let mut cache_hits = 0usize;
    let mut jobs: Vec<Job> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let net = if opts.offline {
        None
    } else {
        Some(fdop_http::Net::new()?)
    };
    for (i, &day) in days.iter().enumerate() {
        let dir = day_dir(cache_dir, day);
        let label = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
        let day_start = days_from_civil(day.0, day.1, day.2) as f64 * 86_400.0;
        let want = IngestSpec {
            t_start: spec.t_start.max(day_start),
            t_end: spec.t_end.min(day_start + 86_400.0),
            ..*spec
        };
        let required_context = (days.len() > 1).then(|| day_context(day));
        let mut partial = None;
        if let Some((mut p, mut s)) = find_cached(&dir, feedset, &want, &label, opts, required_context) {
            if let Some((path, restored)) =
                recover_parsed_day(&dir, day, feedset, &day_spec(day), &s, opts, &mut notes)
            {
                (p, s) = (path, restored);
            }
            if cache_context_note(&label, &s, required_context).is_none()
                && has_release_tags(&s.meta.sources)
                && (opts.offline
                    || !s.meta.stats["parse_errors"].as_u64().is_some_and(|n| n > 0))
            {
                opts.say(&format!(
                    "[adsb] {label}: cached {} ({} legs)",
                    p.display(),
                    s.leg_count
                ));
                day_stores[i] = Some(s);
                cache_hits += 1;
                continue;
            }
            // Keep usable reports while live metadata authorizes one attempt to
            // repair unreadable members. Raw feeds can also restore legacy source
            // identity or missing midnight boundary support.
            if has_release_tags(&s.meta.sources) {
                partial = Some((feedset, p, s));
            } else {
                unverified[i] = Some((feedset, p, s));
            }
        }
        // a store built while a release was missing: use it when nothing better exists
        let mut discovery_error = None;
        let mut mlat_discovery_failed = false;
        let rels = if opts.offline {
            Vec::new()
        } else {
            match discover(
                net.as_ref(),
                day.0,
                day.1,
                day.2,
                &dir,
                false,
                opts.include_mlat,
            ) {
                Ok(found) => {
                    if let Some(error) = found.prod_error {
                        prod_lookup_failures[i] = Some(error.to_string());
                        notes.push(format!(
                            "{label}: prod release lookup failed; staging remains available; online runs will retry prod: {error}"
                        ));
                        discovery_error = Some(error);
                    }
                    if let Some(error) = found.mlat_error {
                        mlat_discovery_failed = true;
                        mlat_discovery_outages[i] = true;
                        notes.push(format!(
                            "{label}: MLAT-only release lookup failed; newer MLAT releases could not be checked: {error}"
                        ));
                    }
                    found.releases
                }
                Err(error) => {
                    // Discovery cannot invalidate an already verified local catalogue.
                    // Keep the error until the existing partial-cache policy has run.
                    discovery_error = Some(error);
                    Vec::new()
                }
            }
        };
        let available = feedset_available(&rels, opts.include_mlat);
        for fs in partial_feedsets(feedset) {
            if partial.is_none()
                && (opts.offline
                    || discovery_error.is_some()
                    || available.as_ref().is_none_or(|a| {
                        a.as_str() == *fs
                            || (mlat_discovery_failed
                                && fs.strip_suffix("+mlatonly") == Some(a.as_str()))
                    }))
                && let Some((mut p, mut s)) = find_cached(&dir, fs, &want, &label, opts, required_context)
            {
                if let Some((path, restored)) =
                    recover_parsed_day(&dir, day, fs, &day_spec(day), &s, opts, &mut notes)
                {
                    (p, s) = (path, restored);
                }
                if has_release_tags(&s.meta.sources) {
                    partial = Some((*fs, p, s));
                    break;
                }
                unverified[i].get_or_insert((*fs, p, s));
            }
        }
        let local_recovery = opts.offline || discovery_error.is_some();
        let context_recovery = partial.as_ref().is_some_and(|(_, _, store)| {
            cache_context_note(&label, store, required_context).is_some()
        });
        let selected_main = partial.as_ref().map(|(fs, _, _)| {
            if fs.starts_with("prod") {
                Feed::Prod
            } else {
                Feed::Staging
            }
        });
        let upgrade_main = if opts.include_mlat {
            partial.as_ref().and_then(|(fs, _, _)| match *fs {
                "prod" => Some(Feed::Prod),
                "staging" => Some(Feed::Staging),
                _ => None,
            })
        } else {
            None
        };
        if (local_recovery || mlat_discovery_failed || (unverified[i].is_some() && available.is_none()))
            && (partial.is_none() || upgrade_main.is_some() || context_recovery)
        {
            // A completed raw pair can upgrade a main-only processed fallback after
            // interrupted publication. Keep its selected main feed and require MLAT
            // too. A legacy store can instead gain verified midnight support, but
            // only from the same main feed without losing any existing MLAT coverage.
            // Cached release identities cannot trigger another network request. Use
            // the same padded spec as online, never the clipped want.
            let mut rels = if mlat_discovery_failed && !local_recovery {
                // The main lookup succeeded. Keep that live identity authoritative:
                // local metadata can supply missing MLAT, never substitute staging
                // for advertised prod or authorize another archive download.
                rels.clone()
            } else {
                match discover(None, day.0, day.1, day.2, &dir, true, opts.include_mlat) {
                    Ok(found) => found.releases,
                    Err(error) if partial.is_some() || unverified[i].is_some() => {
                        let note = format!(
                            "{label}: cached release metadata unreadable ({error}); checking completed raw feeds before using the processed catalogue"
                        );
                        opts.say(&format!("[adsb] WARNING {note}"));
                        notes.push(note);
                        Vec::new()
                    }
                    Err(error) => return Err(discovery_error.unwrap_or(error)),
                }
            };
            let recovered_releases = crate::raw_cache::recovery_releases(
                &dir,
                &rels,
                day_context(day),
                opts.include_mlat,
            );
            rels.extend(recovered_releases.iter().cloned());
            let require_mlat = if context_recovery {
                rels.retain(|rel| rel.feed == Feed::Mlatonly || Some(rel.feed) == selected_main);
                partial
                    .as_ref()
                    .filter(|(fs, _, _)| fs.contains("mlatonly"))
                    .and(selected_main)
            } else {
                upgrade_main
            };
            let sp = day_spec(day);
            let context = day_context(day);
            let rebuilt = crate::raw_cache::rebuild_day(
                &dir,
                &rels,
                &sp,
                context,
                opts.include_mlat,
                require_mlat,
                |rel, error| {
                    let unavailable = if opts.offline {
                        "unavailable offline"
                    } else {
                        "unavailable during the release lookup outage"
                    };
                    let note = format!(
                        "{label}: raw checkpoint {} unreadable ({error}); {unavailable}",
                        rel.tag
                    );
                    opts.say(&format!("[adsb] WARNING {note}"));
                    notes.push(note);
                },
            );
            if let Some((main, mlat, store)) = rebuilt {
                let fs = feedset_name(main, mlat);
                notes.extend(feedset_gaps(&label, &fs, opts.include_mlat));
                if recovered_releases
                    .iter()
                    .any(|r| store.meta.sources.contains(&r.tag))
                {
                    notes.push(format!(
                        "{label}: release metadata recovered from completed raw checkpoints; newer or additional releases could not be checked"
                    ));
                }
                let path = dir.join(format!(
                    "{}_{key}.fdtrk",
                    cache_feedset(&fs, spec.include_jets)
                ));
                day_stores[i] = Some(publish_day(store, &path, &label, opts)?);
                if let Some(error) = discovery_error {
                    notes.push(format!(
                        "{label}: release lookup failed; rebuilt the main-feed catalogue from completed raw feeds; newer or additional feeds could not be checked: {error}"
                    ));
                }
                continue;
            }
        }
        if available.is_none() && partial.is_none() {
            partial = unverified[i].take();
        }
        if let Some((fs, mut path, mut store)) = partial {
            if let Some((repaired_path, repaired)) = retry_parsed_day(
                (&dir, day, fs),
                &day_spec(day),
                &store,
                &rels,
                opts,
                &mut notes,
                &ingest,
            ) {
                (path, store) = (repaired_path, repaired);
            }
            let identified = has_release_tags(&store.meta.sources);
            let source = if identified { fs } else { "unverified legacy feeds" };
            opts.say(&format!(
                "[adsb] {label}: cached {} ({} legs; {source})",
                path.display(),
                store.leg_count
            ));
            if identified {
                notes.extend(feedset_gaps(&label, fs, opts.include_mlat));
            }
            notes.extend(cache_context_note(&label, &store, required_context));
            day_stores[i] = Some(store);
            cache_hits += 1;
            if let Some(error) = discovery_error {
                notes.push(format!(
                    "{label}: release lookup failed; using the cached main-feed catalogue; newer or additional feeds could not be checked: {error}"
                ));
            }
            continue;
        }
        if local_recovery && !rels.iter().any(|rel| rel.feed == Feed::Staging) {
            if let Some(error) = discovery_error {
                // No verified main feed means the online request still failed. Do
                // not replace its cause with an offline-cache or missing-day error.
                return Err(error);
            } else {
                missing.push(format!("{label} (offline, not cached)"));
            }
            continue;
        }
        // Validated staging metadata can still supply an online day after every
        // compatible local main catalogue/checkpoint was tried. Offline and failed
        // discovery without an alternative retain their previous refusal above.
        let main = rels
            .iter()
            .find(|r| r.feed == Feed::Prod)
            .or_else(|| rels.iter().find(|r| r.feed == Feed::Staging))
            .cloned();
        let Some(main) = main else {
            missing.push(format!(
                "{label} (no prod/staging release in {})",
                crate::adsblol::release_repos(day).collect::<Vec<_>>().join(" or ")
            ));
            continue;
        };
        if main.feed == Feed::Staging {
            notes.push(format!(
                "{label}: prod release unavailable, using staging {}",
                main.tag
            ));
        }
        jobs.push(Job {
            day_idx: i,
            day,
            rel: main,
        });
        if opts.include_mlat {
            match rels.iter().find(|r| r.feed == Feed::Mlatonly) {
                Some(r) => jobs.push(Job {
                    day_idx: i,
                    day,
                    rel: r.clone(),
                }),
                // A completed local MLAT part may still join a newly streamed main
                // feed. Report missing coverage after that actual assembly finishes.
                None if mlat_discovery_failed => {}
                None => notes.push(format!("{label}: {NO_MLATONLY}")),
            }
        }
        day_releases[i] = rels;
    }
    if !missing.is_empty() {
        let msg = format!("no ADS-B data for UTC day(s): {}", missing.join("; "));
        if !opts.allow_missing {
            return Err(DataError(msg));
        }
        opts.say(&format!("[adsb] WARNING {msg}"));
        notes.push(msg);
    }
    for n in &notes {
        opts.say(&format!("[adsb] {n}"));
    }

    // ---- stream the uncached releases ----
    let mut failed = StreamedDayFailures::default();
    if !jobs.is_empty() {
        let total: u64 = jobs.iter().map(|j| j.rel.total_bytes()).sum();
        opts.say(&format!(
            "[adsb] preparing {} release(s), up to {:.0} MiB uncached, {} at a time",
            jobs.len(),
            mib(total),
            opts.parallel.max(1)
        ));
        let mut remaining = vec![0usize; days.len()];
        for job in &jobs {
            remaining[job.day_idx] += 1;
        }
        let workers = opts.parallel.max(1).min(jobs.len());
        let queue = Mutex::new(jobs.into_iter().collect::<VecDeque<Job>>());
        // Backpressure bounds completed raw releases while one day is built and saved.
        // Receiving must happen inside the scope, before joining the producers.
        let (tx, rx) = std::sync::mpsc::sync_channel::<JobResult>(workers);
        failed = std::thread::scope(|s| {
            for _ in 0..workers {
                let tx = tx.clone();
                let queue = &queue;
                let day_spec = &day_spec;
                let ingest = &ingest;
                s.spawn(move || {
                    loop {
                        let job = match queue.lock() {
                            Ok(mut q) => q.pop_front(),
                            Err(_) => None,
                        };
                        let Some(job) = job else { break };
                        let label = format!("{:04}-{:02}-{:02} {}", job.day.0, job.day.1, job.day.2, job.rel.feed.tag_word());
                        let size = job.rel.total_bytes();
                        let sp = day_spec(job.day);
                        let cb = |p: &IngestProgress| {
                            let rate = if p.elapsed_s > 0.0 { mib(p.bytes) / p.elapsed_s } else { 0.0 };
                            opts.say(&format!(
                                "[adsb] {label}: {:.0}/{:.0} MiB ({:.0}%) {:.1} MiB/s, {} members, {} kept, {:.0}s",
                                mib(p.bytes),
                                mib(size),
                                100.0 * p.bytes as f64 / size.max(1) as f64,
                                rate,
                                p.members,
                                p.kept_aircraft,
                                p.elapsed_s
                            ));
                        };
                        let context = day_context(job.day);
                        let res = ingest_cached_release(
                            &day_dir(cache_dir, job.day), &job.rel, &sp, context, opts, || {
                                ingest(&job.rel, &sp, context, &cb)
                            },
                        ).map_err(|e| DataError(format!("{label} ({}): {e}", job.rel.tag)));
                        if tx.send((job.day_idx, job.rel.tag.clone(), res)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(tx);
            collect_streamed_days(rx, remaining, |di, mut parts, mut tags, mut fs| {
                let day = days[di];
                let dir = day_dir(cache_dir, day);
                let label = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
                let sp = day_spec(day);
                let context = day_context(day);
                if mlat_discovery_outages[di] && opts.include_mlat && !fs.contains("mlatonly") {
                    // Before the main download there may have been no complete raw pair.
                    // Join any now-usable MLAT checkpoint before altitude/type reconciliation.
                    // Live identities stay authoritative, and recovered identities only load
                    // local bytes: they must never schedule or retry an archive download.
                    let recovered =
                        crate::raw_cache::recovery_releases(&dir, &day_releases[di], context, true);
                    for rel in recovered.into_iter().filter(|rel| rel.feed == Feed::Mlatonly) {
                        match crate::raw_cache::load(&dir, &rel, &sp, context) {
                            Ok(Some(part)) => {
                                parts.push(part);
                                tags.push(rel.tag.clone());
                                tags.sort();
                                fs.push_str("+mlatonly");
                                notes.push(format!(
                                    "{label}: combined the completed main feed with local MLAT-only checkpoint {}; newer MLAT releases could not be checked",
                                    rel.tag
                                ));
                                break;
                            }
                            Ok(None) => {}
                            Err(error) => notes.push(format!(
                                "{label}: MLAT-only checkpoint {} unreadable ({error}); unavailable during main-feed assembly",
                                rel.tag
                            )),
                        }
                    }
                }
                // Only completely ingested feeds reach this cache. Its actual feedset
                // lets searches use a surviving main feed with the existing warning;
                // an online retry reuses completed raw feeds and rebuilds them together
                // with new ingests for the same altitude/type reconciliation.
                if opts.include_mlat && !fs.contains("mlatonly") {
                    let note = format!("{label}: {NO_MLATONLY}");
                    if !notes.contains(&note) {
                        notes.push(note);
                    }
                }
                let store = build_day_store(parts, &sp, tags, context);
                let path = dir.join(format!(
                    "{}_{key}.fdtrk",
                    cache_feedset(&fs, spec.include_jets)
                ));
                day_stores[di] = Some(publish_day(store, &path, &label, opts)?);
                Ok(())
            })
        });
    }

    // If the recovered staging stream also fails, retain both causes in the final
    // error. A failed metadata lookup must not disappear behind a truncated archive.
    for (di, error) in &mut failed.feeds {
        if let Some(prod_error) = &prod_lookup_failures[*di] {
            error.push_str(&format!("; prod release lookup failed: {prod_error}"));
        }
    }

    // A successful lookup can advertise an upgrade over a usable local catalogue.
    // If its main archive then fails, keep that verified catalogue just as during a
    // lookup outage. Do not replace a newly published day or hide publication failures.
    if failed.caches.is_empty() {
        let mut failed_days: Vec<_> = failed.feeds.iter().map(|(di, _)| *di).collect();
        failed_days.sort_unstable();
        failed_days.dedup();
        for di in failed_days {
            if day_stores[di].is_some() {
                continue;
            }
            let day = days[di];
            let dir = day_dir(cache_dir, day);
            let label = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
            let day_start = days_from_civil(day.0, day.1, day.2) as f64 * 86_400.0;
            let want = IngestSpec {
                t_start: spec.t_start.max(day_start),
                t_end: spec.t_end.min(day_start + 86_400.0),
                ..*spec
            };
            let required_context = (days.len() > 1).then(|| day_context(day));
            let errors = failed
                .feeds
                .iter()
                .filter(|(failed_day, _)| *failed_day == di)
                .map(|(_, error)| error.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            for fs in std::iter::once(feedset).chain(partial_feedsets(feedset).iter().copied()) {
                let Some((path, store)) =
                    find_cached(&dir, fs, &want, &label, opts, required_context)
                else {
                    continue;
                };
                if !has_release_tags(&store.meta.sources) {
                    unverified[di].get_or_insert((fs, path, store));
                    continue;
                }
                let note = format!(
                    "{label}: archive fetch failed; using the cached {fs} main-feed catalogue {}; rerun online to retry the failed upgrade: {errors}",
                    path.display()
                );
                opts.say(&format!("[adsb] WARNING {note}"));
                notes.push(note);
                notes.extend(feedset_gaps(&label, fs, opts.include_mlat));
                day_stores[di] = Some(store);
                cache_hits += 1;
                failed.feeds.retain(|(failed_day, _)| *failed_day != di);
                break;
            }
            if day_stores[di].is_some() {
                continue;
            }
            // Discovery may have replaced the old staging sidecar before prod failed.
            // Recover unlisted feeds from complete raw checkpoints, but keep the
            // online identity authoritative for every feed it actually advertised.
            let context = day_context(day);
            let rels = &mut day_releases[di];
            let advertised_prod = rels.iter().any(|rel| rel.feed == Feed::Prod);
            let alternatives: Vec<_> =
                crate::raw_cache::recovery_releases(&dir, &[], context, opts.include_mlat)
                    .into_iter()
                    .filter(|rel| !rels.iter().any(|listed| listed.feed == rel.feed))
                    .collect();
            rels.extend(alternatives);
            let rebuilt = crate::raw_cache::rebuild_day(
                &dir,
                rels,
                &day_spec(day),
                context,
                opts.include_mlat,
                None,
                |rel, error| {
                    let note = format!(
                        "{label}: raw checkpoint {} unreadable ({error}); unavailable after the failed archive upgrade",
                        rel.tag
                    );
                    opts.say(&format!("[adsb] WARNING {note}"));
                    notes.push(note);
                },
            );
            if let Some((main, mlat, store)) = rebuilt {
                let fs = feedset_name(main, mlat);
                let path = dir.join(format!(
                    "{}_{key}.fdtrk",
                    cache_feedset(&fs, spec.include_jets)
                ));
                day_stores[di] = Some(publish_day(store, &path, &label, opts)?);
                let note = format!(
                    "{label}: archive fetch failed; rebuilt the {fs} main-feed catalogue from completed raw feeds; rerun online to retry the failed upgrade: {errors}"
                );
                opts.say(&format!("[adsb] WARNING {note}"));
                notes.push(note);
                if mlat {
                    let missing_mlat = format!("{label}: {NO_MLATONLY}");
                    notes.retain(|note| note != &missing_mlat);
                }
                notes.extend(feedset_gaps(&label, &fs, opts.include_mlat));
                failed.feeds.retain(|(failed_day, _)| *failed_day != di);
                continue;
            }
            // An advertised prod archive can be unavailable while staging is
            // complete. Discover that alternative only after every local recovery
            // failed; never retry the failed prod download within this request.
            // Unlisted raw identities are local recovery evidence only.
            if opts.offline || !advertised_prod {
                continue;
            }
            let alternative = match staging(net.as_ref(), day.0, day.1, day.2, &dir) {
                Ok(Some(rel))
                    if rel.feed == Feed::Staging
                        && release_for_day(&rel, day)
                        && crate::adsblol::valid_archive_parts(&rel.tag, &rel.parts) =>
                {
                    rel
                }
                Ok(Some(_)) => {
                    failed.feeds.push((di, format!(
                        "{label}: staging lookup returned an invalid release for the requested day"
                    )));
                    continue;
                }
                Ok(None) => {
                    failed.feeds.push((
                        di,
                        format!(
                            "{label}: no staging release available after the prod archive failed"
                        ),
                    ));
                    continue;
                }
                Err(error) => {
                    failed.feeds.push((di, format!(
                        "{label}: staging release lookup failed after the prod archive failed: {error}"
                    )));
                    continue;
                }
            };
            opts.say(&format!(
                "[adsb] {label}: prod archive unavailable; trying staging {}",
                alternative.tag
            ));
            let sp = day_spec(day);
            let part = match ingest_cached_release(&dir, &alternative, &sp, context, opts, || {
                ingest(&alternative, &sp, context, &|p| {
                    opts.say(&format!(
                        "[adsb] {label} staging: {:.0}/{:.0} MiB, {} members, {} kept, {:.0}s",
                        mib(p.bytes),
                        mib(alternative.total_bytes()),
                        p.members,
                        p.kept_aircraft,
                        p.elapsed_s
                    ));
                })
            }) {
                Ok(part) => part,
                Err(error) => {
                    failed.feeds.push((
                        di,
                        format!("{label} staging ({}): {error}", alternative.tag),
                    ));
                    continue;
                }
            };
            let mut parts = vec![part];
            let mut tags = vec![alternative.tag.clone()];
            // Reuse a completed requested MLAT checkpoint without downloading it
            // again. Unadvertised identities are local-only, as in raw recovery above.
            if opts.include_mlat {
                for rel in rels
                    .iter()
                    .filter(|rel| rel.feed == Feed::Mlatonly && release_for_day(rel, day))
                {
                    match crate::raw_cache::load(&dir, rel, &sp, context) {
                        Ok(Some(part)) => {
                            parts.push(part);
                            tags.push(rel.tag.clone());
                            break;
                        }
                        Ok(None) => {}
                        Err(error) => notes.push(format!(
                            "{label}: completed MLAT checkpoint {} unreadable ({error}); unavailable for staging recovery",
                            rel.tag
                        )),
                    }
                }
            }
            let mlat = tags.len() > 1;
            tags.sort();
            let fs = feedset_name(Feed::Staging, mlat);
            let store = build_day_store(parts, &sp, tags, context);
            let path = dir.join(format!(
                "{}_{key}.fdtrk",
                cache_feedset(&fs, spec.include_jets)
            ));
            day_stores[di] = Some(publish_day(store, &path, &label, opts)?);
            let note = format!(
                "{label}: prod archive fetch failed; recovered the {fs} main-feed catalogue from staging {}; rerun online to retry prod: {errors}",
                alternative.tag
            );
            opts.say(&format!("[adsb] WARNING {note}"));
            notes.push(note);
            if mlat {
                let missing_mlat = format!("{label}: {NO_MLATONLY}");
                notes.retain(|note| note != &missing_mlat);
            }
            notes.extend(feedset_gaps(&label, &fs, opts.include_mlat));
            failed.feeds.retain(|(failed_day, _)| *failed_day != di);
        }
    }

    // A final archive or staging failure can leave only an old, unattributed
    // catalogue. Preserve the failure reason and expose its provenance warning
    // in the result. A failed cache publication remains fatal.
    if failed.caches.is_empty() {
        for (di, fallback) in unverified.into_iter().enumerate() {
            let Some((_, path, store)) = fallback else { continue };
            if day_stores[di].is_some() || !failed.feeds.iter().any(|(i, _)| *i == di) {
                continue;
            }
            let day = days[di];
            let label = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
            for (_, error) in failed.feeds.iter().filter(|(i, _)| *i == di) {
                notes.push(format!(
                    "{label}: archive fetch failed; using unverified legacy cache {}: {error}",
                    path.display()
                ));
            }
            day_stores[di] = Some(store);
            cache_hits += 1;
            failed.feeds.retain(|(i, _)| *i != di);
        }
    }

    failed.report(opts, &mut notes)?;

    // ---- combine ----
    for (day, store) in days.iter().zip(&day_stores) {
        let Some(store) = store else { continue };
        if !has_release_tags(&store.meta.sources) {
            let note = format!(
                "{:04}-{:02}-{:02}: legacy day cache has no release tags; its source day and feed coverage could not be verified",
                day.0, day.1, day.2
            );
            opts.say(&format!("[adsb] WARNING {note}"));
            notes.push(note);
        }
        if let Some(errors) = store.meta.stats["parse_errors"].as_u64().filter(|n| *n > 0)
        {
            let note = format!(
                "{:04}-{:02}-{:02}: {errors} ADS-B trace members could not be parsed; aircraft from those traces may be missing",
                day.0, day.1, day.2
            );
            opts.say(&format!("[adsb] WARNING {note}"));
            notes.push(note);
        }
    }
    let stores: Vec<CachedDay> = day_stores.into_iter().flatten().collect();
    if stores.is_empty() {
        return Err(DataError(
            "no ADS-B day stores available for the window".into(),
        ));
    }
    let mut stores = load_selected_stores(stores, spec)?;
    let mut day_stats = Vec::new();
    for s in &mut stores {
        adjust_geoid(s, spec.geoid_n_m);
        day_stats.push(serde_json::json!({"sources": s.meta.sources, "stats": s.meta.stats}));
    }
    let mut merged = merge_stores(stores, DAY_JOIN_GAP_S);
    // An adjoining day's type can identify the whole flight. Dropping its unknown
    // half before the merge would discard geometry that now has a known type.
    if !spec.keep_unknown {
        merged.legs.retain(|l| l.engine != EngineClass::Unknown);
    }
    if !spec.include_jets {
        merged.legs.retain(|l| l.engine != EngineClass::Jet);
    }
    let mut out = merged.into_filtered(&spec.bbox, spec.t_start, spec.t_end);
    out.meta.geoid_n_m = spec.geoid_n_m;
    out.meta.stats = serde_json::json!({
        "legs": out.legs.len(),
        "points": out.n_points(),
        "days": days.iter().map(|d| format!("{:04}-{:02}-{:02}", d.0, d.1, d.2)).collect::<Vec<_>>(),
        "cache_hits": cache_hits,
        "feedset": feedset,
        "include_jets": spec.include_jets,
        "notes": notes,
        "day_stores": day_stats,
        "leg_boundaries": out.meta.stats.get("leg_boundaries").cloned().unwrap_or_default(),
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::build_store;
    use crate::ingest::{ingest_day_reader, ingest_reader};

    #[test]
    fn turning_flights_outside_the_endpoint_rectangle_survive_ingest_and_offline_cache() {
        use crate::ingest::tests::{T0, gz, tar_of};
        use fdop_types::geo::{Enu, add, ecef_to_geodetic, scale};

        for (lat, lon) in [(0.0, 0.0), (40.0, 179.999), (-40.0, -179.999)] {
            for feed in [Feed::Prod, Feed::Staging] {
                let frame = Enu::new(lat, lon, 0.0);
                let center_time = 43_200.0;
                let samples: Vec<_> = [-42.0, -14.0, 14.0, 42.0]
                    .into_iter()
                    .map(|t: f64| {
                        let theta = t * 0.05;
                        let p = frame.to_ecef([1800.0 * theta.sin(), 1800.0 * theta.cos(), 1000.0]);
                        let v = frame.vec_to_ecef([90.0 * theta.cos(), -90.0 * theta.sin(), 0.0]);
                        let (lat, lon, alt) = ecef_to_geodetic(p);
                        let local = Enu::new(lat, lon, 0.0).vec_from_ecef(v);
                        let row = serde_json::json!([
                            center_time + t,
                            lat,
                            lon,
                            alt / fdop_types::FT_TO_M,
                            local[0].hypot(local[1]) / fdop_types::KT_TO_MPS,
                            local[0].atan2(local[1]).to_degrees(),
                            8,
                            local[2] / fdop_types::FPM_TO_MPS,
                            null,
                            "adsb_icao"
                        ]);
                        (row, p, v)
                    })
                    .collect();
                let midpoint = add(
                    scale(add(samples[1].1, samples[2].1), 0.5),
                    scale(fdop_types::geo::sub(samples[1].2, samples[2].2), 28.0 / 8.0),
                );
                let (query_lat, query_lon, _) = ecef_to_geodetic(midpoint);
                let want = IngestSpec {
                    bbox: BBox::new(
                        query_lat - 0.000_01,
                        query_lon - 0.000_01,
                        query_lat + 0.000_01,
                        query_lon + 0.000_01,
                    ),
                    t_start: T0 + center_time - 1.0,
                    t_end: T0 + center_time + 1.0,
                    geoid_n_m: 0.0,
                    keep_unknown: true,
                    include_jets: false,
                };
                let full_spec = IngestSpec {
                    bbox: BBox::new(lat - 0.1, -180.0, lat + 0.1, 180.0),
                    t_start: T0 - DAY_CACHE_PAD_S,
                    t_end: T0 + 86_400.0 + DAY_CACHE_PAD_S,
                    ..want
                };
                let rows: Vec<_> = samples.iter().map(|(row, _, _)| row.clone()).collect();
                let read = |rows: &[serde_json::Value], spec: &IngestSpec| {
                    let json = serde_json::json!({"icao":"000001", "t":"PC12", "timestamp":T0, "trace":rows});
                    let archive = tar_of(&[("trace_full_000001.json", gz(&json.to_string()))]);
                    ingest_reader(archive.as_slice(), feed.label(), spec, &|_| {}).unwrap()
                };
                let full_part = read(&rows, &full_spec);
                assert_eq!(full_part.0.len(), 1);
                assert_eq!(full_part.0[0].points.len(), 4);
                for pair in full_part.0[0].points.windows(2) {
                    assert!(!want.bbox.may_intersect_timed_segment(
                        (pair[0].t, pair[0].lat, pair[0].lon),
                        (pair[1].t, pair[1].lat, pair[1].lon),
                        (want.t_start, want.t_end),
                    ));
                }
                let recovered = read(&rows, &want);
                assert_eq!(recovered.1.kept_aircraft, 1);
                assert_eq!(recovered.1.points_kept, 4);
                assert_eq!(
                    serde_json::to_value(&recovered.0).unwrap(),
                    serde_json::to_value(&full_part.0).unwrap()
                );

                let day = (2026, 9, 8);
                let tag = crate::adsblol::tag_for(day.0, day.1, day.2, feed, 0);
                let full_store = build_day_store(
                    vec![full_part],
                    &full_spec,
                    vec![tag.clone()],
                    day_context(day),
                );
                let fresh_store =
                    build_day_store(vec![recovered], &want, vec![tag], day_context(day));
                let expected = fresh_store.filtered(&want.bbox, want.t_start, want.t_end);
                assert_eq!(expected.legs.len(), 1);
                assert_same_legs(&expected.legs, &full_store.legs);
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                let cache = std::env::temp_dir()
                    .join(format!("fdop-turn-crop-{}-{nonce}", std::process::id()));
                let path = day_dir(&cache, day).join(format!(
                    "{}_{}.fdtrk",
                    feed.tag_word(),
                    bbox_key(&full_spec.bbox).1
                ));
                full_store.save(&path).unwrap();
                let original = std::fs::read(&path).unwrap();
                let got = fetch_window(
                    &want,
                    &cache,
                    &FetchOptions {
                        offline: true,
                        include_mlat: false,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert_eq!(got.meta.stats["cache_hits"], 1);
                assert_same_legs(&got.legs, &expected.legs);
                assert_eq!(std::fs::read(&path).unwrap(), original);

                // Raw reports remain available for another feed to supply the missing
                // endpoint vector. Until that happens, the final crop keeps its original
                // complete-turn requirement and the stored telemetry stays unavailable.
                for field in [4, 5] {
                    let mut partial = rows.clone();
                    partial[1][field] = serde_json::Value::Null;
                    let retained = read(&partial, &want);
                    assert_eq!(retained.1.points_kept, 4);
                    assert_eq!(
                        serde_json::to_value(&retained.0).unwrap(),
                        serde_json::to_value(&read(&partial, &full_spec).0).unwrap()
                    );
                    let unresolved = build_day_store(vec![retained], &want, vec![], day_context(day));
                    assert!(
                        unresolved
                            .filtered(&want.bbox, want.t_start, want.t_end)
                            .legs
                            .is_empty()
                    );
                }
                for failure in [
                    "stale",
                    "supersonic",
                    "straight",
                    "gap",
                    "restart",
                    "ground",
                ] {
                    let mut refused = rows.clone();
                    match failure {
                        "stale" => refused[1][6] = serde_json::json!(9),
                        "supersonic" => {
                            refused[1][4] = serde_json::json!(
                                (fdop_types::C_SOUND + 1.0) / fdop_types::KT_TO_MPS
                            )
                        }
                        "straight" => refused[2][5] = refused[1][5].clone(),
                        "gap" => refused[2][0] = serde_json::json!(center_time + 16.0),
                        "restart" => refused[2][6] = serde_json::json!(10),
                        "ground" => refused.insert(
                            2,
                            serde_json::json!([center_time, null, null, "ground", 0, 0, 0, 0]),
                        ),
                        _ => unreachable!(),
                    }
                    assert!(
                        read(&refused, &want).0.is_empty(),
                        "{lat}/{lon}/{feed:?}/{failure}"
                    );
                }
            }
        }
    }

    /// Compare the complete persisted leg contents, including missing-value NaN payloads.
    #[track_caller]
    fn assert_same_legs(actual: &[FlightLeg], expected: &[FlightLeg]) {
        assert_eq!(actual.len(), expected.len(), "leg count");
        for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
            assert_eq!(
                (&a.key, &a.icao, &a.reg, &a.typ, &a.source, a.engine),
                (&b.key, &b.icao, &b.reg, &b.typ, &b.source, b.engine),
                "leg {i} metadata"
            );
            assert_eq!(a.points.len(), b.points.len(), "leg {i} point count");
            let bits = |p: &fdop_types::store::TrackPoint| {
                (
                    p.t.to_bits(),
                    p.lat.to_bits(),
                    p.lon.to_bits(),
                    p.alt_m.to_bits(),
                    p.gs_mps.to_bits(),
                    p.track_deg.to_bits(),
                    p.vrate_mps.to_bits(),
                    p.alt_src,
                    p.flags,
                )
            };
            for (j, (a, b)) in a.points.iter().zip(&b.points).enumerate() {
                assert_eq!(bits(a), bits(b), "leg {i} point {j}");
            }
        }
    }

    fn local_archive_fixture_dir(label: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "fdop-local-import-{label}-{}-{nonce}", std::process::id(),
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn local_archive_tar(day: (i64, u32, u32), feed: Feed, traces: &[(&str, String)]) -> Vec<u8> {
        local_archive_tar_revision(day, feed, 0, traces)
    }

    fn local_archive_tar_revision(
        day: (i64, u32, u32),
        feed: Feed,
        revision: u32,
        traces: &[(&str, String)],
    ) -> Vec<u8> {
        use crate::ingest::tests::{gz, tar_of};
        let (y, m, d) = day;
        let tag = crate::adsblol::tag_for(y, m, d, feed, revision);
        let readme = format!(
            "This is a database for the day of {y:04}-{m:02}-{d:02} of all aircraft known to adsb.lol.\nGitHub Release: {tag}\nOriginal Path: /var/globe_history/{y:04}/{m:02}/{d:02}\nPod of origin: planes-readsb-{}-{revision}\n",
            feed.tag_word(),
        );
        let mut members = vec![("./README.txt", readme.into_bytes())];
        members.extend(traces.iter().map(|(name, text)| (*name, gz(text))));
        tar_of(&members)
    }

    #[test]
    fn local_split_archives_build_the_normal_offline_day_cache() {
        use crate::ingest::tests::{T0, pc12_json, spec};
        let dir = local_archive_fixture_dir("split");
        let cache = dir.join("cache");
        let day = (2026, 9, 8);
        let full = spec();
        let narrow = IngestSpec { t_start: T0 + 70_030.0, t_end: T0 + 70_035.0, ..full };
        let opts = FetchOptions { offline: true, ..Default::default() };
        let mut direct = Vec::new();
        let mut tags = Vec::new();
        let context = day_context(day);
        let sp = IngestSpec {
            t_start: T0 - DAY_CACHE_PAD_S, t_end: T0 + 86_400.0 + DAY_CACHE_PAD_S,
            ..full
        };
        for feed in [Feed::Prod, Feed::Mlatonly] {
            let trace = if feed == Feed::Prod { pc12_json() } else {
                pc12_json().replace("A1B2C3", "D4E5F6").replace("PC12", "C208")
            };
            let bytes = local_archive_tar(day, feed, &[("trace_full_synthetic.json", trace)]);
            let tag = crate::adsblol::tag_for(day.0, day.1, day.2, feed, 0);
            if feed == Feed::Prod {
                // Split through headers and compressed members, not only tar block boundaries.
                for (i, chunk) in bytes.chunks(777).enumerate() {
                    let suffix = format!("{}{}", char::from(b'a' + (i / 26) as u8), char::from(b'a' + (i % 26) as u8));
                    std::fs::write(dir.join(format!("{tag}.tar.{suffix}")), chunk).unwrap();
                }
            } else {
                std::fs::write(dir.join(format!("{tag}.tar")), &bytes).unwrap();
            }
            direct.push(ingest_day_reader(bytes.as_slice(), feed.label(), &sp, &|_| {}, context).unwrap());
            tags.push(tag);
        }
        assert_eq!(import_archives(std::slice::from_ref(&dir), &narrow, &cache, &opts).unwrap(), 2);
        let got = fetch_window(&full, &cache, &opts).unwrap();
        let expected = merge_stores(vec![build_day_store(direct, &sp, tags, context)], DAY_JOIN_GAP_S)
            .into_filtered(&full.bbox, full.t_start, full.t_end);
        assert!(!expected.legs.is_empty());
        assert_same_legs(&got.legs, &expected.legs);
        assert_eq!(got.meta.stats["cache_hits"], 1);
        assert!(got.meta.stats["notes"].as_array().unwrap().is_empty());
        assert_eq!(got.legs.iter().map(|leg| &leg.icao).collect::<HashSet<_>>().len(), 2);
        assert!(!day_dir(&cache, day).join("releases.json").exists());
        assert!(got.n_points() > fetch_window(&narrow, &cache, &opts).unwrap().n_points());
        assert_eq!(import_archives(std::slice::from_ref(&dir), &full, &cache, &opts).unwrap(), 0);

        // Importing one UTC day cannot certify the adjoining local-date day.
        let missing_day = IngestSpec { t_end: T0 + 86_410.0, ..full };
        let error = fetch_window(&missing_day, &cache, &opts).unwrap_err().to_string();
        assert!(error.contains("2026-09-09") && error.contains("offline, not cached"));
    }

    #[test]
    fn local_import_ignores_unrequested_incomplete_days_and_disabled_feeds() {
        use crate::ingest::tests::{T0, pc12_json, spec};
        let dir = local_archive_fixture_dir("selected-archives");
        let unrelated = local_archive_fixture_dir("unrequested-revisions");
        let cache = dir.join("cache");
        let day = (2026, 9, 8);
        let spec = spec();
        let opts = FetchOptions {
            offline: true,
            include_mlat: false,
            ..Default::default()
        };
        let bytes = local_archive_tar(day, Feed::Prod, &[("trace_full_a1b2c3.json", pc12_json())]);
        let tag = crate::adsblol::tag_for(day.0, day.1, day.2, Feed::Prod, 0);
        std::fs::write(dir.join(format!("{tag}.tar")), &bytes).unwrap();
        // Both incomplete families lack their first split part. Neither is needed
        // by this request, and a different day's ambiguous revisions are irrelevant.
        for name in [
            "v2026.09.08-planes-readsb-mlatonly-0.tar.ab",
            "v2026.09.09-planes-readsb-prod-0.tar.ab",
        ] {
            std::fs::write(dir.join(name), b"incomplete unrequested download").unwrap();
        }
        let unrelated_file = unrelated.join("v2026.09.07-planes-readsb-prod-0.tar");
        std::fs::write(&unrelated_file, b"unrequested revision zero").unwrap();
        std::fs::write(
            unrelated.join("v2026.09.07-planes-readsb-prod-1.tar"),
            b"unrequested revision one",
        )
        .unwrap();
        let paths = [dir.clone(), unrelated, unrelated_file.clone()];
        assert_eq!(import_archives(&paths, &spec, &cache, &opts).unwrap(), 1);
        let actual = fetch_window(&spec, &cache, &opts).unwrap();
        let context = day_context(day);
        let sp = IngestSpec {
            t_start: T0 - DAY_CACHE_PAD_S,
            t_end: T0 + 86_400.0 + DAY_CACHE_PAD_S,
            ..spec
        };
        let direct = ingest_day_reader(bytes.as_slice(), "prod", &sp, &|_| {}, context).unwrap();
        let expected = merge_stores(
            vec![build_day_store(vec![direct], &sp, vec![tag.clone()], context)],
            DAY_JOIN_GAP_S,
        )
        .into_filtered(&spec.bbox, spec.t_start, spec.t_end);
        assert!(!expected.legs.is_empty());
        assert_same_legs(&actual.legs, &expected.legs);
        assert_eq!(actual.meta.sources, vec![tag]);
        assert_eq!(actual.meta.stats["cache_hits"], 1);
        assert!(!day_dir(&cache, (2026, 9, 7)).exists());
        assert!(!day_dir(&cache, (2026, 9, 9)).exists());

        // Selecting those same feeds or days restores all family checks before
        // importing anything, even when a different selected family is complete.
        for (label, requested, selected_opts, message) in [
            (
                "selected-mlat",
                spec,
                FetchOptions { include_mlat: true, ..opts.clone() },
                "incomplete local archive family v2026.09.08-planes-readsb-mlatonly-0",
            ),
            (
                "selected-next-day",
                IngestSpec { t_end: T0 + 86_410.0, ..spec },
                opts.clone(),
                "incomplete local archive family v2026.09.09-planes-readsb-prod-0",
            ),
            (
                "selected-revisions",
                IngestSpec { t_start: T0 - 1.0, ..spec },
                opts.clone(),
                "multiple local release revisions",
            ),
        ] {
            let destination = cache.join(label);
            let error = import_archives(&paths, &requested, &destination, &selected_opts).unwrap_err();
            assert!(error.0.contains(message), "{label}: {error}");
            assert!(!destination.exists(), "{label} published selected incomplete data");
        }
        let error = import_archives(&[unrelated_file], &spec, &cache, &opts).unwrap_err();
        assert!(error.0.contains("no local archives match the requested UTC days and enabled feeds"));
    }

    #[test]
    fn importing_mlat_upgrades_main_reports_and_preserves_jet_policy() {
        use crate::ingest::tests::{pc12_json, spec};
        let dir = local_archive_fixture_dir("feeds");
        let cache = dir.join("cache");
        let day = (2026, 9, 8);
        let spec = spec();
        let opts = FetchOptions { offline: true, ..Default::default() };
        let main = dir.join("v2026.09.08-planes-readsb-prod-0.tar");
        let mlat = dir.join("v2026.09.08-planes-readsb-mlatonly-0.tar");
        std::fs::write(&main, local_archive_tar(day, Feed::Prod, &[
            ("trace_full_a1b2c3.json", pc12_json()),
            ("trace_full_000001.json", pc12_json().replace("A1B2C3", "000001").replace("PC12", "B738")),
        ])).unwrap();
        std::fs::write(&mlat, local_archive_tar(day, Feed::Mlatonly, &[
            ("trace_full_d4e5f6.json", pc12_json().replace("A1B2C3", "D4E5F6").replace("PC12", "C208")),
        ])).unwrap();
        assert_eq!(import_archives(std::slice::from_ref(&main), &spec, &cache, &opts).unwrap(), 1);
        let main_only = fetch_window(&spec, &cache, &opts).unwrap();
        assert!(main_only.meta.stats["notes"].as_array().unwrap().iter().any(|note|
            note.as_str().unwrap().contains(NO_MLATONLY)));
        assert_eq!(import_archives(std::slice::from_ref(&mlat), &spec, &cache, &opts).unwrap(), 1);
        let both = fetch_window(&spec, &cache, &opts).unwrap();
        assert!(both.n_points() > main_only.n_points());
        assert!(both.meta.stats["notes"].as_array().unwrap().is_empty());
        assert!(both.legs.iter().all(|leg| leg.engine != EngineClass::Jet));

        let jets = IngestSpec { include_jets: true, ..spec };
        assert!(fetch_window(&jets, &cache, &opts).is_err());
        assert_eq!(import_archives(&[main, mlat], &jets, &cache, &opts).unwrap(), 2);
        let expanded = fetch_window(&jets, &cache, &opts).unwrap();
        assert!(expanded.legs.iter().any(|leg| leg.engine == EngineClass::Jet));
        assert!(expanded.n_points() > both.n_points());
        assert_same_legs(&fetch_window(&spec, &cache, &opts).unwrap().legs, &both.legs);
    }

    #[test]
    fn reimport_repairs_partially_parsed_day_and_raw_files_without_losing_a_usable_copy() {
        use crate::ingest::tests::{pc12_json, spec};
        let spec = spec();
        let day = (2026, 9, 8);
        let opts = FetchOptions { offline: true, include_mlat: false, ..Default::default() };
        let dir = local_archive_fixture_dir("repair");
        let cache = dir.join("cache");
        let path = dir.join("v2026.09.08-planes-readsb-prod-0.tar");
        let archive = |second: String| local_archive_tar(day, Feed::Prod, &[
            ("trace_full_a1b2c3.json", pc12_json()), ("trace_full_d4e5f6.json", second),
        ]);
        let mut damaged = archive("broken".into());
        let mut repaired = archive(pc12_json().replace("A1B2C3", "D4E5F6"));
        // Keep the release-part identity (including byte count) unchanged. A raw
        // hit therefore has to notice its parse errors, just like the day cache.
        let size = damaged.len().max(repaired.len());
        damaged.resize(size, 0);
        repaired.resize(size, 0);
        let import = || import_archives(std::slice::from_ref(&path), &spec, &cache, &opts);
        std::fs::write(&path, damaged).unwrap();
        assert_eq!(import().unwrap(), 1);
        let before = fetch_window(&spec, &cache, &opts).unwrap();
        assert_eq!(before.legs.len(), 1);
        assert_eq!(before.meta.stats["day_stores"][0]["stats"]["parse_errors"], 1);
        let day_path = day_dir(&cache, day);
        let (_, key) = bbox_key(&spec.bbox);
        let day_file = day_path.join(format!("prod_{key}.fdtrk"));
        let raw_file = day_path.join("raw").join(format!("prod_{key}.fdopraw.gz"));
        let saved = [day_file, raw_file].map(|path| {
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        });
        assert!(import().unwrap_err().to_string().contains("replacement still has 1 unreadable"));
        for (path, bytes) in saved {
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
        let retained = fetch_window(&spec, &cache, &opts).unwrap();
        assert_same_legs(&retained.legs, &before.legs);
        assert_eq!(retained.meta.stats["notes"], before.meta.stats["notes"]);

        std::fs::write(&path, repaired).unwrap();
        assert_eq!(import().unwrap(), 1);
        let recovered = fetch_window(&spec, &cache, &opts).unwrap();
        assert!(recovered.legs.iter().any(|leg| leg.icao == "d4e5f6"));
        assert!(recovered.legs.iter().any(|leg| leg.icao == "a1b2c3"));
        assert_eq!(recovered.meta.stats["notes"], serde_json::json!([]));
        assert_eq!(import().unwrap(), 0);
    }


    #[test]
    fn advertised_replacement_tags_restore_aircraft_and_preserve_complete_original_feeds() {
        use crate::ingest::tests::{gz, pc12_json, tar_of};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let day = (2026, 9, 8);
        let context = day_context(day);
        for (main, include_mlat, affected, include_jets, old_suffix, new_suffix) in [
            (Feed::Prod, false, 0, false, 0, 1),
            (Feed::Prod, true, 0, false, 0, 1),
            (Feed::Prod, true, 1, true, 2, 0),
            (Feed::Staging, false, 0, false, 1, 0),
            (Feed::Staging, true, 0, true, 0, 2),
            (Feed::Staging, true, 1, false, 3, 1),
        ] {
            for problem in [
                "repair",
                "transfer",
                "partial",
                "truncated",
                "wrong day",
                "wrong feed",
                "bad parts",
                "offline",
                "healthy",
                "exact live",
                "lookup",
            ] {
                if problem != "repair" && (main != Feed::Prod || !include_mlat || affected != 0) {
                    continue;
                }
                let mut f = offline_raw_fixture(main, include_jets);
                f.want.keep_unknown = true;
                let count = if include_mlat { 2 } else { 1 };
                let retag = |release: &mut DayRelease, suffix| {
                    release.tag =
                        crate::adsblol::tag_for(day.0, day.1, day.2, release.feed, suffix);
                    release.parts[0].name = format!("{}.tar", release.tag);
                    release.parts[0].url = format!("https://example.invalid/{}.tar", release.tag);
                };
                let first = pc12_json();
                let second = first.replace("A1B2C3", "D4E5F6").replace("PC12", "C208");
                let archive = |second: &str| {
                    tar_of(&[
                        ("trace_full_a1b2c3.json", gz(&first)),
                        ("trace_full_d4e5f6.json", gz(second)),
                    ])
                };
                let mut complete = archive(&second);
                let mut damaged = archive("broken");
                let size = complete.len().max(damaged.len());
                complete.resize(size, 0);
                damaged.resize(size, 0);
                f.archives[affected] = complete;
                f.releases[affected] =
                    checkpoint_release(f.releases[affected].feed, &f.archives[affected]);
                let decode = |bytes: &[u8]| {
                    ingest_day_reader(
                        bytes,
                        f.releases[affected].feed.label(),
                        &f.spec,
                        &|_| {},
                        context,
                    )
                    .unwrap()
                };
                let complete_part = decode(&f.archives[affected]);
                f.parts[affected] = if problem == "healthy" {
                    complete_part.clone()
                } else {
                    decode(&damaged)
                };
                for i in 0..count {
                    retag(&mut f.releases[i], old_suffix);
                    f.checkpoint(i);
                }
                let mut advertised = f.releases[..count].to_vec();
                for release in &mut advertised {
                    retag(release, new_suffix);
                }
                let replacement = advertised[affected].clone();
                match problem {
                    "wrong day" => {
                        advertised[affected].tag =
                            crate::adsblol::tag_for(2026, 9, 9, main, new_suffix);
                        advertised[affected].parts[0].name =
                            format!("{}.tar", advertised[affected].tag);
                    }
                    "wrong feed" => {
                        advertised[affected].feed = Feed::Staging;
                        retag(&mut advertised[affected], new_suffix);
                    }
                    "bad parts" => advertised[affected].parts[0].name = "unrelated.tar".into(),
                    "exact live" => advertised.push(f.releases[affected].clone()),
                    "lookup" => {
                        advertised.retain(|release| release.feed != f.releases[affected].feed)
                    }
                    _ => {}
                }
                let mut original_tags: Vec<_> =
                    f.releases[..count].iter().map(|r| r.tag.clone()).collect();
                original_tags.sort();
                let fs = feedset_name(main, include_mlat);
                let path = f.dir.join(format!(
                    "{}_{}.fdtrk",
                    cache_feedset(&fs, include_jets),
                    bbox_key(&f.spec.bbox).1,
                ));
                let original = build_day_store(
                    f.parts[..count].to_vec(),
                    &f.spec,
                    original_tags.clone(),
                    context,
                );
                original.save(&path).unwrap();
                let mut saved = vec![(path.clone(), std::fs::read(&path).unwrap())];
                for release in &f.releases[..count] {
                    let raw = crate::raw_cache::path(&f.dir, release, &f.spec);
                    saved.push((raw.clone(), std::fs::read(raw).unwrap()));
                }
                let original = merge_stores(vec![original], DAY_JOIN_GAP_S).into_filtered(
                    &f.want.bbox,
                    f.want.t_start,
                    f.want.t_end,
                );
                let repaired = matches!(problem, "repair" | "exact live");
                let mut expected_releases = f.releases[..count].to_vec();
                if problem == "repair" {
                    expected_releases[affected] = replacement.clone();
                }
                let mut expected_tags: Vec<_> =
                    expected_releases.iter().map(|r| r.tag.clone()).collect();
                expected_tags.sort();
                let mut parts = f.parts[..count].to_vec();
                parts[affected] = complete_part;
                let expected = merge_stores(
                    vec![build_day_store(
                        parts,
                        &f.spec,
                        expected_tags.clone(),
                        context,
                    )],
                    DAY_JOIN_GAP_S,
                )
                .into_filtered(&f.want.bbox, f.want.t_start, f.want.t_end);
                if problem != "healthy" {
                    assert!(!original.legs.iter().any(|leg| leg.icao == "d4e5f6"));
                }
                assert!(expected.legs.iter().any(|leg| leg.icao == "d4e5f6"));

                let messages = Arc::new(Mutex::new(Vec::<String>::new()));
                let log = messages.clone();
                let opts = FetchOptions {
                    offline: problem == "offline",
                    include_mlat,
                    progress: Some(Arc::new(move |line| {
                        log.lock().unwrap().push(line.to_owned())
                    })),
                    ..Default::default()
                };
                let downloads = [AtomicUsize::new(0), AtomicUsize::new(0)];
                let cached = CachedDay::scan(&path).unwrap();
                let mut notes = Vec::new();
                let result = retry_parsed_day(
                    (&f.dir, day, &fs),
                    &f.spec,
                    &cached,
                    &advertised,
                    &opts,
                    &mut notes,
                    |release, spec, context, progress| {
                        let i = usize::from(release.feed == Feed::Mlatonly);
                        assert_eq!(i, affected, "a complete original feed must stay local");
                        let expected_tag = if problem == "exact live" {
                            &f.releases[i].tag
                        } else {
                            &replacement.tag
                        };
                        assert_eq!(&release.tag, expected_tag);
                        downloads[i].fetch_add(1, Ordering::Relaxed);
                        assert!(
                            messages
                                .lock()
                                .unwrap()
                                .iter()
                                .any(|line| line.contains(&release.tag)
                                    && line.contains("may redownload"))
                        );
                        if problem == "transfer" {
                            return Err(DataError::new("synthetic replacement transfer failure"));
                        }
                        let bytes = if problem == "partial" {
                            &damaged
                        } else {
                            &f.archives[i]
                        };
                        let end = bytes.len() - usize::from(problem == "truncated") * 512;
                        ingest_day_reader(
                            &bytes[..end],
                            release.feed.label(),
                            spec,
                            progress,
                            context,
                        )
                    },
                );
                let was_repaired = result.is_some();
                let got = result.map(|(_, store)| store).unwrap_or(cached);
                let selection = got.bounds.keys().cloned().collect();
                let got =
                    merge_stores(vec![got.load_selected(&selection).unwrap()], DAY_JOIN_GAP_S)
                        .into_filtered(&f.want.bbox, f.want.t_start, f.want.t_end);
                if repaired {
                    assert!(got.legs.iter().any(|leg| leg.icao == "d4e5f6"),
                        "the usable advertised replacement must restore the omitted aircraft");
                }
                assert_eq!(was_repaired, repaired, "{main:?}/{affected}/{problem}");
                assert_same_legs(
                    &got.legs,
                    if repaired {
                        &expected.legs
                    } else {
                        &original.legs
                    },
                );
                assert_eq!(
                    got.meta.sources,
                    if repaired {
                        expected_tags
                    } else {
                        original_tags
                    }
                );
                assert_eq!(
                    downloads[affected].load(Ordering::Relaxed),
                    usize::from(matches!(
                        problem,
                        "repair" | "transfer" | "partial" | "truncated" | "exact live",
                    ))
                );
                assert_eq!(downloads[1 - affected].load(Ordering::Relaxed), 0);
                if repaired {
                    let part = crate::raw_cache::load(
                        &f.dir,
                        &expected_releases[affected],
                        &f.spec,
                        context,
                    )
                    .unwrap()
                    .unwrap();
                    assert_eq!(part.1.parse_errors, 0);
                    assert!(part.0.iter().any(|aircraft| aircraft.icao == "d4e5f6"));
                    assert_eq!(
                        TrackStore::load(&path).unwrap().meta.stats["parse_errors"],
                        0
                    );
                    if problem == "repair" {
                        assert!(notes.iter().any(|note| {
                            note.contains("replacement release identities")
                                && note.contains(&f.releases[affected].tag)
                                && note.contains(&replacement.tag)
                        }));
                    }
                }
                for (file, bytes) in saved {
                    let affected_raw =
                        crate::raw_cache::path(&f.dir, &f.releases[affected], &f.spec);
                    if !repaired || (file != path && file != affected_raw) {
                        assert_eq!(
                            std::fs::read(file).unwrap(),
                            bytes,
                            "{problem} altered usable cache bytes"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn replacement_feed_progress_survives_failure_and_missing_live_metadata() {
        use crate::ingest::tests::{gz, pc12_json, tar_of};
        use std::sync::atomic::{AtomicUsize, Ordering};

        for complete_local in [true, false] {
            let mut f = offline_raw_fixture(Feed::Prod, false);
            f.want.keep_unknown = true;
            let day = (2026, 9, 8);
            let context = day_context(day);
            let mut damaged_parts = Vec::new();
            for (i, id) in ["D4E5F6", "00C0DE"].into_iter().enumerate() {
                let first = pc12_json();
                let second = first.replace("A1B2C3", id).replace("PC12", "C208");
                let name = format!("trace_full_{}.json", id.to_ascii_lowercase());
                let archive = |second: &str| {
                    tar_of(&[
                        ("trace_full_a1b2c3.json", gz(&first)),
                        (name.as_str(), gz(second)),
                    ])
                };
                let mut complete = archive(&second);
                let mut damaged = archive("broken");
                let size = complete.len().max(damaged.len());
                complete.resize(size, 0);
                damaged.resize(size, 0);
                f.archives[i] = complete;
                let feed = f.releases[i].feed;
                f.releases[i] = checkpoint_release(feed, &f.archives[i]);
                f.parts[i] =
                    ingest_day_reader(damaged.as_slice(), feed.label(), &f.spec, &|_| {}, context)
                        .unwrap();
                damaged_parts.push(f.parts[i].clone());
                f.releases[i].tag = crate::adsblol::tag_for(day.0, day.1, day.2, feed, 2);
                f.releases[i].parts[0].name = format!("{}.tar", f.releases[i].tag);
                f.releases[i].parts[0].url =
                    format!("https://example.invalid/{}.tar", f.releases[i].tag);
                f.checkpoint(i);
            }
            let mut advertised = f.releases.clone();
            for release in &mut advertised {
                release.tag = crate::adsblol::tag_for(day.0, day.1, day.2, release.feed, 0);
                release.parts[0].name = format!("{}.tar", release.tag);
                release.parts[0].url = format!("https://example.invalid/{}.tar", release.tag);
            }
            let mut tags: Vec<_> = f
                .releases
                .iter()
                .map(|release| release.tag.clone())
                .collect();
            tags.sort();
            let path = f
                .dir
                .join(format!("prod+mlatonly_{}.fdtrk", bbox_key(&f.spec.bbox).1));
            let original = build_day_store(f.parts.to_vec(), &f.spec, tags, context);
            original.save(&path).unwrap();
            let day_before = std::fs::read(&path).unwrap();
            let raw_main = crate::raw_cache::path(&f.dir, &f.releases[0], &f.spec);
            let main_before = std::fs::read(&raw_main).unwrap();
            let downloads = [AtomicUsize::new(0), AtomicUsize::new(0)];
            let opts = FetchOptions::default();
            let run = |repair_main: bool, live: &[DayRelease]| {
                let cached = CachedDay::scan(&path).unwrap();
                let mut notes = Vec::new();
                let result = retry_parsed_day(
                    (&f.dir, day, "prod+mlatonly"),
                    &f.spec,
                    &cached,
                    live,
                    &opts,
                    &mut notes,
                    |release, spec, context, progress| {
                        let i = usize::from(release.feed == Feed::Mlatonly);
                        assert_eq!(release, &advertised[i]);
                        downloads[i].fetch_add(1, Ordering::Relaxed);
                        if i == 0 && !repair_main {
                            return Err(DataError::new(
                                "synthetic main failure after MLAT replacement",
                            ));
                        }
                        ingest_day_reader(
                            f.archives[i].as_slice(),
                            release.feed.label(),
                            spec,
                            progress,
                            context,
                        )
                    },
                );
                (result, notes)
            };
            let (partial, notes) = run(false, &advertised);
            assert!(partial.is_none());
            assert!(
                notes
                    .iter()
                    .any(|note| note.contains("online trace repair remains incomplete"))
            );
            assert_eq!(std::fs::read(&path).unwrap(), day_before);
            assert_eq!(std::fs::read(&raw_main).unwrap(), main_before);
            assert_eq!(
                downloads.each_ref().map(|n| n.load(Ordering::Relaxed)),
                [1, 1]
            );
            let mlat = crate::raw_cache::load(&f.dir, &advertised[1], &f.spec, context)
                .unwrap()
                .unwrap();
            assert_eq!(mlat.1.parse_errors, 0);
            assert!(mlat.0.iter().any(|aircraft| aircraft.icao == "00c0de"));

            if !complete_local {
                // An earlier incomplete replacement checkpoint is not authorization
                // to fetch that local-only identity or certify a repaired day.
                crate::raw_cache::save(&f.dir, &advertised[1], &f.spec, context, &damaged_parts[1])
                    .unwrap();
            }
            let (result, _) = run(true, &advertised[..1]);
            assert_eq!(result.is_some(), complete_local);
            if !complete_local {
                assert_eq!(std::fs::read(&path).unwrap(), day_before);
                assert_eq!(std::fs::read(&raw_main).unwrap(), main_before);
                assert_eq!(
                    downloads.each_ref().map(|n| n.load(Ordering::Relaxed)),
                    [1, 1]
                );
                continue;
            }
            let (_, recovered) = result.unwrap();
            let selection = recovered.bounds.keys().cloned().collect();
            let recovered = merge_stores(
                vec![recovered.load_selected(&selection).unwrap()],
                DAY_JOIN_GAP_S,
            )
            .into_filtered(&f.want.bbox, f.want.t_start, f.want.t_end);
            let parts = [0, 1].map(|i| {
                ingest_day_reader(
                    f.archives[i].as_slice(),
                    advertised[i].feed.label(),
                    &f.spec,
                    &|_| {},
                    context,
                )
                .unwrap()
            });
            let mut tags: Vec<_> = advertised
                .iter()
                .map(|release| release.tag.clone())
                .collect();
            tags.sort();
            let expected = merge_stores(
                vec![build_day_store(
                    parts.to_vec(),
                    &f.spec,
                    tags.clone(),
                    context,
                )],
                DAY_JOIN_GAP_S,
            )
            .into_filtered(&f.want.bbox, f.want.t_start, f.want.t_end);
            assert_same_legs(&recovered.legs, &expected.legs);
            assert_eq!(recovered.meta.sources, tags);
            assert!(recovered.legs.iter().any(|leg| leg.icao == "d4e5f6"));
            assert!(recovered.legs.iter().any(|leg| leg.icao == "00c0de"));
            assert_eq!(
                downloads.each_ref().map(|n| n.load(Ordering::Relaxed)),
                [2, 1]
            );
            assert_eq!(
                TrackStore::load(&path).unwrap().meta.stats["parse_errors"],
                0
            );
        }
    }

    #[test]
    fn offline_replacement_repair_keeps_original_feeds_jet_policy_and_year_end_identity() {
        use crate::ingest::tests::{T0, pc12_json, spec};

        let day = (2026, 12, 31);
        let context = day_context(day);
        for (main, include_jets, complete_original_main, ordinary_mlat) in [
            (Feed::Prod, false, false, false),
            (Feed::Prod, true, false, false),
            (Feed::Staging, true, true, false),
            (Feed::Prod, true, true, true),
        ] {
            let cache = local_archive_fixture_dir("offline-replacement");
            let dir = day_dir(&cache, day);
            std::fs::create_dir_all(&dir).unwrap();
            let template = spec();
            let shift = context.day_start - T0;
            let want = IngestSpec {
                t_start: template.t_start + shift,
                t_end: template.t_end + shift,
                include_jets,
                ..template
            };
            let full = IngestSpec {
                bbox: bbox_key(&want.bbox).0,
                t_start: context.day_start - DAY_CACHE_PAD_S,
                t_end: context.day_start + 86_400.0 + DAY_CACHE_PAD_S,
                ..want
            };
            let mut first: serde_json::Value = serde_json::from_str(&pc12_json()).unwrap();
            first["timestamp"] = serde_json::json!(context.day_start);
            let make = |feed, revision, traces: &[(&str, String)], spec: &IngestSpec| {
                let bytes = local_archive_tar_revision(day, feed, revision, traces);
                let tag = crate::adsblol::tag_for(day.0, day.1, day.2, feed, revision);
                let release = DayRelease {
                    feed,
                    // Both repositories are valid for Dec 31. The completed
                    // replacement carries the following year's actual identity.
                    repo: crate::adsblol::repo_for_year(if revision == 0 { 2026 } else { 2027 }),
                    parts: vec![crate::adsblol::AssetPart {
                        name: format!("{tag}.tar"),
                        url: format!("https://example.invalid/{tag}.tar"),
                        size: bytes.len() as u64,
                    }],
                    tag,
                };
                let part =
                    ingest_release_day_reader(bytes.as_slice(), &release, spec, &|_| {}, context)
                        .unwrap();
                (release, part)
            };
            let mut originals = Vec::new();
            let mut replacements = Vec::new();
            let mut raw_before = Vec::new();
            for (i, feed) in [main, Feed::Mlatonly].into_iter().enumerate() {
                let mut traces = vec![("trace_full_a1b2c3.json", first.to_string())];
                if i != 0 || !complete_original_main {
                    traces.push(("trace_full_recovered.json", "broken".into()));
                }
                let original_spec = if i == 0 && complete_original_main {
                    IngestSpec {
                        bbox: bbox_key(&full.bbox.padded_km(20.0)).0,
                        ..full
                    }
                } else {
                    full
                };
                let original = make(feed, 0, &traces, &original_spec);
                if i == 0 && complete_original_main {
                    crate::raw_cache::save(&dir, &original.0, &original_spec, context, &original.1)
                        .unwrap();
                    let path = crate::raw_cache::path(&dir, &original.0, &original_spec);
                    raw_before.push((path.clone(), std::fs::read(path).unwrap()));
                }
                originals.push(original);
                let mut recovered = first.clone();
                recovered["icao"] = serde_json::json!(if i == 0 { "D4E5F6" } else { "00C0DE" });
                recovered["t"] = serde_json::json!(if include_jets { "B738" } else { "C208" });
                let raw_spec = IngestSpec {
                    include_jets: include_jets && !(i == 1 && ordinary_mlat),
                    ..full
                };
                let replacement = make(
                    feed,
                    1,
                    &[
                        ("trace_full_a1b2c3.json", first.to_string()),
                        ("trace_full_recovered.json", recovered.to_string()),
                    ],
                    &raw_spec,
                );
                assert_eq!(replacement.1.1.parse_errors, 0);
                crate::raw_cache::save(&dir, &replacement.0, &raw_spec, context, &replacement.1)
                    .unwrap();
                let path = crate::raw_cache::path(&dir, &replacement.0, &raw_spec);
                raw_before.push((path.clone(), std::fs::read(path).unwrap()));
                replacements.push(replacement);
            }
            let mut original_tags: Vec<_> = originals.iter().map(|(r, _)| r.tag.clone()).collect();
            original_tags.sort();
            let original = build_day_store(
                originals.iter().map(|(_, p)| p.clone()).collect(),
                &full,
                original_tags.clone(),
                context,
            );
            let fs = feedset_name(main, true);
            let path = dir.join(format!(
                "{}_{}.fdtrk",
                cache_feedset(&fs, include_jets),
                bbox_key(&full.bbox).1
            ));
            original.save(&path).unwrap();
            let before = std::fs::read(&path).unwrap();
            let main_part = if complete_original_main {
                &originals[0]
            } else {
                &replacements[0]
            };
            let selected = [main_part, &replacements[1]];
            let mut tags: Vec<_> = selected.iter().map(|(r, _)| r.tag.clone()).collect();
            tags.sort();
            let expected = build_day_store(
                selected.iter().map(|(_, p)| p.clone()).collect(),
                &full,
                tags.clone(),
                context,
            );
            let opts = FetchOptions {
                offline: true,
                ..Default::default()
            };
            let got = fetch_window(&want, &cache, &opts).unwrap();
            let expected = merge_stores(
                vec![if ordinary_mlat { original } else { expected }],
                DAY_JOIN_GAP_S,
            )
            .into_filtered(&want.bbox, want.t_start, want.t_end);
            assert_same_legs(&got.legs, &expected.legs);
            assert_eq!(
                got.meta.sources,
                if ordinary_mlat { original_tags } else { tags }
            );
            assert_eq!(
                got.legs.iter().any(|leg| leg.icao == "00c0de"),
                !ordinary_mlat
            );
            assert_eq!(
                got.legs.iter().any(|leg| leg.icao == "d4e5f6"),
                !complete_original_main
            );
            if ordinary_mlat {
                assert_eq!(std::fs::read(&path).unwrap(), before);
            } else {
                assert_eq!(
                    TrackStore::load(&path).unwrap().meta.stats["parse_errors"],
                    0
                );
                assert!(got.meta.stats["notes"].as_array().unwrap().iter().any(|n| {
                    n.as_str()
                        .unwrap()
                        .contains("replacement release identities")
                }));
            }
            for (path, bytes) in raw_before {
                assert_eq!(std::fs::read(path).unwrap(), bytes);
            }
        }
    }

    #[test]
    fn online_partial_catalogue_retries_restore_observed_aircraft_without_erasing_cache() {
        use crate::ingest::tests::{gz, pc12_json, tar_of};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let day = (2026, 9, 8);
        let context = day_context(day);
        for (main, include_mlat, affected) in [
            (Feed::Prod, false, 0),
            (Feed::Prod, true, 0),
            (Feed::Prod, true, 1),
            (Feed::Staging, false, 0),
            (Feed::Staging, true, 0),
            (Feed::Staging, true, 1),
        ] {
            for problem in [
                "repair",
                "missing raw",
                "missing raw partial",
                "offline",
                "download",
                "partial",
                "truncated",
                "lookup",
                "MLAT lookup",
                "replacement release",
                "wrong day",
            ] {
                if problem != "repair" && (main != Feed::Prod || !include_mlat || affected != 0) {
                    continue;
                }
                let mut f = offline_raw_fixture(main, false);
                f.want.keep_unknown = true;
                let selected = if include_mlat { 2 } else { 1 };
                let first = pc12_json();
                let second = first.replace("A1B2C3", "D4E5F6").replace("PC12", "C208");
                let archive = |second: &str| {
                    tar_of(&[
                        ("trace_full_a1b2c3.json", gz(&first)),
                        ("trace_full_d4e5f6.json", gz(second)),
                    ])
                };
                let mut complete = archive(&second);
                let mut damaged = archive("broken");
                // The live release has the same identity and byte count. The only
                // change is that its previously unreadable aircraft can now be parsed.
                let size = complete.len().max(damaged.len());
                complete.resize(size, 0);
                damaged.resize(size, 0);
                let feed = if affected == 0 { main } else { Feed::Mlatonly };
                f.releases[affected] = checkpoint_release(feed, &complete);
                f.archives[affected] = complete;
                let parse = |bytes: &[u8]| {
                    ingest_day_reader(bytes, feed.label(), &f.spec, &|_| {}, context).unwrap()
                };
                let repaired_part = parse(&f.archives[affected]);
                f.parts[affected] = parse(&damaged);
                assert_eq!(f.parts[affected].1.parse_errors, 1);
                assert_eq!(repaired_part.1.parse_errors, 0);
                for i in 0..selected {
                    if !matches!(problem, "missing raw" | "missing raw partial") || i != affected {
                        f.checkpoint(i);
                    }
                }
                let mut tags: Vec<_> = f.releases[..selected]
                    .iter()
                    .map(|release| release.tag.clone())
                    .collect();
                tags.sort();
                let mut advertised = f.releases[..selected].to_vec();
                if matches!(problem, "replacement release" | "wrong day") {
                    let release = &mut advertised[affected];
                    let release_day = if problem == "wrong day" {
                        day.2 + 1
                    } else {
                        day.2
                    };
                    release.tag =
                        crate::adsblol::tag_for(day.0, day.1, release_day, release.feed, 1);
                    release.parts[0].name = format!("{}.tar", release.tag);
                    release.parts[0].url = format!("https://example.invalid/{}.tar", release.tag);
                }
                let mut repaired_tags: Vec<_> = advertised
                    .iter()
                    .map(|release| release.tag.clone())
                    .collect();
                repaired_tags.sort();
                let fs = feedset_name(main, include_mlat);
                let path = f
                    .dir
                    .join(format!("{}_{}.fdtrk", fs, bbox_key(&f.spec.bbox).1));
                let original =
                    build_day_store(f.parts[..selected].to_vec(), &f.spec, tags.clone(), context);
                original.save(&path).unwrap();
                let mut saved = vec![(path.clone(), std::fs::read(&path).unwrap())];
                for i in 0..selected {
                    let raw = crate::raw_cache::path(&f.dir, &f.releases[i], &f.spec);
                    if raw.is_file() {
                        saved.push((raw.clone(), std::fs::read(raw).unwrap()));
                    }
                }
                let original = merge_stores(vec![original], DAY_JOIN_GAP_S).into_filtered(
                    &f.want.bbox,
                    f.want.t_start,
                    f.want.t_end,
                );
                let mut expected_parts = f.parts[..selected].to_vec();
                expected_parts[affected] = repaired_part;
                let expected = merge_stores(
                    vec![build_day_store(
                        expected_parts,
                        &f.spec,
                        repaired_tags.clone(),
                        context,
                    )],
                    DAY_JOIN_GAP_S,
                )
                .into_filtered(&f.want.bbox, f.want.t_start, f.want.t_end);
                assert!(!original.legs.iter().any(|leg| leg.icao == "d4e5f6"));
                assert!(expected.legs.iter().any(|leg| leg.icao == "d4e5f6"));

                let messages = Arc::new(Mutex::new(Vec::<String>::new()));
                let log = messages.clone();
                let opts = FetchOptions {
                    offline: problem == "offline",
                    include_mlat,
                    progress: Some(Arc::new(move |line| {
                        log.lock().unwrap().push(line.to_owned());
                    })),
                    ..Default::default()
                };
                let discoveries = AtomicUsize::new(0);
                let downloads = [AtomicUsize::new(0), AtomicUsize::new(0)];
                let got = fetch_window_with_sources(
                    &f.want,
                    &f.cache,
                    &opts,
                    |_, y, m, d, _, offline, want_mlat| {
                        assert!(!offline, "offline cache reuse must not discover releases");
                        assert_eq!((y, m, d), day);
                        assert_eq!(want_mlat, include_mlat);
                        discoveries.fetch_add(1, Ordering::Relaxed);
                        if problem == "lookup" {
                            return Err(DataError::new("synthetic release lookup failure"));
                        }
                        let mut releases = advertised.clone();
                        let mlat_error = if problem == "MLAT lookup" {
                            releases.retain(|release| release.feed != Feed::Mlatonly);
                            Some(DataError::new("synthetic MLAT lookup failure"))
                        } else {
                            None
                        };
                        Ok(crate::adsblol::ReleaseDiscovery {
                            releases,
                            prod_error: None,
                            mlat_error,
                        })
                    },
                    |release, sp, context, progress| {
                        let i = usize::from(release.feed == Feed::Mlatonly);
                        assert_eq!(i, affected, "complete unaffected feeds must stay cached");
                        downloads[i].fetch_add(1, Ordering::Relaxed);
                        assert!(
                            messages
                                .lock()
                                .unwrap()
                                .iter()
                                .any(|message| message.contains(&release.tag)
                                    && message.contains("may redownload")),
                            "the operator must be warned before retrying a large feed"
                        );
                        if problem == "download" {
                            return Err(DataError::new("synthetic archive download failure"));
                        }
                        let bytes = if matches!(problem, "partial" | "missing raw partial") {
                            &damaged
                        } else {
                            &f.archives[i]
                        };
                        let end = if problem == "truncated" {
                            bytes.len() - 512
                        } else {
                            bytes.len()
                        };
                        ingest_day_reader(
                            &bytes[..end],
                            release.feed.label(),
                            sp,
                            progress,
                            context,
                        )
                    },
                    |_, _, _, _, _| panic!("repair cannot substitute a different main release"),
                )
                .unwrap();
                let repaired = matches!(
                    problem,
                    "repair" | "missing raw" | "MLAT lookup" | "replacement release"
                );
                assert_same_legs(
                    &got.legs,
                    if repaired {
                        &expected.legs
                    } else {
                        &original.legs
                    },
                );
                assert_eq!(
                    got.meta.sources,
                    if repaired { repaired_tags } else { tags }
                );
                assert_eq!(
                    discoveries.load(Ordering::Relaxed),
                    usize::from(problem != "offline")
                );
                assert_eq!(
                    downloads[affected].load(Ordering::Relaxed),
                    usize::from(matches!(
                        problem,
                        "repair"
                            | "missing raw"
                            | "missing raw partial"
                            | "download"
                            | "partial"
                            | "truncated"
                            | "MLAT lookup"
                            | "replacement release"
                    ))
                );
                assert_eq!(downloads[1 - affected].load(Ordering::Relaxed), 0);
                let notes = got.meta.stats["notes"].as_array().unwrap();
                assert_eq!(
                    notes.iter().any(|note| note
                        .as_str()
                        .unwrap()
                        .contains("trace members could not be parsed")),
                    !repaired
                );
                if repaired {
                    assert_eq!(
                        TrackStore::load(&path).unwrap().meta.stats["parse_errors"],
                        0
                    );
                    assert_eq!(
                        crate::raw_cache::load(&f.dir, &advertised[affected], &f.spec, context,)
                            .unwrap()
                            .unwrap()
                            .1
                            .parse_errors,
                        0
                    );
                    assert!(notes.iter().any(|note| {
                        note.as_str()
                            .unwrap()
                            .contains("recovered fully parsed ADS-B coverage")
                    }));
                    let healthy = fetch_window_with_sources(
                        &f.want,
                        &f.cache,
                        &opts,
                        |_, _, _, _, _, _, _| panic!("healthy day caches need no lookup"),
                        |_, _, _, _| panic!("healthy day caches need no archive"),
                        |_, _, _, _, _| panic!("healthy day caches need no staging lookup"),
                    )
                    .unwrap();
                    assert_same_legs(&healthy.legs, &expected.legs);
                    for (file, bytes) in saved.iter().skip(1) {
                        if *file != crate::raw_cache::path(&f.dir, &f.releases[affected], &f.spec) {
                            assert_eq!(
                                std::fs::read(file).unwrap(),
                                *bytes,
                                "an unaffected raw feed must remain byte-exact"
                            );
                        }
                    }
                } else {
                    for (file, bytes) in saved {
                        assert_eq!(
                            std::fs::read(file).unwrap(),
                            bytes,
                            "{main:?}/{include_mlat}/{affected}/{problem} replaced a usable cache"
                        );
                    }
                    if problem == "missing raw partial" {
                        assert_eq!(crate::raw_cache::load(
                            &f.dir, &f.releases[affected], &f.spec, context,
                        ).unwrap().unwrap().1.parse_errors, 1,
                            "a newly retained partial raw feed must not certify complete coverage");
                    }
                }
                let offline = fetch_window(
                    &f.want,
                    &f.cache,
                    &FetchOptions {
                        offline: true,
                        include_mlat,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert_same_legs(&offline.legs, &got.legs);
            }
        }
    }

    #[test]
    fn partial_online_repairs_keep_completed_feeds_until_the_whole_day_is_ready() {
        use crate::ingest::tests::{gz, pc12_json, tar_of};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut f = offline_raw_fixture(Feed::Prod, false);
        f.want.keep_unknown = true;
        let context = day_context((2026, 9, 8));
        for (i, id) in ["D4E5F6", "00C0DE"].into_iter().enumerate() {
            let first = pc12_json();
            let second = first.replace("A1B2C3", id).replace("PC12", "C208");
            let name = format!("trace_full_{}.json", id.to_ascii_lowercase());
            let archive = |second: &str| {
                tar_of(&[
                    ("trace_full_a1b2c3.json", gz(&first)),
                    (name.as_str(), gz(second)),
                ])
            };
            let mut complete = archive(&second);
            let mut damaged = archive("broken");
            let size = complete.len().max(damaged.len());
            complete.resize(size, 0);
            damaged.resize(size, 0);
            f.archives[i] = complete;
            let feed = f.releases[i].feed;
            f.releases[i] = checkpoint_release(feed, &f.archives[i]);
            f.parts[i] =
                ingest_day_reader(damaged.as_slice(), feed.label(), &f.spec, &|_| {}, context)
                    .unwrap();
            f.checkpoint(i);
        }
        let mut tags: Vec<_> = f
            .releases
            .iter()
            .map(|release| release.tag.clone())
            .collect();
        tags.sort();
        let path = f
            .dir
            .join(format!("prod+mlatonly_{}.fdtrk", bbox_key(&f.spec.bbox).1));
        let original = build_day_store(f.parts.to_vec(), &f.spec, tags.clone(), context);
        assert_eq!(original.meta.stats["parse_errors"], 2);
        original.save(&path).unwrap();
        let day_before = std::fs::read(&path).unwrap();
        let raw_paths = [0, 1].map(|i| crate::raw_cache::path(&f.dir, &f.releases[i], &f.spec));
        let raw_before = raw_paths
            .each_ref()
            .map(|path| std::fs::read(path).unwrap());
        let original = merge_stores(vec![original], DAY_JOIN_GAP_S).into_filtered(
            &f.want.bbox,
            f.want.t_start,
            f.want.t_end,
        );
        let downloads = [AtomicUsize::new(0), AtomicUsize::new(0)];
        let opts = FetchOptions::default();
        let run = |repair_all: bool| {
            fetch_window_with_sources(
                &f.want,
                &f.cache,
                &opts,
                |_, _, _, _, _, offline, _| {
                    assert!(!offline);
                    Ok(crate::adsblol::ReleaseDiscovery {
                        releases: f.releases.to_vec(),
                        prod_error: None,
                        mlat_error: None,
                    })
                },
                |release, spec, context, progress| {
                    let i = usize::from(release.feed == Feed::Mlatonly);
                    downloads[i].fetch_add(1, Ordering::Relaxed);
                    if !repair_all && i == 0 {
                        return Err(DataError::new(
                            "synthetic failure after the other raw feed repaired",
                        ));
                    }
                    ingest_day_reader(
                        f.archives[i].as_slice(),
                        release.feed.label(),
                        spec,
                        progress,
                        context,
                    )
                },
                |_, _, _, _, _| panic!("partial repairs retain their original main feed"),
            )
            .unwrap()
        };
        let partial = run(false);
        assert_same_legs(&partial.legs, &original.legs);
        assert_eq!(std::fs::read(&path).unwrap(), day_before);
        assert_eq!(std::fs::read(&raw_paths[0]).unwrap(), raw_before[0]);
        assert_eq!(
            downloads.each_ref().map(|n| n.load(Ordering::Relaxed)),
            [1, 1]
        );
        let completed = crate::raw_cache::load(&f.dir, &f.releases[1], &f.spec, context)
            .unwrap()
            .unwrap();
        assert_eq!(completed.1.parse_errors, 0);
        assert!(completed.0.iter().any(|aircraft| aircraft.icao == "00c0de"));
        assert!(
            partial.meta.stats["notes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|note| note
                    .as_str()
                    .unwrap()
                    .contains("online trace repair remains incomplete"))
        );
        assert!(
            !partial.meta.stats["notes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|note| note
                    .as_str()
                    .unwrap()
                    .contains("recovered fully parsed ADS-B coverage"))
        );

        let complete_parts = [0, 1].map(|i| {
            ingest_day_reader(
                f.archives[i].as_slice(),
                f.releases[i].feed.label(),
                &f.spec,
                &|_| {},
                context,
            )
            .unwrap()
        });
        let expected = merge_stores(
            vec![build_day_store(
                complete_parts.to_vec(),
                &f.spec,
                tags.clone(),
                context,
            )],
            DAY_JOIN_GAP_S,
        )
        .into_filtered(&f.want.bbox, f.want.t_start, f.want.t_end);
        let recovered = run(true);
        assert_same_legs(&recovered.legs, &expected.legs);
        assert_eq!(
            downloads.each_ref().map(|n| n.load(Ordering::Relaxed)),
            [2, 1],
            "a completed individual repair must survive the next request"
        );
        assert_eq!(recovered.meta.sources, tags);
        assert!(recovered.legs.iter().any(|leg| leg.icao == "d4e5f6"));
        assert!(recovered.legs.iter().any(|leg| leg.icao == "00c0de"));
        assert_eq!(
            TrackStore::load(&path).unwrap().meta.stats["parse_errors"],
            0
        );
    }

    #[test]
    fn completed_raw_repairs_restore_aircraft_hidden_by_a_partially_parsed_day() {
        use crate::ingest::tests::{gz, pc12_json, tar_of};

        let context = day_context((2026, 9, 8));
        for main in [Feed::Prod, Feed::Staging] {
            for include_mlat in [false, true] {
                for problem in [
                    "none", "missing raw", "partial raw", "wrong day", "short time",
                    "narrow region", "unknown policy", "missing MLAT", "complete processed",
                    "publication", "covering raw", "partial covering raw", "union raw",
                    "gapped raw union", "partial raw union", "expanded raw",
                    "replacement release", "partial replacement", "replacement missing MLAT",
                ] {
                    if matches!(problem, "missing MLAT" | "replacement missing MLAT") && !include_mlat {
                        continue;
                    }
                    let mut f = offline_raw_fixture(main, false);
                    f.want.keep_unknown = true;
                    let first = pc12_json();
                    let second = first.replace("A1B2C3", "D4E5F6").replace("PC12", "C208");
                    let archive = |second: &str| tar_of(&[
                        ("trace_full_a1b2c3.json", gz(&first)),
                        ("trace_full_d4e5f6.json", gz(second)),
                    ]);
                    let complete = archive(&second);
                    let damaged = archive("broken");
                    let parse = |bytes: &[u8]| {
                        ingest_day_reader(bytes, main.label(), &f.spec, &|_| {}, context).unwrap()
                    };
                    let complete_part = parse(&complete);
                    let damaged_part = parse(&damaged);
                    assert_eq!(complete_part.1.parse_errors, 0);
                    assert_eq!(damaged_part.1.parse_errors, 1);
                    f.releases[0] = checkpoint_release(main, &complete);
                    let selected = if include_mlat { 2 } else { 1 };
                    let mut tags: Vec<_> = f.releases[..selected]
                        .iter().map(|release| release.tag.clone()).collect();
                    tags.sort();
                    let old_spec = if problem == "publication" {
                        IngestSpec { bbox: bbox_key(&f.spec.bbox.padded_km(20.0)).0, ..f.spec }
                    } else {
                        f.spec
                    };
                    let old_main = if problem == "complete processed" {
                        parse(&tar_of(&[("trace_full_a1b2c3.json", gz(&first))]))
                    } else {
                        ingest_day_reader(
                            damaged.as_slice(), main.label(), &old_spec, &|_| {}, context,
                        ).unwrap()
                    };
                    let mut old_parts = vec![old_main];
                    if include_mlat {
                        old_parts.push(ingest_day_reader(
                            f.archives[1].as_slice(), Feed::Mlatonly.label(),
                            &old_spec, &|_| {}, context,
                        ).unwrap());
                    }
                    let old = build_day_store(old_parts, &old_spec, tags.clone(), context);
                    let feedset = feedset_name(main, include_mlat);
                    let path = f.dir.join(format!(
                        "{}_{}.fdtrk", feedset, bbox_key(&old_spec.bbox).1,
                    ));
                    old.save(&path).unwrap();
                    let old_bytes = std::fs::read(&path).unwrap();
                    let old = merge_stores(vec![old], DAY_JOIN_GAP_S)
                        .filtered(&f.want.bbox, f.want.t_start, f.want.t_end);
                    assert!(old.legs.iter().any(|leg| leg.icao == "a1b2c3"));
                    assert!(!old.legs.iter().any(|leg| leg.icao == "d4e5f6"));

                    let mut expected_parts = vec![complete_part.clone()];
                    if include_mlat {
                        expected_parts.push(f.parts[1].clone());
                        if !matches!(problem, "missing MLAT" | "replacement missing MLAT") {
                            f.checkpoint(1);
                        }
                    }
                    let mut expected_tags = tags.clone();
                    if problem == "replacement release" {
                        expected_tags.retain(|tag| tag != &f.releases[0].tag);
                        expected_tags.push(crate::adsblol::tag_for(2026, 9, 8, main, 1));
                        expected_tags.sort();
                    }
                    let expected = merge_stores(vec![build_day_store(
                        expected_parts, &f.spec, expected_tags.clone(), context,
                    )], DAY_JOIN_GAP_S).filtered(&f.want.bbox, f.want.t_start, f.want.t_end);
                    assert!(expected.legs.iter().any(|leg| leg.icao == "d4e5f6"));
                    let mut raw_spec = f.spec;
                    let mut release = f.releases[0].clone();
                    let alternative_raw = matches!(
                        problem, "covering raw" | "partial covering raw" | "union raw"
                            | "gapped raw union" | "partial raw union" | "expanded raw"
                    );
                    match problem {
                        "wrong day" | "replacement release" | "partial replacement" | "replacement missing MLAT" => {
                            let day = if problem == "wrong day" { 9 } else { 8 };
                            release.tag = crate::adsblol::tag_for(2026, 9, day, main, 1);
                            release.parts[0].name = format!("{}.tar", release.tag);
                            release.parts[0].url = format!("https://example.invalid/{}.tar", release.tag);
                        }
                        "short time" => raw_spec.t_start += 1.0,
                        "narrow region" => raw_spec.bbox.east -= 0.1,
                        "unknown policy" => raw_spec.keep_unknown = false,
                        "partial covering raw" => {
                            raw_spec.bbox = bbox_key(&f.spec.bbox.padded_km(10.0)).0;
                        }
                        _ => {}
                    }
                    if problem != "missing raw" {
                        let partial = matches!(problem, "partial raw" | "partial replacement") || alternative_raw;
                        let raw_part = if partial {
                            ingest_day_reader(
                                damaged.as_slice(), main.label(), &raw_spec, &|_| {}, context,
                            ).unwrap()
                        } else {
                            complete_part.clone()
                        };
                        crate::raw_cache::save(
                            &f.dir, &release, &raw_spec, context,
                            &raw_part,
                        ).unwrap();
                    }
                    let mut raw_before = Vec::new();
                    if alternative_raw {
                        let partial_path = crate::raw_cache::path(&f.dir, &release, &raw_spec);
                        raw_before.push((partial_path.clone(), std::fs::read(partial_path).unwrap()));
                        assert_eq!(crate::raw_cache::load(&f.dir, &release, &f.spec, context)
                            .unwrap().unwrap().1.parse_errors, 1);
                        let mut copies = Vec::new();
                        if matches!(problem, "union raw" | "gapped raw union" | "partial raw union") {
                            let b = f.spec.bbox;
                            let middle = 0.5 * (b.west + b.east);
                            let gap = if problem == "gapped raw union" { 0.05 } else { 0.0 };
                            copies.extend([
                                (IngestSpec {
                                    bbox: BBox::new(b.south, b.west, b.north, middle - gap),
                                    ..f.spec
                                }, false),
                                (IngestSpec {
                                    bbox: BBox::new(b.south, middle + gap, b.north, b.east),
                                    ..f.spec
                                }, problem == "partial raw union"),
                            ]);
                        } else {
                            copies.push((IngestSpec {
                                bbox: bbox_key(&f.spec.bbox.padded_km(20.0)).0,
                                include_jets: problem == "expanded raw",
                                ..f.spec
                            }, false));
                        }
                        for (copy_spec, partial) in copies {
                            let bytes = if partial { &damaged } else { &complete };
                            let part = ingest_day_reader(
                                bytes.as_slice(), main.label(), &copy_spec, &|_| {}, context,
                            ).unwrap();
                            crate::raw_cache::save(
                                &f.dir, &release, &copy_spec, context, &part,
                            ).unwrap();
                            let copy_path = crate::raw_cache::path(&f.dir, &release, &copy_spec);
                            raw_before.push((copy_path.clone(), std::fs::read(copy_path).unwrap()));
                        }
                    }
                    let opts = FetchOptions {
                        offline: true, include_mlat, ..Default::default()
                    };
                    // Public offline fetch exercises cache selection, the normal raw
                    // decoder, feed/altitude reconciliation and atomic day publication.
                    if problem == "publication" {
                        // The existing usable day remains available if an optional
                        // repair cannot be published. Never claim complete recovery.
                        let target = f.dir.join(format!(
                            "{}_{}.fdtrk", feedset, bbox_key(&f.spec.bbox).1,
                        ));
                        std::fs::create_dir_all(&target).unwrap();
                        assert!(target.is_dir());
                    }
                    let got = fetch_window(&f.want, &f.cache, &opts).unwrap();
                    assert_eq!(got.meta.sources,
                        if problem == "replacement release" { expected_tags } else { tags },
                        "{main:?}/{include_mlat}/{problem}");
                    let notes = got.meta.stats["notes"].as_array().unwrap();
                    assert_eq!(notes.iter().any(|note| note.as_str().unwrap()
                        .contains("could not publish the fully parsed local repair")),
                        problem == "publication");
                    if matches!(problem, "none" | "covering raw" | "partial covering raw"
                        | "union raw" | "expanded raw" | "replacement release")
                    {
                        assert_same_legs(&got.legs, &expected.legs);
                        let published = TrackStore::load(&path).unwrap();
                        assert_eq!(published.meta.stats["parse_errors"], 0);
                        assert!(notes.iter().any(|note| note.as_str().unwrap()
                            .contains("recovered fully parsed ADS-B coverage")));
                        assert!(!notes.iter().any(|note| note.as_str().unwrap()
                            .contains("trace members could not be parsed")));
                        let second = fetch_window(&f.want, &f.cache, &opts).unwrap();
                        assert_same_legs(&second.legs, &got.legs);
                        assert!(!second.meta.stats["notes"].as_array().unwrap().iter()
                            .any(|note| note.as_str().unwrap()
                                .contains("recovered fully parsed ADS-B coverage")));
                    } else {
                        assert_same_legs(&got.legs, &old.legs);
                        assert_eq!(std::fs::read(&path).unwrap(), old_bytes,
                            "{main:?}/{include_mlat}/{problem}: incomplete repair replaced a usable day");
                        assert!(!notes.iter().any(|note| note.as_str().unwrap()
                            .contains("recovered fully parsed ADS-B coverage")));
                        assert_eq!(notes.iter().any(|note| note.as_str().unwrap()
                            .contains("trace members could not be parsed")),
                            problem != "complete processed");
                    }
                    for (raw_path, before) in raw_before {
                        assert_eq!(std::fs::read(raw_path).unwrap(), before);
                    }
                }
            }
        }
    }

    #[test]
    fn failed_local_archives_never_publish_raw_or_processed_day_coverage() {
        use crate::ingest::tests::{pc12_json, spec};
        let spec = spec();
        let opts = FetchOptions { offline: true, ..Default::default() };
        for (label, day, missing_trailer) in [
            ("wrong-day", (2026, 9, 9), false),
            ("truncated", (2026, 9, 8), true),
        ] {
            let dir = local_archive_fixture_dir(label);
            let cache = dir.join("cache");
            let path = dir.join("v2026.09.08-planes-readsb-prod-0.tar");
            let mut bytes = local_archive_tar(day, Feed::Prod, &[("trace_full_a1b2c3.json", pc12_json())]);
            if missing_trailer { bytes.truncate(bytes.len() - 512); }
            std::fs::write(&path, bytes).unwrap();
            assert!(import_archives(&[path], &spec, &cache, &opts).is_err());
            assert!(!day_dir(&cache, (2026, 9, 8)).exists());
            assert!(fetch_window(&spec, &cache, &opts).is_err());
        }
    }

    #[test]
    fn every_stand_in_feedset_is_reported() {
        for want in ["prod+mlatonly", "prod"] {
            let mlat = want.contains("mlatonly");
            for fs in partial_feedsets(want) {
                assert!(!feedset_gaps("d", fs, mlat).is_empty(), "{want} <- {fs}");
            }
        }
    }

    #[test]
    fn keys_days_and_names() {
        let b = BBox::new(40.2324, -80.1176, 45.2847, -71.4744);
        let (r, k) = bbox_key(&b);
        assert_eq!(k, "40.2_-80.2_45.3_-71.4");
        assert!(covers(&r, &b));
        let (fs, bb) = parse_cache_name(&format!("prod+mlatonly_{k}.fdtrk")).unwrap();
        assert_eq!(fs, "prod+mlatonly");
        assert_eq!(bb, r);
        assert!(parse_cache_name("prod_1_2_3.fdtrk").is_none());
        for invalid in [
            "prod_-inf_-180_90_180.fdtrk", "prod_0_NaN_1_2.fdtrk",
            "prod_-91_-180_90_180.fdtrk", "prod_0_1_2_181.fdtrk",
            "prod_2_0_1_3.fdtrk", "prod_0_2_1_1.fdtrk",
        ] {
            assert!(parse_cache_name(invalid).is_none(), "{invalid}");
        }
        let t0 = fdop_types::time::parse_iso_utc("2026-09-08T04:00:00Z").unwrap();
        let t1 = fdop_types::time::parse_iso_utc("2026-09-10T11:00:00Z").unwrap();
        assert_eq!(
            utc_days(t0, t1),
            vec![(2026, 9, 8), (2026, 9, 9), (2026, 9, 10)]
        );
        // exact-tenth inputs do not grow
        assert_eq!(
            bbox_key(&BBox::new(40.0, -74.0, 41.0, -73.0)).1,
            "40.0_-74.0_41.0_-73.0"
        );
    }

    fn synthetic_part(sp: &IngestSpec, feed: &str) -> Part {
        use crate::ingest::tests::{gz, pc12_json, tar_of};
        let tarb = tar_of(&[("./traces/c3/trace_full_a1b2c3.json", gz(&pc12_json()))]);
        ingest_reader(std::io::Cursor::new(tarb), feed, sp, &|_| {}).unwrap()
    }

    fn synthetic_store(sp: &IngestSpec) -> TrackStore {
        build_store(
            vec![synthetic_part(sp, "prod")],
            sp,
            vec![synthetic_tag(Feed::Prod)],
        )
    }

    #[test]
    fn jet_requests_require_separate_certified_catalogues() {
        use crate::ingest::tests::{gz, pc12_json, spec, tar_of};
        let ordinary = spec();
        let expanded = IngestSpec {
            include_jets: true,
            ..ordinary
        };
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let cache =
            std::env::temp_dir().join(format!("fdop-jet-catalogue-{}-{nonce}", std::process::id()));
        let dir = day_dir(&cache, (2026, 9, 8));
        let (_, key) = bbox_key(&ordinary.bbox);
        let ordinary_path = dir.join(format!("prod_{key}.fdtrk"));
        let expanded_path = dir.join(format!("prod+jets_{key}.fdtrk"));
        let options = FetchOptions {
            include_mlat: false,
            offline: true,
            ..Default::default()
        };
        let mut legacy = synthetic_store(&ordinary);
        legacy
            .meta
            .stats
            .as_object_mut()
            .unwrap()
            .remove("include_jets");
        legacy.save(&ordinary_path).unwrap();
        let default_result = fetch_window(&ordinary, &cache, &options).unwrap();
        assert_eq!(default_result.meta.stats["cache_hits"], 1);
        assert!(default_result.legs.iter().all(|leg| leg.engine.tonal()));
        // Neither the old filename nor renaming an old cache proves jet coverage.
        for marker in [
            serde_json::Value::Null,
            serde_json::json!(false),
            serde_json::json!("true"),
        ] {
            legacy.meta.stats["include_jets"] = marker;
            legacy.save(&expanded_path).unwrap();
            let error = fetch_window(&expanded, &cache, &options).unwrap_err();
            assert!(error.to_string().contains("offline, not cached"));
            assert!(
                find_cached(
                    &dir,
                    "prod",
                    &expanded,
                    "2026-09-08",
                    &options,
                    Some(day_context((2026, 9, 8)))
                )
                .is_none(),
                "legacy midnight fallback must not admit an incomplete catalogue"
            );
        }
        let jet = pc12_json()
            .replace("A1B2C3", "000001")
            .replace("PC12", "B738");
        let bytes = tar_of(&[
            ("trace_full_a1b2c3.json", gz(&pc12_json())),
            ("trace_full_000001.json", gz(&jet)),
        ]);
        let part = ingest_reader(bytes.as_slice(), "prod", &expanded, &|_| {}).unwrap();
        let full = build_store(vec![part], &expanded, vec!["synthetic".into()]);
        full.save(&expanded_path).unwrap();
        let result = fetch_window(&expanded, &cache, &options).unwrap();
        assert_eq!(result.meta.stats["cache_hits"], 1);
        assert_eq!(result.meta.stats["include_jets"], true);
        assert_eq!(result.legs.len(), 2);
        assert_eq!(
            result
                .legs
                .iter()
                .filter(|leg| leg.engine == EngineClass::Jet)
                .count(),
            1
        );
        // An explicit opt-in never replaces the default catalogue or its geometry.
        let ordinary_again = fetch_window(&ordinary, &cache, &options).unwrap();
        assert_eq!(ordinary_again.legs.len(), default_result.legs.len());
        for (got, expected) in ordinary_again.legs.iter().zip(default_result.legs) {
            assert_eq!(got.engine, expected.engine);
            assert_eq!(got.points, expected.points);
        }
        // The same certificate is required when an offline run accepts a main-only
        // store while MLAT is absent.
        let partial = fetch_window(
            &expanded,
            &cache,
            &FetchOptions {
                include_mlat: true,
                ..options
            },
        )
        .unwrap();
        assert_eq!(partial.legs.len(), result.legs.len());
        assert!(
            partial.meta.stats["notes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|note| note
                    .as_str()
                    .is_some_and(|s| s.contains("no mlatonly data")))
        );
    }

    #[test]
    fn midnight_cache_policy_preserves_single_day_reuse_and_prefers_proven_coverage() {
        use crate::ingest::tests::{T0, gz, pc12_json, spec, tar_of};
        let want = spec();
        let day = (2026, 9, 8);
        let context = day_context(day);
        let label = "2026-09-08";
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let cache = std::env::temp_dir().join(format!(
            "fdop-midnight-cache-policy-{}-{nonce}",
            std::process::id()
        ));
        let dir = day_dir(&cache, day);
        let (small_box, small_key) = bbox_key(&want.bbox);
        let cache_spec = IngestSpec {
            bbox: small_box,
            t_start: T0 - DAY_CACHE_PAD_S,
            t_end: T0 + 86_400.0 + DAY_CACHE_PAD_S,
            ..want
        };
        let legacy_path = dir.join(format!("prod_{small_key}.fdtrk"));
        synthetic_store(&cache_spec).save(&legacy_path).unwrap();
        let offline = FetchOptions {
            include_mlat: false,
            offline: true,
            ..Default::default()
        };
        let online = FetchOptions {
            offline: false,
            ..offline.clone()
        };
        for opts in [&online, &offline] {
            let (path, store) = find_cached(&dir, "prod", &want, label, opts, None).unwrap();
            assert_eq!(path, legacy_path, "single-day legacy reuse changed");
            assert!(cache_context_note(label, &store, None).is_none());
        }
        // This exercises the actual offline fetch, not just its cache selector.
        let single_day = fetch_window(&want, &cache, &offline).unwrap();
        assert_eq!(single_day.meta.stats["cache_hits"], 1);
        assert!(single_day.n_points() > 0);
        assert_eq!(single_day.meta.stats["notes"], serde_json::json!([]));
        // The selector itself has no network path; online policy must decline this
        // legacy cache before fetch_window decides which archive to download.
        assert!(find_cached(&dir, "prod", &want, label, &online, Some(context)).is_none());
        let (path, legacy) =
            find_cached(&dir, "prod", &want, label, &offline, Some(context)).unwrap();
        assert_eq!(path, legacy_path);
        let note = cache_context_note(label, &legacy, Some(context)).unwrap();
        assert!(note.starts_with("2026-09-08: legacy day cache lacks verified midnight coverage"));
        assert!(note.contains("cross-midnight flights may be missing or discontinuous"));
        assert!(note.contains("rerun online"));

        let (large_box, large_key) = bbox_key(&small_box.padded_km(20.0));
        assert!(large_box.area_km2() > small_box.area_km2());
        let large_spec = IngestSpec {
            bbox: large_box,
            ..cache_spec
        };
        let archive = tar_of(&[("trace_full_a1b2c3.json", gz(&pc12_json()))]);
        let part =
            ingest_day_reader(archive.as_slice(), "prod", &large_spec, &|_| {}, context).unwrap();
        let marked = build_day_store(vec![part], &large_spec, vec![synthetic_tag(Feed::Prod)], context);
        let marked_path = dir.join(format!("prod_{large_key}.fdtrk"));
        marked.save(&marked_path).unwrap();
        for opts in [&online, &offline] {
            let (path, store) =
                find_cached(&dir, "prod", &want, label, opts, Some(context)).unwrap();
            assert_eq!(
                path, marked_path,
                "a smaller legacy cache hid proven coverage"
            );
            assert!(cache_context_note(label, &store, Some(context)).is_none());
        }
        // A marker for another day or an unknown policy version is not coverage proof.
        assert!(
            find_cached(
                &dir,
                "prod",
                &want,
                label,
                &online,
                Some(day_context((2026, 9, 9)))
            )
            .is_none()
        );
        let mut future = marked;
        future.meta.stats["midnight_context"]["version"] = serde_json::json!(255);
        future.save(&marked_path).unwrap();
        assert!(find_cached(&dir, "prod", &want, label, &online, Some(context)).is_none());
        let (path, _) = find_cached(&dir, "prod", &want, label, &offline, Some(context)).unwrap();
        assert_eq!(
            path, legacy_path,
            "offline fallback must keep the smallest usable legacy cache"
        );
    }

    #[test]
    fn completed_raw_feeds_restore_legacy_midnight_crossings_without_losing_feeds() {
        use crate::ingest::tests::{gz, tar_of};
        use fdop_types::geo::Enu;

        let (lat, lon) = (40.876466, -73.524951);
        let midnight = fdop_types::time::unix_from_utc(2026, 9, 9, 0, 0, 0.0);
        let enu = Enu::new(lat, lon, 0.0);
        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                // A main-only legacy cache can gain boundary support without gaining
                // MLAT, even when MLAT is requested. A combined cache cannot lose it.
                for (request_mlat, cached_mlat) in [(false, false), (true, false), (true, true)] {
                    for problem in [
                        "none",
                        "missing main",
                        "missing mlat",
                        "context",
                        "corrupt",
                        "other main",
                    ] {
                        if problem == "missing mlat" && !request_mlat {
                            continue;
                        }
                        let nonce = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_nanos();
                        let cache = std::env::temp_dir().join(format!(
                            "fdop-legacy-midnight-{}-{nonce}",
                            std::process::id()
                        ));
                        let want = IngestSpec {
                            bbox: BBox::new(lat - 0.001, lon - 0.001, lat + 0.001, lon + 0.001),
                            t_start: midnight - 10.0,
                            t_end: midnight + 10.0,
                            geoid_n_m: -28.0,
                            keep_unknown: true,
                            include_jets,
                        };
                        let (bbox, key) = bbox_key(&want.bbox);
                        let mut fresh = Vec::new();
                        for (index, offsets) in [[-105.0, -70.0, -35.0], [35.0, 70.0, 105.0]]
                            .into_iter()
                            .enumerate()
                        {
                            let day = (2026, 9, 8 + index as u32);
                            let context = day_context(day);
                            let spec = IngestSpec {
                                bbox,
                                t_start: context.day_start - DAY_CACHE_PAD_S,
                                t_end: context.day_start + 86_400.0 + DAY_CACHE_PAD_S,
                                ..want
                            };
                            let dir = day_dir(&cache, day);
                            let mut releases = Vec::new();
                            let mut legacy_parts = Vec::new();
                            let mut legacy_tags = Vec::new();
                            let mut full_parts = Vec::new();
                            let mut full_tags = Vec::new();
                            for feed in [main, Feed::Mlatonly] {
                                if feed == Feed::Mlatonly && !request_mlat {
                                    continue;
                                }
                                let rows: Vec<_> = offsets
                                    .iter()
                                    .map(|dt| {
                                        let (la, lo, height) =
                                            enu.to_geodetic([220.0 * dt, 0.0, 1200.0]);
                                        serde_json::json!([
                                            midnight + dt - context.day_start,
                                            la,
                                            lo,
                                            height / 0.3048,
                                            220.0 / 0.514444,
                                            90,
                                            0,
                                            0,
                                            null,
                                            if feed == Feed::Mlatonly {
                                                "mlat"
                                            } else {
                                                "adsb_icao"
                                            },
                                            (height + spec.geoid_n_m) / 0.3048,
                                            0,
                                            null,
                                            null
                                        ])
                                    })
                                    .collect();
                                let json = serde_json::json!({
                                    "icao": "a1b2c3", "r": "TEST",
                                    "t": if include_jets { "B738" } else { "PC12" },
                                    "timestamp": context.day_start, "trace": rows
                                });
                                let archive =
                                    tar_of(&[("trace_full_a1b2c3.json", gz(&json.to_string()))]);
                                let tag = crate::adsblol::tag_for(day.0, day.1, day.2, feed, 0);
                                let mut rel = DayRelease {
                                    feed,
                                    tag: tag.clone(),
                                    repo: crate::adsblol::repo_for_year(day.0),
                                    parts: vec![crate::adsblol::AssetPart {
                                        name: format!("{tag}.tar"),
                                        url: format!("https://example.invalid/{tag}.tar"),
                                        size: archive.len() as u64,
                                    }],
                                };
                                let part = ingest_day_reader(
                                    archive.as_slice(),
                                    feed.label(),
                                    &spec,
                                    &|_| {},
                                    context,
                                )
                                .unwrap();
                                assert_eq!(
                                    part.0.len(),
                                    1,
                                    "boundary-aware ingest must retain both fragments"
                                );
                                if feed == main || cached_mlat {
                                    legacy_parts.push(
                                        ingest_reader(
                                            archive.as_slice(),
                                            feed.label(),
                                            &spec,
                                            &|_| {},
                                        )
                                        .unwrap(),
                                    );
                                    legacy_tags.push(tag.clone());
                                }
                                if problem != "missing mlat" || feed != Feed::Mlatonly {
                                    full_parts.push(part.clone());
                                    full_tags.push(tag);
                                }
                                if problem == "other main" && feed == main {
                                    rel.feed = if main == Feed::Prod {
                                        Feed::Staging
                                    } else {
                                        Feed::Prod
                                    };
                                    rel.tag =
                                        crate::adsblol::tag_for(day.0, day.1, day.2, rel.feed, 0);
                                    rel.parts[0].name = format!("{}.tar", rel.tag);
                                    rel.parts[0].url =
                                        format!("https://example.invalid/{}.tar", rel.tag);
                                }
                                let missing = (problem == "missing main" && feed == main)
                                    || (problem == "missing mlat" && feed == Feed::Mlatonly);
                                if !missing {
                                    let raw_part = if rel.feed == feed {
                                        part
                                    } else {
                                        ingest_day_reader(
                                            archive.as_slice(),
                                            rel.feed.label(),
                                            &spec,
                                            &|_| {},
                                            context,
                                        )
                                        .unwrap()
                                    };
                                    let raw_context = if problem == "context" {
                                        DayContext::new(
                                            context.day_start,
                                            DAY_JOIN_GAP_S / 2.0,
                                            DAY_CACHE_PAD_S,
                                        )
                                    } else {
                                        context
                                    };
                                    crate::raw_cache::save(
                                        &dir,
                                        &rel,
                                        &spec,
                                        raw_context,
                                        &raw_part,
                                    )
                                    .unwrap();
                                    if problem == "corrupt" && feed == main {
                                        std::fs::write(
                                            crate::raw_cache::path(&dir, &rel, &spec),
                                            b"truncated checkpoint",
                                        )
                                        .unwrap();
                                    }
                                }
                                releases.push(rel);
                            }
                            let legacy = build_store(legacy_parts, &spec, legacy_tags);
                            assert!(
                                legacy.legs.is_empty(),
                                "neither day alone crosses the rounded region"
                            );
                            let fs = cache_feedset(&feedset_name(main, cached_mlat), include_jets);
                            legacy.save(&dir.join(format!("{fs}_{key}.fdtrk"))).unwrap();
                            std::fs::write(
                                dir.join("releases.json"),
                                serde_json::to_vec(&releases).unwrap(),
                            )
                            .unwrap();
                            fresh.push(build_day_store(full_parts, &spec, full_tags, context));
                        }
                        let expected = merge_stores(fresh, DAY_JOIN_GAP_S).filtered(
                            &want.bbox,
                            want.t_start,
                            want.t_end,
                        );
                        assert_eq!(expected.legs.len(), 1);
                        assert_eq!(expected.n_points(), 6);
                        let opts = FetchOptions {
                            offline: true,
                            include_mlat: request_mlat,
                            ..Default::default()
                        };
                        let got = fetch_window(&want, &cache, &opts).unwrap();
                        let recovered =
                            problem == "none" || (problem == "missing mlat" && !cached_mlat);
                        let notes = got.meta.stats["notes"].as_array().unwrap();
                        let legacy_warnings = notes
                            .iter()
                            .filter(|note| note.as_str().unwrap().contains("legacy day cache"))
                            .count();
                        if recovered {
                            assert_same_legs(&got.legs, &expected.legs);
                            assert_eq!(legacy_warnings, 0);
                            for day in got.meta.stats["day_stores"].as_array().unwrap() {
                                assert!(DayContext::from_stats(&day["stats"]).is_some());
                            }
                            let cached = fetch_window_with_sources(
                                &want,
                                &cache,
                                &opts,
                                |net, y, m, d, dir, offline, include_mlat| {
                                    assert!(request_mlat && problem == "missing mlat");
                                    assert!(net.is_none() && offline, "MLAT retry must stay local");
                                    find_day_releases_for_fetch_cached(
                                        net,
                                        y,
                                        m,
                                        d,
                                        dir,
                                        offline,
                                        include_mlat,
                                    )
                                },
                                |_, _, _, _| panic!("offline recovery must never open an archive"),
                                |_, _, _, _, _| panic!("offline recovery cannot look up staging"),
                            )
                            .unwrap();
                            assert_eq!(cached.meta.stats["cache_hits"], 2);
                            assert_same_legs(&cached.legs, &got.legs);
                        } else {
                            assert!(
                                got.legs.is_empty(),
                                "incompatible raw evidence must retain the selected legacy cache"
                            );
                            assert_eq!(legacy_warnings, 2);
                        }
                        assert_eq!(
                            got.meta.stats["cache_hits"],
                            if recovered { 0 } else { 2 },
                            "{main:?} {request_mlat}/{cached_mlat} {include_jets}: {problem}"
                        );
                    }
                }
            }
        }
    }

    fn synthetic_tag(feed: Feed) -> String {
        crate::adsblol::tag_for(2026, 9, 8, feed, 0)
    }

    #[test]
    fn completed_feedset_requires_a_main_release() {
        let prod = synthetic_tag(Feed::Prod);
        let staging = synthetic_tag(Feed::Staging);
        let mlat = synthetic_tag(Feed::Mlatonly);
        assert_eq!(feedset_of_tags(&[]), None);
        assert_eq!(feedset_of_tags(std::slice::from_ref(&mlat)), None);
        assert_eq!(feedset_of_tags(&["mlat".into()]), None);
        assert_eq!(
            feedset_of_tags(std::slice::from_ref(&prod)).as_deref(),
            Some("prod")
        );
        assert_eq!(
            feedset_of_tags(std::slice::from_ref(&staging)).as_deref(),
            Some("staging")
        );
        assert_eq!(
            feedset_of_tags(&[prod, mlat.clone()]).as_deref(),
            Some("prod+mlatonly")
        );
        assert_eq!(
            feedset_of_tags(&[staging, mlat]).as_deref(),
            Some("staging+mlatonly")
        );
    }

    #[test]
    fn streamed_days_are_cached_before_unrelated_downloads_finish() {
        use crate::ingest::tests::spec;
        let sp = spec();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("fdop-streamed-days-{}-{nonce}", std::process::id()));
        let paths: Vec<_> = (0..3)
            .map(|di| dir.join(format!("day-{di}.fdtrk")))
            .collect();
        let arrivals: Vec<JobResult> = vec![
            (
                0,
                synthetic_tag(Feed::Prod),
                Ok(synthetic_part(&sp, "prod")),
            ),
            (
                1,
                synthetic_tag(Feed::Prod),
                Ok(synthetic_part(&sp, "prod")),
            ),
            (
                0,
                synthetic_tag(Feed::Mlatonly),
                Ok(synthetic_part(&sp, "mlat")),
            ),
            (
                2,
                synthetic_tag(Feed::Prod),
                Ok(synthetic_part(&sp, "prod")),
            ),
        ];
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let (cached_tx, cached_rx) = std::sync::mpsc::sync_channel(0);
        let mut published = Vec::new();
        let mut retained: Vec<Option<CachedDay>> = (0..paths.len()).map(|_| None).collect();
        let failures = std::thread::scope(|s| {
            let paths = &paths;
            s.spawn(move || {
                let mut arrivals = arrivals.into_iter();
                for result in arrivals.by_ref().take(3) {
                    tx.send(result).unwrap();
                }
                // The final download waits for a real readable cache. Joining producers
                // before draining their bounded results would deadlock this handshake.
                cached_rx
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
                let first = TrackStore::load(&paths[0]).unwrap();
                assert_eq!(
                    first.meta.sources,
                    [synthetic_tag(Feed::Mlatonly), synthetic_tag(Feed::Prod)]
                );
                assert_eq!(first.legs.len(), 1);
                assert!(!first.legs[0].points.is_empty());
                assert!(paths[1].is_file());
                assert!(!paths[2].exists());
                tx.send(arrivals.next().unwrap()).unwrap();
            });
            collect_streamed_days(rx, vec![2, 1, 1], |di, parts, tags, fs| {
                assert_eq!(fs, if di == 0 { "prod+mlatonly" } else { "prod" });
                let store = build_store(parts, &sp, tags);
                retained[di] = Some(CachedDay::publish(store, &paths[di])?);
                published.push(di);
                if di == 0 {
                    cached_tx.send(()).unwrap();
                }
                Ok(())
            })
        });
        assert!(
            failures.feeds.is_empty() && failures.caches.is_empty(),
            "{failures:?}"
        );
        assert_eq!(published, [1, 0, 2]);
        let last = TrackStore::load(&paths[2]).unwrap();
        assert_eq!(last.legs.len(), 1);
        assert_eq!(last.meta.sources, [synthetic_tag(Feed::Prod)]);
        let selected = load_selected_stores(retained.into_iter().flatten().collect(), &sp).unwrap();
        assert_eq!(selected.len(), 3);
        assert!(selected.iter().all(|store| store.legs.len() == 1));
        assert_eq!(
            selected[0].meta.sources,
            [synthetic_tag(Feed::Mlatonly), synthetic_tag(Feed::Prod)]
        );
        assert_eq!(selected[1].meta.sources, [synthetic_tag(Feed::Prod)]);
        assert_eq!(selected[2].meta.sources, [synthetic_tag(Feed::Prod)]);
    }

    #[test]
    fn streamed_day_failures_preserve_main_feeds_and_other_days() {
        use crate::ingest::tests::spec;
        let sp = spec();
        let arrivals = vec![
            (
                0,
                synthetic_tag(Feed::Prod),
                Err(DataError("early failed main".into())),
            ),
            (
                1,
                synthetic_tag(Feed::Prod),
                Ok(synthetic_part(&sp, "prod")),
            ),
            (
                0,
                synthetic_tag(Feed::Mlatonly),
                Ok(synthetic_part(&sp, "mlat")),
            ),
            (
                1,
                synthetic_tag(Feed::Mlatonly),
                Err(DataError("late failed MLAT".into())),
            ),
            (
                2,
                synthetic_tag(Feed::Mlatonly),
                Err(DataError("early failed MLAT".into())),
            ),
            (
                2,
                synthetic_tag(Feed::Prod),
                Ok(synthetic_part(&sp, "prod")),
            ),
            (
                3,
                synthetic_tag(Feed::Prod),
                Ok(synthetic_part(&sp, "prod")),
            ),
            (
                4,
                synthetic_tag(Feed::Prod),
                Ok(synthetic_part(&sp, "prod")),
            ),
        ];
        let mut completed = Vec::new();
        let mut usable = Vec::new();
        let failures =
            collect_streamed_days(arrivals, vec![2, 2, 2, 1, 1], |di, parts, tags, fs| {
                completed.push(di);
                assert_eq!(fs, "prod", "MLAT-only remainder must not be published");
                assert_eq!(tags, [synthetic_tag(Feed::Prod)]);
                if di == 3 {
                    return Err(DataError("cache write failed".into()));
                }
                let store = build_store(parts, &sp, tags);
                assert_eq!(store.legs.len(), 1);
                usable.push(di);
                Ok(())
            });
        assert_eq!(completed, [1, 2, 3, 4]);
        assert_eq!(usable, [1, 2, 4]);
        assert_eq!(failures.feeds, [(0, "early failed main".to_string())]);
        assert_eq!(
            failures.recovered_mlat,
            [
                (1, "late failed MLAT".to_string()),
                (2, "early failed MLAT".to_string()),
            ]
        );
        assert_eq!(failures.caches, [(3, "cache write failed".to_string())]);
        let permissive = FetchOptions {
            allow_missing: true,
            ..Default::default()
        };
        let mut notes = Vec::new();
        let error = failures.report(&permissive, &mut notes).unwrap_err();
        assert!(error.to_string().contains("cache write failed"));
        assert!(notes.is_empty(), "failed persistence must remain fatal");
    }

    #[test]
    fn failed_mlat_preserves_main_cache_for_default_and_offline_reuse() {
        use crate::ingest::tests::{T0, spec};
        let want = spec();
        let day = (2026, 9, 8);
        let (bbox, key) = bbox_key(&want.bbox);
        let cache_spec = IngestSpec {
            bbox,
            t_start: T0 - DAY_CACHE_PAD_S,
            t_end: T0 + 86_400.0 + DAY_CACHE_PAD_S,
            ..want
        };
        for main in [Feed::Prod, Feed::Staging] {
            for failed_first in [false, true] {
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                let cache = std::env::temp_dir().join(format!(
                    "fdop-partial-feed-{}-{nonce}-{}-{failed_first}",
                    std::process::id(),
                    main.tag_word()
                ));
                let part = synthetic_part(&cache_spec, main.label());
                let expected = build_day_store(
                    vec![part.clone()],
                    &cache_spec,
                    vec![synthetic_tag(main)],
                    day_context(day),
                );
                let mut arrivals = vec![
                    (0, synthetic_tag(main), Ok(part)),
                    (
                        0,
                        synthetic_tag(Feed::Mlatonly),
                        Err(DataError("synthetic MLAT outage".into())),
                    ),
                ];
                if failed_first {
                    arrivals.reverse();
                }
                let mut retained = None;
                let path = day_dir(&cache, day).join(format!("{}_{key}.fdtrk", main.tag_word()));
                let failures = collect_streamed_days(arrivals, vec![2], |di, parts, tags, fs| {
                    assert_eq!(di, 0);
                    assert_eq!(fs, main.tag_word());
                    let store = build_day_store(parts, &cache_spec, tags, day_context(day));
                    retained = Some(CachedDay::publish(store, &path)?);
                    Ok(())
                });
                assert!(failures.feeds.is_empty());
                assert_eq!(
                    failures.recovered_mlat,
                    [(0, "synthetic MLAT outage".to_string())]
                );
                assert!(failures.caches.is_empty());
                let saved = retained
                    .as_ref()
                    .expect("successful main feed was discarded");
                assert_eq!(saved.meta.sources, [synthetic_tag(main)]);
                assert_eq!(saved.meta.bbox, cache_spec.bbox);
                assert_eq!(saved.meta.t_start, cache_spec.t_start);
                assert_eq!(saved.meta.t_end, cache_spec.t_end);
                assert_eq!(saved.meta.geoid_n_m, cache_spec.geoid_n_m);
                assert!(
                    DayContext::from_stats(&saved.meta.stats)
                        .is_some_and(|c| c.includes(day_context(day)))
                );
                let published = TrackStore::load(&path).unwrap();
                assert_eq!(published.n_points(), expected.n_points());
                assert_eq!(published.legs[0].points, expected.legs[0].points);

                // A complete published main feed survives an optional MLAT outage under
                // the ordinary policy; the failure remains visible in the result notes.
                let strict = FetchOptions::default();
                let mut notes = Vec::new();
                failures.report(&strict, &mut notes).unwrap();
                assert_eq!(notes.len(), 1);
                assert!(notes[0].contains("synthetic MLAT outage"));
                assert!(notes[0].contains("using the completed main-feed catalogue"));
                let selected = load_selected_stores(vec![retained.take().unwrap()], &want).unwrap();
                assert_eq!(selected.len(), 1);
                assert!(!selected[0].legs.is_empty());

                // The ordinary offline path already accepts a truthful lesser feedset,
                // reports its gap, and must now be able to reuse this durable main store.
                let offline = FetchOptions {
                    offline: true,
                    ..strict
                };
                let cached = fetch_window(&want, &cache, &offline).unwrap();
                assert_eq!(cached.meta.stats["cache_hits"], 1);
                assert_eq!(cached.meta.sources, [synthetic_tag(main)]);
                assert!(!cached.legs.is_empty());
                assert!(
                    cached.meta.stats["notes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|note| note.as_str().unwrap().contains(NO_MLATONLY))
                );
                assert!(
                    find_cached(
                        &day_dir(&cache, day),
                        &feedset_name(main, true),
                        &want,
                        "2026-09-08",
                        &offline,
                        Some(day_context(day))
                    )
                    .is_none(),
                    "partial cache must never satisfy the full-feedset lookup"
                );
            }
        }
    }

    fn checkpoint_release(feed: Feed, archive: &[u8]) -> DayRelease {
        let tag = synthetic_tag(feed);
        DayRelease {
            feed,
            repo: crate::adsblol::repo_for_year(2026),
            parts: vec![crate::adsblol::AssetPart {
                name: format!("{tag}.tar"),
                url: format!("https://example.invalid/{tag}.tar"),
                size: archive.len() as u64,
            }],
            tag,
        }
    }

    struct OfflineRawFixture {
        cache: PathBuf,
        dir: PathBuf,
        want: IngestSpec,
        spec: IngestSpec,
        releases: [DayRelease; 2],
        parts: [Part; 2],
        archives: [Vec<u8>; 2],
    }

    impl OfflineRawFixture {
        fn checkpoint(&self, index: usize) {
            crate::raw_cache::save(
                &self.dir,
                &self.releases[index],
                &self.spec,
                day_context((2026, 9, 8)),
                &self.parts[index],
            )
            .unwrap();
        }
    }

    fn offline_raw_fixture(main: Feed, include_jets: bool) -> OfflineRawFixture {
        offline_raw_fixture_with_listing(main, include_jets, false)
    }

    fn offline_raw_fixture_with_listing(
        main: Feed,
        include_jets: bool,
        main_only_listing: bool,
    ) -> OfflineRawFixture {
        use crate::ingest::tests::{T0, gz, pc12_json, spec, tar_of};
        let want = IngestSpec {
            include_jets,
            keep_unknown: false,
            ..spec()
        };
        let spec = IngestSpec {
            bbox: bbox_key(&want.bbox).0,
            t_start: T0 - DAY_CACHE_PAD_S,
            t_end: T0 + 86_400.0 + DAY_CACHE_PAD_S,
            keep_unknown: true,
            ..want
        };
        // The main feed's unknown type and barometric heights can only be recovered
        // if raw feeds, including original GNSS/baro pairs, are built together.
        let mut main_json: serde_json::Value = serde_json::from_str(&pc12_json()).unwrap();
        main_json["t"] = serde_json::json!("");
        for row in main_json["trace"].as_array_mut().unwrap() {
            row[10] = serde_json::Value::Null;
        }
        let mut mlat_json: serde_json::Value = serde_json::from_str(&pc12_json()).unwrap();
        mlat_json["t"] = serde_json::json!(if include_jets { "B738" } else { "PC12" });
        for row in mlat_json["trace"].as_array_mut().unwrap() {
            row[0] = serde_json::json!(row[0].as_f64().unwrap() + 5.0);
        }
        let archives = [main_json, mlat_json]
            .map(|json| tar_of(&[("trace_full_a1b2c3.json", gz(&json.to_string()))]));
        let releases = [
            checkpoint_release(main, &archives[0]),
            checkpoint_release(Feed::Mlatonly, &archives[1]),
        ];
        let context = day_context((2026, 9, 8));
        let parts = std::array::from_fn(|i| {
            ingest_day_reader(
                archives[i].as_slice(),
                releases[i].feed.label(),
                &spec,
                &|_| {},
                context,
            )
            .unwrap()
        });
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let cache = std::env::temp_dir().join(format!(
            "fdop-offline-raw-{}-{nonce}-{}-{include_jets}",
            std::process::id(),
            main.tag_word()
        ));
        let dir = day_dir(&cache, (2026, 9, 8));
        std::fs::create_dir_all(&dir).unwrap();
        let (listing_name, listing) = if main_only_listing {
            ("releases-main.json", &releases[..1])
        } else {
            ("releases.json", &releases[..])
        };
        std::fs::write(dir.join(listing_name), serde_json::to_vec(listing).unwrap()).unwrap();
        OfflineRawFixture {
            cache,
            dir,
            want,
            spec,
            releases,
            parts,
            archives,
        }
    }

    #[test]
    fn release_part_lengths_are_verified_before_cache_publication() {
        use crate::adsblol::{AssetPart, ReleaseDiscovery};
        use crate::ingest::tests::pc12_json;
        use std::io::{BufRead, BufReader, Write};
        use std::net::{TcpListener, TcpStream};

        let mut archive = local_archive_tar(
            (2026, 9, 8), Feed::Prod, &[("trace_full_a1b2c3.json", pc12_json())],
        );
        // A complete tar fits in part one. Even a discrepancy in subsequent zero
        // padding must prevent publication of a checkpoint or processed day.
        archive.resize(2 << 20, 0); // flush the reader's 1 MiB batch before the final part
        let split = archive.len();
        archive.extend_from_slice(&[0; 512]);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for connection in listener.incoming() {
                let mut sock = connection.unwrap();
                let mut request = BufReader::new(&sock);
                let mut line = String::new();
                if request.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let body = match line.split_whitespace().nth(1) {
                    Some("/aa") => &archive[..split],
                    Some("/ab") => &archive[split..],
                    _ => panic!("unexpected request: {line}"),
                };
                loop {
                    line.clear();
                    if request.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                write!(sock, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n", body.len()).unwrap();
                sock.write_all(body).unwrap();
                sock.write_all(b"\r\n0\r\n\r\n").unwrap();
            }
        });

        let f = offline_raw_fixture(Feed::Prod, false);
        let mut release = f.releases[0].clone();
        let split = split as u64;
        let (_, key) = bbox_key(&f.want.bbox);
        let processed = f.dir.join(format!("prod_{key}.fdtrk"));
        for (sizes, error) in [
            ([split, 513], Some("fewer than the asset size")),
            ([split, 511], Some("exceeds the asset size")),
            // The total and concatenated bytes match, but the part boundary is wrong.
            ([split + 1, 511], Some("fewer than the asset size")),
            ([split, 512], None),
        ] {
            release.parts = ["aa", "ab"]
                .into_iter()
                .zip(sizes)
                .map(|(suffix, size)| AssetPart {
                    name: format!("{}.tar.{suffix}", release.tag),
                    url: format!("http://{addr}/{suffix}"),
                    size,
                })
                .collect();
            let raw = crate::raw_cache::path(&f.dir, &release, &f.spec);
            let got = fetch_window_with_discovery(
                &f.want,
                &f.cache,
                &FetchOptions {
                    include_mlat: false,
                    ..Default::default()
                },
                |_, _, _, _, _, _, _| Ok(ReleaseDiscovery {
                    releases: vec![release.clone()],
                    prod_error: None,
                    mlat_error: None,
                }),
                |_, _, _, _, _| Ok(None),
            );
            if let Some(expected) = error {
                let message = got.unwrap_err().to_string();
                assert!(message.contains(expected), "{message}");
                assert!(!raw.exists() && !processed.exists());
            } else {
                assert!(got.unwrap().n_points() > 0);
                assert!(raw.is_file() && processed.is_file());
            }
        }
        drop(TcpStream::connect(addr).unwrap());
        server.join().unwrap();
    }

    #[test]
    fn downloaded_release_requires_its_own_day_and_feed_before_offline_reuse() {
        use crate::adsblol::ReleaseDiscovery;
        use crate::ingest::tests::{gz, pc12_json, tar_of};
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let f = offline_raw_fixture(Feed::Prod, false);
        let name = "trace_full_a1b2c3.json";
        let trace = [(name, pc12_json())];
        let day = (2026, 9, 8);
        let mut responses = [
            local_archive_tar((2026, 9, 7), Feed::Prod, &trace),
            local_archive_tar(day, Feed::Staging, &trace),
            tar_of(&[(name, gz(&trace[0].1))]),
            tar_of(&[("README.txt", format!("GitHub Release: {}\n", f.releases[0].tag).into_bytes()), (name, gz(&trace[0].1))]),
            local_archive_tar(day, Feed::Prod, &trace),
        ];
        // Keep the URL, tag and listed size identical while the publisher corrects
        // the bytes. Every tar has valid members and the full transport terminator.
        let size = responses.iter().map(Vec::len).max().unwrap();
        for response in &mut responses {
            response.resize(size, 0);
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for body in responses {
                let (mut sock, _) = listener.accept().unwrap();
                let mut request = BufReader::new(&sock);
                let mut line = String::new();
                loop {
                    line.clear();
                    if request.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                write!(sock, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                sock.write_all(&body).unwrap();
            }
        });
        let mut release = f.releases[0].clone();
        release.parts[0].url = format!("http://{addr}/archive.tar");
        release.parts[0].size = size as u64;
        let opts = FetchOptions { include_mlat: false, ..Default::default() };
        let fetch = || fetch_window_with_discovery(
            &f.want, &f.cache, &opts,
            |_, _, _, _, _, _, _| Ok(ReleaseDiscovery {
                releases: vec![release.clone()], prod_error: None, mlat_error: None,
            }),
            |_, _, _, _, _| Ok(None),
        );
        let raw = crate::raw_cache::path(&f.dir, &release, &f.spec);
        let (_, key) = bbox_key(&f.want.bbox);
        let processed = f.dir.join(format!("prod_{key}.fdtrk"));
        for expected in ["GitHub Release", "GitHub Release", "missing its top-level README", "Original Path"] {
            let error = fetch().unwrap_err();
            assert!(error.0.contains(expected), "{error}");
            assert!(!raw.exists() && !processed.exists(), "{error}");
        }
        let corrected = fetch().unwrap();
        server.join().unwrap();
        assert!(corrected.n_points() > 0 && raw.is_file() && processed.is_file());
        assert_eq!(corrected.meta.sources, [release.tag]);
        let offline = fetch_window(
            &f.want, &f.cache, &FetchOptions { offline: true, ..opts },
        ).unwrap();
        assert_same_legs(&offline.legs, &corrected.legs);
        assert_eq!(offline.meta.stats["cache_hits"], 1);
    }

    #[test]
    fn misplaced_listings_recover_the_requested_day_from_completed_raw_feeds() {
        let context = day_context((2026, 9, 8));
        for main in [Feed::Prod, Feed::Staging] {
            let f = offline_raw_fixture(main, false);
            f.checkpoint(0);
            f.checkpoint(1);
            let mut misplaced = f.releases.clone();
            for release in &mut misplaced {
                release.tag = crate::adsblol::tag_for(2026, 9, 7, release.feed, 0);
                release.parts[0].name = format!("{}.tar", release.tag);
            }
            let path = f.dir.join("releases.json");
            std::fs::write(&path, serde_json::to_vec(&misplaced).unwrap()).unwrap();
            let original = std::fs::read(&path).unwrap();
            let mut tags: Vec<_> = f
                .releases
                .iter()
                .map(|release| release.tag.clone())
                .collect();
            tags.sort();
            let fresh = build_day_store(f.parts.to_vec(), &f.spec, tags.clone(), context);
            let expected = merge_stores(vec![fresh], DAY_JOIN_GAP_S).filtered(
                &f.want.bbox,
                f.want.t_start,
                f.want.t_end,
            );
            assert!(!expected.legs.is_empty());
            let options = FetchOptions {
                offline: true,
                ..Default::default()
            };
            let recovered = fetch_window(&f.want, &f.cache, &options).unwrap();
            assert_eq!(recovered.meta.sources, tags);
            assert_same_legs(&recovered.legs, &expected.legs);
            assert_eq!(recovered.meta.stats["cache_hits"], 0);
            assert!(
                recovered.meta.stats["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|note| {
                        note.as_str()
                            .unwrap()
                            .contains("release metadata recovered from completed raw checkpoints")
                    })
            );
            assert_eq!(std::fs::read(&path).unwrap(), original);
            let cached = fetch_window(&f.want, &f.cache, &options).unwrap();
            assert_eq!(cached.meta.stats["cache_hits"], 1);
            assert_same_legs(&cached.legs, &expected.legs);
            assert_eq!(cached.meta.sources, tags);
        }
    }

    #[test]
    fn prod_lookup_outage_builds_staging_and_retries_preferred_feed() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for include_jets in [false, true] {
            let f = offline_raw_fixture(Feed::Staging, include_jets);
            let prod = checkpoint_release(Feed::Prod, &f.archives[0]);
            let calls = std::array::from_fn::<_, 3, _>(|_| AtomicUsize::new(0));
            let run = |prod_unavailable: bool, truncate_staging: bool| {
                fetch_window_with_sources(
                    &f.want,
                    &f.cache,
                    &FetchOptions::default(),
                    |_, y, m, d, _, offline, include_mlat| {
                        assert_eq!((y, m, d), (2026, 9, 8));
                        assert!(include_mlat);
                        if offline {
                            return Ok(crate::adsblol::ReleaseDiscovery {
                                releases: f.releases.to_vec(),
                                prod_error: None,
                                mlat_error: None,
                            });
                        }
                        Ok(crate::adsblol::ReleaseDiscovery {
                            releases: vec![
                                if prod_unavailable {
                                    f.releases[0].clone()
                                } else {
                                    prod.clone()
                                },
                                f.releases[1].clone(),
                            ],
                            prod_error: prod_unavailable
                                .then(|| DataError("synthetic prod metadata outage".into())),
                            mlat_error: None,
                        })
                    },
                    |rel, spec, context, progress| {
                        let index = match rel.feed {
                            Feed::Prod => 0,
                            Feed::Staging => 1,
                            Feed::Mlatonly => 2,
                        };
                        calls[index].fetch_add(1, Ordering::Relaxed);
                        let bytes = &f.archives[usize::from(rel.feed == Feed::Mlatonly)];
                        let end = if truncate_staging && rel.feed == Feed::Staging {
                            128
                        } else {
                            bytes.len()
                        };
                        ingest_day_reader(&bytes[..end], rel.feed.label(), spec, progress, context)
                    },
                    |_, _, _, _, _| panic!("successful staging ingestion needs no recovery lookup"),
                )
            };
            let expected = |main: Feed| {
                let mut tags = vec![
                    checkpoint_release(main, &f.archives[0]).tag,
                    f.releases[1].tag.clone(),
                ];
                tags.sort();
                let parts = [main, Feed::Mlatonly]
                    .into_iter()
                    .enumerate()
                    .map(|(i, feed)| {
                        ingest_day_reader(
                            f.archives[i].as_slice(),
                            feed.label(),
                            &f.spec,
                            &|_| {},
                            day_context((2026, 9, 8)),
                        )
                        .unwrap()
                    })
                    .collect();
                let store = build_day_store(parts, &f.spec, tags, day_context((2026, 9, 8)));
                merge_stores(vec![store], DAY_JOIN_GAP_S).filtered(
                    &f.want.bbox,
                    f.want.t_start,
                    f.want.t_end,
                )
            };

            let error = run(true, true).unwrap_err().to_string();
            assert!(error.contains("synthetic prod metadata outage"), "{error}");
            assert!(error.contains(&f.releases[0].tag), "{error}");
            let staging_path = f.dir.join(format!(
                "{}_{}.fdtrk",
                cache_feedset("staging+mlatonly", include_jets),
                bbox_key(&f.spec.bbox).1
            ));
            assert!(
                !staging_path.exists(),
                "an incomplete staging stream cannot publish a day"
            );
            let got = run(true, false)
                .expect("staging must supply the day during a prod metadata outage");
            assert!(!got.legs.is_empty());
            assert_same_legs(&got.legs, &expected(Feed::Staging).legs);
            assert_eq!(got.meta.sources, expected(Feed::Staging).meta.sources);
            assert_eq!(
                calls.each_ref().map(|n| n.load(Ordering::Relaxed)),
                [0, 2, 1]
            );
            let notes = got.meta.stats["notes"].as_array().unwrap();
            assert!(notes.iter().any(|n| {
                let n = n.as_str().unwrap();
                n.contains("synthetic prod metadata outage") && n.contains("retry prod")
            }));
            assert!(notes.iter().any(|n| {
                n.as_str()
                    .unwrap()
                    .contains("prod release unavailable, using staging")
            }));
            assert!(
                !notes
                    .iter()
                    .any(|n| n.as_str().unwrap().contains(NO_MLATONLY))
            );
            let offline = fetch_window(
                &f.want,
                &f.cache,
                &FetchOptions {
                    offline: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_same_legs(&offline.legs, &got.legs);
            assert_eq!(offline.meta.sources, got.meta.sources);

            let cached = run(true, false).unwrap();
            assert_same_legs(&cached.legs, &got.legs);
            assert_eq!(
                calls.each_ref().map(|n| n.load(Ordering::Relaxed)),
                [0, 2, 1]
            );
            assert!(
                cached.meta.stats["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|n| {
                        n.as_str()
                            .unwrap()
                            .contains("synthetic prod metadata outage")
                    })
            );
            let upgraded = run(false, false).unwrap();
            assert_same_legs(&upgraded.legs, &expected(Feed::Prod).legs);
            assert_eq!(upgraded.meta.sources, expected(Feed::Prod).meta.sources);
            assert_eq!(
                calls.each_ref().map(|n| n.load(Ordering::Relaxed)),
                [1, 2, 1]
            );
            assert!(
                !upgraded.meta.stats["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|n| {
                        n.as_str()
                            .unwrap()
                            .contains("synthetic prod metadata outage")
                    })
            );
        }
    }

    #[test]
    fn failed_prod_archive_fetches_uncached_staging_then_retries_prod() {
        use crate::ingest::tests::{gz, pc12_json, tar_of};
        use std::sync::atomic::{AtomicUsize, Ordering};

        for (include_jets, prod_failure) in [
            (false, "truncated"),
            (false, "unreadable"),
            (false, "untimed"),
            (false, "no_traces"),
            (true, "truncated"),
            (true, "unreadable"),
            (true, "untimed"),
            (true, "no_traces"),
        ] {
            let f = offline_raw_fixture(Feed::Staging, include_jets);
            let prod = checkpoint_release(Feed::Prod, &f.archives[0]);
            let corrupt_trace = if prod_failure == "untimed" {
                let mut trace: serde_json::Value = serde_json::from_str(&pc12_json()).unwrap();
                trace.as_object_mut().unwrap().remove("timestamp");
                trace.to_string()
            } else {
                r#"{"error":"trace unavailable"}"#.to_string()
            };
            let corrupt_archive = if prod_failure == "no_traces" {
                tar_of(&[("README.txt", b"Published without aircraft traces".to_vec())])
            } else {
                tar_of(&[("trace_full_a1b2c3.json", gz(&corrupt_trace))])
            };
            let releases = [prod.clone(), f.releases[1].clone()];
            let calls = std::array::from_fn::<_, 3, _>(|_| AtomicUsize::new(0));
            let lookups = AtomicUsize::new(0);
            let run = |fail_prod: bool| {
                fetch_window_with_sources(
                    &f.want,
                    &f.cache,
                    &FetchOptions::default(),
                    |_, y, m, d, _, offline, include_mlat| {
                        assert_eq!((y, m, d), (2026, 9, 8));
                        assert!(!offline && include_mlat);
                        Ok(crate::adsblol::ReleaseDiscovery {
                            releases: releases.to_vec(),
                            prod_error: None,
                            mlat_error: None,
                        })
                    },
                    |rel, spec, context, progress| {
                        let index = match rel.feed {
                            Feed::Prod => 0,
                            Feed::Staging => 1,
                            Feed::Mlatonly => 2,
                        };
                        calls[index].fetch_add(1, Ordering::Relaxed);
                        let bytes = if fail_prod
                            && rel.feed == Feed::Prod
                            && prod_failure != "truncated"
                        {
                            &corrupt_archive
                        } else {
                            &f.archives[usize::from(rel.feed == Feed::Mlatonly)]
                        };
                        let end = if fail_prod
                            && rel.feed == Feed::Prod
                            && prod_failure == "truncated"
                        {
                            128
                        } else {
                            bytes.len()
                        };
                        ingest_day_reader(&bytes[..end], rel.feed.label(), spec, progress, context)
                    },
                    |_, y, m, d, dir| {
                        assert_eq!((y, m, d), (2026, 9, 8));
                        assert_eq!(dir, f.dir.as_path());
                        assert_eq!(calls[0].load(Ordering::Relaxed), 1);
                        assert_eq!(calls[2].load(Ordering::Relaxed), 1);
                        lookups.fetch_add(1, Ordering::Relaxed);
                        Ok(Some(f.releases[0].clone()))
                    },
                )
            };
            let expected = |main: Feed| {
                let mut tags = vec![
                    checkpoint_release(main, &f.archives[0]).tag,
                    f.releases[1].tag.clone(),
                ];
                tags.sort();
                let parts = [main, Feed::Mlatonly]
                    .into_iter()
                    .enumerate()
                    .map(|(i, feed)| {
                        ingest_day_reader(
                            f.archives[i].as_slice(),
                            feed.label(),
                            &f.spec,
                            &|_| {},
                            day_context((2026, 9, 8)),
                        )
                        .unwrap()
                    })
                    .collect();
                let store = build_day_store(parts, &f.spec, tags, day_context((2026, 9, 8)));
                merge_stores(vec![store], DAY_JOIN_GAP_S).filtered(
                    &f.want.bbox,
                    f.want.t_start,
                    f.want.t_end,
                )
            };

            let got = run(true).expect("available staging must recover a failed prod archive");
            assert!(!got.legs.is_empty());
            assert_same_legs(&got.legs, &expected(Feed::Staging).legs);
            assert_eq!(got.meta.sources, expected(Feed::Staging).meta.sources);
            assert_eq!(
                calls.each_ref().map(|n| n.load(Ordering::Relaxed)),
                [1, 1, 1]
            );
            assert_eq!(lookups.load(Ordering::Relaxed), 1);
            assert!(
                crate::raw_cache::load(&f.dir, &prod, &f.spec, day_context((2026, 9, 8)))
                    .unwrap()
                    .is_none(),
                "a failed prod feed cannot become a completed raw checkpoint"
            );
            let notes = got.meta.stats["notes"].as_array().unwrap();
            assert!(notes.iter().any(|n| {
                let n = n.as_str().unwrap();
                n.contains("recovered the staging+mlatonly")
                    && n.contains(&prod.tag)
                    && n.contains("rerun online")
            }));
            assert!(
                !notes
                    .iter()
                    .any(|n| n.as_str().unwrap().contains(NO_MLATONLY))
            );
            if prod_failure == "no_traces" {
                assert!(notes.iter().any(|n| {
                    n.as_str().unwrap().contains("contains no trace members")
                }));
            } else if prod_failure != "truncated" {
                assert!(notes.iter().any(|n| {
                    n.as_str()
                        .unwrap()
                        .contains("1 parse errors for 1 trace members")
                }));
            }
            let offline = fetch_window(
                &f.want,
                &f.cache,
                &FetchOptions {
                    offline: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_same_legs(&offline.legs, &got.legs);
            assert_eq!(offline.meta.sources, got.meta.sources);
            let upgraded = run(false).unwrap();
            assert_same_legs(&upgraded.legs, &expected(Feed::Prod).legs);
            assert_eq!(upgraded.meta.sources, expected(Feed::Prod).meta.sources);
            assert_eq!(
                calls.each_ref().map(|n| n.load(Ordering::Relaxed)),
                [2, 1, 1]
            );
            assert_eq!(lookups.load(Ordering::Relaxed), 1);
        }
    }

    #[test]
    fn staging_archive_recovery_preserves_identity_offline_and_failure_rules() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for problem in [
            "absent",
            "lookup",
            "feed",
            "day",
            "parts",
            "incomplete",
            "publication",
            "mlat-failed",
            "mlat-disabled",
            "offline",
            "selected-staging",
            "selected-staging-raw-prod",
        ] {
            let f = offline_raw_fixture(Feed::Staging, false);
            let selected_staging = problem.starts_with("selected-staging");
            let selected = checkpoint_release(
                if selected_staging {
                    Feed::Staging
                } else {
                    Feed::Prod
                },
                &f.archives[0],
            );
            let want = IngestSpec {
                keep_unknown: true,
                include_jets: problem == "selected-staging-raw-prod",
                ..f.want
            };
            if problem == "selected-staging-raw-prod" {
                // Local identity recovery can see a complete ordinary prod feed
                // which cannot cover this jet-inclusive request. It is not evidence
                // that online discovery advertised prod or that staging is untried.
                let prod = checkpoint_release(Feed::Prod, &f.archives[0]);
                let context = day_context((2026, 9, 8));
                let part = ingest_day_reader(
                    f.archives[0].as_slice(),
                    prod.feed.label(),
                    &f.spec,
                    &|_| {},
                    context,
                )
                .unwrap();
                crate::raw_cache::save(&f.dir, &prod, &f.spec, context, &part).unwrap();
                assert!(
                    crate::raw_cache::recovery_releases(&f.dir, &[], context, true).contains(&prod)
                );
                let expanded = IngestSpec {
                    include_jets: true,
                    ..f.spec
                };
                assert!(
                    crate::raw_cache::load(&f.dir, &prod, &expanded, context)
                        .unwrap()
                        .is_none()
                );
            }
            let opts = FetchOptions {
                offline: problem == "offline",
                include_mlat: problem != "mlat-disabled",
                allow_missing: problem == "publication",
                ..Default::default()
            };
            if problem == "mlat-disabled" {
                // An unrequested complete MLAT checkpoint must remain unused.
                f.checkpoint(1);
            }
            let path = f.dir.join(format!(
                "staging+mlatonly_{}.fdtrk",
                bbox_key(&f.spec.bbox).1
            ));
            if problem == "publication" {
                std::fs::create_dir_all(&path).unwrap();
            }
            let lookups = AtomicUsize::new(0);
            let calls = std::array::from_fn::<_, 3, _>(|_| AtomicUsize::new(0));
            let result = fetch_window_with_sources(
                &want,
                &f.cache,
                &opts,
                |_, _, _, _, _, _, include_mlat| {
                    let mut releases = vec![selected.clone()];
                    if include_mlat {
                        releases.push(f.releases[1].clone());
                    }
                    Ok(crate::adsblol::ReleaseDiscovery {
                        releases,
                        prod_error: None,
                        mlat_error: None,
                    })
                },
                |rel, spec, context, progress| {
                    let index = match rel.feed {
                        Feed::Prod => 0,
                        Feed::Staging => 1,
                        Feed::Mlatonly => 2,
                    };
                    calls[index].fetch_add(1, Ordering::Relaxed);
                    assert_eq!(spec.bbox, f.spec.bbox);
                    assert_eq!((spec.t_start, spec.t_end), (f.spec.t_start, f.spec.t_end));
                    assert_eq!(
                        context.cache_identity(),
                        day_context((2026, 9, 8)).cache_identity()
                    );
                    let bytes = &f.archives[usize::from(rel.feed == Feed::Mlatonly)];
                    let fail = rel.feed == selected.feed
                        || (problem == "incomplete" && rel.feed == Feed::Staging)
                        || (problem == "mlat-failed" && rel.feed == Feed::Mlatonly);
                    let end = if fail { 128 } else { bytes.len() };
                    ingest_day_reader(&bytes[..end], rel.feed.label(), spec, progress, context)
                },
                |_, _, _, _, _| {
                    lookups.fetch_add(1, Ordering::Relaxed);
                    match problem {
                        "absent" => Ok(None),
                        "lookup" => Err(DataError::new("synthetic staging lookup outage")),
                        _ => {
                            let mut rel = f.releases[0].clone();
                            match problem {
                                "feed" => rel = selected.clone(),
                                "day" => {
                                    rel.tag = crate::adsblol::tag_for(2026, 9, 7, Feed::Staging, 0);
                                    rel.parts[0].name = format!("{}.tar", rel.tag);
                                }
                                "parts" => rel.parts[0].size = 0,
                                _ => {}
                            }
                            Ok(Some(rel))
                        }
                    }
                },
            );
            assert_eq!(
                lookups.load(Ordering::Relaxed),
                usize::from(problem != "offline" && !selected_staging),
                "{problem}"
            );
            if selected_staging {
                assert_eq!(calls[0].load(Ordering::Relaxed), 0, "{problem}");
                assert_eq!(calls[1].load(Ordering::Relaxed), 1, "{problem}");
            }
            if matches!(problem, "mlat-failed" | "mlat-disabled") {
                let got = result.unwrap();
                let expected = build_day_store(
                    vec![f.parts[0].clone()],
                    &f.spec,
                    vec![f.releases[0].tag.clone()],
                    day_context((2026, 9, 8)),
                );
                let expected = merge_stores(vec![expected], DAY_JOIN_GAP_S).filtered(
                    &want.bbox,
                    want.t_start,
                    want.t_end,
                );
                assert!(!got.legs.is_empty());
                assert_same_legs(&got.legs, &expected.legs);
                assert_eq!(got.meta.sources, expected.meta.sources);
                let notes = got.meta.stats["notes"].as_array().unwrap();
                assert_eq!(
                    notes
                        .iter()
                        .any(|n| n.as_str().unwrap().contains(NO_MLATONLY)),
                    problem == "mlat-failed"
                );
                assert!(
                    notes
                        .iter()
                        .any(|n| n.as_str().unwrap().contains(&selected.tag))
                );
                if problem == "mlat-failed" {
                    assert!(
                        notes
                            .iter()
                            .any(|n| n.as_str().unwrap().contains(&f.releases[1].tag))
                    );
                }
                assert_eq!(calls[0].load(Ordering::Relaxed), 1);
                assert_eq!(calls[1].load(Ordering::Relaxed), 1);
                assert_eq!(
                    calls[2].load(Ordering::Relaxed),
                    usize::from(opts.include_mlat)
                );
            } else {
                let error = result.unwrap_err().to_string();
                match problem {
                    "publication" => {
                        assert!(error.contains("could not cache completed day"), "{error}")
                    }
                    "offline" => assert!(error.contains("offline, not cached"), "{error}"),
                    _ => assert!(error.contains(&selected.tag), "{problem}: {error}"),
                }
                if matches!(
                    problem,
                    "feed" | "day" | "parts" | "absent" | "lookup" | "offline"
                ) {
                    assert_eq!(calls[1].load(Ordering::Relaxed), 0, "{problem}");
                }
                assert!(
                    !path.is_file(),
                    "a failed fallback must not publish partial data"
                );
            }
        }
    }

    #[test]
    fn failed_main_archive_reuses_processed_cache_then_retries_the_upgrade() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for (main, cached_mlat, include_jets) in
            [(Feed::Prod, false, false), (Feed::Staging, true, true)]
        {
            let f = offline_raw_fixture(main, include_jets);
            let want = IngestSpec {
                keep_unknown: true,
                geoid_n_m: f.want.geoid_n_m + 7.0,
                ..f.want
            };
            let n = if cached_mlat { 2 } else { 1 };
            let cached = build_day_store(
                f.parts[..n].to_vec(),
                &f.spec,
                f.releases[..n].iter().map(|r| r.tag.clone()).collect(),
                day_context((2026, 9, 8)),
            );
            let fs = feedset_name(main, cached_mlat);
            let path = f.dir.join(format!(
                "{}_{}.fdtrk",
                cache_feedset(&fs, include_jets),
                bbox_key(&f.spec.bbox).1
            ));
            cached.save(&path).unwrap();
            let original = std::fs::read(&path).unwrap();
            let offline = fetch_window(
                &want,
                &f.cache,
                &FetchOptions {
                    offline: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(!offline.legs.is_empty());
            let releases = [
                checkpoint_release(Feed::Prod, &f.archives[0]),
                f.releases[1].clone(),
            ];
            let calls = [AtomicUsize::new(0), AtomicUsize::new(0)];
            let run = |fail: bool| {
                fetch_window_with_sources(
                    &want,
                    &f.cache,
                    &FetchOptions::default(),
                    |_, _, _, _, _, offline, include_mlat| {
                        assert!(!offline && include_mlat);
                        Ok(crate::adsblol::ReleaseDiscovery {
                            releases: releases.to_vec(),
                            prod_error: None,
                            mlat_error: None,
                        })
                    },
                    |rel, spec, context, progress| {
                        let i = usize::from(rel.feed == Feed::Mlatonly);
                        calls[i].fetch_add(1, Ordering::Relaxed);
                        // Fail both feeds in the staging case: neither failure may disappear.
                        let bytes = &f.archives[i];
                        // Truncate inside the first tar header so the stream cannot be complete.
                        let end = if fail && (i == 0 || cached_mlat) {
                            128
                        } else {
                            bytes.len()
                        };
                        ingest_day_reader(&bytes[..end], rel.feed.label(), spec, progress, context)
                    },
                    |_, _, _, _, _| panic!("processed fallback keeps priority over staging lookup"),
                )
            };
            let got =
                run(true).expect("a verified processed fallback must survive the failed upgrade");
            assert_same_legs(&got.legs, &offline.legs);
            assert_eq!(got.meta.sources, offline.meta.sources);
            assert_eq!(got.meta.geoid_n_m, want.geoid_n_m);
            assert_eq!(got.meta.stats["cache_hits"], 1);
            let notes = got.meta.stats["notes"].as_array().unwrap();
            for note in offline.meta.stats["notes"].as_array().unwrap() {
                assert!(notes.contains(note), "lost coverage warning: {note}");
            }
            let recovery = notes
                .iter()
                .filter_map(|n| n.as_str())
                .find(|n| n.contains("archive fetch failed"))
                .unwrap();
            assert!(recovery.contains(&format!("cached {fs} main-feed catalogue")));
            assert!(recovery.contains(&releases[0].tag) && recovery.contains("rerun online"));
            if cached_mlat {
                assert!(recovery.contains(&releases[1].tag));
            }
            assert_eq!(std::fs::read(&path).unwrap(), original);

            let upgraded = run(false).unwrap();
            assert_eq!(
                calls.map(|n| n.load(Ordering::Relaxed)),
                [2, if cached_mlat { 2 } else { 1 }]
            );
            let sp = IngestSpec {
                geoid_n_m: want.geoid_n_m,
                ..f.spec
            };
            let parts = releases
                .iter()
                .enumerate()
                .map(|(i, rel)| {
                    ingest_day_reader(
                        f.archives[i].as_slice(),
                        rel.feed.label(),
                        &sp,
                        &|_| {},
                        day_context((2026, 9, 8)),
                    )
                    .unwrap()
                })
                .collect();
            let mut tags: Vec<_> = releases.iter().map(|r| r.tag.clone()).collect();
            tags.sort();
            let fresh = build_day_store(parts, &sp, tags.clone(), day_context((2026, 9, 8)));
            let fresh = merge_stores(vec![fresh], DAY_JOIN_GAP_S).filtered(
                &want.bbox,
                want.t_start,
                want.t_end,
            );
            assert_same_legs(&upgraded.legs, &fresh.legs);
            assert_eq!(upgraded.meta.sources, tags);
            assert_eq!(upgraded.meta.geoid_n_m, want.geoid_n_m);
            assert!(
                !upgraded.meta.stats["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|n| n.as_str().unwrap().contains("archive fetch failed"))
            );
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn failed_archive_does_not_bypass_midnight_context_or_publication_errors() {
        use crate::ingest::tests::T0;
        for problem in ["midnight", "publication"] {
            let f = offline_raw_fixture(Feed::Prod, false);
            let want = IngestSpec {
                keep_unknown: true,
                t_start: if problem == "midnight" {
                    T0 - 1.0
                } else {
                    f.want.t_start
                },
                ..f.want
            };
            let key = bbox_key(&f.spec.bbox).1;
            let mut cached = build_day_store(
                vec![f.parts[0].clone()],
                &f.spec,
                vec![f.releases[0].tag.clone()],
                day_context((2026, 9, 8)),
            );
            if problem == "midnight" {
                cached.meta.stats = serde_json::json!({});
                // The other day is complete, so only the legacy current-day cache
                // could incorrectly rescue this request after its main archive fails.
                let previous = (2026, 9, 7);
                let sp = IngestSpec {
                    t_start: T0 - 86_400.0 - DAY_CACHE_PAD_S,
                    t_end: T0 + DAY_CACHE_PAD_S,
                    ..f.spec
                };
                let tags = [Feed::Prod, Feed::Mlatonly]
                    .map(|feed| {
                        crate::adsblol::tag_for(previous.0, previous.1, previous.2, feed, 0)
                    })
                    .to_vec();
                let previous_store = build_day_store(Vec::new(), &sp, tags, day_context(previous));
                let dir = day_dir(&f.cache, previous);
                std::fs::create_dir_all(&dir).unwrap();
                previous_store
                    .save(&dir.join(format!("prod+mlatonly_{key}.fdtrk")))
                    .unwrap();
            } else {
                // A complete fallback exists, but a failed final publication remains fatal.
                std::fs::create_dir_all(f.dir.join(format!("prod+mlatonly_{key}.fdtrk"))).unwrap();
            }
            let path = f.dir.join(format!("prod_{key}.fdtrk"));
            cached.save(&path).unwrap();
            let original = std::fs::read(&path).unwrap();
            let error = fetch_window_with_sources(
                &want,
                &f.cache,
                &FetchOptions::default(),
                |_, y, m, d, _, offline, include_mlat| {
                    assert_eq!((y, m, d), (2026, 9, 8));
                    assert!(!offline && include_mlat);
                    Ok(crate::adsblol::ReleaseDiscovery {
                        releases: f.releases.to_vec(),
                        prod_error: None,
                        mlat_error: None,
                    })
                },
                |rel, spec, context, progress| {
                    let i = usize::from(rel.feed == Feed::Mlatonly);
                    let bytes = &f.archives[i];
                    let end = if problem == "midnight" && i == 0 {
                        128
                    } else {
                        bytes.len()
                    };
                    ingest_day_reader(&bytes[..end], rel.feed.label(), spec, progress, context)
                },
                |_, _, _, _, _| Ok(None),
            )
            .unwrap_err()
            .to_string();
            assert!(error.contains("ADS-B fetch failed"), "{problem}: {error}");
            assert!(
                error.contains(if problem == "midnight" {
                    f.releases[0].tag.as_str()
                } else {
                    "could not cache completed day"
                }),
                "{problem}: {error}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn failed_main_archive_rebuilds_raw_fallback_then_retries_the_upgrade() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for (include_jets, cached_mlat) in [(false, false), (true, true)] {
            let f = offline_raw_fixture(Feed::Staging, include_jets);
            f.checkpoint(0);
            if cached_mlat {
                f.checkpoint(1);
            }
            let main_path = crate::raw_cache::path(&f.dir, &f.releases[0], &f.spec);
            let original = std::fs::read(&main_path).unwrap();
            let want = IngestSpec {
                geoid_n_m: f.want.geoid_n_m + 8.0,
                ..f.want
            };
            let releases = [
                checkpoint_release(Feed::Prod, &f.archives[0]),
                f.releases[1].clone(),
            ];
            let calls = [AtomicUsize::new(0), AtomicUsize::new(0)];
            let run = |fail: bool| {
                fetch_window_with_sources(
                    &want,
                    &f.cache,
                    &FetchOptions::default(),
                    |_, _, _, _, dir, offline, include_mlat| {
                        assert!(!offline && include_mlat);
                        let mlat_failed = fail && cached_mlat;
                        let listed = releases[..if mlat_failed { 1 } else { 2 }].to_vec();
                        // Successful prod discovery replaces the old staging sidecar.
                        std::fs::write(
                            dir.join("releases.json"),
                            serde_json::to_vec(&listed).unwrap(),
                        )
                        .unwrap();
                        Ok(crate::adsblol::ReleaseDiscovery {
                            releases: listed,
                            prod_error: None,
                            mlat_error: mlat_failed
                                .then(|| DataError("synthetic optional lookup outage".into())),
                        })
                    },
                    |rel, spec, context, progress| {
                        let i = usize::from(rel.feed == Feed::Mlatonly);
                        calls[i].fetch_add(1, Ordering::Relaxed);
                        let bytes = &f.archives[i];
                        let end = if fail && i == 0 { 128 } else { bytes.len() };
                        ingest_day_reader(&bytes[..end], rel.feed.label(), spec, progress, context)
                    },
                    |_, _, _, _, _| {
                        panic!("completed raw fallback keeps priority over staging lookup")
                    },
                )
            };
            let fresh = |main: Feed| {
                let sp = IngestSpec {
                    geoid_n_m: want.geoid_n_m,
                    ..f.spec
                };
                let rels = [
                    checkpoint_release(main, &f.archives[0]),
                    f.releases[1].clone(),
                ];
                let parts = rels
                    .iter()
                    .enumerate()
                    .map(|(i, rel)| {
                        ingest_day_reader(
                            f.archives[i].as_slice(),
                            rel.feed.label(),
                            &sp,
                            &|_| {},
                            day_context((2026, 9, 8)),
                        )
                        .unwrap()
                    })
                    .collect();
                let mut tags: Vec<_> = rels.iter().map(|r| r.tag.clone()).collect();
                tags.sort();
                let store = build_day_store(parts, &sp, tags, day_context((2026, 9, 8)));
                merge_stores(vec![store], DAY_JOIN_GAP_S).filtered(
                    &want.bbox,
                    want.t_start,
                    want.t_end,
                )
            };

            let got = run(true).expect("completed staging must survive the failed prod archive");
            let expected = fresh(Feed::Staging);
            assert!(!got.legs.is_empty());
            assert_same_legs(&got.legs, &expected.legs);
            assert_eq!(got.meta.sources, expected.meta.sources);
            assert_eq!(got.meta.geoid_n_m, want.geoid_n_m);
            assert_eq!(got.meta.stats["cache_hits"], 0);
            assert!(
                got.legs
                    .iter()
                    .all(|leg| leg.engine != EngineClass::Unknown)
            );
            assert_eq!(
                got.legs.iter().any(|leg| leg.engine == EngineClass::Jet),
                include_jets
            );
            assert!(
                got.legs
                    .iter()
                    .flat_map(|leg| &leg.points)
                    .any(|p| p.alt_src == alt_src::BARO_CORRECTED)
            );
            let notes = got.meta.stats["notes"].as_array().unwrap();
            let recovery = notes
                .iter()
                .filter_map(|n| n.as_str())
                .find(|n| n.contains("from completed raw feeds"))
                .unwrap();
            assert!(recovery.contains("staging+mlatonly"));
            assert!(recovery.contains(&releases[0].tag) && recovery.contains("rerun online"));
            assert!(
                !notes
                    .iter()
                    .any(|n| n.as_str().unwrap().contains(NO_MLATONLY))
            );
            assert_eq!(
                notes.iter().any(|n| n
                    .as_str()
                    .unwrap()
                    .contains("synthetic optional lookup outage")),
                cached_mlat
            );
            assert_eq!(std::fs::read(&main_path).unwrap(), original);
            let mlat_path = crate::raw_cache::path(&f.dir, &f.releases[1], &f.spec);
            let mlat_before_retry = std::fs::read(&mlat_path).unwrap();
            let upgraded = run(false).unwrap();
            let expected = fresh(Feed::Prod);
            assert_same_legs(&upgraded.legs, &expected.legs);
            assert_eq!(upgraded.meta.sources, expected.meta.sources);
            assert_eq!(
                calls.map(|n| n.load(Ordering::Relaxed)),
                [2, if cached_mlat { 0 } else { 1 }]
            );
            assert_eq!(std::fs::read(&main_path).unwrap(), original);
            assert_eq!(std::fs::read(&mlat_path).unwrap(), mlat_before_retry);
            assert!(
                !upgraded.meta.stats["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|n| n.as_str().unwrap().contains("archive fetch failed"))
            );
        }
    }

    #[test]
    fn failed_archive_raw_fallback_requires_complete_current_main_and_publication() {
        for problem in ["mlatonly", "incomplete", "identity", "publication"] {
            let main = if problem == "identity" {
                Feed::Prod
            } else {
                Feed::Staging
            };
            let f = offline_raw_fixture(main, false);
            let path = crate::raw_cache::path(&f.dir, &f.releases[0], &f.spec);
            if problem != "mlatonly" {
                f.checkpoint(0);
            }
            if problem == "incomplete" {
                let bytes = std::fs::read(&path).unwrap();
                std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
            }
            let original = std::fs::read(&path).ok();
            let mut releases = [
                checkpoint_release(Feed::Prod, &f.archives[0]),
                f.releases[1].clone(),
            ];
            if problem == "identity" {
                // A changed advertised prod asset cannot be replaced by its older checkpoint.
                releases[0].parts[0].size += 1;
            }
            if problem == "publication" {
                std::fs::create_dir_all(f.dir.join(format!(
                    "staging+mlatonly_{}.fdtrk",
                    bbox_key(&f.spec.bbox).1
                )))
                .unwrap();
            }
            let error = fetch_window_with_sources(
                &f.want,
                &f.cache,
                &FetchOptions {
                    allow_missing: problem == "publication",
                    ..Default::default()
                },
                |_, _, _, _, dir, offline, _| {
                    assert!(!offline);
                    std::fs::write(
                        dir.join("releases.json"),
                        serde_json::to_vec(&releases).unwrap(),
                    )
                    .unwrap();
                    Ok(crate::adsblol::ReleaseDiscovery {
                        releases: releases.to_vec(),
                        prod_error: None,
                        mlat_error: None,
                    })
                },
                |rel, spec, context, progress| {
                    let i = usize::from(rel.feed == Feed::Mlatonly);
                    let bytes = &f.archives[i];
                    let end = if i == 0 { 128 } else { bytes.len() };
                    ingest_day_reader(&bytes[..end], rel.feed.label(), spec, progress, context)
                },
                |_, _, _, _, _| Ok(None),
            )
            .unwrap_err()
            .to_string();
            if problem == "publication" {
                assert!(error.contains("could not cache completed day"), "{error}");
            } else {
                assert!(error.contains("ADS-B fetch failed"), "{problem}: {error}");
                assert!(error.contains(&releases[0].tag), "{problem}: {error}");
            }
            assert_eq!(std::fs::read(&path).ok(), original, "{problem}");
        }
    }

    #[test]
    fn online_mlat_stream_failure_returns_main_tracks_and_retries_the_upgrade() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                let f = offline_raw_fixture(main, include_jets);
                let want = IngestSpec {
                    keep_unknown: true,
                    ..f.want
                };
                let calls = [AtomicUsize::new(0), AtomicUsize::new(0)];
                let messages = Arc::new(Mutex::new(Vec::new()));
                let log = messages.clone();
                let opts = FetchOptions {
                    progress: Some(Arc::new(move |line| {
                        log.lock().unwrap().push(line.to_owned())
                    })),
                    ..Default::default()
                };
                let run = |truncate_mlat| {
                    fetch_window_with_sources(
                        &want,
                        &f.cache,
                        &opts,
                        |_, _, _, _, _, offline, include_mlat| {
                            assert!(!offline && include_mlat);
                            Ok(crate::adsblol::ReleaseDiscovery {
                                releases: f.releases.to_vec(),
                                prod_error: None,
                                mlat_error: None,
                            })
                        },
                        |rel, spec, context, progress| {
                            let i = usize::from(rel.feed == Feed::Mlatonly);
                            calls[i].fetch_add(1, Ordering::Relaxed);
                            let bytes = &f.archives[i];
                            let end = bytes.len() - if truncate_mlat && i == 1 { 512 } else { 0 };
                            ingest_day_reader(
                                &bytes[..end],
                                rel.feed.label(),
                                spec,
                                progress,
                                context,
                            )
                        },
                        |_, _, _, _, _| panic!("a completed main feed needs no staging lookup"),
                    )
                };
                let main_store = build_day_store(
                    vec![f.parts[0].clone()],
                    &f.spec,
                    vec![f.releases[0].tag.clone()],
                    day_context((2026, 9, 8)),
                );
                let expected = merge_stores(vec![main_store], DAY_JOIN_GAP_S).filtered(
                    &want.bbox,
                    want.t_start,
                    want.t_end,
                );
                let got = run(true)
                    .expect("complete main data must survive a truncated optional archive");
                assert!(!got.legs.is_empty());
                assert_same_legs(&got.legs, &expected.legs);
                assert_eq!(got.meta.sources, [f.releases[0].tag.clone()]);
                let notes = got.meta.stats["notes"].as_array().unwrap();
                assert!(
                    notes
                        .iter()
                        .any(|n| n.as_str().unwrap().contains(NO_MLATONLY))
                );
                assert!(notes.iter().any(|n| {
                    let note = n.as_str().unwrap();
                    note.contains("MLAT-only fetch failed")
                        && note.contains(&f.releases[1].tag)
                        && note.contains("using the completed main-feed catalogue")
                }));
                assert!(
                    messages
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|line| line.contains("MLAT-only fetch failed"))
                );
                let raw_main = crate::raw_cache::path(&f.dir, &f.releases[0], &f.spec);
                let raw_before = std::fs::read(&raw_main).unwrap();
                assert!(!crate::raw_cache::path(&f.dir, &f.releases[1], &f.spec).exists());
                let full_path = f.dir.join(format!(
                    "{}_{}.fdtrk",
                    cache_feedset(&feedset_name(main, true), include_jets),
                    bbox_key(&f.spec.bbox).1
                ));
                assert!(
                    !full_path.exists(),
                    "a partial catalogue cannot claim complete MLAT coverage"
                );

                // The advertised MLAT release keeps an online retry from settling for the
                // partial processed cache; only the unfinished feed is opened again.
                let upgraded = run(false).unwrap();
                assert_eq!(calls.map(|n| n.load(Ordering::Relaxed)), [1, 2]);
                assert_eq!(std::fs::read(raw_main).unwrap(), raw_before);
                let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
                tags.sort();
                let full = build_day_store(
                    f.parts.to_vec(),
                    &f.spec,
                    tags.clone(),
                    day_context((2026, 9, 8)),
                );
                let expected = merge_stores(vec![full], DAY_JOIN_GAP_S).filtered(
                    &want.bbox,
                    want.t_start,
                    want.t_end,
                );
                assert_same_legs(&upgraded.legs, &expected.legs);
                assert_eq!(upgraded.meta.sources, tags);
                assert_eq!(upgraded.legs[0].engine == EngineClass::Jet, include_jets);
                assert!(
                    upgraded.meta.stats["notes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|n| {
                            let note = n.as_str().unwrap();
                            !note.contains(NO_MLATONLY) && !note.contains("MLAT-only fetch failed")
                        })
                );
                assert!(full_path.is_file());
            }
        }
    }

    #[test]
    fn mlat_recovery_does_not_hide_a_missing_main_day_or_failed_publication() {
        use crate::ingest::tests::T0;

        for problem in ["main day", "publication"] {
            let f = offline_raw_fixture(Feed::Prod, false);
            let want = IngestSpec {
                keep_unknown: true,
                t_end: if problem == "main day" {
                    T0 + 86_400.0 + 60.0
                } else {
                    f.want.t_end
                },
                ..f.want
            };
            if problem == "publication" {
                // A directory at the final store path makes atomic publication fail.
                std::fs::create_dir_all(
                    f.dir
                        .join(format!("prod_{}.fdtrk", bbox_key(&f.spec.bbox).1)),
                )
                .unwrap();
            }
            for allow_missing in [false, true] {
                let result = fetch_window_with_sources(
                    &want,
                    &f.cache,
                    &FetchOptions {
                        allow_missing,
                        ..Default::default()
                    },
                    |_, y, m, d, _, offline, _| {
                        assert!(!offline);
                        let mut releases = f.releases.to_vec();
                        for release in &mut releases {
                            release.tag = crate::adsblol::tag_for(y, m, d, release.feed, 0);
                        }
                        Ok(crate::adsblol::ReleaseDiscovery {
                            releases,
                            prod_error: None,
                            mlat_error: None,
                        })
                    },
                    |rel, spec, context, progress| {
                        let i = usize::from(rel.feed == Feed::Mlatonly);
                        let second_day = context.day_start > T0;
                        let fail = (second_day && i == 0) || (!second_day && i == 1);
                        let bytes = &f.archives[i];
                        let end = bytes.len() - if fail { 512 } else { 0 };
                        ingest_day_reader(&bytes[..end], rel.feed.label(), spec, progress, context)
                    },
                    |_, _, _, _, _| Ok(None),
                );
                if problem == "publication" {
                    let error = result.unwrap_err().to_string();
                    assert!(error.contains("could not cache completed day"), "{error}");
                } else if allow_missing {
                    // Preserve the existing explicit partial-day policy, with the main
                    // failure still reported. Default callers must never take this path.
                    let got = result.unwrap();
                    assert!(
                        got.meta.stats["notes"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|n| { n.as_str().unwrap().contains("2026-09-09 prod") })
                    );
                } else {
                    let error = result.unwrap_err().to_string();
                    assert!(error.contains("2026-09-09 prod"), "{error}");
                }
                let day_two = day_dir(&f.cache, (2026, 9, 9));
                assert!(
                    !day_two
                        .join(format!("prod_{}.fdtrk", bbox_key(&f.spec.bbox).1))
                        .exists()
                );
                assert!(
                    !day_two
                        .join(format!("prod+mlatonly_{}.fdtrk", bbox_key(&f.spec.bbox).1))
                        .exists()
                );
            }
        }
    }

    #[test]
    fn offline_rebuilds_joint_raw_feeds_and_reuses_the_result() {
        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                let f = offline_raw_fixture(main, include_jets);
                f.checkpoint(0);
                f.checkpoint(1);
                let opts = FetchOptions {
                    offline: true,
                    ..Default::default()
                };
                let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
                tags.sort();
                let fresh = build_day_store(
                    f.parts.to_vec(),
                    &f.spec,
                    tags.clone(),
                    day_context((2026, 9, 8)),
                );
                let expected = merge_stores(vec![fresh.clone()], DAY_JOIN_GAP_S).filtered(
                    &f.want.bbox,
                    f.want.t_start,
                    f.want.t_end,
                );
                let got = fetch_window(&f.want, &f.cache, &opts).unwrap();
                assert_eq!(got.meta.stats["cache_hits"], 0);
                assert_eq!(got.meta.sources, tags);
                // offline raw recovery must retain joint type and altitude reconciliation.
                assert_same_legs(&got.legs, &expected.legs);
                assert!(!got.legs.is_empty());
                assert!(
                    got.legs
                        .iter()
                        .all(|leg| leg.engine != EngineClass::Unknown)
                );
                assert!(
                    got.legs
                        .iter()
                        .flat_map(|leg| &leg.points)
                        .any(|point| point.alt_src == alt_src::BARO_CORRECTED)
                );
                assert_eq!(
                    got.legs.iter().any(|leg| leg.engine == EngineClass::Jet),
                    include_jets
                );
                let fs = cache_feedset(&feedset_name(main, true), include_jets);
                let path = f
                    .dir
                    .join(format!("{fs}_{}.fdtrk", bbox_key(&f.spec.bbox).1));
                let saved = TrackStore::load(&path).unwrap();
                assert_eq!(saved.meta.stats, fresh.meta.stats);
                assert_same_legs(&saved.legs, &fresh.legs);
                let cached = fetch_window(&f.want, &f.cache, &opts).unwrap();
                assert_eq!(cached.meta.stats["cache_hits"], 1);
                assert_same_legs(&cached.legs, &got.legs);
            }
        }
    }

    #[test]
    fn completed_raw_feeds_recover_missing_release_metadata_without_archive_io() {
        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                for listing in [
                    "absent",
                    "empty",
                    "corrupt",
                    "invalid assets",
                    "wrong day",
                    "mlat only",
                    "main only",
                ] {
                    for offline in [false, true] {
                        let f = offline_raw_fixture(main, include_jets);
                        f.checkpoint(0);
                        f.checkpoint(1);
                        let listing_path = f.dir.join("releases.json");
                        match listing {
                            "absent" => {
                                std::fs::rename(&listing_path, f.dir.join("release-backup.json"))
                                    .unwrap();
                            }
                            "empty" => std::fs::write(&listing_path, b"[]").unwrap(),
                            "corrupt" => {
                                std::fs::write(&listing_path, b"interrupted JSON").unwrap();
                            }
                            "invalid assets" | "wrong day" => {
                                let mut listed = f.releases.clone();
                                if listing == "invalid assets" {
                                    listed[0].parts[0].size = 0;
                                } else {
                                    for release in &mut listed {
                                        release.tag =
                                            crate::adsblol::tag_for(2026, 9, 9, release.feed, 0);
                                        release.parts[0].name = format!("{}.tar", release.tag);
                                        release.parts[0].url =
                                            format!("https://example.invalid/{}.tar", release.tag);
                                    }
                                }
                                std::fs::write(&listing_path, serde_json::to_vec(&listed).unwrap())
                                    .unwrap();
                            }
                            "mlat only" => std::fs::write(
                                &listing_path,
                                serde_json::to_vec(&f.releases[1..]).unwrap(),
                            )
                            .unwrap(),
                            "main only" => std::fs::write(
                                &listing_path,
                                serde_json::to_vec(&f.releases[..1]).unwrap(),
                            )
                            .unwrap(),
                            _ => unreachable!(),
                        }
                        let listing_before = std::fs::read(&listing_path).ok();
                        let raw_paths = f
                            .releases
                            .each_ref()
                            .map(|r| crate::raw_cache::path(&f.dir, r, &f.spec));
                        let raw_before = raw_paths.each_ref().map(|p| std::fs::read(p).unwrap());
                        let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
                        tags.sort();
                        let fresh = build_day_store(
                            f.parts.to_vec(),
                            &f.spec,
                            tags,
                            day_context((2026, 9, 8)),
                        );
                        let expected = merge_stores(vec![fresh], DAY_JOIN_GAP_S).filtered(
                            &f.want.bbox,
                            f.want.t_start,
                            f.want.t_end,
                        );
                        // The CLI's availability preflight must not clip a recent day
                        // before fetch gets a chance to rebuild its completed raw feeds.
                        assert_eq!(
                            published_until(
                                f.want.t_start,
                                f.want.t_end,
                                &f.cache,
                                true,
                                crate::ingest::tests::T0 + 90_000.0,
                            )
                            .unwrap(),
                            (f.want.t_end, Vec::new()),
                            "{main:?}/{include_jets}/{listing}/{offline}"
                        );
                        let opts = FetchOptions {
                            offline,
                            ..Default::default()
                        };
                        let got = fetch_window_with_sources(
                            &f.want,
                            &f.cache,
                            &opts,
                            |net, y, m, d, dir, local, include_mlat| {
                                if local {
                                    assert!(net.is_none());
                                    find_day_releases_for_fetch_cached(
                                        None,
                                        y,
                                        m,
                                        d,
                                        dir,
                                        true,
                                        include_mlat,
                                    )
                                } else {
                                    Err(DataError("synthetic release lookup outage".into()))
                                }
                            },
                            |_, _, _, _| panic!("completed raw recovery must not open an archive"),
                            |_, _, _, _, _| panic!("completed raw recovery cannot look up staging"),
                        )
                        .unwrap();
                        assert!(!got.legs.is_empty());
                        assert_same_legs(&got.legs, &expected.legs);
                        assert_eq!(got.meta.sources, expected.meta.sources);
                        assert_eq!(got.meta.stats["cache_hits"], 0);
                        assert!(
                            got.meta.stats["notes"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|note| {
                                    note.as_str().unwrap().contains("release metadata recovered")
                                })
                        );
                        assert_eq!(std::fs::read(&listing_path).ok(), listing_before);
                        for (path, before) in raw_paths.iter().zip(raw_before) {
                            assert_eq!(std::fs::read(path).unwrap(), before);
                        }
                        let reused = fetch_window_with_sources(
                            &f.want,
                            &f.cache,
                            &FetchOptions {
                                offline: true,
                                ..opts
                            },
                            |_, _, _, _, _, _, _| panic!("complete processed cache keeps priority"),
                            |_, _, _, _| panic!("processed cache must not open an archive"),
                            |_, _, _, _, _| panic!("processed cache cannot look up staging"),
                        )
                        .unwrap();
                        assert_eq!(reused.meta.stats["cache_hits"], 1);
                        assert_same_legs(&reused.legs, &got.legs);
                    }
                }
            }
        }
    }

    #[test]
    fn completed_raw_pair_upgrades_a_processed_main_only_fallback() {
        use crate::raw_cache::tests::rebuild_fixture;

        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                for offline in [false, true] {
                    let f = rebuild_fixture(main, include_jets);
                    f.checkpoint(0);
                    f.checkpoint(1);
                    let before = std::fs::read(&f.partial_path).unwrap();
                    let original = TrackStore::load(&f.partial_path).unwrap();
                    assert_eq!(original.legs.len(), 1);
                    assert!(original.legs.iter().all(|l| l.icao != "d4e5f6"));
                    let raw_paths: Vec<_> = f
                        .releases
                        .iter()
                        .map(|r| crate::raw_cache::path(&f.dir, r, &f.spec))
                        .collect();
                    let raw_before: Vec<_> = raw_paths
                        .iter()
                        .map(|p| std::fs::read(p).unwrap())
                        .collect();
                    let opts = FetchOptions {
                        offline,
                        ..Default::default()
                    };
                    let mut remote_lookups = 0;
                    let mut local_lookups = 0;
                    let got = fetch_window_with_sources(
                        &f.want,
                        &f.cache,
                        &opts,
                        |net, y, m, d, dir, local, include_mlat| {
                            if local {
                                assert!(net.is_none());
                                local_lookups += 1;
                                find_day_releases_for_fetch_cached(
                                    None,
                                    y,
                                    m,
                                    d,
                                    dir,
                                    true,
                                    include_mlat,
                                )
                            } else {
                                remote_lookups += 1;
                                Err(DataError("synthetic release lookup outage".into()))
                            }
                        },
                        |_, _, _, _| panic!("completed raw feeds must not reopen an archive"),
                        |_, _, _, _, _| panic!("completed raw feeds cannot look up staging"),
                    )
                    .unwrap();
                    assert_eq!(remote_lookups, usize::from(!offline));
                    assert_eq!(local_lookups, 1);
                    assert_eq!(got.meta.stats["cache_hits"], 0);
                    let expected = merge_stores(vec![f.complete()], DAY_JOIN_GAP_S).filtered(
                        &f.want.bbox,
                        f.want.t_start,
                        f.want.t_end,
                    );
                    assert_same_legs(&got.legs, &expected.legs);
                    assert_eq!(
                        got.legs.len(),
                        2,
                        "the MLAT-only flight must become available"
                    );
                    assert!(got.legs.iter().any(|l| l.icao == "d4e5f6"));
                    assert!(
                        got.meta.stats["notes"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .all(|n| !n.as_str().unwrap().contains(NO_MLATONLY))
                    );
                    assert_eq!(std::fs::read(&f.partial_path).unwrap(), before);
                    for (path, bytes) in raw_paths.iter().zip(raw_before) {
                        assert_eq!(std::fs::read(path).unwrap(), bytes);
                    }
                    // The complete publication is now the first eligible processed
                    // choice. Neither local discovery nor archive I/O is needed again.
                    let reused = fetch_window_with_sources(
                        &f.want,
                        &f.cache,
                        &FetchOptions {
                            offline: true,
                            ..opts
                        },
                        |_, _, _, _, _, _, _| panic!("complete processed cache must keep priority"),
                        |_, _, _, _| panic!("processed cache must not reopen an archive"),
                        |_, _, _, _, _| panic!("processed cache cannot look up staging"),
                    )
                    .unwrap();
                    assert_eq!(reused.meta.stats["cache_hits"], 1);
                    assert_same_legs(&reused.legs, &got.legs);
                }
            }
        }
    }

    #[test]
    fn raw_upgrades_keep_selected_feeds_and_recover_missing_metadata() {
        use crate::raw_cache::tests::rebuild_fixture;

        for problem in [
            "missing MLAT",
            "corrupt MLAT",
            "metadata",
            "other main",
            "main only",
        ] {
            let f = rebuild_fixture(Feed::Prod, false);
            f.checkpoint(0);
            if problem != "missing MLAT" {
                f.checkpoint(1);
            }
            match problem {
                "corrupt MLAT" => {
                    let raw = crate::raw_cache::path(&f.dir, &f.releases[1], &f.spec);
                    std::fs::copy(&raw, f.dir.join("mlat-complete.backup")).unwrap();
                    std::fs::write(raw, b"interrupted checkpoint").unwrap();
                }
                "metadata" => {
                    let listing = f.dir.join("releases.json");
                    std::fs::copy(&listing, f.dir.join("releases-complete.backup")).unwrap();
                    std::fs::write(listing, b"invalid JSON").unwrap();
                }
                "other main" => {
                    let mut staging = f.releases[0].clone();
                    staging.feed = Feed::Staging;
                    staging.tag = crate::adsblol::tag_for(2026, 9, 8, Feed::Staging, 0);
                    staging.parts[0].name = format!("{}.tar", staging.tag);
                    staging.parts[0].url = format!("https://example.invalid/{}.tar", staging.tag);
                    let mut part = f.parts[0].clone();
                    for aircraft in &mut part.0 {
                        aircraft.feed = "staging".into();
                    }
                    crate::raw_cache::save(&f.dir, &staging, &f.spec, f.context, &part).unwrap();
                    std::fs::write(
                        f.dir.join("releases.json"),
                        serde_json::to_vec(&[staging, f.releases[1].clone()]).unwrap(),
                    )
                    .unwrap();
                }
                _ => {}
            }
            let before = std::fs::read(&f.partial_path).unwrap();
            let got = fetch_window_with_sources(
                &f.want,
                &f.cache,
                &FetchOptions {
                    offline: true,
                    include_mlat: problem != "main only",
                    ..Default::default()
                },
                |net, y, m, d, dir, local, include_mlat| {
                    assert!(local && net.is_none());
                    find_day_releases_for_fetch_cached(None, y, m, d, dir, true, include_mlat)
                },
                |_, _, _, _| panic!("a usable offline cache cannot require an archive"),
                |_, _, _, _, _| panic!("offline recovery cannot look up staging"),
            )
            .unwrap();
            let recovered = problem == "metadata";
            let source = if recovered {
                f.complete()
            } else {
                TrackStore::load(&f.partial_path).unwrap()
            };
            let expected = merge_stores(vec![source], DAY_JOIN_GAP_S).filtered(
                &f.want.bbox,
                f.want.t_start,
                f.want.t_end,
            );
            assert_eq!(
                got.meta.stats["cache_hits"],
                if recovered { 0 } else { 1 },
                "{problem}"
            );
            assert_same_legs(&got.legs, &expected.legs);
            assert_eq!(got.legs.len(), if recovered { 2 } else { 1 });
            assert_eq!(std::fs::read(&f.partial_path).unwrap(), before);
        }
    }

    #[test]
    fn raw_upgrade_publication_failure_does_not_silently_return_partial_coverage() {
        let f = crate::raw_cache::tests::rebuild_fixture(Feed::Prod, false);
        f.checkpoint(0);
        f.checkpoint(1);
        let before = std::fs::read(&f.partial_path).unwrap();
        std::fs::create_dir_all(
            f.dir
                .join(format!("prod+mlatonly_{}.fdtrk", bbox_key(&f.spec.bbox).1)),
        )
        .unwrap();
        for allow_missing in [false, true] {
            let error = fetch_window(
                &f.want,
                &f.cache,
                &FetchOptions {
                    offline: true,
                    allow_missing,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert!(error.to_string().contains("could not cache completed day"));
            assert_eq!(std::fs::read(&f.partial_path).unwrap(), before);
        }
    }

    #[test]
    fn narrower_retry_rebuilds_covering_raw_feeds_without_opening_archives() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                let f = offline_raw_fixture(main, include_jets);
                f.checkpoint(0);
                f.checkpoint(1);
                let want = IngestSpec {
                    bbox: BBox::new(40.4, -73.8, 40.6, -73.4),
                    geoid_n_m: -30.0,
                    ..f.want
                };
                let original: Vec<_> = f
                    .releases
                    .iter()
                    .map(|release| {
                        let path = crate::raw_cache::path(&f.dir, release, &f.spec);
                        let bytes = std::fs::read(&path).unwrap();
                        (path, bytes)
                    })
                    .collect();
                let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
                tags.sort();
                // A completed larger day store already supports this query. Raw
                // recovery must preserve the same joint type/altitude evidence and
                // filtering boundaries when only its final publication was lost.
                let mut full = build_day_store(
                    f.parts.to_vec(),
                    &f.spec,
                    tags.clone(),
                    day_context((2026, 9, 8)),
                );
                adjust_geoid(&mut full, want.geoid_n_m);
                let expected = merge_stores(vec![full], DAY_JOIN_GAP_S).filtered(
                    &want.bbox,
                    want.t_start,
                    want.t_end,
                );
                assert!(!expected.legs.is_empty());
                let archive_opens = AtomicUsize::new(0);
                let narrow_day = IngestSpec {
                    bbox: bbox_key(&want.bbox).0,
                    geoid_n_m: want.geoid_n_m,
                    ..f.spec
                };
                // The online ingest path must also reuse the completed larger feed.
                for (i, release) in f.releases.iter().enumerate() {
                    let part = ingest_cached_release(
                        &f.dir,
                        release,
                        &narrow_day,
                        day_context((2026, 9, 8)),
                        &FetchOptions::default(),
                        || {
                            archive_opens.fetch_add(1, Ordering::Relaxed);
                            Err(DataError("covering raw retry opened an archive".into()))
                        },
                    )
                    .unwrap();
                    assert_eq!(part.0.len(), f.parts[i].0.len());
                }
                let got = fetch_window_with_sources(
                    &want,
                    &f.cache,
                    &FetchOptions {
                        offline: true,
                        ..Default::default()
                    },
                    |net, y, m, d, dir, offline, include_mlat| {
                        assert!(offline && net.is_none());
                        find_day_releases_for_fetch_cached(None, y, m, d, dir, true, include_mlat)
                    },
                    |_, _, _, _| {
                        archive_opens.fetch_add(1, Ordering::Relaxed);
                        Err(DataError("covering raw retry opened an archive".into()))
                    },
                    |_, _, _, _, _| panic!("offline recovery cannot look up staging"),
                )
                .unwrap();
                assert_eq!(archive_opens.load(Ordering::Relaxed), 0);
                assert_eq!(got.meta.stats["cache_hits"], 0);
                assert_eq!(got.meta.sources, tags);
                assert_same_legs(&got.legs, &expected.legs);
                assert!(
                    got.legs
                        .iter()
                        .all(|leg| leg.engine != EngineClass::Unknown)
                );
                assert_eq!(
                    got.legs.iter().any(|leg| leg.engine == EngineClass::Jet),
                    include_jets
                );
                let path = f.dir.join(format!(
                    "{}_{}.fdtrk",
                    cache_feedset(&feedset_name(main, true), include_jets),
                    bbox_key(&want.bbox).1,
                ));
                let saved = TrackStore::load(&path).unwrap();
                assert_eq!(saved.meta.bbox, bbox_key(&want.bbox).0);
                assert_eq!(saved.meta.geoid_n_m, want.geoid_n_m);
                for (path, bytes) in original {
                    assert_eq!(std::fs::read(path).unwrap(), bytes);
                }
                let cached = fetch_window(
                    &want,
                    &f.cache,
                    &FetchOptions {
                        offline: true,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert_eq!(cached.meta.stats["cache_hits"], 1);
                assert_same_legs(&cached.legs, &got.legs);
            }
        }
    }

    #[test]
    fn offline_raw_recovery_references_geoid_before_joint_altitude_correction() {
        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                // Exact binary metre shifts keep the existing bit-for-bit comparison
                // meaningful even though raw GNSS heights have already become f32.
                for old_geoid in [-30.0, -34.0] {
                    let f = offline_raw_fixture(main, include_jets);
                    let context = day_context((2026, 9, 8));
                    let previous = IngestSpec {
                        geoid_n_m: old_geoid,
                        ..f.spec
                    };
                    for i in 0..f.releases.len() {
                        // Actually ingest the archive at the old reference: changing
                        // checkpoint metadata alone would encode the wrong heights.
                        let part = ingest_day_reader(
                            f.archives[i].as_slice(),
                            f.releases[i].feed.label(),
                            &previous,
                            &|_| {},
                            context,
                        )
                        .unwrap();
                        crate::raw_cache::save(&f.dir, &f.releases[i], &previous, context, &part)
                            .unwrap();
                    }
                    let raw_bytes: [Vec<u8>; 2] = std::array::from_fn(|i| {
                        std::fs::read(crate::raw_cache::path(&f.dir, &f.releases[i], &previous))
                            .unwrap()
                    });
                    let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
                    tags.sort();
                    // The fixture's original parts were freshly ingested at target N.
                    let fresh = build_day_store(f.parts.to_vec(), &f.spec, tags.clone(), context);
                    let expected = merge_stores(vec![fresh.clone()], DAY_JOIN_GAP_S).filtered(
                        &f.want.bbox,
                        f.want.t_start,
                        f.want.t_end,
                    );
                    let opts = FetchOptions {
                        offline: true,
                        ..Default::default()
                    };
                    let got = fetch_window(&f.want, &f.cache, &opts).unwrap();
                    assert_eq!(got.meta.stats["cache_hits"], 0);
                    assert_eq!(got.meta.geoid_n_m, f.want.geoid_n_m);
                    assert_eq!(got.meta.sources, tags);
                    assert_same_legs(&got.legs, &expected.legs);
                    assert!(!got.legs.is_empty());
                    assert!(
                        got.legs
                            .iter()
                            .all(|leg| leg.engine != EngineClass::Unknown)
                    );
                    assert!(
                        got.legs
                            .iter()
                            .flat_map(|leg| &leg.points)
                            .any(|point| point.alt_src == alt_src::BARO_CORRECTED)
                    );
                    assert_eq!(
                        got.legs.iter().any(|leg| leg.engine == EngineClass::Jet),
                        include_jets
                    );
                    let fs = cache_feedset(&feedset_name(main, true), include_jets);
                    let saved = TrackStore::load(
                        &f.dir
                            .join(format!("{fs}_{}.fdtrk", bbox_key(&f.spec.bbox).1)),
                    )
                    .unwrap();
                    assert_eq!(saved.meta.geoid_n_m, f.spec.geoid_n_m);
                    assert_eq!(saved.meta.stats, fresh.meta.stats);
                    assert_same_legs(&saved.legs, &fresh.legs);
                    for (i, bytes) in raw_bytes.iter().enumerate() {
                        assert_eq!(
                            &std::fs::read(crate::raw_cache::path(
                                &f.dir,
                                &f.releases[i],
                                &previous,
                            ))
                            .unwrap(),
                            bytes
                        );
                    }
                    let cached = fetch_window(&f.want, &f.cache, &opts).unwrap();
                    assert_eq!(cached.meta.stats["cache_hits"], 1);
                    assert_same_legs(&cached.legs, &got.legs);
                }
            }
        }
    }

    #[test]
    fn offline_ordinary_search_rebuilds_jet_raw_feeds_like_fresh_ingestion() {
        use crate::ingest::tests::{gz, pc12_json, tar_of};
        use std::io::Read;

        for main in [Feed::Prod, Feed::Staging] {
            let mut f = offline_raw_fixture(main, false);
            let context = day_context((2026, 9, 8));
            let expanded = IngestSpec {
                include_jets: true,
                geoid_n_m: -30.0,
                ..f.spec
            };
            let mut jet: serde_json::Value = serde_json::from_str(&pc12_json()).unwrap();
            jet["icao"] = serde_json::json!("000001");
            jet["r"] = serde_json::json!("");
            jet["t"] = serde_json::json!("B738");
            for row in jet["trace"].as_array_mut().unwrap() {
                row[10] = serde_json::json!(7000);
            }
            let mut baro: serde_json::Value = serde_json::from_str(&pc12_json()).unwrap();
            baro["icao"] = serde_json::json!("000002");
            baro["r"] = serde_json::json!("");
            baro["t"] = serde_json::json!("C172");
            for row in baro["trace"].as_array_mut().unwrap() {
                row[10] = serde_json::Value::Null;
            }
            for i in 0..f.archives.len() {
                // Keep the fixture's main/MLAT type and altitude handoff, adding a
                // baro-only aircraft whose correction would be biased by these jets.
                let mut original = Vec::new();
                {
                    let mut archive = tar::Archive::new(f.archives[i].as_slice());
                    archive
                        .entries()
                        .unwrap()
                        .next()
                        .unwrap()
                        .unwrap()
                        .read_to_end(&mut original)
                        .unwrap();
                }
                let mut members = vec![
                    ("trace_full_a1b2c3.json", original),
                    ("trace_full_000001.json", gz(&jet.to_string())),
                ];
                if i == 0 {
                    members.push(("trace_full_000002.json", gz(&baro.to_string())));
                }
                f.archives[i] = tar_of(&members);
                f.releases[i] = checkpoint_release(f.releases[i].feed, &f.archives[i]);
            }
            std::fs::write(
                f.dir.join("releases.json"),
                serde_json::to_vec(&f.releases).unwrap(),
            )
            .unwrap();
            let ingest = |spec: &IngestSpec| -> [Part; 2] {
                std::array::from_fn(|i| {
                    ingest_day_reader(
                        f.archives[i].as_slice(),
                        f.releases[i].feed.label(),
                        spec,
                        &|_| {},
                        context,
                    )
                    .unwrap()
                })
            };
            let expanded_parts = ingest(&expanded);
            let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
            tags.sort();
            let expanded_store = build_day_store(
                expanded_parts.to_vec(),
                &expanded,
                tags.clone(),
                context,
            );
            let expanded_path = f.dir.join(format!(
                "{}+jets_{}.fdtrk",
                feedset_name(main, true),
                bbox_key(&f.spec.bbox).1
            ));
            expanded_store.save(&expanded_path).unwrap();
            let expanded_bytes = std::fs::read(&expanded_path).unwrap();
            let opts = FetchOptions {
                offline: true,
                ..Default::default()
            };
            // A processed expanded store has already calibrated heights with jets;
            // only the completed raw feeds can reproduce ordinary ingest semantics.
            assert!(fetch_window(&f.want, &f.cache, &opts).is_err());
            for (i, part) in expanded_parts.iter().enumerate() {
                crate::raw_cache::save(&f.dir, &f.releases[i], &expanded, context, part)
                    .unwrap();
            }
            let raw_bytes: [Vec<u8>; 2] = std::array::from_fn(|i| {
                std::fs::read(crate::raw_cache::path(&f.dir, &f.releases[i], &expanded))
                    .unwrap()
            });
            let fresh = build_day_store(ingest(&f.spec).to_vec(), &f.spec, tags.clone(), context);
            let expected = merge_stores(vec![fresh.clone()], DAY_JOIN_GAP_S).filtered(
                &f.want.bbox,
                f.want.t_start,
                f.want.t_end,
            );
            let got = fetch_window(&f.want, &f.cache, &opts).unwrap();
            assert_eq!(got.meta.stats["cache_hits"], 0);
            assert_eq!(got.meta.stats["include_jets"], false);
            assert_eq!(got.meta.sources, tags);
            assert_same_legs(&got.legs, &expected.legs);
            assert!(got.legs.iter().all(|leg| leg.engine.tonal()));
            assert!(got.legs.iter().any(|leg| leg.typ == "PC12"));
            assert!(got.legs.iter().any(|leg| {
                leg.typ == "C172"
                    && leg.points.iter().all(|p| p.alt_src == alt_src::BARO_CORRECTED)
            }));
            let saved = TrackStore::load(&f.dir.join(format!(
                "{}_{}.fdtrk",
                feedset_name(main, true),
                bbox_key(&f.spec.bbox).1
            )))
            .unwrap();
            assert_eq!(saved.meta.stats, fresh.meta.stats);
            assert_same_legs(&saved.legs, &fresh.legs);
            assert_eq!(std::fs::read(&expanded_path).unwrap(), expanded_bytes);
            for (i, bytes) in raw_bytes.iter().enumerate() {
                assert_eq!(
                    &std::fs::read(crate::raw_cache::path(
                        &f.dir,
                        &f.releases[i],
                        &expanded,
                    ))
                    .unwrap(),
                    bytes
                );
            }
            let cached = fetch_window(&f.want, &f.cache, &opts).unwrap();
            assert_eq!(cached.meta.stats["cache_hits"], 1);
            assert_same_legs(&cached.legs, &got.legs);
        }
    }

    #[test]
    fn offline_raw_main_only_retains_partial_warnings_and_mlat_option() {
        for main in [Feed::Prod, Feed::Staging] {
            for include_mlat in [false, true] {
                let f = offline_raw_fixture(main, false);
                f.checkpoint(0);
                // A disabled MLAT feed is ignored even when its checkpoint is available.
                if !include_mlat {
                    f.checkpoint(1);
                }
                let want = IngestSpec {
                    keep_unknown: true,
                    ..f.want
                };
                let opts = FetchOptions {
                    offline: true,
                    include_mlat,
                    ..Default::default()
                };
                let got = fetch_window(&want, &f.cache, &opts).unwrap();
                assert_eq!(got.meta.sources, [f.releases[0].tag.clone()]);
                assert!(!got.legs.is_empty());
                let notes = got.meta.stats["notes"].as_array().unwrap();
                assert_eq!(
                    notes
                        .iter()
                        .any(|n| n.as_str().unwrap().contains(NO_MLATONLY)),
                    include_mlat
                );
                assert_eq!(
                    notes
                        .iter()
                        .any(|n| n.as_str().unwrap().contains("using staging")),
                    main == Feed::Staging
                );
                assert!(
                    got.legs
                        .iter()
                        .flat_map(|leg| &leg.points)
                        .any(|point| point.alt_src == alt_src::BARO_RAW)
                );
            }
        }
    }

    #[test]
    fn main_only_release_metadata_recovers_offline_availability_and_raw_tracks() {
        use crate::ingest::tests::T0;
        for main in [Feed::Prod, Feed::Staging] {
            for include_mlat in [false, true] {
                for existing_optional_listing in [false, true] {
                    let f = offline_raw_fixture_with_listing(main, false, true);
                    f.checkpoint(0);
                    let full_path = f.dir.join("releases.json");
                    if existing_optional_listing {
                        std::fs::write(&full_path, serde_json::to_vec(&f.releases[1..]).unwrap())
                            .unwrap();
                    }
                    let full_before = std::fs::read(&full_path).ok();
                    let want = IngestSpec {
                        keep_unknown: true,
                        ..f.want
                    };
                    assert_eq!(
                        published_until(want.t_start, want.t_end, &f.cache, true, T0 + 90_000.0,)
                            .unwrap(),
                        (want.t_end, vec![])
                    );
                    let opts = FetchOptions {
                        offline: true,
                        include_mlat,
                        ..Default::default()
                    };
                    let got = fetch_window(&want, &f.cache, &opts).unwrap();
                    assert!(!got.legs.is_empty());
                    assert_eq!(got.meta.sources, [f.releases[0].tag.clone()]);
                    assert_eq!(got.meta.stats["cache_hits"], 0);
                    assert_eq!(
                        got.meta.stats["notes"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|note| { note.as_str().unwrap().contains(NO_MLATONLY) }),
                        include_mlat
                    );
                    assert_eq!(std::fs::read(&full_path).ok(), full_before);
                    let cached = fetch_window(&want, &f.cache, &opts).unwrap();
                    assert_eq!(cached.meta.stats["cache_hits"], 1);
                    assert_same_legs(&cached.legs, &got.legs);
                }
            }
        }
    }

    #[test]
    fn optional_discovery_outage_reuses_main_cache_and_survives_in_final_notes() {
        for main in [Feed::Prod, Feed::Staging] {
            let f = offline_raw_fixture_with_listing(main, false, true);
            let store = build_day_store(
                vec![f.parts[0].clone()],
                &f.spec,
                vec![f.releases[0].tag.clone()],
                day_context((2026, 9, 8)),
            );
            let fs = feedset_name(main, false);
            store
                .save(
                    &f.dir
                        .join(format!("{fs}_{}.fdtrk", bbox_key(&f.spec.bbox).1)),
                )
                .unwrap();
            let messages = Arc::new(Mutex::new(Vec::new()));
            let log = messages.clone();
            let opts = FetchOptions {
                progress: Some(Arc::new(move |line| {
                    log.lock().unwrap().push(line.to_owned())
                })),
                ..Default::default()
            };
            let want = IngestSpec {
                keep_unknown: true,
                ..f.want
            };
            let mut calls = 0;
            let got = fetch_window_with_discovery(
                &want,
                &f.cache,
                &opts,
                |_, _, _, _, _, offline, include_mlat| {
                    calls += 1;
                    assert!(!offline && include_mlat);
                    Ok(crate::adsblol::ReleaseDiscovery {
                        releases: vec![f.releases[0].clone()],
                        prod_error: None,
                        mlat_error: Some(DataError("synthetic optional lookup outage".into())),
                    })
                },
                |_, _, _, _, _| panic!("a usable main cache cannot look up staging"),
            )
            .unwrap();
            assert_eq!(calls, 1);
            assert!(!got.legs.is_empty());
            assert_eq!(got.meta.stats["cache_hits"], 1);
            assert_eq!(got.meta.sources, [f.releases[0].tag.clone()]);
            assert!(
                got.meta.stats["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|note| {
                        note.as_str()
                            .unwrap()
                            .contains("synthetic optional lookup outage")
                    })
            );
            assert!(
                messages
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| { line.contains("synthetic optional lookup outage") })
            );
        }
    }

    #[test]
    fn optional_discovery_outage_rebuilds_completed_mlat_feeds() {
        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                let f = offline_raw_fixture_with_listing(main, include_jets, true);
                let context = day_context((2026, 9, 8));
                let main_store = build_day_store(
                    vec![f.parts[0].clone()],
                    &f.spec,
                    vec![f.releases[0].tag.clone()],
                    context,
                );
                let key = bbox_key(&f.spec.bbox).1;
                let main_path = f.dir.join(format!(
                    "{}_{key}.fdtrk",
                    cache_feedset(&feedset_name(main, false), include_jets)
                ));
                main_store.save(&main_path).unwrap();
                f.checkpoint(0);
                f.checkpoint(1);
                let paths = [
                    main_path,
                    f.dir.join("releases-main.json"),
                    crate::raw_cache::path(&f.dir, &f.releases[0], &f.spec),
                    crate::raw_cache::path(&f.dir, &f.releases[1], &f.spec),
                ];
                let original = paths.each_ref().map(|p| std::fs::read(p).unwrap());
                let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
                tags.sort();
                let fresh = build_day_store(f.parts.to_vec(), &f.spec, tags.clone(), context);
                let expected = merge_stores(vec![fresh.clone()], DAY_JOIN_GAP_S).filtered(
                    &f.want.bbox,
                    f.want.t_start,
                    f.want.t_end,
                );
                let mut calls = 0;
                let mut run = |outage: bool| {
                    fetch_window_with_sources(
                        &f.want,
                        &f.cache,
                        &FetchOptions::default(),
                        |net, y, m, d, _, offline, include_mlat| {
                            calls += 1;
                            assert!(net.is_some() && !offline && include_mlat);
                            assert_eq!((y, m, d), (2026, 9, 8));
                            Ok(crate::adsblol::ReleaseDiscovery {
                                releases: vec![f.releases[0].clone()],
                                prod_error: None,
                                mlat_error: outage.then(|| {
                                    DataError("synthetic optional lookup outage".into())
                                }),
                            })
                        },
                        |_, _, _, _| panic!("completed local feeds must avoid all downloads"),
                        |_, _, _, _, _| panic!("the successful main lookup stays authoritative"),
                    )
                    .unwrap()
                };
                // A successful lookup reporting no MLAT keeps the existing cache
                // policy. Only an unavailable lookup opens this local recovery.
                let ordinary = run(false);
                assert_eq!(ordinary.meta.stats["cache_hits"], 1);
                assert_eq!(ordinary.meta.sources, [f.releases[0].tag.clone()]);
                assert!(ordinary.legs.is_empty(), "the main feed's type is unknown");
                let got = run(true);
                assert_eq!(calls, 2, "no extra metadata lookup is needed");
                assert!(!got.legs.is_empty(), "MLAT identifies the usable aircraft");
                assert_same_legs(&got.legs, &expected.legs);
                assert_eq!(got.meta.sources, tags);
                assert_eq!(got.meta.stats["cache_hits"], 0);
                let notes = got.meta.stats["notes"].as_array().unwrap();
                assert!(notes.iter().any(|n| {
                    n.as_str().unwrap().contains("synthetic optional lookup outage")
                }));
                assert!(
                    !notes
                        .iter()
                        .any(|n| n.as_str().unwrap().contains(NO_MLATONLY))
                );
                let saved = TrackStore::load(&f.dir.join(format!(
                    "{}_{key}.fdtrk",
                    cache_feedset(&feedset_name(main, true), include_jets)
                )))
                .unwrap();
                assert_same_legs(&saved.legs, &fresh.legs);
                assert_eq!(saved.meta.stats, fresh.meta.stats);
                for (path, before) in paths.iter().zip(original) {
                    assert_eq!(std::fs::read(path).unwrap(), before);
                }
                let reused = fetch_window(
                    &f.want,
                    &f.cache,
                    &FetchOptions {
                        offline: true,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert_same_legs(&reused.legs, &got.legs);
                assert_eq!(reused.meta.stats["cache_hits"], 1);
            }
        }
    }

    #[test]
    fn optional_discovery_outage_joins_cached_mlat_to_a_fresh_main_feed() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for (main, prod_unavailable) in [
            (Feed::Prod, false),
            (Feed::Staging, false),
            (Feed::Staging, true),
        ] {
            for include_jets in [false, true] {
                let f = offline_raw_fixture_with_listing(main, include_jets, true);
                let context = day_context((2026, 9, 8));
                f.checkpoint(1);
                let raw_mlat = crate::raw_cache::path(&f.dir, &f.releases[1], &f.spec);
                let original_mlat = std::fs::read(&raw_mlat).unwrap();
                assert!(!crate::raw_cache::path(&f.dir, &f.releases[0], &f.spec).exists());
                let downloads = AtomicUsize::new(0);
                let mut lookups = 0;
                let got = fetch_window_with_sources(
                    &f.want,
                    &f.cache,
                    &FetchOptions::default(),
                    |net, y, m, d, dir, offline, include_mlat| {
                        lookups += 1;
                        assert!(include_mlat);
                        assert_eq!((y, m, d), (2026, 9, 8));
                        if offline {
                            assert!(prod_unavailable && net.is_none());
                            return find_day_releases_for_fetch_cached(
                                None,
                                y,
                                m,
                                d,
                                dir,
                                true,
                                include_mlat,
                            );
                        }
                        assert!(net.is_some());
                        Ok(crate::adsblol::ReleaseDiscovery {
                            releases: vec![f.releases[0].clone()],
                            prod_error: prod_unavailable
                                .then(|| DataError("synthetic prod metadata outage".into())),
                            mlat_error: Some(DataError("synthetic optional lookup outage".into())),
                        })
                    },
                    |rel, spec, context, progress| {
                        assert_eq!(
                            rel, &f.releases[0],
                            "only the live main identity may download"
                        );
                        downloads.fetch_add(1, Ordering::Relaxed);
                        ingest_day_reader(
                            f.archives[0].as_slice(),
                            rel.feed.label(),
                            spec,
                            progress,
                            context,
                        )
                    },
                    |_, _, _, _, _| panic!("a completed main feed needs no staging lookup"),
                )
                .unwrap();
                assert_eq!(lookups, 1 + usize::from(prod_unavailable));
                assert_eq!(downloads.load(Ordering::Relaxed), 1);
                let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
                tags.sort();
                let fresh = build_day_store(f.parts.to_vec(), &f.spec, tags.clone(), context);
                let expected = merge_stores(vec![fresh.clone()], DAY_JOIN_GAP_S).filtered(
                    &f.want.bbox,
                    f.want.t_start,
                    f.want.t_end,
                );
                assert!(
                    !got.legs.is_empty(),
                    "MLAT identifies the main feed's unknown aircraft"
                );
                assert_same_legs(&got.legs, &expected.legs);
                assert_eq!(got.meta.sources, tags);
                assert_eq!(got.meta.stats["cache_hits"], 0);
                let notes = got.meta.stats["notes"].as_array().unwrap();
                assert!(notes.iter().any(|n| {
                    n.as_str().unwrap().contains("synthetic optional lookup outage")
                }));
                assert_eq!(
                    notes.iter().any(|n| {
                        n.as_str()
                            .unwrap()
                            .contains("synthetic prod metadata outage")
                    }),
                    prod_unavailable
                );
                assert!(notes.iter().any(|n| {
                    n.as_str().unwrap().contains("combined the completed main feed")
                }));
                assert!(!notes.iter().any(|n| n.as_str().unwrap().contains(NO_MLATONLY)));
                assert_eq!(std::fs::read(raw_mlat).unwrap(), original_mlat);
                let saved = TrackStore::load(&f.dir.join(format!(
                    "{}_{}.fdtrk",
                    cache_feedset(&feedset_name(main, true), include_jets),
                    bbox_key(&f.spec.bbox).1
                )))
                .unwrap();
                assert_same_legs(&saved.legs, &fresh.legs);
                assert_eq!(saved.meta.sources, fresh.meta.sources);
                assert_eq!(saved.meta.stats, fresh.meta.stats);
                let reused = fetch_window(
                    &f.want,
                    &f.cache,
                    &FetchOptions {
                        offline: true,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert_same_legs(&reused.legs, &got.legs);
                assert_eq!(reused.meta.stats["cache_hits"], 1);
            }
        }
    }

    #[test]
    fn fresh_main_mlat_recovery_requires_an_outage_and_a_complete_checkpoint() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for (checkpoint, outage) in [("missing", true), ("corrupt", true), ("complete", false)] {
            let f = offline_raw_fixture_with_listing(Feed::Prod, false, true);
            if checkpoint != "missing" {
                f.checkpoint(1);
                if checkpoint == "corrupt" {
                    std::fs::write(
                        crate::raw_cache::path(&f.dir, &f.releases[1], &f.spec),
                        b"unfinished raw MLAT checkpoint",
                    )
                    .unwrap();
                }
            }
            let want = IngestSpec {
                keep_unknown: true,
                ..f.want
            };
            let downloads = AtomicUsize::new(0);
            let got = fetch_window_with_sources(
                &want,
                &f.cache,
                &FetchOptions::default(),
                |net, _, _, _, _, offline, include_mlat| {
                    assert!(net.is_some() && !offline && include_mlat);
                    Ok(crate::adsblol::ReleaseDiscovery {
                        releases: vec![f.releases[0].clone()],
                        prod_error: None,
                        mlat_error: outage
                            .then(|| DataError("synthetic optional lookup outage".into())),
                    })
                },
                |rel, spec, context, progress| {
                    assert_eq!(
                        rel, &f.releases[0],
                        "local metadata cannot authorize a download"
                    );
                    downloads.fetch_add(1, Ordering::Relaxed);
                    ingest_day_reader(
                        f.archives[0].as_slice(),
                        rel.feed.label(),
                        spec,
                        progress,
                        context,
                    )
                },
                |_, _, _, _, _| panic!("the completed main feed stays authoritative"),
            )
            .unwrap();
            assert_eq!(downloads.load(Ordering::Relaxed), 1);
            let main = build_day_store(
                vec![f.parts[0].clone()],
                &f.spec,
                vec![f.releases[0].tag.clone()],
                day_context((2026, 9, 8)),
            );
            let expected = merge_stores(vec![main], DAY_JOIN_GAP_S).filtered(
                &want.bbox,
                want.t_start,
                want.t_end,
            );
            assert!(!got.legs.is_empty());
            assert_same_legs(&got.legs, &expected.legs);
            assert_eq!(got.meta.sources, [f.releases[0].tag.clone()]);
            let notes = got.meta.stats["notes"].as_array().unwrap();
            assert!(notes.iter().any(|n| n.as_str().unwrap().contains(NO_MLATONLY)));
            assert!(notes.iter().all(|n| {
                !n.as_str().unwrap().contains("combined the completed main feed")
            }));
            assert!(
                !f.dir
                    .join(format!("prod+mlatonly_{}.fdtrk", bbox_key(&f.spec.bbox).1))
                    .exists()
            );
        }
    }

    #[test]
    fn optional_discovery_outage_keeps_complete_staging_only_for_the_same_main() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for main in [Feed::Staging, Feed::Prod] {
            let f = offline_raw_fixture_with_listing(Feed::Staging, false, true);
            f.checkpoint(0);
            let context = day_context((2026, 9, 8));
            let mut tags: Vec<_> = f.releases.iter().map(|r| r.tag.clone()).collect();
            tags.sort();
            let cached = build_day_store(f.parts.to_vec(), &f.spec, tags, context);
            let path = f.dir.join(format!(
                "staging+mlatonly_{}.fdtrk",
                bbox_key(&f.spec.bbox).1
            ));
            cached.save(&path).unwrap();
            let original = std::fs::read(&path).unwrap();
            let want = IngestSpec {
                keep_unknown: true,
                ..f.want
            };
            let live = checkpoint_release(main, &f.archives[0]);
            let downloads = AtomicUsize::new(0);
            let mut lookups = 0;
            let got = fetch_window_with_sources(
                &want,
                &f.cache,
                &FetchOptions::default(),
                |net, _, _, _, _, offline, include_mlat| {
                    lookups += 1;
                    assert!(net.is_some() && !offline && include_mlat);
                    Ok(crate::adsblol::ReleaseDiscovery {
                        releases: vec![live.clone()],
                        prod_error: None,
                        mlat_error: Some(DataError("synthetic optional lookup outage".into())),
                    })
                },
                |rel, spec, context, progress| {
                    assert_eq!(main, Feed::Prod, "complete staging must stay cached");
                    assert_eq!(rel, &live, "a local identity cannot authorize a download");
                    downloads.fetch_add(1, Ordering::Relaxed);
                    ingest_day_reader(
                        f.archives[0].as_slice(),
                        rel.feed.label(),
                        spec,
                        progress,
                        context,
                    )
                },
                |_, _, _, _, _| panic!("a successful main lookup must not rediscover staging"),
            )
            .unwrap();
            let expected = if main == Feed::Staging {
                cached
            } else {
                // The optional outage must not turn the request offline: live
                // prod remains downloadable when only staging is cached locally.
                let part = ingest_day_reader(
                    f.archives[0].as_slice(),
                    main.label(),
                    &f.spec,
                    &|_| {},
                    context,
                )
                .unwrap();
                build_day_store(vec![part], &f.spec, vec![live.tag.clone()], context)
            };
            let expected = merge_stores(vec![expected], DAY_JOIN_GAP_S).filtered(
                &want.bbox,
                want.t_start,
                want.t_end,
            );
            assert!(!got.legs.is_empty());
            assert_same_legs(&got.legs, &expected.legs);
            assert_eq!(got.meta.sources, expected.meta.sources);
            assert_eq!(lookups, 1);
            assert_eq!(downloads.load(Ordering::Relaxed), usize::from(main == Feed::Prod));
            assert_eq!(got.meta.stats["cache_hits"], usize::from(main == Feed::Staging));
            let notes = got.meta.stats["notes"].as_array().unwrap();
            assert!(notes.iter().any(|n| {
                n.as_str().unwrap().contains("synthetic optional lookup outage")
            }));
            assert_eq!(
                notes
                    .iter()
                    .any(|n| n.as_str().unwrap().contains(NO_MLATONLY)),
                main == Feed::Prod
            );
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn main_discovery_outage_recovers_verified_partial_day_caches() {
        for (main, cached_mlat, include_mlat, staging_recovered, mlat_failed) in [
            (Feed::Prod, false, true, false, false),
            (Feed::Staging, false, true, false, false),
            (Feed::Staging, true, true, false, false),
            (Feed::Staging, false, false, false, false),
            (Feed::Prod, false, true, true, false),
            (Feed::Staging, true, true, true, false),
            (Feed::Prod, false, true, true, true),
            (Feed::Staging, true, true, true, true),
        ] {
            for include_jets in [false, true] {
                let f = offline_raw_fixture(main, include_jets);
                let count = if cached_mlat { 2 } else { 1 };
                let store = build_day_store(
                    f.parts[..count].to_vec(),
                    &f.spec,
                    f.releases[..count].iter().map(|r| r.tag.clone()).collect(),
                    day_context((2026, 9, 8)),
                );
                let fs = cache_feedset(&feedset_name(main, cached_mlat), include_jets);
                let path = f
                    .dir
                    .join(format!("{fs}_{}.fdtrk", bbox_key(&f.spec.bbox).1));
                store.save(&path).unwrap();
                let original = std::fs::read(&path).unwrap();
                let want = IngestSpec {
                    keep_unknown: true,
                    ..f.want
                };
                let messages = Arc::new(Mutex::new(Vec::new()));
                let log = messages.clone();
                let opts = FetchOptions {
                    include_mlat,
                    progress: Some(Arc::new(move |line| {
                        log.lock().unwrap().push(line.to_owned())
                    })),
                    ..Default::default()
                };
                let expected = fetch_window(
                    &want,
                    &f.cache,
                    &FetchOptions {
                        offline: true,
                        ..opts.clone()
                    },
                )
                .unwrap();
                assert!(!expected.legs.is_empty());
                // Both CLI entry points run this availability preflight first.
                // A completed recent day's cache must avoid the failing lookup here too.
                assert_eq!(
                    published_until(
                        want.t_start,
                        want.t_end,
                        &f.cache,
                        false,
                        crate::ingest::tests::T0 + 86_400.0 + 1.0,
                    )
                    .unwrap(),
                    (want.t_end, Vec::new())
                );
                let mut calls = 0;
                let got = fetch_window_with_sources(
                    &want,
                    &f.cache,
                    &opts,
                    |net, y, m, d, dir, offline, requested_mlat| {
                        assert_eq!(requested_mlat, include_mlat);
                        if offline {
                            assert!(net.is_none());
                            find_day_releases_for_fetch_cached(
                                None,
                                y,
                                m,
                                d,
                                dir,
                                true,
                                requested_mlat,
                            )
                        } else {
                            calls += 1;
                            let error = DataError("synthetic main release lookup outage".into());
                            if staging_recovered {
                                let mut releases =
                                    vec![checkpoint_release(Feed::Staging, &f.archives[0])];
                                if !mlat_failed {
                                    releases.push(f.releases[1].clone());
                                }
                                Ok(crate::adsblol::ReleaseDiscovery {
                                    releases,
                                    prod_error: Some(error),
                                    mlat_error: mlat_failed.then(|| {
                                        DataError("synthetic optional lookup outage".into())
                                    }),
                                })
                            } else {
                                Err(error)
                            }
                        }
                    },
                    |_, _, _, _| panic!("a verified local cache must precede staging downloads"),
                    |_, _, _, _, _| panic!("a failed release lookup cannot try a staging archive"),
                )
                .unwrap();
                assert_eq!(calls, 1);
                assert_same_legs(&got.legs, &expected.legs);
                assert_eq!(got.meta.sources, expected.meta.sources);
                assert_eq!(got.meta.stats["cache_hits"], 1);
                let notes = got.meta.stats["notes"].as_array().unwrap();
                for prior in expected.meta.stats["notes"].as_array().unwrap() {
                    assert!(notes.contains(prior), "lost coverage warning: {prior}");
                }
                assert!(notes.iter().any(|note| {
                    let s = note.as_str().unwrap();
                    s.contains("synthetic main release lookup outage")
                        && s.contains("using the cached main-feed catalogue")
                        && s.contains("additional feeds could not be checked")
                }));
                assert!(
                    messages
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|line| { line.contains("synthetic main release lookup outage") })
                );
                assert_eq!(std::fs::read(&path).unwrap(), original);
            }
        }
    }

    #[test]
    fn main_discovery_outage_rebuilds_completed_raw_feeds() {
        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                for (cached_mlat, include_mlat, staging_recovered, mlat_failed) in [
                    (false, false, false, false),
                    (false, true, false, false),
                    (true, false, false, false),
                    (true, true, false, false),
                    (false, true, true, false),
                    (true, true, true, false),
                    (false, true, true, true),
                    (true, true, true, true),
                ] {
                    let f = offline_raw_fixture(main, include_jets);
                    f.checkpoint(0);
                    if cached_mlat {
                        f.checkpoint(1);
                    }
                    let paths: Vec<_> = f.releases[..if cached_mlat { 2 } else { 1 }]
                        .iter()
                        .map(|rel| crate::raw_cache::path(&f.dir, rel, &f.spec))
                        .chain(std::iter::once(f.dir.join("releases.json")))
                        .collect();
                    let original: Vec<_> = paths
                        .iter()
                        .map(|path| std::fs::read(path).unwrap())
                        .collect();
                    let want = IngestSpec {
                        keep_unknown: true,
                        ..f.want
                    };
                    let count = if cached_mlat && include_mlat { 2 } else { 1 };
                    let mut tags: Vec<_> =
                        f.releases[..count].iter().map(|r| r.tag.clone()).collect();
                    tags.sort();
                    let fresh = build_day_store(
                        f.parts[..count].to_vec(),
                        &f.spec,
                        tags,
                        day_context((2026, 9, 8)),
                    );
                    let expected = merge_stores(vec![fresh], DAY_JOIN_GAP_S).filtered(
                        &want.bbox,
                        want.t_start,
                        want.t_end,
                    );
                    // The locate/fetch preflight also accepts a completed raw feed
                    // for a recent day without requiring the unavailable service.
                    assert_eq!(
                        published_until(
                            want.t_start,
                            want.t_end,
                            &f.cache,
                            false,
                            crate::ingest::tests::T0 + 86_400.0 + 1.0,
                        )
                        .unwrap(),
                        (want.t_end, Vec::new())
                    );
                    let messages = Arc::new(Mutex::new(Vec::new()));
                    let log = messages.clone();
                    let opts = FetchOptions {
                        include_mlat,
                        progress: Some(Arc::new(move |line| {
                            log.lock().unwrap().push(line.to_owned())
                        })),
                        ..Default::default()
                    };
                    let mut calls = 0;
                    let got = fetch_window_with_sources(
                        &want,
                        &f.cache,
                        &opts,
                        |net, y, m, d, dir, offline, requested_mlat| {
                            calls += 1;
                            assert_eq!(requested_mlat, include_mlat);
                            if offline {
                                assert!(net.is_none(), "local recovery must not use a client");
                                find_day_releases_for_fetch_cached(
                                    None,
                                    y,
                                    m,
                                    d,
                                    dir,
                                    true,
                                    requested_mlat,
                                )
                            } else {
                                let error =
                                    DataError("synthetic main release lookup outage".into());
                                if staging_recovered {
                                    let mut releases =
                                        vec![checkpoint_release(Feed::Staging, &f.archives[0])];
                                    if !mlat_failed {
                                        releases.push(f.releases[1].clone());
                                    }
                                    Ok(crate::adsblol::ReleaseDiscovery {
                                        releases,
                                        prod_error: Some(error),
                                        mlat_error: mlat_failed.then(|| {
                                            DataError("synthetic optional lookup outage".into())
                                        }),
                                    })
                                } else {
                                    Err(error)
                                }
                            }
                        },
                        |_, _, _, _| {
                            panic!("completed raw recovery must precede staging downloads")
                        },
                        |_, _, _, _, _| panic!("completed raw recovery cannot look up staging"),
                    )
                    .unwrap();
                    assert_eq!(calls, 2, "one failed lookup, one local manifest read");
                    assert!(!got.legs.is_empty());
                    assert_same_legs(&got.legs, &expected.legs);
                    assert_eq!(got.meta.sources, expected.meta.sources);
                    assert_eq!(got.meta.stats["cache_hits"], 0);
                    let notes = got.meta.stats["notes"].as_array().unwrap();
                    for prior in feedset_gaps(
                        "2026-09-08",
                        &feedset_name(main, cached_mlat && include_mlat),
                        include_mlat,
                    ) {
                        assert!(
                            notes
                                .iter()
                                .any(|note| note.as_str() == Some(prior.as_str()))
                        );
                    }
                    assert!(notes.iter().any(|note| {
                        let s = note.as_str().unwrap();
                        s.contains("synthetic main release lookup outage")
                            && s.contains("from completed raw feeds")
                            && s.contains("additional feeds could not be checked")
                    }));
                    assert!(
                        messages
                            .lock()
                            .unwrap()
                            .iter()
                            .any(|line| { line.contains("synthetic main release lookup outage") })
                    );
                    for (path, before) in paths.iter().zip(original) {
                        assert_eq!(std::fs::read(path).unwrap(), before);
                    }
                    let cached = fetch_window(
                        &want,
                        &f.cache,
                        &FetchOptions {
                            offline: true,
                            ..opts
                        },
                    )
                    .unwrap();
                    assert_eq!(cached.meta.stats["cache_hits"], 1);
                    assert_same_legs(&cached.legs, &got.legs);
                }
            }
        }
    }

    #[test]
    fn main_discovery_outage_stays_fatal_without_a_usable_main_cache() {
        for failure in [
            "absent",
            "mlatonly",
            "corrupt",
            "bbox",
            "time",
            "jets",
            "midnight",
            "raw_mlatonly",
            "manifest_error",
        ] {
            let f = offline_raw_fixture(Feed::Prod, false);
            let mut want = f.want;
            let mut store = synthetic_store(&f.spec);
            match failure {
                "bbox" => store.meta.bbox.west = want.bbox.west + 0.1,
                "time" => store.meta.t_start = want.t_start + 1.0,
                "jets" => want.include_jets = true,
                "midnight" => want.t_end = f.spec.t_end,
                _ => {}
            }
            let fs = if failure == "mlatonly" {
                "mlatonly"
            } else {
                "prod"
            };
            let path = f.dir.join(format!(
                "{}_{}.fdtrk",
                cache_feedset(fs, want.include_jets),
                bbox_key(&want.bbox).1,
            ));
            if failure == "raw_mlatonly" {
                f.checkpoint(1);
            } else if failure == "corrupt" {
                std::fs::write(&path, b"incomplete track store").unwrap();
            } else if !matches!(failure, "absent" | "manifest_error") {
                store.save(&path).unwrap();
            }
            let original = std::fs::read(&path).ok();
            for allow_missing in [false, true] {
                let error = fetch_window_with_discovery(
                    &want,
                    &f.cache,
                    &FetchOptions {
                        allow_missing,
                        ..Default::default()
                    },
                    |net, y, m, d, dir, offline, include_mlat| {
                        if offline {
                            assert!(net.is_none());
                            if failure == "manifest_error" {
                                Err(DataError("synthetic local manifest error".into()))
                            } else {
                                find_day_releases_for_fetch_cached(
                                    None,
                                    y,
                                    m,
                                    d,
                                    dir,
                                    true,
                                    include_mlat,
                                )
                            }
                        } else {
                            Err(DataError("synthetic main release lookup outage".into()))
                        }
                    },
                    |_, _, _, _, _| panic!("a failed release lookup cannot try a staging archive"),
                )
                .unwrap_err();
                assert_eq!(
                    error.to_string(),
                    "synthetic main release lookup outage",
                    "{failure}"
                );
                assert_eq!(std::fs::read(&path).ok(), original);
            }
        }
    }

    #[test]
    fn offline_raw_recovery_requires_main_and_preserves_processed_cache_priority() {
        let f = offline_raw_fixture(Feed::Prod, false);
        f.checkpoint(1);
        for allow_missing in [false, true] {
            let error = fetch_window(
                &f.want,
                &f.cache,
                &FetchOptions {
                    offline: true,
                    allow_missing,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert!(error.to_string().contains("no ADS-B"));
        }
        assert!(
            std::fs::read_dir(&f.dir)
                .unwrap()
                .flatten()
                .all(|entry| parse_cache_name(&entry.file_name().to_string_lossy()).is_none())
        );

        f.checkpoint(0);
        let mut prior = build_day_store(
            vec![f.parts[0].clone()],
            &f.spec,
            vec![f.releases[0].tag.clone()],
            day_context((2026, 9, 8)),
        );
        prior.legs[0].reg = "PROCESSED-FIRST".into();
        let key = bbox_key(&f.spec.bbox).1;
        prior
            .save(&f.dir.join(format!("prod_{key}.fdtrk")))
            .unwrap();
        let want = IngestSpec {
            keep_unknown: true,
            ..f.want
        };
        let got = fetch_window(
            &want,
            &f.cache,
            &FetchOptions {
                offline: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(got.meta.stats["cache_hits"], 1);
        assert_eq!(got.legs[0].reg, "PROCESSED-FIRST");
        assert_eq!(got.meta.sources, [f.releases[0].tag.clone()]);
        assert!(
            got.meta.stats["notes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n.as_str().unwrap().contains(NO_MLATONLY))
        );
        assert!(!f.dir.join(format!("prod+mlatonly_{key}.fdtrk")).exists());
    }

    #[test]
    fn offline_raw_recovery_prefers_usable_prod_then_staging() {
        for prod_state in ["absent", "complete", "corrupt"] {
            let f = offline_raw_fixture(Feed::Prod, false);
            f.checkpoint(1);
            let mut staging = f.releases[0].clone();
            staging.feed = Feed::Staging;
            staging.tag = synthetic_tag(Feed::Staging);
            staging.parts[0].name = format!("{}.tar", staging.tag);
            staging.parts[0].url = format!("https://example.invalid/{}.tar", staging.tag);
            let mut staged_part = f.parts[0].clone();
            for aircraft in &mut staged_part.0 {
                aircraft.feed = "staging".into();
            }
            crate::raw_cache::save(
                &f.dir,
                &staging,
                &f.spec,
                day_context((2026, 9, 8)),
                &staged_part,
            )
            .unwrap();
            let listing = [&f.releases[0], &f.releases[1], &staging];
            std::fs::write(
                f.dir.join("releases.json"),
                serde_json::to_vec(&listing).unwrap(),
            )
            .unwrap();
            if prod_state != "absent" {
                f.checkpoint(0);
                if prod_state == "corrupt" {
                    std::fs::write(
                        crate::raw_cache::path(&f.dir, &f.releases[0], &f.spec),
                        b"corrupt",
                    )
                    .unwrap();
                }
            }
            let got = fetch_window(
                &f.want,
                &f.cache,
                &FetchOptions {
                    offline: true,
                    ..Default::default()
                },
            )
            .unwrap();
            let expected_main = if prod_state == "complete" {
                Feed::Prod
            } else {
                Feed::Staging
            };
            assert!(got.meta.sources.contains(&synthetic_tag(expected_main)));
            assert_eq!(got.meta.sources.len(), 2);
            assert!(
                got.legs
                    .iter()
                    .all(|leg| leg.source == format!("{}+mlat", expected_main.label()))
            );
            assert_eq!(
                got.meta.stats["notes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|note| note.as_str().unwrap().contains("raw checkpoint")),
                prod_state == "corrupt"
            );
        }
    }

    #[test]
    fn offline_raw_recovery_rejects_mismatched_or_unverified_inputs() {
        use crate::ingest::tests::T0;
        for case in [
            "jet_policy",
            "context",
            "invalid_geoid",
            "release",
            "wrong_day",
            "wrong_feed",
            "wrong_repo",
            "corrupt",
        ] {
            let mut f = offline_raw_fixture(Feed::Prod, false);
            let mut saved_release = f.releases[0].clone();
            let mut saved_spec = f.spec;
            let mut context = day_context((2026, 9, 8));
            match case {
                "jet_policy" => f.want.include_jets = true,
                "context" => context = DayContext::new(T0, DAY_JOIN_GAP_S + 1.0, DAY_CACHE_PAD_S),
                "invalid_geoid" => saved_spec.geoid_n_m = f64::NAN,
                "release" => saved_release.parts[0].size += 1,
                "wrong_day" => {
                    saved_release.tag = crate::adsblol::tag_for(2026, 9, 9, Feed::Prod, 0);
                    saved_release.parts[0].name = format!("{}.tar", saved_release.tag);
                }
                "wrong_feed" => {
                    saved_release.tag = synthetic_tag(Feed::Mlatonly);
                    saved_release.parts[0].name = format!("{}.tar", saved_release.tag);
                }
                "wrong_repo" => saved_release.repo.push_str("-other"),
                _ => {}
            }
            crate::raw_cache::save(&f.dir, &saved_release, &saved_spec, context, &f.parts[0])
                .unwrap();
            if case == "jet_policy" {
                let expanded = IngestSpec {
                    include_jets: true,
                    ..f.spec
                };
                std::fs::copy(
                    crate::raw_cache::path(&f.dir, &saved_release, &saved_spec),
                    crate::raw_cache::path(&f.dir, &saved_release, &expanded),
                )
                .unwrap();
            }
            if matches!(case, "wrong_day" | "wrong_feed" | "wrong_repo") {
                // Identity alone would accept this matching checkpoint/listing pair.
                std::fs::write(
                    f.dir.join("releases.json"),
                    serde_json::to_vec(&[saved_release]).unwrap(),
                )
                .unwrap();
            } else if case == "corrupt" {
                std::fs::write(
                    crate::raw_cache::path(&f.dir, &saved_release, &saved_spec),
                    b"corrupt",
                )
                .unwrap();
            }
            let error = fetch_window(
                &f.want,
                &f.cache,
                &FetchOptions {
                    offline: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert!(
                error.to_string().contains("offline, not cached"),
                "{case}: {error}"
            );
            for allow_missing in [false, true] {
                let error = fetch_window_with_discovery(
                    &f.want,
                    &f.cache,
                    &FetchOptions {
                        allow_missing,
                        ..Default::default()
                    },
                    |net, y, m, d, dir, offline, include_mlat| {
                        if offline {
                            assert!(net.is_none());
                            find_day_releases_for_fetch_cached(
                                None,
                                y,
                                m,
                                d,
                                dir,
                                true,
                                include_mlat,
                            )
                        } else {
                            Err(DataError("synthetic main release lookup outage".into()))
                        }
                    },
                    |_, _, _, _, _| panic!("a failed release lookup cannot try a staging archive"),
                )
                .unwrap_err();
                assert_eq!(
                    error.to_string(),
                    "synthetic main release lookup outage",
                    "{case}: a rejected raw checkpoint must retain the online failure"
                );
            }
            assert!(
                std::fs::read_dir(&f.dir)
                    .unwrap()
                    .flatten()
                    .all(|entry| parse_cache_name(&entry.file_name().to_string_lossy()).is_none())
            );
        }
    }

    #[test]
    fn offline_raw_recovery_keeps_final_publication_failures_fatal() {
        let f = offline_raw_fixture(Feed::Prod, false);
        f.checkpoint(0);
        f.checkpoint(1);
        let key = bbox_key(&f.spec.bbox).1;
        std::fs::create_dir_all(f.dir.join(format!("prod+mlatonly_{key}.fdtrk"))).unwrap();
        for offline in [false, true] {
            for allow_missing in [false, true] {
                let error = fetch_window_with_discovery(
                    &f.want,
                    &f.cache,
                    &FetchOptions {
                        offline,
                        allow_missing,
                        ..Default::default()
                    },
                    |net, y, m, d, dir, local, include_mlat| {
                        if local {
                            assert!(net.is_none());
                            find_day_releases_for_fetch_cached(
                                None,
                                y,
                                m,
                                d,
                                dir,
                                true,
                                include_mlat,
                            )
                        } else {
                            Err(DataError("synthetic main release lookup outage".into()))
                        }
                    },
                    |_, _, _, _, _| panic!("failed publication cannot trigger staging lookup"),
                )
                .unwrap_err();
                assert!(error.to_string().contains("could not cache completed day"));
            }
        }
    }

    #[test]
    fn recent_offline_days_can_rebuild_from_raw_main_without_counting_partial_files() {
        use crate::ingest::tests::T0;
        let now = T0 + 86_400.0 + 3600.0;
        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                let f = offline_raw_fixture(main, include_jets);
                f.checkpoint(0);
                f.checkpoint(1);
                assert_eq!(
                    published_until(f.want.t_start, f.want.t_end, &f.cache, true, now).unwrap(),
                    (f.want.t_end, vec![])
                );
                let got = fetch_window(
                    &f.want,
                    &f.cache,
                    &FetchOptions {
                        offline: true,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert!(!got.legs.is_empty());
            }
        }
        for case in [
            "metadata",
            "mlat_only",
            "temporary",
            "wrong_day",
            "unfinished",
        ] {
            let f = offline_raw_fixture(Feed::Prod, false);
            match case {
                "mlat_only" => f.checkpoint(1),
                "temporary" => {
                    let final_path = crate::raw_cache::path(&f.dir, &f.releases[0], &f.spec);
                    std::fs::create_dir_all(final_path.parent().unwrap()).unwrap();
                    std::fs::write(final_path.with_extension("tmp-123-0"), b"unfinished").unwrap();
                }
                "wrong_day" => {
                    let mut wrong = f.releases[0].clone();
                    wrong.tag = crate::adsblol::tag_for(2026, 9, 9, Feed::Prod, 0);
                    wrong.parts[0].name = format!("{}.tar", wrong.tag);
                    crate::raw_cache::save(
                        &f.dir,
                        &wrong,
                        &f.spec,
                        day_context((2026, 9, 8)),
                        &f.parts[0],
                    )
                    .unwrap();
                    std::fs::write(
                        f.dir.join("releases.json"),
                        serde_json::to_vec(&[wrong]).unwrap(),
                    )
                    .unwrap();
                }
                "unfinished" => f.checkpoint(0),
                _ => {}
            }
            let now = if case == "unfinished" {
                T0 + 7200.0
            } else {
                now
            };
            assert_eq!(
                published_until(f.want.t_start, f.want.t_end, &f.cache, true, now).unwrap(),
                (T0, vec!["2026-09-08".to_string()]),
                "{case}"
            );
        }
    }

    #[test]
    fn retry_ingests_only_the_missing_feed_and_preserves_joint_reconciliation() {
        use crate::ingest::tests::{T0, gz, pc12_json, spec, tar_of};
        use std::cell::Cell;

        let day = (2026, 9, 8);
        let context = day_context(day);
        for main in [Feed::Prod, Feed::Staging] {
            for include_jets in [false, true] {
                for main_failed in [false, true] {
                    let want = IngestSpec {
                        include_jets,
                        ..spec()
                    };
                    let (bbox, key) = bbox_key(&want.bbox);
                    let sp = IngestSpec {
                        bbox,
                        t_start: T0 - DAY_CACHE_PAD_S,
                        t_end: T0 + 86_400.0 + DAY_CACHE_PAD_S,
                        ..want
                    };
                    let nonce = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos();
                    let cache = std::env::temp_dir().join(format!(
                        "fdop-feed-retry-{}-{nonce}-{}-{include_jets}-{main_failed}",
                        std::process::id(),
                        main.tag_word()
                    ));
                    let dir = day_dir(&cache, day);
                    // The main feed has no type or GNSS altitude. MLAT supplies both,
                    // at different instants, so merging finalized feeds would lose
                    // cross-feed corrections on the main feed's barometric reports.
                    let mut main_json: serde_json::Value =
                        serde_json::from_str(&pc12_json()).unwrap();
                    main_json["t"] = serde_json::json!("");
                    for row in main_json["trace"].as_array_mut().unwrap() {
                        row[10] = serde_json::Value::Null;
                    }
                    let mut mlat_json: serde_json::Value =
                        serde_json::from_str(&pc12_json()).unwrap();
                    let typ = if include_jets { "B738" } else { "PC12" };
                    mlat_json["t"] = serde_json::json!(typ);
                    for row in mlat_json["trace"].as_array_mut().unwrap() {
                        row[0] = serde_json::json!(row[0].as_f64().unwrap() + 5.0);
                    }
                    let archives = [main_json, mlat_json]
                        .map(|json| tar_of(&[("trace_full_a1b2c3.json", gz(&json.to_string()))]));
                    let releases = [
                        checkpoint_release(main, &archives[0]),
                        checkpoint_release(Feed::Mlatonly, &archives[1]),
                    ];
                    let calls = [Cell::new(0usize), Cell::new(0usize)];
                    let opts = FetchOptions::default();
                    let get = |i: usize, truncated: bool| {
                        ingest_cached_release(&dir, &releases[i], &sp, context, &opts, || {
                            calls[i].set(calls[i].get() + 1);
                            let bytes = &archives[i];
                            let end = if truncated {
                                bytes.len() - 512
                            } else {
                                bytes.len()
                            };
                            ingest_day_reader(
                                &bytes[..end],
                                releases[i].feed.label(),
                                &sp,
                                &|_| {},
                                context,
                            )
                        })
                    };
                    let failed = if main_failed { 0 } else { 1 };
                    let mut partial = None;
                    let first = (0..2)
                        .map(|i| (0, releases[i].tag.clone(), get(i, i == failed)))
                        .collect::<Vec<_>>();
                    let failures = collect_streamed_days(first, vec![2], |_, parts, tags, fs| {
                        let store = build_day_store(parts, &sp, tags, context);
                        partial = Some(CachedDay::publish(
                            store,
                            &dir.join(format!("{}_{key}.fdtrk", cache_feedset(&fs, include_jets))),
                        )?);
                        Ok(())
                    });
                    assert_eq!(failures.feeds.len(), usize::from(main_failed));
                    assert_eq!(failures.recovered_mlat.len(), usize::from(!main_failed));
                    assert!(failures.caches.is_empty());
                    let mut notes = Vec::new();
                    assert_eq!(failures.report(&opts, &mut notes).is_err(), main_failed);
                    assert_eq!(notes.is_empty(), main_failed);
                    assert_eq!(partial.is_none(), main_failed);
                    if let Some(published) = &partial {
                        let store = TrackStore::load(&published.path).unwrap();
                        assert!(
                            store
                                .legs
                                .iter()
                                .flat_map(|l| &l.points)
                                .any(|p| p.alt_src == alt_src::BARO_RAW)
                        );
                    }
                    for (i, release) in releases.iter().enumerate() {
                        assert_eq!(
                            crate::raw_cache::load(&dir, release, &sp, context)
                                .unwrap()
                                .is_some(),
                            i != failed,
                            "an incomplete archive must not become a checkpoint"
                        );
                    }

                    let fresh = releases
                        .iter()
                        .zip(&archives)
                        .map(|(release, bytes)| {
                            ingest_day_reader(
                                bytes.as_slice(),
                                release.feed.label(),
                                &sp,
                                &|_| {},
                                context,
                            )
                            .unwrap()
                        })
                        .collect();
                    let mut tags: Vec<_> = releases.iter().map(|r| r.tag.clone()).collect();
                    tags.sort();
                    let expected = build_day_store(fresh, &sp, tags.clone(), context);
                    let mut complete = None;
                    let retried = (0..2)
                        .map(|i| (0, releases[i].tag.clone(), get(i, false)))
                        .collect::<Vec<_>>();
                    let failures = collect_streamed_days(retried, vec![2], |_, parts, tags, fs| {
                        assert_eq!(fs, feedset_name(main, true));
                        complete = Some(CachedDay::publish(
                            build_day_store(parts, &sp, tags, context),
                            &dir.join(format!("{}_{key}.fdtrk", cache_feedset(&fs, include_jets))),
                        )?);
                        Ok(())
                    });
                    assert!(failures.feeds.is_empty() && failures.caches.is_empty());
                    assert_eq!(calls[failed].get(), 2);
                    assert_eq!(
                        calls[1 - failed].get(),
                        1,
                        "the completed feed was reopened"
                    );
                    let published = TrackStore::load(&complete.unwrap().path).unwrap();
                    assert_eq!(published.meta.sources, tags);
                    assert_eq!(published.meta.stats, expected.meta.stats);
                    // cached and fresh raw feeds must build identical reconciled flights.
                    assert_same_legs(&published.legs, &expected.legs);
                    assert!(published.legs.iter().all(|l| l.typ == typ));
                    assert!(
                        published
                            .legs
                            .iter()
                            .flat_map(|l| &l.points)
                            .any(|p| p.alt_src == alt_src::BARO_CORRECTED)
                    );
                    // The normal offline entry point can now use the completed day.
                    let offline = fetch_window(
                        &want,
                        &cache,
                        &FetchOptions {
                            offline: true,
                            ..opts
                        },
                    )
                    .unwrap();
                    assert_eq!(offline.meta.stats["cache_hits"], 1);
                    assert_eq!(offline.meta.sources, tags);
                    assert!(!offline.legs.is_empty());
                }
            }
        }
    }

    #[test]
    fn checkpoint_failures_refetch_without_discarding_a_completed_ingest() {
        use crate::ingest::tests::{gz, pc12_json, spec, tar_of};
        use std::cell::Cell;
        let sp = spec();
        let context = day_context((2026, 9, 8));
        let archive = tar_of(&[("trace_full_a1b2c3.json", gz(&pc12_json()))]);
        let release = checkpoint_release(Feed::Prod, &archive);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "fdop-feed-checkpoint-failure-{}-{nonce}",
            std::process::id()
        ));
        let messages = Arc::new(Mutex::new(Vec::new()));
        let log = messages.clone();
        let opts = FetchOptions {
            progress: Some(Arc::new(move |line| {
                log.lock().unwrap().push(line.to_owned())
            })),
            ..Default::default()
        };
        let calls = Cell::new(0);
        let get = |cache: &Path| {
            ingest_cached_release(cache, &release, &sp, context, &opts, || {
                calls.set(calls.get() + 1);
                ingest_day_reader(archive.as_slice(), "prod", &sp, &|_| {}, context)
            })
        };
        let first = get(&dir).unwrap();
        let path = crate::raw_cache::path(&dir, &release, &sp);
        std::fs::write(&path, b"damaged checkpoint").unwrap();
        let recovered = get(&dir).unwrap();
        assert_eq!(calls.get(), 2);
        assert_eq!(recovered.1, first.1);
        assert!(
            crate::raw_cache::load(&dir, &release, &sp, context)
                .unwrap()
                .is_some()
        );
        assert!(
            messages
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.contains("raw checkpoint unreadable"))
        );
        get(&dir).unwrap();
        assert_eq!(
            calls.get(),
            2,
            "a repaired checkpoint must avoid opening the archive"
        );

        // A raw-cache write failure must not turn successful ingest into a failed feed.
        let blocked = dir.join("blocked");
        std::fs::create_dir_all(&blocked).unwrap();
        std::fs::write(blocked.join("raw"), b"not a directory").unwrap();
        let usable = get(&blocked).unwrap();
        assert_eq!(usable.1, first.1);
        assert!(
            messages
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.contains("could not checkpoint raw feed"))
        );
        let store = build_day_store(vec![usable], &sp, vec![release.tag], context);
        let path = blocked.join("completed.fdtrk");
        CachedDay::publish(store, &path).unwrap();
        assert!(!TrackStore::load(&path).unwrap().legs.is_empty());
    }

    #[test]
    fn offline_cache_roundtrip_and_geoid_adjust() {
        use crate::ingest::tests::{T0, spec};
        let sp = spec();
        // Production day caches ingest the whole day, including the later request below.
        let cache_spec = IngestSpec {
            t_start: T0,
            t_end: T0 + 86_400.0,
            ..sp
        };
        let (_, key) = bbox_key(&sp.bbox);
        let dir = std::env::temp_dir().join(format!("fdop-data-fetch-test-{}", std::process::id()));
        let store = synthetic_store(&cache_spec);
        let geom_alt = store.legs[0].points[2].alt_m;
        store
            .save(
                &dir.join("adsb")
                    .join("2026-09-08")
                    .join(format!("prod_{key}.fdtrk")),
            )
            .unwrap();
        let mut want = sp;
        want.geoid_n_m = -30.0;
        let opts = FetchOptions {
            include_mlat: false,
            offline: true,
            ..Default::default()
        };
        let got = fetch_window(&want, &dir, &opts).unwrap();
        assert_eq!(got.legs.len(), 1);
        assert_eq!(got.meta.stats["cache_hits"], 1);
        // GNSS heights move by N_old - N_new = -2 m
        assert!((got.legs[0].points[2].alt_m - (geom_alt - 2.0)).abs() < 1e-3);
        // An offline rerun with an agreed height cached at the region centre must
        // retain the original altitude reference instead of requesting the default.
        let geoid_dir = dir.join("geoid");
        std::fs::create_dir_all(&geoid_dir).unwrap();
        std::fs::write(
            geoid_dir.join("40.876466_-73.524951.txt"),
            sp.geoid_n_m.to_string(),
        )
        .unwrap();
        let (cached_n, source) =
            crate::geoid_height_with_options(&dir, 40.876466, -73.524951, true);
        assert_eq!(source, "ngs");
        let cached = fetch_window(
            &IngestSpec {
                geoid_n_m: cached_n,
                ..sp
            },
            &dir,
            &opts,
        )
        .unwrap();
        assert_eq!(cached.meta.geoid_n_m, store.meta.geoid_n_m);
        assert_eq!(cached.legs[0].points[2].alt_m, geom_alt);
        // a day that is not cached fails offline unless allow_missing
        let mut later = want;
        later.t_end += 86_400.0;
        assert!(fetch_window(&later, &dir, &opts).is_err());
        let ok = fetch_window(
            &later,
            &dir,
            &FetchOptions {
                allow_missing: true,
                ..opts.clone()
            },
        )
        .unwrap();
        assert_eq!(ok.legs.len(), 1);
    }

    #[test]
    fn offline_strict_type_policy_keeps_geometry_when_adjacent_day_supplies_type() {
        use fdop_types::store::TrackPoint;
        let midnight = fdop_types::time::unix_from_utc(2026, 9, 9, 0, 0, 0.0);
        let spec = IngestSpec {
            bbox: BBox::new(-0.02, -0.05, 0.02, 0.05),
            t_start: midnight - 1100.0,
            t_end: midnight + 1.0,
            geoid_n_m: 0.0,
            keep_unknown: false,
            include_jets: false,
        };
        let point = |dt, lon| TrackPoint {
            t: midnight + dt,
            lat: 0.0,
            lon,
            alt_m: 1000.0,
            gs_mps: 70.0,
            track_deg: 90.0,
            vrate_mps: 0.0,
            alt_src: alt_src::GEOM,
            flags: 0,
        };
        let leg = |icao: &str, typ: &str, points| FlightLeg {
            key: format!("{icao}_original"),
            icao: icao.into(),
            reg: "TEST".into(),
            typ: typ.into(),
            source: "prod".into(),
            engine: fdop_types::engine::engine_class(typ),
            points,
        };
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "fdop-cross-day-type-{}-{nonce}",
            std::process::id()
        ));
        let (_, key) = bbox_key(&spec.bbox);
        let opts = FetchOptions {
            include_mlat: false,
            offline: true,
            ..Default::default()
        };
        // Either UTC day may have a missing or unrecognized aircraft type. The query
        // ends before the second day's reports, so losing the first half can lose the match.
        for (known_type, known_first, unknown_type) in
            ["PC12", "B738"].into_iter().flat_map(|typ| {
                [(false, ""), (true, ""), (false, "ZZZZ9"), (true, "ZZZZ9")]
                    .map(move |(first, unknown)| (typ, first, unknown))
            })
        {
            let spec = IngestSpec {
                include_jets: known_type == "B738",
                ..spec
            };
            for i in 0..2 {
                let points = if i == 0 {
                    vec![point(-20.0, -0.012), point(-10.0, -0.006)]
                } else {
                    vec![point(10.0, 0.006), point(20.0, 0.012)]
                };
                let mut legs = vec![
                    leg(
                        "000001",
                        if known_first == (i == 0) {
                            known_type
                        } else {
                            unknown_type
                        },
                        points.clone(),
                    ),
                    leg("000002", unknown_type, points),
                ];
                if i == 0 {
                    // This separate flight of the same aircraft must stay unknown;
                    // metadata is reconciled only across an actual day-store join.
                    legs.insert(
                        0,
                        leg(
                            "000001",
                            unknown_type,
                            vec![point(-1000.0, -0.003), point(-990.0, 0.003)],
                        ),
                    );
                }
                let day = midnight + (i as f64 - 1.0) * 86_400.0;
                TrackStore {
                    meta: StoreMeta {
                        version: 1,
                        bbox: spec.bbox,
                        t_start: day - 3600.0,
                        t_end: day + 86_400.0 + 3600.0,
                        geoid_n_m: 0.0,
                        sources: vec![format!("synthetic-day-{i}")],
                        stats: serde_json::json!({"include_jets": spec.include_jets}),
                        created_unix: day,
                    },
                    legs,
                }
                .save(&day_dir(&dir, (2026, 9, 8 + i)).join(format!(
                    "{}_{key}.fdtrk",
                    cache_feedset("prod", spec.include_jets)
                )))
                .unwrap();
            }
            let strict = fetch_window(&spec, &dir, &opts).unwrap();
            assert_eq!(
                strict.legs.len(),
                1,
                "known_first={known_first}, unknown_type={unknown_type}"
            );
            let flight = &strict.legs[0];
            assert_eq!(flight.key, "000001_20260908_1");
            assert_eq!(flight.typ, known_type);
            assert_eq!(flight.engine, fdop_types::engine::engine_class(known_type));
            assert_eq!(flight.points.len(), 4, "both halves must survive");
            assert_eq!(flight.t0(), midnight - 20.0);
            assert_eq!(flight.t1(), midnight + 20.0);
            assert_eq!(strict.meta.stats["cache_hits"], 2);
            let inclusive = fetch_window(
                &IngestSpec {
                    keep_unknown: true,
                    ..spec
                },
                &dir,
                &opts,
            )
            .unwrap();
            assert_eq!(inclusive.legs.len(), 3);
            let same_flight = inclusive.legs.iter().find(|l| l.typ == known_type).unwrap();
            assert_eq!(flight.key, same_flight.key);
            assert_eq!(flight.points, same_flight.points);
        }
    }

    #[test]
    fn offline_cache_recovers_after_unreadable_candidates() {
        use crate::ingest::tests::spec;
        let sp = spec();
        for (include_mlat, good_feed) in
            [(false, "prod"), (true, "prod"), (true, "staging+mlatonly")]
        {
            let dir = std::env::temp_dir().join(format!(
                "fdop-data-cache-recovery-{}-{include_mlat}-{good_feed}",
                std::process::id()
            ));
            let day = day_dir(&dir, (2026, 9, 8));
            std::fs::create_dir_all(&day).unwrap();
            let (_, small_key) = bbox_key(&sp.bbox);
            let bad_path = day.join(format!("prod_{small_key}.fdtrk"));
            std::fs::write(&bad_path, b"not a gzip track store").unwrap();
            let larger = IngestSpec {
                bbox: BBox::new(39.0, -75.0, 42.0, -72.0),
                ..sp
            };
            let (_, large_key) = bbox_key(&larger.bbox);
            let good_path = day.join(format!("{good_feed}_{large_key}.fdtrk"));
            let mut good = synthetic_store(&larger);
            if good_feed == "staging+mlatonly" {
                good.meta.sources = vec![synthetic_tag(Feed::Staging), synthetic_tag(Feed::Mlatonly)];
            }
            good.save(&good_path).unwrap();
            let messages = Arc::new(Mutex::new(Vec::<String>::new()));
            let captured = messages.clone();
            let opts = FetchOptions {
                include_mlat,
                offline: true,
                progress: Some(Arc::new(move |s| {
                    captured.lock().unwrap().push(s.to_string());
                })),
                ..Default::default()
            };
            let got = fetch_window(&sp, &dir, &opts).unwrap();
            assert_eq!(got.legs.len(), 1);
            assert_eq!(got.legs[0].icao, "a1b2c3");
            assert_eq!(got.meta.stats["cache_hits"], 1);
            let notes = got.meta.stats["notes"].as_array().unwrap();
            assert_eq!(notes.is_empty(), !include_mlat);
            if include_mlat {
                let expected = if good_feed == "prod" {
                    NO_MLATONLY
                } else {
                    "prod feed unavailable, using staging"
                };
                assert!(
                    notes.iter().any(|n| n.as_str().unwrap().contains(expected)),
                    "{good_feed}: expected {expected:?}, got {notes:?}"
                );
            }
            let log = messages.lock().unwrap().join("\n");
            assert!(log.contains(&format!("unreadable cache {}", bad_path.display())));
            assert!(log.contains(&format!("cached {}", good_path.display())));
            assert!(!log.contains("refetching"));
        }
    }

    #[test]
    fn cached_parse_failures_never_turn_a_wholly_unreadable_archive_into_a_no_match() {
        let sp = crate::ingest::tests::spec();
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap().as_nanos();
        let cache = std::env::temp_dir().join(format!("fdop-unreadable-traces-{}-{nonce}", std::process::id()));
        let dir = day_dir(&cache, (2026, 9, 8));
        let (_, key) = bbox_key(&sp.bbox);
        let mut store = synthetic_store(&sp);
        store.legs.clear();
        let opts = FetchOptions { offline: true, include_mlat: false, ..Default::default() };
        for (files, errors) in [(1, 1), (0, 0)] {
            store.meta.stats["files"] = serde_json::json!(files);
            store.meta.stats["parse_errors"] = serde_json::json!(errors);
            store.save(&dir.join(format!("prod_{key}.fdtrk"))).unwrap();
            assert!(fetch_window(&sp, &cache, &opts).unwrap_err().to_string().contains("offline, not cached"));
        }

        let larger = IngestSpec { bbox: BBox::new(39.0, -75.0, 42.0, -72.0), ..sp };
        let (_, wider_key) = bbox_key(&larger.bbox);
        let mut good = synthetic_store(&larger);
        good.meta.stats["files"] = serde_json::json!(2);
        good.meta.stats["parse_errors"] = serde_json::json!(1);
        good.save(&dir.join(format!("prod_{wider_key}.fdtrk"))).unwrap();
        let recovered = fetch_window(&sp, &cache, &opts).unwrap();
        assert_eq!(recovered.legs.len(), 1);
        assert!(recovered.meta.stats["notes"].as_array().unwrap().iter()
            .any(|note| note.as_str().is_some_and(|s| s.contains("trace members could not be parsed"))));

        // Earlier catalogues may have no ingest counters; absence is not a parse failure.
        let legacy = good.meta.stats.as_object_mut().unwrap();
        legacy.remove("files");
        legacy.remove("parse_errors");
        good.save(&dir.join(format!("prod_{wider_key}.fdtrk"))).unwrap();
        let recovered = fetch_window(&sp, &cache, &opts).unwrap();
        assert_eq!(recovered.legs.len(), 1);
        assert!(recovered.meta.stats["notes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn an_incomplete_exact_cache_cannot_hide_fully_parsed_covering_tracks() {
        use crate::ingest::tests::{gz, spec, tar_of};

        let want = spec();
        let cache = local_archive_fixture_dir("partial-exact-complete-wider");
        let opts = FetchOptions { offline: true, include_mlat: false, ..Default::default() };
        // A well-formed empty trace and an unreadable aircraft member produce a
        // usable but incomplete store whose region contains no retained flights.
        let tar = tar_of(&[
            ("trace_full_000001.json", gz(r#"{"trace":[]}"#)),
            ("trace_full_a1b2c3.json", gz("broken")),
        ]);
        let part = ingest_reader(tar.as_slice(), "prod", &want, &|_| {}).unwrap();
        let incomplete = build_store(vec![part], &want, vec![synthetic_tag(Feed::Prod)]);
        save_regional_cache(&cache, &incomplete, "prod");
        let fallback = fetch_window(&want, &cache, &opts).unwrap();
        assert!(fallback.legs.is_empty());
        assert!(fallback.meta.stats["notes"].as_array().unwrap().iter().any(|note|
            note.as_str().is_some_and(|s| s.contains("trace members could not be parsed"))));

        let wider = IngestSpec { bbox: BBox::new(39.0, -75.0, 42.0, -72.0), ..want };
        save_regional_cache(&cache, &synthetic_store(&wider), "prod");
        let recovered = fetch_window(&want, &cache, &opts).unwrap();
        assert_eq!(recovered.legs.len(), 1);
        assert_eq!(recovered.legs[0].icao, "a1b2c3");
        assert_eq!(recovered.meta.stats["notes"], serde_json::json!([]));
    }

    #[test]
    fn offline_cache_requires_readable_covering_metadata() {
        use crate::ingest::tests::spec;
        let sp = spec();
        for failure in ["unreadable", "bbox", "time_start", "time_end"] {
            let dir = std::env::temp_dir().join(format!(
                "fdop-data-cache-coverage-{}-{failure}",
                std::process::id()
            ));
            let day = day_dir(&dir, (2026, 9, 8));
            std::fs::create_dir_all(&day).unwrap();
            let (_, key) = bbox_key(&sp.bbox);
            let path = day.join(format!("prod_{key}.fdtrk"));
            if failure == "unreadable" {
                std::fs::write(&path, b"not a gzip track store").unwrap();
            } else {
                let mut incomplete = sp;
                match failure {
                    "bbox" => incomplete.bbox.west += 0.1,
                    "time_start" => incomplete.t_start += 1.0,
                    "time_end" => incomplete.t_end -= 1.0,
                    _ => unreachable!(),
                }
                // Its filename claims full coverage; the actual ingest metadata disagrees.
                synthetic_store(&incomplete).save(&path).unwrap();
            }
            let opts = FetchOptions {
                include_mlat: false,
                offline: true,
                ..Default::default()
            };
            let error = fetch_window(&sp, &dir, &opts).unwrap_err().to_string();
            assert!(
                error.contains("2026-09-08 (offline, not cached)"),
                "{error}"
            );
        }
    }

    fn regional_cache_spec(bbox: BBox) -> IngestSpec {
        use crate::ingest::tests::T0;
        IngestSpec {
            bbox,
            t_start: T0 - DAY_CACHE_PAD_S,
            t_end: T0 + 86_400.0 + DAY_CACHE_PAD_S,
            geoid_n_m: -30.0,
            keep_unknown: true,
            include_jets: false,
        }
    }

    fn regional_cache_store(spec: &IngestSpec, feeds: &[Feed]) -> TrackStore {
        use crate::ingest::tests::{T0, gz, tar_of};
        let mut traces = Vec::new();
        for (id, t0, lat, lon, step, n, typ) in [
            ("000001", 44_300.0, 0.05, 0.04, 0.005, 5, "PC12"),
            ("000002", 45_100.0, 0.15, 0.32, 0.005, 5, "C208"),
            ("000003", 44_700.0, 0.10, 0.11, 0.025, 9, "PC12"),
            ("000004", 45_300.0, 0.15, 0.32, 0.005, 5, "B738"),
        ] {
            let rows: Vec<_> = (0..n)
                .map(|i| {
                    serde_json::json!([
                        t0 + i as f64 * 20.0,
                        lat,
                        lon + step * i as f64,
                        3000,
                        step * 111_320.0 / 20.0 / fdop_types::KT_TO_MPS,
                        90,
                        0,
                        0,
                        null,
                        "adsb_icao",
                        if i == 0 { None } else { Some(3100) },
                        0,
                    ])
                })
                .collect();
            traces.push((
                format!("trace_full_{id}.json"),
                gz(&serde_json::json!({
                    "icao": id, "t": typ, "timestamp": T0, "trace": rows,
                })
                .to_string()),
            ));
        }
        let tar = tar_of(
            &traces
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.clone()))
                .collect::<Vec<_>>(),
        );
        let context = day_context((2026, 9, 8));
        let parts = feeds
            .iter()
            .map(|&feed| {
                ingest_day_reader(tar.as_slice(), feed.label(), spec, &|_| {}, context).unwrap()
            })
            .collect();
        build_day_store(
            parts,
            spec,
            feeds.iter().map(|&feed| synthetic_tag(feed)).collect(),
            context,
        )
    }

    fn save_regional_cache(cache: &Path, store: &TrackStore, feedset: &str) -> PathBuf {
        let (_, key) = bbox_key(&store.meta.bbox);
        let path = day_dir(cache, (2026, 9, 8)).join(format!(
            "{}_{key}.fdtrk",
            cache_feedset(feedset, store.meta.stats["include_jets"] == true),
        ));
        store.save(&path).unwrap();
        path
    }

    #[test]
    fn regional_cache_union_recovers_adjacent_and_overlapping_offline_catalogues() {
        use crate::ingest::tests::T0;
        for (left_east, right_west) in [(0.2, 0.2), (0.3, 0.1)] {
            for (include_jets, include_mlat) in [(false, false), (false, true), (true, true)] {
                let cache = local_archive_fixture_dir("regional-union");
                let feeds = if include_mlat {
                    vec![Feed::Prod, Feed::Mlatonly]
                } else {
                    vec![Feed::Prod]
                };
                let feedset = feedset_name(Feed::Prod, include_mlat);
                let left_spec = IngestSpec {
                    include_jets,
                    ..regional_cache_spec(BBox::new(0.0, 0.0, 0.2, left_east))
                };
                let right_spec = IngestSpec {
                    geoid_n_m: -32.0,
                    bbox: BBox::new(0.0, right_west, 0.2, 0.4),
                    ..left_spec
                };
                let left = regional_cache_store(&left_spec, &feeds);
                let right = regional_cache_store(&right_spec, &feeds);
                // No report lands exactly on the adjacent 0.2-degree boundary.
                // Ingest's retained neighbours still supply observed overlap;
                // no UTC-seam exception may bridge an invented midday segment.
                let crossing_left = left.legs.iter().find(|l| l.icao == "000003").unwrap();
                let crossing_right = right.legs.iter().find(|l| l.icao == "000003").unwrap();
                assert!(crossing_left.t1() > crossing_right.t0());
                assert!(crossing_left.points.iter().all(|p| p.lon != 0.2));
                let paths = [
                    save_regional_cache(&cache, &left, &feedset),
                    save_regional_cache(&cache, &right, &feedset),
                ];
                let before: Vec<_> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
                let want = IngestSpec {
                    bbox: BBox::new(0.0, 0.0, 0.2, 0.4),
                    t_start: T0 + 44_200.0,
                    t_end: T0 + 45_400.0,
                    geoid_n_m: -31.0,
                    ..left_spec
                };
                let opts = FetchOptions {
                    offline: true,
                    include_mlat,
                    ..Default::default()
                };
                let got = fetch_window(&want, &cache, &opts).unwrap();
                assert_eq!(got.legs.len(), if include_jets { 4 } else { 3 });
                assert_eq!(got.n_points(), if include_jets { 24 } else { 19 });
                assert_eq!(got.meta.stats["cache_hits"], 1);
                assert_eq!(got.meta.stats["notes"], serde_json::json!([]));
                assert_eq!(
                    got.meta.stats["day_stores"][0]["stats"]["regional_cache_files"]
                        .as_array()
                        .unwrap()
                        .len(),
                    2
                );
                let crossing = got.legs.iter().find(|l| l.icao == "000003").unwrap();
                assert_eq!(
                    crossing.points.len(),
                    9,
                    "overlap must not duplicate an aircraft's reports"
                );
                for (i, point) in crossing.points.iter().enumerate() {
                    assert_eq!(point.t, T0 + 44_700.0 + i as f64 * 20.0);
                    assert_eq!(point.lon, 0.11 + 0.025 * i as f64);
                }
                for point in got.legs.iter().flat_map(|l| &l.points) {
                    assert!(
                        (f64::from(point.alt_m) - (3100.0 * fdop_types::FT_TO_M + 31.0)).abs()
                            < 0.001
                    );
                }
                let narrow = IngestSpec {
                    t_start: T0 + 44_700.0,
                    t_end: T0 + 44_740.0,
                    ..want
                };
                let short = fetch_window(&narrow, &cache, &opts).unwrap();
                assert_eq!(short.legs.len(), 1);
                assert!(short.n_points() < got.n_points());
                assert!(!day_dir(&cache, (2026, 9, 8)).join("raw").exists());
                assert!(!day_dir(&cache, (2026, 9, 8)).join("releases.json").exists());
                for (path, original) in paths.iter().zip(before) {
                    assert_eq!(
                        std::fs::read(path).unwrap(),
                        original,
                        "virtual reuse must not rewrite donors"
                    );
                }
            }
        }
    }

    #[test]
    fn regional_cache_union_recovers_bridged_visits_but_keeps_distinct_flights() {
        use crate::ingest::tests::{T0, gz, tar_of};
        for new_flight in [false, true] {
            let cache = local_archive_fixture_dir("regional-visits");
            let rows: Vec<_> = [
                0.15, 0.17, 0.19, 0.21, 0.23, 0.25, 0.27, 0.29, 0.27, 0.25, 0.23, 0.21, 0.19, 0.17,
                0.15,
            ]
            .into_iter()
            .enumerate()
            .map(|(i, lon)| {
                serde_json::json!([
                    43_200.0 + i as f64 * 20.0 + if new_flight && i >= 7 { 120.0 } else { 0.0 },
                    0.10,
                    lon,
                    3000,
                    0.02 * 111_320.0 / 20.0 / fdop_types::KT_TO_MPS,
                    if i < 7 { 90 } else { 270 },
                    if new_flight && i == 7 { 2 } else { 0 },
                    0,
                    null,
                    "adsb_icao",
                    3100,
                    0,
                ])
            })
            .collect();
            let tar = tar_of(&[(
                "trace_full_000005.json",
                gz(&serde_json::json!({
                    "icao": "000005", "t": "PC12", "timestamp": T0, "trace": rows,
                })
                .to_string()),
            )]);
            let context = day_context((2026, 9, 8));
            let build = |bbox| {
                let spec = regional_cache_spec(bbox);
                let part =
                    ingest_day_reader(tar.as_slice(), "prod", &spec, &|_| {}, context).unwrap();
                build_day_store(vec![part], &spec, vec![synthetic_tag(Feed::Prod)], context)
            };
            let left = build(BBox::new(0.0, 0.0, 0.2, 0.2));
            let right = build(BBox::new(0.0, 0.1, 0.2, 0.4));
            assert_eq!(left.legs.len(), 2, "the first region retains two visits");
            assert_eq!(right.legs.len(), if new_flight { 2 } else { 1 });
            if !new_flight {
                let unchecked = merge_stores(vec![left.clone(), right.clone()], DAY_JOIN_GAP_S);
                assert_eq!(unchecked.legs.len(), 2);
                assert!(unchecked.legs[1].t0() <= unchecked.legs[0].t1());
            }
            save_regional_cache(&cache, &left, "prod");
            save_regional_cache(&cache, &right, "prod");
            let want = IngestSpec {
                t_start: T0 + 43_200.0,
                t_end: T0 + 43_700.0,
                ..regional_cache_spec(BBox::new(0.0, 0.0, 0.2, 0.4))
            };
            let result = fetch_window(
                &want,
                &cache,
                &FetchOptions {
                    include_mlat: false,
                    offline: true,
                    ..Default::default()
                },
            );
            let got = result.unwrap();
            let expected = build(want.bbox).filtered(&want.bbox, want.t_start, want.t_end);
            assert_eq!(got.legs.len(), if new_flight { 2 } else { 1 });
            assert_eq!(got.n_points(), 15);
            assert_eq!(got.legs.len(), expected.legs.len());
            for (actual, expected) in got.legs.iter().zip(&expected.legs) {
                assert_eq!(actual.points, expected.points);
            }
            if new_flight {
                assert!(got.legs[0].t1() < got.legs[1].t0());
            }
        }
    }

    #[test]
    fn regional_cache_union_requires_exact_space_and_whole_window_coverage() {
        use crate::ingest::tests::T0;
        for failure in ["longitude_gap", "latitude_gap", "start", "end"] {
            let cache = local_archive_fixture_dir(failure);
            let want = IngestSpec {
                t_start: T0 + 44_200.0,
                t_end: T0 + 45_400.0,
                ..regional_cache_spec(BBox::new(0.0, 0.0, 0.2, 0.4))
            };
            let mut left = IngestSpec {
                bbox: BBox::new(0.0, 0.0, 0.2, 0.2),
                ..want
            };
            let mut right = IngestSpec {
                bbox: BBox::new(0.0, 0.2, 0.2, 0.4),
                ..want
            };
            match failure {
                "longitude_gap" => right.bbox.west = 0.3,
                "latitude_gap" => {
                    left.bbox.north = 0.1;
                    right.bbox.south = 0.1;
                }
                "start" => right.t_start += 1.0,
                "end" => right.t_end -= 1.0,
                _ => unreachable!(),
            }
            save_regional_cache(&cache, &regional_cache_store(&left, &[Feed::Prod]), "prod");
            save_regional_cache(&cache, &regional_cache_store(&right, &[Feed::Prod]), "prod");
            let opts = FetchOptions {
                include_mlat: false,
                offline: true,
                ..Default::default()
            };
            let error = fetch_window(&want, &cache, &opts).unwrap_err().to_string();
            assert!(
                error.contains("2026-09-08 (offline, not cached)"),
                "{failure}: {error}"
            );
            if failure == "start" || failure == "end" {
                // A smaller request inside the common interval remains usable.
                let covered = IngestSpec {
                    t_start: T0 + 44_201.0,
                    t_end: T0 + 45_399.0,
                    ..want
                };
                assert_eq!(fetch_window(&covered, &cache, &opts).unwrap().legs.len(), 3);
            }
        }
    }

    #[test]
    fn regional_cache_union_rejects_corrupt_or_incompatible_donors() {
        use crate::ingest::tests::T0;
        for failure in [
            "corrupt",
            "bbox",
            "version",
            "geoid",
            "jet_policy",
            "midnight_missing",
            "midnight_day",
            "midnight_version",
            "source_day",
            "source_feed",
            "source_revision",
            "parse_errors",
        ] {
            let cache = local_archive_fixture_dir(failure);
            let want = IngestSpec {
                t_start: T0 + 44_200.0,
                t_end: T0 + 45_400.0,
                ..regional_cache_spec(BBox::new(0.0, 0.0, 0.2, 0.4))
            };
            let left = regional_cache_store(
                &IngestSpec {
                    bbox: BBox::new(0.0, 0.0, 0.2, 0.2),
                    ..want
                },
                &[Feed::Prod],
            );
            let mut right = regional_cache_store(
                &IngestSpec {
                    bbox: BBox::new(0.0, 0.2, 0.2, 0.4),
                    ..want
                },
                &[Feed::Prod],
            );
            save_regional_cache(&cache, &left, "prod");
            let (_, key) = bbox_key(&right.meta.bbox);
            let path = day_dir(&cache, (2026, 9, 8)).join(format!("prod_{key}.fdtrk"));
            match failure {
                "bbox" => right.meta.bbox.west += 0.01,
                "version" => right.meta.version += 1,
                "geoid" => right.meta.geoid_n_m = 121.0,
                "jet_policy" => right.meta.stats["include_jets"] = serde_json::json!(true),
                "midnight_missing" => {
                    right
                        .meta
                        .stats
                        .as_object_mut()
                        .unwrap()
                        .remove("midnight_context");
                }
                "midnight_day" => {
                    right.meta.stats["midnight_context"]["day_start"] =
                        serde_json::json!(T0 + 86_400.0)
                }
                "midnight_version" => {
                    right.meta.stats["midnight_context"]["version"] = serde_json::json!(255)
                }
                "source_day" => {
                    right.meta.sources[0] = crate::adsblol::tag_for(2026, 9, 9, Feed::Prod, 0)
                }
                "source_feed" => right.meta.sources[0] = synthetic_tag(Feed::Mlatonly),
                "source_revision" => {
                    right.meta.sources[0] = crate::adsblol::tag_for(2026, 9, 8, Feed::Prod, 1)
                }
                "parse_errors" => {
                    right.meta.stats["files"] = serde_json::json!(1000);
                    right.meta.stats["parse_errors"] = serde_json::json!(1);
                }
                "corrupt" => {}
                _ => unreachable!(),
            }
            if failure == "corrupt" {
                std::fs::write(&path, b"incomplete gzip archive").unwrap();
            } else {
                right.save(&path).unwrap();
            }
            let opts = FetchOptions {
                include_mlat: false,
                offline: true,
                ..Default::default()
            };
            let error = fetch_window(&want, &cache, &opts).unwrap_err().to_string();
            assert!(
                error.contains("2026-09-08 (offline, not cached)"),
                "{failure}: {error}"
            );
        }
    }

    #[test]
    fn single_cache_checks_release_day_feed_and_policy_before_accepting_a_hit() {
        use crate::ingest::tests::T0;
        let want = IngestSpec {
            t_start: T0 + 44_200.0,
            t_end: T0 + 45_400.0,
            ..regional_cache_spec(BBox::new(0.0, 0.0, 0.2, 0.4))
        };
        let cache = local_archive_fixture_dir("single-cache-release-identity");
        let options = FetchOptions { offline: true, ..Default::default() };
        let mut store = regional_cache_store(&want, &[Feed::Prod]);
        let day = (2026, 9, 8);
        let dir = day_dir(&cache, day);
        for tags in [
            vec![synthetic_tag(Feed::Prod)],
            vec![synthetic_tag(Feed::Staging), synthetic_tag(Feed::Mlatonly)],
            vec![crate::adsblol::tag_for(2026, 9, 7, Feed::Prod, 0), synthetic_tag(Feed::Mlatonly)],
            vec![synthetic_tag(Feed::Prod), crate::adsblol::tag_for(2026, 9, 8, Feed::Prod, 1)],
            vec![synthetic_tag(Feed::Prod), "descriptive source".into()],
        ] {
            store.meta.sources = tags;
            save_regional_cache(&cache, &store, "prod+mlatonly");
            assert!(fetch_window(&want, &cache, &options).is_err(), "{:?}", store.meta.sources);
        }

        // A misplaced combined feed or expanded jet store is not a main-only catalogue.
        store.meta.sources = vec![synthetic_tag(Feed::Prod), synthetic_tag(Feed::Mlatonly)];
        let main_path = save_regional_cache(&cache, &store, "prod");
        assert!(find_cached(&dir, "prod", &want, "2026-09-08", &options, None).is_none());
        store.meta.sources = vec![synthetic_tag(Feed::Prod)];
        store.meta.stats["include_jets"] = serde_json::json!(true);
        store.save(&main_path).unwrap();
        assert!(find_cached(&dir, "prod", &want, "2026-09-08", &options, None).is_none());

        // A genuine main-only fallback still returns tracks with the MLAT limitation.
        store.meta.stats["include_jets"] = serde_json::json!(false);
        save_regional_cache(&cache, &store, "prod");
        let got = fetch_window(&want, &cache, &options).unwrap();
        assert_eq!(got.meta.sources, [synthetic_tag(Feed::Prod)]);
        assert!(got.meta.stats["notes"].as_array().unwrap().iter().any(|note|
            note.as_str().is_some_and(|text| text.contains(NO_MLATONLY))));

        // A labelled legacy copy can still be read. Its external name does not
        // establish release coverage, and a larger certified cache takes priority.
        store.meta.sources = vec!["legacy external import".into()];
        save_regional_cache(&cache, &store, "prod+mlatonly");
        let main_only = fetch_window(&want, &cache, &options).unwrap();
        assert_eq!(main_only.meta.sources, [synthetic_tag(Feed::Prod)]);
        assert!(main_only.meta.stats["notes"].as_array().unwrap().iter().any(|note|
            note.as_str().is_some_and(|text| text.contains(NO_MLATONLY))));
        let legacy_cache = local_archive_fixture_dir("unverified-only");
        save_regional_cache(&legacy_cache, &store, "prod+mlatonly");
        let got = fetch_window(&want, &legacy_cache, &options).unwrap();
        assert!(got.meta.stats["notes"].as_array().unwrap().iter().any(|note|
            note.as_str().is_some_and(|text| text.contains("source day and feed coverage could not be verified"))));
        let wider = IngestSpec { bbox: BBox::new(-0.1, -0.1, 0.3, 0.5), ..want };
        let verified = regional_cache_store(&wider, &[Feed::Prod, Feed::Mlatonly]);
        save_regional_cache(&cache, &verified, "prod+mlatonly");
        let got = fetch_window(&want, &cache, &options).unwrap();
        assert_eq!(got.meta.sources, verified.meta.sources);
        assert!(got.meta.stats["notes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn unverified_combined_label_cannot_block_raw_or_live_main_feeds() {
        for mode in ["offline raw", "online archive", "online failure"] {
            let f = offline_raw_fixture(Feed::Prod, false);
            let want = IngestSpec { keep_unknown: true, ..f.want };
            let mut legacy = synthetic_store(&f.spec);
            legacy.meta.sources = vec!["legacy external import".into()];
            save_regional_cache(&f.cache, &legacy, "prod+mlatonly");
            let result = if mode == "offline raw" {
                f.checkpoint(0);
                fetch_window(
                    &want, &f.cache, &FetchOptions { offline: true, ..Default::default() },
                )
            } else {
                fetch_window_with_sources(
                    &want, &f.cache, &FetchOptions::default(),
                    |_, _, _, _, _, _, _| Ok(crate::adsblol::ReleaseDiscovery {
                        releases: vec![f.releases[0].clone()], prod_error: None, mlat_error: None,
                    }),
                    |rel, spec, context, progress| {
                        assert_eq!(rel.tag, f.releases[0].tag);
                        if mode == "online failure" {
                            return Err(DataError("synthetic archive unavailable".into()));
                        }
                        ingest_day_reader(f.archives[0].as_slice(), rel.feed.label(), spec, progress, context)
                    },
                    |_, _, _, _, _| Ok(None),
                )
            }.unwrap();
            assert!(result.n_points() > 0);
            let notes = result.meta.stats["notes"].as_array().unwrap();
            if mode == "online failure" {
                assert_eq!(result.meta.sources, legacy.meta.sources);
                assert!(notes.iter().any(|n| n.as_str().unwrap().contains("synthetic archive unavailable")));
                assert!(notes.iter().any(|n| n.as_str().unwrap().contains("source day and feed coverage could not be verified")));
            } else {
                assert_eq!(result.meta.sources, [synthetic_tag(Feed::Prod)], "{mode}");
                assert_eq!(result.meta.stats["cache_hits"], 0, "{mode}");
                assert!(notes.iter().any(|n| n.as_str().unwrap().contains(NO_MLATONLY)), "{mode}");
                assert!(notes.iter().all(|n| !n.as_str().unwrap().contains("unverified")), "{mode}");
            }
        }
    }

    #[test]
    fn regional_cache_union_keeps_single_covering_cache_precedence() {
        use crate::ingest::tests::T0;
        let cache = local_archive_fixture_dir("single-region-priority");
        let want = IngestSpec {
            t_start: T0 + 44_200.0,
            t_end: T0 + 45_400.0,
            ..regional_cache_spec(BBox::new(0.0, 0.0, 0.2, 0.4))
        };
        let full = regional_cache_store(&want, &[Feed::Prod]);
        let full_path = save_regional_cache(&cache, &full, "prod");
        for bbox in [BBox::new(0.0, 0.0, 0.2, 0.2), BBox::new(0.0, 0.2, 0.2, 0.4)] {
            save_regional_cache(
                &cache,
                &regional_cache_store(&IngestSpec { bbox, ..want }, &[Feed::Prod]),
                "prod",
            );
        }
        let opts = FetchOptions {
            include_mlat: false,
            offline: true,
            ..Default::default()
        };
        let (path, cached) = find_cached(
            &day_dir(&cache, (2026, 9, 8)),
            "prod",
            &want,
            "2026-09-08",
            &opts,
            None,
        )
        .unwrap();
        assert_eq!(path, full_path);
        assert!(matches!(cached.source, CachedDaySource::File { .. }));
        let got = fetch_window(&want, &cache, &opts).unwrap();
        let expected = merge_stores(vec![full], DAY_JOIN_GAP_S).into_filtered(
            &want.bbox,
            want.t_start,
            want.t_end,
        );
        assert_same_legs(&got.legs, &expected.legs);
        assert!(got.meta.stats["day_stores"][0]["stats"]["regional_cache_files"].is_null());
    }

    fn cached_subset_fixture() -> (IngestSpec, Vec<TrackStore>) {
        use fdop_types::store::{TrackPoint, pt_flags};
        let (lat, lon) = (40.876466, -73.524951);
        let midnight = fdop_types::time::unix_from_utc(2026, 9, 9, 0, 0, 0.0);
        let spec = IngestSpec {
            bbox: BBox::new(lat - 0.002, lon - 0.002, lat + 0.002, lon + 0.002),
            t_start: midnight - 10.0,
            t_end: midnight + 10.0,
            geoid_n_m: -28.0,
            keep_unknown: true,
            include_jets: false,
        };
        let point = |t: f64, dx: f64, dy: f64| TrackPoint {
            t: midnight + t,
            lat: lat + dy,
            lon: lon + dx,
            alt_m: 1200.0,
            gs_mps: 70.0,
            track_deg: 90.0,
            vrate_mps: 0.0,
            alt_src: alt_src::GEOM,
            flags: 0,
        };
        let leg = |icao: &str, tag: &str, engine, points| FlightLeg {
            key: format!("{icao}_{tag}"),
            icao: icao.into(),
            reg: "TEST".into(),
            typ: if engine == EngineClass::Unknown {
                ""
            } else {
                "C172"
            }
            .into(),
            source: "prod".into(),
            engine,
            points,
        };
        let early = leg(
            "000001",
            "early",
            EngineClass::Piston,
            vec![point(-7200.0, 1.0, 0.1), point(-7100.0, 1.1, 0.1)],
        );
        let left = leg(
            "000001",
            "left",
            EngineClass::Piston,
            vec![
                point(-120.0, -0.09, 0.0),
                point(-80.0, -0.06, 0.0),
                point(-40.0, -0.03, 0.0),
            ],
        );
        let mut right = leg(
            "000001",
            "right",
            EngineClass::Piston,
            vec![
                point(40.0, 0.03, 0.0),
                point(80.0, 0.06, 0.0),
                point(120.0, 0.09, 0.0),
            ],
        );
        right.source = "mlat".into();
        let far = leg(
            "000002",
            "far",
            EngineClass::Piston,
            vec![point(-120.0, 1.0, 1.0), point(120.0, 1.1, 1.0)],
        );
        let past = leg(
            "000003",
            "past",
            EngineClass::Piston,
            vec![point(-4000.0, -0.01, 0.0), point(-3900.0, 0.01, 0.0)],
        );
        let unknown = leg(
            "000004",
            "unknown",
            EngineClass::Unknown,
            vec![point(-20.0, -0.015, 0.0), point(20.0, 0.015, 0.0)],
        );
        let mut noisy = leg(
            "000005",
            "noisy",
            EngineClass::Piston,
            vec![
                point(-100.0, -0.075, 0.001),
                point(0.0, 0.0, 0.001),
                point(100.0, 0.075, 0.001),
            ],
        );
        for p in &mut noisy.points {
            p.flags = pt_flags::MLAT;
        }
        noisy.points[0].alt_src = alt_src::BARO_RAW;
        let precise = leg(
            "000005",
            "precise",
            EngineClass::Piston,
            vec![point(0.03125, 0.0, 0.0), point(100.03125, 0.075, 0.0)],
        );
        let stores = [
            vec![early, left, far.clone(), past, unknown, noisy],
            vec![right, precise, far],
        ]
        .into_iter()
        .enumerate()
        .map(|(i, legs)| {
            let day = midnight + (i as f64 - 1.0) * 86_400.0;
            TrackStore {
                meta: StoreMeta {
                    version: 1,
                    bbox: BBox::new(lat - 2.0, lon - 2.0, lat + 2.0, lon + 2.0),
                    t_start: day - 3600.0,
                    t_end: day + 86_400.0 + 3600.0,
                    geoid_n_m: if i == 0 { -32.0 } else { -20.0 },
                    sources: if i == 0 {
                        vec![synthetic_tag(Feed::Prod), synthetic_tag(Feed::Mlatonly)]
                    } else {
                        vec![crate::adsblol::tag_for(2026, 9, 9, Feed::Prod, 0)]
                    },
                    stats: serde_json::json!({"fixture_day": i, "legs": legs.len()}),
                    created_unix: day,
                },
                legs,
            }
        })
        .collect();
        (spec, stores)
    }

    #[test]
    fn cached_midnight_turns_keep_the_cross_day_motion_envelope() {
        use fdop_types::geo::{Enu, add, ecef_to_geodetic, scale, sub};
        use fdop_types::store::pt_flags;

        let (lat, lon) = (40.876466, -73.524951);
        let midnight = fdop_types::time::unix_from_utc(2026, 9, 9, 0, 0, 0.0);
        let frame = Enu::new(lat, lon, 0.0);
        // Two nearby reports in each archive bracket a much longer turn across
        // midnight. The 2 s day envelopes miss its 28 s Hermite midpoint by 346 m.
        let states: Vec<_> = [-16.0_f64, -14.0, 14.0, 16.0]
            .into_iter()
            .map(|t| {
                let angle = 0.05 * t;
                let p = frame.to_ecef([1800.0 * angle.sin(), 1800.0 * angle.cos(), 1200.0]);
                let v = frame.vec_to_ecef([90.0 * angle.cos(), -90.0 * angle.sin(), 0.0]);
                let (la, lo, altitude) = ecef_to_geodetic(p);
                let local = Enu::new(la, lo, 0.0).vec_from_ecef(v);
                (
                    TrackPoint {
                        t: midnight + t,
                        lat: la,
                        lon: lo,
                        alt_m: altitude as f32,
                        gs_mps: local[0].hypot(local[1]) as f32,
                        track_deg: local[0].atan2(local[1]).to_degrees() as f32,
                        vrate_mps: local[2] as f32,
                        alt_src: alt_src::GEOM,
                        flags: 0,
                    },
                    p,
                    v,
                )
            })
            .collect();
        let midpoint = add(
            scale(add(states[1].1, states[2].1), 0.5),
            scale(sub(states[1].2, states[2].2), 28.0 / 8.0),
        );
        let (query_lat, query_lon, _) = ecef_to_geodetic(midpoint);
        let want = IngestSpec {
            bbox: BBox::new(
                query_lat - 0.000_01,
                query_lon - 0.000_01,
                query_lat + 0.000_01,
                query_lon + 0.000_01,
            ),
            t_start: midnight - 1.0,
            t_end: midnight + 1.0,
            geoid_n_m: 0.0,
            keep_unknown: true,
            include_jets: false,
        };
        let mut stores: Vec<_> = (0..2)
            .map(|i| {
                let day = (2026, 9, 8 + i as u32);
                let start = midnight + (i as f64 - 1.0) * 86_400.0;
                let leg = FlightLeg {
                    key: format!("000001_day{i}"),
                    icao: "000001".into(),
                    reg: String::new(),
                    typ: "PC12".into(),
                    engine: EngineClass::Turboprop,
                    source: "prod".into(),
                    points: states[i * 2..i * 2 + 2].iter().map(|s| s.0).collect(),
                };
                TrackStore {
                    meta: StoreMeta {
                        version: 1,
                        bbox: BBox::new(lat - 0.1, lon - 0.1, lat + 0.1, lon + 0.1),
                        t_start: start - DAY_CACHE_PAD_S,
                        t_end: start + 86_400.0 + DAY_CACHE_PAD_S,
                        geoid_n_m: 0.0,
                        sources: vec![crate::adsblol::tag_for(day.0, day.1, day.2, Feed::Prod, 0)],
                        stats: serde_json::json!({
                            "midnight_context": day_context(day),
                            "files": 1,
                            "parse_errors": 0,
                            "include_jets": false,
                        }),
                        created_unix: start,
                    },
                    legs: vec![leg],
                }
            })
            .collect();
        // Padded day stores can contain other visits on either side of midnight.
        // Global first/last endpoints would miss the central connection; keeping
        // every original leg also preserves the full merge's numbering and keys.
        for (i, store) in stores.iter_mut().enumerate() {
            let mut remote = store.legs[0].clone();
            remote.key.push_str("_remote");
            for (j, p) in remote.points.iter_mut().enumerate() {
                p.t = midnight + if i == 0 { 600.0 } else { -610.0 } + j as f64 * 10.0;
                p.lat = lat - 0.04;
                p.lon = lon + j as f64 * 0.001;
                p.track_deg = 90.0;
            }
            store.legs.push(remote);
        }
        let summarize = |store: &TrackStore| {
            let mut bounds = HashMap::new();
            for leg in &store.legs {
                include_leg_bounds(&mut bounds, leg);
            }
            bounds.remove("000001").unwrap()
        };
        for store in &stores {
            assert!(!summarize(store).overlaps(&want));
        }
        let expected = merge_stores(stores.clone(), DAY_JOIN_GAP_S)
            .into_filtered(&want.bbox, want.t_start, want.t_end);
        assert_eq!(expected.legs.len(), 1);
        assert_eq!(expected.legs[0].points.len(), 4);

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let cache = std::env::temp_dir().join(format!(
            "fdop-midnight-turn-{}-{nonce}",
            std::process::id(),
        ));
        let paths: Vec<_> = stores
            .iter()
            .enumerate()
            .map(|(i, store)| {
                day_dir(&cache, (2026, 9, 8 + i as u32))
                    .join(format!("prod_{}.fdtrk", bbox_key(&store.meta.bbox).1))
            })
            .collect();
        let published: Vec<_> = stores
            .iter()
            .zip(&paths)
            .map(|(store, path)| CachedDay::publish(store.clone(), path).unwrap())
            .collect();
        let before: Vec<_> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
        let check = |days| {
            let selected = load_selected_stores(days, &want).unwrap();
            assert!(selected.iter().all(|s| s.legs.len() == 2));
            let got = merge_stores(selected, DAY_JOIN_GAP_S)
                .into_filtered(&want.bbox, want.t_start, want.t_end);
            assert_same_legs(&got.legs, &expected.legs);
        };
        check(published);
        for regional in [false, true] {
            for reverse in [false, true] {
                let mut days = Vec::new();
                for (i, store) in stores.iter().enumerate() {
                    if regional {
                        let parts = store
                            .legs
                            .iter()
                            .enumerate()
                            .map(|(j, leg)| {
                                let mut part = store.clone();
                                part.legs = vec![leg.clone()];
                                let path = cache.join(format!("region-{i}-{j}.fdtrk"));
                                CachedDay::publish(part, &path).unwrap()
                            })
                            .collect();
                        days.push(CachedDay::regions(
                            parts,
                            &want,
                            day_context((2026, 9, 8 + i as u32)),
                        ));
                    } else {
                        days.push(CachedDay::scan(&paths[i]).unwrap());
                    }
                }
                if reverse {
                    days.reverse();
                }
                check(days);
            }
        }
        let got = fetch_window(
            &want,
            &cache,
            &FetchOptions {
                offline: true,
                include_mlat: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(got.meta.stats["cache_hits"], 2);
        assert_same_legs(&got.legs, &expected.legs);
        for (path, bytes) in paths.iter().zip(before) {
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }

        // Short seam hints can disappear under the existing merge policy. The
        // selector must retain whatever the full production merge would keep.
        for end_hint in [false, true] {
            let mut marked = stores.clone();
            if end_hint {
                marked[0].legs[0].points[1].flags |= pt_flags::NEW_LEG_AFTER;
            } else {
                marked[1].legs[0].points[0].flags |= pt_flags::NEW_LEG;
            }
            let full = merge_stores(marked.clone(), DAY_JOIN_GAP_S)
                .into_filtered(&want.bbox, want.t_start, want.t_end);
            assert_eq!(full.legs.len(), 1);
            let days = marked
                .into_iter()
                .enumerate()
                .map(|(i, store)| {
                    let path = cache.join(format!("hint-{end_hint}-{i}.fdtrk"));
                    CachedDay::publish(store, &path).unwrap()
                })
                .collect();
            let got = merge_stores(
                load_selected_stores(days, &want).unwrap(),
                DAY_JOIN_GAP_S,
            )
            .into_filtered(&want.bbox, want.t_start, want.t_end);
            assert_same_legs(&got.legs, &full.legs);
        }

        for reason in [
            "stale", "speed", "heading", "supersonic", "straight", "gap", "restart_gap", "ground_gap",
        ] {
            let mut bad = stores.clone();
            match reason {
                "stale" => bad[0].legs[0].points[1].flags |= pt_flags::STALE,
                "speed" => bad[0].legs[0].points[1].gs_mps = f32::NAN,
                "heading" => bad[0].legs[0].points[1].track_deg = f32::NAN,
                "supersonic" => {
                    bad[0].legs[0].points[1].gs_mps = fdop_types::C_SOUND as f32 + 1.0;
                }
                "straight" => {
                    bad[1].legs[0].points[0].track_deg = bad[0].legs[0].points[1].track_deg;
                }
                "gap" | "restart_gap" | "ground_gap" => {
                    for p in &mut bad[1].legs[0].points {
                        p.t += 2.0;
                    }
                    if reason == "restart_gap" {
                        bad[1].legs[0].points[0].flags |= pt_flags::NEW_LEG;
                    } else if reason == "ground_gap" {
                        bad[0].legs[0].points[1].flags |= pt_flags::NEW_LEG_AFTER;
                    }
                }
                _ => unreachable!(),
            }
            let mut combined = summarize(&bad[0]);
            combined.extend(&summarize(&bad[1]));
            assert!(!combined.overlaps(&want), "{reason}");
            let full = merge_stores(bad, DAY_JOIN_GAP_S)
                .into_filtered(&want.bbox, want.t_start, want.t_end);
            assert!(full.legs.is_empty(), "{reason}");
        }
        let mut one_source = stores[0].clone();
        one_source.legs.extend(stores[1].legs.clone());
        assert!(
            !summarize(&one_source).overlaps(&want),
            "separate original legs in one store must not acquire a new turn"
        );
    }

    #[test]
    fn overlapping_cached_days_recover_turns_from_interior_duplicate_motion() {
        use fdop_types::geo::{Enu, add, ecef_to_geodetic, scale, sub};
        use fdop_types::store::pt_flags;

        let (lat, lon) = (40.876466, -73.524951);
        let midnight = fdop_types::time::unix_from_utc(2026, 9, 9, 0, 0, 0.0);
        let frame = Enu::new(lat, lon, 0.0);
        let states: Vec<_> = [-16.0_f64, -14.0, 14.0, 16.0]
            .into_iter()
            .map(|t| {
                let angle = 0.05 * t;
                let p = frame.to_ecef([1800.0 * angle.sin(), 1800.0 * angle.cos(), 1200.0]);
                let v = frame.vec_to_ecef([90.0 * angle.cos(), -90.0 * angle.sin(), 0.0]);
                let (la, lo, altitude) = ecef_to_geodetic(p);
                let local = Enu::new(la, lo, 0.0).vec_from_ecef(v);
                (
                    TrackPoint {
                        t: midnight + t,
                        lat: la,
                        lon: lo,
                        alt_m: altitude as f32,
                        gs_mps: local[0].hypot(local[1]) as f32,
                        track_deg: local[0].atan2(local[1]).to_degrees() as f32,
                        vrate_mps: local[2] as f32,
                        alt_src: alt_src::GEOM,
                        flags: 0,
                    },
                    p,
                    v,
                )
            })
            .collect();
        let midpoint = add(
            scale(add(states[1].1, states[2].1), 0.5),
            scale(sub(states[1].2, states[2].2), 28.0 / 8.0),
        );
        let (query_lat, query_lon, _) = ecef_to_geodetic(midpoint);
        let want = IngestSpec {
            bbox: BBox::new(
                query_lat - 0.000_01,
                query_lon - 0.000_01,
                query_lat + 0.000_01,
                query_lon + 0.000_01,
            ),
            t_start: midnight - 1.0,
            t_end: midnight + 1.0,
            geoid_n_m: 0.0,
            keep_unknown: true,
            include_jets: false,
        };
        let cache = local_archive_fixture_dir("duplicate-turn");
        for missing in ["speed", "heading", "stale"] {
            let stores: Vec<_> = (0..2)
                .map(|i| {
                    let day = (2026, 9, 8 + i as u32);
                    let start = midnight + (i as f64 - 1.0) * 86_400.0;
                    // The next UTC archive contributes only a duplicate of an interior
                    // report. Neither original leg endpoint can expose the restored turn.
                    let mut points: Vec<_> = if i == 0 {
                        states.iter().map(|s| s.0).collect()
                    } else {
                        vec![states[1].0]
                    };
                    if i == 0 {
                        match missing {
                            "speed" => points[1].gs_mps = f32::NAN,
                            "heading" => points[1].track_deg = f32::NAN,
                            "stale" => points[1].flags |= pt_flags::STALE,
                            _ => unreachable!(),
                        }
                    }
                    TrackStore {
                        meta: StoreMeta {
                            version: 1,
                            bbox: BBox::new(lat - 0.1, lon - 0.1, lat + 0.1, lon + 0.1),
                            t_start: start - DAY_CACHE_PAD_S,
                            t_end: start + 86_400.0 + DAY_CACHE_PAD_S,
                            geoid_n_m: 0.0,
                            sources: vec![crate::adsblol::tag_for(
                                day.0,
                                day.1,
                                day.2,
                                Feed::Prod,
                                0,
                            )],
                            stats: serde_json::json!({
                                "midnight_context": day_context(day),
                                "files": 1, "parse_errors": 0, "include_jets": false,
                            }),
                            created_unix: start,
                        },
                        legs: vec![FlightLeg {
                            key: format!("000001_day{i}"),
                            icao: "000001".into(),
                            reg: String::new(),
                            typ: "PC12".into(),
                            engine: EngineClass::Turboprop,
                            source: "prod".into(),
                            points,
                        }],
                    }
                })
                .collect();
            let expected = merge_stores(stores.clone(), DAY_JOIN_GAP_S).into_filtered(
                &want.bbox,
                want.t_start,
                want.t_end,
            );
            assert_eq!(
                expected.legs.len(),
                1,
                "{missing}: full merge recovers the turn"
            );
            assert_eq!(expected.legs[0].points.len(), 4);
            assert_same_legs(
                &expected.legs,
                &merge_stores(
                    vec![TrackStore {
                        meta: stores[0].meta.clone(),
                        legs: vec![FlightLeg {
                            points: states.iter().map(|s| s.0).collect(),
                            ..stores[0].legs[0].clone()
                        }],
                    }],
                    DAY_JOIN_GAP_S,
                )
                .into_filtered(&want.bbox, want.t_start, want.t_end)
                .legs,
            );
            let paths: Vec<_> = stores
                .iter()
                .enumerate()
                .map(|(i, store)| {
                    day_dir(&cache, (2026, 9, 8 + i as u32))
                        .join(format!("prod_{}.fdtrk", bbox_key(&store.meta.bbox).1))
                })
                .collect();
            let published: Vec<_> = stores
                .iter()
                .zip(&paths)
                .map(|(store, path)| {
                    let cached = CachedDay::publish(store.clone(), path).unwrap();
                    assert!(!cached.bounds["000001"].overlaps(&want));
                    cached
                })
                .collect();
            let check = |cached| {
                let selected = load_selected_stores(cached, &want).unwrap();
                let actual = merge_stores(selected, DAY_JOIN_GAP_S).into_filtered(
                    &want.bbox,
                    want.t_start,
                    want.t_end,
                );
                assert_same_legs(&actual.legs, &expected.legs);
            };
            check(published);
            for reverse in [false, true] {
                let mut cached: Vec<_> =
                    paths.iter().map(|p| CachedDay::scan(p).unwrap()).collect();
                if reverse {
                    cached.reverse();
                }
                check(cached);
            }
            let got = fetch_window(
                &want,
                &cache,
                &FetchOptions {
                    offline: true,
                    include_mlat: false,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(got.meta.stats["cache_hits"], 2);
            assert_same_legs(&got.legs, &expected.legs);

            // Conservative selection cannot fabricate a missing motion observation.
            let mut unsupported = stores.clone();
            unsupported[1].legs[0].points[0].flags |= pt_flags::STALE;
            let full = merge_stores(unsupported.clone(), DAY_JOIN_GAP_S).into_filtered(
                &want.bbox,
                want.t_start,
                want.t_end,
            );
            assert!(
                full.legs.is_empty(),
                "{missing}: a stale donor cannot restore the turn"
            );
            let cached = unsupported
                .into_iter()
                .enumerate()
                .map(|(i, store)| {
                    CachedDay::publish(
                        store,
                        &cache.join(format!("unsupported-{missing}-{i}.fdtrk")),
                    )
                    .unwrap()
                })
                .collect();
            let got = merge_stores(load_selected_stores(cached, &want).unwrap(), DAY_JOIN_GAP_S)
                .into_filtered(&want.bbox, want.t_start, want.t_end);
            assert_same_legs(&got.legs, &full.legs);

            let distant = IngestSpec {
                bbox: BBox::new(lat + 0.5, lon, lat + 0.6, lon + 0.1),
                ..want
            };
            let cached = paths.iter().map(|p| CachedDay::scan(p).unwrap()).collect();
            assert!(
                load_selected_stores(cached, &distant)
                    .unwrap()
                    .iter()
                    .all(|s| s.legs.is_empty())
            );
        }
    }

    #[test]
    fn cached_subset_matches_the_full_cross_day_merge_and_metadata() {
        let (mut spec, original) = cached_subset_fixture();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("fdop-cached-subset-{}-{nonce}", std::process::id()));
        let mut paths = Vec::new();
        for (i, store) in original.iter().enumerate() {
            let day = (2026, 9, 8 + i as u32);
            let (_, key) = bbox_key(&store.meta.bbox);
            // The second day deliberately uses a partial feed cache.
            let feed = if i == 0 { "prod+mlatonly" } else { "prod" };
            let path = day_dir(&dir, day).join(format!("{feed}_{key}.fdtrk"));
            store.save(&path).unwrap();
            paths.push(path);
            assert!(
                store
                    .filtered(&spec.bbox, spec.t_start, spec.t_end)
                    .legs
                    .iter()
                    .all(|l| l.icao != "000001"),
                "neither separate day contains the requested crossing"
            );
        }
        // An earlier, smaller candidate has intact records but a truncated footer.
        // A scanner must validate discarded data before admitting any of its summaries.
        let (_, small_key) = bbox_key(&spec.bbox);
        let bad = day_dir(&dir, (2026, 9, 8)).join(format!("prod+mlatonly_{small_key}.fdtrk"));
        original[0].save(&bad).unwrap();
        let bytes = std::fs::read(&bad).unwrap();
        std::fs::write(&bad, &bytes[..bytes.len() - 4]).unwrap();
        let messages = Arc::new(Mutex::new(Vec::new()));
        let captured = messages.clone();
        let opts = FetchOptions {
            offline: true,
            progress: Some(Arc::new(move |s| {
                captured.lock().unwrap().push(s.to_string());
            })),
            ..Default::default()
        };
        for keep_unknown in [true, false] {
            spec.keep_unknown = keep_unknown;
            let mut full = original.clone();
            for store in &mut full {
                adjust_geoid(store, spec.geoid_n_m);
            }
            let mut merged = merge_stores(full, DAY_JOIN_GAP_S);
            if !keep_unknown {
                merged.legs.retain(|l| l.engine != EngineClass::Unknown);
            }
            let expected = merged.filtered(&spec.bbox, spec.t_start, spec.t_end);
            let got = fetch_window(&spec, &dir, &opts).unwrap();
            assert_eq!(got.legs.len(), expected.legs.len());
            for (actual, expected) in got.legs.iter().zip(&expected.legs) {
                assert_eq!(actual.key, expected.key);
                assert_eq!(actual.icao, expected.icao);
                assert_eq!(actual.reg, expected.reg);
                assert_eq!(actual.typ, expected.typ);
                assert_eq!(actual.engine, expected.engine);
                assert_eq!(actual.source, expected.source);
                assert_eq!(actual.points, expected.points);
            }
            let crossing = got.legs.iter().find(|l| l.icao == "000001").unwrap();
            assert_eq!(crossing.key, "000001_20260908_1");
            assert_eq!(crossing.points.len(), 6);
            assert_eq!(got.legs.iter().any(|l| l.icao == "000004"), keep_unknown);
            assert_eq!(got.meta.sources, expected.meta.sources);
            assert_eq!(got.meta.bbox, spec.bbox);
            assert_eq!(
                (got.meta.t_start, got.meta.t_end),
                (spec.t_start, spec.t_end)
            );
            assert_eq!(got.meta.geoid_n_m, spec.geoid_n_m);
            assert_eq!(got.meta.stats["cache_hits"], 2);
            let day_stats: Vec<_> = original
                .iter()
                .map(|s| serde_json::json!({"sources": s.meta.sources, "stats": s.meta.stats}))
                .collect();
            assert_eq!(got.meta.stats["day_stores"], serde_json::json!(day_stats));
            let notes = got.meta.stats["notes"].as_array().unwrap();
            assert_eq!(notes.len(), 3);
            assert_eq!(
                notes
                    .iter()
                    .filter(|n| n.as_str().unwrap().contains(NO_MLATONLY))
                    .count(),
                1
            );
            for day in ["2026-09-08", "2026-09-09"] {
                let prefix = format!("{day}: legacy day cache lacks verified midnight coverage");
                let warnings: Vec<_> = notes
                    .iter()
                    .filter_map(|n| n.as_str())
                    .filter(|n| n.starts_with(&prefix))
                    .collect();
                assert_eq!(
                    warnings.len(),
                    1,
                    "missing or repeated coverage note for {day}"
                );
                assert!(
                    warnings[0].contains("cross-midnight flights may be missing or discontinuous")
                );
                assert!(warnings[0].contains("rerun online"));
            }
        }
        assert!(
            messages.lock().unwrap().iter().any(|s| {
                s.contains("unreadable cache") && s.contains(&bad.display().to_string())
            })
        );

        // The same selection works with one freshly published day. It discards unrelated
        // aircraft but retains the selected aircraft's earlier leg and both original metas.
        let selected = load_selected_stores(
            vec![
                CachedDay::scan(&paths[0]).unwrap(),
                CachedDay::publish(original[1].clone(), &paths[1]).unwrap(),
            ],
            &spec,
        )
        .unwrap();
        assert!(
            selected.iter().map(TrackStore::n_points).sum::<usize>()
                < original.iter().map(TrackStore::n_points).sum::<usize>()
        );
        assert_eq!(
            selected[0]
                .legs
                .iter()
                .filter(|l| l.icao == "000001")
                .count(),
            2
        );
        for (kept, all) in selected.iter().zip(&original) {
            assert!(
                kept.legs
                    .iter()
                    .all(|l| matches!(l.icao.as_str(), "000001" | "000004" | "000005"))
            );
            assert_eq!(
                serde_json::to_value(&kept.meta).unwrap(),
                serde_json::to_value(&all.meta).unwrap()
            );
        }
        let (lat, lon) = spec.bbox.center();
        let empty_spec = IngestSpec {
            bbox: BBox::new(lat + 0.4, lon, lat + 0.5, lon + 0.1),
            ..spec
        };
        let empty = load_selected_stores(
            paths.iter().map(|p| CachedDay::scan(p).unwrap()).collect(),
            &empty_spec,
        )
        .unwrap();
        assert_eq!(empty.len(), original.len());
        for (kept, all) in empty.iter().zip(&original) {
            assert!(kept.legs.is_empty());
            assert_eq!(
                serde_json::to_value(&kept.meta).unwrap(),
                serde_json::to_value(&all.meta).unwrap()
            );
        }
    }

    #[test]
    fn published_days_match_the_full_merge_after_cache_replacement() {
        let (mut spec, mut original) = cached_subset_fixture();
        let mut later = original[1].clone();
        later.legs.retain(|leg| leg.icao == "000002");
        for leg in &mut later.legs {
            for p in &mut leg.points {
                p.t += 86_400.0;
            }
        }
        later.meta.t_start += 86_400.0;
        later.meta.t_end += 86_400.0;
        later.meta.created_unix += 86_400.0;
        later.meta.sources = vec!["synthetic-day-2".into()];
        later.meta.stats = serde_json::json!({"fixture_day": 2, "legs": later.legs.len()});
        original.push(later);
        spec.t_end += 86_400.0;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "fdop-published-days-{}-{nonce}",
            std::process::id()
        ));
        for keep_unknown in [true, false] {
            spec.keep_unknown = keep_unknown;
            let published: Vec<_> = original
                .iter()
                .enumerate()
                .map(|(i, store)| {
                    let path = dir.join(format!("day-{i}.fdtrk"));
                    let day = CachedDay::publish(store.clone(), &path).unwrap();
                    assert_eq!(day.leg_count, store.legs.len());
                    // Another publisher can replace every public cache name while
                    // later downloads continue. Our summaries still describe our files.
                    let mut replacement = store.clone();
                    replacement.legs.clear();
                    replacement.meta.sources = vec!["replacement".into()];
                    replacement.save(&path).unwrap();
                    assert!(TrackStore::load(&path).unwrap().legs.is_empty());
                    day
                })
                .collect();
            let selected = load_selected_stores(published, &spec).unwrap();
            assert_eq!(selected.len(), 3);
            assert!(selected[2].legs.is_empty());
            assert!(
                selected.iter().map(TrackStore::n_points).sum::<usize>()
                    < original.iter().map(TrackStore::n_points).sum::<usize>()
            );
            for (kept, all) in selected.iter().zip(&original) {
                assert_eq!(
                    serde_json::to_value(&kept.meta).unwrap(),
                    serde_json::to_value(&all.meta).unwrap()
                );
            }
            let finish = |mut stores: Vec<TrackStore>| {
                for store in &mut stores {
                    adjust_geoid(store, spec.geoid_n_m);
                }
                let mut merged = merge_stores(stores, DAY_JOIN_GAP_S);
                if !keep_unknown {
                    merged.legs.retain(|leg| leg.engine != EngineClass::Unknown);
                }
                merged.filtered(&spec.bbox, spec.t_start, spec.t_end)
            };
            let expected = finish(original.clone());
            let got = finish(selected);
            assert_eq!(got.legs.len(), expected.legs.len());
            for (actual, expected) in got.legs.iter().zip(&expected.legs) {
                assert_eq!(actual.key, expected.key);
                assert_eq!(actual.icao, expected.icao);
                assert_eq!(actual.reg, expected.reg);
                assert_eq!(actual.typ, expected.typ);
                assert_eq!(actual.engine, expected.engine);
                assert_eq!(actual.source, expected.source);
                assert_eq!(actual.points, expected.points);
            }
            let crossing = got.legs.iter().find(|leg| leg.icao == "000001").unwrap();
            assert_eq!(crossing.key, "000001_20260908_1");
            assert_eq!(crossing.points.len(), 6);
            assert_eq!(
                got.legs.iter().any(|leg| leg.icao == "000004"),
                keep_unknown
            );
            let adjusted = got.legs.iter().find(|leg| leg.icao == "000005").unwrap();
            assert_eq!(adjusted.points[0].alt_src, alt_src::BARO_RAW);
            assert_eq!(adjusted.points[0].alt_m, 1200.0);
            assert_eq!(adjusted.points[1].alt_m, 1208.0);
            assert_eq!(got.meta.sources, expected.meta.sources);
            assert_eq!(got.meta.bbox, expected.meta.bbox);
            assert_eq!(got.meta.t_start, expected.meta.t_start);
            assert_eq!(got.meta.t_end, expected.meta.t_end);
            assert_eq!(got.meta.geoid_n_m, expected.meta.geoid_n_m);
        }
    }

    #[test]
    fn reconciled_turn_envelopes_cover_poles_datelines_and_nested_summaries() {
        let (spec, stores) = cached_subset_fixture();
        for latitude in [0.0, 80.0, -80.0, 89.999] {
            for longitude in [0.0, 179.999, -179.999] {
                for speed in [1.0, 90.0, fdop_types::C_SOUND] {
                    let mut original = stores[0].legs[0].clone();
                    original.points = [0.0, 30.0_f64.next_down()]
                        .into_iter()
                        .map(|t| TrackPoint {
                            t,
                            lat: latitude,
                            lon: longitude,
                            alt_m: 1200.0,
                            gs_mps: speed as f32,
                            track_deg: if t == 0.0 { 0.0 } else { 90.0 },
                            vrate_mps: 0.0,
                            alt_src: alt_src::GEOM,
                            flags: 0,
                        })
                        .collect();
                    // Each original catalogue has an incomplete pair; their exact
                    // duplicate observations can restore both reported velocities.
                    let summarize = |missing: usize| {
                        let mut leg = original.clone();
                        leg.points[missing].gs_mps = f32::NAN;
                        let mut all = HashMap::new();
                        include_leg_bounds(&mut all, &leg);
                        all.remove(&leg.icao).unwrap()
                    };
                    let expected = BBox::reported_turn_bounds(
                        (0.0, latitude, longitude),
                        (30.0_f64.next_down(), latitude, longitude),
                        (speed, speed),
                        (0.0, 90.0),
                    )
                    .unwrap();
                    let mut combined = summarize(0);
                    combined.extend(&summarize(1));
                    assert!(combined.overlapping_stores);
                    let mut nested = AircraftBounds::default();
                    nested.extend(&combined);
                    nested.extend(&summarize(0));
                    // Aggregation preserves the unexpanded envelope; a third copy
                    // or a nested regional summary must not add another motion pad.
                    assert_eq!(combined.bbox, nested.bbox);
                    assert_eq!(combined.max_motion_mps, nested.max_motion_mps);
                    let probes: Vec<_> = [expected.south, expected.north]
                        .into_iter()
                        .flat_map(|lat| {
                            [expected.west, expected.east].into_iter().map(move |lon| {
                                let lon = if lon > 180.0 {
                                    lon - 360.0
                                } else if lon < -180.0 {
                                    lon + 360.0
                                } else {
                                    lon
                                };
                                IngestSpec {
                                    bbox: BBox::new(lat, lon, lat, lon),
                                    t_start: 1.0,
                                    t_end: 29.0,
                                    ..spec
                                }
                            })
                        })
                        .collect();
                    for probe in &probes {
                        assert!(
                            combined.overlaps(probe),
                            "{latitude}/{longitude}/{speed}: {:?}",
                            probe.bbox
                        );
                        assert!(nested.overlaps(probe));
                    }
                    let mut separate = summarize(1);
                    separate.t0 += 100.0;
                    separate.t1 += 100.0;
                    for point in separate.starts.iter_mut().chain(&mut separate.ends) {
                        point.t += 100.0;
                    }
                    let mut disjoint = summarize(0);
                    disjoint.extend(&separate);
                    assert!(!disjoint.overlapping_stores);
                    assert!(!disjoint.overlaps(&probes[0]));
                }
            }
        }
    }

    #[test]
    fn overlap_detection_uses_actual_visits_and_duplicate_proximity() {
        let (_, stores) = cached_subset_fixture();
        let point = stores[0].legs[0].points[0];
        let spans = |pairs: &[(f64, f64)]| -> (Vec<TrackPoint>, Vec<TrackPoint>) {
            pairs
                .iter()
                .map(|&(start, end)| {
                    (
                        TrackPoint { t: start, ..point },
                        TrackPoint { t: end, ..point },
                    )
                })
                .unzip()
        };
        let (starts, ends) = spans(&[(100.0, 120.0), (0.0, 80.0), (20.0, 30.0)]);
        for (a, b, overlaps) in [
            (40.0, 50.0, true),
            (90.0, 95.0, false),
            (80.03125, 80.03125, true),
            (80.0625, 80.0625, false),
            (-1.0, -0.0625, false),
            (120.03125, 125.0, true),
        ] {
            let (query_starts, query_ends) = spans(&[(a, b)]);
            assert_eq!(
                overlapping_flight_spans(&starts, &ends, &query_starts, &query_ends),
                overlaps
            );
            assert_eq!(
                overlapping_flight_spans(&query_starts, &query_ends, &starts, &ends),
                overlaps
            );
        }
    }

    #[test]
    fn aircraft_bounds_keep_wraparound_and_uncertain_reports() {
        let (spec, stores) = cached_subset_fixture();
        let mut b = AircraftBounds {
            t0: spec.t_start,
            t1: spec.t_end,
            bbox: BBox::new(-1.0, -179.0, 1.0, 179.0),
            uncertain: false,
            ..Default::default()
        };
        let dateline = IngestSpec {
            bbox: BBox::new(-0.5, 179.5, 0.5, 180.0),
            ..spec
        };
        assert!(
            b.overlaps(&dateline),
            "a wrapped segment can enter this box"
        );
        b.bbox = BBox::new(-1.0, -10.0, 1.0, 10.0);
        assert!(!b.overlaps(&dateline));
        assert!(!AircraftBounds::default().overlaps(&spec));
        let mut leg = stores[0].legs[0].clone();
        leg.points[0].t = f64::NAN;
        let mut bounds = HashMap::new();
        include_leg_bounds(&mut bounds, &leg);
        assert!(bounds[&leg.icao].overlaps(&dateline));
    }

    #[test]
    fn aircraft_bounds_preserve_exact_dateline_and_rounded_endpoint_hits() {
        let (base, stores) = cached_subset_fixture();
        let (lat, lon) = base.bbox.center();
        let check = |name: &str, a: (f64, f64, f64), b: (f64, f64, f64), spec: IngestSpec| {
            let mut leg = stores[0].legs[0].clone();
            for (p, (t, lat, lon)) in leg.points.iter_mut().zip([a, b]) {
                p.t = t;
                p.lat = lat;
                p.lon = lon;
            }
            let full = TrackStore {
                meta: stores[0].meta.clone(),
                legs: vec![leg],
            };
            let expected = full.filtered(&spec.bbox, spec.t_start, spec.t_end);
            assert_eq!(expected.legs.len(), 1, "existing filter must keep {name}");
            assert_eq!(expected.legs[0].points.len(), 2);
            let mut bounds = HashMap::new();
            include_leg_bounds(&mut bounds, &full.legs[0]);
            assert!(
                bounds[&full.legs[0].icao].overlaps(&spec),
                "the prefilter must retain the existing filter's {name}"
            );
        };
        // The existing clip treats -180 and +180 as the same meridian, including
        // constant-longitude segments and a segment touching only at its endpoint.
        for sign in [-1.0, 1.0] {
            let west = if sign < 0.0 { 179.5 } else { -180.0 };
            let spec = IngestSpec {
                bbox: BBox::new(lat - 0.01, west, lat + 0.01, west + 0.5),
                t_start: 0.0,
                t_end: 10.0,
                ..base
            };
            for end_lon in [sign * 180.0, sign * 170.0] {
                check(
                    "equivalent dateline meridian",
                    (0.0, lat, sign * 180.0),
                    (10.0, lat, end_lon),
                    spec,
                );
            }
        }
        // These probes deliberately sit one representable step outside the exact
        // endpoint. The existing clip's subtraction/division rounds them onto it.
        let just_after_one = 1.0 + f64::EPSILON;
        check(
            "rounded longitude",
            (0.0, lat, -179.0),
            (10.0, lat, 1.0),
            IngestSpec {
                bbox: BBox::new(lat - 0.01, just_after_one, lat + 0.01, 1.1),
                t_start: 0.0,
                t_end: 10.0,
                ..base
            },
        );
        check(
            "rounded latitude",
            (0.0, -89.0, lon),
            (10.0, 1.0, lon),
            IngestSpec {
                bbox: BBox::new(just_after_one, lon - 0.01, 1.1, lon + 0.01),
                t_start: 0.0,
                t_end: 10.0,
                ..base
            },
        );
        check(
            "rounded time",
            (-179.0, lat, lon),
            (1.0, lat, lon),
            IngestSpec {
                t_start: just_after_one,
                t_end: 2.0,
                ..base
            },
        );
    }

    #[test]
    fn recent_day_preflight_respects_the_requested_footprint_and_aircraft_policy() {
        let cache = local_archive_fixture_dir("recent-day-region-policy");
        let midnight = fdop_types::time::parse_iso_utc("2026-09-08").unwrap();
        let next = midnight + 86_400.0;
        let window = (midnight + 3600.0, next + 7200.0);
        let bbox = BBox::new(40.0, -74.0, 41.0, -73.0);
        let first = day_dir(&cache, (2026, 9, 8));
        let last = day_dir(&cache, (2026, 9, 9));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&last).unwrap();
        // Preflight examines names only. Store integrity is tested by fetch_window.
        for fs in ["prod", "prod+jets"] {
            std::fs::write(first.join(format!("{fs}_40_-74_41_-73.fdtrk")), []).unwrap();
        }
        let available = |jets| published_until_for_region(
            window, bbox, jets, &cache, true, next + 90_000.0,
        ).unwrap();
        std::fs::write(last.join("prod_32_-100_33_-99.fdtrk"), []).unwrap();
        assert_eq!(available(false), (next, vec!["2026-09-09".to_string()]));
        for file in ["prod_40_-74_41_-73.5.fdtrk", "staging_40_-73.5_41_-73.fdtrk"] {
            std::fs::write(last.join(file), []).unwrap();
        }
        assert_eq!(available(false).0, next, "incompatible feedsets cannot tile the area");
        std::fs::write(last.join("prod_40_-73.5_41_-73.fdtrk"), []).unwrap();
        assert_eq!(available(false), (window.1, vec![]));
        assert_eq!(available(true).0, next);
        std::fs::write(last.join("prod+jets_40_-74_41_-73.fdtrk"), []).unwrap();
        assert_eq!(available(true), (window.1, vec![]));

        let raw = last.join("raw");
        std::fs::create_dir_all(&raw).unwrap();
        let rels = [checkpoint_release(Feed::Prod, b"test archive")];
        std::fs::write(raw.join("prod+jets_40_-74_41_-73.5.fdopraw.gz"), []).unwrap();
        std::fs::write(raw.join("prod_40_-73.5_41_-73.fdopraw.gz"), []).unwrap();
        assert!(cached_main_footprint(&raw, Some(&rels), Some((bbox, false))));
        assert!(!cached_main_footprint(&raw, Some(&rels), Some((bbox, true))));
        assert!(!cached_main_footprint(&raw, Some(&[]), Some((bbox, false))));
    }

    #[test]
    fn recent_unpublished_days_are_pending() {
        let dir =
            std::env::temp_dir().join(format!("fdop-data-pending-test-{}", std::process::id()));
        let d8 = dir.join("adsb").join("2026-09-08");
        std::fs::create_dir_all(&d8).unwrap();
        std::fs::write(d8.join("prod_40.0_-74.0_41.0_-73.0.fdtrk"), b"x").unwrap();
        let t8 = fdop_types::time::parse_iso_utc("2026-09-08T00:00:00Z").unwrap();
        let day = 86_400.0;
        // 09-09 is over but young and has no archive; 09-08 is cached
        let (until, pend) = published_until(
            t8 + 3600.0,
            t8 + day + 7200.0,
            &dir,
            true,
            t8 + 2.0 * day + 3600.0,
        )
        .unwrap();
        assert_eq!(until, t8 + day);
        assert_eq!(pend, vec!["2026-09-09".to_string()]);
        // days that have not ended cannot be published, cache or not
        let (until, pend) = published_until(t8, t8 + day, &dir, true, t8 + 5.0 * 3600.0).unwrap();
        assert_eq!(until, t8);
        assert_eq!(pend.len(), 2);
        // MLAT-only remnants and directories masquerading as caches cannot
        // establish availability of the required main ADS-B catalogue.
        let mlat_dir = dir.join("optional-only");
        let mlat_day = mlat_dir.join("adsb").join("2026-09-08");
        std::fs::create_dir_all(&mlat_day).unwrap();
        std::fs::write(
            mlat_day.join("mlatonly_40.0_-74.0_41.0_-73.0.fdtrk"),
            b"optional archive marker",
        )
        .unwrap();
        let window_end = t8 + day + 7200.0;
        let now = t8 + 2.0 * day + 3600.0;
        assert_eq!(
            published_until(t8 + 3600.0, window_end, &mlat_dir, true, now).unwrap(),
            (t8, vec!["2026-09-08".to_string(), "2026-09-09".to_string()])
        );
        std::fs::create_dir_all(mlat_day.join("prod_40.0_-74.0_41.0_-73.0.fdtrk")).unwrap();
        assert_eq!(
            published_until(t8 + 3600.0, window_end, &mlat_dir, true, now)
                .unwrap()
                .0,
            t8
        );
        std::fs::write(
            mlat_day.join("staging_40.0_-74.0_41.0_-73.0.fdtrk"),
            b"main archive marker",
        )
        .unwrap();
        assert_eq!(
            published_until(t8 + 3600.0, window_end, &mlat_dir, true, now).unwrap(),
            (t8 + day, vec!["2026-09-09".to_string()])
        );
        // an old missing day is not pending: fetch_window reports it as missing
        let t1 = t8 + day + 7200.0;
        assert_eq!(
            published_until(t8, t1, &dir, true, t8 + 10.0 * day).unwrap(),
            (t1, vec![])
        );
    }
}
