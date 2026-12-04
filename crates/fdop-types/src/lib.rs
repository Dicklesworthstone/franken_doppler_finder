//! Shared, dependency-light types for franken_doppler_finder.

pub mod atmo;
pub mod engine;
pub mod font;
pub mod geo;
pub mod store;
pub mod time;

/// Evidence used to count a trace match toward the core-match gate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreBasis {
    /// Older reports and matches that have not yet been scored.
    #[default]
    Unspecified,
    NotCore,
    EmpiricalTrace,
    FittedTraceTail,
    SmallNullFit,
    MissingNullFit,
}

impl CoreBasis {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unspecified => "basis unrecorded",
            Self::NotCore => "not core",
            Self::EmpiricalTrace => "core: empirical trace evidence",
            Self::FittedTraceTail => "core: fitted lower-tail trace evidence",
            Self::SmallNullFit => "core: near-noise fit with too few chance samples",
            Self::MissingNullFit => "core: near-noise fit without a chance calibration",
        }
    }
}

/// Speed of sound used by the model (m/s); matches the reference fit tool.
pub const C_SOUND: f64 = 343.0;
/// Microphone height above ground (m).
pub const MIC_HEIGHT_M: f64 = 1.5;
pub const KT_TO_MPS: f64 = 0.514444;
pub const FT_TO_M: f64 = 0.3048;
pub const FPM_TO_MPS: f64 = 0.3048 / 60.0;

/// Cache root shared by every crate: `$FDOP_CACHE`, else `$FDOP_CACHE_DIR`, else
/// `$XDG_CACHE_HOME/fdop`, else `~/.cache/fdop`.
pub fn default_cache_dir() -> std::path::PathBuf {
    use std::path::PathBuf;
    for var in ["FDOP_CACHE", "FDOP_CACHE_DIR"] {
        if let Some(p) = std::env::var_os(var).filter(|p| !p.is_empty()) {
            return PathBuf::from(p);
        }
    }
    if let Some(p) = std::env::var_os("XDG_CACHE_HOME").filter(|p| !p.is_empty()) {
        return PathBuf::from(p).join("fdop");
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".cache")
        .join("fdop")
}

/// Ground elevation provider (metres above MSL). Implementations must be thread-safe.
pub trait Elevation: Sync + Send {
    fn elev_m(&self, lat: f64, lon: f64) -> f64;
    fn describe(&self) -> String;
}

/// Constant elevation (tests, or when terrain data is unavailable).
pub struct FlatElevation(pub f64);

impl Elevation for FlatElevation {
    fn elev_m(&self, _lat: f64, _lon: f64) -> f64 {
        self.0
    }
    fn describe(&self) -> String {
        format!("flat:{}", self.0)
    }
}

/// Geographic bounding box in degrees: south, west, north, east.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BBox {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

