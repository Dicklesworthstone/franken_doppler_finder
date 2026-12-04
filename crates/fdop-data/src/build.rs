//! Turn raw per-feed aircraft into a [`TrackStore`]: merge feeds and days per ICAO address,
//! dedupe, split legs, and reconcile geometric vs barometric heights.
//!
//! Altitude policy (reviewer item 6: never mix geom and baro within a leg uncorrected):
//! * points with a GNSS height use it (MSL via the geoid) -> `GEOM`;
//! * baro-only points get `baro + offset`, where offset = geom_msl - baro measured on the
//!   same leg: median of offsets within +-10 min, else the nearest one in time
//!   -> `BARO_CORRECTED`;
//! * legs without any GNSS height use the regional median offset (aircraft within the
//!   surrounding 3x3 one-degree cells and +-30 min) -> `BARO_CORRECTED`, else raw baro
//!   -> `BARO_RAW`.

use crate::adsblol::Feed;
use crate::ingest::{DayContext, IngestSpec, IngestStats, RawAircraft, RawPoint};
use fdop_types::engine::{EngineClass, engine_class};
use fdop_types::store::{FlightLeg, StoreMeta, TrackPoint, TrackStore, alt_src, pt_flags};
use fdop_types::time::utc_date;
use std::collections::{BTreeMap, HashMap};

/// Gap that always starts a new leg (s).
pub const LEG_GAP_S: f64 = 1800.0;
/// A readsb new-leg marker is honoured only across a gap of at least this (s): markers from
/// a second feed's leg detector must not split a continuous merged track.
pub const NEW_LEG_MIN_GAP_S: f64 = 30.0;
/// Points closer than this (s) are duplicates.
pub const DEDUPE_S: f64 = 0.05;
const LEG_OFFSET_WINDOW_S: f64 = 600.0;
const REGION_OFFSET_WINDOW_S: f64 = 1800.0;
const STORE_VERSION: u32 = 1;

#[derive(Clone, Copy)]
struct MPoint {
    p: RawPoint,
    rank: u8,
    feed_bit: u8,
}

/// An observed position takes precedence over a stale/estimated one; among equally
/// fresh reports, retain the established non-MLAT preference. Lower is better.
fn position_quality(flags: u8) -> (bool, bool) {
    (flags & pt_flags::STALE != 0, flags & pt_flags::MLAT != 0)
}

/// Keep the preferred duplicate's position and motion, but retain a complete observed
/// altitude pair if it agrees on that exact position and the shared altitude. Never
/// construct a geom-baro offset from two reports with no agreeing height in common.
fn recover_duplicate_altitude(preferred: &mut MPoint, donor: &MPoint) {
    let p = &mut preferred.p;
    let d = &donor.p;
    if p.lat != d.lat
        || p.lon != d.lon
        || d.flags & pt_flags::STALE != 0
        || !d.alt_geom_msl.is_finite()
        || !d.alt_baro_m.is_finite()
    {
        return;
    }
    let recovered = if !p.alt_geom_msl.is_finite() && p.alt_baro_m == d.alt_baro_m {
        p.alt_geom_msl = d.alt_geom_msl;
        true
    } else if !p.alt_baro_m.is_finite() && p.alt_geom_msl == d.alt_geom_msl {
        p.alt_baro_m = d.alt_baro_m;
        true
    } else {
        false
    };
    if recovered {
        // Position-source flags still describe the preferred report. The leg source
        // records the feed whose altitude evidence contributed to the correction.
        preferred.feed_bit |= donor.feed_bit;
    }
}

/// Fill only missing components from one complete observed horizontal-motion pair.
/// An available component must agree exactly; invalid reports are not treated as absent.
fn missing_duplicate_motion(preferred: (f32, f32), donor: (f32, f32)) -> Option<(f32, f32)> {
    if !(preferred.0.is_nan() || preferred.1.is_nan())
        || !(donor.0.is_finite() && donor.0 > 0.0 && donor.0 as f64 <= fdop_types::C_SOUND)
        || !donor.1.is_finite()
        || (!preferred.0.is_nan() && preferred.0 != donor.0)
        || (!preferred.1.is_nan() && preferred.1 != donor.1)
    {
        return None;
    }
    Some((
        if preferred.0.is_nan() {
            donor.0
        } else {
            preferred.0
        },
        if preferred.1.is_nan() {
            donor.1
        } else {
            preferred.1
        },
    ))
}

/// Shared evidence for independent motion components from one fresh duplicate.
fn raw_duplicate_geometry(preferred: &RawPoint, donor: &RawPoint) -> bool {
    let heights = [
        (preferred.alt_geom_msl, donor.alt_geom_msl),
        (preferred.alt_baro_m, donor.alt_baro_m),
    ];
    preferred.lat == donor.lat
        && preferred.lon == donor.lon
        && donor.flags & pt_flags::STALE == 0
        && heights.iter().any(|&(a, b)| a.is_finite() && a == b)
        && !heights
            .iter()
            .any(|&(a, b)| a.is_finite() && b.is_finite() && a != b)
}

fn raw_duplicate_motion(preferred: &RawPoint, donor: &RawPoint) -> Option<(f32, f32)> {
    if !raw_duplicate_geometry(preferred, donor) {
        return None;
    }
    missing_duplicate_motion(
        (preferred.gs_mps, preferred.track_deg),
        (donor.gs_mps, donor.track_deg),
    )
}

fn processed_duplicate_geometry(preferred: &TrackPoint, donor: &TrackPoint) -> bool {
    preferred.lat == donor.lat
        && preferred.lon == donor.lon
        && preferred.alt_m.is_finite()
        && preferred.alt_m == donor.alt_m
        && preferred.alt_src == donor.alt_src
        && donor.flags & pt_flags::STALE == 0
}

fn feed_of(label: &str) -> Feed {
    Feed::from_label(label).unwrap_or(Feed::Prod)
}

fn feed_bit(f: Feed) -> u8 {
    match f {
        Feed::Prod => 1,
        Feed::Mlatonly => 2,
        Feed::Staging => 4,
    }
}

fn source_label(bits: u8) -> String {
    let mut v = Vec::new();
    if bits & 1 != 0 {
        v.push("prod");
    }
    if bits & 4 != 0 {
        v.push("staging");
    }
    if bits & 2 != 0 {
        v.push("mlat");
    }
    v.join("+")
}

fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    let mid = v.len() / 2;
    let (_, m, _) = v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    Some(*m)
}

/// Spatio-temporal index of measured geom-baro offsets for the regional fallback.
struct OffsetIndex {
    cells: HashMap<(i32, i32), Vec<(f64, f32)>>,
    memo: std::sync::Mutex<HashMap<(i32, i32, i64), Option<f32>>>,
}

impl OffsetIndex {
    fn new(samples: Vec<(f64, f64, f64, f32)>) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<(f64, f32)>> = HashMap::new();
        for (t, lat, lon, off) in samples {
            cells
                .entry((lat.floor() as i32, lon.floor() as i32))
                .or_default()
                .push((t, off));
        }
        for v in cells.values_mut() {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        Self {
            cells,
            memo: std::sync::Mutex::new(HashMap::new()),
        }
    }

    fn query(&self, t: f64, lat: f64, lon: f64) -> Option<f32> {
        let (ci, cj, tb) = (
            lat.floor() as i32,
            lon.floor() as i32,
            (t / 300.0).floor() as i64,
        );
        if let Some(v) = self
            .memo
            .lock()
            .ok()
            .and_then(|m| m.get(&(ci, cj, tb)).copied())
        {
            return v;
        }
        let tc = (tb as f64 + 0.5) * 300.0;
        let mut vals: Vec<f32> = Vec::new();
        for di in -1..=1 {
            for dj in -1..=1 {
                if let Some(v) = self.cells.get(&(ci + di, cj + dj)) {
                    let lo = v.partition_point(|x| x.0 < tc - REGION_OFFSET_WINDOW_S);
                    let hi = v.partition_point(|x| x.0 <= tc + REGION_OFFSET_WINDOW_S);
                    let slice = &v[lo..hi];
                    let step = (slice.len() / 400).max(1);
                    vals.extend(slice.iter().step_by(step).map(|x| x.1));
                }
            }
        }
        let r = median(&mut vals);
        if let Ok(mut m) = self.memo.lock() {
            m.insert((ci, cj, tb), r);
        }
        r
    }
}

struct LegDraft {
    icao: String,
    reg: String,
    typ: String,
    engine: EngineClass,
    feeds: u8,
    pts: Vec<MPoint>,
}

/// Union only uninterrupted retained runs. An overlapping run from another feed
/// can supply real reports through a cut; two isolated endpoints cannot do so.
#[derive(Clone, Copy)]
struct RetainedRun {
    start: f64,
    end: f64,
    clipped_before: bool,
    clipped_after: bool,
}

fn retained_coverage(group: &[RawAircraft]) -> Vec<RetainedRun> {
    let mut runs = Vec::new();
    for air in group {
        let Some(first) = air.points.first() else {
            continue;
        };
        let mut run = RetainedRun {
            start: first.t,
            end: first.t,
            clipped_before: first.retained_break,
            clipped_after: first.retained_end,
        };
        for p in &air.points[1..] {
            if p.retained_break || p.t < run.end {
                runs.push(run);
                run = RetainedRun {
                    start: p.t,
                    end: p.t,
                    clipped_before: p.retained_break,
                    clipped_after: p.retained_end,
                };
            } else {
                run.end = p.t;
                run.clipped_after = p.retained_end;
            }
        }
        runs.push(run);
    }
    runs.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut coverage: Vec<RetainedRun> = Vec::new();
    for run in runs {
        if let Some(last) = coverage.last_mut()
            && (run.start <= last.end || (!last.clipped_after && !run.clipped_before))
        {
            if run.start == last.start {
                last.clipped_before &= run.clipped_before;
            }
            if run.end > last.end {
                last.end = run.end;
                last.clipped_after = run.clipped_after;
            } else if run.end == last.end {
                last.clipped_after &= run.clipped_after;
            }
        } else {
            coverage.push(run);
        }
    }
    coverage
}

/// A gap is checked only when it is at least NEW_LEG_MIN_GAP_S long. Ground
/// observations no farther apart than that can therefore be represented by
/// their first/last event without changing whether any checked gap contains one.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct BoundaryEvents {
    pub(crate) ground: Vec<(f64, f64)>,
    pub(crate) new_leg: Vec<f64>,
}

impl BoundaryEvents {
    pub(crate) fn push(&mut self, t: f64, ground: bool) {
        if ground {
            if let Some(last) = self.ground.last_mut()
                && t >= last.1
                && t - last.1 <= NEW_LEG_MIN_GAP_S
            {
                last.1 = t;
            } else {
                self.ground.push((t, t));
            }
        } else {
            self.new_leg.push(t);
        }
    }

    pub(crate) fn normalize(&mut self) {
        self.new_leg.retain(|t| t.is_finite());
        self.new_leg.sort_by(f64::total_cmp);
        self.new_leg.dedup();
        self.ground
            .retain(|(a, b)| a.is_finite() && b.is_finite() && a <= b);
        self.ground.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut compact: Vec<(f64, f64)> = Vec::new();
        for &(start, end) in &self.ground {
            if let Some(last) = compact.last_mut()
                && start - last.1 <= NEW_LEG_MIN_GAP_S
            {
                last.1 = last.1.max(end);
            } else {
                compact.push((start, end));
            }
        }
        self.ground = compact;
    }

    fn between(&self, a: f64, b: f64) -> bool {
        debug_assert!(b - a >= NEW_LEG_MIN_GAP_S);
        let ground = self.ground.partition_point(|x| x.1 < a);
        let airborne = self.new_leg.partition_point(|t| *t <= a);
        self.ground.get(ground).is_some_and(|x| x.0 <= b)
            || self.new_leg.get(airborne).is_some_and(|t| *t <= b)
    }

    fn remap_duplicates(&mut self, duplicate_times: &HashMap<u64, f64>) {
        for t in &mut self.new_leg {
            while let Some(&retained_t) = duplicate_times.get(&t.to_bits()) {
                *t = retained_t;
            }
        }
        self.normalize();
    }
}

type LegBoundaries = BTreeMap<String, BoundaryEvents>;

/// Keep the compact point hints for consumers, but retain exact event timestamps
/// in metadata: a different feed can insert reports on either side of an event.
fn mark_boundaries(points: &mut [TrackPoint], boundaries: &BoundaryEvents) {
    for p in points.iter_mut() {
        p.flags &= !(pt_flags::NEW_LEG | pt_flags::NEW_LEG_AFTER);
    }
    for i in 1..points.len() {
        if points[i].t - points[i - 1].t >= NEW_LEG_MIN_GAP_S
            && boundaries.between(points[i - 1].t, points[i].t)
        {
            points[i - 1].flags |= pt_flags::NEW_LEG_AFTER;
            points[i].flags |= pt_flags::NEW_LEG;
        }
    }
    if let Some(first) = points.first_mut()
        && (boundaries.ground.first().is_some_and(|b| b.0 <= first.t)
            || boundaries.new_leg.first().is_some_and(|t| *t <= first.t))
    {
        first.flags |= pt_flags::NEW_LEG;
    }
    if let Some(last) = points.last_mut()
        && (boundaries.ground.last().is_some_and(|b| b.1 >= last.t)
            || boundaries.new_leg.last().is_some_and(|t| *t > last.t))
    {
        last.flags |= pt_flags::NEW_LEG_AFTER;
    }
}

/// Merge raw aircraft from any number of ingests (feeds, days) into a store.
pub fn build_store(
    parts: Vec<(Vec<RawAircraft>, IngestStats)>,
    spec: &IngestSpec,
    sources: Vec<String>,
) -> TrackStore {
    build_store_inner(parts, spec, sources, None)
}

pub(crate) fn build_day_store(
    parts: Vec<(Vec<RawAircraft>, IngestStats)>,
    spec: &IngestSpec,
    sources: Vec<String>,
    context: DayContext,
) -> TrackStore {
    build_store_inner(parts, spec, sources, Some(context))
}

