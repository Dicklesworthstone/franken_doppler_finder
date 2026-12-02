//! Compact on-disk store of filtered ADS-B tracks (`.fdtrk`, gzip-compressed binary).
//!
//! Layout (inside gzip): magic `FDOPTRK1`, u32 meta-JSON length, meta JSON, u32 leg count,
//! then per leg: five u16-length-prefixed UTF-8 strings (key, icao, reg, type, source),
//! u8 engine code, u32 point count, and packed little-endian points (see [`TrackPoint`]).

use crate::BBox;
use crate::engine::EngineClass;
use flate2::Compression;
use flate2::bufread::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashSet;
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAGIC: &[u8; 8] = b"FDOPTRK1";
const POINT_BYTES: usize = 8 * 3 + 4 * 4 + 2;
const POINTS_PER_BATCH: usize = 4096;
static NEXT_STAGING_ID: AtomicU64 = AtomicU64::new(0);

/// Altitude provenance of a point.
pub mod alt_src {
    /// GNSS geometric height converted to MSL with the geoid undulation.
    pub const GEOM: u8 = 0;
    /// Barometric altitude corrected by the leg's (or region's) measured geom-baro offset.
    pub const BARO_CORRECTED: u8 = 1;
    /// Raw barometric pressure altitude (no offset available).
    pub const BARO_RAW: u8 = 2;
}

