//! Report model and renderers: Markdown (frankenpandas tables), CSV, and a self-contained
//! HTML page with a Leaflet map (USGS National Map basemaps, OSM fallback).

use crate::geocode::PlaceReport;
use crate::{GeoError, esc};
use fdop_types::CoreBasis;
use frankenpandas::{
    CsvWriteOptions, DataFrame, MarkdownWriteOptions, NullKind, Scalar,
    write_csv_string_with_options, write_markdown_string_with_options,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Interpretation of the reported number, separate from the grade for the location.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RadiusStatus {
    /// Reports predating this field can still be read without inventing a status.
    #[default]
    Unspecified,
    Estimated,
    LowerBound,
    Unresolved,
    Nominal,
    Unavailable,
}

impl RadiusStatus {
    pub fn label(self, metres: f64) -> String {
        match self {
            Self::Estimated => format!("estimated radius {metres:.0} m"),
            Self::LowerBound => format!("radius at least {:.0} m", metres.floor()),
            Self::Unresolved => format!("unresolved radius ({metres:.0} m shown)"),
            Self::Nominal => format!("nominal radius {metres:.0} m (refinement unavailable)"),
            Self::Unspecified => format!("reported radius {metres:.0} m (status unspecified)"),
            Self::Unavailable => "radius unavailable".into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    #[serde(deserialize_with = "report_number")]
    pub lat: f64,
    #[serde(deserialize_with = "report_number")]
    pub lon: f64,
    #[serde(deserialize_with = "report_number")]
    pub radius_m: f64,
    #[serde(default)]
    pub radius_status: RadiusStatus,
    /// How the radius was derived (e.g. "score-surface 2-sigma region + model floor").
    #[serde(default)]
    pub radius_basis: String,
    /// "high" / "medium" / "low".
    #[serde(default)]
    pub confidence: String,
    /// One-line verdict, e.g. "cross-confirmed by 3 events".
    #[serde(default)]
    pub verdict: String,
    /// (gate name, passed, detail)
    #[serde(default)]
    pub gates: Vec<(String, bool, String)>,
}

// Results use JSON null for unavailable measurements and refused answers. Retain the
// in-memory NaN sentinel consumed by the renderers while rejecting other JSON types.
fn report_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(f64::NAN))
}

impl Answer {
    /// A reported candidate with usable coordinates and a finite, nonnegative radius.
    pub fn has_location(&self) -> bool {
        self.confidence != "none"
            && (-90.0..=90.0).contains(&self.lat)
            && (-180.0..=180.0).contains(&self.lon)
            && self.radius_m.is_finite()
            && self.radius_m >= 0.0
    }
}

/// One event explained by one ADS-B flight at a candidate place and clock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchRow {
    pub event: String,
    /// "pair" (drove the search) or "confirmer" (explained afterwards at the locked clock).
    pub role: String,
    /// Track key (`icao_date_leg`).
    pub flight: String,
    #[serde(default)]
    pub reg: String,
    #[serde(default)]
    pub typ: String,
    /// Trace misfit (1 = as good as the event's own straight-line fit).
    pub chi: f64,
    /// Chance-match surprise (nats).
    pub nats: f64,
    /// Captured when the search evaluated this match. Older reports omit it.
    #[serde(default)]
    pub core_basis: CoreBasis,
    pub d_m: f64,
    pub speed_mps: f64,
    pub alt_m: f64,
    /// Clock offset this event alone prefers relative to the joint clock (s).
    #[serde(default)]
    pub dt_free_s: Option<f64>,
    pub cpa_heard_utc: String,
    /// Path-mean sound speed and wind along the flight used for this match (m/s).
    pub c_path: f64,
    pub wind_along: f64,
    pub f0: f64,
    /// Tone after a mid-pass change (prop RPM / power), if the fit found one.
    #[serde(default)]
    pub f0_after: Option<f64>,
}