impl BBox {
    pub fn new(south: f64, west: f64, north: f64, east: f64) -> Self {
        Self {
            south,
            west,
            north,
            east,
        }
    }
    pub fn contains(&self, lat: f64, lon: f64) -> bool {
        lat >= self.south && lat <= self.north && lon >= self.west && lon <= self.east
    }
    /// Whether a line between two `(time, latitude, longitude)` samples enters both this
    /// box and the inclusive time window at the same fraction of the segment. This keeps
    /// interpolation anchors when neither reported point is inside a data-selection window;
    /// it does not create positions or replace the acoustic track interpolation.
    /// Longitudes follow the short way across the dateline; boxes themselves do not wrap.
    pub fn intersects_timed_segment(
        &self,
        a: (f64, f64, f64),
        b: (f64, f64, f64),
        time: (f64, f64),
    ) -> bool {
        if ![a.0, a.1, a.2, b.0, b.1, b.2]
            .into_iter()
            .all(f64::is_finite)
            || b.0 <= a.0
            || !(b.0 - a.0).is_finite()
            || !(-90.0..=90.0).contains(&a.1)
            || !(-90.0..=90.0).contains(&b.1)
            || !(-180.0..=180.0).contains(&a.2)
            || !(-180.0..=180.0).contains(&b.2)
            || !(self.south <= self.north && self.west <= self.east && time.0 <= time.1)
        {
            return false;
        }
        let clip = |span: &mut (f64, f64), start: f64, delta: f64, lo: f64, hi: f64| {
            if delta == 0.0 {
                return start >= lo && start <= hi;
            }
            let (u, v) = ((lo - start) / delta, (hi - start) / delta);
            span.0 = span.0.max(u.min(v));
            span.1 = span.1.min(u.max(v));
            span.0 <= span.1
        };
        let mut span = (0.0, 1.0);
        if !clip(&mut span, a.0, b.0 - a.0, time.0, time.1)
            || !clip(&mut span, a.1, b.1 - a.1, self.south, self.north)
        {
            return false;
        }
        let mut dlon = b.2 - a.2;
        if dlon > 180.0 {
            dlon -= 360.0;
        } else if dlon < -180.0 {
            dlon += 360.0;
        }
        [-360.0, 0.0, 360.0].into_iter().any(|shift| {
            let mut shifted = span;
            clip(
                &mut shifted,
                a.2,
                dlon,
                self.west + shift,
                self.east + shift,
            )
        })
    }

    /// Retain a candidate whose timed chord or full coordinate rectangle overlaps this box.
    /// The extra rectangle keeps corner-crossing turns that a chord alone can miss, when
    /// the sample interval overlaps the requested time window. A curved path cannot be
    /// clipped using the chord's linearly interpolated coordinates. This selects observed
    /// anchors, not interpolated positions or a universal bound on motion outside that
    /// rectangle; the track model still decides the actual position at each time.
    pub fn may_intersect_timed_segment(
        &self,
        a: (f64, f64, f64),
        b: (f64, f64, f64),
        time: (f64, f64),
    ) -> bool {
        if self.intersects_timed_segment(a, b, time) {
            return true;
        }
        let dt = b.0 - a.0;
        if ![a.0, a.1, a.2, b.0, b.1, b.2]
            .into_iter()
            .all(f64::is_finite)
            || dt <= 0.0
            || !dt.is_finite()
            || !(-90.0..=90.0).contains(&a.1)
            || !(-90.0..=90.0).contains(&b.1)
            || !(-180.0..=180.0).contains(&a.2)
            || !(-180.0..=180.0).contains(&b.2)
            || !(self.south <= self.north && self.west <= self.east && time.0 <= time.1)
        {
            return false;
        }
        if time.1 < a.0 || time.0 > b.0 {
            return false;
        }
        let range = |start: f64, delta: f64| {
            let end = start + delta;
            (start.min(end), start.max(end))
        };
        let (south, north) = range(a.1, b.1 - a.1);
        if north < self.south || south > self.north {
            return false;
        }
        let mut dlon = b.2 - a.2;
        if dlon > 180.0 {
            dlon -= 360.0;
        } else if dlon < -180.0 {
            dlon += 360.0;
        }
        let (west, east) = range(a.2, dlon);
        [-360.0, 0.0, 360.0]
            .into_iter()
            .any(|shift| east >= self.west + shift && west <= self.east + shift)
    }