fn build_store_inner(
    parts: Vec<(Vec<RawAircraft>, IngestStats)>,
    spec: &IngestSpec,
    sources: Vec<String>,
    context: Option<DayContext>,
) -> TrackStore {
    let mut stats = IngestStats::default();
    let mut by_icao: BTreeMap<String, Vec<RawAircraft>> = BTreeMap::new();
    for (air, st) in parts {
        stats.add(&st);
        for a in air {
            by_icao.entry(a.icao.clone()).or_default().push(a);
        }
    }
    let mut merges = 0u64;
    let mut dedup_dropped = 0u64;
    let mut jets_late = 0u64;
    let mut drafts: Vec<LegDraft> = Vec::new();
    let mut leg_boundaries = LegBoundaries::new();
    for (icao, mut group) in by_icao {
        if group.len() > 1 {
            merges += 1;
        }
        group.sort_by_key(|a| feed_of(&a.feed).rank());
        // Recover a recognized designator from another airborne source when the
        // preferred feed's type is unknown, retaining feed order among known types.
        let typ = group
            .iter()
            .filter(|a| !a.points.is_empty())
            .map(|a| a.typ.as_str())
            .filter(|t| !t.is_empty())
            .min_by_key(|t| engine_class(t) == EngineClass::Unknown)
            .unwrap_or("")
            .to_string();
        let reg = group
            .iter()
            .filter(|a| !a.points.is_empty())
            .map(|a| a.reg.as_str())
            .find(|t| !t.is_empty())
            .unwrap_or("")
            .to_string();
        let engine = if typ.is_empty() {
            EngineClass::Unknown
        } else {
            engine_class(&typ)
        };
        if engine == EngineClass::Jet && !spec.include_jets {
            jets_late += 1;
            continue;
        }
        if engine == EngineClass::Unknown && !spec.keep_unknown {
            continue;
        }
        let coverage = retained_coverage(&group);
        let mut boundaries = BoundaryEvents::default();
        for a in &group {
            boundaries.ground.extend(&a.leg_boundaries.ground);
            boundaries.new_leg.extend(&a.leg_boundaries.new_leg);
        }
        boundaries.normalize();
        let mut pts: Vec<MPoint> = Vec::new();
        for a in &group {
            let f = feed_of(&a.feed);
            pts.extend(a.points.iter().map(|p| MPoint {
                p: *p,
                rank: f.rank(),
                feed_bit: feed_bit(f),
            }));
        }
        pts.sort_by(|a, b| a.p.t.total_cmp(&b.p.t).then(a.rank.cmp(&b.rank)));
        let mut dd: Vec<MPoint> = Vec::with_capacity(pts.len());
        let mut duplicate_ends = Vec::with_capacity(pts.len());
        let mut duplicate_times = HashMap::new();
        for (i, &q) in pts.iter().enumerate() {
            if let Some(last) = dd.last_mut()
                && (q.p.t - last.p.t).abs() < DEDUPE_S
            {
                *duplicate_ends.last_mut().unwrap() = i + 1;
                dedup_dropped += 1;
                if q.rank < last.rank {
                    if last.p.t != q.p.t {
                        duplicate_times.insert(last.p.t.to_bits(), q.p.t);
                    }
                    let previous = *last;
                    *last = q;
                    last.p.new_leg |= previous.p.new_leg;
                    recover_duplicate_altitude(last, &previous);
                } else {
                    if q.p.t != last.p.t {
                        duplicate_times.insert(q.p.t.to_bits(), last.p.t);
                    }
                    last.p.new_leg |= q.p.new_leg;
                    recover_duplicate_altitude(last, &q);
                }
                continue;
            }
            dd.push(q);
            duplicate_ends.push(i + 1);
        }
        boundaries.remap_duplicates(&duplicate_times);
        // Keep the established rank-driven duplicate groups: choosing a better
        // position must not extend a group through another nearby report. Once a
        // group is fixed, freshness and then non-MLAT position quality precede feed rank.
        let mut duplicate_start = 0;
        let mut preferred_times = HashMap::new();
        for (q, duplicate_end) in dd.iter_mut().zip(duplicate_ends) {
            let duplicates = &pts[duplicate_start..duplicate_end];
            duplicate_start = duplicate_end;
            if let Some(&preferred) = duplicates
                .iter()
                .filter(|p| position_quality(p.p.flags) < position_quality(q.p.flags))
                .min_by_key(|p| (position_quality(p.p.flags), p.rank))
            {
                let original = *q;
                *q = preferred;
                q.p.new_leg |= original.p.new_leg;
                recover_duplicate_altitude(q, &original);
                for donor in duplicates {
                    recover_duplicate_altitude(q, donor);
                }
                if q.p.t != original.p.t {
                    preferred_times.insert(original.p.t.to_bits(), q.p.t);
                }
            }
            // Select motion only after the original duplicate interval and preferred
            // position are fixed. Retain one complete agreeing observation, prioritised
            // by the same feed order; two incomplete donors cannot manufacture a pair.
            if (q.p.gs_mps.is_nan() || q.p.track_deg.is_nan())
                && let Some((donor, motion)) = duplicates
                    .iter()
                    .filter_map(|donor| raw_duplicate_motion(&q.p, &donor.p).map(|m| (donor, m)))
                    .min_by_key(|(donor, _)| donor.rank)
            {
                (q.p.gs_mps, q.p.track_deg) = motion;
                q.feed_bit |= donor.feed_bit;
            }
            // Climb rate is an independent observed component. Keep it even when
            // the preferred horizontal pair was already complete; downstream track
            // construction retains its existing motion checks.
            if q.p.vrate_mps.is_nan()
                && let Some(donor) = duplicates
                    .iter()
                    .filter(|donor| {
                        raw_duplicate_geometry(&q.p, &donor.p) && donor.p.vrate_mps.is_finite()
                    })
                    .min_by_key(|donor| donor.rank)
            {
                q.p.vrate_mps = donor.p.vrate_mps;
                q.feed_bit |= donor.feed_bit;
            }
        }
        // Resolve the original remaps first, then the quality replacements. Combining
        // both maps could cycle when the final choice was an earlier discarded report.
        boundaries.remap_duplicates(&preferred_times);
        // split into legs
        let mut cur: Vec<MPoint> = Vec::new();
        let flush = |cur: &mut Vec<MPoint>, drafts: &mut Vec<LegDraft>| {
            // A lone midnight report can become a usable segment with the next
            // archive's report. Final filtering still requires at least two.
            if cur.len() >= 2 || (context.is_some() && !cur.is_empty()) {
                let feeds = cur.iter().fold(0u8, |b, q| b | q.feed_bit);
                drafts.push(LegDraft {
                    icao: icao.clone(),
                    reg: reg.clone(),
                    typ: typ.clone(),
                    engine,
                    feeds,
                    pts: std::mem::take(cur),
                });
            } else {
                cur.clear();
            }
        };
        let mut component = 0;
        let components: Vec<_> = dd
            .iter()
            .map(|q| {
                while component + 1 < coverage.len() && q.p.t > coverage[component].end {
                    component += 1;
                }
                component
            })
            .collect();
        for i in 0..dd.len() {
            let run = coverage[components[i]];
            dd[i].p.retained_break =
                run.clipped_before && (i == 0 || components[i - 1] != components[i]);
            dd[i].p.retained_end =
                run.clipped_after && (i + 1 == dd.len() || components[i + 1] != components[i]);
        }
        component = 0;
        for (q, next_component) in dd.into_iter().zip(components) {
            let previous_component = component;
            component = next_component;
            if let Some(last) = cur.last() {
                let gap = q.p.t - last.p.t;
                if component != previous_component
                    || gap > LEG_GAP_S
                    || (gap >= NEW_LEG_MIN_GAP_S && boundaries.between(last.p.t, q.p.t))
                {
                    flush(&mut cur, &mut drafts);
                }
            }
            cur.push(q);
        }
        flush(&mut cur, &mut drafts);
        leg_boundaries.insert(icao, boundaries);
    }

    // regional offset samples from every leg
    let samples: Vec<(f64, f64, f64, f32)> = drafts
        .iter()
        .flat_map(|d| d.pts.iter())
        .filter(|q| q.p.alt_geom_msl.is_finite() && q.p.alt_baro_m.is_finite())
        .map(|q| (q.p.t, q.p.lat, q.p.lon, q.p.alt_geom_msl - q.p.alt_baro_m))
        .collect();
    let region = OffsetIndex::new(samples);

    let (mut n_geom, mut n_corr, mut n_raw) = (0u64, 0u64, 0u64);
    let mut legs: Vec<FlightLeg> = Vec::with_capacity(drafts.len());
    let mut leg_no: HashMap<String, u32> = HashMap::new();
    let mut seen_keys: HashMap<String, u32> = HashMap::new();
    let mut key_collisions = 0u64;
    for d in drafts {
        let offs: Vec<(f64, f32)> = d
            .pts
            .iter()
            .filter(|q| q.p.alt_geom_msl.is_finite() && q.p.alt_baro_m.is_finite())
            .map(|q| (q.p.t, q.p.alt_geom_msl - q.p.alt_baro_m))
            .collect();
        let mut points = Vec::with_capacity(d.pts.len());
        for q in &d.pts {
            let p = &q.p;
            let (alt, src) = if p.alt_geom_msl.is_finite() {
                n_geom += 1;
                (p.alt_geom_msl, alt_src::GEOM)
            } else {
                let leg_off = if offs.is_empty() {
                    None
                } else {
                    let lo = offs.partition_point(|x| x.0 < p.t - LEG_OFFSET_WINDOW_S);
                    let hi = offs.partition_point(|x| x.0 <= p.t + LEG_OFFSET_WINDOW_S);
                    if hi > lo {
                        let mut v: Vec<f32> = offs[lo..hi].iter().map(|x| x.1).collect();
                        median(&mut v)
                    } else {
                        offs.iter()
                            .min_by(|a, b| (a.0 - p.t).abs().total_cmp(&(b.0 - p.t).abs()))
                            .map(|x| x.1)
                    }
                };
                match leg_off.or_else(|| region.query(p.t, p.lat, p.lon)) {
                    Some(o) => {
                        n_corr += 1;
                        (p.alt_baro_m + o, alt_src::BARO_CORRECTED)
                    }
                    None => {
                        n_raw += 1;
                        (p.alt_baro_m, alt_src::BARO_RAW)
                    }
                }
            };
            points.push(TrackPoint {
                t: p.t,
                lat: p.lat,
                lon: p.lon,
                alt_m: alt,
                gs_mps: p.gs_mps,
                track_deg: p.track_deg,
                vrate_mps: p.vrate_mps,
                alt_src: src,
                flags: (p.flags & (pt_flags::MLAT | pt_flags::TISB | pt_flags::STALE))
                    | if p.retained_break {
                        pt_flags::CLIPPED_BEFORE
                    } else {
                        0
                    }
                    | if p.retained_end {
                        pt_flags::CLIPPED_AFTER
                    } else {
                        0
                    },
            });
        }
        mark_boundaries(&mut points, &leg_boundaries[&d.icao]);
        let n = leg_no.entry(d.icao.clone()).or_insert(0);
        let (y, m, dd) = utc_date(points[0].t);
        let mut key = format!("{}_{y:04}{m:02}{dd:02}_{n}", d.icao);
        *n += 1;
        let c = seen_keys.entry(key.clone()).or_insert(0);
        if *c > 0 {
            key_collisions += 1;
            key = format!("{key}~{c}");
        }
        *c += 1;
        legs.push(FlightLeg {
            key,
            icao: d.icao,
            reg: d.reg,
            typ: d.typ,
            source: source_label(d.feeds),
            engine: d.engine,
            points,
        });
    }
    legs.sort_by(|a, b| a.t0().total_cmp(&b.t0()).then_with(|| a.key.cmp(&b.key)));
    let n_points: u64 = legs.iter().map(|l| l.points.len() as u64).sum();
    let mut meta = StoreMeta {
        version: STORE_VERSION,
        bbox: spec.bbox,
        t_start: spec.t_start,
        t_end: spec.t_end,
        geoid_n_m: spec.geoid_n_m,
        sources,
        stats: serde_json::json!({
            "files": stats.members,
            "bytes": stats.bytes,
            "parse_errors": stats.parse_errors,
            "aircraft_overlap": stats.aircraft_overlap,
            "jets_dropped": stats.jets_dropped + jets_late,
            "include_jets": spec.include_jets,
            "unknown_kept": stats.unknown_kept,
            "unknown_dropped": stats.unknown_dropped,
            "mixed_kept": stats.mixed_kept,
            "aircraft_kept": stats.kept_aircraft,
            "legs": legs.len(),
            "points": n_points,
            "alt_geom": n_geom,
            "baro_corrected": n_corr,
            "baro_raw": n_raw,
            "feed_merges": merges,
            "dedup_dropped": dedup_dropped,
            "key_collisions": key_collisions,
            "leg_boundaries": leg_boundaries,
        }),
        created_unix: crate::now_unix(),
    };
    if let Some(context) = context {
        meta.stats["midnight_context"] = serde_json::json!(context);
    }
    TrackStore { meta, legs }
}

/// Bookkeeping allocated only for an actual cross-store join. Keep each original point's
/// unambiguous feed before combining the leg-level source labels; mixed sources stay unknown.
struct StoreMerge {
    anchors: Vec<usize>,
    feed_ranks: Vec<Option<u8>>,
}

/// Original retained legs, before duplicate selection removes their clipping hints.
/// Only regional unions need these: a donor's complete span can prove coverage
/// through another region's excursion, while a merged envelope alone cannot.
struct RegionalSpan {
    store: usize,
    points: std::ops::Range<usize>,
}

struct StoreGroup {
    stores: Vec<usize>,
    leg: FlightLeg,
    merge: Option<StoreMerge>,
    regional_spans: Vec<RegionalSpan>,
}

fn regional_identity_agrees(a: &FlightLeg, b: &FlightLeg) -> bool {
    (a.reg.is_empty() || b.reg.is_empty() || a.reg == b.reg)
        && (a.engine == EngineClass::Unknown || b.engine == EngineClass::Unknown || a.typ == b.typ)
}

fn regional_rejoin(
    store: usize,
    incoming: &FlightLeg,
    group: &FlightLeg,
    spans: &[RegionalSpan],
    boundaries: &BoundaryEvents,
) -> bool {
    let Some(previous) = spans.iter().rev().find(|span| span.store == store) else {
        return false;
    };
    let (Some(before), Some(after)) = (
        group.points[previous.points.clone()].last(),
        incoming.points.first(),
    ) else {
        return false;
    };
    let gap = after.t - before.t;
    if !gap.is_finite()
        || gap <= 0.0
        || ![before.lat, before.lon, after.lat, after.lon]
            .into_iter()
            .all(f64::is_finite)
        || before.flags & pt_flags::CLIPPED_AFTER == 0
        || after.flags & pt_flags::CLIPPED_BEFORE == 0
        || (gap >= NEW_LEG_MIN_GAP_S && boundaries.between(before.t, after.t))
    {
        return false;
    }
    let witnessed = |points: &[TrackPoint], point: &TrackPoint| {
        if point.flags & pt_flags::STALE != 0 {
            return false;
        }
        let start = points.partition_point(|p| p.t < point.t - DEDUPE_S);
        points[start..]
            .iter()
            .take_while(|p| p.t - point.t < DEDUPE_S)
            .any(|p| {
                (p.t - point.t).abs() < DEDUPE_S
                    && p.flags & pt_flags::STALE == 0
                    && p.lat == point.lat
                    && p.lon == point.lon
            })
    };
    spans.iter().filter(|span| span.store != store).any(|span| {
        let points = &group.points[span.points.clone()];
        points
            .first()
            .is_some_and(|p| p.t.is_finite() && p.t <= before.t)
            && points
                .last()
                .is_some_and(|p| p.t.is_finite() && p.t >= after.t)
            && witnessed(points, before)
            && witnessed(points, after)
    })
}

/// Prefer fresh reports inside the surviving original duplicate intervals, then non-MLAT
/// positions and the established feed preference when both origins are known. A mixed/unknown origin supplies
/// no feed tie-break. Keep the exact legacy representative when quality ties: a report
/// discarded during an earlier merge must not reappear merely because a later store shifts
/// the interval anchors. Raw points and their origins stay append-only until this pass.
fn dedupe_store_points(
    points: Vec<TrackPoint>,
    merge: StoreMerge,
    duplicate_times: &mut HashMap<u64, f64>,
) -> Vec<TrackPoint> {
    let StoreMerge {
        mut anchors,
        feed_ranks,
    } = merge;
    let mut kept: Vec<TrackPoint> = anchors.iter().map(|&i| points[i]).collect();
    let kept_ranks: Vec<_> = anchors.iter().map(|&i| feed_ranks[i]).collect();
    // Reuse the original index allocation to sort reports without separating any point
    // from its originating feed. Feed rank never changes the original duplicate intervals.
    anchors.clear();
    anchors.extend(0..points.len());
    anchors.sort_by(|&i, &j| {
        let (a, b) = (&points[i], &points[j]);
        a.t.total_cmp(&b.t)
            .then((a.flags & pt_flags::MLAT).cmp(&(b.flags & pt_flags::MLAT)))
    });
    let mut next = 0;
    for (preferred, mut preferred_rank) in kept.iter_mut().zip(kept_ranks) {
        let group_start = preferred.t;
        // Some reports were already discarded before a later store changed the anchors.
        // They remain discarded unless they belong to a surviving original interval.
        while next < anchors.len() && points[anchors[next]].t.total_cmp(&group_start).is_lt() {
            next += 1;
        }
        let first = next;
        while next < anchors.len() && (points[anchors[next]].t - group_start).abs() < DEDUPE_S {
            let i = anchors[next];
            next += 1;
            let p = points[i];
            let boundary =
                (preferred.flags | p.flags) & (pt_flags::NEW_LEG | pt_flags::NEW_LEG_AFTER);
            let clipped =
                (preferred.flags & p.flags) & (pt_flags::CLIPPED_BEFORE | pt_flags::CLIPPED_AFTER);
            let quality = position_quality(p.flags).cmp(&position_quality(preferred.flags));
            let better_feed = match (feed_ranks[i], preferred_rank) {
                (Some(candidate), Some(current)) => candidate < current,
                _ => false,
            };
            if quality.is_lt() || (quality.is_eq() && better_feed) {
                *preferred = p;
                preferred_rank = feed_ranks[i];
            }
            preferred.flags = (preferred.flags
                & !(pt_flags::CLIPPED_BEFORE | pt_flags::CLIPPED_AFTER))
                | boundary
                | clipped;
        }
        // Resolve timestamps only after the survivor is final. Two reports can
        // share a timestamp but differ in quality: an initially rejected time can
        // later win, so recording each intermediate choice could create a cycle.
        // Boundaries follow the actual surviving report in one step.
        for &i in &anchors[first..next] {
            let t = points[i].t;
            if t != preferred.t {
                duplicate_times.insert(t.to_bits(), preferred.t);
            }
        }
        if preferred.gs_mps.is_nan() || preferred.track_deg.is_nan() {
            let mut best: Option<(Option<u8>, (f32, f32))> = None;
            for &i in &anchors[first..next] {
                let donor = &points[i];
                if !processed_duplicate_geometry(preferred, donor) {
                    continue;
                }
                if let Some(motion) = missing_duplicate_motion(
                    (preferred.gs_mps, preferred.track_deg),
                    (donor.gs_mps, donor.track_deg),
                ) && best.is_none_or(|(rank, _)| match (feed_ranks[i], rank) {
                    (Some(candidate), Some(current)) => candidate < current,
                    _ => false,
                }) {
                    best = Some((feed_ranks[i], motion));
                }
            }
            if let Some((_, motion)) = best {
                (preferred.gs_mps, preferred.track_deg) = motion;
            }
        }
        if preferred.vrate_mps.is_nan() {
            let mut best: Option<usize> = None;
            for &i in &anchors[first..next] {
                let donor = &points[i];
                if processed_duplicate_geometry(preferred, donor)
                    && donor.vrate_mps.is_finite()
                    && best.is_none_or(|j| match (feed_ranks[i], feed_ranks[j]) {
                        (Some(candidate), Some(current)) => candidate < current,
                        _ => false,
                    })
                {
                    best = Some(i);
                }
            }
            if let Some(i) = best {
                preferred.vrate_mps = points[i].vrate_mps;
            }
        }
    }
    kept
}

/// Merge stores (e.g. consecutive UTC days). Legs of the same aircraft from DIFFERENT stores
/// are joined when they overlap in time or the gap is <= `join_gap_s` (a flight crossing
/// midnight UTC); legs from the same store are never joined. Duplicate instants (< 0.05 s)
/// prefer fresh over stale/estimated positions, then non-MLAT points, then prod/staging over
/// mlat when both original feeds are unambiguous. Keys are re-assigned `{icao}_{YYYYMMDD}_{n}`.
pub fn merge_stores(stores: Vec<TrackStore>, join_gap_s: f64) -> TrackStore {
    merge_stores_inner(stores, join_gap_s, false)
}

/// Reconcile certified views of the same release. Only independently witnessed
/// retained coverage can bridge repeated visits from one input region.
pub(crate) fn merge_regional_stores(stores: Vec<TrackStore>, join_gap_s: f64) -> TrackStore {
    merge_stores_inner(stores, join_gap_s, true)
}