impl MatchRow {
    /// "N22NY PC12" (registration if known, else the track key; plus the type).
    pub fn aircraft(&self) -> String {
        let id = if self.reg.is_empty() {
            &self.flight
        } else {
            &self.reg
        };
        if self.typ.is_empty() {
            id.clone()
        } else {
            format!("{id} {}", self.typ)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CandidateRow {
    pub rank: usize,
    pub lat: f64,
    pub lon: f64,
    /// Distance from the rank-1 candidate (km).
    pub km_from_top: f64,
    /// Evidence (nats): sum of the matches' chance-match surprise minus unheard-pass penalties.
    pub evidence_nats: f64,
    pub n_explained: usize,
    /// Tonal aircraft that passed much closer while recording and left no detection.
    #[serde(default)]
    pub unheard: usize,
    pub recording_start_utc: String,
    pub matches: Vec<MatchRow>,
}

/// Per-event chance-match calibration.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CalibRow {
    pub event: String,
    /// (flight, place, clock) hypotheses passing the event's gates over the region.
    pub hypotheses: usize,
    pub gate_nats: f64,
    #[serde(deserialize_with = "report_number")]
    pub chi_null_p05: f64,
    #[serde(deserialize_with = "report_number")]
    pub chi_null_median: f64,
    pub n_null: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EventRow {
    pub id: String,
    /// Recording-clock time of the delayed closest approach (s).
    pub t_rec: f64,
    pub f0: f64,
    pub v: f64,
    pub d: f64,
    #[serde(deserialize_with = "report_number")]
    pub rmse: f64,
    #[serde(default)]
    pub quality: String,
    /// What the answer explains this event with (empty if nothing).
    #[serde(default)]
    pub matched: String,
    #[serde(default)]
    pub figure: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Heatmap {
    pub lats: Vec<f64>,
    pub lons: Vec<f64>,
    /// scores[i][j] at (lats[i], lons[j]); NaN / null = not scored.
    #[serde(deserialize_with = "heatmap_scores")]
    pub scores: Vec<Vec<f64>>,
}

fn heatmap_scores<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Vec<f64>>, D::Error> {
    Ok(Vec::<Vec<Option<f64>>>::deserialize(d)?
        .into_iter()
        .map(|row| row.into_iter().map(|cell| cell.unwrap_or(f64::NAN)).collect())
        .collect())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportInput {
    pub tool: String,
    pub version: String,
    pub created_utc: String,
    pub input_file: String,
    /// Human description of the date range, e.g. "2026-09-08".
    pub dates: String,
    /// Region label as parsed, e.g. "New York".
    pub region: String,
    pub answer: Answer,
    #[serde(default)]
    pub place: Option<PlaceReport>,
    #[serde(default)]
    pub candidates: Vec<CandidateRow>,
    #[serde(default)]
    pub events: Vec<EventRow>,
    #[serde(default)]
    pub calibration: Vec<CalibRow>,
    /// Atmosphere model used (source and path-mean values).
    #[serde(default)]
    pub atmosphere: String,
    #[serde(default)]
    pub funnel: serde_json::Value,
    #[serde(default)]
    pub margin: serde_json::Value,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub heatmap: Option<Heatmap>,
    /// (caption, path relative to the report directory)
    #[serde(default)]
    pub figures: Vec<(String, String)>,
    #[serde(default)]
    pub timings: serde_json::Value,
    #[serde(default)]
    pub extra: serde_json::Value,
}

impl ReportInput {
    fn adopted_curve(&self) -> bool {
        self.extra.pointer("/curve_match/call").and_then(serde_json::Value::as_str) == Some("Adopts")
    }

    fn candidate_headings(&self) -> (&'static str, &'static str) {
        if self.adopted_curve() {
            ("Matches at the leading trace candidate", "Ranked trace candidates")
        } else if self.answer.confidence == "low" {
            ("Matches at the unconfirmed trace candidate", "Ranked trace candidates")
        } else {
            ("Winning matches", "Ranked candidates")
        }
    }

    // Older curve answers mixed trace-specific checks into answer.gates. Only move those
    // historical checks. The archive completeness gate applies to the reported location too.
    fn legacy_trace_gate(&self, gate: &str) -> bool {
        self.adopted_curve()
            && self.extra["discarded_trace"].is_null()
            && matches!(
                gate,
                "core matches" | "clock lock" | "margin" | "no unheard close pass"
                    | "radius" | "measurement line" | "decoy clocks"
            )
    }

    fn answer_gates(&self) -> impl Iterator<Item = &(String, bool, String)> {
        self.answer.gates.iter().filter(|(gate, _, _)| !self.legacy_trace_gate(gate))
    }

    fn discarded_trace(&self) -> std::borrow::Cow<'_, serde_json::Value> {
        let saved = &self.extra["discarded_trace"];
        if self.adopted_curve() && saved.is_null() {
            let old: Vec<_> = self.answer.gates.iter()
                .filter(|(gate, _, _)| self.legacy_trace_gate(gate))
                .collect();
            if !old.is_empty() {
                return std::borrow::Cow::Owned(serde_json::json!({"gates": old}));
            }
        }
        std::borrow::Cow::Borrowed(saved)
    }

    fn diagnostics<'a>(&'a self, discarded: &'a serde_json::Value) -> [(&'static str, &'a serde_json::Value); 4] {
        let (funnel, margin) = if self.adopted_curve() {
            ("Trace search funnel", "Trace search margin")
        } else {
            ("Funnel", "Margin")
        };
        [
            ("Discarded trace candidate", discarded),
            (funnel, &self.funnel),
            (margin, &self.margin),
            ("Timings", &self.timings),
        ]
    }
}

/// Earlier core-gate descriptions attributed every core to calibrated trace evidence.
fn gate_detail<'a>(gate: &str, detail: &'a str) -> std::borrow::Cow<'a, str> {
    const LEGACY: &str = ", trace beats chance by >= 2 nats):";
    if gate == "core matches" && detail.contains(LEGACY) {
        detail.replacen(LEGACY, "; individual core evidence sources were unrecorded):", 1).into()
    } else {
        detail.into()
    }
}

fn f(v: f64, prec: usize) -> String {
    if v.is_finite() {
        format!("{v:.prec$}")
    } else {
        "–".into()
    }
}

fn fo(v: Option<f64>, prec: usize) -> String {
    v.map_or_else(|| "–".into(), |x| f(x, prec))
}

fn num(v: f64) -> Scalar {
    if v.is_finite() {
        Scalar::Float64(v)
    } else {
        Scalar::Null(NullKind::NaN)
    }
}

fn numo(v: Option<f64>) -> Scalar {
    v.map_or(Scalar::Null(NullKind::Null), num)
}

fn txt(s: &str) -> Scalar {
    Scalar::Utf8(s.to_string())
}

fn frame(cols: Vec<(&str, Vec<Scalar>)>) -> Result<DataFrame, GeoError> {
    let order: Vec<&str> = cols.iter().map(|(n, _)| *n).collect();
    DataFrame::from_dict(&order, cols)
        .map_err(|e| GeoError::Data(format!("frankenpandas frame: {e}")))
}

/// Candidate table with display formatting (all text cells) for Markdown/HTML.
pub fn candidates_display_frame(inp: &ReportInput) -> Result<DataFrame, GeoError> {
    let c = &inp.candidates;
    let col =
        |g: &dyn Fn(&CandidateRow) -> String| c.iter().map(|r| txt(&g(r))).collect::<Vec<_>>();
    frame(vec![
        ("rank", col(&|r| r.rank.to_string())),
        ("lat", col(&|r| f(r.lat, 6))),
        ("lon", col(&|r| f(r.lon, 6))),
        ("km from #1", col(&|r| f(r.km_from_top, 1))),
        ("evidence (nats)", col(&|r| f(r.evidence_nats, 1))),
        ("events", col(&|r| r.n_explained.to_string())),
        (
            "flights (event aircraft chi)",
            col(&|r| flights_summary(&r.matches)),
        ),
        ("unheard", col(&|r| r.unheard.to_string())),
        (
            "recording start (UTC)",
            col(&|r| r.recording_start_utc.clone()),
        ),
    ])
}

/// "e15 N22NY PC12 1.16; e16 N93CQ B350 11.9 (confirmer)".
pub fn flights_summary(m: &[MatchRow]) -> String {
    m.iter()
        .map(|x| {
            format!(
                "{} {} {}{}",
                x.event,
                x.aircraft(),
                f(x.chi, 2),
                if x.role == "confirmer" {
                    " (confirmer)"
                } else {
                    ""
                }
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The winning candidate's matches, one row per event.
pub fn matches_display_frame(inp: &ReportInput) -> Result<DataFrame, GeoError> {
    let m: &[MatchRow] = inp.candidates.first().map_or(&[], |c| &c.matches);
    let col = |g: &dyn Fn(&MatchRow) -> String| m.iter().map(|r| txt(&g(r))).collect::<Vec<_>>();
    frame(vec![
        ("event", col(&|r| r.event.clone())),
        ("role", col(&|r| r.role.clone())),
        ("aircraft", col(&|r| r.aircraft())),
        ("track", col(&|r| r.flight.clone())),
        ("chi", col(&|r| f(r.chi, 2))),
        ("nats", col(&|r| f(r.nats, 1))),
        ("core evidence", col(&|r| r.core_basis.label().into())),
        ("CPA dist (m)", col(&|r| f(r.d_m, 0))),
        ("speed (m/s)", col(&|r| f(r.speed_mps, 1))),
        ("alt MSL (m)", col(&|r| f(r.alt_m, 0))),
        ("own clock (s)", col(&|r| fo(r.dt_free_s, 1))),
        ("CPA heard (UTC)", col(&|r| r.cpa_heard_utc.clone())),
        ("c path (m/s)", col(&|r| f(r.c_path, 1))),
        ("wind along (m/s)", col(&|r| f(r.wind_along, 1))),
        (
            "f0 (Hz)",
            col(&|r| match r.f0_after {
                Some(b) => format!("{} -> {}", f(r.f0, 1), f(b, 1)),
                None => f(r.f0, 2),
            }),
        ),
    ])
}

pub fn calibration_display_frame(inp: &ReportInput) -> Result<DataFrame, GeoError> {
    let c = &inp.calibration;
    let col = |g: &dyn Fn(&CalibRow) -> String| c.iter().map(|r| txt(&g(r))).collect::<Vec<_>>();
    frame(vec![
        ("event", col(&|r| r.event.clone())),
        ("hypotheses", col(&|r| r.hypotheses.to_string())),
        ("gate (nats)", col(&|r| f(r.gate_nats, 1))),
        ("null chi p05", col(&|r| f(r.chi_null_p05, 2))),
        ("null chi median", col(&|r| f(r.chi_null_median, 2))),
        ("null samples", col(&|r| r.n_null.to_string())),
    ])
}

/// Numeric candidate table (CSV / machine use): one row per (candidate, matched event).
pub fn candidates_frame(inp: &ReportInput) -> Result<DataFrame, GeoError> {
    let rows: Vec<(&CandidateRow, &MatchRow)> = inp
        .candidates
        .iter()
        .flat_map(|c| c.matches.iter().map(move |m| (c, m)))
        .collect();
    let n = |g: &dyn Fn(&CandidateRow, &MatchRow) -> Scalar| {
        rows.iter().map(|(c, m)| g(c, m)).collect::<Vec<_>>()
    };
    // Rows always describe the trace search, including when the reported location
    // comes from an independent curve match and none of these rows supports it.
    let answer_source = if inp.answer.confidence == "none" {
        "none"
    } else if inp.adopted_curve() {
        "curve_match"
    } else {
        match inp.extra.get("curve_match") {
            Some(serde_json::Value::Null) => "trace_search",
            Some(curve)
                if matches!(
                    curve["call"].as_str(),
                    Some("Silent" | "Agrees" | "Confirms" | "Conflicts" | "Unsupported")
                ) => "trace_search",
            _ => "unspecified",
        }
    };
    let trace_comparison = match inp.funnel["truncated"].as_array() {
        Some(cuts) if cuts.is_empty() => "no_recorded_cut",
        Some(_) => "truncated",
        None => "unspecified",
    };
    frame(vec![
        ("rank", n(&|c, _| Scalar::Int64(c.rank as i64))),
        ("lat", n(&|c, _| num(c.lat))),
        ("lon", n(&|c, _| num(c.lon))),
        ("km_from_top", n(&|c, _| num(c.km_from_top))),
        ("evidence_nats", n(&|c, _| num(c.evidence_nats))),
        (
            "n_explained",
            n(&|c, _| Scalar::Int64(c.n_explained as i64)),
        ),
        ("unheard", n(&|c, _| Scalar::Int64(c.unheard as i64))),
        (
            "recording_start_utc",
            n(&|c, _| txt(&c.recording_start_utc)),
        ),
        ("event", n(&|_, m| txt(&m.event))),
        ("role", n(&|_, m| txt(&m.role))),
        ("flight", n(&|_, m| txt(&m.flight))),
        ("reg", n(&|_, m| txt(&m.reg))),
        ("type", n(&|_, m| txt(&m.typ))),
        ("chi", n(&|_, m| num(m.chi))),
        ("nats", n(&|_, m| num(m.nats))),
        ("d_m", n(&|_, m| num(m.d_m))),
        ("speed_mps", n(&|_, m| num(m.speed_mps))),
        ("alt_m", n(&|_, m| num(m.alt_m))),
        ("dt_free_s", n(&|_, m| numo(m.dt_free_s))),
        ("cpa_heard_utc", n(&|_, m| txt(&m.cpa_heard_utc))),
        ("c_path", n(&|_, m| num(m.c_path))),
        ("wind_along", n(&|_, m| num(m.wind_along))),
        ("f0", n(&|_, m| num(m.f0))),
        ("f0_after", n(&|_, m| numo(m.f0_after))),
        ("core_basis", n(&|_, m| txt(m.core_basis.label()))),
        ("answer_source", n(&|_, _| txt(answer_source))),
        ("answer_confidence", n(&|_, _| txt(&inp.answer.confidence))),
        ("trace_comparison", n(&|_, _| txt(trace_comparison))),
    ])
}

const CANDIDATES_CSV_HEADER: &str = "rank,lat,lon,km_from_top,evidence_nats,n_explained,unheard,recording_start_utc,event,role,flight,reg,type,chi,nats,d_m,speed_mps,alt_m,dt_free_s,cpa_heard_utc,c_path,wind_along,f0,f0_after,core_basis,answer_source,answer_confidence,trace_comparison\n";

pub fn events_display_frame(inp: &ReportInput) -> Result<DataFrame, GeoError> {
    let e = &inp.events;
    let col = |g: &dyn Fn(&EventRow) -> String| e.iter().map(|r| txt(&g(r))).collect::<Vec<_>>();
    frame(vec![
        ("event", col(&|r| r.id.clone())),
        ("t_rec (s)", col(&|r| f(r.t_rec, 2))),
        ("f0 (Hz)", col(&|r| f(r.f0, 2))),
        ("v (m/s)", col(&|r| f(r.v, 1))),
        ("d (m)", col(&|r| f(r.d, 0))),
        ("rmse (Hz)", col(&|r| f(r.rmse, 2))),
        ("quality", col(&|r| r.quality.clone())),
        (
            "explained by",
            col(&|r| {
                if r.matched.is_empty() {
                    "–".into()
                } else {
                    r.matched.clone()
                }
            }),
        ),
    ])
}

fn md_table(df: &DataFrame) -> Result<String, GeoError> {
    let opts = MarkdownWriteOptions {
        include_index: false,
        na_rep: "–".into(),
        index_label: None,
    };
    write_markdown_string_with_options(df, &opts)
        .map_err(|e| GeoError::Data(format!("markdown table: {e}")))
}

/// Write the numeric candidate table as CSV (frankenpandas writer).
pub fn write_candidates_csv(inp: &ReportInput, path: &Path) -> Result<(), GeoError> {
    let df = candidates_frame(inp)?;
    let opts = CsvWriteOptions {
        include_index: false,
        ..CsvWriteOptions::default()
    };
    let s = if inp.candidates.iter().all(|c| c.matches.is_empty()) {
        CANDIDATES_CSV_HEADER.to_string()
    } else {
        write_csv_string_with_options(&df, &opts)
            .map_err(|e| GeoError::Data(format!("csv: {e}")))?
    };
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, s)?;
    Ok(())
}

/// Markdown report.
pub fn render_markdown(inp: &ReportInput) -> String {
    let a = &inp.answer;
    let mut o = String::new();
    o.push_str(&format!(
        "# Doppler geolocation report: {}\n\n",
        if inp.input_file.is_empty() {
            "recording"
        } else {
            &inp.input_file
        }
    ));
    if let Some(p) = &inp.place {
        o.push_str(&format!("**{}**\n\n", p.headline));
    }
    o.push_str(&format!(
        "- **Location:** {}\n- **Confidence:** {}\n- **Verdict:** {}\n",
        if a.has_location() {
            format!("{:.6}, {:.6} ({})", a.lat, a.lon, a.radius_status.label(a.radius_m))
        } else {
            "No location found".into()
        },
        if a.confidence.is_empty() {
            "–"
        } else {
            &a.confidence
        },
        if a.verdict.is_empty() {
            "–"
        } else {
            &a.verdict
        }
    ));
    if !a.radius_basis.is_empty() {
        o.push_str(&format!("- **Radius basis:** {}\n", a.radius_basis));
    }
    o.push_str(&format!(
        "- **Search:** region {}; dates {}\n- **Generated:** {} by {} {}\n",
        inp.region, inp.dates, inp.created_utc, inp.tool, inp.version
    ));
    if a.has_location() {
        o.push_str(&format!(
            "- **Maps:** [OpenStreetMap](https://www.openstreetmap.org/?mlat={lat:.6}&mlon={lon:.6}#map=16/{lat:.6}/{lon:.6}) · \
             [USGS National Map](https://apps.nationalmap.gov/viewer/?center={lon:.6},{lat:.6}&level=15)\n\n",
            lat = a.lat,
            lon = a.lon
        ));
    } else {
        o.push('\n');
    }
    if let Some(p) = &inp.place {
        o.push_str("## Place\n\n");
        let row = |k: &str, v: &Option<String>| {
            v.as_ref()
                .map(|x| format!("- {k}: {x}\n"))
                .unwrap_or_default()
        };
        o.push_str(&row(
            "Place",
            &p.place
                .as_ref()
                .map(|x| format!("{x} ({})", p.place_kind.clone().unwrap_or_default())),
        ));
        o.push_str(&row("Town / county subdivision", &p.county_subdivision));
        o.push_str(&row("County", &p.county));
        o.push_str(&row("State", &p.state));
        if let Some(z) = &p.zip {
            o.push_str(&format!("- ZIP (ZCTA): {z} [{}]\n", p.zip_source));
        }
        o.push_str(&format!("- Source: {}\n", p.source));
        if !p.nearest_places.is_empty() {
            o.push_str("- Nearest places: ");
            let v: Vec<String> = p
                .nearest_places
                .iter()
                .map(|n| {
                    format!(
                        "{} {} (answer {:.1} km {} of its centre)",
                        n.name,
                        n.kind,
                        n.distance_m / 1000.0,
                        n.compass
                    )
                })
                .collect();
            o.push_str(&v.join("; "));
            o.push('\n');
        }
        for n in &p.notes {
            o.push_str(&format!("- Note: {n}\n"));
        }
        o.push('\n');
    }
    let mut answer_gates = inp.answer_gates().peekable();
    if answer_gates.peek().is_some() {
        o.push_str("## Gates\n\n| gate | result | detail |\n|---|---|---|\n");
        for (g, ok, d) in answer_gates {
            o.push_str(&format!(
                "| {g} | {} | {} |\n",
                if *ok { "pass" } else { "FAIL" },
                gate_detail(g, d).replace('|', "\\|")
            ));
        }
        o.push('\n');
    }
    let mut section = |title: &str, note: &str, empty: bool, df: Result<DataFrame, GeoError>| {
        o.push_str(&format!("## {title}\n\n"));
        if !note.is_empty() {
            o.push_str(note);
            o.push_str("\n\n");
        }
        if empty {
            o.push_str("_none_\n\n");
            return;
        }
        match df.and_then(|d| md_table(&d)) {
            Ok(t) => {
                o.push_str(&t);
                o.push_str("\n\n");
            }
            Err(e) => o.push_str(&format!("_table unavailable: {e}_\n\n")),
        }
    };
    let (matches_heading, candidates_heading) = inp.candidate_headings();
    let no_matches = inp.candidates.first().is_none_or(|c| c.matches.is_empty());
    section(
        matches_heading,
        MATCHES_NOTE,
        no_matches,
        matches_display_frame(inp),
    );
    section(
        candidates_heading,
        "",
        inp.candidates.is_empty(),
        candidates_display_frame(inp),
    );
    section(
        "Events",
        "",
        inp.events.is_empty(),
        events_display_frame(inp),
    );
    section(
        "Chance-match calibration",
        CALIB_NOTE,
        inp.calibration.is_empty(),
        calibration_display_frame(inp),
    );
    if !inp.atmosphere.is_empty() {
        o.push_str(&format!("## Atmosphere\n\n{}\n\n", inp.atmosphere));
    }
    let discarded = inp.discarded_trace();
    for (label, v) in inp.diagnostics(&discarded) {
        if !v.is_null() {
            o.push_str(&format!(
                "## {label}\n\n```json\n{}\n```\n\n",
                serde_json::to_string_pretty(v).unwrap_or_default()
            ));
        }
    }
    if !inp.warnings.is_empty() {
        o.push_str("## Warnings\n\n");
        for w in &inp.warnings {
            o.push_str(&format!("- {w}\n"));
        }
        o.push('\n');
    }
    if !inp.figures.is_empty() {
        o.push_str("## Figures\n\n");
        for (cap, path) in &inp.figures {
            o.push_str(&format!("![{cap}]({path})\n\n*{cap}*\n\n"));
        }
    }
    o.push_str(ATTRIBUTION_MD);
    o
}

const MATCHES_NOTE: &str = "chi = trace misfit (1 = as good as the event's own straight-line fit); nats = how surprising a \
match this good would be by chance; own clock = the recording-clock shift this event alone would prefer (near 0 = locked).";

const CALIB_NOTE: &str = "How often a random flight, place and clock passes each event's gates (gate nats) and how well such \
chance matches fit the trace (null chi). A match scores more nats the further its chi is below the null.";

const ATTRIBUTION_MD: &str = "---\nData: aircraft tracks © adsb.lol contributors (ODbL 1.0); basemaps USGS The National Map \
(public domain) and © OpenStreetMap contributors; places and ZCTAs US Census Bureau (Gazetteer, Geocoder); terrain AWS Terrain \
Tiles (Mapzen terrarium). The location is a cluster centre with an uncertainty radius, never a street address.\n";

const LEAFLET_CSS: &str = "https://unpkg.com/leaflet@1.9.4/dist/leaflet.css";
const LEAFLET_CSS_SRI: &str = "sha256-p4NxAoJBhIIN+hmNHrzRCf9tD/miZyoHS5obTRR9BMY=";
const LEAFLET_JS: &str = "https://unpkg.com/leaflet@1.9.4/dist/leaflet.js";
const LEAFLET_JS_SRI: &str = "sha256-20nQCchB9co0qIjJZRGuk2/Z9VM+kNiyxNV1lvTlZBo=";

fn html_table(df: Result<DataFrame, GeoError>) -> String {
    match df.and_then(|d| md_table(&d)) {
        Ok(md) => md_to_html_table(&md),
        Err(e) => format!("<p><em>table unavailable: {}</em></p>", esc(&e.to_string())),
    }
}

/// Convert a pipe Markdown table (as written by frankenpandas) into an HTML table.
fn md_to_html_table(md: &str) -> String {
    let mut rows = md.lines().filter(|l| l.trim_start().starts_with('|'));
    let cells = |l: &str| -> Vec<String> {
        let t = l.trim().trim_start_matches('|').trim_end_matches('|');
        t.split('|').map(|c| esc(c.trim())).collect()
    };
    let mut o = String::from("<table>\n<thead><tr>");
    if let Some(h) = rows.next() {
        for c in cells(h) {
            o.push_str(&format!("<th>{c}</th>"));
        }
    }
    o.push_str("</tr></thead>\n<tbody>\n");
    for l in rows {
        if l.contains("---") && l.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
            continue;
        }
        o.push_str("<tr>");
        for c in cells(l) {
            o.push_str(&format!("<td>{c}</td>"));
        }
        o.push_str("</tr>\n");
    }
    o.push_str("</tbody></table>\n");
    o
}

/// Write `report.html` (Leaflet map + tables + figures) into `out_dir`; returns its path.
pub fn render_html(inp: &ReportInput, out_dir: &Path) -> Result<PathBuf, GeoError> {
    std::fs::create_dir_all(out_dir)?;
    let a = &inp.answer;
    let title = if a.has_location() {
        inp.place.as_ref().map_or_else(
            || format!("{:.5}, {:.5}", a.lat, a.lon),
            |p| p.headline.clone(),
        )
    } else {
        "No location found".into()
    };
    let cands: Vec<serde_json::Value> = inp
        .candidates
        .iter()
        .take(20)
        .map(|c| {
            serde_json::json!({"rank": c.rank, "lat": c.lat, "lon": c.lon, "flights": flights_summary(&c.matches),
                               "evidence": if c.evidence_nats.is_finite() { c.evidence_nats } else { 0.0 }})
        })
        .collect();
    let heat = inp.heatmap.as_ref().map(heat_cells).unwrap_or_default();
    let data = serde_json::json!({
        "lat": a.lat, "lon": a.lon, "radius": a.radius_m, "radius_label": a.radius_status.label(a.radius_m), "title": title,
        "candidates": cands, "heat": heat, "curve_answer": inp.adopted_curve(),
    });
    let mut gates = String::new();
    let mut answer_gates = inp.answer_gates().peekable();
    if answer_gates.peek().is_some() {
        gates.push_str("<h2>Gates</h2><table><thead><tr><th>gate</th><th>result</th><th>detail</th></tr></thead><tbody>");
        for (g, ok, d) in answer_gates {
            gates.push_str(&format!(
                "<tr><td>{}</td><td class=\"{}\">{}</td><td>{}</td></tr>",
                esc(g),
                if *ok { "pass" } else { "fail" },
                if *ok { "pass" } else { "FAIL" },
                esc(&gate_detail(g, d))
            ));
        }
        gates.push_str("</tbody></table>");
    }
    let mut place = String::new();
    if let Some(p) = &inp.place {
        place.push_str("<h2>Place</h2><ul>");
        let mut li = |k: &str, v: Option<String>| {
            if let Some(v) = v {
                place.push_str(&format!("<li><b>{}</b>: {}</li>", esc(k), esc(&v)));
            }
        };
        li(
            "Place",
            p.place
                .as_ref()
                .map(|x| format!("{x} ({})", p.place_kind.clone().unwrap_or_default())),
        );
        li("Town / county subdivision", p.county_subdivision.clone());
        li("County", p.county.clone());
        li("State", p.state.clone());
        li(
            "ZIP (ZCTA)",
            p.zip.as_ref().map(|z| format!("{z} [{}]", p.zip_source)),
        );
        li("Source", Some(p.source.clone()));
        if !p.nearest_places.is_empty() {
            li(
                "Nearest places",
                Some(
                    p.nearest_places
                        .iter()
                        .map(|n| {
                            format!(
                                "{} {} (answer {:.1} km {} of its centre)",
                                n.name,
                                n.kind,
                                n.distance_m / 1000.0,
                                n.compass
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("; "),
                ),
            );
        }
        for n in &p.notes {
            li("Note", Some(n.clone()));
        }
        place.push_str("</ul>");
    }
    let mut local_map = String::new();
    let mut figs = String::new();
    for (cap, path) in &inp.figures {
        let figure = format!(
            "<figure><a href=\"./{p}\"><img src=\"./{p}\" alt=\"{c}\" loading=\"lazy\"></a><figcaption>{c}</figcaption></figure>",
            p = esc(path),
            c = esc(cap)
        );
        if path == "map.png" {
            local_map = figure;
        } else {
            if figs.is_empty() {
                figs.push_str("<h2>Figures</h2>");
            }
            figs.push_str(&figure);
        }
    }
    let mut warn = String::new();
    if !inp.warnings.is_empty() {
        warn.push_str("<h2>Warnings</h2><ul class=\"warn\">");
        for w in &inp.warnings {
            warn.push_str(&format!("<li>{}</li>", esc(w)));
        }
        warn.push_str("</ul>");
    }
    let mut jsonblocks = String::new();
    let discarded = inp.discarded_trace();
    for (label, v) in inp.diagnostics(&discarded) {
        if !v.is_null() {
            jsonblocks.push_str(&format!(
                "<details><summary>{label}</summary><pre>{}</pre></details>",
                esc(&serde_json::to_string_pretty(v).unwrap_or_default())
            ));
        }
    }
    let cand_html = if inp.candidates.is_empty() {
        "<p><em>none</em></p>".to_string()
    } else {
        html_table(candidates_display_frame(inp))
    };
    let ev_html = if inp.events.is_empty() {
        "<p><em>none</em></p>".to_string()
    } else {
        html_table(events_display_frame(inp))
    };
    let match_html = if inp.candidates.first().is_none_or(|c| c.matches.is_empty()) {
        "<p><em>none</em></p>".to_string()
    } else {
        format!(
            "<p class=\"note\">{}</p>{}",
            esc(MATCHES_NOTE),
            html_table(matches_display_frame(inp))
        )
    };
    let calib_html = if inp.calibration.is_empty() {
        String::new()
    } else {
        format!(
            "<h2>Chance-match calibration</h2><p class=\"note\">{}</p><div class=\"scroll\">{}</div>",
            esc(CALIB_NOTE),
            html_table(calibration_display_frame(inp))
        )
    };
    let atmo_html = if inp.atmosphere.is_empty() {
        String::new()
    } else {
        format!("<h2>Atmosphere</h2><p>{}</p>", esc(&inp.atmosphere))
    };
    // Keep report strings out of HTML's script-tag parsing states, including comments.
    let data_js = serde_json::to_string(&data)
        .unwrap_or_else(|_| "{}".into())
        .replace('<', "\\u003c");
    let map = if a.has_location() {
        format!(
            r##"<section aria-label="Map">
{local_map}
<p><button type="button" id="load-map" disabled>Load online interactive map</button>
Loading contacts unpkg for Leaflet and requests tiles covering the displayed area from the selected map provider.</p>
<iframe id="online-map" title="Interactive map of the estimated area" sandbox="allow-scripts" referrerpolicy="no-referrer" hidden></iframe>
</section>
<template id="map-content">
<meta name="referrer" content="no-referrer">
<link rel="stylesheet" href="{css}" integrity="{css_sri}" crossorigin="">
<script src="{js}" integrity="{js_sri}" crossorigin=""></script>
<style>html, body, #map {{ height: 100%; margin: 0; }}</style>
<div id="map">If the online map is unavailable, the estimate and radius are in the report.</div>
<script>
if (window.L) {{
document.getElementById('map').textContent = '';
const D = {data_js};
const topo = L.tileLayer('https://basemap.nationalmap.gov/arcgis/rest/services/USGSTopo/MapServer/tile/{{z}}/{{y}}/{{x}}',
  {{maxZoom: 19, maxNativeZoom: 16, attribution: 'USGS The National Map'}});
const imagery = L.tileLayer('https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer/tile/{{z}}/{{y}}/{{x}}',
  {{maxZoom: 19, maxNativeZoom: 16, attribution: 'USGS The National Map'}});
const osm = L.tileLayer('https://tile.openstreetmap.org/{{z}}/{{x}}/{{y}}.png',
  {{maxZoom: 19, attribution: '&copy; OpenStreetMap contributors'}});
const map = L.map('map', {{layers: [topo]}});
const overlays = {{}};
if (D.heat && D.heat.length) {{
  const g = L.layerGroup();
  for (const c of D.heat) {{
    L.rectangle([[c[0], c[1]], [c[2], c[3]]], {{stroke: false, fillColor: c[4], fillOpacity: 0.45, interactive: false}}).addTo(g);
  }}
  g.addTo(map); overlays['Score heat map'] = g;
}}
const cg = L.layerGroup();
for (const c of D.candidates) {{
  const label = document.createElement('span');
  label.textContent = (D.curve_answer ? 'Trace candidate #' : '#') + c.rank + ' ' + c.flights + ' (evidence ' + c.evidence.toFixed(1) + ' nats)';
  L.circleMarker([c.lat, c.lon], {{radius: c.rank === 1 ? 6 : 4, color: '#1f4e9e', weight: 1, fillOpacity: 0.8}})
    .bindTooltip(label).addTo(cg);
}}
if (!D.curve_answer) cg.addTo(map);
overlays[D.curve_answer ? 'Trace candidates (separate search)' : 'Candidates'] = cg;
const circle = L.circle([D.lat, D.lon], {{radius: D.radius, color: '#d7191c', weight: 3, fill: false}}).addTo(map);
const popup = document.createElement('span');
popup.textContent = D.title + ' · ' + D.lat.toFixed(6) + ', ' + D.lon.toFixed(6) + ' · ' + D.radius_label;
L.marker([D.lat, D.lon]).bindPopup(popup).addTo(map);
overlays[D.radius_label] = circle;
L.control.layers({{'USGS Topo': topo, 'USGS Imagery': imagery, 'OpenStreetMap': osm}}, overlays).addTo(map);
L.control.scale({{imperial: true, metric: true}}).addTo(map);
map.fitBounds(circle.getBounds().pad(1.5));
}}
</script>
</template>
<script>
const loadMap = document.getElementById('load-map');
loadMap.disabled = false;
loadMap.addEventListener('click', () => {{
  const frame = document.getElementById('online-map');
  frame.srcdoc = '<!doctype html>' + document.getElementById('map-content').innerHTML;
  frame.hidden = false;
  loadMap.hidden = true;
}}, {{once: true}});
</script>"##,
            css = LEAFLET_CSS,
            css_sri = LEAFLET_CSS_SRI,
            js = LEAFLET_JS,
            js_sri = LEAFLET_JS_SRI,
        )
    } else {
        String::new()
    };
    let location = if a.has_location() {
        format!(
            "{:.6}, {:.6} &nbsp;{} &nbsp;·&nbsp; ",
            a.lat, a.lon, a.radius_status.label(a.radius_m)
        )
    } else {
        String::new()
    };
    let (matches_heading, candidates_heading) = inp.candidate_headings();
    let html = format!(
        r##"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title_e} — Doppler geolocation</title>
<style>
 body {{ font: 15px/1.45 -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif; margin: 0; color: #1b1f24; }}
 header {{ padding: 14px 20px; background: #0f2a3d; color: #fff; }}
 header h1 {{ margin: 0 0 4px; font-size: 21px; }}
 header .sub {{ opacity: .85; font-size: 14px; }}
 main {{ padding: 0 20px 30px; max-width: 1400px; }}
 #online-map {{ width: 100%; height: 560px; margin: 16px 0; border: 1px solid #c8d0d8; border-radius: 6px; }}
 table {{ border-collapse: collapse; font-size: 13px; margin: 8px 0 18px; }}
 th, td {{ border: 1px solid #d5dbe1; padding: 4px 7px; text-align: left; white-space: nowrap; }}
 th {{ background: #eef2f6; }}
 td.pass {{ color: #11723a; font-weight: 600; }} td.fail {{ color: #b3261e; font-weight: 700; }}
 .kv b {{ display: inline-block; min-width: 110px; }}
 figure {{ margin: 12px 0; }} figure img {{ max-width: 100%; border: 1px solid #d5dbe1; }}
 figcaption {{ font-size: 13px; color: #555; }}
 .warn li {{ color: #8a4b00; }}
 .scroll {{ overflow-x: auto; }}
 .note {{ font-size: 13px; color: #555; max-width: 1000px; }}
 footer {{ font-size: 12px; color: #666; padding: 12px 20px; border-top: 1px solid #e3e7eb; }}
</style></head>
<body>
<header><h1>{title_e}</h1>
<div class="sub">{location}confidence: {conf} &nbsp;·&nbsp; {verdict}</div></header>
<main>
{map}
<div class="kv"><p><b>Recording</b> {file}<br><b>Dates</b> {dates}<br><b>Region</b> {region}<br><b>Radius basis</b> {basis}<br><b>Generated</b> {created} by {tool} {version}</p></div>
{gates}
{place}
<h2>{matches_heading}</h2><div class="scroll">{match_html}</div>
<h2>{candidates_heading}</h2><div class="scroll">{cand_html}</div>
<h2>Events</h2><div class="scroll">{ev_html}</div>
{calib_html}
{atmo_html}
{warn}
{figs}
{jsonblocks}
</main>
<footer>Aircraft tracks © adsb.lol contributors (ODbL 1.0) · Basemaps: USGS The National Map (public domain), © OpenStreetMap contributors · Places / ZCTAs: US Census Bureau · Terrain: AWS Terrain Tiles.
The answer is a cluster centre with an uncertainty radius, not a street address.</footer>
</body></html>
"##,
        title_e = esc(&title),
        conf = esc(if a.confidence.is_empty() {
            "–"
        } else {
            &a.confidence
        }),
        verdict = esc(&a.verdict),
        file = esc(&inp.input_file),
        dates = esc(&inp.dates),
        region = esc(&inp.region),
        basis = esc(&a.radius_basis),
        created = esc(&inp.created_utc),
        tool = esc(&inp.tool),
        version = esc(&inp.version),
    );
    let path = out_dir.join("report.html");
    std::fs::write(&path, html)?;
    Ok(path)
}

/// Heat-map cells as [south, west, north, east, colour] for finite scores.
fn heat_cells(h: &Heatmap) -> Vec<serde_json::Value> {
    let finite: Vec<f64> = h
        .scores
        .iter()
        .flatten()
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    if finite.is_empty() || h.lats.is_empty() || h.lons.is_empty() {
        return Vec::new();
    }
    let lo = finite.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = finite.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (hi - lo).max(1e-12);
    let half = |v: &[f64], i: usize| -> f64 {
        if v.len() < 2 {
            0.0001
        } else if i + 1 < v.len() {
            (v[i + 1] - v[i]).abs() / 2.0
        } else {
            (v[i] - v[i - 1]).abs() / 2.0
        }
    };
    let mut out = Vec::new();
    for (i, row) in h.scores.iter().enumerate().take(h.lats.len()) {
        for (j, &s) in row.iter().enumerate().take(h.lons.len()) {
            if !s.is_finite() {
                continue;
            }
            let t = (s - lo) / span;
            if t < 0.15 {
                continue; // keep the map readable: only the upper part of the surface
            }
            let (dl, dn) = (half(&h.lats, i), half(&h.lons, j));
            out.push(serde_json::json!([
                h.lats[i] - dl,
                h.lons[j] - dn,
                h.lats[i] + dl,
                h.lons[j] + dn,
                ramp(t)
            ]));
        }
    }
    out
}

/// Perceptual-ish blue -> yellow -> red ramp for t in [0, 1].
pub fn ramp(t: f64) -> String {
    let t = t.clamp(0.0, 1.0);
    let stops = [
        (0.0, (49, 54, 149)),
        (0.35, (69, 117, 180)),
        (0.6, (254, 224, 144)),
        (0.8, (253, 174, 97)),
        (1.0, (215, 25, 28)),
    ];
    for w in stops.windows(2) {
        let ((t0, c0), (t1, c1)) = (w[0], w[1]);
        if t <= t1 {
            let u = (t - t0) / (t1 - t0);
            let mix =
                |a: i32, b: i32| (f64::from(a) + (f64::from(b) - f64::from(a)) * u).round() as i32;
            return format!(
                "#{:02x}{:02x}{:02x}",
                mix(c0.0, c1.0),
                mix(c0.1, c1.1),
                mix(c0.2, c1.2)
            );
        }
    }
    "#d7191c".into()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample() -> ReportInput {
        ReportInput {
            tool: "fdop".into(),
            version: "0.1.0".into(),
            created_utc: "2026-11-03T08:00:00Z".into(),
            input_file: "ref_raw.m4a".into(),
            dates: "2026-09-08".into(),
            region: "New York".into(),
            answer: Answer {
                lat: 40.876466,
                lon: -73.524951,
                radius_m: 300.0,
                radius_basis: "score surface".into(),
                radius_status: RadiusStatus::Estimated,
                confidence: "high".into(),
                verdict: "cross-confirmed".into(),
                gates: vec![
                    ("G-lock".into(), true, "lock 0.95".into()),
                    ("G-margin".into(), false, "ratio 0.85 | > 0.8".into()),
                ],
            },
            place: Some(PlaceReport {
                headline: "Oyster Bay, NY 11771 (Nassau County)".into(),
                lat: 40.876466,
                lon: -73.524951,
                place: Some("Oyster Bay".into()),
                place_kind: Some("CDP".into()),
                zip: Some("11771".into()),
                zip_source: "census-api".into(),
                source: "census-api".into(),
                ..Default::default()
            }),
            candidates: vec![
                CandidateRow {
                    rank: 1,
                    lat: 40.8765,
                    lon: -73.525,
                    km_from_top: 0.0,
                    evidence_nats: 37.7,
                    n_explained: 2,
                    unheard: 0,
                    recording_start_utc: "2026-09-08T20:17:29Z".into(),
                    matches: vec![
                        MatchRow {
                            event: "e15".into(),
                            role: "pair".into(),
                            flight: "a1b2c3_0".into(),
                            reg: "N22NY".into(),
                            typ: "PC12".into(),
                            chi: 1.16,
                            nats: 18.7,
                            core_basis: CoreBasis::EmpiricalTrace,
                            d_m: 6117.0,
                            speed_mps: 136.9,
                            alt_m: 5557.0,
                            dt_free_s: Some(0.0),
                            cpa_heard_utc: "2026-09-08T20:53:25Z".into(),
                            c_path: 337.0,
                            wind_along: 2.0,
                            f0: 112.7,
                            f0_after: None,
                        },
                        MatchRow {
                            event: "e16".into(),
                            role: "confirmer".into(),
                            flight: "d4e5f6_0".into(),
                            typ: "B350".into(),
                            chi: 11.9,
                            nats: 8.6,
                            dt_free_s: None,
                            ..Default::default()
                        },
                    ],
                },
                CandidateRow {
                    rank: 2,
                    lat: 40.9,
                    lon: -73.4,
                    km_from_top: 11.2,
                    evidence_nats: 13.0,
                    n_explained: 1,
                    recording_start_utc: "2026-09-08T20:00:00Z".into(),
                    matches: vec![MatchRow {
                        event: "e1".into(),
                        role: "pair".into(),
                        flight: "aaaaaa_0".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            calibration: vec![CalibRow {
                event: "e15".into(),
                hypotheses: 3_389_347,
                gate_nats: 6.2,
                chi_null_p05: 9.1,
                chi_null_median: 31.0,
                n_null: 400,
            }],
            atmosphere: "standard atmosphere 15 C".into(),
            events: vec![EventRow {
                id: "e1".into(),
                t_rec: 5755.94,
                f0: 112.69,
                v: 136.9,
                d: 6117.0,
                rmse: 0.4,
                quality: "good".into(),
                matched: "N22NY PC12".into(),
                figure: None,
            }],
            funnel: serde_json::json!({"offset_pairs": 10}),
            margin: serde_json::json!({"ratio_top2": 0.63}),
            warnings: vec!["test warning <b>".into()],
            heatmap: Some(Heatmap {
                lats: vec![40.876, 40.8765, 40.877],
                lons: vec![-73.5255, -73.525, -73.5245],
                scores: vec![
                    vec![1.0, 2.0, 1.0],
                    vec![2.0, 5.0, f64::NAN],
                    vec![1.0, 2.0, 1.0],
                ],
            }),
            figures: vec![("event 1".into(), "e1.png".into())],
            timings: serde_json::json!({"total_s": 12.0}),
            extra: serde_json::Value::Null,
        }
    }

    #[test]
    fn markdown_has_tables() {
        let md = render_markdown(&sample());
        assert!(md.contains("Oyster Bay, NY 11771 (Nassau County)"));
        assert!(md.contains("40.876466, -73.524951"));
        assert!(md.contains("| rank |"), "{md}");
        assert!(
            md.contains("e15 N22NY PC12 1.16; e16 d4e5f6_0 B350 11.90 (confirmer)"),
            "{md}"
        );
        assert!(md.contains("## Winning matches"));
        assert!(
            md.contains("| e15 | pair | N22NY PC12 | a1b2c3_0 |"),
            "{md}"
        );
        assert!(md.contains("## Chance-match calibration"));
        assert!(md.contains("standard atmosphere 15 C"));
        assert!(md.contains("| e1 |"));
        assert!(md.contains("ratio 0.85 \\| > 0.8"));
        assert!(md.contains("![event 1](e1.png)"));
    }

    #[test]
    fn adopted_curve_keeps_trace_evidence_separate_in_both_reports() {
        let dir = std::env::temp_dir().join(format!("fdop-geo-curve-answer-{}", std::process::id()));
        let mut input = sample();
        input.place = None;
        input.heatmap = None;
        input.answer.lat = 0.0;
        input.answer.lon = 0.0;
        input.answer.confidence = "low".into();
        input.answer.verdict = "curve-flight at the curve location".into();
        input.answer.gates = vec![("curve match".into(), true, "curve gate at the answer".into())];
        input.extra = serde_json::json!({
            "curve_match": {"call": "Adopts"},
            "discarded_trace": {"gates": [["margin", false, "trace-only failure"]]}
        });
        let md = render_markdown(&input);
        let html = std::fs::read_to_string(render_html(&input, &dir).unwrap()).unwrap();
        for report in [&md, &html] {
            assert!(report.contains("0.000000, 0.000000"));
            assert!(report.contains("curve gate at the answer"));
            assert!(report.contains("Discarded trace candidate"));
            assert!(report.contains("trace-only failure"));
            assert!(report.contains("Matches at the leading trace candidate"));
            assert!(report.contains("Ranked trace candidates"));
            assert!(report.contains("N22NY"));
            assert!(!report.contains("Winning matches"));
        }
        assert!(html.contains(r#""curve_answer":true"#));
        assert!(html.contains("if (!D.curve_answer) cg.addTo(map)"));
        assert!(html.contains("Trace candidates (separate search)"));

        // Preserve the attribution when rendering an older result.json with mixed gates.
        input.answer.gates.push(("margin".into(), false, "old trace margin".into()));
        input.extra.as_object_mut().unwrap().remove("discarded_trace");
        input.candidates.clear();
        input.answer.gates.push(("ADS-B archive completeness".into(), false, "archive cut".into()));
        let legacy = render_markdown(&input);
        let (answer, diagnostics) = legacy.split_once("## Discarded trace candidate").unwrap();
        assert!(!answer.contains("old trace margin"));
        assert!(answer.contains("| ADS-B archive completeness | FAIL | archive cut |"));
        assert!(diagnostics.contains("old trace margin"));
        assert!(!diagnostics.contains("archive cut"));
    }

    #[test]
    fn adopted_curve_reports_the_failed_archive_gate_at_the_answer() {
        let dir = std::env::temp_dir().join(format!("fdop-geo-curve-archive-{}", std::process::id()));
        let mut input = sample();
        input.answer.confidence = "low".into();
        input.answer.gates = vec![
            ("curve match".into(), true, "curve evidence".into()),
            ("ADS-B archive completeness".into(), false, "missing recording starts".into()),
        ];
        input.extra = serde_json::json!({
            "curve_match": {"call": "Adopts"},
            "discarded_trace": {"gates": [["margin", false, "trace-only failure"]]}
        });
        for displaced_trace in [true, false] {
            if !displaced_trace {
                input.candidates.clear();
                input.extra.as_object_mut().unwrap().remove("discarded_trace");
            }
            let md = render_markdown(&input);
            let html = std::fs::read_to_string(render_html(&input, &dir).unwrap()).unwrap();
            assert!(md.contains("| ADS-B archive completeness | FAIL | missing recording starts |"));
            assert!(html.contains(r#"ADS-B archive completeness</td><td class="fail">FAIL</td><td>missing recording starts"#));
            for report in [md, html] {
                assert_eq!(report.contains("Discarded trace candidate"), displaced_trace);
                assert_eq!(report.contains("trace-only failure"), displaced_trace);
            }
        }
    }

    #[test]
    fn saved_report_round_trips_unmeasured_values_without_accepting_bad_data() {
        let mut input = sample(); // Includes an unscored cell amid finite heatmap values.
        input.events[0].rmse = f64::NAN;
        input.calibration[0].n_null = 0;
        input.calibration[0].chi_null_p05 = f64::NAN;
        input.calibration[0].chi_null_median = f64::NAN;
        let saved = serde_json::to_value(&input).unwrap();
        let restored: ReportInput = serde_json::from_value(saved.clone()).unwrap();
        let grid = restored.heatmap.as_ref().unwrap();
        assert!(grid.scores[1][2].is_nan());
        assert_eq!(grid.scores[1][1], 5.0);
        assert!(restored.events[0].rmse.is_nan());
        assert!(restored.calibration[0].chi_null_p05.is_nan());
        assert!(restored.calibration[0].chi_null_median.is_nan());
        assert_eq!(serde_json::to_value(&restored).unwrap(), saved);
        assert_eq!(render_markdown(&restored), render_markdown(&input));

        for (pointer, bad) in [
            ("/heatmap/scores/1/2", serde_json::json!("unavailable")),
            ("/heatmap/scores/1", serde_json::Value::Null),
            ("/heatmap/lats/1", serde_json::Value::Null),
            ("/events/0/rmse", serde_json::json!(false)),
            ("/calibration/0/chi_null_p05", serde_json::json!("NaN")),
            ("/calibration/0/chi_null_median", serde_json::json!({})),
        ] {
            let mut broken = saved.clone();
            *broken.pointer_mut(pointer).unwrap() = bad;
            assert!(serde_json::from_value::<ReportInput>(broken).is_err(), "{pointer}");
        }
        let mut missing = saved;
        missing["events"][0].as_object_mut().unwrap().remove("rmse");
        assert!(serde_json::from_value::<ReportInput>(missing).is_err());
    }

    #[test]
    fn recorded_core_basis_survives_reports_and_legacy_matches_stay_unspecified() {
        let mut input = sample();
        input.candidates[0].matches[0].core_basis = CoreBasis::SmallNullFit;
        let row = &input.candidates[0].matches[0];
        let mut old = serde_json::to_value(row).unwrap();
        assert_eq!(old["core_basis"], "small_null_fit");
        old.as_object_mut().unwrap().remove("core_basis");
        let restored: MatchRow = serde_json::from_value(old).unwrap();
        assert_eq!(restored.core_basis, CoreBasis::Unspecified);
        input.candidates[0].matches[1] = restored;
        input.answer.gates = vec![(
            "core matches".into(), true,
            "2 of 2 matches locate the observer (chi <= 4, own clock within 4 s, trace beats chance by >= 2 nats): e1 trace 0.0 nats (core)".into(),
        )];
        let dir = std::env::temp_dir().join(format!("fdop-core-basis-{}", std::process::id()));
        let html = std::fs::read_to_string(render_html(&input, &dir).unwrap()).unwrap();
        let md = render_markdown(&input);
        for report in [&html, &md] {
            assert!(report.contains("individual core evidence sources were unrecorded"));
            assert!(report.contains("e1 trace 0.0 nats (core)"));
        }
        let csv_path = dir.join("candidates.csv");
        write_candidates_csv(&input, &csv_path).unwrap();
        let csv = std::fs::read_to_string(csv_path).unwrap();
        for output in [&html, &md, &csv] {
            assert!(output.contains(CoreBasis::SmallNullFit.label()));
            assert!(output.contains(CoreBasis::Unspecified.label()));
        }
    }

    #[test]
    fn radius_status_reaches_json_report_headlines_and_map_popups() {
        let dir = std::env::temp_dir().join(format!("fdop-geo-radius-{}", std::process::id()));
        let mut input = sample();
        input.answer.radius_m = 300.8;
        for (status, json_status, label) in [
            (
                RadiusStatus::Estimated,
                "estimated",
                "estimated radius 301 m",
            ),
            (
                RadiusStatus::LowerBound,
                "lower_bound",
                "radius at least 300 m",
            ),
            (
                RadiusStatus::Unresolved,
                "unresolved",
                "unresolved radius (301 m shown)",
            ),
            (
                RadiusStatus::Nominal,
                "nominal",
                "nominal radius 301 m (refinement unavailable)",
            ),
        ] {
            input.answer.radius_status = status;
            let answer = serde_json::to_value(&input.answer).unwrap();
            assert_eq!(answer["radius_status"], json_status);
            assert_eq!(answer["radius_m"], 300.8);
            assert!(render_markdown(&input).contains(label));
            let html = std::fs::read_to_string(render_html(&input, &dir).unwrap()).unwrap();
            assert!(html.split("</header>").next().unwrap().contains(label));
            assert!(html.contains(&format!(r#""radius_label":"{label}""#)));
        }
        let mut legacy = serde_json::to_value(&input.answer).unwrap();
        legacy.as_object_mut().unwrap().remove("radius_status");
        let restored: Answer = serde_json::from_value(legacy).unwrap();
        assert_eq!(restored.radius_status, RadiusStatus::Unspecified);
    }

    #[test]
    fn html_keeps_online_map_resources_inert_until_requested() {
        let dir = std::env::temp_dir().join(format!("fdop-geo-html-{}", std::process::id()));
        let mut input = sample();
        input
            .figures
            .push(("Estimated area".into(), "map.png".into()));
        let p = render_html(&input, &dir).unwrap();
        let h = std::fs::read_to_string(p).unwrap();
        assert!(h.contains("L.circle([D.lat, D.lon]"));
        assert!(h.contains("\"lat\":40.876466"));
        assert!(h.contains("basemap.nationalmap.gov"));
        assert!(h.contains("test warning &lt;b&gt;"));
        assert!(h.contains("<th>rank</th>"));
        let (before, template) = h.split_once("<template id=\"map-content\">").unwrap();
        let (inert, after) = template.split_once("</template>").unwrap();
        for active in [before, after] {
            assert!(!active.contains("https://"));
        }
        assert!(before.contains("src=\"./map.png\""));
        assert!(inert.contains(LEAFLET_JS_SRI));
        assert!(after.contains("loadMap.addEventListener('click'"));
        assert!(after.contains("frame.srcdoc ="));
    }

    #[test]
    fn refusal_reports_explain_why_without_offering_a_map() {
        let mut input = sample();
        input.place = None;
        input.candidates.clear();
        input.answer = Answer {
            lat: f64::NAN,
            lon: f64::NAN,
            radius_m: f64::NAN,
            confidence: "none".into(),
            radius_status: RadiusStatus::Unavailable,
            verdict: "need two usable flyovers".into(),
            ..Default::default()
        };
        let mut answer = serde_json::to_value(&input.answer).unwrap();
        assert!(answer["radius_m"].is_null());
        assert_eq!(answer["radius_status"], "unavailable");
        assert!(
            !serde_json::from_value::<Answer>(answer.clone())
                .unwrap()
                .has_location()
        );
        answer.as_object_mut().unwrap().remove("radius_status");
        assert!(
            !serde_json::from_value::<Answer>(answer)
                .unwrap()
                .has_location()
        );
        let dir = std::env::temp_dir().join(format!("fdop-geo-refusal-{}", std::process::id()));
        let html = std::fs::read_to_string(render_html(&input, &dir).unwrap()).unwrap();
        let markdown = render_markdown(&input);
        for report in [&html, &markdown] {
            assert!(report.contains("No location found"));
            assert!(report.contains("need two usable flyovers"));
            assert!(!report.contains("NaN"));
        }
        assert!(!html.contains("load-map"));
        assert!(!markdown.contains("mlat="));
    }

    #[test]
    fn candidate_csv_keeps_the_reported_answer_and_trace_comparison_distinct() {
        let dir = std::env::temp_dir().join(format!("fdop-geo-csv-evidence-{}", std::process::id()));
        let path = dir.join("candidates.csv");
        let mut input = sample();
        let cases = [
            ("high", "Silent", serde_json::json!([]), "trace_search,high,no_recorded_cut"),
            ("high", "Agrees", serde_json::json!([]), "trace_search,high,no_recorded_cut"),
            ("low", "Adopts", serde_json::json!(["fine budget"]), "curve_match,low,truncated"),
            ("low", "Conflicts", serde_json::json!([]), "trace_search,low,no_recorded_cut"),
            ("medium", "Confirms", serde_json::Value::Null, "trace_search,medium,unspecified"),
        ];
        for (grade, call, cuts, expected) in cases {
            input.answer.confidence = grade.into();
            input.extra = serde_json::json!({"curve_match": {"call": call}});
            input.funnel = serde_json::json!({"truncated": cuts});
            write_candidates_csv(&input, &path).unwrap();
            let csv = std::fs::read_to_string(&path).unwrap();
            let mut lines = csv.lines();
            assert_eq!(lines.next(), Some(CANDIDATES_CSV_HEADER.trim_end()));
            let rows: Vec<_> = lines.collect();
            assert_eq!(rows.len(), 3);
            assert!(rows.iter().all(|row| row.ends_with(expected)), "{csv}");
        }
        input.answer.confidence = "low".into();
        input.extra = serde_json::Value::Null;
        input.funnel = serde_json::Value::Null;
        write_candidates_csv(&input, &path).unwrap();
        let legacy = std::fs::read_to_string(&path).unwrap();
        assert!(legacy.lines().skip(1).all(|row| row.ends_with("unspecified,low,unspecified")));
        let markdown = render_markdown(&input);
        let html = std::fs::read_to_string(render_html(&input, &dir).unwrap()).unwrap();
        for report in [markdown, html] {
            assert!(report.contains("Matches at the unconfirmed trace candidate"));
            assert!(!report.contains("Winning matches"));
        }
    }

    #[test]
    fn csv_roundtrips_header() {
        let dir = std::env::temp_dir().join(format!("fdop-geo-csv-{}", std::process::id()));
        let p = dir.join("candidates.csv");
        write_candidates_csv(&sample(), &p).unwrap();
        let s = std::fs::read_to_string(&p).unwrap();
        assert!(s.starts_with("rank,lat,lon,km_from_top"), "{s}");
        assert_eq!(s.lines().count(), 4, "{s}");
        let empty = ReportInput::default();
        write_candidates_csv(&empty, &p).unwrap();
        let h = std::fs::read_to_string(&p).unwrap();
        let df_cols = candidates_frame(&sample()).unwrap().column_names().len();
        assert_eq!(
            h.trim_end().split(',').count(),
            df_cols,
            "empty-CSV header matches the frame"
        );
    }

    #[test]
    fn heat_cells_skip_nan_and_low() {
        let cells = heat_cells(sample().heatmap.as_ref().unwrap());
        assert!(!cells.is_empty() && cells.len() < 9);
        assert_eq!(ramp(1.0), "#d7191c");
    }
}