    /// Extra candidate coverage for a short turn with complete reported horizontal motion.
    /// Hermite's endpoint Bezier controls reach at most `dt * speed / 3` from the
    /// observations. Retain that surrounding geographic envelope as well as the existing
    /// endpoint rectangle; the later track builder must still validate the reported turn.
    /// This does not bound arbitrary inferred velocities or unsupported long gaps.
    /// Longitudes are unwrapped around the first report and may extend past +/-180.
    pub fn reported_turn_bounds(
        a: (f64, f64, f64),
        b: (f64, f64, f64),
        speeds: (f64, f64),
        headings: (f64, f64),
    ) -> Option<Self> {
        let dt = b.0 - a.0;
        if ![
            a.0, a.1, a.2, b.0, b.1, b.2, speeds.0, speeds.1, headings.0, headings.1,
        ]
        .into_iter()
        .all(f64::is_finite)
            || dt <= 0.0
            || dt >= 30.0
            || !(-90.0..=90.0).contains(&a.1)
            || !(-90.0..=90.0).contains(&b.1)
            || !(-180.0..=180.0).contains(&a.2)
            || !(-180.0..=180.0).contains(&b.2)
            || speeds.0 <= 0.0
            || speeds.1 <= 0.0
            || speeds.0 > C_SOUND
            || speeds.1 > C_SOUND
            || headings.0.rem_euclid(360.0) == headings.1.rem_euclid(360.0)
        {
            return None;
        }
        // 110 km per degree is below the shortest WGS84 latitude degree. Use
        // the expanded poleward latitude for longitude, and keep wrapped bounds
        // instead of clipping away recovery on the other side of the dateline.
        let pad = (dt * speeds.0.max(speeds.1) / 3.0 / 110_000.0).next_up();
        let south = (a.1.min(b.1) - pad).next_down().max(-90.0);
        let north = (a.1.max(b.1) + pad).next_up().min(90.0);
        let poleward = south.abs().max(north.abs());
        let dlon = (b.2 - a.2 + 180.0).rem_euclid(360.0) - 180.0;
        let end = a.2 + dlon;
        let lon_pad = pad / poleward.to_radians().cos();
        let (west, east) = if poleward >= 90.0 || lon_pad >= 180.0 {
            (-180.0, 180.0)
        } else {
            (
                (a.2.min(end) - lon_pad).next_down(),
                (a.2.max(end) + lon_pad).next_up(),
            )
        };
        Some(Self::new(south, west, north, east))
    }

    /// Test the extra reported-turn envelope without assigning the chord's clock
    /// to its coordinates. Callers exclude stale reports and original flight breaks.
    pub fn may_intersect_reported_turn(
        &self,
        a: (f64, f64, f64),
        b: (f64, f64, f64),
        speeds: (f64, f64),
        headings: (f64, f64),
        time: (f64, f64),
    ) -> bool {
        if !(self.south <= self.north && self.west <= self.east && time.0 <= time.1)
            || time.1 < a.0
            || time.0 > b.0
        {
            return false;
        }
        Self::reported_turn_bounds(a, b, speeds, headings).is_some_and(|bounds| {
            bounds.north >= self.south
                && bounds.south <= self.north
                && [-360.0, 0.0, 360.0].into_iter().any(|shift| {
                    bounds.east >= self.west + shift && bounds.west <= self.east + shift
                })
        })
    }