/// Point flags.
pub mod pt_flags {
    /// Position from multilateration.
    pub const MLAT: u8 = 1;
    /// Position from TIS-B.
    pub const TISB: u8 = 2;
    /// readsb marked the position stale / estimated.
    pub const STALE: u8 = 4;
    /// A readsb new-leg marker or preceding ground report. Store merging applies
    /// the same minimum-gap rule as the raw builder before joining across it.
    pub const NEW_LEG: u8 = 8;
    /// A new-leg/ground marker follows this report, including at archive EOF.
    pub const NEW_LEG_AFTER: u8 = 16;
    /// Original airborne reports were removed before this retained leg.
    pub const CLIPPED_BEFORE: u8 = 32;
    /// Original airborne reports were removed after this retained leg.
    pub const CLIPPED_AFTER: u8 = 64;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackPoint {
    /// Unix seconds (UTC).
    pub t: f64,
    pub lat: f64,
    pub lon: f64,
    /// Height above mean sea level (m); provenance in `alt_src`.
    pub alt_m: f32,
    /// Ground speed (m/s), NaN when not reported.
    pub gs_mps: f32,
    /// True track over ground (degrees), NaN when not reported.
    pub track_deg: f32,
    /// Vertical rate (m/s, positive up; geometric preferred), NaN when not reported.
    pub vrate_mps: f32,
    pub alt_src: u8,
    pub flags: u8,
}

#[derive(Clone, Debug)]
pub struct FlightLeg {
    /// Unique key within a store, e.g. `a1b2c3_20260908_0`.
    pub key: String,
    pub icao: String,
    pub reg: String,
    /// ICAO type designator ("" when unknown).
    pub typ: String,
    /// Feed(s) the points came from, e.g. "prod", "mlat", "prod+mlat".
    pub source: String,
    pub engine: EngineClass,
    /// Time-sorted points.
    pub points: Vec<TrackPoint>,
}

impl FlightLeg {
    pub fn t0(&self) -> f64 {
        self.points.first().map_or(f64::NAN, |p| p.t)
    }
    pub fn t1(&self) -> f64 {
        self.points.last().map_or(f64::NAN, |p| p.t)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoreMeta {
    pub version: u32,
    /// Spatial filter applied at ingest (already padded).
    pub bbox: BBox,
    /// Time filter applied at ingest (unix s, already padded).
    pub t_start: f64,
    pub t_end: f64,
    /// Geoid undulation N (m) used to convert GNSS heights to MSL (H = h - N).
    pub geoid_n_m: f64,
    /// Release tags / files ingested.
    pub sources: Vec<String>,
    /// Free-form ingest statistics (counts per engine class, dropped jets, ...).
    pub stats: serde_json::Value,
    pub created_unix: f64,
}

#[derive(Clone, Debug)]
pub struct TrackStore {
    pub meta: StoreMeta,
    pub legs: Vec<FlightLeg>,
}

fn w_str<W: Write>(w: &mut W, s: &str) -> io::Result<()> {
    let b = s.as_bytes();
    let n = b.len().min(u16::MAX as usize);
    w.write_all(&(n as u16).to_le_bytes())?;
    w.write_all(&b[..n])
}

fn r_exact<R: Read, const N: usize>(r: &mut R) -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    r.read_exact(&mut b)?;
    Ok(b)
}

fn r_str<R: Read>(r: &mut R) -> io::Result<String> {
    let n = u16::from_le_bytes(r_exact::<_, 2>(r)?) as usize;
    let mut b = vec![0u8; n];
    r.read_exact(&mut b)?;
    String::from_utf8(b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Reserve a private file beside the destination, so concurrent saves never share an inode
/// and publication stays a same-filesystem rename. A leftover from a reused PID is skipped.
fn create_staging_file(path: &Path, next_id: &AtomicU64) -> io::Result<(PathBuf, std::fs::File)> {
    loop {
        let id = next_id.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("fdtrk.part.{}.{id}", std::process::id()));
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

impl TrackStore {
    pub fn n_points(&self) -> usize {
        self.legs.iter().map(|l| l.points.len()).sum()
    }

    /// Write atomically (exclusive staging file + sync + rename), including concurrent saves.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.save_open(path).map(drop)
    }

    /// Publish atomically and return the same completed file, positioned at its beginning.
    /// The handle keeps this store available if another writer later replaces `path`.
    pub fn save_open(&self, path: &Path) -> io::Result<std::fs::File> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let (tmp, f) = create_staging_file(path, &NEXT_STAGING_ID)?;
        let mut file = {
            let mut w = GzEncoder::new(BufWriter::with_capacity(1 << 20, f), Compression::fast());
            w.write_all(MAGIC)?;
            let meta = serde_json::to_vec(&self.meta).map_err(io::Error::other)?;
            w.write_all(&(meta.len() as u32).to_le_bytes())?;
            w.write_all(&meta)?;
            w.write_all(&(self.legs.len() as u32).to_le_bytes())?;
            let mut buf = Vec::with_capacity(POINT_BYTES * POINTS_PER_BATCH);
            for leg in &self.legs {
                for s in [&leg.key, &leg.icao, &leg.reg, &leg.typ, &leg.source] {
                    w_str(&mut w, s)?;
                }
                w.write_all(&[leg.engine.code()])?;
                w.write_all(&(leg.points.len() as u32).to_le_bytes())?;
                for batch in leg.points.chunks(POINTS_PER_BATCH) {
                    buf.clear();
                    for p in batch {
                        buf.extend_from_slice(&p.t.to_le_bytes());
                        buf.extend_from_slice(&p.lat.to_le_bytes());
                        buf.extend_from_slice(&p.lon.to_le_bytes());
                        buf.extend_from_slice(&p.alt_m.to_le_bytes());
                        buf.extend_from_slice(&p.gs_mps.to_le_bytes());
                        buf.extend_from_slice(&p.track_deg.to_le_bytes());
                        buf.extend_from_slice(&p.vrate_mps.to_le_bytes());
                        buf.push(p.alt_src);
                        buf.push(p.flags);
                    }
                    w.write_all(&buf)?;
                }
            }
            let inner = w.finish()?;
            inner.into_inner().map_err(|e| e.into_error())?
        };
        file.sync_all()?;
        file.rewind()?;
        std::fs::rename(&tmp, path)?;
        Ok(file)
    }

    /// Read one complete gzip member, checking its checksum and rejecting trailing data.
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut legs = Vec::new();
        let meta = Self::read_legs(std::fs::File::open(path)?, path, |leg| legs.push(leg))?;
        Ok(Self { meta, legs })
    }

    /// Visit legs without retaining the rest of a store in memory. `path` labels errors;
    /// `source` may be an already-open file, so a caller can rewind the same inode later.
    /// The complete gzip member and its trailing bytes are checked, including discarded
    /// legs. Visits happen before final validation: discard their results if this errors.
    pub fn read_legs(
        source: impl Read,
        path: &Path,
        mut visit: impl FnMut(FlightLeg),
    ) -> io::Result<StoreMeta> {
        let mut r = BufReader::with_capacity(1 << 20, GzDecoder::new(BufReader::new(source)));
        let magic = r_exact::<_, 8>(&mut r)?;
        if &magic != MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is not an fdop track store", path.display()),
            ));
        }
        let mlen = u32::from_le_bytes(r_exact::<_, 4>(&mut r)?);
        let mut metadata = r.by_ref().take(u64::from(mlen));
        let meta: StoreMeta = serde_json::from_reader(&mut metadata)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if metadata.limit() != 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete track-store metadata",
            ));
        }
        let n_legs = u32::from_le_bytes(r_exact::<_, 4>(&mut r)?) as usize;
        let mut pb = Vec::new();
        for _ in 0..n_legs {
            let key = r_str(&mut r)?;
            let icao = r_str(&mut r)?;
            let reg = r_str(&mut r)?;
            let typ = r_str(&mut r)?;
            let source = r_str(&mut r)?;
            let engine = EngineClass::from_code(r_exact::<_, 1>(&mut r)?[0]);
            let n = u32::from_le_bytes(r_exact::<_, 4>(&mut r)?) as usize;
            // A declared count can exceed the remaining payload. Allocate decoded
            // points only after each packed batch has arrived in full.
            let mut points = Vec::new();
            while points.len() < n {
                let count = (n - points.len()).min(POINTS_PER_BATCH);
                pb.resize(count * POINT_BYTES, 0);
                r.read_exact(&mut pb)?;
                points.try_reserve(count).map_err(io::Error::other)?;
                let (rows, _) = pb.as_chunks::<POINT_BYTES>();
                for c in rows {
                    let f64_at = |o: usize| f64::from_le_bytes(c[o..o + 8].try_into().unwrap());
                    let f32_at = |o: usize| f32::from_le_bytes(c[o..o + 4].try_into().unwrap());
                    points.push(TrackPoint {
                        t: f64_at(0),
                        lat: f64_at(8),
                        lon: f64_at(16),
                        alt_m: f32_at(24),
                        gs_mps: f32_at(28),
                        track_deg: f32_at(32),
                        vrate_mps: f32_at(36),
                        alt_src: c[40],
                        flags: c[41],
                    });
                }
            }
            visit(FlightLeg {
                key,
                icao,
                reg,
                typ,
                source,
                engine,
                points,
            });
        }
        // Reaching the declared record count does not make the gzip member complete:
        // the decoder checks CRC32 and ISIZE only when a read reaches its footer.
        // Also reject undeclared decoded data instead of accepting a partial payload.
        // The bufread decoder preserves compressed bytes after the member, so a second
        // member or appended garbage must be rejected too.
        let mut trailing = [0u8; 1];
        if r.read(&mut trailing)? != 0 || r.into_inner().into_inner().read(&mut trailing)? != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} has trailing track-store data", path.display()),
            ));
        }
        Ok(meta)
    }

    /// Keep points inside `bbox` and `[t0, t1]`, or bracketing a timed chord/rectangle candidate,
    /// plus two neighbours on each side (so interpolation at the edges stays anchored).
    /// Existing leg boundaries are never crossed. Legs left with < 2 points go.
    pub fn filtered(&self, bbox: &BBox, t0: f64, t1: f64) -> TrackStore {
        Self::filter_legs(
            self.meta.clone(),
            self.leg_keys(),
            self.legs.iter().map(Cow::Borrowed),
            bbox,
            t0,
            t1,
        )
    }

    /// The consuming form releases rejected legs during the crop and transfers the
    /// point buffers of wholly retained legs directly into the result.
    pub fn into_filtered(self, bbox: &BBox, t0: f64, t1: f64) -> TrackStore {
        let keys = self.leg_keys();
        Self::filter_legs(
            self.meta,
            keys,
            self.legs.into_iter().map(Cow::Owned),
            bbox,
            t0,
            t1,
        )
    }

    fn leg_keys(&self) -> HashSet<String> {
        self.legs.iter().map(|leg| leg.key.clone()).collect()
    }

    fn filter_legs<'a>(
        mut meta: StoreMeta,
        mut used_keys: HashSet<String>,
        input: impl Iterator<Item = Cow<'a, FlightLeg>>,
        bbox: &BBox,
        t0: f64,
        t1: f64,
    ) -> TrackStore {
        let mut legs = Vec::new();
        for leg in input {
            if leg.points.len() < 2 {
                continue;
            }
            let inside: Vec<bool> = leg
                .points
                .iter()
                .map(|p| p.t >= t0 && p.t <= t1 && bbox.contains(p.lat, p.lon))
                .collect();
            if inside.iter().all(|&hit| hit) {
                legs.push(leg.into_owned());
                continue;
            }
            let mut keep = inside.clone();
            for (i, pair) in leg.points.windows(2).enumerate() {
                let (a, b) = (pair[0], pair[1]);
                if !inside[i]
                    && !inside[i + 1]
                    && (bbox.may_intersect_timed_segment(
                        (a.t, a.lat, a.lon),
                        (b.t, b.lat, b.lon),
                        (t0, t1),
                    ) || ((a.flags | b.flags) & pt_flags::STALE == 0
                        && a.flags & pt_flags::NEW_LEG_AFTER == 0
                        && b.flags & pt_flags::NEW_LEG == 0
                        && bbox.may_intersect_reported_turn(
                            (a.t, a.lat, a.lon),
                            (b.t, b.lat, b.lon),
                            (a.gs_mps as f64, b.gs_mps as f64),
                            (a.track_deg as f64, b.track_deg as f64),
                            (t0, t1),
                        )))
                {
                    keep[i] = true;
                    keep[i + 1] = true;
                }
            }
            let n = keep.len();
            let mut grown = vec![false; n];
            for (i, _) in keep.iter().enumerate().filter(|(_, k)| **k) {
                for g in grown
                    .iter_mut()
                    .take((i + 3).min(n))
                    .skip(i.saturating_sub(2))
                {
                    *g = true;
                }
            }
            // Joining two retained islands would invent an interpolated chord across
            // reports removed by this filter. Keep each contiguous run separately.
            let mut start = 0;
            let mut fragment = 0;
            while start < n {
                if !grown[start] {
                    start += 1;
                    continue;
                }
                let end = (start + 1..n).find(|&i| !grown[i]).unwrap_or(n);
                if start == 0 && end == n {
                    legs.push(leg.into_owned());
                    break;
                }
                if end - start >= 2 {
                    let key = if fragment == 0 {
                        leg.key.clone()
                    } else {
                        loop {
                            let candidate = format!("{}#filter{fragment}", leg.key);
                            if used_keys.insert(candidate.clone()) {
                                break candidate;
                            }
                            fragment += 1;
                        }
                    };
                    let mut points = leg.points[start..end].to_vec();
                    if start > 0 {
                        points[0].flags |= pt_flags::CLIPPED_BEFORE;
                    }
                    if end < n {
                        points.last_mut().unwrap().flags |= pt_flags::CLIPPED_AFTER;
                    }
                    legs.push(FlightLeg {
                        key,
                        icao: leg.icao.clone(),
                        reg: leg.reg.clone(),
                        typ: leg.typ.clone(),
                        source: leg.source.clone(),
                        engine: leg.engine,
                        points,
                    });
                    fragment += 1;
                }
                start = end;
            }
        }
        meta.bbox = *bbox;
        meta.t_start = t0;
        meta.t_end = t1;
        // A cropped store cannot certify that every report around midnight remains.
        if let Some(stats) = meta.stats.as_object_mut() {
            stats.remove("midnight_context");
        }
        TrackStore { meta, legs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtered_keeps_bracketing_track_segments() {
        let (lat, lon) = (40.876466, -73.524951);
        let points: Vec<_> = [
            (0.0, -0.125),
            (30.0, -0.1),
            (60.0, -0.075),
            (90.0, -0.05),
            (210.0, 0.05),
            (240.0, 0.075),
            (270.0, 0.1),
            (300.0, 0.125),
        ]
        .into_iter()
        .map(|(t, dx)| TrackPoint {
            t,
            lat,
            lon: lon + dx,
            alt_m: 1200.0,
            gs_mps: 70.0,
            track_deg: 90.0,
            vrate_mps: 0.0,
            alt_src: alt_src::GEOM,
            flags: 0,
        })
        .collect();
        let store = TrackStore {
            meta: StoreMeta {
                version: 1,
                bbox: BBox::new(lat - 1.0, lon - 1.0, lat + 1.0, lon + 1.0),
                t_start: 0.0,
                t_end: 300.0,
                geoid_n_m: -30.0,
                sources: vec!["synthetic".into()],
                stats: serde_json::json!({}),
                created_unix: 0.0,
            },
            legs: vec![FlightLeg {
                key: "synthetic_0".into(),
                icao: "000001".into(),
                reg: String::new(),
                typ: "C172".into(),
                source: "prod".into(),
                engine: EngineClass::Piston,
                points,
            }],
        };
        let bbox = BBox::new(lat - 0.002, lon - 0.002, lat + 0.002, lon + 0.002);
        assert!(
            store.legs[0]
                .points
                .iter()
                .all(|p| !bbox.contains(p.lat, p.lon))
        );
        let got = store.filtered(&bbox, 145.0, 155.0);
        assert_eq!(got.legs.len(), 1, "the 120 s crossing segment was dropped");
        let mut bracket = store.legs[0].points[1..7].to_vec();
        bracket[0].flags |= pt_flags::CLIPPED_BEFORE;
        bracket.last_mut().unwrap().flags |= pt_flags::CLIPPED_AFTER;
        assert_eq!(got.legs[0].points, bracket);
        assert_eq!(got.meta.bbox, bbox);
        assert_eq!((got.meta.t_start, got.meta.t_end), (145.0, 155.0));
        // The consuming crop keeps the allocation even if the outer points are
        // included only as interpolation neighbours.
        for (area, lo, hi) in [
            (store.meta.bbox, 0.0, 300.0),
            (store.meta.bbox, 60.0, 240.0),
        ] {
            let owned = store.clone();
            let buffer = owned.legs[0].points.as_ptr();
            let result = owned.into_filtered(&area, lo, hi);
            assert_eq!(result.legs[0].points.as_ptr(), buffer);
            assert_eq!(result.legs[0].points, store.legs[0].points);
        }
        // Endpoint coordinates cannot locate a curved path at a fraction of its
        // observation interval. Keep its anchors for the exact track model.
        let candidate = store.filtered(&bbox, 100.0, 110.0);
        assert_eq!(candidate.legs.len(), 1);
        assert_eq!(candidate.legs[0].points, bracket);
        assert!(store.filtered(&bbox, -20.0, -10.0).legs.is_empty());
        assert!(store.filtered(&bbox, 310.0, 320.0).legs.is_empty());
        // A time-only crop between knots also needs both interpolation anchors.
        let timed = store.filtered(&store.meta.bbox, 145.0, 155.0);
        assert_eq!(timed.legs[0].points, bracket);
        // Existing two-neighbour behavior for a crop containing a knot stays unchanged.
        let existing = store.filtered(&store.meta.bbox, 55.0, 65.0);
        let mut around_knot = store.legs[0].points[..5].to_vec();
        around_knot.last_mut().unwrap().flags |= pt_flags::CLIPPED_AFTER;
        assert_eq!(existing.legs[0].points, around_knot);
        let split = TrackStore {
            legs: vec![
                FlightLeg {
                    points: store.legs[0].points[..4].to_vec(),
                    ..store.legs[0].clone()
                },
                FlightLeg {
                    points: store.legs[0].points[4..].to_vec(),
                    ..store.legs[0].clone()
                },
            ],
            ..store.clone()
        };
        assert!(split.filtered(&bbox, 145.0, 155.0).legs.is_empty());
    }

    fn sample_store() -> TrackStore {
        let p = |t: f64| TrackPoint {
            t,
            lat: 40.0 + t * 1e-5,
            lon: -73.0,
            alt_m: 1500.0,
            gs_mps: f32::NAN,
            track_deg: 90.0,
            vrate_mps: 0.0,
            alt_src: alt_src::GEOM,
            flags: pt_flags::MLAT,
        };
        TrackStore {
            meta: StoreMeta {
                version: 1,
                bbox: BBox::new(39.0, -74.0, 41.0, -72.0),
                t_start: 0.0,
                t_end: 100.0,
                geoid_n_m: -32.0,
                sources: vec!["test".into()],
                stats: serde_json::json!({"kept": 1}),
                created_unix: 0.0,
            },
            legs: vec![FlightLeg {
                key: "abc123_0".into(),
                icao: "abc123".into(),
                reg: "N1".into(),
                typ: "PC12".into(),
                source: "prod".into(),
                engine: EngineClass::Turboprop,
                points: (0..10).map(|i| p(i as f64 * 10.0)).collect(),
            }],
        }
    }

    #[test]
    fn filtered_keeps_corner_turn_candidates_without_joining_existing_legs() {
        let mut store = sample_store();
        store.meta.bbox = BBox::new(-0.01, -0.01, 0.01, 0.01);
        store.meta.t_end = 28.0;
        store.legs[0].points = [
            (0.0, 0.004, -0.005, 90.0),
            (28.0, -0.005, 0.004, 180.0),
        ]
        .into_iter()
        .map(|(t, lat, lon, heading)| TrackPoint {
            t,
            lat,
            lon,
            alt_m: 1000.0,
            gs_mps: 50.0,
            track_deg: heading,
            vrate_mps: 0.0,
            alt_src: alt_src::GEOM,
            flags: 0,
        })
        .collect();
        let bbox = BBox::new(0.0, 0.0, 0.01, 0.01);
        assert!(
            store.legs[0]
                .points
                .iter()
                .all(|p| !bbox.contains(p.lat, p.lon))
        );
        let got = store.filtered(&bbox, 0.0, 28.0);
        assert_eq!(got.legs.len(), 1);
        assert_eq!(got.legs[0].points, store.legs[0].points);
        let owned = store.clone();
        let buffer = owned.legs[0].points.as_ptr();
        let got_owned = owned.into_filtered(&bbox, 0.0, 28.0);
        assert_eq!(got_owned.legs[0].points, got.legs[0].points);
        assert_eq!(got_owned.legs[0].points.as_ptr(), buffer);
        for time in [(0.0, 1.0), (13.5, 14.5), (14.0, 14.0), (27.0, 28.0)] {
            let cropped = store.filtered(&bbox, time.0, time.1);
            assert_eq!(cropped.legs.len(), 1, "{time:?}");
            assert_eq!(cropped.legs[0].points, store.legs[0].points);
            assert_eq!((cropped.meta.t_start, cropped.meta.t_end), time);
            let owned = store.clone();
            let buffer = owned.legs[0].points.as_ptr();
            let moved = owned.into_filtered(&bbox, time.0, time.1);
            assert_eq!(moved.legs.len(), 1);
            assert_eq!(moved.legs[0].points, cropped.legs[0].points);
            assert_eq!(moved.legs[0].points.as_ptr(), buffer);
        }
        for time in [(-10.0, -1.0), (29.0, 40.0)] {
            assert!(store.filtered(&bbox, time.0, time.1).legs.is_empty());
            assert!(
                store
                    .clone()
                    .into_filtered(&bbox, time.0, time.1)
                    .legs
                    .is_empty()
            );
        }
        assert!(
            store
                .filtered(&BBox::new(0.02, 0.02, 0.03, 0.03), 0.0, 28.0)
                .legs
                .is_empty()
        );
        let split = TrackStore {
            legs: store.legs[0]
                .points
                .iter()
                .enumerate()
                .map(|(i, point)| FlightLeg {
                    key: format!("separate_{i}"),
                    points: vec![*point],
                    ..store.legs[0].clone()
                })
                .collect(),
            ..store
        };
        assert!(split.filtered(&bbox, 0.0, 28.0).legs.is_empty());
    }

    fn test_path(label: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!("fdop-store-{label}-{}-{nonce}", std::process::id());
        std::env::temp_dir().join(name).join("t.fdtrk")
    }

    fn looping_store() -> TrackStore {
        let mut store = sample_store();
        store.meta.bbox = BBox::new(-0.1, -0.1, 0.1, 0.1);
        store.meta.t_end = 400.0;
        store.meta.stats = serde_json::json!({"midnight_context": {
            "version": 1, "day_start": 0.0, "join_gap_s": 300.0, "archive_pad_s": 3600.0
        }});
        store.legs[0].key = "synthetic_0".into();
        store.legs[0].icao = "000001".into();
        store.legs[0].points = [
            (0.0, -0.002),
            (0.0, -0.001),
            (0.0, 0.0),
            (0.0, -0.001),
            (0.0, -0.002),
            (0.0, -0.003),
            (0.001, -0.004),
            (0.003, -0.004),
            (0.005, -0.004),
            (0.005, 0.0),
            (0.005, 0.004),
            (0.003, 0.004),
            (0.001, 0.004),
            (0.0, 0.003),
            (0.0, 0.002),
            (0.0, 0.001),
            (0.0, 0.0),
            (0.0, -0.001),
            (0.0, -0.002),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (lat, lon))| TrackPoint {
            t: i as f64 * 10.0,
            lat,
            lon,
            alt_m: 1000.0,
            gs_mps: 70.0,
            track_deg: 0.0,
            vrate_mps: 0.0,
            alt_src: alt_src::GEOM,
            flags: 0,
        })
        .collect();
        store
    }

    #[test]
    fn filtering_disjoint_visits_does_not_invent_a_crossing_between_them() {
        let store = looping_store();
        let bbox = BBox::new(-0.001, -0.001, 0.001, 0.001);
        let cropped = store.filtered(&bbox, 0.0, 180.0);
        let owned = store.clone().into_filtered(&bbox, 0.0, 180.0);
        assert_eq!(owned.legs.len(), cropped.legs.len());
        for (moved, borrowed) in owned.legs.iter().zip(&cropped.legs) {
            assert_eq!(moved.key, borrowed.key);
            assert_eq!(moved.points, borrowed.points);
        }
        assert_eq!(owned.meta.stats, cropped.meta.stats);
        assert_eq!(cropped.legs.len(), 2);
        assert_eq!(cropped.n_points(), 12);
        assert_eq!(cropped.legs[0].key, store.legs[0].key);
        assert_ne!(cropped.legs[0].key, cropped.legs[1].key);
        assert_eq!(cropped.legs[0].t1(), 50.0);
        assert_eq!(cropped.legs[1].t0(), 130.0);
        assert!(cropped.meta.stats.get("midnight_context").is_none());
        assert_ne!(
            cropped.legs[0].points.last().unwrap().flags & pt_flags::CLIPPED_AFTER,
            0
        );
        assert_ne!(
            cropped.legs[1].points[0].flags & pt_flags::CLIPPED_BEFORE,
            0
        );
        // The real flight travels north of this box at t=90. Concatenating the two
        // retained islands would instead draw a false west-to-east crossing through it.
        assert!(store.filtered(&bbox, 80.0, 100.0).legs.is_empty());
        assert!(cropped.filtered(&bbox, 80.0, 100.0).legs.is_empty());
        let path = test_path("filtered-islands");
        cropped.save(&path).unwrap();
        let loaded = TrackStore::load(&path).unwrap();
        assert!(loaded.filtered(&bbox, 80.0, 100.0).legs.is_empty());
        for (got, want) in loaded.legs.iter().zip(&cropped.legs) {
            assert_eq!(got.key, want.key);
            assert_eq!(got.points, want.points);
        }
    }

    #[test]
    fn repeated_filtering_preserves_unique_stable_fragment_keys() {
        let mut store = looping_store();
        // A second, wider excursion separates a third visit only in the first crop.
        // The narrower crop must then split its first leg without reusing the second
        // leg's existing fragment key.
        let first_new = store.legs[0].points.len();
        let template = store.legs[0].points[0];
        store.legs[0].points.extend(
            [
                (0.0, -0.004),
                (0.0, -0.008),
                (0.0, -0.012),
                (0.0, -0.016),
                (0.01, -0.02),
                (0.03, -0.02),
                (0.05, -0.02),
                (0.05, 0.0),
                (0.05, 0.02),
                (0.03, 0.02),
                (0.01, 0.02),
                (0.0, 0.016),
                (0.0, 0.012),
                (0.0, 0.008),
                (0.0, 0.004),
                (0.0, 0.002),
                (0.0, 0.001),
                (0.0, 0.0),
                (0.0, -0.001),
                (0.0, -0.002),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (lat, lon))| TrackPoint {
                t: (first_new + i) as f64 * 10.0,
                lat,
                lon,
                ..template
            }),
        );
        let wide = store.filtered(&BBox::new(-0.01, -0.01, 0.01, 0.01), 0.0, 400.0);
        assert_eq!(wide.legs.len(), 2);
        let existing_keys: Vec<_> = wide.legs.iter().map(|l| l.key.clone()).collect();
        let narrow = BBox::new(-0.001, -0.001, 0.001, 0.001);
        let cropped = wide.filtered(&narrow, 0.0, 400.0);
        assert_eq!(cropped.legs.len(), 3);
        let keys: std::collections::HashSet<_> =
            cropped.legs.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys.len(), cropped.legs.len());
        assert_eq!(cropped.legs[0].key, existing_keys[0]);
        assert_eq!(cropped.legs[2].key, existing_keys[1]);
        let path = test_path("refilter-keys");
        cropped.save(&path).unwrap();
        let loaded = TrackStore::load(&path).unwrap();
        let repeated = loaded.filtered(&narrow, 0.0, 400.0);
        assert_eq!(repeated.legs.len(), cropped.legs.len());
        for (got, want) in repeated.legs.iter().zip(&cropped.legs) {
            assert_eq!(got.key, want.key);
            assert_eq!(got.icao, want.icao);
            assert_eq!(got.points, want.points);
        }
    }

    #[test]
    fn save_open_keeps_the_published_inode_after_replacement() {
        let path = test_path("save-open");
        let mut original = sample_store();
        original.legs[0].reg = "TEST".into();
        for p in &mut original.legs[0].points {
            p.lat = 40.876466;
            p.lon = -73.524951;
            p.gs_mps = 70.0;
        }
        let mut published = Vec::new();
        for generation in 0..3 {
            let mut store = original.clone();
            store.meta.stats = serde_json::json!({"generation": generation});
            for p in &mut store.legs[0].points {
                p.alt_m += generation as f32;
            }
            let mut file = store.save_open(&path).unwrap();
            assert_eq!(file.stream_position().unwrap(), 0);
            published.push((store, file));
        }
        // Each returned descriptor must outlive replacement of the public name.
        let mut replacement = original.clone();
        replacement.legs.clear();
        replacement.meta.sources = vec!["replacement".into()];
        replacement.save(&path).unwrap();
        assert!(TrackStore::load(&path).unwrap().legs.is_empty());
        for (expected, file) in published {
            let mut legs = Vec::new();
            let meta = TrackStore::read_legs(file, &path, |leg| legs.push(leg)).unwrap();
            assert_eq!(
                serde_json::to_value(&meta).unwrap(),
                serde_json::to_value(&expected.meta).unwrap()
            );
            assert_eq!(legs.len(), expected.legs.len());
            for (got, want) in legs.iter().zip(&expected.legs) {
                assert_eq!(got.key, want.key);
                assert_eq!(got.icao, want.icao);
                assert_eq!(got.reg, want.reg);
                assert_eq!(got.typ, want.typ);
                assert_eq!(got.source, want.source);
                assert_eq!(got.engine, want.engine);
                assert_eq!(got.points, want.points);
            }
        }
    }

    #[test]
    fn streamed_legs_preserve_order_payload_and_the_open_file() {
        use std::io::Seek;
        let mut original = sample_store();
        for p in &mut original.legs[0].points {
            p.lat = 40.876466;
            p.lon = -73.524951;
            p.gs_mps = 70.0;
        }
        original.legs[0].reg = "TEST".into();
        let leg = original.legs[0].clone();
        original.legs = (0..3)
            .map(|i| FlightLeg {
                key: format!("synthetic_{i}"),
                icao: format!("{i:06x}"),
                ..leg.clone()
            })
            .collect();
        let path = test_path("stream");
        original.save(&path).unwrap();
        let mut file = std::fs::File::open(&path).unwrap();
        let mut visited = Vec::new();
        let meta = TrackStore::read_legs(&mut file, &path, |leg| visited.push(leg)).unwrap();
        assert_eq!(
            serde_json::to_value(&meta).unwrap(),
            serde_json::to_value(&original.meta).unwrap()
        );
        assert_eq!(visited.len(), original.legs.len());
        for (got, expected) in visited.iter().zip(&original.legs) {
            assert_eq!(got.key, expected.key);
            assert_eq!(got.icao, expected.icao);
            assert_eq!(got.reg, expected.reg);
            assert_eq!(got.typ, expected.typ);
            assert_eq!(got.source, expected.source);
            assert_eq!(got.engine, expected.engine);
            assert_eq!(got.points, expected.points);
        }
        // A concurrent atomic save changes the name, not the already-open inode. A
        // second pass must read the same dataset whose first-pass summaries it used.
        let mut replacement = original.clone();
        replacement.legs.clear();
        replacement.save(&path).unwrap();
        assert!(TrackStore::load(&path).unwrap().legs.is_empty());
        file.rewind().unwrap();
        let mut selected = Vec::new();
        TrackStore::read_legs(&mut file, &path, |leg| {
            if leg.icao == "000001" {
                selected.push(leg);
            }
        })
        .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].key, original.legs[1].key);
        assert_eq!(selected[0].points, original.legs[1].points);
    }

    #[test]
    fn reading_partial_last_batch_does_not_visit_an_incomplete_leg() {
        let path = test_path("partial-batch");
        let mut store = sample_store();
        let point = store.legs[0].points[0];
        store.legs[0].points = (0..POINTS_PER_BATCH + 1)
            .map(|i| TrackPoint {
                t: i as f64,
                ..point
            })
            .collect();
        store.save(&path).unwrap();
        let loaded = TrackStore::load(&path).unwrap();
        assert_eq!(loaded.legs[0].points.len(), POINTS_PER_BATCH + 1);
        for (i, got) in loaded.legs[0].points.iter().enumerate() {
            assert_eq!(got.t, i as f64);
        }

        // A valid gzip footer can't make up for an incomplete declared point.
        let compressed = std::fs::read(&path).unwrap();
        let mut payload = Vec::new();
        GzDecoder::new(compressed.as_slice())
            .read_to_end(&mut payload)
            .unwrap();
        payload.pop().unwrap();
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&payload).unwrap();
        let truncated = encoder.finish().unwrap();
        let err = TrackStore::read_legs(truncated.as_slice(), &path, |_| {
            panic!("visited an incomplete leg")
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn incomplete_metadata_length_is_rejected_even_after_complete_json() {
        let metadata = serde_json::to_vec(&sample_store().meta).unwrap();
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(MAGIC).unwrap();
        encoder
            .write_all(&((metadata.len() + 1) as u32).to_le_bytes())
            .unwrap();
        encoder.write_all(&metadata).unwrap();
        let bytes = encoder.finish().unwrap();
        let err = TrackStore::read_legs(bytes.as_slice(), Path::new("short.fdtrk"), |_| {
            panic!("visited leg without complete metadata")
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert!(err.to_string().contains("metadata"));
    }

    #[test]
    fn streamed_legs_validate_discarded_payloads_and_footer() {
        let path = test_path("stream-validation");
        sample_store().save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let read = |bytes: &[u8]| TrackStore::read_legs(bytes, &path, |_| {});
        assert!(read(&bytes).is_ok());
        assert!(read(&bytes[..bytes.len() / 2]).is_err());
        for missing in 1..=8 {
            assert!(read(&bytes[..bytes.len() - missing]).is_err());
        }
        let mut corrupt = bytes.clone();
        let crc = corrupt.len() - 8;
        corrupt[crc] ^= 1;
        assert!(read(&corrupt).is_err());
        let mut trailing = bytes.clone();
        trailing.push(0xa5);
        assert!(read(&trailing).is_err());
        let mut second_member = bytes.clone();
        second_member.extend_from_slice(&bytes);
        assert!(read(&second_member).is_err());
    }

    #[test]
    fn load_verifies_gzip_footer_after_declared_records() {
        let path = test_path("footer");
        for empty in [false, true] {
            let mut store = sample_store();
            if empty {
                store.legs.clear();
            }
            store.save(&path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(TrackStore::load(&path).is_ok());
            // All declared records still decompress, but the final CRC32/ISIZE
            // bytes are incomplete or wrong. Both must invalidate the cache.
            for missing in 1..=8 {
                std::fs::write(&path, &bytes[..bytes.len() - missing]).unwrap();
                assert!(
                    TrackStore::load(&path).is_err(),
                    "accepted {missing} missing footer bytes (empty={empty})"
                );
            }
            for offset in 1..=8 {
                let mut corrupt = bytes.clone();
                let i = corrupt.len() - offset;
                corrupt[i] ^= 1;
                std::fs::write(&path, &corrupt).unwrap();
                assert!(
                    TrackStore::load(&path).is_err(),
                    "accepted changed footer byte {offset} (empty={empty})"
                );
            }
            std::fs::write(&path, &bytes).unwrap();
            let restored = TrackStore::load(&path).unwrap();
            assert_eq!(restored.n_points(), store.n_points());
            assert_eq!(restored.legs.len(), store.legs.len());
        }
    }

    #[test]
    fn load_rejects_undeclared_data_inside_gzip() {
        let path = test_path("trailing");
        sample_store().save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut payload = Vec::new();
        GzDecoder::new(bytes.as_slice())
            .read_to_end(&mut payload)
            .unwrap();
        payload.push(0xa5);
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&payload).unwrap();
        std::fs::write(&path, encoder.finish().unwrap()).unwrap();
        let error = TrackStore::load(&path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("trailing track-store data"));
    }

    #[test]
    fn roundtrip() {
        let store = sample_store();
        let path = test_path("roundtrip");
        store.save(&path).unwrap();
        let back = TrackStore::load(&path).unwrap();
        assert_eq!(back.legs.len(), 1);
        assert_eq!(back.legs[0].points.len(), 10);
        assert_eq!(back.legs[0].typ, "PC12");
        assert!(back.legs[0].points[3].gs_mps.is_nan());
        assert_eq!(back.legs[0].points[3].t, 30.0);
        let f = back.filtered(&BBox::new(39.0, -74.0, 41.0, -72.0), 35.0, 45.0);
        assert_eq!(f.legs[0].points.len(), 5); // t=40 plus two neighbours each side
    }

    #[test]
    fn concurrent_saves_publish_only_complete_stores() {
        use std::sync::Barrier;
        use std::sync::atomic::AtomicUsize;

        let path = test_path("concurrent");
        let stores: Vec<_> = (0..5)
            .map(|generation| {
                let mut store = sample_store();
                store.meta.stats = serde_json::json!({"generation": generation});
                let p = store.legs[0].points[0];
                store.legs[0].points = (0..8192 + 512 * generation)
                    .map(|i| TrackPoint {
                        t: i as f64,
                        alt_m: generation as f32,
                        ..p
                    })
                    .collect();
                store
            })
            .collect();
        stores[0].save(&path).unwrap();
        let barrier = Barrier::new(stores.len());
        let running = AtomicUsize::new(stores.len() - 1);
        std::thread::scope(|scope| {
            let writers: Vec<_> = stores[1..]
                .iter()
                .map(|store| {
                    let (path, barrier, running) = (&path, &barrier, &running);
                    scope.spawn(move || {
                        barrier.wait();
                        let result = store.save_open(path);
                        running.fetch_sub(1, Ordering::Release);
                        result.and_then(|file| {
                            let mut points = 0;
                            let meta = TrackStore::read_legs(file, path, |leg| {
                                points += leg.points.len();
                            })?;
                            assert_eq!(meta.stats, store.meta.stats);
                            assert_eq!(points, store.n_points());
                            Ok(())
                        })
                    })
                })
                .collect();
            barrier.wait();
            loop {
                let finished = running.load(Ordering::Acquire) == 0;
                let published = TrackStore::load(&path).unwrap();
                let generation = published.meta.stats["generation"].as_u64().unwrap() as usize;
                assert!(generation < stores.len());
                assert_eq!(published.legs.len(), 1);
                assert_eq!(published.n_points(), 8192 + 512 * generation);
                for (i, p) in published.legs[0].points.iter().enumerate() {
                    assert_eq!(p.t, i as f64);
                    assert_eq!(p.alt_m, generation as f32);
                }
                if finished {
                    break;
                }
            }
            for writer in writers {
                writer.join().unwrap().unwrap();
            }
        });
        // Every successful writer renamed its private staging file away.
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }

    #[test]
    fn staging_collisions_preserve_the_existing_writer() {
        let path = test_path("collision");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let (first, mut writer) = create_staging_file(&path, &AtomicU64::new(0)).unwrap();
        writer.write_all(b"first incomplete store").unwrap();
        // A new process can reuse this PID and restart its counter, leaving the same names.
        let (second, mut other) = create_staging_file(&path, &AtomicU64::new(0)).unwrap();
        other.write_all(b"second incomplete store").unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&first).unwrap(), b"first incomplete store");
        assert_eq!(std::fs::read(&second).unwrap(), b"second incomplete store");
        assert!(
            !path.exists(),
            "a staging file was published before completion"
        );
    }

    #[test]
    fn load_rejects_bytes_after_the_gzip_member() {
        let path = test_path("trailing-compressed");
        for empty in [false, true] {
            let mut store = sample_store();
            if empty {
                store.legs.clear();
            }
            store.save(&path).unwrap();
            let valid = std::fs::read(&path).unwrap();
            let empty_member = GzEncoder::new(Vec::new(), Compression::fast())
                .finish()
                .unwrap();
            for (name, suffix) in [
                ("second-store", valid.clone()),
                ("empty-member", empty_member),
                ("trailing-garbage", vec![0]),
            ] {
                let mut bad = valid.clone();
                bad.extend_from_slice(&suffix);
                std::fs::write(&path, &bad).unwrap();
                let error = TrackStore::load(&path).unwrap_err();
                assert_eq!(
                    error.kind(),
                    io::ErrorKind::InvalidData,
                    "{name}, empty={empty}"
                );
                assert!(error.to_string().contains("trailing track-store data"));
            }
            std::fs::write(&path, &valid).unwrap();
            assert_eq!(
                TrackStore::load(&path).unwrap().n_points(),
                store.n_points()
            );
        }
    }
}