fn merge_stores_inner(stores: Vec<TrackStore>, join_gap_s: f64, regional: bool) -> TrackStore {
    let mut meta = match stores.first() {
        Some(s) => s.meta.clone(),
        None => {
            return TrackStore {
                meta: StoreMeta {
                    version: STORE_VERSION,
                    bbox: fdop_types::BBox::new(0.0, 0.0, 0.0, 0.0),
                    t_start: 0.0,
                    t_end: 0.0,
                    geoid_n_m: 0.0,
                    sources: vec![],
                    stats: serde_json::json!({}),
                    created_unix: crate::now_unix(),
                },
                legs: vec![],
            };
        }
    };
    let mut per_store_stats = Vec::new();
    let mut contexts = Vec::new();
    let mut leg_boundaries = LegBoundaries::new();
    let mut by_icao: BTreeMap<String, Vec<(usize, FlightLeg)>> = BTreeMap::new();
    for (si, s) in stores.into_iter().enumerate() {
        contexts.push(DayContext::from_stats(&s.meta.stats));
        let stored_boundaries: LegBoundaries = s
            .meta
            .stats
            .get("leg_boundaries")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        for (icao, boundaries) in &stored_boundaries {
            let all = leg_boundaries.entry(icao.clone()).or_default();
            all.ground.extend(&boundaries.ground);
            all.new_leg.extend(&boundaries.new_leg);
        }
        if si > 0 {
            meta.bbox = meta.bbox.union(&s.meta.bbox);
            meta.t_start = meta.t_start.min(s.meta.t_start);
            meta.t_end = meta.t_end.max(s.meta.t_end);
            for src in &s.meta.sources {
                if !meta.sources.contains(src) {
                    meta.sources.push(src.clone());
                }
            }
        }
        per_store_stats.push(s.meta.stats.clone());
        for l in s.legs {
            if !stored_boundaries.contains_key(&l.icao) {
                let boundaries = leg_boundaries.entry(l.icao.clone()).or_default();
                for p in &l.points {
                    if p.flags & pt_flags::NEW_LEG != 0 {
                        boundaries.push(p.t, false);
                    }
                    if p.flags & pt_flags::NEW_LEG_AFTER != 0 {
                        boundaries.push(p.t, true);
                    }
                }
            }
            by_icao.entry(l.icao.clone()).or_default().push((si, l));
        }
    }
    for boundaries in leg_boundaries.values_mut() {
        boundaries.normalize();
    }
    let mut joins = 0u64;
    let mut out: Vec<FlightLeg> = Vec::new();
    for (icao, mut legs) in by_icao {
        let boundaries = leg_boundaries.get_mut(&icao).unwrap();
        legs.sort_by(|a, b| a.1.t0().total_cmp(&b.1.t0()));
        // Allocate bookkeeping only for an actual join. It preserves the old join boundaries,
        // duplicate groups and exact-timestamp payloads while raw points stay available for
        // quality selection. An unjoined leg keeps its original allocation and skips this pass.
        let mut groups: Vec<StoreGroup> = Vec::new();
        for (si, l) in legs {
            if let Some(StoreGroup {
                stores: ids,
                leg: g,
                merge,
                regional_spans: spans,
            }) = groups.last_mut()
            {
                let last_t = merge.as_ref().map_or_else(
                    || g.t1(),
                    |m| m.anchors.last().map_or(f64::NAN, |&i| g.points[i].t),
                );
                let overlap_or_close = l.t0() <= last_t + join_gap_s;
                let gap = l.t0() - last_t;
                let new_leg = gap >= NEW_LEG_MIN_GAP_S && boundaries.between(last_t, l.t0());
                let clipped_end = g
                    .points
                    .iter()
                    .filter(|p| p.t >= last_t && p.t - last_t < DEDUPE_S)
                    .all(|p| p.flags & pt_flags::CLIPPED_AFTER != 0);
                let clipped_start = l
                    .points
                    .first()
                    .is_some_and(|p| p.flags & pt_flags::CLIPPED_BEFORE != 0);
                // Natural source endpoints retain the established gap policy.
                // A gap created by pruning needs proof that both archives kept
                // the closest reports at the UTC seam; absent proof never
                // overrides an explicit cut (including re-filtered stores).
                let covered_gap = gap <= 0.0
                    || !(clipped_end || clipped_start)
                    || match contexts[si] {
                        Some(context) if ids.iter().all(|&id| contexts[id].is_some()) => {
                            context.covers(last_t, l.t0())
                                && ids.iter().any(|&id| {
                                    contexts[id].is_some_and(|c| c.covers(last_t, l.t0()))
                                })
                        }
                        _ => false,
                    };
                let seen = ids.contains(&si);
                let can_rejoin =
                    regional && seen && gap <= 0.0 && regional_rejoin(si, &l, g, spans, boundaries);
                if overlap_or_close
                    && !new_leg
                    && covered_gap
                    && (!regional || regional_identity_agrees(g, &l))
                    && (!seen || can_rejoin)
                {
                    joins += 1;
                    if !seen {
                        ids.push(si);
                    }
                    let previous_len = g.points.len();
                    if regional {
                        spans.push(RegionalSpan {
                            store: si,
                            points: previous_len..previous_len + l.points.len(),
                        });
                    }
                    let merge = merge.get_or_insert_with(|| StoreMerge {
                        anchors: (0..previous_len).collect(),
                        feed_ranks: vec![Feed::from_label(&g.source).map(Feed::rank); previous_len],
                    });
                    merge.feed_ranks.extend(std::iter::repeat_n(
                        Feed::from_label(&l.source).map(Feed::rank),
                        l.points.len(),
                    ));
                    g.points.extend(l.points);
                    merge.anchors.extend(previous_len..g.points.len());
                    merge.anchors.sort_by(|&i, &j| {
                        let (a, b) = (&g.points[i], &g.points[j]);
                        a.t.total_cmp(&b.t)
                            .then((a.flags & pt_flags::MLAT).cmp(&(b.flags & pt_flags::MLAT)))
                    });
                    merge
                        .anchors
                        .dedup_by(|b, a| (g.points[*b].t - g.points[*a].t).abs() < DEDUPE_S);
                    // An unrecognized designator is no stronger than a missing one.
                    // Prefer a recognized adjoining-day type without changing the
                    // first recognized type's precedence over another known type.
                    if g.typ.is_empty()
                        || (g.engine == EngineClass::Unknown && l.engine != EngineClass::Unknown)
                    {
                        g.typ = l.typ.clone();
                        g.engine = l.engine;
                    }
                    if g.reg.is_empty() {
                        g.reg = l.reg.clone();
                    }
                    for part in l.source.split('+') {
                        if !g.source.split('+').any(|x| x == part) {
                            g.source = format!("{}+{part}", g.source);
                        }
                    }
                    continue;
                }
            }
            let spans = if regional {
                vec![RegionalSpan {
                    store: si,
                    points: 0..l.points.len(),
                }]
            } else {
                Vec::new()
            };
            groups.push(StoreGroup {
                stores: vec![si],
                leg: l,
                merge: None,
                regional_spans: spans,
            });
        }
        let mut n = 0;
        for StoreGroup {
            leg: mut g, merge, ..
        } in groups
        {
            if let Some(merge) = merge {
                let mut duplicate_times = HashMap::new();
                g.points =
                    dedupe_store_points(std::mem::take(&mut g.points), merge, &mut duplicate_times);
                boundaries.remap_duplicates(&duplicate_times);
            }
            mark_boundaries(&mut g.points, boundaries);
            // An overlapping archive may reveal a real break inside the merged
            // span. Preserve it even when its duplicate position lost on quality.
            let mut pending = Some(g);
            while let Some(mut part) = pending.take() {
                if let Some(cut) = part.points.windows(2).position(|p| {
                    p[1].t - p[0].t >= NEW_LEG_MIN_GAP_S && boundaries.between(p[0].t, p[1].t)
                }) {
                    let tail = part.points.split_off(cut + 1);
                    pending = Some(FlightLeg {
                        key: String::new(),
                        icao: part.icao.clone(),
                        reg: part.reg.clone(),
                        typ: part.typ.clone(),
                        source: part.source.clone(),
                        engine: part.engine,
                        points: tail,
                    });
                }
                let (y, m, d) = utc_date(part.t0());
                part.key = format!("{icao}_{y:04}{m:02}{d:02}_{n}");
                n += 1;
                out.push(part);
            }
        }
    }
    out.sort_by(|a, b| a.t0().total_cmp(&b.t0()).then_with(|| a.key.cmp(&b.key)));
    let n_points: usize = out.iter().map(|l| l.points.len()).sum();
    meta.stats = serde_json::json!({
        "legs": out.len(),
        "points": n_points,
        "cross_store_joins": joins,
        "parts": per_store_stats,
        "leg_boundaries": leg_boundaries,
    });
    meta.created_unix = crate::now_unix();
    TrackStore { meta, legs: out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::ingest_reader;
    use crate::ingest::tests::{T0, gz, pc12_json, spec, tar_of};

    fn seam_spec(day: f64) -> IngestSpec {
        IngestSpec {
            bbox: fdop_types::BBox::new(0.0, 0.0, 0.1, 0.1),
            t_start: day - 3600.0,
            t_end: day + 86_400.0 + 3600.0,
            geoid_n_m: 0.0,
            keep_unknown: true,
            include_jets: false,
        }
    }

    fn seam_row(t: f64, lon: f64) -> serde_json::Value {
        serde_json::json!([
            t,
            0.05,
            lon,
            4000,
            200,
            90,
            0,
            0,
            null,
            "adsb_icao",
            4100,
            0
        ])
    }

    fn seam_tar(base: f64, rows: &[serde_json::Value]) -> Vec<u8> {
        let json = serde_json::json!({"icao":"000001", "t":"PC12", "timestamp":base, "trace":rows});
        tar_of(&[("trace_full_000001.json", gz(&json.to_string()))])
    }

    fn seam_part(
        day: f64,
        base: f64,
        feed: &str,
        rows: &[serde_json::Value],
    ) -> (Vec<RawAircraft>, IngestStats) {
        crate::ingest::ingest_day_reader(
            std::io::Cursor::new(seam_tar(base, rows)),
            feed,
            &seam_spec(day),
            &|_| {},
            DayContext::new(day, 300.0, 3600.0),
        )
        .unwrap()
    }

    fn seam_day(day: f64, parts: Vec<(Vec<RawAircraft>, IngestStats)>) -> TrackStore {
        build_day_store(
            parts,
            &seam_spec(day),
            vec!["synthetic".into()],
            DayContext::new(day, 300.0, 3600.0),
        )
    }

    fn seam_roundtrip(store: &TrackStore, label: &str) -> TrackStore {
        let path = std::env::temp_dir().join(format!(
            "fdop-seam-{label}-{}-{}.fdtrk",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        store.save(&path).unwrap();
        TrackStore::load(&path).unwrap()
    }

    #[test]
    fn compact_ground_events_preserve_every_split_eligible_gap() {
        let ground = [0.0, 15.0, 30.0, 60.0, 91.0, 121.0, 151.0, 300.0];
        let airborne = [8.0, 98.0, 200.0];
        let mut events = BoundaryEvents::default();
        for t in ground.into_iter().rev() {
            events.push(t, true);
        }
        for t in airborne {
            events.push(t, false);
        }
        events.normalize();
        assert_eq!(events.ground, [(0.0, 60.0), (91.0, 151.0), (300.0, 300.0)]);
        for i in -80..=640 {
            let a = i as f64 * 0.5;
            for gap in [30.0, 30.0001, 45.0, 60.0, 300.0] {
                let b = a + gap;
                let expected = ground.into_iter().any(|t| a <= t && t <= b)
                    || airborne.into_iter().any(|t| a < t && t <= b);
                assert_eq!(events.between(a, b), expected, "[{a}, {b}]");
            }
        }
        let mut dense = BoundaryEvents::default();
        for i in 0..10_000 {
            dense.push(i as f64 * 0.1, true);
        }
        assert_eq!(
            dense.ground.len(),
            1,
            "dense reports must compact during ingest, before day build"
        );
    }

    #[test]
    fn raw_midnight_crossing_survives_day_cache_roundtrip() {
        for midnight in [T0, T0 + 86_400.0] {
            for single in [false, true] {
                let mut left = vec![seam_row(-70.0, -0.02), seam_row(-60.0, -0.01)];
                let mut right = vec![seam_row(60.0, 0.11), seam_row(70.0, 0.12)];
                if single {
                    left.remove(0);
                    right.pop();
                }
                let mut cached = Vec::new();
                for (day, rows) in [(midnight - 86_400.0, left), (midnight, right)] {
                    let sp = seam_spec(day);
                    let legacy = ingest_reader(
                        std::io::Cursor::new(seam_tar(midnight, &rows)),
                        "prod",
                        &sp,
                        &|_| {},
                    )
                    .unwrap();
                    assert!(legacy.0.is_empty(), "neither archive alone reaches the box");
                    let fresh = seam_day(day, vec![seam_part(day, midnight, "prod", &rows)]);
                    assert_eq!(fresh.n_points(), rows.len());
                    let loaded = seam_roundtrip(&fresh, "crossing");
                    assert!(
                        DayContext::from_stats(&loaded.meta.stats)
                            .unwrap()
                            .covers(midnight - 60.0, midnight + 60.0)
                    );
                    cached.push(loaded);
                }
                let merged = merge_stores(cached, 300.0);
                let cropped =
                    merged.filtered(&seam_spec(midnight).bbox, midnight - 1.0, midnight + 1.0);
                assert_eq!(
                    cropped.legs.len(),
                    1,
                    "single={single}, midnight={midnight}"
                );
                assert_eq!(cropped.n_points(), if single { 2 } else { 4 });
                assert_eq!(
                    cropped.legs[0].points[usize::from(!single)].t,
                    midnight - 60.0
                );
                assert_eq!(cropped.legs[0].typ, "PC12");
                assert!(cropped.meta.stats.get("midnight_context").is_none());
            }
        }
    }

    #[test]
    fn midnight_boundaries_survive_ground_only_feeds_and_interleaving() {
        let midnight = T0 + 86_400.0;
        for marker in [
            serde_json::json!([-10, null, null, "ground"]),
            serde_json::json!([-10, null, null, null, null, null, 2]),
        ] {
            for marker_only_feed in [false, true] {
                let mut prod = vec![seam_row(-100.0, -0.03), seam_row(-90.0, -0.02)];
                let mut mlat = vec![seam_row(-85.0, -0.01)];
                if marker_only_feed {
                    mlat = vec![marker.clone()];
                } else {
                    prod.push(marker.clone());
                }
                let m = if marker_only_feed {
                    // A higher-priority ground-only source must not classify
                    // the actual airborne source as unknown or supply its reg.
                    let json = serde_json::json!({"icao":"000001", "t":"ZZZZ9", "r":"BOUNDARY_ONLY",
                        "timestamp":midnight, "trace":mlat});
                    crate::ingest::ingest_day_reader(
                        std::io::Cursor::new(tar_of(&[(
                            "trace_full_000001.json",
                            gz(&json.to_string()),
                        )])),
                        "prod",
                        &seam_spec(midnight - 86_400.0),
                        &|_| {},
                        DayContext::new(midnight - 86_400.0, 300.0, 3600.0),
                    )
                    .unwrap()
                } else {
                    seam_part(midnight - 86_400.0, midnight, "mlat", &mlat)
                };
                assert_eq!(
                    m.0.len(),
                    1,
                    "ground-only companion evidence must survive ingest"
                );
                let left = seam_day(
                    midnight - 86_400.0,
                    vec![
                        seam_part(
                            midnight - 86_400.0,
                            midnight,
                            if marker_only_feed { "mlat" } else { "prod" },
                            &prod,
                        ),
                        m,
                    ],
                );
                assert!(
                    left.legs
                        .iter()
                        .all(|leg| leg.typ == "PC12" && leg.reg.is_empty())
                );
                let right = seam_day(
                    midnight,
                    vec![seam_part(
                        midnight,
                        midnight,
                        "prod",
                        &[seam_row(20.0, 0.11), seam_row(30.0, 0.12)],
                    )],
                );
                let merged = merge_stores(
                    vec![
                        seam_roundtrip(&left, "ground-left"),
                        seam_roundtrip(&right, "ground-right"),
                    ],
                    300.0,
                );
                assert_eq!(merged.legs.len(), 2);
                assert!(
                    merged
                        .filtered(
                            &seam_spec(midnight).bbox,
                            midnight - 200.0,
                            midnight + 200.0
                        )
                        .legs
                        .is_empty()
                );
            }
        }
        // The second day's archive itself supplies the later pre-ground report.
        // A flag left on the first archive's terminal -90s point is insufficient.
        let left = seam_day(
            midnight - 86_400.0,
            vec![seam_part(
                midnight - 86_400.0,
                midnight,
                "prod",
                &[
                    seam_row(-100.0, -0.03),
                    seam_row(-90.0, -0.02),
                    serde_json::json!([-10, null, null, "ground"]),
                ],
            )],
        );
        let right = seam_day(
            midnight,
            vec![seam_part(
                midnight,
                midnight,
                "mlat",
                &[
                    seam_row(-85.0, -0.01),
                    seam_row(20.0, 0.11),
                    seam_row(30.0, 0.12),
                ],
            )],
        );
        let merged = merge_stores(
            vec![
                seam_roundtrip(&left, "overlap-left"),
                seam_roundtrip(&right, "overlap-right"),
            ],
            300.0,
        );
        assert_eq!(merged.legs.len(), 2);
        assert_eq!(merged.legs[0].t1(), midnight - 85.0);
        assert_eq!(merged.legs[1].t0(), midnight + 20.0);
    }

    #[test]
    fn feed_handoffs_stay_continuous_but_only_real_coverage_bridges_pruning() {
        let day = T0;
        let read = |rows: Vec<serde_json::Value>, feed| seam_part(day, day, feed, &rows);
        let natural = seam_day(
            day,
            vec![
                read(vec![seam_row(10.0, 0.05), seam_row(20.0, 0.05)], "prod"),
                read(vec![seam_row(25.0, 0.05), seam_row(30.0, 0.05)], "mlat"),
            ],
        );
        assert_eq!(natural.legs.len(), 1);
        assert_eq!(natural.n_points(), 4);

        // A long northward detour is discarded between two visits. Its artificial
        // retained endpoints must not become an airborne segment across the box.
        let rows: Vec<_> = (0..20)
            .map(|i| {
                let lat = if i <= 4 || i >= 15 { 0.05 } else { 1.0 };
                let lon = match i {
                    3 => -0.04,
                    4 => -0.05,
                    15 => 0.15,
                    16 => 0.14,
                    _ if i < 10 => -0.02,
                    _ => 0.12,
                };
                serde_json::json!([1000 + i * 10, lat, lon, 4000, 200, 90, 0, 0])
            })
            .collect();
        let wide = IngestSpec {
            bbox: fdop_types::BBox::new(0.0, -0.03, 0.1, 0.13),
            ..seam_spec(day)
        };
        let raw = ingest_reader(
            std::io::Cursor::new(seam_tar(day, &rows)),
            "prod",
            &wide,
            &|_| {},
        )
        .unwrap();
        assert!(raw.0[0].points.iter().any(|p| p.retained_break));
        let disconnected = build_store(vec![raw.clone()], &wide, vec![]);
        assert_eq!(disconnected.legs.len(), 2);
        assert!(
            disconnected
                .filtered(&seam_spec(day).bbox, day + 1080.0, day + 1120.0)
                .legs
                .is_empty()
        );
        let bridge_rows: Vec<_> = (3..=16)
            .map(|i| seam_row(1000.0 + i as f64 * 10.0, 0.05))
            .collect();
        let bridge = ingest_reader(
            std::io::Cursor::new(seam_tar(day, &bridge_rows)),
            "mlat",
            &wide,
            &|_| {},
        )
        .unwrap();
        let connected = build_store(vec![raw, bridge], &wide, vec![]);
        assert_eq!(
            connected.legs.len(),
            1,
            "an uninterrupted overlapping source proves real coverage"
        );
        assert!(
            !connected
                .filtered(&seam_spec(day).bbox, day + 1080.0, day + 1120.0)
                .legs
                .is_empty()
        );
    }

    #[test]
    fn explicit_clipping_without_day_proof_blocks_cross_store_chords() {
        let mut left = merge_test_store(
            vec![
                merge_test_point(0.0, 0),
                merge_test_point(10.0, pt_flags::CLIPPED_AFTER),
            ],
            "a",
        );
        let mut right = merge_test_store(
            vec![
                merge_test_point(20.0, pt_flags::CLIPPED_BEFORE),
                merge_test_point(30.0, 0),
            ],
            "b",
        );
        assert_eq!(
            merge_stores(vec![left.clone(), right.clone()], 300.0)
                .legs
                .len(),
            2
        );
        // Even a valid marker cannot certify an arbitrary same-side pruning gap.
        left.meta.stats["midnight_context"] =
            serde_json::json!(DayContext::new(0.0, 300.0, 3600.0));
        right.meta.stats["midnight_context"] = left.meta.stats["midnight_context"].clone();
        assert_eq!(merge_stores(vec![left, right], 300.0).legs.len(), 2);
    }

    #[test]
    fn duplicate_new_leg_evidence_keeps_preferred_geometry_and_original_gap_rule() {
        let day = T0;
        let prod = [
            seam_row(0.0, 0.05),
            seam_row(10.0, 0.05),
            seam_row(100.0, 0.05),
            seam_row(110.0, 0.05),
        ];
        let mut marker = seam_row(100.02, 0.06);
        marker[6] = serde_json::json!(2);
        marker[9] = serde_json::json!("mlat");
        let store = seam_day(
            day,
            vec![
                seam_part(day, day, "prod", &prod),
                seam_part(day, day, "mlat", &[marker]),
            ],
        );
        assert_eq!(store.legs.len(), 2);
        assert_eq!(store.legs[1].t0(), day + 100.0);
        assert_eq!(store.legs[1].points[0].lon, 0.05);
        assert_eq!(store.legs[1].points[0].flags & pt_flags::MLAT, 0);
        let short = seam_day(
            day,
            vec![seam_part(
                day,
                day,
                "prod",
                &[
                    seam_row(0.0, 0.05),
                    serde_json::json!([10, null, null, "ground"]),
                    seam_row(20.0, 0.05),
                ],
            )],
        );
        assert_eq!(
            short.legs.len(),
            1,
            "the established 30-second boundary rule is unchanged"
        );
    }

    fn mlat_json() -> String {
        // Same aircraft from the MLAT-only feed: one duplicate instant (70030.02) and two
        // extra points between prod rows, baro altitude only.
        let rows = [
            r#"[70030.02, 40.5, -73.9, 5000, 200, 90, 0, 0, null, "mlat", null, null, null, null]"#,
            r#"[70035.0, 40.5, -73.85, 5000, 200, 90, 0, 0, null, "mlat", null, null, null, null]"#,
            r#"[70045.0, 40.5, -73.75, 5000, 200, 90, 2, 0, null, "mlat", null, null, null, null]"#,
        ];
        format!(
            r#"{{"icao":"a1b2c3","t":"PC12","timestamp":{T0},"trace":[{}]}}"#,
            rows.join(",")
        )
    }

    fn other_with_geom() -> String {
        // Another aircraft nearby (>30 min after the PC-12) whose geom-baro offset (+92 m) feeds
        // the regional fallback.
        format!(
            r#"{{"icao":"0000aa","t":"C172","timestamp":{T0},"trace":[[74000.0,40.6,-73.4,3000,100,90,0,0,null,"adsb_icao",3196.85,0,null,null],[74010.0,40.61,-73.4,3000,100,90,0,0,null,"adsb_icao",3196.85,0,null,null]]}}"#
        )
    }

    fn baro_only() -> String {
        format!(
            r#"{{"icao":"0000bb","t":"BE35","timestamp":{T0},"trace":[[74100.0,40.62,-73.41,2000,100,90,0,0,null,"adsb_icao",null,null,null,null],[74110.0,40.63,-73.41,2000,100,90,0,0,null,"adsb_icao",null,null,null,null]]}}"#
        )
    }

    #[test]
    fn merge_split_and_offsets() {
        let sp = spec();
        let prod_tar = tar_of(&[
            ("./traces/c3/trace_full_a1b2c3.json", gz(&pc12_json())),
            ("./traces/aa/trace_full_0000aa.json", gz(&other_with_geom())),
            ("./traces/bb/trace_full_0000bb.json", gz(&baro_only())),
        ]);
        let mlat_tar = tar_of(&[("./traces/c3/trace_full_a1b2c3.json", gz(&mlat_json()))]);
        let p = ingest_reader(std::io::Cursor::new(prod_tar), "prod", &sp, &|_| {}).unwrap();
        let m = ingest_reader(std::io::Cursor::new(mlat_tar), "mlat", &sp, &|_| {}).unwrap();
        let store = build_store(vec![p, m], &sp, vec!["prod".into(), "mlat".into()]);
        let pc: Vec<&FlightLeg> = store.legs.iter().filter(|l| l.icao == "a1b2c3").collect();
        // 9 prod + 3 mlat - 1 duplicate = 11 points, one leg (new-leg flags never cross a >=30 s gap)
        assert_eq!(
            pc.len(),
            1,
            "{:?}",
            pc.iter()
                .map(|l| (&l.key, l.points.len()))
                .collect::<Vec<_>>()
        );
        let leg = pc[0];
        assert_eq!(leg.points.len(), 11);
        assert_eq!(leg.source, "prod+mlat");
        assert_eq!(leg.key, "a1b2c3_20260908_0");
        assert_eq!(store.meta.stats["dedup_dropped"], 1);
        assert_eq!(store.meta.stats["feed_merges"], 1);
        // the duplicate instant kept the prod point (geom present)
        let dup = leg
            .points
            .iter()
            .find(|q| (q.t - (T0 + 70_030.0)).abs() < 0.1)
            .unwrap();
        assert_eq!(dup.alt_src, alt_src::GEOM);
        // leg offset: geom 5100 ft - N(-32) vs baro 5000 ft -> offset = 30.48 + 32 = 62.48 m
        let corr = leg
            .points
            .iter()
            .find(|q| (q.t - (T0 + 70_070.0)).abs() < 0.01)
            .unwrap();
        assert_eq!(corr.alt_src, alt_src::BARO_CORRECTED);
        assert!(
            (corr.alt_m - (5000.0 * 0.3048 + 62.48) as f32).abs() < 0.05,
            "{}",
            corr.alt_m
        );
        // baro-only aircraft gets the regional offset of 0000aa: 3196.85 ft geom - (-32) - 3000 ft
        let bb = store.legs.iter().find(|l| l.icao == "0000bb").unwrap();
        let off = (3196.85 - 3000.0) * 0.3048 + 32.0;
        assert_eq!(bb.points[0].alt_src, alt_src::BARO_CORRECTED);
        assert!((bb.points[0].alt_m - (2000.0 * 0.3048 + off) as f32).abs() < 0.05);
        assert_eq!(store.meta.stats["baro_raw"], 0);
    }

    fn duplicate_altitude_parts(
        dt: f64,
        missing_geom: bool,
    ) -> Vec<(Vec<RawAircraft>, IngestStats)> {
        let mut rows: Vec<_> = (0..4)
            .map(|i| {
                let mut row = seam_row(i as f64 * 10.0, 0.02 + i as f64 * 0.01);
                row[10] = serde_json::Value::Null;
                row
            })
            .collect();
        if !missing_geom {
            rows[1][3] = serde_json::Value::Null;
            rows[1][10] = serde_json::json!(5000);
        }
        let mut donor = seam_row(10.0 + dt, 0.03);
        donor[4] = serde_json::json!(90);
        donor[5] = serde_json::json!(270);
        donor[9] = serde_json::json!("mlat");
        donor[10] = serde_json::json!(5000);
        donor[11] = serde_json::json!(500);
        vec![
            seam_part(T0, T0, "prod", &rows),
            seam_part(T0, T0, "mlat", &[donor]),
        ]
    }

    fn position_quality_part(
        feed: &str,
        samples: &[(f64, &str, f64)],
        cached: bool,
    ) -> (Vec<RawAircraft>, IngestStats) {
        let samples: Vec<_> = samples
            .iter()
            .map(|&(dt, source, error)| (dt, source, error, false))
            .collect();
        position_quality_flagged_part(feed, &samples, cached)
    }

    fn position_quality_flagged_part(
        feed: &str,
        samples: &[(f64, &str, f64, bool)],
        cached: bool,
    ) -> (Vec<RawAircraft>, IngestStats) {
        let enu = fdop_types::geo::Enu::new(40.876466, -73.524951, 0.0);
        let sp = spec();
        let rows: Vec<_> = samples
            .iter()
            .map(|&(dt, source, north_error, stale)| {
                let (lat, lon, height) = enu.to_geodetic([
                    90.0 * (dt - 70_000.0),
                    800.0 + north_error,
                    if north_error == 0.0 { 1000.0 } else { 800.0 },
                ]);
                serde_json::json!([
                    dt,
                    lat,
                    lon,
                    (height + sp.geoid_n_m) / fdop_types::FT_TO_M,
                    90.0 / fdop_types::KT_TO_MPS,
                    90,
                    if stale { 9 } else { 8 },
                    0,
                    null,
                    source
                ])
            })
            .collect();
        let context = DayContext::new(T0, 300.0, 3600.0);
        let part = crate::ingest::ingest_day_reader(
            std::io::Cursor::new(seam_tar(T0, &rows)),
            feed,
            &sp,
            &|_| {},
            context,
        )
        .unwrap();
        assert_eq!(part.0.len(), 1);
        assert_eq!(part.0[0].points.len(), samples.len());
        for (p, &(_, source, _, stale)) in part.0[0].points.iter().zip(samples) {
            assert_eq!(p.flags & pt_flags::MLAT != 0, source == "mlat");
            assert_eq!(p.flags & pt_flags::STALE != 0, stale);
        }
        if !cached {
            return part;
        }
        let dir = std::env::temp_dir().join(format!(
            "fdop-raw-position-quality-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let rel = crate::adsblol::DayRelease {
            feed: Feed::from_label(feed).unwrap(),
            repo: "synthetic".into(),
            tag: format!("synthetic-{feed}"),
            parts: vec![crate::adsblol::AssetPart {
                name: "synthetic.tar".into(),
                url: "https://example.invalid/synthetic.tar".into(),
                size: part.1.bytes,
            }],
        };
        crate::raw_cache::save(&dir, &rel, &sp, context, &part).unwrap();
        crate::raw_cache::load(&dir, &rel, &sp, context)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn raw_fresh_duplicates_recover_observed_geometry() {
        use fdop_types::geo::{Enu, norm, sub};

        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let times = [70_000.0, 70_010.0, 70_020.0, 70_030.0, 70_040.0];
        for cached in [false, true] {
            for (stale_feed, fresh_feed, stale_source, fresh_source) in [
                ("prod", "staging", "adsb_icao", "adsb_icao"),
                ("prod", "mlat", "adsb_icao", "mlat"),
                ("prod", "prod", "adsb_icao", "mlat"),
                ("prod", "staging", "mlat", "mlat"),
            ] {
                let truth = times.map(|t| (t, fresh_source, 0.0, false));
                let expected = build_store(
                    vec![position_quality_flagged_part(fresh_feed, &truth, false)],
                    &spec(),
                    vec![],
                )
                .legs
                .remove(0)
                .points;
                for dt in [-0.03125, 0.0, 0.03125] {
                    for reverse in [false, true] {
                        let stale = times.map(|t| (t + dt, stale_source, 1100.0, true));
                        let parts = if stale_feed == fresh_feed {
                            let mut rows = if reverse {
                                [truth.as_slice(), stale.as_slice()].concat()
                            } else {
                                [stale.as_slice(), truth.as_slice()].concat()
                            };
                            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
                            vec![position_quality_flagged_part(stale_feed, &rows, cached)]
                        } else {
                            let mut parts = vec![
                                position_quality_flagged_part(stale_feed, &stale, cached),
                                position_quality_flagged_part(fresh_feed, &truth, cached),
                            ];
                            if reverse {
                                parts.reverse();
                            }
                            parts
                        };
                        let store = build_day_store(
                            parts,
                            &spec(),
                            vec![],
                            DayContext::new(T0, 300.0, 3600.0),
                        );
                        assert_eq!(store.legs.len(), 1);
                        for p in &store.legs[0].points {
                            let actual = enu.from_geodetic(p.lat, p.lon, p.alt_m as f64);
                            let position = [90.0 * (p.t - T0 - 70_000.0), 800.0, 1000.0];
                            let error = norm(sub(actual, position));
                            assert!(
                                error < 0.01,
                                "{stale_feed}/{fresh_feed}, {stale_source}/{fresh_source}, cached={cached}, dt={dt}, reverse={reverse}: trajectory error {error:.1} m"
                            );
                        }
                        assert_eq!(store.legs[0].points, expected);
                        assert_eq!(store.meta.stats["dedup_dropped"], times.len());
                    }
                }
            }
        }
    }

    #[test]
    fn raw_position_quality_recovers_adsb_geometry_before_day_publication() {
        use fdop_types::geo::{Enu, norm, sub};

        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let truth =
            [70_000.0, 70_010.0, 70_020.0, 70_030.0, 70_040.0].map(|t| (t, "adsb_icao", 0.0));
        let expected = build_store(
            vec![position_quality_part("prod", &truth, false)],
            &spec(),
            vec![],
        )
        .legs
        .remove(0)
        .points;
        for cached in [false, true] {
            for (mlat_feed, adsb_feed) in [
                ("prod", "prod"),
                ("prod", "staging"),
                ("prod", "mlat"),
                ("mlat", "prod"),
            ] {
                for dt in [-0.03125, 0.0, 0.03125] {
                    for reverse in [false, true] {
                        let displaced = truth.map(|(t, _, _)| (t + dt, "mlat", 1100.0));
                        let parts = if mlat_feed == adsb_feed {
                            // Competing positions may be in one trace, as well as in
                            // separate feeds. Equal timestamps retain source row order.
                            let mut rows = if reverse {
                                [truth.as_slice(), displaced.as_slice()].concat()
                            } else {
                                [displaced.as_slice(), truth.as_slice()].concat()
                            };
                            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
                            vec![position_quality_part(mlat_feed, &rows, cached)]
                        } else {
                            let mut parts = vec![
                                position_quality_part(mlat_feed, &displaced, cached),
                                position_quality_part(adsb_feed, &truth, cached),
                            ];
                            if reverse {
                                parts.reverse();
                            }
                            parts
                        };
                        let store = build_day_store(
                            parts,
                            &spec(),
                            vec![],
                            DayContext::new(T0, 300.0, 3600.0),
                        );
                        assert_eq!(store.legs.len(), 1);
                        let points = &store.legs[0].points;
                        assert_eq!(points.len(), truth.len());
                        for p in points {
                            let actual = enu.from_geodetic(p.lat, p.lon, p.alt_m as f64);
                            let position = [90.0 * (p.t - T0 - 70_000.0), 800.0, 1000.0];
                            let error = norm(sub(actual, position));
                            assert!(
                                error < 0.01,
                                "{mlat_feed}/{adsb_feed}, cached={cached}, dt={dt}, reverse={reverse}: trajectory error {error:.1} m"
                            );
                        }
                        assert_eq!(points, &expected);
                        assert_eq!(store.meta.stats["dedup_dropped"], truth.len());
                    }
                }
            }
        }
    }

    #[test]
    fn raw_position_quality_preserves_rank_driven_duplicate_intervals() {
        let sp = spec();
        let build = |parts| build_day_store(parts, &sp, vec![], DayContext::new(T0, 300.0, 3600.0));
        let times = |store: &TrackStore| {
            store.legs[0]
                .points
                .iter()
                .map(|p| p.t - T0)
                .collect::<Vec<_>>()
        };

        // Rank improvements moved the old anchor twice. The final quality choice
        // is earlier, but must not resurrect a report from that established group.
        let chained = build(vec![
            position_quality_part("mlat", &[(70_000.0, "mlat", 1100.0)], false),
            position_quality_part("staging", &[(70_000.03125, "adsb_icao", 0.0)], false),
            position_quality_part(
                "prod",
                &[(70_000.0625, "mlat", 1100.0), (70_010.0, "adsb_icao", 0.0)],
                false,
            ),
        ]);
        assert_eq!(chained.legs.len(), 1);
        assert_eq!(times(&chained), [70_000.03125, 70_010.0]);
        assert_eq!(chained.meta.stats["dedup_dropped"], 2);
        assert!(
            chained.legs[0]
                .points
                .iter()
                .all(|p| p.flags & pt_flags::MLAT == 0)
        );

        // A quality improvement alone must not extend the old group through its
        // next report. Same-feed duplicates never moved the old time anchor.
        let separate = build(vec![position_quality_part(
            "prod",
            &[
                (70_000.0, "mlat", 1100.0),
                (70_000.03125, "adsb_icao", 0.0),
                (70_000.0625, "adsb_icao", 0.0),
                (70_010.0, "adsb_icao", 0.0),
            ],
            false,
        )]);
        assert_eq!(separate.legs.len(), 1);
        assert_eq!(times(&separate), [70_000.03125, 70_000.0625, 70_010.0]);
        assert_eq!(separate.meta.stats["dedup_dropped"], 1);

        // Without better observed position evidence, the original rank/time
        // winner and its complete payload remain the fallback.
        let first = position_quality_part("prod", &[(70_000.03125, "mlat", 1100.0)], false);
        let second = position_quality_part(
            "mlat",
            &[(70_000.0, "mlat", 0.0), (70_010.0, "mlat", 0.0)],
            false,
        );
        let expected = first.0[0].points[0];
        let fallback = build(vec![second, first]);
        let point = fallback.legs[0].points[0];
        assert_eq!(
            (point.t, point.lat, point.lon),
            (expected.t, expected.lat, expected.lon)
        );
        assert_eq!(point.alt_m, expected.alt_geom_msl);
        assert_eq!(point.flags, expected.flags);
        assert_eq!(times(&fallback), [70_000.03125, 70_010.0]);
    }

    #[test]
    fn raw_position_quality_retains_observed_altitude_donations() {
        for missing_geom in [true, false] {
            for dt in [-0.02, 0.0, 0.02] {
                let mut parts = duplicate_altitude_parts(dt, missing_geom);
                let expected = build_store(parts.clone(), &seam_spec(T0), vec![]);
                // Reverse only feed priority: the non-MLAT report is still the
                // position to retain, with a coherent altitude pair in its duplicate.
                parts[0].0[0].feed = "mlat".into();
                parts[1].0[0].feed = "prod".into();
                let recovered = build_store(parts, &seam_spec(T0), vec![]);
                assert_eq!(recovered.legs.len(), expected.legs.len());
                assert_eq!(recovered.legs[0].points, expected.legs[0].points);
                assert_eq!(recovered.legs[0].source, "prod+mlat");
            }
        }
    }

    #[test]
    fn raw_position_quality_remaps_boundaries_to_selected_report_times() {
        for (ground, stale) in [(false, false), (true, false), (false, true), (true, true)] {
            for gap in [29.96875, 30.0, 30.03125] {
                for dt in [-0.03125, 0.0, 0.03125] {
                    let mut rows = vec![seam_row(-10.0, 0.02), seam_row(0.0, 0.03)];
                    if ground {
                        let mut row = seam_row(15.0, 0.04);
                        row[3] = serde_json::json!("ground");
                        rows.push(row);
                    }
                    let mut marked = seam_row(gap + dt, 0.05);
                    marked[9] = serde_json::json!(if stale { "adsb_icao" } else { "mlat" });
                    marked[6] = serde_json::json!(u8::from(stale) | if ground { 0 } else { 2 });
                    rows.extend([marked, seam_row(gap + 10.0, 0.06)]);
                    let parts = vec![
                        seam_part(T0, T0, "prod", &rows),
                        seam_part(
                            T0,
                            T0,
                            "mlat",
                            &[seam_row(gap, 0.05), seam_row(gap + 10.0, 0.06)],
                        ),
                    ];
                    let store = seam_day(T0, parts);
                    let expected_legs = if gap >= NEW_LEG_MIN_GAP_S { 2 } else { 1 };
                    // The threshold is unchanged and applies to the selected report's
                    // observed time, including either side of the original 30 s edge.
                    assert_eq!(
                        store.legs.len(),
                        expected_legs,
                        "{ground}/{stale}/{gap}/{dt}"
                    );
                    let boundaries: LegBoundaries =
                        serde_json::from_value(store.meta.stats["leg_boundaries"].clone()).unwrap();
                    let events = &boundaries["000001"];
                    if ground {
                        assert_eq!(events.ground, [(T0 + 15.0, T0 + 15.0)]);
                    } else {
                        assert_eq!(events.new_leg, [T0 + gap]);
                    }
                    let expected: Vec<_> = store.legs.iter().map(|l| l.points.clone()).collect();
                    let merged = merge_stores(vec![store], 300.0);
                    assert_eq!(merged.legs.len(), expected_legs);
                    for (leg, points) in merged.legs.iter().zip(expected) {
                        assert_eq!(leg.points, points);
                    }
                }
            }
        }
    }

    #[test]
    fn fresh_duplicate_quality_keeps_original_intervals_and_leg_boundaries() {
        let parts = vec![position_quality_flagged_part(
            "prod",
            &[
                (70_000.0, "adsb_icao", 1100.0, true),
                (70_000.03125, "mlat", 0.0, false),
                (70_000.0625, "mlat", 0.0, false),
                (70_010.0, "adsb_icao", 0.0, false),
            ],
            false,
        )];
        let raw = build_store(parts, &spec(), vec![]);
        let times: Vec<_> = raw.legs[0].points.iter().map(|p| p.t - T0).collect();
        assert_eq!(times, [70_000.03125, 70_000.0625, 70_010.0]);
        assert_eq!(raw.meta.stats["dedup_dropped"], 1);

        let p = merge_test_point;
        for gap in [29.96875, 30.0, 30.03125] {
            for dt in [-0.03125, 0.0, 0.03125] {
                let stale = merge_test_store(
                    vec![
                        p(-10.0, 0),
                        p(0.0, 0),
                        p(gap + dt, pt_flags::STALE | pt_flags::NEW_LEG),
                        p(gap + 10.0, 0),
                    ],
                    "stale",
                );
                let fresh =
                    merge_test_store(vec![p(-5.0, 0), p(gap, 0), p(gap + 10.0, 0)], "fresh");
                let merged = merge_stores(vec![stale, fresh], 300.0);
                assert_eq!(
                    merged.legs.len(),
                    if gap >= NEW_LEG_MIN_GAP_S { 2 } else { 1 }
                );
                let boundaries: LegBoundaries =
                    serde_json::from_value(merged.meta.stats["leg_boundaries"].clone()).unwrap();
                assert_eq!(boundaries["abc123"].new_leg, [gap]);
                let points: Vec<_> = merged.legs.iter().flat_map(|leg| &leg.points).collect();
                assert!(points.iter().all(|p| p.flags & pt_flags::STALE == 0));
                assert_eq!(
                    points.iter().map(|p| p.t).collect::<Vec<_>>(),
                    [-10.0, -5.0, 0.0, gap, gap + 10.0]
                );
            }
        }
    }

    #[test]
    fn duplicate_altitudes_recover_a_coherent_leg_without_replacing_positions() {
        for missing_geom in [true, false] {
            for dt in [-0.02, 0.0, 0.02] {
                for reverse in [false, true] {
                    let mut parts = duplicate_altitude_parts(dt, missing_geom);
                    let preferred = parts[0].0[0].points.clone();
                    if reverse {
                        parts.reverse();
                    }
                    let store = build_store(parts, &seam_spec(T0), vec![]);
                    assert_eq!(store.legs.len(), 1);
                    let leg = &store.legs[0];
                    assert_eq!(leg.points.len(), preferred.len());
                    for (i, (point, original)) in leg.points.iter().zip(&preferred).enumerate() {
                        assert_eq!(point.t, original.t);
                        assert_eq!((point.lat, point.lon), (original.lat, original.lon));
                        assert_eq!(point.gs_mps, original.gs_mps);
                        assert_eq!(point.track_deg, original.track_deg);
                        assert_eq!(point.vrate_mps, original.vrate_mps);
                        assert_eq!(point.flags, original.flags);
                        assert_eq!(point.alt_m, (5000.0 * fdop_types::FT_TO_M) as f32);
                        assert_eq!(
                            point.alt_src,
                            if i == 1 {
                                alt_src::GEOM
                            } else {
                                alt_src::BARO_CORRECTED
                            }
                        );
                    }
                    assert_eq!(leg.source, "prod+mlat");
                    assert_eq!(store.meta.stats["dedup_dropped"], 1);
                    assert_eq!(store.meta.stats["alt_geom"], 1);
                    assert_eq!(store.meta.stats["baro_corrected"], 3);
                    assert_eq!(store.meta.stats["baro_raw"], 0);
                }
            }
        }
    }

    #[test]
    fn duplicate_altitude_recovery_requires_an_agreeing_complete_observation() {
        for missing_geom in [true, false] {
            for rejection in [
                "latitude",
                "longitude",
                "altitude",
                "no_geom",
                "no_baro",
                "stale",
            ] {
                let mut parts = duplicate_altitude_parts(0.02, missing_geom);
                let reference = build_store(vec![parts[0].clone()], &seam_spec(T0), vec![]);
                let donor = &mut parts[1].0[0].points[0];
                match rejection {
                    "latitude" => donor.lat += 1e-9,
                    "longitude" => donor.lon += 1e-9,
                    "altitude" if missing_geom => donor.alt_baro_m += 1.0,
                    "altitude" => donor.alt_geom_msl += 1.0,
                    "no_geom" => donor.alt_geom_msl = f32::NAN,
                    "no_baro" => donor.alt_baro_m = f32::NAN,
                    "stale" => donor.flags |= pt_flags::STALE,
                    _ => unreachable!(),
                }
                let store = build_store(parts, &seam_spec(T0), vec![]);
                assert_eq!(store.legs.len(), 1, "{rejection}");
                assert_eq!(store.legs[0].source, "prod", "{rejection}");
                assert_eq!(
                    store.legs[0].points, reference.legs[0].points,
                    "{rejection}"
                );
            }
        }
        // Reports outside the duplicate interval remain separate observations;
        // they may supply the normal leg offset but cannot donate a GNSS sample.
        let store = build_store(duplicate_altitude_parts(0.06, true), &seam_spec(T0), vec![]);
        assert_eq!(store.n_points(), 5);
        assert_eq!(store.meta.stats["dedup_dropped"], 0);
        assert_eq!(store.legs[0].points[1].t, T0 + 10.0);
        assert_eq!(store.legs[0].points[1].alt_src, alt_src::BARO_CORRECTED);
        assert_eq!(store.legs[0].points[2].t, T0 + 10.06);
        assert_eq!(store.legs[0].points[2].alt_src, alt_src::GEOM);
    }

    #[test]
    fn complete_preferred_altitudes_keep_their_existing_values_and_provenance() {
        let mut parts = duplicate_altitude_parts(0.02, true);
        parts[0].0[0].points[1].alt_geom_msl = (4500.0 * fdop_types::FT_TO_M) as f32;
        let reference = build_store(vec![parts[0].clone()], &seam_spec(T0), vec![]);
        let store = build_store(parts, &seam_spec(T0), vec![]);
        assert_eq!(store.legs[0].source, "prod");
        assert_eq!(store.legs[0].points, reference.legs[0].points);
    }

    fn duplicate_motion_parts(
        dt: f64,
        donor_feed: &str,
        missing: (bool, bool),
    ) -> Vec<(Vec<RawAircraft>, IngestStats)> {
        use fdop_types::geo::Enu;

        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let sp = spec();
        let speed = 145.0;
        let rate = 2.0_f64.to_radians();
        let rows: Vec<_> = (0..9)
            .map(|k| {
                let t = k as f64 * 20.0;
                let angle = rate * t;
                let (lat, lon, height) = enu.to_geodetic([
                    speed / rate * angle.sin(),
                    speed / rate * (1.0 - angle.cos()),
                    1200.0,
                ]);
                let velocity = Enu::new(lat, lon, 0.0).vec_from_ecef(enu.vec_to_ecef([
                    speed * angle.cos(),
                    speed * angle.sin(),
                    0.0,
                ]));
                serde_json::json!([
                    70_000.0 + t,
                    lat,
                    lon,
                    (height + sp.geoid_n_m) / fdop_types::FT_TO_M,
                    velocity[0].hypot(velocity[1]) / fdop_types::KT_TO_MPS,
                    velocity[0]
                        .atan2(velocity[1])
                        .to_degrees()
                        .rem_euclid(360.0),
                    8,
                    0,
                    null,
                    "adsb_icao"
                ])
            })
            .collect();
        ["prod", donor_feed]
            .into_iter()
            .enumerate()
            .map(|(i, feed)| {
                let mut rows = rows.clone();
                for row in &mut rows {
                    if i == 0 {
                        if missing.0 {
                            row[4] = serde_json::Value::Null;
                        }
                        if missing.1 {
                            row[5] = serde_json::Value::Null;
                        }
                    } else {
                        row[0] = serde_json::json!(row[0].as_f64().unwrap() + dt);
                        if feed == "mlat" {
                            row[9] = serde_json::json!("mlat");
                        }
                    }
                }
                ingest_reader(
                    std::io::Cursor::new(seam_tar(T0, &rows)),
                    feed,
                    &sp,
                    &|_| {},
                )
                .unwrap()
            })
            .collect()
    }

    fn duplicate_motion_store(
        parts: Vec<(Vec<RawAircraft>, IngestStats)>,
        processed: bool,
    ) -> TrackStore {
        if processed {
            let stores = parts
                .into_iter()
                .map(|part| {
                    seam_roundtrip(&build_store(vec![part], &spec(), vec![]), "motion-input")
                })
                .collect();
            merge_stores(stores, 300.0)
        } else {
            build_store(parts, &spec(), vec![])
        }
    }

    fn check_duplicate_motion_recovery(processed: bool) {
        for donor_feed in ["staging", "mlat"] {
            let complete = duplicate_motion_parts(0.0, donor_feed, (false, false));
            let expected = build_store(vec![complete[0].clone()], &spec(), vec![]);
            assert_eq!(expected.n_points(), 9);
            for missing in [(true, false), (false, true), (true, true)] {
                for dt in [-0.02, 0.0, 0.02] {
                    for reverse in [false, true] {
                        let mut parts = duplicate_motion_parts(dt, donor_feed, missing);
                        if reverse {
                            parts.reverse();
                        }
                        let store = duplicate_motion_store(parts, processed);
                        let restored = seam_roundtrip(&store, "motion-recovered");
                        assert_eq!(restored.legs.len(), 1);
                        assert_eq!(
                            restored.legs[0].points, expected.legs[0].points,
                            "processed={processed}, feed={donor_feed}, missing={missing:?}, dt={dt}, reverse={reverse}"
                        );
                        assert!(restored.legs[0].source.split('+').any(|s| s == "prod"));
                        assert!(restored.legs[0].source.split('+').any(|s| s == donor_feed));
                    }
                }
            }
        }
    }

    #[test]
    fn raw_duplicates_retain_observed_turn_velocities() {
        check_duplicate_motion_recovery(false);
    }

    #[test]
    fn narrow_raw_crops_keep_complementary_observed_turn_motion() {
        use fdop_types::BBox;
        use fdop_types::geo::{Enu, add, ecef_to_geodetic, scale, sub};

        let enu = Enu::new(0.0, 0.0, 0.0);
        let sample = |theta: f64, dt: f64| {
            let position = enu.to_ecef([1800.0 * theta.sin(), 1800.0 * theta.cos(), 1000.0]);
            let velocity = enu.vec_to_ecef([90.0 * theta.cos(), -90.0 * theta.sin(), 0.0]);
            let (lat, lon, height) = ecef_to_geodetic(position);
            let local = Enu::new(lat, lon, 0.0).vec_from_ecef(velocity);
            let row = serde_json::json!([
                70_000.0 + dt,
                lat,
                lon,
                height / fdop_types::FT_TO_M,
                local[0].hypot(local[1]) / fdop_types::KT_TO_MPS,
                local[0].atan2(local[1]).to_degrees().rem_euclid(360.0),
                8,
                0,
                null,
                "adsb_icao"
            ]);
            (row, position, velocity)
        };
        let (a, pa, va) = sample(-0.7, 0.0);
        let (b, pb, vb) = sample(0.7, 28.0);
        let midpoint = add(scale(add(pa, pb), 0.5), scale(sub(va, vb), 28.0 / 8.0));
        let (lat, lon, _) = ecef_to_geodetic(midpoint);
        let wide = IngestSpec {
            bbox: BBox::new(-0.1, -0.1, 0.1, 0.1),
            t_start: T0 + 70_000.0,
            t_end: T0 + 70_028.0,
            geoid_n_m: 0.0,
            ..spec()
        };
        let narrow = IngestSpec {
            bbox: BBox::new(lat - 0.00001, lon - 0.00001, lat + 0.00001, lon + 0.00001),
            ..wide
        };
        let ingest = |rows: &[serde_json::Value], feed: &str, spec: &IngestSpec| {
            ingest_reader(
                std::io::Cursor::new(seam_tar(T0, rows)),
                feed,
                spec,
                &|_| {},
            )
            .unwrap()
        };
        let full = build_store(
            vec![ingest(&[a.clone(), b.clone()], "prod", &wide)],
            &wide,
            vec![],
        )
        .filtered(&narrow.bbox, narrow.t_start, narrow.t_end);
        assert_eq!(full.n_points(), 2);
        let points = &full.legs[0].points;
        assert!(!narrow.bbox.may_intersect_timed_segment(
            (points[0].t, points[0].lat, points[0].lon),
            (points[1].t, points[1].lat, points[1].lon),
            (narrow.t_start, narrow.t_end),
        ));

        for donor_feed in ["staging", "mlat"] {
            for missing in [(true, false), (false, true), (true, true)] {
                for observed in [0, 1] {
                    let mut rows = [vec![a.clone(), b.clone()], vec![a.clone(), b.clone()]];
                    for (i, feed_rows) in rows.iter_mut().enumerate() {
                        let absent = if i == 0 { 1 - observed } else { observed };
                        if missing.0 {
                            feed_rows[absent][4] = serde_json::Value::Null;
                        }
                        if missing.1 {
                            feed_rows[absent][5] = serde_json::Value::Null;
                        }
                    }
                    let build = |spec: &IngestSpec| {
                        build_store(
                            vec![
                                ingest(&rows[0], "prod", spec),
                                ingest(&rows[1], donor_feed, spec),
                            ],
                            spec,
                            vec![],
                        )
                    };
                    let expected =
                        build(&wide).filtered(&narrow.bbox, narrow.t_start, narrow.t_end);
                    assert_eq!(expected.legs[0].points, full.legs[0].points);
                    let parts = vec![
                        ingest(&rows[0], "prod", &narrow),
                        ingest(&rows[1], donor_feed, &narrow),
                    ];
                    for (i, (aircraft, _)) in parts.iter().enumerate() {
                        assert_eq!(aircraft.len(), 1, "{donor_feed}/{missing:?}/{observed}");
                        let absent = if i == 0 { 1 - observed } else { observed };
                        assert_eq!(aircraft[0].points[absent].gs_mps.is_nan(), missing.0);
                        assert_eq!(aircraft[0].points[absent].track_deg.is_nan(), missing.1);
                    }
                    let actual = build_store(parts, &narrow, vec![]);
                    assert_eq!(actual.legs.len(), 1, "{donor_feed}/{missing:?}/{observed}");
                    assert_eq!(actual.legs[0].points, expected.legs[0].points);
                    assert_eq!(actual.legs[0].source, expected.legs[0].source);
                }
            }
        }
        let mut partial = vec![a.clone(), b.clone()];
        partial[1][4] = serde_json::Value::Null;
        partial[1][5] = serde_json::Value::Null;
        for failure in ["no donor", "stale", "position", "altitude", "speed"] {
            let mut parts = vec![ingest(&partial, "prod", &narrow)];
            if failure != "no donor" {
                let mut donor = vec![a.clone(), b.clone()];
                donor[0][4] = serde_json::Value::Null;
                donor[0][5] = serde_json::Value::Null;
                match failure {
                    "stale" => donor[1][6] = serde_json::json!(9),
                    "position" => donor[1][1] = serde_json::json!(b[1].as_f64().unwrap() + 0.001),
                    "altitude" => donor[1][3] = serde_json::json!(b[3].as_f64().unwrap() + 100.0),
                    "speed" => donor[1][4] = serde_json::json!(-1.0),
                    _ => unreachable!(),
                }
                parts.push(ingest(&donor, "staging", &narrow));
            }
            let actual = build_store(parts, &narrow, vec![]);
            assert_eq!(actual.n_points(), 2, "{failure}");
            assert!(actual.legs[0].points[1].gs_mps.is_nan(), "{failure}");
            assert!(actual.legs[0].points[1].track_deg.is_nan(), "{failure}");
            assert!(
                actual
                    .filtered(&narrow.bbox, narrow.t_start, narrow.t_end)
                    .legs
                    .is_empty(),
                "{failure}: candidate retention cannot certify the missing motion"
            );
        }
        for failure in ["stale", "restart", "ground", "gap", "no vector", "reversed"] {
            let mut refused = partial.clone();
            match failure {
                "stale" => refused[0][6] = serde_json::json!(9),
                "restart" => refused[1][6] = serde_json::json!(10),
                "ground" => refused.insert(
                    1,
                    serde_json::json!([70_014.0, null, null, "ground", 0, 0, 0, 0]),
                ),
                "gap" => refused[1][0] = serde_json::json!(70_030.0),
                "no vector" => refused[0][4] = serde_json::Value::Null,
                "reversed" => refused.reverse(),
                _ => unreachable!(),
            }
            assert!(ingest(&refused, "prod", &narrow).0.is_empty(), "{failure}");
        }
    }

    #[test]
    fn processed_duplicates_retain_observed_turn_velocities() {
        check_duplicate_motion_recovery(true);
    }

    fn duplicate_vertical_parts(
        dt: f64,
        donor_feed: &str,
        sign: f64,
        times: &[f64],
        missing_horizontal: bool,
        missing_vertical: bool,
    ) -> Vec<(Vec<RawAircraft>, IngestStats)> {
        use fdop_types::geo::Enu;

        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let sp = spec();
        // An independent cubic height curve whose actual endpoint climb rates
        // determine the intervening Hermite trajectory. Horizontal observations
        // may be wholly absent; the vertical measurement remains useful on its own.
        let rows: Vec<_> = times
            .iter()
            .map(|&t| {
                let q = t - 50.0;
                let (lat, lon, height) =
                    enu.to_geodetic([100.0 * q, 800.0, 1200.0 + sign * 0.003 * q.powi(3)]);
                let velocity = Enu::new(lat, lon, 0.0).vec_from_ecef(enu.vec_to_ecef([
                    100.0,
                    0.0,
                    sign * 0.009 * q.powi(2),
                ]));
                serde_json::json!([
                    70_000.0 + t,
                    lat,
                    lon,
                    (height + sp.geoid_n_m) / fdop_types::FT_TO_M,
                    (!missing_horizontal)
                        .then_some(velocity[0].hypot(velocity[1]) / fdop_types::KT_TO_MPS),
                    (!missing_horizontal).then_some(
                        velocity[0]
                            .atan2(velocity[1])
                            .to_degrees()
                            .rem_euclid(360.0)
                    ),
                    8,
                    null,
                    null,
                    "adsb_icao",
                    null,
                    velocity[2] / fdop_types::FPM_TO_MPS
                ])
            })
            .collect();
        ["prod", donor_feed]
            .into_iter()
            .enumerate()
            .map(|(i, feed)| {
                let mut rows = rows.clone();
                for row in &mut rows {
                    if i == 0 && missing_vertical {
                        row[11] = serde_json::Value::Null;
                    }
                    if i == 1 {
                        row[0] = serde_json::json!(row[0].as_f64().unwrap() + dt);
                        if feed == "mlat" {
                            row[9] = serde_json::json!("mlat");
                        }
                    }
                }
                crate::ingest::ingest_day_reader(
                    std::io::Cursor::new(seam_tar(T0, &rows)),
                    feed,
                    &sp,
                    &|_| {},
                    DayContext::new(T0, 300.0, 3600.0),
                )
                .unwrap()
            })
            .collect()
    }

    fn duplicate_vertical_store(
        parts: Vec<(Vec<RawAircraft>, IngestStats)>,
        processed: bool,
    ) -> TrackStore {
        let build =
            |parts| build_day_store(parts, &spec(), vec![], DayContext::new(T0, 300.0, 3600.0));
        if processed {
            merge_stores(
                parts
                    .into_iter()
                    .map(|part| seam_roundtrip(&build(vec![part]), "vertical-input"))
                    .collect(),
                300.0,
            )
        } else {
            build(parts)
        }
    }

    fn stored_point_bits(p: &TrackPoint) -> ([u64; 3], [u32; 4], u8, u8) {
        (
            [p.t.to_bits(), p.lat.to_bits(), p.lon.to_bits()],
            [
                p.alt_m.to_bits(),
                p.gs_mps.to_bits(),
                p.track_deg.to_bits(),
                p.vrate_mps.to_bits(),
            ],
            p.alt_src,
            p.flags,
        )
    }

    fn check_duplicate_vertical_recovery(processed: bool) {
        for donor_feed in ["staging", "mlat"] {
            for sign in [-1.0, 1.0] {
                for times in [
                    [0.0, 25.0, 50.0, 75.0, 100.0],
                    [0.0, 19.0, 43.0, 72.0, 100.0],
                ] {
                    for missing_horizontal in [false, true] {
                        let complete = duplicate_vertical_parts(
                            0.0,
                            donor_feed,
                            sign,
                            &times,
                            missing_horizontal,
                            false,
                        );
                        let expected = duplicate_vertical_store(vec![complete[0].clone()], false);
                        assert_eq!(expected.n_points(), times.len());
                        for dt in [-0.02, 0.0, 0.02] {
                            for reverse in [false, true] {
                                let mut parts = duplicate_vertical_parts(
                                    dt,
                                    donor_feed,
                                    sign,
                                    &times,
                                    missing_horizontal,
                                    true,
                                );
                                if reverse {
                                    parts.reverse();
                                }
                                let got = seam_roundtrip(
                                    &duplicate_vertical_store(parts, processed),
                                    "vertical-recovered",
                                );
                                assert_eq!(got.legs.len(), 1);
                                assert_eq!(got.legs[0].key, expected.legs[0].key);
                                assert_eq!(
                                    got.legs[0]
                                        .points
                                        .iter()
                                        .map(stored_point_bits)
                                        .collect::<Vec<_>>(),
                                    expected.legs[0]
                                        .points
                                        .iter()
                                        .map(stored_point_bits)
                                        .collect::<Vec<_>>(),
                                    "processed={processed}, feed={donor_feed}, sign={sign}, missing_horizontal={missing_horizontal}, dt={dt}, reverse={reverse}"
                                );
                                for feed in ["prod", donor_feed] {
                                    assert!(got.legs[0].source.split('+').any(|s| s == feed));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn raw_daily_duplicates_retain_observed_climb_rates() {
        check_duplicate_vertical_recovery(false);
    }

    #[test]
    fn processed_duplicates_retain_observed_climb_rates() {
        check_duplicate_vertical_recovery(true);
    }

    #[test]
    fn vertical_rate_donation_requires_fresh_matching_geometry() {
        let times = [0.0, 25.0, 50.0, 75.0, 100.0];
        for processed in [false, true] {
            for rejected in [
                "latitude",
                "longitude",
                "height",
                "stale",
                "missing",
                "infinite",
            ] {
                let mut parts = duplicate_vertical_parts(0.02, "mlat", 1.0, &times, false, true);
                for donor in &mut parts[1].0[0].points {
                    match rejected {
                        "latitude" => donor.lat += 1e-9,
                        "longitude" => donor.lon += 1e-9,
                        "height" => donor.alt_geom_msl += 1.0,
                        "stale" => donor.flags |= pt_flags::STALE,
                        "missing" => donor.vrate_mps = f32::NAN,
                        "infinite" => donor.vrate_mps = f32::INFINITY,
                        _ => unreachable!(),
                    }
                }
                let reference = duplicate_vertical_store(vec![parts[0].clone()], false);
                let got = duplicate_vertical_store(parts, processed);
                assert_eq!(got.legs.len(), 1, "{rejected}, processed={processed}");
                assert_eq!(
                    got.legs[0]
                        .points
                        .iter()
                        .map(stored_point_bits)
                        .collect::<Vec<_>>(),
                    reference.legs[0]
                        .points
                        .iter()
                        .map(stored_point_bits)
                        .collect::<Vec<_>>(),
                    "{rejected}, processed={processed} donated unsupported vertical motion"
                );
                if !processed {
                    assert_eq!(got.legs[0].source, "prod");
                }
            }
            let parts = duplicate_vertical_parts(0.06, "mlat", 1.0, &times, false, true);
            let original_times: Vec<_> = parts[0].0[0].points.iter().map(|p| p.t).collect();
            let got = duplicate_vertical_store(parts, processed);
            assert_eq!(got.n_points(), 2 * times.len());
            assert!(
                got.legs
                    .iter()
                    .flat_map(|l| &l.points)
                    .all(|p| { !original_times.contains(&p.t) || p.vrate_mps.is_nan() })
            );
        }
        let mut parts = duplicate_vertical_parts(0.02, "mlat", 1.0, &times, false, true);
        for preferred in &mut parts[0].0[0].points {
            preferred.alt_baro_m = 900.0;
        }
        for donor in &mut parts[1].0[0].points {
            donor.alt_baro_m = 901.0;
        }
        let got = duplicate_vertical_store(parts, false);
        assert!(got.legs[0].points.iter().all(|p| p.vrate_mps.is_nan()));
        assert_eq!(got.legs[0].source, "prod");

        let parts = duplicate_vertical_parts(0.02, "mlat", 1.0, &times, false, true);
        let main = duplicate_vertical_store(vec![parts[0].clone()], false);
        let mut donor = duplicate_vertical_store(vec![parts[1].clone()], false);
        for p in &mut donor.legs[0].points {
            p.alt_src = alt_src::BARO_CORRECTED;
        }
        let got = merge_stores(vec![main, donor], 300.0);
        assert!(got.legs[0].points.iter().all(|p| p.vrate_mps.is_nan()));
    }

    #[test]
    fn vertical_rate_donation_preserves_existing_rates_preference_and_boundaries() {
        let times = [0.0, 25.0, 60.0, 85.0, 100.0];
        for processed in [false, true] {
            for value in [-0.0, 0.0, 12.0, f32::INFINITY, f32::NEG_INFINITY] {
                let mut parts = duplicate_vertical_parts(0.02, "mlat", 1.0, &times, false, true);
                for p in &mut parts[0].0[0].points {
                    p.vrate_mps = value;
                }
                let reference = duplicate_vertical_store(vec![parts[0].clone()], false);
                let got =
                    seam_roundtrip(&duplicate_vertical_store(parts, processed), "vertical-kept");
                assert_eq!(
                    got.legs[0]
                        .points
                        .iter()
                        .map(stored_point_bits)
                        .collect::<Vec<_>>(),
                    reference.legs[0]
                        .points
                        .iter()
                        .map(stored_point_bits)
                        .collect::<Vec<_>>()
                );
            }
            let mut parts = duplicate_vertical_parts(0.02, "mlat", 1.0, &times, true, true);
            let mut staging =
                duplicate_vertical_parts(-0.02, "staging", 1.0, &times, true, true).remove(1);
            let expected_rates: Vec<_> = staging.0[0]
                .points
                .iter()
                .map(|p| p.vrate_mps.to_bits())
                .collect();
            // A real boundary remains at the same preferred report even when the
            // selected rate came from a differently timed, lower-priority feed.
            let boundary = parts[0].0[0].points[2].t;
            for part in &mut parts {
                let source_boundary = part.0[0].points[2].t;
                part.0[0].leg_boundaries.push(source_boundary, false);
            }
            let source_boundary = staging.0[0].points[2].t;
            staging.0[0].leg_boundaries.push(source_boundary, false);
            for p in &mut parts[1].0[0].points {
                p.vrate_mps += 2.0;
            }
            parts.push(staging);
            parts.reverse();
            let got = seam_roundtrip(
                &duplicate_vertical_store(parts, processed),
                "vertical-priority",
            );
            assert_eq!(got.legs.len(), 2);
            assert_eq!(got.legs[0].points.len(), 2);
            assert_eq!(got.legs[1].points[0].t, boundary);
            assert_ne!(got.legs[1].points[0].flags & pt_flags::NEW_LEG, 0);
            assert_eq!(
                got.legs
                    .iter()
                    .flat_map(|l| &l.points)
                    .map(|p| p.vrate_mps.to_bits())
                    .collect::<Vec<_>>(),
                expected_rates
            );
            assert!(
                got.legs
                    .iter()
                    .all(|l| l.source.split('+').any(|s| s == "staging"))
            );
        }
    }

    #[test]
    fn duplicate_motion_requires_one_complete_fresh_agreeing_report() {
        for processed in [false, true] {
            for rejected in [
                "latitude",
                "longitude",
                "height",
                "stale",
                "missing speed",
                "missing heading",
                "infinite speed",
                "infinite heading",
                "zero speed",
                "supersonic",
                "known speed",
                "known heading",
                "invalid preferred speed",
                "invalid preferred heading",
                "partial donors",
            ] {
                let missing = match rejected {
                    "known speed" | "invalid preferred speed" => (false, true),
                    "known heading" | "invalid preferred heading" => (true, false),
                    _ => (true, true),
                };
                let mut parts = duplicate_motion_parts(0.02, "mlat", missing);
                for p in &mut parts[0].0[0].points {
                    match rejected {
                        "invalid preferred speed" => p.gs_mps = f32::INFINITY,
                        "invalid preferred heading" => p.track_deg = f32::INFINITY,
                        _ => {}
                    }
                }
                let reference = build_store(vec![parts[0].clone()], &spec(), vec![]);
                for donor in &mut parts[1].0[0].points {
                    match rejected {
                        "latitude" => donor.lat += 1e-9,
                        "longitude" => donor.lon += 1e-9,
                        "height" => donor.alt_geom_msl += 1.0,
                        "stale" => donor.flags |= pt_flags::STALE,
                        "missing speed" | "partial donors" => donor.gs_mps = f32::NAN,
                        "missing heading" => donor.track_deg = f32::NAN,
                        "infinite speed" => donor.gs_mps = f32::INFINITY,
                        "infinite heading" => donor.track_deg = f32::INFINITY,
                        "zero speed" => donor.gs_mps = 0.0,
                        "supersonic" => donor.gs_mps = 400.0,
                        "known speed" => donor.gs_mps += 1.0,
                        "known heading" => donor.track_deg += 1.0,
                        "invalid preferred speed" | "invalid preferred heading" => {}
                        _ => unreachable!(),
                    }
                }
                if rejected == "partial donors" {
                    let mut other = duplicate_motion_parts(-0.02, "staging", missing).remove(1);
                    for donor in &mut other.0[0].points {
                        donor.track_deg = f32::NAN;
                    }
                    parts.push(other);
                }
                let result = duplicate_motion_store(parts, processed);
                assert_eq!(result.legs.len(), 1, "{rejected}, processed={processed}");
                assert_eq!(result.n_points(), reference.n_points());
                for (actual, expected) in
                    result.legs[0].points.iter().zip(&reference.legs[0].points)
                {
                    assert_eq!(
                        (actual.gs_mps.to_bits(), actual.track_deg.to_bits()),
                        (expected.gs_mps.to_bits(), expected.track_deg.to_bits()),
                        "{rejected}, processed={processed} donated unsupported motion"
                    );
                    let (mut actual, mut expected) = (*actual, *expected);
                    // Compare the remaining geometry and flags without NaN's unequal semantics.
                    (actual.gs_mps, actual.track_deg) = (0.0, 0.0);
                    (expected.gs_mps, expected.track_deg) = (0.0, 0.0);
                    assert_eq!(actual, expected, "{rejected}, processed={processed}");
                }
            }
        }
    }

    #[test]
    fn duplicate_motion_preserves_complete_reports_feed_priority_and_intervals() {
        for processed in [false, true] {
            let mut complete = duplicate_motion_parts(0.02, "mlat", (false, false));
            let expected = build_store(vec![complete[0].clone()], &spec(), vec![]);
            for p in &mut complete[1].0[0].points {
                p.gs_mps += 10.0;
                p.track_deg += 10.0;
            }
            assert_eq!(
                duplicate_motion_store(complete, processed).legs[0].points,
                expected.legs[0].points
            );
            let mut signed_heading = duplicate_motion_parts(0.02, "mlat", (true, false));
            for p in &mut signed_heading[0].0[0].points {
                p.track_deg = 0.0;
            }
            for p in &mut signed_heading[1].0[0].points {
                p.track_deg = -0.0;
            }
            let signed_heading = duplicate_motion_store(signed_heading, processed);
            assert!(
                signed_heading.legs[0].points.iter().all(|p| {
                    p.gs_mps.is_finite() && p.track_deg.to_bits() == 0.0_f32.to_bits()
                })
            );
            for reverse in [false, true] {
                let mut parts = duplicate_motion_parts(0.02, "staging", (true, true));
                let mut other = duplicate_motion_parts(-0.02, "mlat", (true, true)).remove(1);
                for donor in &mut other.0[0].points {
                    donor.gs_mps += 10.0;
                    donor.track_deg += 10.0;
                }
                parts.push(other);
                if reverse {
                    parts.reverse();
                }
                assert_eq!(
                    duplicate_motion_store(parts, processed).legs[0].points,
                    expected.legs[0].points
                );
            }
            let separated = duplicate_motion_store(
                duplicate_motion_parts(0.06, "mlat", (true, true)),
                processed,
            );
            assert_eq!(separated.n_points(), 18);
            assert_eq!(
                separated.legs[0]
                    .points
                    .iter()
                    .filter(|p| p.gs_mps.is_nan())
                    .count(),
                9
            );
        }
    }

    #[test]
    fn same_day_type_recovery_keeps_first_recognized_feed() {
        let prod = seam_part(T0, T0, "prod", &[seam_row(0.0, 0.02), seam_row(10.0, 0.03)]);
        let mlat = seam_part(
            T0,
            T0,
            "mlat",
            &[seam_row(10.0, 0.08), seam_row(20.0, 0.04)],
        );
        let reference = build_store(vec![prod.clone(), mlat.clone()], &seam_spec(T0), vec![]);
        assert_eq!(reference.legs.len(), 1);
        assert_eq!(reference.n_points(), 3);
        for (prod_type, mlat_type, expected_type) in [
            ("ZZZZ9", "PC12", "PC12"),
            ("", "PC12", "PC12"),
            ("PC12", "C172", "PC12"),
            ("C172", "PC12", "C172"),
            ("ZZZZ9", "ZZZZ8", "ZZZZ9"),
            ("", "ZZZZ8", "ZZZZ8"),
            ("", "", ""),
        ] {
            let mut parts = vec![prod.clone(), mlat.clone()];
            for ((aircraft, _), typ) in parts.iter_mut().zip([prod_type, mlat_type]) {
                aircraft[0].typ = typ.into();
                aircraft[0].engine = engine_class(typ);
            }
            for reverse in [false, true] {
                let mut inputs = parts.clone();
                if reverse {
                    inputs.reverse();
                }
                for keep_unknown in [false, true] {
                    let sp = IngestSpec {
                        keep_unknown,
                        ..seam_spec(T0)
                    };
                    let store = build_store(inputs.clone(), &sp, vec![]);
                    let engine = engine_class(expected_type);
                    if engine == EngineClass::Unknown && !keep_unknown {
                        assert!(store.legs.is_empty());
                        continue;
                    }
                    assert_eq!(store.legs.len(), 1, "prod={prod_type}, mlat={mlat_type}");
                    let leg = &store.legs[0];
                    assert_eq!(leg.typ, expected_type);
                    assert_eq!(leg.engine, engine);
                    assert_eq!(leg.source, "prod+mlat");
                    assert_eq!(leg.points, reference.legs[0].points);
                }
            }
        }
    }

    #[test]
    fn same_day_type_recovery_ignores_boundary_only_sources() {
        let mut boundary = seam_part(
            T0,
            T0,
            "prod",
            &[serde_json::json!([-10, null, null, "ground"])],
        );
        assert!(boundary.0[0].points.is_empty());
        boundary.0[0].typ = "C172".into();
        boundary.0[0].engine = EngineClass::Piston;
        boundary.0[0].reg = "BOUNDARY_ONLY".into();
        let mut airborne = seam_part(
            T0,
            T0,
            "mlat",
            &[seam_row(20.0, 0.04), seam_row(30.0, 0.05)],
        );
        airborne.0[0].typ = "ZZZZ9".into();
        airborne.0[0].engine = EngineClass::Unknown;
        for keep_unknown in [false, true] {
            let sp = IngestSpec {
                keep_unknown,
                ..seam_spec(T0)
            };
            let store = build_store(vec![boundary.clone(), airborne.clone()], &sp, vec![]);
            if keep_unknown {
                assert_eq!(store.legs.len(), 1);
                let leg = &store.legs[0];
                assert_eq!(leg.typ, "ZZZZ9");
                assert_eq!(leg.engine, EngineClass::Unknown);
                assert!(leg.reg.is_empty());
                assert_eq!(leg.points.len(), 2);
                assert_ne!(leg.points[0].flags & pt_flags::NEW_LEG, 0);
            } else {
                assert!(store.legs.is_empty());
            }
        }
    }

    #[test]
    fn jet_policy_applies_after_cross_feed_type_reconciliation() {
        let mut prod = seam_part(T0, T0, "prod", &[seam_row(0.0, 0.02), seam_row(10.0, 0.03)]);
        let mut mlat = seam_part(
            T0,
            T0,
            "mlat",
            &[seam_row(10.0, 0.03), seam_row(20.0, 0.04)],
        );
        prod.0[0].typ = "ZZZZ9".into();
        prod.0[0].engine = EngineClass::Unknown;
        mlat.0[0].typ = "B738".into();
        mlat.0[0].engine = EngineClass::Jet;
        for include_jets in [false, true] {
            for reverse in [false, true] {
                let mut parts = vec![prod.clone(), mlat.clone()];
                if reverse {
                    parts.reverse();
                }
                let sp = IngestSpec {
                    include_jets,
                    keep_unknown: false,
                    ..seam_spec(T0)
                };
                let store = build_store(parts, &sp, vec![]);
                assert_eq!(store.meta.stats["include_jets"], include_jets);
                assert_eq!(store.legs.len(), usize::from(include_jets));
                if include_jets {
                    let leg = &store.legs[0];
                    assert_eq!(leg.typ, "B738");
                    assert_eq!(leg.engine, EngineClass::Jet);
                    assert_eq!(leg.source, "prod+mlat");
                    assert_eq!(leg.points.len(), 3);
                    assert_eq!(leg.t0(), T0);
                    assert_eq!(leg.t1(), T0 + 20.0);
                } else {
                    assert_eq!(store.meta.stats["jets_dropped"], 1);
                }
            }
        }
    }

    #[test]
    fn splits_on_gap_and_flag() {
        let sp = spec();
        let rows = [
            r#"[70000.0, 40.5, -73.9, 5000, 200, 90, 0, 0, null, "adsb_icao", 5100, 0, null, null]"#,
            r#"[70010.0, 40.5, -73.8, 5000, 200, 90, 0, 0, null, "adsb_icao", 5100, 0, null, null]"#,
            r#"[70100.0, 40.5, -73.7, 5000, 200, 90, 2, 0, null, "adsb_icao", 5100, 0, null, null]"#,
            r#"[70110.0, 40.5, -73.6, 5000, 200, 90, 0, 0, null, "adsb_icao", 5100, 0, null, null]"#,
            r#"[72000.0, 40.5, -73.5, 5000, 200, 90, 0, 0, null, "adsb_icao", 5100, 0, null, null]"#,
            r#"[72010.0, 40.5, -73.4, 5000, 200, 90, 0, 0, null, "adsb_icao", 5100, 0, null, null]"#,
        ];
        let j = format!(
            r#"{{"icao":"c0ffee","t":"P28A","timestamp":{T0},"trace":[{}]}}"#,
            rows.join(",")
        );
        let tarb = tar_of(&[("./traces/ee/trace_full_c0ffee.json", gz(&j))]);
        let p = ingest_reader(std::io::Cursor::new(tarb), "prod", &sp, &|_| {}).unwrap();
        let store = build_store(vec![p], &sp, vec![]);
        let keys: Vec<(&str, usize)> = store
            .legs
            .iter()
            .map(|l| (l.key.as_str(), l.points.len()))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("c0ffee_20260908_0", 2),
                ("c0ffee_20260908_1", 2),
                ("c0ffee_20260908_2", 2)
            ]
        );
        assert_eq!(store.legs[0].source, "prod");
        assert_eq!(store.legs[0].engine, EngineClass::Piston);
    }

    #[test]
    fn merge_across_days() {
        let mk = |t0: f64, n: usize, lbl: &str| {
            let mut st = build_store(vec![], &spec(), vec![lbl.into()]);
            st.legs.push(FlightLeg {
                key: "x".into(),
                icao: "abc123".into(),
                reg: "".into(),
                typ: "PC12".into(),
                source: "prod".into(),
                engine: EngineClass::Turboprop,
                points: (0..n)
                    .map(|i| TrackPoint {
                        t: t0 + i as f64 * 10.0,
                        lat: 40.5,
                        lon: -73.5,
                        alt_m: 1000.0,
                        gs_mps: 60.0,
                        track_deg: 90.0,
                        vrate_mps: 0.0,
                        alt_src: alt_src::GEOM,
                        flags: 0,
                    })
                    .collect(),
            });
            st
        };
        let a = mk(T0 + 86_400.0 - 50.0, 5, "d1"); // ends at 23:59:50
        let b = mk(T0 + 86_400.0 + 5.0, 5, "d2"); // continues after midnight
        let c = mk(T0 + 86_400.0 + 7200.0, 3, "d2b");
        let m = merge_stores(vec![a, b, c], 300.0);
        assert_eq!(m.legs.len(), 2);
        assert_eq!(m.legs[0].points.len(), 10);
        assert_eq!(m.legs[0].key, "abc123_20260908_0");
        assert_eq!(m.legs[1].key, "abc123_20260909_1");
        assert_eq!(m.meta.stats["cross_store_joins"], 1);
        assert_eq!(
            m.meta.sources,
            vec!["d1".to_string(), "d2".to_string(), "d2b".to_string()]
        );
    }

    fn merge_test_point(t: f64, flags: u8) -> TrackPoint {
        TrackPoint {
            t,
            lat: 40.876466,
            lon: -73.524951,
            alt_m: 1000.0,
            gs_mps: 90.0,
            track_deg: 90.0,
            vrate_mps: 0.0,
            alt_src: alt_src::GEOM,
            flags,
        }
    }

    fn merge_test_store(points: Vec<TrackPoint>, label: &str) -> TrackStore {
        TrackStore {
            meta: StoreMeta {
                version: STORE_VERSION,
                bbox: fdop_types::BBox::new(40.0, -74.0, 41.0, -73.0),
                t_start: points.first().unwrap().t,
                t_end: points.last().unwrap().t,
                geoid_n_m: -32.0,
                sources: vec![label.into()],
                stats: serde_json::json!({}),
                created_unix: T0,
            },
            legs: vec![FlightLeg {
                key: label.into(),
                icao: "abc123".into(),
                reg: "TEST".into(),
                typ: "PC12".into(),
                source: "prod+mlat".into(),
                engine: EngineClass::Turboprop,
                points,
            }],
        }
    }

    fn regional_visit_stores() -> (TrackStore, TrackStore) {
        let points: Vec<_> = (0..13)
            .map(|i| {
                let mut p = merge_test_point(i as f64 * 10.0, 0);
                p.lat = 0.1;
                p.lon = 0.1 + p.t * 90.0 / 111_320.0;
                p
            })
            .collect();
        let full = merge_test_store(points, "continuous");
        let mut visits = full.clone();
        visits.legs.clear();
        for (i, start) in [0, 5, 10].into_iter().enumerate() {
            let mut leg = full.legs[0].clone();
            leg.key = format!("visit{i}");
            leg.points = leg.points[start..start + 3].to_vec();
            if i > 0 {
                leg.points[0].flags |= pt_flags::CLIPPED_BEFORE;
            }
            if i < 2 {
                leg.points[2].flags |= pt_flags::CLIPPED_AFTER;
            }
            visits.legs.push(leg);
        }
        (visits, full)
    }

    #[test]
    fn regional_merge_recovers_three_witnessed_visits_in_either_order() {
        for reverse in [false, true] {
            let (visits, full) = regional_visit_stores();
            let expected = full.legs[0].points.clone();
            let mut stores = vec![visits, full];
            if reverse {
                stores.reverse();
            }
            assert_eq!(merge_stores(stores.clone(), 300.0).legs.len(), 3);
            let merged = merge_regional_stores(stores, 300.0);
            assert_eq!(merged.legs.len(), 1);
            assert_eq!(merged.legs[0].points, expected);
            assert_eq!(merged.meta.stats["cross_store_joins"], 3);
        }
    }

    #[test]
    fn regional_rejoin_requires_original_span_and_fresh_matching_positions() {
        for problem in [
            "stitched_span",
            "position",
            "stale",
            "unclipped",
            "ground",
            "new_leg",
        ] {
            for reverse in [false, true] {
                let (mut visits, mut full) = regional_visit_stores();
                let mut extra = Vec::new();
                match problem {
                    "stitched_span" => {
                        // These two donors merge into a continuous envelope, but
                        // neither original leg spans the first clipped excursion.
                        let mut tail = full.clone();
                        tail.legs[0].points = tail.legs[0].points[4..].to_vec();
                        full.legs[0].points.truncate(5);
                        extra.push(tail);
                    }
                    "position" => full.legs[0].points[5].lon += 0.01,
                    "stale" => full.legs[0].points[5].flags |= pt_flags::STALE,
                    "unclipped" => visits.legs[1].points[0].flags &= !pt_flags::CLIPPED_BEFORE,
                    "ground" | "new_leg" => {
                        // Exact boundary metadata survives even without a
                        // retained report at its time, inside the cropped gap.
                        let mut boundaries = BoundaryEvents::default();
                        boundaries.push(35.0, problem == "ground");
                        visits.meta.stats["leg_boundaries"] =
                            serde_json::json!({"abc123": boundaries});
                    }
                    _ => unreachable!(),
                }
                let mut stores = vec![visits, full];
                stores.extend(extra);
                if reverse {
                    stores.reverse();
                }
                let merged = merge_regional_stores(stores, 300.0);
                assert!(
                    merged.legs.len() > 1,
                    "{problem}, reverse={reverse}: unproved visits must stay separate"
                );
                assert!(
                    merged
                        .legs
                        .windows(2)
                        .any(|pair| pair[1].t0() <= pair[0].t1()),
                    "{problem}, reverse={reverse}: fetch must still see the ambiguous overlap"
                );
            }
        }
    }

    #[test]
    fn regional_merge_preserves_disjoint_flights_and_refuses_conflicting_identity() {
        for problem in ["registration", "type", "disjoint"] {
            for reverse in [false, true] {
                let (visits, mut full) = regional_visit_stores();
                match problem {
                    "registration" => full.legs[0].reg = "DIFFERENT".into(),
                    "type" => {
                        full.legs[0].typ = "C172".into();
                        full.legs[0].engine = EngineClass::Piston;
                    }
                    "disjoint" => {
                        for p in &mut full.legs[0].points {
                            p.t += 1000.0;
                        }
                    }
                    _ => unreachable!(),
                }
                let mut stores = vec![visits, full];
                if reverse {
                    stores.reverse();
                }
                let merged = merge_regional_stores(stores, 300.0);
                assert_eq!(merged.legs.len(), 4, "{problem}, reverse={reverse}");
                assert_eq!(merged.n_points(), 22, "no input leg may be discarded");
            }
        }
    }

    #[test]
    fn processed_duplicate_remaps_point_directly_to_final_survivors() {
        for epoch in [0.0, T0] {
            let t0 = epoch + 40.0;
            let t1 = t0 + 0.015625;
            let t2 = t0 + 0.03125;
            let separate = t0 + 0.0625;
            let p = merge_test_point;
            let points = vec![
                p(t0, pt_flags::MLAT | pt_flags::NEW_LEG),
                p(t1, pt_flags::STALE),
                p(t1, 0),
                p(t2, pt_flags::STALE),
                p(t2, 0),
                p(separate, 0),
            ];
            let merge = StoreMerge {
                anchors: vec![0, 5],
                feed_ranks: [
                    Feed::Mlatonly,
                    Feed::Prod,
                    Feed::Staging,
                    Feed::Prod,
                    Feed::Prod,
                    Feed::Prod,
                ]
                .into_iter()
                .map(|feed| Some(feed.rank()))
                .collect(),
            };
            let mut remaps = HashMap::new();
            let kept = dedupe_store_points(points, merge, &mut remaps);
            assert_eq!(kept, [p(t2, pt_flags::NEW_LEG), p(separate, 0)]);
            // Both later timestamps first lose, then win on another report at the
            // same instant. Neither can retain an outgoing map after becoming final.
            assert_eq!(remaps.get(&t0.to_bits()), Some(&t2));
            assert_eq!(remaps.get(&t1.to_bits()), Some(&t2));
            assert_eq!(remaps.len(), 2);
            assert!(!remaps.contains_key(&t2.to_bits()));
            assert!(!remaps.contains_key(&separate.to_bits()));

            let mut boundaries = BoundaryEvents {
                ground: vec![(epoch + 20.0, epoch + 21.0)],
                new_leg: vec![t0, t1, t2, separate],
            };
            boundaries.remap_duplicates(&remaps);
            assert_eq!(boundaries.new_leg, [t2, separate]);
            assert_eq!(boundaries.ground, [(epoch + 20.0, epoch + 21.0)]);
        }
    }

    #[test]
    fn repeated_duplicate_times_keep_cross_store_leg_boundaries() {
        for epoch in [0.0, T0] {
            for (initial_flags, initial_feed, final_feed) in [
                (0, "staging", "prod"),
                (pt_flags::MLAT, "prod+mlat", "prod+mlat"),
            ] {
                let p = |t, flags| merge_test_point(epoch + t, flags);
                let mut initial = merge_test_store(
                    vec![
                        p(-10.0, 0),
                        p(0.0, 0),
                        p(40.0, initial_flags | pt_flags::NEW_LEG),
                        p(60.0, 0),
                    ],
                    "initial",
                );
                initial.legs[0].source = initial_feed.into();
                let mut stale = merge_test_store(
                    vec![p(-5.0, 0), p(40.03125, pt_flags::STALE), p(60.0, 0)],
                    "stale",
                );
                stale.legs[0].source = final_feed.into();
                let mut fresh = merge_test_store(
                    vec![p(-1.0, 0), p(40.03125, 0), p(60.0, 0)],
                    "fresh",
                );
                fresh.legs[0].source = final_feed.into();
                for reverse in [false, true] {
                    let mut stores = vec![initial.clone(), stale.clone(), fresh.clone()];
                    if reverse {
                        stores.reverse();
                    }
                    let merged = merge_stores(stores, 300.0);
                    assert_eq!(merged.legs.len(), 2);
                    assert_eq!(merged.meta.stats["cross_store_joins"], 2);
                    assert_eq!(
                        merged.legs[0].points,
                        [
                            p(-10.0, 0),
                            p(-5.0, 0),
                            p(-1.0, 0),
                            p(0.0, pt_flags::NEW_LEG_AFTER),
                        ]
                    );
                    assert_eq!(
                        merged.legs[1].points,
                        [p(40.03125, pt_flags::NEW_LEG), p(60.0, 0)]
                    );
                    let boundaries: LegBoundaries =
                        serde_json::from_value(merged.meta.stats["leg_boundaries"].clone())
                            .unwrap();
                    assert_eq!(boundaries["abc123"].new_leg, [epoch + 40.03125]);
                    assert!(boundaries["abc123"].ground.is_empty());
                    for leg in &merged.legs {
                        assert_eq!(leg.icao, "abc123");
                        assert_eq!(leg.reg, "TEST");
                        assert_eq!(leg.typ, "PC12");
                        assert_eq!(leg.engine, EngineClass::Turboprop);
                    }
                }
            }
        }
    }

    fn merge_feed_store(
        feed: &str,
        samples: &[(f64, f64, f64)],
        position_source: Option<&str>,
    ) -> TrackStore {
        merge_feed_flagged_store(feed, samples, position_source, false)
    }

    fn merge_feed_flagged_store(
        feed: &str,
        samples: &[(f64, f64, f64)],
        position_source: Option<&str>,
        stale: bool,
    ) -> TrackStore {
        let midnight = T0 + 86_400.0;
        let enu = fdop_types::geo::Enu::new(40.876466, -73.524951, 0.0);
        let rows: Vec<_> = samples
            .iter()
            .map(|&(dt, north_error, height_error)| {
                let (lat, lon, height) =
                    enu.to_geodetic([90.0 * dt, 800.0 + north_error, 1000.0 + height_error]);
                let mut row = serde_json::json!([
                    dt,
                    lat,
                    lon,
                    height / fdop_types::FT_TO_M,
                    90.0 / fdop_types::KT_TO_MPS,
                    90,
                    if stale { 13 } else { 12 },
                    0,
                    null
                ]);
                if let Some(source) = position_source {
                    row.as_array_mut()
                        .unwrap()
                        .extend([serde_json::json!(source), serde_json::Value::Null]);
                }
                row
            })
            .collect();
        let sp = IngestSpec {
            bbox: fdop_types::BBox::new(40.7, -73.8, 41.1, -73.0),
            t_start: midnight - 60.0,
            t_end: midnight + 360.0,
            geoid_n_m: 0.0,
            keep_unknown: false,
            include_jets: false,
        };
        let raw = ingest_reader(
            std::io::Cursor::new(seam_tar(midnight, &rows)),
            feed,
            &sp,
            &|_| {},
        )
        .unwrap();
        let store = build_store(vec![raw], &sp, vec![feed.into()]);
        assert_eq!(store.legs.len(), 1);
        assert_eq!(store.n_points(), samples.len());
        store
    }

    #[test]
    fn cross_store_fresh_duplicates_recover_observed_geometry() {
        use fdop_types::geo::{Enu, norm, sub};

        let midnight = T0 + 86_400.0;
        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let truth = [-20.0, -10.0, 0.0, 10.0, 20.0].map(|t| (t, 0.0, 0.0));
        for (stale_feed, fresh_feed, stale_source, fresh_source) in [
            ("prod", "staging", "adsb_icao", "adsb_icao"),
            ("prod", "mlat", "adsb_icao", "mlat"),
            ("prod", "prod", "adsb_icao", "mlat"),
            ("prod", "staging", "mlat", "mlat"),
        ] {
            let fresh = merge_feed_store(fresh_feed, &truth, Some(fresh_source));
            let expected = fresh.legs[0].points.clone();
            let fresh = seam_roundtrip(&fresh, "fresh-duplicates");
            for dt in [-0.03125, 0.0, 0.03125] {
                let displaced = truth.map(|(t, _, _)| (t + dt, 1100.0, -200.0));
                let stale =
                    merge_feed_flagged_store(stale_feed, &displaced, Some(stale_source), true);
                let stale = seam_roundtrip(&stale, "stale-duplicates");
                assert!(
                    stale.legs[0]
                        .points
                        .iter()
                        .all(|p| p.flags & pt_flags::STALE != 0)
                );
                for reverse in [false, true] {
                    let mut stores = vec![stale.clone(), fresh.clone()];
                    if reverse {
                        stores.reverse();
                    }
                    let merged = merge_stores(stores, 300.0);
                    assert_eq!(merged.legs.len(), 1);
                    for p in &merged.legs[0].points {
                        let position = enu.from_geodetic(p.lat, p.lon, p.alt_m as f64);
                        let error = norm(sub(position, [90.0 * (p.t - midnight), 800.0, 1000.0]));
                        assert!(
                            error < 0.01,
                            "{stale_feed}/{fresh_feed}, {stale_source}/{fresh_source}, dt={dt}, reverse={reverse}: trajectory error {error:.1} m"
                        );
                    }
                    assert_eq!(merged.legs[0].points, expected);
                }
            }
        }
    }

    #[test]
    fn cross_day_feed_priority_recovers_unlabelled_geometry() {
        use fdop_types::geo::{Enu, norm, sub};

        let midnight = T0 + 86_400.0;
        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let truth = [-20.0, -10.0, 0.0, 10.0, 20.0].map(|t| (t, 0.0, 0.0));
        let expected = merge_feed_store("prod", &truth, None).legs.remove(0).points;
        // The feed and the per-position source are different evidence. Real trace rows may
        // omit the latter or leave it blank; that must not erase a known feed preference.
        for position_source in [None, Some("")] {
            for (secondary, primary) in [("mlat", "prod"), ("mlat", "staging"), ("staging", "prod")]
            {
                for offset in [-0.03125, 0.0, 0.03125] {
                    let secondary_store = merge_feed_store(
                        secondary,
                        &[
                            (-20.0, 0.0, 0.0),
                            (-10.0, 0.0, 0.0),
                            (offset, 1100.0, -200.0),
                            (10.0 + offset, 1100.0, -200.0),
                        ],
                        position_source,
                    );
                    let primary_store = merge_feed_store(primary, &truth[2..], position_source);
                    for reverse in [false, true] {
                        let mut stores = vec![secondary_store.clone(), primary_store.clone()];
                        if reverse {
                            stores.reverse();
                        }
                        let merged = merge_stores(stores, 300.0);
                        assert_eq!(merged.legs.len(), 1);
                        for p in &merged.legs[0].points {
                            let position = enu.from_geodetic(p.lat, p.lon, p.alt_m as f64);
                            let error =
                                norm(sub(position, [90.0 * (p.t - midnight), 800.0, 1000.0]));
                            assert!(
                                error < 0.01,
                                "{secondary}/{primary}, source={position_source:?}, offset={offset}, reverse={reverse}: trajectory error {error:.1} m at {}",
                                p.t - midnight
                            );
                            assert_eq!(p.flags & pt_flags::MLAT, 0);
                        }
                        assert_eq!(merged.legs[0].points, expected);
                    }
                }
            }
        }
    }

    #[test]
    fn cross_day_feed_priority_respects_position_source_and_ambiguous_origins() {
        let first_samples = [(-10.0, 0.0, 0.0), (0.0, 1100.0, -200.0), (10.0, 0.0, 0.0)];
        let next_samples = [(-5.0, 0.0, 0.0), (0.0, 0.0, 0.0), (20.0, 0.0, 0.0)];
        let first = merge_feed_store("mlat", &first_samples, Some("adsb_icao"));
        let next = merge_feed_store("prod", &next_samples, Some("mlat"));
        let retained = first.legs[0].points[1];
        for reverse in [false, true] {
            let mut stores = vec![first.clone(), next.clone()];
            if reverse {
                stores.reverse();
            }
            let merged = merge_stores(stores, 300.0);
            assert_eq!(
                merged.legs[0].points[2], retained,
                "explicit position quality wins"
            );
        }
        // A mixed leg cannot identify the originating feed of any individual point.
        // Neither an ambiguous incumbent nor an ambiguous challenger supplies a tie-break.
        for (first_source, next_source) in [
            ("prod+mlat", "prod"),
            ("unknown", "prod"),
            ("mlat", "prod+mlat"),
            ("mlat", "unknown"),
        ] {
            let mut first = merge_feed_store("mlat", &first_samples, None);
            let mut next = merge_feed_store("prod", &next_samples, None);
            first.legs[0].source = first_source.into();
            next.legs[0].source = next_source.into();
            let merged = merge_stores(vec![first, next], 300.0);
            assert_eq!(
                merged.legs[0].points[2], retained,
                "{first_source}/{next_source}"
            );
        }
    }

    #[test]
    fn cross_day_feed_priority_preserves_duplicate_intervals_and_join_limit() {
        let store = |feed, times: &[f64]| {
            let samples: Vec<_> = times.iter().map(|&t| (t, 0.0, 0.0)).collect();
            merge_feed_store(feed, &samples, None)
        };
        let offsets = |leg: &FlightLeg| -> Vec<_> {
            leg.points.iter().map(|p| p.t - (T0 + 86_400.0)).collect()
        };
        let merged = merge_stores(
            vec![
                store("mlat", &[-10.0, 0.0, 0.0625, 10.0]),
                store("prod", &[-5.0, 0.03125, 10.0]),
                store("staging", &[5.0, 20.0]),
            ],
            300.0,
        );
        assert_eq!(
            offsets(&merged.legs[0]),
            [-10.0, -5.0, 0.03125, 0.0625, 5.0, 10.0, 20.0]
        );
        let shifted = merge_stores(
            vec![
                store("mlat", &[-10.0, 0.0, 0.09375, 10.0]),
                store("prod", &[-5.0, 0.03125, 10.0]),
                store("mlat", &[-1.0, -0.03125, 20.0]),
            ],
            300.0,
        );
        assert_eq!(
            offsets(&shifted.legs[0]),
            [-10.0, -5.0, -1.0, -0.03125, 0.09375, 10.0, 20.0]
        );
        let separated = merge_stores(
            vec![
                store("mlat", &[-10.0, 0.0]),
                store("prod", &[-5.0, 0.03125]),
                store("prod", &[300.015625, 320.0]),
            ],
            300.0,
        );
        assert_eq!(separated.legs.len(), 2);
        assert_eq!(offsets(&separated.legs[0]), [-10.0, -5.0, 0.03125]);
    }

    #[test]
    fn cross_day_type_recovery_keeps_first_recognized_type() {
        for (first_known, later_known) in [("PC12", "C172"), ("C172", "PC12")] {
            let stores = ["ZZZZ9", first_known, later_known]
                .into_iter()
                .enumerate()
                .map(|(i, typ)| {
                    let start = T0 + i as f64 * 20.0;
                    let mut store = merge_test_store(
                        vec![
                            merge_test_point(start, 0),
                            merge_test_point(start + 10.0, 0),
                        ],
                        typ,
                    );
                    store.legs[0].typ = typ.into();
                    store.legs[0].engine = engine_class(typ);
                    store
                })
                .collect();
            let merged = merge_stores(stores, 300.0);
            assert_eq!(merged.legs.len(), 1);
            assert_eq!(merged.legs[0].points.len(), 6);
            assert_eq!(merged.legs[0].typ, first_known);
            assert_eq!(merged.legs[0].engine, engine_class(first_known));
        }
    }

    #[test]
    fn cross_day_merge_keeps_non_mlat_geometry() {
        let midnight = T0 + 86_400.0;
        let point = |offset: f64, mlat: bool| {
            let mut p = merge_test_point(midnight + offset, 0);
            // A 90 m/s eastbound flight. The duplicate MLAT reports have an independent
            // 1.1 km northward error and a 200 m height error; they must not bend its seam.
            p.lon +=
                (90.0 * offset / fdop_types::geo::EARTH_R).to_degrees() / p.lat.to_radians().cos();
            if mlat {
                p.lat += 0.01;
                p.alt_m -= 200.0;
                p.alt_src = alt_src::BARO_RAW;
                p.flags = pt_flags::MLAT;
            }
            p
        };
        for offset in [-0.03125, 0.0, 0.03125] {
            for reverse_stores in [false, true] {
                let a = merge_test_store(
                    vec![
                        point(-10.0, false),
                        point(offset, true),
                        point(10.0 + offset, true),
                    ],
                    "day1",
                );
                let b = merge_test_store(
                    vec![point(0.0, false), point(10.0, false), point(20.0, false)],
                    "day2",
                );
                let stores = if reverse_stores {
                    vec![b, a]
                } else {
                    vec![a, b]
                };
                let merged = merge_stores(stores, 300.0);
                assert_eq!(merged.legs.len(), 1);
                let leg = &merged.legs[0];
                let expected: Vec<_> = [-10.0, 0.0, 10.0, 20.0]
                    .into_iter()
                    .map(|t| point(t, false))
                    .collect();
                assert_eq!(
                    leg.points, expected,
                    "MLAT offset={offset}, reverse_stores={reverse_stores}"
                );
                assert_eq!(leg.key, "abc123_20260908_0");
                assert_eq!(leg.icao, "abc123");
                assert_eq!(leg.reg, "TEST");
                assert_eq!(leg.typ, "PC12");
                assert_eq!(merged.meta.stats["cross_store_joins"], 1);
            }
        }
    }

    #[test]
    fn cross_store_duplicate_priority_keeps_cluster_boundaries() {
        let p = merge_test_point;
        let merged = merge_stores(
            vec![
                merge_test_store(vec![p(0.0, pt_flags::MLAT), p(0.0625, 0)], "a"),
                merge_test_store(vec![p(0.03125, 0), p(10.0, 0)], "b"),
                merge_test_store(vec![p(5.0, 0), p(20.0, 0)], "c"),
            ],
            300.0,
        );
        // A later, preferred representative does not extend the original 0..0.05 group,
        // either immediately or when the already merged leg is joined to a third store.
        assert_eq!(
            merged.legs[0].points,
            [
                p(0.03125, 0),
                p(0.0625, 0),
                p(5.0, 0),
                p(10.0, 0),
                p(20.0, 0)
            ]
        );
        let at_boundary = merge_stores(
            vec![
                merge_test_store(vec![p(0.0, pt_flags::MLAT), p(10.0, 0)], "a"),
                merge_test_store(vec![p(DEDUPE_S, 0), p(20.0, 0)], "b"),
            ],
            300.0,
        );
        assert_eq!(
            at_boundary.legs[0].points,
            [
                p(0.0, pt_flags::MLAT),
                p(DEDUPE_S, 0),
                p(10.0, 0),
                p(20.0, 0)
            ]
        );
    }

    #[test]
    fn cross_store_priority_preserves_join_boundary() {
        let p = merge_test_point;
        let merged = merge_stores(
            vec![
                merge_test_store(vec![p(-10.0, 0), p(0.0, pt_flags::MLAT)], "a"),
                merge_test_store(vec![p(-5.0, 0), p(0.03125, 0)], "b"),
                merge_test_store(vec![p(300.015625, 0), p(320.0, 0)], "c"),
            ],
            300.0,
        );
        // The preferred point is later, but choosing it does not close a gap that the
        // original duplicate group left beyond the join limit.
        assert_eq!(merged.legs.len(), 2);
        assert_eq!(
            merged.legs[0].points,
            [p(-10.0, 0), p(-5.0, 0), p(0.03125, 0)]
        );
        assert_eq!(merged.legs[1].points, [p(300.015625, 0), p(320.0, 0)]);
        assert_eq!(merged.meta.stats["cross_store_joins"], 1);
    }

    #[test]
    fn cross_store_priority_handles_interleaved_reports() {
        let p = merge_test_point;
        let merged = merge_stores(
            vec![
                merge_test_store(
                    vec![
                        p(-10.0, 0),
                        p(0.0, pt_flags::MLAT),
                        p(0.0625, 0),
                        p(10.0, 0),
                    ],
                    "a",
                ),
                merge_test_store(vec![p(-5.0, 0), p(0.046875, 0), p(10.0, 0)], "b"),
                merge_test_store(
                    vec![
                        p(-1.0, 0),
                        p(-0.03125, pt_flags::MLAT),
                        p(0.03125, 0),
                        p(20.0, 0),
                    ],
                    "c",
                ),
            ],
            300.0,
        );
        // The third store introduces a point before an earlier duplicate group. Preserve
        // the surviving original intervals, rather than moving a preferred report into an
        // older group and emitting it out of order or outside its 0.05 s interval.
        assert_eq!(
            merged.legs[0].points,
            [
                p(-10.0, 0),
                p(-5.0, 0),
                p(-1.0, 0),
                p(-0.03125, pt_flags::MLAT),
                p(0.03125, 0),
                p(10.0, 0),
                p(20.0, 0),
            ]
        );
        assert!(merged.legs[0].points.windows(2).all(|p| p[0].t < p[1].t));
    }

    #[test]
    fn cross_store_equal_priorities_keep_previous_tie_behavior() {
        for flags in [
            0,
            pt_flags::MLAT,
            pt_flags::STALE,
            pt_flags::STALE | pt_flags::MLAT,
        ] {
            for offset in [0.0, 0.03125] {
                for reverse_stores in [false, true] {
                    let first = merge_test_point(0.0, flags);
                    let mut second = merge_test_point(offset, flags);
                    second.alt_m += 50.0;
                    let a = merge_test_store(vec![first, merge_test_point(10.0, flags)], "a");
                    let b = merge_test_store(vec![second, merge_test_point(20.0, flags)], "b");
                    let stores = if reverse_stores {
                        vec![b, a]
                    } else {
                        vec![a, b]
                    };
                    let merged = merge_stores(stores, 300.0);
                    let expected = if offset == 0.0 && reverse_stores {
                        second
                    } else {
                        first
                    };
                    assert_eq!(merged.legs[0].points[0], expected);
                    assert_eq!(merged.legs[0].points.len(), 3);
                }
            }
        }
    }

    #[test]
    fn cross_store_equal_priorities_preserve_three_store_clusters() {
        for flags in [0, pt_flags::MLAT] {
            let p = |t| merge_test_point(t, flags);
            let merged = merge_stores(
                vec![
                    merge_test_store(vec![p(-10.0), p(0.0), p(0.09375), p(10.0)], "a"),
                    merge_test_store(vec![p(-5.0), p(0.03125), p(10.0)], "b"),
                    merge_test_store(vec![p(-1.0), p(-0.03125), p(20.0)], "c"),
                ],
                300.0,
            );
            // B's 0.03125 was discarded with A's 0.0 before C shifted the anchor.
            // No quality improved, so final selection must not resurrect that sample.
            assert_eq!(merged.legs.len(), 1);
            assert_eq!(
                merged.legs[0].points,
                [
                    p(-10.0),
                    p(-5.0),
                    p(-1.0),
                    p(-0.03125),
                    p(0.09375),
                    p(10.0),
                    p(20.0),
                ]
            );
            assert_eq!(merged.meta.stats["cross_store_joins"], 2);
        }
    }

    #[test]
    fn cross_store_equal_priorities_preserve_reintroduced_payload() {
        for flags in [0, pt_flags::MLAT] {
            let p = |t| merge_test_point(t, flags);
            let mut discarded = p(0.03125);
            discarded.alt_m = 1100.0;
            let mut retained = p(0.03125);
            retained.alt_m = 1300.0;
            let merged = merge_stores(
                vec![
                    merge_test_store(vec![p(-10.0), p(0.0), p(10.0)], "a"),
                    merge_test_store(vec![p(-5.0), discarded, p(10.0)], "b"),
                    merge_test_store(vec![p(-1.0), p(-0.03125), retained, p(20.0)], "c"),
                ],
                300.0,
            );
            // C reintroduces this timestamp after B's report was already discarded.
            // A same-quality raw report cannot replace the original surviving payload.
            assert_eq!(merged.legs.len(), 1);
            assert_eq!(
                merged.legs[0].points,
                [
                    p(-10.0),
                    p(-5.0),
                    p(-1.0),
                    p(-0.03125),
                    retained,
                    p(10.0),
                    p(20.0),
                ]
            );
            assert_eq!(merged.meta.stats["cross_store_joins"], 2);
        }
    }

    #[test]
    fn cross_store_priority_does_not_join_same_store_legs() {
        let p = merge_test_point;
        let mut a = merge_test_store(vec![p(0.0, 0), p(10.0, pt_flags::MLAT)], "a");
        let returning = merge_test_store(vec![p(30.0, 0), p(40.0, 0)], "return");
        a.meta.t_end = returning.meta.t_end;
        a.legs.extend(returning.legs);
        let b = merge_test_store(vec![p(10.03125, 0), p(20.0, 0)], "b");
        let merged = merge_stores(vec![a, b], 300.0);
        assert_eq!(merged.legs.len(), 2);
        assert_eq!(
            merged.legs[0].points,
            [p(0.0, 0), p(10.03125, 0), p(20.0, 0)]
        );
        assert_eq!(merged.legs[1].points, [p(30.0, 0), p(40.0, 0)]);
        assert_eq!(merged.legs[0].key, "abc123_19700101_0");
        assert_eq!(merged.legs[1].key, "abc123_19700101_1");
        assert_eq!(merged.meta.stats["cross_store_joins"], 1);
    }
}