    /// Retain the existing complete-turn envelope, or a candidate supported by one
    /// observed endpoint vector while the other lacks speed or heading. The latter
    /// covers that endpoint's Bezier-control reach and the observed positions only;
    /// it is not a bound on the unavailable velocity and never supplies that velocity.
    /// Duplicate reconciliation and track construction still decide the actual motion.
    pub fn reported_motion_bounds(
        a: (f64, f64, f64),
        b: (f64, f64, f64),
        speeds: (f64, f64),
        headings: (f64, f64),
    ) -> Option<Self> {
        let motion = [(speeds.0, headings.0), (speeds.1, headings.1)];
        if motion.iter().all(|(s, h)| !s.is_nan() && !h.is_nan()) {
            return Self::reported_turn_bounds(a, b, speeds, headings);
        }
        let dt = b.0 - a.0;
        if ![a.0, a.1, a.2, b.0, b.1, b.2]
            .into_iter()
            .all(f64::is_finite)
            || dt <= 0.0
            || dt >= 30.0
            || !(-90.0..=90.0).contains(&a.1)
            || !(-90.0..=90.0).contains(&b.1)
            || !(-180.0..=180.0).contains(&a.2)
            || !(-180.0..=180.0).contains(&b.2)
            || motion.iter().any(|(s, h)| {
                (!s.is_nan() && (!s.is_finite() || *s <= 0.0 || *s > C_SOUND))
                    || (!h.is_nan() && !h.is_finite())
            })
            || (headings.0.is_finite()
                && headings.1.is_finite()
                && headings.0.rem_euclid(360.0) == headings.1.rem_euclid(360.0))
        {
            return None;
        }
        let observed = motion
            .iter()
            .position(|(s, h)| s.is_finite() && h.is_finite())?;
        let source = [a, b][observed];
        // The same short-interval control reach and conservative WGS84 conversion
        // as a complete turn, applied only around the endpoint actually observed.
        let pad = (dt * motion[observed].0 / 3.0 / 110_000.0).next_up();
        let south = a.1.min(b.1).min(source.1 - pad).next_down().max(-90.0);
        let north = a.1.max(b.1).max(source.1 + pad).next_up().min(90.0);
        let poleward = south.abs().max(north.abs());
        let dlon = (b.2 - a.2 + 180.0).rem_euclid(360.0) - 180.0;
        let end = a.2 + dlon;
        let source_lon = if observed == 0 { a.2 } else { end };
        let lon_pad = pad / poleward.to_radians().cos();
        let (west, east) = if poleward >= 90.0 || lon_pad >= 180.0 {
            (-180.0, 180.0)
        } else {
            (
                a.2.min(end).min(source_lon - lon_pad).next_down(),
                a.2.max(end).max(source_lon + lon_pad).next_up(),
            )
        };
        Some(Self::new(south, west, north, east))
    }

    /// Select observed anchors before missing motion can be recovered from another
    /// feed. Callers retain the existing freshness and original-flight-break checks.
    pub fn may_intersect_reported_motion(
        &self,
        a: (f64, f64, f64),
        b: (f64, f64, f64),
        speeds: (f64, f64),
        headings: (f64, f64),
        time: (f64, f64),
    ) -> bool {
        if !(self.south <= self.north && self.west <= self.east && time.0 <= time.1)
            || time.1 < a.0
            || time.0 > b.0
        {
            return false;
        }
        Self::reported_motion_bounds(a, b, speeds, headings).is_some_and(|bounds| {
            bounds.north >= self.south
                && bounds.south <= self.north
                && [-360.0, 0.0, 360.0].into_iter().any(|shift| {
                    bounds.east >= self.west + shift && bounds.west <= self.east + shift
                })
        })
    }

