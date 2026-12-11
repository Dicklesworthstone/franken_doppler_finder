//! Flight-centric geolocation search over ADS-B tracks.
//!
//! Every measured event constrains a still-air fitted distance in `d_gate`, speed in
//! `v_gate`, and curve centre at recording time `t_rec`. The propagation medium maps each
//! physical aircraft CPA into these fitted coordinates; wind changes their scales separately
//! and can shift the centre from the geometric CPA's heard time.
//! For an aircraft at position p with velocity v, the ground points
//! whose CPA is *now* lie on the line perpendicular to the horizontal velocity, displaced
//! along-track by a = H*vU/vH (H = height above the observer), at cross-track offsets b with
//! a^2 + b^2 + H^2 = d^2. Sampling every track every <= 2 s / 400 m and every such line every
//! 400 m gives, per event, a cloud of hypotheses (position, implied recording start
//! t_s from the medium-adjusted fitted centre). Two events at the same place must agree on BOTH
//! position and t_s, so a spatiotemporal hash join of two events' clouds yields the candidate
//! (flight, flight, place, clock) combinations.
//!
//! Stages: hypotheses -> pair join -> quick trace check at the joined point -> fine 100 m grid
//! with exact CPAs, gates and joint clock-locked trace scoring -> confirmers (other events
//! explained at the same place and clock) and unheard close passes -> ranking -> 25 m
//! refinement with a chi-square confidence region.

use crate::measure::MeasuredEvent;
use crate::track::{EMISSION_RESIDUAL_S, Prop, TrackBounds, TrackModel};
use fdop_types::atmo::Atmosphere;
use fdop_types::geo::{Enu, V3, dot, ecef_to_geodetic, geodetic_to_ecef, haversine_m, norm, sub};
use fdop_types::{BBox, CoreBasis, Elevation, MIC_HEIGHT_M};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// One measured event in the form the search needs.
#[derive(Clone, Debug, Serialize)]
pub struct SearchEvent {
    pub id: String,
    /// Recording-clock centre of the fitted still-air curve, s (not geometric CPA in wind).
    pub t_rec: f64,
    /// Half-width of the plausible t_rec interval, s.
    pub t_tol: f64,
    /// Speed interval of the equivalent still-air curve at `c_fit`, m/s.
    pub v_gate: [f64; 2],
    /// Closest-distance interval of the equivalent still-air curve at `c_fit`, m.
    pub d_gate: [f64; 2],
    /// Tone (Hz) fitted in still air; wind converts this to a candidate's emitted tone.
    pub f0: f64,
    /// Symmetric half-width containing the generous tone profile and the search's minimum.
    pub f0_tol: f64,
    /// Trace noise scale used to normalise residuals (Hz).
    pub sigma_hz: f64,
    /// Effective number of independent trace points (from the fit).
    pub n_eff: f64,
    pub quality: f64,
    /// Model-misfit flag from the fit (wider gates, larger t_tol).
    pub misfit: bool,
    /// Sound speed the still-air fit assumed. Wind maps its speed and distance separately.
    pub c_fit: f64,
    #[serde(skip)]
    pub tr_t: Vec<f64>,
    #[serde(skip)]
    pub tr_f: Vec<f64>,
    /// Coarse subset of the trace for the quick check.
    #[serde(skip)]
    pub q_t: Vec<f64>,
    #[serde(skip)]
    pub q_f: Vec<f64>,
}

const MAX_TRACE_SAMPLES: usize = 360;

fn subsample(t: &[f64], f: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    // Keep the quick scorer's established time targets and full-trace fallback.
    subsample_impl(t, f, n, false)
}

fn subsample_full_trace(t: &[f64], f: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    subsample_impl(t, f, n, true)
}

fn subsample_impl(t: &[f64], f: &[f64], n: usize, fill_observed: bool) -> (Vec<f64>, Vec<f64>) {
    if t.len() <= n {
        return (t.to_vec(), f.to_vec());
    }
    let (t0, t1) = (t[0], t[t.len() - 1]);
    let mut selected = Vec::with_capacity(n);
    let mut k = 0usize;
    for i in 0..n {
        let target = t0 + (t1 - t0) * i as f64 / (n - 1) as f64;
        while k + 1 < t.len() && (t[k + 1] - target).abs() <= (t[k] - target).abs() {
            k += 1;
        }
        if selected.last().is_none_or(|&last: &usize| t[k] > t[last]) {
            selected.push(k);
        }
    }
    // Targets in an unobserved interval repeatedly choose the same endpoint. Do not
    // let those empty targets discard a densely observed ridge elsewhere: sparse
    // detached tails can otherwise dominate coverage and refuse the correct flight.
    // Keep every original selection, and fill only unused slots with actual samples.
    if fill_observed
        && selected.len() > 1
        && selected.len() < n
        && (t1 - t0).is_finite()
        && t.iter().all(|v| v.is_finite())
        && t.windows(2).all(|pair| pair[0] <= pair[1])
    {
        let unique: Vec<usize> = (0..t.len())
            .filter(|&i| i == 0 || t[i] > t[i - 1])
            .collect();
        // Preserve the original representative of repeated timestamps, including its
        // paired frequency. New slots never count that same timestamp a second time.
        let mut ranked: Vec<_> = selected
            .iter()
            .map(|&i| (unique.partition_point(|&j| t[j] < t[i]), i))
            .collect();
        while ranked.len() < n {
            let Some((gap, width)) = ranked
                .windows(2)
                .enumerate()
                .map(|(i, pair)| (i, pair[1].0 - pair[0].0))
                .filter(|&(_, width)| width > 1)
                .max_by_key(|&(i, width)| (width, std::cmp::Reverse(i)))
            else {
                break;
            };
            let rank = ranked[gap].0 + width / 2;
            ranked.insert(gap + 1, (rank, unique[rank]));
        }
        selected = ranked.into_iter().map(|(_, i)| i).collect();
    }
    selected.iter().map(|&i| (t[i], f[i])).unzip()
}

impl SearchEvent {
    /// Farthest source position needed by this trace within its admitted constant-velocity
    /// fit ranges, in the still-air coordinates at `c_fit`. Archive selection must retain
    /// these approach/recede positions as well as the CPA; sound travel can put an early
    /// received sample much farther along the flight than its recording-time offset suggests.
    ///
    /// This is fitted-curve support, not a complete physical envelope for arbitrary wind or
    /// curved tracks. An empty trace or invalid/unbounded fit supplies no additional radius;
    /// callers must retain their existing catalogue footprint in that case.
    pub fn catalogue_radius_m(&self) -> Option<f64> {
        let (c, v) = (self.c_fit, self.v_gate[1]);
        if !(c > 0.0
            && c.is_finite()
            && self.v_gate[0] >= 0.0
            && self.v_gate[0].is_finite()
            && v >= self.v_gate[0]
            && v < c
            && self.d_gate[0] >= 0.0
            && self.d_gate[1] >= self.d_gate[0]
            && self.d_gate.iter().all(|d| d.is_finite())
            && self.t_rec.is_finite()
            && self.t_tol >= 0.0
            && self.t_tol.is_finite())
        {
            return None;
        }
        let mut times = self.tr_t.iter().copied();
        let first = times.next()?;
        if !first.is_finite() {
            return None;
        }
        let (mut lo, mut hi) = (first, first);
        for t in times {
            if !t.is_finite() {
                return None;
            }
            lo = lo.min(t);
            hi = hi.max(t);
        }
        // Subtract the local centre first, so an absolute clock cannot erase its tolerance.
        let offsets = [
            ((lo - self.t_rec).next_down() - self.t_tol).next_down(),
            ((hi - self.t_rec).next_up() + self.t_tol).next_up(),
        ];
        let beta = v / c;
        // Avoid subtracting two nearly equal squares for a near-sonic admitted speed.
        let a = ((c - v) / c) * (1.0 + beta);
        if !(a > 0.0 && a.is_finite()) {
            return None;
        }
        let mut radius = 0.0_f64;
        for u in offsets {
            for d in self.d_gate {
                // u = tau + (hypot(d, v*tau) - d)/c. Its positive range root is
                // [hypot(beta*s, sqrt(a)*d) - beta²*s]/a, with s = c*u + d.
                // Range increases with v and is convex in (u,d), so these four corners
                // enclose the full fit box. The smaller d can give the longer approach.
                let s = c * u + d;
                let b = beta * s;
                if !s.is_finite() || !b.is_finite() {
                    return None;
                }
                let root = b.hypot(a.sqrt() * d);
                let r = if s >= 0.0 {
                    // Rationalize the receding root and normalize before division: neither
                    // a near-sonic subtraction nor squaring a large distance is necessary.
                    let numerator = b.hypot(d);
                    if numerator == 0.0 {
                        0.0
                    } else {
                        numerator / (root / numerator + beta * (b / numerator))
                    }
                } else {
                    (root - beta * b) / a
                };
                if !r.is_finite() || r < 0.0 {
                    return None;
                }
                radius = radius.max(r);
            }
        }
        let outward = (radius * (1.0 + 64.0 * f64::EPSILON)).next_up();
        outward.is_finite().then_some(outward)
    }

    /// Physical source support for the fitted constant-velocity trace in a homogeneous
    /// medium with subsonic wind and source motion relative to the air. `c_max` must be a
    /// certified upper bound on every candidate's path-averaged sound speed, not an estimate
    /// from sampled locations.
    ///
    /// For wind `w`, let `a = c² - |w|²`. Completing the moving-medium wavefront's
    /// quadratic maps a physical position `r` to the fitted range
    /// `R_fit = c_fit * sqrt((w·r)² + a*|r|²) / a` at the same received-time offset
    /// from the fitted centre. Hence `|r| <= sqrt(a)/c_fit * R_fit <= c_max/c_fit * R_fit`;
    /// no extra wind allowance is needed. This does not bound arbitrary curved tracks
    /// or propagation with ray bending or spatial gradients.
    ///
    /// Cold air may give a smaller radius. Callers expanding an existing catalogue
    /// footprint must retain it when it is larger, or when this returns `None`.
    pub fn physical_catalogue_radius_m(&self, c_max: f64) -> Option<f64> {
        if !(c_max > 0.0 && c_max.is_finite()) {
            return None;
        }
        let fitted = self.catalogue_radius_m()?;
        if c_max == self.c_fit {
            return Some(fitted);
        }
        let scale = (c_max / self.c_fit).next_up();
        let physical = (fitted * scale).next_up();
        physical.is_finite().then_some(physical)
    }

    /// Build from a quality-passing measured event. `wind_mps` retains the extra speed
    /// allowance in fitted coordinates; each candidate's propagation medium maps its motion.
    pub fn from_measured(m: &MeasuredEvent, wind_mps: f64) -> Option<Self> {
        if !m.quality.ok {
            return None;
        }
        Self::from_observed_trace(m, wind_mps)
    }

    // A refused fit's ridge can still establish that a detected sibling is the same
    // sound. This conversion alone never makes that fit eligible for the search.
    fn from_observed_trace(m: &MeasuredEvent, wind_mps: f64) -> Option<Self> {
        let fr = m.fit.as_ref()?;
        let b = fr.best;
        let g = &fr.ranges_generous;
        let t_tol = (b.t0r - g.t0r[0]).max(g.t0r[1] - b.t0r).max(1.0);
        // Short arcs can admit tones beyond the best fit's usual allowance. Keep
        // the smallest symmetric interval containing that floor and the profile,
        // so exact trace scoring cannot discard an already admitted alternative.
        let f0_tol = (0.04 * b.f0)
            .max(4.0)
            .max(b.f0 - g.f0[0])
            .max(g.f0[1] - b.f0);
        let misfit = fr.warnings.iter().any(|w| {
            w.starts_with("model misfit") || w.starts_with("approach/recede sides disagree")
        });
        let mut tt = Vec::new();
        let mut ff = Vec::new();
        let mut idx: Vec<usize> = (0..m.trace.t.len()).collect();
        idx.sort_by(|&a, &c| m.trace.t[a].total_cmp(&m.trace.t[c]));
        for i in idx {
            tt.push(m.trace.t[i]);
            ff.push(m.trace.f[i]);
        }
        let (tr_t, tr_f) = subsample_full_trace(&tt, &ff, MAX_TRACE_SAMPLES);
        let (q_t, q_f) = subsample(&tt, &ff, 40);
        // Resampling must not create independent observations or restore information
        // removed by gaps in the measured trace.
        let n_eff = fr.diagnostics.n_eff.max(1.0).min(tr_t.len() as f64);
        Some(Self {
            id: m.id.clone(),
            t_rec: b.t0r,
            t_tol,
            v_gate: [(g.v[0] - wind_mps).max(5.0), g.v[1] + wind_mps],
            d_gate: [g.d[0].max(30.0), g.d[1]],
            f0: b.f0,
            f0_tol,
            // trace noise plus a model-error floor (ADS-B position/velocity error, residual
            // atmosphere error): 0.2 % of f0
            sigma_hz: (b.rmse * b.rmse + (0.002 * b.f0).powi(2)).sqrt().max(0.12),
            n_eff,
            quality: m.quality.score,
            misfit,
            c_fit: fr.diagnostics.c,
            tr_t,
            tr_f,
            q_t,
            q_f,
        })
    }
}

#[derive(Clone, Debug)]
pub struct SearchParams {
    pub c: f64,
    /// Window (UTC unix s) that must contain the recording start.
    pub start_lo: f64,
    pub start_hi: f64,
    /// Recording duration (s).
    pub duration: f64,
    /// Observer must lie inside this box.
    pub region: BBox,
    pub along_dt_max: f64,
    pub along_step_m: f64,
    pub cross_step_m: f64,
    pub min_agl_m: f64,
    pub max_gap_s: f64,
    pub fine_step_m: f64,
    pub fine_half_m: f64,
    /// Lenient normalised-chi threshold for the quick check at a joined point.
    pub quick_chi: f64,
    /// Normalised chi (mean squared residual / sigma^2) for an event to count as explained.
    pub kappa: f64,
    /// Residual cap in units of sigma (bounded influence of stray trace points).
    pub cap_sigma: f64,
    /// Joined points that may reach the quick check, and cells the fine grid may score. The
    /// joined-point limit includes rejected seeds and can stop within an event pair. A cut
    /// leaves rivals unchecked and fails the margin gate (`SearchResult::margin_passes`), and it
    /// can hide the best place: a flight pair's first cell can lie beyond where its third flight
    /// confirms. So these sit above the largest searches estimated from real runs, about 11 M
    /// points and 1 M cells.
    pub max_quick: usize,
    pub max_fine: usize,
    pub refine_step_m: f64,
    pub refine_half_m: f64,
    /// Use only tonal (non-jet) aircraft; unknown types are kept.
    pub tonal_only: bool,
    /// At most this many events drive the pair join (the rest can still confirm).
    pub max_events: usize,
    /// Hypothesis budgets (20 bytes each): an event over `max_hyp_per_event` is confirmer-only.
    /// [`hyp_budget`] sizes them to the machine.
    pub max_hyp_per_event: usize,
    pub max_hyp_total: usize,
    /// Candidates that get the full confirmer search (every event x every flight).
    pub max_confirm: usize,
}

const DEFAULT_CAP_SIGMA: f64 = 5.0;

impl SearchParams {
    pub fn new(start_lo: f64, start_hi: f64, duration: f64, region: BBox) -> Self {
        Self {
            c: fdop_types::C_SOUND,
            start_lo,
            start_hi,
            duration,
            region,
            along_dt_max: 2.0,
            along_step_m: 300.0,
            cross_step_m: 350.0,
            min_agl_m: 40.0,
            max_gap_s: 90.0,
            fine_step_m: 100.0,
            fine_half_m: 500.0,
            quick_chi: 60.0,
            kappa: 12.0,
            cap_sigma: DEFAULT_CAP_SIGMA,
            max_quick: 20_000_000,
            max_fine: 2_000_000,
            refine_step_m: 25.0,
            refine_half_m: 700.0,
            tonal_only: true,
            max_events: 12,
            max_hyp_per_event: 30_000_000,
            max_hyp_total: 200_000_000,
            max_confirm: 2_000_000,
        }
    }
}

/// Most hypotheses a run stores: a tenth of a 32 GiB machine's RAM, at 20 bytes each. More does
/// not search better. The pair join and the fine stage have fixed budgets (`max_quick`,
/// `max_fine`), so more hypotheses overflow them, and a comparison cut fails the margin gate. The
/// three-day reference search sends 7.5 M cells to a 2 M fine stage on 256 GiB, and scores 0.1 M
/// on 32 GiB, where it grades high. So every machine from 32 GiB up runs the same search.
pub const MAX_HYP_TOTAL: u64 = (32 << 30) / 10 / 20;

/// Hypothesis budgets (per event, total) from physical memory: a tenth of RAM for stored
/// clouds (20 bytes each), at most [`MAX_HYP_TOTAL`], which unknown memory also uses.
pub fn hyp_budget(mem_bytes: Option<u64>) -> (usize, usize) {
    let total =
        mem_bytes.map_or(MAX_HYP_TOTAL, |m| ((m / 10) / 20).clamp(1, MAX_HYP_TOTAL)) as usize;
    ((total / 3).max(1), total)
}

/// Physical memory in bytes (Linux: MemTotal or a smaller cgroup limit; macOS: hw.memsize).
pub fn physical_memory() -> Option<u64> {
    if let Ok(s) = std::fs::read_to_string("/proc/meminfo") {
        let kb: Option<u64> = s
            .lines()
            .find(|l| l.starts_with("MemTotal:"))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok());
        let cg: Option<u64> = std::fs::read_to_string("/sys/fs/cgroup/memory.max")
            .ok()
            .and_then(|v| v.trim().parse().ok());
        return match (kb.map(|k| k * 1024), cg) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
    let o = std::process::Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}

/// One hypothesis, 20 bytes: times are f32 seconds after the search window start (8 ms
/// resolution over a day), positions f32 metres in the region frame.
#[derive(Clone, Copy, Debug)]
struct Hyp {
    trk: u32,
    t_e: f32,
    e: f32,
    n: f32,
    t_s: f32,
}

/// Region frame for hashing: north = (lat - lat_c) * m_lat(lat_c), east = (lon - lon_c) *
/// m_lon(lat) at the point's own latitude, so local distances are true to <0.1 % anywhere in a
/// CONUS-sized box (only distances between nearby points are ever compared).
struct Frame {
    lat_c: f64,
    lon_c: f64,
    m_lat: f64,
}

impl Frame {
    fn new(b: &BBox) -> Self {
        let (la, lo) = b.center();
        Self {
            lat_c: la,
            lon_c: lo,
            m_lat: fdop_types::geo::m_per_deg(la).0,
        }
    }
    #[inline]
    fn en(&self, lat: f64, lon: f64) -> (f64, f64) {
        (
            (lon - self.lon_c) * fdop_types::geo::m_per_deg(lat).1,
            (lat - self.lat_c) * self.m_lat,
        )
    }
    #[inline]
    fn latlon(&self, e: f64, n: f64) -> (f64, f64) {
        let lat = self.lat_c + n / self.m_lat;
        (lat, self.lon_c + e / fdop_types::geo::m_per_deg(lat).1)
    }
}

/// Observer on the terrain (+ mic height).
struct Obs {
    x: V3,
    lat: f64,
    lon: f64,
    /// Ground elevation (MSL, m).
    z: f64,
    enu: Enu,
}

fn observer(lat: f64, lon: f64, dem: &dyn Elevation) -> Obs {
    let z = dem.elev_m(lat, lon);
    Obs {
        x: geodetic_to_ecef(lat, lon, z + MIC_HEIGHT_M),
        lat,
        lon,
        z,
        enu: Enu::new(lat, lon, z + MIC_HEIGHT_M),
    }
}

/// Propagation medium between observer `o` and track `tr` around emission time `t_e`.
fn prop_for(atmo: &dyn Atmosphere, o: &Obs, tr: &TrackModel, t_e: f64) -> Prop {
    let (_, _, h) = ecef_to_geodetic(tr.pos_at(t_e));
    Prop::from_medium(
        &atmo.medium(o.lat, o.lon, t_e, o.z + MIC_HEIGHT_M, h),
        &o.enu,
    )
}

fn matching_still_air(ev: &SearchEvent, p: &SearchParams, atmo: &dyn Atmosphere) -> bool {
    p.c.is_finite()
        && p.c > 0.0
        && ev.c_fit == p.c
        && atmo.uniform_medium() == Some(fdop_types::atmo::Medium::still(p.c))
}

/// An event's hypothesis cloud: stored when within the budget, always counted exactly, and a
/// deterministic ~1/1024 sample for the chance-match calibration.
struct HypSet {
    stored: Option<Vec<Hyp>>,
    count: usize,
    sample: Vec<Hyp>,
}

/// Account for generated hypotheses in small batches, before a whole track is materialised.
/// Once the event exceeds its cap it is confirmer-only, but its exact count and deterministic
/// chance sample are still needed. At most one unaccounted batch per worker is retained.
struct HypBuilder {
    stored: Vec<Hyp>,
    sample: Vec<Hyp>,
    count: usize,
    retaining: bool,
}

impl HypBuilder {
    const BATCH: usize = 1024;

    fn new(cap: usize) -> Self {
        Self {
            stored: Vec::new(),
            sample: Vec::new(),
            count: 0,
            retaining: cap > 0,
        }
    }

    fn account(&mut self, n: usize, cap: usize, total: &AtomicUsize) {
        let before = total.fetch_add(n, Ordering::Relaxed);
        if before.saturating_add(n) > cap {
            self.stored = Vec::new();
            self.retaining = false;
        }
    }

    fn push(&mut self, h: Hyp, track: usize, cap: usize, total: &AtomicUsize) {
        if mix(track as u64, self.count as u64).is_multiple_of(1024) {
            self.sample.push(h);
        }
        self.count += 1;
        if self.retaining {
            self.stored.push(h);
        }
        if self.count.is_multiple_of(Self::BATCH) {
            self.account(Self::BATCH, cap, total);
        }
    }

    fn finish(mut self, cap: usize, total: &AtomicUsize) -> (Vec<Hyp>, usize, Vec<Hyp>) {
        self.account(self.count % Self::BATCH, cap, total);
        (self.stored, self.count, self.sample)
    }
}

#[inline]
fn mix(a: u64, b: u64) -> u64 {
    let mut x = a.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ b.wrapping_add(0x632b_e59b_d9b4_e019);
    x ^= x >> 31;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^ (x >> 29)
}

/// Find an interior cross-track offset when the regular grid misses the distance gate.
/// Each probe uses the terrain-dependent slant distance; a discontinuity that jumps over
/// the gate must not fabricate a valid sample. Twenty-four bisections resolve millimetres
/// over the detector's distance envelope while bounding work on discontinuous terrain.
fn interior_cross_track_offset(d_lo: f64, d_hi: f64, distance: impl Fn(f64) -> f64) -> Option<f64> {
    if !d_lo.is_finite() || !d_hi.is_finite() || d_lo < 0.0 || d_hi <= d_lo {
        return None;
    }
    let target = 0.5 * (d_lo + d_hi);
    let d0 = distance(0.0);
    if !d0.is_finite() || d0 >= target {
        return None;
    }
    let d1 = distance(d_hi);
    if !d1.is_finite() || d1 <= target {
        return None;
    }
    let (mut lo, mut hi) = (0.0, d_hi);
    for _ in 0..24 {
        let b = 0.5 * (lo + hi);
        let d = distance(b);
        if !d.is_finite() {
            return None;
        }
        if d >= d_lo && d <= d_hi {
            return Some(b);
        }
        if d < target {
            lo = b;
        } else {
            hi = b;
        }
    }
    None
}

/// Clip the approximate cross-track ray to the requested box before asking whether a point
/// passes its distance gate. A terrain correction may need an in-box point even when every
/// distance computed on the uncorrected CPA line lies outside that gate.
fn region_cross_track_interval(
    max_offset: f64,
    region: &BBox,
    origin: (f64, f64),
    direction: (f64, f64),
) -> Option<(f64, f64)> {
    if !max_offset.is_finite() || max_offset < 0.0 {
        return None;
    }
    let (mut lo, mut hi) = (0.0f64, max_offset);
    for (start, slope, min, max) in [
        (origin.0, direction.0, region.south, region.north),
        (origin.1, direction.1, region.west, region.east),
    ] {
        if ![start, slope, min, max].into_iter().all(f64::is_finite) || min > max {
            return None;
        }
        if slope == 0.0 {
            if start < min || start > max {
                return None;
            }
        } else {
            let (a, b) = ((min - start) / slope, (max - start) / slope);
            lo = lo.max(a.min(b));
            hi = hi.min(a.max(b));
        }
        if lo > hi {
            return None;
        }
    }
    Some((lo, hi))
}

/// A narrow region can lie entirely between regular cross-track samples. Clip the affine
/// latitude/longitude ray before probing its interior, so an otherwise valid offset outside
/// the box does not hide the permitted strip. Terrain still supplies every slant distance;
/// bisection accepts an actual in-gate point, never an interpolated height across a cliff.
fn region_cross_track_offset(
    d_lo: f64,
    d_hi: f64,
    region: &BBox,
    origin: (f64, f64),
    direction: (f64, f64),
    distance: impl Fn(f64) -> f64,
) -> Option<f64> {
    if !d_lo.is_finite() || !d_hi.is_finite() || d_lo < 0.0 || d_hi <= d_lo {
        return None;
    }
    let (lo, hi) = region_cross_track_interval(d_hi, region, origin, direction)?;
    interval_cross_track_offset(lo, hi, d_lo, d_hi, distance)
}

/// Find an actual gate-passing point in a physical cross-track interval. The quantity
/// being bracketed can depend on the atmosphere at each observer, not just its distance.
fn interval_cross_track_offset(
    lo: f64,
    hi: f64,
    d_lo: f64,
    d_hi: f64,
    distance: impl Fn(f64) -> f64,
) -> Option<f64> {
    if ![lo, hi, d_lo, d_hi].into_iter().all(f64::is_finite) || lo > hi || d_lo >= d_hi {
        return None;
    }
    let middle = 0.5 * (lo + hi);
    let dm = distance(middle);
    if !dm.is_finite() {
        return None;
    }
    if (d_lo..=d_hi).contains(&dm) {
        return Some(middle);
    }
    let mut endpoint = None;
    for edge in [lo, hi] {
        let de = distance(edge);
        if !de.is_finite() {
            continue;
        }
        // Preserve the existing interior probes first: an endpoint can pass distance
        // yet fail the caller's terrain-clearance or clock check.
        if endpoint.is_none() && (d_lo..=d_hi).contains(&de) {
            endpoint = Some(edge);
        }
        let lower = dm.min(de).max(d_lo);
        let upper = dm.max(de).min(d_hi);
        if lower > upper {
            continue;
        }
        let target = 0.5 * (lower + upper);
        let (mut a, mut b) = (middle, edge);
        for _ in 0..24 {
            let offset = 0.5 * (a + b);
            let d = distance(offset);
            if !d.is_finite() {
                break;
            }
            if (d_lo..=d_hi).contains(&d) {
                return Some(offset);
            }
            if (d < target) == (dm < target) {
                a = offset;
            } else {
                b = offset;
            }
        }
    }
    endpoint
}

/// Signed along-track extent of a geographic box relative to one sampled CPA line.
/// `tangent` converts latitude/longitude offsets to metres along the local flight heading.
fn region_along_projection(region: &BBox, origin: (f64, f64), tangent: (f64, f64)) -> (f64, f64) {
    let centre = region.center();
    let offset = (centre.0 - origin.0) * tangent.0 + (centre.1 - origin.1) * tangent.1;
    let half = 0.5
        * ((region.north - region.south) * tangent.0.abs()
            + (region.east - region.west) * tangent.1.abs());
    (offset, half)
}

/// Adjacent coarse CPA lines can skip an entire narrow region. Find an actual intervening
/// line through its centre, without changing the regular along-track sampling phase. Every
/// probe re-evaluates the flight and terrain; the caller still applies all hypothesis gates.
fn skipped_region_time(
    left: (f64, (f64, f64)),
    right: (f64, (f64, f64)),
    project: impl Fn(f64) -> Option<(f64, f64)>,
) -> Option<f64> {
    let (mut lo, (a, ah)) = left;
    let (mut hi, (b, bh)) = right;
    if lo >= hi || !((a > ah && b < -bh) || (a < -ah && b > bh)) {
        return None;
    }
    let mut best: Option<(f64, f64)> = None;
    for _ in 0..24 {
        let t = lo + 0.5 * (hi - lo);
        if t <= lo || t >= hi {
            break;
        }
        let (offset, half) = project(t)?;
        if !offset.is_finite() || !half.is_finite() || half < 0.0 {
            return None;
        }
        if offset.abs() <= half && best.is_none_or(|(_, old)| offset.abs() < old) {
            best = Some((t, offset.abs()));
        }
        if offset == 0.0 {
            break;
        }
        if (offset > 0.0) == (a > 0.0) {
            lo = t;
        } else {
            hi = t;
        }
    }
    best.map(|(t, _)| t)
}

#[allow(clippy::too_many_arguments)]
fn hypotheses(
    ev: &SearchEvent,
    tracks: &[TrackModel],
    p: &SearchParams,
    frame: &Frame,
    dem: &dyn Elevation,
    atmo: &dyn Atmosphere,
    t_base: f64,
    cap: usize,
) -> HypSet {
    let count = AtomicUsize::new(0);
    let uniform_calm = atmo.uniform_medium().filter(|medium| {
        medium.c.is_finite() && medium.c > 0.0 && medium.wind_e == 0.0 && medium.wind_n == 0.0
    });
    let medium_bounds = atmo.medium_bounds().filter(|bounds| {
        bounds.c[0].is_finite()
            && bounds.c[0] > 0.0
            && bounds.c[1].is_finite()
            && bounds.c[1] >= bounds.c[0]
            && bounds.wind_max.is_finite()
            && bounds.wind_max >= 0.0
    });
    // For every valid moving medium, physical/fitted range is at most c/c_fit.
    // Only a provider's certified bound may crop the unknown observer's weather.
    // Without one, the requested region supplies the finite cross-track interval.
    let distance_limit = uniform_calm
        .map(|medium| ev.d_gate[1] * (medium.c / ev.c_fit))
        .or_else(|| {
            medium_bounds
                .map(|bounds| (ev.d_gate[1] * (bounds.c[1] / ev.c_fit).next_up()).next_up())
        })
        .filter(|limit| limit.is_finite() && *limit >= 0.0);
    let speed_limits = medium_bounds.and_then(|bounds| {
        let lo = (ev.v_gate[0]
            * ((bounds.c[0] - bounds.wind_max).next_down().max(0.0) / ev.c_fit)
                .next_down()
                .max(0.0))
        .next_down()
        .max(0.0);
        let hi = (ev.v_gate[1] * ((bounds.c[1] + bounds.wind_max).next_up() / ev.c_fit).next_up())
            .next_up();
        (lo.is_finite() && hi.is_finite() && lo >= 0.0 && hi >= lo).then_some((lo, hi))
    });
    let scales_for = |medium: &fdop_types::atmo::Medium, local: &Enu, velocity: V3| {
        if medium.wind_e == 0.0 && medium.wind_n == 0.0 {
            let scale = medium.c / ev.c_fit;
            (scale.is_finite() && scale > 0.0).then_some((scale, [scale; 2]))
        } else {
            Prop::from_medium(medium, local).fit_gate_scales(velocity, ev.c_fit)
        }
    };
    // Retain the established padding and calm-air arithmetic. A bound hit only
    // permits sampling: each observer's own medium still has to pass its gates.
    let reach = p.region.padded_km(1.1 * ev.d_gate[1] / 1000.0 + 0.5);
    let in_reach = |lat, lon| {
        distance_limit.is_none_or(|d_hi| {
            reach.contains(lat, lon)
                || (d_hi > ev.d_gate[1]
                    && p.region
                        .padded_km(1.1 * d_hi / 1000.0 + 0.5)
                        .contains(lat, lon))
        })
    };
    let t_lo_all = p.start_lo + ev.t_rec - ev.t_tol - 1.1 * ev.d_gate[1] / p.c - 5.0;
    // Preserve the established calm path only at the same sound speed used by the fit.
    // A nominal speed or one sampled weather column cannot bound a moving medium, nor
    // the actual ECEF range of a terrain-dependent coarse point. Unknown means scan.
    let ordinary_still_air = matching_still_air(ev, p, atmo);
    let parts = tracks
        .par_iter()
        .enumerate()
        .filter(|(_, tr)| !p.tonal_only || tr.engine.tonal())
        .map(|(ti, tr)| {
            let mut out = HypBuilder::new(cap);
            let te_lo = t_lo_all.max(tr.t0());
            let te_hi = (p.start_hi + ev.t_rec + ev.t_tol + 5.0).min(tr.t1());
            let project = |t| {
                let (pos, vel) = tr.pv(t);
                let (la, lo, h) = ecef_to_geodetic(pos);
                let local = Enu::new(la, lo, 0.0);
                let ve = local.vec_from_ecef(vel);
                let vh = ve[0].hypot(ve[1]);
                if vh <= 12.0 || !in_reach(la, lo) || tr.gap_at(t) > p.max_gap_s {
                    return None;
                }
                let z0 = dem.elev_m(la, lo);
                let (mlat, mlon) = fdop_types::geo::m_per_deg(la);
                let (ux, uy) = (ve[0] / vh, ve[1] / vh);
                let a0 = (h - z0 - MIC_HEIGHT_M) * ve[2] / vh;
                Some(region_along_projection(
                    &p.region,
                    (la + a0 * uy / mlat, lo + a0 * ux / mlon),
                    (uy * mlat, ux * mlon),
                ))
            };
            let needs_terrain_retry = std::cell::Cell::new(false);
            let sample = |t, retry: bool, out: &mut HypBuilder| {
                let (pos, vel) = tr.pv(t);
                let (la, lo, h) = ecef_to_geodetic(pos);
                let local = Enu::new(la, lo, 0.0);
                let ve = local.vec_from_ecef(vel);
                let vh = ve[0].hypot(ve[1]);
                let dt = (p.along_step_m / vh.max(1.0)).clamp(0.2, p.along_dt_max);
                if !in_reach(la, lo) {
                    // A close fast pass can enter and leave this entire box in ten seconds.
                    // Keep the usual along-track sampling outside too, so entry is not skipped.
                    return (dt, None);
                }
                let mut projection = None;
                let speed = norm(vel);
                let z0 = dem.elev_m(la, lo);
                // This column still supplies the established interior proposals. It can
                // propose a point but cannot reject an observer under different weather.
                let med =
                    uniform_calm.unwrap_or_else(|| atmo.medium(la, lo, t, z0 + MIC_HEIGHT_M, h));
                let proposal_gate = scales_for(&med, &local, vel).map(|(_, distance_scale)| {
                    (
                        ev.d_gate[0] * distance_scale[0],
                        ev.d_gate[1] * distance_scale[1],
                    )
                });
                if speed_limits.is_none_or(|(lo, hi)| speed >= lo && speed <= hi)
                    && vh > 12.0
                    && tr.gap_at(t) <= p.max_gap_s
                {
                    let (ux, uy) = (ve[0] / vh, ve[1] / vh);
                    let (nx, ny) = (-uy, ux);
                    let (mlat, mlon) = fdop_types::geo::m_per_deg(la);
                    let a0 = (h - z0 - MIC_HEIGHT_M) * ve[2] / vh;
                    let cross_point = |side: f64, b: f64| {
                        let (oe, on) = (a0 * ux + side * b * nx, a0 * uy + side * b * ny);
                        let (ola, olo) = (la + on / mlat, lo + oe / mlon);
                        let z = dem.elev_m(ola, olo);
                        let hh = h - z - MIC_HEIGHT_M;
                        let a = hh * ve[2] / vh;
                        let d = (a * a + b * b + hh * hh).sqrt();
                        (ola, olo, hh, d)
                    };
                    let path_scales = |(ola, olo, hh, _): (f64, f64, f64, f64)| {
                        let path =
                            uniform_calm.unwrap_or_else(|| atmo.medium(ola, olo, t, h - hh, h));
                        let scales = if path.wind_e == 0.0 && path.wind_n == 0.0 {
                            scales_for(&path, &local, vel)
                        } else {
                            // A constant ENU wind still rotates in ECEF with the observer.
                            scales_for(&path, &Enu::new(ola, olo, h - hh), vel)
                        }?;
                        Some((path, scales))
                    };
                    let to_hyp = |(ola, olo, hh, d): (f64, f64, f64, f64)| {
                        if !p.region.contains(ola, olo) {
                            return None;
                        }
                        let (path, (speed_scale, distance_scale)) = path_scales((ola, olo, hh, d))?;
                        let in_clock =
                            |ts: f64| ts >= p.start_lo - ev.t_tol && ts <= p.start_hi + ev.t_tol;
                        let exact_terrain_cpa = || {
                            // The coarse CPA line uses terrain beneath the aircraft. On a
                            // hillside, a climb or descent reaches this observer's actual
                            // CPA at another time AND height. Either its approximate distance
                            // or its clock can therefore fail before the real pass is tried.
                            // Already accepted points never take this bounded retry.
                            let o = observer(ola, olo, dem);
                            if !o.z.is_finite() || o.z == z0 || ve[2] == 0.0 {
                                return None;
                            }
                            let cpa = tr.cpa_nearest_time(o.x, t, 150.0)?;
                            let prop = prop_for(atmo, &o, tr, cpa.t_e);
                            let (_, _, cpa_h) = ecef_to_geodetic(tr.pos_at(cpa.t_e));
                            let agl = cpa_h - o.z - MIC_HEIGHT_M;
                            if !agl.is_finite()
                                || agl < p.min_agl_m
                                || tr.gap_at(cpa.t_e) > p.max_gap_s
                                || !gates_ok(ev, &cpa, &prop, 0.0)
                            {
                                return None;
                            }
                            let ts = cpa.t_r_fit_p(&prop) - ev.t_rec;
                            in_clock(ts).then_some((cpa.t_e, ts))
                        };
                        let ordinary_geometry = hh >= p.min_agl_m
                            && speed >= ev.v_gate[0] * speed_scale
                            && speed <= ev.v_gate[1] * speed_scale
                            && d >= ev.d_gate[0] * distance_scale[0]
                            && d <= ev.d_gate[1] * distance_scale[1];
                        let (t_e, t_s) = if ordinary_geometry {
                            let observer_z = h - hh;
                            let centre_offset = if path.wind_e == 0.0
                                && path.wind_n == 0.0
                                && (ve[2] == 0.0 || hh == h - z0 - MIC_HEIGHT_M)
                            {
                                // Preserve the existing path-average delay when terrain leaves
                                // the coarse CPA line unchanged.
                                d / path.c
                            } else {
                                // Terrain can shift this sample off CPA even in calm air. Use the
                                // actual source/observer vector to recover its fitted centre,
                                // including the existing oblique-wind correction.
                                let obs = Enu::new(ola, olo, observer_z);
                                let prop = Prop::from_medium(&path, &obs);
                                let rv = sub(pos, obs.to_ecef([0.0; 3]));
                                prop.fit_center_offset(rv, vel)
                            };
                            let ts = t + centre_offset - ev.t_rec;
                            if in_clock(ts) {
                                (t, ts)
                            } else {
                                exact_terrain_cpa()?
                            }
                        } else {
                            if !retry {
                                let z = dem.elev_m(ola, olo);
                                if z.is_finite() && z != z0 && ve[2] != 0.0 {
                                    needs_terrain_retry.set(true);
                                }
                                return None;
                            }
                            exact_terrain_cpa()?
                        };
                        let (e, n) = frame.en(ola, olo);
                        Some((
                            Hyp {
                                trk: ti as u32,
                                t_e: (t_e - t_base) as f32,
                                e: e as f32,
                                n: n as f32,
                                t_s: (t_s - t_base) as f32,
                            },
                            !ordinary_geometry,
                        ))
                    };
                    let center = cross_point(1.0, 0.0);
                    projection = Some(region_along_projection(
                        &p.region,
                        (center.0, center.1),
                        (uy * mlat, ux * mlon),
                    ));
                    let center_ok = to_hyp(center).is_some();
                    let mut retain = |hyp: Hyp, recovered: bool| {
                        if !retry || recovered {
                            out.push(hyp, ti, cap, &count);
                        }
                    };
                    for side in [1.0f64, -1.0] {
                        let direction = (side * ny / mlat, side * nx / mlon);
                        let interval = region_cross_track_interval(
                            distance_limit.unwrap_or(f64::MAX),
                            &p.region,
                            (center.0, center.1),
                            direction,
                        );
                        // The central grid point is shared by both sides.
                        let mut has_hypothesis = center_ok;
                        let mut b = if side > 0.0 { 0.0 } else { p.cross_step_m };
                        let last = if uniform_calm.is_some() {
                            // Keep the existing sampling phase and arithmetic for calm,
                            // certified-constant providers, including their boundary probes.
                            distance_limit.unwrap_or(0.0)
                        } else if let Some((lo, hi)) = interval {
                            b = b.max((lo / p.cross_step_m).ceil() * p.cross_step_m);
                            hi
                        } else {
                            continue;
                        };
                        while b <= last {
                            let point = if b == 0.0 {
                                center
                            } else {
                                cross_point(side, b)
                            };
                            // Rising terrain can bring a later point back inside the distance
                            // gate. Only the horizontal reach bounds this cross-track ray.
                            if let Some((hyp, recovered)) = to_hyp(point) {
                                has_hypothesis = true;
                                retain(hyp, recovered);
                            }
                            b += p.cross_step_m;
                        }
                        // A close pass can have its whole allowed annulus between grid lines.
                        // Only an accepted hypothesis replaces the interior sample: a point
                        // outside the region or clock window cannot cover this side.
                        if !has_hypothesis {
                            let fallback = proposal_gate
                                .and_then(|(d_lo, d_hi)| {
                                    interior_cross_track_offset(d_lo, d_hi, |b| {
                                        if b == 0.0 {
                                            center.3
                                        } else {
                                            cross_point(side, b).3
                                        }
                                    })
                                })
                                .and_then(|b| to_hyp(cross_point(side, b)))
                                .or_else(|| {
                                    let (d_lo, d_hi) = proposal_gate?;
                                    region_cross_track_offset(
                                        d_lo,
                                        d_hi,
                                        &p.region,
                                        (center.0, center.1),
                                        direction,
                                        |b| cross_point(side, b).3,
                                    )
                                    .and_then(|b| to_hyp(cross_point(side, b)))
                                })
                                .or_else(|| {
                                    if uniform_calm.is_some() {
                                        return None;
                                    }
                                    let (lo, hi) = interval?;
                                    // Express each observer's own range interval as [0, 1].
                                    // Every bisection probe queries actual weather and must
                                    // pass the actual gates; no interpolated weather is trusted.
                                    interval_cross_track_offset(lo, hi, 0.0, 1.0, |b| {
                                        let point = cross_point(side, b);
                                        let Some((_, (_, scale))) = path_scales(point) else {
                                            return f64::NAN;
                                        };
                                        let (low, high) =
                                            (ev.d_gate[0] * scale[0], ev.d_gate[1] * scale[1]);
                                        if high > low {
                                            (point.3 - low) / (high - low)
                                        } else {
                                            f64::NAN
                                        }
                                    })
                                    .and_then(|b| to_hyp(cross_point(side, b)))
                                })
                                .or_else(|| {
                                    // A terrain-dependent distance rejection must not hide every
                                    // point in a narrow box before its exact CPA can be checked.
                                    let (lo, hi) = interval?;
                                    let point = cross_point(side, 0.5 * (lo + hi));
                                    if retry {
                                        to_hyp(point)
                                    } else {
                                        // Preserve the ordinary cloud before checking this
                                        // rejected point's actual terrain-dependent CPA.
                                        let z = dem.elev_m(point.0, point.1);
                                        if z.is_finite() && z != z0 && ve[2] != 0.0 {
                                            needs_terrain_retry.set(true);
                                        }
                                        None
                                    }
                                });
                            if let Some((hyp, recovered)) = fallback {
                                retain(hyp, recovered);
                            }
                        }
                    }
                }
                if projection.is_none() && vh > 12.0 && tr.gap_at(t) <= p.max_gap_s {
                    // A speed gate constrains the actual CPA, not the neighbouring
                    // coarse samples used to bracket a narrow region. Keep their
                    // geometric planes even when their speeds fail; the intervening
                    // sample still has to pass every original hypothesis gate.
                    let (ux, uy) = (ve[0] / vh, ve[1] / vh);
                    let (mlat, mlon) = fdop_types::geo::m_per_deg(la);
                    let a0 = (h - z0 - MIC_HEIGHT_M) * ve[2] / vh;
                    projection = Some(region_along_projection(
                        &p.region,
                        (la + a0 * uy / mlat, lo + a0 * ux / mlon),
                        (uy * mlat, ux * mlon),
                    ));
                }
                (dt, projection)
            };
            let sample_at = |t, out: &mut HypBuilder| {
                needs_terrain_retry.set(false);
                let sampled = sample(t, false, out);
                // A newly accepted regular point must not suppress an older successful
                // interior fallback. Keep this sample's ordinary points first, then recover
                // its rejected geometry. Even nearby ordinary points can carry a different
                // clock; only exact physical gates can reject the recovery. No deferred-point
                // buffer is needed, and both kinds of points share the same counted budget.
                if needs_terrain_retry.get() {
                    sample(t, true, out);
                }
                sampled
            };
            let scan = |lo, hi, exclusive_start, exclusive_end, out: &mut HypBuilder| {
                let mut t = lo;
                let mut previous = None;
                let mut last = None;
                while t <= hi && !(exclusive_end && t == hi) {
                    let (dt, projection) = if exclusive_start && t == lo {
                        // The previous span owns this shared sample. Keep its projection
                        // to find a narrow region crossed before the suffix's first step.
                        let (pos, vel) = tr.pv(t);
                        let (la, ln, _) = ecef_to_geodetic(pos);
                        let ve = Enu::new(la, ln, 0.0).vec_from_ecef(vel);
                        let dt = (p.along_step_m / ve[0].hypot(ve[1]).max(1.0))
                            .clamp(0.2, p.along_dt_max);
                        (dt, project(t))
                    } else {
                        sample_at(t, out)
                    };
                    last = Some(t);
                    if let (Some(left), Some(right)) = (previous, projection)
                        && let Some(extra) = skipped_region_time(left, (t, right), project)
                    {
                        sample_at(extra, out);
                    }
                    previous = projection.map(|span| (t, span));
                    let next = t + dt;
                    // The final partial interval has no regular sample at its far endpoint.
                    // Probe that endpoint only to recover a region crossed before the clock ends.
                    if (next > hi || (exclusive_end && next == hi))
                        && t < hi
                        && let (Some(left), Some(right)) = (previous, project(hi))
                        && let Some(extra) = skipped_region_time(left, (hi, right), project)
                    {
                        sample_at(extra, out);
                    }
                    t = next;
                }
                last
            };
            // Keep the established sampling phase and ordinary points first. Wind can move
            // the fitted centre to either side of the geometric emission time, so both omitted
            // spans need inspection. Unknown media provide no certified time bound. Extra work
            // grows with the retained track span; every recovered point uses the same budget.
            let mut last = scan(te_lo, te_hi, false, false, &mut out);
            if !ordinary_still_air {
                if tr.t0() < te_lo {
                    let prefix = scan(tr.t0(), te_lo.min(te_hi), false, te_lo <= te_hi, &mut out);
                    last = last.or(prefix);
                }
                if te_hi < tr.t1() {
                    let _ = scan(
                        te_hi.max(tr.t0()),
                        tr.t1(),
                        last == Some(te_hi),
                        false,
                        &mut out,
                    );
                }
            }
            out.finish(cap, &count)
        })
        .collect::<Vec<(Vec<Hyp>, usize, Vec<Hyp>)>>();
    let total: usize = parts.iter().map(|x| x.1).sum();
    let mut sample: Vec<Hyp> = parts.iter().flat_map(|x| x.2.iter().copied()).collect();
    let stored = (total <= cap).then(|| parts.into_iter().flat_map(|x| x.0).collect::<Vec<Hyp>>());
    if let Some(st) = &stored
        && sample.len() < 300
        && !st.is_empty()
    {
        // small cloud: sample it directly
        let step = (st.len() / 300).max(1);
        sample = st.iter().step_by(step).copied().collect();
    }
    if sample.len() > 400 {
        let step = sample.len() as f64 / 400.0;
        sample = (0..400)
            .map(|k| sample[(k as f64 * step) as usize])
            .collect();
    }
    HypSet {
        stored,
        count: total,
        sample,
    }
}

/// (event i, event j, track i, track j): one flight pair.
type PairKey = (usize, usize, u32, u32);
/// A flight pair in one 1 km spatial cell and one recording-clock cell.
type CellKey = (usize, usize, u32, u32, i32, i32, i64);
/// Clock resolution already retained by the pair join; later merging must not erase it.
const CLOCK_CELL_S: f64 = 20.0;
/// Minimum emission-CPA separation between events assigned to the same flight.
const SAME_FLIGHT_MIN_DT_S: f64 = 30.0;

fn clock_cell(t_s: f64) -> Option<i64> {
    let cell = (t_s / CLOCK_CELL_S).floor();
    (cell.is_finite() && cell >= i64::MIN as f64 && cell < i64::MAX as f64).then_some(cell as i64)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Joined {
    ei: usize,
    ej: usize,
    ti: u32,
    tj: u32,
    te_i: f64,
    te_j: f64,
    e: f64,
    n: f64,
    t_s: f64,
}

/// One flight pair's 600 m / 20 s join cell; each event pair is visited separately.
type JoinCell = (u32, u32, i32, i32, i64);
type FlightAssignment = ((usize, u32), (usize, u32));
type FineJoinCell = (FlightAssignment, i32, i32, i64);

fn flight_assignment(a: (usize, u32), b: (usize, u32)) -> FlightAssignment {
    if a.0 <= b.0 { (a, b) } else { (b, a) }
}

fn join_bucket(h: &Hyp, r: f64, tt: f64) -> (i32, i32, i64) {
    (
        (h.e as f64 / r).floor() as i32,
        (h.n as f64 / r).floor() as i32,
        (h.t_s as f64 / tt).floor() as i64,
    )
}

fn joined_cell(j: &Joined) -> Option<JoinCell> {
    Some((
        j.ti,
        j.tj,
        (j.e / 600.0).floor() as i32,
        (j.n / 600.0).floor() as i32,
        clock_cell(j.t_s)?,
    ))
}

/// Preserve the original joined seed, not the fine optimum, which can leave its
/// source cell. Canonical event order keeps smaller-cloud-first joins equivalent.
fn fine_join_cell(j: &Joined) -> Option<FineJoinCell> {
    let (_, _, east, north, clock) = joined_cell(j)?;
    Some((
        flight_assignment((j.ei, j.ti), (j.ej, j.tj)),
        east,
        north,
        clock,
    ))
}

#[allow(clippy::too_many_arguments)]
fn joined_pair(
    a: &Hyp,
    b: &Hyp,
    ei: usize,
    ej: usize,
    r2: f64,
    tt: f64,
    same_flight_min_dt: f64,
    t_base: f64,
) -> Option<Joined> {
    let (de, dn) = ((a.e - b.e) as f64, (a.n - b.n) as f64);
    if de * de + dn * dn > r2
        || ((a.t_s - b.t_s) as f64).abs() > tt
        || (a.trk == b.trk && ((a.t_e - b.t_e) as f64).abs() < same_flight_min_dt)
    {
        return None;
    }
    Some(Joined {
        ei,
        ej,
        ti: a.trk,
        tj: b.trk,
        te_i: a.t_e as f64 + t_base,
        te_j: b.t_e as f64 + t_base,
        e: 0.5 * (a.e + b.e) as f64,
        n: 0.5 * (a.n + b.n) as f64,
        t_s: 0.5 * (a.t_s + b.t_s) as f64 + t_base,
    })
}

// Bound duplicate-bearing scratch without capping the distinct seeds that reach scoring.
// Indexed chunks keep the original input/bucket order, including the first representative.
const JOIN_BATCH_HYPOTHESES: usize = 4096;
const JOIN_CHUNK_HYPOTHESES: usize = 64;
// Score complete representatives promptly; one dense event pair must not retain all
// of its rejected seeds until the join ends. This is a buffer size, not a search cut.
const JOIN_OUTPUT_SEEDS: usize = 4096;

/// Stream the original ordered representatives up to `budget`. Reaching the allowance
/// alone is not a cut: only an additional distinct seed proves a comparison incomplete.
#[allow(clippy::too_many_arguments)]
fn join_batches(
    hi: &[Hyp],
    hj: &[Hyp],
    ei: usize,
    ej: usize,
    r: f64,
    tt: f64,
    same_flight_min_dt: f64,
    t_base: f64,
    budget: usize,
    mut consume: impl FnMut(&[Joined]),
) -> (usize, bool) {
    if hi.is_empty() || hj.is_empty() {
        return (0, false);
    }
    let mut map: HashMap<(i32, i32, i64), Vec<u32>> = HashMap::with_capacity(hi.len() / 2);
    for (k, h) in hi.iter().enumerate() {
        map.entry(join_bucket(h, r, tt)).or_default().push(k as u32);
    }
    // One representative per (flights, 600 m cell, 20 s), as in the original join.
    let r2 = r * r;
    let mut seen = std::collections::HashSet::new();
    let mut ready = Vec::with_capacity(JOIN_OUTPUT_SEEDS.min(budget));
    let mut joined = 0usize;
    let mut truncated = false;
    'scan: for batch in hj.chunks(JOIN_BATCH_HYPOTHESES) {
        let parts: Vec<Vec<Joined>> = batch
            .par_chunks(JOIN_CHUNK_HYPOTHESES)
            .map(|chunk| {
                let mut local_seen = std::collections::HashSet::new();
                let mut kept = Vec::new();
                for b in chunk {
                    let (kx, ky, kt) = join_bucket(b, r, tt);
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            for dtk in -1..=1 {
                                if let Some(list) = map.get(&(kx + dx, ky + dy, kt + dtk)) {
                                    for &ia in list {
                                        let Some(j) = joined_pair(
                                            &hi[ia as usize],
                                            b,
                                            ei,
                                            ej,
                                            r2,
                                            tt,
                                            same_flight_min_dt,
                                            t_base,
                                        ) else {
                                            continue;
                                        };
                                        // Deduplicate at production, not after collecting even
                                        // one bucket: a dense bucket alone can make millions
                                        // of raw pairs. Earlier batches need no scratch entry.
                                        if let Some(k) = joined_cell(&j)
                                            && !seen.contains(&k)
                                            && local_seen.insert(k)
                                        {
                                            kept.push(j);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                kept
            })
            .collect();
        // Rayon collects indexed chunks in input order. Never iterate a hash set to
        // emit candidates: later fitting depends on the original first representative.
        for part in parts {
            for j in part {
                if let Some(k) = joined_cell(&j)
                    && seen.insert(k)
                {
                    if ready.len() >= budget.saturating_sub(joined) {
                        truncated = true;
                        break 'scan;
                    }
                    ready.push(j);
                    if ready.len() == JOIN_OUTPUT_SEEDS {
                        joined += ready.len();
                        consume(&ready);
                        ready.clear();
                    }
                }
            }
        }
    }
    if !ready.is_empty() {
        joined += ready.len();
        consume(&ready);
    }
    (joined, truncated)
}

/// A failed midpoint does not rule out every other seed in its 600 m / 20 s cell.
/// Keep every successful first representative, then try alternatives in the same raw order.
/// Each pending cell owns at most one seed: resolve it before accepting another, without
/// storing raw pairs. Only this added work is limited by the remaining quick-check budget.
/// The consumer returns per-seed success and may stop after finding an unchecked fine
/// proposal beyond its remaining budget; that stop is also an incomplete comparison.
#[allow(clippy::too_many_arguments)]
fn recover_joined(
    hi: &[Hyp],
    hj: &[Hyp],
    ei: usize,
    ej: usize,
    r: f64,
    tt: f64,
    same_flight_min_dt: f64,
    t_base: f64,
    accepted: &mut std::collections::HashSet<JoinCell>,
    budget: usize,
    consume: impl FnMut(&[Joined]) -> (Vec<bool>, bool),
) -> (usize, bool) {
    recover_joined_where(
        hi, hj, ei, ej, r, tt, same_flight_min_dt, t_base, accepted, budget, false, |_| true,
        consume,
    )
}

/// Excluded aircraft assignments never spend a comparison or establish a cut.
/// New pairs include their first representative; ordinary recovery has already tested it.
#[allow(clippy::too_many_arguments)]
fn recover_joined_where(
    hi: &[Hyp],
    hj: &[Hyp],
    ei: usize,
    ej: usize,
    r: f64,
    tt: f64,
    same_flight_min_dt: f64,
    t_base: f64,
    accepted: &mut std::collections::HashSet<JoinCell>,
    budget: usize,
    include_first: bool,
    include: impl Fn(&Joined) -> bool,
    mut consume: impl FnMut(&[Joined]) -> (Vec<bool>, bool),
) -> (usize, bool) {
    if hi.is_empty() || hj.is_empty() {
        return (0, false);
    }
    let same = |a: &Hyp, b: &Hyp| {
        a.trk == b.trk
            && a.t_e.to_bits() == b.t_e.to_bits()
            && a.e.to_bits() == b.e.to_bits()
            && a.n.to_bits() == b.n.to_bits()
            && a.t_s.to_bits() == b.t_s.to_bits()
    };
    let mut map: HashMap<(i32, i32, i64), Vec<u32>> = HashMap::with_capacity(hi.len() / 2);
    for (i, h) in hi.iter().enumerate() {
        map.entry(join_bucket(h, r, tt)).or_default().push(i as u32);
    }
    let r2 = r * r;
    let mut visited = std::collections::HashSet::new();
    let mut pending = std::collections::HashSet::new();
    let mut ready = Vec::with_capacity(JOIN_OUTPUT_SEEDS.min(budget));
    let mut attempted = 0usize;
    let mut truncated = false;
    let mut flush = |ready: &mut Vec<Joined>,
                     pending: &mut std::collections::HashSet<JoinCell>,
                     accepted: &mut std::collections::HashSet<JoinCell>,
                     attempted: &mut usize| {
        if ready.is_empty() {
            return false;
        }
        let (passed, stop) = consume(ready);
        assert_eq!(passed.len(), ready.len());
        *attempted += ready.len();
        for (j, passed) in ready.iter().zip(passed) {
            if passed {
                accepted.insert(joined_cell(j).unwrap());
            }
        }
        ready.clear();
        pending.clear();
        stop
    };
    let mut previous_b = None;
    let mut previous_pair = None;
    'scan: for b in hj {
        // A repeated hypothesis predicts exactly the same raw joins. Skip only identical
        // geometry, aircraft and clocks; nearby points can pass different physical gates.
        if previous_b.is_some_and(|previous| same(previous, b)) {
            continue;
        }
        previous_b = Some(b);
        let (kx, ky, kt) = join_bucket(b, r, tt);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dtk in -1..=1 {
                    let Some(list) = map.get(&(kx + dx, ky + dy, kt + dtk)) else {
                        continue;
                    };
                    let mut previous_a = None;
                    for &ia in list {
                        let a = &hi[ia as usize];
                        if previous_a.is_some_and(|previous| same(previous, a)) {
                            continue;
                        }
                        previous_a = Some(a);
                        let Some(j) = joined_pair(a, b, ei, ej, r2, tt, same_flight_min_dt, t_base)
                        else {
                            continue;
                        };
                        if !include(&j) {
                            continue;
                        }
                        let Some(k) = joined_cell(&j) else {
                            continue;
                        };
                        // Distinct symmetric hypothesis pairs can yield the same complete
                        // midpoint and emission clocks. Adjacent copies need one check.
                        if previous_pair == Some(j) {
                            continue;
                        }
                        previous_pair = Some(j);
                        if accepted.contains(&k) || (!include_first && visited.insert(k)) {
                            // Ordinary recovery already checked each first representative.
                            // A newly available event pair must include that point too.
                            continue;
                        }
                        if pending.contains(&k)
                            && flush(&mut ready, &mut pending, accepted, &mut attempted)
                        {
                            truncated = true;
                            break 'scan;
                        }
                        if accepted.contains(&k) {
                            continue;
                        }
                        if attempted + ready.len() >= budget {
                            // This is a real untested alternative, not merely reaching the
                            // allowance at the exact end of a complete comparison.
                            truncated = true;
                            break 'scan;
                        }
                        pending.insert(k);
                        ready.push(j);
                        if ready.len() == JOIN_OUTPUT_SEEDS
                            && flush(&mut ready, &mut pending, accepted, &mut attempted)
                        {
                            truncated = true;
                            break 'scan;
                        }
                    }
                }
            }
        }
    }
    truncated |= flush(&mut ready, &mut pending, accepted, &mut attempted);
    (attempted, truncated)
}

/// Quick-score-ordered seeds sharing one fine-stage place/clock cell.
type FineSeedGroup = Vec<(Joined, f64)>;

/// Rank every flight pair's best cell before its next. Keep the other seeds of a cell
/// in the same deterministic score order: its best quick score does not prove that its
/// fine grid covers every location reachable from the other seeds.
fn ranked_fine_seeds(quick: Vec<(Joined, f64)>) -> Vec<FineSeedGroup> {
    // Hash-map iteration and exact score ties must not choose which clock or seed survives.
    let compare = |a: &(Joined, f64), b: &(Joined, f64)| {
        b.1.total_cmp(&a.1).then_with(|| {
            let (a, b) = (&a.0, &b.0);
            (a.ei, a.ej, a.ti, a.tj)
                .cmp(&(b.ei, b.ej, b.ti, b.tj))
                .then(a.t_s.total_cmp(&b.t_s))
                .then(a.e.total_cmp(&b.e))
                .then(a.n.total_cmp(&b.n))
                .then(a.te_i.total_cmp(&b.te_i))
                .then(a.te_j.total_cmp(&b.te_j))
        })
    };
    let mut cells: HashMap<CellKey, FineSeedGroup> = HashMap::new();
    for (j, s) in quick {
        let Some(clock) = clock_cell(j.t_s) else {
            continue;
        };
        let k = (
            j.ei,
            j.ej,
            j.ti,
            j.tj,
            (j.e / 1000.0).floor() as i32,
            (j.n / 1000.0).floor() as i32,
            clock,
        );
        cells.entry(k).or_default().push((j, s));
    }
    // Every flight pair's best cell is scored before any pair's second-best cell, so a budget
    // cut cannot starve the true pair behind many cells of a few look-alike pairs.
    let mut groups: HashMap<PairKey, Vec<FineSeedGroup>> = HashMap::new();
    for mut cell in cells.into_values() {
        cell.sort_by(compare);
        // Rechecking identical geometry, clocks and score cannot recover a failed grid.
        // Nearby seeds and distinct CPA assignments remain independent alternatives.
        cell.dedup_by(|a, b| compare(a, b).is_eq());
        let j = cell[0].0;
        groups
            .entry((j.ei, j.ej, j.ti, j.tj))
            .or_default()
            .push(cell);
    }
    let mut ranked: Vec<(usize, FineSeedGroup)> = Vec::new();
    for (_, mut g) in groups {
        g.sort_by(|a, b| compare(&a[0], &b[0]));
        ranked.extend(g.into_iter().enumerate());
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| compare(&a.1[0], &b.1[0])));
    ranked.into_iter().map(|(_, seeds)| seeds).collect()
}

/// Whether another seed's centre lies in a successful fine grid's extent with the same
/// CPA assignments there. This preserves the established recovery order; the later
/// periphery pass separately checks grid points that this centre test cannot cover.
fn fine_seed_covered(
    scored: &Joined,
    seed: &Joined,
    frame: &Frame,
    inp: &SearchInputs,
    p: &SearchParams,
) -> bool {
    fine_grid_point_covered(scored, seed, frame.latlon(seed.e, seed.n), frame, inp, p)
}

/// Whether a point within the seed's fine grid has already been searched for the same
/// two CPA assignments. Equal centres have the same footprint; otherwise invert the
/// actual local tangent-plane grid before comparing its extent. CPA equivalence must
/// be checked at this point, because two guesses can choose different visits elsewhere.
fn fine_grid_point_covered(
    scored: &Joined,
    seed: &Joined,
    point: (f64, f64),
    frame: &Frame,
    inp: &SearchInputs,
    p: &SearchParams,
) -> bool {
    if (scored.ei, scored.ej, scored.ti, scored.tj) != (seed.ei, seed.ej, seed.ti, seed.tj) {
        return false;
    }
    let half = (p.fine_half_m / p.fine_step_m).round() * p.fine_step_m;
    if !half.is_finite() || half < 0.0 {
        return false;
    }
    let (lat, lon) = point;
    if (scored.e, scored.n) != (seed.e, seed.n) {
        let (origin_lat, origin_lon) = frame.latlon(scored.e, scored.n);
        let grid = Enu::new(origin_lat, origin_lon, 0.0);
        let point = grid.from_geodetic(lat, lon, 0.0);
        let up = grid.vec_from_ecef(Enu::new(lat, lon, 0.0).vec_to_ecef([0.0, 0.0, 1.0]));
        if up[2] <= 0.0 || !up[2].is_finite() {
            return false;
        }
        // Move along this geographic point's ellipsoid normal to the grid's z=0 plane.
        // Merely projecting its zero-height ECEF point would shrink distances near an edge.
        let east = point[0] - point[2] * up[0] / up[2];
        let north = point[1] - point[2] * up[1] / up[2];
        if !east.is_finite() || !north.is_finite() || east.abs() > half || north.abs() > half {
            return false;
        }
    }
    if (scored.te_i, scored.te_j) == (seed.te_i, seed.te_j) {
        return true;
    }
    let x = observer(lat, lon, inp.fine_dem).x;
    for (ti, old, new) in [
        (scored.ti, scored.te_i, seed.te_i),
        (scored.tj, scored.te_j, seed.te_j),
    ] {
        if old == new {
            continue;
        }
        let tr = &inp.tracks[ti as usize];
        let (Some(a), Some(b)) = (
            tr.cpa_nearest_time(x, old, 150.0),
            tr.cpa_nearest_time(x, new, 150.0),
        ) else {
            return false;
        };
        // Each CPA solve ends with a bracket shorter than 1 ms. Different brackets for
        // the same visit can differ within that precision; another visit remains unsearched.
        if !a.interior || !b.interior || (a.t_e - b.t_e).abs() > 1e-3 {
            return false;
        }
    }
    true
}

/// Result of a deferred grid inspection. Covered grids spend no scoring budget; an
/// unchecked grid reports truncation only when it contains a new in-region proposal.
enum FineSeedRecovery<T> {
    Covered,
    Unchecked,
    Scored(Option<T>),
}

/// The original scheduling contract, also used as the oracle for the deferred pass.
#[cfg(test)]
fn score_fine_seeds<T: Send>(
    groups: Vec<FineSeedGroup>,
    budget: usize,
    score: &(impl Fn(&Joined) -> Option<T> + Sync),
    covered: &(impl Fn(&Joined, &Joined) -> bool + Sync),
) -> (Vec<T>, usize, bool) {
    score_fine_seeds_with_periphery(groups, budget, score, covered, &|_, _, _| {
        FineSeedRecovery::Covered
    })
}

/// Score original representatives, failed-cell recoveries and uncovered-centre alternatives
/// in their established order. Only then inspect the deferred grids' unsearched periphery.
/// The caller has already applied the original representative budget and reported its cut.
fn score_fine_seeds_with_periphery<T: Send>(
    groups: Vec<FineSeedGroup>,
    budget: usize,
    score: &(impl Fn(&Joined) -> Option<T> + Sync),
    covered: &(impl Fn(&Joined, &Joined) -> bool + Sync),
    recover: &(impl Fn(&Joined, &[Joined], bool) -> FineSeedRecovery<T> + Sync),
) -> (Vec<T>, usize, bool) {
    debug_assert!(groups.len() <= budget && groups.iter().all(|g| !g.is_empty()));
    struct Work {
        rest: std::vec::IntoIter<(Joined, f64)>,
        successes: Vec<Joined>,
        deferred: std::collections::VecDeque<Joined>,
    }
    let next_seed = |work: &mut Work| {
        for (j, _) in work.rest.by_ref() {
            if work.successes.iter().any(|old| covered(old, &j)) {
                work.deferred.push_back(j);
            } else {
                return Some(j);
            }
        }
        // IntoIter retains its source Vec allocation after exhaustion. The deferred
        // queue now owns the remaining useful seeds, so release that backing storage.
        work.rest = Vec::new().into_iter();
        None
    };
    let mut attempted = groups.len();
    let originals: Vec<_> = groups
        .into_par_iter()
        .map(|group| {
            let first = group[0].0;
            let result = score(&first);
            let successes = if result.is_some() {
                vec![first]
            } else {
                Vec::new()
            };
            let mut rest = group.into_iter();
            rest.next();
            let mut work = Work {
                rest,
                successes,
                deferred: std::collections::VecDeque::new(),
            };
            let next = next_seed(&mut work);
            (result, work, next)
        })
        .collect();
    let mut out = Vec::new();
    let mut pending = std::collections::VecDeque::new();
    let mut uncovered = std::collections::VecDeque::new();
    let mut periphery = std::collections::VecDeque::new();
    for (result, work, next) in originals {
        if let Some(result) = result {
            out.push(result);
        }
        if let Some(next) = next {
            if work.successes.is_empty() {
                pending.push_back((work, next));
            } else {
                uncovered.push_back((work, next));
            }
        } else if !work.deferred.is_empty() {
            periphery.push_back(work);
        }
    }
    // This is only the delivery buffer, never an additional search limit.
    const BATCH_SEEDS: usize = 4096;
    while !pending.is_empty() || !uncovered.is_empty() {
        // New alternatives cannot displace a formerly supported failed-cell recovery at
        // a tight budget. Each legacy queue stops at its first success, exactly as before.
        let queue = if pending.is_empty() {
            &mut uncovered
        } else {
            &mut pending
        };
        let n = queue
            .len()
            .min(budget.saturating_sub(attempted))
            .min(BATCH_SEEDS);
        if n == 0 {
            return (out, attempted, true);
        }
        let mut batch = Vec::with_capacity(n);
        for _ in 0..n {
            batch.push(queue.pop_front().unwrap());
        }
        let results: Vec<_> = batch.par_iter().map(|(_, j)| score(j)).collect();
        attempted += n;
        for ((mut work, seed), result) in batch.into_iter().zip(results) {
            if let Some(result) = result {
                out.push(result);
                work.successes.push(seed);
            }
            if let Some(next) = next_seed(&mut work) {
                if work.successes.is_empty() {
                    pending.push_back((work, next));
                } else {
                    uncovered.push_back((work, next));
                }
            } else if !work.deferred.is_empty() {
                periphery.push_back(work);
            }
        }
    }
    while !periphery.is_empty() {
        let can_score = attempted < budget;
        // At an exhausted budget, inspect without scoring until a genuinely unchecked
        // grid is found. Exact duplicates and grids wholly outside the region are complete.
        let n = periphery
            .len()
            .min(budget.saturating_sub(attempted).max(1))
            .min(BATCH_SEEDS);
        let mut batch = Vec::with_capacity(n);
        for _ in 0..n {
            let mut work = periphery.pop_front().unwrap();
            let seed = work.deferred.pop_front().unwrap();
            batch.push((work, seed));
        }
        let results: Vec<_> = batch
            .par_iter()
            .map(|(work, seed)| recover(seed, &work.successes, can_score))
            .collect();
        for ((work, _), result) in batch.into_iter().zip(results) {
            match result {
                FineSeedRecovery::Covered => {}
                FineSeedRecovery::Unchecked => {
                    debug_assert!(!can_score);
                    return (out, attempted, true);
                }
                FineSeedRecovery::Scored(result) => {
                    debug_assert!(can_score);
                    attempted += 1;
                    if let Some(result) = result {
                        out.push(result);
                    }
                    // Only fully searched grids certify later coverage. A periphery
                    // success excluded earlier points and must not chain the 1 ms
                    // CPA-equivalence tolerance through another partial footprint.
                }
            }
            if !work.deferred.is_empty() {
                periphery.push_back(work);
            }
        }
    }
    (out, attempted, false)
}

/// Frequency-ratio curve f/f0 through the propagation medium on a uniform reception-time
/// grid for one (track, observer).
struct RatioGrid {
    t0: f64,
    dt: f64,
    r: Vec<f64>,
    /// Newton second/third differences for each monotone interior interval. NaN
    /// disables the cubic at boundaries, turns or gaps; the linear fallback stays.
    cubic: Vec<[f64; 2]>,
}

/// Newton stops once a step is shorter than this (s); each solve also checks its final
/// reception-time residual. Grids take most of a search's time. In the original tolerance
/// benchmark, before the exact wind derivative, this versus 1e-7 s on a real recording's fine
/// stage moved chi by under 1e-4 in 803 of 806 cells and by at most 0.024, with no cell's best
/// point changed.
const RATIO_GRID_TOL_S: f64 = 1e-4;

impl RatioGrid {
    #[allow(clippy::too_many_arguments)]
    fn build(tr: &TrackModel, x: V3, m: &Prop, lo: f64, hi: f64, dt: f64, max_gap: f64) -> Self {
        let n = (((hi - lo) / dt).ceil() as usize + 1).max(2);
        // No source can arrive before emission or later than the padded Hermite
        // hull's maximum travel time. Include the solver's accepted residual.
        // Retain the original sample origin and NaNs so every supported ratio,
        // interpolation interval and downstream score stays unchanged.
        let earliest = (tr.t0() - EMISSION_RESIDUAL_S).next_down();
        // An interval ending within emission coverage cannot benefit from an
        // upper bound. Avoid traversing long tracks for those ordinary grids.
        let latest = if hi > tr.t1() {
            tr.bounds()
                .and_then(|bounds| bounds.max_travel_s(x, m))
                .map(|travel| ((tr.t1() + travel).next_up() + EMISSION_RESIDUAL_S).next_up())
        } else {
            None
        };
        let mut r = Vec::with_capacity(n);
        let mut warm: Option<f64> = None;
        let mut hint = 0;
        for k in 0..n {
            let tu = lo + k as f64 * dt;
            if tu < earliest || latest.is_some_and(|last| tu > last) {
                warm = None;
                r.push(f64::NAN);
                continue;
            }
            match tr.solve_emission_sweep(tu, x, m, warm, &mut hint, RATIO_GRID_TOL_S) {
                Some((te, _, ratio)) if tr.gap_of(hint) <= max_gap => {
                    warm = Some(te);
                    r.push(ratio);
                }
                _ => {
                    warm = None;
                    r.push(f64::NAN);
                }
            }
        }
        Self::from_samples(lo, dt, r)
    }

    fn from_samples(t0: f64, dt: f64, r: Vec<f64>) -> Self {
        // A clock scan reads each interval many times. Its support and differences
        // depend only on the stored predictions, not on the clock being tested.
        let mut cubic = vec![[f64::NAN; 2]; r.len().saturating_sub(1)];
        for (i, values) in r.windows(4).enumerate() {
            let [a, b, c, d] = [values[0], values[1], values[2], values[3]];
            let (left, middle, right) = (b - a, c - b, d - c);
            if a.is_finite() && d.is_finite() && left * middle >= 0.0 && middle * right >= 0.0 {
                cubic[i + 1] = [middle - left, right - 2.0 * middle + left];
            }
        }
        Self { t0, dt, r, cubic }
    }
    #[inline]
    fn at(&self, tu: f64) -> f64 {
        let u = (tu - self.t0) / self.dt;
        if !u.is_finite() || u < 0.0 {
            return f64::NAN;
        }
        let i = u.floor() as usize;
        if i >= self.r.len().saturating_sub(1) {
            return f64::NAN;
        }
        let w = u - i as f64;
        let (b, c) = (self.r[i], self.r[i + 1]);
        let linear = b * (1.0 - w) + c * w;
        // Linear interpolation systematically flattens a close pass's rapid Doppler
        // curvature. Use the four-point interpolating cubic on a continuous monotone
        // stretch, without extra emission solves or a denser grid. Newton differences
        // avoid cancellation between large polynomial terms on nearly flat tails.
        let [second, third] = self.cubic[i];
        if second.is_finite() && linear.is_finite() {
            let cubic = b + w * (c - b) + w * (w - 1.0) * (0.5 * second + (w + 1.0) * third / 6.0);
            // A turn, a plateau or sparse samples must not invent a new extremum.
            // The original linear path remains at boundaries and beside gaps; a
            // missing bracketing endpoint remains missing even at an exact node.
            if cubic.is_finite() && cubic >= b.min(c) && cubic <= b.max(c) {
                return cubic;
            }
        }
        linear
    }

    /// Hull of intervals whose bracketing predictions both exist. Internal gaps
    /// stay inside the hull: it can rule out coverage, never establish a match.
    fn support_hull(&self) -> Option<[f64; 2]> {
        let supported = |pair: &[f64]| pair[0].is_finite() && pair[1].is_finite();
        let first = self.r.windows(2).position(supported)?;
        let last = self.r.windows(2).rposition(supported)?;
        Some([first as f64, (last + 1) as f64])
    }
}

/// Minimum fraction of trace points covered by a flight prediction used for a match.
const MIN_TRACE_COVERAGE: f64 = 0.6;

/// Precompute a conservative coverage test for repeated clock fits. The hull can
/// rule out 60% coverage or five predictions, but cannot establish either through
/// an interior gap. Preserve `RatioGrid::at`'s normalized index arithmetic so a
/// received-time boundary is never rounded inward at large Unix timestamps.
fn trace_coverage_possible<'a>(grid: &'a RatioGrid, times: &'a [f64]) -> impl Fn(f64) -> bool + 'a {
    let sorted = grid.t0.is_finite()
        && grid.dt.is_finite()
        && grid.dt > 0.0
        && times.iter().all(|t| t.is_finite())
        && times.windows(2).all(|pair| pair[0] <= pair[1]);
    let support = grid.support_hull();
    // Use the actual coverage comparison instead of rounding 0.6*n. The trace
    // scorer also needs five predictions before its chi can be finite.
    let needed = (5..=times.len())
        .find(|&count| count as f64 / times.len() as f64 >= MIN_TRACE_COVERAGE)
        .unwrap_or(times.len().saturating_add(1));
    move |clock| {
        !sorted
            || support.is_some_and(|[first, end]| {
                let index = |t: f64| (clock + t - grid.t0) / grid.dt;
                let left = times.partition_point(|&t| index(t) < first);
                let right = times.partition_point(|&t| index(t) < end);
                right.saturating_sub(left) >= needed
            })
    }
}

/// Retain the calibration's original quarter-second clocks and their arithmetic,
/// but avoid a full trace fit when even the support hull cannot cover its observations.
fn supported_calibration_clocks(
    grid: &RatioGrid,
    times: &[f64],
    lo: f64,
    hi: f64,
    mut score: impl FnMut(f64),
) {
    let possible = trace_coverage_possible(grid, times);
    let mut clock = lo;
    while clock <= hi {
        if possible(clock) {
            score(clock);
        }
        clock += 0.25;
    }
}

/// Fit of one event's trace against a model ratio curve at one clock.
#[derive(Clone, Copy, Debug)]
struct TraceFit {
    /// Mean capped squared residual / sigma^2.
    chi: f64,
    /// Emitted tone (Hz); before the break if there is one.
    f0: f64,
    rms: f64,
    /// Fraction of trace points the model covers.
    cov: f64,
    /// One tone change (prop RPM / power change) for misfit events: (recording time of the
    /// first point after the change, tone after it).
    brk: Option<(f64, f64)>,
}

/// Reused across a clock scan (and its events), including shorter traces after longer ones.
/// A fine cell evaluates hundreds of clocks at each observer; allocating these buffers for
/// every trace fit otherwise dominates allocation traffic without changing the model.
#[derive(Default)]
struct TraceScratch {
    ratios: Vec<f64>,
    deviations: Vec<f64>,
    prefix: [Vec<f64>; 3],
}

/// Fit of one event's trace against a model ratio curve at clock t_s. The tone is fitted in
/// closed form; misfit events may also change tone once (searched over every split).
/// `tone_scale` converts the still-air tone constraints into this candidate's emitted-frequency
/// frame. It changes neither their relative width nor the noise and trimming in observed Hz.
#[allow(clippy::too_many_arguments)]
fn trace_chi(
    tt: &[f64],
    ff: &[f64],
    ratio: &impl Fn(f64) -> f64,
    t_s: f64,
    ev: &SearchEvent,
    tone_scale: f64,
    sigma: f64,
    cap_sigma: f64,
    robust: bool,
    scratch: &mut TraceScratch,
) -> TraceFit {
    let n = tt.len();
    let source_f0 = ev.f0 * tone_scale;
    let source_tol = ev.f0_tol * tone_scale;
    if !tone_scale.is_finite()
        || tone_scale <= 0.0
        || !source_f0.is_finite()
        || !source_tol.is_finite()
        || source_tol < 0.0
    {
        return TraceFit {
            chi: f64::INFINITY,
            f0: f64::NAN,
            rms: f64::NAN,
            cov: 0.0,
            brk: None,
        };
    }
    let TraceScratch {
        ratios: rr,
        deviations: ad,
        prefix,
    } = scratch;
    rr.clear();
    rr.reserve(n);
    let (mut sfr, mut srr) = (0.0, 0.0);
    for k in 0..n {
        let r = ratio(t_s + tt[k]);
        rr.push(r);
        if r.is_finite() {
            sfr += ff[k] * r;
            srr += r * r;
        }
    }
    let rr = rr.as_slice();
    let cov = rr.iter().filter(|r| r.is_finite()).count();
    if cov < 5 || srr <= 0.0 {
        return TraceFit {
            chi: f64::INFINITY,
            f0: f64::NAN,
            rms: f64::NAN,
            cov: cov as f64 / n.max(1) as f64,
            brk: None,
        };
    }
    let clamp_f0 = |f: f64| f.clamp(source_f0 - source_tol, source_f0 + source_tol);
    let mut f0 = clamp_f0(sfr / srr);
    let mut lim = f64::INFINITY;
    if robust {
        ad.clear();
        ad.extend(
            (0..n)
                .filter(|&k| rr[k].is_finite())
                .map(|k| (ff[k] - f0 * rr[k]).abs()),
        );
        let mad = 1.4826 * crate::spectro::median_f64(ad);
        lim = (4.0 * mad).max(3.0 * sigma);
        let (mut a, mut b) = (0.0, 0.0);
        for k in 0..n {
            if rr[k].is_finite() && (ff[k] - f0 * rr[k]).abs() <= lim {
                a += ff[k] * rr[k];
                b += rr[k] * rr[k];
            }
        }
        if b > 0.0 {
            f0 = clamp_f0(a / b);
        }
    }
    let cap2 = (cap_sigma * sigma).powi(2);
    // capped chi, raw rms and coverage for tone f_a before index `k_brk` and f_b from it on
    let score = |fa: f64, fb: f64, k_brk: usize| -> (f64, f64, usize) {
        let (mut s, mut s_raw, mut m) = (0.0, 0.0, 0usize);
        for k in 0..n {
            if rr[k].is_finite() {
                let fk = if k < k_brk { fa } else { fb };
                let e2 = (ff[k] - fk * rr[k]).powi(2);
                s += e2.min(cap2);
                s_raw += e2;
                m += 1;
            } else {
                s += cap2;
            }
        }
        (
            s / (n as f64 * sigma * sigma),
            (s_raw / m.max(1) as f64).sqrt(),
            m,
        )
    };
    let (chi, rms, m) = score(f0, f0, n);
    let mut out = TraceFit {
        chi,
        f0,
        rms,
        cov: m as f64 / n as f64,
        brk: None,
    };
    if robust {
        // A minority of off-ridge points can shift least squares far enough that the
        // ensuing MAD trim accepts them. Seed a second fit from the median emitted
        // tone instead. Keep the original fit and its change-point proposal below;
        // the alternative must improve the same capped objective, with the same
        // tone bounds, trimming rule and missing-coverage penalties.
        ad.clear();
        ad.extend((0..n).filter_map(|k| {
            let tone = ff[k] / rr[k];
            (rr[k].is_finite() && rr[k] > 0.0 && tone.is_finite()).then_some(tone)
        }));
        if ad.len() == cov {
            let median_f0 = clamp_f0(crate::spectro::median_f64(ad));
            ad.clear();
            ad.extend(
                (0..n)
                    .filter(|&k| rr[k].is_finite())
                    .map(|k| (ff[k] - median_f0 * rr[k]).abs()),
            );
            let median_mad = 1.4826 * crate::spectro::median_f64(ad);
            let median_lim = (4.0 * median_mad).max(3.0 * sigma);
            let (mut a, mut b) = (0.0, 0.0);
            for k in 0..n {
                if rr[k].is_finite() && (ff[k] - median_f0 * rr[k]).abs() <= median_lim {
                    a += ff[k] * rr[k];
                    b += rr[k] * rr[k];
                }
            }
            if b > 0.0 {
                let alternative_f0 = clamp_f0(a / b);
                let (alternative_chi, alternative_rms, _) =
                    score(alternative_f0, alternative_f0, n);
                if alternative_chi < out.chi {
                    out.chi = alternative_chi;
                    out.f0 = alternative_f0;
                    out.rms = alternative_rms;
                }
            }
        }
    }
    if robust && ev.misfit && n >= 40 {
        // prefix sums over inliers of the single-tone fit; split with the least squared error
        for sums in prefix.iter_mut() {
            sums.resize(n + 1, 0.0);
            sums[0] = 0.0;
        }
        let [pa, pb, pc] = prefix;
        for k in 0..n {
            let ok = rr[k].is_finite() && (ff[k] - f0 * rr[k]).abs() <= lim.max(0.15 * ev.f0);
            let (fr, r2, f2) = if ok {
                (ff[k] * rr[k], rr[k] * rr[k], ff[k] * ff[k])
            } else {
                (0.0, 0.0, 0.0)
            };
            pa[k + 1] = pa[k] + fr;
            pb[k + 1] = pb[k] + r2;
            pc[k + 1] = pc[k] + f2;
        }
        let seg_clamp = |f: f64| f.clamp(0.85 * source_f0, 1.15 * source_f0);
        let min_side = (n / 6).max(10);
        let best_split = |prefix: &[Vec<f64>; 3]| {
            let [pa, pb, pc] = prefix;
            let mut best: Option<(f64, usize, f64, f64)> = None;
            for k in min_side..n.saturating_sub(min_side) {
                let (a1, b1, c1) = (pa[k], pb[k], pc[k]);
                let (a2, b2, c2) = (pa[n] - a1, pb[n] - b1, pc[n] - c1);
                if b1 <= 0.0 || b2 <= 0.0 {
                    continue;
                }
                let (fa, fb) = (seg_clamp(a1 / b1), seg_clamp(a2 / b2));
                let sse = (c1 - 2.0 * fa * a1 + fa * fa * b1) + (c2 - 2.0 * fb * a2 + fb * fb * b2);
                if best.is_none_or(|b| sse < b.0) {
                    best = Some((sse, k, fa, fb));
                }
            }
            best
        };
        if let Some((_, k, fa, fb)) = best_split(prefix) {
            let (chi2, rms2, m2) = score(fa, fb, k);
            if chi2 < out.chi {
                out = TraceFit {
                    chi: chi2,
                    f0: fa,
                    rms: rms2,
                    cov: m2 as f64 / n as f64,
                    brk: Some((tt[k], fb)),
                };
            }
            // A real RPM change broadens the single-tone residuals used above. Stray
            // ridge points can then survive that mask and bias both segment tones.
            // Refit this same split with each side's median/MAD mask; keep its original
            // coefficients exactly when no finite observation is rejected. This adds
            // no split, tone range or acceptance slack to the capped objective.
            let mut refit = |start: usize, end: usize, original: f64| {
                let finite = (start..end).filter(|&i| rr[i].is_finite()).count();
                ad.clear();
                ad.extend((start..end).filter_map(|i| {
                    let tone = ff[i] / rr[i];
                    (rr[i].is_finite() && rr[i] > 0.0 && tone.is_finite()).then_some(tone)
                }));
                if ad.is_empty() || ad.len() != finite {
                    return (original, None);
                }
                let centre = seg_clamp(crate::spectro::median_f64(ad));
                ad.clear();
                ad.extend(
                    (start..end)
                        .filter(|&i| rr[i].is_finite())
                        .map(|i| (ff[i] - centre * rr[i]).abs()),
                );
                let mad = 1.4826 * crate::spectro::median_f64(ad);
                let limit = (4.0 * mad).max(3.0 * sigma);
                let (mut a, mut b, mut kept) = (0.0, 0.0, 0usize);
                for i in start..end {
                    if rr[i].is_finite() && (ff[i] - centre * rr[i]).abs() <= limit {
                        a += ff[i] * rr[i];
                        b += rr[i] * rr[i];
                        kept += 1;
                    }
                }
                if kept < finite && b > 0.0 {
                    (seg_clamp(a / b), Some((centre, limit)))
                } else {
                    (original, None)
                }
            };
            let (robust_a, mask_a) = refit(0, k, fa);
            let (robust_b, mask_b) = refit(k, n, fb);
            if robust_a != fa || robust_b != fb {
                let (chi, rms, m) = score(robust_a, robust_b, k);
                if chi < out.chi {
                    out = TraceFit {
                        chi,
                        f0: robust_a,
                        rms,
                        cov: m as f64 / n as f64,
                        brk: Some((tt[k], robust_b)),
                    };
                }
            }
            if mask_a.is_some() || mask_b.is_some() {
                // The same stray ridge can also pull the split away from the RPM
                // change. Reuse the side masks for one additional linear-time split
                // scan. Retain the original inlier mask, split bounds and candidates;
                // every point, including each masked one, still pays its original
                // capped penalty when the resulting proposal is scored.
                for sums in prefix.iter_mut() {
                    sums[0] = 0.0;
                }
                let [pa, pb, pc] = prefix;
                for i in 0..n {
                    let mask = if i < k { mask_a } else { mask_b };
                    let ok = rr[i].is_finite()
                        && (ff[i] - f0 * rr[i]).abs() <= lim.max(0.15 * ev.f0)
                        && mask
                            .is_none_or(|(centre, limit)| (ff[i] - centre * rr[i]).abs() <= limit);
                    let (fr, r2, f2) = if ok {
                        (ff[i] * rr[i], rr[i] * rr[i], ff[i] * ff[i])
                    } else {
                        (0.0, 0.0, 0.0)
                    };
                    pa[i + 1] = pa[i] + fr;
                    pb[i + 1] = pb[i] + r2;
                    pc[i + 1] = pc[i] + f2;
                }
                if let Some((_, next, a, b)) = best_split(prefix)
                    && next != k
                {
                    let (ra, _) = refit(0, next, a);
                    let (rb, _) = refit(next, n, b);
                    for (a, b) in [(a, b), (ra, rb)] {
                        let (chi, rms, m) = score(a, b, next);
                        if chi < out.chi {
                            out = TraceFit {
                                chi,
                                f0: a,
                                rms,
                                cov: m as f64 / n as f64,
                                brk: Some((tt[next], b)),
                            };
                        }
                    }
                }
            }
        }
    }
    out
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct EventMatch {
    pub event: String,
    pub flight: String,
    pub icao: String,
    pub reg: String,
    pub typ: String,
    pub engine: String,
    /// Slant CPA distance (m), speed at CPA (m/s), heard-CPA UTC time.
    pub d: f64,
    pub speed: f64,
    pub alt_m: f64,
    pub t_cpa_heard_utc: f64,
    /// Geometric CPA emission time in a moving medium. Retained internally because
    /// subtracting d/c from the heard time does not undo wind-dependent travel.
    #[serde(skip)]
    pub t_cpa_emitted_utc: Option<f64>,
    /// Path-averaged sound speed (m/s) and wind component along the flight (m/s) used.
    pub c_path: f64,
    pub wind_along: f64,
    /// The event's own fit flagged a model misfit (weighted half in the score).
    pub misfit_event: bool,
    /// Emitted tone (Hz); before the change if `f0_change` is set.
    pub f0: f64,
    /// One tone change (misfit events): (recording time it took effect, tone after it).
    pub f0_change: Option<(f64, f64)>,
    /// Mean squared capped residual / sigma^2 (1 = as good as the event's own straight-line fit).
    pub chi: f64,
    pub rms_hz: f64,
    pub coverage: f64,
    /// Role: "pair" (drove the search) or "confirmer" (explained afterwards at the locked clock).
    pub role: String,
    /// Clock offset this event alone would prefer, relative to the joint clock (s).
    pub dt_free: Option<f64>,
    /// Chance-match surprise of this match (nats) and the part of it earned by the trace fit
    /// (the rest is the gates: a flight was there at all).
    pub nats: f64,
    pub trace_nats: f64,
    /// Fits cleanly, locks to the joint clock and satisfies the calibrated trace or small-null fit rule.
    pub core: bool,
    pub core_basis: CoreBasis,
}

impl EventMatch {
    /// Emission-time seed identifying the physical pass. Calm media and manually
    /// constructed matches retain the established still-air arithmetic exactly.
    pub fn cpa_emission_utc(&self) -> f64 {
        self.t_cpa_emitted_utc
            .unwrap_or_else(|| self.t_cpa_heard_utc - self.d / self.c_path)
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Candidate {
    pub lat: f64,
    pub lon: f64,
    pub elev_m: f64,
    /// UTC unix time of the recording start implied by the joint clock fit.
    pub t_start_utc: f64,
    pub events: Vec<EventMatch>,
    pub n_explained: usize,
    /// Evidence (nats): sum over explained events of -ln P(chance match), minus 2.3 per unheard
    /// close pass. Ranking key.
    pub score: f64,
    /// Sum over explained events of w (1 - chi/kappa) (w = 0.5 for misfit events).
    pub fit_score: f64,
    pub pair_chi: f64,
    /// Tonal aircraft that passed much closer than the explained ones while recording and left
    /// no detection in the audio.
    pub unheard_close_passes: Vec<String>,
    #[serde(skip)]
    pub(crate) trk: Vec<(usize, u32)>,
    #[serde(skip)]
    pub(crate) lock_checked: bool,
    /// Only candidates admitted by max_confirm may search for further confirmations.
    #[serde(skip)]
    confirmation_checked: bool,
    /// The score at its fine-grid cell, once refinement has replaced the candidate.
    #[serde(skip)]
    pub fine_score: Option<f64>,
    /// A fine-grid score with different assignments cannot establish a same-assignment spatial tie.
    #[serde(skip)]
    pub(crate) fine_assignment_changed: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Funnel {
    pub tracks: usize,
    pub events_used: usize,
    pub event_pairs: usize,
    /// Cloud size per event; None = over budget (confirmer only).
    pub hypotheses: Vec<(String, Option<usize>)>,
    pub joined: usize,
    pub quick_passed: usize,
    /// Fine grids actually attempted, including alternatives for failed representatives.
    pub fine_scored: usize,
    pub fine_passed: usize,
    /// Candidates given the full confirmer search, including ones later removed
    /// by the independent-clock check. Retries must retain this consumed work.
    pub confirmed: usize,
    pub truncated: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RefineResult {
    pub lat: f64,
    pub lon: f64,
    /// Recording start at the refined position, profiled with the fixed event weights.
    pub t_start_utc: f64,
    pub radius_m: f64,
    pub radius_basis: String,
    pub step_m: f64,
    pub lats: Vec<f64>,
    pub lons: Vec<f64>,
    /// Delta chi-square relative to the best point (NaN = not scorable).
    pub dchi2: Vec<Vec<f64>>,
    /// The 95 % region reached the edge of the widest window tried.
    pub radius_lower_bound: bool,
    /// Grid nodes inside the 95 % contour; zero means its width is unresolved.
    pub region_cells: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchResult {
    pub funnel: Funnel,
    /// Per-event chance-match calibration.
    pub nulls: Vec<EventNull>,
    pub candidates: Vec<Candidate>,
    pub refine: Option<RefineResult>,
    pub margin: serde_json::Value,
    pub warnings: Vec<String>,
}

/// How many candidates `search.json` keeps. A complete comparison of a busy recording passes
/// hundreds of thousands, over 500 MB of JSON built in memory, and the answer sits at the front.
/// `margin` keeps the rival's score, distance and flights wherever it ranks; past this cap its
/// place and clock are not written.
const DUMP_CANDIDATES: usize = 10_000;

/// What `search.json` holds: a result with only its best candidates, and how many there were.
#[derive(Debug, Serialize)]
pub struct SearchDump<'a> {
    pub funnel: &'a Funnel,
    pub nulls: &'a [EventNull],
    pub candidates_total: usize,
    pub candidates: &'a [Candidate],
    pub refine: &'a Option<RefineResult>,
    pub margin: &'a serde_json::Value,
    pub warnings: &'a [String],
}

impl SearchResult {
    /// Produce the same refusal before loading tracks when the trace search cannot form a pair.
    pub fn insufficient_events(funnel: Funnel) -> Self {
        let warning = format!(
            "only {} usable event(s): a single flyover constrains the observer to a line, not a point; record longer or include more flyovers",
            funnel.events_used
        );
        Self {
            funnel,
            nulls: Vec::new(),
            candidates: Vec::new(),
            refine: None,
            margin: serde_json::json!({}),
            warnings: vec![warning],
        }
    }

    pub fn dump(&self) -> SearchDump<'_> {
        SearchDump {
            funnel: &self.funnel,
            nulls: &self.nulls,
            candidates_total: self.candidates.len(),
            candidates: &self.candidates[..self.candidates.len().min(DUMP_CANDIDATES)],
            refine: &self.refine,
            margin: &self.margin,
            warnings: &self.warnings,
        }
    }

    /// Farthest retained local candidate outside the winner's measured contour that explains
    /// exactly the same events with the same flights at equal or better comparable evidence.
    /// Its position is diagnostic: an unrefined start might still converge to the winner.
    pub fn competing_trace_position(&self) -> Option<(f64, &'static str)> {
        let contour = self.refine.as_ref()?;
        let (top, others) = self.candidates.split_first()?;
        // Both scores and their stages must be known. A real refined winner always keeps this.
        top.fine_score?;
        others
            .iter()
            .filter_map(|candidate| {
                // When both were refined, compare their final scores and positions. In the
                // mixed case the challenger still has its original assignments and fine position.
                if candidate.fine_score.is_none() && top.fine_assignment_changed {
                    return None;
                }
                let (leader, rival, stage) = compared_scores(top, candidate);
                if !leader.is_finite() || !rival.is_finite() || rival < leader
                    || !same_assignments(top, candidate)
                {
                    return None;
                }
                let distance = haversine_m(contour.lat, contour.lon, candidate.lat, candidate.lon);
                // More distant places are already tested as distinct rivals by the margin gate.
                (distance > contour.radius_m && distance <= DISTINCT_PLACE_M).then_some((distance, stage))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Test the reported gap against a confidence threshold only when no comparison-budget
    /// cut was recorded. An unchecked rival can increase its score, so an incomplete search's
    /// measured gap is only an upper bound. This does not calibrate searching many events.
    pub fn margin_passes(&self, minimum_nats: f64) -> bool {
        if self.candidates.is_empty() || !self.funnel.truncated.is_empty() {
            return false;
        }
        match self.margin.get("margin_nats") {
            Some(serde_json::Value::Null) => true,
            Some(value) => value.as_f64().is_some_and(|margin| margin >= minimum_nats),
            None => false,
        }
    }
}

/// Exact evaluation of an observer point for a set of (event, track) assignments with a joint
/// clock. Returns per-event matches and the joint clock.
struct PointEval {
    t_s: f64,
    chis: Vec<TraceFit>,
    cpas: Vec<crate::track::Cpa>,
    props: Vec<Prop>,
    total: f64,
}

fn fine_trace_fits(chis: &[TraceFit], kappa: f64) -> bool {
    !chis
        .iter()
        .any(|fit| fit.chi.is_nan() || fit.chi > kappa || fit.cov < MIN_TRACE_COVERAGE)
}

// A lower weighted loss can sacrifice one aircraft. Only eligible points may
// own the fine grid; preserve the original strict comparison and tie order.
fn fine_point_is_better(point: &PointEval, incumbent: Option<&PointEval>, kappa: f64) -> bool {
    fine_trace_fits(&point.chis, kappa) && incumbent.is_none_or(|best| point.total < best.total)
}

/// How far past its distance and speed gates a hypothesis, or a refined locating match, may sit.
/// The gates bound the search; the trace fit is what scores a match. Refinement profiles the fit
/// without gates, so its minimum can land just past a bound that a nearby grid cell passed.
const LOCATING_GATE_SLACK: f64 = 0.05;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PointGates {
    Off,
    All,
    // A failed fine grid may explore the existing quick-check geometry envelope;
    // candidate acceptance still requires the exact fitted speed/range intervals.
    QuickGeometry,
}

/// Compare one physical CPA in the still-air coordinates of the measured curve.
fn gates_ok(ev: &SearchEvent, cpa: &crate::track::Cpa, prop: &Prop, slack: f64) -> bool {
    if !cpa.interior {
        return false;
    }
    if prop.w == [0.0; 3] {
        // Keep the established calm-air arithmetic and boundary comparisons exactly.
        let lam = prop.c / ev.c_fit;
        return cpa.d >= ev.d_gate[0] * lam * (1.0 - slack)
            && cpa.d <= ev.d_gate[1] * lam * (1.0 + slack)
            && cpa.speed >= ev.v_gate[0] * lam * (1.0 - slack)
            && cpa.speed <= ev.v_gate[1] * lam * (1.0 + slack);
    }
    let Some((speed, distance)) = prop.fit_geometry(cpa.rv, cpa.vel, ev.c_fit) else {
        return false;
    };
    distance >= ev.d_gate[0] * (1.0 - slack)
        && distance <= ev.d_gate[1] * (1.0 + slack)
        && speed >= ev.v_gate[0] * (1.0 - slack)
        && speed <= ev.v_gate[1] * (1.0 + slack)
}

#[allow(clippy::too_many_arguments)]
fn eval_point(
    o: &Obs,
    assign: &[(usize, u32, f64)],
    evs: &[SearchEvent],
    tracks: &[TrackModel],
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    region_ok: bool,
    gates: bool,
    quick: bool,
) -> Option<PointEval> {
    let gates = if gates {
        PointGates::All
    } else {
        PointGates::Off
    };
    eval_point_weighted(
        o, assign, evs, tracks, p, atmo, region_ok, gates, quick, None, false,
    )
}

/// Profile the shared recording clock with the same fixed event weights used to compare
/// observer positions. `None` preserves the uncalibrated search objective exactly.
#[allow(clippy::too_many_arguments)]
fn eval_point_weighted(
    o: &Obs,
    assign: &[(usize, u32, f64)],
    evs: &[SearchEvent],
    tracks: &[TrackModel],
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    region_ok: bool,
    gates: PointGates,
    quick: bool,
    weights: Option<&[f64]>,
    keep_rejected_fit: bool,
) -> Option<PointEval> {
    debug_assert!(weights.is_none_or(|w| w.len() == assign.len()));
    if !region_ok || p.start_lo.is_nan() || p.start_hi.is_nan() || p.start_lo > p.start_hi {
        return None;
    }
    let x = o.x;
    let mut cpas = Vec::with_capacity(assign.len());
    let mut props = Vec::with_capacity(assign.len());
    let mut ts_imp = Vec::with_capacity(assign.len());
    for &(ei, ti, te_guess) in assign {
        let ev = &evs[ei];
        let tr = &tracks[ti as usize];
        let cpa = tr.cpa_nearest_time(x, te_guess, 150.0)?;
        let prop = prop_for(atmo, o, tr, cpa.t_e);
        let slack = if quick || gates == PointGates::QuickGeometry {
            0.12
        } else {
            0.0
        };
        if gates != PointGates::Off
            && (!gates_ok(ev, &cpa, &prop, slack) || tr.gap_at(cpa.t_e) > p.max_gap_s)
        {
            return None;
        }
        let ts = cpa.t_r_fit_p(&prop) - ev.t_rec;
        if !ts.is_finite() {
            return None;
        }
        ts_imp.push(ts);
        cpas.push(cpa);
        props.push(prop);
    }
    // joint clock window: every event's implied start within its tolerance
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    for (k, &(ei, _, _)) in assign.iter().enumerate() {
        lo = lo.max(ts_imp[k] - evs[ei].t_tol - 1.0);
        hi = hi.min(ts_imp[k] + evs[ei].t_tol + 1.0);
    }
    lo = lo.max(p.start_lo - 1.0);
    hi = hi.min(p.start_hi + 1.0);
    if gates != PointGates::Off && hi < lo {
        return None;
    }
    if hi < lo {
        // A contour may relax event geometry and clock gates, but not the recording-start
        // prior. Otherwise parallel flights can trade position for an off-prior clock.
        // Center inside the prior first so a disjoint fallback still has finite support.
        let m = (ts_imp.iter().sum::<f64>() / ts_imp.len() as f64)
            .max(p.start_lo - 1.0)
            .min(p.start_hi + 1.0);
        lo = (m - 5.0).max(p.start_lo - 1.0);
        hi = (m + 5.0).min(p.start_hi + 1.0);
        if !lo.is_finite() || !hi.is_finite() {
            return None;
        }
    }
    // ratio curves on a reception-time grid (warm-started emission solves); the quick check uses
    // the coarse 40-point trace subset and a 0.5 s grid
    let gdt = if quick { 0.5 } else { 0.2 };
    let grids: Vec<RatioGrid> = assign
        .iter()
        .enumerate()
        .map(|(k, &(ei, ti, _))| {
            let ev = &evs[ei];
            let tt = if quick { &ev.q_t } else { &ev.tr_t };
            let (a, b) = (tt[0], tt[tt.len() - 1]);
            RatioGrid::build(
                &tracks[ti as usize],
                x,
                &props[k],
                lo + a - 1.0,
                hi + b + 1.0,
                gdt,
                p.max_gap_s,
            )
        })
        .collect();
    let mut scratch = TraceScratch::default();
    let mut chis = Vec::with_capacity(assign.len());
    let mut last_profile = None;
    let mut cost = |t_s: f64, full_trace: bool| -> (f64, bool) {
        let mut tot = 0.0;
        chis.clear();
        for (k, &(ei, _, _)) in assign.iter().enumerate() {
            let ev = &evs[ei];
            let g = &grids[k];
            let r = if quick && !full_trace {
                trace_chi(
                    &ev.q_t,
                    &ev.q_f,
                    &|tu| g.at(tu),
                    t_s,
                    ev,
                    props[k].source_tone_scale(cpas[k].vel),
                    ev.sigma_hz.max(0.6),
                    p.cap_sigma,
                    false,
                    &mut scratch,
                )
            } else {
                trace_chi(
                    &ev.tr_t,
                    &ev.tr_f,
                    &|tu| g.at(tu),
                    t_s,
                    ev,
                    props[k].source_tone_scale(cpas[k].vel),
                    ev.sigma_hz,
                    p.cap_sigma,
                    true,
                    &mut scratch,
                )
            };
            tot += ev.n_eff * r.chi * weights.map_or(1.0, |w| w[k]);
            chis.push(r);
        }
        let eligible = fine_trace_fits(&chis, p.kappa);
        last_profile = Some((t_s, tot));
        (tot, eligible)
    };
    let profiled = if gates != PointGates::Off && !quick {
        profile_valid_clock_seeded(lo, hi, &ts_imp, |ts| cost(ts, true))
    } else if !quick {
        profile_clock_seeded(lo, hi, &ts_imp, |ts| cost(ts, true).0)
    } else {
        let coverage = std::cell::OnceCell::new();
        profile_quick_clock_with_support(lo, hi, &ts_imp, cost, |clock| {
            let possible = coverage.get_or_init(|| {
                assign
                    .iter()
                    .enumerate()
                    .map(|(k, &(ei, _, _))| trace_coverage_possible(&grids[k], &evs[ei].tr_t))
                    .collect::<Vec<_>>()
            });
            assign.iter().enumerate().all(|(k, &(ei, _, _))| {
                if !possible[k](clock) {
                    return false;
                }
                let times = &evs[ei].tr_t;
                let mut covered = 0;
                for &t in times {
                    if grids[k].at(clock + t).is_finite() {
                        covered += 1;
                        if covered >= 5
                            && covered as f64 / times.len() as f64 >= MIN_TRACE_COVERAGE
                        {
                            return true;
                        }
                    }
                }
                false
            })
        })
    };
    // A failed fine-grid trace fit still supplies an exact objective for looking
    // between grid nodes. Its geometry, coverage, clock and observations stay intact;
    // only the fine-grid caller may retain it, and it must reapply the trace gates
    // before accepting a candidate. Ordinary callers keep their previous refusal.
    let (bt, total) = profiled.or(if keep_rejected_fit {
        last_profile
    } else {
        None
    })?;
    Some(PointEval {
        t_s: bt,
        chis,
        cpas,
        props,
        total,
    })
}

/// Keep every successful quick scan and established full-trace proposal unchanged.
/// When those fail, a permitted clock can still lie between the CPA seeds, endpoints
/// and midpoint. Reuse the fine scorer's bounded quarter-second clock survey, with
/// its existing 400-interval cap. The exact support screen prevents full trace fits
/// unless every assigned event can meet the same five-point and 60% coverage gates.
/// This is an additional clock search within one already counted joined seed.
fn profile_quick_clock_with_support(
    lo: f64,
    hi: f64,
    seeds: &[f64],
    mut cost: impl FnMut(f64, bool) -> (f64, bool),
    mut supported: impl FnMut(f64) -> bool,
) -> Option<(f64, f64)> {
    if !lo.is_finite() || !hi.is_finite() || lo > hi || !(hi - lo).is_finite() {
        return None;
    }
    if let Some(original) = profile_quick_clock(lo, hi, seeds, &mut cost) {
        return Some(original);
    }
    profile_valid_clock(lo, hi, |clock| {
        if supported(clock) {
            cost(clock, true)
        } else {
            (f64::INFINITY, false)
        }
    })
}

/// Time-uniform quick subsampling can leave fewer than five supported observations
/// from a dense ridge that the full trace still covers. Preserve every scorable
/// quick scan and successful physical CPA seed. Only after both fail, try the
/// original clock interval's endpoints and midpoint with the same full-trace gates.
/// An uncertain fitted centre outside the recording prior cannot rule out those
/// supported clocks. This adds at most three full fits and restores the winner.
fn profile_quick_clock(
    lo: f64,
    hi: f64,
    seeds: &[f64],
    mut cost: impl FnMut(f64, bool) -> (f64, bool),
) -> Option<(f64, f64)> {
    if !lo.is_finite() || !hi.is_finite() || lo > hi || !(hi - lo).is_finite() {
        return None;
    }
    let original = profile_clock(lo, hi, true, |t| cost(t, false).0);
    if original.is_some() {
        return original;
    }
    let mut best: Option<(f64, f64)> = None;
    for (i, &seed) in seeds.iter().enumerate() {
        if !seed.is_finite() || seed < lo || seed > hi || seeds[..i].contains(&seed) {
            continue;
        }
        let (value, valid) = cost(seed, true);
        if valid && value.is_finite() && best.is_none_or(|old| value < old.1) {
            best = Some((seed, value));
        }
    }
    if best.is_none() {
        let fallback = [lo, lo + 0.5 * (hi - lo), hi];
        for (i, &clock) in fallback.iter().enumerate() {
            if seeds.contains(&clock) || fallback[..i].contains(&clock) {
                continue;
            }
            let (value, valid) = cost(clock, true);
            if valid && value.is_finite() && best.is_none_or(|old| value < old.1) {
                best = Some((clock, value));
            }
        }
    }
    let (clock, _) = best?;
    let (value, valid) = cost(clock, true);
    (valid && value.is_finite()).then_some((clock, value))
}

/// Scan the shared recording clock, then polish its best interval. The last objective
/// evaluation is always at the returned clock, so callers retain that clock's trace fits.
fn profile_clock(
    lo: f64,
    hi: f64,
    quick: bool,
    mut cost: impl FnMut(f64) -> f64,
) -> Option<(f64, f64)> {
    let step = if quick { 1.0 } else { 0.25 };
    let n = (((hi - lo) / step).ceil() as usize).clamp(1, 400);
    let (mut bt, mut bc) = (lo, f64::INFINITY);
    for k in 0..=n {
        let ts = lo + (hi - lo) * k as f64 / n as f64;
        let c0 = cost(ts);
        if c0 < bc {
            bc = c0;
            bt = ts;
        }
    }
    if !bc.is_finite() {
        return None;
    }
    if !quick {
        // The scan cap widens its actual spacing on uncertain clocks. Polish the whole
        // neighbouring interval; using the nominal step leaves its best clock unreachable.
        // Narrow windows keep their original bracket and evaluation sequence exactly.
        let polish_half = step.max((hi - lo) / n as f64);
        let (mut a, mut b) = ((bt - polish_half).max(lo), (bt + polish_half).min(hi));
        let gr = 0.618_033_988_749_895;
        let (mut c1, mut c2) = (b - gr * (b - a), a + gr * (b - a));
        let (mut f1, mut f2) = (cost(c1), cost(c2));
        while b - a > 0.01 {
            if f1 < f2 {
                b = c2;
                c2 = c1;
                f2 = f1;
                c1 = b - gr * (b - a);
                f1 = cost(c1);
            } else {
                a = c1;
                c1 = c2;
                f1 = f2;
                c2 = a + gr * (b - a);
                f2 = cost(c2);
            }
        }
        let tm = 0.5 * (a + b);
        if cost(tm) < bc {
            bt = tm;
        }
    }
    Some((bt, cost(bt)))
}

/// Preserve an eligible original clock minimum. Otherwise recover the best eligible
/// clock already examined, then polish only its neighboring scan interval. A failed
/// minimum cannot erase a sampled clock that explains every assigned event.
fn profile_valid_clock(
    lo: f64,
    hi: f64,
    mut cost: impl FnMut(f64) -> (f64, bool),
) -> Option<(f64, f64)> {
    let mut kept: Option<(f64, f64)> = None;
    let mut winner_valid = false;
    let original = profile_clock(lo, hi, false, |t| {
        let (value, valid) = cost(t);
        winner_valid = valid;
        if valid && value.is_finite() && kept.is_none_or(|b| value < b.1) {
            kept = Some((t, value));
        }
        value
    })?;
    if winner_valid {
        return Some(original);
    }
    let mut best = kept?;
    // Match the original full profile's scan spacing, including its 400-step cap.
    // Invalid-only windows stop above without another evaluation or broad rescan.
    let step = 0.25;
    let n = (((hi - lo) / step).ceil() as usize).clamp(1, 400);
    let half = step.max((hi - lo) / n as f64);
    if let Some(polished) = profile_clock(
        (best.0 - half).max(lo),
        (best.0 + half).min(hi),
        false,
        |t| {
            let (value, valid) = cost(t);
            if valid { value } else { f64::INFINITY }
        },
    ) && polished.1 < best.1
    {
        best = polished;
    }
    // The caller retains the last clock's trace fits, even if local polishing failed.
    let (value, valid) = cost(best.0);
    valid.then_some((best.0, value))
}

/// Regular samples can miss a compact pass's accepted clock basin or a narrow
/// overlap in two tracks' coverage. Capped residuals may favor an invalid plateau.
/// Preserve every original success; only a failed coarse scan tries the exact
/// recording clocks implied by its assigned physical CPAs. Preserve successful
/// exact-seed recovery before searching a finite rejected seed's scan-cell neighborhood:
/// uncertain fitted CPA centres need not individually explain the other events.
/// After those paths fail, an infinite-cost seed gets the same bounded retry: its
/// own clock may lack joint archive support while a neighboring clock retains it.
fn profile_valid_clock_seeded(
    lo: f64,
    hi: f64,
    seeds: &[f64],
    mut cost: impl FnMut(f64) -> (f64, bool),
) -> Option<(f64, f64)> {
    let mut last = None;
    let original = profile_valid_clock(lo, hi, |t| {
        last = Some(t);
        cost(t)
    });
    if original.is_some() {
        return original;
    }
    let n = (((hi - lo) / 0.25).ceil() as usize).clamp(1, 400);
    let half = (hi - lo) / n as f64;
    if !half.is_finite() || half <= 0.0 {
        return None;
    }
    let restore = last?;
    let mut tried = false;
    let mut best: Option<(f64, f64)> = None;
    let mut rejected = Vec::new();
    let mut unscorable = Vec::new();
    for (i, &seed) in seeds.iter().enumerate() {
        if !seed.is_finite() || seed < lo || seed > hi || seeds[..i].contains(&seed) {
            continue;
        }
        tried = true;
        let (value, valid) = cost(seed);
        if !valid || !value.is_finite() {
            if value.is_finite() {
                rejected.push(seed);
            } else if value == f64::INFINITY {
                unscorable.push(seed);
            }
            continue;
        }
        // Keep the observed seed itself: local scan nodes need not land on it,
        // and the capped objective need not be unimodal even within this cell.
        let mut candidate = (seed, value);
        if let Some(polished) =
            profile_valid_clock((seed - half).max(lo), (seed + half).min(hi), &mut cost)
            && polished.1 < candidate.1
        {
            candidate = polished;
        }
        if best.is_none_or(|old| candidate.1 < old.1) {
            best = Some(candidate);
        }
    }
    for pending in [&rejected, &unscorable] {
        if best.is_some() {
            break;
        }
        // An admitted CPA-time interval can put its fitted centre beside the joint
        // trace minimum. Missing support at the seed also cannot reject its whole
        // neighborhood. Preserve every finite-cost recovery before trying those
        // unscorable seeds, with the same scan-cell bounds and acceptance gates.
        for &seed in pending {
            if let Some(candidate) =
                profile_valid_clock((seed - half).max(lo), (seed + half).min(hi), &mut cost)
                && best.is_none_or(|old| candidate.1 < old.1)
            {
                best = Some(candidate);
            }
        }
    }
    if let Some((clock, _)) = best {
        let (value, valid) = cost(clock);
        if valid && value.is_finite() {
            return Some((clock, value));
        }
    }
    if tried {
        // Fine-grid recovery can retain the last rejected objective as a spatial
        // seed. An unsuccessful clock retry must leave that original point intact.
        cost(restore);
    }
    None
}

/// Refine broad clocks against the same unconstrained weighted objective as the
/// contour. A physical CPA seed's uncertain centre cannot reject a better clock
/// in its scan-cell neighborhood. Only a strict improvement replaces the original
/// minimum; no fine-grid acceptance gates are introduced. Missing support at the
/// seed gets a bounded retry after the existing finite-seed recoveries fail.
fn profile_clock_seeded(
    lo: f64,
    hi: f64,
    seeds: &[f64],
    mut cost: impl FnMut(f64) -> f64,
) -> Option<(f64, f64)> {
    let mut last = None;
    let original = profile_clock(lo, hi, false, |t| {
        last = Some(t);
        cost(t)
    });
    let n = (((hi - lo) / 0.25).ceil() as usize).clamp(1, 400);
    let half = (hi - lo) / n as f64;
    if !half.is_finite() || half <= 0.25 {
        return original;
    }
    let restore = last?;
    let original_cost = original.map_or(f64::INFINITY, |best| best.1);
    let mut best = original;
    let mut tried = false;
    let mut unscorable = Vec::new();
    for (i, &seed) in seeds.iter().enumerate() {
        if !seed.is_finite() || seed < lo || seed > hi || seeds[..i].contains(&seed) {
            continue;
        }
        tried = true;
        let value = cost(seed);
        if !value.is_finite() {
            if value == f64::INFINITY {
                unscorable.push(seed);
            }
            continue;
        }
        // An uncertain fitted centre can score worse than the original minimum
        // while its bounded neighborhood contains the shared physical clock.
        // Compare the polished proposal, retaining the exact seed as a candidate.
        let mut candidate = (seed, value);
        if let Some(polished) = profile_clock(
            (seed - half).max(lo),
            (seed + half).min(hi),
            false,
            &mut cost,
        ) && polished.1 < candidate.1
        {
            candidate = polished;
        }
        if best.is_none_or(|old| candidate.1 < old.1) {
            best = Some(candidate);
        }
    }
    if best == original {
        // A fine-grid clock recovered beside an unsupported fitted centre must
        // also remain available to the weighted contour. Preserve every old
        // finite-seed improvement before trying these same scan-cell bounds.
        for seed in unscorable {
            if let Some(candidate) = profile_clock(
                (seed - half).max(lo),
                (seed + half).min(hi),
                false,
                &mut cost,
            ) && best.is_none_or(|old| candidate.1 < old.1)
            {
                best = Some(candidate);
            }
        }
    }
    if best != original
        && let Some((clock, _)) = best
    {
        let value = cost(clock);
        if value.is_finite() && value < original_cost {
            return Some((clock, value));
        }
    }
    if tried {
        cost(restore);
    }
    original
}

fn engine_str(tr: &TrackModel) -> String {
    tr.engine.as_str().to_string()
}

fn make_match(
    ev: &SearchEvent,
    tr: &TrackModel,
    cpa: &crate::track::Cpa,
    chi: TraceFit,
    prop: &Prop,
    role: &str,
) -> EventMatch {
    let ((_, _, alt), _) = tr.geo_at(cpa.t_e);
    EventMatch {
        event: ev.id.clone(),
        flight: tr.key.clone(),
        icao: tr.icao.clone(),
        reg: tr.reg.clone(),
        typ: tr.typ.clone(),
        engine: engine_str(tr),
        d: cpa.d,
        speed: cpa.speed,
        alt_m: alt,
        t_cpa_heard_utc: cpa.t_r_p(prop),
        t_cpa_emitted_utc: (prop.w != [0.0; 3]).then_some(cpa.t_e),
        c_path: prop.c,
        wind_along: dot(prop.w, cpa.vel) / cpa.speed.max(1.0),
        misfit_event: ev.misfit,
        f0: chi.f0,
        f0_change: chi.brk,
        chi: chi.chi,
        rms_hz: chi.rms,
        coverage: chi.cov,
        role: role.into(),
        dt_free: None,
        nats: 0.0,
        trace_nats: 0.0,
        core: false,
        core_basis: CoreBasis::Unspecified,
    }
}

/// Fine 2-D grid of observer points around (lat, lon).
fn local_grid(lat: f64, lon: f64, half: f64, step: f64) -> Vec<(f64, f64, f64, f64)> {
    let enu = Enu::new(lat, lon, 0.0);
    let n = (half / step).round() as i64;
    let mut v = Vec::with_capacity(((2 * n + 1) * (2 * n + 1)) as usize);
    for iy in -n..=n {
        for ix in -n..=n {
            let (de, dn) = (ix as f64 * step, iy as f64 * step);
            let (la, lo, _) = enu.to_geodetic([de, dn, 0.0]);
            v.push((la, lo, de, dn));
        }
    }
    v
}

/// All CPAs of `tr` with observer `x` within [ta, tb] (emission time), closer than `dmax`.
fn cpas_in(tr: &TrackModel, x: V3, ta: f64, tb: f64, dmax: f64) -> Vec<crate::track::Cpa> {
    let (a, b) = (ta.max(tr.t0()), tb.min(tr.t1()));
    let mut out = Vec::new();
    if b <= a {
        return out;
    }
    let step = 5.0;
    let n = ((b - a) / step).ceil() as usize;
    let dist = |t: f64| norm(sub(tr.pos_at(t), x));
    let mut prev = (dist(a), dist(a + step.min(b - a)));
    for k in 1..n {
        let t = a + (k + 1) as f64 * step;
        let dk = dist(t.min(b));
        if prev.1 <= prev.0
            && prev.1 <= dk
            && prev.1 < dmax + 2000.0
            && let Some(cpa) = tr.cpa_near(x, a + k as f64 * step, 2.0 * step)
            && cpa.d <= dmax
            && !out
                .iter()
                .any(|o: &crate::track::Cpa| (o.t_e - cpa.t_e).abs() < 30.0)
        {
            out.push(cpa);
        }
        prev = (prev.1, dk);
    }
    out
}

/// Chance-match calibration of one event: how surprising a match is.
#[derive(Clone, Debug, Default, Serialize)]
pub struct EventNull {
    pub event: String,
    /// Hypotheses (flight, place, clock) consistent with the event's gates over the region.
    pub cloud: usize,
    /// -ln P(a random place and clock in the search space passes the event's gates with some
    /// flight), nats.
    pub gate_nats: f64,
    /// Trace chi of random gate-passing (flight, place, clock) samples (each with its own best
    /// clock and the best of 9 nearby places), sorted.
    #[serde(skip)]
    pub chi_null: Vec<f64>,
    pub n_null: usize,
    pub chi_null_p05: f64,
    pub chi_null_median: f64,
}

/// How far the fitted lower tail may reach past the empirical null's own resolution, ln(n+1):
/// ln(1000), three orders of magnitude. The log-normal is fitted to two quantiles only. When the
/// median and the 5 % quantile sit close together its spread is tiny, and a chance match a few
/// times below every sample was given the full 25 nats: on a development recording's decoy clock,
/// one chance flight at chi 1.05 against a null with median 8.88 and 5 % quantile 6.56 (n 315)
/// out-scored the true clock, and a wrong-date run carried 21.7 to 24.2 such nats on every build.
pub const NULL_TAIL_EXTRA_NATS: f64 = 6.907_755_278_982_137;

impl EventNull {
    /// -ln P(chance chi <= chi | gates), from the empirical null (bounded by ln(n+1)).
    /// Below the 5 % quantile the empirical CDF is too coarse (a match far better than every
    /// chance sample would cap at ln(n+1)), so the lower tail is log-normal, fitted to the null's
    /// median and 5 % quantile, and reaches at most `NULL_TAIL_EXTRA_NATS` past ln(n+1).
    pub fn trace_nats(&self, chi: f64) -> f64 {
        self.trace_evidence(chi).0
    }

    fn trace_evidence(&self, chi: f64) -> (f64, CoreBasis) {
        let n = self.chi_null.len();
        if n < MIN_NULL_SAMPLES {
            return (0.0, CoreBasis::SmallNullFit);
        }
        if !chi.is_finite() {
            return (0.0, CoreBasis::NotCore);
        }
        let k = self.chi_null.partition_point(|&c| c <= chi);
        let emp = (k as f64 + 0.5) / (n as f64 + 1.0);
        let (med, p05) = (self.chi_null_median.max(1e-6), self.chi_null_p05.max(1e-6));
        let p = if chi < p05 && med > p05 {
            let (mu, sd) = (med.ln(), (med.ln() - p05.ln()) / 1.6449);
            normal_cdf((chi.max(1e-9).ln() - mu) / sd).min(emp)
        } else {
            emp
        };
        let reach = ((n + 1) as f64).ln() + NULL_TAIL_EXTRA_NATS;
        let score = (-p.max(1e-300).ln()).min(reach).min(25.0);
        let basis = if p < emp { CoreBasis::FittedTraceTail } else { CoreBasis::EmpiricalTrace };
        (score, basis)
    }
    pub fn nats(&self, chi: f64) -> f64 {
        self.gate_nats + self.trace_nats(chi)
    }
}

#[allow(clippy::too_many_arguments)]
fn calibrate(
    ev: &SearchEvent,
    set: &HypSet,
    tracks: &[TrackModel],
    p: &SearchParams,
    frame: &Frame,
    dem: &dyn Elevation,
    atmo: &dyn Atmosphere,
    t_base: f64,
) -> EventNull {
    let area = (p.region.area_km2() * 1e6).max(1e6);
    let t_span = (p.start_hi - p.start_lo).max(60.0) + 2.0 * ev.t_tol;
    let cell = p.along_step_m * p.cross_step_m * 2.0 * (ev.t_tol + 1.0);
    let p_gate = ((set.count.max(1)) as f64 * cell / (area * t_span)).min(1.0);
    let last = ev.tr_t.len() - 1;
    let w = ev.t_tol + 1.0;
    let off = 0.5 * p.cross_step_m;
    let mut chi_null: Vec<f64> = set
        .sample
        .par_iter()
        .filter_map(|h| {
            let (la0, lo0) = frame.latlon(h.e as f64, h.n as f64);
            let enu = Enu::new(la0, lo0, 0.0);
            let tr = &tracks[h.trk as usize];
            let mut best = f64::INFINITY;
            let mut scratch = TraceScratch::default();
            for (de, dn) in [
                (0.0, 0.0),
                (off, 0.0),
                (-off, 0.0),
                (0.0, off),
                (0.0, -off),
                (off, off),
                (off, -off),
                (-off, off),
                (-off, -off),
            ] {
                let (la, lo, _) = enu.to_geodetic([de, dn, 0.0]);
                let o = observer(la, lo, dem);
                let Some(cpa) = tr.cpa_nearest_time(o.x, h.t_e as f64 + t_base, 60.0) else {
                    continue;
                };
                let prop = prop_for(atmo, &o, tr, cpa.t_e);
                if !gates_ok(ev, &cpa, &prop, LOCATING_GATE_SLACK) {
                    continue;
                }
                let ts0 = cpa.t_r_fit_p(&prop) - ev.t_rec;
                if !ts0.is_finite() {
                    continue;
                }
                let g = RatioGrid::build(
                    tr,
                    o.x,
                    &prop,
                    ts0 - w + ev.tr_t[0] - 1.0,
                    ts0 + w + ev.tr_t[last] + 1.0,
                    0.2,
                    p.max_gap_s,
                );
                supported_calibration_clocks(&g, &ev.tr_t, ts0 - w, ts0 + w, |ts| {
                    let r = trace_chi(
                        &ev.tr_t,
                        &ev.tr_f,
                        &|tu| g.at(tu),
                        ts,
                        ev,
                        prop.source_tone_scale(cpa.vel),
                        ev.sigma_hz,
                        p.cap_sigma,
                        true,
                        &mut scratch,
                    );
                    if r.cov >= MIN_TRACE_COVERAGE {
                        best = best.min(r.chi);
                    }
                });
            }
            best.is_finite().then_some(best)
        })
        .collect();
    chi_null.sort_by(|a, b| a.total_cmp(b));
    let q = |f: f64| {
        if chi_null.is_empty() {
            f64::NAN
        } else {
            chi_null[((chi_null.len() - 1) as f64 * f) as usize]
        }
    };
    EventNull {
        event: ev.id.clone(),
        cloud: set.count,
        gate_nats: -p_gate.ln(),
        n_null: chi_null.len(),
        chi_null_p05: q(0.05),
        chi_null_median: q(0.5),
        chi_null,
    }
}

pub struct SearchInputs<'a> {
    pub events: Vec<SearchEvent>,
    pub tracks: &'a [TrackModel],
    /// Recording-clock times of every detection (any strength): used to decide whether a close
    /// pass would have gone unheard.
    pub heard_times: Vec<f64>,
    pub coarse_dem: &'a dyn Elevation,
    pub fine_dem: &'a dyn Elevation,
    pub atmo: &'a dyn Atmosphere,
}

/// Score weight of an event: a fit flagged as model misfit (RPM change, contamination)
/// constrains less and is easier to match by chance.
fn ev_weight(ev: &SearchEvent) -> f64 {
    if ev.misfit { 0.5 } else { 1.0 }
}

/// Track indices sorted by start time, with conservative spatial bounds built once for
/// the immutable catalogue. A possible box hit still needs the unchanged exact CPA checks.
struct TimeIndex {
    by_t0: Vec<(f64, f64, u32)>,
    max_len: f64,
    /// Latest endpoint in each start-ordered prefix. A long later track must not
    /// make every earlier short-window query revisit already expired tracks.
    prefix_t1: Vec<f64>,
    bounds: Vec<Option<TrackBounds>>,
    /// Certified maximum sound speed for a provider with no wind anywhere.
    /// Cache once: gridded providers may inspect every weather column to certify it.
    calm_c_max: Option<f64>,
}

impl TimeIndex {
    fn new(tracks: &[TrackModel]) -> Self {
        let mut by_t0: Vec<(f64, f64, u32)> = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.t0(), t.t1(), i as u32))
            .collect();
        by_t0.sort_by(|a, b| a.0.total_cmp(&b.0));
        let max_len = by_t0.iter().map(|t| t.1 - t.0).fold(0.0, f64::max);
        let mut end = f64::NEG_INFINITY;
        let prefix_t1 = by_t0
            .iter()
            .map(|t| {
                // max ignores NaN endpoints, which the original end-time filter
                // also rejects. Infinite endpoints retain their usual comparisons.
                end = end.max(t.1);
                end
            })
            .collect();
        Self {
            by_t0,
            max_len,
            prefix_t1,
            bounds: tracks.iter().map(TrackModel::bounds).collect(),
            calm_c_max: None,
        }
    }

    /// The certificate belongs to the same provider used by every confirmation call.
    fn with_atmosphere(tracks: &[TrackModel], atmo: &dyn Atmosphere) -> Self {
        let mut index = Self::new(tracks);
        index.calm_c_max = atmo.medium_bounds().and_then(|b| {
            (b.c[0] > 0.0
                && b.c[0].is_finite()
                && b.c[1] >= b.c[0]
                && b.c[1].is_finite()
                && b.wind_max == 0.0)
                .then_some(b.c[1])
        });
        index
    }

    fn confirmer_reach(&self, ev: &SearchEvent, ordinary_still_air: bool) -> f64 {
        if ordinary_still_air {
            return 1.15 * ev.d_gate[1];
        }
        let Some(c_max) = self.calm_c_max else {
            return f64::INFINITY;
        };
        if !(ev.c_fit > 0.0
            && ev.c_fit.is_finite()
            && ev.d_gate[1] >= 0.0
            && ev.d_gate[1].is_finite())
        {
            return f64::INFINITY;
        }
        // In calm air the exact gate compares the physical CPA range to
        // d_gate[1] * (c / c_fit), even when temperature varies. Round both
        // operations outward. Wind gates use a perpendicular tangent range;
        // without a stationarity certificate that is not a bound on cpa.d.
        let reach = (ev.d_gate[1] * (c_max / ev.c_fit).next_up()).next_up();
        if reach.is_finite() {
            reach
        } else {
            f64::INFINITY
        }
    }

    /// Tracks overlapping [a, b].
    fn overlapping(&self, a: f64, b: f64) -> impl Iterator<Item = u32> + '_ {
        let lo = self.by_t0.partition_point(|t| t.0 < a - self.max_len);
        let hi = self.by_t0.partition_point(|t| t.0 <= b);
        // Every endpoint in the discarded prefix is below a. Preserve the old
        // lower bound and restrict this additional search to its original end,
        // including malformed spans or nonfinite query bounds.
        let lo = lo.max(self.prefix_t1[..hi].partition_point(|&end| end < a));
        self.by_t0[lo..hi]
            .iter()
            .filter(move |t| t.1 >= a)
            .map(|t| t.2)
    }

    /// Time-overlapping tracks whose complete interpolated path might reach the observer.
    /// Keep the original order, and fail open when a track has no valid spatial bound.
    fn overlapping_near(
        &self,
        a: f64,
        b: f64,
        x: V3,
        reach: f64,
    ) -> impl Iterator<Item = u32> + '_ {
        self.overlapping(a, b).filter(move |&ti| {
            self.bounds[ti as usize].is_none_or(|bounds| bounds.may_reach(x, reach))
        })
    }
}

// Per observer, not per search. An overflow keeps the complete streaming scan, so these
// storage limits cannot remove a flight or spend any comparison budget.
const CONFIRM_CACHE_TRACKS: usize = 4096;
const CONFIRM_CACHE_CPAS: usize = 16_384;

/// Full-track closest approaches depend only on the observer and immutable trajectories.
/// Real-weather confirmation revisits them for every event; retain bounded geometry while
/// continuing to evaluate each event's atmosphere, gates, exclusions and trace independently.
struct ConfirmationGeometry<'a> {
    observer: &'a Obs,
    tracks: &'a [TrackModel],
    full: HashMap<u32, Vec<crate::track::Cpa>>,
    max_tracks: usize,
    remaining: usize,
}

impl<'a> ConfirmationGeometry<'a> {
    fn new(observer: &'a Obs, tracks: &'a [TrackModel]) -> Self {
        Self::with_limits(observer, tracks, CONFIRM_CACHE_TRACKS, CONFIRM_CACHE_CPAS)
    }

    fn with_limits(
        observer: &'a Obs,
        tracks: &'a [TrackModel],
        max_tracks: usize,
        max_cpas: usize,
    ) -> Self {
        Self {
            observer,
            tracks,
            full: HashMap::new(),
            max_tracks,
            remaining: max_cpas,
        }
    }

    /// A bounded time window keeps its original sampling phase and never uses this cache.
    /// On a full-track miss, collect at most the remaining allowance plus one. If it
    /// overflows, yield that prefix and resume the same original iterator without a cut.
    fn cpas(
        &mut self,
        ti: u32,
        window: Option<(f64, f64)>,
    ) -> impl Iterator<Item = crate::track::Cpa> + '_ {
        let tr = &self.tracks[ti as usize];
        let x = self.observer.x;
        let full = window.is_none();
        let cached = full && self.full.contains_key(&ti);
        let (lo, hi) = window.unwrap_or((tr.t0(), tr.t1()));
        let mut direct = (!cached).then(|| tr.local_cpas(x, lo, hi));
        let mut prefix = Vec::new();
        if full && !cached && self.full.len() < self.max_tracks {
            prefix.extend(
                direct
                    .as_mut()
                    .unwrap()
                    .by_ref()
                    .take(self.remaining.saturating_add(1)),
            );
            if prefix.len() <= self.remaining {
                self.remaining -= prefix.len();
                self.full.insert(ti, std::mem::take(&mut prefix));
                direct = None;
            }
        }
        let retained = full.then(|| self.full.get(&ti)).flatten();
        retained
            .into_iter()
            .flatten()
            .copied()
            .chain(prefix)
            .chain(direct.into_iter().flatten())
    }
}

/// Uncached reference for regression comparisons and existing focused confirmer tests.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn best_confirmer(
    o: &Obs,
    t_start: f64,
    ev: &SearchEvent,
    tracks: &[TrackModel],
    tix: &TimeIndex,
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    exclude: &[(u32, f64)],
) -> Option<(f64, EventMatch, u32)> {
    let mut geometry = ConfirmationGeometry::with_limits(o, tracks, 0, 0);
    best_confirmer_with_geometry(&mut geometry, t_start, ev, tix, p, atmo, exclude)
}

/// Best explanation of an event using this cache's fixed observer and the given recording clock.
fn best_confirmer_with_geometry(
    geometry: &mut ConfirmationGeometry<'_>,
    t_start: f64,
    ev: &SearchEvent,
    tix: &TimeIndex,
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    exclude: &[(u32, f64)],
) -> Option<(f64, EventMatch, u32)> {
    best_confirmer_with_clock_gate(geometry, t_start, ev, tix, p, atmo, exclude, false)
}

/// A retry after clock pruning uses the same catalogue and exact gates, but a
/// lower shared-clock loss cannot displace a match whose independent clock locks.
#[allow(clippy::too_many_arguments)]
fn best_confirmer_with_clock_gate(
    geometry: &mut ConfirmationGeometry<'_>,
    t_start: f64,
    ev: &SearchEvent,
    tix: &TimeIndex,
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    exclude: &[(u32, f64)],
    require_lock: bool,
) -> Option<(f64, EventMatch, u32)> {
    let best_chi = std::cell::Cell::new(None::<f64>);
    let mut best = None;
    visit_confirmers_with_clock_gate(
        geometry,
        t_start,
        ev,
        tix,
        p,
        atmo,
        exclude,
        require_lock,
        None,
        |chi| best_chi.get().is_none_or(|old| chi < old),
        |chi, matched, ti| {
            best_chi.set(Some(chi));
            best = Some((chi, matched, ti));
        },
    );
    best
}

/// Share exact match qualification between the ordinary running minimum and collision
/// recovery. An occupied-pass filter avoids rescoring the catalogue once per alternative.
#[allow(clippy::too_many_arguments)]
fn visit_confirmers_with_clock_gate(
    geometry: &mut ConfirmationGeometry<'_>,
    t_start: f64,
    ev: &SearchEvent,
    tix: &TimeIndex,
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    exclude: &[(u32, f64)],
    require_lock: bool,
    occupied: Option<&[(u32, f64)]>,
    mut consider: impl FnMut(f64) -> bool,
    mut visit: impl FnMut(f64, EventMatch, u32),
) {
    let (o, tracks) = (geometry.observer, geometry.tracks);
    let c = p.c;
    let t_heard = t_start + ev.t_rec;
    // A certified calm provider may scale the fitted range by its maximum sound
    // speed. Moving and unknown media keep the complete spatial scan.
    let ordinary_still_air = matching_still_air(ev, p, atmo);
    let reach = tix.confirmer_reach(ev, ordinary_still_air);
    // Fitting can leave a wide CPA-time profile even when its best curve passed measurement.
    // The exact timing gate permits that interval, so neither preliminary time query may
    // discard it. Preserve the established calm windows. In moving or undeclared media,
    // a fitted centre supplies no bound on geometric emission time; examine every retained
    // visit and let the same exact timing, geometry and trace gates decide.
    let earliest = t_heard - 1.2 * ev.d_gate[1] / c - ev.t_tol - 3.0;
    let latest = t_heard + ev.t_tol + 3.0;
    let (query_lo, query_hi) = if ordinary_still_air {
        (
            (t_heard - 1.2 * ev.d_gate[1] / c - 120.0).min(earliest),
            (t_heard + 30.0).max(latest),
        )
    } else {
        (f64::NEG_INFINITY, f64::INFINITY)
    };
    let mut scratch = TraceScratch::default();
    for ti in tix.overlapping_near(query_lo, query_hi, o.x, reach) {
        let tr = &tracks[ti as usize];
        if (p.tonal_only && !tr.engine.tonal())
            || occupied.is_some_and(|passes| !passes.iter().any(|&(used, _)| used == ti))
        {
            continue;
        }
        // Test every visit inside the permitted window: the closest pass may be at the wrong
        // recording time while a farther return explains this event. Keep one second of scan
        // support outside the new bounds because local_cpas rejects boundary minima (0.5 s).
        let guess = t_heard - 1.1 * ev.d_gate[1].min(12_000.0) / c * 0.5;
        let (scan_lo, scan_hi) = if ordinary_still_air {
            (
                (guess - 200.0).min(earliest - 1.0),
                (guess + 200.0).max(latest + 1.0),
            )
        } else {
            (tr.t0(), tr.t1())
        };
        for cpa in geometry.cpas(ti, ordinary_still_air.then_some((scan_lo, scan_hi))) {
            if cpa.d > reach {
                continue;
            }
            let prop = prop_for(atmo, o, tr, cpa.t_e);
            let fitted_time = cpa.t_r_fit_p(&prop);
            if !gates_ok(ev, &cpa, &prop, 0.0)
                || !fitted_time.is_finite()
                || (fitted_time - t_heard).abs() > ev.t_tol + 3.0
                || tr.gap_at(cpa.t_e) > p.max_gap_s
            {
                continue;
            }
            // A returning aircraft can explain another event, but one physical pass cannot.
            // Recover each excluded pass from its own emission-time seed, not the nearest
            // return in range. A missing prior CPA conservatively excludes that track.
            if exclude.iter().any(|&(used_track, t_e_guess)| {
                used_track == ti && same_used_pass(tr, o.x, cpa.t_e, t_e_guess)
            }) || occupied.is_some_and(|passes| {
                !passes.iter().any(|&(used_track, t_e_guess)| {
                    used_track == ti && same_used_pass(tr, o.x, cpa.t_e, t_e_guess)
                })
            }) {
                continue;
            }
            let lo = t_start + ev.tr_t[0] - 1.0;
            let hi = t_start + ev.tr_t[ev.tr_t.len() - 1] + 1.0;
            let g = RatioGrid::build(tr, o.x, &prop, lo, hi, 0.2, p.max_gap_s);
            let chi = trace_chi(
                &ev.tr_t,
                &ev.tr_f,
                &|tu| g.at(tu),
                t_start,
                ev,
                prop.source_tone_scale(cpa.vel),
                ev.sigma_hz,
                p.cap_sigma,
                true,
                &mut scratch,
            );
            if chi.chi <= p.kappa && chi.cov >= MIN_TRACE_COVERAGE && consider(chi.chi) {
                let mut matched = make_match(ev, tr, &cpa, chi, &prop, "confirmer");
                if require_lock {
                    matched.dt_free =
                        free_clock(o, t_start, ev, tr, matched.cpa_emission_utc(), p, atmo);
                    if !matched
                        .dt_free
                        .is_some_and(|dt| dt.is_finite() && dt.abs() <= lock_tol(ev))
                    {
                        continue;
                    }
                }
                visit(chi.chi, matched, ti);
            }
        }
    }
}

fn same_used_pass(tr: &TrackModel, x: V3, t_e: f64, used_t_e: f64) -> bool {
    tr.cpa_nearest_time(x, used_t_e, SAME_FLIGHT_MIN_DT_S)
        .is_none_or(|used| !used.interior || (t_e - used.t_e).abs() < SAME_FLIGHT_MIN_DT_S)
}

/// Evidence of a candidate (nats): sum over explained events of the chance-match surprise
/// (gates + trace), minus `UNHEARD_NATS` per unheard close pass. Also sets each match's nats.
fn evidence(events: &mut [EventMatch], nulls: &[EventNull], unheard: usize) -> f64 {
    let mut s = 0.0;
    for m in events.iter_mut() {
        let null = nulls.iter().find(|n| n.event == m.event);
        let (n, t, basis) = null.map_or((0.0, 0.0, CoreBasis::MissingNullFit), |n| {
            let (trace, basis) = n.trace_evidence(m.chi);
            (n.gate_nats + trace, trace, basis)
        });
        let qualifies = match basis {
            CoreBasis::SmallNullFit | CoreBasis::MissingNullFit => m.chi <= CORE_SMALL_NULL_CHI,
            _ => t >= CORE_TRACE_NATS,
        };
        m.nats = n;
        m.trace_nats = t;
        m.core = m.chi <= CORE_CHI && m.dt_free.is_some_and(|d| d.abs() <= CORE_LOCK_S) && qualifies;
        m.core_basis = if m.core { basis } else { CoreBasis::NotCore };
        s += n;
    }
    s - UNHEARD_NATS * unheard as f64
}

/// Log-likelihood cost of a much-closer tonal pass that left no detection.
const UNHEARD_NATS: f64 = 2.3;
/// Core-match criteria (see [`EventMatch::core`]).
const CORE_CHI: f64 = 4.0;
const CORE_LOCK_S: f64 = 4.0;
const CORE_TRACE_NATS: f64 = 2.0;
const MIN_NULL_SAMPLES: usize = 20;
const CORE_SMALL_NULL_CHI: f64 = 2.0;

/// Human-readable rule for the same gate used by `evidence`.
pub fn core_match_rule() -> String {
    format!(
        "chi <= {CORE_CHI} and own clock within {CORE_LOCK_S} s; trace >= {CORE_TRACE_NATS} nats, or chi <= {CORE_SMALL_NULL_CHI} with fewer than {MIN_NULL_SAMPLES} chance samples or no calibration"
    )
}

/// How far an event's own best clock may sit from the joint clock before the match counts as a
/// coincidence: its timing tolerance, within [4, 6] s. True matches observed so far lock within
/// 3 s even with a mid-pass RPM change; coincidences sat 8-12 s off.
pub fn lock_tol(ev: &SearchEvent) -> f64 {
    ev.t_tol.clamp(4.0, 6.0)
}

/// Standard normal CDF (Abramowitz-Stegun 7.1.26 erfc, |error| < 1.5e-7; exp-asymptotic tail).
fn normal_cdf(z: f64) -> f64 {
    if z < -8.0 {
        // Mills ratio
        let x = -z;
        return (-0.5 * x * x).exp() / (x * (2.0 * std::f64::consts::PI).sqrt());
    }
    let x = z.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = t
        * (0.254_829_592
            + t * (-0.284_496_736
                + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let erfc = poly * (-x * x).exp();
    if z >= 0.0 {
        1.0 - 0.5 * erfc
    } else {
        0.5 * erfc
    }
}

fn fit_score(events: &[EventMatch], evs: &[SearchEvent], kappa: f64) -> f64 {
    events
        .iter()
        .map(|m| {
            let w = evs.iter().find(|e| e.id == m.event).map_or(1.0, ev_weight);
            w * (1.0 - m.chi / kappa).max(0.0)
        })
        .sum()
}

/// A shared CPA and tone ratio suggest harmonics, but distinct measured Doppler shapes can
/// establish two independent flyovers. Compare at the same recording times; fitted CPA and
/// f0 estimates can differ between harmonics with different trace coverage.
fn harmonic_events(a: &SearchEvent, b: &SearchEvent, cap_sigma: f64) -> bool {
    if (a.t_rec - b.t_rec).abs() >= 8.0
        || !crate::physics::harmonic_frequencies(a.f0, b.f0, 8, 0.03, true)
    {
        return false;
    }
    harmonic_trace_shape(a, b, cap_sigma)
}

/// Nearest-sample thinning can skip observations between two retained times. The skipped
/// samples' nearest-neighbour cells span at least half that retained gap, and contain no
/// target, so a newly created gap is at most twice the target spacing. Otherwise the
/// original observed-ridge continuity rule applies. Use the actual rounded target grid
/// so translating recording times cannot tighten this sampling allowance.
fn harmonic_interpolation_gap(t: &[f64]) -> f64 {
    let (first, last) = (t[0], t[t.len() - 1]);
    if !first.is_finite() || !last.is_finite() || last < first {
        return f64::INFINITY;
    }
    let (mut previous, mut step) = (first, 0.0_f64);
    for i in 1..MAX_TRACE_SAMPLES {
        let target = first + (last - first) * i as f64 / (MAX_TRACE_SAMPLES - 1) as f64;
        step = step.max((target - previous).next_up());
        previous = target;
    }
    (2.0 * step)
        .next_up()
        .max(crate::measure::MAX_RIDGE_GAP_S)
}

/// Compare observed ridges, without using fitted CPA/frequency estimates as a family screen.
/// A known survey sibling must pass this comparison before it supplies another aircraft:
/// different trace coverage can move its fitted parameters without changing the shared sound.
/// Missing two-sided overlap cannot establish independent motion.
fn harmonic_trace_shape(a: &SearchEvent, b: &SearchEvent, cap_sigma: f64) -> bool {
    harmonic_trace_shape_impl(a, b, cap_sigma, true)
}

fn harmonic_trace_shape_impl(
    a: &SearchEvent,
    b: &SearchEvent,
    cap_sigma: f64,
    observed_overlap: bool,
) -> bool {
    let (low, high) = if a.f0 <= b.f0 { (a, b) } else { (b, a) };
    let n = low.tr_t.len().min(low.tr_f.len());
    if n < 2 {
        return true;
    }
    let max_gap = if observed_overlap {
        harmonic_interpolation_gap(&low.tr_t[..n])
    } else {
        f64::INFINITY
    };
    let mut points = Vec::new();
    let mut j = 0;
    for (&t, &f) in high.tr_t.iter().zip(&high.tr_f) {
        if t < low.tr_t[0] || t > low.tr_t[n - 1] || !f.is_finite() || f <= 0.0 {
            continue;
        }
        while j + 1 < n - 1 && low.tr_t[j + 1] < t {
            j += 1;
        }
        let dt = low.tr_t[j + 1] - low.tr_t[j];
        let (fl, fr) = (low.tr_f[j], low.tr_f[j + 1]);
        if dt <= 0.0 || !(fl > 0.0 && fr > 0.0 && fl.is_finite() && fr.is_finite()) {
            continue;
        }
        // An exact endpoint remains an observation even beside missing audio. The
        // interior of an unsupported bracket cannot fit the tone ratio or dilute
        // the disagreement from the ridges actually observed on both CPA sides.
        if dt > max_gap && t != low.tr_t[j] && t != low.tr_t[j + 1] {
            continue;
        }
        let w = (t - low.tr_t[j]) / dt;
        let fm = fl * (1.0 - w) + fr * w;
        // The full bracket span is an interpolation allowance: sparse or unequal sampling
        // must not make one curved ridge appear to be two independent flight constraints.
        let (flo, fhi) = if w == 0.0 || w == 1.0 {
            (fm, fm)
        } else {
            (fl.min(fr), fl.max(fr))
        };
        points.push((t, fm, f, flo, fhi));
    }
    if points.len() < 8
        || !points.iter().any(|p| p.0 < a.t_rec.min(b.t_rec))
        || !points.iter().any(|p| p.0 > a.t_rec.max(b.t_rec))
    {
        // No two-sided comparison means no evidence that these are different aircraft.
        return true;
    }
    let mut ratios: Vec<f64> = points.iter().map(|p| p.2 / p.1).collect();
    let mut ratio = crate::spectro::median_f64(&mut ratios);
    let sigma2 = |r: f64| high.sigma_hz.powi(2) + (r * low.sigma_hz).powi(2);
    let s2 = sigma2(ratio);
    if !s2.is_finite() || s2 <= 0.0 {
        return true;
    }
    // Robust constant-ratio fit, allowing the same bounded stray-point influence used by
    // trace scoring. Fit the scale from observations, independently of fitted f0 estimates.
    let (mut xy, mut xx) = (0.0, 0.0);
    for &(_, fm, f, flo, fhi) in &points {
        if (f - ratio * fm).abs() <= cap_sigma * s2.sqrt() + ratio * (fhi - flo) {
            xy += fm * f;
            xx += fm * fm;
        }
    }
    if xx > 0.0 {
        ratio = xy / xx;
    }
    let s2 = sigma2(ratio);
    let chi = points
        .iter()
        .map(|&(_, _, f, flo, fhi)| {
            let residual = (ratio * flo - f).max(f - ratio * fhi).max(0.0);
            (residual * residual / s2).min(cap_sigma * cap_sigma)
        })
        .sum::<f64>()
        / points.len() as f64;
    chi <= CORE_CHI
}

/// Positive two-sided observed-ridge evidence that a candidate moves differently from a
/// measured family member, even when that member's fit was refused. The existing family
/// comparison treats absent overlap or unusable noise estimates as no such evidence.
pub(crate) fn distinct_measured_motion(a: &MeasuredEvent, b: &MeasuredEvent) -> bool {
    let usable = |m: &MeasuredEvent| {
        m.fit.as_ref().is_some_and(|f| {
            f.best.f0.is_finite()
                && f.best.f0 > 0.0
                && f.best.t0r.is_finite()
                && f.best.rmse.is_finite()
        })
    };
    if !usable(a) || !usable(b) {
        return false;
    }
    match (
        SearchEvent::from_observed_trace(a, 0.0),
        SearchEvent::from_observed_trace(b, 0.0),
    ) {
        (Some(a), Some(b)) => !harmonic_trace_shape(&a, &b, DEFAULT_CAP_SIGMA),
        _ => false,
    }
}

/// Quality-passing, aircraft-like measured events under the standard search's independent-pass
/// policy. Use the same selection when counting measurement slots and supplying the final search:
/// multiple seeds or harmonics of one pass must not hide a later independent flyover.
/// Known survey siblings require distinct observed ridges even when fitted CPA/f0 estimates drift.
///
/// Wind widens the speed gates but does not change eligibility, ordering or harmonic grouping.
/// This returns every selected event; a caller with a measurement cap must apply it afterwards.
pub fn independent_measured_events(events: &[MeasuredEvent], wind_mps: f64) -> Vec<SearchEvent> {
    let eligible = events
        .iter()
        .filter(|e| e.is_aircraft_like())
        .filter_map(|e| SearchEvent::from_measured(e, wind_mps))
        .collect();
    if !events.iter().any(|e| e.detection.harmonic_of.is_some()) {
        return independent_events(eligible, DEFAULT_CAP_SIGMA);
    }
    let families = events
        .iter()
        .map(|e| {
            (
                e.id.as_str(),
                vec![(e.detection.id, e.detection.harmonic_of)],
            )
        })
        .collect();
    independent_events_with_families(eligible, families, DEFAULT_CAP_SIGMA)
}

fn independent_events_with_families(
    evs: Vec<SearchEvent>,
    mut families: HashMap<&str, Vec<(usize, Option<usize>)>>,
    cap_sigma: f64,
) -> Vec<SearchEvent> {
    // Keep the ordinary quality winner and the family hints of each duplicate it explains.
    // Otherwise a better-fitting alternate seed can erase the only link to a known sibling.
    let mut representatives = independent_events_by(evs, |a, b| {
        if !harmonic_events(a, b, cap_sigma) {
            return false;
        }
        if let Some(members) = families.remove(b.id.as_str())
            && let Some(kept) = families.get_mut(a.id.as_str())
        {
            kept.extend(members);
        }
        true
    });
    // The inherited family hint only permits comparing the representatives' actual ridges.
    // It never unions all members of a survey family or overrides distinct observed motion.
    loop {
        let before = representatives.len();
        representatives = independent_events_by(representatives, |a, b| {
            let same_family = match (families.get(a.id.as_str()), families.get(b.id.as_str())) {
                (Some(a), Some(b)) => a.iter().any(|&(a, parent_a)| {
                    b.iter().any(|&(b, parent_b)| {
                        (parent_a.is_some() || parent_b.is_some())
                            && parent_a.unwrap_or(a) == parent_b.unwrap_or(b)
                    })
                }),
                _ => false,
            };
            if !same_family || !harmonic_trace_shape(a, b, cap_sigma) {
                return false;
            }
            if let Some(members) = families.remove(b.id.as_str())
                && let Some(kept) = families.get_mut(a.id.as_str())
            {
                kept.extend(members);
            }
            true
        });
        if representatives.len() == before {
            return representatives;
        }
        // A later parent can connect two earlier, better-fitting siblings. Recheck only
        // after a removal; every further merge still requires the representatives' ridges
        // to agree, and the count strictly decreases until the grouping stabilizes.
    }
}

fn independent_events(evs: Vec<SearchEvent>, cap_sigma: f64) -> Vec<SearchEvent> {
    independent_events_by(evs, |a, b| harmonic_events(a, b, cap_sigma))
}

fn independent_events_by(
    mut evs: Vec<SearchEvent>,
    mut same_event: impl FnMut(&SearchEvent, &SearchEvent) -> bool,
) -> Vec<SearchEvent> {
    // events: clean fits first, then best quality; drop harmonics of a stronger event
    evs.sort_by(|a, b| {
        a.misfit
            .cmp(&b.misfit)
            .then(b.quality.total_cmp(&a.quality))
    });
    let mut keep: Vec<SearchEvent> = Vec::new();
    for e in evs {
        if keep.iter().any(|k| same_event(k, &e)) {
            continue;
        }
        keep.push(e);
    }
    keep
}

/// Score one joined seed on its original fine grid and per-event gates.
fn fine_candidate(
    j: &Joined,
    frame: &Frame,
    evs: &[SearchEvent],
    inp: &SearchInputs,
    p: &SearchParams,
    nulls: &[EventNull],
) -> Option<Candidate> {
    fine_candidate_in_region(j, frame, evs, inp, p, nulls, &|_, _| true)
}

/// The same physical scorer restricted to proposed grid points and polishing positions
/// admitted by include. The original search passes every point through unchanged.
fn fine_candidate_in_region(
    j: &Joined,
    frame: &Frame,
    evs: &[SearchEvent],
    inp: &SearchInputs,
    p: &SearchParams,
    nulls: &[EventNull],
    include: &impl Fn(f64, f64) -> bool,
) -> Option<Candidate> {
    let (la, lo) = frame.latlon(j.e, j.n);
    let assign = [(j.ei, j.ti, j.te_i), (j.ej, j.tj, j.te_j)];
    let grid = local_grid(la, lo, p.fine_half_m, p.fine_step_m);
    let half = grid.last()?.2;
    let mut best: Option<(Obs, PointEval)> = None;
    let mut rejected: Option<(f64, f64, f64)> = None;
    for &(gla, glo, e, n) in &grid {
        if !include(gla, glo) {
            continue;
        }
        let o = observer(gla, glo, inp.fine_dem);
        if let Some(pe) = eval_point_weighted(
            &o,
            &assign,
            evs,
            inp.tracks,
            p,
            inp.atmo,
            p.region.contains(gla, glo),
            PointGates::All,
            false,
            None,
            true,
        ) {
            if fine_point_is_better(&pe, best.as_ref().map(|(_, point)| point), p.kappa) {
                best = Some((o, pe));
            } else if best.is_none()
                && pe.total.is_finite()
                && rejected.is_none_or(|old| pe.total < old.2)
            {
                rejected = Some((e, n, pe.total));
            }
        }
    }
    if best.is_none()
        && let Some(seed) = rejected
    {
        // A short, close pass can fit only between the 100 m nodes. Preserve any
        // original success; otherwise reuse the existing bounded spatial polisher
        // within this same grid and region. Every retained point passes the original
        // geometry, shared-clock, coverage and per-event trace gates.
        let local = Enu::new(la, lo, 0.0);
        polish_grid_minimum(seed, half, p.fine_step_m, |e, n| {
            let (lat, lon, _) = local.to_geodetic([e, n, 0.0]);
            if !include(lat, lon) {
                return None;
            }
            let o = observer(lat, lon, inp.fine_dem);
            let pe = eval_point_weighted(
                &o,
                &assign,
                evs,
                inp.tracks,
                p,
                inp.atmo,
                p.region.contains(lat, lon),
                PointGates::All,
                false,
                None,
                true,
            )?;
            let total = pe.total;
            if fine_point_is_better(&pe, best.as_ref().map(|(_, point)| point), p.kappa) {
                best = Some((o, pe));
            }
            Some(total)
        });
    }
    if best.is_none() {
        // The joined seed passed the quick geometry check, but the exact distance
        // intervals can intersect only between fine nodes. A rejected node in another
        // range intersection can also trap exact-gated polishing away from that seed.
        // Reuse the existing 12% envelope after both exact attempts fail; every accepted
        // point must still pass the original exact geometry gates.
        let local = Enu::new(la, lo, 0.0);
        let mut score = |e, n| {
            let (lat, lon, _) = local.to_geodetic([e, n, 0.0]);
            if !include(lat, lon) {
                return None;
            }
            let o = observer(lat, lon, inp.fine_dem);
            let pe = eval_point_weighted(
                &o,
                &assign,
                evs,
                inp.tracks,
                p,
                inp.atmo,
                p.region.contains(lat, lon),
                PointGates::QuickGeometry,
                false,
                None,
                true,
            )?;
            let total = pe.total;
            if assign
                .iter()
                .enumerate()
                .all(|(k, &(ei, _, _))| gates_ok(&evs[ei], &pe.cpas[k], &pe.props[k], 0.0))
                && fine_point_is_better(&pe, best.as_ref().map(|(_, point)| point), p.kappa)
            {
                best = Some((o, pe));
            }
            Some(total)
        };
        let seed = if let Some(total) = score(0.0, 0.0) {
            Some((0.0, 0.0, total))
        } else {
            // Fine terrain can reject the joined centre while a neighbouring node
            // still supports a path into the exact range intersection. Reuse this
            // grid, retaining only its best finite proposal in traversal order.
            let mut seed: Option<(f64, f64, f64)> = None;
            for &(_, _, e, n) in &grid {
                if (e, n) == (0.0, 0.0) {
                    continue;
                }
                if let Some(total) = score(e, n)
                    && total.is_finite()
                    && seed.is_none_or(|old| total < old.2)
                {
                    seed = Some((e, n, total));
                }
            }
            seed
        };
        if let Some(seed) = seed {
            polish_grid_minimum(seed, half, p.fine_step_m, score);
        }
    }
    let (o, pe) = best?;
    let mut events: Vec<EventMatch> = assign
        .iter()
        .enumerate()
        .map(|(k, &(ei, ti, _))| {
            make_match(
                &evs[ei],
                &inp.tracks[ti as usize],
                &pe.cpas[k],
                pe.chis[k],
                &pe.props[k],
                "pair",
            )
        })
        .collect();
    let score = evidence(&mut events, nulls, 0);
    Some(Candidate {
        lat: o.lat,
        lon: o.lon,
        elev_m: o.z,
        t_start_utc: pe.t_s,
        n_explained: 2,
        score,
        fit_score: fit_score(&events, evs, p.kappa),
        pair_chi: pe.total / (evs[j.ei].n_eff + evs[j.ej].n_eff),
        unheard_close_passes: Vec::new(),
        trk: vec![(j.ei, j.ti), (j.ej, j.tj)],
        lock_checked: false,
        confirmation_checked: false,
        fine_score: None,
        fine_assignment_changed: false,
        events,
    })
}


/// Inspect or score only the part of this deferred grid that earlier successful grids
/// have not searched for the same two CPA visits. A grid with no new in-region node does
/// not spend a fine-stage slot and cannot cause a false budget-truncation warning.
#[allow(clippy::too_many_arguments)]
fn fine_periphery_candidate(
    j: &Joined,
    successes: &[Joined],
    frame: &Frame,
    evs: &[SearchEvent],
    inp: &SearchInputs,
    p: &SearchParams,
    nulls: &[EventNull],
    can_score: bool,
) -> FineSeedRecovery<Candidate> {
    let include = |lat, lon| {
        p.region.contains(lat, lon)
            && !successes
                .iter()
                .any(|old| fine_grid_point_covered(old, j, (lat, lon), frame, inp, p))
    };
    let (lat, lon) = frame.latlon(j.e, j.n);
    if !local_grid(lat, lon, p.fine_half_m, p.fine_step_m)
        .iter()
        .any(|&(lat, lon, _, _)| include(lat, lon))
    {
        return FineSeedRecovery::Covered;
    }
    if !can_score {
        return FineSeedRecovery::Unchecked;
    }
    FineSeedRecovery::Scored(fine_candidate_in_region(
        j, frame, evs, inp, p, nulls, &include,
    ))
}

/// The unchanged quick scorer, shared by the original join and deferred fine recovery.
fn quick_candidate(
    j: &Joined,
    frame: &Frame,
    evs: &[SearchEvent],
    inp: &SearchInputs,
    p: &SearchParams,
) -> Option<(Joined, f64)> {
    let (lat, lon) = frame.latlon(j.e, j.n);
    if !p.region.contains(lat, lon) {
        return None;
    }
    let o = observer(lat, lon, inp.coarse_dem);
    let assign = [(j.ei, j.ti, j.te_i), (j.ej, j.tj, j.te_j)];
    let pe = eval_point(&o, &assign, evs, inp.tracks, p, inp.atmo, true, true, true)?;
    let worst = pe.chis.iter().map(|c| c.chi).fold(0.0, f64::max);
    let score = pe
        .chis
        .iter()
        .zip(&assign)
        .map(|(c, a)| ev_weight(&evs[a.0]) * (1.0 - c.chi / p.quick_chi).max(0.0))
        .sum();
    (worst <= p.quick_chi).then_some((*j, score))
}

#[derive(Default)]
struct FineJoinRecovery {
    candidates: Vec<Candidate>,
    joined: usize,
    quick_passed: usize,
    fine_scored: usize,
    quick_cut: bool,
    fine_cut: bool,
}

/// A successful aircraft assignment cannot certify another assignment's discarded
/// raw seeds, even when both explain the same two measured events. Before
/// confirmation each fine candidate still contains exactly its two seed events.
fn unresolved_fine_assignments(
    mut assignments: std::collections::HashSet<FlightAssignment>,
    fine: &[Candidate],
) -> std::collections::HashSet<FlightAssignment> {
    for candidate in fine {
        if let [a, b] = candidate.trk.as_slice() {
            assignments.remove(&flight_assignment(*a, *b));
        }
    }
    assignments
}

/// One successful grid does not cover a different joined place or clock for the
/// same flights. Keep those cells eligible after the established assignment retry.
fn unresolved_fine_cells(
    mut cells: std::collections::HashSet<FineJoinCell>,
    successes: impl IntoIterator<Item = Joined>,
) -> std::collections::HashSet<FineJoinCell> {
    for seed in successes {
        if let Some(cell) = fine_join_cell(&seed) {
            cells.remove(&cell);
        }
    }
    cells
}

/// Only an exact fine-grid success closes a retried join cell. A loose quick fit
/// cannot certify its other raw seeds, whose grids or CPA visits may differ.
/// `include_first` also permits this same scorer to evaluate a newly available pair.
#[allow(clippy::too_many_arguments)]
fn recover_failed_fine_pair(
    hi: &[Hyp],
    hj: &[Hyp],
    ei: usize,
    ej: usize,
    frame: &Frame,
    evs: &[SearchEvent],
    inp: &SearchInputs,
    p: &SearchParams,
    nulls: &[EventNull],
    assignments: Option<&std::collections::HashSet<FlightAssignment>>,
    include_first: bool,
    quick_budget: usize,
    fine_budget: usize,
) -> FineJoinRecovery {
    recover_failed_fine_pair_where(
        hi,
        hj,
        ei,
        ej,
        frame,
        evs,
        inp,
        p,
        nulls,
        |j| {
            assignments.is_none_or(|pending| {
                pending.contains(&flight_assignment((j.ei, j.ti), (j.ej, j.tj)))
            })
        },
        include_first,
        quick_budget,
        fine_budget,
    )
}

#[allow(clippy::too_many_arguments)]
fn recover_failed_fine_pair_where(
    hi: &[Hyp],
    hj: &[Hyp],
    ei: usize,
    ej: usize,
    frame: &Frame,
    evs: &[SearchEvent],
    inp: &SearchInputs,
    p: &SearchParams,
    nulls: &[EventNull],
    include: impl Fn(&Joined) -> bool,
    include_first: bool,
    quick_budget: usize,
    fine_budget: usize,
) -> FineJoinRecovery {
    let mut out = FineJoinRecovery::default();
    let r_join = p.along_step_m.hypot(p.cross_step_m) + 120.0;
    let tt = evs[ei].t_tol + evs[ej].t_tol + p.along_dt_max + p.cross_step_m / p.c + 2.0;
    let (joined, cut) = recover_joined_where(
        hi,
        hj,
        ei,
        ej,
        r_join,
        tt,
        SAME_FLIGHT_MIN_DT_S,
        p.start_lo - 86_400.0,
        &mut std::collections::HashSet::new(),
        quick_budget,
        include_first,
        include,
        |batch| {
            let checked: Vec<_> = batch
                .par_iter()
                .map(|j| quick_candidate(j, frame, evs, inp, p))
                .collect();
            let survivors: Vec<_> = checked
                .into_iter()
                .enumerate()
                .filter_map(|(k, result)| result.map(|(j, _)| (k, j)))
                .collect();
            out.quick_passed += survivors.len();
            let n = survivors
                .len()
                .min(fine_budget.saturating_sub(out.fine_scored));
            // Reaching the limit alone is complete. A further quick-passing seed
            // establishes that a real fine proposal remains unchecked.
            out.fine_cut = n < survivors.len();
            let scored: Vec<_> = survivors[..n]
                .par_iter()
                .map(|(_, j)| fine_candidate(j, frame, evs, inp, p, nulls))
                .collect();
            out.fine_scored += n;
            let mut passed = vec![false; batch.len()];
            for ((k, _), candidate) in survivors[..n].iter().zip(scored) {
                if let Some(candidate) = candidate {
                    passed[*k] = true;
                    out.candidates.push(candidate);
                }
            }
            (passed, out.fine_cut)
        },
    );
    out.joined = joined;
    out.quick_cut = cut && !out.fine_cut;
    out
}

pub fn run(inp: &SearchInputs, p: &SearchParams, progress: &(dyn Fn(&str) + Sync)) -> SearchResult {
    let c = p.c;
    let frame = Frame::new(&p.region);
    let mut funnel = Funnel {
        tracks: inp.tracks.len(),
        ..Default::default()
    };
    let mut warnings = Vec::new();
    let tracks = inp.tracks;
    let atmo = inp.atmo;
    let evs = independent_events(inp.events.clone(), p.cap_sigma);
    funnel.events_used = evs.len();
    if evs.len() < 2 {
        return SearchResult::insufficient_events(funnel);
    }
    // hypotheses per event (clean events first, so they win the budget); an event whose cloud
    // exceeds the cap constrains too little to drive the join and is used only as a confirmer
    let t_base = p.start_lo - 86_400.0;
    let mut hyps: Vec<Option<Vec<Hyp>>> = Vec::with_capacity(evs.len());
    let mut nulls: Vec<EventNull> = Vec::with_capacity(evs.len());
    let mut fine_terrain = vec![false; evs.len()];
    let mut total = 0usize;
    let mut budget_demotions = Vec::new();
    for e in &evs {
        // An empty cloud cannot seed a join. Let a later event with eligible flights use
        // that driver slot instead, while keeping the empty cloud in the reported funnel.
        let full = hyps.iter().flatten().filter(|h| !h.is_empty()).count() >= p.max_events;
        let cap = if full {
            0
        } else {
            p.max_hyp_per_event
                .min(p.max_hyp_total.saturating_sub(total))
        };
        let set = hypotheses(e, tracks, p, &frame, inp.coarse_dem, atmo, t_base, cap);
        let null = calibrate(e, &set, tracks, p, &frame, inp.coarse_dem, atmo, t_base);
        progress(&format!(
            "hypotheses {}{}: {}{}; chance match: gates {:.1} nats, null chi p05 {:.2} median {:.2} (n {})",
            e.id,
            if e.misfit { " (misfit)" } else { "" },
            set.count,
            if set.stored.is_none() {
                " (confirmer only)"
            } else {
                ""
            },
            null.gate_nats,
            null.chi_null_p05,
            null.chi_null_median,
            null.n_null
        ));
        if let Some(v) = &set.stored {
            total += v.len();
        } else if !full {
            budget_demotions.push(format!(
                "hypotheses {}: {} exceed the available budget of {cap}",
                e.id, set.count
            ));
            warnings.push(format!(
                "{}: {} hypotheses did not fit the hypothesis budget ({cap} left), so it only confirms; narrow the region or dates to let it drive the search",
                e.id, set.count
            ));
        }
        hyps.push(set.stored);
        nulls.push(null);
    }
    // A coarse elevation can reject every physical range above local relief before
    // the fine DEM is consulted. Finish ordinary allocation first. Recover only when
    // no ordinary pair exists, so a new cloud cannot displace an existing join or fine
    // candidate at a later budget. Memory-demoted and nonempty clouds stay untouched.
    let mut drivers = hyps.iter().flatten().filter(|h| !h.is_empty()).count();
    let ordinary_pair_available = drivers >= 2;
    if drivers < 2 && p.max_events >= 2 && !std::ptr::eq(inp.coarse_dem, inp.fine_dem) {
        for (ei, ev) in evs.iter().enumerate() {
            let cap = p
                .max_hyp_per_event
                .min(p.max_hyp_total.saturating_sub(total));
            if drivers >= p.max_events {
                break;
            }
            if !hyps[ei].as_ref().is_some_and(Vec::is_empty) {
                continue;
            }
            // A zero cap still counts without retaining a cloud. A real omitted
            // alternative must mark comparison truncation, as in ordinary allocation.
            let set = hypotheses(ev, tracks, p, &frame, inp.fine_dem, atmo, t_base, cap);
            if set.count == 0 {
                continue;
            }
            nulls[ei] = calibrate(ev, &set, tracks, p, &frame, inp.fine_dem, atmo, t_base);
            fine_terrain[ei] = true;
            warnings.push(format!(
                "{}: coarse terrain supplied no hypotheses; fine terrain found {} candidate hypotheses",
                ev.id, set.count
            ));
            if let Some(cloud) = &set.stored {
                total += cloud.len();
                drivers += 1;
            } else {
                budget_demotions.push(format!(
                    "fine-terrain hypotheses {}: {} exceed the available budget of {cap}",
                    ev.id, set.count
                ));
                warnings.push(format!(
                    "{}: {} fine-terrain hypotheses did not fit the hypothesis budget ({cap} left), so it only confirms; narrow the region or dates to let it drive the search",
                    ev.id, set.count
                ));
            }
            hyps[ei] = set.stored;
        }
    }
    // Both assignments in a recovered pair need one common fine-ground observer.
    // Ordinary pairs keep their exact coarse scorer. Retain the same selection for
    // deferred raw-join recovery; its clouds are rebuilt using each event's own DEM.
    let finer_inputs = fine_terrain.iter().any(|&fine| fine).then(|| SearchInputs {
        events: inp.events.clone(),
        tracks,
        heard_times: inp.heard_times.clone(),
        coarse_dem: inp.fine_dem,
        fine_dem: inp.fine_dem,
        atmo,
    });
    let pair_inputs = |ei: usize, ej: usize| {
        if fine_terrain[ei] || fine_terrain[ej] {
            finer_inputs.as_ref().unwrap_or(inp)
        } else {
            inp
        }
    };
    funnel.hypotheses = evs
        .iter()
        .zip(&hyps)
        .map(|(e, h)| (e.id.clone(), h.as_ref().map(|v| v.len())))
        .collect();
    let pairable: Vec<usize> = (0..evs.len())
        .filter(|&i| hyps[i].as_ref().is_some_and(|h| !h.is_empty()))
        .collect();
    // A memory demotion can hide an entire rival pair, even in an empty search.
    // One nonempty cloud alone cannot seed a pair. The configured driver limit
    // defines the comparison; clouds beyond that limit were never budget demotions.
    if p.max_events >= 2 && pairable.len() + budget_demotions.len() >= 2 {
        funnel.truncated.extend(budget_demotions);
    }
    // pair joins: clean-clean first, then by expected join size
    let rho = 0.5 * p.along_step_m.hypot(p.cross_step_m);
    let r_join = 2.0 * rho + 120.0;
    let slop = p.along_dt_max + p.cross_step_m / c + 2.0;
    let mut quick: Vec<(Joined, f64)> = Vec::new();
    let done = AtomicUsize::new(0);
    let mut pairs = Vec::new();
    for (x, &i) in pairable.iter().enumerate() {
        for &j in &pairable[x + 1..] {
            let (ni, nj) = (
                hyps[i].as_ref().map_or(0, |v| v.len()),
                hyps[j].as_ref().map_or(0, |v| v.len()),
            );
            let nmis = evs[i].misfit as u8 + evs[j].misfit as u8;
            pairs.push((nmis, ni as f64 * nj as f64, i, j));
        }
    }
    pairs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    funnel.event_pairs = pairs.len();
    let mut pairs_done = 0usize;
    let mut primary_cut = false;
    let mut failed_pairs = Vec::new();
    let check_batch = |batch: &[Joined], joined_so_far: usize| {
        // Only survivors outlive this bounded output batch. Keep a result for every
        // attempted seed so recovery knows which cell has a successful representative.
        batch
            .par_iter()
            .map(|j| {
                let k = done.fetch_add(1, Ordering::Relaxed);
                if k.is_multiple_of(500_000) && k > 0 {
                    progress(&format!("quick check {k}/{joined_so_far} joined so far"));
                }
                quick_candidate(j, &frame, &evs, pair_inputs(j.ei, j.ej), p)
            })
            .collect::<Vec<_>>()
    };
    for &(_, _, i, j) in &pairs {
        let (hi, hj) = (hyps[i].as_ref().unwrap(), hyps[j].as_ref().unwrap());
        let (a, b, ha, hb) = if hi.len() <= hj.len() {
            (i, j, hi, hj)
        } else {
            (j, i, hj, hi)
        };
        let tt = evs[i].t_tol + evs[j].t_tol + slop;
        let quick_before = quick.len();
        let (joined, truncated) = join_batches(
            ha,
            hb,
            a,
            b,
            r_join,
            tt,
            SAME_FLIGHT_MIN_DT_S,
            t_base,
            p.max_quick.saturating_sub(funnel.joined),
            |batch| {
                funnel.joined += batch.len();
                quick.extend(check_batch(batch, funnel.joined).into_iter().flatten());
            },
        );
        progress(&format!("join {}x{}: {}", evs[a].id, evs[b].id, joined));
        if truncated {
            warnings.push(format!(
                "{}x{}: checked {joined} original joined seeds before the quick-check budget ({}); this event pair is incomplete; narrow the region or dates",
                evs[a].id, evs[b].id, p.max_quick
            ));
            funnel.truncated.push(format!(
                "join {}x{}: budget {} exhausted",
                evs[a].id, evs[b].id, p.max_quick
            ));
            primary_cut = true;
            break;
        }
        pairs_done += 1;
        if quick.len() - quick_before < joined {
            failed_pairs.push((a, b, quick_before..quick.len()));
        }
    }
    for (a, b, old_survivors) in failed_pairs {
        // A partial primary pair already used the full allowance and recorded the cut.
        // Original representatives retain priority over recovery from earlier failures.
        if primary_cut {
            break;
        }
        let mut accepted = quick[old_survivors]
            .iter()
            .filter_map(|(j, _)| joined_cell(j))
            .collect();
        let (recovered, truncated) = recover_joined(
            hyps[a].as_ref().unwrap(),
            hyps[b].as_ref().unwrap(),
            a,
            b,
            r_join,
            evs[a].t_tol + evs[b].t_tol + slop,
            SAME_FLIGHT_MIN_DT_S,
            t_base,
            &mut accepted,
            p.max_quick.saturating_sub(funnel.joined),
            |batch| {
                funnel.joined += batch.len();
                let checked = check_batch(batch, funnel.joined);
                let passed = checked.iter().map(Option::is_some).collect();
                quick.extend(checked.into_iter().flatten());
                (passed, false)
            },
        );
        if recovered > 0 {
            progress(&format!(
                "join alternatives {}x{}: {recovered}",
                evs[a].id, evs[b].id
            ));
        }
        if truncated {
            warnings.push(format!(
                "{}x{}: alternative seeds in rejected join cells remain unchecked after {recovered} additional comparisons exhausted the quick-check budget ({}); narrow the region or dates",
                evs[a].id, evs[b].id, p.max_quick
            ));
            funnel.truncated.push(format!(
                "join alternatives {}x{}: budget {} exhausted",
                evs[a].id, evs[b].id, p.max_quick
            ));
            break;
        }
    }
    // The join is the last user of these potentially multi-gigabyte clouds. They must
    // not remain live while the fine search, confirmation and refinement allocate.
    drop(hyps);
    if pairs_done < pairs.len() {
        warnings.push(format!("completed {pairs_done} of {} event-pair joins before the quick-check budget ({}); narrow the region or dates", pairs.len(), p.max_quick));
        funnel
            .truncated
            .push(format!("pairs: {} -> {pairs_done}", pairs.len()));
    }
    funnel.quick_passed = quick.len();
    progress(&format!("quick check passed: {}", quick.len()));
    // Retain unique aircraft assignments, not seeds or hypothesis clouds. A
    // different assignment's fine success must not hide this one's raw alternatives.
    let quick_assignments = if funnel.truncated.is_empty() {
        quick
            .iter()
            .map(|(j, _)| flight_assignment((j.ei, j.ti), (j.ej, j.tj)))
            .collect()
    } else {
        std::collections::HashSet::new()
    };
    let mut fine_in = ranked_fine_seeds(quick);
    if fine_in.len() > p.max_fine {
        funnel
            .truncated
            .push(format!("fine: {} -> {}", fine_in.len(), p.max_fine));
        warnings.push(format!(
            "{} quick-check survivors > {}; scoring the best {}; narrow the region or dates",
            fine_in.len(),
            p.max_fine,
            p.max_fine
        ));
        fine_in.truncate(p.max_fine);
    }
    let primary_fine = fine_in.len();
    // Finish the established representative pass before any recovery spends its budget.
    let done = AtomicUsize::new(0);
    let count_fine = || {
        let k = done.fetch_add(1, Ordering::Relaxed);
        if k.is_multiple_of(20_000) && k > 0 {
            if k < primary_fine {
                progress(&format!("fine grid {k}/{primary_fine}"));
            } else {
                progress(&format!("fine alternatives: {} scored", k - primary_fine));
            }
        }
    };
    // Retain only cells with an actual failed fine attempt, bounded by max_fine,
    // rather than another copy of the potentially much larger quick survivor list.
    let track_failed_cells = funnel.truncated.is_empty();
    let failed_cells = std::sync::Mutex::new(std::collections::HashSet::new());
    let record_failed_cell = |seed: &Joined| {
        if track_failed_cells && let Some(cell) = fine_join_cell(seed) {
            failed_cells.lock().unwrap().insert(cell);
        }
    };
    let (fine, attempted, alternatives_cut) = score_fine_seeds_with_periphery(
        fine_in,
        p.max_fine,
        &|j| {
            count_fine();
            let candidate = fine_candidate(j, &frame, &evs, inp, p, &nulls);
            if candidate.is_none() {
                record_failed_cell(j);
            }
            candidate.map(|candidate| (*j, candidate))
        },
        &|scored, seed| fine_seed_covered(scored, seed, &frame, inp, p),
        &|j, successes, can_score| {
            let result =
                fine_periphery_candidate(j, successes, &frame, &evs, inp, p, &nulls, can_score);
            if matches!(&result, FineSeedRecovery::Scored(_)) {
                count_fine();
            }
            match result {
                FineSeedRecovery::Covered => FineSeedRecovery::Covered,
                FineSeedRecovery::Unchecked => FineSeedRecovery::Unchecked,
                FineSeedRecovery::Scored(candidate) => {
                    if candidate.is_none() {
                        record_failed_cell(j);
                    }
                    FineSeedRecovery::Scored(candidate.map(|candidate| (*j, candidate)))
                }
            }
        },
    );
    funnel.fine_scored = attempted;
    let recovered_grids = attempted - primary_fine;
    if recovered_grids > 0 {
        progress(&format!(
            "fine alternatives: {recovered_grids} additional grids scored"
        ));
    }
    if alternatives_cut {
        warnings.push(format!(
            "fine-grid alternatives remain unchecked after {recovered_grids} additional grids exhausted the fine-stage budget ({}); narrow the region or dates",
            p.max_fine
        ));
        funnel.truncated.push(format!(
            "fine alternatives: budget {} exhausted",
            p.max_fine
        ));
    }
    let mut pending_cells = unresolved_fine_cells(
        failed_cells.into_inner().unwrap(),
        fine.iter().map(|(seed, _)| *seed),
    );
    let mut fine: Vec<_> = fine.into_iter().map(|(_, candidate)| candidate).collect();
    let pending_assignments = unresolved_fine_assignments(quick_assignments, &fine);
    let pending_pairs: std::collections::HashSet<_> = pending_assignments
        .iter()
        .map(|&(a, b)| (a.0, b.0))
        .collect();
    // Whole assignments with no fine success retain their original priority.
    // Only then may a failed cell of an otherwise successful assignment spend
    // the remaining comparison budgets.
    pending_cells.retain(|(assignment, _, _, _)| !pending_assignments.contains(assignment));
    let cell_pairs: std::collections::HashSet<_> = pending_cells
        .iter()
        .map(|&((a, b), _, _, _)| (a.0, b.0))
        .collect();
    let retries: Vec<_> = [&pending_pairs, &cell_pairs]
        .into_iter()
        .enumerate()
        .flat_map(|(round, pending)| {
            pairs
                .iter()
                .filter_map(move |&(_, _, i, j)| pending.contains(&(i, j)).then_some((round, i, j)))
        })
        .collect();
    if !retries.is_empty() && funnel.truncated.is_empty() {
        for (round, i, j) in retries {
            // Reproduce the original smaller-cloud-first join orientation.
            let (a, b) = if funnel.hypotheses[i].1 <= funnel.hypotheses[j].1 {
                (i, j)
            } else {
                (j, i)
            };
            progress(&format!(
                "retrying raw join alternatives {}x{} for {} with no fine solution",
                evs[a].id, evs[b].id,
                if round == 0 { "aircraft assignments" } else { "joined place/clock cells" }
            ));
            // At most these two old clouds are live, and each retains its original
            // allowance. Neither calibration nor the hypothesis funnel is repeated.
            let rebuild = |ei: usize| {
                hypotheses(
                    &evs[ei],
                    tracks,
                    p,
                    &frame,
                    if fine_terrain[ei] {
                        inp.fine_dem
                    } else {
                        inp.coarse_dem
                    },
                    atmo,
                    t_base,
                    funnel.hypotheses[ei].1.unwrap_or(0),
                )
                .stored
            };
            let (Some(hi), Some(hj)) = (rebuild(a), rebuild(b)) else {
                let note = format!(
                    "fine join recovery {}x{}: regenerated hypotheses exceeded their original allowance",
                    evs[a].id, evs[b].id
                );
                warnings.push(note.clone());
                funnel.truncated.push(note);
                break;
            };
            let recovered = recover_failed_fine_pair_where(
                &hi,
                &hj,
                a,
                b,
                &frame,
                &evs,
                pair_inputs(a, b),
                p,
                &nulls,
                |seed| {
                    if round == 0 {
                        pending_assignments.contains(&flight_assignment(
                            (seed.ei, seed.ti), (seed.ej, seed.tj),
                        ))
                    } else {
                        fine_join_cell(seed).is_some_and(|cell| pending_cells.contains(&cell))
                    }
                },
                false,
                p.max_quick.saturating_sub(funnel.joined),
                p.max_fine.saturating_sub(funnel.fine_scored),
            );
            funnel.joined += recovered.joined;
            funnel.quick_passed += recovered.quick_passed;
            funnel.fine_scored += recovered.fine_scored;
            fine.extend(recovered.candidates);
            progress(&format!(
                "fine join alternatives {}x{}: {} quick checks, {} grids",
                evs[a].id, evs[b].id, recovered.joined, recovered.fine_scored
            ));
            if recovered.quick_cut || recovered.fine_cut {
                let stage = if recovered.fine_cut { "fine" } else { "quick" };
                let note = format!(
                    "fine join recovery {}x{}: {stage} budget exhausted; raw join alternatives remain unchecked",
                    evs[a].id, evs[b].id
                );
                warnings.push(note.clone());
                funnel.truncated.push(note);
                break;
            }
        }
    }
    drop(pending_pairs);
    drop(pending_assignments);
    drop(cell_pairs);
    drop(pending_cells);
    // Empty-cloud recovery keeps ordinary fine survivors available. If every
    // comparison still failed, nonempty coarse clouds can also hide supported
    // low passes behind unrelated hypotheses. Only that wholly failed search may
    // replace their clouds and calibrations; existing fine candidates stay exact.
    // Both rounds spend only the original comparison budgets that remain.
    for retry_nonempty in [false, true] {
        let eligible = if retry_nonempty {
            fine.is_empty() && drivers >= 2
        } else {
            ordinary_pair_available && drivers < p.max_events
        };
        if !eligible
            || !funnel.truncated.is_empty()
            || p.max_events < 2
            || std::ptr::eq(inp.coarse_dem, inp.fine_dem)
        {
            continue;
        }
        let mut recovered_events = Vec::new();
        for (ei, ev) in evs.iter().enumerate() {
            if !retry_nonempty && drivers >= p.max_events {
                break;
            }
            let Some(old_count) = funnel.hypotheses[ei].1 else {
                continue;
            };
            if fine_terrain[ei] || retry_nonempty != (old_count > 0) {
                continue;
            }
            // Original clouds are already released. A replacement reuses its
            // reservation, but a failed zero-count retry keeps the old allocation.
            let retained_total = total.saturating_sub(old_count);
            let cap = p
                .max_hyp_per_event
                .min(p.max_hyp_total.saturating_sub(retained_total));
            let set = hypotheses(ev, tracks, p, &frame, inp.fine_dem, atmo, t_base, cap);
            if set.count == 0 {
                continue;
            }
            nulls[ei] = calibrate(ev, &set, tracks, p, &frame, inp.fine_dem, atmo, t_base);
            fine_terrain[ei] = true;
            funnel.hypotheses[ei].1 = set.stored.as_ref().map(Vec::len);
            if retry_nonempty {
                warnings.push(format!(
                    "{}: {old_count} coarse-terrain hypotheses left no fine solution; fine terrain found {} candidate hypotheses",
                    ev.id, set.count
                ));
            } else {
                warnings.push(format!(
                    "{}: coarse terrain supplied no hypotheses; fine terrain found {} candidate hypotheses after ordinary comparisons",
                    ev.id, set.count
                ));
            }
            total = retained_total;
            if old_count > 0 {
                drivers -= 1;
            }
            if let Some(cloud) = &set.stored {
                total += cloud.len();
                drivers += 1;
                recovered_events.push(ei);
            } else {
                let note = format!(
                    "fine-terrain hypotheses {}: {} exceed the available budget of {cap}",
                    ev.id, set.count
                );
                warnings.push(format!(
                    "{note}, so it only confirms; narrow the region or dates"
                ));
                funnel.truncated.push(note);
            }
        }
        let pairable: Vec<_> = funnel
            .hypotheses
            .iter()
            .enumerate()
            .filter_map(|(ei, (_, count))| count.is_some_and(|n| n > 0).then_some(ei))
            .collect();
        let mut pending = Vec::new();
        for (x, &i) in pairable.iter().enumerate() {
            for &j in &pairable[x + 1..] {
                if recovered_events.contains(&i) || recovered_events.contains(&j) {
                    let nmis = evs[i].misfit as u8 + evs[j].misfit as u8;
                    let size = funnel.hypotheses[i].1.unwrap() as f64
                        * funnel.hypotheses[j].1.unwrap() as f64;
                    pending.push((nmis, size, i, j));
                }
            }
        }
        pending.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // Replacing an existing driver revisits already counted event pairs.
        if !retry_nonempty {
            funnel.event_pairs += pending.len();
        }
        let fine_inputs = SearchInputs {
            events: inp.events.clone(),
            tracks,
            heard_times: inp.heard_times.clone(),
            coarse_dem: inp.fine_dem,
            fine_dem: inp.fine_dem,
            atmo,
        };
        for (_, _, i, j) in pending {
            let (a, b) = if funnel.hypotheses[i].1 <= funnel.hypotheses[j].1 {
                (i, j)
            } else {
                (j, i)
            };
            // The first clouds are already released. Rebuild only these two at
            // their original allowances; their sum stays inside the reserved total.
            let rebuild = |ei: usize| {
                hypotheses(
                    &evs[ei],
                    tracks,
                    p,
                    &frame,
                    if fine_terrain[ei] {
                        inp.fine_dem
                    } else {
                        inp.coarse_dem
                    },
                    atmo,
                    t_base,
                    funnel.hypotheses[ei].1.unwrap_or(0),
                )
                .stored
            };
            let (Some(hi), Some(hj)) = (rebuild(a), rebuild(b)) else {
                let note = format!(
                    "fine-terrain join {}x{}: regenerated hypotheses exceeded their original allowance",
                    evs[a].id, evs[b].id
                );
                warnings.push(note.clone());
                funnel.truncated.push(note);
                break;
            };
            let recovered = recover_failed_fine_pair(
                &hi,
                &hj,
                a,
                b,
                &frame,
                &evs,
                &fine_inputs,
                p,
                &nulls,
                None,
                true,
                p.max_quick.saturating_sub(funnel.joined),
                p.max_fine.saturating_sub(funnel.fine_scored),
            );
            funnel.joined += recovered.joined;
            funnel.quick_passed += recovered.quick_passed;
            funnel.fine_scored += recovered.fine_scored;
            fine.extend(recovered.candidates);
            progress(&format!(
                "fine-terrain join {}x{}: {} quick checks, {} grids",
                evs[a].id, evs[b].id, recovered.joined, recovered.fine_scored
            ));
            if recovered.quick_cut || recovered.fine_cut {
                let stage = if recovered.fine_cut { "fine" } else { "quick" };
                let note = format!(
                    "fine-terrain join {}x{}: {stage} budget exhausted; remaining alternatives or pairs are unchecked",
                    evs[a].id, evs[b].id
                );
                warnings.push(note.clone());
                funnel.truncated.push(note);
                break;
            }
        }
    }
    funnel.fine_passed = fine.len();
    progress(&format!("fine survivors: {}", fine.len()));
    fine.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.pair_chi.total_cmp(&b.pair_chi))
    });
    let mut cands = dedupe(fine);
    // confirmers + unheard close passes for the leading candidates
    let tix = TimeIndex::with_atmosphere(tracks, atmo);
    let n_conf = cands.len().min(p.max_confirm);
    funnel.confirmed = n_conf;
    if n_conf < cands.len() {
        funnel
            .truncated
            .push(format!("confirmers: {} -> {n_conf}", cands.len()));
        warnings.push(format!(
            "confirmation budget: checking {n_conf} of {} fine candidates; rival comparison is incomplete",
            cands.len()
        ));
    }
    let heard = &inp.heard_times;
    confirm_candidates(&mut cands[..n_conf], &evs, inp, p, &nulls, &tix, progress);
    cands.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.pair_chi.total_cmp(&b.pair_chi))
    });
    // A coincidence can lose a match at the clock check. Remove candidates that no longer
    // explain two distinct events and check every newly promoted leader before choosing it.
    let check_candidate = |cand: &mut Candidate| {
        lock_prune_with_confirmer_recovery(cand, &evs, tracks, p, atmo, inp.fine_dem, &tix);
        let o = observer(cand.lat, cand.lon, inp.fine_dem);
        cand.fit_score = fit_score(&cand.events, &evs, p.kappa);
        cand.unheard_close_passes = unheard_passes(cand, &o, tracks, &tix, heard, p, atmo);
        let nu = cand.unheard_close_passes.len();
        cand.score = evidence(&mut cand.events, &nulls, nu);
    };
    cands = finalize_candidates(cands, &check_candidate);
    let (cands, refine) = refine_candidates(cands, &check_candidate, |cand| {
        let r = refine_winner(cand, &evs, tracks, p, inp.fine_dem, atmo)?;
        match refresh_refined_candidate(cand, &r, inp, &evs, p, &nulls, &tix) {
            Some(updated) => Some((updated, r)),
            None => {
                warnings.push(format!(
                    "refinement at {:.6},{:.6} did not preserve the locating matches at its fitted clock; that candidate keeps its fine-grid position and evidence",
                    r.lat, r.lon
                ));
                None
            }
        }
    });
    let margin = margin_report(&cands);
    if let Some(r) = &refine {
        progress(&format!(
            "refined: {:.6},{:.6} r={:.0} m",
            r.lat, r.lon, r.radius_m
        ));
    }
    SearchResult {
        funnel,
        nulls,
        candidates: cands,
        refine,
        margin,
        warnings,
    }
}

const DISTINCT_PLACE_M: f64 = 5000.0;

/// A different explanation: a place more than 5 km away, or one that explains the events
/// differently (no shared event-flight match, or a shared event matched to another flight). The
/// same flights at a nearby optimum are checked separately against the local radius.
fn is_different_explanation(top: &Candidate, other: &Candidate) -> bool {
    haversine_m(other.lat, other.lon, top.lat, top.lon) > DISTINCT_PLACE_M || !same_explanation(top, other)
}

/// The two scores a margin compares, at the same level of polish: refined against refined or, when
/// either could not be refined, both at their fine-grid cells. Refinement usually raises a score,
/// so anything else credits one side with a gain the other was never given.
fn compared_scores(top: &Candidate, rival: &Candidate) -> (f64, f64, &'static str) {
    match (top.fine_score, rival.fine_score) {
        (Some(_), Some(_)) => (top.score, rival.score, "refined"),
        (t, r) => (
            t.unwrap_or(top.score),
            r.unwrap_or(rival.score),
            "fine_grid",
        ),
    }
}

/// A rival challenges the leader at their shared level of polish. Current scores alone mix
/// refined and fine-grid candidates and can hide a closer comparable rival.
fn compared_margin(top: &Candidate, rival: &Candidate) -> f64 {
    let (t, r, _) = compared_scores(top, rival);
    t - r
}

/// The smallest comparable margin against a different explanation. Sorted candidates, leader first.
fn margin_report(cands: &[Candidate]) -> serde_json::Value {
    let Some(top) = cands.first() else {
        return serde_json::json!({});
    };
    let alt = cands[1..]
        .iter()
        .filter(|o| is_different_explanation(top, o))
        .min_by(|a, b| compared_margin(top, a).total_cmp(&compared_margin(top, b)));
    let local = cands[1..]
        .iter()
        .find(|o| same_explanation(top, o) && haversine_m(o.lat, o.lon, top.lat, top.lon) > 1000.0);
    let compared = alt.map(|a| compared_scores(top, a));
    serde_json::json!({
        "top_score": top.score,
        "top_score_before_refinement": top.fine_score,
        "next_score": cands.get(1).map(|c| c.score),
        "next_distinct_score": alt.map(|a| a.score),
        "next_distinct_km": alt.map(|a| haversine_m(a.lat, a.lon, top.lat, top.lon) / 1000.0),
        "next_distinct_flights": alt.map(|a| a.events.iter().map(|m| format!("{}:{} {}", m.event, if m.reg.is_empty() { &m.icao } else { &m.reg }, m.typ)).collect::<Vec<_>>()),
        "margin_nats": compared.map(|(t, r, _)| t - r),
        "margin_top_score": compared.map(|(t, _, _)| t),
        "margin_rival_score": compared.map(|(_, r, _)| r),
        "margin_basis": compared.map(|(_, _, basis)| basis),
        "ratio_distinct": compared.map(|(t, r, _)| if t > 0.0 { r / t } else { f64::NAN }),
        "same_flights_alt_km": local.map(|l| haversine_m(l.lat, l.lon, top.lat, top.lon) / 1000.0),
        "same_flights_alt_margin_nats": local.map(|l| top.score - l.score),
    })
}

/// Refinement can reduce a winner's evidence (for example by exposing an unheard close
/// pass). Recheck newly promoted leaders, keeping each candidate and its radius together.
/// Refine whichever different explanation has the smallest comparable gap. A newly refined rival
/// can move above an unrefined one by current score while challenging the leader less at equal
/// polish; stopping there would credit the leader with a gain that further rival never had.
/// Every supplied candidate is attempted at most once; a failed update retains the entire
/// coherent fine-grid candidate, never a mixture of old evidence and refined coordinates.
fn refine_candidates(
    cands: Vec<Candidate>,
    check: &(dyn Fn(&mut Candidate) + Sync),
    mut update: impl FnMut(&Candidate) -> Option<(Candidate, RefineResult)>,
) -> (Vec<Candidate>, Option<RefineResult>) {
    let mut states: Vec<(Candidate, Option<RefineResult>, bool)> =
        cands.into_iter().map(|c| (c, None, false)).collect();
    states.retain(|s| has_distinct_events(&s.0));
    while let Some(leader) = states.first() {
        let k = if leader.2 {
            let rival = states
                .iter()
                .enumerate()
                .filter(|(_, s)| is_different_explanation(&leader.0, &s.0))
                .min_by(|(_, a), (_, b)| {
                    let a_margin = compared_margin(&leader.0, &a.0);
                    let b_margin = compared_margin(&leader.0, &b.0);
                    a_margin.total_cmp(&b_margin)
                })
                .map(|(i, _)| i);
            let Some(rival) = rival else { break };
            rival
        } else {
            0
        };
        let (cand, radius, attempted) = &mut states[k];
        // Refinement can promote a candidate below the original leading 20. Its coarse
        // fallback must pass the same lock/pruning policy before it can become the answer.
        if !cand.lock_checked {
            check(cand);
            cand.lock_checked = true;
            states.retain(|s| has_distinct_events(&s.0));
        } else if *attempted {
            break;
        } else {
            *attempted = true;
            if let Some((updated, refined)) = update(cand) {
                let fine_score = cand.score;
                let assignments_changed = !same_assignments(cand, &updated);
                *cand = updated;
                cand.fine_score = Some(fine_score);
                cand.fine_assignment_changed = assignments_changed;
                *radius = Some(refined);
            }
        }
        states.sort_by(|a, b| {
            b.0.score
                .total_cmp(&a.0.score)
                .then(a.0.pair_chi.total_cmp(&b.0.pair_chi))
        });
    }
    let refined = states.first_mut().and_then(|s| s.1.take());
    (states.into_iter().map(|s| s.0).collect(), refined)
}

fn has_distinct_events(c: &Candidate) -> bool {
    c.events
        .first()
        .is_some_and(|first| c.events.iter().any(|m| m.event != first.event))
}

/// Finalize the leaders until pruning and reranking promote no unchecked candidate into
/// the leading 20. Every pass checks at least one previously unchecked candidate, so work
/// is bounded by the supplied candidate count rather than an arbitrary number of rounds.
/// A single event cannot locate the observer, even if its chance-match evidence is large.
fn finalize_candidates(
    mut cands: Vec<Candidate>,
    check: &(dyn Fn(&mut Candidate) + Sync),
) -> Vec<Candidate> {
    cands.retain(has_distinct_events);
    loop {
        let n_lock = cands.len().min(20);
        if cands[..n_lock].iter().all(|c| c.lock_checked) {
            return cands;
        }
        cands[..n_lock]
            .par_iter_mut()
            .filter(|c| !c.lock_checked)
            .for_each(|cand| {
                check(cand);
                cand.lock_checked = true;
            });
        cands.retain(has_distinct_events);
        cands.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then(a.pair_chi.total_cmp(&b.pair_chi))
        });
        cands = dedupe(cands);
    }
}

/// Conservative Cartesian/clock cell for duplicate lookup. On the same sphere as haversine,
/// chord distance is at most arc distance: a duplicate must be in an adjacent cell on every
/// axis. The extra metre covers rounding, including at poles and the antimeridian. Clock
/// cells use exact binary division and are wider than the unchanged five-second predicate.
fn dedupe_cell(c: &Candidate) -> Option<[i64; 4]> {
    if !(-90.0..=90.0).contains(&c.lat)
        || !(-180.0..=180.0).contains(&c.lon)
        || !c.t_start_utc.is_finite()
        || c.t_start_utc.abs() > (1_u64 << 52) as f64
    {
        return None;
    }
    let (sp, cp) = c.lat.to_radians().sin_cos();
    let (sl, cl) = c.lon.to_radians().sin_cos();
    let scale = fdop_types::geo::EARTH_R / 301.0;
    Some([
        (scale * cp * cl).floor() as i64,
        (scale * cp * sl).floor() as i64,
        (scale * sp).floor() as i64,
        (c.t_start_utc / 8.0).floor() as i64,
    ])
}

#[derive(Default)]
struct DedupeGroup {
    kept: Vec<usize>,
    cells: HashMap<[i64; 4], Vec<usize>>,
    unindexed: Vec<usize>,
}

impl DedupeGroup {
    // Avoid hash-neighbor probes for small groups, which are cheaper to scan directly.
    const INDEX_AT: usize = 64;

    fn is_duplicate(&self, f: &Candidate, out: &[Candidate]) -> bool {
        let near = |&i: &usize| {
            let o = &out[i];
            haversine_m(o.lat, o.lon, f.lat, f.lon) < 300.0
                && (o.t_start_utc - f.t_start_utc).abs() < 5.0
        };
        if self.kept.len() < Self::INDEX_AT {
            return self.kept.iter().any(near);
        }
        let Some([x, y, z, t]) = dedupe_cell(f) else {
            return self.kept.iter().any(near);
        };
        // An out-of-domain longitude can still represent the same place. Both lookup
        // directions must retain the original predicate rather than silently losing it.
        if self.unindexed.iter().any(near) {
            return true;
        }
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    for dt in -1..=1 {
                        if self
                            .cells
                            .get(&[x + dx, y + dy, z + dz, t + dt])
                            .is_some_and(|indices| indices.iter().any(near))
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    fn index(&mut self, i: usize, c: &Candidate) {
        if let Some(cell) = dedupe_cell(c) {
            self.cells.entry(cell).or_default().push(i);
        } else {
            self.unindexed.push(i);
        }
    }

    fn push(&mut self, i: usize, out: &[Candidate]) {
        self.kept.push(i);
        if self.kept.len() == Self::INDEX_AT {
            for j in 0..self.kept.len() {
                let k = self.kept[j];
                self.index(k, &out[k]);
            }
        } else if self.kept.len() > Self::INDEX_AT {
            self.index(i, &out[i]);
        }
    }
}

/// Same place (300 m), clock (5 s) and set of event-flight matches. Preserve the sorted
/// input's greedy representatives; large groups only compare nearby retained candidates.
fn dedupe(sorted: Vec<Candidate>) -> Vec<Candidate> {
    let mut kept_with: HashMap<Vec<(String, String)>, DedupeGroup> = HashMap::new();
    let mut out: Vec<Candidate> = Vec::new();
    for f in sorted {
        let mut matches: Vec<(String, String)> = f
            .events
            .iter()
            .map(|m| (m.event.clone(), m.flight.clone()))
            .collect();
        matches.sort();
        let kept = kept_with.entry(matches).or_default();
        if !kept.is_duplicate(&f, &out) {
            out.push(f);
            kept.push(out.len() - 1, &out);
        }
    }
    out
}

/// One assignment per event in a candidate. Confirmation can change their order or prune
/// one, so exact agreement requires the full event-flight set in both candidates.
fn same_assignments(a: &Candidate, b: &Candidate) -> bool {
    a.events.len() == b.events.len() && a.events.iter().all(|m| {
        b.events.iter().any(|o| o.event == m.event && o.flight == m.flight)
    })
}

/// Do two candidates tell the same story: at least one shared event-flight match and no shared
/// event matched to different flights?
fn same_explanation(a: &Candidate, b: &Candidate) -> bool {
    let mut shared = false;
    for m in &a.events {
        if let Some(o) = b.events.iter().find(|o| o.event == m.event) {
            if o.flight != m.flight {
                return false;
            }
            shared = true;
        }
    }
    shared
}

/// Tonal aircraft that passed much closer (< half the nearest explained CPA) while recording
/// and left no detection within 25 s of their predicted fitted curve centre.
fn unheard_passes(
    cand: &Candidate,
    o: &Obs,
    tracks: &[TrackModel],
    tix: &TimeIndex,
    heard: &[f64],
    p: &SearchParams,
    atmo: &dyn Atmosphere,
) -> Vec<String> {
    let c = p.c;
    let mut out = Vec::new();
    let dmin = cand
        .events
        .iter()
        .map(|m| m.d)
        .fold(f64::INFINITY, f64::min);
    if !dmin.is_finite() {
        return out;
    }
    let thr = 0.5 * dmin;
    let (ta, tb) = (cand.t_start_utc, cand.t_start_utc + p.duration);
    let ordinary_still_air = c.is_finite()
        && c > 0.0
        && atmo.uniform_medium() == Some(fdop_types::atmo::Medium::still(c));
    let (query_lo, query_hi, scan_lo, scan_hi) = if ordinary_still_air {
        (ta - thr / c - 60.0, tb + 60.0, ta - thr / c, tb)
    } else {
        (
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
        )
    };
    for ti in tix.overlapping_near(query_lo, query_hi, o.x, thr) {
        let tr = &tracks[ti as usize];
        if p.tonal_only && !tr.engine.tonal() {
            continue;
        }
        // The distance threshold already excludes every explained CPA. The same aircraft
        // can return much closer, so check those other passes against the detections too.
        for cpa in cpas_in(tr, o.x, scan_lo, scan_hi, thr) {
            // Missing coverage cannot establish a silent pass. Apply the same support
            // limits as a positive match before allowing this passage to reduce evidence.
            if !cpa.interior || tr.gap_at(cpa.t_e) > p.max_gap_s {
                continue;
            }
            let t_rec = if ordinary_still_air {
                cpa.t_r(c)
            } else {
                cpa.t_r_fit_p(&prop_for(atmo, o, tr, cpa.t_e))
            } - cand.t_start_utc;
            if !(30.0..=p.duration - 30.0).contains(&t_rec) {
                continue;
            }
            if !heard.iter().any(|&h| (h - t_rec).abs() <= 25.0) {
                out.push(format!(
                    "{} {} d={:.0} m at t_rec={:.0} s",
                    tr.key, tr.typ, cpa.d, t_rec
                ));
            }
        }
    }
    out
}

/// Each event's own best clock (relative to the joint clock) at the candidate's place.
/// An event's own preferred clock under the same fixed-clock scoring and
/// quarter-second scan used for every locating match.
fn free_clock(
    o: &Obs,
    t_start: f64,
    ev: &SearchEvent,
    tr: &TrackModel,
    t_e_guess: f64,
    p: &SearchParams,
    atmo: &dyn Atmosphere,
) -> Option<f64> {
    if ev.tr_t.len() != ev.tr_f.len() || !t_start.is_finite() {
        return None;
    }
    let (&first, &last) = (ev.tr_t.first()?, ev.tr_t.last()?);
    if !first.is_finite() || !last.is_finite() {
        return None;
    }
    let cpa = tr.cpa_nearest_time(o.x, t_e_guess, 30.0)?;
    let prop = prop_for(atmo, o, tr, cpa.t_e);
    let (lo, hi) = (t_start - 30.0, t_start + 30.0);
    let g = RatioGrid::build(
        tr,
        o.x,
        &prop,
        lo + first - 1.0,
        hi + last + 1.0,
        0.2,
        p.max_gap_s,
    );
    let mut best_offset = None;
    let mut best_chi = f64::INFINITY;
    let mut scratch = TraceScratch::default();
    let possible = trace_coverage_possible(&g, &ev.tr_t);
    for quarter_seconds in -120..=120 {
        let ts = t_start + f64::from(quarter_seconds) * 0.25;
        if !possible(ts) {
            continue;
        }
        let r = trace_chi(
            &ev.tr_t,
            &ev.tr_f,
            &|tu| g.at(tu),
            ts,
            ev,
            prop.source_tone_scale(cpa.vel),
            ev.sigma_hz,
            p.cap_sigma,
            true,
            &mut scratch,
        );
        if r.cov >= MIN_TRACE_COVERAGE
            && r.f0.is_finite()
            && r.rms.is_finite()
            && r.chi.is_finite()
            && r.chi < best_chi
        {
            best_chi = r.chi;
            best_offset = Some(ts - t_start);
        }
    }
    best_offset
}

fn free_clocks(
    cand: &Candidate,
    o: &Obs,
    evs: &[SearchEvent],
    tracks: &[TrackModel],
    p: &SearchParams,
    atmo: &dyn Atmosphere,
) -> Vec<Option<f64>> {
    cand.trk
        .iter()
        .zip(&cand.events)
        .map(|(&(ei, ti), m)| {
            free_clock(
                o,
                cand.t_start_utc,
                &evs[ei],
                &tracks[ti as usize],
                m.cpa_emission_utc(),
                p,
                atmo,
            )
        })
        .collect()
}

/// Rebuild the reported evidence at the refined position and its already-profiled clock.
/// Weak confirmers may fall away, but every assignment that defined the confidence contour
/// must survive. Refitting the clock on all matches here would undo the calibrated core fit.
fn refresh_refined_candidate(
    top: &Candidate,
    refined: &RefineResult,
    inp: &SearchInputs,
    evs: &[SearchEvent],
    p: &SearchParams,
    nulls: &[EventNull],
    tix: &TimeIndex,
) -> Option<Candidate> {
    if top.trk.len() != top.events.len()
        || !p.region.contains(refined.lat, refined.lon)
        || !refined.t_start_utc.is_finite()
        || refined.t_start_utc < p.start_lo - 1.0
        || refined.t_start_utc > p.start_hi + 1.0
    {
        return None;
    }
    let o = observer(refined.lat, refined.lon, inp.fine_dem);
    let core_only = top.events.iter().filter(|m| m.core).count() >= 2;
    let required = |k: usize| !core_only || top.events[k].core;
    // Keep the locating passes if a moved observer makes an optional match collapse onto
    // the same physical pass. The original order is preserved within each group.
    let mut order: Vec<usize> = (0..top.events.len()).collect();
    order.sort_by_key(|&k| !required(k));
    let mut used_cpas: Vec<(u32, f64)> = Vec::new();
    let mut must_keep = Vec::new();
    let mut fresh = Candidate {
        lat: refined.lat,
        lon: refined.lon,
        elev_m: o.z,
        t_start_utc: refined.t_start_utc,
        lock_checked: true,
        confirmation_checked: top.confirmation_checked,
        ..Candidate::default()
    };
    let mut scratch = TraceScratch::default();
    for k in order {
        let (ei, ti) = top.trk[k];
        let old = &top.events[k];
        let fitted = (|| {
            let ev = evs.get(ei)?;
            let tr = inp.tracks.get(ti as usize)?;
            let cpa = tr.cpa_nearest_time(o.x, old.cpa_emission_utc(), 150.0)?;
            let prop = prop_for(inp.atmo, &o, tr, cpa.t_e);
            // An optional confirmer stays under `best_confirmer`'s rule, with no slack.
            let slack = if required(k) {
                LOCATING_GATE_SLACK
            } else {
                0.0
            };
            let fitted_time = cpa.t_r_fit_p(&prop);
            if !gates_ok(ev, &cpa, &prop, slack)
                || tr.gap_at(cpa.t_e) > p.max_gap_s
                || !fitted_time.is_finite()
                || (fitted_time - fresh.t_start_utc - ev.t_rec).abs() > ev.t_tol + 3.0
                || used_cpas
                    .iter()
                    .any(|&(used, te)| used == ti && (cpa.t_e - te).abs() < SAME_FLIGHT_MIN_DT_S)
            {
                return None;
            }
            let lo = fresh.t_start_utc + *ev.tr_t.first()? - 1.0;
            let hi = fresh.t_start_utc + *ev.tr_t.last()? + 1.0;
            let grid = RatioGrid::build(tr, o.x, &prop, lo, hi, 0.2, p.max_gap_s);
            let fit = trace_chi(
                &ev.tr_t,
                &ev.tr_f,
                &|tu| grid.at(tu),
                fresh.t_start_utc,
                ev,
                prop.source_tone_scale(cpa.vel),
                ev.sigma_hz,
                p.cap_sigma,
                true,
                &mut scratch,
            );
            (fit.chi <= p.kappa && fit.cov >= MIN_TRACE_COVERAGE)
                .then(|| (cpa.t_e, make_match(ev, tr, &cpa, fit, &prop, &old.role)))
        })();
        let Some((te, matched)) = fitted else {
            if required(k) {
                return None;
            }
            continue;
        };
        fresh.events.push(matched);
        fresh.trk.push((ei, ti));
        used_cpas.push((ti, te));
        must_keep.push(required(k));
    }
    let clocks = free_clocks(&fresh, &o, evs, inp.tracks, p, inp.atmo);
    for k in (0..fresh.events.len()).rev() {
        fresh.events[k].dt_free = clocks[k];
        if !clocks[k].is_some_and(|dt| dt.is_finite() && dt.abs() <= lock_tol(&evs[fresh.trk[k].0]))
        {
            if must_keep[k] {
                return None;
            }
            fresh.events.remove(k);
            fresh.trk.remove(k);
        }
    }
    let first = fresh.events.first()?;
    if !fresh.events.iter().any(|m| m.event != first.event) {
        return None;
    }
    fresh.n_explained = fresh.events.len();
    fresh.fit_score = fit_score(&fresh.events, evs, p.kappa);
    fresh.pair_chi = fresh
        .events
        .iter()
        .zip(&fresh.trk)
        .map(|(m, &(ei, _))| evs[ei].n_eff * m.chi)
        .sum::<f64>()
        / fresh.trk.iter().map(|&(ei, _)| evs[ei].n_eff).sum::<f64>();
    fresh.unheard_close_passes =
        unheard_passes(&fresh, &o, inp.tracks, tix, &inp.heard_times, p, inp.atmo);
    fresh.score = evidence(&mut fresh.events, nulls, fresh.unheard_close_passes.len());
    Some(fresh)
}

/// Lock check with pruning: while some event's own clock is further than max(t_tol, 4 s) from
/// the joint clock, drop the worst such event and refit the joint clock and every match on the
/// rest. Leaves `dt_free` set on every remaining match.
fn lock_prune(
    cand: &mut Candidate,
    evs: &[SearchEvent],
    tracks: &[TrackModel],
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    dem: &dyn Elevation,
) {
    let o = observer(cand.lat, cand.lon, dem);
    for _ in 0..cand.events.len() {
        let dts = free_clocks(cand, &o, evs, tracks, p, atmo);
        for (m, d) in cand.events.iter_mut().zip(&dts) {
            m.dt_free = *d;
        }
        let worst = cand
            .trk
            .iter()
            .zip(&dts)
            .enumerate()
            .filter_map(|(k, (&(ei, _), d))| {
                let tol = lock_tol(&evs[ei]);
                d.filter(|d| d.abs() > tol).map(|d| (k, d.abs() / tol))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((k, _)) = worst else { break };
        cand.events.remove(k);
        cand.trk.remove(k);
        cand.n_explained = cand.events.len();
        if cand.events.is_empty() {
            break;
        }
        // refit the joint clock and the matches on the remaining events
        let assign: Vec<(usize, u32, f64)> = cand
            .trk
            .iter()
            .zip(&cand.events)
            .map(|(&(ei, ti), m)| (ei, ti, m.cpa_emission_utc()))
            .collect();
        let Some(pe) = eval_point(&o, &assign, evs, tracks, p, atmo, true, false, false) else {
            break;
        };
        let roles: Vec<String> = cand.events.iter().map(|m| m.role.clone()).collect();
        cand.events = assign
            .iter()
            .enumerate()
            .map(|(k, &(ei, ti, _))| {
                make_match(
                    &evs[ei],
                    &tracks[ti as usize],
                    &pe.cpas[k],
                    pe.chis[k],
                    &pe.props[k],
                    &roles[k],
                )
            })
            .collect();
        cand.t_start_utc = pe.t_s;
    }
}

/// Restore confirmation lost only because the initially best flight failed its
/// independent clock. Keep the original pruning and its final shared clock; a
/// replacement never refits that clock or revives a collapsed locating candidate.
/// Previously selected confirmers retain first choice. For an admitted candidate,
/// an already-unmatched event can then claim a pass that pruning freed, under the
/// same exact gates and independent clock. It cannot search unrelated new passes.
fn lock_prune_with_confirmer_recovery(
    cand: &mut Candidate,
    evs: &[SearchEvent],
    tracks: &[TrackModel],
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    dem: &dyn Elevation,
    tix: &TimeIndex,
) {
    let previous: Vec<_> = cand
        .trk
        .iter()
        .zip(&cand.events)
        .filter(|(_, matched)| matched.role == "confirmer")
        .map(|(&(ei, ti), matched)| (ei, ti, matched.cpa_emission_utc()))
        .collect();
    let unmatched: Vec<_> = (0..evs.len())
        .filter(|ei| cand.confirmation_checked && !cand.trk.iter().any(|&(used, _)| used == *ei))
        .collect();
    lock_prune(cand, evs, tracks, p, atmo, dem);
    if !has_distinct_events(cand) {
        return;
    }
    let missing: Vec<_> = previous
        .into_iter()
        .filter(|&(ei, _, _)| !cand.trk.iter().any(|&(used, _)| used == ei))
        .collect();
    if missing.is_empty() {
        return;
    }
    let o = observer(cand.lat, cand.lon, dem);
    let mut geometry = ConfirmationGeometry::new(&o, tracks);
    for &(ei, _, _) in &missing {
        let exclude: Vec<(u32, f64)> = cand
            .trk
            .iter()
            .zip(&cand.events)
            .map(|(&(_, ti), matched)| (ti, matched.cpa_emission_utc()))
            .collect();
        if let Some((_, matched, ti)) = best_confirmer_with_clock_gate(
            &mut geometry,
            cand.t_start_utc,
            &evs[ei],
            tix,
            p,
            atmo,
            &exclude,
            true,
        ) {
            cand.events.push(matched);
            cand.trk.push((ei, ti));
        }
    }
    let freed: Vec<_> = missing.iter().map(|&(_, ti, te)| (ti, te)).collect();
    for ei in unmatched {
        let exclude: Vec<_> = cand
            .trk
            .iter()
            .zip(&cand.events)
            .map(|(&(_, ti), matched)| (ti, matched.cpa_emission_utc()))
            .collect();
        let mut best: Option<(f64, EventMatch, u32)> = None;
        visit_confirmers_with_clock_gate(
            &mut geometry,
            cand.t_start_utc,
            &evs[ei],
            tix,
            p,
            atmo,
            &exclude,
            true,
            Some(&freed),
            |_| true,
            |chi, matched, ti| {
                if best.as_ref().is_none_or(|old| chi < old.0) {
                    best = Some((chi, matched, ti));
                }
            },
        );
        if let Some((_, matched, ti)) = best {
            cand.events.push(matched);
            cand.trk.push((ei, ti));
            if cand.fine_score.is_some() {
                cand.fine_assignment_changed = true;
            }
        }
    }
    cand.n_explained = cand.events.len();
}

/// Every candidate admitted by max_confirm receives the same opportunity to recover
/// an extra event before ranking. Expanding only the leaders after sorting could leave
/// a stronger rival below the ordinary twenty-candidate clock-check frontier.
fn confirm_candidates(
    cands: &mut [Candidate],
    evs: &[SearchEvent],
    inp: &SearchInputs<'_>,
    p: &SearchParams,
    nulls: &[EventNull],
    tix: &TimeIndex,
    progress: &(dyn Fn(&str) + Sync),
) {
    let n_conf = cands.len();
    let done = AtomicUsize::new(0);
    cands.par_iter_mut().for_each(|cand| {
        cand.confirmation_checked = true;
        let k = done.fetch_add(1, Ordering::Relaxed);
        if k.is_multiple_of(500) && k > 0 {
            progress(&format!("confirmers {k}/{n_conf}"));
        }
        let o = observer(cand.lat, cand.lon, inp.fine_dem);
        let mut geometry = ConfirmationGeometry::new(&o, inp.tracks);
        let used: Vec<usize> = cand.trk.iter().map(|t| t.0).collect();
        for (ek, ev) in evs.iter().enumerate() {
            if used.contains(&ek) {
                continue;
            }
            let exclude: Vec<_> = cand
                .trk
                .iter()
                .zip(&cand.events)
                .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                .collect();
            if let Some((_, matched, ti)) = best_confirmer_with_geometry(
                &mut geometry,
                cand.t_start_utc,
                ev,
                tix,
                p,
                inp.atmo,
                &exclude,
            ) {
                cand.events.push(matched);
                cand.trk.push((ek, ti));
            }
        }
        drop(geometry);
        if cand.events.len() < evs.len() && cand.events.iter().any(|m| m.role == "confirmer") {
            lock_prune_with_confirmer_recovery(
                cand,
                evs,
                inp.tracks,
                p,
                inp.atmo,
                inp.fine_dem,
                tix,
            );
            recover_confirmer_collisions(cand, evs, inp, p, nulls, tix);
            cand.lock_checked = true;
        }
        cand.n_explained = cand.events.len();
        cand.fit_score = fit_score(&cand.events, evs, p.kappa);
        cand.unheard_close_passes =
            unheard_passes(cand, &o, inp.tracks, tix, &inp.heard_times, p, inp.atmo);
        cand.score = evidence(&mut cand.events, nulls, cand.unheard_close_passes.len());
    });
}

/// A broad optional event can greedily claim the only pass available to a narrower
/// event, even though the broad event has another clock-consistent explanation.
/// Try complete one-pass swaps at this fixed observer and clock, in fit order, then
/// a two-pass displacement only after those swaps reach their fixed point.
/// Locating matches never move; every new assignment must pass its own clock and the candidate must
/// improve its explained-event count without losing fit score or calibrated evidence.
/// Each successful swap adds an existing independent event, so reaching a fixed point
/// is bounded by that original event list, without admitting another candidate.
fn recover_confirmer_collisions(
    cand: &mut Candidate,
    evs: &[SearchEvent],
    inp: &SearchInputs<'_>,
    p: &SearchParams,
    nulls: &[EventNull],
    tix: &TimeIndex,
) {
    if !cand.confirmation_checked
        || !has_distinct_events(cand)
        || cand.trk.len() != cand.events.len()
        || !cand.events.iter().any(|m| m.role == "confirmer")
    {
        return;
    }
    let o = observer(cand.lat, cand.lon, inp.fine_dem);
    let mut geometry = ConfirmationGeometry::new(&o, inp.tracks);
    let fixed: Vec<_> = cand
        .trk
        .iter()
        .zip(&cand.events)
        .filter(|(_, m)| m.role != "confirmer")
        .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
        .collect();
    let rescore = |candidate: &mut Candidate| {
        candidate.n_explained = candidate.events.len();
        candidate.fit_score = fit_score(&candidate.events, evs, p.kappa);
        candidate.unheard_close_passes = unheard_passes(
            candidate,
            &o,
            inp.tracks,
            tix,
            &inp.heard_times,
            p,
            inp.atmo,
        );
        candidate.score = evidence(
            &mut candidate.events,
            nulls,
            candidate.unheard_close_passes.len(),
        );
    };
    loop {
        let mut added = false;
        for (ei, ev) in evs.iter().enumerate() {
            if cand.trk.iter().any(|&(used, _)| used == ei) {
                continue;
            }
            // The best match can belong to an event with no alternative. Qualify
            // occupied passes once so that failure leaves the next collision eligible.
            // Stable sorting retains the ordinary scan's first-choice/tie behavior.
            let occupied: Vec<_> = cand
                .trk
                .iter()
                .zip(&cand.events)
                .filter(|(_, m)| m.role == "confirmer")
                .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                .collect();
            let mut choices = Vec::new();
            visit_confirmers_with_clock_gate(
                &mut geometry,
                cand.t_start_utc,
                ev,
                tix,
                p,
                inp.atmo,
                &fixed,
                true,
                Some(&occupied),
                |_| true,
                |chi, matched, ti| choices.push((chi, matched, ti)),
            );
            choices.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut attempted = Vec::new();
            for (_, matched, ti) in choices {
                if attempted.iter().any(|&(tried_track, tried_time)| {
                    tried_track == ti
                        && same_used_pass(
                            &inp.tracks[ti as usize],
                            o.x,
                            matched.cpa_emission_utc(),
                            tried_time,
                        )
                }) {
                    continue;
                }
                attempted.push((ti, matched.cpa_emission_utc()));
                let mut collisions = cand.trk.iter().zip(&cand.events).enumerate().filter(
                    |&(_, (&(_, used), m))| {
                        used == ti
                            && same_used_pass(
                                &inp.tracks[ti as usize],
                                o.x,
                                matched.cpa_emission_utc(),
                                m.cpa_emission_utc(),
                            )
                    },
                );
                let Some((k, (&(old_ei, _), old))) = collisions.next() else {
                    continue;
                };
                if collisions.next().is_some()
                    || old.role != "confirmer"
                    || !old
                        .dt_free
                        .is_some_and(|dt| dt.is_finite() && dt.abs() <= lock_tol(&evs[old_ei]))
                {
                    continue;
                }
                let mut exclude: Vec<_> = cand
                    .trk
                    .iter()
                    .zip(&cand.events)
                    .enumerate()
                    .filter(|&(j, _)| j != k)
                    .map(|(_, (&(_, track), m))| (track, m.cpa_emission_utc()))
                    .collect();
                exclude.push((ti, matched.cpa_emission_utc()));
                let Some((_, replacement, replacement_ti)) = best_confirmer_with_clock_gate(
                    &mut geometry,
                    cand.t_start_utc,
                    &evs[old_ei],
                    tix,
                    p,
                    inp.atmo,
                    &exclude,
                    true,
                ) else {
                    continue;
                };
                let mut proposal = cand.clone();
                proposal.events[k] = replacement;
                proposal.trk[k].1 = replacement_ti;
                proposal.events.push(matched);
                proposal.trk.push((ei, ti));
                if proposal.fine_score.is_some() {
                    proposal.fine_assignment_changed = true;
                }
                rescore(&mut proposal);
                // Pruning may have changed the original clock and matches. Compare both
                // complete explanations with the same current nulls and unheard-pass costs.
                let mut original = cand.clone();
                rescore(&mut original);
                if proposal.score.is_finite()
                    && original.score.is_finite()
                    && proposal.fit_score.is_finite()
                    && original.fit_score.is_finite()
                    && proposal.score >= original.score
                    && proposal.fit_score >= original.fit_score
                {
                    *cand = proposal;
                    added = true;
                    break;
                }
            }
        }
        if !added {
            let Some(proposal) = second_confirmer_displacement(
                cand,
                evs,
                p,
                inp.atmo,
                tix,
                &mut geometry,
                &rescore,
            ) else {
                break;
            };
            *cand = proposal;
        }
    }
}

/// Physical-pass proximity is not transitive: two new CPA seeds can each map to
/// distinct old owners while overlapping one another. Check the final assignment.
fn distinct_physical_passes(tracks: &[TrackModel], o: &Obs, passes: &[(u32, f64)]) -> bool {
    passes.iter().enumerate().all(|(k, &(ti, te))| {
        passes[k + 1..].iter().all(|&(other, other_te)| {
            ti != other || !same_used_pass(&tracks[ti as usize], o.x, te, other_te)
        })
    })
}

/// An unmatched event can need X while X's owner needs occupied Y and Y's owner
/// has a free alternative Z. Qualify each owner's occupied choices and free exit
/// once at this candidate state. A returned proposal adds one event; the caller
/// then resumes ordinary swaps with fresh caches. The chain never moves a third owner.
fn second_confirmer_displacement(
    cand: &Candidate,
    evs: &[SearchEvent],
    p: &SearchParams,
    atmo: &dyn Atmosphere,
    tix: &TimeIndex,
    geometry: &mut ConfirmationGeometry<'_>,
    rescore: &impl Fn(&mut Candidate),
) -> Option<Candidate> {
    let (o, tracks) = (geometry.observer, geometry.tracks);
    let movable: Vec<_> = cand
        .trk
        .iter()
        .zip(&cand.events)
        .map(|(&(ei, _), m)| {
            m.role == "confirmer"
                && m.dt_free
                    .is_some_and(|dt| dt.is_finite() && dt.abs() <= lock_tol(&evs[ei]))
        })
        .collect();
    if movable.iter().filter(|&&yes| yes).count() < 2 || cand.events.len() == evs.len() {
        return None;
    }
    let used: Vec<_> = cand
        .trk
        .iter()
        .zip(&cand.events)
        .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
        .collect();
    let occupied: Vec<_> = used
        .iter()
        .zip(&movable)
        .filter_map(|(&pass, &yes)| yes.then_some(pass))
        .collect();
    let owner = |ti, te| {
        let mut matches = used.iter().enumerate().filter(|&(_, &(used_ti, used_te))| {
            used_ti == ti && same_used_pass(&tracks[ti as usize], o.x, te, used_te)
        });
        let (k, _) = matches.next()?;
        (matches.next().is_none() && movable[k]).then_some(k)
    };
    let mut original = cand.clone();
    rescore(&mut original);
    if !original.score.is_finite() || !original.fit_score.is_finite() {
        return None;
    }
    let mut bridges: Vec<Option<Vec<(EventMatch, u32, usize)>>> = vec![None; cand.events.len()];
    let mut exits: Vec<Option<Option<(f64, EventMatch, u32)>>> = vec![None; cand.events.len()];
    for (ei, ev) in evs.iter().enumerate() {
        if cand.trk.iter().any(|&(used, _)| used == ei) {
            continue;
        }
        let mut choices = Vec::new();
        visit_confirmers_with_clock_gate(
            geometry,
            cand.t_start_utc,
            ev,
            tix,
            p,
            atmo,
            &[],
            true,
            Some(&occupied),
            |_| true,
            |_, matched, ti| {
                if let Some(k) = owner(ti, matched.cpa_emission_utc()) {
                    choices.push((matched, ti, k));
                }
            },
        );
        choices.sort_by(|a, b| a.0.chi.total_cmp(&b.0.chi));
        let mut tried = vec![false; cand.events.len()];
        for (matched, ti, first) in choices {
            if std::mem::replace(&mut tried[first], true) {
                continue;
            }
            if bridges[first].is_none() {
                let mut alternatives = Vec::new();
                visit_confirmers_with_clock_gate(
                    geometry,
                    cand.t_start_utc,
                    &evs[cand.trk[first].0],
                    tix,
                    p,
                    atmo,
                    &[used[first]],
                    true,
                    Some(&occupied),
                    |_| true,
                    |_, replacement, replacement_ti| {
                        if let Some(second) = owner(replacement_ti, replacement.cpa_emission_utc())
                            && second != first
                        {
                            alternatives.push((replacement, replacement_ti, second));
                        }
                    },
                );
                alternatives.sort_by(|a, b| a.0.chi.total_cmp(&b.0.chi));
                let mut seen = vec![false; cand.events.len()];
                alternatives.retain(|(_, _, k)| !std::mem::replace(&mut seen[*k], true));
                bridges[first] = Some(alternatives);
            }
            for (bridge, bridge_ti, second) in bridges[first].as_ref().unwrap() {
                if exits[*second].is_none() {
                    exits[*second] = Some(best_confirmer_with_clock_gate(
                        geometry,
                        cand.t_start_utc,
                        &evs[cand.trk[*second].0],
                        tix,
                        p,
                        atmo,
                        &used,
                        true,
                    ));
                }
                let Some((_, exit, exit_ti)) = exits[*second].as_ref().and_then(Option::as_ref) else {
                    continue;
                };
                let mut proposal = cand.clone();
                proposal.events[first] = bridge.clone();
                proposal.trk[first].1 = *bridge_ti;
                proposal.events[*second] = exit.clone();
                proposal.trk[*second].1 = *exit_ti;
                proposal.events.push(matched.clone());
                proposal.trk.push((ei, ti));
                let passes: Vec<_> = proposal
                    .trk
                    .iter()
                    .zip(&proposal.events)
                    .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                    .collect();
                if !distinct_physical_passes(tracks, o, &passes) {
                    continue;
                }
                if proposal.fine_score.is_some() {
                    proposal.fine_assignment_changed = true;
                }
                rescore(&mut proposal);
                if proposal.score.is_finite()
                    && proposal.fit_score.is_finite()
                    && proposal.score >= original.score
                    && proposal.fit_score >= original.fit_score
                {
                    return Some(proposal);
                }
            }
        }
    }
    None
}

/// Score named (event id, track key) pairs at one observer point with the full search model
/// (no gates): the joint clock (searched within +-`clock_tol` s of `t_start_guess`), and each
/// event's match. For diagnostics and `fdop explain`.
pub fn explain_at(
    inp: &SearchInputs,
    p: &SearchParams,
    lat: f64,
    lon: f64,
    t_start_guess: f64,
    clock_tol: f64,
    pairs: &[(String, String)],
) -> Result<Candidate, String> {
    let o = observer(lat, lon, inp.fine_dem);
    let mut assign = Vec::new();
    for (eid, key) in pairs {
        let ei = inp
            .events
            .iter()
            .position(|e| &e.id == eid)
            .ok_or_else(|| format!("no search event {eid}"))?;
        let ev = &inp.events[ei];
        let t_heard = t_start_guess + ev.t_rec;
        let (ti, cpa) = if matching_still_air(ev, p, inp.atmo) {
            let ti = inp
                .tracks
                .iter()
                .position(|t| {
                    (&t.key == key || t.icao.eq_ignore_ascii_case(key))
                        && t.t0() < t_heard
                        && t.t1() > t_heard - 60.0
                })
                .ok_or_else(|| format!("no track {key} around {t_heard:.0}"))?;
            let cpa = inp.tracks[ti]
                .cpa_nearest_time(o.x, t_heard - ev.d_gate[1].min(12_000.0) / p.c * 0.5, 300.0)
                .ok_or("no CPA")?;
            (ti, cpa)
        } else {
            // A fitted centre can precede the physical CPA. Choose the named retained
            // visit by that same fitted clock, including separate legs and returning passes.
            let obs = &o;
            inp.tracks
                .iter()
                .enumerate()
                .filter(|(_, tr)| &tr.key == key || tr.icao.eq_ignore_ascii_case(key))
                .flat_map(|(ti, tr)| {
                    tr.local_cpas(obs.x, tr.t0(), tr.t1())
                        .filter_map(move |cpa| {
                            let prop = prop_for(inp.atmo, obs, tr, cpa.t_e);
                            let dt = (cpa.t_r_fit_p(&prop) - t_heard).abs();
                            dt.is_finite().then_some((ti, cpa, dt))
                        })
                })
                .min_by(|a, b| {
                    b.1.interior
                        .cmp(&a.1.interior)
                        .then_with(|| a.2.total_cmp(&b.2))
                })
                .map(|(ti, cpa, _)| (ti, cpa))
                .ok_or_else(|| format!("no track {key} around {t_heard:.0}"))?
        };
        assign.push((ei, ti as u32, cpa.t_e));
    }
    let mut pp = p.clone();
    pp.start_lo = t_start_guess - clock_tol;
    pp.start_hi = t_start_guess + clock_tol;
    let evs = &inp.events;
    let pe = eval_point(
        &o, &assign, evs, inp.tracks, &pp, inp.atmo, true, false, false,
    )
    .ok_or("evaluation failed")?;
    let events: Vec<EventMatch> = assign
        .iter()
        .enumerate()
        .map(|(k, &(ei, ti, _))| {
            make_match(
                &evs[ei],
                &inp.tracks[ti as usize],
                &pe.cpas[k],
                pe.chis[k],
                &pe.props[k],
                "explain",
            )
        })
        .collect();
    let mut cand = Candidate {
        lat,
        lon,
        elev_m: o.z,
        t_start_utc: pe.t_s,
        n_explained: events.len(),
        score: f64::NAN,
        fit_score: fit_score(&events, evs, p.kappa),
        pair_chi: pe.total / assign.iter().map(|a| evs[a.0].n_eff).sum::<f64>(),
        unheard_close_passes: Vec::new(),
        trk: assign.iter().map(|a| (a.0, a.1)).collect(),
        lock_checked: false,
        confirmation_checked: false,
        fine_score: None,
        fine_assignment_changed: false,
        events,
    };
    let dts = free_clocks(&cand, &o, evs, inp.tracks, &pp, inp.atmo);
    for (m, d) in cand.events.iter_mut().zip(dts) {
        m.dt_free = d;
    }
    Ok(cand)
}

/// Re-score the winner's (event, flight) assignment on a fine grid; the confidence region is
/// where the calibrated total chi-square is within 5.99 (2 dof, 95 %) of its minimum.
/// Event noise scales come from an initial uncalibrated fit and stay fixed for the spatial
/// search, shared-clock profiling and any subsequent window expansions.
fn refine_winner(
    top: &Candidate,
    evs: &[SearchEvent],
    tracks: &[TrackModel],
    p: &SearchParams,
    dem: &dyn Elevation,
    atmo: &dyn Atmosphere,
) -> Option<RefineResult> {
    // locate with the core matches (clean, locked, better than chance); weak confirmers are
    // reported but must not drag the position
    let mut assign: Vec<(usize, u32, f64)> = top
        .trk
        .iter()
        .zip(&top.events)
        .filter(|(_, m)| m.core)
        .map(|(&(ei, ti), m)| (ei, ti, m.cpa_emission_utc()))
        .collect();
    if assign.len() < 2 {
        assign = top
            .trk
            .iter()
            .zip(&top.events)
            .map(|(&(ei, ti), m)| (ei, ti, m.cpa_emission_utc()))
            .collect();
    }
    // Expand clipped contours; resample contours too narrow for the current grid.
    let mut q = p.clone();
    let (mut lat0, mut lon0) = (top.lat, top.lon);
    let mut out = None;
    let mut weights = None;
    for _ in 0..3 {
        let r = refine_on(
            lat0,
            lon0,
            &assign,
            evs,
            tracks,
            &q,
            dem,
            atmo,
            &mut weights,
        )?;
        let done = !r.radius_lower_bound && r.region_cells > 0;
        let resample = r.region_cells == 0;
        (lat0, lon0) = (r.lat, r.lon);
        out = Some(r);
        if done {
            break;
        }
        if resample {
            q.refine_step_m *= 0.5;
        } else {
            q.refine_half_m *= 2.0;
            q.refine_step_m *= 2.0;
        }
    }
    out
}

/// Bounded pattern search in the original grid's ENU frame. Every accepted move is
/// evaluated with the physical model; interpolation never substitutes for a trace fit.
fn polish_grid_minimum(
    mut best: (f64, f64, f64),
    half_m: f64,
    grid_step_m: f64,
    mut score: impl FnMut(f64, f64) -> Option<f64>,
) -> (f64, f64, f64) {
    let mut step = grid_step_m * 0.5;
    for _ in 0..64 {
        if step < 0.25 {
            break;
        }
        let mut next = best;
        for (de, dn) in [
            (-1.0, -1.0),
            (0.0, -1.0),
            (1.0, -1.0),
            (-1.0, 0.0),
            (1.0, 0.0),
            (-1.0, 1.0),
            (0.0, 1.0),
            (1.0, 1.0),
        ] {
            let e = (best.0 + de * step).clamp(-half_m, half_m);
            let n = (best.1 + dn * step).clamp(-half_m, half_m);
            if let Some(cost) = score(e, n)
                && cost.is_finite()
                && cost < next.2
            {
                next = (e, n, cost);
            }
        }
        if next.2 < best.2 {
            best = next;
        } else {
            step *= 0.5;
        }
    }
    best
}

/// Profile an edge between the neighbors of its best sampled node. This finds narrow,
/// rotated contours that cross a boundary between grid nodes, using actual trace fits.
fn polish_edge_minimum(
    mut best: (f64, f64),
    lo: f64,
    hi: f64,
    grid_step_m: f64,
    score: impl Fn(f64) -> Option<f64>,
) -> (f64, f64) {
    let mut step = grid_step_m * 0.5;
    for _ in 0..64 {
        if step < 0.25 {
            break;
        }
        let mut next = best;
        for sign in [-1.0, 1.0] {
            let t = (best.0 + sign * step).clamp(lo, hi);
            if let Some(cost) = score(t)
                && cost.is_finite()
                && cost < next.1
            {
                next = (t, cost);
            }
        }
        if next.1 < best.1 {
            best = next;
        } else {
            step *= 0.5;
        }
    }
    best
}

/// One refinement grid of `p.refine_half_m` / `p.refine_step_m` around (lat0, lon0).
/// The first window estimates fixed event weights; later windows reuse that calibration.
#[allow(clippy::too_many_arguments)]
fn refine_on(
    lat0: f64,
    lon0: f64,
    assign: &[(usize, u32, f64)],
    evs: &[SearchEvent],
    tracks: &[TrackModel],
    p: &SearchParams,
    dem: &dyn Elevation,
    atmo: &dyn Atmosphere,
    weights: &mut Option<Vec<f64>>,
) -> Option<RefineResult> {
    let grid = local_grid(lat0, lon0, p.refine_half_m, p.refine_step_m);
    let frame = Enu::new(lat0, lon0, 0.0);
    let half = grid.last()?.2;
    let evaluate_at = |east: f64, north: f64, w: Option<&[f64]>| {
        let (la, lo, _) = frame.to_geodetic([east, north, 0.0]);
        eval_point_weighted(
            &observer(la, lo, dem),
            assign,
            evs,
            tracks,
            p,
            atmo,
            p.region.contains(la, lo),
            PointGates::Off,
            false,
            w,
            false,
        )
    };
    let evaluate = |w: Option<&[f64]>| -> Vec<Option<PointEval>> {
        grid.par_iter()
            .map(|&(la, lo, _, _)| {
                let o = observer(la, lo, dem);
                eval_point_weighted(
                    &o,
                    assign,
                    evs,
                    tracks,
                    p,
                    atmo,
                    p.region.contains(la, lo),
                    PointGates::Off,
                    false,
                    w,
                    false,
                )
            })
            .collect()
    };
    let best_index = |evals: &[Option<PointEval>]| {
        evals
            .iter()
            .enumerate()
            .filter_map(|(k, e)| e.as_ref().map(|pe| (k, pe.total)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k)
    };
    let mut evals = evaluate(weights.as_deref());
    let mut k_best = best_index(&evals)?;
    let polish = |k: usize, evals: &[Option<PointEval>], w: Option<&[f64]>| {
        let (_, _, east, north) = grid[k];
        let seed = (east, north, evals[k].as_ref()?.total);
        let best = polish_grid_minimum(seed, half, p.refine_step_m, |e, n| {
            evaluate_at(e, n, w).map(|pe| pe.total)
        });
        Some((best, evaluate_at(best.0, best.1, w)?))
    };
    let mut best = polish(k_best, &evals, weights.as_deref())?;
    if weights.is_none() {
        // Grid quantization is not measurement noise. Estimate scales at the polished
        // pilot, then freeze them for every subsequent point, clock and window.
        let pilot = &best.1;
        let calibrated: Vec<f64> = pilot
            .chis
            .iter()
            .zip(assign)
            .map(|(c, a)| ev_weight(&evs[a.0]) / c.chi.max(1.0))
            .collect();
        let reprofile = calibrated.iter().any(|&w| w != 1.0);
        *weights = Some(calibrated);
        if reprofile {
            // Reweighting cached cell scores alone would leave each shared clock fitted
            // to the wrong objective and can put the reported center off its own minimum.
            evals = evaluate(weights.as_deref());
            k_best = best_index(&evals)?;
            best = polish(k_best, &evals, weights.as_deref())?;
        }
    }
    let n = (p.refine_half_m / p.refine_step_m).round() as usize * 2 + 1;
    let mut boundary = Vec::with_capacity(4);
    for side in 0..4 {
        let index = |i| match side {
            0 => i,
            1 => (n - 1) * n + i,
            2 => i * n,
            _ => i * n + n - 1,
        };
        let Some((i, cost)) = (0..n)
            .filter_map(|i| evals[index(i)].as_ref().map(|pe| (i, pe.total)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        else {
            continue;
        };
        let coordinates = |t| match side {
            0 => (t, -half),
            1 => (t, half),
            2 => (-half, t),
            _ => (half, t),
        };
        let t0 = -half + i as f64 * p.refine_step_m;
        let edge = polish_edge_minimum(
            (t0, cost),
            (t0 - p.refine_step_m).max(-half),
            (t0 + p.refine_step_m).min(half),
            p.refine_step_m,
            |t| {
                let (e, n) = coordinates(t);
                evaluate_at(e, n, weights.as_deref()).map(|pe| pe.total)
            },
        );
        let (e, n) = coordinates(edge.0);
        boundary.push((e, n, edge.1));
        if edge.1 < best.0.2 {
            best = ((e, n, edge.1), evaluate_at(e, n, weights.as_deref())?);
        }
    }
    let ((best_e, best_n, t_best), best_eval) = best;
    let mut dchi = vec![vec![f64::NAN; n]; n];
    let (bla, blo, _) = frame.to_geodetic([best_e, best_n, 0.0]);
    let mut rmax: f64 = 0.0;
    let mut cells = 0usize;
    let mut edge = best_e.abs() >= half || best_n.abs() >= half;
    for (e, n, cost) in boundary {
        if cost - t_best <= 5.99 {
            edge = true;
            let (la, lo, _) = frame.to_geodetic([e, n, 0.0]);
            rmax = rmax.max(haversine_m(bla, blo, la, lo));
        }
    }
    for (k, e) in evals.iter().enumerate() {
        let (iy, ix) = (k / n, k % n);
        if let Some(pe) = e {
            let dc = pe.total - t_best;
            dchi[iy][ix] = dc;
            if dc <= 5.99 {
                cells += 1;
                // The grid is centered on the previous winner, not necessarily this
                // minimum. A small contour can still be clipped at any grid boundary.
                edge |= iy == 0 || iy + 1 == n || ix == 0 || ix + 1 == n;
                let (la, lo, _, _) = grid[k];
                rmax = rmax.max(haversine_m(bla, blo, la, lo));
            }
        }
    }
    let lats: Vec<f64> = (0..n).map(|iy| grid[iy * n].0).collect();
    let lons: Vec<f64> = (0..n).map(|ix| grid[ix].1).collect();
    let area_r = (cells as f64 * p.refine_step_m * p.refine_step_m / std::f64::consts::PI).sqrt();
    let floor = 75.0;
    // Half a cell diagonal covers an unsampled corner in two dimensions.
    let radius = (rmax + p.refine_step_m / std::f64::consts::SQRT_2).max(floor);
    Some(RefineResult {
        lat: bla,
        lon: blo,
        t_start_utc: best_eval.t_s,
        radius_m: radius,
        radius_basis: format!(
            "95% chi-square region (2 dof) of the joint trace fit over {} events ({}) on a {:.0} m contour grid, with position polished below grid spacing and shared clock profiled using fixed pilot-fit event noise scales; boundary minima checked between nodes; max extent {:.0} m, equal-area radius {:.0} m, floor {:.0} m{}",
            assign.len(),
            assign
                .iter()
                .map(|a| evs[a.0].id.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            p.refine_step_m,
            rmax,
            area_r,
            floor,
            if cells == 0 {
                "; contour unresolved between grid nodes (radius uses the grid padding and floor only)"
            } else if edge {
                "; region touches the refine window edge (radius is a lower bound)"
            } else {
                ""
            }
        ),
        radius_lower_bound: edge,
        step_m: p.refine_step_m,
        lats,
        lons,
        dchi2: dchi,
        region_cells: cells,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::cv_curve;
    use crate::track::straight_track;
    use fdop_types::FlatElevation;

    // Selection-only fixtures: these supplied losses do not model audio or flight physics.
    fn fine_selection_point(chis: [f64; 2], coverage: [f64; 2], clock: f64) -> PointEval {
        PointEval {
            t_s: clock,
            total: 21.0 * chis[0] + 4.0 * chis[1],
            chis: chis
                .into_iter()
                .zip(coverage)
                .map(|(chi, cov)| TraceFit {
                    chi,
                    cov,
                    f0: 100.0,
                    rms: 0.0,
                    brk: None,
                })
                .collect(),
            cpas: Vec::new(),
            props: Vec::new(),
        }
    }

    #[test]
    fn fine_grid_does_not_let_a_rejected_minimum_hide_an_eligible_point() {
        let valid = fine_selection_point([5.0, 5.0], [1.0, 1.0], 2.0);
        for rejected in [
            fine_selection_point([0.1, 20.0], [1.0, 1.0], 1.0),
            fine_selection_point([0.1, 0.1], [1.0, 0.59], 1.0),
        ] {
            // The original aggregate-only minimizer selected this cheaper point,
            // then discarded the entire grid when one aircraft failed its gate.
            assert!(rejected.total < valid.total);
            for order in [[&rejected, &valid], [&valid, &rejected]] {
                let mut selected: Option<&PointEval> = None;
                for point in order {
                    if fine_point_is_better(point, selected, 12.0) {
                        selected = Some(point);
                    }
                }
                assert!(std::ptr::eq(selected.unwrap(), &valid));
            }
        }
    }

    #[test]
    fn fine_grid_keeps_strict_order_among_eligible_points() {
        let first = fine_selection_point([4.0, 4.0], [1.0, 1.0], 1.0);
        let tie = fine_selection_point([4.0, 4.0], [1.0, 1.0], 2.0);
        let worse = fine_selection_point([5.0, 5.0], [1.0, 1.0], 3.0);
        let better = fine_selection_point([3.0, 3.0], [1.0, 1.0], 4.0);
        assert!(fine_point_is_better(&first, None, 12.0));
        assert!(!fine_point_is_better(&tie, Some(&first), 12.0));
        assert!(!fine_point_is_better(&worse, Some(&first), 12.0));
        assert!(fine_point_is_better(&better, Some(&first), 12.0));
    }

    #[test]
    fn fine_grid_uses_unchanged_trace_and_coverage_boundaries() {
        let boundary = fine_selection_point([12.0, 0.0], [0.6, 1.0], 1.0);
        assert!(fine_point_is_better(&boundary, None, 12.0));
        for rejected in [
            fine_selection_point([12.0_f64.next_up(), 0.0], [1.0, 1.0], 2.0),
            fine_selection_point([0.0, 0.0], [0.6_f64.next_down(), 1.0], 2.0),
            fine_selection_point([f64::NAN, 0.0], [1.0, 1.0], 2.0),
            fine_selection_point([f64::INFINITY, 0.0], [1.0, 1.0], 2.0),
        ] {
            assert!(!fine_point_is_better(&rejected, None, 12.0));
            assert!(!fine_point_is_better(&rejected, Some(&boundary), 12.0));
        }
    }

    // Collect only in tests, so the exhaustive oracle still checks the complete ordered
    // output. The production caller scores and releases each bounded output batch.
    #[allow(clippy::too_many_arguments)]
    fn join(
        hi: &[Hyp],
        hj: &[Hyp],
        ei: usize,
        ej: usize,
        r: f64,
        tt: f64,
        same_flight_min_dt: f64,
        t_base: f64,
    ) -> Vec<Joined> {
        let mut out = Vec::new();
        let (count, truncated) = join_batches(
            hi,
            hj,
            ei,
            ej,
            r,
            tt,
            same_flight_min_dt,
            t_base,
            usize::MAX,
            |batch| out.extend_from_slice(batch),
        );
        assert_eq!(count, out.len());
        assert!(!truncated);
        out
    }

    // Exhaustive reference: visit every input pair in the original bucket/insertion order.
    // No hash join, parallel chunks or intermediate candidate collection is used here.
    fn exhaustive_join(hi: &[Hyp], hj: &[Hyp], r: f64, tt: f64, t_base: f64) -> Vec<Joined> {
        let cell = |h: &Hyp| {
            (
                (h.e as f64 / r).floor() as i32,
                (h.n as f64 / r).floor() as i32,
                (h.t_s as f64 / tt).floor() as i64,
            )
        };
        let mut ordered: Vec<usize> = (0..hi.len()).collect();
        ordered.sort_by_key(|&i| (cell(&hi[i]), i));
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for b in hj {
            let kb = cell(b);
            for &ia in &ordered {
                let a = &hi[ia];
                let ka = cell(a);
                if (ka.0 - kb.0).abs() > 1
                    || (ka.1 - kb.1).abs() > 1
                    || (ka.2 - kb.2).abs() > 1
                    || ((a.e - b.e) as f64).powi(2) + ((a.n - b.n) as f64).powi(2) > r * r
                    || ((a.t_s - b.t_s) as f64).abs() > tt
                    || (a.trk == b.trk && ((a.t_e - b.t_e) as f64).abs() < SAME_FLIGHT_MIN_DT_S)
                {
                    continue;
                }
                let j = Joined {
                    ei: 2,
                    ej: 5,
                    ti: a.trk,
                    tj: b.trk,
                    te_i: a.t_e as f64 + t_base,
                    te_j: b.t_e as f64 + t_base,
                    e: 0.5 * (a.e + b.e) as f64,
                    n: 0.5 * (a.n + b.n) as f64,
                    t_s: 0.5 * (a.t_s + b.t_s) as f64 + t_base,
                };
                let Some(clock) = clock_cell(j.t_s) else {
                    continue;
                };
                if seen.insert((
                    j.ti,
                    j.tj,
                    (j.e / 600.0).floor() as i32,
                    (j.n / 600.0).floor() as i32,
                    clock,
                )) {
                    out.push(j);
                }
            }
        }
        out
    }

    #[test]
    fn pair_join_preserves_every_ordered_representative_across_batches() {
        let coordinates = [-1200.0, -600.25, -600.0, -0.25, 0.0, 299.75, 600.0, 1200.0];
        let hypothesis = |i: usize| Hyp {
            trk: (i % 7) as u32,
            t_e: 100.0 + (i % 13) as f32 * 15.0,
            e: coordinates[i % coordinates.len()],
            n: coordinates[(i / coordinates.len()) % coordinates.len()],
            t_s: (i % 9) as f32 * 10.0 - 40.0,
        };
        let hi: Vec<_> = (0..80).map(hypothesis).collect();
        // Repeated cells with different representatives straddle several worker chunks and
        // multiple bounded batches. A different representative would move the next trace fit.
        let hj: Vec<_> = (0..8205).map(|i| hypothesis((i * 17) % 97)).collect();
        let unique_hi: Vec<_> = (0..40)
            .map(|i| Hyp {
                trk: i,
                ..hypothesis(0)
            })
            .collect();
        let unique_hj: Vec<_> = (40..120)
            .map(|i| Hyp {
                trk: i,
                ..hypothesis(0)
            })
            .collect();
        let same: Vec<_> = [0.0, 29.75, 30.0, 30.25, 60.0]
            .into_iter()
            .map(|t_e| Hyp {
                t_e,
                ..hypothesis(0)
            })
            .collect();
        for (a, b) in [(&hi, &hj), (&unique_hi, &unique_hj), (&same, &same)] {
            for (r, tt, base) in [(600.0, 20.0, 0.0), (625.0, 30.0, 1_700_000_019.875)] {
                let expected = exhaustive_join(a, b, r, tt, base);
                assert!(!expected.is_empty());
                for workers in [1, 4] {
                    let actual = rayon::ThreadPoolBuilder::new()
                        .num_threads(workers)
                        .build()
                        .unwrap()
                        .install(|| join(a, b, 2, 5, r, tt, SAME_FLIGHT_MIN_DT_S, base));
                    assert_eq!(actual, expected, "workers={workers}, r={r}, tt={tt}");
                }
            }
        }
        assert!(join(&[], &hj, 2, 5, 600.0, 20.0, 30.0, 0.0).is_empty());
        assert!(join(&hi, &[], 2, 5, 600.0, 20.0, 30.0, 0.0).is_empty());
    }

    #[test]
    fn pair_join_streams_complete_pair_in_bounded_batches() {
        let h = Hyp {
            trk: 0,
            t_e: 100.0,
            e: 100.0,
            n: 100.0,
            t_s: 200.0,
        };
        let hi: Vec<_> = (0..4).map(|trk| Hyp { trk, ..h }).collect();
        let hj: Vec<_> = (100..8305).map(|trk| Hyp { trk, ..h }).collect();
        // All 32,820 flight pairs are distinct. Verify every ordered output without
        // retaining them, across both output boundaries and three input batches.
        for workers in [1, 4] {
            let mut visited = 0usize;
            let mut batches = 0usize;
            let mut largest = 0usize;
            let (count, truncated) = rayon::ThreadPoolBuilder::new()
                .num_threads(workers)
                .build()
                .unwrap()
                .install(|| {
                    join_batches(&hi, &hj, 2, 5, 600.0, 20.0, 30.0, 0.0, usize::MAX, |batch| {
                        assert!(!batch.is_empty());
                        assert!(batch.len() <= JOIN_OUTPUT_SEEDS);
                        batches += 1;
                        largest = largest.max(batch.len());
                        for j in batch {
                            assert_eq!(
                                *j,
                                Joined {
                                    ei: 2,
                                    ej: 5,
                                    ti: (visited % hi.len()) as u32,
                                    tj: 100 + (visited / hi.len()) as u32,
                                    te_i: 100.0,
                                    te_j: 100.0,
                                    e: 100.0,
                                    n: 100.0,
                                    t_s: 200.0,
                                }
                            );
                            visited += 1;
                        }
                    })
                });
            assert_eq!(visited, hi.len() * hj.len());
            assert_eq!(count, visited);
            assert!(!truncated);
            assert!(batches > 1);
            assert!(largest < count);
        }
    }

    #[test]
    fn pair_join_budget_keeps_the_exact_ordered_prefix_and_reports_real_cuts() {
        let h = Hyp {
            trk: 0,
            t_e: 100.0,
            e: 100.0,
            n: 100.0,
            t_s: 200.0,
        };
        let hi: Vec<_> = (0..4).map(|trk| Hyp { trk, ..h }).collect();
        // Repeated hypotheses straddle worker/input batches. Exhausting the budget
        // before a duplicate must not call it an unchecked independent representative.
        let hj: Vec<_> = (100..8305)
            .flat_map(|trk| [Hyp { trk, ..h }; 2])
            .collect();
        let expected = exhaustive_join(&hi, &hj, 600.0, 20.0, 0.0);
        assert_eq!(expected.len(), 4 * 8205);
        for workers in [1, 4] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(workers)
                .build()
                .unwrap();
            for budget in [
                0,
                1,
                JOIN_OUTPUT_SEEDS - 1,
                JOIN_OUTPUT_SEEDS,
                JOIN_OUTPUT_SEEDS + 1,
                expected.len() - 1,
                expected.len(),
                expected.len() + 1,
            ] {
                let mut actual = Vec::new();
                let (count, truncated) = pool.install(|| {
                    join_batches(&hi, &hj, 2, 5, 600.0, 20.0, 30.0, 0.0, budget, |batch| {
                        assert!(!batch.is_empty() && batch.len() <= JOIN_OUTPUT_SEEDS);
                        assert!(actual.len() + batch.len() <= budget);
                        actual.extend_from_slice(batch);
                    })
                });
                assert_eq!(count, budget.min(expected.len()));
                assert_eq!(truncated, budget < expected.len());
                assert_eq!(actual, expected[..count], "workers={workers}, budget={budget}");
            }
        }
        // A zero allowance is complete when the pair has no distinct eligible seed.
        for (a, b) in [(&[][..], &hj[..]), (&hi[..], &[][..]), (&hi[..1], &hi[..1])] {
            assert_eq!(
                join_batches(a, b, 2, 5, 600.0, 20.0, 30.0, 0.0, 0, |_| {
                    panic!("a zero budget must never invoke the quick checker")
                }),
                (0, false)
            );
        }
    }

    fn check_dense_pair_join(size: usize) {
        let a = Hyp {
            trk: 1,
            t_e: 100.0,
            e: 100.0,
            n: 100.0,
            t_s: 200.0,
        };
        let b = Hyp { trk: 2, ..a };
        let actual = join(&vec![a; size], &vec![b; size], 2, 5, 600.0, 20.0, 30.0, 0.0);
        assert_eq!(actual, exhaustive_join(&[a], &[b], 600.0, 20.0, 0.0));
    }

    #[test]
    #[ignore = "resource measurement: 16 million compatible hypothesis pairs"]
    fn dense_pair_join_keeps_one_seed_without_raw_pair_storage() {
        check_dense_pair_join(4096);
    }

    #[test]
    #[ignore = "resource measurement: 1 million compatible hypothesis pairs"]
    fn dense_pair_join_with_one_million_raw_matches() {
        check_dense_pair_join(1024);
    }

    #[test]
    fn rejected_join_cells_try_alternatives_without_replacing_successes() {
        let h = Hyp {
            trk: 0,
            t_e: 100.0,
            e: 100.0,
            n: 100.0,
            t_s: 200.0,
        };
        let hi: Vec<_> = [100.0, 200.0, 300.0]
            .into_iter()
            .map(|e| Hyp { e, ..h })
            .collect();
        let hj = vec![Hyp { trk: 1, ..h }; 65];
        let first = join(&hi, &hj, 0, 1, 600.0, 20.0, 30.0, 0.0);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].e, 100.0);
        let cell = joined_cell(&first[0]).unwrap();
        for budget in [0, 1, 2, usize::MAX] {
            let mut accepted = std::collections::HashSet::new();
            let mut checked = Vec::new();
            let (count, cut) = recover_joined(
                &hi,
                &hj,
                0,
                1,
                600.0,
                20.0,
                30.0,
                0.0,
                &mut accepted,
                budget,
                |batch| {
                    checked.extend_from_slice(batch);
                    (batch.iter().map(|j| j.e >= 175.0).collect(), false)
                },
            );
            assert_eq!(count, budget.min(2));
            assert_eq!(cut, budget < 2);
            assert_eq!(
                checked.iter().map(|j| j.e).collect::<Vec<_>>(),
                [150.0, 200.0][..budget.min(2)]
            );
            assert_eq!(accepted.contains(&cell), budget >= 2);

            // A first representative that already passed must remain the sole owner,
            // even when another point would score better or no recovery budget remains.
            let mut accepted = std::collections::HashSet::from([cell]);
            let actual = recover_joined(
                &hi,
                &hj,
                0,
                1,
                600.0,
                20.0,
                30.0,
                0.0,
                &mut accepted,
                budget,
                |_| panic!("a successful original representative was revisited"),
            );
            assert_eq!(actual, (0, false));
            assert_eq!(accepted, std::collections::HashSet::from([cell]));
        }
    }

    #[test]
    fn join_recovery_stops_when_the_consumer_has_unchecked_fine_work() {
        let h = Hyp {
            trk: 0,
            t_e: 100.0,
            e: 100.0,
            n: 100.0,
            t_s: 200.0,
        };
        let hi: Vec<_> = [100.0, 200.0, 300.0]
            .into_iter()
            .map(|e| Hyp { e, ..h })
            .collect();
        let hj = [Hyp { trk: 1, ..h }];
        // Exercise both the final flush and a flush before another seed in the same cell.
        for n in [2, 3] {
            let mut seen = Vec::new();
            let result = recover_joined(
                &hi[..n],
                &hj,
                0,
                1,
                600.0,
                20.0,
                30.0,
                0.0,
                &mut std::collections::HashSet::new(),
                10,
                |batch| {
                    seen.extend_from_slice(batch);
                    (vec![false; batch.len()], true)
                },
            );
            assert_eq!(result, (1, true));
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0].e, 150.0);
        }
    }

    #[test]
    fn join_recovery_bounds_batches_and_collapses_only_exact_duplicates() {
        let h = Hyp {
            trk: 0,
            t_e: 100.0,
            e: 100.0,
            n: 100.0,
            t_s: 200.0,
        };
        let hi = vec![h; 16_384];
        let hj = vec![Hyp { trk: 20_000, ..h }; 16_384];
        let mut accepted = std::collections::HashSet::new();
        // Hundreds of millions of duplicate raw pairs describe one already-tested
        // failure. They must neither spend the allowance nor falsely mark a cut.
        assert_eq!(
            recover_joined(
                &hi,
                &hj,
                0,
                1,
                600.0,
                20.0,
                30.0,
                0.0,
                &mut accepted,
                0,
                |_| panic!("identical geometry was scored again"),
            ),
            (0, false)
        );
        let changed = [h, Hyp { e: 101.0, ..h }];
        let mut checked = Vec::new();
        assert_eq!(
            recover_joined(
                &changed,
                &hj,
                0,
                1,
                600.0,
                20.0,
                30.0,
                0.0,
                &mut accepted,
                1,
                |batch| {
                    checked.extend_from_slice(batch);
                    (vec![false; batch.len()], false)
                },
            ),
            (1, false),
            "exhausting the allowance after every alternative was tested is complete"
        );
        assert_eq!(checked.len(), 1);
        assert_eq!(checked[0].e, 100.5);
        assert!(accepted.is_empty());

        let symmetric: Vec<_> = [99.0, 101.0].into_iter().map(|e| Hyp { e, ..h }).collect();
        let other: Vec<_> = symmetric.iter().map(|a| Hyp { trk: 1, ..*a }).collect();
        let mut checked = Vec::new();
        assert_eq!(
            recover_joined(
                &symmetric,
                &other,
                0,
                1,
                600.0,
                20.0,
                30.0,
                0.0,
                &mut accepted,
                2,
                |batch| {
                    checked.extend(batch.iter().map(|j| j.e));
                    (batch.iter().map(|j| j.e > 100.5).collect(), false)
                },
            ),
            (2, false)
        );
        assert_eq!(checked, [100.0, 101.0]);
        accepted.clear();

        let hi: Vec<_> = [100.0, 200.0, 300.0]
            .into_iter()
            .flat_map(|e| (0..8205).map(move |trk| Hyp { trk, e, ..h }))
            .collect();
        let mut checked = 0;
        let mut largest = 0;
        let actual = recover_joined(
            &hi,
            &hj[..1],
            0,
            1,
            600.0,
            20.0,
            30.0,
            0.0,
            &mut accepted,
            5000,
            |batch| {
                largest = largest.max(batch.len());
                for j in batch {
                    assert_eq!(j.ti as usize, checked);
                    assert_eq!(j.e, 150.0);
                    checked += 1;
                }
                (vec![false; batch.len()], false)
            },
        );
        assert_eq!(actual, (5000, true));
        assert_eq!(checked, 5000);
        assert_eq!(largest, JOIN_OUTPUT_SEEDS);
        assert!(accepted.is_empty());
    }

    #[allow(clippy::too_many_arguments)]
    fn synth_event(
        id: &str,
        tr: &TrackModel,
        x: V3,
        t_s: f64,
        f0: f64,
        c: f64,
        cpa_guess: f64,
        prop: &Prop,
    ) -> SearchEvent {
        let cpa = tr.cpa_near(x, cpa_guess, 200.0).unwrap();
        // Metadata belongs to the still-air fit; the sampled observations below remain
        // centred on the physical CPA arrival and keep their original reception times.
        let t_rec = cpa.t_r_fit_p(prop) - t_s;
        let mut tt = Vec::new();
        let mut ff = Vec::new();
        let mut k = 0;
        let mut tu = cpa.t_r_p(prop) - 60.0;
        while tu <= cpa.t_r_p(prop) + 60.0 {
            let (_, _, ratio) = tr.solve_emission_p(tu, x, prop, None).unwrap();
            let noise = 0.05 * (((k * 7919) % 13) as f64 / 6.0 - 1.0);
            tt.push(tu - t_s);
            ff.push(f0 * ratio + noise);
            tu += 0.25;
            k += 1;
        }
        let (q_t, q_f) = subsample(&tt, &ff, 40);
        SearchEvent {
            id: id.into(),
            t_rec,
            t_tol: 3.0,
            v_gate: [cpa.speed * 0.9, cpa.speed * 1.1],
            d_gate: [cpa.d * 0.8, cpa.d * 1.25],
            // The generated samples use emitted f0. SearchEvent carries the tone a still-air
            // fit measures; transform only this fixture's metadata, not its physical trace.
            f0: f0 / prop.source_tone_scale(cpa.vel),
            f0_tol: 4.0 / prop.source_tone_scale(cpa.vel),
            sigma_hz: 0.12,
            n_eff: 20.0,
            quality: 100.0,
            misfit: false,
            c_fit: c,
            tr_t: tt,
            tr_f: ff,
            q_t,
            q_f,
        }
    }

    fn plain_event(f0: f64, misfit: bool) -> SearchEvent {
        SearchEvent {
            id: "e".into(),
            t_rec: 0.0,
            t_tol: 3.0,
            v_gate: [50.0, 150.0],
            d_gate: [500.0, 9000.0],
            f0,
            f0_tol: 5.0,
            sigma_hz: 0.12,
            n_eff: 20.0,
            quality: 100.0,
            misfit,
            c_fit: 343.0,
            tr_t: vec![],
            tr_f: vec![],
            q_t: vec![],
            q_f: vec![],
        }
    }

    // The preceding time-target-only sampler, retained as a regression oracle.
    fn time_target_subsample(t: &[f64], f: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
        if t.len() <= n {
            return (t.to_vec(), f.to_vec());
        }
        let mut out = (Vec::new(), Vec::new());
        let mut k = 0;
        for i in 0..n {
            let target = t[0] + (t[t.len() - 1] - t[0]) * i as f64 / (n - 1) as f64;
            while k + 1 < t.len() && (t[k + 1] - target).abs() <= (t[k] - target).abs() {
                k += 1;
            }
            if out.0.last().is_none_or(|&last| t[k] > last) {
                out.0.push(t[k]);
                out.1.push(f[k]);
            }
        }
        out
    }

    #[test]
    fn subsample_fills_only_unused_slots_with_observed_pairs() {
        for origin in [0.0, 1_788_895_000.0] {
            let t: Vec<_> = (0..=1200).map(|i| origin + 0.1 * i as f64).collect();
            let f: Vec<_> = (0..t.len()).map(|i| 100.0 + i as f64).collect();
            for n in [0, 1, 2, 40, MAX_TRACE_SAMPLES, t.len(), t.len() + 1] {
                assert_eq!(subsample_full_trace(&t, &f, n), time_target_subsample(&t, &f, n));
            }
        }
        assert_eq!(subsample_full_trace(&[], &[], 0), (Vec::new(), Vec::new()));
        for n in [2, 40, MAX_TRACE_SAMPLES] {
            let t: Vec<_> = std::iter::once(-300.0)
                .chain((0..=800).map(|i| -20.0 + 0.05 * i as f64))
                .chain(std::iter::once(300.0))
                .flat_map(|time| [time, time])
                .collect();
            let f: Vec<_> = (0..t.len()).map(|i| i as f64).collect();
            let old = time_target_subsample(&t, &f, n);
            let filled = subsample_full_trace(&t, &f, n);
            assert_eq!(subsample(&t, &f, n), old, "quick targets must stay unchanged");
            assert_eq!(filled.0.len(), n);
            assert!(filled.0.windows(2).all(|pair| pair[0] < pair[1]));
            assert_eq!(filled.0.first(), old.0.first());
            assert_eq!(filled.0.last(), old.0.last());
            for (&time, &frequency) in filled.0.iter().zip(&filled.1) {
                assert_eq!(time, t[frequency as usize]);
                assert_eq!(frequency, f[frequency as usize]);
            }
            for pair in old.0.iter().zip(&old.1) {
                assert!(filled.0.iter().zip(&filled.1).any(|kept| kept == pair));
            }
            assert_eq!(filled, subsample_full_trace(&t, &f, n));
        }
        let repeated = [0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        assert_eq!(subsample_full_trace(&repeated, &repeated, 5).0, [0.0, 1.0, 2.0]);
        // These are not usable measured clocks. Recovery must not turn them into
        // a different observation set or silently repair their ordering.
        for t in [
            vec![0.0, 3.0, 1.0, 2.0, 4.0],
            vec![0.0, 1.0, f64::NAN, 3.0, 4.0],
            vec![f64::NEG_INFINITY, 1.0, 2.0, 3.0, f64::INFINITY],
            vec![-f64::MAX, -1.0, 0.0, 1.0, f64::MAX],
        ] {
            let f = vec![1.0, 2.0, 3.0, f64::NAN, 5.0];
            let bits = |(a, b): (Vec<f64>, Vec<f64>)| {
                a.into_iter().chain(b).map(f64::to_bits).collect::<Vec<_>>()
            };
            assert_eq!(bits(subsample_full_trace(&t, &f, 4)), bits(time_target_subsample(&t, &f, 4)));
        }
    }

    fn sparse_tail_observations(
        start: f64,
        orthogonal: bool,
        tails: usize,
    ) -> (TrackModel, SearchEvent, Vec<f64>, Vec<f64>) {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = observer(lat, lon, &FlatElevation(0.0)).x;
        let prop = Prop::still(343.0);
        let (key, when, tone, position, velocity) = if orthogonal {
            ("B", 900.0, 149.3, [7500.0, 0.0, 2100.0], [0.0, 100.0, 0.0])
        } else {
            ("A", 300.0, 200.0, [0.0, 7500.0, 2100.0], [100.0, 0.0, 0.0])
        };
        let full = straight_track(
            &enu, position, velocity, start + when,
            start + when - 600.0, start + when + 600.0, 5.0,
        );
        let mut partial = straight_track(
            &enu, position, velocity, start + when,
            start + when - 30.0, start + when + 35.0, 5.0,
        );
        partial.key = key.into();
        let cpa = full.cpa_nearest_time(x, start + when, 100.0).unwrap();
        assert_eq!((4.0 * cpa.d / cpa.speed).clamp(45.0, 300.0), 300.0);
        let mut event = synth_event(key, &full, x, start, tone, prop.c, cpa.t_e, &prop);
        event.sigma_hz = 0.002 * event.f0;
        // A continuous 36-second ridge at the measurement's 0.1-second cadence,
        // plus sparse observations on both tails within its 600-second limit.
        // Every frequency comes from the same real retarded track prediction.
        let offsets = (0..tails).map(|i| -300.0 + 200.0 * i as f64 / (tails - 1) as f64)
            .chain((0..=360).map(|i| -18.0 + 0.1 * i as f64))
            .chain((0..tails).map(|i| 100.0 + 200.0 * i as f64 / (tails - 1) as f64));
        let (times, frequencies): (Vec<_>, Vec<_>) = offsets.enumerate().map(|(i, offset)| {
            let heard = cpa.t_r_p(&prop) + offset;
            let ratio = full.solve_emission_p(heard, x, &prop, None).unwrap().2;
            let noise = 0.025 * ((i * 7919 % 13) as f64 / 6.0 - 1.0);
            (heard - start, tone * ratio + noise)
        }).unzip();
        assert_eq!(times.len(), 361 + 2 * tails);
        let continuous = &times[tails..tails + 361];
        assert!(continuous.windows(2).all(|p| p[1] - p[0] < 0.101));
        assert!(event.t_rec - continuous[0] > 17.9);
        assert!(continuous.last().unwrap() - event.t_rec > 17.9);
        let drop = tone * prop.c / (prop.c - 100.0) - tone * prop.c / (prop.c + 100.0);
        assert!((frequencies[tails + 9] - frequencies[tails + 351]) / (0.8 * drop) > 0.15);
        (partial, event, times, frequencies)
    }

    #[test]
    fn subsample_recovers_supported_doppler_ridge_across_sparse_tails() {
        let x = observer(40.876466, -73.524951, &FlatElevation(0.0)).x;
        let prop = Prop::still(343.0);
        for start in [0.0, 1_788_895_000.0] {
            let (partial, event, times, frequencies) = sparse_tail_observations(start, false, 15);
            let grid = RatioGrid::build(
                &partial, x, &prop, start + times[0] - 1.0,
                start + times.last().unwrap() + 1.0, 0.2, 30.0,
            );
            let score = |tt: &[f64], ff: &[f64], clock| trace_chi(
                tt, ff, &|t| grid.at(t), clock, &event, 1.0,
                event.sigma_hz, 5.0, true, &mut TraceScratch::default(),
            );
            let raw = score(&times, &frequencies, start);
            assert!(raw.cov > 0.9 && raw.chi < 4.0, "raw {raw:?}");
            let old = time_target_subsample(&times, &frequencies, MAX_TRACE_SAMPLES);
            let refused = score(&old.0, &old.1, start);
            assert!(old.0.len() < 60);
            assert!(refused.cov < MIN_TRACE_COVERAGE && refused.chi > 12.0, "old {refused:?}");
            let recovered = subsample_full_trace(&times, &frequencies, MAX_TRACE_SAMPLES);
            assert_eq!(recovered.0.len(), MAX_TRACE_SAMPLES);
            let accepted = score(&recovered.0, &recovered.1, start);
            assert!(accepted.cov > 0.9 && accepted.chi < 4.0, "recovered {accepted:?}");
            assert!(accepted.rms < 0.03);
            assert!((accepted.f0 - 200.0).abs() < 0.01);
            for clock in [start - 60.0, start + 60.0] {
                let wrong = score(&recovered.0, &recovered.1, clock);
                assert!(wrong.cov < MIN_TRACE_COVERAGE && wrong.chi > 12.0, "wrong clock {wrong:?}");
            }
            let missing = trace_chi(
                &recovered.0, &recovered.1, &|_| f64::NAN, start, &event,
                1.0, event.sigma_hz, 5.0, true, &mut TraceScratch::default(),
            );
            assert_eq!(missing.cov, 0.0);
            assert!(!missing.chi.is_finite());
        }
    }

    #[test]
    fn subsample_recovery_reaches_two_flight_search() {
        let (lat, lon) = (40.876466, -73.524951);
        let medium = fdop_types::atmo::Medium::still(343.0);
        for start in [0.0, 1_788_895_000.0] {
            let mut tracks = Vec::new();
            let mut originals = Vec::new();
            let mut recovered = Vec::new();
            for orthogonal in [false, true] {
                let (track, event, times, frequencies) = sparse_tail_observations(start, orthogonal, 12);
                let mut old = event.clone();
                (old.tr_t, old.tr_f) = time_target_subsample(&times, &frequencies, MAX_TRACE_SAMPLES);
                (old.q_t, old.q_f) = time_target_subsample(&times, &frequencies, 40);
                let mut filled = event;
                (filled.tr_t, filled.tr_f) = subsample_full_trace(&times, &frequencies, MAX_TRACE_SAMPLES);
                (filled.q_t, filled.q_f) = subsample(&times, &frequencies, 40);
                assert_eq!(filled.q_t, old.q_t);
                assert_eq!(filled.q_f, old.q_f);
                assert_eq!(filled.tr_t.len(), MAX_TRACE_SAMPLES);
                assert_eq!(filled.n_eff, old.n_eff);
                tracks.push(track);
                originals.push(old);
                recovered.push(filled);
            }
            let mut p = SearchParams::new(
                start, start, 1300.0,
                BBox::new(lat - 0.0007, lon - 0.001, lat + 0.0007, lon + 0.001),
            );
            p.refine_half_m = 100.0;
            let mut case = TwoCase { tracks, events: originals, p, t_s: start, obs: (lat, lon) };
            let lost = run_case(&case, medium);
            assert!(lost.funnel.truncated.is_empty());
            assert!(lost.candidates.is_empty(), "time targets alone must lose the locating pair");
            case.events = recovered;
            let restored = run_case(&case, medium);
            assert!(restored.funnel.truncated.is_empty());
            assert!(restored.funnel.quick_passed > 0 && restored.funnel.fine_passed > 0);
            let answer = restored.candidates.first().unwrap_or_else(|| {
                panic!("observed ridges must reach the full search: {:?}", restored.funnel)
            });
            assert_eq!(answer.events.len(), 2);
            assert!(haversine_m(lat, lon, answer.lat, answer.lon) < 50.0, "{answer:?}");
            assert!((answer.t_start_utc - start).abs() < 0.1, "{answer:?}");
            assert!(answer.events.iter().all(|matched| matched.chi < 4.0 && matched.coverage > 0.9));
        }
    }

    #[test]
    fn robust_tone_recovers_doppler_curve_despite_masked_contaminants() {
        // A second tone contaminates three points in every twenty. Least squares first
        // shifts the fitted tone, then measures MAD around that biased prediction: enough
        // contaminants survive its single trim to spoil every clean point as well.
        let tt: Vec<f64> = (0..200).map(|k| -60.0 + 120.0 * k as f64 / 199.0).collect();
        let ratio = |t| cv_curve(t, 1.0, 110.0, 2500.0, 0.0, 343.0);
        let mut scratch = TraceScratch::default();
        for shift in [-4.0, 4.0] {
            let ff: Vec<f64> = tt
                .iter()
                .enumerate()
                .map(|(k, &t)| (100.0 + if k % 20 < 3 { shift } else { 0.0 }) * ratio(t))
                .collect();
            let fit = trace_chi(
                &tt,
                &ff,
                &ratio,
                0.0,
                &plain_event(100.0, false),
                1.0,
                0.2,
                5.0,
                true,
                &mut scratch,
            );
            assert!((fit.f0 - 100.0).abs() < 1e-10, "shift={shift}: {fit:?}");
            assert!((fit.chi - 3.75).abs() < 1e-10, "shift={shift}: {fit:?}");
            assert!(fit.chi <= 4.0, "the existing core-fit gate must pass");
            assert_eq!(fit.cov, 1.0);
            assert!(fit.rms > 1.0, "raw RMS must still reveal the contamination");
            assert!(fit.brk.is_none());
        }
    }

    #[test]
    fn robust_tone_keeps_bounds_coverage_and_wrong_curve_penalties() {
        let tt: Vec<f64> = (0..200).map(|k| -60.0 + 120.0 * k as f64 / 199.0).collect();
        let ratio = |t| cv_curve(t, 1.0, 110.0, 2500.0, 0.0, 343.0);
        let ff: Vec<f64> = tt.iter().map(|&t| 100.0 * ratio(t)).collect();
        let mut scratch = TraceScratch::default();
        let event = plain_event(100.0, false);
        let wrong = trace_chi(
            &tt,
            &ff,
            &|_| 1.0,
            0.0,
            &event,
            1.0,
            0.2,
            5.0,
            true,
            &mut scratch,
        );
        assert!(
            wrong.chi > 12.0,
            "a constant tone cannot explain the curve: {wrong:?}"
        );
        let out_of_bounds: Vec<f64> = tt.iter().map(|&t| 120.0 * ratio(t)).collect();
        let bounded = trace_chi(
            &tt,
            &out_of_bounds,
            &ratio,
            0.0,
            &event,
            1.0,
            0.2,
            5.0,
            true,
            &mut scratch,
        );
        assert_eq!(bounded.f0, 105.0);
        assert_eq!(bounded.chi, 25.0);
        for available in [0usize, 4, 5, 100] {
            let partial_ratio = |t| {
                if t <= tt[available.max(1) - 1] && available > 0 {
                    ratio(t)
                } else {
                    f64::NAN
                }
            };
            let partial = trace_chi(
                &tt,
                &ff,
                &partial_ratio,
                0.0,
                &event,
                1.0,
                0.2,
                5.0,
                true,
                &mut scratch,
            );
            assert_eq!(partial.cov, available as f64 / tt.len() as f64);
            if available < 5 {
                assert!(!partial.chi.is_finite());
            } else {
                let missing_penalty = 25.0 * (1.0 - partial.cov);
                assert!((partial.chi - missing_penalty).abs() < 1e-10, "{partial:?}");
                assert!(
                    partial.chi > 12.0,
                    "unsupported trace must not pass: {partial:?}"
                );
            }
        }
    }

    #[test]
    fn reused_trace_scratch_preserves_fit_results() {
        // Recorded from the allocating implementation at 695f952. Binary-fraction inputs
        // avoid platform-dependent transcendental functions in this arithmetic oracle.
        let cases = [
            (
                "clean",
                360,
                [
                    0.10415637981994283,
                    128.0156251142463,
                    0.04034158443450885,
                    1.0,
                ],
                None,
            ),
            (
                "short",
                17,
                [
                    0.10152418931537552,
                    131.01875324932504,
                    0.03982857589787441,
                    1.0,
                ],
                None,
            ),
            (
                "step",
                480,
                [
                    0.10485764832078733,
                    120.01460581627941,
                    0.04047716337655471,
                    1.0,
                ],
                Some((0.0_f64, 136.01688873192379_f64)),
            ),
            (
                "partial",
                96,
                [
                    11.512689447271427,
                    128.01776667806186,
                    0.03959753559424399,
                    0.5416666666666666,
                ],
                None,
            ),
            (
                "step",
                96,
                [
                    0.10508603972990578,
                    120.01553737892266,
                    0.040521221239984584,
                    1.0,
                ],
                Some((0.0, 136.0176750511019)),
            ),
            (
                "missing",
                80,
                [f64::INFINITY, f64::NAN, f64::NAN, 0.0],
                None,
            ),
            (
                "outliers",
                360,
                [
                    1.6253969814093876,
                    128.01609489540493,
                    2.964880445234016,
                    1.0,
                ],
                None,
            ),
            (
                "quick",
                40,
                [25.0, 128.91811991098655, 3.1468784234305947, 1.0],
                None,
            ),
            ("missing", 0, [f64::INFINITY, f64::NAN, f64::NAN, 0.0], None),
            ("clean", 3, [f64::INFINITY, f64::NAN, f64::NAN, 1.0], None),
        ];
        let mut scratch = TraceScratch::default();
        // Repeat through the same scratch to exercise growing and shrinking both traces and
        // change-point prefixes, interspersed with early returns and non-robust quick fits.
        for _ in 0..2 {
            for (kind, n, expected, expected_break) in cases {
                let tt: Vec<f64> = (0..n).map(|k| (k as f64 - n as f64 / 2.0) / 4.0).collect();
                let ff: Vec<f64> = tt
                    .iter()
                    .enumerate()
                    .map(|(k, &t)| {
                        let tone = match kind {
                            "step" if t < 0.0 => 120.0,
                            "step" => 136.0,
                            "short" => 131.0,
                            _ => 128.0,
                        };
                        let noise = ((k * 17 % 9) as f64 - 4.0) / 64.0;
                        let outlier = if matches!(kind, "outliers" | "quick") && k % 17 == 0 {
                            12.0
                        } else {
                            0.0
                        };
                        tone * (1.0 - t / 1024.0) + noise + outlier
                    })
                    .collect();
                let ratio = |t: f64| {
                    if kind == "missing" || (kind == "partial" && !(-5.0..=8.0).contains(&t)) {
                        f64::NAN
                    } else {
                        1.0 - t / 1024.0
                    }
                };
                let fit = trace_chi(
                    &tt,
                    &ff,
                    &ratio,
                    0.125,
                    &plain_event(128.0, matches!(kind, "step" | "short")),
                    1.0,
                    0.125,
                    5.0,
                    kind != "quick",
                    &mut scratch,
                );
                for (got, want) in [fit.chi, fit.f0, fit.rms, fit.cov]
                    .into_iter()
                    .zip(expected)
                {
                    if want.is_nan() {
                        assert!(got.is_nan(), "{kind}, {n}: {fit:?}");
                    } else {
                        assert_eq!(got.to_bits(), want.to_bits(), "{kind}, {n}: {fit:?}");
                    }
                }
                assert_eq!(
                    fit.brk.map(|(a, b)| (a.to_bits(), b.to_bits())),
                    expected_break.map(|(a, b)| (a.to_bits(), b.to_bits())),
                    "{kind}, {n}: {fit:?}",
                );
            }
        }
    }

    #[test]
    fn misfit_events_may_change_tone_once() {
        // tone 121 Hz before t = 10 s, 131 Hz after (a prop RPM change), on a Doppler-like ratio
        let ratio = |t: f64| 1.0 + 0.05 * (-t / 20.0).tanh();
        let tt: Vec<f64> = (0..480).map(|k| -60.0 + 0.25 * k as f64).collect();
        let ff: Vec<f64> = tt
            .iter()
            .map(|&t| if t < 10.0 { 121.0 } else { 131.0 } * ratio(t) + 0.03 * ((t * 7.0).sin()))
            .collect();
        let mut scratch = TraceScratch::default();
        let single = trace_chi(
            &tt,
            &ff,
            &ratio,
            0.0,
            &plain_event(126.0, false),
            1.0,
            0.12,
            5.0,
            true,
            &mut scratch,
        );
        let split = trace_chi(
            &tt,
            &ff,
            &ratio,
            0.0,
            &plain_event(126.0, true),
            1.0,
            0.12,
            5.0,
            true,
            &mut scratch,
        );
        assert!(
            single.chi > 10.0 && single.brk.is_none(),
            "single {single:?}"
        );
        let (t_brk, f_after) = split.brk.expect("tone change found");
        assert!(split.chi < 1.0, "split {split:?}");
        assert!(
            (t_brk - 10.0).abs() <= 0.5
                && (split.f0 - 121.0).abs() < 0.1
                && (f_after - 131.0).abs() < 0.1,
            "{split:?}"
        );
        // a clean tone is not split
        let ff1: Vec<f64> = tt.iter().map(|&t| 126.0 * ratio(t)).collect();
        let one = trace_chi(
            &tt,
            &ff1,
            &ratio,
            0.0,
            &plain_event(126.0, true),
            1.0,
            0.12,
            5.0,
            true,
            &mut scratch,
        );
        assert!(one.chi < 1e-6, "{one:?}");
    }

    fn contaminated_rpm_case(falling: bool, start: f64) -> TwoCase {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = observer(lat, lon, &FlatElevation(0.0)).x;
        let prop = Prop::still(343.0);
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        for (key, position, velocity, when, f0) in [
            (
                "rpm-change",
                [0.0, 2400.0, 700.0],
                [110.0, 0.0, 0.0],
                120.0,
                126.0,
            ),
            (
                "steady",
                [1800.0, 0.0, 700.0],
                [0.0, 85.0, 0.0],
                360.0,
                149.3,
            ),
        ] {
            let mut track = straight_track(
                &enu,
                position,
                velocity,
                start + when,
                start + when - 100.0,
                start + when + 100.0,
                5.0,
            );
            track.key = key.into();
            let mut event = synth_event(key, &track, x, start, f0, prop.c, start + when, &prop);
            event.sigma_hz = 0.002 * f0;
            if key == "rpm-change" {
                let cpa = track.cpa_nearest_time(x, start + when, 30.0).unwrap();
                event.misfit = true;
                event.tr_t.clear();
                event.tr_f.clear();
                for k in 0..360 {
                    let received = cpa.t_r_p(&prop) - 60.0 + 120.0 * k as f64 / 359.0;
                    let (emitted, _, ratio) =
                        track.solve_emission_p(received, x, &prop, None).unwrap();
                    let later = emitted >= cpa.t_e + 10.0;
                    let tone = if later != falling { 131.0 } else { 121.0 };
                    // A minority of traced ridge points follows a nearby tone instead.
                    // Both the real RPM change and these observations propagate from
                    // emission time through the aircraft's actual Doppler ratio.
                    let stray = if k % 30 < 2 {
                        if falling { -14.0 } else { 14.0 }
                    } else {
                        0.0
                    };
                    let noise = 0.03 * (k as f64 * 1.7).sin();
                    event.tr_t.push(received - start);
                    event.tr_f.push((tone + stray) * ratio + noise);
                }
                (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
            }
            tracks.push(track);
            events.push(event);
        }
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        let mut p = SearchParams::new(
            start,
            start,
            600.0,
            BBox::new(
                lat - 200.0 / mlat,
                lon - 200.0 / mlon,
                lat + 200.0 / mlat,
                lon + 200.0 / mlon,
            ),
        );
        p.fine_half_m = 200.0;
        p.refine_half_m = 100.0;
        TwoCase {
            tracks,
            events,
            p,
            t_s: start,
            obs: (lat, lon),
        }
    }

    #[test]
    fn contaminated_rpm_change_keeps_the_physical_confirmer() {
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for falling in [false, true] {
            let case = contaminated_rpm_case(falling, 0.0);
            let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
            let matched = best_confirmer(
                &o,
                case.t_s,
                &case.events[0],
                &case.tracks,
                &TimeIndex::new(&case.tracks),
                &case.p,
                &atmo,
                &[],
            );
            eprintln!("contaminated RPM change, falling={falling}: {matched:?}");
            let (_, found, track) =
                matched.expect("the physical changing-tone flight must confirm");
            assert_eq!(track, 0);
            assert!(found.chi < 2.0, "{found:?}");
            assert_eq!(found.coverage, 1.0);
            let (_, after) = found.f0_change.expect("one physical RPM change");
            let expected = if falling {
                [131.0, 121.0]
            } else {
                [121.0, 131.0]
            };
            assert!((found.f0 - expected[0]).abs() < 0.05, "{found:?}");
            assert!((after - expected[1]).abs() < 0.05, "{found:?}");
            assert!(found.rms_hz > 2.0, "raw residuals retain the stray ridge");
        }
    }

    fn clustered_rpm_case(falling: bool, start: f64) -> TwoCase {
        let mut case = contaminated_rpm_case(falling, start);
        let x = observer(case.obs.0, case.obs.1, &FlatElevation(0.0)).x;
        let prop = Prop::still(343.0);
        let tr = &case.tracks[0];
        let cpa = tr.cpa_nearest_time(x, start + 120.0, 30.0).unwrap();
        let event = &mut case.events[0];
        for (k, (&t, f)) in event.tr_t.iter().zip(&mut event.tr_f).enumerate() {
            let (emitted, _, ratio) = tr.solve_emission_p(start + t, x, &prop, None).unwrap();
            let later = emitted >= cpa.t_e + 10.0;
            let tone = if later != falling { 131.0 } else { 121.0 };
            // A brief ridge jump after the real RPM change can pull an ordinary
            // squared-error change point to the end of the contaminating burst.
            let stray = if (252..276).contains(&k) {
                if falling { 22.0 } else { -22.0 }
            } else {
                0.0
            };
            *f = (tone + stray) * ratio + 0.03 * (k as f64 * 1.7).sin();
        }
        (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
        case
    }

    #[test]
    fn clustered_ridge_noise_preserves_the_real_rpm_change() {
        let prop = Prop::still(343.0);
        for start in [0.0, 1_788_895_000.0] {
            for falling in [false, true] {
                let case = clustered_rpm_case(falling, start);
                let x = observer(case.obs.0, case.obs.1, &FlatElevation(0.0)).x;
                let tr = &case.tracks[0];
                let event = &case.events[0];
                let ratio = |t| tr.solve_emission_p(t, x, &prop, None).unwrap().2;
                let fit = trace_chi(
                    &event.tr_t,
                    &event.tr_f,
                    &ratio,
                    start,
                    event,
                    1.0,
                    event.sigma_hz,
                    DEFAULT_CAP_SIGMA,
                    true,
                    &mut TraceScratch::default(),
                );
                eprintln!("clustered RPM change, falling={falling}, start={start}: {fit:?}");
                assert!(fit.chi < 2.0, "{fit:?}");
                assert_eq!(fit.cov, 1.0);
                let (at, after) = fit
                    .brk
                    .expect("the physical engine-tone change must survive");
                let cpa = tr.cpa_nearest_time(x, start + 120.0, 30.0).unwrap();
                let emitted = cpa.t_e + 10.0;
                let rv = sub(tr.pos_at(emitted), x);
                let received = emitted + prop.travel(rv, norm(rv)) - start;
                assert!(
                    (at - received).abs() < 0.4,
                    "{fit:?}, true change {received}"
                );
                let tones = if falling {
                    [131.0, 121.0]
                } else {
                    [121.0, 131.0]
                };
                assert!((fit.f0 - tones[0]).abs() < 0.05, "{fit:?}");
                assert!((after - tones[1]).abs() < 0.05, "{fit:?}");
                assert!(fit.rms > 3.0, "raw RMS must still expose the stray ridge");
            }
        }
    }

    #[test]
    fn two_flyovers_locate_despite_a_clustered_ridge_jump() {
        for falling in [false, true] {
            let case = clustered_rpm_case(falling, 1_788_895_000.0);
            let result = run_case(&case, fdop_types::atmo::Medium::still(343.0));
            let top = result
                .candidates
                .first()
                .expect("both actual flights must locate");
            let error = haversine_m(top.lat, top.lon, case.obs.0, case.obs.1);
            eprintln!(
                "clustered RPM location, falling={falling}: {error} m, clock {} s, {:?}",
                top.t_start_utc - case.t_s,
                top.events
            );
            assert!(result.funnel.truncated.is_empty(), "{:?}", result.funnel);
            assert!(error < 75.0, "{error} m");
            assert!((top.t_start_utc - case.t_s).abs() < 0.5);
            assert_eq!(top.n_explained, 2);
            assert!(top.events.iter().all(|m| m.event == m.flight && m.core));
            let changed = top.events.iter().find(|m| m.event == "rpm-change").unwrap();
            assert!(changed.f0_change.is_some());
            assert!(changed.chi < 2.0, "{changed:?}");
            assert!(result.refine.is_some());
        }
    }

    #[test]
    fn robust_rpm_change_keeps_bounds_coverage_and_wrong_curve_penalties() {
        check_rpm_change_refusals(contaminated_rpm_case(false, 0.0));
    }

    #[test]
    fn clustered_rpm_change_keeps_bounds_coverage_and_wrong_curve_penalties() {
        check_rpm_change_refusals(clustered_rpm_case(false, 0.0));
    }

    fn check_rpm_change_refusals(case: TwoCase) {
        let x = observer(case.obs.0, case.obs.1, &FlatElevation(0.0)).x;
        let prop = Prop::still(343.0);
        let event = &case.events[0];
        let ratio = |t| {
            case.tracks[0]
                .solve_emission_p(t, x, &prop, None)
                .unwrap()
                .2
        };
        let check = |ev: &SearchEvent, ff: &[f64], prediction: &dyn Fn(f64) -> f64| {
            trace_chi(
                &ev.tr_t,
                ff,
                &prediction,
                0.0,
                ev,
                1.0,
                ev.sigma_hz,
                DEFAULT_CAP_SIGMA,
                true,
                &mut TraceScratch::default(),
            )
        };
        let mut single = event.clone();
        single.misfit = false;
        let unpermitted = check(&single, &single.tr_f, &ratio);
        assert!(unpermitted.brk.is_none());
        assert!(unpermitted.chi > CORE_CHI, "{unpermitted:?}");
        let wrong = check(event, &event.tr_f, &|_| 1.0);
        assert!(wrong.chi > case.p.kappa, "{wrong:?}");
        let partial = check(event, &event.tr_f, &|t| {
            if t < event.tr_t[180] {
                ratio(t)
            } else {
                f64::NAN
            }
        });
        assert_eq!(partial.cov, 0.5);
        assert!(
            partial.chi >= 12.5,
            "missing points keep their full penalty"
        );
        let outside: Vec<f64> = event
            .tr_t
            .iter()
            .enumerate()
            .map(|(k, &t)| {
                let (emitted, _, ratio) =
                    case.tracks[0].solve_emission_p(t, x, &prop, None).unwrap();
                let tone = if emitted < 130.0 { 105.0 } else { 131.0 };
                (tone + if k % 30 < 2 { 14.0 } else { 0.0 }) * ratio
            })
            .collect();
        let bounded = check(event, &outside, &ratio);
        assert!(bounded.chi > case.p.kappa, "{bounded:?}");
        assert!((0.85 * event.f0..=1.15 * event.f0).contains(&bounded.f0));
        if let Some((_, after)) = bounded.brk {
            assert!((0.85 * event.f0..=1.15 * event.f0).contains(&after));
        }
    }

    #[test]
    fn two_flyovers_locate_through_a_contaminated_rpm_change() {
        let medium = fdop_types::atmo::Medium::still(343.0);
        for falling in [false, true] {
            let case = contaminated_rpm_case(falling, 1_788_895_000.0);
            let result = run_case(&case, medium);
            let top = result
                .candidates
                .first()
                .expect("both actual flights must locate");
            let error = haversine_m(top.lat, top.lon, case.obs.0, case.obs.1);
            eprintln!(
                "contaminated RPM location, falling={falling}: {error:.6} m, clock {:.6} s, {:?}",
                top.t_start_utc - case.t_s,
                top.events
            );
            assert!(result.funnel.truncated.is_empty(), "{:?}", result.funnel);
            assert!(error < 75.0, "{error} m");
            assert!((top.t_start_utc - case.t_s).abs() < 0.5);
            assert_eq!(top.n_explained, 2);
            assert!(top.events.iter().all(|m| m.event == m.flight && m.core));
            let changed = top.events.iter().find(|m| m.event == "rpm-change").unwrap();
            assert!(changed.f0_change.is_some());
            assert!(changed.chi < 2.0, "{changed:?}");
            assert!(result.refine.is_some());
        }
    }

    #[test]
    fn source_tone_conversion_preserves_bounds_and_invalid_scale_refusal() {
        let tt: Vec<f64> = (0..200).map(|k| -60.0 + 0.6 * k as f64).collect();
        let ratio = |t| cv_curve(t, 1.0, 110.0, 2500.0, 0.0, 343.0);
        let ev = plain_event(100.0, false);
        let mut scratch = TraceScratch::default();
        for scale in [0.8, 1.0, 1.2] {
            let ff: Vec<f64> = tt.iter().map(|&t| scale * 100.0 * ratio(t)).collect();
            for robust in [false, true] {
                let fit = trace_chi(
                    &tt,
                    &ff,
                    &ratio,
                    0.0,
                    &ev,
                    scale,
                    0.2,
                    5.0,
                    robust,
                    &mut scratch,
                );
                assert!((fit.f0 - scale * 100.0).abs() < 1e-10);
                assert!(fit.chi < 1e-15);
                assert_eq!(fit.cov, 1.0);
                let outside: Vec<f64> = tt.iter().map(|&t| scale * 120.0 * ratio(t)).collect();
                let bounded = trace_chi(
                    &tt,
                    &outside,
                    &ratio,
                    0.0,
                    &ev,
                    scale,
                    0.2,
                    5.0,
                    robust,
                    &mut scratch,
                );
                assert!((bounded.f0 - scale * 105.0).abs() < 1e-10);
                assert_eq!(
                    bounded.chi, 25.0,
                    "the unchanged tone interval remains binding"
                );
            }
        }
        for scale in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
            let fit = trace_chi(
                &tt,
                &tt,
                &ratio,
                0.0,
                &ev,
                scale,
                0.2,
                5.0,
                true,
                &mut scratch,
            );
            assert!(fit.chi.is_infinite() && fit.f0.is_nan());
        }
        let ff: Vec<f64> = tt.iter().map(|&t| 120.0 * ratio(t)).collect();
        let missing = trace_chi(
            &tt,
            &ff,
            &|_| f64::NAN,
            0.0,
            &ev,
            1.2,
            0.2,
            5.0,
            true,
            &mut scratch,
        );
        assert!(missing.chi.is_infinite());
        assert_eq!(missing.cov, 0.0);
    }

    #[test]
    fn source_tone_conversion_preserves_the_change_point_bounds() {
        let scale = 1.2;
        let ratio = |t: f64| 1.0 + 0.05 * (-t / 20.0).tanh();
        let tt: Vec<f64> = (0..480).map(|k| -60.0 + 0.25 * k as f64).collect();
        let ff: Vec<f64> = tt
            .iter()
            .map(|&t| scale * if t < 10.0 { 121.0 } else { 131.0 } * ratio(t))
            .collect();
        let fit = trace_chi(
            &tt,
            &ff,
            &ratio,
            0.0,
            &plain_event(126.0, true),
            scale,
            0.12,
            5.0,
            true,
            &mut TraceScratch::default(),
        );
        let (at, after) = fit.brk.expect("the same permitted RPM change survives conversion");
        assert!(fit.chi < 1e-15);
        assert!((at - 10.0).abs() <= 0.25);
        assert!((fit.f0 - scale * 121.0).abs() < 1e-9);
        assert!((after - scale * 131.0).abs() < 1e-9);
    }

    #[test]
    fn search_json_keeps_the_best_candidates_and_counts_the_rest() {
        let mut result = SearchResult {
            funnel: Funnel::default(),
            nulls: vec![],
            candidates: vec![Candidate::default(); DUMP_CANDIDATES + 3],
            refine: None,
            margin: serde_json::json!({"margin_nats": 7.5}),
            warnings: vec![],
        };
        result.candidates[0].score = 42.0;
        result.candidates[DUMP_CANDIDATES].score = -1.0;
        let dump = serde_json::to_value(result.dump()).unwrap();
        let kept = dump["candidates"].as_array().unwrap();
        assert_eq!(kept.len(), DUMP_CANDIDATES);
        assert_eq!(dump["candidates_total"], DUMP_CANDIDATES + 3);
        assert_eq!(kept[0]["score"], 42.0, "the answer stays at the front");
        assert!(kept.iter().all(|c| c["score"] != -1.0), "the rest are cut");
        assert_eq!(dump["margin"]["margin_nats"], 7.5);

        result.candidates.truncate(2);
        let dump = serde_json::to_value(result.dump()).unwrap();
        assert_eq!(dump["candidates"].as_array().unwrap().len(), 2);
        assert_eq!(dump["candidates_total"], 2);
    }

    #[test]
    fn margin_requires_a_candidate_and_complete_comparison() {
        let mut result = SearchResult {
            funnel: Funnel::default(),
            nulls: vec![],
            candidates: vec![Candidate::default()],
            refine: None,
            margin: serde_json::json!({"margin_nats": null}),
            warnings: vec![],
        };
        assert!(result.margin_passes(3.0));
        assert!(result.margin_passes(6.0));
        for stage in ["pairs", "fine", "confirmers"] {
            result.funnel.truncated = vec![format!("{stage}: 2 -> 1")];
            assert!(!result.margin_passes(3.0), "{stage}");
            assert!(!result.margin_passes(6.0), "{stage}");
        }

        // The same 3/6-nat thresholds apply once the comparison is complete.
        for truncated in [false, true] {
            result.funnel.truncated = if truncated {
                vec!["fine: 2 -> 1".into()]
            } else {
                vec![]
            };
            for (nats, medium, high) in [
                (2.9, false, false),
                (3.0, true, false),
                (5.9, true, false),
                (6.0, true, true),
            ] {
                result.margin = serde_json::json!({"margin_nats": nats});
                assert_eq!(result.margin_passes(3.0), medium && !truncated);
                assert_eq!(result.margin_passes(6.0), high && !truncated);
            }
        }

        // Neither an otherwise sufficient margin nor an absent rival supplies a winner.
        result.candidates.clear();
        assert!(!result.margin_passes(3.0));
        assert!(!result.margin_passes(6.0));
        result.funnel.truncated.clear();
        result.margin = serde_json::json!({"margin_nats": null});
        assert!(!result.margin_passes(3.0));
        assert!(!result.margin_passes(6.0));

        // A missing or malformed record is not an explicit no-rival result.
        result.candidates.push(Candidate::default());
        for margin in [
            serde_json::json!({}),
            serde_json::json!({"margin_nats": "unavailable"}),
        ] {
            result.margin = margin;
            assert!(!result.margin_passes(3.0));
            assert!(!result.margin_passes(6.0));
        }
    }

    #[test]
    fn core_basis_tracks_the_score_source_and_resets_after_rescoring() {
        let mut m = EventMatch {
            event: "pass".into(), chi: 1.0, dt_free: Some(0.0), ..Default::default()
        };
        let mut null = EventNull {
            event: m.event.clone(),
            chi_null: vec![3.0; MIN_NULL_SAMPLES - 1],
            chi_null_p05: 3.0,
            chi_null_median: 3.0,
            gate_nats: 1.25,
            ..Default::default()
        };
        let score = |m: &mut EventMatch, nulls: &[EventNull]| {
            evidence(std::slice::from_mut(m), nulls, 0)
        };
        assert_eq!(score(&mut m, &[]), 0.0);
        assert!(m.core);
        assert_eq!(m.core_basis, CoreBasis::MissingNullFit);
        assert_eq!(score(&mut m, std::slice::from_ref(&null)), 1.25);
        assert_eq!(m.trace_nats, 0.0);
        assert_eq!(m.core_basis, CoreBasis::SmallNullFit);
        m.chi = CORE_SMALL_NULL_CHI + 0.01;
        score(&mut m, std::slice::from_ref(&null));
        assert!(!m.core);
        assert_eq!(m.core_basis, CoreBasis::NotCore);

        m.chi = 1.0;
        null.chi_null.push(3.0);
        score(&mut m, std::slice::from_ref(&null));
        assert_eq!(m.core_basis, CoreBasis::EmpiricalTrace);
        assert_eq!(m.trace_nats, -(0.5 / 21.0_f64).ln());
        null.chi_null[10..].fill(3.05);
        null.chi_null_median = 3.05;
        score(&mut m, std::slice::from_ref(&null));
        assert_eq!(m.core_basis, CoreBasis::FittedTraceTail);
        assert_eq!(m.trace_nats, 21.0_f64.ln() + NULL_TAIL_EXTRA_NATS);
        m.dt_free = None;
        score(&mut m, std::slice::from_ref(&null));
        assert!(!m.core);
        assert_eq!(m.core_basis, CoreBasis::NotCore);
    }

    #[test]
    fn margin_from_incomplete_confirmer_scores_cannot_certify_a_winner() {
        // The first candidate has two strong matches. Its rival's two initial matches are
        // weak, but two unchecked confirmers will make the rival competitive. Use the actual
        // empirical evidence calculation, without the extrapolated tail or thin-null fallback.
        let nulls: Vec<EventNull> = ["e1", "e2", "e3", "e4"]
            .into_iter()
            .map(|event| EventNull {
                event: event.into(),
                chi_null: vec![1.0; 40],
                n_null: 40,
                chi_null_p05: 1.0,
                chi_null_median: 1.0,
                ..Default::default()
            })
            .collect();
        let candidate = |flight: &str, fits: &[(&str, f64)]| {
            let mut events: Vec<EventMatch> = fits
                .iter()
                .map(|&(event, chi)| EventMatch {
                    event: event.into(),
                    flight: format!("{flight}-{event}"),
                    chi,
                    dt_free: Some(0.0),
                    ..Default::default()
                })
                .collect();
            let score = evidence(&mut events, &nulls, 0);
            Candidate {
                n_explained: events.len(),
                events,
                score,
                ..Default::default()
            }
        };
        let winner = candidate("winner", &[("e1", 0.5), ("e2", 0.5)]);
        let partial_rival = candidate("rival", &[("e1", 2.0), ("e2", 2.0)]);
        let complete_rival = candidate(
            "rival",
            &[("e1", 2.0), ("e2", 2.0), ("e3", 0.5), ("e4", 0.5)],
        );
        assert!(winner.events.iter().all(|m| m.core));
        assert!(!same_explanation(&winner, &partial_rival));
        let observed_margin = winner.score - partial_rival.score;
        assert!(observed_margin >= 6.0, "{observed_margin}");
        assert!(complete_rival.score > winner.score);
        let complete_margin = complete_rival.score - winner.score;
        assert!(complete_margin < 3.0, "{complete_margin}");

        let mut result = SearchResult {
            funnel: Funnel {
                truncated: vec!["confirmers: 2 -> 1".into()],
                ..Default::default()
            },
            nulls,
            candidates: vec![winner.clone(), partial_rival],
            refine: None,
            margin: serde_json::json!({"margin_nats": observed_margin}),
            warnings: vec![],
        };
        for threshold in [3.0, 6.0] {
            assert!(
                !result.margin_passes(threshold),
                "the provisional {observed_margin:.2}-nat gap hides a rival that overtakes the winner"
            );
        }

        // Completing the comparison both changes the winner and reveals the small true gap.
        result.funnel.truncated.clear();
        result.candidates = vec![complete_rival, winner];
        result.margin = serde_json::json!({"margin_nats": complete_margin});
        assert!(!result.margin_passes(3.0));
        assert!(!result.margin_passes(6.0));
    }

    #[test]
    fn finalization_checks_every_promoted_leader() {
        let m = |event: &str, flight: String| EventMatch {
            event: event.into(),
            flight,
            ..Default::default()
        };
        let mut cands: Vec<Candidate> = (0..180)
            .map(|i| Candidate {
                events: vec![m("e1", "A".into()), m("e2", format!("coincidence{i}"))],
                n_explained: 2,
                score: 1000.0 - i as f64,
                ..Default::default()
            })
            .collect();
        // Two separate passes by the same aircraft are permitted; independence is between
        // events, not aircraft identifiers. Both events still have to survive clock checks.
        cands.push(Candidate {
            events: vec![m("e3", "B".into()), m("e4", "B".into())],
            n_explained: 2,
            score: 1.0,
            ..Default::default()
        });
        let checked = AtomicUsize::new(0);
        let out = finalize_candidates(cands, &|cand| {
            checked.fetch_add(1, Ordering::Relaxed);
            if cand.events[0].event == "e1" {
                cand.events.pop();
                cand.n_explained = 1;
            }
        });
        assert_eq!(checked.load(Ordering::Relaxed), 181);
        assert_eq!(out.len(), 1);
        assert!(out[0].lock_checked);
        assert_eq!(out[0].events[0].event, "e3");
        assert_eq!(out[0].n_explained, 2);
    }

    fn refinement_at(lat: f64, lon: f64, t_start_utc: f64) -> RefineResult {
        RefineResult {
            lat,
            lon,
            t_start_utc,
            radius_m: 75.0,
            radius_basis: "synthetic test point".into(),
            step_m: 25.0,
            lats: vec![lat],
            lons: vec![lon],
            dchi2: vec![vec![0.0]],
            radius_lower_bound: false,
            region_cells: 1,
        }
    }

    #[test]
    fn competing_position_compares_complete_assignments_and_current_locations() {
        let top = Candidate {
            lat: 0.0,
            lon: 0.0,
            score: 24.0,
            fine_score: Some(18.0),
            events: [("e1", "A"), ("e2", "B")].into_iter()
                .map(|(event, flight)| EventMatch {
                    event: event.into(), flight: flight.into(), ..Default::default()
                }).collect(),
            ..Default::default()
        };
        let mut peer = top.clone();
        peer.lat = 0.025;
        peer.events.reverse();
        let mut r = SearchResult {
            funnel: Funnel::default(),
            nulls: vec![],
            candidates: vec![top.clone(), peer.clone()],
            refine: Some(refinement_at(0.0, 0.0, 0.0)),
            margin: serde_json::Value::Null,
            warnings: vec![],
        };
        let (d, stage) = r.competing_trace_position().unwrap();
        assert!(d > 2700.0 && d < 2900.0);
        assert_eq!(stage, "refined");

        // A refined candidate's old fine-grid score cannot keep a discarded tie alive.
        r.candidates[1].score = 23.0;
        assert!(r.competing_trace_position().is_none());
        r.candidates[1].score = 24.0;
        r.candidates[1].lat = 0.0;
        assert!(r.competing_trace_position().is_none());

        // Inspect all surviving candidates, even behind the 25 shown in the report.
        r.candidates.resize(31, top.clone());
        peer.fine_score = None;
        peer.score = 18.0;
        r.candidates.push(peer.clone());
        assert_eq!(r.competing_trace_position().unwrap().1, "fine_grid");
        r.candidates[0].fine_assignment_changed = true;
        assert!(r.competing_trace_position().is_none());
        r.candidates[0].fine_assignment_changed = false;
        r.candidates.last_mut().unwrap().score = 17.9;
        assert!(r.competing_trace_position().is_none());
        *r.candidates.last_mut().unwrap() = peer;
        r.candidates.last_mut().unwrap().events.pop();
        assert!(r.competing_trace_position().is_none());
        r.candidates.last_mut().unwrap().events = top.events.clone();
        r.candidates.last_mut().unwrap().lat = 0.06;
        assert!(r.competing_trace_position().is_none(), "the distinct-rival margin covers this place");
    }

    #[test]
    fn refinement_reranks_promoted_leaders_without_mixing_candidate_state() {
        let candidates: Vec<Candidate> = [("A", 10.0), ("B", 9.0), ("C", 6.0), ("D", 1.0)]
            .into_iter()
            .enumerate()
            .map(|(i, (flight, score))| Candidate {
                lat: 40.0 + i as f64 * 0.1,
                lon: -73.0,
                t_start_utc: 1000.0,
                score,
                lock_checked: true,
                n_explained: 2,
                events: ["e1", "e2"]
                    .into_iter()
                    .map(|event| EventMatch {
                        event: event.into(),
                        flight: flight.into(),
                        ..EventMatch::default()
                    })
                    .collect(),
                ..Candidate::default()
            })
            .collect();
        // B wins after rescoring; B's refinement fails; or rescoring B promotes the
        // already-refined A again. A cached radius must always travel with its candidate.
        // If B cannot refine, A's better fine-grid score already defeats its margin; C need
        // not be refined before that comparison can stop.
        for (a_score, b_score, winner, has_radius, tried) in [
            (5.0, Some(8.0), "B", true, &["A", "B", "C"][..]),
            (5.0, None, "B", false, &["A", "B"][..]),
            (8.0, Some(7.0), "A", true, &["A", "B"][..]),
        ] {
            let mut checked = Vec::new();
            let (out, refined) = refine_candidates(candidates.clone(), &|_| {}, |c| {
                let flight = c.events[0].flight.as_str();
                checked.push(flight.to_string());
                let score = match flight {
                    "A" => a_score,
                    "B" => b_score?,
                    "C" => c.score,
                    _ => panic!("a candidate below the best rival need not be refined"),
                };
                let updated = Candidate {
                    lat: c.lat + 0.001,
                    t_start_utc: c.t_start_utc + 0.375,
                    score,
                    ..c.clone()
                };
                let r = refinement_at(updated.lat, updated.lon, updated.t_start_utc);
                Some((updated, r))
            });
            assert_eq!(checked, tried);
            assert_eq!(out[0].events[0].flight, winner);
            assert!(out.windows(2).all(|w| w[0].score >= w[1].score));
            assert_eq!(refined.is_some(), has_radius);
            if let Some(r) = refined {
                assert_eq!((out[0].lat, out[0].lon), (r.lat, r.lon));
                assert_eq!(out[0].t_start_utc, r.t_start_utc);
            } else {
                assert_eq!(out[0].lat, candidates[1].lat);
                assert_eq!(out[0].t_start_utc, candidates[1].t_start_utc);
                assert_eq!(out[0].score, candidates[1].score);
            }
        }
    }

    /// Metamorphic: a gain only one side could have cannot move the margin, whatever the gain is.
    /// Refined against refined, or both at their fine cells when either was refused.
    #[test]
    fn margin_compares_the_leader_and_its_rival_at_the_same_polish() {
        let candidate = |flight: &str, score: f64, lat: f64| Candidate {
            lat,
            lon: -73.0,
            t_start_utc: 1000.0,
            score,
            lock_checked: true,
            n_explained: 2,
            events: ["e1", "e2"]
                .into_iter()
                .map(|event| EventMatch {
                    event: event.into(),
                    flight: flight.into(),
                    ..EventMatch::default()
                })
                .collect(),
            ..Candidate::default()
        };
        // A's neighbour has the same flights about 1 km away: position ambiguity, not a rival.
        let candidates = vec![
            candidate("A", 30.0, 40.0),
            candidate("A", 29.9, 40.01),
            candidate("B", 28.0, 41.0),
            candidate("C", 27.0, 42.0),
        ];
        let run = |gains: &[(&str, Option<f64>)]| {
            let mut tried = Vec::new();
            let (out, refined) = refine_candidates(candidates.clone(), &|_| {}, |c| {
                let flight = c.events[0].flight.clone();
                tried.push(flight.clone());
                let (_, gain) = gains
                    .iter()
                    .find(|(f, _)| *f == flight)
                    .expect("only the flights a case lists are refined");
                let score = c.score + (*gain)?;
                Some((
                    Candidate { score, ..c.clone() },
                    refinement_at(c.lat, c.lon, c.t_start_utc),
                ))
            });
            let leader = out[0].events[0].flight.clone();
            (tried, leader, margin_report(&out), refined.is_some())
        };
        let nats = |report: &serde_json::Value| report["margin_nats"].as_f64().unwrap();
        for gain in [0.0, 0.5, 2.0] {
            let (tried, leader, report, has_radius) = run(&[("A", Some(gain)), ("B", Some(gain))]);
            assert_eq!(tried, ["A", "B"]);
            assert_eq!(leader, "A");
            assert!((nats(&report) - 2.0).abs() < 1e-12, "gain {gain}: {report}");
            assert_eq!(report["margin_basis"], "refined");
            assert!(has_radius);

            // A refused rival: the leader keeps its radius and reported score, not a margin the
            // rival never had the chance to answer.
            let (tried, leader, report, has_radius) = run(&[("A", Some(gain)), ("B", None)]);
            assert_eq!(tried, ["A", "B"]);
            assert_eq!(leader, "A");
            assert!((nats(&report) - 2.0).abs() < 1e-12, "gain {gain}: {report}");
            assert_eq!(report["margin_basis"], "fine_grid");
            assert_eq!(report["margin_top_score"], 30.0);
            assert_eq!(report["margin_rival_score"], 28.0);
            assert_eq!(report["top_score"], 30.0 + gain);
            assert!(has_radius);

            // A refused leader: the rival's gain does not count against it either.
            let (tried, leader, report, has_radius) = run(&[("A", None), ("B", Some(gain))]);
            assert_eq!(tried, ["A", "B"]);
            assert_eq!(leader, "A");
            assert!((nats(&report) - 2.0).abs() < 1e-12, "gain {gain}: {report}");
            assert_eq!(report["margin_basis"], "fine_grid");
            assert!(!has_radius);
        }
        // A rival that overtakes when refined takes the lead, with its own radius. At the fine
        // cells it trails A's neighbour, a different explanation from it, and leads C by 1 nat,
        // closer than A's 3 refined, so both get a refinement attempt before the margin is read.
        let (tried, leader, report, has_radius) =
            run(&[("A", Some(0.0)), ("B", Some(5.0)), ("C", Some(0.0))]);
        assert_eq!(tried, ["A", "B", "A", "C"]);
        assert_eq!(leader, "B");
        assert!((nats(&report) - 3.0).abs() < 1e-12, "{report}");
        assert_eq!(report["margin_basis"], "refined");
        assert!(has_radius);
        // Leading only because the other side was refused is no margin at all.
        let (tried, leader, report, has_radius) = run(&[("A", None), ("B", Some(5.0))]);
        assert_eq!(tried, ["A", "B"]);
        assert_eq!(leader, "B");
        assert!((nats(&report) + 2.0).abs() < 1e-12, "{report}");
        assert_eq!(report["margin_basis"], "fine_grid");
        assert!(has_radius);
        // A rival that falls when refined yields to the next one, which is then refined too.
        let (tried, leader, report, _) =
            run(&[("A", Some(1.0)), ("B", Some(-5.0)), ("C", Some(1.0))]);
        assert_eq!(tried, ["A", "B", "C"]);
        assert_eq!(leader, "A");
        assert!((nats(&report) - 3.0).abs() < 1e-12, "{report}");
        assert_eq!(report["margin_basis"], "refined");
    }

    #[test]
    fn refinement_reaches_rivals_hidden_by_earlier_gains() {
        let candidates: Vec<Candidate> = [("A", 30.0), ("B", 29.8), ("C", 29.7), ("D", 20.0)]
            .into_iter()
            .enumerate()
            .map(|(i, (flight, score))| Candidate {
                lat: 40.0 + i as f64 * 0.1,
                lon: -73.0,
                t_start_utc: 1000.0,
                score,
                lock_checked: true,
                n_explained: 2,
                events: ["e1", "e2"]
                    .into_iter()
                    .map(|event| EventMatch {
                        event: event.into(),
                        flight: flight.into(),
                        ..EventMatch::default()
                    })
                    .collect(),
                ..Candidate::default()
            })
            .collect();
        // A rises to 35 and B to 30. Comparing their refined scores gives 5 nats, but C
        // still trails A by only 0.3 at their fine cells. It must get a refinement attempt:
        // it may fail, remain behind B, or become the winner with its own place and radius.
        for (c_score, winner, margin, basis) in [
            (None, "A", 0.3, "fine_grid"),
            (Some(29.9), "A", 5.0, "refined"),
            (Some(36.0), "C", 1.0, "refined"),
        ] {
            let mut attempted = Vec::new();
            let (out, refined) = refine_candidates(
                candidates.clone(),
                &|_| panic!("these candidates already passed the clock check"),
                |c| {
                    let flight = c.events[0].flight.as_str();
                    attempted.push(flight.to_string());
                    let score = match flight {
                        "A" => 35.0,
                        "B" => 30.0,
                        "C" => c_score?,
                        _ => panic!("D cannot limit the margin"),
                    };
                    let updated = Candidate {
                        lat: c.lat + 0.001,
                        t_start_utc: c.t_start_utc + 0.375,
                        score,
                        ..c.clone()
                    };
                    let r = refinement_at(updated.lat, updated.lon, updated.t_start_utc);
                    Some((updated, r))
                },
            );
            assert_eq!(attempted, ["A", "B", "C"]);
            assert_eq!(out[0].events[0].flight, winner);
            assert!(out.windows(2).all(|w| w[0].score >= w[1].score));
            let r = refined.expect("the reported winner was refined");
            assert_eq!((out[0].lat, out[0].lon), (r.lat, r.lon));
            assert_eq!(out[0].t_start_utc, r.t_start_utc);
            let report = margin_report(&out);
            assert!(
                (report["margin_nats"].as_f64().unwrap() - margin).abs() < 1e-12,
                "{report}"
            );
            assert_eq!(report["margin_basis"], basis);
            if c_score.is_none() {
                // C stays below B in current-score order, but its fine-grid comparison
                // still controls the margin. A retains its coherent refined answer.
                assert_eq!(out[1].events[0].flight, "B");
                assert_eq!(out[2].events[0].flight, "C");
                assert_eq!(report["top_score"], 35.0);
                assert_eq!(report["margin_top_score"], 30.0);
                assert_eq!(report["margin_rival_score"], 29.7);
                assert_eq!(report["next_distinct_score"], 29.7);
                assert_eq!(out[2].lat, candidates[2].lat);
                assert_eq!(out[2].t_start_utc, candidates[2].t_start_utc);
                assert!(out[2].fine_score.is_none());
            }
        }
    }

    #[test]
    fn refinement_checks_newly_promoted_coarse_candidates_before_fallback() {
        let candidates = ["A", "B", "C", "D"]
            .into_iter()
            .enumerate()
            .map(|(i, flight)| Candidate {
                score: 10.0 - i as f64,
                t_start_utc: 1000.0,
                lock_checked: i < 2,
                n_explained: 2,
                events: ["e1", "e2"]
                    .into_iter()
                    .map(|event| EventMatch {
                        event: event.into(),
                        flight: flight.into(),
                        ..EventMatch::default()
                    })
                    .collect(),
                ..Candidate::default()
            })
            .collect();
        let checked = AtomicUsize::new(0);
        let mut attempted = Vec::new();
        let (out, refined) = refine_candidates(
            candidates,
            &|c| {
                checked.fetch_add(1, Ordering::Relaxed);
                match c.events[0].flight.as_str() {
                    "C" => {
                        c.events.pop();
                        c.n_explained = 1;
                    }
                    "D" => {}
                    _ => panic!("previously checked candidates must not be rechecked"),
                }
            },
            |c| {
                let flight = c.events[0].flight.as_str();
                attempted.push(flight.to_string());
                let score = match flight {
                    "A" => 2.0,
                    "B" => 3.0,
                    "D" => return None,
                    _ => panic!("a rejected one-event candidate cannot be refined"),
                };
                Some((
                    Candidate { score, ..c.clone() },
                    refinement_at(c.lat, c.lon, c.t_start_utc),
                ))
            },
        );
        assert_eq!(checked.load(Ordering::Relaxed), 2);
        assert_eq!(attempted, ["A", "B", "D"]);
        assert_eq!(out[0].events[0].flight, "D");
        assert!(out[0].lock_checked);
        assert_eq!(out[0].n_explained, 2);
        assert_eq!(out[0].score, 7.0);
        assert!(refined.is_none());
        assert!(out.iter().all(|c| c.events[0].flight != "C"));
    }

    #[test]
    fn clock_profile_keeps_subcell_minima_and_final_observations() {
        for base in [0.0, 1_788_895_000.0] {
            for (lo, hi) in [(-3.2, 4.1), (-21.73, 401.9), (-401.9, 21.73)] {
                let mut last = f64::NAN;
                let (clock, cost) = profile_clock(base + lo, base + hi, false, |t| {
                    last = t;
                    // Independently known minimum; an asymmetric broad window makes it
                    // miss the coarse lattice without changing the observed objective.
                    (t - base).powi(2)
                })
                .unwrap();
                assert!(
                    (clock - base).abs() < 0.01,
                    "base {base}, window {lo}..{hi}: clock error {} s",
                    clock - base
                );
                assert_eq!(last, clock);
                assert_eq!(cost, (clock - base).powi(2));
            }
        }
        assert!(profile_clock(0.0, 1000.0, false, |_| f64::INFINITY).is_none());
        let mut last = 0.0;
        assert_eq!(
            profile_clock(12.0, 12.0, false, |t| {
                last = t;
                7.0
            }),
            Some((12.0, 7.0))
        );
        assert_eq!(last, 12.0);
    }

    #[test]
    fn quick_clock_late_scan_preserves_successes_and_skips_unsupported_fits() {
        // A finite quick scan, an accepted CPA seed and an accepted midpoint all
        // keep the original returned value AND the complete evaluation sequence.
        // The fourth case has no support and must add no full fits.
        for mode in 0..4 {
            let score = |clock: f64, full: bool| {
                if mode == 0 && !full {
                    (clock * clock, false)
                } else if mode == 1 && full {
                    ((clock - 0.25).powi(2), true)
                } else if mode == 2 && full {
                    (clock * clock, clock == 0.0)
                } else {
                    (f64::INFINITY, false)
                }
            };
            let mut expected_calls = Vec::new();
            let expected = profile_quick_clock(-1.0, 1.0, &[0.25], |clock, full| {
                expected_calls.push((clock, full));
                score(clock, full)
            });
            let mut actual_calls = Vec::new();
            let mut support_checks = 0;
            let actual = profile_quick_clock_with_support(
                -1.0,
                1.0,
                &[0.25],
                |clock, full| {
                    actual_calls.push((clock, full));
                    score(clock, full)
                },
                |_| {
                    assert_eq!(mode, 3, "an established success must not scan again");
                    support_checks += 1;
                    false
                },
            );
            assert_eq!(actual, expected);
            assert_eq!(actual_calls, expected_calls);
            assert_eq!(support_checks > 0, mode == 3);
        }
        for (lo, hi) in [
            (f64::NAN, 1.0),
            (0.0, f64::INFINITY),
            (1.0, -1.0),
            (-f64::MAX, f64::MAX),
        ] {
            assert!(
                profile_quick_clock_with_support(
                    lo,
                    hi,
                    &[],
                    |_, _| panic!("an invalid interval cannot fit a trace"),
                    |_| panic!("an invalid interval cannot inspect support"),
                )
                .is_none()
            );
        }
    }

    #[test]
    fn quick_clock_late_scan_restores_a_supported_eligible_clock() {
        let mut full_calls = Vec::new();
        let mut last = None;
        let found = profile_quick_clock_with_support(
            -2.0,
            6.0,
            &[-3.0],
            |clock, full| {
                last = Some(clock);
                if full {
                    full_calls.push(clock);
                    (clock * clock, clock.abs() < 0.1)
                } else {
                    (f64::INFINITY, false)
                }
            },
            |clock| (-0.25..=0.25).contains(&clock),
        );
        assert_eq!(found, Some((0.0, 0.0)));
        assert_eq!(last, Some(0.0));
        assert_eq!(&full_calls[..3], &[-2.0, 2.0, 6.0]);
        assert!(
            full_calls[3..]
                .iter()
                .all(|clock| (-0.25..=0.25).contains(clock))
        );
    }

    #[test]
    fn quick_clock_recovery_preserves_successes_and_bounds_full_trace_work() {
        let mut expected = Vec::new();
        let original = profile_clock(-1.0, 1.0, true, |t| {
            expected.push(t);
            t * t
        });
        let mut actual = Vec::new();
        let kept = profile_quick_clock(-1.0, 1.0, &[0.0], |t, full| {
            assert!(!full, "a scorable quick scan must not run the fallback");
            actual.push(t);
            (t * t, false)
        });
        assert_eq!(kept, original);
        assert_eq!(actual, expected);

        for valid in [false, true] {
            let mut full_calls = Vec::new();
            let recovered =
                profile_quick_clock(-1.0, 1.0, &[0.1, 0.1, f64::NAN, 2.0, -0.2], |t, full| {
                    if full {
                        full_calls.push(t);
                        (t * t, valid)
                    } else {
                        (f64::INFINITY, false)
                    }
                });
            if valid {
                assert_eq!(recovered, Some((0.1, 0.1 * 0.1)));
                assert_eq!(full_calls, [0.1, -0.2, 0.1]);
            } else {
                assert!(recovered.is_none());
                assert_eq!(full_calls, [0.1, -0.2, -1.0, 0.0, 1.0]);
            }
        }
    }

    #[test]
    fn quick_clock_retries_bounded_full_ridges_after_uncertain_seeds_fail() {
        for (seeds, expected) in [
            ([-2.0, 2.0], vec![-1.0, 0.0, 1.0, 0.0]),
            ([-0.5, 0.5], vec![-0.5, 0.5, -1.0, 0.0, 1.0, 0.0]),
            ([-1.0, 1.0], vec![-1.0, 1.0, 0.0, 0.0]),
            ([f64::NAN, f64::INFINITY], vec![-1.0, 0.0, 1.0, 0.0]),
        ] {
            let mut full_calls = Vec::new();
            let mut last = None;
            let found = profile_quick_clock(-1.0, 1.0, &seeds, |t, full| {
                last = Some((t, full));
                if full {
                    full_calls.push(t);
                    (t * t, t.abs() < 0.1)
                } else {
                    (f64::INFINITY, false)
                }
            });
            assert_eq!(found, Some((0.0, 0.0)));
            assert_eq!(last, Some((0.0, true)));
            assert_eq!(full_calls, expected);
        }

        let mut full_calls = Vec::new();
        assert_eq!(
            profile_quick_clock(0.0, 0.0, &[], |t, full| {
                if full {
                    full_calls.push(t);
                    (0.0, true)
                } else {
                    (f64::INFINITY, false)
                }
            }),
            Some((0.0, 0.0))
        );
        assert_eq!(full_calls, [0.0, 0.0]);

        for (lo, hi) in [
            (f64::NAN, 1.0),
            (0.0, f64::NAN),
            (f64::NEG_INFINITY, 1.0),
            (0.0, f64::INFINITY),
            (1.0, -1.0),
            (-f64::MAX, f64::MAX),
        ] {
            assert!(
                profile_quick_clock(lo, hi, &[0.0], |_, _| {
                    panic!("an invalid clock interval must not be evaluated")
                })
                .is_none()
            );
        }
    }

    #[test]
    fn quick_clock_retains_dense_physical_ridges_with_sparse_tails() {
        let dem = FlatElevation(0.0);
        let medium = fdop_types::atmo::Medium::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(medium);
        let prop = Prop::still(medium.c);
        for (start, centre_bias, wide_prior) in [
            (0.0, 0.0_f64, false),
            (1_788_895_000.0, 0.0, false),
            (0.0, 2.0, false),
            (1_788_895_000.0, -2.0, false),
            (0.0, 3.0, true),
            (1_788_895_000.0, 3.0, true),
        ] {
            let mut case = compact_fine_grid_case(start, false);
            if wide_prior {
                // The actual clock remains permitted, but is neither the midpoint
                // nor an endpoint of the scan. An uncertain fitted CPA also names
                // a different clock; none of these proposals proves absence.
                case.p.start_lo = start - 1.0;
                case.p.start_hi = start + 5.0;
            }
            let o = observer(case.obs.0, case.obs.1, &dem);
            let assignments = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            for ((event, track), when) in case
                .events
                .iter_mut()
                .zip(&mut case.tracks)
                .zip([120.0, 360.0])
            {
                // The measured ridge has a dense physical centre and sparse observed
                // tails. All frequencies come from the complete trajectory, before
                // retaining only its central ADS-B coverage.
                let offsets = (0..20)
                    .map(|i| -150.0 + i as f64 * 5.0)
                    .chain((0..=80).map(|i| -9.6 + i as f64 * 0.24))
                    .chain((0..20).map(|i| 55.0 + i as f64 * 5.0));
                event.tr_t.clear();
                event.tr_f.clear();
                for offset in offsets {
                    let t = start + event.t_rec + offset;
                    let (_, _, ratio) = track.solve_emission_p(t, o.x, &prop, None).unwrap();
                    event.tr_t.push(t - start);
                    event.tr_f.push(event.f0 * ratio);
                }
                (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
                // A noisy fitted centre may sit outside a tighter recording prior
                // while its admitted uncertainty still contains the physical pass.
                // Keep every observed time and frequency unchanged.
                event.t_rec += centre_bias;
                event.t_tol = if wide_prior {
                    10.0
                } else {
                    1.0 + centre_bias.abs()
                };
                if centre_bias != 0.0 {
                    let cpa = track.cpa_nearest_time(o.x, start + when, 30.0).unwrap();
                    let implied = cpa.t_r_fit_p(&prop) - event.t_rec;
                    assert!((implied - start).abs() > 1.0);
                    assert!((implied - start).abs() < event.t_tol);
                }
                let keep: Vec<_> = (0..track.t.len())
                    .filter(|&i| (track.t[i] - start - when).abs() <= 15.0)
                    .collect();
                track.t = keep.iter().map(|&i| track.t[i]).collect();
                track.pos = keep.iter().map(|&i| track.pos[i]).collect();
                track.vel = keep.iter().map(|&i| track.vel[i]).collect();

                let grid = RatioGrid::build(
                    track,
                    o.x,
                    &prop,
                    start + event.q_t[0] - 2.0,
                    start + event.q_t.last().unwrap() + 2.0,
                    0.5,
                    case.p.max_gap_s,
                );
                // Every original quick clock fails its five-observation minimum,
                // despite the full trace retaining the existing 60% coverage.
                for shift in [-1.0, 0.0, 1.0] {
                    let fit = trace_chi(
                        &event.q_t,
                        &event.q_f,
                        &|t| grid.at(t),
                        start + shift,
                        event,
                        1.0,
                        event.sigma_hz.max(0.6),
                        case.p.cap_sigma,
                        false,
                        &mut TraceScratch::default(),
                    );
                    assert!(
                        fit.chi.is_infinite(),
                        "start={start}, shift={shift}: {fit:?}"
                    );
                }
            }
            if wide_prior {
                assert!(
                    eval_point(
                        &o,
                        &assignments,
                        &case.events,
                        &case.tracks,
                        &case.p,
                        &atmo,
                        true,
                        true,
                        false,
                    )
                    .is_some(),
                    "the wider prior still contains an accepted exact two-flight fit"
                );
            }
            let quick = eval_point(
                &o,
                &assignments,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                true,
                true,
            )
            .expect("a supported full ridge must reach the fine stage");
            assert!(
                quick
                    .chis
                    .iter()
                    .all(|fit| fit.cov >= 0.6 && fit.chi < 10.0)
            );
            assert!((quick.t_s - start).abs() < 0.01);
            let fine = eval_point(
                &o,
                &assignments,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                true,
                false,
            )
            .expect("the same pair must pass the unchanged exact trace gates");
            assert!(fine.chis.iter().all(|fit| fit.cov >= 0.6 && fit.chi < 10.0));

            let frame = Frame::new(&case.p.region);
            let (east, north) = frame.en(case.obs.0, case.obs.1);
            let seed = Joined {
                ei: 0,
                ej: 1,
                ti: 0,
                tj: 1,
                te_i: start + 120.0,
                te_j: start + 360.0,
                e: east,
                n: north,
                t_s: quick.t_s,
            };
            let inp = SearchInputs {
                heard_times: case.events.iter().map(|event| event.t_rec).collect(),
                events: case.events.clone(),
                tracks: &case.tracks,
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            case.p.fine_half_m = 0.0;
            let candidate = fine_candidate(&seed, &frame, &case.events, &inp, &case.p, &[])
                .expect("the retained join must produce a two-aircraft candidate");
            assert_eq!(candidate.events.len(), 2);
            assert!((candidate.t_start_utc - start).abs() < 0.05);

            // Keep the same observations, but remove most of one track's archive
            // support. A few central points alone cannot use this recovery.
            let track = &mut case.tracks[0];
            let middle = track.t.len() / 2;
            track.t = track.t[middle - 1..=middle + 1].to_vec();
            track.pos = track.pos[middle - 1..=middle + 1].to_vec();
            track.vel = track.vel[middle - 1..=middle + 1].to_vec();
            assert!(
                eval_point(
                    &o,
                    &assignments,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    true,
                    true,
                    true,
                )
                .is_none(),
                "insufficient full-trace coverage must remain refused"
            );
        }
    }

    #[test]
    fn valid_clock_preserves_eligible_and_rejects_invalid_profiles() {
        let mut original_calls = Vec::new();
        let original = profile_clock(-400.0, 400.0, false, |t| {
            original_calls.push(t);
            t * t
        });
        for valid in [true, false] {
            let mut calls = Vec::new();
            let result = profile_valid_clock(-400.0, 400.0, |t| {
                calls.push(t);
                (t * t, valid)
            });
            assert_eq!(calls, original_calls);
            assert_eq!(result, if valid { original } else { None });
        }
    }

    #[test]
    fn valid_clock_recovers_locally_and_restores_the_returned_clock() {
        let mut original_calls = Vec::new();
        profile_clock(-400.0, 400.0, false, |t| {
            original_calls.push(t);
            t * t
        })
        .unwrap();
        let seed = original_calls
            .iter()
            .copied()
            .filter(|&t| t >= 1.0)
            .min_by(f64::total_cmp)
            .unwrap();
        let mut calls = Vec::new();
        let result = profile_valid_clock(-400.0, 400.0, |t| {
            calls.push(t);
            (t * t, t >= 1.0)
        })
        .unwrap();
        assert_eq!(&calls[..original_calls.len()], &original_calls);
        // This 800-second window has two-second scan spacing. Recovery stays in
        // the eligible sample's neighborhood and avoids another full-window scan.
        assert!(calls[original_calls.len()..]
            .iter()
            .all(|&t| (seed - 2.0..=seed + 2.0).contains(&t)));
        assert!(calls.len() <= original_calls.len() + 40);
        assert!((1.0..=1.01).contains(&result.0));
        assert_eq!(result.1, result.0 * result.0);
        assert_eq!(calls.last().copied(), Some(result.0));
    }

    #[test]
    fn valid_clock_retains_a_sample_missed_by_local_polishing() {
        let mut initial = Vec::new();
        profile_clock(0.0, 1.0, false, |t| {
            initial.push(t);
            t * t
        })
        .unwrap();
        // Only this original polish sample is eligible. Clipping its neighboring
        // interval changes the local scan nodes, so none rediscovers the sample.
        let island = *initial.iter().find(|&&t| t > 0.0 && t < 0.25).unwrap();
        let mut calls = Vec::new();
        let result = profile_valid_clock(0.0, 1.0, |t| {
            calls.push(t);
            (t * t, (t - island).abs() < 1e-12)
        })
        .unwrap();
        assert_eq!(result, (island, island * island));
        assert_eq!(&calls[..initial.len()], &initial);
        assert!(calls[initial.len()..calls.len() - 1]
            .iter()
            .all(|&t| (t - island).abs() >= 1e-12));
        assert_eq!(calls.last().copied(), Some(island));
    }

    #[test]
    fn seeded_clock_preserves_successes_and_zero_width_failures_exactly() {
        for (lo, hi, valid) in [(-400.0, 400.0, true), (0.0, 80.0, true), (1.0, 1.0, false)] {
            let mut original_calls = Vec::new();
            let original = profile_valid_clock(lo, hi, |t| {
                original_calls.push(t);
                (t * t, valid)
            });
            let mut calls = Vec::new();
            let recovered = profile_valid_clock_seeded(lo, hi, &[1.0, 1.173, 20.31], |t| {
                calls.push(t);
                (t * t, valid)
            });
            assert_eq!(recovered, original);
            assert_eq!(calls, original_calls);
        }
    }

    #[test]
    fn seeded_clock_keeps_an_eligible_seed_between_local_scan_nodes() {
        let (lo, hi, seed) = (-400.0, 401.0, 0.173);
        let score = |t: f64| {
            let valid = (t - seed).abs() < 1e-12;
            (if valid { 1.0 } else { 0.0 }, valid)
        };
        let mut original_calls = Vec::new();
        assert!(
            profile_valid_clock(lo, hi, |t| {
                original_calls.push(t);
                score(t)
            })
            .is_none()
        );
        let mut calls = Vec::new();
        let recovered = profile_valid_clock_seeded(lo, hi, &[seed], |t| {
            calls.push(t);
            score(t)
        });
        assert_eq!(recovered, Some((seed, 1.0)));
        assert_eq!(&calls[..original_calls.len()], &original_calls);
        // An odd local scan interval count misses its centre. Only the explicit
        // seed and final state restoration should sample this tiny valid island.
        assert_eq!(calls.iter().filter(|&&t| t == seed).count(), 2);
        let half = (hi - lo) / 400.0;
        assert!(
            calls[original_calls.len()..]
                .iter()
                .all(|&t| (seed - half..=seed + half).contains(&t))
        );
        assert_eq!(calls.last().copied(), Some(seed));
    }

    #[test]
    fn seeded_clock_restores_rejected_fits_and_filters_unused_seeds() {
        for (lo, hi, half) in [(-400.0, 400.0, 2.0), (0.0, 80.0, 0.25)] {
            for finite in [true, false] {
                let score = |t: f64| (if finite { t * t } else { f64::INFINITY }, false);
                let mut original_calls = Vec::new();
                assert!(
                    profile_valid_clock(lo, hi, |t| {
                        original_calls.push(t);
                        score(t)
                    })
                    .is_none()
                );
                let mut calls = Vec::new();
                let seeds = [f64::NAN, f64::INFINITY, lo - 1.0, 1.173, 1.173, hi + 1.0];
                assert!(
                    profile_valid_clock_seeded(lo, hi, &seeds, |t| {
                        calls.push(t);
                        score(t)
                    })
                    .is_none()
                );
                assert_eq!(&calls[..original_calls.len()], &original_calls);
                let extra = &calls[original_calls.len()..calls.len() - 1];
                assert_eq!(extra[0], 1.173);
                // The distinct finite clock earns only its bounded neighborhood,
                // including when its objective lacks support everywhere. Invalid
                // clocks cannot pass, and the original final fits must be restored.
                assert!(extra.len() > 1 && extra.len() < 50);
                assert!(
                    extra
                        .iter()
                        .all(|&t| (1.173 - half..=1.173 + half).contains(&t))
                );
                assert_eq!(calls.last(), original_calls.last());
                calls.clear();
                assert!(
                    profile_valid_clock_seeded(lo, hi, &seeds[..3], |t| {
                        calls.push(t);
                        score(t)
                    })
                    .is_none()
                );
                assert_eq!(calls, original_calls);
            }
        }
    }

    #[test]
    fn seeded_clock_polishes_every_supported_seed_before_comparing() {
        let score = |t: f64| {
            if (t - 100.3).abs() < 0.1 {
                ((t - 100.3).powi(2) + 0.001, true)
            } else if (t - 400.3).abs() < 0.1 {
                ((t - 400.3).powi(2), true)
            } else {
                (0.0, false)
            }
        };
        assert!(score(100.3).0 < score(400.39).0);
        assert!(profile_valid_clock(0.0, 800.0, score).is_none());
        let recovered = profile_valid_clock_seeded(0.0, 800.0, &[100.3, 400.39], score)
            .expect("the initially weaker seed reaches the better eligible basin");
        assert!((recovered.0 - 400.3).abs() < 0.01);
        assert!(recovered.1 < 0.0001);
    }

    #[test]
    fn rejected_clock_seed_neighborhoods_recover_only_after_old_seed_paths_fail() {
        let score = |t: f64| {
            if (t - 100.1).abs() < 0.08 {
                ((t - 100.1).powi(2) + 1.0, true)
            } else if (t - 400.39).abs() < 0.08 {
                ((t - 400.39).powi(2) + 2.0, true)
            } else {
                (0.0, false)
            }
        };
        let seed = 100.39;
        assert!(!score(seed).1);
        let mut original_calls = Vec::new();
        assert!(
            profile_valid_clock(0.0, 800.0, |t| {
                original_calls.push(t);
                score(t)
            })
            .is_none()
        );
        let mut calls = Vec::new();
        let recovered = profile_valid_clock_seeded(0.0, 800.0, &[seed], |t| {
            calls.push(t);
            score(t)
        })
        .expect("a rejected fitted centre can still bracket an eligible shared clock");
        assert_eq!(&calls[..original_calls.len()], &original_calls);
        assert!(
            calls[original_calls.len()..]
                .iter()
                .all(|&t| (seed - 2.0..=seed + 2.0).contains(&t))
        );
        assert!(calls.len() < original_calls.len() + 100);
        assert!((recovered.0 - 100.1).abs() < 0.01);
        assert_eq!(recovered.1, score(recovered.0).0);
        assert_eq!(calls.last().copied(), Some(recovered.0));

        // A later exact seed already succeeds under the established algorithm.
        // Preserve it and its evaluation sequence even though the rejected seed's
        // unvisited neighborhood contains a lower eligible objective.
        calls.clear();
        let kept = profile_valid_clock_seeded(0.0, 800.0, &[seed, 400.39], |t| {
            calls.push(t);
            score(t)
        })
        .unwrap();
        assert_eq!(kept, (400.39, 2.0));
        assert_eq!(calls[original_calls.len()], seed);
        assert!(
            calls[original_calls.len() + 1..]
                .iter()
                .all(|&t| (400.39 - 2.0..=400.39 + 2.0).contains(&t))
        );
        assert_eq!(calls.last().copied(), Some(kept.0));
    }

    #[test]
    fn unscorable_clock_seeds_recover_supported_neighboring_clocks() {
        for base in [0.0, 1_788_895_000.0] {
            let score = |t: f64| {
                let t = t - base;
                if (t - 100.1).abs() < 0.08 {
                    ((t - 100.1).powi(2) + 1.0, true)
                } else if (t - 400.1).abs() < 0.08 {
                    ((t - 400.1).powi(2) + 2.0, true)
                } else if t >= 300.0 {
                    ((t - 600.0).powi(2) + 10.0, false)
                } else {
                    (f64::INFINITY, false)
                }
            };
            let (lo, hi, seed) = (base, base + 800.0, base + 100.39);
            assert_eq!(score(seed), (f64::INFINITY, false));
            let mut original_calls = Vec::new();
            assert!(
                profile_valid_clock(lo, hi, |t| {
                    original_calls.push(t);
                    score(t)
                })
                .is_none()
            );
            let mut calls = Vec::new();
            let recovered = profile_valid_clock_seeded(lo, hi, &[seed], |t| {
                calls.push(t);
                score(t)
            })
            .expect("missing support at a fitted centre does not exclude its neighborhood");
            assert_eq!(&calls[..original_calls.len()], &original_calls);
            assert!(
                calls[original_calls.len()..]
                    .iter()
                    .all(|&t| (seed - 2.0..=seed + 2.0).contains(&t))
            );
            assert!(calls.len() < original_calls.len() + 100);
            assert!((recovered.0 - base - 100.1).abs() < 0.01);
            assert_eq!(recovered.1, score(recovered.0).0);
            assert_eq!(calls.last().copied(), Some(recovered.0));

            // Existing exact-seed and finite rejected-seed recoveries retain their
            // original results and call sequence, even though the unsupported seed's
            // unvisited neighborhood contains a lower accepted objective.
            for legacy_seed in [base + 400.1, base + 400.39] {
                let mut legacy_calls = Vec::new();
                let legacy = profile_valid_clock_seeded(lo, hi, &[legacy_seed], |t| {
                    legacy_calls.push(t);
                    score(t)
                })
                .unwrap();
                calls.clear();
                let kept = profile_valid_clock_seeded(lo, hi, &[seed, legacy_seed], |t| {
                    calls.push(t);
                    score(t)
                })
                .unwrap();
                assert_eq!(kept, legacy);
                assert!((kept.0 - base - 400.1).abs() < 0.01);
                let mut expected = original_calls.clone();
                expected.push(seed);
                expected.extend_from_slice(&legacy_calls[original_calls.len()..]);
                assert_eq!(calls, expected);
            }
        }
    }

    #[test]
    fn unscorable_clock_recovery_does_not_retry_invalid_objectives() {
        for invalid in [f64::NAN, f64::NEG_INFINITY] {
            let mut original_calls = Vec::new();
            assert!(
                profile_valid_clock(-400.0, 400.0, |t| {
                    original_calls.push(t);
                    (invalid, false)
                })
                .is_none()
            );
            let mut calls = Vec::new();
            assert!(
                profile_valid_clock_seeded(
                    -400.0,
                    400.0,
                    &[f64::NAN, f64::INFINITY, -401.0, 1.173, 1.173, 401.0],
                    |t| {
                        calls.push(t);
                        (invalid, false)
                    },
                )
                .is_none()
            );
            let mut expected = original_calls.clone();
            expected.push(1.173);
            expected.push(*original_calls.last().unwrap());
            assert_eq!(calls, expected);
        }
    }

    #[test]
    fn seeded_ungated_clock_preserves_narrow_scans_and_filters_unused_seeds() {
        for (lo, hi, seeds) in [
            (0.0, 80.0, vec![1.173, 20.31]),
            (-400.0, 400.0, vec![f64::NAN, f64::INFINITY, -401.0, 401.0]),
        ] {
            for finite in [true, false] {
                let score = |t: f64| if finite { t * t } else { f64::INFINITY };
                let mut original_calls = Vec::new();
                let original = profile_clock(lo, hi, false, |t| {
                    original_calls.push(t);
                    score(t)
                });
                let mut calls = Vec::new();
                let recovered = profile_clock_seeded(lo, hi, &seeds, |t| {
                    calls.push(t);
                    score(t)
                });
                assert_eq!(recovered, original);
                assert_eq!(calls, original_calls);
            }
        }
    }

    #[test]
    fn seeded_ungated_clock_preserves_original_minima_and_callback_state() {
        for kind in 0..5 {
            let score = |t: f64| match kind {
                0 => t * t,
                1 => 0.0,
                2 => f64::INFINITY,
                3 => f64::NAN,
                _ => f64::NEG_INFINITY,
            };
            let mut original_calls = Vec::new();
            let original = profile_clock(-400.0, 400.0, false, |t| {
                original_calls.push(t);
                score(t)
            });
            let mut calls = Vec::new();
            let seeds = [f64::NAN, f64::INFINITY, -401.0, 1.173, 1.173, 401.0];
            let recovered = profile_clock_seeded(-400.0, 400.0, &seeds, |t| {
                calls.push(t);
                score(t)
            });
            assert_eq!(recovered, original);
            assert_eq!(&calls[..original_calls.len()], &original_calls);
            let extra = &calls[original_calls.len()..calls.len() - 1];
            assert_eq!(extra[0], 1.173);
            if kind >= 3 {
                assert_eq!(extra, &[1.173]);
            } else {
                assert!(extra.len() > 1 && extra.len() < 50);
                assert!(
                    extra
                        .iter()
                        .all(|&t| (1.173 - 2.0..=1.173 + 2.0).contains(&t))
                );
            }
            assert_eq!(calls.last(), original_calls.last());
        }
    }

    #[test]
    fn seeded_ungated_clock_keeps_the_exact_improving_seed() {
        let (lo, hi, seed) = (-400.0, 401.0, 0.173);
        for outside in [100.0, f64::INFINITY] {
            let score = |t: f64| {
                if (t - seed).abs() < 1e-12 {
                    1.0
                } else {
                    outside
                }
            };
            let mut original_calls = Vec::new();
            let original = profile_clock(lo, hi, false, |t| {
                original_calls.push(t);
                score(t)
            });
            assert!(original.is_none_or(|best| best.1 == outside));
            let mut calls = Vec::new();
            let recovered = profile_clock_seeded(lo, hi, &[seed], |t| {
                calls.push(t);
                score(t)
            });
            assert_eq!(recovered, Some((seed, 1.0)));
            assert_eq!(&calls[..original_calls.len()], &original_calls);
            assert_eq!(calls.iter().filter(|&&t| t == seed).count(), 2);
            let half = (hi - lo) / 400.0;
            assert!(
                calls[original_calls.len()..]
                    .iter()
                    .all(|&t| (seed - half..=seed + half).contains(&t))
            );
            assert_eq!(calls.last().copied(), Some(seed));
        }
    }

    #[test]
    fn seeded_ungated_clock_polishes_all_seeds_that_improve_the_original() {
        let score = |t: f64| {
            if (t - 100.3).abs() < 0.1 {
                (t - 100.3).powi(2) + 0.001
            } else if (t - 400.3).abs() < 0.1 {
                (t - 400.3).powi(2)
            } else {
                1.0
            }
        };
        assert!(score(100.3) < score(400.39));
        let original = profile_clock(0.0, 800.0, false, score).unwrap();
        assert_eq!(original.1, 1.0);
        let recovered = profile_clock_seeded(0.0, 800.0, &[100.3, 400.39], score)
            .expect("every seed improving the original minimum must be polished");
        assert!((recovered.0 - 400.3).abs() < 0.01);
        assert!(recovered.1 < 0.0001);
    }

    #[test]
    fn ungated_clock_profiles_near_a_seed_that_is_worse_than_the_original() {
        let seed = 100.39;
        let score = |t: f64| {
            if (t - 100.1).abs() < 0.08 {
                (t - 100.1).powi(2)
            } else {
                0.5 + 1e-6 * t * t
            }
        };
        let mut original_calls = Vec::new();
        let original = profile_clock(0.0, 800.0, false, |t| {
            original_calls.push(t);
            score(t)
        })
        .unwrap();
        assert!(score(seed) > original.1);
        let mut calls = Vec::new();
        let recovered = profile_clock_seeded(0.0, 800.0, &[seed, seed, f64::NAN], |t| {
            calls.push(t);
            score(t)
        })
        .expect("a seed's centre cannot reject its whole clock-cell neighborhood");
        assert!((recovered.0 - 100.1).abs() < 0.01, "{recovered:?}");
        assert!(recovered.1 < original.1);
        assert_eq!(recovered.1, score(recovered.0));
        assert_eq!(&calls[..original_calls.len()], &original_calls);
        assert!(
            calls[original_calls.len()..]
                .iter()
                .all(|&t| (seed - 2.0..=seed + 2.0).contains(&t))
        );
        assert!(calls.len() < original_calls.len() + 50);
        assert_eq!(calls.last().copied(), Some(recovered.0));
    }

    #[test]
    fn ungated_clock_recovers_unsupported_seeds_after_finite_recovery_fails() {
        for base in [0.0, 1_788_895_000.0] {
            for finite_scan in [false, true] {
                let score = |t: f64| {
                    let t = t - base;
                    if (t - 100.1).abs() < 0.08 {
                        (t - 100.1).powi(2) + 1.0
                    } else if (t - 400.1).abs() < 0.08 {
                        (t - 400.1).powi(2) + 2.0
                    } else if finite_scan && t >= 300.0 {
                        (t - 600.0).powi(2) + 10.0
                    } else {
                        f64::INFINITY
                    }
                };
                let (lo, hi, seed) = (base, base + 800.0, base + 100.39);
                assert_eq!(score(seed), f64::INFINITY);
                let mut original_calls = Vec::new();
                let original = profile_clock(lo, hi, false, |t| {
                    original_calls.push(t);
                    score(t)
                });
                assert_eq!(original.map(|b| b.1), finite_scan.then_some(10.0));
                let mut calls = Vec::new();
                let recovered = profile_clock_seeded(lo, hi, &[seed, seed, f64::NAN], |t| {
                    calls.push(t);
                    score(t)
                })
                .expect("a supported neighboring clock must reach the weighted objective");
                assert!((recovered.0 - base - 100.1).abs() < 0.01);
                assert_eq!(recovered.1, score(recovered.0));
                assert_eq!(&calls[..original_calls.len()], &original_calls);
                assert!(calls.len() < original_calls.len() + 100);
                assert!(
                    calls[original_calls.len()..]
                        .iter()
                        .all(|&t| (seed - 2.0..=seed + 2.0).contains(&t))
                );
                assert_eq!(calls.last().copied(), Some(recovered.0));

                // A successful finite-seed recovery keeps its old result and call
                // order, even if the unsupported seed brackets a lower objective.
                for legacy_seed in [base + 400.1, base + 400.16] {
                    let mut legacy_calls = Vec::new();
                    let legacy = profile_clock_seeded(lo, hi, &[legacy_seed], |t| {
                        legacy_calls.push(t);
                        score(t)
                    });
                    calls.clear();
                    let kept = profile_clock_seeded(lo, hi, &[seed, legacy_seed], |t| {
                        calls.push(t);
                        score(t)
                    });
                    assert_eq!(kept, legacy);
                    assert!((kept.unwrap().0 - base - 400.1).abs() < 0.01);
                    let mut expected = original_calls.clone();
                    expected.push(seed);
                    expected.extend_from_slice(&legacy_calls[original_calls.len()..]);
                    assert_eq!(calls, expected);
                }
            }
        }
    }

    #[test]
    fn broad_clock_profiles_polish_the_whole_scanned_cell() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let o = observer(case.obs.0, case.obs.1, &dem);
        let assign = [(0, 0, case.t_s + 1000.0), (1, 1, case.t_s + 1900.0)];
        // Broad fit intervals and an asymmetric recording-start bound put the true clock
        // between samples after the 400-cell limit enlarges their nominal 0.25 s spacing.
        // Keep the exact same observed flyovers; uncertainty must not bias their best clock.
        for event in &mut case.events {
            event.t_tol = 600.0;
        }
        for phase in [0.0, 0.2, 0.7] {
            case.p.start_lo = case.t_s - 20.73 - phase;
            case.p.start_hi = case.t_s + 400.9 - phase;
            for weights in [None, Some(&[1.0, 0.3][..])] {
                let fitted = eval_point_weighted(
                    &o,
                    &assign,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    true,
                    PointGates::All,
                    false,
                    weights,
                    false,
                )
                .expect("both physical flyovers remain eligible");
                assert!(
                    (fitted.t_s - case.t_s).abs() < 0.05,
                    "phase {phase}, weights {weights:?}: clock error {} s",
                    fitted.t_s - case.t_s
                );
                assert!(fitted.chis.iter().all(|fit| fit.chi < 0.1));
            }
        }
    }

    #[test]
    fn narrow_clock_seeds_retain_partially_covered_physical_flyovers() {
        let (lat, lon) = (40.876466, -73.524951);
        let dem = FlatElevation(0.0);
        let enu = Enu::new(lat, lon, 0.0);
        let o = observer(lat, lon, &dem);
        let prop = Prop::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(prop.c));
        let cross = (2000.0_f64.powi(2) - (150.0 - MIC_HEIGHT_M).powi(2)).sqrt();
        for start in [0.0, 1_788_895_000.0] {
            let mut tracks = Vec::new();
            let mut events = Vec::new();
            for (key, position, velocity, when, tone, n_eff) in [
                (
                    "A",
                    [0.0, cross, 150.0],
                    [88.0, 0.0, 0.0],
                    120.0,
                    112.7,
                    20.0,
                ),
                (
                    "B",
                    [cross, 0.0, 150.0],
                    [0.0, 95.0, 0.0],
                    360.0,
                    149.3,
                    10.0,
                ),
            ] {
                let full = straight_track(
                    &enu,
                    position,
                    velocity,
                    start + when,
                    start + when - 200.0,
                    start + when + 200.0,
                    5.0,
                );
                let mut event =
                    synth_event(key, &full, o.x, start, tone, prop.c, start + when, &prop);
                event.tr_t.clear();
                event.tr_f.clear();
                // Observe both complete physical ridges before cropping archive coverage.
                // The 19.2-second ridge exceeds eighty points and eight seconds on each side.
                for k in 0..=80 {
                    let tu = start + event.t_rec + (k as f64 - 40.0) * 0.24;
                    let (_, _, ratio) = full.solve_emission_p(tu, o.x, &prop, None).unwrap();
                    event.tr_t.push(tu - start);
                    event
                        .tr_f
                        .push(tone * ratio + 0.05 * (((k * 7919) % 13) as f64 / 6.0 - 1.0));
                }
                (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
                event.sigma_hz = 0.002 * event.f0;
                event.n_eff = n_eff;
                let cutoff = start + event.t_rec + if key == "A" { 2.01 } else { -2.01 };
                let (edge, _, _) = full.solve_emission_p(cutoff, o.x, &prop, None).unwrap();
                let (from, to) = if key == "A" {
                    (edge - 200.0, edge)
                } else {
                    (edge, edge + 200.0)
                };
                let mut track =
                    straight_track(&enu, position, velocity, start + when, from, to, 5.0);
                track.key = key.into();
                let cpa = track.cpa_nearest_time(o.x, start + when, 150.0).unwrap();
                assert!(gates_ok(&event, &cpa, &prop, 0.0));
                tracks.push(track);
                events.push(event);
            }
            let p = SearchParams::new(
                start - 1.4,
                start + 1.1,
                600.0,
                BBox::new(lat - 0.01, lon - 0.01, lat + 0.01, lon + 0.01),
            );
            let (lo, hi) = (p.start_lo - 1.0, p.start_hi + 1.0);
            let grids: Vec<_> = tracks
                .iter()
                .zip(&events)
                .map(|(track, event)| {
                    RatioGrid::build(
                        track,
                        o.x,
                        &prop,
                        lo + event.tr_t[0] - 1.0,
                        hi + event.tr_t.last().unwrap() + 1.0,
                        0.2,
                        p.max_gap_s,
                    )
                })
                .collect();
            let mut scratch = TraceScratch::default();
            // The valid coverage overlap lies between the regular -0.15/+0.10 s
            // samples. Its lower weighted plateau sacrifices the second aircraft.
            let original = profile_valid_clock(lo, hi, |clock| {
                let fits: Vec<_> = events
                    .iter()
                    .zip(&grids)
                    .map(|(event, grid)| {
                        trace_chi(
                            &event.tr_t,
                            &event.tr_f,
                            &|tu| grid.at(tu),
                            clock,
                            event,
                            1.0,
                            event.sigma_hz,
                            p.cap_sigma,
                            true,
                            &mut scratch,
                        )
                    })
                    .collect();
                let total = fits
                    .iter()
                    .zip(&events)
                    .map(|(fit, event)| event.n_eff * fit.chi)
                    .sum();
                (total, fine_trace_fits(&fits, p.kappa))
            });
            assert!(original.is_none(), "start={start}: {original:?}");
            let fitted = eval_point(
                &o,
                &[(0, 0, start + 120.0), (1, 1, start + 360.0)],
                &events,
                &tracks,
                &p,
                &atmo,
                true,
                true,
                false,
            )
            .expect("physical CPA clocks must recover the accepted coverage overlap");
            assert!(
                (fitted.t_s - start).abs() < 0.05,
                "start={start}: {}",
                fitted.t_s
            );
            assert!(
                fitted
                    .chis
                    .iter()
                    .all(|fit| fit.chi < 10.0 && fit.cov == 49.0 / 81.0)
            );
        }
    }

    #[test]
    fn broad_clock_profiles_retain_compact_physical_passes() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for start in [0.0, 1_788_895_000.0] {
            let mut case = compact_fine_grid_case(start, false);
            let assignments = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            let o = observer(case.obs.0, case.obs.1, &dem);
            for tolerance in [120.0, 600.0, 1200.0] {
                for event in &mut case.events {
                    event.t_tol = tolerance;
                }
                for phase in [0.17, 0.73, 1.27, 2.11] {
                    case.p.start_lo = start - tolerance + phase;
                    case.p.start_hi = start + tolerance - 3.27;
                    let fitted = eval_point_weighted(
                        &o,
                        &assignments,
                        &case.events,
                        &case.tracks,
                        &case.p,
                        &atmo,
                        true,
                        PointGates::All,
                        false,
                        None,
                        false,
                    )
                    .unwrap_or_else(|| {
                        panic!(
                            "lost compact pair: start={start}, tolerance={tolerance}, phase={phase}"
                        )
                    });
                    assert!(
                        (fitted.t_s - start).abs() < 0.05,
                        "start={start}, tolerance={tolerance}, phase={phase}: {}",
                        fitted.t_s - start
                    );
                    assert!(
                        fitted
                            .chis
                            .iter()
                            .all(|fit| fit.chi < 0.1 && fit.cov == 1.0)
                    );
                }
            }
        }
    }

    #[test]
    fn broad_clock_profiles_recover_between_uncertain_cpa_seeds() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for start in [0.0, 1_788_895_000.0] {
            let mut case = compact_fine_grid_case(start, false);
            let assignments = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            let o = observer(case.obs.0, case.obs.1, &dem);
            for (event, offset) in case.events.iter_mut().zip([-3.0, 6.0]) {
                // A fitted centre is uncertain metadata, not an exact observation.
                // Preserve both physical ridges while moving the two admitted centres
                // to opposite sides of their actual shared recording clock.
                event.t_rec += offset;
                event.t_tol = 1200.0;
            }
            case.p.start_lo = start - 1200.0 + 0.17;
            case.p.start_hi = start + 1200.0 - 3.27;
            let fitted = eval_point_weighted(
                &o,
                &assignments,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                PointGates::All,
                false,
                None,
                false,
            )
            .expect("a shared clock between uncertain CPA seeds must retain the physical pair");
            assert!(
                (fitted.t_s - start).abs() < 0.05,
                "start={start}: clock error {} s",
                fitted.t_s - start
            );
            assert!(
                fitted
                    .chis
                    .iter()
                    .all(|fit| fit.chi < 0.1 && fit.cov == 1.0)
            );
        }
    }

    #[test]
    fn broad_ungated_clocks_retain_compact_physical_passes_with_fixed_weights() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (start, reflected) in [(0.0, false), (1_788_895_000.0, true)] {
            let mut case = compact_fine_grid_case(start, reflected);
            let assignments = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            let o = observer(case.obs.0, case.obs.1, &dem);
            for tolerance in [120.0, 600.0, 1200.0] {
                for event in &mut case.events {
                    event.t_tol = tolerance;
                }
                for phase in [0.17, 0.73, 1.27, 2.11] {
                    case.p.start_lo = start - tolerance + phase;
                    case.p.start_hi = start + tolerance - 3.27;
                    for weights in [None, Some([1.0, 0.3])] {
                        let fitted = eval_point_weighted(
                            &o,
                            &assignments,
                            &case.events,
                            &case.tracks,
                            &case.p,
                            &atmo,
                            true,
                            PointGates::Off,
                            false,
                            weights.as_ref().map(|w| w.as_slice()),
                            false,
                        )
                        .expect("the unconstrained clock must retain physical support");
                        assert!(
                            (fitted.t_s - start).abs() < 0.05,
                            "start={start}, reflected={reflected}, tolerance={tolerance}, phase={phase}, weights={weights:?}: {}",
                            fitted.t_s - start
                        );
                        assert!(
                            fitted
                                .chis
                                .iter()
                                .all(|fit| fit.chi < 0.1 && fit.cov == 1.0)
                        );
                        let weighted_total: f64 = fitted
                            .chis
                            .iter()
                            .zip(&case.events)
                            .enumerate()
                            .map(|(i, (fit, event))| {
                                event.n_eff * fit.chi * weights.map_or(1.0, |w| w[i])
                            })
                            .sum();
                        assert_eq!(fitted.total, weighted_total);
                    }
                }
            }
        }
    }

    #[test]
    fn weighted_clock_refinement_recovers_between_uncertain_cpa_seeds() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (start, reflected) in [(0.0, false), (1_788_895_000.0, true)] {
            let mut case = compact_fine_grid_case(start, reflected);
            let assignments = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            let o = observer(case.obs.0, case.obs.1, &dem);
            for (event, offset) in case.events.iter_mut().zip([-3.0, 6.0]) {
                // The fine stage can already recover these unchanged physical ridges.
                // Refinement must also profile their shared clock when neither
                // uncertain fitted centre itself improves the coarse clock scan.
                event.t_rec += offset;
                event.t_tol = 1200.0;
            }
            case.p.start_lo = start - 1200.0 + 0.17;
            case.p.start_hi = start + 1200.0 - 3.27;
            for weights in [None, Some([1.0, 0.3])] {
                let fitted = eval_point_weighted(
                    &o,
                    &assignments,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    true,
                    PointGates::Off,
                    false,
                    weights.as_ref().map(|w| w.as_slice()),
                    false,
                )
                .expect("the ungated objective retains the physical pair's shared clock");
                assert!(
                    (fitted.t_s - start).abs() < 0.05,
                    "start={start}, reflected={reflected}, weights={weights:?}: clock error {} s",
                    fitted.t_s - start
                );
                assert!(
                    fitted
                        .chis
                        .iter()
                        .all(|fit| fit.chi < 0.1 && fit.cov == 1.0)
                );
                let expected_total: f64 = fitted
                    .chis
                    .iter()
                    .zip(&case.events)
                    .enumerate()
                    .map(|(i, (fit, event))| event.n_eff * fit.chi * weights.map_or(1.0, |w| w[i]))
                    .sum();
                assert_eq!(fitted.total, expected_total);
            }
        }
    }

    #[test]
    fn weighted_refinement_keeps_clocks_recovered_beside_unsupported_cpa_centres() {
        let dem = FlatElevation(0.0);
        let prop = Prop::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(prop.c));
        for (start, reflected) in [(0.0, false), (1_788_895_000.0, true)] {
            let mut case = compact_fine_grid_case(start, reflected);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let assignments = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            for (k, (track, event)) in case.tracks.iter_mut().zip(&mut case.events).enumerate() {
                let when = start + [120.0, 360.0][k];
                // Keep the entire observed ridge. Only the archive is shortened:
                // these 30 source-seconds still cover every received observation.
                let first = track.t.partition_point(|&t| t < when - 15.0);
                let end = track.t.partition_point(|&t| t <= when + 15.0);
                track.t = track.t[first..end].to_vec();
                track.pos = track.pos[first..end].to_vec();
                track.vel = track.vel[first..end].to_vec();
                event.t_rec += [-40.0, 40.0][k];
                event.t_tol = 14_000.0;
            }
            case.p.start_lo = start - 11_969.0;
            case.p.start_hi = start + 12_029.0;
            let supported = |clock: f64| {
                case.tracks.iter().zip(&case.events).all(|(track, event)| {
                    event
                        .tr_t
                        .iter()
                        .filter(|&&t| {
                            track
                                .solve_emission_p(clock + t, o.x, &prop, None)
                                .is_some()
                        })
                        .take(5)
                        .count()
                        == 5
                })
            };
            assert!(supported(start));
            let seeds: Vec<_> = assignments
                .iter()
                .map(|&(ei, ti, guess)| {
                    let cpa = case.tracks[ti as usize]
                        .cpa_nearest_time(o.x, guess, 150.0)
                        .unwrap();
                    assert!(gates_ok(&case.events[ei], &cpa, &prop, 0.0));
                    cpa.t_r_fit_p(&prop) - case.events[ei].t_rec
                })
                .collect();
            assert!(seeds.iter().all(|&seed| !supported(seed)));
            // The capped global scan lands at clocks ...,-30,+30,... . None
            // has the five covered samples that either trace objective requires.
            let (lo, hi) = (case.p.start_lo - 1.0, case.p.start_hi + 1.0);
            assert!(seeds.iter().zip(&case.events).all(|(&seed, event)| {
                seed - event.t_tol - 1.0 <= lo && seed + event.t_tol + 1.0 >= hi
            }));
            assert!((0..=400).all(|k| !supported(lo + (hi - lo) * k as f64 / 400.0)));
            for (gates, weights) in [
                (PointGates::All, None),
                (PointGates::Off, None),
                (PointGates::Off, Some([1.0, 0.3])),
            ] {
                let fitted = eval_point_weighted(
                    &o,
                    &assignments,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    true,
                    gates,
                    false,
                    weights.as_ref().map(|w| w.as_slice()),
                    false,
                )
                .expect("the fine-stage clock must survive weighted refinement");
                assert!((fitted.t_s - start).abs() < 0.05);
                assert!(
                    fitted
                        .chis
                        .iter()
                        .all(|fit| fit.chi < 0.1 && fit.cov == 1.0)
                );
                let expected: f64 = fitted
                    .chis
                    .iter()
                    .zip(&case.events)
                    .enumerate()
                    .map(|(i, (fit, event))| event.n_eff * fit.chi * weights.map_or(1.0, |w| w[i]))
                    .sum();
                assert_eq!(fitted.total, expected);
            }
        }
    }

    #[test]
    fn broad_clock_refinement_keeps_location_clock_and_weighted_contour_consistent() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (start, reflected, offsets) in [
            (0.0, false, [0.0, 0.0]),
            (1_788_895_000.0, true, [0.0, 0.0]),
            (0.0, false, [-3.0, 6.0]),
            (1_788_895_000.0, true, [-3.0, 6.0]),
        ] {
            let mut case = compact_fine_grid_case(start, reflected);
            for (event, offset) in case.events.iter_mut().zip(offsets) {
                event.t_rec += offset;
                event.t_tol = 1200.0;
            }
            case.p.start_lo = start - 1200.0 + 0.17;
            case.p.start_hi = start + 1200.0 - 3.27;
            case.p.refine_half_m = 25.0;
            case.p.refine_step_m = 25.0;
            let assignments = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            let frame = Enu::new(case.obs.0, case.obs.1, 0.0);
            let (lat, lon, _) = frame.to_geodetic([3.0, -4.0, 0.0]);
            let mut weights = Some(vec![1.0, 0.3]);
            let refined = refine_on(
                lat,
                lon,
                &assignments,
                &case.events,
                &case.tracks,
                &case.p,
                &dem,
                &atmo,
                &mut weights,
            )
            .expect("the recovered compact pair must remain usable in spatial refinement");
            let error = haversine_m(case.obs.0, case.obs.1, refined.lat, refined.lon);
            assert!(
                error < 2.0,
                "start={start}, reflected={reflected}: {error} m"
            );
            assert!((refined.t_start_utc - start).abs() < 0.05);
            assert_eq!(weights, Some(vec![1.0, 0.3]));
            assert!(refined.radius_m.is_finite() && refined.radius_m >= 75.0);
            let evaluate = |la, lo| {
                eval_point_weighted(
                    &observer(la, lo, &dem),
                    &assignments,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    case.p.region.contains(la, lo),
                    PointGates::Off,
                    false,
                    weights.as_deref(),
                    false,
                )
            };
            let center = evaluate(refined.lat, refined.lon).unwrap();
            assert_eq!(center.t_s, refined.t_start_utc);
            assert!(
                center
                    .chis
                    .iter()
                    .all(|fit| fit.chi < 0.1 && fit.cov == 1.0)
            );
            let grid = local_grid(lat, lon, case.p.refine_half_m, case.p.refine_step_m);
            let delta: Vec<_> = refined.dchi2.iter().flatten().copied().collect();
            assert_eq!(delta.len(), grid.len());
            for (&dc, &(la, lo, _, _)) in delta.iter().zip(&grid) {
                if let Some(point) = evaluate(la, lo) {
                    assert!(dc.is_finite() && dc >= -1e-8);
                    assert!((point.total - center.total - dc).abs() < 1e-8);
                } else {
                    assert!(dc.is_nan());
                }
            }
        }
    }

    #[test]
    fn ungated_refinement_keeps_the_clock_prior_for_parallel_flyovers() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let truth = observer(case.obs.0, case.obs.1, &dem);
        let mut parallel = straight_track(
            &enu,
            [0.0, -3000.0, 900.0],
            [137.0, 0.0, 0.0],
            case.t_s + 1900.0,
            case.t_s + 1300.0,
            case.t_s + 2500.0,
            5.0,
        );
        parallel.key = "B".into();
        case.events[1] = synth_event(
            "e2",
            &parallel,
            truth.x,
            case.t_s,
            129.5,
            343.0,
            case.t_s + 1900.0,
            &Prop::still(343.0),
        );
        case.tracks[1] = parallel;
        for event in &mut case.events {
            event.t_tol = 1.0;
        }
        let assign = [(0, 0, case.t_s + 1000.0), (1, 1, case.t_s + 1900.0)];
        for east in [-1370.0, 1370.0] {
            // Parallel 137 m/s passes trade this displacement for ten seconds of
            // clock. A known recording start must remove that along-track alias.
            let (lat, lon, _) = enu.to_geodetic([east, 0.0, 0.0]);
            let o = observer(lat, lon, &dem);
            let relaxed = eval_point(
                &o,
                &assign,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                false,
                false,
            )
            .unwrap();
            assert!((relaxed.t_s - case.t_s).abs() > 6.0);
            let implied: Vec<_> = relaxed
                .cpas
                .iter()
                .zip(&relaxed.props)
                .zip(&case.events)
                .map(|((cpa, prop), event)| cpa.t_r_fit_p(prop) - event.t_rec)
                .collect();
            let mean = implied.iter().sum::<f64>() / implied.len() as f64;
            for half in [0.0, 0.5] {
                let mut bounded = case.p.clone();
                bounded.start_lo = case.t_s - half;
                bounded.start_hi = case.t_s + half;
                let (lo, hi) = (bounded.start_lo - 1.0, bounded.start_hi + 1.0);
                assert!(
                    mean + 5.0 < lo || mean - 5.0 > hi,
                    "the former ungated fallback must lie wholly outside the prior"
                );
                for quick in [false, true] {
                    assert!(
                        eval_point(
                            &o,
                            &assign,
                            &case.events,
                            &case.tracks,
                            &bounded,
                            &atmo,
                            true,
                            true,
                            quick,
                        )
                        .is_none(),
                        "ordinary clock gates must stay enforced"
                    );
                    let fit = eval_point(
                        &o,
                        &assign,
                        &case.events,
                        &case.tracks,
                        &bounded,
                        &atmo,
                        true,
                        false,
                        quick,
                    )
                    .expect("ungated contour evaluation must retain finite support");
                    assert!(
                        (lo..=hi).contains(&fit.t_s),
                        "offset {east}, prior half {half}, quick {quick}: {} s",
                        fit.t_s - case.t_s
                    );
                    assert!(fit.total.is_finite());
                    assert!(fit.chis.iter().all(|f| f.chi.is_finite() && f.cov >= 0.6));
                    let at_truth = eval_point(
                        &truth,
                        &assign,
                        &case.events,
                        &case.tracks,
                        &bounded,
                        &atmo,
                        true,
                        false,
                        quick,
                    )
                    .unwrap();
                    assert!(
                        at_truth.total < fit.total,
                        "the permitted clock must distinguish the observer from its along-track alias"
                    );
                }
            }
        }
    }

    #[test]
    fn ungated_refinement_preserves_an_overlapping_clock_profile() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let o = observer(case.obs.0, case.obs.1, &dem);
        let assign = [(0, 0, case.t_s + 1000.0), (1, 1, case.t_s + 1900.0)];
        for half in [0.0, 0.5, 30.0, f64::INFINITY] {
            case.p.start_lo = case.t_s - half;
            case.p.start_hi = case.t_s + half;
            let gated = eval_point(
                &o,
                &assign,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                true,
                false,
            )
            .unwrap();
            let ungated = eval_point(
                &o,
                &assign,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                false,
                false,
            )
            .unwrap();
            assert_eq!(ungated.t_s, gated.t_s);
            assert_eq!(ungated.total, gated.total);
            for (a, b) in ungated.chis.iter().zip(&gated.chis) {
                assert_eq!(
                    (a.chi, a.f0, a.rms, a.cov, a.brk),
                    (b.chi, b.f0, b.rms, b.cov, b.brk)
                );
            }
        }
    }

    #[test]
    fn ungated_refinement_rejects_invalid_recording_clock_priors() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let o = observer(case.obs.0, case.obs.1, &dem);
        let assign = [(0, 0, case.t_s + 1000.0), (1, 1, case.t_s + 1900.0)];
        for (lo, hi) in [
            (f64::NAN, case.t_s),
            (case.t_s, f64::NAN),
            (case.t_s + 0.25, case.t_s),
            (f64::INFINITY, f64::INFINITY),
            (f64::NEG_INFINITY, f64::NEG_INFINITY),
        ] {
            case.p.start_lo = lo;
            case.p.start_hi = hi;
            for gates in [false, true] {
                assert!(
                    eval_point(
                        &o,
                        &assign,
                        &case.events,
                        &case.tracks,
                        &case.p,
                        &atmo,
                        true,
                        gates,
                        false,
                    )
                    .is_none(),
                    "invalid recording-start prior {lo}..{hi}"
                );
            }
        }
    }

    // Starts from a cell whose clock is seconds off. The searches here cannot tell the clock
    // fitted at the refined point from the grid centre's: they all pass if `refine_on` reports it.
    #[test]
    fn refinement_fits_the_clock_at_the_point_it_reports() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        case.p.refine_half_m = 800.0;
        case.p.refine_step_m = 50.0;
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let assign = [(0, 0, case.t_s + 1000.0), (1, 1, case.t_s + 1900.0)];
        let (_, mlon) = fdop_types::geo::m_per_deg(case.obs.0);
        // A winning cell 600 m along flight A's eastbound path, where the clock reads differently.
        let lon = case.obs.1 + 600.0 / mlon;
        let cell = observer(case.obs.0, lon, &dem);
        let cell_clock = eval_point(
            &cell,
            &assign,
            &case.events,
            &case.tracks,
            &case.p,
            &atmo,
            true,
            false,
            false,
        )
        .unwrap()
        .t_s;
        assert!(
            (cell_clock - case.t_s).abs() > 1.0,
            "test must start from a cell whose clock is off: {:+.2} s",
            cell_clock - case.t_s
        );
        let r = refine_on(
            case.obs.0,
            lon,
            &assign,
            &case.events,
            &case.tracks,
            &case.p,
            &dem,
            &atmo,
            &mut None,
        )
        .unwrap();
        assert!(
            haversine_m(r.lat, r.lon, case.obs.0, case.obs.1) < 60.0,
            "refinement must recover the synthetic observer: {r:?}"
        );
        assert!(
            (r.t_start_utc - case.t_s).abs() < 0.5,
            "the start must be the one fitted at the refined point: {:+.2} s, cell {:+.2} s",
            r.t_start_utc - case.t_s,
            cell_clock - case.t_s
        );
    }

    #[test]
    fn refined_reporting_recomputes_physics_evidence_and_veto_at_one_fixed_clock() {
        struct Slope(f64, f64);
        impl Elevation for Slope {
            fn elev_m(&self, lat: f64, lon: f64) -> f64 {
                let (mlat, mlon) = fdop_types::geo::m_per_deg(self.0);
                137.0 + 0.03 * (lon - self.1) * mlon + 0.02 * (lat - self.0) * mlat
            }
            fn describe(&self) -> String {
                "synthetic slope".into()
            }
        }
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        let t_origin = case.t_s;
        case.t_s += 0.137;
        let dem = Slope(case.obs.0, case.obs.1);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let frame = Enu::new(case.obs.0, case.obs.1, 0.0);
        let truth = observer(case.obs.0, case.obs.1, &dem);
        for (k, (f0, offset)) in [(112.7, 1000.0), (129.5, 1900.0)].into_iter().enumerate() {
            case.events[k] = synth_event(
                &format!("e{}", k + 1),
                &case.tracks[k],
                truth.x,
                case.t_s,
                f0,
                343.0,
                t_origin + offset,
                &Prop::still(343.0),
            );
        }
        // This pass is just outside the unheard-pass threshold at the old point, but
        // inside it at the refined point. A stale veto would incorrectly remain clear.
        let mut close = straight_track(
            &frame,
            [0.0, 1200.0, 600.0],
            [90.0, 0.0, 0.0],
            t_origin + 2400.0,
            t_origin + 2000.0,
            t_origin + 2800.0,
            5.0,
        );
        close.key = "C".into();
        case.tracks.push(close);
        let tix = TimeIndex::new(&case.tracks);
        let inputs = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: vec![],
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let (lat, lon, _) = frame.to_geodetic([70.0, -100.0, 0.0]);
        let mut top = explain_at(
            &inputs,
            &case.p,
            lat,
            lon,
            case.t_s,
            10.0,
            &[("e1".into(), "A".into()), ("e2".into(), "B".into())],
        )
        .unwrap();
        let nulls: Vec<EventNull> = case
            .events
            .iter()
            .map(|e| EventNull {
                event: e.id.clone(),
                gate_nats: 6.0,
                ..EventNull::default()
            })
            .collect();
        top.unheard_close_passes = unheard_passes(
            &top,
            &observer(lat, lon, &dem),
            &case.tracks,
            &tix,
            &[],
            &case.p,
            &atmo,
        );
        top.score = evidence(&mut top.events, &nulls, top.unheard_close_passes.len());
        assert!(top.unheard_close_passes.is_empty());
        assert!((top.t_start_utc - case.t_s).abs() > 0.2);
        assert!((top.elev_m - truth.z).abs() > 0.05);
        let refined = refinement_at(case.obs.0, case.obs.1, case.t_s);
        let fresh =
            refresh_refined_candidate(&top, &refined, &inputs, &case.events, &case.p, &nulls, &tix)
                .unwrap();
        assert_eq!((fresh.lat, fresh.lon), case.obs);
        assert_eq!(fresh.t_start_utc, case.t_s);
        assert_eq!(fresh.elev_m, truth.z);
        assert_eq!(fresh.n_explained, 2);
        assert!(
            fresh
                .events
                .iter()
                .all(|m| m.core && m.dt_free.unwrap().abs() < 0.25)
        );
        assert_eq!(fresh.unheard_close_passes.len(), 1);
        assert!(fresh.unheard_close_passes[0].starts_with("C "));
        assert_eq!(fresh.score, 12.0 - UNHEARD_NATS);
        assert!(
            fresh.score < top.score,
            "the refreshed veto must change evidence"
        );

        // Evaluate the regenerated matches using direct emission-time solves, independent
        // of the refresh path's RatioGrid interpolation and the old point's fitted clock.
        let mut scratch = TraceScratch::default();
        for (&(ei, ti), matched) in fresh.trk.iter().zip(&fresh.events) {
            let ev = &case.events[ei];
            let tr = &case.tracks[ti as usize];
            let te = t_origin + if ei == 0 { 1000.0 } else { 1900.0 };
            let cpa = tr.cpa_near(truth.x, te, 150.0).unwrap();
            let prop = prop_for(&atmo, &truth, tr, cpa.t_e);
            let expected = trace_chi(
                &ev.tr_t,
                &ev.tr_f,
                &|tu| tr.solve_emission_p(tu, truth.x, &prop, None).unwrap().2,
                case.t_s,
                ev,
                prop.source_tone_scale(cpa.vel),
                ev.sigma_hz,
                case.p.cap_sigma,
                true,
                &mut scratch,
            );
            assert!((matched.chi - expected.chi).abs() < 0.002);
            assert!((matched.rms_hz - expected.rms).abs() < 0.0001);
            assert!((matched.f0 - expected.f0).abs() < 0.001);
            assert!((matched.d - cpa.d).abs() < 0.01);
            assert!((matched.t_cpa_heard_utc - cpa.t_r_p(&prop)).abs() < 0.002);
        }
        // The same physically supported clock must be refused if it lies outside the
        // requested interval, while retaining the evaluator's existing one-second slack.
        for (lo, hi, allowed) in [
            (case.t_s + 1.25, case.t_s + 10.0, false),
            (case.t_s - 10.0, case.t_s - 1.25, false),
            (case.t_s + 1.0, case.t_s + 10.0, true),
            (case.t_s - 10.0, case.t_s - 1.0, true),
        ] {
            let mut bounded = case.p.clone();
            bounded.start_lo = lo;
            bounded.start_hi = hi;
            assert_eq!(
                refresh_refined_candidate(
                    &top,
                    &refined,
                    &inputs,
                    &case.events,
                    &bounded,
                    &nulls,
                    &tix,
                )
                .is_some(),
                allowed,
                "permitted clock interval {lo}..{hi}"
            );
        }
        let mut unsupported = case.events.clone();
        for f in &mut unsupported[1].tr_f {
            *f += 30.0;
        }
        assert!(refresh_refined_candidate(
            &top, &refined, &inputs, &unsupported, &case.p, &nulls, &tix,
        ).is_none(), "losing a locating trace must discard the refined report");
        // A locating match may sit just past a gate bound that the refined search never applied,
        // but not far past it. Still air, so the gates are not rescaled and the bound is exact.
        let d = fresh.events.iter().find(|m| m.event == "e2").unwrap().d;
        for (overrun, allowed) in [(1.04, true), (1.06, false)] {
            let mut tight = case.events.clone();
            tight[1].d_gate[1] = d / overrun;
            assert_eq!(
                refresh_refined_candidate(&top, &refined, &inputs, &tight, &case.p, &nulls, &tix)
                    .is_some(),
                allowed,
                "locating match {overrun} times its upper distance bound"
            );
        }
    }

    /// Metamorphic: tightening a gate so the true point sits 1 % past it, while a grid cell still
    /// passes, must not change the answer. The search reaches the same observer either way.
    #[test]
    fn refinement_survives_a_gate_bound_just_inside_its_minimum() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let open = run_case(&two_flyover_case(med), med);
        let open_refined = open.refine.as_ref().expect("the open case refines");
        let d = open.candidates[0]
            .events
            .iter()
            .find(|m| m.event == "e2")
            .unwrap()
            .d;
        let mut case = two_flyover_case(med);
        case.events[1].d_gate[1] = d / 1.01;
        let res = run_case(&case, med);
        let r = res
            .refine
            .as_ref()
            .unwrap_or_else(|| panic!("refinement was discarded: {:?}", res.warnings));
        assert_eq!(
            (res.candidates[0].lat, res.candidates[0].lon),
            (r.lat, r.lon)
        );
        assert!(
            haversine_m(r.lat, r.lon, open_refined.lat, open_refined.lon) < 10.0,
            "same observer expected: {:.6},{:.6} vs {:.6},{:.6}",
            r.lat,
            r.lon,
            open_refined.lat,
            open_refined.lon
        );
        let m = res.candidates[0]
            .events
            .iter()
            .find(|m| m.event == "e2")
            .unwrap();
        assert!(m.core && m.d > case.events[1].d_gate[1], "{m:?}");
    }

    #[test]
    fn single_event_impostor_cannot_block_clock_consistent_pair() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let prop = Prop::from_medium(&med, &enu);
        let true_clock = case.t_s + 8.0;
        // This weak event has an uncertain CPA time but its full trace prefers a clock 8 s
        // later than A. It can pass pair gates with A, then fails the independent clock check.
        let b = &mut case.events[1];
        b.t_tol = 12.0;
        b.sigma_hz = 3.0;
        for t in b.tr_t.iter_mut().chain(&mut b.q_t) {
            *t -= 8.0;
        }
        let mut c = straight_track(
            &enu,
            [-3000.0, 0.0, 1200.0],
            [0.0, -112.0, 0.0],
            case.t_s + 2400.0,
            case.t_s + 1800.0,
            case.t_s + 3000.0,
            5.0,
        );
        c.key = "C".into();
        case.events.push(synth_event(
            "e3",
            &c,
            enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]),
            true_clock,
            120.0,
            343.0,
            case.t_s + 2400.0,
            &prop,
        ));
        case.tracks.push(c);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let inp = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: vec![],
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let explain = |pairs: &[(&str, &str)], clock| {
            explain_at(
                &inp,
                &case.p,
                case.obs.0,
                case.obs.1,
                clock,
                20.0,
                &pairs
                    .iter()
                    .map(|(e, f)| (e.to_string(), f.to_string()))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        };
        let mut impostor = explain(&[("e1", "A"), ("e2", "B")], case.t_s);
        let mut valid = explain(&[("e2", "B"), ("e3", "C")], true_clock);
        assert!(impostor.events.iter().all(|m| m.chi <= case.p.kappa));
        // Controlled evidence values make the single excellent coincidence outrank the two
        // weaker real matches unless invalid candidates are removed after the clock check.
        let nulls: Vec<EventNull> = [("e1", 10.0), ("e2", 2.0), ("e3", 2.0)]
            .into_iter()
            .map(|(event, gate_nats)| EventNull {
                event: event.into(),
                gate_nats,
                ..Default::default()
            })
            .collect();
        impostor.score = evidence(&mut impostor.events, &nulls, 0);
        valid.score = evidence(&mut valid.events, &nulls, 0);
        let check = |cand: &mut Candidate| {
            lock_prune(cand, &case.events, &case.tracks, &case.p, &atmo, &dem);
            cand.score = evidence(&mut cand.events, &nulls, 0);
        };
        let mut pruned = impostor.clone();
        check(&mut pruned);
        assert_eq!(pruned.events.len(), 1);
        assert_eq!(pruned.events[0].event, "e1");
        assert!(pruned.score > valid.score);
        let out = finalize_candidates(vec![impostor, valid], &check);
        assert_eq!(out.len(), 1);
        let top = &out[0];
        assert!(top.lock_checked);
        assert_eq!(top.n_explained, 2);
        assert_eq!(top.events[0].event, "e2");
        assert_eq!(top.events[1].event, "e3");
        assert!(top.events.iter().all(|m| m.core));
        assert!((top.t_start_utc - true_clock).abs() < 1.0);
    }

    /// A third measured curve has two plausible archived explanations. A smooth
    /// time-displaced flight fits slightly better at the shared clock, but only
    /// the alternative with a small speed/range discrepancy locks to that clock.
    /// Frequencies come from the analytic retarded-time model, not either fit.
    fn confirmer_clock_case(epoch: f64) -> (TwoCase, Candidate) {
        let mut case = compact_fine_grid_case(epoch, false);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let (c, when, tone, distance) = (343.0, 700.0, 120.0, 5000.0);
        let mut event = plain_event(tone, false);
        event.id = "C".into();
        event.t_rec = when + distance / c;
        event.t_tol = 12.0;
        event.v_gate = [72.0, 88.0];
        event.d_gate = [4000.0, 6250.0];
        event.f0_tol = 4.0;
        // Measurement uncertainty is an input, within the existing measurement
        // RMS allowance. Neither the trace nor the clock acceptance line changes.
        event.sigma_hz = 0.6;
        event.tr_t = (0..=240)
            .map(|i| event.t_rec - 60.0 + i as f64 * 0.5)
            .collect();
        event.tr_f = event
            .tr_t
            .iter()
            .map(|&t| cv_curve(t, tone, 80.0, distance, when, c))
            .collect();
        (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
        for (key, speed, range, heard_shift) in [
            ("mislocked-C", 80.0, 5000.0_f64, 7.0),
            ("locked-C", 84.0, 5200.0_f64, -2.0),
        ] {
            let emission = epoch + when + heard_shift + (distance - range) / c;
            let mut track = straight_track(
                &enu,
                [
                    0.0,
                    (range * range - 1_000_000.0).sqrt(),
                    1000.0 + MIC_HEIGHT_M,
                ],
                [speed, 0.0, 0.0],
                emission,
                emission - 300.0,
                emission + 300.0,
                5.0,
            );
            track.key = key.into();
            case.tracks.push(track);
        }
        case.events.push(event);
        case.p.duration = 1200.0;
        let inp = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: vec![],
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let mut candidate = explain_at(
            &inp,
            &case.p,
            case.obs.0,
            case.obs.1,
            epoch,
            0.0,
            &[("A".into(), "A".into()), ("B".into(), "B".into())],
        )
        .unwrap();
        for matched in &mut candidate.events {
            matched.role = "pair".into();
        }
        let o = observer(case.obs.0, case.obs.1, &dem);
        let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
        let exclude: Vec<_> = candidate
            .trk
            .iter()
            .zip(&candidate.events)
            .map(|(&(_, ti), matched)| (ti, matched.cpa_emission_utc()))
            .collect();
        let (_, selected, ti) = best_confirmer(
            &o,
            candidate.t_start_utc,
            &case.events[2],
            &case.tracks,
            &tix,
            &case.p,
            &atmo,
            &exclude,
        )
        .unwrap();
        assert_eq!(selected.flight, "mislocked-C");
        candidate.events.push(selected);
        candidate.trk.push((2, ti));
        candidate.n_explained = candidate.events.len();
        (case, candidate)
    }

    #[test]
    fn pruned_confirmer_recovers_a_clock_consistent_physical_alternative() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for epoch in [0.0, 1_788_895_000.0] {
            let (case, candidate) = confirmer_clock_case(epoch);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let event = &case.events[2];
            let selected = &candidate.events[2];
            let selected_clock = free_clock(
                &o,
                candidate.t_start_utc,
                event,
                &case.tracks[2],
                selected.cpa_emission_utc(),
                &case.p,
                &atmo,
            )
            .unwrap();
            assert!(selected_clock > lock_tol(event));
            assert!((selected_clock - 7.0).abs() <= 0.25);
            // Independently query the compatible flight with the original scorer,
            // without the retry's clock gate or either other catalogue flight.
            let alternatives = &case.tracks[3..];
            let alternative_index = TimeIndex::with_atmosphere(alternatives, &atmo);
            let (_, alternative, _) = best_confirmer(
                &o,
                candidate.t_start_utc,
                event,
                alternatives,
                &alternative_index,
                &case.p,
                &atmo,
                &[],
            )
            .unwrap();
            let alternative_clock = free_clock(
                &o,
                candidate.t_start_utc,
                event,
                &alternatives[0],
                alternative.cpa_emission_utc(),
                &case.p,
                &atmo,
            )
            .unwrap();
            assert!(selected.chi < alternative.chi && alternative.chi < 2.0);
            assert!(alternative_clock.abs() <= 0.5);

            let mut pruned = candidate.clone();
            lock_prune(
                &mut pruned,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                &dem,
            );
            assert_eq!(
                pruned.events.len(),
                2,
                "the original single-choice path loses C"
            );
            let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
            let mut recovered = candidate;
            lock_prune_with_confirmer_recovery(
                &mut recovered,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                &dem,
                &tix,
            );
            assert_eq!(recovered.n_explained, 3);
            assert_eq!(recovered.trk, [(0, 0), (1, 1), (2, 3)]);
            assert_eq!(
                recovered.t_start_utc.to_bits(),
                pruned.t_start_utc.to_bits()
            );
            assert_eq!((recovered.lat, recovered.lon), (pruned.lat, pruned.lon));
            assert_eq!(
                serde_json::to_value(&recovered.events[..2]).unwrap(),
                serde_json::to_value(&pruned.events).unwrap(),
                "recovery cannot refit the retained locating matches",
            );
            let matched = &recovered.events[2];
            assert_eq!(matched.flight, "locked-C");
            assert_eq!(matched.role, "confirmer");
            assert!(matched.chi < 2.0 && matched.coverage >= MIN_TRACE_COVERAGE);
            assert!(matched.dt_free.is_some_and(|dt| dt.abs() <= 0.5));
            // A second finalization keeps the successful replacement unchanged.
            let snapshot = serde_json::to_value(&recovered).unwrap();
            lock_prune_with_confirmer_recovery(
                &mut recovered,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                &dem,
                &tix,
            );
            assert_eq!(serde_json::to_value(&recovered).unwrap(), snapshot);
            evidence(&mut recovered.events, &[], 0);
            assert!(
                recovered.events[2].core,
                "the existing thin-null core rule is satisfied"
            );
        }
    }

    #[test]
    fn confirmer_recovery_preserves_successes_and_does_not_expand_pair_search() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let (case, candidate) = confirmer_clock_case(1_788_895_000.0);
        let o = observer(case.obs.0, case.obs.1, &dem);
        let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
        let mut geometry = ConfirmationGeometry::new(&o, &case.tracks);
        let (_, locked, ti) = best_confirmer_with_clock_gate(
            &mut geometry,
            candidate.t_start_utc,
            &case.events[2],
            &tix,
            &case.p,
            &atmo,
            &[],
            true,
        )
        .unwrap();
        assert_eq!(ti, 3);
        for mode in [
            "already locked",
            "not confirmed",
            "pair role",
            "collapsed pair",
        ] {
            let mut input = candidate.clone();
            match mode {
                "already locked" => {
                    input.events[2] = locked.clone();
                    input.trk[2].1 = ti;
                }
                "not confirmed" => {
                    input.events.pop();
                    input.trk.pop();
                }
                "pair role" => input.events[2].role = "pair".into(),
                "collapsed pair" => {
                    input.events.remove(0);
                    input.trk.remove(0);
                }
                _ => unreachable!(),
            }
            input.n_explained = input.events.len();
            let mut expected = input.clone();
            lock_prune(
                &mut expected,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                &dem,
            );
            lock_prune_with_confirmer_recovery(
                &mut input,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                &dem,
                &tix,
            );
            assert_eq!(input.trk, expected.trk, "{mode}");
            assert_eq!(
                serde_json::to_value(&input).unwrap(),
                serde_json::to_value(&expected).unwrap(),
                "{mode}",
            );
        }
    }

    fn freed_confirmer_pass_case(epoch: f64, replacement: bool) -> (TwoCase, Candidate) {
        let (mut case, mut candidate) = confirmer_clock_case(epoch);
        if !replacement {
            case.tracks.truncate(3);
        }
        let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
        // C's lower-loss choice is seven seconds away from its independent clock.
        // D is a distinct measured tone from that actual flight at the shared clock.
        // Greedy confirmation cannot assign the same physical pass to both events.
        case.events.push(synth_event(
            "D",
            &case.tracks[2],
            o.x,
            epoch,
            137.0,
            343.0,
            epoch + 707.0,
            &Prop::still(343.0),
        ));
        assert_eq!(
            independent_events(case.events.clone(), case.p.cap_sigma).len(),
            4
        );
        candidate.confirmation_checked = true;
        (case, candidate)
    }

    #[test]
    fn clock_pruning_releases_a_pass_for_an_unmatched_independent_aircraft() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for epoch in [0.0, 1_788_895_000.0] {
            for replacement in [false, true] {
                let (case, candidate) = freed_confirmer_pass_case(epoch, replacement);
                let o = observer(case.obs.0, case.obs.1, &dem);
                let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
                let exclude: Vec<_> = candidate
                    .trk
                    .iter()
                    .zip(&candidate.events)
                    .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                    .collect();
                assert!(
                    best_confirmer(
                        &o,
                        candidate.t_start_utc,
                        &case.events[3],
                        &case.tracks,
                        &tix,
                        &case.p,
                        &atmo,
                        &exclude,
                    )
                    .is_none(),
                    "ordinary confirmation cannot use C's occupied pass"
                );
                // Admission off retains the former previous-confirmers-only recovery.
                let mut previous_only = candidate.clone();
                previous_only.confirmation_checked = false;
                lock_prune_with_confirmer_recovery(
                    &mut previous_only,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    &dem,
                    &tix,
                );
                assert_eq!(previous_only.n_explained, if replacement { 3 } else { 2 });
                assert!(previous_only.events.iter().all(|m| m.event != "D"));
                let mut recovered = candidate.clone();
                lock_prune_with_confirmer_recovery(
                    &mut recovered,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    &dem,
                    &tix,
                );
                assert_eq!(recovered.n_explained, previous_only.n_explained + 1);
                let kept = previous_only.events.len();
                assert_eq!(
                    serde_json::to_value(&recovered.events[..kept]).unwrap(),
                    serde_json::to_value(&previous_only.events).unwrap()
                );
                assert_eq!(recovered.trk[..kept], previous_only.trk);
                assert_eq!(
                    (recovered.lat, recovered.lon, recovered.t_start_utc),
                    (previous_only.lat, previous_only.lon, previous_only.t_start_utc)
                );
                let matched = recovered.events.last().unwrap();
                assert_eq!((&*matched.event, &*matched.flight), ("D", "mislocked-C"));
                assert!(matched.chi < 0.1 && matched.coverage >= 0.99);
                assert!(matched.dt_free.is_some_and(|dt| dt.abs() <= 0.25));
                let snapshot = serde_json::to_value(&recovered).unwrap();
                lock_prune_with_confirmer_recovery(
                    &mut recovered,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    &dem,
                    &tix,
                );
                assert_eq!(serde_json::to_value(&recovered).unwrap(), snapshot);
                let mut polished = candidate.clone();
                polished.fine_score = Some(polished.score);
                lock_prune_with_confirmer_recovery(
                    &mut polished,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    &dem,
                    &tix,
                );
                assert!(polished.fine_assignment_changed);
                assert_eq!(polished.n_explained, recovered.n_explained);
                // Exercise the real confirmation phase, including its initial greedy
                // match, independent-clock pruning, evidence rebuild and admission flag.
                let inputs = SearchInputs {
                    events: case.events.clone(),
                    tracks: &case.tracks,
                    heard_times: case.events.iter().map(|e| e.t_rec).collect(),
                    coarse_dem: &dem,
                    fine_dem: &dem,
                    atmo: &atmo,
                };
                let mut pair = candidate;
                pair.events.truncate(2);
                pair.trk.truncate(2);
                pair.confirmation_checked = false;
                confirm_candidates(
                    std::slice::from_mut(&mut pair),
                    &case.events,
                    &inputs,
                    &case.p,
                    &[],
                    &tix,
                    &|_| {},
                );
                assert!(pair.confirmation_checked && pair.lock_checked);
                assert_eq!(pair.n_explained, recovered.n_explained);
                assert!(pair.events.iter().any(|m| m.event == "D" && m.core));
            }
        }
    }

    #[test]
    fn freed_pass_recovery_keeps_admission_locating_and_independent_clock_limits() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for control in ["not admitted", "locating pass", "wrong clock", "no freed pass"] {
            let (mut case, mut candidate) = freed_confirmer_pass_case(0.0, false);
            match control {
                "not admitted" => candidate.confirmation_checked = false,
                "locating pass" => candidate.events[2].role = "pair".into(),
                "wrong clock" => {
                    let event = &mut case.events[3];
                    event.sigma_hz = 0.6;
                    event.t_tol = 12.0;
                    for t in event.tr_t.iter_mut().chain(&mut event.q_t) {
                        *t -= 8.0;
                    }
                }
                "no freed pass" => {
                    for t in &mut case.tracks[2].t {
                        *t -= 7.0;
                    }
                }
                _ => unreachable!(),
            }
            let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
            if control == "wrong clock" {
                let o = observer(case.obs.0, case.obs.1, &dem);
                let mut geometry = ConfirmationGeometry::new(&o, &case.tracks);
                assert!(
                    best_confirmer_with_clock_gate(
                        &mut geometry,
                        0.0,
                        &case.events[3],
                        &tix,
                        &case.p,
                        &atmo,
                        &[],
                        false,
                    )
                    .is_some()
                );
                assert!(
                    best_confirmer_with_clock_gate(
                        &mut geometry,
                        0.0,
                        &case.events[3],
                        &tix,
                        &case.p,
                        &atmo,
                        &[],
                        true,
                    )
                    .is_none()
                );
            }
            let mut expected = candidate.clone();
            lock_prune(&mut expected, &case.events, &case.tracks, &case.p, &atmo, &dem);
            lock_prune_with_confirmer_recovery(
                &mut candidate,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                &dem,
                &tix,
            );
            assert_eq!(
                serde_json::to_value(&candidate).unwrap(),
                serde_json::to_value(&expected).unwrap(),
                "{control}"
            );
        }
    }

    #[test]
    fn freed_pass_filter_does_not_admit_another_visit_by_the_same_aircraft() {
        let medium = fdop_types::atmo::Medium::still(343.0);
        let case = circuit_flyover_case(medium);
        let atmo = fdop_types::atmo::UniformAtmosphere(medium);
        let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
        let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
        let mut geometry = ConfirmationGeometry::new(&o, &case.tracks);
        let (_, first, ti) = best_confirmer_with_clock_gate(
            &mut geometry,
            case.t_s,
            &case.events[0],
            &tix,
            &case.p,
            &atmo,
            &[],
            true,
        )
        .unwrap();
        let (_, returning, return_ti) = best_confirmer_with_clock_gate(
            &mut geometry,
            case.t_s,
            &case.events[2],
            &tix,
            &case.p,
            &atmo,
            &[],
            true,
        )
        .unwrap();
        assert_eq!(ti, return_ti);
        assert!(returning.cpa_emission_utc() - first.cpa_emission_utc() > 700.0);
        for (event, expected) in [(&case.events[0], 1), (&case.events[2], 0)] {
            let mut accepted = 0;
            visit_confirmers_with_clock_gate(
                &mut geometry,
                case.t_s,
                event,
                &tix,
                &case.p,
                &atmo,
                &[],
                true,
                Some(&[(ti, first.cpa_emission_utc())]),
                |_| true,
                |_, _, _| accepted += 1,
            );
            assert_eq!(accepted, expected);
        }
    }

    #[test]
    fn confirmer_recovery_keeps_range_speed_coverage_and_clock_gates() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let (case, candidate) = confirmer_clock_case(0.0);
        for rejected_by in ["speed", "range", "coverage", "clock"] {
            let mut events = case.events.clone();
            let mut tracks = case.tracks.clone();
            match rejected_by {
                "speed" => events[2].v_gate[1] = 82.0,
                "range" => events[2].d_gate[1] = 5100.0,
                "coverage" => {
                    let centre = tracks[3]
                        .cpa_near(observer(case.obs.0, case.obs.1, &dem).x, 700.0, 30.0)
                        .unwrap()
                        .t_e;
                    let kept: Vec<_> = tracks[3]
                        .t
                        .iter()
                        .enumerate()
                        .filter(|&(_, &t)| (t - centre).abs() <= 15.0)
                        .map(|(i, _)| i)
                        .collect();
                    tracks[3].t = kept.iter().map(|&i| tracks[3].t[i]).collect();
                    tracks[3].pos = kept.iter().map(|&i| tracks[3].pos[i]).collect();
                    tracks[3].vel = kept.iter().map(|&i| tracks[3].vel[i]).collect();
                }
                "clock" => {
                    for t in &mut tracks[3].t {
                        *t += 8.0;
                    }
                }
                _ => unreachable!(),
            }
            let tix = TimeIndex::with_atmosphere(&tracks, &atmo);
            let mut expected = candidate.clone();
            lock_prune(&mut expected, &events, &tracks, &case.p, &atmo, &dem);
            let mut actual = candidate.clone();
            lock_prune_with_confirmer_recovery(
                &mut actual,
                &events,
                &tracks,
                &case.p,
                &atmo,
                &dem,
                &tix,
            );
            assert_eq!(actual.events.len(), 2, "{rejected_by}");
            assert_eq!(actual.trk, expected.trk, "{rejected_by}");
            assert_eq!(
                serde_json::to_value(&actual).unwrap(),
                serde_json::to_value(&expected).unwrap(),
                "{rejected_by}",
            );
        }
    }

    fn confirmer_collision_case(
        epoch: f64,
        reverse_events: bool,
        reverse_tracks: bool,
    ) -> (TwoCase, Candidate) {
        let (mut case, mut candidate) = confirmer_clock_case(epoch);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let o = observer(case.obs.0, case.obs.1, &dem);
        // Two simultaneous sources may have the same acoustic range/speed on opposite
        // sides of the observer. X has exact catalogue geometry; Y's reported speed,
        // range and time carry the same modest error as confirmer_clock_case.
        for t in &mut case.tracks[2].t {
            *t -= 7.0;
        }
        case.tracks[2].key = "X".into();
        case.tracks[3].key = "Y".into();
        for pos in &mut case.tracks[3].pos {
            let mut local = enu.from_ecef(*pos);
            local[1] = -local[1];
            *pos = enu.to_ecef(local);
        }
        let mut narrow = synth_event(
            "D",
            &case.tracks[2],
            o.x,
            epoch,
            137.0,
            343.0,
            epoch + 700.0,
            &Prop::still(343.0),
        );
        narrow.v_gate = [79.0, 81.0];
        narrow.d_gate = [4900.0, 5100.0];
        narrow.sigma_hz = 0.002 * narrow.f0;
        case.events.push(narrow);
        assert_eq!(
            independent_events(case.events.clone(), case.p.cap_sigma).len(),
            4
        );
        if reverse_events {
            case.events[2..].reverse();
        }
        if reverse_tracks {
            case.tracks[2..].reverse();
        }
        case.p.max_events = 2;
        candidate.events.truncate(2);
        candidate.trk.truncate(2);
        candidate.confirmation_checked = true;
        let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
        // The original production confirmation order, before any collision recovery.
        for (ei, ev) in case.events.iter().enumerate().skip(2) {
            let exclude: Vec<_> = candidate
                .trk
                .iter()
                .zip(&candidate.events)
                .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                .collect();
            if let Some((_, matched, ti)) = best_confirmer(
                &o,
                candidate.t_start_utc,
                ev,
                &case.tracks,
                &tix,
                &case.p,
                &atmo,
                &exclude,
            ) {
                candidate.events.push(matched);
                candidate.trk.push((ei, ti));
            }
        }
        candidate.n_explained = candidate.events.len();
        lock_prune_with_confirmer_recovery(
            &mut candidate,
            &case.events,
            &case.tracks,
            &case.p,
            &atmo,
            &dem,
            &tix,
        );
        (case, candidate)
    }

    #[test]
    fn confirmer_collision_recovers_distinct_clock_locked_sources() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for epoch in [0.0, 1_788_895_000.0] {
            for reverse_tracks in [false, true] {
                let (case, mut candidate) = confirmer_collision_case(epoch, false, reverse_tracks);
                assert_eq!(candidate.n_explained, 3, "ordinary confirmation loses D");
                assert_eq!(candidate.events[2].event, "C");
                assert_eq!(candidate.events[2].flight, "X");
                let inputs = SearchInputs {
                    events: case.events.clone(),
                    tracks: &case.tracks,
                    heard_times: case.events.iter().map(|e| e.t_rec).collect(),
                    coarse_dem: &dem,
                    fine_dem: &dem,
                    atmo: &atmo,
                };
                let nulls: Vec<_> = case
                    .events
                    .iter()
                    .map(|e| EventNull {
                        event: e.id.clone(),
                        gate_nats: 6.0,
                        ..EventNull::default()
                    })
                    .collect();
                let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
                candidate.score = evidence(&mut candidate.events, &nulls, 0);
                candidate.fit_score = fit_score(&candidate.events, &case.events, case.p.kappa);
                let old = candidate.clone();
                recover_confirmer_collisions(
                    &mut candidate,
                    &case.events,
                    &inputs,
                    &case.p,
                    &nulls,
                    &tix,
                );
                assert_eq!(candidate.n_explained, 4, "{candidate:?}");
                assert_eq!(candidate.events[2].flight, "Y");
                assert_eq!(
                    (&*candidate.events[3].event, &*candidate.events[3].flight),
                    ("D", "X")
                );
                assert_eq!(
                    serde_json::to_value(&candidate.events[..2]).unwrap(),
                    serde_json::to_value(&old.events[..2]).unwrap()
                );
                assert_eq!(candidate.trk[..2], old.trk[..2]);
                assert_eq!(
                    (candidate.lat, candidate.lon, candidate.t_start_utc),
                    (old.lat, old.lon, old.t_start_utc)
                );
                assert!(candidate.score > old.score && candidate.fit_score > old.fit_score);
                for m in &candidate.events[2..] {
                    assert!(m.core && m.chi < 2.0 && m.coverage >= 0.99, "{m:?}");
                    assert!(m.dt_free.is_some_and(|dt| dt.abs() <= 0.5), "{m:?}");
                }
                let snapshot = serde_json::to_value(&candidate).unwrap();
                recover_confirmer_collisions(
                    &mut candidate,
                    &case.events,
                    &inputs,
                    &case.p,
                    &nulls,
                    &tix,
                );
                assert_eq!(serde_json::to_value(&candidate).unwrap(), snapshot);
                // A later recovery at an already polished point must not retain a
                // same-assignment fine score for a different set of flights.
                let mut polished = old;
                polished.fine_score = Some(polished.score);
                recover_confirmer_collisions(
                    &mut polished,
                    &case.events,
                    &inputs,
                    &case.p,
                    &nulls,
                    &tix,
                );
                assert_eq!(polished.n_explained, 4);
                assert!(polished.fine_assignment_changed);
            }
        }
    }

    #[test]
    fn confirmer_collision_retries_a_second_pass_after_an_immovable_best_match() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (epoch, reverse_tracks) in [(0.0, false), (1_788_895_000.0, true)] {
            let (mut case, mut candidate) = confirmer_collision_case(epoch, false, false);
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            // W has the same radial curve as X's true motion, along a perpendicular
            // path. Its distinct 155 Hz tone has tight geometry and cannot move to X
            // or Y. X's slightly imperfect reported motion remains a valid fit for D.
            let mut blocker = case.tracks[2].clone();
            blocker.key = "W".into();
            for (pos, vel) in blocker.pos.iter_mut().zip(&mut blocker.vel) {
                let mut position = enu.from_ecef(*pos);
                let mut velocity = enu.vec_from_ecef(*vel);
                position.swap(0, 1);
                velocity.swap(0, 1);
                *pos = enu.to_ecef(position);
                *vel = enu.vec_to_ecef(velocity);
            }
            let mut locked = synth_event(
                "E",
                &blocker,
                o.x,
                epoch,
                155.0,
                343.0,
                epoch + 700.0,
                &Prop::still(343.0),
            );
            locked.v_gate = [79.99, 80.01];
            locked.d_gate = [4999.0, 5001.0];
            let range = 5010.0_f64;
            let emission = epoch + 700.0 + (5000.0 - range) / 343.0;
            case.tracks[2] = straight_track(
                &enu,
                [
                    0.0,
                    (range * range - 1_000_000.0).sqrt(),
                    1000.0 + MIC_HEIGHT_M,
                ],
                [80.2, 0.0, 0.0],
                emission,
                emission - 300.0,
                emission + 300.0,
                5.0,
            );
            case.tracks[2].key = "X".into();
            case.tracks.push(blocker);
            case.events.insert(2, locked);
            assert_eq!(
                independent_events(case.events.clone(), case.p.cap_sigma).len(),
                5
            );
            if reverse_tracks {
                case.tracks[2..].reverse();
            }
            candidate.events.truncate(2);
            candidate.trk.truncate(2);
            let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
            for (ei, ev) in case.events.iter().enumerate().skip(2) {
                let exclude: Vec<_> = candidate
                    .trk
                    .iter()
                    .zip(&candidate.events)
                    .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                    .collect();
                if let Some((_, matched, ti)) =
                    best_confirmer(&o, epoch, ev, &case.tracks, &tix, &case.p, &atmo, &exclude)
                {
                    candidate.events.push(matched);
                    candidate.trk.push((ei, ti));
                }
            }
            candidate.n_explained = candidate.events.len();
            lock_prune_with_confirmer_recovery(
                &mut candidate,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                &dem,
                &tix,
            );
            assert_eq!(candidate.n_explained, 4);
            assert_eq!(
                (&*candidate.events[2].event, &*candidate.events[2].flight),
                ("E", "W")
            );
            assert_eq!(
                (&*candidate.events[3].event, &*candidate.events[3].flight),
                ("C", "X")
            );
            let nulls: Vec<_> = case
                .events
                .iter()
                .map(|e| EventNull {
                    event: e.id.clone(),
                    gate_nats: 6.0,
                    ..EventNull::default()
                })
                .collect();
            candidate.score = evidence(&mut candidate.events, &nulls, 0);
            candidate.fit_score = fit_score(&candidate.events, &case.events, case.p.kappa);
            let before = candidate.clone();
            let inputs = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: case.events.iter().map(|e| e.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let mut geometry = ConfirmationGeometry::new(&o, &case.tracks);
            let (_, best, _) = best_confirmer_with_clock_gate(
                &mut geometry,
                epoch,
                &case.events[4],
                &tix,
                &case.p,
                &atmo,
                &[],
                true,
            )
            .unwrap();
            assert_eq!(best.flight, "W", "the first collision cannot be repaired");
            // Establish the alternative with ordinary physical scorers, independently
            // of the recovery loop: D can use X and C can use Y while E keeps W.
            let mut exclude: Vec<_> = candidate.trk[..3]
                .iter()
                .zip(&candidate.events[..3])
                .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                .collect();
            let (_, alternative, ti) = best_confirmer_with_clock_gate(
                &mut geometry,
                epoch,
                &case.events[4],
                &tix,
                &case.p,
                &atmo,
                &exclude,
                true,
            )
            .expect("X independently explains D after excluding W and the locating pair");
            assert_eq!(alternative.flight, "X");
            exclude.push((ti, alternative.cpa_emission_utc()));
            let (_, replacement, replacement_ti) = best_confirmer_with_clock_gate(
                &mut geometry,
                epoch,
                &case.events[3],
                &tix,
                &case.p,
                &atmo,
                &exclude,
                true,
            )
            .expect("Y independently explains C while X explains D");
            assert_eq!(replacement.flight, "Y");
            let mut complete_assignment = before.clone();
            complete_assignment.events[3] = replacement;
            complete_assignment.trk[3].1 = replacement_ti;
            complete_assignment.events.push(alternative);
            complete_assignment.trk.push((4, ti));
            assert!(evidence(&mut complete_assignment.events, &nulls, 0) > before.score);
            assert!(
                fit_score(&complete_assignment.events, &case.events, case.p.kappa)
                    > before.fit_score
            );
            for admitted in [false, true] {
                let mut recovered = before.clone();
                recovered.confirmation_checked = admitted;
                let snapshot = serde_json::to_value(&recovered).unwrap();
                recover_confirmer_collisions(
                    &mut recovered,
                    &case.events,
                    &inputs,
                    &case.p,
                    &nulls,
                    &tix,
                );
                if !admitted {
                    assert_eq!(serde_json::to_value(&recovered).unwrap(), snapshot);
                    continue;
                }
                assert_eq!(recovered.n_explained, 5, "{recovered:?}");
                assert_eq!(
                    (&*recovered.events[3].event, &*recovered.events[3].flight),
                    ("C", "Y")
                );
                assert_eq!(
                    (&*recovered.events[4].event, &*recovered.events[4].flight),
                    ("D", "X")
                );
                assert_eq!(
                    serde_json::to_value(&recovered.events[..3]).unwrap(),
                    serde_json::to_value(&before.events[..3]).unwrap()
                );
                assert_eq!(
                    (recovered.lat, recovered.lon, recovered.t_start_utc),
                    (before.lat, before.lon, before.t_start_utc)
                );
                assert!(recovered.score > before.score && recovered.fit_score > before.fit_score);
                assert!(recovered.events[3..].iter().all(|m| m.chi < 2.0
                    && m.coverage >= 0.99
                    && m.dt_free.is_some_and(|dt| dt.abs() <= 0.5)));
                let complete = serde_json::to_value(&recovered).unwrap();
                recover_confirmer_collisions(
                    &mut recovered,
                    &case.events,
                    &inputs,
                    &case.p,
                    &nulls,
                    &tix,
                );
                assert_eq!(serde_json::to_value(&recovered).unwrap(), complete);
            }
            let mut failed_tracks = case.tracks.clone();
            for t in &mut failed_tracks.iter_mut().find(|tr| tr.key == "Y").unwrap().t {
                *t += 30.0;
            }
            let failed_index = TimeIndex::with_atmosphere(&failed_tracks, &atmo);
            let failed_inputs = SearchInputs {
                tracks: &failed_tracks,
                ..inputs
            };
            let snapshot = serde_json::to_value(&candidate).unwrap();
            recover_confirmer_collisions(
                &mut candidate,
                &case.events,
                &failed_inputs,
                &case.p,
                &nulls,
                &failed_index,
            );
            assert_eq!(serde_json::to_value(&candidate).unwrap(), snapshot);
        }
    }

    fn confirmer_chain_case(epoch: f64, reverse_tracks: bool) -> (TwoCase, Candidate) {
        let (mut case, mut candidate) = confirmer_collision_case(epoch, false, false);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let o = observer(case.obs.0, case.obs.1, &dem);
        // C can use X or Y, but not Z. The third source has Y's radial motion
        // on a perpendicular path; Z's catalogue has modest speed/range/time error.
        case.events[2].v_gate[1] = 86.0;
        let mut third_source = case.tracks[3].clone();
        for (pos, vel) in third_source.pos.iter_mut().zip(&mut third_source.vel) {
            let mut position = enu.from_ecef(*pos);
            let mut velocity = enu.vec_from_ecef(*vel);
            position.swap(0, 1);
            velocity.swap(0, 1);
            *pos = enu.to_ecef(position);
            *vel = enu.vec_to_ecef(velocity);
        }
        let mut event = synth_event(
            "E",
            &third_source,
            o.x,
            epoch,
            155.0,
            343.0,
            epoch + 700.0,
            &Prop::still(343.0),
        );
        event.v_gate = [82.0, 90.0];
        event.d_gate = [5100.0, 5500.0];
        event.sigma_hz = 0.6;
        case.events.insert(3, event);
        let range = 5350.0_f64;
        let emission = epoch + 700.0 - 3.5 + (5000.0 - range) / 343.0;
        let mut exit = straight_track(
            &enu,
            [
                -(range * range - 1_000_000.0).sqrt(),
                0.0,
                1000.0 + MIC_HEIGHT_M,
            ],
            [0.0, 87.0, 0.0],
            emission,
            emission - 300.0,
            emission + 300.0,
            5.0,
        );
        exit.key = "Z".into();
        case.tracks.push(exit);
        if reverse_tracks {
            case.tracks[2..].reverse();
        }
        assert_eq!(
            independent_events(case.events.clone(), case.p.cap_sigma).len(),
            5
        );
        candidate.events.truncate(2);
        candidate.trk.truncate(2);
        let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
        for (ei, ev) in case.events.iter().enumerate().skip(2) {
            let exclude: Vec<_> = candidate
                .trk
                .iter()
                .zip(&candidate.events)
                .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                .collect();
            if let Some((_, matched, ti)) =
                best_confirmer(&o, epoch, ev, &case.tracks, &tix, &case.p, &atmo, &exclude)
            {
                candidate.events.push(matched);
                candidate.trk.push((ei, ti));
            }
        }
        lock_prune_with_confirmer_recovery(
            &mut candidate,
            &case.events,
            &case.tracks,
            &case.p,
            &atmo,
            &dem,
            &tix,
        );
        candidate.n_explained = candidate.events.len();
        assert_eq!(candidate.n_explained, 4);
        assert_eq!(candidate.events[2].flight, "X");
        assert_eq!(candidate.events[3].flight, "Y");
        (case, candidate)
    }

    // Independently qualify one requested assignment against a one-track catalogue.
    fn confirmer_chain_match(case: &TwoCase, ei: usize, flight: &str) -> (EventMatch, u32) {
        let ti = case.tracks.iter().position(|tr| tr.key == flight).unwrap();
        let tracks = std::slice::from_ref(&case.tracks[ti]);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
        let tix = TimeIndex::with_atmosphere(tracks, &atmo);
        let mut geometry = ConfirmationGeometry::new(&o, tracks);
        let (_, matched, _) = best_confirmer_with_clock_gate(
            &mut geometry,
            case.t_s,
            &case.events[ei],
            &tix,
            &case.p,
            &atmo,
            &[],
            true,
        )
        .unwrap();
        (matched, ti as u32)
    }

    fn complete_confirmer_chain(case: &TwoCase, candidate: &Candidate) -> Candidate {
        let mut complete = candidate.clone();
        complete.events.truncate(2);
        complete.trk.truncate(2);
        for (ei, flight) in [(2, "Y"), (3, "Z"), (4, "X")] {
            let (matched, ti) = confirmer_chain_match(case, ei, flight);
            complete.events.push(matched);
            complete.trk.push((ei, ti));
        }
        complete.n_explained = complete.events.len();
        complete.fit_score = fit_score(&complete.events, &case.events, case.p.kappa);
        complete
    }

    #[test]
    fn confirmer_chain_recovers_an_independent_event_after_one_swap_is_exhausted() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (epoch, reverse_tracks) in [(0.0, false), (1_788_895_000.0, true)] {
            let (case, mut candidate) = confirmer_chain_case(epoch, reverse_tracks);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
            let used: Vec<_> = candidate
                .trk
                .iter()
                .zip(&candidate.events)
                .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                .collect();
            let mut geometry = ConfirmationGeometry::new(&o, &case.tracks);
            // D can take only X, and C has no unused replacement. No single swap
            // can add D, although moving C to Y and then E to Z is fully eligible.
            let mut collisions = Vec::new();
            visit_confirmers_with_clock_gate(
                &mut geometry,
                epoch,
                &case.events[4],
                &tix,
                &case.p,
                &atmo,
                &[],
                true,
                Some(&used),
                |_| true,
                |_, matched, _| collisions.push(matched.flight),
            );
            assert_eq!(collisions, vec!["X"]);
            assert!(
                best_confirmer_with_clock_gate(
                    &mut geometry,
                    epoch,
                    &case.events[2],
                    &tix,
                    &case.p,
                    &atmo,
                    &used,
                    true,
                )
                .is_none()
            );
            let inputs = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: case.events.iter().map(|e| e.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let nulls: Vec<_> = case
                .events
                .iter()
                .map(|e| EventNull {
                    event: e.id.clone(),
                    gate_nats: 6.0,
                    ..EventNull::default()
                })
                .collect();
            assert!(
                unheard_passes(
                    &candidate,
                    &o,
                    &case.tracks,
                    &tix,
                    &inputs.heard_times,
                    &case.p,
                    &atmo,
                )
                .is_empty()
            );
            candidate.score = evidence(&mut candidate.events, &nulls, 0);
            candidate.fit_score = fit_score(&candidate.events, &case.events, case.p.kappa);
            let before = candidate.clone();
            let mut complete = complete_confirmer_chain(&case, &candidate);
            assert!(evidence(&mut complete.events, &nulls, 0) > before.score);
            assert!(complete.fit_score > before.fit_score);
            assert!(complete.events[2..].iter().all(|m| m.chi < 2.0
                && m.coverage >= 0.99
                && m.dt_free.is_some_and(|dt| dt.abs() <= 0.5)));
            recover_confirmer_collisions(
                &mut candidate,
                &case.events,
                &inputs,
                &case.p,
                &nulls,
                &tix,
            );
            assert_eq!(candidate.n_explained, 5);
            assert_eq!(candidate.trk, complete.trk);
            assert_eq!(
                serde_json::to_value(&candidate.events[..2]).unwrap(),
                serde_json::to_value(&before.events[..2]).unwrap()
            );
            assert_eq!(
                (candidate.lat, candidate.lon, candidate.t_start_utc),
                (before.lat, before.lon, before.t_start_utc)
            );
            assert!(candidate.score > before.score && candidate.fit_score > before.fit_score);
            assert!(candidate.events[2..].iter().all(|m| m.core));
            let passes: Vec<_> = candidate
                .trk
                .iter()
                .zip(&candidate.events)
                .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                .collect();
            assert!(distinct_physical_passes(&case.tracks, &o, &passes));
            let snapshot = serde_json::to_value(&candidate).unwrap();
            recover_confirmer_collisions(
                &mut candidate,
                &case.events,
                &inputs,
                &case.p,
                &nulls,
                &tix,
            );
            assert_eq!(serde_json::to_value(&candidate).unwrap(), snapshot);
            let mut polished = before.clone();
            polished.fine_score = Some(polished.score);
            recover_confirmer_collisions(
                &mut polished,
                &case.events,
                &inputs,
                &case.p,
                &nulls,
                &tix,
            );
            assert!(polished.fine_assignment_changed && polished.n_explained == 5);
            let mut pair = before;
            pair.events.truncate(2);
            pair.trk.truncate(2);
            pair.n_explained = 2;
            pair.confirmation_checked = false;
            confirm_candidates(
                std::slice::from_mut(&mut pair),
                &case.events,
                &inputs,
                &case.p,
                &nulls,
                &tix,
                &|_| {},
            );
            assert!(pair.confirmation_checked && pair.lock_checked);
            assert_eq!(pair.trk, candidate.trk);
        }
    }

    #[test]
    fn confirmer_chain_preserves_admission_clocks_passes_and_objectives() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for control in [
            "not admitted",
            "locating owner",
            "occupied exit",
            "wrong clock",
            "evidence",
            "fit",
        ] {
            let (mut case, mut candidate) = confirmer_chain_case(0.0, false);
            match control {
                "not admitted" => candidate.confirmation_checked = false,
                "locating owner" => candidate.events[3].role = "pair".into(),
                "occupied exit" => {
                    case.events[3].v_gate = [78.0, 85.0];
                    case.events[3].d_gate = [4800.0, 5300.0];
                    assert_eq!(confirmer_chain_match(&case, 3, "X").0.flight, "X");
                }
                "wrong clock" => {
                    case.events[3].t_tol = 12.0;
                    for t in &mut case.tracks.iter_mut().find(|tr| tr.key == "Z").unwrap().t {
                        *t += 8.0;
                    }
                }
                "fit" => {
                    // Tighter measured uncertainties keep all three proposed fits inside
                    // kappa, but their combined fit loss exceeds the added event's gain.
                    for (ei, flight) in [(2, "X"), (3, "Y")] {
                        case.events[ei].sigma_hz = 0.18;
                        candidate.events[ei] = confirmer_chain_match(&case, ei, flight).0;
                    }
                }
                _ => {}
            }
            let o = observer(case.obs.0, case.obs.1, &dem);
            let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
            let inputs = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: case.events.iter().map(|e| e.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let mut nulls: Vec<_> = case
                .events
                .iter()
                .map(|e| EventNull {
                    event: e.id.clone(),
                    gate_nats: 6.0,
                    ..EventNull::default()
                })
                .collect();
            if control == "evidence" {
                for null in &mut nulls {
                    null.gate_nats = 0.0;
                    null.chi_null = vec![0.02; 30];
                    null.n_null = 30;
                    null.chi_null_p05 = 0.02;
                    null.chi_null_median = 0.02;
                }
            }
            candidate.score = evidence(&mut candidate.events, &nulls, 0);
            candidate.fit_score = fit_score(&candidate.events, &case.events, case.p.kappa);
            if control == "evidence" || control == "fit" {
                let mut complete = complete_confirmer_chain(&case, &candidate);
                assert!(complete.events[2..].iter().all(|m| m.chi <= case.p.kappa));
                let score = evidence(&mut complete.events, &nulls, 0);
                if control == "evidence" {
                    assert!(score < candidate.score && complete.fit_score > candidate.fit_score);
                } else {
                    assert!(score > candidate.score && complete.fit_score < candidate.fit_score);
                }
            }
            if control == "wrong clock" {
                let used: Vec<_> = candidate
                    .trk
                    .iter()
                    .zip(&candidate.events)
                    .map(|(&(_, ti), m)| (ti, m.cpa_emission_utc()))
                    .collect();
                let mut geometry = ConfirmationGeometry::new(&o, &case.tracks);
                for require_lock in [false, true] {
                    let exit = best_confirmer_with_clock_gate(
                        &mut geometry,
                        0.0,
                        &case.events[3],
                        &tix,
                        &case.p,
                        &atmo,
                        &used,
                        require_lock,
                    );
                    assert_eq!(exit.is_some(), !require_lock);
                }
            }
            let before = serde_json::to_value(&candidate).unwrap();
            recover_confirmer_collisions(
                &mut candidate,
                &case.events,
                &inputs,
                &case.p,
                &nulls,
                &tix,
            );
            assert_eq!(serde_json::to_value(&candidate).unwrap(), before, "{control}");
        }
    }

    #[test]
    fn confirmer_chain_checks_new_return_visits_for_physical_overlap() {
        let enu = Enu::new(40.8765, -73.5250, 0.0);
        let o = observer(40.8765, -73.5250, &FlatElevation(0.0));
        let omega = std::f64::consts::TAU / 20.0;
        let mut track = straight_track(
            &enu,
            [800.0, 0.0, 1000.0 + MIC_HEIGHT_M],
            [0.0, -200.0 * omega, 0.0],
            40.0,
            0.0,
            140.0,
            0.5,
        );
        for (i, &t) in track.t.iter().enumerate() {
            let (sin, cos) = (std::f64::consts::PI + omega * (t - 40.0)).sin_cos();
            track.pos[i] = enu.to_ecef([
                1000.0 + 200.0 * cos,
                200.0 * sin,
                1000.0 + MIC_HEIGHT_M,
            ]);
            track.vel[i] = enu.vec_to_ecef([-200.0 * omega * sin, 200.0 * omega * cos, 0.0]);
        }
        let visits: Vec<_> = [40.0, 60.0, 80.0, 100.0]
            .into_iter()
            .map(|t| {
                let cpa = track.cpa_nearest_time(o.x, t, 1.0).unwrap();
                assert!(cpa.interior && (cpa.t_e - t).abs() < 0.1);
                cpa.t_e
            })
            .collect();
        assert!(same_used_pass(&track, o.x, visits[1], visits[0]));
        assert!(!same_used_pass(&track, o.x, visits[1], visits[3]));
        assert!(same_used_pass(&track, o.x, visits[2], visits[3]));
        assert!(!same_used_pass(&track, o.x, visits[2], visits[0]));
        let tracks = [track.clone(), track];
        assert!(distinct_physical_passes(
            &tracks,
            &o,
            &[(0, visits[0]), (0, visits[3])]
        ));
        assert!(!distinct_physical_passes(
            &tracks,
            &o,
            &[(0, visits[1]), (0, visits[2])]
        ));
        assert!(distinct_physical_passes(
            &tracks,
            &o,
            &[(0, visits[1]), (1, visits[2])]
        ));
    }

    #[test]
    fn confirmer_collision_preserves_successes_admission_and_failed_swaps() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for control in [
            "ordinary success",
            "not admitted",
            "locating pass",
            "only one pass",
            "wrong clock",
            "lower evidence",
        ] {
            let (mut case, mut candidate) =
                confirmer_collision_case(0.0, control == "ordinary success", false);
            if control == "ordinary success" {
                assert_eq!(candidate.n_explained, 4);
            }
            let mut nulls: Vec<_> = case
                .events
                .iter()
                .map(|e| EventNull {
                    event: e.id.clone(),
                    gate_nats: 6.0,
                    ..EventNull::default()
                })
                .collect();
            match control {
                "not admitted" => candidate.confirmation_checked = false,
                "locating pass" => candidate.events[2].role = "pair".into(),
                "only one pass" => case.tracks.truncate(3),
                "wrong clock" => {
                    for t in &mut case.tracks[3].t {
                        *t += 30.0;
                    }
                }
                "lower evidence" => {
                    let null = &mut nulls[2];
                    null.chi_null = (1..=40).map(|i| i as f64 * 0.001).collect();
                    null.n_null = null.chi_null.len();
                    null.chi_null_p05 = 0.002;
                    null.chi_null_median = 0.020;
                }
                _ => {}
            }
            let inputs = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: case.events.iter().map(|e| e.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
            let before = serde_json::to_value(&candidate).unwrap();
            recover_confirmer_collisions(
                &mut candidate,
                &case.events,
                &inputs,
                &case.p,
                &nulls,
                &tix,
            );
            assert_eq!(
                serde_json::to_value(&candidate).unwrap(),
                before,
                "{control}"
            );
        }
    }

    #[test]
    fn confirmer_collision_reaches_search_without_extra_confirmation_admission() {
        let (case, _) = confirmer_collision_case(0.0, false, false);
        let medium = fdop_types::atmo::Medium::still(343.0);
        let result = run_case(&case, medium);
        assert!(result.funnel.truncated.is_empty());
        assert!(result.funnel.confirmed > 0);
        let top = result
            .candidates
            .first()
            .expect("the original pair locates the observer");
        assert_eq!(top.n_explained, 4, "{top:?}");
        assert!(
            top.events
                .iter()
                .any(|m| m.event == "C" && m.flight == "Y" && m.core)
        );
        assert!(
            top.events
                .iter()
                .any(|m| m.event == "D" && m.flight == "X" && m.core)
        );
        assert!(haversine_m(top.lat, top.lon, case.obs.0, case.obs.1) < 50.0);
        assert!((top.t_start_utc - case.t_s).abs() < 0.1);
        let mut unconfirmed = case;
        unconfirmed.p.max_confirm = 0;
        let limited = run_case(&unconfirmed, medium);
        assert_eq!(limited.funnel.confirmed, 0);
        assert!(!limited.funnel.truncated.is_empty());
        assert!(
            limited
                .candidates
                .iter()
                .all(|c| !c.confirmation_checked && c.events.len() <= 2)
        );
    }

    #[test]
    fn confirmer_collision_checks_every_admitted_candidate_before_ranking() {
        let (case, mut candidate) = confirmer_collision_case(0.0, false, false);
        candidate.events.truncate(2);
        candidate.trk.truncate(2);
        candidate.n_explained = 2;
        candidate.confirmation_checked = false;
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let inputs = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: case.events.iter().map(|e| e.t_rec).collect(),
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let nulls: Vec<_> = case
            .events
            .iter()
            .map(|e| EventNull {
                event: e.id.clone(),
                gate_nats: 6.0,
                ..EventNull::default()
            })
            .collect();
        let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
        // Repeat the physical candidate to exercise the actual batch boundary,
        // including a slot beyond the later twenty-leader lock-check frontier.
        // This checks admission symmetry, not twenty-one distinct locations.
        let mut candidates = vec![candidate; 22];
        let outside = serde_json::to_value(&candidates[21]).unwrap();
        confirm_candidates(
            &mut candidates[..21],
            &case.events,
            &inputs,
            &case.p,
            &nulls,
            &tix,
            &|_| {},
        );
        assert!(
            candidates[..21]
                .iter()
                .all(|c| c.confirmation_checked && c.lock_checked && c.n_explained == 4)
        );
        assert!(
            candidates[20]
                .events
                .iter()
                .any(|m| m.event == "D" && m.flight == "X" && m.core)
        );
        assert!(!candidates[21].confirmation_checked);
        assert_eq!(serde_json::to_value(&candidates[21]).unwrap(), outside);
        let completed = serde_json::to_value(&candidates[..21]).unwrap();
        confirm_candidates(
            &mut candidates[..21],
            &case.events,
            &inputs,
            &case.p,
            &nulls,
            &tix,
            &|_| {},
        );
        assert_eq!(serde_json::to_value(&candidates[..21]).unwrap(), completed);
    }

    // The pre-index implementation is an independent oracle for greedy representative
    // selection, including unusual floating-point inputs and differently ordered matches.
    fn dedupe_linear_oracle(sorted: Vec<Candidate>) -> Vec<Candidate> {
        let mut kept_with: HashMap<Vec<(String, String)>, Vec<usize>> = HashMap::new();
        let mut out: Vec<Candidate> = Vec::new();
        for f in sorted {
            let mut matches: Vec<(String, String)> = f
                .events
                .iter()
                .map(|m| (m.event.clone(), m.flight.clone()))
                .collect();
            matches.sort();
            let kept = kept_with.entry(matches).or_default();
            let dup = kept.iter().any(|&i| {
                let o = &out[i];
                haversine_m(o.lat, o.lon, f.lat, f.lon) < 300.0
                    && (o.t_start_utc - f.t_start_utc).abs() < 5.0
            });
            if !dup {
                kept.push(out.len());
                out.push(f);
            }
        }
        out
    }

    fn dedupe_fixture(lat: f64, lon: f64, t_start_utc: f64) -> Candidate {
        Candidate {
            lat,
            lon,
            t_start_utc,
            events: [("e1", "A"), ("e2", "B")]
                .into_iter()
                .map(|(e, f)| EventMatch {
                    event: e.into(),
                    flight: f.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn dedupe_signature(candidates: &[Candidate]) -> Vec<[u64; 4]> {
        candidates
            .iter()
            .map(|c| {
                [
                    c.score.to_bits(),
                    c.lat.to_bits(),
                    c.lon.to_bits(),
                    c.t_start_utc.to_bits(),
                ]
            })
            .collect()
    }

    fn checked_dedupe(mut input: Vec<Candidate>) -> Vec<Candidate> {
        // Unique identities let the comparison check representatives and order even when
        // all the position/clock fields are identical or contain NaNs.
        for (i, c) in input.iter_mut().enumerate() {
            c.score = i as f64;
        }
        let expected = dedupe_linear_oracle(input.clone());
        let actual = dedupe(input);
        assert_eq!(dedupe_signature(&actual), dedupe_signature(&expected));
        actual
    }

    #[test]
    fn dedupe_index_preserves_boundaries_and_greedy_representatives() {
        let check = |tail: Vec<(f64, f64, f64)>, expected_kept: Option<usize>| {
            // Retain enough earlier candidates with this match set to activate the index.
            let mut input: Vec<_> = (0..96)
                .map(|i| dedupe_fixture(20.0, 30.0, -10_000.0 - 16.0 * i as f64))
                .collect();
            input.extend(tail.into_iter().map(|(a, b, t)| dedupe_fixture(a, b, t)));
            let out = checked_dedupe(input);
            if let Some(n) = expected_kept {
                assert_eq!(out.len(), 96 + n);
            }
            out.into_iter().skip(96).collect::<Vec<_>>()
        };
        let deg = |m: f64| (m / fdop_types::geo::EARTH_R).to_degrees();
        let chain = check(
            vec![
                (0.0, 0.0, 0.0),
                (0.0, deg(250.0), 0.0),
                (0.0, deg(500.0), 0.0),
            ],
            Some(2),
        );
        assert_eq!(chain[0].score, 96.0);
        assert_eq!(
            chain[1].score, 98.0,
            "a discarded middle point cannot suppress a later one"
        );
        check(
            vec![
                (0.0, 0.0, 0.0),
                (0.0, deg(299.999_999), 0.0),
                (0.0, deg(300.0), 0.0),
                (0.0, deg(300.000_001), 0.0),
            ],
            Some(2),
        );
        let clocks = check(
            vec![
                (0.0, 0.0, 0.0),
                (0.0, 0.0, 4.999_999),
                (0.0, 0.0, 5.0),
                (0.0, 0.0, -5.0),
            ],
            Some(3),
        );
        assert_eq!(
            clocks.iter().map(|c| c.score).collect::<Vec<_>>(),
            [96.0, 98.0, 99.0]
        );

        let r = fdop_types::geo::EARTH_R;
        let x_edge = ((r / 301.0).floor() * 301.0 / r).acos().to_degrees();
        let yz_edge = (301.0 / r).asin().to_degrees();
        for (lat, lon) in [(0.0, x_edge), (0.0, yz_edge), (yz_edge, 0.0), (0.0, 0.0)] {
            for clock in [-8.0, 0.0, 8.0, 1_789_574_400.0] {
                check(
                    vec![
                        (lat - 1e-8, lon - 1e-8, clock - 1e-6),
                        (lat + 1e-8, lon + 1e-8, clock + 1e-6),
                    ],
                    Some(1),
                );
            }
        }
        for points in [
            [(0.0, 179.9999, 0.0), (0.0, -179.9999, 0.0)],
            [(89.9999, 0.0, 0.0), (89.9999, 180.0, 0.0)],
            [(-89.9999, 0.0, 0.0), (-89.9999, 180.0, 0.0)],
            [(0.0, 0.0, 0.0), (0.0, 360.0, 0.0)],
            [(0.0, 360.0, 0.0), (0.0, 0.0, 0.0)],
        ] {
            check(points.to_vec(), Some(1));
        }
        let huge = (1_u64 << 52) as f64;
        for (a, b) in [
            (huge, huge + 1.0),
            (huge + 1.0, huge),
            (-huge, -huge - 1.0),
            (1e300, 1e300),
        ] {
            check(vec![(0.0, 0.0, a), (0.0, 0.0, b)], Some(1));
        }
        for (lat, lon, clock) in [
            (f64::NAN, 0.0, 0.0),
            (0.0, f64::NAN, 0.0),
            (f64::INFINITY, 0.0, 0.0),
            (0.0, f64::NEG_INFINITY, 0.0),
            (f64::MAX, f64::MAX, 0.0),
            (0.0, 0.0, f64::NAN),
            (0.0, 0.0, f64::INFINITY),
            (0.0, 0.0, f64::NEG_INFINITY),
        ] {
            check(vec![(lat, lon, clock); 2], None);
        }
    }

    #[test]
    fn dedupe_index_matches_oracle_on_shuffled_clouds() {
        let mut seed = 0x5129_4389_1234_5678_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 32) as f64 / u32::MAX as f64
        };
        let mut input = Vec::new();
        for i in 0..2_000 {
            let mut c = dedupe_fixture(
                20.0 + next() * 0.2,
                30.0 + next() * 0.2,
                [-12.0, 0.0, 1_789_574_400.0][i % 3] + next() * 24.0,
            );
            c.events[1].flight = format!("B{}", i % 3);
            input.push(c.clone());
            c.lat += 0.0001;
            c.t_start_utc += 0.25;
            c.events.reverse();
            input.push(c);
        }
        for i in (1..input.len()).rev() {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            input.swap(i, (seed as usize) % (i + 1));
        }
        checked_dedupe(input);
    }

    #[test]
    #[ignore = "timing benchmark; run with --release --ignored --nocapture"]
    fn benchmark_dedupe_large_clouds() {
        for spacing_m in [100.0, 1_000.0] {
            let step = (spacing_m / fdop_types::geo::EARTH_R).to_degrees();
            let input: Vec<_> = (0..16_000)
                .map(|i| {
                    let mut c = dedupe_fixture(
                        20.0 + (i / 200) as f64 * step,
                        30.0 + (i % 200) as f64 * step / 20.0_f64.to_radians().cos(),
                        1_789_574_400.0,
                    );
                    c.score = i as f64;
                    c
                })
                .collect();
            let reference_input = input.clone();
            let start = std::time::Instant::now();
            let expected = dedupe_linear_oracle(reference_input);
            let linear = start.elapsed();
            let start = std::time::Instant::now();
            let actual = dedupe(input);
            let indexed = start.elapsed();
            assert_eq!(dedupe_signature(&actual), dedupe_signature(&expected));
            eprintln!(
                "dedupe 16000 candidates, {spacing_m:.0} m spacing, {} retained: linear {linear:?}, indexed {indexed:?}",
                actual.len()
            );
        }
    }

    #[test]
    fn explanations_and_duplicates() {
        let m = |e: &str, f: &str| EventMatch {
            event: e.into(),
            flight: f.into(),
            ..Default::default()
        };
        let cand = |lat: f64, ms: Vec<EventMatch>| Candidate {
            lat,
            lon: -73.5,
            t_start_utc: 1000.0,
            events: ms,
            ..Default::default()
        };
        let top = cand(40.0, vec![m("e15", "A"), m("e20", "B"), m("e16", "C")]);
        assert!(
            same_explanation(&top, &cand(40.001, vec![m("e15", "A"), m("e20", "B")])),
            "subset = same story"
        );
        assert!(
            !same_explanation(&top, &cand(40.001, vec![m("e15", "A"), m("e20", "X")])),
            "shared event, other flight"
        );
        assert!(
            !same_explanation(&top, &cand(40.001, vec![m("e1", "P"), m("e4", "Q")])),
            "disjoint events"
        );
        let d = dedupe(vec![
            top.clone(),
            cand(40.0001, vec![m("e20", "B"), m("e16", "C"), m("e15", "A")]),
            cand(40.0001, vec![m("e15", "A")]),
        ]);
        assert_eq!(
            d.len(),
            2,
            "same place, clock and match set collapse regardless of order"
        );
        let far = cand(40.1, vec![m("e15", "A")]);
        let mut later = cand(40.0001, vec![m("e15", "A")]);
        later.t_start_utc += 6.0;
        let other = cand(40.0001, vec![m("e15", "Z")]);
        let first = cand(40.0, vec![m("e15", "A")]);
        let d = dedupe(vec![
            first.clone(),
            far.clone(),
            later.clone(),
            other.clone(),
            first,
        ]);
        let kept: Vec<(f64, f64, &str)> = d
            .iter()
            .map(|c| (c.lat, c.t_start_utc, c.events[0].flight.as_str()))
            .collect();
        assert_eq!(
            kept,
            [
                (40.0, later.t_start_utc - 6.0, "A"),
                (40.1, far.t_start_utc, "A"),
                (40.0001, later.t_start_utc, "A"),
                (40.0001, other.t_start_utc, "Z"),
            ],
            "another place, clock or flight is not a duplicate, and the order holds"
        );
    }

    #[test]
    fn calibration_support_filter_preserves_coverage_boundaries_and_gaps() {
        for epoch in [0.0, 1_788_895_000.0] {
            for dt in [0.2, 0.5] {
                let ratios = (0..40)
                    .map(|i| {
                        if (3..15).contains(&i) || (20..36).contains(&i) {
                            1.2 - i as f64 * 0.002
                        } else {
                            f64::NAN
                        }
                    })
                    .collect();
                let grid = RatioGrid::from_samples(epoch, dt, ratios);
                // Duplicate times are observations to the existing coverage rule.
                // Six of ten supported observations meet its exact 60% boundary.
                let times = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 100.0, 100.0, 100.0, 100.0];
                let mut supported = 0;
                let mut rejected = 0;
                for bin in [0.0, 3.0, 14.0, 15.0, 19.0, 20.0, 35.0, 36.0, 40.0] {
                    let boundary = epoch + bin * dt;
                    for clock in [boundary.next_down(), boundary, boundary.next_up()] {
                        let covered = times
                            .iter()
                            .filter(|&&time| grid.at(clock + time).is_finite())
                            .count();
                        let mut retained = false;
                        supported_calibration_clocks(&grid, &times, clock, clock, |actual| {
                            assert_eq!(actual, clock);
                            retained = true;
                        });
                        if covered as f64 / times.len() as f64 >= MIN_TRACE_COVERAGE {
                            assert!(retained, "epoch={epoch}, dt={dt}, bin={bin}, clock={clock}");
                            supported += 1;
                        }
                        rejected += usize::from(!retained);
                    }
                }
                assert!(supported > 0 && rejected > 0);

                // The hull does not certify a match across missing interior data.
                let gap_clock = epoch + 17.0 * dt;
                assert!(!grid.at(gap_clock).is_finite());
                let mut retained = false;
                supported_calibration_clocks(&grid, &times, gap_clock, gap_clock, |_| {
                    retained = true;
                });
                assert!(retained);
            }
        }
    }

    #[test]
    fn calibration_support_filter_keeps_unknown_trace_order_and_empty_support_honest() {
        let grid = RatioGrid::from_samples(0.0, 0.5, vec![1.0; 10]);
        for times in [vec![3.0, 2.0, 1.0, 0.0], vec![0.0, f64::NAN, 2.0]] {
            let mut clocks = Vec::new();
            supported_calibration_clocks(&grid, &times, -2.0, 2.0, |t| clocks.push(t));
            assert_eq!(
                clocks,
                (0..=16).map(|i| -2.0 + i as f64 * 0.25).collect::<Vec<_>>()
            );
        }
        for dt in [0.0, -0.5, f64::NAN, f64::INFINITY] {
            let grid = RatioGrid::from_samples(0.0, dt, vec![1.0; 10]);
            let mut clocks = Vec::new();
            supported_calibration_clocks(&grid, &[0.0; 10], -2.0, 2.0, |t| clocks.push(t));
            assert_eq!(
                clocks,
                (0..=16).map(|i| -2.0 + i as f64 * 0.25).collect::<Vec<_>>()
            );
        }
        for ratios in [vec![], vec![1.0], vec![f64::NAN, 1.0, f64::NAN]] {
            let grid = RatioGrid::from_samples(0.0, 0.5, ratios);
            let mut calls = 0;
            supported_calibration_clocks(&grid, &[0.0; 10], -2.0, 2.0, |_| calls += 1);
            assert_eq!(calls, 0);
        }
        let mut calls = 0;
        supported_calibration_clocks(&grid, &[0.0; 4], 0.0, 1.0, |_| calls += 1);
        assert_eq!(calls, 0, "four predictions cannot supply a finite trace fit");
    }

    #[test]
    fn calibration_support_filter_preserves_physical_scores_at_broad_clocks() {
        let dem = FlatElevation(0.0);
        let prop = Prop::still(343.0);
        let mut old_calls = 0;
        let mut retained_calls = 0;
        for epoch in [0.0, 1_788_895_000.0] {
            let case = compact_fine_grid_case(epoch, false);
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            for (event, original_track) in case.events.iter().zip(&case.tracks) {
                for mode in ["complete", "partial", "gap"] {
                    let mut track = original_track.clone();
                    if mode != "complete" {
                        let centre = epoch + event.t_rec;
                        let keep: Vec<_> = (0..track.t.len())
                            .filter(|&i| {
                                let offset = (track.t[i] - centre).abs();
                                if mode == "partial" {
                                    offset <= 25.0
                                } else {
                                    offset >= 55.0
                                }
                            })
                            .collect();
                        track.t = keep.iter().map(|&i| track.t[i]).collect();
                        track.pos = keep.iter().map(|&i| track.pos[i]).collect();
                        track.vel = keep.iter().map(|&i| track.vel[i]).collect();
                    }
                    for offset in [[0.0, 0.0, 0.0], [175.0, 0.0, 0.0], [-175.0, 175.0, 0.0]] {
                        let (lat, lon, _) = enu.to_geodetic(offset);
                        let o = observer(lat, lon, &dem);
                        let (lo, hi) = (epoch - 180.125, epoch + 180.125);
                        let grid = RatioGrid::build(
                            &track,
                            o.x,
                            &prop,
                            lo + event.tr_t[0] - 1.0,
                            hi + event.tr_t.last().unwrap() + 1.0,
                            0.2,
                            case.p.max_gap_s,
                        );
                        let mut scratch = TraceScratch::default();
                        let mut score = |clock| {
                            let fit = trace_chi(
                                &event.tr_t,
                                &event.tr_f,
                                &|t| grid.at(t),
                                clock,
                                event,
                                1.0,
                                event.sigma_hz,
                                case.p.cap_sigma,
                                true,
                                &mut scratch,
                            );
                            (fit.cov >= MIN_TRACE_COVERAGE && fit.chi.is_finite())
                                .then_some((clock.to_bits(), fit.chi.to_bits()))
                        };
                        // Independent replay of the previous calibration loop.
                        let mut original = Vec::new();
                        let mut clock = lo;
                        let mut calls = 0;
                        while clock <= hi {
                            if let Some(scored) = score(clock) {
                                original.push(scored);
                            }
                            calls += 1;
                            clock += 0.25;
                        }
                        let mut optimized = Vec::new();
                        let mut kept = 0;
                        supported_calibration_clocks(&grid, &event.tr_t, lo, hi, |clock| {
                            if let Some(scored) = score(clock) {
                                optimized.push(scored);
                            }
                            kept += 1;
                        });
                        assert_eq!(optimized, original, "{mode}, epoch={epoch}, offset={offset:?}");
                        if mode == "complete" {
                            assert_eq!(kept, calls, "fully covered clocks must keep the original scan");
                        } else if mode == "partial" {
                            assert!(!original.is_empty());
                            assert!(kept * 4 < calls, "a short track cannot cover most broad clocks");
                            old_calls += calls;
                            retained_calls += kept;
                        }
                    }
                }
            }
        }
        eprintln!("partial-track calibration: {retained_calls}/{old_calls} full trace evaluations retained, identical eligible scores");
    }

    #[test]
    fn ratio_grid_interpolation_resolves_close_passes_between_samples() {
        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let x = enu.to_ecef([0.0, 0.0, 0.0]);
        let c = 343.0;
        let mut maxima = [[0.0_f64; 2]; 2];
        for (v, d, f0) in [
            (175.0, 200.0, 1100.0),
            (175.0, 250.0, 500.0),
            (130.0, 300.0, 100.0),
            (175.0, 800.0, 1100.0),
            (60.0, 250.0, 100.0),
            (137.0, 5000.0, 112.7),
        ] {
            // The independent oracle solves the analytic retarded quadratic, then uses
            // the radial velocity. It never calls TrackModel or the production CV kernel.
            let oracle = |u: f64| {
                let tau = (c * c * u - (c * c * v * v * u * u + d * d * (c * c - v * v)).sqrt())
                    / (c * c - v * v);
                let radial = v * v * tau / d.hypot(v * tau);
                f0 * c / (c + radial)
            };
            for t0e in [1000.0, 1_789_574_400.0] {
                let tr = straight_track(
                    &enu,
                    [0.0, d * 0.8, d * 0.6],
                    [v, 0.0, 0.0],
                    t0e,
                    t0e - 120.0,
                    t0e + 120.0,
                    5.0,
                );
                for (grid_kind, dt) in [0.2, 0.5].into_iter().enumerate() {
                    for phase in [0.07, 0.29, 0.61] {
                        let lo = t0e - 16.0 + phase * dt;
                        let g = RatioGrid::build(&tr, x, &Prop::still(c), lo, lo + 32.0, dt, 60.0);
                        let (mut error, mut linear_error) = (0.0_f64, 0.0_f64);
                        for k in 1..g.r.len() - 2 {
                            for fraction in [0.13, 0.37, 0.5, 0.83] {
                                let t = lo + (k as f64 + fraction) * dt;
                                let u = (t - lo) / dt;
                                let w = u - k as f64;
                                let linear = g.r[k] * (1.0 - w) + g.r[k + 1] * w;
                                let expected = oracle(t - t0e);
                                error = error.max((f0 * g.at(t) - expected).abs());
                                linear_error = linear_error.max((f0 * linear - expected).abs());
                            }
                        }
                        maxima[grid_kind][0] = maxima[grid_kind][0].max(linear_error);
                        maxima[grid_kind][1] = maxima[grid_kind][1].max(error);
                        let fraction = if grid_kind == 0 { 0.1 } else { 0.4 };
                        assert!(
                            error < fraction * linear_error + 2e-5,
                            "v={v} d={d} f0={f0} dt={dt} phase={phase} t0={t0e}: interpolation {error:.6} Hz, linear {linear_error:.6} Hz"
                        );
                    }
                }
            }
        }
        // Even at the top of the tone bank, the full-grid numerical error stays below
        // one eighth of the existing 0.2%-of-carrier model-error floor.
        assert!(maxima[0][1] < 0.275, "{maxima:?}");
        eprintln!(
            "fractional Doppler grids [linear, interpolated] Hz: fine {:?}, quick {:?}",
            maxima[0], maxima[1]
        );
    }

    #[test]
    fn ratio_grid_interpolation_preserves_support_and_local_bounds() {
        let polynomial = |t: f64| 1.2 - 0.02 * t + 0.0004 * t * t * t;
        let g =
            RatioGrid::from_samples(-2.0, 1.0, (-2..=4).map(|k| polynomial(k as f64)).collect());
        for t in [-0.87, -0.33, 0.15, 0.72, 1.63] {
            assert!((g.at(t) - polynomial(t)).abs() < 1e-13);
        }
        for values in [
            [f64::NAN, 1.2, 1.0, 0.9],
            [1.3, 1.2, 1.0, f64::NAN],
            [1.3, 1.2, 1.0, 8.0],
            [0.2, 1.2, 1.0, 0.9],
            [1.3, 1.2, 1.2, 0.9],
        ] {
            let g = RatioGrid::from_samples(0.0, 1.0, values.to_vec());
            for k in 0..100 {
                let t = 1.0 + k as f64 / 100.0;
                let r = g.at(t);
                assert!(r >= values[1].min(values[2]) && r <= values[1].max(values[2]));
            }
        }
        let hole = RatioGrid::from_samples(0.0, 1.0, vec![1.3, 1.2, f64::NAN, 1.0, 0.9]);
        for t in [
            1.0,
            1.3,
            1.9,
            2.0,
            2.4,
            2.9,
            -0.1,
            4.0,
            f64::NAN,
            f64::INFINITY,
            1e300,
        ] {
            assert!(hole.at(t).is_nan(), "unsupported t={t}");
        }
        assert_eq!(hole.at(3.5), 0.95);
    }

    #[test]
    fn ratio_grid_preserves_short_support_and_linear_stretches() {
        for r in [vec![], vec![1.0]] {
            let g = RatioGrid::from_samples(0.0, 0.2, r);
            for t in [-0.1, 0.0, 0.05, 0.2] {
                assert!(g.at(t).is_nan(), "a bracket is required at {t}");
            }
        }
        // Both boundary intervals and prepared interior intervals must reproduce
        // the same affine curve, even for a descending or completely flat pass.
        for n in [2, 3, 7] {
            for slope in [-0.02, 0.0, 0.02] {
                let g = RatioGrid::from_samples(
                    1000.0,
                    0.2,
                    (0..n).map(|k| 1.0 + slope * k as f64 * 0.2).collect(),
                );
                for k in 0..100 {
                    let t = 1000.0 + (n - 1) as f64 * 0.2 * k as f64 / 100.0;
                    assert!((g.at(t) - (1.0 + slope * (t - 1000.0))).abs() < 1e-14);
                }
            }
        }
    }

    #[test]
    fn a_ratio_grid_matches_independent_solves_and_skips_sample_gaps() {
        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let mut tr = straight_track(
            &enu,
            [0.0, 3000.0, 1200.0],
            [130.0, 0.0, 0.0],
            1000.0,
            600.0,
            1400.0,
            20.0,
        );
        // a 120 s hole in the samples, over the 60 s allowed below
        let keep: Vec<usize> = (0..tr.t.len())
            .filter(|&k| !(tr.t[k] > 900.0 && tr.t[k] < 1020.0))
            .collect();
        tr.pos = keep.iter().map(|&k| tr.pos[k]).collect();
        tr.vel = keep.iter().map(|&k| tr.vel[k]).collect();
        tr.t = keep.iter().map(|&k| tr.t[k]).collect();
        let x = enu.to_ecef([0.0, 0.0, 0.0]);
        let m = Prop {
            c: 343.0,
            w: enu.vec_to_ecef([20.0, -15.0, 0.0]),
        };
        let (lo, dt) = (500.0, 0.2);
        let g = RatioGrid::build(&tr, x, &m, lo, 1500.0, dt, 60.0);
        let (mut solved, mut refused) = (0, 0);
        for (k, &ratio) in g.r.iter().enumerate() {
            let tu = lo + k as f64 * dt;
            let cold = tr
                .solve_emission_p(tu, x, &m, None)
                .filter(|c| tr.gap_at(c.0) <= 60.0);
            match cold {
                Some(c) => {
                    assert!((ratio - c.2).abs() < 1e-5, "t={tu}: {ratio} vs {}", c.2);
                    solved += 1;
                }
                None => {
                    assert!(ratio.is_nan(), "t={tu}: {ratio}");
                    refused += 1;
                }
            }
        }
        // the hole and both ends of the track
        assert!(
            solved > 2000 && refused > 1000,
            "{solved} solved, {refused} refused"
        );
    }

    // The original unscreened loop is an exact oracle for the entire grid, including
    // warm starts, support holes and interpolation coefficients.
    fn unscreened_ratio_grid(
        tr: &TrackModel,
        x: V3,
        m: &Prop,
        lo: f64,
        hi: f64,
        dt: f64,
        max_gap: f64,
    ) -> RatioGrid {
        let n = (((hi - lo) / dt).ceil() as usize + 1).max(2);
        let mut r = Vec::with_capacity(n);
        let mut warm: Option<f64> = None;
        let mut hint = 0;
        for k in 0..n {
            let tu = lo + k as f64 * dt;
            match tr.solve_emission_sweep(tu, x, m, warm, &mut hint, RATIO_GRID_TOL_S) {
                Some((te, _, ratio)) if tr.gap_of(hint) <= max_gap => {
                    warm = Some(te);
                    r.push(ratio);
                }
                _ => {
                    warm = None;
                    r.push(f64::NAN);
                }
            }
        }
        RatioGrid::from_samples(lo, dt, r)
    }

    fn assert_identical_ratio_grids(actual: &RatioGrid, expected: &RatioGrid) {
        assert_eq!(actual.t0.to_bits(), expected.t0.to_bits());
        assert_eq!(actual.dt.to_bits(), expected.dt.to_bits());
        assert_eq!(actual.r.len(), expected.r.len());
        assert_eq!(actual.cubic.len(), expected.cubic.len());
        for (i, (&a, &b)) in actual.r.iter().zip(&expected.r).enumerate() {
            assert_eq!(a.to_bits(), b.to_bits(), "ratio node {i}: {a} vs {b}");
        }
        for (i, (a, b)) in actual.cubic.iter().zip(&expected.cubic).enumerate() {
            for k in 0..2 {
                assert_eq!(a[k].to_bits(), b[k].to_bits(), "cubic interval {i}, order {k}");
            }
            let t = actual.t0 + (i as f64 + 0.37) * actual.dt;
            assert_eq!(
                actual.at(t).to_bits(),
                expected.at(t).to_bits(),
                "interpolation at {t}"
            );
        }
    }

    #[test]
    fn ratio_grid_support_clipping_preserves_every_sample_and_interpolation() {
        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let x = enu.to_ecef([0.0; 3]);
        for epoch in [0.0, 1_788_895_000.0] {
            for gap in [false, true] {
                let mut tr = straight_track(
                    &enu,
                    [0.0, 3000.0, 1200.0],
                    [130.0, 0.0, 0.0],
                    epoch + 140.0,
                    epoch + 80.0,
                    epoch + 200.0,
                    10.0,
                );
                if gap {
                    let keep: Vec<usize> = (0..tr.t.len())
                        .filter(|&k| !(tr.t[k] > epoch + 110.0 && tr.t[k] < epoch + 180.0))
                        .collect();
                    tr.pos = keep.iter().map(|&k| tr.pos[k]).collect();
                    tr.vel = keep.iter().map(|&k| tr.vel[k]).collect();
                    tr.t = keep.iter().map(|&k| tr.t[k]).collect();
                }
                for wind in [[0.0; 3], [20.0, -15.0, 0.0], [-35.0, 28.0, 0.0]] {
                    let m = Prop {
                        c: 343.0,
                        w: enu.vec_to_ecef(wind),
                    };
                    let (lo, hi, dt) = (epoch - 400.0, epoch + 500.0, 0.5);
                    let expected = unscreened_ratio_grid(&tr, x, &m, lo, hi, dt, 45.0);
                    let actual = RatioGrid::build(&tr, x, &m, lo, hi, dt, 45.0);
                    assert_identical_ratio_grids(&actual, &expected);
                    assert!(actual.r.iter().filter(|r| r.is_finite()).count() > 30);
                    // These wide scans are mostly outside the clipped track's
                    // arrival support. Every certified skipped solve was absent
                    // in the original grid, including both sides of the track.
                    let earliest = (tr.t0() - EMISSION_RESIDUAL_S).next_down();
                    let latest = ((tr.t1() + tr.bounds().unwrap().max_travel_s(x, &m).unwrap())
                        .next_up()
                        + EMISSION_RESIDUAL_S)
                        .next_up();
                    let mut skipped = 0;
                    for (k, r) in expected.r.iter().enumerate() {
                        let t = lo + k as f64 * dt;
                        if t < earliest || t > latest {
                            assert!(r.is_nan(), "certified unsupported arrival {t}");
                            skipped += 1;
                        }
                    }
                    assert!(skipped > expected.r.len() / 2);
                    assert!(
                        latest < hi - 50.0,
                        "the trailing support also prunes: {latest} >= {hi}"
                    );
                }
            }
        }
    }

    #[test]
    fn ratio_grid_support_clipping_keeps_uncertain_and_fully_covered_grids() {
        let enu = Enu::new(40.876466, -73.524951, 0.0);
        let tr = straight_track(
            &enu,
            [0.0, 3000.0, 1200.0],
            [130.0, 0.0, 0.0],
            1000.0,
            920.0,
            1080.0,
            10.0,
        );
        let m = Prop {
            c: 343.0,
            w: enu.vec_to_ecef([20.0, -15.0, 0.0]),
        };
        // Inside the ECEF hull, wind cannot certify the negative-root denominator.
        // The ordinary solver still handles every possible received time.
        let x = tr.pos_at(1000.0);
        assert!(tr.bounds().unwrap().max_travel_s(x, &m).is_none());
        let expected = unscreened_ratio_grid(&tr, x, &m, 800.0, 1200.0, 0.2, 60.0);
        let actual = RatioGrid::build(&tr, x, &m, 800.0, 1200.0, 0.2, 60.0);
        assert_identical_ratio_grids(&actual, &expected);
        // An ordinary interior grid requires no hull traversal or upper screening.
        let x = enu.to_ecef([0.0; 3]);
        let expected = unscreened_ratio_grid(&tr, x, &m, 990.0, 1030.0, 0.2, 60.0);
        let actual = RatioGrid::build(&tr, x, &m, 990.0, 1030.0, 0.2, 60.0);
        assert_identical_ratio_grids(&actual, &expected);
        assert!(actual.r.iter().all(|r| r.is_finite()));
        // Prop rejects invalid media before its calm-air division; even with
        // no upper bound they cannot produce an arrival before emission.
        for m in [
            Prop::still(-343.0),
            Prop::still(0.0),
            Prop::still(f64::NAN),
            Prop {
                c: 343.0,
                w: [343.0, 0.0, 0.0],
            },
            Prop {
                c: 343.0,
                w: [400.0, 0.0, 0.0],
            },
        ] {
            let expected = unscreened_ratio_grid(&tr, x, &m, 800.0, 1200.0, 0.2, 60.0);
            let actual = RatioGrid::build(&tr, x, &m, 800.0, 1200.0, 0.2, 60.0);
            assert_identical_ratio_grids(&actual, &expected);
            assert!(actual.r.iter().all(|r| r.is_nan()));
        }
    }

    #[test]
    fn budget_scales_with_memory_up_to_32_gib() {
        let ceiling = (57_266_230, 171_798_691);
        assert_eq!(hyp_budget(None), ceiling);
        // A bigger machine runs the same search as a 32 GiB one, so a result can be repeated on
        // either. Below that the budget still falls with RAM.
        for bytes in [32 << 30, (32 << 30) + 1, 33 << 30, 256 << 30, u64::MAX] {
            assert_eq!(hyp_budget(Some(bytes)), ceiling, "{bytes} bytes");
        }
        assert_eq!(hyp_budget(Some(16 << 30)), (28_633_115, 85_899_345));
        assert_eq!(std::mem::size_of::<Hyp>(), 20);
        for bytes in [512 << 20, 2 << 30, 8 << 30, 32 << 30] {
            let (per, total) = hyp_budget(Some(bytes));
            assert!(per > 0 && per <= total);
            assert!(
                total as u64 * 20 <= bytes / 10,
                "{bytes} bytes: {total} hypotheses"
            );
        }
        assert_eq!(hyp_budget(Some(0)), (1, 1));
    }

    #[test]
    fn hypothesis_builder_preserves_cloud_and_chance_sample() {
        let sizes = [(0, 1023), (3, 2049), (17, 3077)];
        let cap = sizes.iter().map(|&(_, n)| n).sum();
        let total = AtomicUsize::new(0);
        for (track, n) in sizes {
            let expected: Vec<Hyp> = (0..n)
                .map(|k| Hyp {
                    trk: track as u32,
                    t_e: k as f32,
                    e: 2.0 * k as f32,
                    n: -(k as f32),
                    t_s: 0.5 * k as f32,
                })
                .collect();
            let mut builder = HypBuilder::new(cap);
            for &h in &expected {
                builder.push(h, track, cap, &total);
            }
            let (stored, count, sample) = builder.finish(cap, &total);
            let bits = |h: &Hyp| {
                (
                    h.trk,
                    h.t_e.to_bits(),
                    h.e.to_bits(),
                    h.n.to_bits(),
                    h.t_s.to_bits(),
                )
            };
            assert_eq!(count, n);
            assert_eq!(
                stored.iter().map(bits).collect::<Vec<_>>(),
                expected.iter().map(bits).collect::<Vec<_>>()
            );
            let old_sample: Vec<_> = expected
                .iter()
                .enumerate()
                .filter(|(k, _)| mix(track as u64, *k as u64).is_multiple_of(1024))
                .map(|(_, h)| bits(h))
                .collect();
            assert_eq!(sample.iter().map(bits).collect::<Vec<_>>(), old_sample);
        }
        assert_eq!(total.load(Ordering::Relaxed), cap);
    }

    #[test]
    fn hypothesis_builder_drops_large_clouds_before_track_completion() {
        for cap in [0, 1500, 3000] {
            let total = AtomicUsize::new(0);
            let mut builders = [HypBuilder::new(cap), HypBuilder::new(cap)];
            // Interleave workers to exercise the shared event budget, including
            // a zero-budget confirmer. The exact count and chance sample survive.
            for k in 0..20_000 {
                for (track, builder) in builders.iter_mut().enumerate() {
                    builder.push(
                        Hyp {
                            trk: track as u32,
                            t_e: k as f32,
                            e: 0.0,
                            n: 0.0,
                            t_s: 0.0,
                        },
                        track,
                        cap,
                        &total,
                    );
                }
                let retained: usize = builders.iter().map(|b| b.stored.len()).sum();
                assert!(retained <= cap + builders.len() * (HypBuilder::BATCH - 1));
                if cap == 0 || k > cap + 2 * HypBuilder::BATCH {
                    assert!(builders.iter().all(|b| b.stored.capacity() == 0));
                }
            }
            for (track, builder) in builders.into_iter().enumerate() {
                let (stored, count, sample) = builder.finish(cap, &total);
                assert!(stored.is_empty());
                assert_eq!(count, 20_000);
                let expected: Vec<f32> = (0..20_000)
                    .filter(|&k| mix(track as u64, k).is_multiple_of(1024))
                    .map(|k| k as f32)
                    .collect();
                assert_eq!(sample.iter().map(|h| h.t_e).collect::<Vec<_>>(), expected);
            }
            assert_eq!(total.load(Ordering::Relaxed), 40_000);
        }
    }

    #[test]
    fn null_tail_extends_beyond_samples() {
        assert!((normal_cdf(0.0) - 0.5).abs() < 1e-7);
        assert!((normal_cdf(-1.6449) - 0.05).abs() < 1e-4);
        assert!((normal_cdf(-3.0) - 0.001_349_9).abs() < 1e-6);
        let chi_null: Vec<f64> = (0..400).map(|k| 5.0 + 0.1 * k as f64).collect();
        let nl = EventNull {
            chi_null_p05: chi_null[19],
            chi_null_median: chi_null[199],
            n_null: 400,
            chi_null,
            ..Default::default()
        };
        let (a, b, c) = (nl.trace_nats(30.0), nl.trace_nats(6.0), nl.trace_nats(1.0));
        assert!(
            a < 0.5 && b > 2.5 && c > b + 3.0 && c <= 25.0,
            "{a} {b} {c}"
        );
    }

    /// A narrow null (median 8.88, 5 % quantile 6.56, n 315: the shape that gave one chance match
    /// 25 trace nats) reaches ln(n+1) + NULL_TAIL_EXTRA_NATS and no further. Inside the sample the
    /// empirical value stands, and the tail still rises toward the cap.
    #[test]
    fn null_tail_reaches_three_orders_past_the_sample_and_no_further() {
        let chi_null: Vec<f64> = (0..315).map(|k| 6.0 + 0.02 * k as f64).collect();
        let nl = EventNull {
            chi_null_p05: 6.56,
            chi_null_median: 8.88,
            n_null: 315,
            chi_null,
            ..Default::default()
        };
        let reach = (316.0f64).ln() + NULL_TAIL_EXTRA_NATS;
        assert!((NULL_TAIL_EXTRA_NATS - 1000.0f64.ln()).abs() < 1e-12);
        let far = nl.trace_nats(1.05);
        assert!((far - reach).abs() < 1e-9, "{far} {reach}");
        let (mu, sd) = (8.88f64.ln(), (8.88f64.ln() - 6.56f64.ln()) / 1.6449);
        let fitted = -normal_cdf((1.05f64.ln() - mu) / sd).max(1e-300).ln();
        assert!(fitted > 25.0, "the fitted tail alone would give {fitted}");
        let k = 100;
        let inside = nl.trace_nats(nl.chi_null[k]);
        assert!(
            (inside + ((k as f64 + 1.5) / 316.0).ln()).abs() < 1e-9,
            "{inside}"
        );
        let near = nl.trace_nats(6.2);
        assert!(near < far && near > 0.0, "{near} {far}");
    }

    #[test]
    fn two_synthetic_flyovers_locate_the_observer() {
        locate_two(fdop_types::atmo::Medium::still(343.0));
    }

    #[test]
    fn two_synthetic_flyovers_in_wind_locate_the_observer() {
        locate_two(fdop_types::atmo::Medium {
            c: 339.0,
            wind_e: 7.0,
            wind_n: -5.0,
        });
    }

    #[test]
    fn tonal_jet_tracks_seed_and_locate_only_when_enabled() {
        let medium = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(medium);
        case.p.start_lo = case.t_s - 5.0;
        case.p.start_hi = case.t_s + 5.0;
        case.p.region = BBox::new(
            case.obs.0 - 0.02,
            case.obs.1 - 0.03,
            case.obs.0 + 0.02,
            case.obs.1 + 0.03,
        );
        for tr in &mut case.tracks {
            tr.engine = fdop_types::engine::EngineClass::Jet;
            tr.typ = "C25B".into();
        }
        let excluded = run_case(&case, medium);
        assert!(excluded.candidates.is_empty());
        assert!(
            excluded
                .funnel
                .hypotheses
                .iter()
                .all(|(_, n)| *n == Some(0))
        );

        case.p.tonal_only = false;
        let included = run_case(&case, medium);
        let top = included
            .candidates
            .first()
            .expect("tonal jets must be eligible to seed the pair join");
        assert!(
            included.funnel.truncated.is_empty(),
            "{:?}",
            included.funnel
        );
        assert!(haversine_m(top.lat, top.lon, case.obs.0, case.obs.1) < 60.0);
        assert!((top.t_start_utc - case.t_s).abs() < 1.0);
        for (event, flight) in [("e1", "A"), ("e2", "B")] {
            let found = top.events.iter().find(|m| m.event == event).unwrap();
            assert_eq!(found.flight, flight);
            assert_eq!(found.engine, "jet");
        }

        // An excluded leading track must not renumber the retained tracks' hypotheses.
        // Its geometry duplicates A, making an accidental index shift observable.
        for tr in &mut case.tracks[..2] {
            tr.engine = fdop_types::engine::EngineClass::Turboprop;
            tr.typ = "PC12".into();
        }
        let mut jet = case.tracks[0].clone();
        jet.engine = fdop_types::engine::EngineClass::Jet;
        jet.typ = "C25B".into();
        jet.key = "excluded-jet".into();
        case.tracks.insert(0, jet);
        case.p.tonal_only = true;
        let ordinary = run_case(&case, medium);
        let top = ordinary.candidates.first().unwrap();
        assert!(ordinary.funnel.truncated.is_empty());
        assert!(haversine_m(top.lat, top.lon, case.obs.0, case.obs.1) < 60.0);
        assert!((top.t_start_utc - case.t_s).abs() < 1.0);
        for (event, flight) in [("e1", "A"), ("e2", "B")] {
            let found = top.events.iter().find(|m| m.event == event).unwrap();
            assert_eq!(found.flight, flight);
            assert_eq!(found.engine, "turboprop");
        }
        assert!(top.trk.iter().all(|&(_, ti)| ti == 1 || ti == 2));
    }

    /// Two synthetic flyovers of an observer (flights A and B) plus a parallel decoy (D1).
    struct TwoCase {
        tracks: Vec<TrackModel>,
        events: Vec<SearchEvent>,
        p: SearchParams,
        t_s: f64,
        obs: (f64, f64),
    }

    fn two_flyover_case(med: fdop_types::atmo::Medium) -> TwoCase {
        let c = 343.0;
        let (lat0, lon0) = (40.8765, -73.5250);
        let enu = Enu::new(lat0, lon0, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let t_s = 1_788_895_000.0;
        // flight A: eastbound, 5 km north, 1500 m, CPA at t_s+1000; flight B: northbound, 2.5 km east
        let a = straight_track(
            &enu,
            [0.0, 5000.0, 1500.0],
            [137.0, 0.0, 0.0],
            t_s + 1000.0,
            t_s + 400.0,
            t_s + 1600.0,
            5.0,
        );
        let mut b = straight_track(
            &enu,
            [2500.0, 0.0, 900.0],
            [0.0, 104.0, 0.0],
            t_s + 1900.0,
            t_s + 1300.0,
            t_s + 2500.0,
            5.0,
        );
        b.key = "B".into();
        let mut a = a;
        a.key = "A".into();
        // decoys: parallel tracks offset in time/space
        let mut d1 = straight_track(
            &enu,
            [0.0, -9000.0, 1500.0],
            [130.0, 0.0, 0.0],
            t_s + 1500.0,
            t_s + 900.0,
            t_s + 2100.0,
            5.0,
        );
        d1.key = "D1".into();
        let tracks = vec![a.clone(), b.clone(), d1];
        let prop = Prop::from_medium(&med, &enu);
        let e1 = synth_event("e1", &a, x, t_s, 112.7, c, t_s + 1000.0, &prop);
        let e2 = synth_event("e2", &b, x, t_s, 129.5, c, t_s + 1900.0, &prop);
        let region = BBox::new(lat0 - 0.15, lon0 - 0.2, lat0 + 0.15, lon0 + 0.2);
        let mut p = SearchParams::new(t_s - 3600.0, t_s + 3600.0, 3000.0, region);
        p.refine_half_m = 400.0;
        TwoCase {
            tracks,
            events: vec![e1, e2],
            p,
            t_s,
            obs: (lat0, lon0),
        }
    }

    fn run_case(case: &TwoCase, med: fdop_types::atmo::Medium) -> SearchResult {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let inp = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: vec![],
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        run(&inp, &case.p, &|_s| {})
    }

    fn compact_fine_grid_case(start: f64, reflected: bool) -> TwoCase {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = observer(lat, lon, &FlatElevation(0.0)).x;
        let prop = Prop::still(343.0);
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        let sign = if reflected { -1.0 } else { 1.0 };
        for (key, position, velocity, when, tone) in [
            ("A", [0.0, 250.0, 150.0], [88.0, 0.0, 0.0], 120.0, 112.7),
            ("B", [250.0, 0.0, 150.0], [0.0, 95.0, 0.0], 360.0, 149.3),
        ] {
            let mut track = straight_track(
                &enu,
                [sign * position[0], sign * position[1], position[2]],
                [sign * velocity[0], sign * velocity[1], velocity[2]],
                start + when,
                start - 200.0,
                start + 800.0,
                5.0,
            );
            track.key = key.into();
            let mut event = synth_event(key, &track, x, start, tone, prop.c, start + when, &prop);
            // A complete short ridge has ten seconds on each side and at least the
            // measurement gate's eighty observations. Keep the physical retarded samples
            // and the usual 0.2% model-error floor; neither gate nor noise is relaxed.
            let points: Vec<_> = event
                .tr_t
                .iter()
                .copied()
                .zip(event.tr_f.iter().copied())
                .filter(|&(t, _)| (t - event.t_rec).abs() <= 10.0)
                .collect();
            (event.tr_t, event.tr_f) = points.into_iter().unzip();
            assert!(event.tr_t.len() >= 80);
            assert!(event.t_rec - event.tr_t[0] > 8.0);
            assert!(event.tr_t.last().unwrap() - event.t_rec > 8.0);
            (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
            event.sigma_hz = 0.002 * event.f0;
            let cpa = track.cpa_nearest_time(x, start + when, 30.0).unwrap();
            assert!(cpa.d > 250.0);
            assert!(gates_ok(&event, &cpa, &prop, 0.0));
            tracks.push(track);
            events.push(event);
        }
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        // This 120 m region contains the observer, but the short-pass intersection
        // lies between the fine grid's 100 m samples. Its centre is 50 m away in both
        // axes, and the only regular in-region fine point does not fit both ridges.
        let (low, high) = if reflected {
            (-110.0, 10.0)
        } else {
            (-10.0, 110.0)
        };
        let mut p = SearchParams::new(
            start,
            start,
            600.0,
            BBox::new(
                lat + low / mlat,
                lon + low / mlon,
                lat + high / mlat,
                lon + high / mlon,
            ),
        );
        p.refine_half_m = 100.0;
        TwoCase {
            tracks,
            events,
            p,
            t_s: start,
            obs: (lat, lon),
        }
    }

    #[test]
    fn compact_flyovers_survive_between_fine_grid_points() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (start, reflected) in [(0.0, false), (1_788_895_000.0, true)] {
            let case = compact_fine_grid_case(start, reflected);
            let assignments = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            let truth = eval_point(
                &observer(case.obs.0, case.obs.1, &dem),
                &assignments,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                true,
                false,
            )
            .expect("both physical traces must pass at the actual observer");
            assert!(truth.chis.iter().all(|fit| fit.chi < 0.1 && fit.cov == 1.0));
            let inp = SearchInputs {
                heard_times: case.events.iter().map(|event| event.t_rec).collect(),
                events: case.events.clone(),
                tracks: &case.tracks,
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let result = run(&inp, &case.p, &|line| eprintln!("{line}"));
            let top = result.candidates.first().unwrap_or_else(|| {
                panic!(
                    "short physical pair was lost between fine nodes: {:?}",
                    result.funnel
                )
            });
            let error = haversine_m(case.obs.0, case.obs.1, top.lat, top.lon);
            eprintln!(
                "compact grid start={start} reflected={reflected}: error={error:.6} clock={:.6}, {:?}",
                top.t_start_utc - start,
                result.funnel
            );
            assert!(error < 5.0);
            assert!((top.t_start_utc - start).abs() < 0.05);
            for key in ["A", "B"] {
                assert!(top.events.iter().any(|event| event.event == key
                    && event.flight == key
                    && event.core
                    && event.chi < 0.1
                    && event.coverage == 1.0));
            }
            assert!(result.funnel.truncated.is_empty());
            assert!(result.refine.is_some());

            let no_fine = SearchParams {
                max_fine: 0,
                ..case.p.clone()
            };
            let cut = run(&inp, &no_fine, &|_| {});
            assert!(cut.candidates.is_empty());
            assert_eq!(cut.funnel.fine_scored, 0);
            assert!(
                cut.funnel
                    .truncated
                    .iter()
                    .any(|cut| cut.starts_with("fine:"))
            );
            assert!(!cut.margin_passes(3.0));
        }
    }

    #[test]
    fn fine_geometry_between_grid_nodes_retains_the_physical_pair() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (start, reflected) in [(0.0, false), (1_788_895_000.0, true)] {
            let case = compact_fine_grid_case(start, reflected);
            let frame = Frame::new(&case.p.region);
            let local = Enu::new(case.obs.0, case.obs.1, 0.0);
            let offset = if reflected { -75.0 } else { 75.0 };
            let (lat, lon, _) = local.to_geodetic([offset, offset, 0.0]);
            let (e, n) = frame.en(lat, lon);
            let seed = Joined {
                ei: 0,
                ej: 1,
                ti: 0,
                tj: 1,
                te_i: start + 120.0,
                te_j: start + 360.0,
                e,
                n,
                t_s: start,
            };
            let assignments = [(0, 0, seed.te_i), (1, 1, seed.te_j)];
            // The ordinary quick check accepts this joined location, but every
            // in-region 100 m fine node is outside a measured distance interval.
            // The intervals retain the usual [d/1.25, d*1.25] synthetic-fit floor.
            let quick = eval_point(
                &observer(lat, lon, &dem),
                &assignments,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                true,
                true,
            )
            .expect("the physical pair's joined seed must reach the fine stage");
            assert!(quick.chis.iter().all(|fit| fit.chi <= case.p.quick_chi));
            let mut nodes = 0;
            for (lat, lon, _, _) in local_grid(lat, lon, case.p.fine_half_m, case.p.fine_step_m) {
                if !case.p.region.contains(lat, lon) {
                    continue;
                }
                nodes += 1;
                assert!(
                    eval_point(
                        &observer(lat, lon, &dem),
                        &assignments,
                        &case.events,
                        &case.tracks,
                        &case.p,
                        &atmo,
                        true,
                        true,
                        false,
                    )
                    .is_none()
                );
            }
            assert_eq!(nodes, 1);
            let inp = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: vec![],
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let answer = fine_candidate(&seed, &frame, &case.events, &inp, &case.p, &[])
                .expect("a valid pair between fine-grid geometry gates must remain searchable");
            let error = haversine_m(case.obs.0, case.obs.1, answer.lat, answer.lon);
            eprintln!(
                "geometry subcell start={start} reflected={reflected}: error={error:.6}, clock={:.6}",
                answer.t_start_utc - start
            );
            assert!(error < 2.0);
            assert!((answer.t_start_utc - start).abs() < 0.05);
            for key in ["A", "B"] {
                assert!(answer.events.iter().any(|matched| matched.event == key
                    && matched.flight == key
                    && matched.chi < 0.1
                    && matched.coverage == 1.0));
            }
        }
    }

    #[test]
    fn rejected_range_island_cannot_hide_a_valid_subcell_pair() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (start, reflected) in [(0.0, false), (1_788_895_000.0, true)] {
            let mut case = compact_fine_grid_case(start, reflected);
            let sign = if reflected { -1.0 } else { 1.0 };
            let original_region = case.p.region;
            let local = Enu::new(case.obs.0, case.obs.1, 0.0);
            let (mlat, mlon) = fdop_types::geo::m_per_deg(case.obs.0);
            let (low, high) = if reflected {
                (-510.0, 10.0)
            } else {
                (-10.0, 510.0)
            };
            case.p.region = BBox::new(
                case.obs.0 + low / mlat,
                case.obs.1 + low / mlon,
                case.obs.0 + high / mlat,
                case.obs.1 + high / mlon,
            );
            for event in &mut case.events {
                event.t_tol = 20.0;
            }
            let frame = Frame::new(&case.p.region);
            let (lat, lon, _) = local.to_geodetic([sign * 75.0, sign * 75.0, 0.0]);
            let (e, n) = frame.en(lat, lon);
            let seed = Joined {
                ei: 0,
                ej: 1,
                ti: 0,
                tj: 1,
                te_i: start + 120.0,
                te_j: start + 360.0,
                e,
                n,
                t_s: start,
            };
            let assign = [(0, 0, seed.te_i), (1, 1, seed.te_j)];
            let evaluate = |lat, lon, quick| {
                eval_point_weighted(
                    &observer(lat, lon, &dem),
                    &assign,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    case.p.region.contains(lat, lon),
                    PointGates::All,
                    quick,
                    None,
                    true,
                )
            };
            let quick = evaluate(lat, lon, true).expect("the joined seed reaches the fine stage");
            assert!(quick.chis.iter().all(|fit| fit.chi <= case.p.quick_chi));
            let truth = evaluate(case.obs.0, case.obs.1, false)
                .expect("the actual observer retains both complete physical traces");
            assert!(truth.chis.iter().all(|fit| fit.chi < 0.1 && fit.cov == 1.0));
            // Both distance annuli also intersect on the far side of the aircraft.
            // That island passes geometry but fails the observed traces at the fixed
            // clock. It must not suppress recovery from the original joined seed.
            let mut rejected = 0;
            for (lat, lon, _, _) in local_grid(lat, lon, case.p.fine_half_m, case.p.fine_step_m) {
                if let Some(point) = evaluate(lat, lon, false) {
                    assert!(point.total.is_finite());
                    assert!(!fine_trace_fits(&point.chis, case.p.kappa));
                    rejected += 1;
                }
            }
            assert!(
                rejected > 0,
                "the ordinary grid must retain a rejected range island"
            );
            let inp = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: vec![],
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let narrow = SearchParams {
                region: original_region,
                ..case.p.clone()
            };
            assert!(
                fine_candidate(&seed, &frame, &case.events, &inp, &narrow, &[]).is_some(),
                "the same joined seed must already work before the range island enters the region"
            );
            let answer = fine_candidate(&seed, &frame, &case.events, &inp, &case.p, &[])
                .expect("a rejected range island cannot hide a valid two-aircraft location");
            let error = haversine_m(case.obs.0, case.obs.1, answer.lat, answer.lon);
            eprintln!("range island start={start} reflected={reflected}: error={error:.6} m");
            assert!(error < 2.0);
            assert!((answer.t_start_utc - start).abs() < 0.05);
            for key in ["A", "B"] {
                assert!(answer.events.iter().any(|matched| matched.event == key
                    && matched.flight == key
                    && matched.chi < 0.1
                    && matched.coverage == 1.0));
            }
        }
    }

    #[test]
    fn fine_terrain_recovery_uses_a_supported_neighbor_when_the_center_is_rejected() {
        struct Hillside {
            enu: Enu,
            sign: f64,
        }
        impl Elevation for Hillside {
            fn elev_m(&self, lat: f64, lon: f64) -> f64 {
                let p = self.enu.from_geodetic(lat, lon, 0.0);
                let slope = self.sign * (p[0] + p[1]);
                slope + slope.min(0.0)
            }
            fn describe(&self) -> String {
                "synthetic hillside".into()
            }
        }

        let coarse = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (start, reflected) in [(0.0, false), (1_788_895_000.0, true)] {
            let mut case = compact_fine_grid_case(start, reflected);
            let sign = if reflected { -1.0 } else { 1.0 };
            let fine = Hillside {
                enu: Enu::new(case.obs.0, case.obs.1, 0.0),
                sign,
            };
            let (mlat, mlon) = fdop_types::geo::m_per_deg(case.obs.0);
            let (low, high) = if reflected {
                (-110.0, 50.0)
            } else {
                (-50.0, 110.0)
            };
            case.p.region = BBox::new(
                case.obs.0 + low / mlat,
                case.obs.1 + low / mlon,
                case.obs.0 + high / mlat,
                case.obs.1 + high / mlon,
            );
            // Preserve the exported [d/1.25, d*1.25] generous range floor. The
            // downhill corner is outside it but inside the 12% proposal envelope.
            let frame = Frame::new(&case.p.region);
            let (lat, lon, _) = fine.enu.to_geodetic([sign * 75.0, sign * 75.0, 0.0]);
            let (e, n) = frame.en(lat, lon);
            let seed = Joined {
                ei: 0,
                ej: 1,
                ti: 0,
                tj: 1,
                te_i: start + 120.0,
                te_j: start + 360.0,
                e,
                n,
                t_s: start,
            };
            let assign = [(0, 0, seed.te_i), (1, 1, seed.te_j)];
            let evaluate = |lat, lon, dem: &dyn Elevation, gates, quick| {
                eval_point_weighted(
                    &observer(lat, lon, dem),
                    &assign,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    case.p.region.contains(lat, lon),
                    gates,
                    quick,
                    None,
                    true,
                )
            };
            let quick = evaluate(lat, lon, &coarse, PointGates::All, true)
                .expect("the original coarse seed must pass the quick check");
            assert!(quick.chis.iter().all(|fit| fit.chi <= case.p.quick_chi));
            assert!(evaluate(lat, lon, &fine, PointGates::QuickGeometry, false).is_none());
            let truth = evaluate(case.obs.0, case.obs.1, &fine, PointGates::All, false)
                .expect("the observed pair must fit the actual hillside observer");
            assert!(truth.chis.iter().all(|fit| fit.chi < 0.1 && fit.cov == 1.0));
            let mut relaxed_nodes = 0;
            for (lat, lon, _, _) in local_grid(lat, lon, case.p.fine_half_m, case.p.fine_step_m) {
                assert!(evaluate(lat, lon, &fine, PointGates::All, false).is_none());
                relaxed_nodes +=
                    evaluate(lat, lon, &fine, PointGates::QuickGeometry, false).is_some() as usize;
            }
            assert!(
                relaxed_nodes > 0,
                "a neighboring node must supply a recovery seed"
            );
            let inp = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: vec![],
                coarse_dem: &coarse,
                fine_dem: &fine,
                atmo: &atmo,
            };
            let answer = fine_candidate(&seed, &frame, &case.events, &inp, &case.p, &[]).expect(
                "a rejected fine-terrain center must not hide a supported neighboring pair",
            );
            let error = haversine_m(case.obs.0, case.obs.1, answer.lat, answer.lon);
            assert!(
                error < 2.0,
                "start={start}, reflected={reflected}, error={error} m"
            );
            assert!((answer.t_start_utc - start).abs() < 0.05);
            for key in ["A", "B"] {
                assert!(answer.events.iter().any(|matched| matched.event == key
                    && matched.flight == key
                    && matched.chi < 0.1
                    && matched.coverage == 1.0));
            }
            // Every relaxed node can be unavailable, or the real subcell can be
            // excluded by the requested region/clock. None permits a new answer.
            let unavailable = FlatElevation(1000.0);
            for condition in ["terrain", "region", "clock"] {
                let mut restricted = case.p.clone();
                if condition == "region" {
                    restricted.region = BBox::new(
                        lat - 5.0 / mlat,
                        lon - 5.0 / mlon,
                        lat + 5.0 / mlat,
                        lon + 5.0 / mlon,
                    );
                } else if condition == "clock" {
                    restricted.start_lo = start + 30.0;
                    restricted.start_hi = start + 30.0;
                }
                let inp = SearchInputs {
                    events: case.events.clone(),
                    tracks: &case.tracks,
                    heard_times: vec![],
                    coarse_dem: &coarse,
                    fine_dem: if condition == "terrain" {
                        &unavailable
                    } else {
                        &fine
                    },
                    atmo: &atmo,
                };
                assert!(
                    fine_candidate(&seed, &frame, &case.events, &inp, &restricted, &[]).is_none(),
                    "the {condition} restriction must remain enforced, reflected={reflected}"
                );
            }
        }
    }

    fn low_flyover_terrain_case(start: f64) -> TwoCase {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let fine = FlatElevation(200.0);
        let prop = Prop::still(343.0);
        let x = observer(lat, lon, &fine).x;
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        for (key, position, velocity, when, tone, clock_error) in [
            (
                "A",
                [0.0, 175.0, 420.0],
                [70.0, 0.0, 0.0],
                120.0,
                112.7,
                0.0,
            ),
            (
                "B",
                [175.0, 0.0, 480.0],
                [0.0, 85.0, 0.0],
                360.0,
                149.3,
                0.0,
            ),
            (
                "C",
                [0.0, 175.0, 1000.0],
                [150.0, 0.0, 0.0],
                220.0,
                173.1,
                2.0,
            ),
            (
                "D",
                [175.0, 0.0, 1000.0],
                [0.0, 210.0, 0.0],
                480.0,
                211.7,
                -2.0,
            ),
        ] {
            let mut track = straight_track(
                &enu,
                position,
                velocity,
                start + when,
                start - 200.0,
                start + 800.0,
                5.0,
            );
            track.key = key.into();
            let mut event = synth_event(key, &track, x, start, tone, prop.c, start + when, &prop);
            event.sigma_hz = 0.002 * event.f0;
            if clock_error != 0.0 {
                let samples: Vec<_> = event
                    .tr_t
                    .iter()
                    .zip(&event.tr_f)
                    .filter(|(time, _)| (**time - event.t_rec).abs() <= 10.0)
                    .map(|(&time, &frequency)| (time, frequency))
                    .collect();
                (event.tr_t, event.tr_f) = samples.into_iter().unzip();
                (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
            }
            // These are physical observed curves. Two unrelated catalog matches lie
            // inside their generous centre gates but disagree at the supplied clock.
            // Their presence must not hide A/B, whose coarse ground is too low.
            for time in &mut track.t {
                *time += clock_error;
            }
            tracks.push(track);
            events.push(event);
        }
        let mut p = SearchParams::new(
            start,
            start,
            600.0,
            BBox::new(
                lat - 40.0 / mlat,
                lon - 40.0 / mlon,
                lat + 40.0 / mlat,
                lon + 40.0 / mlon,
            ),
        );
        p.refine_half_m = 100.0;
        TwoCase {
            tracks,
            events,
            p,
            t_s: start,
            obs: (lat, lon),
        }
    }

    #[test]
    fn fine_terrain_recovers_after_unrelated_coarse_pairs_fail() {
        let (lat, lon) = (40.876466, -73.524951);
        let coarse = FlatElevation(0.0);
        let fine = FlatElevation(200.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for start in [0.0, 1_788_895_000.0] {
            let case = low_flyover_terrain_case(start);
            let (tracks, events, p) = (case.tracks, case.events, case.p);
            let frame = Frame::new(&p.region);
            // The standalone C/D run now retries fine ground after it fails.
            // Preserve its original coarse calibration as an independent reference.
            let mut coarse_nulls = Vec::new();
            for (i, event) in events.iter().enumerate() {
                let cloud = hypotheses(
                    event,
                    &tracks,
                    &p,
                    &frame,
                    &coarse,
                    &atmo,
                    start - 86_400.0,
                    10_000,
                );
                assert_eq!(cloud.count > 0, i >= 2, "{}: {}", event.id, cloud.count);
                if i >= 2 {
                    assert_eq!(cloud.count, 1);
                    coarse_nulls.push(calibrate(
                        event,
                        &cloud,
                        &tracks,
                        &p,
                        &frame,
                        &coarse,
                        &atmo,
                        start - 86_400.0,
                    ));
                }
            }
            assert_eq!(coarse_nulls.len(), 2);
            let ordinary_pair_work: usize = coarse_nulls.iter().map(|null| null.cloud).product();
            let input = SearchInputs {
                heard_times: events.iter().map(|event| event.t_rec).collect(),
                events,
                tracks: &tracks,
                coarse_dem: &coarse,
                fine_dem: &fine,
                atmo: &atmo,
            };
            let ordinary = SearchInputs {
                events: input.events[2..].to_vec(),
                heard_times: input.heard_times.clone(),
                ..input
            };
            let rejected = run(&ordinary, &p, &|_| {});
            assert!(rejected.funnel.joined > 0);
            assert!(rejected.candidates.is_empty(), "{:?}", rejected.candidates);
            assert!(rejected.funnel.truncated.is_empty());
            let available = SearchInputs {
                events: input.events.clone(),
                heard_times: input.heard_times.clone(),
                coarse_dem: &fine,
                ..input
            };
            let supported = run(&available, &p, &|_| {});
            assert_eq!(supported.funnel.hypotheses[0].1, Some(1));
            assert_eq!(supported.funnel.hypotheses[1].1, Some(1));
            assert!(supported.candidates.first().is_some_and(|answer| {
                haversine_m(lat, lon, answer.lat, answer.lon) < 10.0
                    && (answer.t_start_utc - start).abs() < 0.1
            }));
            let recovered = run(&input, &p, &|_| {});
            let winner = recovered.candidates.first().unwrap_or_else(|| {
                panic!(
                    "fine-supported pair lost after coarse failures: {:?}",
                    recovered.funnel
                )
            });
            assert!(haversine_m(lat, lon, winner.lat, winner.lon) < 10.0);
            assert!((winner.t_start_utc - start).abs() < 0.1);
            for key in ["A", "B"] {
                assert!(winner.events.iter().any(|matched| matched.event == key
                    && matched.flight == key
                    && matched.chi < 0.1
                    && matched.coverage == 1.0));
            }
            assert!(recovered.funnel.truncated.is_empty());
            assert_eq!(recovered.funnel.event_pairs, 6);
            assert_eq!(recovered.funnel.joined, 6);
            assert_eq!(
                serde_json::to_value(&recovered.nulls[..2]).unwrap(),
                serde_json::to_value(&supported.nulls[..2]).unwrap()
            );
            assert_eq!(
                serde_json::to_value(&recovered.nulls[2..]).unwrap(),
                serde_json::to_value(&coarse_nulls).unwrap()
            );
            if start == 0.0 {
                let ordinary_hypotheses: usize = coarse_nulls.iter().map(|null| null.cloud).sum();
                for limit in ["drivers", "hypotheses", "quick", "fine"] {
                    let mut limited = p.clone();
                    match limit {
                        "drivers" => limited.max_events = 2,
                        "hypotheses" => limited.max_hyp_total = ordinary_hypotheses + 1,
                        // The C/D-only reference now includes a later fine-ground
                        // retry. These limits must stop after the original 1x1 pair.
                        "quick" => limited.max_quick = ordinary_pair_work,
                        _ => limited.max_fine = ordinary_pair_work,
                    }
                    let refusal = run(&input, &limited, &|_| {});
                    assert!(refusal.candidates.is_empty(), "{limit}");
                    assert!(!refusal.margin_passes(0.0));
                    assert!(refusal.funnel.joined <= limited.max_quick);
                    assert!(refusal.funnel.fine_scored <= limited.max_fine);
                    assert_eq!(refusal.funnel.truncated.is_empty(), limit == "drivers");
                    if limit == "drivers" {
                        assert_eq!(refusal.funnel.hypotheses[0].1, Some(0));
                        assert_eq!(refusal.funnel.hypotheses[1].1, Some(0));
                    } else if limit == "hypotheses" {
                        assert_eq!(refusal.funnel.hypotheses[0].1, Some(1));
                        assert_eq!(refusal.funnel.hypotheses[1].1, None);
                    }
                }
                let unavailable = FlatElevation(1000.0);
                let invalid = SearchInputs {
                    events: input.events.clone(),
                    heard_times: input.heard_times.clone(),
                    fine_dem: &unavailable,
                    ..input
                };
                assert!(run(&invalid, &p, &|_| {}).candidates.is_empty());
                // A working ordinary C/D pair keeps its clouds and calibration.
                // Unused driver capacity may now also compare the supported A/B pair.
                let mut matching_tracks = tracks.clone();
                for (track, shift) in matching_tracks[2..].iter_mut().zip([2.0, -2.0]) {
                    for time in &mut track.t {
                        *time -= shift;
                    }
                }
                let valid = SearchInputs {
                    events: input.events.clone(),
                    heard_times: input.heard_times.clone(),
                    tracks: &matching_tracks,
                    ..input
                };
                let mut full = p.clone();
                full.max_events = 2;
                let original = run(&valid, &full, &|_| {});
                assert!(!original.candidates.is_empty());
                let expanded = run(&valid, &p, &|_| {});
                assert_eq!(
                    &expanded.funnel.hypotheses[2..],
                    &original.funnel.hypotheses[2..]
                );
                assert_eq!(
                    serde_json::to_value(&expanded.nulls[2..]).unwrap(),
                    serde_json::to_value(&original.nulls[2..]).unwrap()
                );
                assert_eq!(expanded.funnel.hypotheses[0].1, Some(1));
                assert_eq!(expanded.funnel.hypotheses[1].1, Some(1));
                assert!(expanded.candidates.iter().any(|candidate| {
                    haversine_m(lat, lon, candidate.lat, candidate.lon) < 10.0
                        && ["C", "D"].iter().all(|&key| {
                            candidate
                                .events
                                .iter()
                                .any(|m| m.event == key && m.flight == key)
                        })
                }));
                assert!(expanded.funnel.truncated.is_empty());
            }
        }
    }

    #[test]
    fn fine_terrain_recovers_a_low_pair_hidden_by_nonempty_coarse_clouds() {
        let coarse = FlatElevation(0.0);
        let fine = FlatElevation(200.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for (start, n_alternatives) in [
            (0.0, 2),
            (1_788_895_000.0, 2),
            (0.0, 1),
            (1_788_895_000.0, 1),
        ] {
            let mut case = low_flyover_terrain_case(start);
            case.events.truncate(2);
            case.tracks.truncate(2);
            case.p.max_events = 2;
            let (lat, lon) = case.obs;
            let enu = Enu::new(lat, lon, 0.0);
            let down = enu.vec_to_ecef([0.0, 0.0, -200.0]);
            // Catalogued alternatives fit these observed low passes above the
            // coarse surface, but not the actual ground. A nonempty cloud must
            // not hide the original physical aircraft above the fine surface.
            // One alternative also exercises early empty-cloud recovery for B.
            let alternatives: Vec<_> = case
                .tracks
                .iter()
                .take(n_alternatives)
                .cloned()
                .map(|mut track| {
                    track.key.push_str("-coarse");
                    for position in &mut track.pos {
                        *position = fdop_types::geo::add(*position, down);
                    }
                    track
                })
                .collect();
            case.tracks.extend(alternatives);
            let frame = Frame::new(&case.p.region);
            for (i, event) in case.events.iter().enumerate() {
                let cloud = hypotheses(
                    event,
                    &case.tracks,
                    &case.p,
                    &frame,
                    &coarse,
                    &atmo,
                    start - 86_400.0,
                    10_000,
                );
                assert_eq!(cloud.count > 0, i < n_alternatives);
                assert!(cloud.stored.unwrap().iter().all(|hyp| hyp.trk >= 2));
            }
            let input = SearchInputs {
                events: case.events.clone(),
                heard_times: case.events.iter().map(|event| event.t_rec).collect(),
                tracks: &case.tracks,
                coarse_dem: &coarse,
                fine_dem: &fine,
                atmo: &atmo,
            };
            let supports_truth = |candidate: &Candidate| {
                haversine_m(lat, lon, candidate.lat, candidate.lon) < 10.0
                    && (candidate.t_start_utc - start).abs() < 0.1
                    && ["A", "B"].iter().all(|&key| {
                        candidate.events.iter().any(|m| {
                            m.event == key && m.flight == key && m.chi < 0.1 && m.coverage == 1.0
                        })
                    })
            };
            let available = run(
                &SearchInputs {
                    events: input.events.clone(),
                    heard_times: input.heard_times.clone(),
                    coarse_dem: &fine,
                    ..input
                },
                &case.p,
                &|_| {},
            );
            assert!(available.candidates.iter().any(&supports_truth));
            let recovered = run(&input, &case.p, &|_| {});
            assert!(
                recovered.candidates.iter().any(&supports_truth),
                "nonempty coarse clouds hide the supported pair: {:?}",
                recovered.funnel
            );
            assert!(recovered.funnel.truncated.is_empty());
            assert_eq!(recovered.funnel.event_pairs, 1);
            assert_eq!(recovered.funnel.hypotheses, available.funnel.hypotheses);
            assert_eq!(
                serde_json::to_value(&recovered.nulls).unwrap(),
                serde_json::to_value(&available.nulls).unwrap()
            );
            // Both configured driver slots are full. The fine retry also reuses
            // the original retained-cloud allowance instead of reserving it twice.
            let mut limited = case.p.clone();
            limited.max_hyp_total = available
                .funnel
                .hypotheses
                .iter()
                .map(|(_, count)| count.unwrap())
                .sum();
            let reused = run(&input, &limited, &|_| {});
            assert!(reused.candidates.iter().any(&supports_truth));
            assert!(reused.funnel.truncated.is_empty());

            if start == 0.0 && n_alternatives == 2 {
                let coarse_only = run(
                    &SearchInputs {
                        events: input.events.clone(),
                        heard_times: input.heard_times.clone(),
                        fine_dem: &coarse,
                        ..input
                    },
                    &case.p,
                    &|_| {},
                );
                assert!(!coarse_only.candidates.is_empty());
                assert!(coarse_only.candidates.iter().all(|candidate| {
                    candidate.events.iter().all(|m| m.flight.ends_with("-coarse"))
                }));
                for budget in ["quick", "fine"] {
                    let mut exhausted = case.p.clone();
                    if budget == "quick" {
                        exhausted.max_quick = coarse_only.funnel.joined;
                    } else {
                        exhausted.max_fine = coarse_only.funnel.fine_scored;
                    }
                    let refusal = run(&input, &exhausted, &|_| {});
                    assert!(refusal.candidates.is_empty(), "{budget}");
                    assert!(!refusal.funnel.truncated.is_empty(), "{budget}");
                    assert!(refusal.funnel.joined <= exhausted.max_quick);
                    assert!(refusal.funnel.fine_scored <= exhausted.max_fine);
                    assert!(!refusal.margin_passes(0.0));
                }
                let mut extra_tracks = case.tracks.clone();
                let mut extra = extra_tracks[0].clone();
                extra.key = "A-fine-alternative".into();
                extra_tracks.push(extra);
                let overflow = run(
                    &SearchInputs {
                        events: input.events.clone(),
                        heard_times: input.heard_times.clone(),
                        tracks: &extra_tracks,
                        ..input
                    },
                    &limited,
                    &|_| {},
                );
                assert!(overflow.candidates.is_empty());
                assert_eq!(overflow.funnel.hypotheses[0].1, None);
                assert!(!overflow.funnel.truncated.is_empty());
                assert!(!overflow.margin_passes(0.0));
                assert!(
                    overflow
                        .funnel
                        .hypotheses
                        .iter()
                        .filter_map(|(_, count)| *count)
                        .sum::<usize>()
                        <= limited.max_hyp_total
                );
                let mut one_driver = case.p.clone();
                one_driver.max_events = 1;
                let refusal = run(&input, &one_driver, &|_| {});
                assert!(refusal.candidates.is_empty());
                assert!(refusal.funnel.truncated.is_empty());
                let unavailable = FlatElevation(1000.0);
                let unsupported = run(
                    &SearchInputs {
                        events: input.events.clone(),
                        heard_times: input.heard_times.clone(),
                        fine_dem: &unavailable,
                        ..input
                    },
                    &case.p,
                    &|_| {},
                );
                assert!(unsupported.candidates.is_empty());
                assert_eq!(unsupported.funnel.hypotheses, coarse_only.funnel.hypotheses);
                assert_eq!(
                    serde_json::to_value(&unsupported.nulls).unwrap(),
                    serde_json::to_value(&coarse_only.nulls).unwrap()
                );
                let mut wrong_clock = case.p.clone();
                wrong_clock.start_lo += 30.0;
                wrong_clock.start_hi += 30.0;
                assert!(run(&input, &wrong_clock, &|_| {}).candidates.is_empty());
            }
        }
    }

    #[test]
    fn fine_terrain_keeps_a_supported_pair_beside_an_ordinary_survivor() {
        let coarse = FlatElevation(0.0);
        let fine = FlatElevation(200.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for start in [0.0, 1_788_895_000.0] {
            let mut case = low_flyover_terrain_case(start);
            let (lat, lon) = case.obs;
            let enu = Enu::new(lat, lon, 0.0);
            let translation = enu.vec_to_ecef([1000.0, -1000.0, 0.0]);
            // The recorded C/D ridges remain physical. Different catalogued
            // aircraft trace the same paths 1.4 km away, giving an ordinary
            // alternative at one shared clock while the actual A/B pair is lost
            // above coarse ground that misses 200 m of local relief. Separating
            // the two neighborhoods also keeps either pair from borrowing a
            // different event as a partial confirming match.
            for (track, clock_error) in case.tracks[2..].iter_mut().zip([2.0, -2.0]) {
                for time in &mut track.t {
                    *time -= clock_error;
                }
                for position in &mut track.pos {
                    for (axis, shift) in position.iter_mut().zip(translation) {
                        *axis += shift;
                    }
                }
            }
            let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
            case.p.region = BBox::new(
                lat - 1040.0 / mlat,
                lon - 1040.0 / mlon,
                lat + 1040.0 / mlat,
                lon + 1040.0 / mlon,
            );
            let input = SearchInputs {
                events: case.events.clone(),
                heard_times: case.events.iter().map(|event| event.t_rec).collect(),
                tracks: &case.tracks,
                coarse_dem: &coarse,
                fine_dem: &fine,
                atmo: &atmo,
            };
            let frame = Frame::new(&case.p.region);
            for event in &case.events[..2] {
                assert_eq!(
                    hypotheses(
                        event,
                        &case.tracks,
                        &case.p,
                        &frame,
                        &coarse,
                        &atmo,
                        start - 86_400.0,
                        10_000,
                    )
                    .count,
                    0
                );
            }
            let ordinary = run(
                &SearchInputs {
                    events: input.events[2..].to_vec(),
                    heard_times: input.heard_times.clone(),
                    ..input
                },
                &case.p,
                &|_| {},
            );
            assert!(ordinary.funnel.fine_passed > 0);
            let false_place = ordinary
                .candidates
                .first()
                .expect("the translated C/D pair must survive");
            assert!(haversine_m(lat, lon, false_place.lat, false_place.lon) > 1000.0);
            assert!(ordinary.funnel.truncated.is_empty());
            let supports_truth = |candidate: &Candidate| {
                haversine_m(lat, lon, candidate.lat, candidate.lon) < 10.0
                    && (candidate.t_start_utc - start).abs() < 0.1
                    && ["A", "B"].iter().all(|&key| {
                        candidate.events.iter().any(|m| {
                            m.event == key && m.flight == key && m.chi < 0.1 && m.coverage == 1.0
                        })
                    })
            };
            let available = run(
                &SearchInputs {
                    events: input.events.clone(),
                    heard_times: input.heard_times.clone(),
                    coarse_dem: &fine,
                    ..input
                },
                &case.p,
                &|_| {},
            );
            assert!(available.candidates.iter().any(&supports_truth));
            let recovered = run(&input, &case.p, &|_| {});
            assert!(
                recovered.candidates.iter().any(supports_truth),
                "fine-supported pair lost beside an ordinary survivor: {:?}",
                recovered.funnel
            );
            assert!(recovered.funnel.truncated.is_empty());
            assert_eq!(recovered.funnel.event_pairs, 6);
            assert_eq!(
                &recovered.funnel.hypotheses[2..],
                &ordinary.funnel.hypotheses
            );
            assert_eq!(
                serde_json::to_value(&recovered.nulls[..2]).unwrap(),
                serde_json::to_value(&available.nulls[..2]).unwrap()
            );
            assert_eq!(
                serde_json::to_value(&recovered.nulls[2..]).unwrap(),
                serde_json::to_value(&ordinary.nulls).unwrap()
            );
            let retained = recovered
                .candidates
                .iter()
                .find(|candidate| same_assignments(candidate, false_place))
                .expect("the original ordinary alternative must remain compared");
            assert_eq!(
                serde_json::to_value(retained).unwrap(),
                serde_json::to_value(false_place).unwrap()
            );
            if start == 0.0 {
                for limit in ["drivers", "quick", "fine"] {
                    let mut limited = case.p.clone();
                    match limit {
                        "drivers" => limited.max_events = 2,
                        "quick" => limited.max_quick = ordinary.funnel.joined,
                        _ => limited.max_fine = ordinary.funnel.fine_scored,
                    }
                    let kept = run(&input, &limited, &|_| {});
                    assert_eq!(
                        serde_json::to_value(&kept.candidates).unwrap(),
                        serde_json::to_value(&ordinary.candidates).unwrap(),
                        "{limit}: recovery cannot displace an ordinary candidate"
                    );
                    assert!(kept.funnel.joined <= limited.max_quick);
                    assert!(kept.funnel.fine_scored <= limited.max_fine);
                    assert_eq!(kept.funnel.truncated.is_empty(), limit == "drivers");
                    if limit != "drivers" {
                        assert!(!kept.margin_passes(0.0));
                    }
                }
            }
        }
    }

    #[test]
    fn fine_terrain_recovers_flyovers_missing_from_the_coarse_cloud() {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let coarse = FlatElevation(0.0);
        let fine = FlatElevation(200.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let prop = Prop::still(343.0);
        let x = observer(lat, lon, &fine).x;
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        for (start, mixed) in [
            (0.0, false),
            (1_788_895_000.0, false),
            (0.0, true),
            (1_788_895_000.0, true),
        ] {
            let mut tracks = Vec::new();
            let mut events = Vec::new();
            // The coarse surface misses 200 m of local relief. Both sources remain
            // well above the recorder; their complete physical traces retain the
            // ordinary generous distance intervals and model-error noise floor.
            for (key, mut position, velocity, when, tone) in [
                ("A", [0.0, 175.0, 420.0], [70.0, 0.0, 0.0], 120.0, 112.7),
                ("B", [175.0, 0.0, 480.0], [0.0, 85.0, 0.0], 360.0, 149.3),
            ] {
                if mixed && key == "B" {
                    // A higher pass still has an ordinary coarse cloud. Its driver
                    // allocation must precede the earlier event's fine-terrain retry.
                    position[2] = 1000.0;
                }
                let mut track = straight_track(
                    &enu,
                    position,
                    velocity,
                    start + when,
                    start - 200.0,
                    start + 800.0,
                    5.0,
                );
                track.key = key.into();
                let mut event =
                    synth_event(key, &track, x, start, tone, prop.c, start + when, &prop);
                event.sigma_hz = 0.002 * event.f0;
                let cpa = track.cpa_nearest_time(x, start + when, 30.0).unwrap();
                assert!(cpa.d >= 250.0 && gates_ok(&event, &cpa, &prop, 0.0));
                tracks.push(track);
                events.push(event);
            }
            let mut p = SearchParams::new(
                start,
                start,
                600.0,
                BBox::new(
                    lat - 40.0 / mlat,
                    lon - 40.0 / mlon,
                    lat + 40.0 / mlat,
                    lon + 40.0 / mlon,
                ),
            );
            p.refine_half_m = 100.0;
            let frame = Frame::new(&p.region);
            for event in &events {
                let cloud = |dem: &dyn Elevation| {
                    hypotheses(
                        event,
                        &tracks,
                        &p,
                        &frame,
                        dem,
                        &atmo,
                        start - 86_400.0,
                        10_000,
                    )
                };
                assert_eq!(cloud(&coarse).count > 0, mixed && event.id == "B");
                assert!(
                    cloud(&fine).count > 0,
                    "fine terrain supplies physical hypotheses"
                );
            }
            let assign = [(0, 0, start + 120.0), (1, 1, start + 360.0)];
            let truth = eval_point(
                &observer(lat, lon, &fine),
                &assign,
                &events,
                &tracks,
                &p,
                &atmo,
                true,
                true,
                false,
            )
            .expect("both observed flyovers pass the exact geometry and shared-clock checks");
            assert!(truth.chis.iter().all(|fit| fit.chi < 0.1 && fit.cov == 1.0));
            let input = SearchInputs {
                heard_times: events.iter().map(|event| event.t_rec).collect(),
                events,
                tracks: &tracks,
                coarse_dem: &coarse,
                fine_dem: &fine,
                atmo: &atmo,
            };
            let result = run(&input, &p, &|_| {});
            let winner = result.candidates.first().unwrap_or_else(|| {
                panic!(
                    "fine-supported flyovers were lost at {start}: {:?}",
                    result.funnel
                )
            });
            assert!(haversine_m(lat, lon, winner.lat, winner.lon) < 10.0);
            assert!((winner.t_start_utc - start).abs() < 0.1);
            assert!(result.funnel.truncated.is_empty());
            for key in ["A", "B"] {
                assert!(winner.events.iter().any(|matched| matched.event == key
                    && matched.flight == key
                    && matched.chi < 0.1
                    && matched.coverage == 1.0));
            }
            assert_eq!(
                result
                    .warnings
                    .iter()
                    .filter(|w| w.contains("fine terrain found"))
                    .count(),
                if mixed { 1 } else { 2 }
            );
            if start == 0.0 {
                for limit in ["drivers", "hypotheses", "quick", "fine"] {
                    let mut limited = p.clone();
                    match limit {
                        "drivers" => limited.max_events = 1,
                        "hypotheses" => limited.max_hyp_total = 1,
                        "quick" => limited.max_quick = 0,
                        _ => limited.max_fine = 0,
                    }
                    let refused = run(&input, &limited, &|_| {});
                    assert!(refused.candidates.is_empty(), "{limit}, mixed={mixed}");
                    assert!(!refused.margin_passes(0.0));
                    if limit == "drivers" {
                        assert!(refused.funnel.truncated.is_empty());
                        assert!(
                            !refused
                                .warnings
                                .iter()
                                .any(|w| w.contains("fine terrain found"))
                        );
                    } else {
                        assert!(!refused.funnel.truncated.is_empty(), "{limit}");
                    }
                    if limit == "hypotheses" && mixed {
                        assert_eq!(refused.funnel.hypotheses[0].1, None);
                        assert_eq!(refused.funnel.hypotheses[1].1, Some(1));
                    }
                }
                let unavailable = FlatElevation(1000.0);
                let mut invalid = SearchInputs {
                    events: input.events.clone(),
                    tracks: &tracks,
                    heard_times: input.heard_times.clone(),
                    coarse_dem: &coarse,
                    fine_dem: &unavailable,
                    atmo: &atmo,
                };
                assert!(run(&invalid, &p, &|_| {}).candidates.is_empty());
                invalid.fine_dem = &fine;
                let mut wrong_clock = p.clone();
                wrong_clock.start_lo = start + 30.0;
                wrong_clock.start_hi = start + 30.0;
                assert!(run(&invalid, &wrong_clock, &|_| {}).candidates.is_empty());
            }
        }
    }

    #[test]
    fn fine_terrain_recovery_preserves_an_existing_coarse_pair() {
        let mut case = compact_fine_grid_case(0.0, false);
        let coarse = FlatElevation(0.0);
        let identical_fine = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let mut input = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: case.events.iter().map(|event| event.t_rec).collect(),
            coarse_dem: &coarse,
            fine_dem: &coarse,
            atmo: &atmo,
        };
        let original = run(&input, &case.p, &|_| {});
        assert!(!original.candidates.is_empty());
        let count = original
            .funnel
            .hypotheses
            .iter()
            .map(|(_, n)| n.unwrap())
            .sum();
        case.p.max_events = 2;
        case.p.max_hyp_total = count;
        let original = run(&input, &case.p, &|_| {});
        input.fine_dem = &identical_fine;
        let unchanged = run(&input, &case.p, &|_| {});
        assert_eq!(
            serde_json::to_value(&unchanged).unwrap(),
            serde_json::to_value(&original).unwrap()
        );
    }

    #[test]
    fn fine_subcell_recovery_keeps_an_original_success_exactly() {
        let case = compact_fine_grid_case(0.0, false);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let frame = Frame::new(&case.p.region);
        let (e, n) = frame.en(case.obs.0, case.obs.1);
        let seed = Joined {
            ei: 0,
            ej: 1,
            ti: 0,
            tj: 1,
            te_i: 120.0,
            te_j: 360.0,
            e,
            n,
            t_s: 0.0,
        };
        let (la, lo) = frame.latlon(e, n);
        let centre = local_grid(la, lo, case.p.fine_half_m, case.p.fine_step_m)
            .into_iter()
            .find(|&(_, _, e, n)| e == 0.0 && n == 0.0)
            .unwrap();
        let before = eval_point(
            &observer(centre.0, centre.1, &dem),
            &[(0, 0, 120.0), (1, 1, 360.0)],
            &case.events,
            &case.tracks,
            &case.p,
            &atmo,
            true,
            true,
            false,
        )
        .unwrap();
        assert!(before.chis.iter().all(|fit| fit.chi < 0.1));
        let inp = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: vec![],
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let after = fine_candidate(&seed, &frame, &case.events, &inp, &case.p, &[]).unwrap();
        assert_eq!(after.lat.to_bits(), centre.0.to_bits());
        assert_eq!(after.lon.to_bits(), centre.1.to_bits());
        assert_eq!(after.t_start_utc.to_bits(), before.t_s.to_bits());
        for (event, fit) in after.events.iter().zip(&before.chis) {
            assert_eq!(event.chi.to_bits(), fit.chi.to_bits());
            assert_eq!(event.f0.to_bits(), fit.f0.to_bits());
            assert_eq!(event.rms_hz.to_bits(), fit.rms.to_bits());
            assert_eq!(event.coverage.to_bits(), fit.cov.to_bits());
        }
    }

    #[test]
    fn fine_subcell_recovery_preserves_physical_and_search_limits() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        for offset in [60.0, 75.0] {
            for control in [
                "clock", "speed", "distance", "gap", "coverage", "curve", "region", "extent",
            ] {
                let mut case = compact_fine_grid_case(0.0, false);
                let frame = Frame::new(&case.p.region);
                let local = Enu::new(case.obs.0, case.obs.1, 0.0);
                let (lat, lon, _) = local.to_geodetic([offset, offset, 0.0]);
                let (e, n) = frame.en(lat, lon);
                let seed = Joined {
                    ei: 0,
                    ej: 1,
                    ti: 0,
                    tj: 1,
                    te_i: 120.0,
                    te_j: 360.0,
                    e,
                    n,
                    t_s: 0.0,
                };
                match control {
                    "clock" => {
                        case.p.start_lo = 30.0;
                        case.p.start_hi = 30.0;
                    }
                    "speed" => case.events[1].v_gate = [5.0, 30.0],
                    "distance" => case.events[1].d_gate = [30.0, 50.0],
                    "gap" => case.p.max_gap_s = 4.0,
                    "coverage" => {
                        // Actual aircraft positions only cover ten of the twenty seconds.
                        // A good central CPA cannot compensate for absent outer observations.
                        for (track, when) in case.tracks.iter_mut().zip([120.0, 360.0]) {
                            let lo = track.t.partition_point(|&t| t < when - 5.0);
                            let hi = track.t.partition_point(|&t| t <= when + 5.0);
                            track.t = track.t[lo..hi].to_vec();
                            track.pos = track.pos[lo..hi].to_vec();
                            track.vel = track.vel[lo..hi].to_vec();
                        }
                    }
                    "curve" => case.events[1].tr_f.reverse(),
                    "region" => {
                        let (mlat, mlon) = fdop_types::geo::m_per_deg(case.obs.0);
                        case.p.region = BBox::new(
                            case.obs.0 + (offset - 5.0) / mlat,
                            case.obs.1 + (offset - 5.0) / mlon,
                            case.obs.0 + (offset + 5.0) / mlat,
                            case.obs.1 + (offset + 5.0) / mlon,
                        );
                    }
                    "extent" => case.p.fine_half_m = 0.0,
                    _ => unreachable!(),
                }
                let inp = SearchInputs {
                    events: case.events.clone(),
                    tracks: &case.tracks,
                    heard_times: vec![],
                    coarse_dem: &dem,
                    fine_dem: &dem,
                    atmo: &atmo,
                };
                assert!(
                    fine_candidate(&seed, &frame, &case.events, &inp, &case.p, &[]).is_none(),
                    "the {control} limit must remain enforced at offset {offset}"
                );
            }
        }
    }

    fn close_flyover_case(start: f64, swap_axes: bool) -> TwoCase {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = observer(lat, lon, &FlatElevation(0.0)).x;
        let prop = Prop::still(343.0);
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        for (key, mut position, mut velocity, t_cpa, f0) in [
            ("A", [0.0, 200.0, 200.0], [150.0, 0.0, 0.0], 120.0, 112.7),
            ("B", [200.0, 0.0, 200.0], [0.0, 95.0, 0.0], 360.0, 149.3),
        ] {
            if swap_axes {
                position.swap(0, 1);
                velocity.swap(0, 1);
            }
            let mut tr = straight_track(
                &enu,
                position,
                velocity,
                start + t_cpa,
                start - 200.0,
                start + 800.0,
                5.0,
            );
            tr.key = key.into();
            let mut ev = synth_event(key, &tr, x, start, f0, 343.0, start + t_cpa, &prop);
            let cpa = tr.cpa_nearest_time(x, start + t_cpa, 30.0).unwrap();
            // These passes exceed the detector's 250 m domain and measurement's 200 m
            // minimum. Use the fitter's ordinary floors and the pipeline's wind allowance.
            assert!(cpa.d > 250.0 && cpa.speed >= 28.0);
            ev.v_gate = [0.95 * cpa.speed - 3.0, 1.05 * cpa.speed + 3.0];
            ev.d_gate = [cpa.d / 1.25, cpa.d * 1.25];
            ev.sigma_hz = (0.002 * ev.f0).max(0.12);
            assert!(gates_ok(&ev, &cpa, &prop, 0.0));
            tracks.push(tr);
            events.push(ev);
        }
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        // A legitimate narrow region puts the observer inside one join cell; the first
        // compatible midpoint is 100-200 m away and fails a close aircraft's range gate.
        let p = SearchParams::new(
            start,
            start,
            600.0,
            BBox::new(
                lat - 500.0 / mlat,
                lon - 500.0 / mlon,
                lat + 100.0 / mlat,
                lon + 100.0 / mlon,
            ),
        );
        TwoCase {
            tracks,
            events,
            p,
            t_s: start,
            obs: (lat, lon),
        }
    }

    #[test]
    fn close_flyovers_survive_rejected_join_representatives() {
        let dem = FlatElevation(0.0);
        let med = fdop_types::atmo::Medium::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        for (start, swap_axes) in [(0.0, false), (1_788_895_000.0, true)] {
            let case = close_flyover_case(start, swap_axes);
            let frame = Frame::new(&case.p.region);
            let t_base = start - 86_400.0;
            let clouds: Vec<_> = case
                .events
                .iter()
                .map(|ev| {
                    hypotheses(
                        ev,
                        &case.tracks,
                        &case.p,
                        &frame,
                        &dem,
                        &atmo,
                        t_base,
                        10_000,
                    )
                    .stored
                    .unwrap()
                })
                .collect();
            assert_eq!(clouds.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
            let r = case.p.along_step_m.hypot(case.p.cross_step_m) + 120.0;
            let tt = case.events[0].t_tol
                + case.events[1].t_tol
                + case.p.along_dt_max
                + case.p.cross_step_m / case.p.c
                + 2.0;
            let first = join(
                &clouds[0],
                &clouds[1],
                0,
                1,
                r,
                tt,
                SAME_FLIGHT_MIN_DT_S,
                t_base,
            );
            assert_eq!(first.len(), 1);
            let j = first[0];
            let (la, lo) = frame.latlon(j.e, j.n);
            assert!(
                eval_point(
                    &observer(la, lo, &dem),
                    &[(0, j.ti, j.te_i), (1, j.tj, j.te_j)],
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    true,
                    true,
                    true,
                )
                .is_none(),
                "the original representative must reproduce the physical rejection"
            );
            let inp = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: case.events.iter().map(|ev| ev.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let result = run(&inp, &case.p, &|_| {});
            let top = result
                .candidates
                .first()
                .unwrap_or_else(|| panic!("{:?}", result.funnel));
            let error = haversine_m(case.obs.0, case.obs.1, top.lat, top.lon);
            assert!(error < 75.0 && (top.t_start_utc - start).abs() < 0.2);
            for key in ["A", "B"] {
                assert!(top.events.iter().any(|m| m.event == key
                    && m.flight == key
                    && m.core
                    && m.chi < 1.0
                    && m.coverage >= 0.99));
            }
            assert!(result.funnel.joined > first.len());
            assert_eq!(result.funnel.quick_passed, 1);
            assert!(result.funnel.truncated.is_empty());
            eprintln!(
                "recovered rejected join, start={start}, swap={swap_axes}: error {error:.6} m, clock {:.6} s, {:?}",
                top.t_start_utc - start,
                result.funnel
            );

            let limited = SearchParams {
                max_quick: first.len(),
                ..case.p.clone()
            };
            let cut = run(&inp, &limited, &|_| {});
            assert_eq!(cut.funnel.joined, first.len());
            assert_eq!(cut.funnel.quick_passed, 0);
            assert!(cut.candidates.is_empty());
            assert_eq!(
                cut.funnel.truncated,
                ["join alternatives AxB: budget 1 exhausted"]
            );
            assert!(!cut.margin_passes(3.0));
        }
    }

    #[test]
    fn fine_search_recovers_a_raw_join_hidden_by_a_quick_success() {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let prop = Prop::still(343.0);
        let x = observer(lat, lon, &dem).x;
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        for (base, sign) in [(0.0, 1.0), (1_788_895_000.0, -1.0)] {
            let start = base + 10.0;
            let (clat, clon, _) = enu.to_geodetic([-sign * 595.0, -sign * 595.0, 0.0]);
            let region = BBox::new(
                clat - 3000.0 / mlat,
                clon - 3000.0 / mlon,
                clat + 3000.0 / mlat,
                clon + 3000.0 / mlon,
            );
            let p = SearchParams::new(start - 10.0, start + 10.0, 600.0, region);
            let frame = Frame::new(&region);
            let t_base = p.start_lo - 86_400.0;
            let mut tracks = Vec::new();
            let mut events = Vec::new();
            for (key, position, velocity, when, tone) in [
                (
                    "A",
                    [0.0, sign * 1000.0, 800.0 + MIC_HEIGHT_M],
                    [sign * 200.0, 0.0, 0.0],
                    120.0,
                    300.0,
                ),
                (
                    "B",
                    [sign * 1000.0, 0.0, 800.0 + MIC_HEIGHT_M],
                    [0.0, sign * 200.0, 0.0],
                    360.0,
                    420.0,
                ),
            ] {
                let mut tr = straight_track(
                    &enu,
                    position,
                    velocity,
                    start + when,
                    start - 200.0,
                    start + 800.0,
                    5.0,
                );
                tr.key = key.into();
                let mut ev = synth_event(key, &tr, x, start, tone, 343.0, start + when, &prop);
                ev.sigma_hz = 0.002 * tone;
                ev.f0_tol = 0.04 * tone;
                ev.tr_t = (0..360)
                    .map(|k| ev.t_rec - 20.0 + 40.0 * k as f64 / 359.0)
                    .collect();
                ev.tr_f = ev
                    .tr_t
                    .iter()
                    .map(|&t| tone * tr.solve_emission_p(start + t, x, &prop, None).unwrap().2)
                    .collect();
                (ev.q_t, ev.q_f) = subsample(&ev.tr_t, &ev.tr_f, 40);
                tracks.push(tr);
                events.push(ev);
            }
            // An archived parallel flight can fit B's same speed/range curve at
            // A's mirror location, even though the actual B crosses A's path.
            let mut alternative = straight_track(
                &enu,
                [0.0, sign * 1000.0, 800.0 + MIC_HEIGHT_M],
                [sign * 200.0, 0.0, 0.0],
                start + 360.0,
                start - 200.0,
                start + 800.0,
                5.0,
            );
            alternative.key = "C".into();
            tracks.push(alternative);
            // These are physically eligible hypotheses, not supplied scoring outcomes.
            // Both original offsets are within the unchanged 25% distance allowance.
            // Their midpoint lies 590 m from truth on each axis; its ±500 m fine grid
            // misses the real observer even though the looser quick check accepts it.
            let hyp = |i: usize, ti: usize, east: f64, north: f64| {
                let (la, lo, _) = enu.to_geodetic([sign * east, sign * north, 0.0]);
                let o = observer(la, lo, &dem);
                let cpa = tracks[ti]
                    .cpa_nearest_time(o.x, start + [120.0, 360.0][i], 150.0)
                    .unwrap();
                assert!(gates_ok(&events[i], &cpa, &prop, 0.0));
                let (e, n) = frame.en(la, lo);
                Hyp {
                    trk: ti as u32,
                    t_e: (cpa.t_e - t_base) as f32,
                    e: e as f32,
                    n: n as f32,
                    t_s: (cpa.t_r_fit_p(&prop) - events[i].t_rec - t_base) as f32,
                }
            };
            let hi = [hyp(0, 0, -795.0, -385.0), hyp(0, 0, 0.0, 0.0)];
            let hj = [hyp(1, 1, -385.0, -795.0), hyp(1, 1, 0.0, 0.0)];
            let r = p.along_step_m.hypot(p.cross_step_m) + 120.0;
            let tt =
                events[0].t_tol + events[1].t_tol + p.along_dt_max + p.cross_step_m / p.c + 2.0;
            let original = join(&hi, &hj, 0, 1, r, tt, SAME_FLIGHT_MIN_DT_S, t_base);
            assert_eq!(original.len(), 1);
            let inp = SearchInputs {
                events: events.clone(),
                tracks: &tracks,
                heard_times: events.iter().map(|ev| ev.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            assert!(quick_candidate(&original[0], &frame, &events, &inp, &p).is_some());
            assert!(
                fine_candidate(&original[0], &frame, &events, &inp, &p, &[]).is_none(),
                "the initial exact grid must reproduce the loss at epoch {base}"
            );
            let mut accepted =
                std::collections::HashSet::from([joined_cell(&original[0]).unwrap()]);
            assert_eq!(
                recover_joined(
                    &hi,
                    &hj,
                    0,
                    1,
                    r,
                    tt,
                    SAME_FLIGHT_MIN_DT_S,
                    t_base,
                    &mut accepted,
                    10,
                    |_| { panic!("the preceding quick-only recovery suppresses this entire cell") }
                ),
                (0, false)
            );
            let recovered =
                recover_failed_fine_pair(&hi, &hj, 0, 1, &frame, &events, &inp, &p, &[], None, false, 1, 1);
            assert_eq!(
                (
                    recovered.joined,
                    recovered.quick_passed,
                    recovered.fine_scored
                ),
                (1, 1, 1)
            );
            assert!(!recovered.quick_cut && !recovered.fine_cut);
            assert_eq!(recovered.candidates.len(), 1);
            let answer = &recovered.candidates[0];
            assert!(haversine_m(answer.lat, answer.lon, lat, lon) < 1.0);
            assert!((answer.t_start_utc - start).abs() < 0.05);
            for key in ["A", "B"] {
                assert!(answer.events.iter().any(|m| m.event == key
                    && m.flight == key
                    && m.chi < 0.01
                    && m.coverage >= 0.99));
            }
            // A newly available pair must test its first representative before
            // recovering the same hidden alternative, under one shared allowance.
            let fresh = recover_failed_fine_pair(
                &hi, &hj, 0, 1, &frame, &events, &inp, &p, &[], None, true, 2, 2,
            );
            assert_eq!((fresh.joined, fresh.fine_scored), (2, 2));
            assert!(!fresh.quick_cut && !fresh.fine_cut);
            assert_eq!(fresh.candidates.len(), 1);
            assert!(haversine_m(fresh.candidates[0].lat, fresh.candidates[0].lon, lat, lon) < 1.0);
            let first_only = recover_failed_fine_pair(
                &hi, &hj, 0, 1, &frame, &events, &inp, &p, &[], None, true, 1, 1,
            );
            assert_eq!((first_only.joined, first_only.fine_scored), (1, 1));
            assert!(first_only.candidates.is_empty());
            assert!(first_only.quick_cut && !first_only.fine_cut);
            // A/C supply a normal fine survivor for the very same two events,
            // but at the mirror place. It must neither close A/B nor be discarded
            // when A/B's hidden raw seed recovers the actual observer.
            let mirror = join(
                &[hyp(0, 0, 0.0, 2000.0)],
                &[hyp(1, 2, 0.0, 2000.0)],
                0, 1, r, tt, SAME_FLIGHT_MIN_DT_S, t_base,
            );
            assert_eq!(mirror.len(), 1);
            let other = fine_candidate(&mirror[0], &frame, &events, &inp, &p, &[])
                .expect("parallel alternative flights must retain the mirror location");
            assert!(haversine_m(other.lat, other.lon, lat, lon) > 1500.0);
            let original_other = serde_json::to_value(&other).unwrap();
            let original_tracks = other.trk.clone();
            let mut ordinary = vec![other];
            let assignments = std::collections::HashSet::from([
                flight_assignment((0, 0), (1, 1)),
                flight_assignment((1, 2), (0, 0)),
            ]);
            let pending = unresolved_fine_assignments(assignments.clone(), &ordinary);
            assert_eq!(pending, std::collections::HashSet::from([
                flight_assignment((0, 0), (1, 1)),
            ]));
            let mut reversed = ordinary[0].clone();
            reversed.trk.reverse();
            assert_eq!(
                unresolved_fine_assignments(assignments, &[reversed]),
                pending
            );
            let recovered = recover_failed_fine_pair(
                &hj, &hi, 1, 0, &frame, &events, &inp, &p, &[], Some(&pending), false, 1, 1,
            );
            assert!(!recovered.quick_cut && !recovered.fine_cut);
            ordinary.extend(recovered.candidates);
            assert_eq!(serde_json::to_value(&ordinary[0]).unwrap(), original_other);
            assert_eq!(ordinary[0].trk, original_tracks);
            assert_eq!(ordinary.len(), 2);
            assert!(haversine_m(ordinary[1].lat, ordinary[1].lon, lat, lon) < 1.0);
            assert!(unresolved_fine_assignments(pending.clone(), &ordinary).is_empty());

            // The same two straight tracks also support their opposite-side
            // intersection, 2 km east AND north, at a clock 10 s later. Its exact
            // success cannot certify the failed source cell near the real observer.
            let same_flights = join(
                &[hyp(0, 0, 2000.0, 2000.0)],
                &[hyp(1, 1, 2000.0, 2000.0)],
                0, 1, r, tt, SAME_FLIGHT_MIN_DT_S, t_base,
            );
            assert_eq!(same_flights.len(), 1);
            let alternative = fine_candidate(
                &same_flights[0], &frame, &events, &inp, &p, &[],
            ).expect("the same flights retain their opposite-side location and clock");
            assert!(haversine_m(alternative.lat, alternative.lon, lat, lon) > 2500.0);
            assert!((alternative.t_start_utc - start - 10.0).abs() < 0.05);
            assert!(unresolved_fine_assignments(
                std::collections::HashSet::from([flight_assignment((0, 0), (1, 1))]),
                std::slice::from_ref(&alternative),
            ).is_empty(), "the old assignment-wide screen loses the failed cell");
            let before = serde_json::to_value(&alternative).unwrap();
            let source = fine_join_cell(&original[0]).unwrap();
            let resolved = fine_join_cell(&same_flights[0]).unwrap();
            assert_ne!(source, resolved);
            let cells = std::collections::HashSet::from([source, resolved]);
            let pending_cells = unresolved_fine_cells(cells.clone(), [same_flights[0]]);
            assert_eq!(pending_cells, std::collections::HashSet::from([source]));
            let swapped = Joined {
                ei: same_flights[0].ej,
                ej: same_flights[0].ei,
                ti: same_flights[0].tj,
                tj: same_flights[0].ti,
                te_i: same_flights[0].te_j,
                te_j: same_flights[0].te_i,
                ..same_flights[0]
            };
            assert_eq!(unresolved_fine_cells(cells, [swapped]), pending_cells);
            for (quick_budget, fine_budget) in [(1, 1), (0, 1), (1, 0)] {
                let recovered = recover_failed_fine_pair_where(
                    &hj, &hi, 1, 0, &frame, &events, &inp, &p, &[],
                    |seed| fine_join_cell(seed).is_some_and(|cell| pending_cells.contains(&cell)),
                    false, quick_budget, fine_budget,
                );
                assert!(recovered.joined <= quick_budget && recovered.fine_scored <= fine_budget);
                if quick_budget == 1 && fine_budget == 1 {
                    assert!(!recovered.quick_cut && !recovered.fine_cut);
                    assert_eq!(recovered.candidates.len(), 1);
                    let found = &recovered.candidates[0];
                    assert!(haversine_m(found.lat, found.lon, lat, lon) < 1.0);
                    assert!((found.t_start_utc - start).abs() < 0.05);
                    assert!(found.events.iter().all(|matched| matched.chi < 0.01
                        && matched.coverage >= 0.99));
                } else {
                    assert!(recovered.candidates.is_empty());
                    assert_eq!(recovered.quick_cut, quick_budget == 0);
                    assert_eq!(recovered.fine_cut, fine_budget == 0);
                }
            }
            assert_eq!(serde_json::to_value(&alternative).unwrap(), before);

            // Excluded successful assignments contain real alternative joins but
            // spend neither budget, including when both allowances are exhausted.
            let excluded = [
                hyp(1, 2, 0.0, 0.0),
                hyp(1, 2, 2.0, 0.0),
            ];
            let eligible = recover_failed_fine_pair(
                &hi, &excluded, 0, 1, &frame, &events, &inp, &p, &[], None, false, 0, 0,
            );
            assert!(eligible.quick_cut, "the excluded assignment has a real raw alternative");
            let ignored = recover_failed_fine_pair(
                &hi, &excluded, 0, 1, &frame, &events, &inp, &p, &[],
                Some(&pending), false, 0, 0,
            );
            assert_eq!((ignored.joined, ignored.quick_passed, ignored.fine_scored), (0, 0, 0));
            assert!(ignored.candidates.is_empty() && !ignored.quick_cut && !ignored.fine_cut);
            for (quick, fine) in [(0, 1), (1, 0)] {
                let limited = recover_failed_fine_pair(
                    &hi,
                    &hj,
                    0,
                    1,
                    &frame,
                    &events,
                    &inp,
                    &p,
                    &[],
                    None,
                    false,
                    quick,
                    fine,
                );
                assert!(limited.candidates.is_empty());
                assert!(limited.joined <= quick && limited.fine_scored <= fine);
                assert_eq!(limited.quick_cut, quick == 0);
                assert_eq!(limited.fine_cut, fine == 0);
            }
            let mut wrong = events.clone();
            wrong[1].tr_f.reverse();
            (wrong[1].q_t, wrong[1].q_f) = subsample(&wrong[1].tr_t, &wrong[1].tr_f, 40);
            let rejected =
                recover_failed_fine_pair(&hi, &hj, 0, 1, &frame, &wrong, &inp, &p, &[], None, false, 10, 10);
            assert!(
                rejected.candidates.is_empty(),
                "a rising second curve cannot locate this pair"
            );
        }
    }

    #[test]
    fn exhausted_pair_budget_stops_before_later_pairs_and_recovery() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = close_flyover_case(0.0, false);
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let x = observer(case.obs.0, case.obs.1, &FlatElevation(0.0)).x;
        let mut third = straight_track(
            &enu,
            [1000.0, 0.0, 1000.0],
            [0.0, 80.0, 0.0],
            480.0,
            -200.0,
            800.0,
            5.0,
        );
        third.key = "C".into();
        let mut event = synth_event(
            "C",
            &third,
            x,
            0.0,
            173.1,
            343.0,
            480.0,
            &Prop::still(343.0),
        );
        let cpa = third.cpa_nearest_time(x, 480.0, 30.0).unwrap();
        event.v_gate = [0.95 * cpa.speed - 3.0, 1.05 * cpa.speed + 3.0];
        event.d_gate = [cpa.d / 1.25, cpa.d * 1.25];
        event.sigma_hz = (0.002 * event.f0).max(0.12);
        event.quality = 90.0;
        case.tracks.push(third);
        case.events.push(event);
        // The failed A/B first pass exactly fills this allowance. A/C has a genuine
        // candidate, but neither that later pair nor recovery from A/B may exceed it.
        case.p.max_quick = 1;
        let result = run_case(&case, med);
        assert_eq!(result.funnel.joined, case.p.max_quick);
        assert_eq!(result.funnel.quick_passed, 0);
        assert!(result.candidates.is_empty());
        assert_eq!(
            result.funnel.truncated,
            ["join AxC: budget 1 exhausted", "pairs: 3 -> 1"]
        );
        assert!(result.warnings.iter().any(|warning| {
            warning.starts_with("AxC: checked 0 original joined seeds")
                && warning.contains("this event pair is incomplete")
        }));
        assert!(!result.margin_passes(3.0));
    }

    #[test]
    fn measured_windy_tones_reach_pair_search_and_confirmation() {
        use crate::fit::{Side, fit_constant_velocity};

        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        for start in [0.0, 1_788_895_000.0] {
            for wind in [-35.0, 35.0] {
                let medium = fdop_types::atmo::Medium {
                    c: 343.0,
                    wind_e: wind,
                    wind_n: 0.0,
                };
                let prop = Prop::from_medium(&medium, &enu);
                let mut tracks = Vec::new();
                let mut events = Vec::new();
                // Opposite directions make the two flight constraints independent. Wind is
                // along both tracks, so their fitted and geometric CPA centres also agree.
                for (key, position, speed, at, emitted) in [
                    ("A", [0.0, 3500.0, 1200.0], 175.0, 120.0, 350.0),
                    ("B", [0.0, -2500.0, 1600.0], -175.0, 360.0, 479.0),
                ] {
                    let mut tr = straight_track(
                        &enu,
                        position,
                        [speed, 0.0, 0.0],
                        start + at,
                        start - 200.0,
                        start + 800.0,
                        5.0,
                    );
                    tr.key = key.into();
                    let mut ev =
                        synth_event(key, &tr, x, start, emitted, 343.0, start + at, &prop);
                    // Fit the actual propagated, noisy frequency observations in still air.
                    // The fixture's source tone must not masquerade as a measured fit value.
                    let fit = fit_constant_velocity(&ev.tr_t, &ev.tr_f, 343.0, Side::Both)
                        .expect("a constant-wind straight pass is a still-air curve after rescaling");
                    ev.f0 = fit.best.f0;
                    ev.f0_tol = (0.04 * ev.f0).max(4.0);
                    ev.t_rec = fit.best.t0r;
                    ev.sigma_hz = (fit.best.rmse.powi(2) + (0.002 * ev.f0).powi(2)).sqrt();
                    let cpa = tr.cpa_near(x, start + at, 150.0).unwrap();
                    let factor = prop.source_tone_scale(cpa.vel);
                    assert!((ev.f0 * factor - emitted).abs() < 0.1);
                    assert!(
                        (emitted - ev.f0).abs() > ev.f0_tol,
                        "the old emitted-tone interval must exclude this real source"
                    );
                    let ratio = |t| tr.solve_emission_p(t, x, &prop, None).unwrap().2;
                    let mut scratch = TraceScratch::default();
                    for robust in [false, true] {
                        let old = trace_chi(
                            &ev.tr_t,
                            &ev.tr_f,
                            &ratio,
                            start,
                            &ev,
                            1.0,
                            ev.sigma_hz,
                            5.0,
                            robust,
                            &mut scratch,
                        );
                        let corrected = trace_chi(
                            &ev.tr_t,
                            &ev.tr_f,
                            &ratio,
                            start,
                            &ev,
                            factor,
                            ev.sigma_hz,
                            5.0,
                            robust,
                            &mut scratch,
                        );
                        assert!(old.chi > 12.0, "the old bounds refuse {key}: {old:?}");
                        assert!(corrected.chi < 0.02, "{key}: {corrected:?}");
                        assert!((corrected.f0 - emitted).abs() < 0.02);
                        assert_eq!(corrected.cov, 1.0);
                    }
                    tracks.push(tr);
                    events.push(ev);
                }
                let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
                let mut p = SearchParams::new(
                    start,
                    start,
                    600.0,
                    BBox::new(
                        lat - 50.0 / mlat,
                        lon - 50.0 / mlon,
                        lat + 50.0 / mlat,
                        lon + 50.0 / mlon,
                    ),
                );
                p.refine_half_m = 100.0;
                let case = TwoCase {
                    tracks,
                    events,
                    p,
                    t_s: start,
                    obs: (lat, lon),
                };
                let dem = FlatElevation(0.0);
                let atmo = fdop_types::atmo::UniformAtmosphere(medium);
                let o = observer(lat, lon, &dem);
                let index = TimeIndex::new(&case.tracks);
                for (i, ev) in case.events.iter().enumerate() {
                    let (chi, matched, ti) = best_confirmer(
                        &o,
                        start,
                        ev,
                        &case.tracks,
                        &index,
                        &case.p,
                        &atmo,
                        &[],
                    )
                    .expect("the same source-tone conversion must reach confirmation");
                    assert_eq!(ti as usize, i);
                    assert!(chi < 0.02 && matched.coverage >= 0.99);
                }
                check_wind_delayed_case(&case, medium, run_case(&case, medium));
            }
        }
    }

    fn profiled_tone_measurement(half: i32) -> MeasuredEvent {
        use crate::detect::Detection;
        use crate::fit::{Side, fit_constant_velocity};
        use crate::measure::EventQuality;
        use crate::trace::Trace;

        let (c, emitted, speed, distance) = (343.0, 112.0, 100.0, 7000.0);
        let mut trace = Trace::default();
        for k in -half..=half {
            // Independent emission times, ranges and radial velocities generate
            // the observations; fitting does not generate its own expected curve.
            let tau = 0.2 * k as f64;
            let range = (distance * distance + speed * speed * tau * tau).sqrt();
            trace.t.push(1000.0 + tau + range / c);
            trace.f.push(
                emitted * c / (c + speed * speed * tau / range)
                    + 0.2 * (1.731 * k as f64 + 0.37).sin(),
            );
            trace.snr.push(20.0);
        }
        let fit = fit_constant_velocity(&trace.t, &trace.f, c, Side::Both).unwrap();
        let b = fit.best;
        let approach = b.t0r - trace.t[0];
        let recede = trace.t.last().unwrap() - b.t0r;
        // This ridge has one continuous stretch through the central 80% of
        // the model's drop. Verify the production continuity limits, then use
        // its endpoint medians rather than letting noisy extrema claim support.
        let central: Vec<_> = trace
            .t
            .iter()
            .zip(&trace.f)
            .filter_map(|(&t, &f)| {
                let model = cv_curve(t, b.f0, b.v, b.d, b.t0e, c);
                (0.1..=0.9)
                    .contains(&((fit.f_pre - model) / (fit.f_pre - fit.f_post)))
                    .then_some((t, f, f - model))
            })
            .collect();
        assert!(central.len() >= 5);
        assert!(
            central
                .windows(2)
                .all(|p| p[1].0 - p[0].0 <= 3.0 && (p[1].2 - p[0].2).abs() <= 2.0)
        );
        let wing = (central.len() / 4).clamp(2, 10);
        let mut first: Vec<_> = central[..wing].iter().map(|p| p.1).collect();
        let mut last: Vec<_> = central[central.len() - wing..]
            .iter()
            .map(|p| p.1)
            .collect();
        let drop = (crate::spectro::median_f64(&mut first) - crate::spectro::median_f64(&mut last))
            .max(0.0)
            / (0.8 * (fit.f_pre - fit.f_post));
        // Search-level trace evidence, not a detection/PCM claim. Keep the
        // measurement prerequisites and the actual fitter's warnings intact.
        assert_eq!(fit.diagnostics.n_inliers, trace.len());
        assert!(trace.len() >= 80 && approach > 8.0 && recede > 8.0 && drop > 0.15);
        assert!(b.rmse < 0.2 && (28.0..=0.8 * c).contains(&b.v));
        assert!((200.0..=25_000.0).contains(&b.d));
        let measured = MeasuredEvent {
            id: "profiled-tone".into(),
            detection: Detection {
                id: 0,
                t0r: b.t0r,
                f0: b.f0,
                v: b.v,
                d: b.d,
                score: 10.0,
                score_approach: 10.0,
                score_recede: 10.0,
                half_s: 0.2 * half as f64,
                harmonic_of: None,
                harmonics: vec![],
                from_contrast: false,
            },
            quality: EventQuality {
                n_points: trace.len(),
                span_approach_s: approach,
                span_recede_s: recede,
                drop_traversed: drop,
                median_snr_db: 20.0,
                rmse_hz: b.rmse,
                score: 20.0 * fit.diagnostics.n_eff.sqrt(),
                ok: true,
                reseeded: false,
                reasons: vec![],
            },
            fit: Some(fit),
            trace,
            win_s: 1.0,
            spec: None,
        };
        assert!(measured.is_aircraft_like());
        measured
    }

    #[test]
    fn accepted_tone_profiles_reach_exact_search_and_confirmation() {
        let measured = profiled_tone_measurement(60);
        let fit = measured.fit.as_ref().unwrap();
        let event = SearchEvent::from_measured(&measured, 0.0).unwrap();
        assert!(!event.misfit, "keep the actual measured model flags");
        let mut original = event.clone();
        original.f0_tol = (0.04 * event.f0).max(4.0);
        let cutoff = fit.best.rmse.powi(2)
            * fit.diagnostics.n_inliers as f64
            * (1.0 + fit.diagnostics.delta);
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let dem = FlatElevation(0.0);
        let prop = Prop::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let o = observer(lat, lon, &dem);
        // These independent, physically plausible nuisance solutions fit the
        // observed short arc inside its existing F-test cutoff. Their received
        // centres need not coincide with the best straight-line estimate.
        for epoch in [0.0, 1_783_000_000.0] {
            for (emitted, distance, emission_cpa, direction) in [
                (106.0, 4585.79779005_f64, 1020.490183, 1.0),
                (118.0, 3722.62333651_f64, 997.95705647, -1.0),
            ] {
                let tr = straight_track(
                    &enu,
                    [
                        0.0,
                        (distance * distance - 1000.0_f64.powi(2)).sqrt(),
                        1000.0 + MIC_HEIGHT_M,
                    ],
                    [direction * 80.0, 0.0, 0.0],
                    epoch + emission_cpa,
                    epoch + 700.0,
                    epoch + 1400.0,
                    2.0,
                );
                let cpa = tr
                    .cpa_nearest_time(o.x, epoch + emission_cpa, 30.0)
                    .unwrap();
                let sse: f64 = event
                    .tr_t
                    .iter()
                    .zip(&event.tr_f)
                    .map(|(&t, &f)| {
                        let ratio = tr.solve_emission_p(epoch + t, o.x, &prop, None).unwrap().2;
                        (emitted * ratio - f).powi(2)
                    })
                    .sum();
                assert!(sse < cutoff, "{emitted} Hz: accepted SSE {sse} < {cutoff}");
                assert!((fit.ranges_generous.f0[0]..=fit.ranges_generous.f0[1]).contains(&emitted));
                assert!((emitted - event.f0).abs() > original.f0_tol);
                assert!(gates_ok(&event, &cpa, &prop, 0.0));
                let tracks = [tr];
                let index = TimeIndex::new(&tracks);
                let p = SearchParams::new(
                    epoch,
                    epoch,
                    1200.0,
                    BBox::new(lat - 0.01, lon - 0.01, lat + 0.01, lon + 0.01),
                );
                assert!(
                    best_confirmer(&o, epoch, &original, &tracks, &index, &p, &atmo, &[]).is_none(),
                    "the old point-estimate tone clip must lose this admitted trajectory"
                );
                let (chi, matched, ti) =
                    best_confirmer(&o, epoch, &event, &tracks, &index, &p, &atmo, &[])
                        .expect("an accepted tone alternative must reach exact confirmation");
                assert_eq!(ti, 0);
                assert!(chi < 1.0 && matched.coverage == 1.0);
                assert!((matched.f0 - emitted).abs() < 0.01);
                let assign = [(0, 0, cpa.t_e)];
                let point = eval_point(
                    &o,
                    &assign,
                    std::slice::from_ref(&event),
                    &tracks,
                    &p,
                    &atmo,
                    true,
                    true,
                    false,
                )
                .expect("the same profiled tone must reach the fine search");
                assert!(point.chis[0].chi < 1.0 && point.chis[0].cov == 1.0);
                eprintln!(
                    "profile tone {emitted} Hz epoch {epoch}: admitted SSE {sse:.6}/{cutoff:.6}, exact chi {chi:.6}"
                );
            }
        }
    }

    #[test]
    fn constrained_tone_profile_keeps_the_existing_search_tolerance() {
        let measured = profiled_tone_measurement(400);
        let fit = measured.fit.as_ref().unwrap();
        let event = SearchEvent::from_measured(&measured, 0.0).unwrap();
        let original = (0.04 * event.f0).max(4.0);
        assert!(
            fit.ranges_generous
                .f0
                .iter()
                .all(|f| (f - event.f0).abs() < original)
        );
        assert_eq!(event.f0_tol.to_bits(), original.to_bits());
    }

    // Supply a synthetic traced ridge to the actual fitter and measured-event adapter.
    // Detection and spectral tracing are outside these search regressions.
    #[allow(clippy::too_many_arguments)]
    fn fitted_wind_event(
        id: &str,
        tr: &TrackModel,
        x: V3,
        start: f64,
        emitted: f64,
        cpa_time: f64,
        half: usize,
        prop: &Prop,
    ) -> SearchEvent {
        use crate::detect::Detection;
        use crate::fit::{Side, fit_constant_velocity};
        use crate::measure::EventQuality;
        use crate::trace::Trace;

        let cpa = tr.cpa_nearest_time(x, cpa_time, 100.0).unwrap();
        let heard = cpa.t_r_p(prop);
        let mut trace = Trace::default();
        for k in 0..=2 * half {
            let t = heard - half as f64 + k as f64;
            let ratio = tr.solve_emission_p(t, x, prop, None).unwrap().2;
            let noise = 0.02 * (1.7 * k as f64).sin() + 0.01 * (0.41 * k as f64).sin();
            trace.t.push(t - start);
            trace.f.push(emitted * ratio + noise);
            trace.snr.push(20.0);
        }
        let fit = fit_constant_velocity(&trace.t, &trace.f, 343.0, Side::Both).unwrap();
        let b = fit.best;
        let approach = b.t0r - trace.t[0];
        let recede = trace.t.last().unwrap() - b.t0r;
        let drop = (trace.f[0] - trace.f.last().unwrap()) / (0.8 * (fit.f_pre - fit.f_post));
        assert!(trace.len() >= 80 && approach > 8.0 && recede > 8.0 && drop > 0.15);
        assert!(b.rmse < 0.03 && (28.0..=0.8 * 343.0).contains(&b.v));
        assert!((200.0..=12_000.0).contains(&b.d));
        let measured = MeasuredEvent {
            id: id.into(),
            detection: Detection {
                id: 0,
                t0r: b.t0r,
                f0: b.f0,
                v: b.v,
                d: b.d,
                score: 10.0,
                score_approach: 10.0,
                score_recede: 10.0,
                half_s: half as f64,
                harmonic_of: None,
                harmonics: vec![],
                from_contrast: false,
            },
            quality: EventQuality {
                n_points: trace.len(),
                span_approach_s: approach,
                span_recede_s: recede,
                drop_traversed: drop,
                median_snr_db: 20.0,
                rmse_hz: b.rmse,
                score: 20.0 * fit.diagnostics.n_eff.sqrt(),
                ok: true,
                reseeded: false,
                reasons: vec![],
            },
            fit: Some(fit),
            trace,
            win_s: 1.0,
            spec: None,
        };
        assert!(measured.is_aircraft_like());
        let ev = SearchEvent::from_measured(&measured, 3.0).unwrap();
        assert!(
            ev.t_tol <= 3.001,
            "the ordinary measured time floor must remain sufficient: {ev:?}"
        );
        assert!((start + ev.t_rec - cpa.t_r_fit_p(prop)).abs() < 0.05);
        assert!(gates_ok(&ev, &cpa, prop, 0.0));
        ev
    }

    #[test]
    fn measured_wind_geometry_reaches_search_and_confirmation() {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let medium = fdop_types::atmo::Medium {
            c: 320.0,
            wind_e: -80.0,
            wind_n: -60.0,
        };
        let prop = Prop::from_medium(&medium, &enu);
        let atmo = fdop_types::atmo::UniformAtmosphere(medium);
        let dem = FlatElevation(0.0);
        let o = observer(lat, lon, &dem);
        for start in [0.0, 1_788_895_000.0] {
            let mut tracks = Vec::new();
            let mut events = Vec::new();
            for (key, position, velocity, at, emitted) in [
                ("A", [0.0, 2800.0, 1200.0], [180.0, 0.0, 0.0], 180.0, 180.0),
                ("B", [2800.0, 0.0, 1200.0], [0.0, 170.0, 0.0], 480.0, 230.0),
            ] {
                let mut position = position;
                position[2] += MIC_HEIGHT_M;
                // Headwind compresses the received approach: A's first sample near
                // 98 s was emitted near -163 s, before the old -100 s track boundary.
                let mut tr = straight_track(
                    &enu,
                    position,
                    velocity,
                    start + at,
                    start - 300.0,
                    start + 900.0,
                    5.0,
                );
                tr.key = key.into();
                // Use the actual fit and its ordinary generous intervals; no test-only
                // widening may hide the former speed-gate rejection.
                let ev = fitted_wind_event(key, &tr, o.x, start, emitted, start + at, 90, &prop);
                let cpa = tr.cpa_nearest_time(o.x, start + at, 100.0).unwrap();
                let old_scale = (prop.c + dot(cpa.vel, prop.w) / prop.c) / ev.c_fit;
                assert!(
                    cpa.speed < ev.v_gate[0] * old_scale,
                    "the former common scale must exclude the real aircraft: {key}"
                );
                assert!(gates_ok(&ev, &cpa, &prop, 0.0));
                for speed in [true, false] {
                    let mut wrong = ev.clone();
                    let gate = if speed {
                        &mut wrong.v_gate
                    } else {
                        &mut wrong.d_gate
                    };
                    for bound in gate {
                        *bound *= 0.5;
                    }
                    assert!(!gates_ok(&wrong, &cpa, &prop, 0.0));
                }
                tracks.push(tr);
                events.push(ev);
            }
            let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
            let mut p = SearchParams::new(
                start,
                start,
                800.0,
                BBox::new(
                    lat - 25.0 / mlat,
                    lon - 25.0 / mlon,
                    lat + 25.0 / mlat,
                    lon + 25.0 / mlon,
                ),
            );
            p.refine_half_m = 100.0;
            let case = TwoCase {
                tracks,
                events,
                p,
                t_s: start,
                obs: (lat, lon),
            };
            let tix = TimeIndex::new(&case.tracks);
            for (i, ev) in case.events.iter().enumerate() {
                let (chi, matched, ti) =
                    best_confirmer(&o, start, ev, &case.tracks, &tix, &case.p, &atmo, &[])
                        .expect("the measured wind geometry must reach exact confirmation");
                assert_eq!(ti as usize, i);
                assert!(chi < 0.01 && matched.coverage >= 0.99);
                let mut wrong = ev.clone();
                wrong.t_rec += 30.0;
                assert!(
                    best_confirmer(&o, start, &wrong, &case.tracks, &tix, &case.p, &atmo, &[])
                        .is_none()
                );
            }
            let result = check_wind_delayed_case(&case, medium, run_case(&case, medium));
            let inputs = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: case.events.iter().map(|ev| ev.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let nulls: Vec<_> = case
                .events
                .iter()
                .map(|ev| EventNull {
                    event: ev.id.clone(),
                    gate_nats: 6.0,
                    ..EventNull::default()
                })
                .collect();
            let fresh = refresh_refined_candidate(
                &result.candidates[0],
                &refinement_at(lat, lon, start),
                &inputs,
                &case.events,
                &case.p,
                &nulls,
                &tix,
            )
            .expect("the recovered matches must survive final exact reevaluation");
            assert_eq!(fresh.n_explained, 2);
            assert!(fresh.events.iter().all(|m| m.chi < 0.01));
        }
    }

    #[test]
    fn oblique_wind_fitted_centres_reach_pair_search_confirmation_and_refinement() {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let medium = fdop_types::atmo::Medium {
            c: 343.0,
            wind_e: 65.0,
            wind_n: 65.0,
        };
        let prop = Prop::from_medium(&medium, &enu);
        let atmo = fdop_types::atmo::UniformAtmosphere(medium);
        let dem = FlatElevation(0.0);
        for start in [0.0, 1_788_895_000.0] {
            let mut tracks = Vec::new();
            let mut events = Vec::new();
            for (key, position, velocity, at, emitted) in [
                ("A", [0.0, 11_000.0, 1500.0], [70.0, 0.0, 0.0], 240.0, 350.0),
                ("B", [11_000.0, 0.0, 1500.0], [0.0, 70.0, 0.0], 720.0, 479.0),
            ] {
                let mut position = position;
                position[2] += MIC_HEIGHT_M;
                let mut tr = straight_track(
                    &enu,
                    position,
                    velocity,
                    start + at,
                    start - 200.0,
                    start + 1300.0,
                    5.0,
                );
                tr.key = key.into();
                let ev = fitted_wind_event(key, &tr, x, start, emitted, start + at, 180, &prop);
                let cpa = tr.cpa_nearest_time(x, start + at, 100.0).unwrap();
                assert!(
                    (cpa.t_r_p(&prop) - start - ev.t_rec).abs() > ev.t_tol + 3.0,
                    "the former geometric-arrival gate must reject this measured curve"
                );
                tracks.push(tr);
                events.push(ev);
            }
            let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
            let mut p = SearchParams::new(
                start,
                start,
                1100.0,
                BBox::new(
                    lat - 25.0 / mlat,
                    lon - 25.0 / mlon,
                    lat + 25.0 / mlat,
                    lon + 25.0 / mlon,
                ),
            );
            p.refine_half_m = 100.0;
            let case = TwoCase {
                tracks,
                events,
                p,
                t_s: start,
                obs: (lat, lon),
            };
            let o = observer(lat, lon, &dem);
            let tix = TimeIndex::new(&case.tracks);
            for (i, ev) in case.events.iter().enumerate() {
                let (chi, matched, ti) =
                    best_confirmer(&o, start, ev, &case.tracks, &tix, &case.p, &atmo, &[])
                        .expect("a measured oblique-wind curve must confirm at the true clock");
                assert_eq!(ti as usize, i);
                assert!(chi < 0.01 && matched.coverage >= 0.99);
                let cpa = case.tracks[i]
                    .cpa_nearest_time(x, start + [240.0, 720.0][i], 100.0)
                    .unwrap();
                assert!((matched.t_cpa_heard_utc - cpa.t_r_p(&prop)).abs() < 0.002);
                let mut wrong = ev.clone();
                wrong.t_rec += 30.0;
                assert!(
                    best_confirmer(&o, start, &wrong, &case.tracks, &tix, &case.p, &atmo, &[],)
                        .is_none()
                );
            }
            let result = check_wind_delayed_case(&case, medium, run_case(&case, medium));
            let inputs = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: case.events.iter().map(|ev| ev.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let nulls: Vec<_> = case
                .events
                .iter()
                .map(|ev| EventNull {
                    event: ev.id.clone(),
                    gate_nats: 6.0,
                    ..EventNull::default()
                })
                .collect();
            let fresh = refresh_refined_candidate(
                &result.candidates[0],
                &refinement_at(lat, lon, start),
                &inputs,
                &case.events,
                &case.p,
                &nulls,
                &tix,
            )
            .expect("the same fitted clock must survive final candidate reevaluation");
            assert_eq!(fresh.n_explained, 2);
            assert!(fresh.events.iter().all(|m| m.chi < 0.01));
            let explained = explain_at(
                &inputs,
                &case.p,
                lat,
                lon,
                start,
                1.0,
                &[("A".into(), "A".into()), ("B".into(), "B".into())],
            )
            .unwrap();
            assert!((explained.t_start_utc - start).abs() < 0.1);
            assert!(explained.events.iter().all(|m| m.chi < 0.01));
        }
    }

    #[test]
    fn fitted_centres_before_emission_keep_late_hypotheses_and_heard_passes() {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let medium = fdop_types::atmo::Medium {
            c: 343.0,
            wind_e: -85.0,
            wind_n: -130.0,
        };
        let prop = Prop::from_medium(&medium, &enu);
        let atmo = fdop_types::atmo::UniformAtmosphere(medium);
        let dem = FlatElevation(0.0);
        let o = observer(lat, lon, &dem);
        for start in [0.0, 1_788_895_000.0] {
            let mut tr = straight_track(
                &enu,
                [0.0, 8000.0, 1200.0 + MIC_HEIGHT_M],
                [25.0, 0.0, 0.0],
                start + 360.0,
                start - 400.0,
                start + 1000.0,
                5.0,
            );
            tr.key = "late-cpa".into();
            let ev = fitted_wind_event(
                "late-cpa",
                &tr,
                o.x,
                start,
                350.0,
                start + 360.0,
                240,
                &prop,
            );
            let cpa = tr.cpa_nearest_time(o.x, start + 360.0, 100.0).unwrap();
            let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
            let p = SearchParams::new(
                start,
                start,
                900.0,
                BBox::new(
                    lat - 25.0 / mlat,
                    lon - 25.0 / mlon,
                    lat + 25.0 / mlat,
                    lon + 25.0 / mlon,
                ),
            );
            assert!(
                start + ev.t_rec + ev.t_tol + 5.0 < cpa.t_e - 8.0,
                "the former upper crop must end before this region's CPA crossing"
            );
            let tracks = [tr];
            let index = TimeIndex::new(&tracks);
            let frame = Frame::new(&p.region);
            let cloud = hypotheses(
                &ev,
                &tracks,
                &p,
                &frame,
                &dem,
                &atmo,
                start - 86_400.0,
                10_000,
            );
            assert!(cloud.count > 0 && cloud.stored.is_some());
            let limited = hypotheses(&ev, &tracks, &p, &frame, &dem, &atmo, start - 86_400.0, 0);
            assert_eq!(cloud.count, limited.count);
            assert!(limited.stored.is_none());
            let (chi, matched, _) = best_confirmer(&o, start, &ev, &tracks, &index, &p, &atmo, &[])
                .expect("the same measured pass must remain available as a confirmer");
            assert!(chi < 0.01 && matched.coverage >= 0.99);
            assert!((matched.t_cpa_heard_utc - cpa.t_r_p(&prop)).abs() < 0.002);

            // A nearby detected pass must not become an unheard-aircraft veto merely
            // because its fitted centre differs from a nominal still-air arrival by >25 s.
            let candidate = Candidate {
                t_start_utc: start,
                events: vec![EventMatch {
                    d: 20_000.0,
                    ..EventMatch::default()
                }],
                ..Candidate::default()
            };
            assert!((cpa.t_r(p.c) - start - ev.t_rec).abs() > 25.0);
            assert!(
                unheard_passes(&candidate, &o, &tracks, &index, &[ev.t_rec], &p, &atmo,).is_empty()
            );
            for heard in [vec![], vec![ev.t_rec + 30.0]] {
                let silent = unheard_passes(&candidate, &o, &tracks, &index, &heard, &p, &atmo);
                assert_eq!(
                    silent.len(),
                    1,
                    "the unchanged hearing window still applies"
                );
                assert!(silent[0].starts_with("late-cpa "));
            }
        }
    }

    #[test]
    fn narrow_region_between_cross_track_samples_locates_observer() {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let t_s = 1_788_895_000.0;
        let med = fdop_types::atmo::Medium::still(343.0);
        let prop = Prop::from_medium(&med, &enu);
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        // The roughly 200 m-wide box lies between b=0 and b=350 m on both tracks.
        // The original distance-only fallback also lands outside it, even though the
        // observer and both complete traces satisfy the unchanged acoustic gates.
        for (key, position, velocity, t_cpa, f0) in [
            ("A", [0.0, 175.0, 1000.0], [90.0, 0.0, 0.0], 120.0, 112.7),
            ("B", [175.0, 0.0, 1000.0], [0.0, 95.0, 0.0], 360.0, 149.3),
        ] {
            let mut tr = straight_track(
                &enu,
                position,
                velocity,
                t_s + t_cpa,
                t_s - 200.0,
                t_s + 800.0,
                5.0,
            );
            tr.key = key.into();
            let ev = synth_event(key, &tr, x, t_s, f0, 343.0, t_s + t_cpa, &prop);
            let cpa = tr.cpa_nearest_time(x, t_s + t_cpa, 30.0).unwrap();
            assert!(gates_ok(&ev, &cpa, &prop, 0.0));
            tracks.push(tr);
            events.push(ev);
        }
        let mut p = SearchParams::new(
            t_s,
            t_s,
            600.0,
            BBox::new(lat - 0.0009, lon - 0.0012, lat + 0.0009, lon + 0.0012),
        );
        p.refine_half_m = 200.0;
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let frame = Frame::new(&p.region);
        let counts: Vec<_> = events
            .iter()
            .map(|ev| {
                hypotheses(ev, &tracks, &p, &frame, &dem, &atmo, t_s - 86_400.0, 10_000).count
            })
            .collect();
        assert!(
            counts.iter().all(|&n| n > 0),
            "both in-region flyovers need hypotheses: {counts:?}"
        );
        let inputs = SearchInputs {
            heard_times: events.iter().map(|ev| ev.t_rec).collect(),
            events,
            tracks: &tracks,
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let result = run(&inputs, &p, &|_| {});
        let winner = result
            .candidates
            .first()
            .unwrap_or_else(|| panic!("in-region flyovers were lost: {:?}", result.funnel));
        for key in ["A", "B"] {
            assert!(
                winner
                    .events
                    .iter()
                    .any(|m| m.event == key && m.flight == key)
            );
        }
        assert!(haversine_m(lat, lon, winner.lat, winner.lon) < 75.0);
        assert!((winner.t_start_utc - t_s).abs() < 0.2);
        assert!(result.funnel.truncated.is_empty());
    }

    #[test]
    fn known_clock_hillside_flyovers_reach_the_hypothesis_join() {
        struct Slope {
            lat: f64,
            lon: f64,
            grade: f64,
        }
        impl Elevation for Slope {
            fn elev_m(&self, lat: f64, lon: f64) -> f64 {
                let (mlat, mlon) = fdop_types::geo::m_per_deg(self.lat);
                1000.0 + self.grade * ((lon - self.lon) * mlon + (lat - self.lat) * mlat)
            }
            fn describe(&self) -> String {
                "synthetic planar hillside".into()
            }
        }
        let (lat, lon) = (40.876466, -73.524951);
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        let start = 1_788_895_000.0;
        let enu = Enu::new(lat, lon, 1000.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        // At each true CPA, source-minus-observer is perpendicular to velocity.
        // One track climbs and the other descends; their horizontal headings cross.
        for (key, pos, vel, dt, f0) in [
            (
                "A",
                [-400.0, 6500.0, 1760.0 + MIC_HEIGHT_M],
                [110.0, 0.0, 25.0],
                120.0,
                112.7,
            ),
            (
                "B",
                [6500.0, 400.0, 2000.0 + MIC_HEIGHT_M],
                [0.0, 100.0, -20.0],
                360.0,
                149.3,
            ),
        ] {
            let mut tr = straight_track(
                &enu,
                pos,
                vel,
                start + dt,
                start - 200.0,
                start + 800.0,
                5.0,
            );
            tr.key = key.into();
            let mut ev = synth_event(
                key,
                &tr,
                x,
                start,
                f0,
                343.0,
                start + dt,
                &Prop::still(343.0),
            );
            ev.t_tol = 1.0;
            let cpa = tr.cpa_nearest_time(x, start + dt, 100.0).unwrap();
            assert!(gates_ok(&ev, &cpa, &Prop::still(343.0), 0.0));
            tracks.push(tr);
            events.push(ev);
        }
        let mut p = SearchParams::new(
            start,
            start,
            600.0,
            BBox::new(
                lat - 25.0 / mlat,
                lon - 25.0 / mlon,
                lat + 25.0 / mlat,
                lon + 25.0 / mlon,
            ),
        );
        p.refine_half_m = 100.0;
        let frame = Frame::new(&p.region);
        let t_base = start - 86_400.0;
        for grade in [0.0, 0.1, 0.2, -0.2] {
            let dem = Slope { lat, lon, grade };
            let generate = |ev: &SearchEvent, params: &SearchParams, cap: usize| {
                hypotheses(ev, &tracks, params, &frame, &dem, &atmo, t_base, cap)
            };
            let clouds: Vec<_> = events.iter().map(|ev| generate(ev, &p, 10_000)).collect();
            let counts: Vec<_> = clouds.iter().map(|h| h.count).collect();
            assert!(counts.iter().all(|&n| n > 0), "slope {grade}: {counts:?}");
            if grade == 0.0 {
                // Observed on the immutable implementation before the hillside retry.
                assert_eq!(counts, vec![1, 1]);
            }
            for (i, (ev, cloud)) in events.iter().zip(&clouds).enumerate() {
                assert!(
                    cloud
                        .stored
                        .as_ref()
                        .unwrap()
                        .iter()
                        .any(|h| h.trk as usize == i)
                );
                let limited = generate(ev, &p, 0);
                assert_eq!(limited.count, cloud.count);
                assert!(limited.stored.is_none());
                let mut wrong_clock = p.clone();
                wrong_clock.start_lo += 30.0;
                wrong_clock.start_hi += 30.0;
                assert_eq!(generate(ev, &wrong_clock, 10_000).count, 0);
                let mut gap = p.clone();
                gap.max_gap_s = 4.0; // these track knots are five seconds apart
                assert_eq!(generate(ev, &gap, 10_000).count, 0);
                let mut below_ground = p.clone();
                below_ground.min_agl_m = 5000.0;
                assert_eq!(generate(ev, &below_ground, 10_000).count, 0);
                let mut too_slow = ev.clone();
                too_slow.v_gate = [5.0, 30.0];
                assert_eq!(generate(&too_slow, &p, 10_000).count, 0);
                let mut too_close = ev.clone();
                too_close.d_gate = [20.0, 30.0];
                assert_eq!(generate(&too_close, &p, 10_000).count, 0);
            }
            let result = run(
                &SearchInputs {
                    events: events.clone(),
                    tracks: &tracks,
                    heard_times: events.iter().map(|ev| ev.t_rec).collect(),
                    coarse_dem: &dem,
                    fine_dem: &dem,
                    atmo: &atmo,
                },
                &p,
                &|_| {},
            );
            let top = result
                .candidates
                .first()
                .unwrap_or_else(|| panic!("hillside {grade}: no location; {:?}", result.funnel));
            for key in ["A", "B"] {
                assert!(
                    top.events
                        .iter()
                        .any(|m| { m.event == key && m.flight == key && m.core && m.chi < 1.0 })
                );
            }
            let error = haversine_m(lat, lon, top.lat, top.lon);
            assert!(error < 75.0, "hillside {grade}: error {error} m");
            assert!((top.t_start_utc - start).abs() < 0.2);
            assert!(result.funnel.truncated.is_empty());
            eprintln!(
                "hillside {grade}: counts {counts:?}, error {error:.6} m, clock {:.6} s",
                top.t_start_utc - start
            );
        }
    }

    #[test]
    fn a_wider_clock_window_keeps_hillside_flyovers_joinable() {
        struct Basin {
            lat: f64,
            lon: f64,
            relief: f64,
        }
        impl Elevation for Basin {
            fn elev_m(&self, lat: f64, lon: f64) -> f64 {
                let (mlat, mlon) = fdop_types::geo::m_per_deg(self.lat);
                let radius = ((lat - self.lat) * mlat).hypot((lon - self.lon) * mlon);
                1000.0 + self.relief * (radius / 6000.0).clamp(0.0, 1.0)
            }
            fn describe(&self) -> String {
                "synthetic basin and surrounding plateau".into()
            }
        }
        let (lat, lon) = (40.876466, -73.524951);
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        let enu = Enu::new(lat, lon, 1000.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let prop = Prop::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        // Flat terrain and level flight preserve their successful searches. Only the
        // combination of relief and vertical motion shifts the coarse CPA materially.
        for (relief, climb) in [(0.0, 25.0), (3000.0, 0.0), (3000.0, 25.0)] {
            let dem = Basin { lat, lon, relief };
            for start in [0.0, 1_788_895_000.0] {
                let mut tracks = Vec::new();
                let mut events = Vec::new();
                for (key, pos, vel, dt, f0) in [
                    (
                        "A",
                        [-6000.0 * climb / 70.0, 6500.0, 6000.0 + MIC_HEIGHT_M],
                        [70.0, 0.0, climb],
                        120.0,
                        112.7,
                    ),
                    (
                        "B",
                        [6500.0, 6000.0 * climb / 65.0, 6000.0 + MIC_HEIGHT_M],
                        [0.0, 65.0, -climb],
                        360.0,
                        149.3,
                    ),
                ] {
                    let mut tr = straight_track(
                        &enu,
                        pos,
                        vel,
                        start + dt,
                        start + dt - 100.0,
                        start + dt + 100.0,
                        5.0,
                    );
                    tr.key = key.into();
                    // The whole retained pass stays airborne over the plateau and within
                    // the track builder's default vertical-speed limit.
                    for &t in &tr.t {
                        let ((la, lo, height), velocity) = tr.geo_at(t);
                        assert!(height - dem.elev_m(la, lo) > 500.0);
                        assert!(
                            velocity[2].abs() < crate::track::BuildParams::default().max_vz_mps
                        );
                    }
                    let mut ev = synth_event(key, &tr, x, start, f0, 343.0, start + dt, &prop);
                    ev.sigma_hz = (0.002 * ev.f0).max(0.12);
                    ev.f0_tol = (0.04 * ev.f0).max(4.0);
                    let cpa = tr.cpa_nearest_time(x, start + dt, 100.0).unwrap();
                    assert!(gates_ok(&ev, &cpa, &prop, 0.0));
                    tracks.push(tr);
                    events.push(ev);
                }
                for clock_half in [0.0, 60.0] {
                    let mut p = SearchParams::new(
                        start - clock_half,
                        start + clock_half,
                        600.0,
                        BBox::new(
                            lat - 200.0 / mlat,
                            lon - 200.0 / mlon,
                            lat + 200.0 / mlat,
                            lon + 200.0 / mlon,
                        ),
                    );
                    p.refine_half_m = 100.0;
                    let result = run(
                        &SearchInputs {
                            events: events.clone(),
                            tracks: &tracks,
                            heard_times: events.iter().map(|ev| ev.t_rec).collect(),
                            coarse_dem: &dem,
                            fine_dem: &dem,
                            atmo: &atmo,
                        },
                        &p,
                        &|_| {},
                    );
                    let top = result.candidates.first().unwrap_or_else(|| {
                        panic!(
                            "relief {relief}, climb {climb}, clock half-width {clock_half} at {start} lost the hillside pair: {:?}",
                            result.funnel
                        )
                    });
                    for key in ["A", "B"] {
                        assert!(top.events.iter().any(|m| {
                            m.event == key && m.flight == key && m.core && m.chi < 1.0
                        }));
                    }
                    let error = haversine_m(lat, lon, top.lat, top.lon);
                    assert!(
                        error < 75.0,
                        "relief {relief}, climb {climb}: error {error} m"
                    );
                    assert!((top.t_start_utc - start).abs() < 0.2);
                    assert!(result.funnel.truncated.is_empty());
                    eprintln!(
                        "relief {relief}, climb {climb}, clock half-width {clock_half}, epoch {start}: error {error:.6} m, clock {:.6} s",
                        top.t_start_utc - start
                    );
                }
            }
        }
    }

    #[test]
    fn hillside_cpa_survives_an_approximate_distance_rejection() {
        struct Slope {
            lat: f64,
            lon: f64,
            grade: f64,
        }
        impl Elevation for Slope {
            fn elev_m(&self, lat: f64, lon: f64) -> f64 {
                let (mlat, mlon) = fdop_types::geo::m_per_deg(self.lat);
                1000.0 + self.grade * ((lon - self.lon) * mlon + (lat - self.lat) * mlat)
            }
            fn describe(&self) -> String {
                "synthetic planar hillside".into()
            }
        }
        let (lat, lon) = (40.876466, -73.524951);
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        let start = 1_788_895_000.0;
        let enu = Enu::new(lat, lon, 1000.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let mut p = SearchParams::new(
            start,
            start,
            600.0,
            BBox::new(
                lat - 25.0 / mlat,
                lon - 25.0 / mlon,
                lat + 25.0 / mlat,
                lon + 25.0 / mlon,
            ),
        );
        p.refine_half_m = 100.0;
        let frame = Frame::new(&p.region);
        let t_base = start - 86_400.0;
        // Sample different phases of the regular cross-track grid. The 40% hillside
        // previously lost both flights before the exact CPA/clock retry was reachable.
        for across in [6500.0, 6650.0, 7000.0] {
            let mut tracks = Vec::new();
            let mut events = Vec::new();
            for (key, pos, vel, dt, f0) in [
                (
                    "A",
                    [-1000.0, across, 6000.0 + MIC_HEIGHT_M],
                    [90.0, 0.0, 15.0],
                    120.0,
                    112.7,
                ),
                (
                    "B",
                    [across, 6000.0 * 15.0 / 95.0, 6000.0 + MIC_HEIGHT_M],
                    [0.0, 95.0, -15.0],
                    360.0,
                    149.3,
                ),
            ] {
                let mut tr = straight_track(
                    &enu,
                    pos,
                    vel,
                    start + dt,
                    start - 200.0,
                    start + 800.0,
                    5.0,
                );
                tr.key = key.into();
                let mut ev = synth_event(
                    key,
                    &tr,
                    x,
                    start,
                    f0,
                    343.0,
                    start + dt,
                    &Prop::still(343.0),
                );
                let cpa = tr.cpa_nearest_time(x, start + dt, 100.0).unwrap();
                // Keep the ordinary 3 s timing and full 25% multiplicative distance
                // floor, with the true range near its upper edge, not a narrow gate.
                ev.d_gate = [cpa.d * 1.001 / (1.25 * 1.25), cpa.d * 1.001];
                assert!(gates_ok(&ev, &cpa, &Prop::still(343.0), 0.0));
                tracks.push(tr);
                events.push(ev);
            }
            for grade in [0.0, 0.2, 0.4, -0.4] {
                let dem = Slope { lat, lon, grade };
                let generate = |ev: &SearchEvent, params: &SearchParams, cap: usize| {
                    hypotheses(ev, &tracks, params, &frame, &dem, &atmo, t_base, cap)
                };
                for (i, ev) in events.iter().enumerate() {
                    let cloud = generate(ev, &p, 10_000);
                    // At these two lattice-aligned offsets the original in-box fallback
                    // survives alongside the exact recovery of the central grid point.
                    // The former whole-track retry guard silently omitted that second
                    // valid point. Both stored clocks must agree with their actual CPAs.
                    let expected = if i == 0 && grade == 0.2 && across != 6500.0 {
                        2
                    } else {
                        1
                    };
                    assert_eq!(
                        cloud.count, expected,
                        "offset {across}, slope {grade}, {}",
                        ev.id
                    );
                    let kept = cloud.stored.as_ref().unwrap();
                    for h in kept {
                        assert_eq!(h.trk as usize, i);
                        let (la, lo) = frame.latlon(f64::from(h.e), f64::from(h.n));
                        let o = observer(la, lo, &dem);
                        let tr = &tracks[i];
                        let cpa = tr
                            .cpa_nearest_time(o.x, t_base + f64::from(h.t_e), 150.0)
                            .unwrap();
                        let prop = prop_for(&atmo, &o, tr, cpa.t_e);
                        let (_, _, height) = ecef_to_geodetic(tr.pos_at(cpa.t_e));
                        assert!(gates_ok(ev, &cpa, &prop, 0.0));
                        assert!(height - o.z - MIC_HEIGHT_M >= p.min_agl_m);
                        assert!(tr.gap_at(cpa.t_e) <= p.max_gap_s);
                        let cpa_clock = cpa.t_r_fit_p(&prop) - ev.t_rec;
                        assert!((cpa_clock - start).abs() <= ev.t_tol);
                        if expected == 2 {
                            // Hyp stores an f32 offset near one day: allow one 1/128 s ULP.
                            let stored_clock = t_base + f64::from(h.t_s);
                            assert!((stored_clock - cpa_clock).abs() <= 1.0 / 128.0);
                        }
                    }
                    if expected == 2 {
                        assert!((kept[0].e - kept[1].e).hypot(kept[0].n - kept[1].n) < 50.0);
                    }
                    if grade == 0.4 {
                        let limited = generate(ev, &p, 0);
                        assert_eq!(limited.count, cloud.count);
                        assert!(limited.stored.is_none());
                        let mut wrong_clock = p.clone();
                        wrong_clock.start_lo += 30.0;
                        wrong_clock.start_hi += 30.0;
                        assert_eq!(generate(ev, &wrong_clock, 10_000).count, 0);
                        let mut gap = p.clone();
                        gap.max_gap_s = 4.0;
                        assert_eq!(generate(ev, &gap, 10_000).count, 0);
                        let mut clearance = p.clone();
                        clearance.min_agl_m = 20_000.0;
                        assert_eq!(generate(ev, &clearance, 10_000).count, 0);
                        let mut too_slow = ev.clone();
                        too_slow.v_gate = [5.0, 30.0];
                        assert_eq!(generate(&too_slow, &p, 10_000).count, 0);
                        let mut too_close = ev.clone();
                        too_close.d_gate = [20.0, 30.0];
                        assert_eq!(generate(&too_close, &p, 10_000).count, 0);
                    }
                }
                let result = run(
                    &SearchInputs {
                        events: events.clone(),
                        tracks: &tracks,
                        heard_times: events.iter().map(|ev| ev.t_rec).collect(),
                        coarse_dem: &dem,
                        fine_dem: &dem,
                        atmo: &atmo,
                    },
                    &p,
                    &|_| {},
                );
                let top = result.candidates.first().unwrap_or_else(|| {
                    panic!(
                        "offset {across}, slope {grade}: no location; {:?}",
                        result.funnel
                    )
                });
                assert!(haversine_m(lat, lon, top.lat, top.lon) < 75.0);
                assert!((top.t_start_utc - start).abs() < 0.2);
                assert!(result.funnel.truncated.is_empty());
                for key in ["A", "B"] {
                    assert!(
                        top.events.iter().any(|m| {
                            m.event == key && m.flight == key && m.core && m.chi < 1.0
                        })
                    );
                }
            }
        }
    }

    #[test]
    fn hillside_recovery_survives_other_ordinary_visits() {
        struct Slope {
            lat: f64,
            lon: f64,
        }
        impl Elevation for Slope {
            fn elev_m(&self, lat: f64, lon: f64) -> f64 {
                let (mlat, mlon) = fdop_types::geo::m_per_deg(self.lat);
                1000.0 + 0.4 * ((lon - self.lon) * mlon + (lat - self.lat) * mlat)
            }
            fn describe(&self) -> String {
                "synthetic planar hillside".into()
            }
        }
        let (lat, lon) = (40.876466, -73.524951);
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        let start = 1_788_895_000.0;
        let enu = Enu::new(lat, lon, 1000.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let dem = Slope { lat, lon };
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        for (key, pos, vel, dt, f0) in [
            (
                "A",
                [-1000.0, 6500.0, 6000.0 + MIC_HEIGHT_M],
                [90.0, 0.0, 15.0],
                120.0,
                112.7,
            ),
            (
                "B",
                [6500.0, 6000.0 * 15.0 / 95.0, 6000.0 + MIC_HEIGHT_M],
                [0.0, 95.0, -15.0],
                360.0,
                149.3,
            ),
        ] {
            let mut tr = straight_track(
                &enu,
                pos,
                vel,
                start + dt,
                start - 200.0,
                start + 800.0,
                5.0,
            );
            tr.key = key.into();
            let mut ev = synth_event(
                key,
                &tr,
                x,
                start,
                f0,
                343.0,
                start + dt,
                &Prop::still(343.0),
            );
            let cpa = tr.cpa_nearest_time(x, start + dt, 100.0).unwrap();
            ev.d_gate = [cpa.d * 1.001 / (1.25 * 1.25), cpa.d * 1.001];
            tracks.push(tr);
            events.push(ev);
        }
        let mut p = SearchParams::new(
            start,
            start,
            600.0,
            BBox::new(
                lat - 25.0 / mlat,
                lon - 25.0 / mlon,
                lat + 25.0 / mlat,
                lon + 25.0 / mlon,
            ),
        );
        p.refine_half_m = 100.0;
        let check_location = |tracks: &[TrackModel], p: &SearchParams| {
            let result = run(
                &SearchInputs {
                    events: events.clone(),
                    tracks,
                    heard_times: events.iter().map(|ev| ev.t_rec).collect(),
                    coarse_dem: &dem,
                    fine_dem: &dem,
                    atmo: &atmo,
                },
                p,
                &|_| {},
            );
            let top = result.candidates.first().unwrap_or_else(|| {
                panic!("hillside visits lost the location; {:?}", result.funnel)
            });
            let error = haversine_m(lat, lon, top.lat, top.lon);
            eprintln!(
                "location error {error} m, clock {} s",
                top.t_start_utc - start
            );
            assert!(error < 75.0, "location error {error} m");
            assert!((top.t_start_utc - start).abs() < 0.2);
            assert!(result.funnel.truncated.is_empty());
        };
        check_location(&tracks, &p);
        // An ordinary point on the same cross-track slice can be hundreds of metres
        // from an eligible rejected point. Local coverage must not discard that hole.
        let farther = straight_track(
            &enu,
            [-1000.0, 6650.0, 6000.0 + MIC_HEIGHT_M],
            [90.0, 0.0, 15.0],
            start + 120.0,
            start - 200.0,
            start + 800.0,
            5.0,
        );
        let mut ev = synth_event(
            "far",
            &farther,
            x,
            start,
            112.7,
            343.0,
            start + 120.0,
            &Prop::still(343.0),
        );
        let cpa = farther.cpa_nearest_time(x, start + 120.0, 100.0).unwrap();
        ev.d_gate = [cpa.d * 1.001 / (1.25 * 1.25), cpa.d * 1.001];
        let mut wide = p.clone();
        wide.region = BBox::new(
            lat - 25.0 / mlat,
            lon - 25.0 / mlon,
            lat + 2000.0 / mlat,
            lon + 2000.0 / mlon,
        );
        let frame = Frame::new(&wide.region);
        let cloud = hypotheses(
            &ev,
            &[farther],
            &wide,
            &frame,
            &dem,
            &atmo,
            start - 86_400.0,
            10_000,
        );
        let kept = cloud.stored.unwrap();
        let (_, truth_north) = frame.en(lat, lon);
        assert!(
            kept.iter().any(|near| {
                (f64::from(near.n) - truth_north).abs() < 25.0
                    && kept.iter().any(|far| {
                        (near.e - far.e).abs() < 1.0
                            && (f64::from(far.n) - truth_north).abs() > p.cross_step_m * 0.5
                    })
            }),
            "a different cross-track point at the same source sample must not cover the observer: {kept:?}"
        );
        // Extend each catalogue trajectory with a level return at a different recording
        // clock. The original heard passes and the observer are unchanged. Each return
        // supplies ordinary hypotheses, but they cannot explain the two heard events at
        // one shared clock and must not erase the earlier hillside hypotheses.
        for (i, tr) in tracks.iter_mut().enumerate() {
            let dt = [120.0, 360.0][i];
            let cutoff = tr.t.partition_point(|&t| t <= start + dt + 120.0);
            tr.t.truncate(cutoff);
            tr.pos.truncate(cutoff);
            tr.vel.truncate(cutoff);
            let return_cpa = start + dt + [1200.0, 2400.0][i];
            let (pos, vel) = if i == 0 {
                ([0.0, 6500.0, 6000.0 + MIC_HEIGHT_M], [90.0, 0.0, 0.0])
            } else {
                ([6500.0, 0.0, 6000.0 + MIC_HEIGHT_M], [0.0, 95.0, 0.0])
            };
            let next = straight_track(
                &enu,
                pos,
                vel,
                return_cpa,
                return_cpa - 120.0,
                return_cpa + 120.0,
                5.0,
            );
            let bridge = TrackModel {
                t: vec![tr.t1(), next.t0()],
                pos: vec![*tr.pos.last().unwrap(), next.pos[0]],
                vel: vec![*tr.vel.last().unwrap(), next.vel[0]],
                ..tr.clone()
            };
            let mut time = tr.t1() + 10.0;
            while time < next.t0() {
                let (pos, vel) = bridge.pv(time);
                tr.t.push(time);
                tr.pos.push(pos);
                tr.vel.push(vel);
                time += 10.0;
            }
            tr.t.extend(next.t);
            tr.pos.extend(next.pos);
            tr.vel.extend(next.vel);
        }
        p.start_hi = start + 3600.0;
        let frame = Frame::new(&p.region);
        for (i, ev) in events.iter().enumerate() {
            let cloud = hypotheses(
                ev,
                &tracks,
                &p,
                &frame,
                &dem,
                &atmo,
                start - 86_400.0,
                10_000,
            );
            let clocks: Vec<_> = cloud
                .stored
                .as_ref()
                .unwrap()
                .iter()
                .filter(|h| h.trk as usize == i)
                .map(|h| h.t_s as f64 - 86_400.0)
                .collect();
            eprintln!("returning {} clocks: {clocks:?}", ev.id);
            assert!(clocks.iter().any(|clock| clock.abs() < 0.5));
            assert!(
                clocks
                    .iter()
                    .any(|clock| (*clock - [1200.0, 2400.0][i]).abs() < 0.5)
            );
            for cap in [0, 1, cloud.count] {
                let limited =
                    hypotheses(ev, &tracks, &p, &frame, &dem, &atmo, start - 86_400.0, cap);
                assert_eq!(limited.count, cloud.count);
                assert_eq!(limited.stored.is_some(), cap >= cloud.count);
            }
        }
        check_location(&tracks, &p);
    }

    fn wind_delayed_case(med: fdop_types::atmo::Medium, start: f64) -> TwoCase {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let prop = Prop::from_medium(&med, &enu);
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        for (key, pos, vel, dt, f0) in [
            ("A", [0.0, 8000.0, 1200.0], [90.0, 0.0, 0.0], 120.0, 112.7),
            ("B", [6500.0, 0.0, 900.0], [0.0, 95.0, 0.0], 360.0, 149.3),
        ] {
            let mut tr = straight_track(
                &enu,
                pos,
                vel,
                start + dt,
                start - 200.0,
                start + 800.0,
                5.0,
            );
            tr.key = key.into();
            let mut event = synth_event(key, &tr, x, start, f0, 343.0, start + dt, &prop);
            // A well-measured pass can reach this existing one-second tolerance floor.
            // It must not need enough artificial uncertainty to absorb the wind delay.
            event.t_tol = 1.0;
            events.push(event);
            tracks.push(tr);
        }
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        let mut p = SearchParams::new(
            start,
            start,
            600.0,
            BBox::new(
                lat - 50.0 / mlat,
                lon - 50.0 / mlon,
                lat + 50.0 / mlat,
                lon + 50.0 / mlon,
            ),
        );
        p.refine_half_m = 100.0;
        TwoCase {
            tracks,
            events,
            p,
            t_s: start,
            obs: (lat, lon),
        }
    }

    fn check_wind_delayed_case(
        case: &TwoCase,
        med: fdop_types::atmo::Medium,
        result: SearchResult,
    ) -> SearchResult {
        let top = result
            .candidates
            .first()
            .unwrap_or_else(|| panic!("medium {med:?}, start {}: {:?}", case.t_s, result.funnel));
        for key in ["A", "B"] {
            assert!(
                top.events
                    .iter()
                    .any(|m| { m.event == key && m.flight == key && m.core && m.chi < 1.0 })
            );
        }
        let error = haversine_m(case.obs.0, case.obs.1, top.lat, top.lon);
        assert!(error < 75.0, "medium {med:?}: error {error} m");
        assert!((top.t_start_utc - case.t_s).abs() < 0.2);
        assert!(result.funnel.truncated.is_empty());
        eprintln!(
            "wind-delayed medium {med:?}: error {error:.6} m clock {:.6} s; funnel {:?}",
            top.t_start_utc - case.t_s,
            result.funnel
        );
        result
    }

    struct CountedAtmosphere {
        medium: fdop_types::atmo::Medium,
        advertise: bool,
        calls: AtomicUsize,
    }

    fn wind_scaled_reach_case(med: fdop_types::atmo::Medium, start: f64) -> TwoCase {
        let mut case = wind_delayed_case(med, start);
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let prop = Prop::from_medium(&med, &enu);
        case.tracks[0] = straight_track(
            &enu,
            [0.0, 12_000.0, 1200.0],
            [230.0, 0.0, 0.0],
            start + 120.0,
            start - 200.0,
            start + 800.0,
            5.0,
        );
        case.tracks[0].key = "A".into();
        for (i, (id, dt, f0)) in [("A", 120.0, 112.7), ("B", 360.0, 149.3)]
            .into_iter()
            .enumerate()
        {
            let tr = &case.tracks[i];
            let cpa = tr.cpa_nearest_time(x, start + dt, 30.0).unwrap();
            let (fitted_speed, fitted_distance) =
                prop.fit_geometry(cpa.rv, cpa.vel, 343.0).unwrap();
            let mut ev = synth_event(id, tr, x, start, f0, 343.0, start + dt, &prop);
            ev.t_tol = 1.0;
            ev.v_gate = [0.99 * fitted_speed, 1.01 * fitted_speed];
            ev.d_gate = [0.99 * fitted_distance, 1.01 * fitted_distance];
            assert!(gates_ok(&ev, &cpa, &prop, 0.0));
            if i == 0 {
                let ((lat, lon, _), _) = tr.geo_at(cpa.t_e);
                let old_reach = case.p.region.padded_km(1.1 * ev.d_gate[1] / 1000.0 + 0.5);
                assert!(!old_reach.contains(lat, lon));
                assert!(cpa.d > 1.15 * ev.d_gate[1]);
            }
            case.events[i] = ev;
        }
        case
    }

    #[test]
    fn calm_spatial_weather_keeps_clock_consistent_pair_hypotheses() {
        struct SpatialCalm {
            lat: f64,
            lon: f64,
        }
        impl Atmosphere for SpatialCalm {
            fn medium(
                &self,
                lat: f64,
                lon: f64,
                _t: f64,
                _za: f64,
                _zb: f64,
            ) -> fdop_types::atmo::Medium {
                // Every tested observer uses the same cool path average. The warmer
                // columns beneath the distant aircraft are not that observer's medium.
                let radius = haversine_m(self.lat, self.lon, lat, lon);
                let weight = ((radius - 2000.0) / 18_000.0).clamp(0.0, 1.0);
                fdop_types::atmo::Medium::still(330.0 + 13.0 * weight)
            }
            fn describe(&self) -> String {
                "synthetic spatial calm weather".into()
            }
        }
        let med = fdop_types::atmo::Medium::still(330.0);
        let dem = FlatElevation(0.0);
        for start in [0.0, 1_788_895_000.0] {
            let mut case = wind_delayed_case(med, start);
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let atmo = SpatialCalm {
                lat: case.obs.0,
                lon: case.obs.1,
            };
            let prop = Prop::still(med.c);
            for (i, (key, pos, vel, dt, f0)) in [
                ("A", [0.0, 30_000.0, 1200.0], [90.0, 0.0, 0.0], 120.0, 112.7),
                ("B", [27_000.0, 0.0, 900.0], [0.0, 95.0, 0.0], 360.0, 149.3),
            ]
            .into_iter()
            .enumerate()
            {
                let mut tr = straight_track(
                    &enu,
                    pos,
                    vel,
                    start + dt,
                    start - 200.0,
                    start + 800.0,
                    5.0,
                );
                tr.key = key.into();
                let cpa = tr.cpa_nearest_time(o.x, start + dt, 30.0).unwrap();
                let (v, d) = prop.fit_geometry(cpa.rv, cpa.vel, 343.0).unwrap();
                let mut event = synth_event(key, &tr, o.x, start, f0, 343.0, start + dt, &prop);
                event.v_gate = [0.95 * v - 3.0, 1.05 * v + 3.0];
                event.d_gate = [0.9 * d, 1.1 * d];
                event.t_tol = 1.0;
                assert!(gates_ok(&event, &cpa, &prop, 0.0));
                let ((lat, lon, height), _) = tr.geo_at(cpa.t_e);
                let under_aircraft = atmo.medium(lat, lon, cpa.t_e, MIC_HEIGHT_M, height);
                assert_eq!(under_aircraft.c, 343.0);
                let old_start = cpa.t_e + cpa.d / under_aircraft.c - event.t_rec;
                assert!(old_start < start - event.t_tol - 1.0);
                case.tracks[i] = tr;
                case.events[i] = event;
            }
            let frame = Frame::new(&case.p.region);
            let t_base = start - 86_400.0;
            for (i, event) in case.events.iter().enumerate() {
                let uniform = fdop_types::atmo::UniformAtmosphere(med);
                let control = hypotheses(
                    event,
                    &case.tracks,
                    &case.p,
                    &frame,
                    &dem,
                    &uniform,
                    t_base,
                    10_000,
                );
                assert!(
                    control
                        .stored
                        .as_ref()
                        .unwrap()
                        .iter()
                        .any(|h| h.trk as usize == i)
                );
                let cloud = hypotheses(
                    event,
                    &case.tracks,
                    &case.p,
                    &frame,
                    &dem,
                    &atmo,
                    t_base,
                    10_000,
                );
                assert!(
                    cloud
                        .stored
                        .as_ref()
                        .unwrap()
                        .iter()
                        .any(|h| h.trk as usize == i),
                    "the observer's own medium must retain flight {} at start {start}: {} hypotheses",
                    event.id,
                    cloud.count
                );
            }
            let inputs = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: vec![],
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            check_wind_delayed_case(&case, med, run(&inputs, &case.p, &|_| {}));
        }
    }

    #[test]
    fn spatial_weather_keeps_speed_and_range_supported_aircraft() {
        struct SpatialMedium {
            centre: (f64, f64),
            near: fdop_types::atmo::Medium,
            far: fdop_types::atmo::Medium,
            bounds: Option<fdop_types::atmo::MediumBounds>,
        }
        impl Atmosphere for SpatialMedium {
            fn medium(
                &self,
                lat: f64,
                lon: f64,
                _: f64,
                _: f64,
                _: f64,
            ) -> fdop_types::atmo::Medium {
                let distance = haversine_m(self.centre.0, self.centre.1, lat, lon);
                let weight = ((distance - 500.0) / 2000.0).clamp(0.0, 1.0);
                fdop_types::atmo::Medium {
                    c: self.near.c + weight * (self.far.c - self.near.c),
                    wind_e: self.near.wind_e + weight * (self.far.wind_e - self.near.wind_e),
                    wind_n: self.near.wind_n + weight * (self.far.wind_n - self.near.wind_n),
                }
            }
            fn describe(&self) -> String {
                "synthetic spatially varying propagation medium".into()
            }
            fn medium_bounds(&self) -> Option<fdop_types::atmo::MediumBounds> {
                self.bounds
            }
        }
        let dem = FlatElevation(0.0);
        for start in [0.0, 1_788_895_000.0] {
            for scenario in ["wind gate", "range gate", "measured wind gate"] {
                let range_case = scenario == "range gate";
                let measured_floors = scenario == "measured wind gate";
                let med = if range_case {
                    // Deliberately exceed the regional reference c to exercise physical
                    // reach as well as a cross-track annulus outside its old fitted radius.
                    fdop_types::atmo::Medium::still(410.0)
                } else if measured_floors {
                    fdop_types::atmo::Medium {
                        c: 343.0,
                        wind_e: 60.0,
                        wind_n: 0.0,
                    }
                } else {
                    fdop_types::atmo::Medium {
                        c: 343.0,
                        wind_e: 0.0,
                        wind_n: 35.0,
                    }
                };
                let mut case = if range_case {
                    wind_scaled_reach_case(med, start)
                } else {
                    wind_delayed_case(med, start)
                };
                let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
                let o = observer(case.obs.0, case.obs.1, &dem);
                let prop = Prop::from_medium(&med, &enu);
                if measured_floors {
                    let mut tr = straight_track(
                        &enu,
                        [0.0, 8000.0, 1200.0],
                        [215.0, 0.0, 0.0],
                        start + 120.0,
                        start - 200.0,
                        start + 800.0,
                        5.0,
                    );
                    tr.key = "A".into();
                    case.events[0] =
                        synth_event("A", &tr, o.x, start, 112.7, 343.0, start + 120.0, &prop);
                    case.tracks[0] = tr;
                }
                let far = fdop_types::atmo::Medium::still(343.0);
                let bounds = fdop_types::atmo::MediumBounds {
                    c: [far.c.min(med.c), far.c.max(med.c)],
                    wind_max: med.wind_e.hypot(med.wind_n),
                };
                let lost_event = if range_case || measured_floors { 0 } else { 1 };
                for (i, event) in case.events.iter_mut().enumerate() {
                    let tr = &case.tracks[i];
                    let cpa = tr
                        .cpa_nearest_time(o.x, start + event.t_rec, 100.0)
                        .unwrap();
                    let (speed, distance) = prop.fit_geometry(cpa.rv, cpa.vel, 343.0).unwrap();
                    event.v_gate = if measured_floors {
                        // fit.rs's ordinary minimum profile padding, plus the pipeline's
                        // additional 3 m/s allowance when winds aloft are available.
                        [0.95 * speed - 3.0, 1.05 * speed + 3.0]
                    } else if range_case {
                        [0.6 * speed, 1.5 * speed]
                    } else {
                        [0.99 * speed, 1.01 * speed]
                    };
                    event.d_gate = if measured_floors {
                        [distance / 1.25, distance * 1.25]
                    } else if range_case {
                        [0.9995 * distance, 1.0005 * distance]
                    } else {
                        [0.99 * distance, 1.01 * distance]
                    };
                    if measured_floors {
                        event.t_tol = 3.0;
                    }
                    assert!(gates_ok(event, &cpa, &prop, 0.0));
                    if i == lost_event {
                        let ((lat, lon, _), _) = tr.geo_at(cpa.t_e);
                        let old_prop = Prop::from_medium(&far, &Enu::new(lat, lon, 0.0));
                        let (old_speed, old_distance) =
                            old_prop.fit_gate_scales(cpa.vel, 343.0).unwrap();
                        let old_speed_ok = cpa.speed >= event.v_gate[0] * old_speed
                            && cpa.speed <= event.v_gate[1] * old_speed;
                        if range_case {
                            assert!(old_speed_ok, "this case isolates the old range exclusion");
                            let horizontal = enu.from_ecef(tr.pos_at(cpa.t_e));
                            assert!(
                                event.d_gate[1] * old_distance[1] + 100.0
                                    < horizontal[0].hypot(horizontal[1])
                            );
                            let old_reach = case
                                .p
                                .region
                                .padded_km(1.1 * event.d_gate[1] / 1000.0 + 0.5);
                            assert!(!old_reach.contains(lat, lon));
                        } else {
                            assert!(!old_speed_ok, "the old speed gate must lose this aircraft");
                        }
                    }
                }
                if range_case {
                    // Put the observer away from the box's centre. Its narrow annulus lies
                    // between regular samples, and the interval midpoint misses it too.
                    let (mlat, mlon) = fdop_types::geo::m_per_deg(case.obs.0);
                    case.p.region = BBox::new(
                        case.obs.0 - 20.0 / mlat,
                        case.obs.1 - 20.0 / mlon,
                        case.obs.0 + 80.0 / mlat,
                        case.obs.1 + 80.0 / mlon,
                    );
                    // These deliberately precise direct-API gates are much narrower than
                    // fit.rs's minimum 25% distance padding. Resolve their 6-12 m annuli
                    // with a fine grid suited to those inputs, without widening any gate.
                    case.p.fine_step_m = 2.0;
                    case.p.fine_half_m = 100.0;
                }
                let frame = Frame::new(&case.p.region);
                let t_base = start - 86_400.0;
                for certified in [false, true] {
                    let atmo = SpatialMedium {
                        centre: case.obs,
                        near: med,
                        far,
                        bounds: certified.then_some(bounds),
                    };
                    for (i, event) in case.events.iter().enumerate() {
                        let cloud = hypotheses(
                            event,
                            &case.tracks,
                            &case.p,
                            &frame,
                            &dem,
                            &atmo,
                            t_base,
                            10_000,
                        );
                        assert!(
                            cloud
                                .stored
                                .as_ref()
                                .unwrap()
                                .iter()
                                .any(|h| h.trk as usize == i),
                            "range={range_case}, certified={certified}, start={start}, flight {}: {} hypotheses",
                            event.id,
                            cloud.count
                        );
                        let limited = hypotheses(
                            event,
                            &case.tracks,
                            &case.p,
                            &frame,
                            &dem,
                            &atmo,
                            t_base,
                            0,
                        );
                        assert_eq!(limited.count, cloud.count);
                        assert!(limited.stored.is_none());
                    }
                    let result = run(
                        &SearchInputs {
                            events: case.events.clone(),
                            tracks: &case.tracks,
                            heard_times: case.events.iter().map(|event| event.t_rec).collect(),
                            coarse_dem: &dem,
                            fine_dem: &dem,
                            atmo: &atmo,
                        },
                        &case.p,
                        &|_| {},
                    );
                    check_wind_delayed_case(&case, med, result);
                }
                // The envelope admits a comparison, never a match. The same certified
                // bounds cannot rescue a candidate whose actual observer path fails.
                let wrong_path = SpatialMedium {
                    centre: case.obs,
                    near: far,
                    far,
                    bounds: Some(bounds),
                };
                let rejected = hypotheses(
                    &case.events[lost_event],
                    &case.tracks,
                    &case.p,
                    &frame,
                    &dem,
                    &wrong_path,
                    t_base,
                    10_000,
                );
                assert_eq!(rejected.count, 0);
            }
        }
    }

    #[test]
    fn wind_scaled_distances_reach_the_pair_join_and_confirmers() {
        let med = fdop_types::atmo::Medium {
            // A deliberately different sound speed makes the physical range exceed
            // the fitted range; wind alone cannot do so at the same sound speed.
            c: 410.0,
            wind_e: 80.0,
            wind_n: 0.0,
        };
        for start in [0.0, 1_788_895_000.0] {
            let case = wind_scaled_reach_case(med, start);
            let dem = FlatElevation(0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let atmo = fdop_types::atmo::UniformAtmosphere(med);
            let frame = Frame::new(&case.p.region);
            let tix = TimeIndex::new(&case.tracks);
            let event = &case.events[0];
            let cloud = hypotheses(
                event,
                &case.tracks,
                &case.p,
                &frame,
                &dem,
                &atmo,
                start - 86_400.0,
                10_000,
            );
            assert!(
                cloud.stored.as_ref().unwrap().iter().any(|h| h.trk == 0),
                "the wind-scaled range must be tested before rejecting this flight"
            );
            let explain = |event: &SearchEvent, atmo: &dyn Atmosphere, exclude: &[(u32, f64)]| {
                best_confirmer(&o, start, event, &case.tracks, &tix, &case.p, atmo, exclude)
            };
            let (chi, matched, ti) = explain(event, &atmo, &[])
                .expect("the same valid flight must also be available as a confirmer");
            assert_eq!(ti, 0);
            assert_eq!(matched.flight, "A");
            assert!(chi < 1.0);
            let unknown = CountedAtmosphere {
                medium: med,
                advertise: false,
                calls: AtomicUsize::new(0),
            };
            let (other_chi, _, other_ti) = explain(event, &unknown, &[]).unwrap();
            assert_eq!(other_ti, ti);
            assert_eq!(other_chi.to_bits(), chi.to_bits());
            assert!(explain(event, &atmo, &[(0, start + 120.0)]).is_none());
            let mut wrong_range = event.clone();
            wrong_range.d_gate = [event.d_gate[0] * 0.5, event.d_gate[1] * 0.5];
            assert!(explain(&wrong_range, &atmo, &[]).is_none());
            let mut wrong_clock = event.clone();
            wrong_clock.t_rec += 30.0;
            assert!(explain(&wrong_clock, &atmo, &[]).is_none());
            check_wind_delayed_case(&case, med, run_case(&case, med));
        }
    }

    #[test]
    fn uncertain_cpa_times_keep_physical_confirmers() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let dem = FlatElevation(0.0);
        for start in [0.0, 1_788_895_000.0] {
            let mut case = wind_delayed_case(med, start);
            case.p.duration = 1000.0;
            case.p.max_events = 2;
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let mut third = straight_track(
                &enu,
                [0.0, 11_000.0, 1500.0],
                [110.0, 0.0, 0.0],
                start + 720.0,
                start + 640.0,
                start + 800.0,
                5.0,
            );
            third.key = "uncertain-third".into();
            let exact = synth_event(
                "uncertain-third",
                &third,
                o.x,
                start,
                183.7,
                343.0,
                start + 720.0,
                &Prop::still(343.0),
            );
            case.tracks.push(third);
            let tix = TimeIndex::new(&case.tracks);
            let explain = |ev: &SearchEvent, exclude: &[(u32, f64)]| {
                best_confirmer(&o, start, ev, &case.tracks, &tix, &case.p, &atmo, exclude)
            };
            let (baseline_chi, baseline, baseline_ti) = explain(&exact, &[]).unwrap();
            assert_eq!(baseline_ti, 2);
            assert!(baseline_chi < 1.0);
            // Exercise the SearchEvent API's uncertainty contract independently of fitting:
            // the recorded trace and recording clock stay fixed while the coarse CPA
            // estimate moves. This deliberately broad profile is not a measurement claim.
            for shift in [-300.0, 300.0] {
                let mut uncertain = exact.clone();
                uncertain.t_rec += shift;
                uncertain.t_tol = shift.abs() + 1.0;
                let old_lo = start + uncertain.t_rec - 1.2 * uncertain.d_gate[1] / case.p.c - 120.0;
                let old_hi = start + uncertain.t_rec + 30.0;
                assert!(
                    !tix.overlapping(old_lo, old_hi).any(|ti| ti == 2),
                    "the old catalogue window must discard the true third flight"
                );
                let (chi, matched, ti) = explain(&uncertain, &[])
                    .expect("a permitted CPA uncertainty must not hide the physical trace match");
                assert_eq!(ti, 2);
                assert!(chi < 1.0);
                assert!((matched.t_cpa_heard_utc - baseline.t_cpa_heard_utc).abs() < 0.002);
                assert!((chi - baseline_chi).abs() < 1e-8);
                assert!(explain(&uncertain, &[(2, start + 720.0)]).is_none());
                let mut too_narrow = uncertain.clone();
                too_narrow.t_tol = 20.0;
                assert!(explain(&too_narrow, &[]).is_none());
                let mut wrong_trace = uncertain.clone();
                wrong_trace.tr_f.fill(183.7);
                assert!(explain(&wrong_trace, &[]).is_none());
                let mut wrong_clock = case.p.clone();
                wrong_clock.start_lo += 120.0;
                wrong_clock.start_hi += 120.0;
                assert!(
                    best_confirmer(
                        &o,
                        start + 120.0,
                        &uncertain,
                        &case.tracks,
                        &tix,
                        &wrong_clock,
                        &atmo,
                        &[],
                    )
                    .is_none()
                );
                case.events.truncate(2);
                case.events.push(uncertain);
                let result = check_wind_delayed_case(&case, med, run_case(&case, med));
                let top = &result.candidates[0];
                assert!(top.events.iter().any(|m| {
                    m.flight == "uncertain-third"
                        && m.event == "uncertain-third"
                        && m.role == "confirmer"
                        && m.core
                        && m.chi < 1.0
                }));
            }
        }
    }

    #[test]
    fn uncertain_cpa_window_covers_both_observed_sides() {
        let start = 1_788_895_000.0;
        let med = fdop_types::atmo::Medium::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let dem = FlatElevation(0.0);
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let o = observer(lat, lon, &dem);
        let track = straight_track(
            &enu,
            [0.0, 11_000.0, 1500.0],
            [90.0, 0.0, 0.0],
            start + 600.0,
            start + 200.0,
            start + 1000.0,
            5.0,
        );
        let prop = Prop::still(343.0);
        let mut event = synth_event(
            "wide-profile",
            &track,
            o.x,
            start,
            149.3,
            343.0,
            start + 600.0,
            &prop,
        );
        let true_heard = event.t_rec;
        event.tr_t = (0..=560)
            .map(|k| true_heard - 280.0 + f64::from(k))
            .collect();
        event.tr_f = event
            .tr_t
            .iter()
            .map(|&t| {
                149.3
                    * track
                        .solve_emission_p(start + t, o.x, &prop, None)
                        .unwrap()
                        .2
            })
            .collect();
        (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
        let tracks = [track];
        let tix = TimeIndex::new(&tracks);
        let p = SearchParams::new(start, start, 1200.0, BBox::new(lat, lon, lat, lon));
        for shift in [-240.0, 240.0] {
            event.t_rec = true_heard + shift;
            event.t_tol = shift.abs() + 1.0;
            assert!(event.t_rec - event.tr_t[0] >= 8.0);
            assert!(event.tr_t.last().unwrap() - event.t_rec >= 8.0);
            let heard = start + event.t_rec;
            assert!(
                tix.overlapping(heard - 1.2 * event.d_gate[1] / p.c - 120.0, heard + 30.0)
                    .any(|ti| ti == 0),
                "the long track already reaches the old time index"
            );
            let guess = heard - 1.1 * event.d_gate[1].min(12_000.0) / p.c * 0.5;
            assert!(
                tracks[0]
                    .local_cpas(o.x, guess - 200.0, guess + 200.0)
                    .all(|cpa| !cpa.interior),
                "the old local window, not catalogue filtering, loses this pass"
            );
            let (chi, matched, ti) =
                best_confirmer(&o, start, &event, &tracks, &tix, &p, &atmo, &[])
                    .expect("both observed sides and their allowed CPA must remain searchable");
            assert_eq!(ti, 0);
            assert!(chi < 1e-6, "physical trace chi={chi}");
            assert!((matched.t_cpa_heard_utc - start - true_heard).abs() < 0.002);
        }
    }

    #[test]
    fn uncertain_cpa_time_boundary_keeps_close_pass_interior() {
        let start = 1_788_895_000.0;
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let o = observer(lat, lon, &FlatElevation(0.0));
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let tracks = [straight_track(
            &enu,
            [0.0, 400.0, 300.0],
            [90.0, 0.0, 0.0],
            start + 500.0,
            start + 100.0,
            start + 900.0,
            5.0,
        )];
        let mut event = synth_event(
            "close-time-boundary",
            &tracks[0],
            o.x,
            start,
            149.3,
            343.0,
            start + 500.0,
            &Prop::still(343.0),
        );
        let true_heard = event.t_rec;
        event.d_gate = [490.0, 510.0];
        let tix = TimeIndex::new(&tracks);
        let p = SearchParams::new(start, start, 1200.0, BBox::new(lat, lon, lat, lon));
        let (baseline_chi, _, _) =
            best_confirmer(&o, start, &event, &tracks, &tix, &p, &atmo, &[]).unwrap();
        assert!(baseline_chi < 1.0);
        event.t_tol = 301.0;
        // Place the true received CPA just inside the exact timing gate's early edge.
        // At close range, the propagation allowance provides less than the local CPA
        // scanner's half-second interior margin; it needs explicit scan support.
        event.t_rec += event.t_tol + 3.0 - 0.01;
        let (chi, matched, ti) = best_confirmer(&o, start, &event, &tracks, &tix, &p, &atmo, &[])
            .expect("an allowed close pass must not become an artificial scan endpoint");
        assert_eq!(ti, 0);
        // synth_event deliberately includes 0.05 Hz noise. The uncertainty change must
        // preserve its exact physical score, not require a noiseless trace.
        assert!((chi - baseline_chi).abs() < 1e-10);
        assert!((matched.t_cpa_heard_utc - start - true_heard).abs() < 0.002);
        event.t_rec += 0.02;
        assert!(best_confirmer(&o, start, &event, &tracks, &tix, &p, &atmo, &[]).is_none());
    }

    impl Atmosphere for CountedAtmosphere {
        fn medium(&self, _: f64, _: f64, _: f64, _: f64, _: f64) -> fdop_types::atmo::Medium {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.medium
        }
        fn describe(&self) -> String {
            "synthetic counted atmosphere".into()
        }
        fn uniform_medium(&self) -> Option<fdop_types::atmo::Medium> {
            self.advertise.then_some(self.medium)
        }
    }

    #[test]
    fn wind_delayed_flyovers_before_the_still_air_crop_reach_the_join() {
        let med = fdop_types::atmo::Medium {
            c: 343.0,
            wind_e: 0.0,
            // With the physical fitted distance, this keeps the old crop more than
            // two seconds after the true CPA instead of relying on unscaled metadata.
            wind_n: 90.0,
        };
        for start in [0.0, 1_788_895_000.0] {
            let mut case = wind_delayed_case(med, start);
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
            let prop = Prop::from_medium(&med, &enu);
            case.tracks[0] = straight_track(
                &enu,
                [0.0, 20_000.0, 2000.0],
                [90.0, 0.0, 0.0],
                start + 120.0,
                start - 200.0,
                start + 800.0,
                5.0,
            );
            case.tracks[0].key = "A".into();
            for (i, (id, dt, f0)) in [("A", 120.0, 112.7), ("B", 360.0, 149.3)]
                .into_iter()
                .enumerate()
            {
                let tr = &case.tracks[i];
                let cpa = tr.cpa_nearest_time(x, start + dt, 30.0).unwrap();
                let (fitted_speed, fitted_distance) =
                    prop.fit_geometry(cpa.rv, cpa.vel, 343.0).unwrap();
                let mut ev = synth_event(id, tr, x, start, f0, 343.0, start + dt, &prop);
                ev.t_tol = 1.0;
                ev.v_gate = [0.99 * fitted_speed, 1.01 * fitted_speed];
                ev.d_gate = [0.99 * fitted_distance, 1.01 * fitted_distance];
                assert!(gates_ok(&ev, &cpa, &prop, 0.0));
                if i == 0 {
                    let old_lo = start + ev.t_rec - ev.t_tol - 1.1 * ev.d_gate[1] / 343.0 - 5.0;
                    assert!(
                        old_lo > cpa.t_e + 2.0,
                        "the old crop must start after the 100 m region's CPA crossing"
                    );
                }
                case.events[i] = ev;
            }
            check_wind_delayed_case(&case, med, run_case(&case, med));
            // A custom provider with no global declaration must recover the same pair.
            let atmo = CountedAtmosphere {
                medium: med,
                advertise: false,
                calls: AtomicUsize::new(0),
            };
            let dem = FlatElevation(0.0);
            let inputs = SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: case.events.iter().map(|ev| ev.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            check_wind_delayed_case(&case, med, run(&inputs, &case.p, &|_| {}));
            let frame = Frame::new(&case.p.region);
            let cloud = hypotheses(
                &case.events[0],
                &case.tracks,
                &case.p,
                &frame,
                &dem,
                &atmo,
                start - 86_400.0,
                10_000,
            );
            assert!(cloud.stored.as_ref().unwrap().iter().any(|h| h.trk == 0));
            let limited = hypotheses(
                &case.events[0],
                &case.tracks,
                &case.p,
                &frame,
                &dem,
                &atmo,
                start - 86_400.0,
                0,
            );
            assert_eq!(limited.count, cloud.count);
            assert!(limited.stored.is_none());
        }
    }

    #[test]
    fn unknown_atmospheres_preserve_calm_clouds_and_count_the_extra_work() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let start = 1_788_895_000.0;
        let mut case = wind_delayed_case(med, start);
        case.p.start_lo = start - 120.0;
        case.p.start_hi = start + 120.0;
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        // Match the pipeline's 1200 s pre-padding. Earlier flights pass the same place,
        // so the work comparison includes genuine geometry/atmosphere evaluations.
        for i in 0..10 {
            let mut tr = straight_track(
                &enu,
                [0.0, 8000.0, 1200.0],
                [90.0, 0.0, 0.0],
                start - 1100.0 + 100.0 * i as f64,
                case.p.start_lo - 1200.0,
                case.p.start_hi + case.p.duration + 1200.0,
                5.0,
            );
            tr.key = format!("earlier{i}");
            case.tracks.push(tr);
        }
        let dem = FlatElevation(0.0);
        let frame = Frame::new(&case.p.region);
        let bits = |set: &HypSet| {
            set.stored
                .as_ref()
                .unwrap()
                .iter()
                .map(|h| {
                    (
                        h.trk,
                        h.t_e.to_bits(),
                        h.e.to_bits(),
                        h.n.to_bits(),
                        h.t_s.to_bits(),
                    )
                })
                .collect::<Vec<_>>()
        };
        for c_fit in [343.0, 300.0] {
            let mut ev = case.events[0].clone();
            ev.c_fit = c_fit;
            let evaluate = |advertise| {
                let atmo = CountedAtmosphere {
                    medium: med,
                    advertise,
                    calls: AtomicUsize::new(0),
                };
                let started = std::time::Instant::now();
                let set = hypotheses(
                    &ev,
                    &case.tracks,
                    &case.p,
                    &frame,
                    &dem,
                    &atmo,
                    start - 86_400.0,
                    100_000,
                );
                (set, atmo.calls.load(Ordering::Relaxed), started.elapsed())
            };
            let (known, known_calls, known_time) = evaluate(true);
            let (unknown, unknown_calls, unknown_time) = evaluate(false);
            assert_eq!(known.count, unknown.count);
            assert_eq!(bits(&known), bits(&unknown));
            // A certified constant medium now also supplies spatial/speed bounds,
            // regardless of which sound speed fitted the event. An unknown provider
            // must query candidate paths instead; both still produce the identical cloud.
            assert!(unknown_calls > known_calls);
            if c_fit == 343.0 {
                assert!(known.count > 0);
            }
            eprintln!(
                "fit c={c_fit}: known {known_calls} atmosphere evaluations in {known_time:?}; unknown {unknown_calls} in {unknown_time:?}; {} identical hypotheses",
                known.count
            );
        }
    }

    #[test]
    fn narrow_clock_search_keeps_wind_delayed_flyovers() {
        for (east, north) in [(0.0, 35.0), (35.0, 0.0), (0.0, -35.0), (-35.0, 0.0)] {
            let med = fdop_types::atmo::Medium {
                c: 343.0,
                wind_e: east,
                wind_n: north,
            };
            for start in [0.0, 1_788_895_000.0] {
                let case = wind_delayed_case(med, start);
                check_wind_delayed_case(&case, med, run_case(&case, med));
            }
        }
    }

    #[test]
    fn narrow_clock_still_air_search_control() {
        let med = fdop_types::atmo::Medium::still(343.0);
        for start in [0.0, 1_788_895_000.0] {
            let case = wind_delayed_case(med, start);
            let result = check_wind_delayed_case(&case, med, run_case(&case, med));
            // Record the complete result, including its evidence and contour, for the
            // immutable before/after still-air comparison used with this regression.
            let fingerprint = serde_json::to_vec(&result)
                .unwrap()
                .into_iter()
                .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
                });
            eprintln!("still-air start {start}: result fingerprint {fingerprint:016x}");
        }
    }

    #[test]
    fn narrow_clock_uses_wind_on_the_observers_path() {
        struct LocalWind {
            centre: (f64, f64),
        }
        impl Atmosphere for LocalWind {
            fn medium(
                &self,
                lat: f64,
                lon: f64,
                _: f64,
                _: f64,
                _: f64,
            ) -> fdop_types::atmo::Medium {
                let range = haversine_m(self.centre.0, self.centre.1, lat, lon);
                fdop_types::atmo::Medium {
                    c: 343.0,
                    wind_e: 0.0,
                    wind_n: 35.0 * ((2000.0 - range) / 1500.0).clamp(0.0, 1.0),
                }
            }
            fn describe(&self) -> String {
                "synthetic observer-local wind".into()
            }
        }
        let med = fdop_types::atmo::Medium {
            c: 343.0,
            wind_e: 0.0,
            wind_n: 35.0,
        };
        let case = wind_delayed_case(med, 1_788_895_000.0);
        let atmo = LocalWind { centre: case.obs };
        let dem = FlatElevation(0.0);
        let o = observer(case.obs.0, case.obs.1, &dem);
        for (event, tr) in case.events.iter().zip(&case.tracks) {
            let cpa = tr
                .cpa_nearest_time(o.x, case.t_s + event.t_rec, 100.0)
                .unwrap();
            let ((lat, lon, h), _) = tr.geo_at(cpa.t_e);
            assert_eq!(atmo.medium(lat, lon, cpa.t_e, MIC_HEIGHT_M, h).wind_n, 0.0);
            assert_eq!(atmo.medium(o.lat, o.lon, cpa.t_e, MIC_HEIGHT_M, h), med);
        }
        let result = run(
            &SearchInputs {
                events: case.events.clone(),
                tracks: &case.tracks,
                heard_times: vec![],
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            },
            &case.p,
            &|_| {},
        );
        check_wind_delayed_case(&case, med, result);
    }

    #[test]
    fn narrow_region_does_not_skip_close_fast_flyovers() {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let t_s = 1_788_895_000.0;
        let med = fdop_types::atmo::Medium::still(343.0);
        let prop = Prop::from_medium(&med, &enu);
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        for (key, position, velocity, t_cpa, f0) in [
            (
                "A",
                [0.0, 60.0, 220.0 + MIC_HEIGHT_M],
                [250.0, 0.0, 0.0],
                120.0,
                112.7,
            ),
            (
                "B",
                [100.0, 0.0, 220.0 + MIC_HEIGHT_M],
                [0.0, 263.0, 0.0],
                360.0,
                149.3,
            ),
        ] {
            let mut tr = straight_track(
                &enu,
                position,
                velocity,
                t_s + t_cpa,
                t_s - 600.0,
                t_s + 1200.0,
                5.0,
            );
            tr.key = key.into();
            let mut ev = synth_event(key, &tr, x, t_s, f0, 343.0, t_s + t_cpa, &prop);
            // The existing generous timing/distance floors for a model-misfit event. A
            // wider tolerance changes the scan's initial phase, not whether a pass exists.
            ev.t_tol = 9.0;
            ev.misfit = true;
            ev.d_gate[1] *= 1.75 / 1.25;
            let cpa = tr.cpa_nearest_time(x, t_s + t_cpa, 30.0).unwrap();
            assert!(gates_ok(&ev, &cpa, &prop, 0.0));
            tracks.push(tr);
            events.push(ev);
        }
        let mut p = SearchParams::new(
            t_s,
            t_s,
            600.0,
            BBox::new(lat - 0.002, lon - 0.002, lat + 0.002, lon + 0.002),
        );
        p.refine_half_m = 200.0;
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let frame = Frame::new(&p.region);
        let counts: Vec<_> = events
            .iter()
            .map(|ev| {
                hypotheses(ev, &tracks, &p, &frame, &dem, &atmo, t_s - 86_400.0, 10_000).count
            })
            .collect();
        assert!(
            counts.iter().all(|&n| n > 0),
            "both real passes need hypotheses: {counts:?}"
        );
        let inputs = SearchInputs {
            heard_times: events.iter().map(|ev| ev.t_rec).collect(),
            events,
            tracks: &tracks,
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let result = run(&inputs, &p, &|_| {});
        let winner = result.candidates.first().unwrap_or_else(|| {
            panic!(
                "both real passes were skipped: counts={counts:?}, funnel={:?}",
                result.funnel
            )
        });
        assert!(
            winner
                .events
                .iter()
                .any(|m| m.event == "A" && m.flight == "A")
        );
        assert!(
            winner
                .events
                .iter()
                .any(|m| m.event == "B" && m.flight == "B")
        );
        assert!(haversine_m(lat, lon, winner.lat, winner.lon) < 75.0);
        assert!((winner.t_start_utc - t_s).abs() < 0.2);
        assert!(result.funnel.truncated.is_empty());
    }

    fn circuit_flyover_case(med: fdop_types::atmo::Medium) -> TwoCase {
        let (lat, lon) = (40.8765, -73.5250);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let t_s = 1_788_895_000.0;
        let omega = 2.0 * std::f64::consts::PI / 800.0;
        let mut circuit = straight_track(
            &enu,
            [1000.0, 0.0, 900.0],
            [0.0, -5000.0 * omega, 0.0],
            t_s + 400.0,
            t_s,
            t_s + 1600.0,
            5.0,
        );
        circuit.key = "circuit".into();
        // One continuous aircraft track, with two real CPAs a full circuit apart.
        for (i, &t) in circuit.t.iter().enumerate() {
            let theta = std::f64::consts::PI + omega * (t - t_s - 400.0);
            let (sin, cos) = theta.sin_cos();
            circuit.pos[i] = enu.to_ecef([6000.0 + 5000.0 * cos, 5000.0 * sin, 900.0]);
            circuit.vel[i] = enu.vec_to_ecef([-5000.0 * omega * sin, 5000.0 * omega * cos, 0.0]);
        }
        let mut crossing = straight_track(
            &enu,
            [0.0, 2000.0, 1200.0],
            [100.0, 0.0, 0.0],
            t_s + 800.0,
            t_s + 200.0,
            t_s + 1400.0,
            5.0,
        );
        crossing.key = "crossing".into();
        let prop = Prop::from_medium(&med, &enu);
        let first = synth_event("first", &circuit, x, t_s, 112.7, 343.0, t_s + 400.0, &prop);
        let middle = synth_event(
            "middle",
            &crossing,
            x,
            t_s,
            129.5,
            343.0,
            t_s + 800.0,
            &prop,
        );
        let mut returning = synth_event(
            "returning",
            &circuit,
            x,
            t_s,
            114.5,
            343.0,
            t_s + 1200.0,
            &prop,
        );
        returning.quality = 90.0;
        let region = BBox::new(lat - 0.025, lon - 0.035, lat + 0.025, lon + 0.035);
        let mut p = SearchParams::new(t_s - 10.0, t_s + 10.0, 1600.0, region);
        // The returning pass must confirm; it cannot create a second pair seed instead.
        p.max_events = 2;
        p.refine_half_m = 400.0;
        TwoCase {
            tracks: vec![circuit, crossing],
            events: vec![first, middle, returning],
            p,
            t_s,
            obs: (lat, lon),
        }
    }

    /// A 120 s circuit at 63 m/s, with a slow climb/descent giving alternating 800 m and
    /// 400 m heights at the near side. The farther visit at 300 s has closer neighbours on
    /// both sides inside the old CPA windows; it must still match its own recording time.
    fn narrow_circuit_case(med: fdop_types::atmo::Medium) -> TwoCase {
        let (lat, lon) = (40.8765, -73.5250);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let t_s = 1_788_895_000.0;
        let omega = std::f64::consts::TAU / 120.0;
        let mut circuit = straight_track(
            &enu,
            [300.0, 0.0, 800.0],
            [0.0, 1200.0 * omega, 0.0],
            t_s + 300.0,
            t_s,
            t_s + 900.0,
            2.0,
        );
        circuit.key = "narrow-circuit".into();
        for (i, &t) in circuit.t.iter().enumerate() {
            let theta = omega * (t - t_s - 300.0);
            let (sin, cos) = theta.sin_cos();
            let (zsin, zcos) = (0.5 * theta).sin_cos();
            circuit.pos[i] =
                enu.to_ecef([1500.0 - 1200.0 * cos, 1200.0 * sin, 600.0 + 200.0 * zcos]);
            circuit.vel[i] = enu.vec_to_ecef([
                1200.0 * omega * sin,
                1200.0 * omega * cos,
                -100.0 * omega * zsin,
            ]);
        }
        let prop = Prop::from_medium(&med, &enu);
        // Synthesize each known pass on a separately clipped copy, so event creation cannot
        // accidentally choose its closer neighbour or rely on the new CPA selector.
        let event = |id: &str, at: f64, f0: f64| {
            let lo = circuit.t.partition_point(|&t| t < t_s + at - 80.0);
            let hi = circuit.t.partition_point(|&t| t <= t_s + at + 80.0);
            let isolated = TrackModel {
                t: circuit.t[lo..hi].to_vec(),
                pos: circuit.pos[lo..hi].to_vec(),
                vel: circuit.vel[lo..hi].to_vec(),
                ..circuit.clone()
            };
            synth_event(id, &isolated, x, t_s, f0, 343.0, t_s + at, &prop)
        };
        let near = event("near-visit", 420.0, 112.7);
        let mut far = event("far-visit", 300.0, 151.2);
        far.quality = 90.0;
        let mut crossing = straight_track(
            &enu,
            [0.0, 1500.0, 900.0],
            [90.0, 0.0, 0.0],
            t_s + 650.0,
            t_s + 100.0,
            t_s + 850.0,
            5.0,
        );
        crossing.key = "crossing".into();
        let other = synth_event(
            "crossing",
            &crossing,
            x,
            t_s,
            129.5,
            343.0,
            t_s + 650.0,
            &prop,
        );
        let region = BBox::new(lat - 0.015, lon - 0.02, lat + 0.015, lon + 0.02);
        let mut p = SearchParams::new(t_s - 10.0, t_s + 10.0, 850.0, region);
        p.max_events = 2;
        p.refine_half_m = 400.0;
        TwoCase {
            tracks: vec![circuit, crossing],
            events: vec![near, other, far],
            p,
            t_s,
            obs: (lat, lon),
        }
    }

    #[test]
    fn narrow_circuit_pair_preserves_both_emission_hypotheses() {
        for med in [
            fdop_types::atmo::Medium::still(343.0),
            fdop_types::atmo::Medium {
                c: 339.0,
                wind_e: 7.0,
                wind_n: -5.0,
            },
        ] {
            let case = narrow_circuit_case(med);
            let dem = FlatElevation(0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let atmo = fdop_types::atmo::UniformAtmosphere(med);
            let nearer = case.tracks[0]
                .cpa_near(o.x, case.t_s + 300.0, 150.0)
                .unwrap();
            assert!((nearer.t_e - case.t_s - 300.0).abs() > 100.0);
            assert!(nearer.d < case.events[2].d_gate[0]);
            let assign = [(2, 0, case.t_s + 300.0), (0, 0, case.t_s + 420.0)];
            for quick in [true, false] {
                let pe = eval_point(
                    &o,
                    &assign,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    true,
                    true,
                    quick,
                )
                .expect("both known passes must survive their pair's clock and trace checks");
                assert!((pe.cpas[0].t_e - case.t_s - 300.0).abs() < 0.01);
                assert!((pe.cpas[1].t_e - case.t_s - 420.0).abs() < 0.01);
                assert!((pe.t_s - case.t_s).abs() < 0.1, "{}", pe.t_s - case.t_s);
                assert!(pe.chis.iter().all(|c| c.chi < 1.0 && c.cov >= 0.99));
            }
        }
    }

    #[test]
    fn narrow_circuit_confirmer_uses_the_clock_and_excludes_only_the_used_pass() {
        for med in [
            fdop_types::atmo::Medium::still(343.0),
            fdop_types::atmo::Medium {
                c: 339.0,
                wind_e: 7.0,
                wind_n: -5.0,
            },
        ] {
            let case = narrow_circuit_case(med);
            let dem = FlatElevation(0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let atmo = fdop_types::atmo::UniformAtmosphere(med);
            let tix = TimeIndex::new(&case.tracks);
            let explain = |exclude: &[(u32, f64)]| {
                best_confirmer(
                    &o,
                    case.t_s,
                    &case.events[2],
                    &case.tracks,
                    &tix,
                    &case.p,
                    &atmo,
                    exclude,
                )
            };
            let (chi, matched, track) = explain(&[(0, case.t_s + 420.0)])
                .expect("a closer pass already heard must not hide the farther return");
            assert_eq!(track, 0);
            assert!(chi < 1.0, "{matched:?}");
            let cpa = case.tracks[0]
                .cpa_nearest_time(o.x, case.t_s + 300.0, 30.0)
                .unwrap();
            let prop = prop_for(&atmo, &o, &case.tracks[0], cpa.t_e);
            assert!((matched.t_cpa_heard_utc - cpa.t_r_p(&prop)).abs() < 0.01);
            assert!((cpa.t_r_fit_p(&prop) - case.t_s - case.events[2].t_rec).abs() < 0.01);
            let emission_seed = matched.cpa_emission_utc();
            assert!(
                explain(&[(0, emission_seed)]).is_none(),
                "a second tone cannot count the same physical pass twice"
            );
        }
    }

    #[test]
    fn confirmation_geometry_preserves_every_visit_and_window_when_storage_fills() {
        let case = narrow_circuit_case(fdop_types::atmo::Medium::still(343.0));
        let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
        let signature = |cpa: crate::track::Cpa| {
            (
                cpa.t_e.to_bits(),
                cpa.d.to_bits(),
                cpa.speed.to_bits(),
                cpa.interior,
                cpa.rv.map(f64::to_bits),
                cpa.vel.map(f64::to_bits),
            )
        };
        let circuit = &case.tracks[0];
        assert!(circuit.local_cpas(o.x, circuit.t0(), circuit.t1()).count() >= 6);
        for (max_tracks, max_cpas) in [(0, 64), (1, 0), (1, 1), (1, 64), (2, 64)] {
            let mut geometry =
                ConfirmationGeometry::with_limits(&o, &case.tracks, max_tracks, max_cpas);
            for _ in 0..2 {
                for (ti, window) in [
                    (0, None),
                    (1, None),
                    // Deliberately fractional boundaries change the local survey's phase.
                    // A full-track cache must not substitute its minima for this scan.
                    (0, Some((case.t_s + 131.375, case.t_s + 389.625))),
                    (0, None),
                ] {
                    let tr = &case.tracks[ti as usize];
                    let (lo, hi) = window.unwrap_or((tr.t0(), tr.t1()));
                    let expected: Vec<_> = tr.local_cpas(o.x, lo, hi).map(signature).collect();
                    let actual: Vec<_> = geometry.cpas(ti, window).map(signature).collect();
                    assert_eq!(
                        actual, expected,
                        "limits={max_tracks}/{max_cpas}, track={ti}, window={window:?}"
                    );
                    let retained: usize = geometry.full.values().map(Vec::len).sum();
                    assert!(geometry.full.len() <= max_tracks && retained <= max_cpas);
                    assert_eq!(geometry.remaining, max_cpas - retained);
                }
            }
        }
    }

    #[test]
    fn cached_confirmation_keeps_exact_matches_clocks_and_pass_exclusions() {
        let signature = |answer: &Option<(f64, EventMatch, u32)>| {
            answer.as_ref().map(|(chi, matched, ti)| {
                (
                    chi.to_bits(),
                    serde_json::to_vec(matched).unwrap(),
                    *ti,
                    matched.t_cpa_emitted_utc.map(f64::to_bits),
                    matched.cpa_emission_utc().to_bits(),
                )
            })
        };
        for medium in [
            fdop_types::atmo::Medium::still(343.0),
            fdop_types::atmo::Medium {
                c: 339.0,
                wind_e: 7.0,
                wind_n: -5.0,
            },
        ] {
            let case = narrow_circuit_case(medium);
            let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
            let atmo = fdop_types::atmo::UniformAtmosphere(medium);
            let tix = TimeIndex::with_atmosphere(&case.tracks, &atmo);
            let queries = [
                (0, 0.0, vec![]),
                (2, 0.0, vec![(0, case.t_s + 420.0)]),
                (2, 0.0, vec![(0, case.t_s + 300.0)]),
                (1, 0.0, vec![]),
                (1, 0.0, vec![(1, case.t_s + 650.0)]),
                (2, 0.5, vec![(0, case.t_s + 420.0)]),
                (2, 30.0, vec![]),
                (0, 0.0, vec![(0, case.t_s + 300.0)]),
            ];
            let expected: Vec<_> = queries
                .iter()
                .map(|(ei, dt, exclude)| {
                    best_confirmer(
                        &o,
                        case.t_s + dt,
                        &case.events[*ei],
                        &case.tracks,
                        &tix,
                        &case.p,
                        &atmo,
                        exclude,
                    )
                })
                .collect();
            for k in [0, 1, 3, 7] {
                assert!(expected[k].as_ref().is_some_and(|(chi, _, _)| *chi < 1.0));
            }
            for k in [2, 4, 6] {
                assert!(
                    expected[k].is_none(),
                    "same-pass and wrong-clock exclusions must hold"
                );
            }
            assert_eq!(
                expected[1].as_ref().unwrap().1.flight,
                "narrow-circuit"
            );
            assert!(
                (expected[1].as_ref().unwrap().1.cpa_emission_utc() - case.t_s - 300.0).abs()
                    < 0.01
            );
            for (max_tracks, max_cpas) in [(0, 0), (1, 0), (1, 1), (1, 64), (2, 64)] {
                let mut geometry =
                    ConfirmationGeometry::with_limits(&o, &case.tracks, max_tracks, max_cpas);
                for _ in 0..2 {
                    for (k, (ei, dt, exclude)) in queries.iter().enumerate() {
                        let actual = best_confirmer_with_geometry(
                            &mut geometry,
                            case.t_s + dt,
                            &case.events[*ei],
                            &tix,
                            &case.p,
                            &atmo,
                            exclude,
                        );
                        assert_eq!(
                            signature(&actual),
                            signature(&expected[k]),
                            "medium={medium:?}, limits={max_tracks}/{max_cpas}, query={k}"
                        );
                    }
                    let retained: usize = geometry.full.values().map(Vec::len).sum();
                    assert!(geometry.full.len() <= max_tracks && retained <= max_cpas);
                    assert_eq!(geometry.remaining, max_cpas - retained);
                    if medium.wind_e == 0.0 && medium.wind_n == 0.0 {
                        assert!(
                            geometry.full.is_empty(),
                            "ordinary calm scans keep their original windows"
                        );
                    } else if max_tracks > 0 && max_cpas >= 64 {
                        assert!(
                            !geometry.full.is_empty(),
                            "repeated weather confirmations must reuse retained geometry"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn calm_confirmation_bounds_require_a_valid_zero_wind_certificate() {
        use fdop_types::atmo::{Medium, MediumBounds};

        struct Envelope(Option<MediumBounds>);
        impl Atmosphere for Envelope {
            fn medium(&self, _: f64, _: f64, _: f64, _: f64, _: f64) -> Medium {
                Medium::still(343.0)
            }
            fn describe(&self) -> String {
                "bound-validation fixture".into()
            }
            fn medium_bounds(&self) -> Option<MediumBounds> {
                self.0
            }
        }

        let mut event = plain_event(100.0, false);
        for envelope in [
            None,
            Some(([330.0, 350.0], 1.0)),
            Some(([330.0, 350.0], f64::from_bits(1))),
            Some(([330.0, 350.0], -1.0)),
            Some(([330.0, 350.0], f64::NAN)),
            Some(([330.0, 350.0], f64::INFINITY)),
            Some(([0.0, 350.0], 0.0)),
            Some(([-1.0, 350.0], 0.0)),
            Some(([350.0, 330.0], 0.0)),
            Some(([f64::NAN, 350.0], 0.0)),
            Some(([330.0, f64::NAN], 0.0)),
            Some(([330.0, f64::INFINITY], 0.0)),
        ] {
            let envelope = envelope.map(|(c, wind_max)| MediumBounds { c, wind_max });
            let index = TimeIndex::with_atmosphere(&[], &Envelope(envelope));
            assert!(index.confirmer_reach(&event, false).is_infinite());
            assert_eq!(
                index.confirmer_reach(&event, true).to_bits(),
                (1.15 * event.d_gate[1]).to_bits(),
                "the established ordinary-still-air path is independent of the certificate"
            );
        }

        let index = TimeIndex::with_atmosphere(
            &[],
            &Envelope(Some(MediumBounds {
                c: [330.0, 350.0],
                wind_max: 0.0,
            })),
        );
        event.v_gate = [1.0, 1000.0];
        for c_fit in [280.0, 343.0, 410.0] {
            event.c_fit = c_fit;
            for d_hi in [0.0, 30.0, 1234.56789, 200_000.0] {
                event.d_gate = [0.0, d_hi];
                let reach = index.confirmer_reach(&event, false);
                assert!(reach.is_finite());
                for c in [330.0, 337.12345, 350.0] {
                    // Construct the exact upper boundary of the unchanged calm gate.
                    let d = d_hi * (c / c_fit);
                    let cpa = crate::track::Cpa {
                        t_e: 0.0,
                        d,
                        speed: 100.0,
                        interior: true,
                        rv: [d, 0.0, 0.0],
                        vel: [0.0, 100.0, 0.0],
                    };
                    assert!(gates_ok(&event, &cpa, &Prop::still(c), 0.0));
                    assert!(
                        cpa.d <= reach,
                        "an exact boundary match must remain reachable"
                    );
                }
            }
        }
        for (c_fit, distance) in [
            (0.0, 1000.0),
            (-1.0, 1000.0),
            (f64::NAN, 1000.0),
            (f64::INFINITY, 1000.0),
            (343.0, -1.0),
            (343.0, f64::NAN),
            (343.0, f64::INFINITY),
            (f64::MIN_POSITIVE, f64::MAX),
        ] {
            event.c_fit = c_fit;
            event.d_gate[1] = distance;
            assert!(index.confirmer_reach(&event, false).is_infinite());
        }
    }

    #[test]
    fn certified_calm_confirmation_matches_the_complete_search() {
        use fdop_types::atmo::{Medium, MediumBounds, StandardAtmosphere};

        struct CountedCalm {
            inner: StandardAtmosphere,
            certificates: AtomicUsize,
        }
        impl Atmosphere for CountedCalm {
            fn medium(&self, lat: f64, lon: f64, t: f64, a: f64, b: f64) -> Medium {
                self.inner.medium(lat, lon, t, a, b)
            }
            fn describe(&self) -> String {
                self.inner.describe()
            }
            fn medium_bounds(&self) -> Option<MediumBounds> {
                self.certificates.fetch_add(1, Ordering::Relaxed);
                self.inner.medium_bounds()
            }
        }

        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let dem = FlatElevation(0.0);
        let o = observer(lat, lon, &dem);
        for start in [0.0, 1_788_895_000.0] {
            for c_fit in [280.0, 343.0, 410.0] {
                let atmo = CountedCalm {
                    inner: StandardAtmosphere::new(32.0, 0.0, 0.5),
                    certificates: AtomicUsize::new(0),
                };
                assert_ne!(
                    atmo.medium(lat, lon, start, 2.0, 800.0).c,
                    atmo.medium(lat, lon, start, 2.0, 4000.0).c,
                    "use a real provider with height-dependent path averages"
                );
                let mut tr = straight_track(
                    &enu,
                    [0.0, 1400.0, 800.0],
                    [90.0, 0.0, 0.0],
                    start + 200.0,
                    start,
                    start + 500.0,
                    5.0,
                );
                tr.key = "calm-source".into();
                let cpa = tr.cpa_nearest_time(o.x, start + 200.0, 30.0).unwrap();
                let prop = prop_for(&atmo, &o, &tr, cpa.t_e);
                let mut event = synth_event(
                    "calm-source",
                    &tr,
                    o.x,
                    start,
                    129.5,
                    c_fit,
                    start + 200.0,
                    &prop,
                );
                let scale = prop.c / c_fit;
                event.v_gate = [0.99 * cpa.speed / scale, 1.01 * cpa.speed / scale];
                event.d_gate = [0.99 * cpa.d / scale, 1.01 * cpa.d / scale];
                assert!(gates_ok(&event, &cpa, &prop, 0.0));
                if c_fit == 280.0 {
                    assert!(cpa.d > 1.15 * event.d_gate[1]);
                }
                let mut tracks = vec![tr];
                for k in 0..64 {
                    let mut far = straight_track(
                        &enu,
                        [40_000.0 + k as f64 * 10.0, -40_000.0, 1200.0],
                        [70.0, 0.0, 0.0],
                        start + 250.0,
                        start,
                        start + 500.0,
                        5.0,
                    );
                    far.key = format!("distant-{k}");
                    tracks.push(far);
                }
                let bounded = TimeIndex::with_atmosphere(&tracks, &atmo);
                let complete = TimeIndex::new(&tracks);
                let p = SearchParams::new(
                    start - 10.0,
                    start + 10.0,
                    500.0,
                    BBox::new(lat - 0.02, lon - 0.02, lat + 0.02, lon + 0.02),
                );
                assert!(!matching_still_air(&event, &p, &atmo));
                let reach = bounded.confirmer_reach(&event, false);
                assert_eq!(
                    complete.overlapping(f64::NEG_INFINITY, f64::INFINITY).count(),
                    65
                );
                assert_eq!(
                    bounded
                        .overlapping_near(f64::NEG_INFINITY, f64::INFINITY, o.x, reach)
                        .collect::<Vec<_>>(),
                    vec![0],
                    "exclude the 64 distant tracks before closest-approach scans"
                );
                for (east, north, dt) in [(0.0, 0.0, 0.0), (3.0, -2.0, 0.5), (0.0, 0.0, 30.0)] {
                    let (la, lo, _) = enu.to_geodetic([east, north, 0.0]);
                    let obs = observer(la, lo, &dem);
                    for exclude in [vec![], vec![(0, cpa.t_e)]] {
                        let explain = |index: &TimeIndex| {
                            best_confirmer(
                                &obs,
                                start + dt,
                                &event,
                                &tracks,
                                index,
                                &p,
                                &atmo,
                                &exclude,
                            )
                        };
                        let expected = explain(&complete);
                        let actual = explain(&bounded);
                        assert_eq!(
                            serde_json::to_vec(&actual).unwrap(),
                            serde_json::to_vec(&expected).unwrap(),
                            "bounds must preserve every value and refused match"
                        );
                        if east == 0.0 && north == 0.0 && dt == 0.0 && exclude.is_empty() {
                            let (chi, matched, ti) =
                                actual.expect("the physical source must confirm");
                            assert_eq!(ti, 0);
                            assert_eq!(matched.flight, "calm-source");
                            assert!(chi < 1.0 && matched.coverage >= 0.99);
                        }
                        if !exclude.is_empty() || dt == 30.0 {
                            assert!(
                                expected.is_none(),
                                "existing clock and pass exclusions remain"
                            );
                        }
                    }
                }
                assert_eq!(
                    atmo.certificates.load(Ordering::Relaxed),
                    1,
                    "many observers, events and clocks must share the cached certificate"
                );
            }
        }
    }

    // These index fixtures vary time spans only, including invalid endpoints;
    // their shared two-knot geometry is not a flight-motion validation.
    fn time_index_tracks(spans: impl IntoIterator<Item = (f64, f64)>) -> Vec<TrackModel> {
        let template = straight_track(
            &Enu::new(40.876466, -73.524951, 0.0),
            [0.0, 0.0, 1000.0],
            [70.0, 0.0, 0.0],
            0.0,
            0.0,
            1.0,
            1.0,
        );
        spans
            .into_iter()
            .map(|(a, b)| TrackModel {
                t: vec![a, b],
                ..template.clone()
            })
            .collect()
    }

    #[test]
    fn time_index_prefix_pruning_preserves_order_boundaries_and_unknown_endpoints() {
        let check = |index: &TimeIndex, a: f64, b: f64| {
            // Original query, including its floating-point lower-bound arithmetic.
            let lo = index.by_t0.partition_point(|t| t.0 < a - index.max_len);
            let hi = index.by_t0.partition_point(|t| t.0 <= b);
            let expected: Vec<_> = index.by_t0[lo..hi]
                .iter()
                .filter(|t| t.1 >= a)
                .map(|t| t.2)
                .collect();
            assert_eq!(index.overlapping(a, b).collect::<Vec<_>>(), expected);
        };
        let empty = TimeIndex::new(&[]);
        for (a, b) in [
            (0.0, 0.0),
            (f64::NEG_INFINITY, f64::INFINITY),
            (f64::NAN, f64::NAN),
        ] {
            check(&empty, a, b);
        }
        for epoch in [0.0, 1_800_000_000.0, -1_000_000.0] {
            let mut spans = vec![(40.0, 80.0), (0.0, 40.0), (0.0, 60.0), (200.0, 2000.0)];
            let tied = TimeIndex::new(&time_index_tracks(
                spans.iter().map(|&(a, b)| (epoch + a, epoch + b)),
            ));
            assert_eq!(
                tied.overlapping(epoch + 40.0, epoch + 40.0).collect::<Vec<_>>(),
                vec![1, 2, 0]
            );
            let mut state = 123_456_789_u64;
            for _ in 0..128 {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let start = ((state >> 16) % 4000) as f64 * 0.25;
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let duration = ((state >> 16) % 400) as f64 * 0.25 + 0.25;
                spans.push((start, start + duration));
            }
            spans.extend([(90.0, 89.0), (17.0, f64::NAN)]);
            let index = TimeIndex::new(&time_index_tracks(
                spans.iter().map(|&(a, b)| (epoch + a, epoch + b)),
            ));
            assert!(index.prefix_t1.iter().all(|end| !end.is_nan()));
            assert!(index.bounds.last().unwrap().is_none());
            for k in 0..256 {
                let a = epoch - 20.0 + k as f64 * 4.25;
                check(&index, a, a + (k % 9) as f64 * 7.25);
            }
            for &(a, b) in &spans {
                if a.is_finite() && b.is_finite() && a <= b {
                    check(&index, epoch + a, epoch + a);
                    check(&index, epoch + b, epoch + b);
                }
            }
            for (a, b) in [
                (f64::NEG_INFINITY, f64::INFINITY),
                (f64::NEG_INFINITY, f64::NEG_INFINITY),
                (f64::INFINITY, f64::INFINITY),
                (f64::NAN, epoch + 100.0),
                (epoch - 100.0, f64::NAN),
                (epoch + 10_000.0, epoch + 10_000.0),
            ] {
                check(&index, a, b);
            }
            for end in [f64::NEG_INFINITY, f64::INFINITY] {
                let index = TimeIndex::new(&time_index_tracks([
                    (epoch, epoch + 40.0),
                    (epoch + 1.0, end),
                    (epoch + 2.0, f64::NAN),
                    (epoch + 3.0, epoch + 60.0),
                ]));
                check(&index, epoch + 50.0, epoch + 55.0);
                check(&index, f64::NEG_INFINITY, f64::INFINITY);
                check(&index, f64::INFINITY, f64::INFINITY);
            }
        }
    }

    #[test]
    fn time_index_long_later_track_does_not_expand_earlier_query_work() {
        let tracks = time_index_tracks(
            (0..10_000)
                .map(|k| (k as f64 * 10.0, k as f64 * 10.0 + 40.0))
                .chain([(100_001.0, 200_001.0)]),
        );
        let index = TimeIndex::new(&tracks);
        let (a, b) = (50_000.0, 50_060.0);
        let old_lo = index.by_t0.partition_point(|t| t.0 < a - index.max_len);
        let hi = index.by_t0.partition_point(|t| t.0 <= b);
        assert_eq!(hi - old_lo, 5007);
        let selected = index.overlapping(a, b);
        // The filter's upper size hint is its remaining source-slice length, so
        // this checks actual candidate rows inspected, not elapsed-time noise.
        assert_eq!(selected.size_hint().1, Some(11));
        assert_eq!(
            selected.collect::<Vec<_>>(),
            (4996..=5006).collect::<Vec<u32>>()
        );
    }

    #[test]
    fn spatial_bounds_keep_grazing_and_unknown_tracks() {
        let case = narrow_circuit_case(fdop_types::atmo::Medium::still(343.0));
        let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
        // A track exactly 1 km from the observer on one ECEF box face, including
        // negative Earth-scale coordinates. A small inward radius must prune it.
        let grazing = TrackModel {
            t: vec![case.t_s, case.t_s + 2.0],
            pos: vec![
                [o.x[0] + 1000.0, o.x[1], o.x[2] - 1.0],
                [o.x[0] + 1000.0, o.x[1], o.x[2] + 1.0],
            ],
            vel: vec![[0.0, 0.0, 1.0]; 2],
            ..case.tracks[0].clone()
        };
        let mut far = grazing.clone();
        for p in &mut far.pos {
            p[0] += 100_000.0;
        }
        let mut unknown = far.clone();
        unknown.vel[0][0] = f64::NAN;
        let tracks = [far, grazing, unknown];
        let index = TimeIndex::new(&tracks);
        assert!(index.bounds[2].is_none());
        let query = |radius| {
            index
                .overlapping_near(case.t_s, case.t_s + 2.0, o.x, radius)
                .collect::<Vec<_>>()
        };
        assert_eq!(query(1000.0), vec![1, 2]);
        assert_eq!(query(999.99), vec![2]);
        assert_eq!(query(f64::NAN), vec![0, 1, 2]);
        assert_eq!(query(f64::INFINITY), vec![0, 1, 2]);
        assert_eq!(
            index
                .overlapping_near(case.t_s + 3.0, case.t_s + 4.0, o.x, 1000.0)
                .count(),
            0
        );
    }

    #[test]
    fn spatial_bounds_preserve_confirmers_and_unheard_passes() {
        for med in [
            fdop_types::atmo::Medium::still(343.0),
            fdop_types::atmo::Medium {
                c: 339.0,
                wind_e: 7.0,
                wind_n: -5.0,
            },
        ] {
            let mut case = narrow_circuit_case(med);
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            let dem = FlatElevation(0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let atmo = fdop_types::atmo::UniformAtmosphere(med);
            let prop = Prop::from_medium(&med, &enu);
            // The knots stay more than 4 km away while the central 80 s Hermite
            // segment comes within 800 m. The outer segments cover the full heard
            // trace, including sound delay, within the unchanged 90 s track-gap gate.
            let bowed = TrackModel {
                key: "between-knots".into(),
                t: [400.0, 460.0, 540.0, 600.0].map(|t| case.t_s + t).to_vec(),
                pos: vec![
                    enu.to_ecef([11100.0, -7000.0, 700.0]),
                    enu.to_ecef([3000.0, -2800.0, 700.0]),
                    enu.to_ecef([3000.0, 2800.0, 700.0]),
                    enu.to_ecef([11100.0, 7000.0, 700.0]),
                ],
                vel: vec![
                    enu.vec_to_ecef([-135.0, 70.0, 0.0]),
                    enu.vec_to_ecef([-135.0, 70.0, 0.0]),
                    enu.vec_to_ecef([135.0, 70.0, 0.0]),
                    enu.vec_to_ecef([135.0, 70.0, 0.0]),
                ],
                ..case.tracks[0].clone()
            };
            assert!(bowed.pos.iter().all(|&p| norm(sub(p, o.x)) > 4000.0));
            let cpa = bowed.cpa_near(o.x, case.t_s + 500.0, 80.0).unwrap();
            assert!(cpa.interior && cpa.d < 800.0);
            let event = synth_event(
                "between-knots",
                &bowed,
                o.x,
                case.t_s,
                143.5,
                343.0,
                case.t_s + 500.0,
                &prop,
            );
            let knot_box_distance = norm(std::array::from_fn(|k| {
                let lo = bowed.pos.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min);
                let hi = bowed
                    .pos
                    .iter()
                    .map(|p| p[k])
                    .fold(f64::NEG_INFINITY, f64::max);
                (lo - o.x[k]).max(o.x[k] - hi).max(0.0)
            }));
            assert!(knot_box_distance > 1.15 * event.d_gate[1]);
            case.events.push(event);
            case.tracks.push(bowed);
            let mut silent = straight_track(
                &enu,
                [100.0, 0.0, 100.0],
                [0.0, 55.0, 0.0],
                case.t_s + 500.0,
                case.t_s + 100.0,
                case.t_s + 850.0,
                5.0,
            );
            silent.key = "silent-close-pass".into();
            let heard = silent
                .cpa_near(o.x, case.t_s + 500.0, 100.0)
                .unwrap()
                .t_r_fit_p(&prop)
                - case.t_s;
            case.tracks.push(silent);
            let far_start = case.tracks.len();
            for k in 0..1024 {
                let mut far = straight_track(
                    &enu,
                    [40_000.0 + 10.0 * k as f64, -40_000.0, 1200.0],
                    [70.0, 0.0, 0.0],
                    case.t_s + 450.0,
                    case.t_s,
                    case.t_s + 900.0,
                    450.0,
                );
                far.key = format!("distant-{k}");
                case.tracks.push(far);
            }
            let bounded = TimeIndex::new(&case.tracks);
            // This is the former complete path: the identical time index and
            // scorer, with no track ever excluded by a spatial bound.
            let unbounded = TimeIndex {
                by_t0: bounded.by_t0.clone(),
                max_len: bounded.max_len,
                prefix_t1: bounded.prefix_t1.clone(),
                bounds: vec![None; case.tracks.len()],
                calm_c_max: None,
            };
            assert_eq!(
                bounded.overlapping(case.t_s, case.t_s + 900.0).count(),
                case.tracks.len()
            );
            assert!(
                bounded
                    .overlapping_near(case.t_s, case.t_s + 900.0, o.x, 5000.0)
                    .all(|ti| (ti as usize) < far_start)
            );
            let evaluate = |index: &TimeIndex| {
                let mut matches = Vec::new();
                for (east, north, dt) in [(0.0, 0.0, 0.0), (37.0, -61.0, 0.5), (0.0, 0.0, 30.0)] {
                    let (lat, lon, _) = enu.to_geodetic([east, north, 0.0]);
                    let obs = observer(lat, lon, &dem);
                    for ev in &case.events {
                        for exclude in [vec![], vec![(0, case.t_s + 420.0)]] {
                            matches.push(best_confirmer(
                                &obs,
                                case.t_s + dt,
                                ev,
                                &case.tracks,
                                index,
                                &case.p,
                                &atmo,
                                &exclude,
                            ));
                        }
                    }
                }
                let candidate = Candidate {
                    t_start_utc: case.t_s,
                    events: [0, 2]
                        .map(|k| matches[k].as_ref().unwrap().1.clone())
                        .to_vec(),
                    ..Candidate::default()
                };
                let unheard: Vec<_> = [vec![], vec![heard], vec![heard + 30.0]]
                    .iter()
                    .map(|heard| {
                        unheard_passes(&candidate, &o, &case.tracks, index, heard, &case.p, &atmo)
                    })
                    .collect();
                (matches, unheard)
            };
            let before = std::time::Instant::now();
            let expected = evaluate(&unbounded);
            let unbounded_elapsed = before.elapsed();
            let before = std::time::Instant::now();
            let actual = evaluate(&bounded);
            let bounded_elapsed = before.elapsed();
            // Full metadata, floating-point results, selected track and ordering
            // must match, including absent matches and same-pass exclusions.
            assert_eq!(
                serde_json::to_vec(&actual).unwrap(),
                serde_json::to_vec(&expected).unwrap()
            );
            assert!(actual.0[1].is_none(), "one pass cannot confirm twice");
            assert_eq!(actual.0[4].as_ref().unwrap().1.flight, "narrow-circuit");
            assert_eq!(actual.0[6].as_ref().unwrap().1.flight, "between-knots");
            assert_eq!(actual.1[0].len(), 1);
            assert!(actual.1[0][0].starts_with("silent-close-pass "));
            assert!(actual.1[1].is_empty());
            assert_eq!(actual.1[2], actual.1[0]);
            eprintln!(
                "1024 distant tracks, {med:?}: confirmation/unheard unbounded {unbounded_elapsed:?}, bounded {bounded_elapsed:?}"
            );
        }
    }

    #[test]
    fn narrow_circuit_farther_visit_survives_search_and_refinement() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let case = narrow_circuit_case(med);
        let result = run_case(&case, med);
        assert!(result.funnel.hypotheses[2].1.is_none());
        let top = result.candidates.first().expect("two locating passes");
        assert_eq!(top.n_explained, 3, "{:?}", top.events);
        let far = top.events.iter().find(|e| e.event == "far-visit").unwrap();
        assert_eq!(far.flight, "narrow-circuit");
        assert_eq!(far.role, "confirmer");
        assert!(far.core, "{far:?}");
        assert!((top.t_start_utc - case.t_s).abs() < 1.0);
        let refined = result.refine.as_ref().expect("all three passes refine");
        assert!(haversine_m(refined.lat, refined.lon, case.obs.0, case.obs.1) < 60.0);
    }

    #[test]
    fn fine_seeds_keep_clock_cells_and_merge_same_clock_duplicates_deterministically() {
        // This Unix time lies exactly on a 20 s boundary. Fractional seconds on either
        // side must keep the join's distinct clock cells when the spatial cells are merged.
        let start = 1_788_895_000.0;
        let seed = Joined {
            ei: 0,
            ej: 1,
            ti: 0,
            tj: 1,
            te_i: start + 300.0,
            te_j: start + 600.0,
            e: 100.0,
            n: 100.0,
            t_s: start + 0.125,
        };
        let before = Joined {
            t_s: start - 0.125,
            ..seed
        };
        let later = Joined {
            te_i: seed.te_i + 1200.0,
            te_j: seed.te_j + 1200.0,
            t_s: seed.t_s + 1200.0,
            ..seed
        };
        let better = Joined { e: 150.0, ..seed };
        let tied = Joined { e: 200.0, ..seed };
        let other_pair = Joined { tj: 2, ..seed };
        let mut input = vec![
            (seed, 0.4),
            (tied, 0.9),
            (before, 0.5),
            (later, 0.5),
            (better, 0.9),
            (other_pair, 0.1),
        ];
        let summarize = |groups: Vec<FineSeedGroup>| {
            groups
                .into_iter()
                .map(|g| {
                    let (j, s) = g[0];
                    (j.tj, j.t_s, j.e, s)
                })
                .collect::<Vec<_>>()
        };
        let groups = ranked_fine_seeds(input.clone());
        assert_eq!(groups[0], [(better, 0.9), (tied, 0.9), (seed, 0.4)]);
        assert_eq!(groups.iter().map(Vec::len).sum::<usize>(), input.len());
        let expected = vec![
            (1, seed.t_s, better.e, 0.9),
            // The other flight pair still gets its first cell before this pair's second.
            (2, seed.t_s, seed.e, 0.1),
            (1, before.t_s, seed.e, 0.5),
            (1, later.t_s, seed.e, 0.5),
        ];
        assert_eq!(summarize(ranked_fine_seeds(input.clone())), expected);
        input.reverse();
        assert_eq!(ranked_fine_seeds(input.clone()), groups);
        assert_eq!(summarize(ranked_fine_seeds(input.clone())), expected);
        for t_s in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300] {
            input.push((Joined { t_s, ..seed }, 1.0));
        }
        assert_eq!(summarize(ranked_fine_seeds(input)), expected);
    }

    // Scheduling-only tests supply outcomes. Physical grid and CPA coverage is exercised below.
    fn same_fine_centre(a: &Joined, b: &Joined) -> bool {
        (a.e, a.n) == (b.e, b.n)
    }

    #[test]
    fn fine_recovery_preserves_original_priority_and_counts_only_unchecked_work() {
        let seed = |id| {
            (
                Joined {
                    ei: 0,
                    ej: 1,
                    ti: 0,
                    tj: 1,
                    te_i: id as f64,
                    te_j: 0.0,
                    e: 0.0,
                    n: 0.0,
                    t_s: 0.0,
                },
                1.0,
            )
        };
        // Supplied outcomes test scheduling only; physical scoring is exercised below.
        let groups = vec![
            vec![seed(0), seed(1)],
            vec![seed(2), seed(3), seed(4)],
            vec![seed(5), seed(6)],
            vec![seed(7), seed(8)],
        ];
        for budget in 4..=7 {
            let originals = AtomicUsize::new(0);
            let visited = std::sync::Mutex::new(Vec::new());
            let (out, attempted, cut) = score_fine_seeds(
                groups.clone(),
                budget,
                &|j| {
                    let id = j.te_i as usize;
                    if [0, 2, 5, 7].contains(&id) {
                        originals.fetch_add(1, Ordering::SeqCst);
                    } else {
                        assert_eq!(originals.load(Ordering::SeqCst), 4);
                    }
                    visited.lock().unwrap().push(id);
                    [0, 4, 6, 7].contains(&id).then_some(id)
                },
                &same_fine_centre,
            );
            let expected = match budget {
                4 | 5 => vec![0, 7],
                6 => vec![0, 7, 6],
                _ => vec![0, 7, 6, 4],
            };
            assert_eq!(out, expected);
            assert_eq!(attempted, budget);
            assert_eq!(cut, budget < 7);
            let mut visited = visited.into_inner().unwrap();
            // Worker completion order is deliberately unconstrained.
            visited.sort_unstable();
            let expected_visited = match budget {
                4 => vec![0, 2, 5, 7],
                5 => vec![0, 2, 3, 5, 7],
                6 => vec![0, 2, 3, 5, 6, 7],
                _ => vec![0, 2, 3, 4, 5, 6, 7],
            };
            assert_eq!(visited, expected_visited);
        }

        // Reaching the budget with no untested seed is a complete failed comparison.
        let (out, attempted, cut) = score_fine_seeds(
            vec![vec![seed(0)], vec![seed(2)]],
            2,
            &|_| None::<usize>,
            &same_fine_centre,
        );
        assert!(out.is_empty());
        assert_eq!(attempted, 2);
        assert!(!cut);
        let (out, attempted, cut) =
            score_fine_seeds(Vec::new(), 0, &|_| None::<usize>, &same_fine_centre);
        assert!(out.is_empty());
        assert_eq!(attempted, 0);
        assert!(!cut);
    }

    #[test]
    fn fine_recovery_keeps_clock_cells_and_skips_exact_duplicate_retries() {
        for base in [-20.0, 0.0, 1_788_895_000.0] {
            let seed = Joined {
                ei: 0,
                ej: 1,
                ti: 0,
                tj: 1,
                te_i: base + 120.0,
                te_j: base + 360.0,
                e: 100.0,
                n: 100.0,
                t_s: base + 0.125,
            };
            let other = Joined { e: 900.0, ..seed };
            let prior = Joined {
                t_s: base - 0.125,
                ..seed
            };
            let mut input = vec![(seed, 2.0), (seed, 2.0), (other, 1.0), (prior, 0.5)];
            let groups = ranked_fine_seeds(input.clone());
            input.reverse();
            assert_eq!(ranked_fine_seeds(input), groups);
            assert_eq!(groups.len(), 2);
            assert_eq!(groups[0], [(seed, 2.0), (other, 1.0)]);
            assert_eq!(groups[1], [(prior, 0.5)]);
            let (out, attempted, cut) = score_fine_seeds(
                groups,
                3,
                &|j| (j.e == other.e || j.t_s == prior.t_s).then_some(*j),
                &same_fine_centre,
            );
            assert_eq!(out, [prior, other]);
            assert_eq!(attempted, 3);
            assert!(!cut, "the exact duplicate must not spend the recovery slot");
        }
    }

    #[test]
    fn fine_recovery_batches_preserve_priority_and_exact_exhaustion() {
        let n = 4097;
        let seed = |id: usize, phase: usize| {
            (
                Joined {
                    ei: 0,
                    ej: 1,
                    ti: 0,
                    tj: 1,
                    te_i: id as f64,
                    te_j: phase as f64,
                    e: id as f64,
                    n: 0.0,
                    t_s: 0.0,
                },
                1.0,
            )
        };
        let groups: Vec<_> = (0..n)
            .map(|id| vec![seed(id, 0), seed(id, 1), seed(id, 2)])
            .collect();
        let expected: Vec<_> = (0..n).map(|id| (id as f64).to_bits()).collect();
        // All successes retain their original indexed order and release every fallback.
        let (out, attempted, cut) = score_fine_seeds(
            groups.clone(),
            n,
            &|j| {
                assert_eq!(j.te_j, 0.0);
                Some(j.e.to_bits())
            },
            &same_fine_centre,
        );
        assert_eq!(out, expected);
        assert_eq!(attempted, n);
        assert!(!cut);

        for (budget, succeeds) in [(2 * n, false), (3 * n, false), (3 * n, true)] {
            let calls = [
                AtomicUsize::new(0),
                AtomicUsize::new(0),
                AtomicUsize::new(0),
            ];
            let (out, attempted, cut) = score_fine_seeds(
                groups.clone(),
                budget,
                &|j| {
                    let phase = j.te_j as usize;
                    calls[phase].fetch_add(1, Ordering::SeqCst);
                    if phase > 0 {
                        assert_eq!(calls[0].load(Ordering::SeqCst), n);
                    }
                    (succeeds && phase == 2).then_some(j.e.to_bits())
                },
                &same_fine_centre,
            );
            assert_eq!(attempted, budget);
            assert_eq!(calls[0].load(Ordering::SeqCst), n);
            assert_eq!(calls[1].load(Ordering::SeqCst), n);
            assert_eq!(
                calls[2].load(Ordering::SeqCst),
                if budget == 2 * n { 0 } else { n }
            );
            assert_eq!(cut, budget == 2 * n);
            assert_eq!(
                out,
                if succeeds {
                    expected.clone()
                } else {
                    Vec::new()
                }
            );
        }
    }

    #[test]
    fn fine_success_retries_preserve_legacy_recovery_priority_and_budget() {
        let seed = |id, east| {
            (
                Joined {
                    ei: 0,
                    ej: 1,
                    ti: 0,
                    tj: 1,
                    te_i: id as f64,
                    te_j: 0.0,
                    e: east,
                    n: 0.0,
                    t_s: 0.0,
                },
                1.0,
            )
        };
        let groups = vec![
            vec![seed(0, 0.0), seed(1, 100.0), seed(2, 800.0), seed(3, 850.0)],
            vec![seed(4, -2000.0), seed(5, -2000.0), seed(6, -2000.0)],
        ];
        for budget in 2..=6 {
            let visited = std::sync::Mutex::new(Vec::new());
            let (out, attempted, cut) = score_fine_seeds(
                groups.clone(),
                budget,
                &|j| {
                    let id = j.te_i as usize;
                    let mut visits = visited.lock().unwrap();
                    if id == 2 {
                        assert!(
                            visits.contains(&6),
                            "legacy recovery retains its budget priority"
                        );
                    }
                    visits.push(id);
                    [0, 2, 6].contains(&id).then_some(id)
                },
                &|a, b| (a.e - b.e).abs() <= 500.0,
            );
            assert_eq!(attempted, budget.min(5));
            assert_eq!(cut, budget < 5);
            assert_eq!(
                out,
                match budget {
                    2 | 3 => vec![0],
                    4 => vec![0, 6],
                    _ => vec![0, 6, 2],
                }
            );
            let mut visits = visited.into_inner().unwrap();
            visits.sort_unstable();
            assert!(!visits.contains(&1) && !visits.contains(&3));
            assert_eq!(visits.len(), attempted);
        }
    }

    #[test]
    fn fine_periphery_preserves_every_earlier_recovery_and_spends_only_remaining_budget() {
        let seed = |id, east| {
            (
                Joined {
                    ei: 0,
                    ej: 1,
                    ti: 0,
                    tj: 1,
                    te_i: id as f64,
                    te_j: 0.0,
                    e: east,
                    n: 0.0,
                    t_s: 0.0,
                },
                1.0,
            )
        };
        let groups = vec![
            vec![seed(0, 0.0), seed(1, 100.0), seed(2, 800.0), seed(3, 850.0)],
            vec![seed(4, -2000.0), seed(5, -2000.0), seed(6, -2000.0)],
        ];
        for budget in 2..=7 {
            let visited = std::sync::Mutex::new(Vec::new());
            let free_inspections = AtomicUsize::new(0);
            let (out, attempted, cut) = score_fine_seeds_with_periphery(
                groups.clone(),
                budget,
                &|j| {
                    let id = j.te_i as usize;
                    visited.lock().unwrap().push(id);
                    [0, 2, 6].contains(&id).then_some(id)
                },
                &|a, b| (a.e - b.e).abs() <= 500.0,
                &|j, successes, can_score| {
                    let id = j.te_i as usize;
                    // Only fully searched grids certify later coverage; recovered
                    // periphery successes must not chain CPA-equivalence tolerances.
                    assert_eq!(
                        successes.iter().map(|j| j.te_i as usize).collect::<Vec<_>>(),
                        [0, 2]
                    );
                    let mut visits = visited.lock().unwrap();
                    assert!(visits.contains(&6) && visits.contains(&2));
                    match id {
                        1 if can_score => {
                            visits.push(id);
                            FineSeedRecovery::Scored(Some(id))
                        }
                        1 => FineSeedRecovery::Unchecked,
                        3 => {
                            free_inspections.fetch_add(1, Ordering::SeqCst);
                            FineSeedRecovery::Covered
                        }
                        _ => panic!("unexpected deferred seed {id}"),
                    }
                },
            );
            assert_eq!(attempted, budget.min(6));
            assert_eq!(cut, budget < 6);
            assert_eq!(
                out,
                match budget {
                    2 | 3 => vec![0],
                    4 => vec![0, 6],
                    5 => vec![0, 6, 2],
                    _ => vec![0, 6, 2, 1],
                }
            );
            let visits = visited.into_inner().unwrap();
            assert_eq!(visits.len(), attempted);
            assert!(!visits.contains(&3));
            assert_eq!(
                free_inspections.load(Ordering::SeqCst),
                usize::from(budget >= 6),
                "a covered last seed must be free even at exact budget exhaustion"
            );
        }
    }

    #[test]
    fn fine_success_extent_uses_local_grid_and_keeps_distinct_cpa_visits() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let case = narrow_circuit_case(med);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let inp = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: vec![],
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let frame = Frame::new(&case.p.region);
        let (e, n) = frame.en(case.obs.0, case.obs.1);
        let scored = Joined {
            ei: 0,
            ej: 1,
            ti: 0,
            tj: 1,
            te_i: case.t_s + 300.0,
            te_j: case.t_s + 650.0,
            e,
            n,
            t_s: case.t_s,
        };
        let local = Enu::new(case.obs.0, case.obs.1, 0.0);
        let shifted = |east, north| {
            let (la, lo, _) = local.to_geodetic([east, north, 0.0]);
            let (e, n) = frame.en(la, lo);
            Joined { e, n, ..scored }
        };
        let mut p = case.p.clone();
        p.fine_half_m = 540.0;
        for (east, north, inside) in [
            (100.0, 0.0, true),
            (499.0, -499.0, true),
            (-499.0, 499.0, true),
            (501.0, 0.0, false),
            (0.0, -501.0, false),
            (-800.0, 800.0, false),
        ] {
            assert_eq!(
                fine_seed_covered(&scored, &shifted(east, north), &frame, &inp, &p),
                inside,
                "({east}, {north}); extent rounds to the 500 m grid edge"
            );
        }
        // Centre coverage alone leaves partly uncovered corners. The legacy pass still
        // skips this grid; the deferred pass separately inspects those outer proposals.
        let same_visit = Joined {
            te_i: scored.te_i + 0.25,
            ..scored
        };
        assert!(fine_seed_covered(&scored, &same_visit, &frame, &inp, &p));
        let other_visit = Joined {
            te_i: scored.te_i + 120.0,
            ..scored
        };
        assert!(!fine_seed_covered(&scored, &other_visit, &frame, &inp, &p));
        let absent_visit = Joined {
            te_j: case.t_s - 500.0,
            ..scored
        };
        assert!(!fine_seed_covered(&scored, &absent_visit, &frame, &inp, &p));
        let (out, attempted, cut) = score_fine_seeds(
            vec![vec![(scored, 2.0), (same_visit, 1.5), (other_visit, 1.0)]],
            2,
            &|j| Some(*j),
            &|a, b| fine_seed_covered(a, b, &frame, &inp, &p),
        );
        assert_eq!(out, [scored, other_visit]);
        assert_eq!(attempted, 2);
        assert!(!cut);
    }

    #[test]
    fn fine_recovery_finds_the_two_flyovers_outside_the_best_quick_seeds_grid() {
        check_fine_seed_recovery(200.0, 1200.0, false, false);
    }

    #[test]
    fn fine_success_keeps_a_better_location_beyond_its_grid() {
        check_fine_seed_recovery(100.0, 2000.0, true, false);
    }

    #[test]
    fn fine_success_recovers_the_two_flyovers_in_an_overlapping_grids_periphery() {
        check_fine_seed_recovery(100.0, 2000.0, true, true);
    }

    fn check_fine_seed_recovery(
        speed: f64,
        height: f64,
        original_succeeds: bool,
        overlapping: bool,
    ) {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let prop = Prop::still(343.0);
        let x = observer(lat, lon, &dem).x;
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        // Both quick seeds lie in the same 1 km cell. The leading seed is 800 m
        // from truth on each axis, leaving truth 300 m outside its fine grid.
        // An overlapping alternative only moves halfway there: its centre is covered
        // by the first grid, but its own outer nodes still include the true observer.
        for base in [0.0, 1_788_895_000.0] {
            let sign = if base == 0.0 { 1.0 } else { -1.0 };
            let centre = (lat - sign * 900.0 / mlat, lon - sign * 900.0 / mlon);
            let region = BBox::new(
                centre.0 - 2500.0 / mlat,
                centre.1 - 2500.0 / mlon,
                centre.0 + 2500.0 / mlat,
                centre.1 + 2500.0 / mlon,
            );
            let start = base + 10.0;
            let p = SearchParams::new(start - 10.0, start + 10.0, 600.0, region);
            let frame = Frame::new(&region);
            let (e, n) = frame.en(lat, lon);
            let truth = Joined {
                ei: 0,
                ej: 1,
                ti: 0,
                tj: 1,
                te_i: start + 120.0,
                te_j: start + 360.0,
                e,
                n,
                t_s: start,
            };
            let bad = Joined {
                e: e - sign * 800.0,
                n: n - sign * 800.0,
                ..truth
            };
            let good = Joined {
                e: e - sign * if overlapping { 400.0 } else { 0.0 },
                n: n - sign * if overlapping { 400.0 } else { 0.0 },
                ..truth
            };
            let (bla, blo) = frame.latlon(bad.e, bad.n);
            let wrong = observer(bla, blo, &dem);
            let mut tracks = Vec::new();
            let mut events = Vec::new();
            for (key, position, velocity, t_cpa, f0) in [
                ("A", [0.0, sign * 1000.0, height], [sign * speed, 0.0, 0.0], 120.0, 300.0),
                ("B", [sign * 1000.0, 0.0, height], [0.0, sign * speed, 0.0], 360.0, 420.0),
            ] {
                let mut tr = straight_track(
                    &enu,
                    position,
                    velocity,
                    start + t_cpa,
                    start - 200.0,
                    start + 800.0,
                    5.0,
                );
                tr.key = key.into();
                let mut ev = synth_event(key, &tr, x, start, f0, 343.0, start + t_cpa, &prop);
                ev.sigma_hz = (0.002 * ev.f0).max(0.12);
                ev.f0_tol = (0.04 * ev.f0).max(4.0);
                ev.tr_t = (0..360)
                    .map(|k| ev.t_rec - 20.0 + 40.0 * k as f64 / 359.0)
                    .collect();
                ev.tr_f = ev
                    .tr_t
                    .iter()
                    .map(|&t| f0 * tr.solve_emission_p(start + t, x, &prop, None).unwrap().2)
                    .collect();
                // A minority of observed points has jumped to a coherent competing
                // curve. Every quick sample comes from those actual trace points;
                // the dense robust fit still sees 320 points from the true pass.
                let (quick_times, _) = subsample(&ev.tr_t, &ev.tr_f, 40);
                for t in quick_times {
                    let k = ev.tr_t.iter().position(|&tt| tt == t).unwrap();
                    ev.tr_f[k] = f0
                        * tr.solve_emission_p(start + t, wrong.x, &prop, None)
                            .unwrap()
                            .2;
                }
                (ev.q_t, ev.q_f) = subsample(&ev.tr_t, &ev.tr_f, 40);
                tracks.push(tr);
                events.push(ev);
            }
            let inp = SearchInputs {
                events: events.clone(),
                tracks: &tracks,
                heard_times: events.iter().map(|ev| ev.t_rec).collect(),
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            };
            let quick: Vec<_> = [bad, good]
                .into_iter()
                .map(|mut j| {
                    let (la, lo) = frame.latlon(j.e, j.n);
                    let pe = eval_point(
                        &observer(la, lo, &dem),
                        &[(0, 0, j.te_i), (1, 1, j.te_j)],
                        &events,
                        &tracks,
                        &p,
                        &atmo,
                        true,
                        true,
                        true,
                    )
                    .expect("both physical seeds must pass the unchanged quick gates");
                    assert!(pe.chis.iter().all(|fit| fit.chi <= p.quick_chi));
                    j.t_s = pe.t_s;
                    let score = pe
                        .chis
                        .iter()
                        .zip(&events)
                        .map(|(fit, ev)| ev_weight(ev) * (1.0 - fit.chi / p.quick_chi).max(0.0))
                        .sum();
                    (j, score)
                })
                .collect();
            assert!(
                quick[0].1 > quick[1].1,
                "the actual quick fit must prefer the wrong seed"
            );
            let groups = ranked_fine_seeds(quick);
            assert_eq!(groups.len(), 1);
            assert_eq!(groups[0].len(), 2);
            assert_eq!(groups[0][0].0.e, bad.e);
            let score = |j: &Joined| fine_candidate(j, &frame, &events, &inp, &p, &[]);
            let covered = |a: &Joined, b: &Joined| fine_seed_covered(a, b, &frame, &inp, &p);
            assert_eq!(
                covered(&groups[0][0].0, &groups[0][1].0),
                overlapping,
                "the overlap case is discarded by the old centre-only coverage test"
            );
            let (old, attempted, cut) = score_fine_seeds(groups.clone(), 1, &score, &covered);
            assert_eq!(
                old.len(),
                usize::from(original_succeeds),
                "the original grid's outcome establishes the recovery being tested"
            );
            assert_eq!(attempted, 1);
            assert_eq!(cut, !overlapping);
            let original = groups[0][0].0;
            let alternative = groups[0][1].0;
            if overlapping {
                assert!(!fine_grid_point_covered(
                    &original, &alternative, (lat, lon), &frame, &inp, &p,
                ));
                for duplicate in [
                    original,
                    Joined {
                        te_i: original.te_i + 0.25,
                        ..original
                    },
                ] {
                    assert!(matches!(
                        fine_periphery_candidate(
                            &duplicate, &[original], &frame, &events, &inp, &p, &[], false,
                        ),
                        FineSeedRecovery::Covered
                    ));
                }
                // This smaller requested region lies wholly within the original grid.
                // Uncovered nodes outside it must not spend a slot or report truncation.
                let mut bounded = p.clone();
                bounded.region = BBox::new(
                    bla - 50.0 / mlat,
                    blo - 50.0 / mlon,
                    bla + 50.0 / mlat,
                    blo + 50.0 / mlon,
                );
                assert!(matches!(
                    fine_periphery_candidate(
                        &alternative, &[original], &frame, &events, &inp, &bounded, &[], false,
                    ),
                    FineSeedRecovery::Covered
                ));
            }
            let (recovered, attempted, cut) = score_fine_seeds_with_periphery(
                groups,
                2,
                &score,
                &covered,
                &|j, successes, can_score| {
                    fine_periphery_candidate(
                        j, successes, &frame, &events, &inp, &p, &[], can_score,
                    )
                },
            );
            assert_eq!(attempted, 2);
            assert!(!cut);
            assert_eq!(recovered.len(), 1 + old.len());
            let found = recovered.last().unwrap();
            if overlapping {
                assert!(!fine_grid_point_covered(
                    &original,
                    &alternative,
                    (found.lat, found.lon),
                    &frame,
                    &inp,
                    &p,
                ));
            }
            if let Some(original) = old.first() {
                assert!(haversine_m(lat, lon, original.lat, original.lon) > 300.0);
                assert_eq!(
                    serde_json::to_value(&recovered[0]).unwrap(),
                    serde_json::to_value(original).unwrap(),
                    "recovery must retain the original successful candidate exactly"
                );
                assert!(found.pair_chi < original.pair_chi);
            }
            assert!(haversine_m(lat, lon, found.lat, found.lon) < 150.0);
            assert!((found.t_start_utc - start).abs() < 1.0);
            assert_eq!(found.trk, [(0, 0), (1, 1)]);
            for key in ["A", "B"] {
                assert!(found.events.iter().any(|m| m.event == key
                    && m.flight == key
                    && m.chi <= p.kappa
                    && m.coverage >= 0.99));
            }
        }
    }

    #[test]
    fn repeated_flight_pair_keeps_both_recording_clocks() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let (lat, lon) = (40.8765, -73.5250);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let t_s = 1_788_895_000.0;
        let period = 1200.0;
        let omega = std::f64::consts::TAU / period;
        let prop = Prop::from_medium(&med, &enu);
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        for (key, radius, distance, altitude, cpa, rotate, f0) in [
            ("northbound", 10_000.0, 1500.0, 900.0, 300.0, false, 112.7),
            ("eastbound", 15_000.0, 2500.0, 1200.0, 600.0, true, 129.5),
        ] {
            let mut tr = straight_track(
                &enu,
                [distance, 0.0, altitude],
                [0.0, radius * omega, 0.0],
                t_s + cpa,
                t_s,
                t_s + period + 900.0,
                5.0,
            );
            tr.key = key.into();
            // Identical laps produce the same two curves at two possible recording clocks.
            // Reduce the phase before sin/cos so the repeated track samples agree exactly.
            for (i, &t) in tr.t.iter().enumerate() {
                let (sin, cos) = (omega * (t - t_s - cpa).rem_euclid(period)).sin_cos();
                let mut position = [distance + radius * (1.0 - cos), radius * sin, altitude];
                let mut velocity = [radius * omega * sin, radius * omega * cos, 0.0];
                if rotate {
                    position.swap(0, 1);
                    velocity.swap(0, 1);
                }
                tr.pos[i] = enu.to_ecef(position);
                tr.vel[i] = enu.vec_to_ecef(velocity);
            }
            events.push(synth_event(key, &tr, x, t_s, f0, 343.0, t_s + cpa, &prop));
            tracks.push(tr);
        }
        // Only the later clock has this third flyover. It may confirm the pair, but cannot
        // rescue a lost clock by seeding its own pair: the two repeating events drive the join.
        let mut confirmer = straight_track(
            &enu,
            [2000.0, -2000.0, 1200.0],
            [70.0, 70.0, 0.0],
            t_s + period + 800.0,
            t_s + period + 600.0,
            t_s + period + 1000.0,
            5.0,
        );
        confirmer.key = "later-only".into();
        let mut event = synth_event(
            "later-only",
            &confirmer,
            x,
            t_s + period,
            160.0,
            343.0,
            t_s + period + 800.0,
            &prop,
        );
        event.quality = 90.0;
        events.push(event);
        tracks.push(confirmer);
        let region = BBox::new(lat - 0.006, lon - 0.008, lat + 0.006, lon + 0.008);
        let mut p = SearchParams::new(t_s - 60.0, t_s + period + 60.0, 900.0, region);
        p.max_events = 2;
        p.refine_half_m = 100.0;
        let case = TwoCase {
            tracks,
            events,
            p,
            t_s,
            obs: (lat, lon),
        };
        let result = run_case(&case, med);
        assert!(result.funnel.truncated.is_empty(), "{:?}", result.funnel);
        assert!(result.funnel.hypotheses[2].1.is_none());
        for start in [t_s, t_s + period] {
            assert!(
                result.candidates.iter().any(|candidate| {
                    (candidate.t_start_utc - start).abs() < 3.0
                        && haversine_m(candidate.lat, candidate.lon, lat, lon) < 150.0
                        && candidate.events.len() >= 2
                }),
                "lost recording clock {start}, funnel {:?}: {:?}",
                result.funnel,
                result
                    .candidates
                    .iter()
                    .map(|c| (c.t_start_utc - t_s, c.lat, c.lon))
                    .collect::<Vec<_>>()
            );
        }
        let winner = result.candidates.first().unwrap();
        assert!((winner.t_start_utc - (t_s + period)).abs() < 1.0);
        assert_eq!(winner.events.len(), 3);
        let matched = winner
            .events
            .iter()
            .find(|m| m.event == "later-only")
            .unwrap();
        assert_eq!(matched.flight, "later-only");
        assert_eq!(matched.role, "confirmer");
    }

    #[test]
    fn wind_delayed_pass_identity_keeps_a_returning_confirmer() {
        let medium = fdop_types::atmo::Medium {
            c: 343.0,
            wind_e: 80.0,
            wind_n: 0.0,
        };
        let atmo = fdop_types::atmo::UniformAtmosphere(medium);
        let dem = FlatElevation(0.0);
        for start in [0.0, 1_788_895_000.0] {
            let case = circuit_flyover_case(medium);
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let prop = Prop::from_medium(&medium, &enu);
            let mut circuit = case.tracks[0].clone();
            for (i, t) in circuit.t.iter_mut().enumerate() {
                *t += start - case.t_s;
                let mut pos = enu.from_ecef(circuit.pos[i]);
                // Keep the same subsonic flight farther east. Sound traveling back
                // against the wind has a delay over 30 seconds longer than d/c at 40 km.
                // This exercises the supported search envelope, not audibility.
                pos[0] += 39_000.0;
                circuit.pos[i] = enu.to_ecef(pos);
            }
            let first = synth_event(
                "first",
                &circuit,
                o.x,
                start,
                112.7,
                343.0,
                start + 400.0,
                &prop,
            );
            let returning = synth_event(
                "returning",
                &circuit,
                o.x,
                start,
                114.5,
                343.0,
                start + 1200.0,
                &prop,
            );
            let p = SearchParams::new(start, start, 1600.0, case.p.region);
            let tracks = [circuit];
            let tix = TimeIndex::new(&tracks);
            let explain = |ev: &SearchEvent, exclude: &[(u32, f64)]| {
                best_confirmer(&o, start, ev, &tracks, &tix, &p, &atmo, exclude)
            };
            let (_, original, ti) = explain(&first, &[]).expect("the first physical pass fits");
            let cpa = tracks[0]
                .cpa_nearest_time(o.x, start + 400.0, 100.0)
                .unwrap();
            assert_eq!(ti, 0);
            assert!((original.cpa_emission_utc() - cpa.t_e).abs() < 0.001);
            let old_seed = original.t_cpa_heard_utc - original.d / original.c_path;
            assert!(old_seed - cpa.t_e > 30.0);
            assert!(
                explain(&returning, &[(ti, old_seed)]).is_none(),
                "the old seed mistakes a missing prior CPA for an excluded whole track"
            );
            let used = [(ti, original.cpa_emission_utc())];
            let (chi, recovered, recovered_track) = explain(&returning, &used)
                .expect("retaining the original CPA must leave a separate return eligible");
            assert_eq!(recovered_track, ti);
            assert!(chi < 1.0 && recovered.coverage >= 0.99, "{recovered:?}");
            assert!((recovered.cpa_emission_utc() - start - 1200.0).abs() < 0.002);
            assert!(
                explain(&first, &used).is_none(),
                "retaining emission time must still exclude the already matched pass"
            );
        }
    }

    #[test]
    fn emission_identity_preserves_calm_arithmetic_and_report_fields() {
        let dem = FlatElevation(0.0);
        for medium in [
            fdop_types::atmo::Medium::still(343.0),
            fdop_types::atmo::Medium {
                c: 339.0,
                wind_e: 7.0,
                wind_n: -5.0,
            },
        ] {
            let case = narrow_circuit_case(medium);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let atmo = fdop_types::atmo::UniformAtmosphere(medium);
            let tix = TimeIndex::new(&case.tracks);
            let (_, matched, _) = best_confirmer(
                &o,
                case.t_s,
                &case.events[0],
                &case.tracks,
                &tix,
                &case.p,
                &atmo,
                &[],
            )
            .unwrap();
            let cpa = case.tracks[0]
                .cpa_nearest_time(o.x, case.t_s + 420.0, 30.0)
                .unwrap();
            if medium == fdop_types::atmo::Medium::still(343.0) {
                assert!(matched.t_cpa_emitted_utc.is_none());
                assert_eq!(
                    matched.cpa_emission_utc().to_bits(),
                    (matched.t_cpa_heard_utc - matched.d / matched.c_path).to_bits()
                );
            } else {
                assert_eq!(
                    matched.cpa_emission_utc().to_bits(),
                    matched.t_cpa_emitted_utc.unwrap().to_bits()
                );
                assert!((matched.cpa_emission_utc() - cpa.t_e).abs() < 0.002);
            }
            let report = serde_json::to_value(&matched).unwrap();
            assert!(report.get("t_cpa_emitted_utc").is_none());
            assert_eq!(report["t_cpa_heard_utc"], matched.t_cpa_heard_utc);
        }
        let manual = EventMatch {
            t_cpa_heard_utc: 30.0,
            d: 3430.0,
            c_path: 343.0,
            ..EventMatch::default()
        };
        assert_eq!(manual.cpa_emission_utc(), 20.0);
    }

    #[test]
    fn returning_aircraft_pass_can_confirm_a_candidate() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let case = circuit_flyover_case(med);
        let result = run_case(&case, med);
        assert_eq!(result.funnel.events_used, 3);
        assert!(result.funnel.hypotheses[2].1.is_none());
        let top = result
            .candidates
            .first()
            .expect("the two initial flyovers locate the observer");
        assert_eq!(top.n_explained, 3, "{:?}", top.events);
        let returning = top.events.iter().find(|m| m.event == "returning").unwrap();
        assert_eq!(returning.flight, "circuit");
        assert_eq!(returning.role, "confirmer");
        assert!(returning.core, "{returning:?}");
        assert!((top.t_start_utc - case.t_s).abs() < 1.0);
        let refined = result.refine.as_ref().unwrap();
        assert!(haversine_m(refined.lat, refined.lon, case.obs.0, case.obs.1) < 60.0);
    }

    #[test]
    fn same_aircraft_pass_cannot_confirm_twice() {
        for med in [
            fdop_types::atmo::Medium::still(343.0),
            fdop_types::atmo::Medium {
                c: 339.0,
                wind_e: 7.0,
                wind_n: -5.0,
            },
        ] {
            let case = circuit_flyover_case(med);
            let dem = FlatElevation(0.0);
            let o = observer(case.obs.0, case.obs.1, &dem);
            let atmo = fdop_types::atmo::UniformAtmosphere(med);
            let tix = TimeIndex::new(&case.tracks);
            let mut duplicate = case.events[0].clone();
            duplicate.id = "another-tone-of-first".into();
            let explain = |exclude: &[(u32, f64)]| {
                best_confirmer(
                    &o,
                    case.t_s,
                    &duplicate,
                    &case.tracks,
                    &tix,
                    &case.p,
                    &atmo,
                    exclude,
                )
            };
            let (_, original, _) = explain(&[]).expect("the original pass must fit");
            let emission_seed = original.cpa_emission_utc();
            assert!(
                explain(&[(0, emission_seed)]).is_none(),
                "one pass cannot supply two matches"
            );
        }
    }

    #[test]
    fn unheard_closer_return_of_an_explained_aircraft_counts() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = circuit_flyover_case(med);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let o = observer(case.obs.0, case.obs.1, &dem);
        let tix = TimeIndex::new(&case.tracks);
        let candidate = explain_at(
            &SearchInputs {
                events: case.events[..2].to_vec(),
                tracks: &case.tracks,
                heard_times: vec![],
                coarse_dem: &dem,
                fine_dem: &dem,
                atmo: &atmo,
            },
            &case.p,
            case.obs.0,
            case.obs.1,
            case.t_s,
            5.0,
            &[
                ("first".into(), "circuit".into()),
                ("middle".into(), "crossing".into()),
            ],
        )
        .unwrap();
        // Explained passes and an equally distant return cannot fall inside half the
        // nearest explained distance, even without a separate list of heard detections.
        assert!(unheard_passes(&candidate, &o, &case.tracks, &tix, &[], &case.p, &atmo).is_empty());

        // Between the two circuit passes, smoothly shift the circle 900 m toward the
        // observer and descend 700 m. The original explained traces remain unchanged.
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let circuit = &mut case.tracks[0];
        for (i, &t) in circuit.t.iter().enumerate() {
            let u = ((t - case.t_s - 600.0) / 400.0).clamp(0.0, 1.0);
            let shift = u * u * (3.0 - 2.0 * u);
            let rate = 6.0 * u * (1.0 - u) / 400.0;
            let pos = enu.from_ecef(circuit.pos[i]);
            let vel = enu.vec_from_ecef(circuit.vel[i]);
            circuit.pos[i] = enu.to_ecef([pos[0] - 900.0 * shift, pos[1], pos[2] - 700.0 * shift]);
            circuit.vel[i] =
                enu.vec_to_ecef([vel[0] - 900.0 * rate, vel[1], vel[2] - 700.0 * rate]);
        }
        let close = circuit.cpa_near(o.x, case.t_s + 1200.0, 100.0).unwrap();
        assert!(candidate.events.iter().all(|m| close.d < 0.5 * m.d));
        let t_rec = close.t_r(case.p.c) - candidate.t_start_utc;
        // The fixture changed the catalogue after indexing; production keeps it immutable.
        // Rebuild its bounds, and compare with the original unscreened time query.
        let mut unbounded = tix;
        unbounded.bounds.fill(None);
        let baseline = unheard_passes(
            &candidate,
            &o,
            &case.tracks,
            &unbounded,
            &[],
            &case.p,
            &atmo,
        );
        assert_eq!(
            baseline.len(),
            1,
            "the unpruned return was missed: {baseline:?}"
        );
        let tix = TimeIndex::new(&case.tracks);
        let silent = unheard_passes(&candidate, &o, &case.tracks, &tix, &[], &case.p, &atmo);
        assert_eq!(silent, baseline);
        assert_eq!(
            silent.len(),
            1,
            "the silent close return was missed: {silent:?}"
        );
        assert!(silent[0].starts_with("circuit "), "{silent:?}");
        assert!(
            unheard_passes(&candidate, &o, &case.tracks, &tix, &[t_rec], &case.p, &atmo).is_empty()
        );
        // An unrelated detection outside the existing 25-second hearing window cannot excuse it.
        assert_eq!(
            unheard_passes(
                &candidate,
                &o,
                &case.tracks,
                &tix,
                &[t_rec + 30.0],
                &case.p,
                &atmo,
            )
            .len(),
            1
        );
    }

    #[test]
    fn unheard_passes_need_supported_archive_geometry() {
        use crate::track::{BuildParams, build};
        use fdop_types::engine::EngineClass;
        use fdop_types::store::{FlightLeg, TrackPoint, alt_src};

        let medium = fdop_types::atmo::Medium::still(343.0);
        let case = two_flyover_case(medium);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(medium);
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let o = observer(case.obs.0, case.obs.1, &dem);
        let inp = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: vec![],
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let candidate = explain_at(
            &inp,
            &case.p,
            case.obs.0,
            case.obs.1,
            case.t_s,
            5.0,
            &[("e1".into(), "A".into()), ("e2".into(), "B".into())],
        )
        .expect("the two complete synthetic flyovers fit their true observer and clock");
        assert_eq!(candidate.events.len(), 2);
        assert!(
            candidate
                .events
                .iter()
                .all(|m| m.chi < 1.0 && m.coverage > 0.99)
        );
        let threshold = candidate
            .events
            .iter()
            .map(|m| m.d)
            .fold(f64::INFINITY, f64::min)
            / 2.0;
        let base_index = TimeIndex::new(&case.tracks);
        assert!(
            unheard_passes(
                &candidate,
                &o,
                &case.tracks,
                &base_index,
                &[],
                &case.p,
                &atmo
            )
            .is_empty()
        );

        // Go through the production archive-to-track builder: its 180 s split limit
        // legitimately retains a model whose 120 s interpolation is too sparse for
        // the search's stricter 90 s acoustic support limit.
        let build_pass = |times: &[f64]| {
            let leg = FlightLeg {
                key: "synthetic-close-pass".into(),
                icao: String::new(),
                reg: String::new(),
                typ: "C172".into(),
                source: "synthetic".into(),
                engine: EngineClass::Piston,
                points: times
                    .iter()
                    .map(|&time| {
                        let (lat, lon, height) =
                            enu.to_geodetic([80.0 * (time - 500.0), 300.0, 500.0]);
                        TrackPoint {
                            t: case.t_s + time,
                            lat,
                            lon,
                            alt_m: height as f32,
                            gs_mps: f32::NAN,
                            track_deg: f32::NAN,
                            vrate_mps: f32::NAN,
                            alt_src: alt_src::GEOM,
                            flags: 0,
                        }
                    })
                    .collect(),
            };
            let models = build(&leg, &BuildParams::default());
            assert_eq!(models.len(), 1);
            assert_eq!(models[0].t.len(), times.len());
            models.into_iter().next().unwrap()
        };
        let dense: Vec<_> = (0..=28).map(|i| 430.0 + 5.0 * i as f64).collect();
        let mut endpoint: Vec<_> = (0..=14).map(|i| 430.0 + 5.0 * i as f64).collect();
        endpoint.push(500.2);
        for (name, times, supported, expected_gap) in [
            ("sparse", vec![430.0, 440.0, 560.0, 570.0], false, 120.0),
            ("limit", vec![430.0, 455.0, 545.0, 570.0], true, 90.0),
            (
                "repaired",
                vec![430.0, 440.0, 500.0, 560.0, 570.0],
                true,
                60.0,
            ),
            ("dense", dense, true, 5.0),
            ("endpoint", endpoint, false, 0.2),
        ] {
            let pass = build_pass(&times);
            let minima = cpas_in(&pass, o.x, f64::NEG_INFINITY, f64::INFINITY, threshold);
            assert_eq!(
                minima.len(),
                1,
                "{name}: the unchanged enumerator must find the close passage"
            );
            let cpa = minima[0];
            assert!(
                (cpa.t_e - case.t_s - 500.0).abs() < 0.002,
                "{name}: {cpa:?}"
            );
            assert!(cpa.d < threshold);
            assert_eq!(cpa.interior, name != "endpoint");
            if name != "endpoint" {
                assert_eq!(pass.gap_at(cpa.t_e), expected_gap);
            }
            let received = cpa.t_r(case.p.c) - case.t_s;
            assert!((30.0..=case.p.duration - 30.0).contains(&received));
            let mut tracks = case.tracks.clone();
            tracks.push(pass);
            let index = TimeIndex::new(&tracks);
            let unheard = unheard_passes(&candidate, &o, &tracks, &index, &[], &case.p, &atmo);
            assert_eq!(unheard.len(), usize::from(supported), "{name}: {unheard:?}");
            let score = evidence(&mut candidate.events.clone(), &[], unheard.len());
            let baseline = evidence(&mut candidate.events.clone(), &[], 0);
            assert_eq!(
                score,
                baseline - UNHEARD_NATS * usize::from(supported) as f64
            );
            // Restoring real reports restores the penalty; an actual heard detection
            // still excuses the same supported pass under the existing 25 s rule.
            assert!(
                unheard_passes(&candidate, &o, &tracks, &index, &[received], &case.p, &atmo)
                    .is_empty()
            );
        }
    }

    #[test]
    fn over_budget_events_only_confirm_and_say_so() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        case.p.max_hyp_per_event = 10;
        let res = run_case(&case, med);
        assert!(res.candidates.is_empty(), "funnel {:?}", res.funnel);
        assert_eq!(res.funnel.truncated.len(), 2);
        for id in ["e1", "e2"] {
            assert!(
                res.funnel
                    .truncated
                    .iter()
                    .any(|s| s.starts_with(&format!("hypotheses {id}:")))
            );
            assert!(
                res.warnings
                    .iter()
                    .any(|w| w.starts_with(&format!("{id}: ")) && w.contains("only confirms")),
                "{:?}",
                res.warnings
            );
        }
    }

    #[test]
    fn total_hypothesis_budget_marks_only_missing_pair_comparisons() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = compact_fine_grid_case(0.0, false);
        let complete = run_case(&case, med);
        assert!(!complete.candidates.is_empty());
        assert!(complete.funnel.truncated.is_empty());
        let (id, count) = &complete.funnel.hypotheses[1];
        assert!(count.is_some_and(|n| n > 0));

        // Enough storage for the first cloud, none for the second. The empty
        // result cannot count as a complete negative in a decoy-clock check.
        case.p.max_hyp_total = complete.funnel.hypotheses[0].1.unwrap();
        let cut = run_case(&case, med);
        assert!(cut.candidates.is_empty());
        assert_eq!(cut.funnel.truncated.len(), 1);
        assert!(cut.funnel.truncated[0].starts_with(&format!("hypotheses {id}:")));
        assert!(cut.funnel.hypotheses[1].1.is_none());

        // The same two clouds under an explicit one-driver search lose no
        // intended comparison. Nor does losing a lone cloud with no partner.
        case.p.max_events = 1;
        assert!(run_case(&case, med).funnel.truncated.is_empty());
        case.p.max_events = 2;
        case.p.max_hyp_total = 0;
        case.events[1].v_gate = [500.0, 600.0];
        let lone = run_case(&case, med);
        assert_eq!(
            lone.funnel
                .hypotheses
                .iter()
                .filter(|h| h.1.is_none())
                .count(),
            1
        );
        assert!(lone.funnel.truncated.is_empty());
    }

    #[test]
    fn quick_pair_budget_bounds_rejected_seeds_inside_one_pair() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let prop = Prop::from_medium(&med, &enu);
        let mut third = synth_event(
            "e3",
            &case.tracks[2],
            x,
            case.t_s,
            90.0,
            343.0,
            case.t_s + 1500.0,
            &prop,
        );
        // Keep the known A/B pair first; the third actual pass still supplies two
        // more pairable combinations that a cut in the first must leave unchecked.
        third.misfit = true;
        case.events.push(third);
        case.p.region = BBox::new(
            case.obs.0 - 0.01,
            case.obs.1 - 0.01,
            case.obs.0 + 0.01,
            case.obs.1 + 0.01,
        );
        case.p.start_lo = case.t_s - 30.0;
        case.p.start_hi = case.t_s + 30.0;
        case.p.max_quick = 0;
        case.p.max_fine = 0;
        // Force all quick checks to fail. Counting survivors instead of joined seeds
        // would perform every comparison despite these finite allowances.
        case.p.quick_chi = -1.0;
        let frame = Frame::new(&case.p.region);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let t_base = case.p.start_lo - 86_400.0;
        let clouds: Vec<_> = case.events[..2]
            .iter()
            .map(|ev| {
                hypotheses(
                    ev,
                    &case.tracks,
                    &case.p,
                    &frame,
                    &dem,
                    &atmo,
                    t_base,
                    usize::MAX,
                )
                .stored
                .unwrap()
            })
            .collect();
        let (a, b) = if clouds[0].len() <= clouds[1].len() {
            (0, 1)
        } else {
            (1, 0)
        };
        let expected_first = join(
            &clouds[a],
            &clouds[b],
            a,
            b,
            case.p.along_step_m.hypot(case.p.cross_step_m) + 120.0,
            case.events[a].t_tol
                + case.events[b].t_tol
                + case.p.along_dt_max
                + case.p.cross_step_m / case.p.c
                + 2.0,
            SAME_FLIGHT_MIN_DT_S,
            t_base,
        )
        .len();
        assert!(expected_first > 1);
        // A partial final pair needs the same cut report as one with later pairs.
        for event_count in [3, 2] {
            case.events.truncate(event_count);
            for budget in [0, 1] {
                case.p.max_quick = budget;
                let result = run_case(&case, med);
                let pair_count = event_count * (event_count - 1) / 2;
                assert_eq!(result.funnel.events_used, event_count);
                assert_eq!(result.funnel.event_pairs, pair_count);
                assert_eq!(result.funnel.joined, budget);
                assert_eq!(result.funnel.quick_passed, 0);
                assert_eq!(result.funnel.fine_scored, 0);
                assert_eq!(
                    result.funnel.truncated,
                    [
                        format!("join e1xe2: budget {budget} exhausted"),
                        format!("pairs: {pair_count} -> 0"),
                    ]
                );
                assert!(result.warnings.iter().any(|warning| {
                    warning.starts_with(&format!("e1xe2: checked {budget} original joined seeds"))
                        && warning.contains("this event pair is incomplete")
                }));
                assert!(result.candidates.is_empty());
                assert!(!result.margin_passes(3.0));
            }
        }
    }

    /// The confirmer cap is a cut like the pair and fine budgets: `run` must record it in the
    /// funnel and warn, because `margin_passes` lets a missing rival pass only when no cut was
    /// recorded.
    #[test]
    fn confirmer_cap_is_reported() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        case.p.max_confirm = usize::MAX;
        let res = run_case(&case, med);
        assert!(!res.candidates.is_empty(), "{:?}", res.funnel);
        assert!(res.funnel.confirmed >= res.candidates.len());
        assert!(res.funnel.confirmed <= res.funnel.fine_passed);
        assert!(
            !res.funnel
                .truncated
                .iter()
                .any(|s| s.starts_with("confirmers")),
            "{:?}",
            res.funnel
        );
        case.p.max_confirm = 0;
        let res = run_case(&case, med);
        assert_eq!(res.funnel.confirmed, 0);
        assert!(
            res.funnel
                .truncated
                .iter()
                .any(|s| s.starts_with("confirmers: ") && s.ends_with(" -> 0")),
            "{:?}",
            res.funnel
        );
        assert!(
            res.warnings
                .iter()
                .any(|w| w.contains("rival comparison is incomplete")),
            "{:?}",
            res.warnings
        );
    }

    #[test]
    fn rising_terrain_can_reenter_the_distance_gate() {
        struct Hillside {
            lat: f64,
            side: f64,
        }
        impl Elevation for Hillside {
            fn elev_m(&self, lat: f64, _lon: f64) -> f64 {
                let across = self.side * (lat - self.lat) * fdop_types::geo::m_per_deg(self.lat).0;
                1000.0 * ((across - 400.0) / 400.0).clamp(0.0, 1.0)
            }
            fn describe(&self) -> String {
                "synthetic hillside".into()
            }
        }

        let (lat, lon) = (40.8765, -73.5250);
        let enu = Enu::new(lat, lon, 0.0);
        let track = straight_track(
            &enu,
            [0.0, 0.0, 2000.0],
            [100.0, 0.0, 0.0],
            1000.0,
            900.0,
            1100.0,
            5.0,
        );
        let med = fdop_types::atmo::Medium::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let p = SearchParams::new(
            498.0,
            502.0,
            1000.0,
            BBox::new(lat - 0.03, lon - 0.03, lat + 0.03, lon + 0.03),
        );
        let frame = Frame::new(&p.region);
        let t_base = p.start_lo - 86_400.0;
        for side in [-1.0, 1.0] {
            let dem = Hillside { lat, side };
            let obs_lat = lat + side * 1050.0 / fdop_types::geo::m_per_deg(lat).0;
            let o = observer(obs_lat, lon, &dem);
            let ev = synth_event(
                "hill",
                &track,
                o.x,
                500.0,
                118.0,
                343.0,
                1000.0,
                &Prop::from_medium(&med, &enu),
            );
            // Near the flight, the valley floor is outside the slant-distance gate.
            // Farther across the ray, rising ground brings the observer back inside it.
            assert!(ev.d_gate[1] < 2000.0 - MIC_HEIGHT_M);
            let flat = hypotheses(
                &ev,
                std::slice::from_ref(&track),
                &p,
                &frame,
                &FlatElevation(0.0),
                &atmo,
                t_base,
                100_000,
            );
            assert_eq!(flat.count, 0, "the valley floor remains outside the gate");
            let cloud = hypotheses(
                &ev,
                std::slice::from_ref(&track),
                &p,
                &frame,
                &dem,
                &atmo,
                t_base,
                100_000,
            );
            let closest = cloud
                .stored
                .unwrap()
                .iter()
                .map(|h| {
                    let (la, lo) = frame.latlon(h.e as f64, h.n as f64);
                    haversine_m(la, lo, obs_lat, lon)
                })
                .fold(f64::INFINITY, f64::min);
            assert!(closest < p.cross_step_m / 2.0, "side {side}: {closest} m");
        }
    }

    #[test]
    fn outside_region_grid_points_do_not_suppress_interior_hypotheses() {
        struct Ravine {
            lat: f64,
            side: f64,
            center_elev: f64,
        }
        impl Elevation for Ravine {
            fn elev_m(&self, lat: f64, _lon: f64) -> f64 {
                let b = self.side * (lat - self.lat) * fdop_types::geo::m_per_deg(self.lat).0;
                if b <= 350.0 {
                    self.center_elev - (self.center_elev - 350.0) * (b / 350.0).clamp(0.0, 1.0)
                } else if b <= 400.0 {
                    350.0 + 250.0 * (b - 350.0) / 50.0
                } else {
                    600.0 + (b - 400.0).clamp(0.0, 300.0)
                }
            }
            fn describe(&self) -> String {
                "synthetic ravine".into()
            }
        }

        let (lat, lon) = (40.8765, -73.5250);
        let mlat = fdop_types::geo::m_per_deg(lat).0;
        let enu = Enu::new(lat, lon, 0.0);
        let track = straight_track(
            &enu,
            [0.0, 0.0, 1100.0 + MIC_HEIGHT_M],
            [100.0, 0.0, 0.0],
            1000.0,
            900.0,
            1100.0,
            5.0,
        );
        let med = fdop_types::atmo::Medium::still(343.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        for (side, center_elev) in [(-1.0, 1000.0), (1.0, 1000.0), (-1.0, 500.0), (1.0, 500.0)] {
            let dem = Ravine {
                lat,
                side,
                center_elev,
            };
            let (edge_a, edge_b) = (lat + side * 100.0 / mlat, lat + side * 500.0 / mlat);
            let p = SearchParams::new(
                498.0,
                502.0,
                1000.0,
                BBox::new(
                    edge_a.min(edge_b),
                    lon - 0.02,
                    edge_a.max(edge_b),
                    lon + 0.02,
                ),
            );
            let obs_lat = lat + side * 400.0 / mlat;
            let o = observer(obs_lat, lon, &dem);
            let ev = synth_event(
                "ravine",
                &track,
                o.x,
                500.0,
                118.0,
                343.0,
                1000.0,
                &Prop::from_medium(&med, &enu),
            );
            let distance_at = |b| {
                let x = observer(lat + side * b / mlat, lon, &dem).x;
                norm(sub(track.pos_at(1000.0), x))
            };
            // Continuing beyond the too-distant 350 m sample reaches valid terrain at
            // 700 m, outside the requested region. That rejected point cannot replace the
            // interior sample near the actual observer, 400 m across and 500 m below.
            assert!(distance_at(350.0) > 1.02 * ev.d_gate[1]);
            assert!((ev.d_gate[0]..=ev.d_gate[1]).contains(&distance_at(700.0)));
            assert!(!p.region.contains(lat + side * 700.0 / mlat, lon));
            if center_elev == 500.0 {
                // The shared center also needs all gates, even when its distance fits.
                assert!((ev.d_gate[0]..=ev.d_gate[1]).contains(&distance_at(0.0)));
                assert!(!p.region.contains(lat, lon));
            }
            let frame = Frame::new(&p.region);
            let cloud = hypotheses(
                &ev,
                std::slice::from_ref(&track),
                &p,
                &frame,
                &dem,
                &atmo,
                p.start_lo - 86_400.0,
                100_000,
            );
            assert!(
                cloud.count > 0,
                "side {side}: the observer lost every hypothesis"
            );
            let closest = cloud
                .stored
                .unwrap()
                .iter()
                .map(|h| {
                    let (la, lo) = frame.latlon(h.e as f64, h.n as f64);
                    assert!(p.region.contains(la, lo));
                    haversine_m(la, lo, obs_lat, lon)
                })
                .fold(f64::INFINITY, f64::min);
            assert!(closest < p.cross_step_m / 2.0, "side {side}: {closest} m");
        }
    }

    #[test]
    fn unmatched_events_do_not_consume_pair_driver_slots() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        case.p.max_events = 2;
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        // A stronger synthetic flyover from an aircraft absent from the archive. None of the
        // archived flights passes its speed gate, so it cannot help seed a pair join.
        let absent = straight_track(
            &enu,
            [0.0, -3500.0, 1000.0],
            [55.0, 0.0, 0.0],
            case.t_s + 400.0,
            case.t_s,
            case.t_s + 800.0,
            5.0,
        );
        let mut unmatched = synth_event(
            "unarchived",
            &absent,
            enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]),
            case.t_s,
            95.0,
            343.0,
            case.t_s + 400.0,
            &Prop::from_medium(&med, &enu),
        );
        unmatched.quality = 200.0;
        case.events.insert(0, unmatched);

        let res = run_case(&case, med);
        assert_eq!(res.funnel.events_used, 3);
        assert_eq!(res.funnel.hypotheses[0], ("unarchived".into(), Some(0)));
        assert!(!res.candidates.is_empty(), "funnel {:?}", res.funnel);
        assert_eq!(res.funnel.event_pairs, 1);
        let top = &res.candidates[0];
        let r = res.refine.as_ref().unwrap();
        let err = haversine_m(r.lat, r.lon, case.obs.0, case.obs.1);
        assert!(err < 60.0, "observer error {err:.1} m");
        assert!((top.t_start_utc - case.t_s).abs() < 1.0);
        for (event, flight) in [("e1", "A"), ("e2", "B")] {
            assert!(
                top.events
                    .iter()
                    .any(|m| m.event == event && m.flight == flight && m.role == "pair"),
                "matches {:?}",
                top.events
            );
        }
    }

    fn tight_region_case(
        half: (f64, f64),
        heading: f64,
        t_s: f64,
        clock_half: f64,
        clock_shift: f64,
    ) -> TwoCase {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let angle = heading.to_radians();
        let rotate = |v: V3| {
            [
                v[0] * angle.cos() - v[1] * angle.sin(),
                v[0] * angle.sin() + v[1] * angle.cos(),
                v[2],
            ]
        };
        let mut tracks = Vec::new();
        let mut events = Vec::new();
        for (key, pos, vel, dt, f0) in [
            ("A", [0.0, 175.0, 1000.0], [90.0, 0.0, 0.0], 120.0, 112.7),
            ("B", [175.0, 0.0, 1000.0], [0.0, 95.0, 0.0], 360.0, 149.3),
        ] {
            let mut tr = straight_track(
                &enu,
                rotate(pos),
                rotate(vel),
                t_s + dt,
                t_s - 200.0,
                t_s + 800.0,
                5.0,
            );
            tr.key = key.into();
            events.push(synth_event(
                key,
                &tr,
                x,
                t_s,
                f0,
                343.0,
                t_s + dt,
                &Prop::still(343.0),
            ));
            tracks.push(tr);
        }
        let (mlat, mlon) = fdop_types::geo::m_per_deg(lat);
        let mut p = SearchParams::new(
            t_s + clock_shift - clock_half,
            t_s + clock_shift + clock_half,
            600.0,
            BBox::new(
                lat - half.1 / mlat,
                lon - half.0 / mlon,
                lat + half.1 / mlat,
                lon + half.0 / mlon,
            ),
        );
        p.refine_half_m = 200.0;
        TwoCase {
            tracks,
            events,
            p,
            t_s,
            obs: (lat, lon),
        }
    }

    #[test]
    fn tight_regions_keep_flyovers_between_along_track_samples() {
        let epoch = 1_788_895_000.0;
        let scenarios = [
            ((100.0, 100.0), 0.0, epoch, 0.0, 0.0), // original 200 m control
            ((50.0, 50.0), 0.0, epoch, 0.0, 0.0),
            ((25.0, 25.0), 0.0, epoch, 0.0, 0.0),
            ((50.0, 50.0), 90.0, epoch, 0.0, 0.0),
            ((50.0, 50.0), 45.0, epoch, 0.0, 0.0),
            ((50.0, 50.0), -45.0, epoch, 0.0, 0.0),
            ((50.0, 50.0), 180.0, epoch, 0.0, 0.0),
            ((50.0, 50.0), 0.0, epoch, 10.0, 0.25),
            ((50.0, 50.0), 0.0, epoch, 10.0, 0.75),
            ((50.0, 50.0), 0.0, epoch, 10.0, 1.25),
            ((50.0, 50.0), 0.0, epoch, 10.0, 1.75),
            ((50.0, 50.0), 0.0, 0.0, 0.0, 0.0),
            ((50.0, 50.0), 0.0, 0.0, 10.0, 0.75),
            ((25.0, 1000.0), 0.0, epoch, 0.0, 0.0),
            ((1000.0, 25.0), 0.0, epoch, 0.0, 0.0),
        ];
        for (half, heading, start, clock_half, phase) in scenarios {
            let case = tight_region_case(half, heading, start, clock_half, phase);
            let result = run_case(&case, fdop_types::atmo::Medium::still(343.0));
            let top = result.candidates.first().unwrap_or_else(|| {
                panic!("half={half:?} heading={heading} epoch={start} clock_half={clock_half} phase={phase}: {:?}", result.funnel)
            });
            for key in ["A", "B"] {
                assert!(
                    top.events
                        .iter()
                        .any(|m| m.event == key && m.flight == key && m.core)
                );
            }
            assert!(haversine_m(case.obs.0, case.obs.1, top.lat, top.lon) < 75.0);
            assert!((top.t_start_utc - start).abs() < 0.2);
            assert!(result.funnel.truncated.is_empty());
        }
    }

    #[test]
    fn tight_region_hypotheses_keep_accounting_and_physical_gates() {
        let case = tight_region_case((50.0, 50.0), 0.0, 1_788_895_000.0, 0.0, 0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let generate = |ev: &SearchEvent, p: &SearchParams, ground: f64, cap: usize| {
            hypotheses(
                ev,
                &case.tracks,
                p,
                &Frame::new(&p.region),
                &FlatElevation(ground),
                &atmo,
                p.start_lo - 86_400.0,
                cap,
            )
        };
        let ev = &case.events[0];
        let complete = generate(ev, &case.p, 0.0, 10_000);
        assert!(complete.count > 0);
        assert_eq!(complete.stored.as_ref().unwrap().len(), complete.count);
        let cap = complete.count - 1;
        let limited = generate(ev, &case.p, 0.0, cap);
        let repeat = generate(ev, &case.p, 0.0, cap);
        assert_eq!(limited.count, complete.count);
        assert!(limited.stored.is_none());
        let signature = |hs: &[Hyp]| {
            hs.iter()
                .map(|h| {
                    (
                        h.trk,
                        h.t_e.to_bits(),
                        h.e.to_bits(),
                        h.n.to_bits(),
                        h.t_s.to_bits(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(signature(&limited.sample), signature(&repeat.sample));
        assert_eq!(generate(ev, &case.p, 1000.0, 10_000).count, 0);
        let mut too_slow = ev.clone();
        too_slow.v_gate = [30.0, 40.0];
        assert_eq!(generate(&too_slow, &case.p, 0.0, 10_000).count, 0);
        let mut too_close = ev.clone();
        too_close.d_gate = [20.0, 30.0];
        assert_eq!(generate(&too_close, &case.p, 0.0, 10_000).count, 0);
        let mut wrong_clock = case.p.clone();
        wrong_clock.start_lo += 30.0;
        wrong_clock.start_hi += 31.0;
        assert_eq!(generate(ev, &wrong_clock, 0.0, 10_000).count, 0);
    }

    #[test]
    fn tight_region_crossings_survive_an_ineligible_neighboring_speed() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let prop = Prop::still(343.0);
        for (start, direction) in [(0.0, 1.0), (1_788_895_000.0, -1.0)] {
            let mut case = tight_region_case((25.0, 25.0), 0.0, start, 0.0, 0.0);
            let local = Enu::new(case.obs.0, case.obs.1, 0.0);
            let x = observer(case.obs.0, case.obs.1, &dem).x;
            for (i, (when, tone)) in [(120.0, 112.7), (360.0, 149.3)].into_iter().enumerate() {
                let track = &mut case.tracks[i];
                // A resolved 1 m/s² acceleration through 80 m/s, joined continuously
                // to steady 60 and 100 m/s legs. The known observer lies on both CPA
                // planes at u=0; these are actual trajectory derivatives, not merely
                // changed velocity reports on a different positional path.
                for k in 0..track.t.len() {
                    let u = track.t[k] - start - when;
                    let (along, speed) = if u < -20.0 {
                        (60.0 * u - 200.0, 60.0)
                    } else if u > 20.0 {
                        (100.0 * u - 200.0, 100.0)
                    } else {
                        (80.0 * u + 0.5 * u * u, 80.0 + u)
                    };
                    let (mut position, mut velocity) = ([175.0; 3], [0.0; 3]);
                    position[i] = direction * along;
                    position[2] = 1000.0;
                    velocity[i] = direction * speed;
                    track.pos[k] = local.to_ecef(position);
                    track.vel[k] = local.vec_to_ecef(velocity);
                }
                let mut event = synth_event(
                    &track.key,
                    track,
                    x,
                    start,
                    tone,
                    343.0,
                    start + when,
                    &prop,
                );
                // The true motion sits near one edge of a broad admitted interval.
                // Neighbouring coarse samples need not satisfy the CPA's speed gate.
                event.v_gate = [79.9, 110.0];
                let cpa = track.cpa_nearest_time(x, start + when, 30.0).unwrap();
                assert!((cpa.t_e - start - when).abs() < 1e-3);
                assert!((cpa.speed - 80.0).abs() < 1e-3);
                assert!(gates_ok(&event, &cpa, &prop, 0.0));
                let scan_lo =
                    start + event.t_rec - event.t_tol - 1.1 * event.d_gate[1] / case.p.c - 5.0;
                let step = case.p.along_dt_max;
                let before = scan_lo + ((cpa.t_e - scan_lo) / step).floor() * step;
                assert!(norm(track.pv(before).1) < event.v_gate[0]);
                assert!(
                    (event.v_gate[0]..=event.v_gate[1])
                        .contains(&norm(track.pv(before + step).1))
                );
                for sample in [before, before + step] {
                    assert!(local.from_ecef(track.pos_at(sample))[i].abs() > 25.0);
                }
                case.events[i] = event;
            }
            let frame = Frame::new(&case.p.region);
            let counts: Vec<_> = case
                .events
                .iter()
                .map(|event| {
                    hypotheses(
                        event,
                        &case.tracks,
                        &case.p,
                        &frame,
                        &dem,
                        &atmo,
                        start - 86_400.0,
                        10_000,
                    )
                    .count
                })
                .collect();
            assert!(
                counts.iter().all(|&n| n > 0),
                "lost physical crossing: {counts:?}"
            );
            let result = run_case(&case, fdop_types::atmo::Medium::still(343.0));
            let top = result
                .candidates
                .first()
                .unwrap_or_else(|| panic!("{:?}", result.funnel));
            let error = haversine_m(case.obs.0, case.obs.1, top.lat, top.lon);
            assert!(error < 25.0, "observer error {error} m");
            assert!((top.t_start_utc - start).abs() < 0.2);
            for key in ["A", "B"] {
                assert!(top.events.iter().any(|event| event.event == key
                    && event.flight == key
                    && event.core
                    && event.chi < 0.5));
            }
            assert!(result.funnel.truncated.is_empty());
            let mut wrong_speed = case.events[0].clone();
            wrong_speed.v_gate = [101.0, 110.0];
            assert_eq!(
                hypotheses(
                    &wrong_speed,
                    &case.tracks,
                    &case.p,
                    &frame,
                    &dem,
                    &atmo,
                    start - 86_400.0,
                    10_000,
                )
                .count,
                0
            );
        }
    }

    #[test]
    fn region_cross_track_offsets_stay_inside_the_box_and_distance_gate() {
        let region = BBox::new(-0.001, -0.001, 0.001, 0.001);
        for (origin, direction) in [
            ((0.002, 0.0), (-0.00001, 0.0)),
            ((-0.002, 0.0), (0.00001, 0.0)),
            ((0.0, 0.002), (0.0, -0.00001)),
            ((0.0, -0.002), (0.0, 0.00001)),
            ((0.002, 0.002), (-0.00001, -0.00001)),
        ] {
            let b = region_cross_track_offset(800.0, 1500.0, &region, origin, direction, |b| {
                b.hypot(1000.0)
            })
            .unwrap();
            assert!((b - 200.0).abs() < 1e-10);
            assert!(region.contains(origin.0 + b * direction.0, origin.1 + b * direction.1));
            assert!((800.0..=1500.0).contains(&b.hypot(1000.0)));
        }
        // Only a small part of the clipped strip meets the distance gate. Exercise
        // both increasing slant range and falling range over rising terrain.
        for descending in [false, true] {
            let distance = |b: f64| {
                if descending {
                    1500.0 - b
                } else {
                    b.hypot(1000.0)
                }
            };
            let (d_lo, d_hi) = if descending {
                (1220.0, 1240.0)
            } else {
                (270.0f64.hypot(1000.0), 290.0f64.hypot(1000.0))
            };
            let b = region_cross_track_offset(
                d_lo,
                d_hi,
                &region,
                (0.002, 0.0),
                (-0.00001, 0.0),
                distance,
            )
            .unwrap();
            assert!(b > 200.0 && b < 300.0);
            assert!(region.contains(0.002 - b * 0.00001, 0.0));
            assert!((d_lo..=d_hi).contains(&distance(b)));
        }
    }

    #[test]
    fn skipped_region_times_follow_the_actual_plane_between_samples() {
        for epoch in [0.0, 1_788_895_000.0] {
            for direction in [-1.0, 1.0] {
                // Changing heading or height makes this projection nonlinear in time.
                // Its independently known centre crossing is 0.8 seconds after the start.
                let project = |t: f64| {
                    let dt = t - epoch;
                    Some((direction * 100.0 * (dt - 0.8) * (1.0 + 0.2 * dt), 5.0))
                };
                // Include a shortened final interval as well as an ordinary two-second step.
                for end in [1.0, 2.0] {
                    let clock = skipped_region_time(
                        (epoch, project(epoch).unwrap()),
                        (epoch + end, project(epoch + end).unwrap()),
                        project,
                    )
                    .unwrap();
                    assert!((clock - epoch - 0.8).abs() < 1e-5);
                }
            }
        }
        for right in [(15.0, 5.0), (0.0, 5.0), (-5.0, 5.0)] {
            assert!(
                skipped_region_time((0.0, (10.0, 5.0)), (2.0, right), |_| {
                    panic!("a region not skipped by both lines needs no extra sampling")
                })
                .is_none()
            );
        }
        assert!(skipped_region_time((0.0, (10.0, 5.0)), (2.0, (-10.0, 5.0)), |_| None).is_none());
        assert!(
            skipped_region_time((0.0, (10.0, 5.0)), (2.0, (-10.0, 5.0)), |t| {
                // A discontinuous projection never actually enters the requested strip.
                Some((if t < 1.0 { 10.0 } else { -10.0 }, 5.0))
            })
            .is_none()
        );
    }

    #[test]
    fn region_cross_track_offsets_keep_inclusive_endpoints() {
        let unit = 1.0 / 1024.0;
        let step = unit / 128.0;
        let region = BBox::new(0.0, 0.0, 2.0 * unit, 2.0 * unit);
        let distance = |b: f64| b.hypot(1024.0);
        for (origin, direction) in [
            ((-unit, unit), (step, 0.0)),
            ((3.0 * unit, unit), (-step, 0.0)),
            ((unit, -unit), (0.0, step)),
            ((unit, 3.0 * unit), (0.0, -step)),
        ] {
            // Only the endpoint is eligible; every interior probe misses the gate.
            // Dyadic coordinates make the clipping boundaries exactly representable.
            for (expected, d_lo, d_hi) in [
                (128.0, 1024.0, distance(128.0)),
                (384.0, distance(384.0), 2048.0),
            ] {
                let b = region_cross_track_offset(d_lo, d_hi, &region, origin, direction, distance)
                    .expect("the clipped endpoint satisfies both inclusive gates");
                assert_eq!(b, expected);
                assert!(region.contains(origin.0 + b * direction.0, origin.1 + b * direction.1));
                assert!((d_lo..=d_hi).contains(&distance(b)));
            }
        }
    }

    #[test]
    fn region_cross_track_offsets_do_not_invent_eligible_points() {
        let region = BBox::new(-0.001, -0.001, 0.001, 0.001);
        for direction in [(0.0, 0.00001), (0.00001, 0.0)] {
            assert!(
                region_cross_track_offset(800.0, 1500.0, &region, (0.002, 0.0), direction, |b| {
                    b.hypot(1000.0)
                })
                .is_none(),
                "a parallel or outward ray cannot enter the region"
            );
        }
        let probe = |d_lo, d_hi, distance: fn(f64) -> f64| {
            region_cross_track_offset(d_lo, d_hi, &region, (0.002, 0.0), (-0.00001, 0.0), distance)
        };
        assert!(probe(10.0, 50.0, |b| b).is_none(), "region is beyond reach");
        assert!(probe(800.0, 1500.0, |b| b.hypot(2000.0)).is_none());
        assert!(probe(1200.0, 1500.0, |b| if b < 260.0 { 1000.0 } else { 2000.0 }).is_none());
        assert!(probe(800.0, 1500.0, |_| f64::NAN).is_none());
    }

    #[test]
    fn cross_track_gap_samples_obey_terrain_distance_gates() {
        for slope in [-0.2, 0.0, 0.2] {
            // The ground rises or falls across the gap; use its height at every probe.
            let distance = |b: f64| b.hypot(100.0 + slope * b);
            let b = interior_cross_track_offset(215.0, 336.0, distance).unwrap();
            assert!(b > 0.0 && b < 350.0);
            assert!((215.0..=336.0).contains(&distance(b)));
        }
        assert!(
            interior_cross_track_offset(215.0, 336.0, |b| b.hypot(400.0)).is_none(),
            "aircraft above the distance gate cannot produce a hypothesis"
        );
        assert!(
            interior_cross_track_offset(215.0, 336.0, |b| if b < 150.0 { 100.0 } else { 500.0 })
                .is_none(),
            "a terrain discontinuity must not manufacture an in-gate point"
        );
        assert!(interior_cross_track_offset(215.0, 336.0, |_| f64::NAN).is_none());
    }

    #[test]
    fn close_flyovers_between_cross_track_grid_lines_locate_the_observer() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let (lat0, lon0) = (40.8765, -73.5250);
        let enu = Enu::new(lat0, lon0, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let t_s = 1_788_895_000.0;
        let prop = Prop::from_medium(&med, &enu);
        // Both passes lie within the detector's >=250 m distance envelope. Their generous
        // distance gates fit between the b=0 and b=350 m cross-track samples: neither grid
        // line intersects the allowed annulus, on either side of the aircraft.
        let mut a = straight_track(
            &enu,
            [0.0, 250.0, 100.0],
            [55.0, 0.0, 0.0],
            t_s + 400.0,
            t_s + 200.0,
            t_s + 600.0,
            2.0,
        );
        a.key = "A".into();
        let mut b = straight_track(
            &enu,
            [250.0, 0.0, 100.0],
            [0.0, 70.0, 0.0],
            t_s + 900.0,
            t_s + 700.0,
            t_s + 1100.0,
            2.0,
        );
        b.key = "B".into();
        let e1 = synth_event("e1", &a, x, t_s, 112.7, 343.0, t_s + 400.0, &prop);
        let e2 = synth_event("e2", &b, x, t_s, 129.5, 343.0, t_s + 900.0, &prop);
        let region = BBox::new(lat0 - 0.01, lon0 - 0.015, lat0 + 0.01, lon0 + 0.015);
        let mut p = SearchParams::new(t_s - 3600.0, t_s + 3600.0, 1300.0, region);
        p.refine_half_m = 200.0;
        let case = TwoCase {
            tracks: vec![a, b],
            events: vec![e1, e2],
            p,
            t_s,
            obs: (lat0, lon0),
        };

        let res = run_case(&case, med);
        assert!(
            res.funnel
                .hypotheses
                .iter()
                .all(|(_, n)| n.is_some_and(|n| n > 0)),
            "real close flyovers must have hypotheses: {:?}",
            res.funnel
        );
        assert!(!res.candidates.is_empty(), "funnel {:?}", res.funnel);
        let top = &res.candidates[0];
        let r = res.refine.as_ref().unwrap();
        let err = haversine_m(r.lat, r.lon, lat0, lon0);
        assert_eq!((top.lat, top.lon), (r.lat, r.lon));
        assert_eq!(top.t_start_utc, r.t_start_utc);
        assert_eq!(res.margin["top_score"].as_f64(), Some(top.score));
        assert!(err < 60.0, "observer error {err:.1} m");
        assert!((top.t_start_utc - t_s).abs() < 1.0);
        for (event, flight) in [("e1", "A"), ("e2", "B")] {
            assert!(
                top.events
                    .iter()
                    .any(|m| m.event == event && m.flight == flight && m.role == "pair"),
                "matches {:?}",
                top.events
            );
        }
        // An interior point still needs the original terrain clearance. Raising the ground
        // under these same tracks must not let the fallback invent a low-AGL hypothesis.
        let raised_ground = FlatElevation(90.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let cloud = hypotheses(
            &case.events[0],
            &case.tracks,
            &case.p,
            &Frame::new(&case.p.region),
            &raised_ground,
            &atmo,
            case.p.start_lo - 86_400.0,
            10_000,
        );
        assert_eq!(cloud.count, 0, "minimum AGL still applies to gap samples");
    }

    fn physical_overlap_event(
        id: &str,
        f0: f64,
        v: f64,
        d: f64,
        t0r: f64,
        times: Vec<f64>,
    ) -> SearchEvent {
        let frequencies: Vec<_> = times
            .iter()
            .map(|&t| cv_curve(t, f0, v, d, t0r - d / 343.0, 343.0))
            .collect();
        let mut event = plain_event(f0, false);
        event.id = id.into();
        event.t_rec = t0r;
        event.v_gate = [0.9 * v, 1.1 * v];
        event.d_gate = [0.8 * d, 1.25 * d];
        event.sigma_hz = 0.002 * f0;
        (event.tr_t, event.tr_f) = subsample(&times, &frequencies, MAX_TRACE_SAMPLES);
        event
    }

    #[test]
    fn unobserved_harmonic_brackets_do_not_erase_distinct_flyovers() {
        let a_times = std::iter::once(34.0)
            .chain((0..=240).map(|i| 288.0 + 0.1 * f64::from(i)))
            .chain(std::iter::once(566.0))
            .collect();
        let a = physical_overlap_event("a", 200.0, 150.0, 10_000.0, 300.0, a_times);
        let b_times: Vec<_> = (0..=2400).map(|i| 180.0 + 0.1 * f64::from(i)).collect();
        let b = physical_overlap_event("b", 400.0, 100.0, 3000.0, 300.0, b_times.clone());
        let harmonic =
            physical_overlap_event("harmonic", 400.0, 150.0, 10_000.0, 300.0, b_times);
        for epoch in [0.0, 1200.0, 1_700_000_000.0] {
            let shifted = |event: &SearchEvent| {
                let mut event = event.clone();
                event.t_rec += epoch;
                for t in &mut event.tr_t {
                    *t += epoch;
                }
                event
            };
            let (a, b, harmonic) = (shifted(&a), shifted(&b), shifted(&harmonic));
            for (left, right) in [(&a, &b), (&b, &a)] {
                assert!(harmonic_trace_shape_impl(left, right, 5.0, false));
                assert!(!harmonic_trace_shape(left, right, 5.0));
            }
            assert_eq!(independent_events(vec![a.clone(), b.clone()], 5.0).len(), 2);
            assert_eq!(
                independent_events_with_families(
                    vec![a.clone(), b],
                    HashMap::from([("a", vec![(0, None)]), ("b", vec![(1, Some(0))])]),
                    5.0,
                )
                .len(),
                2
            );
            assert!(harmonic_trace_shape(&a, &harmonic, 5.0));
            assert_eq!(independent_events(vec![a, harmonic], 5.0).len(), 1);
        }
    }

    #[test]
    fn harmonic_overlap_retains_exact_gap_endpoints_and_requires_both_sides() {
        let times: Vec<_> = (0..=10).map(|i| 280.0 + 4.0 * f64::from(i)).collect();
        let a = physical_overlap_event("a", 200.0, 150.0, 10_000.0, 300.0, times.clone());
        let b = physical_overlap_event("b", 400.0, 100.0, 3000.0, 300.0, times.clone());
        assert!(
            a.tr_t
                .windows(2)
                .all(|t| t[1] - t[0] > harmonic_interpolation_gap(&a.tr_t))
        );
        assert!(
            !harmonic_trace_shape(&a, &b, 5.0),
            "exact shared samples remain evidence"
        );
        let between = physical_overlap_event(
            "between",
            400.0,
            100.0,
            3000.0,
            300.0,
            times.iter().map(|&t| t + 0.1).collect(),
        );
        assert!(
            harmonic_trace_shape(&a, &between, 5.0),
            "no observed overlap"
        );
        let mut few = b.clone();
        few.tr_t.truncate(7);
        few.tr_f.truncate(7);
        assert!(
            harmonic_trace_shape(&a, &few, 5.0),
            "fewer than eight shared samples"
        );
        let approach_times: Vec<_> = (0..=12).map(|i| 272.0 + 2.0 * f64::from(i)).collect();
        let approach = physical_overlap_event(
            "approach", 200.0, 150.0, 10_000.0, 300.0, approach_times.clone(),
        );
        let other =
            physical_overlap_event("other", 400.0, 100.0, 3000.0, 300.0, approach_times);
        assert!(
            harmonic_trace_shape(&approach, &other, 5.0),
            "one side cannot distinguish flights"
        );
    }

    #[test]
    fn harmonic_overlap_keeps_continuity_created_by_nearest_sample_thinning() {
        for duration in [600.0, 1200.0] {
            let t0r = duration / 2.0;
            let a = 600.0 * 179.0 / 359.0 - 0.77;
            let mut times: Vec<_> = (0..=(duration * 10.0) as usize)
                .map(|i| i as f64 * 0.1)
                .filter(|&t| duration != 600.0 || t < a || t > a + 3.2)
                .collect();
            if duration == 600.0 {
                times.extend([a, a + 1.6, a + 3.2]);
                times.sort_by(f64::total_cmp);
            }
            assert!(
                times
                    .windows(2)
                    .all(|t| t[1] - t[0] <= crate::measure::MAX_RIDGE_GAP_S)
            );
            let low = physical_overlap_event("a", 200.0, 150.0, 10_000.0, t0r, times);
            assert!(
                low.tr_t
                    .windows(2)
                    .any(|t| t[1] - t[0] > crate::measure::MAX_RIDGE_GAP_S)
            );
            let other_times: Vec<_> = (0..(duration * 10.0) as usize)
                .map(|i| 0.05 + i as f64 * 0.1)
                .collect();
            let harmonic = physical_overlap_event(
                "harmonic", 400.0, 150.0, 10_000.0, t0r, other_times.clone(),
            );
            let distinct =
                physical_overlap_event("b", 400.0, 100.0, 3000.0, t0r, other_times);
            for epoch in [0.0, 1_700_000_000.0] {
                let shifted = |event: &SearchEvent| {
                    let mut event = event.clone();
                    event.t_rec += epoch;
                    for t in &mut event.tr_t {
                        *t += epoch;
                    }
                    event
                };
                let (low, harmonic, distinct) =
                    (shifted(&low), shifted(&harmonic), shifted(&distinct));
                let limit = harmonic_interpolation_gap(&low.tr_t);
                assert!(low.tr_t.windows(2).all(|t| t[1] - t[0] <= limit));
                assert!(harmonic_trace_shape(&low, &harmonic, 5.0));
                assert!(!harmonic_trace_shape(&low, &distinct, 5.0));
                assert_eq!(
                    harmonic_trace_shape(&low, &distinct, 5.0),
                    harmonic_trace_shape_impl(&low, &distinct, 5.0, false)
                );
            }
        }
    }

    fn harmonic_trace_pair() -> (SearchEvent, SearchEvent) {
        let c = 343.0;
        let mut fundamental = plain_event(100.0, false);
        fundamental.id = "fundamental".into();
        fundamental.t_rec = 100.0;
        fundamental.tr_t = (0..240).map(|i| 40.0 + 0.5 * i as f64).collect();
        fundamental.tr_f = fundamental
            .tr_t
            .iter()
            .map(|&t| {
                cv_curve(t, 100.0, 100.0, 3000.0, 100.0 - 3000.0 / c, c) + 0.06 * (t * 1.7).sin()
            })
            .collect();
        // Same physical pass, but a different analysis window/cadence, independent noise,
        // and fitted f0/CPA offsets. The observed frequency ratio is still five.
        let mut fifth = plain_event(505.0, false);
        fifth.id = "fifth".into();
        fifth.t_rec = 101.0;
        fifth.tr_t = (0..120).map(|i| 60.15 + 0.65 * i as f64).collect();
        fifth.tr_f = fifth
            .tr_t
            .iter()
            .map(|&t| {
                cv_curve(t, 500.0, 100.0, 3000.0, 100.0 - 3000.0 / c, c) + 0.15 * (t * 2.3).sin()
            })
            .collect();
        (fundamental, fifth)
    }

    #[test]
    fn harmonic_noise_sampling_and_fit_offsets_do_not_split_one_pass() {
        let (fundamental, mut fifth) = harmonic_trace_pair();
        for (a, b) in [(&fundamental, &fifth), (&fifth, &fundamental)] {
            assert!(harmonic_events(a, b, 5.0));
        }
        // A real shift in the observed curve must not be fitted away by aligning the CPAs.
        let mut shifted = fifth.clone();
        shifted.t_rec += 6.0;
        for t in &mut shifted.tr_t {
            *t += 6.0;
        }
        assert!(!harmonic_events(&fundamental, &shifted, 5.0));
        // Missing two-sided support cannot establish an independent aircraft.
        let n = fifth.tr_t.partition_point(|&t| t < fundamental.t_rec);
        fifth.tr_t.truncate(n);
        fifth.tr_f.truncate(n);
        assert!(harmonic_events(&fundamental, &fifth, 5.0));
    }

    #[test]
    fn known_family_observations_override_fitted_harmonic_screens() {
        let (fundamental, fifth) = harmonic_trace_pair();
        // Deliberately perturb fitted metadata while preserving measured harmonic ridges.
        // This tests selection invariance, not an assertion that the fitter makes these errors.
        for (t_rec, f0) in [(112.0, 505.0), (101.0, 540.0), (112.0, 540.0)] {
            let mut offset = fifth.clone();
            offset.t_rec = t_rec;
            offset.f0 = f0;
            for (a, b) in [(&fundamental, &offset), (&offset, &fundamental)] {
                assert!(!harmonic_events(a, b, 5.0));
                assert!(harmonic_trace_shape(a, b, 5.0));
            }
            assert_eq!(
                independent_events(vec![fundamental.clone(), offset.clone()], 5.0).len(),
                2,
                "unrelated events retain the fitted-parameter screen",
            );
            assert_eq!(
                independent_events_by(vec![fundamental.clone(), offset.clone()], |a, b| {
                    harmonic_trace_shape(a, b, 5.0)
                })
                .len(),
                1,
                "known-family ridges cannot supply duplicate aircraft evidence",
            );
            // An overlapping approach alone cannot distinguish two aircraft, even when
            // fitted metadata fails the generic screen. A family hint is not new evidence.
            let n = offset.tr_t.partition_point(|&t| t < fundamental.t_rec);
            offset.tr_t.truncate(n);
            offset.tr_f.truncate(n);
            assert_eq!(
                independent_events_by(vec![fundamental.clone(), offset], |a, b| {
                    harmonic_trace_shape(a, b, 5.0)
                })
                .len(),
                1,
            );
        }
        // The family hint must still permit genuinely different observed motion. Shifting
        // the entire received ridge changes its shape at shared times, beyond fit metadata.
        let mut shifted = fifth;
        shifted.t_rec = 112.0;
        for t in &mut shifted.tr_t {
            *t += 6.0;
        }
        for (a, b) in [(&fundamental, &shifted), (&shifted, &fundamental)] {
            assert!(!harmonic_trace_shape(a, b, 5.0));
        }
        assert_eq!(
            independent_events_by(vec![fundamental, shifted], |a, b| {
                harmonic_trace_shape(a, b, 5.0)
            })
            .len(),
            2,
            "observed disagreement still recovers a distinct sibling",
        );
    }

    #[test]
    fn family_selection_retains_links_from_duplicate_primary_seeds() {
        let (fundamental, mut fifth) = harmonic_trace_pair();
        fifth.t_rec = 112.0;
        fifth.quality = 120.0;
        let mut alternate = fundamental.clone();
        alternate.id = "alternate".into();
        alternate.quality = 110.0;
        let families = HashMap::from([
            ("fundamental", vec![(0, None)]),
            ("fifth", vec![(1, Some(0))]),
            ("alternate", vec![(2, None)]),
        ]);
        let events = vec![fundamental.clone(), fifth.clone(), alternate.clone()];
        let generic = independent_events(events.clone(), 5.0);
        assert_eq!(generic.len(), 2);
        assert_eq!(generic[1].id, "alternate", "keep the better primary fit");
        let selected = independent_events_with_families(events, families.clone(), 5.0);
        assert_eq!(selected.len(), 1, "a discarded parent must retain its link");
        assert_eq!(selected[0].id, "fifth", "keep the best observed fit");

        // An equal numeric detection ID without an explicit sibling relation adds no hint.
        let mut unrelated = families.clone();
        unrelated.insert("fifth", vec![(0, None)]);
        assert_eq!(
            independent_events_with_families(
                vec![fundamental.clone(), fifth.clone(), alternate.clone()],
                unrelated,
                5.0,
            )
            .len(),
            2,
        );

        // Inheriting the parent's hint must not merge different observed Doppler motion.
        for t in &mut fifth.tr_t {
            *t += 6.0;
        }
        let distinct =
            independent_events_with_families(vec![fundamental, fifth, alternate], families, 5.0);
        assert_eq!(distinct.len(), 2);
        assert_eq!(distinct[1].id, "alternate");
    }

    #[test]
    fn family_selection_rechecks_higher_quality_siblings_after_a_parent_merge() {
        let (fundamental, mut fifth) = harmonic_trace_pair();
        fifth.t_rec = 112.0;
        fifth.quality = 130.0;
        let mut seventh = fifth.clone();
        seventh.id = "seventh".into();
        seventh.f0 *= 1.4;
        seventh.sigma_hz *= 1.4;
        for f in &mut seventh.tr_f {
            *f *= 1.4;
        }
        seventh.t_rec = 124.0;
        seventh.quality = 120.0;
        let mut alternate = fundamental.clone();
        alternate.id = "alternate".into();
        alternate.quality = 110.0;
        let families = HashMap::from([
            ("fundamental", vec![(0, None)]),
            ("fifth", vec![(1, Some(0))]),
            ("alternate", vec![(2, None)]),
            ("seventh", vec![(3, Some(2))]),
        ]);
        let events = vec![
            fundamental.clone(),
            fifth.clone(),
            alternate.clone(),
            seventh.clone(),
        ];
        assert_eq!(independent_events(events.clone(), 5.0).len(), 3);
        let selected = independent_events_with_families(events, families.clone(), 5.0);
        assert_eq!(selected.len(), 1, "both siblings share observed motion");
        assert_eq!(selected[0].id, "fifth", "keep the best observed fit");

        // A propagated parent hint is still insufficient to merge disagreeing ridges.
        for t in &mut seventh.tr_t {
            *t += 6.0;
        }
        let distinct = independent_events_with_families(
            vec![fundamental, fifth, alternate, seventh],
            families,
            5.0,
        );
        assert_eq!(distinct.len(), 2);
        assert_eq!(distinct[1].id, "seventh");
    }

    #[test]
    fn simultaneous_independent_flyovers_locate_the_observer() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
        let prop = Prop::from_medium(&med, &enu);
        // Move B's pass so its *received* CPA coincides with A's, with a 2:1 tone ratio.
        // Different Doppler shapes still supply two independent flight constraints.
        let t_b = case.t_s + 1900.0 + case.events[0].t_rec - case.events[1].t_rec;
        let mut b = straight_track(
            &enu,
            [2500.0, 0.0, 900.0],
            [0.0, 104.0, 0.0],
            t_b,
            t_b - 600.0,
            t_b + 600.0,
            5.0,
        );
        b.key = "B".into();
        case.events[1] = synth_event(
            "e2",
            &b,
            x,
            case.t_s,
            2.0 * case.events[0].f0,
            343.0,
            t_b,
            &prop,
        );
        case.tracks[1] = b;
        assert!((case.events[0].t_rec - case.events[1].t_rec).abs() < 0.01);

        let res = run_case(&case, med);
        assert_eq!(res.funnel.events_used, 2, "{:?}", res.warnings);
        assert!(!res.candidates.is_empty(), "funnel {:?}", res.funnel);
        let top = &res.candidates[0];
        let r = res.refine.as_ref().unwrap();
        let err = haversine_m(r.lat, r.lon, case.obs.0, case.obs.1);
        assert!(err < 60.0, "observer error {err:.1} m");
        assert!((top.t_start_utc - case.t_s).abs() < 1.0);
        for (event, flight) in [("e1", "A"), ("e2", "B")] {
            assert!(
                top.events
                    .iter()
                    .any(|m| m.event == event && m.flight == flight && m.role == "pair"),
                "matches {:?}",
                top.events
            );
        }
    }

    #[test]
    fn harmonic_higher_orders_never_count_as_independent_flyovers() {
        let med = fdop_types::atmo::Medium::still(343.0);
        for order in [5.0, 7.0, 8.0] {
            for harmonic_stronger in [false, true] {
                let mut case = two_flyover_case(med);
                let mut harmonic = case.events[0].clone();
                harmonic.id = format!("harmonic_{order}");
                harmonic.f0 *= order;
                harmonic.f0_tol *= order;
                harmonic.sigma_hz *= order;
                for f in harmonic.tr_f.iter_mut().chain(harmonic.q_f.iter_mut()) {
                    *f *= order;
                }
                harmonic.quality = if harmonic_stronger { 200.0 } else { 50.0 };
                case.events = vec![case.events[0].clone(), harmonic];

                let res = run_case(&case, med);
                assert_eq!(
                    res.funnel.events_used, 1,
                    "order {order}, harmonic stronger: {harmonic_stronger}"
                );
                assert!(res.candidates.is_empty());
            }
        }
    }

    #[test]
    fn subgrid_polish_respects_the_window_and_unscorable_points() {
        let loss = |e: f64, n: f64| (e - 80.0).powi(2) + (n + 3.0).powi(2);
        for limit in [10.0, 20.0] {
            let polished = polish_grid_minimum((0.0, 0.0, loss(0.0, 0.0)), 20.0, 10.0, |e, n| {
                (e <= limit).then(|| loss(e, n))
            });
            assert_eq!(polished.0, limit);
            assert!((polished.1 + 3.0).abs() < 0.25);
            assert_eq!(polished.2, loss(polished.0, polished.1));
        }
    }

    #[test]
    fn parallel_flights_keep_the_position_clock_ambiguity_visible() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let mut missed_boundary_on_grid = false;
        // Along-track position can trade exactly against a shared recording clock when
        // the two aircraft have the same velocity. Finer numerical optimization must not
        // turn this unidentifiable geometry into a closed spatial confidence contour.
        for angle in [0.0_f64, 7.0, 17.0] {
            let mut case = two_flyover_case(med);
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            let (sin, cos) = angle.to_radians().sin_cos();
            let rotate = |[e, n, z]: V3| [e * cos - n * sin, e * sin + n * cos, z];
            for (i, (p0, dt, f0)) in [
                ([0.0, 5000.0, 1500.0], 1000.0, 112.7),
                ([0.0, -3500.0, 1200.0], 1900.0, 129.5),
            ]
            .into_iter()
            .enumerate()
            {
                let tr = straight_track(
                    &enu,
                    rotate(p0),
                    rotate([137.0, 0.0, 0.0]),
                    case.t_s + dt,
                    case.t_s + dt - 600.0,
                    case.t_s + dt + 600.0,
                    5.0,
                );
                let x = enu.to_ecef([0.0, 0.0, MIC_HEIGHT_M]);
                let mut ev = synth_event(
                    &format!("parallel_{i}"),
                    &tr,
                    x,
                    case.t_s,
                    f0,
                    343.0,
                    case.t_s + dt,
                    &Prop::still(343.0),
                );
                // Deliberately thin, high-information contours stress grid aliasing;
                // these noiseless traces do not assert a realistic measurement floor.
                ev.sigma_hz = 0.03;
                ev.n_eff = ev.tr_t.len() as f64;
                for (&t, f) in ev.tr_t.iter().zip(&mut ev.tr_f) {
                    *f = f0
                        * tr.solve_emission_p(t + case.t_s, x, &Prop::still(343.0), None)
                            .unwrap()
                            .2;
                }
                (ev.q_t, ev.q_f) = subsample(&ev.tr_t, &ev.tr_f, 40);
                case.events[i] = ev;
                case.tracks[i] = tr;
            }
            let assign = [(0, 0, case.t_s + 1000.0), (1, 1, case.t_s + 1900.0)];
            // Shift along the unresolved direction: an interior node lies in the thin
            // contour, while its rotated boundary intersections fall between nodes.
            let (lat, lon, _) = enu.to_geodetic([13.0 * cos, 13.0 * sin, 0.0]);
            let mut weights = None;
            for half in [200.0, 400.0] {
                case.p.refine_half_m = half;
                case.p.refine_step_m = half / 4.0;
                let r = refine_on(
                    lat,
                    lon,
                    &assign,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &dem,
                    &atmo,
                    &mut weights,
                )
                .unwrap();
                let last = r.dchi2.len() - 1;
                let sampled_edge = r.dchi2.iter().enumerate().any(|(iy, row)| {
                    row.iter().enumerate().any(|(ix, &dc)| {
                        (iy == 0 || ix == 0 || iy == last || ix == last) && dc <= 5.99
                    })
                });
                missed_boundary_on_grid |= !sampled_edge && r.region_cells > 0;
                assert!(
                    r.radius_lower_bound,
                    "{angle} degree parallel tracks falsely bounded: {r:?}"
                );
                assert!(
                    r.radius_m >= half,
                    "extent must include the unresolved direction"
                );
            }
        }
        assert!(
            missed_boundary_on_grid,
            "fixture must expose a thin contour crossing between edge nodes"
        );
    }

    fn analytic_two_flyover_case() -> (TwoCase, [(usize, u32, f64); 2]) {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        case.t_s += 0.137;
        let assign = [
            (0, 0, case.t_s - 0.137 + 1000.0),
            (1, 1, case.t_s - 0.137 + 1900.0),
        ];
        // Independent forward model: analytic constant-velocity CPA and closed-form
        // retarded Doppler, not the interpolated track/Newton solver being calibrated.
        for (k, (p0, velocity, f0)) in [
            ([0.0, 5000.0, 1500.0], [137.0, 0.0, 0.0], 112.7),
            ([2500.0, 0.0, 900.0], [0.0, 104.0, 0.0], 129.5),
        ]
        .into_iter()
        .enumerate()
        {
            let relative = sub(p0, [0.0, 0.0, MIC_HEIGHT_M]);
            let dt = -dot(relative, velocity) / dot(velocity, velocity);
            let at_cpa = fdop_types::geo::add(relative, fdop_types::geo::scale(velocity, dt));
            let (d, v, te) = (norm(at_cpa), norm(velocity), assign[k].2 + dt);
            let ev = &mut case.events[k];
            ev.t_rec = te + d / 343.0 - case.t_s;
            ev.tr_t = (0..=120).map(|i| ev.t_rec - 60.0 + i as f64).collect();
            ev.tr_f = ev
                .tr_t
                .iter()
                .map(|&t| cv_curve(t, f0, v, d, te - case.t_s, 343.0))
                .collect();
            (ev.q_t, ev.q_f) = subsample(&ev.tr_t, &ev.tr_f, 40);
        }
        (case, assign)
    }

    #[test]
    fn free_clock_requires_a_measured_trace_and_preserves_real_offsets() {
        let (case, assignments) = analytic_two_flyover_case();
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
        let check = |event: &SearchEvent, shift: f64| {
            let cand = Candidate {
                t_start_utc: case.t_s + shift,
                trk: vec![(0, 0)],
                events: vec![EventMatch {
                    t_cpa_emitted_utc: Some(assignments[0].2),
                    ..Default::default()
                }],
                ..Default::default()
            };
            free_clocks(
                &cand, &o, std::slice::from_ref(event), &case.tracks, &case.p, &atmo,
            )[0]
        };
        let observed = &case.events[0];
        for shift in [0.0, 2.0, -9.5] {
            assert_eq!(check(observed, shift), Some(-shift));
        }
        let mut sparse = observed.clone();
        // Keep 60 genuine observations. The remaining 61 are after the archive
        // at every trial clock, leaving finite residuals but insufficient coverage.
        for t in &mut sparse.tr_t[60..] {
            *t += 1200.0;
        }
        assert!(check(&sparse, 0.0).is_none());
        for t in &mut sparse.tr_t[..60] {
            *t += 1200.0;
        }
        assert!(check(&sparse, 0.0).is_none());
        let mut invalid = observed.clone();
        invalid.f0 = f64::NAN;
        assert!(check(&invalid, 0.0).is_none());
        invalid.tr_t.clear();
        invalid.tr_f.clear();
        assert!(check(&invalid, 0.0).is_none());
    }

    #[test]
    fn free_clock_support_filter_preserves_physical_fits_and_offsets() {
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let mut exhaustive_calls = 0;
        let mut retained_calls = 0;
        for epoch in [0.137, 1_788_895_000.137] {
            let mut case = compact_fine_grid_case(epoch, false);
            case.p.max_gap_s = 8.0;
            let o = observer(case.obs.0, case.obs.1, &FlatElevation(0.0));
            for (k, observed) in case.events.iter().enumerate() {
                let te = epoch + [120.0, 360.0][k];
                for mode in ["complete", "partial", "gap", "absent"] {
                    let mut track = case.tracks[k].clone();
                    if mode == "partial" || mode == "gap" {
                        let keep: Vec<_> = (0..track.t.len())
                            .filter(|&i| {
                                let offset = (track.t[i] - te).abs();
                                if mode == "partial" {
                                    offset <= 10.0
                                } else {
                                    offset > 5.0
                                }
                            })
                            .collect();
                        track.t = keep.iter().map(|&i| track.t[i]).collect();
                        track.pos = keep.iter().map(|&i| track.pos[i]).collect();
                        track.vel = keep.iter().map(|&i| track.vel[i]).collect();
                    }
                    for misfit in [false, true] {
                        let mut event = observed.clone();
                        event.misfit = misfit;
                        if misfit {
                            // The exact scorer also profiles a real engine-tone change.
                            let middle = event.tr_f.len() / 2;
                            for f in &mut event.tr_f[middle..] {
                                *f *= 1.04;
                            }
                        }
                        if mode == "absent" {
                            for t in &mut event.tr_t {
                                *t += 2000.0;
                            }
                        }
                        for shift in [0.0, 2.125, -9.375] {
                            let start = epoch + shift;
                            let cpa = track.cpa_nearest_time(o.x, te, 30.0).unwrap();
                            let prop = prop_for(&atmo, &o, &track, cpa.t_e);
                            let grid = RatioGrid::build(
                                &track,
                                o.x,
                                &prop,
                                start - 30.0 + event.tr_t[0] - 1.0,
                                start + 30.0 + event.tr_t.last().unwrap() + 1.0,
                                0.2,
                                case.p.max_gap_s,
                            );
                            let possible = trace_coverage_possible(&grid, &event.tr_t);
                            let scan = |prune: bool| {
                                let mut scratch = TraceScratch::default();
                                let mut eligible = Vec::new();
                                let mut calls = 0;
                                let mut best = None;
                                let mut best_chi = f64::INFINITY;
                                // Replay the original independent-clock scan, including
                                // its clock expression and strict first-wins comparison.
                                for quarter_seconds in -120..=120 {
                                    let clock = start + f64::from(quarter_seconds) * 0.25;
                                    if prune && !possible(clock) {
                                        continue;
                                    }
                                    calls += 1;
                                    let fit = trace_chi(
                                        &event.tr_t,
                                        &event.tr_f,
                                        &|t| grid.at(t),
                                        clock,
                                        &event,
                                        prop.source_tone_scale(cpa.vel),
                                        event.sigma_hz,
                                        case.p.cap_sigma,
                                        true,
                                        &mut scratch,
                                    );
                                    if fit.cov >= MIN_TRACE_COVERAGE
                                        && fit.f0.is_finite()
                                        && fit.rms.is_finite()
                                        && fit.chi.is_finite()
                                    {
                                        eligible.push((
                                            clock.to_bits(),
                                            fit.chi.to_bits(),
                                            fit.f0.to_bits(),
                                            fit.rms.to_bits(),
                                            fit.cov.to_bits(),
                                            fit.brk.map(|(t, f)| (t.to_bits(), f.to_bits())),
                                        ));
                                        if fit.chi < best_chi {
                                            best_chi = fit.chi;
                                            best = Some((clock - start).to_bits());
                                        }
                                    }
                                }
                                (eligible, best, calls)
                            };
                            let original = scan(false);
                            let filtered = scan(true);
                            assert_eq!(
                                filtered.0, original.0,
                                "{mode}, {epoch}, {misfit}, {shift}"
                            );
                            assert_eq!(filtered.1, original.1);
                            assert_eq!(
                                free_clock(&o, start, &event, &track, te, &case.p, &atmo)
                                    .map(f64::to_bits),
                                original.1
                            );
                            if mode == "complete" {
                                assert_eq!(filtered.2, original.2);
                            } else if mode == "partial" {
                                assert!(!original.0.is_empty());
                                assert!(filtered.2 * 2 < original.2);
                                exhaustive_calls += original.2;
                                retained_calls += filtered.2;
                            } else if mode == "absent" {
                                assert!(original.1.is_none());
                                assert_eq!(filtered.2, 0);
                            }
                        }
                    }
                }
            }
        }
        eprintln!(
            "partial-track independent clocks: {retained_calls}/{exhaustive_calls} full trace evaluations retained; eligible fits and offsets identical"
        );
    }

    #[test]
    fn close_pass_refinement_is_stable_across_prediction_grid_phases() {
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let mut maximum_error = 0.0_f64;
        for phase in [0.07, 0.29, 0.61] {
            let (mut case, assign) = analytic_two_flyover_case();
            let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
            for (k, (position, velocity, f0)) in [
                ([0.0, 160.0, 120.0 + MIC_HEIGHT_M], [175.0, 0.0, 0.0], 500.0),
                ([180.0, 0.0, 140.0 + MIC_HEIGHT_M], [0.0, 130.0, 0.0], 450.0),
            ]
            .into_iter()
            .enumerate()
            {
                let relative = sub(position, [0.0, 0.0, MIC_HEIGHT_M]);
                let (d, v, te) = (norm(relative), norm(velocity), assign[k].2);
                case.tracks[k] =
                    straight_track(&enu, position, velocity, te, te - 120.0, te + 120.0, 5.0);
                let event = &mut case.events[k];
                event.t_rec = te + d / 343.0 - case.t_s;
                event.v_gate = [0.9 * v, 1.1 * v];
                event.d_gate = [0.8 * d, 1.25 * d];
                event.f0 = f0;
                event.f0_tol = 0.04 * f0;
                event.sigma_hz = 0.002 * f0;
                event.n_eff = 7.0;
                event.tr_t = (0..=180)
                    .map(|i| event.t_rec - 18.0 + (i as f64 + phase) * 0.2)
                    .collect();
                // Known reception-time curve, independent of the interpolated ADS-B path.
                event.tr_f = event
                    .tr_t
                    .iter()
                    .map(|&t| cv_curve(t, f0, v, d, te - case.t_s, 343.0))
                    .collect();
                (event.q_t, event.q_f) = subsample(&event.tr_t, &event.tr_f, 40);
            }
            case.p.refine_half_m = 75.0;
            case.p.refine_step_m = 25.0;
            let (lat, lon, _) = enu.to_geodetic([13.4, -9.2, 0.0]);
            let refined = refine_on(
                lat,
                lon,
                &assign,
                &case.events,
                &case.tracks,
                &case.p,
                &dem,
                &atmo,
                &mut None,
            )
            .unwrap();
            let error = haversine_m(refined.lat, refined.lon, case.obs.0, case.obs.1);
            maximum_error = maximum_error.max(error);
            assert!(
                error < 0.5,
                "phase {phase}: close-pass observer error {error:.6} m"
            );
            assert!((refined.t_start_utc - case.t_s).abs() < 0.01);
            assert!(refined.radius_m >= 75.0);
        }
        eprintln!(
            "close-pass interpolation calibration: maximum observer error {maximum_error:.6} m"
        );
    }

    #[test]
    fn subgrid_contour_aliasing_stays_unresolved_until_resampled() {
        let (mut case, assign) = analytic_two_flyover_case();
        for event in &mut case.events {
            event.n_eff = 120.0;
        }
        case.p.refine_half_m = 200.0;
        case.p.refine_step_m = 100.0;
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let frame = Enu::new(case.obs.0, case.obs.1, 0.0);
        let (lat, lon, _) = frame.to_geodetic([37.0, -42.0, 0.0]);
        let coarse = refine_on(
            lat,
            lon,
            &assign,
            &case.events,
            &case.tracks,
            &case.p,
            &dem,
            &atmo,
            &mut Some(vec![1.0, 1.0]),
        )
        .unwrap();
        assert_eq!(
            coarse.region_cells, 0,
            "fixture must leave the contour between grid nodes"
        );
        assert!(
            !coarse.radius_lower_bound,
            "fixture isolates undersampling from a clipped boundary"
        );
        assert!(haversine_m(coarse.lat, coarse.lon, case.obs.0, case.obs.1) < 3.0);

        let inputs = SearchInputs {
            events: case.events.clone(),
            tracks: &case.tracks,
            heard_times: vec![],
            coarse_dem: &dem,
            fine_dem: &dem,
            atmo: &atmo,
        };
        let top = explain_at(
            &inputs,
            &case.p,
            lat,
            lon,
            case.t_s,
            10.0,
            &[("e1".into(), "A".into()), ("e2".into(), "B".into())],
        )
        .unwrap();
        let resolved =
            refine_winner(&top, &case.events, &case.tracks, &case.p, &dem, &atmo).unwrap();
        assert!(resolved.region_cells > 0);
        assert!(!resolved.radius_lower_bound, "{resolved:?}");
        assert!(
            resolved.step_m < coarse.step_m,
            "an unresolved contour needs finer sampling"
        );
        assert!(resolved.radius_m >= 75.0);
        assert!(haversine_m(resolved.lat, resolved.lon, case.obs.0, case.obs.1) < 3.0);
    }

    #[test]
    fn subgrid_polish_recovers_analytic_observers_across_grid_phases() {
        let (case, assign) = analytic_two_flyover_case();
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(fdop_types::atmo::Medium::still(343.0));
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let mut max_polished_error = 0.0f64;
        let mut max_grid_error = 0.0f64;
        for grid_step in [25.0, 50.0, 100.0] {
            for (phase_e, phase_n) in [(0.37, -0.42), (-0.43, 0.28), (0.20, 0.44)] {
                let (lat, lon, _) =
                    enu.to_geodetic([phase_e * grid_step, phase_n * grid_step, 0.0]);
                let frame = Enu::new(lat, lon, 0.0);
                let half = 2.0 * grid_step;
                let score = |e, n| {
                    let (la, lo, _) = frame.to_geodetic([e, n, 0.0]);
                    eval_point_weighted(
                        &observer(la, lo, &dem),
                        &assign,
                        &case.events,
                        &case.tracks,
                        &case.p,
                        &atmo,
                        true,
                        PointGates::Off,
                        false,
                        Some(&[1.0, 1.0]),
                        false,
                    )
                    .map(|pe| pe.total)
                };
                let seed = local_grid(lat, lon, half, grid_step)
                    .iter()
                    .map(|&(_, _, e, n)| (e, n, score(e, n).unwrap()))
                    .min_by(|a, b| a.2.total_cmp(&b.2))
                    .unwrap();
                let polished = polish_grid_minimum(seed, half, grid_step, score);
                let (gla, glo, _) = frame.to_geodetic([seed.0, seed.1, 0.0]);
                let (pla, plo, _) = frame.to_geodetic([polished.0, polished.1, 0.0]);
                let grid_error = haversine_m(gla, glo, case.obs.0, case.obs.1);
                let polished_error = haversine_m(pla, plo, case.obs.0, case.obs.1);
                assert!(polished.2 <= seed.2);
                assert!(
                    polished_error < 3.0,
                    "{grid_step} m grid, phase {phase_e}/{phase_n}: {polished_error} m"
                );
                assert!(polished_error < 0.2 * grid_error);
                max_polished_error = max_polished_error.max(polished_error);
                max_grid_error = max_grid_error.max(grid_error);
                eprintln!(
                    "grid {grid_step} m phase {phase_e}/{phase_n}: cell error {grid_error:.3} m, polished {polished_error:.3} m"
                );
            }
        }
        eprintln!(
            "analytic grid calibration: max cell error {max_grid_error:.3} m, max polished error {max_polished_error:.3} m"
        );
    }

    #[test]
    fn calibrated_point_profiles_the_shared_clock_with_its_event_weights() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        // The second event prefers a recording start 2 s late. Give it less weight,
        // as refinement does when its residuals exceed the assumed trace noise.
        case.events[1].t_rec -= 2.0;
        for t in case.events[1].tr_t.iter_mut() {
            *t -= 2.0;
        }
        for t in case.events[1].q_t.iter_mut() {
            *t -= 2.0;
        }
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let o = observer(case.obs.0, case.obs.1, &dem);
        let assign = [(0, 0, case.t_s + 1000.0), (1, 1, case.t_s + 1900.0)];
        let evaluate = |assign: &[(usize, u32, f64)], weights| {
            eval_point_weighted(
                &o,
                assign,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                PointGates::Off,
                false,
                weights,
                false,
            )
            .unwrap()
        };
        let baseline = eval_point(
            &o,
            &assign,
            &case.events,
            &case.tracks,
            &case.p,
            &atmo,
            true,
            false,
            false,
        )
        .unwrap();
        let ones = evaluate(&assign, Some(&[1.0, 1.0][..]));
        assert_eq!(ones.t_s, baseline.t_s);
        assert_eq!(ones.total, baseline.total);
        for (a, b) in ones.chis.iter().zip(&baseline.chis) {
            assert_eq!(
                (a.chi, a.f0, a.rms, a.cov, a.brk),
                (b.chi, b.f0, b.rms, b.cov, b.brk)
            );
        }

        let weights = [1.0, 0.02];
        let weighted = evaluate(&assign, Some(&weights[..]));
        assert!((baseline.t_s - case.t_s).abs() > 0.5);
        assert!((weighted.t_s - case.t_s).abs() < 0.15);
        let cost_at_old_clock: f64 = baseline
            .chis
            .iter()
            .zip(&assign)
            .zip(weights)
            .map(|((fit, a), w)| w * case.events[a.0].n_eff * fit.chi)
            .sum();
        assert!(weighted.total < cost_at_old_clock);

        // Independent clock oracle: solve emission time directly for every trace point,
        // without the interpolated RatioGrid or the optimizer used by eval_point.
        let exact_cost = |offset: f64| -> f64 {
            let mut scratch = TraceScratch::default();
            assign
                .iter()
                .enumerate()
                .map(|(k, &(ei, ti, te))| {
                    let tr = &case.tracks[ti as usize];
                    let ev = &case.events[ei];
                    let prop = prop_for(&atmo, &o, tr, te);
                    let fit = trace_chi(
                        &ev.tr_t,
                        &ev.tr_f,
                        &|tu| tr.solve_emission_p(tu, o.x, &prop, None).unwrap().2,
                        case.t_s + offset,
                        ev,
                        prop.source_tone_scale(tr.pv(te).1),
                        ev.sigma_hz,
                        case.p.cap_sigma,
                        true,
                        &mut scratch,
                    );
                    weights[k] * ev.n_eff * fit.chi
                })
                .sum()
        };
        let oracle = (0..=200)
            .map(|i| -1.0 + 0.02 * i as f64)
            .min_by(|a, b| exact_cost(*a).total_cmp(&exact_cost(*b)))
            .unwrap();
        assert!((weighted.t_s - case.t_s - oracle).abs() < 0.025);
        let reversed = evaluate(&[assign[1], assign[0]], Some(&[weights[1], weights[0]][..]));
        assert_eq!(weighted.t_s, reversed.t_s);
        assert_eq!(weighted.total, reversed.total);
    }

    #[test]
    fn calibrated_refinement_recovers_clean_pair_and_has_nonnegative_deltas() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        case.p.refine_half_m = 200.0;
        let enu = Enu::new(case.obs.0, case.obs.1, 0.0);
        let third = straight_track(
            &enu,
            [0.0, 3000.0, 1200.0],
            [120.0, 0.0, 0.0],
            case.t_s + 2600.0,
            case.t_s + 2000.0,
            case.t_s + 3200.0,
            5.0,
        );
        // A third, noisier pass has a systematic 80 m transverse position error.
        // Alternating trace noise makes its extra variance identifiable at the pilot fit.
        let mut dirty = synth_event(
            "noisy",
            &third,
            enu.to_ecef([0.0, 80.0, MIC_HEIGHT_M]),
            case.t_s,
            160.0,
            343.0,
            case.t_s + 2600.0,
            &Prop::from_medium(&med, &enu),
        );
        for (k, f) in dirty.tr_f.iter_mut().enumerate() {
            *f += if k % 2 == 0 { 0.3 } else { -0.3 };
        }
        (dirty.q_t, dirty.q_f) = subsample(&dirty.tr_t, &dirty.tr_f, 40);
        case.events.push(dirty);
        case.tracks.push(third);
        let assign = [
            (0, 0, case.t_s + 1000.0),
            (1, 1, case.t_s + 1900.0),
            (2, 3, case.t_s + 2600.0),
        ];
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        // Keep the true observer off grid, so recovery cannot rely on a central fixture cell.
        let (lat, lon, _) = enu.to_geodetic([7.0, -9.0, 0.0]);
        let grid = local_grid(lat, lon, case.p.refine_half_m, case.p.refine_step_m);
        let pilot: Vec<PointEval> = grid
            .par_iter()
            .map(|&(la, lo, _, _)| {
                eval_point(
                    &observer(la, lo, &dem),
                    &assign,
                    &case.events,
                    &case.tracks,
                    &case.p,
                    &atmo,
                    true,
                    false,
                    false,
                )
                .unwrap()
            })
            .collect();
        let k_pilot = (0..pilot.len())
            .min_by(|&a, &b| pilot[a].total.total_cmp(&pilot[b].total))
            .unwrap();
        let old_objective = |pe: &PointEval| -> f64 {
            pe.chis
                .iter()
                .zip(&pilot[k_pilot].chis)
                .zip(&assign)
                .map(|((fit, scale), a)| case.events[a.0].n_eff * fit.chi / scale.chi.max(1.0))
                .sum()
        };
        let old_min = pilot
            .iter()
            .map(old_objective)
            .fold(f64::INFINITY, f64::min);
        eprintln!(
            "pilot index {k_pilot} ENU {:?}, raw total {}, chis {:?}; mixed minimum {old_min}, mixed at pilot {}",
            (grid[k_pilot].2, grid[k_pilot].3),
            pilot[k_pilot].total,
            pilot[k_pilot]
                .chis
                .iter()
                .map(|c| c.chi)
                .collect::<Vec<_>>(),
            old_objective(&pilot[k_pilot]),
        );
        assert!(
            old_min < old_objective(&pilot[k_pilot]) - 0.1,
            "fixture must expose the old negative-delta surface"
        );

        let mut weights = None;
        let refined = refine_on(
            lat,
            lon,
            &assign,
            &case.events,
            &case.tracks,
            &case.p,
            &dem,
            &atmo,
            &mut weights,
        )
        .unwrap();
        let delta: Vec<f64> = refined.dchi2.iter().flatten().copied().collect();
        assert!(delta.iter().all(|&dc| dc.is_finite() && dc >= 0.0));
        let minimum = (0..delta.len())
            .min_by(|&a, &b| delta[a].total_cmp(&delta[b]))
            .unwrap();
        let evaluate = |la, lo| {
            eval_point_weighted(
                &observer(la, lo, &dem),
                &assign,
                &case.events,
                &case.tracks,
                &case.p,
                &atmo,
                true,
                PointGates::Off,
                false,
                weights.as_deref(),
                false,
            )
            .unwrap()
            .total
        };
        let center_cost = evaluate(refined.lat, refined.lon);
        let cell_cost = evaluate(grid[minimum].0, grid[minimum].1);
        assert!(center_cost <= cell_cost);
        assert!((cell_cost - center_cost - delta[minimum]).abs() < 1e-8);
        assert!(weights.as_ref().unwrap()[2] < 0.25);
        let pilot_error = haversine_m(grid[k_pilot].0, grid[k_pilot].1, case.obs.0, case.obs.1);
        let refined_error = haversine_m(refined.lat, refined.lon, case.obs.0, case.obs.1);
        assert!(
            refined_error < 30.0,
            "calibrated error {refined_error:.1} m"
        );
        assert!(
            refined_error < 0.5 * pilot_error,
            "pilot {pilot_error:.1} m, calibrated {refined_error:.1} m"
        );
        eprintln!(
            "noisy third pass: pilot error {pilot_error:.1} m, calibrated {refined_error:.1} m, weights {weights:?}"
        );
    }

    #[test]
    fn refinement_expands_when_the_contour_reaches_an_offset_grid_edge() {
        let med = fdop_types::atmo::Medium::still(343.0);
        let mut case = two_flyover_case(med);
        case.p.refine_half_m = 100.0;
        case.p.refine_step_m = 25.0;
        let dem = FlatElevation(0.0);
        let atmo = fdop_types::atmo::UniformAtmosphere(med);
        let assign = [(0, 0, case.t_s + 1000.0), (1, 1, case.t_s + 1900.0)];
        let (mlat, mlon) = fdop_types::geo::m_per_deg(case.obs.0);
        // A coarse winner can put the true minimum on any edge of the refinement grid.
        // Its small contour extent about that minimum does not mean the contour is closed.
        for (east, north) in [(100.0, 0.0), (-100.0, 0.0), (0.0, 100.0), (0.0, -100.0)] {
            let lat = case.obs.0 + north / mlat;
            let lon = case.obs.1 + east / mlon;
            let mut weights = None;
            let r = refine_on(
                lat,
                lon,
                &assign,
                &case.events,
                &case.tracks,
                &case.p,
                &dem,
                &atmo,
                &mut weights,
            )
            .unwrap();
            let last = r.dchi2.len() - 1;
            let touches_edge = r.dchi2.iter().enumerate().any(|(iy, row)| {
                row.iter()
                    .enumerate()
                    .any(|(ix, &dc)| (iy == 0 || iy == last || ix == 0 || ix == last) && dc <= 5.99)
            });
            assert!(
                touches_edge,
                "test must exercise a clipped contour: {east}, {north}"
            );
            assert!(
                r.radius_lower_bound,
                "contour at grid edge was treated as complete: {east}, {north}, {r:?}"
            );

            // Re-centering and widening must recover a complete contour and the known point.
            let mut wide = case.p.clone();
            wide.refine_half_m *= 2.0;
            wide.refine_step_m *= 2.0;
            let first_weights = weights.clone();
            let complete = refine_on(
                r.lat,
                r.lon,
                &assign,
                &case.events,
                &case.tracks,
                &wide,
                &dem,
                &atmo,
                &mut weights,
            )
            .unwrap();
            assert_eq!(
                weights, first_weights,
                "expansion must not recalibrate the objective"
            );
            assert!(!complete.radius_lower_bound, "{complete:?}");
            assert!(
                haversine_m(complete.lat, complete.lon, case.obs.0, case.obs.1) < 35.0,
                "refined location must recover the synthetic observer"
            );
        }
    }

    fn locate_two(med: fdop_types::atmo::Medium) {
        let c = 343.0;
        let case = two_flyover_case(med);
        let (t_s, (lat0, lon0)) = (case.t_s, case.obs);
        let res = run_case(&case, med);
        assert!(!res.candidates.is_empty(), "funnel {:?}", res.funnel);
        let top = &res.candidates[0];
        let r = res.refine.as_ref().unwrap();
        let err = haversine_m(r.lat, r.lon, lat0, lon0);
        assert_eq!((top.lat, top.lon), (r.lat, r.lon));
        assert_eq!(top.t_start_utc, r.t_start_utc);
        assert_eq!(res.margin["top_score"].as_f64(), Some(top.score));
        assert!(
            err < 60.0,
            "refined {:.6},{:.6} err {err:.0} m; top {:?}",
            r.lat,
            r.lon,
            top.events
        );
        assert!(
            (top.t_start_utc - t_s).abs() < 1.0,
            "clock {}",
            top.t_start_utc - t_s
        );
        let m1 = top.events.iter().find(|m| m.event == "e1").unwrap();
        let m2 = top.events.iter().find(|m| m.event == "e2").unwrap();
        assert_eq!((m1.flight.as_str(), m2.flight.as_str()), ("A", "B"));
        eprintln!(
            "err {err:.1} m radius {:.0} m clock {:.3} s chi {:.2}/{:.2} funnel {:?}",
            r.radius_m,
            top.t_start_utc - t_s,
            m1.chi,
            m2.chi,
            res.funnel
        );
        let _ = cv_curve(0.0, 1.0, 1.0, 1.0, 0.0, c);
    }
}

#[cfg(test)]
mod catalogue_support_tests {
    use super::*;
    use crate::detect::Detection;
    use crate::fit::{Side, fit_constant_velocity};
    use crate::measure::EventQuality;
    use crate::physics::cv_curve;
    use crate::trace::Trace;
    use crate::track::BuildParams;
    use fdop_types::FlatElevation;
    use fdop_types::atmo::{Medium, UniformAtmosphere};
    use fdop_types::engine::EngineClass;
    use fdop_types::store::{FlightLeg, StoreMeta, TrackPoint, TrackStore, alt_src};

    fn event() -> SearchEvent {
        SearchEvent {
            id: "catalogue".into(),
            t_rec: 1000.0,
            t_tol: 3.0,
            v_gate: [90.0, 110.0],
            d_gate: [4000.0, 10_000.0],
            f0: 112.0,
            f0_tol: 4.5,
            sigma_hz: 0.25,
            n_eff: 20.0,
            quality: 10.0,
            misfit: false,
            c_fit: 343.0,
            tr_t: vec![990.0, 1010.0],
            tr_f: vec![115.0, 109.0],
            q_t: vec![],
            q_f: vec![],
        }
    }

    #[test]
    fn catalogue_radius_encloses_physical_emission_samples_across_the_fit_box() {
        let mut ev = event();
        ev.d_gate = [30.0, 20_000.0];
        ev.tr_t = vec![700.0, 1000.0, 1300.0];
        for upper in [150.0, 300.0, 343.0 * (1.0 - 1e-8)] {
            ev.v_gate = [0.0, upper];
            let radius = ev.catalogue_radius_m().unwrap();
            let mut tested = 0;
            for v in [0.0, 0.25 * upper, 0.75 * upper, upper] {
                for d in [30.0_f64, 500.0, 7000.0, 20_000.0] {
                    // Independent physical source positions generate reception times.
                    // Include long approaches and the delicate c*u+d ~= 0 transition.
                    for tau in [
                        -1e6, -100_000.0, -10_000.0, -1000.0, -300.0, -100.0, -60.0, -10.0, 0.0,
                        10.0, 60.0, 100.0, 300.0, 1000.0,
                    ] {
                        let range = d.hypot(v * tau);
                        let offset = tau + (range - d) / ev.c_fit;
                        if (-303.0..=303.0).contains(&offset) {
                            assert!(
                                range <= radius,
                                "v={v} d={d} tau={tau} offset={offset} range={range} radius={radius}"
                            );
                            tested += 1;
                        }
                    }
                }
            }
            assert!(tested > 80);
        }
        // At a fixed heard-time offset a smaller CPA can require a farther approach.
        ev.v_gate = [200.0, 200.0];
        ev.tr_t = vec![700.0];
        ev.t_tol = 0.0;
        let both = ev.catalogue_radius_m().unwrap();
        ev.d_gate[0] = ev.d_gate[1];
        let upper_only = ev.catalogue_radius_m().unwrap();
        assert!(both > upper_only + 10_000.0);
    }

    #[test]
    fn catalogue_radius_preserves_short_footprints_and_rejects_invalid_geometry() {
        let original = event();
        let old_radius = original.d_gate[1].max(5000.0) + 15_000.0;
        assert_eq!(
            old_radius.max(original.catalogue_radius_m().unwrap()),
            old_radius
        );
        let mut shifted = original.clone();
        shifted.t_rec += 1_783_000_000.0;
        for t in &mut shifted.tr_t {
            *t += 1_783_000_000.0;
        }
        assert_eq!(original.catalogue_radius_m(), shifted.catalogue_radius_m());
        shifted.tr_t.reverse();
        assert_eq!(original.catalogue_radius_m(), shifted.catalogue_radius_m());
        for bad in 0..17 {
            let mut ev = original.clone();
            match bad {
                0 => ev.tr_t.clear(),
                1 => ev.tr_t.push(f64::NAN),
                2 => ev.tr_t.push(f64::INFINITY),
                3 => ev.c_fit = 0.0,
                4 => ev.c_fit = f64::NAN,
                5 => ev.c_fit = f64::INFINITY,
                6 => ev.v_gate[0] = -1.0,
                7 => ev.v_gate.reverse(),
                8 => ev.v_gate[1] = ev.c_fit,
                9 => ev.v_gate[1] = f64::INFINITY,
                10 => ev.d_gate[0] = -1.0,
                11 => ev.d_gate.reverse(),
                12 => ev.d_gate[1] = f64::INFINITY,
                13 => ev.t_rec = f64::NAN,
                14 => ev.t_tol = -1.0,
                15 => ev.t_tol = f64::INFINITY,
                _ => ev.tr_t = vec![-f64::MAX, f64::MAX],
            }
            assert!(ev.catalogue_radius_m().is_none(), "invalid case {bad}");
        }
    }

    #[test]
    fn physical_catalogue_radius_preserves_fit_scale_and_checks_the_sound_speed_bound() {
        let mut ev = event();
        let fitted = ev.catalogue_radius_m().unwrap();
        assert_eq!(ev.physical_catalogue_radius_m(ev.c_fit), Some(fitted));
        let cold = ev.physical_catalogue_radius_m(300.0).unwrap();
        assert!(cold >= fitted * (300.0 / ev.c_fit) && cold < fitted);
        let warm = ev.physical_catalogue_radius_m(365.0).unwrap();
        assert!(warm >= fitted * (365.0 / ev.c_fit) && warm > fitted);
        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert!(
                ev.physical_catalogue_radius_m(invalid).is_none(),
                "invalid or overflowing c_max={invalid}"
            );
        }
        ev.tr_t.clear();
        assert!(ev.physical_catalogue_radius_m(365.0).is_none());
    }

    #[test]
    fn physical_catalogue_radius_encloses_calm_and_windy_emission_positions() {
        // Independently solve the expanding wavefront |r + w*T| = c*T, rather than
        // using either Prop's quadratic root or the fitted-curve inverse in the bound.
        let receive = |prop: Prop, r: V3, emitted: f64| {
            let (mut lo, mut hi) = (0.0, norm(r) / (prop.c - norm(prop.w)));
            for _ in 0..80 {
                let travel = 0.5 * (lo + hi);
                let displaced = std::array::from_fn(|i| r[i] + prop.w[i] * travel);
                if norm(displaced) > prop.c * travel {
                    lo = travel;
                } else {
                    hi = travel;
                }
            }
            emitted + 0.5 * (lo + hi)
        };
        let (mut tested, mut tolerance_samples, mut warm_misses) = (0, 0, 0);
        for c in [300.0, 343.0, 365.0] {
            for w in [
                [0.0; 3],
                [40.0, 0.0, 0.0],
                [-80.0, 0.0, 0.0],
                [0.0, 60.0, 0.0],
                [32.0, -24.0, 10.0],
                [-32.0, 24.0, -10.0],
            ] {
                let prop = Prop { c, w };
                for (rv, velocity) in [
                    ([0.0, 15_000.0, 3000.0], [200.0, 0.0, 0.0]),
                    ([-9125.0, 12_000.0, 1000.0], [160.0, 120.0, 20.0]),
                ] {
                    assert_eq!(dot(rv, velocity), 0.0);
                    let mut ev = event();
                    let (speed, distance) = prop.fit_geometry(rv, velocity, ev.c_fit).unwrap();
                    ev.v_gate = [speed; 2];
                    ev.d_gate = [distance; 2];
                    ev.t_rec = 1000.0 + prop.fit_center_offset(rv, velocity);
                    ev.t_tol = 5.0;
                    ev.tr_t = vec![ev.t_rec - 240.0, ev.t_rec + 120.0];
                    let fitted = ev.catalogue_radius_m().unwrap();
                    let physical = ev.physical_catalogue_radius_m(c).unwrap();
                    let mut included = 0;
                    for k in -100..=50 {
                        let emitted = 10.0 * f64::from(k);
                        let r = std::array::from_fn(|i| rv[i] + velocity[i] * emitted);
                        let offset = 1000.0 + receive(prop, r, emitted) - ev.t_rec;
                        if !(-245.0..=125.0).contains(&offset) {
                            continue;
                        }
                        let range = norm(r);
                        assert!(
                            range <= physical,
                            "c={c} w={w:?} v={velocity:?} emitted={emitted} offset={offset} range={range} bound={physical}"
                        );
                        if !(-240.0..=120.0).contains(&offset) {
                            tolerance_samples += 1;
                        }
                        if c == 365.0 && w == [0.0; 3] && range > fitted {
                            warm_misses += 1;
                        }
                        included += 1;
                    }
                    assert!(included > 20);
                    tested += included;
                }
            }
        }
        assert!(tested > 1000 && tolerance_samples > 0);
        assert!(
            warm_misses > 0,
            "warm-air physical source positions must expose the old fitted-radius crop"
        );
    }

    fn long_measurement(speed: f64) -> MeasuredEvent {
        let (c, emitted, distance, centre) = (343.0_f64, 112.0, 15_000.0_f64, 1000.0);
        let half = (4.0 * distance / speed).clamp(45.0, 300.0);
        let mut trace = Trace::default();
        for k in 0..=1200 {
            let heard = centre + distance / c - half + 2.0 * half * k as f64 / 1200.0;
            let q = heard - centre;
            let a = c * c - speed * speed;
            let tau =
                (c * c * q - (c * c * speed * speed * q * q + a * distance * distance).sqrt()) / a;
            let range = distance.hypot(speed * tau);
            trace.t.push(heard);
            trace.f.push(
                emitted * c / (c + speed * speed * tau / range)
                    + 0.05 * (1.731 * k as f64 + 0.37).sin(),
            );
            trace.snr.push(20.0);
        }
        let fit = fit_constant_velocity(&trace.t, &trace.f, c, Side::Both).unwrap();
        let b = fit.best;
        let central: Vec<_> = trace
            .t
            .iter()
            .zip(&trace.f)
            .filter_map(|(&t, &f)| {
                let model = cv_curve(t, b.f0, b.v, b.d, b.t0e, c);
                (0.1..=0.9)
                    .contains(&((fit.f_pre - model) / (fit.f_pre - fit.f_post)))
                    .then_some((t, f, f - model))
            })
            .collect();
        assert!(central.len() >= 5);
        assert!(
            central
                .windows(2)
                .all(|p| p[1].0 - p[0].0 <= 3.0 && (p[1].2 - p[0].2).abs() <= 2.0)
        );
        let wing = (central.len() / 4).clamp(2, 10);
        let mut first: Vec<_> = central[..wing].iter().map(|p| p.1).collect();
        let mut last: Vec<_> = central[central.len() - wing..]
            .iter()
            .map(|p| p.1)
            .collect();
        let drop = (crate::spectro::median_f64(&mut first) - crate::spectro::median_f64(&mut last))
            .max(0.0)
            / (0.8 * (fit.f_pre - fit.f_post));
        let (approach, recede) = (b.t0r - trace.t[0], trace.t.last().unwrap() - b.t0r);
        assert_eq!(fit.diagnostics.n_inliers, trace.len());
        assert!(trace.len() >= 80 && approach > 8.0 && recede > 8.0 && drop > 0.15);
        assert!(
            b.rmse < 0.1 && (15.0..=0.8 * c).contains(&b.v) && (60.0..=25_000.0).contains(&b.d)
        );
        let measured = MeasuredEvent {
            id: "long-approach".into(),
            detection: Detection {
                id: 0,
                t0r: b.t0r,
                f0: b.f0,
                v: b.v,
                d: b.d,
                score: 10.0,
                score_approach: 10.0,
                score_recede: 10.0,
                half_s: half,
                harmonic_of: None,
                harmonics: vec![],
                from_contrast: false,
            },
            quality: EventQuality {
                n_points: trace.len(),
                span_approach_s: approach,
                span_recede_s: recede,
                drop_traversed: drop,
                median_snr_db: 20.0,
                rmse_hz: b.rmse,
                score: 20.0 * fit.diagnostics.n_eff.sqrt(),
                ok: true,
                reseeded: false,
                reasons: vec![],
            },
            fit: Some(fit),
            trace,
            win_s: 1.0,
            spec: None,
        };
        assert!(measured.is_aircraft_like());
        measured
    }

    #[test]
    fn catalogue_radius_restores_long_trace_scoring_after_store_crop() {
        let (lat, lon) = (40.876466, -73.524951);
        let enu = Enu::new(lat, lon, 0.0);
        let region = BBox::new(lat - 0.001, lon - 0.001, lat + 0.001, lon + 0.001);
        let dem = FlatElevation(0.0);
        let atmo = UniformAtmosphere(Medium::still(343.0));
        let o = observer(lat, lon, &dem);
        for speed in [200.0, 250.0] {
            let measured = long_measurement(speed);
            // The initial catalogue uses the larger allowance of both weather outcomes.
            let ev = SearchEvent::from_measured(&measured, 10.0).unwrap();
            assert!(!ev.misfit);
            let fit_upper = measured.fit.as_ref().unwrap().ranges_generous.v[1];
            assert_eq!(ev.v_gate[1], fit_upper + 10.0);
            let distance = 15_000.0_f64;
            let points = (0..=1000)
                .map(|i| {
                    let t = 2.0 * i as f64;
                    let (lat, lon, h) = enu.to_geodetic([
                        speed * (t - 1000.0),
                        (distance * distance - 1000.0_f64.powi(2)).sqrt(),
                        1000.0 + MIC_HEIGHT_M,
                    ]);
                    TrackPoint {
                        t,
                        lat,
                        lon,
                        alt_m: h as f32,
                        gs_mps: f32::NAN,
                        track_deg: f32::NAN,
                        vrate_mps: f32::NAN,
                        alt_src: alt_src::GEOM,
                        flags: 0,
                    }
                })
                .collect();
            let full = TrackStore {
                meta: StoreMeta {
                    version: 1,
                    bbox: region.padded_km(500.0),
                    t_start: 0.0,
                    t_end: 2000.0,
                    geoid_n_m: 0.0,
                    sources: vec!["synthetic".into()],
                    stats: Default::default(),
                    created_unix: 0.0,
                },
                legs: vec![FlightLeg {
                    key: "catalogue-support".into(),
                    icao: "support".into(),
                    reg: String::new(),
                    typ: String::new(),
                    source: "synthetic".into(),
                    engine: EngineClass::Unknown,
                    points,
                }],
            };
            let old_radius = ev.d_gate[1].max(5000.0) + 15_000.0;
            let radius = old_radius.max(ev.catalogue_radius_m().unwrap());
            assert!(radius > old_radius + 20_000.0);
            let old = full.filtered(&region.padded_km(old_radius / 1000.0), 0.0, 2000.0);
            let retained = full.filtered(&region.padded_km(radius / 1000.0), 0.0, 2000.0);
            let p = SearchParams::new(0.0, 0.0, 2000.0, region);
            let mut complete_chi: Option<f64> = None;
            for (label, store) in [("full", &full), ("old", &old), ("retained", &retained)] {
                let tracks: Vec<_> = store
                    .legs
                    .iter()
                    .flat_map(|l| crate::track::build(l, &BuildParams::default()))
                    .collect();
                assert_eq!(tracks.len(), 1);
                let assign = [(0, 0, 1000.0)];
                let diagnostic = eval_point(
                    &o,
                    &assign,
                    std::slice::from_ref(&ev),
                    &tracks,
                    &p,
                    &atmo,
                    true,
                    false,
                    false,
                )
                .unwrap();
                let fit = diagnostic.chis[0];
                let accepted = eval_point(
                    &o,
                    &assign,
                    std::slice::from_ref(&ev),
                    &tracks,
                    &p,
                    &atmo,
                    true,
                    true,
                    false,
                );
                eprintln!(
                    "catalogue support v={speed} {label}: radius={radius:.3}, old_radius={old_radius:.3}, reports={}, chi={:.9}, coverage={:.9}",
                    store.n_points(),
                    fit.chi,
                    fit.cov
                );
                if label == "old" {
                    assert!(
                        fit.cov < 0.6 && accepted.is_none(),
                        "the unchanged exact coverage gate must refuse the cropped flight"
                    );
                } else {
                    assert!(fit.chi < 0.1 && fit.cov == 1.0);
                    assert!(accepted.is_some());
                    if let Some(chi) = complete_chi {
                        assert!((fit.chi - chi).abs() < 1e-8);
                    }
                    complete_chi = Some(fit.chi);
                }
            }
        }
    }
}