    pub fn center(&self) -> (f64, f64) {
        (
            0.5 * (self.south + self.north),
            0.5 * (self.west + self.east),
        )
    }
    /// Grow by `km` on every side (longitude scaled at the box's most poleward latitude).
    pub fn padded_km(&self, km: f64) -> Self {
        let dlat = km / 111.32;
        let lat_ext = self.south.abs().max(self.north.abs()).min(89.0);
        let dlon = km / (111.32 * lat_ext.to_radians().cos().max(0.01));
        Self {
            south: (self.south - dlat).max(-90.0),
            west: (self.west - dlon).max(-180.0),
            north: (self.north + dlat).min(90.0),
            east: (self.east + dlon).min(180.0),
        }
    }
    pub fn area_km2(&self) -> f64 {
        let (lat_c, _) = self.center();
        (self.north - self.south)
            * 111.32
            * (self.east - self.west)
            * 111.32
            * lat_c.to_radians().cos()
    }
    pub fn as_array(&self) -> [f64; 4] {
        [self.south, self.west, self.north, self.east]
    }
    pub fn union(&self, o: &BBox) -> BBox {
        BBox::new(
            self.south.min(o.south),
            self.west.min(o.west),
            self.north.max(o.north),
            self.east.max(o.east),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_segment_intersects_space_and_time_together() {
        let bbox = BBox::new(-1.0, -1.0, 1.0, 1.0);
        let (a, b) = ((0.0, 0.0, -2.0), (4.0, 0.0, 2.0));
        assert!(bbox.intersects_timed_segment(a, b, (1.0, 3.0)));
        assert!(bbox.intersects_timed_segment(a, b, (1.0, 1.0)));
        assert!(bbox.intersects_timed_segment(a, b, (f64::NEG_INFINITY, f64::INFINITY)));
        assert!(!bbox.intersects_timed_segment(a, b, (0.0, 0.9)));
        assert!(!bbox.intersects_timed_segment(a, b, (3.1, 4.0)));
        assert!(!bbox.intersects_timed_segment((0.0, -3.0, 0.0), (4.0, 0.0, 3.0), (0.0, 4.0)));
        assert!(!bbox.intersects_timed_segment((0.0, 2.0, -2.0), (4.0, 2.0, 2.0), (0.0, 4.0)));
        assert!(!bbox.intersects_timed_segment(b, a, (0.0, 4.0)));
        assert!(!bbox.intersects_timed_segment(a, (0.0, 0.0, 2.0), (0.0, 4.0)));
        assert!(!bbox.intersects_timed_segment(a, b, (3.0, 1.0)));
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for point in [(bad, b.1, b.2), (b.0, bad, b.2), (b.0, b.1, bad)] {
                assert!(!bbox.intersects_timed_segment(a, point, (0.0, 4.0)));
            }
        }
    }

    #[test]
    fn timed_segment_crosses_the_dateline_without_crossing_the_country() {
        let (a, b) = ((0.0, 0.0, 179.0), (4.0, 0.0, -179.0));
        assert!(!BBox::new(-1.0, -125.0, 1.0, -66.0).intersects_timed_segment(a, b, (0.0, 4.0)));
        let east = BBox::new(-1.0, 179.5, 1.0, 180.0);
        let west = BBox::new(-1.0, -180.0, 1.0, -179.5);
        assert!(east.intersects_timed_segment(a, b, (1.0, 2.0)));
        assert!(west.intersects_timed_segment(a, b, (2.0, 3.0)));
        assert!(!east.intersects_timed_segment(a, b, (3.0, 4.0)));
        assert!(!west.intersects_timed_segment(a, b, (0.0, 1.0)));
    }

    #[test]
    fn timed_segment_candidates_retain_turns_with_overlapping_observation_times() {
        let bbox = BBox::new(0.0, 0.0, 0.01, 0.01);
        let (a, b) = ((0.0, 0.004, -0.005), (28.0, -0.005, 0.004));
        assert!(!bbox.contains(a.1, a.2) && !bbox.contains(b.1, b.2));
        assert!(!bbox.intersects_timed_segment(a, b, (0.0, 28.0)));
        assert!(bbox.may_intersect_timed_segment(a, b, (0.0, 28.0)));
        assert!(bbox.may_intersect_timed_segment(a, b, (f64::NEG_INFINITY, f64::INFINITY)));
        for time in [(-10.0, -1.0), (29.0, 40.0), (2.0, 1.0)] {
            assert!(!bbox.may_intersect_timed_segment(a, b, time), "{time:?}");
        }
        assert!(!BBox::new(0.02, 0.02, 0.03, 0.03).may_intersect_timed_segment(a, b, (0.0, 28.0)));
        assert!(!bbox.may_intersect_timed_segment(b, a, (0.0, 28.0)));
        for invalid in [(0.0, b.1, b.2), (b.0, f64::NAN, b.2), (b.0, b.1, 181.0)] {
            assert!(!bbox.may_intersect_timed_segment(a, invalid, (0.0, 28.0)));
        }
        for time in [(0.0, 1.0), (13.5, 14.5), (14.0, 14.0), (27.0, 28.0)] {
            assert!(bbox.may_intersect_timed_segment(a, b, time), "{time:?}");
        }
        let straight = ((0.0, 0.001, -0.002), (4.0, 0.001, 0.002));
        assert!(bbox.may_intersect_timed_segment(straight.0, straight.1, (2.0, 3.0)));
        // A chord's rejected clock cannot exclude different supported motion between
        // the same observations. Exact straight timing remains a separate predicate.
        assert!(!bbox.intersects_timed_segment(straight.0, straight.1, (0.0, 1.0)));
        assert!(bbox.may_intersect_timed_segment(straight.0, straight.1, (0.0, 1.0)));
    }

    #[test]
    fn a_physical_turn_stays_eligible_when_the_requested_time_window_narrows() {
        let bbox = BBox::new(0.0, 0.0, 0.01, 0.01);
        let enu = geo::Enu::new(0.0, 0.0, 0.0);
        let duration = 900.0 * std::f64::consts::FRAC_PI_2 / 50.0;
        let a = [-500.0, 400.0, 1000.0];
        let b = [400.0, -500.0, 1000.0];
        let va = [50.0, 0.0, 0.0];
        let vb = [0.0, -50.0, 0.0];
        let (alat, alon, _) = enu.to_geodetic(a);
        let (blat, blon, _) = enu.to_geodetic(b);
        // A quarter-turn's observed tangents define this Hermite midpoint, about
        // 127 m inside both edges. Its chord misses the box at every time.
        let midpoint = std::array::from_fn(|k| {
            0.5 * a[k] + 0.125 * duration * va[k] + 0.5 * b[k] - 0.125 * duration * vb[k]
        });
        let (lat, lon, _) = enu.to_geodetic(midpoint);
        assert!(bbox.contains(lat, lon));
        for start in [0.0, 1_789_473_600.0] {
            let middle = start + duration / 2.0;
            let pa = (start, alat, alon);
            let pb = (start + duration, blat, blon);
            for window in [(middle, middle), (middle - 0.5, middle + 0.5)] {
                assert!(!bbox.intersects_timed_segment(pa, pb, window));
                assert!(bbox.may_intersect_timed_segment(pa, pb, window));
            }
            assert!(!bbox.may_intersect_timed_segment(pa, pb, (start - 2.0, start - 1.0)));
            assert!(!bbox.may_intersect_timed_segment(
                pa,
                pb,
                (start + duration + 1.0, start + duration + 2.0),
            ));
        }
    }

    #[test]
    fn corner_turn_candidate_rectangles_follow_the_short_dateline_crossing() {
        let (a, b) = ((0.0, 0.004, 179.995), (28.0, -0.005, -179.996));
        for bbox in [
            BBox::new(0.0, 179.9995, 0.01, 180.0),
            BBox::new(0.0, -180.0, 0.01, -179.9995),
        ] {
            assert!(!bbox.intersects_timed_segment(a, b, (0.0, 28.0)));
            assert!(bbox.may_intersect_timed_segment(a, b, (0.0, 28.0)));
            for time in [(0.0, 1.0), (13.5, 14.5), (14.0, 14.0), (27.0, 28.0)] {
                assert!(bbox.may_intersect_timed_segment(a, b, time));
            }
            assert!(!bbox.may_intersect_timed_segment(a, b, (-2.0, -1.0)));
            assert!(!bbox.may_intersect_timed_segment(a, b, (29.0, 30.0)));
        }
        assert!(
            !BBox::new(-1.0, -125.0, 1.0, -66.0).may_intersect_timed_segment(a, b, (0.0, 28.0))
        );
    }

    #[test]
    fn reported_turn_envelopes_retain_physical_excursions() {
        use geo::{Enu, add, ecef_to_geodetic, scale};

        for (lat, lon) in [(0.0, 0.0), (40.0, 0.0), (-70.0, 179.999), (70.0, -179.999)] {
            for clock in [0.0, 1_800_000_000.0] {
                let enu = Enu::new(lat, lon, 0.0);
                let sample = |theta: f64, t| {
                    let position =
                        enu.to_ecef([1800.0 * theta.sin(), 1800.0 * theta.cos(), 1000.0]);
                    let velocity = enu.vec_to_ecef([90.0 * theta.cos(), -90.0 * theta.sin(), 0.0]);
                    let (lat, lon, _) = ecef_to_geodetic(position);
                    let local = Enu::new(lat, lon, 0.0).vec_from_ecef(velocity);
                    (
                        (clock + t, lat, lon),
                        position,
                        velocity,
                        local[0].hypot(local[1]),
                        local[0].atan2(local[1]).to_degrees(),
                    )
                };
                let (a, pa, va, sa, ha) = sample(-0.7, 0.0);
                let (b, pb, vb, sb, hb) = sample(0.7, 28.0);
                for i in 0..=100 {
                    let u = i as f64 / 100.0;
                    let position = add(
                        add(
                            scale(pa, 2.0 * u.powi(3) - 3.0 * u * u + 1.0),
                            scale(pb, -2.0 * u.powi(3) + 3.0 * u * u),
                        ),
                        add(
                            scale(va, 28.0 * (u.powi(3) - 2.0 * u * u + u)),
                            scale(vb, 28.0 * (u.powi(3) - u * u)),
                        ),
                    );
                    let (plat, plon, _) = ecef_to_geodetic(position);
                    let query = BBox::new(plat, plon, plat, plon);
                    assert!(
                        query.may_intersect_reported_turn(
                            a,
                            b,
                            (sa, sb),
                            (ha, hb),
                            (clock, clock + 28.0)
                        ),
                        "{lat}/{lon}/{i}"
                    );
                    if i == 50 {
                        assert!(
                            !query.may_intersect_timed_segment(a, b, (clock, clock + 28.0)),
                            "the interior must lie beyond the observed latitude rectangle"
                        );
                        for absent in [0, 1] {
                            for missing in [(true, false), (false, true), (true, true)] {
                                let mut speeds = [sa, sb];
                                let mut headings = [ha, hb];
                                if missing.0 {
                                    speeds[absent] = f64::NAN;
                                }
                                if missing.1 {
                                    headings[absent] = f64::NAN;
                                }
                                assert!(query.may_intersect_reported_motion(
                                    a,
                                    b,
                                    (speeds[0], speeds[1]),
                                    (headings[0], headings[1]),
                                    (clock + 14.0, clock + 14.0),
                                ));
                            }
                        }
                    }
                }
                let far = BBox::new(lat - 1.0, -125.0, lat + 1.0, -66.0);
                assert!(!far.may_intersect_reported_turn(
                    a,
                    b,
                    (sa, sb),
                    (ha, hb),
                    (clock, clock + 28.0)
                ));
            }
        }
    }

    #[test]
    fn partial_motion_envelopes_require_one_real_vector_and_original_limits() {
        let a = (0.0, 0.0, -0.005);
        let b = (28.0, 0.0, 0.005);
        let bbox = BBox::new(0.001, -0.001, 0.002, 0.001);
        let missing = f64::NAN;
        let check = |a, b, speeds, headings, time| {
            bbox.may_intersect_reported_motion(a, b, speeds, headings, time)
        };
        assert!(check(a, b, (90.0, missing), (45.0, 135.0), (14.0, 14.0)));
        assert!(check(a, b, (missing, 90.0), (45.0, 135.0), (14.0, 14.0)));
        for (speeds, headings) in [
            ((missing, missing), (45.0, 135.0)),
            ((90.0, 90.0), (missing, missing)),
            ((missing, 90.0), (45.0, missing)),
            ((90.0, missing), (missing, 135.0)),
            ((90.0, missing), (45.0, 405.0)),
            ((missing, 90.0), (f64::INFINITY, 135.0)),
            ((90.0, missing), (45.0, f64::INFINITY)),
        ] {
            assert!(!check(a, b, speeds, headings, (0.0, 28.0)));
        }
        for speed in [0.0, -1.0, C_SOUND + 1.0, f64::INFINITY] {
            assert!(!check(a, b, (speed, missing), (45.0, 135.0), (0.0, 28.0)));
            assert!(!check(a, b, (90.0, speed), (45.0, missing), (0.0, 28.0)));
        }
        for t in [-1.0, 0.0, 30.0, f64::NAN, f64::INFINITY] {
            assert!(!check(
                a,
                (t, b.1, b.2),
                (90.0, missing),
                (45.0, 135.0),
                (0.0, 40.0)
            ));
        }
        for time in [(-2.0, -1.0), (29.0, 30.0), (15.0, 14.0), (f64::NAN, 28.0)] {
            assert!(!check(a, b, (90.0, missing), (45.0, 135.0), time));
        }
        assert!(
            BBox::reported_motion_bounds((0.0, 91.0, 0.0), b, (90.0, missing), (45.0, 135.0))
                .is_none()
        );
        assert!(
            BBox::reported_motion_bounds(a, (28.0, 0.0, 181.0), (90.0, missing), (45.0, 135.0))
                .is_none()
        );
        let polar = BBox::reported_motion_bounds(
            (0.0, 89.999, 179.999),
            (28.0, 89.999, -179.999),
            (90.0, missing),
            (45.0, 135.0),
        )
        .unwrap();
        assert_eq!((polar.north, polar.west, polar.east), (90.0, -180.0, 180.0));
        // A complete pair keeps the original envelope and its straight/invalid exclusions.
        for speed in [0.0, 90.0, C_SOUND + 1.0] {
            for heading in [45.0, 135.0, f64::INFINITY] {
                assert_eq!(
                    BBox::reported_motion_bounds(a, b, (90.0, speed), (45.0, heading)),
                    BBox::reported_turn_bounds(a, b, (90.0, speed), (45.0, heading)),
                );
            }
        }
    }

    #[test]
    fn reported_turn_envelopes_require_short_complete_subsonic_motion() {
        let a = (0.0, 0.0, -0.005);
        let b = (28.0, 0.0, 0.005);
        let bbox = BBox::new(0.001, -0.001, 0.002, 0.001);
        let check = |a, b, speeds, headings, time| {
            bbox.may_intersect_reported_turn(a, b, speeds, headings, time)
        };
        assert!(check(a, b, (90.0, 90.0), (45.0, 135.0), (14.0, 14.0)));
        for speed in [0.0, -1.0, C_SOUND + 1.0, f64::NAN, f64::INFINITY] {
            assert!(!check(a, b, (speed, 90.0), (45.0, 135.0), (0.0, 28.0)));
            assert!(!check(a, b, (90.0, speed), (45.0, 135.0), (0.0, 28.0)));
        }
        for heading in [f64::NAN, f64::INFINITY] {
            assert!(!check(a, b, (90.0, 90.0), (heading, 135.0), (0.0, 28.0)));
            assert!(!check(a, b, (90.0, 90.0), (45.0, heading), (0.0, 28.0)));
        }
        for t in [-1.0, 0.0, 30.0, f64::NAN, f64::INFINITY] {
            assert!(!check(
                a,
                (t, b.1, b.2),
                (90.0, 90.0),
                (45.0, 135.0),
                (0.0, 40.0)
            ));
        }
        for time in [(-2.0, -1.0), (29.0, 30.0), (15.0, 14.0), (f64::NAN, 28.0)] {
            assert!(!check(a, b, (90.0, 90.0), (45.0, 135.0), time));
        }
        assert!(!check(a, b, (90.0, 90.0), (90.0, 450.0), (0.0, 28.0)));
        assert!(
            BBox::reported_turn_bounds((0.0, 91.0, 0.0), b, (90.0, 90.0), (45.0, 135.0)).is_none()
        );
        assert!(
            BBox::reported_turn_bounds(a, (28.0, 0.0, 181.0), (90.0, 90.0), (45.0, 135.0))
                .is_none()
        );
        let polar = BBox::reported_turn_bounds(
            (0.0, 89.999, 0.0),
            (28.0, 89.999, 1.0),
            (90.0, 90.0),
            (45.0, 135.0),
        )
        .unwrap();
        assert_eq!((polar.north, polar.west, polar.east), (90.0, -180.0, 180.0));
    }
}
