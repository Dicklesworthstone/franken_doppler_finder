//! Ridge tracing of a Doppler curve on a row-normalised spectrogram (port of the oracle's
//! `_ridge_peak` / `ridge_trace`): integrate dB along a short line of the current slope, then
//! peak-pick with a robust z-score gate; follow the ridge both ways from each seed.

use crate::spectro::{Spec, median_f64};
use serde::Serialize;

#[derive(Clone, Copy, Debug)]
pub struct TraceParams {
    /// Half-width (Hz) of the search band around the predicted frequency.
    pub band: f64,
    pub min_snr: f64,
    pub min_z: f64,
    /// Stop after this many seconds without an accepted point.
    pub stop_s: f64,
    /// Initial noise reference half-width (Hz); default 4 * band. An observed
    /// steep continuation or independently corroborated seed may extend it within
    /// the spectrum to exclude its lobe.
    pub noise_band: Option<f64>,
    pub slope_pts: usize,
    /// Integration half-length along the ridge (s).
    pub integ_s: f64,
}

impl Default for TraceParams {
    fn default() -> Self {
        Self {
            band: 6.0,
            min_snr: 3.0,
            min_z: 4.0,
            stop_s: 1.5,
            noise_band: None,
            slope_pts: 30,
            integ_s: 3.0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Trace {
    pub t: Vec<f64>,
    pub f: Vec<f64>,
    pub snr: Vec<f64>,
}

impl Trace {
    pub fn len(&self) -> usize {
        self.t.len()
    }
    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }
    pub fn span(&self) -> f64 {
        if self.t.len() < 2 {
            0.0
        } else {
            self.t[self.t.len() - 1] - self.t[0]
        }
    }
    pub fn write_csv(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut s = String::from("t_rec,f_hz,snr_db\n");
        for i in 0..self.t.len() {
            s.push_str(&format!(
                "{:.3},{:.4},{:.2}\n",
                self.t[i], self.f[i], self.snr[i]
            ));
        }
        std::fs::write(path, s)
    }
}

/// Integrate one slope once, retaining whether its selected peak qualifies as an observed
/// in-band ridge. An unqualified strongest bin can preserve a seed direction, but not a point.
#[allow(clippy::too_many_arguments)]
fn ridge_profile(
    spec: &Spec,
    j: usize,
    f_pred: f64,
    slope: f64,
    band: f64,
    noise_band: f64,
    half: usize,
    choice: PeakChoice,
) -> Option<ProfilePeak> {
    let tj = spec.t[j];
    profile_peak(
        spec,
        j,
        f_pred,
        |t| slope * (t - tj),
        band,
        band,
        noise_band,
        half,
        choice,
        None,
    )
}

/// Original strongest-bin reading, retained as a test oracle for eligible winners and the
/// no-qualified-slope seed fallback.
#[cfg(test)]
fn ridge_peak(
    spec: &Spec,
    j: usize,
    f_pred: f64,
    slope: f64,
    band: f64,
    noise_band: f64,
    half: usize,
) -> Option<(f64, f64, f64)> {
    ridge_profile(
        spec,
        j,
        f_pred,
        slope,
        band,
        noise_band,
        half,
        PeakChoice::Strongest,
    )
    .map(|peak| peak.values)
}

/// A model-guided trace follows the nearest qualifying local peak, so a louder nearby
/// aircraft does not take over the trace merely by entering the same search band. A peak
/// qualifies only if it also stands `min_snr` clear of any stronger bin, so ripple on a smeared
/// ridge is not taken for a ridge of its own. `along(t)` is the curve's frequency at time `t`
/// relative to `f_pred`: near the CPA of a close pass the ridge leaves any straight line within
/// the integration length, and a tangent would smear it away where it is steepest.
/// If provided, `background` contains the row offsets removed from `spec`; they restore the
/// local spectral shape for frequency interpolation only, after normalised peak qualification.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn guided_ridge_peak(
    spec: &Spec,
    j: usize,
    f_pred: f64,
    along: impl Fn(f64) -> f64,
    band: f64,
    noise_band: f64,
    half: usize,
    min_snr: f64,
    min_z: f64,
    background: Option<&[f32]>,
) -> Option<(f64, f64, f64)> {
    guided_ridge_peak_with_exclusion(
        spec, j, f_pred, along, band, band, noise_band, half, min_snr, min_z, background, band,
    )
}

/// Exclude the signal's full spectral lobe from the noise reference. `band` bounds
/// normalised peak selection and its local raw interpolation; `position_band`
/// separately bounds the measured frequency after that interpolation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn guided_ridge_peak_with_exclusion(
    spec: &Spec,
    j: usize,
    f_pred: f64,
    along: impl Fn(f64) -> f64,
    band: f64,
    noise_exclusion: f64,
    noise_band: f64,
    half: usize,
    min_snr: f64,
    min_z: f64,
    background: Option<&[f32]>,
    position_band: f64,
) -> Option<(f64, f64, f64)> {
    profile_peak(
        spec,
        j,
        f_pred,
        along,
        band,
        noise_exclusion,
        noise_band,
        half,
        PeakChoice::NearestQualified {
            min_snr,
            min_z,
            position_band,
            require_raw_fallback: false,
        },
        background,
    )
    .map(|peak| peak.values)
}

/// Qualify the ridge on the normalised profile, but require a local raw spectral vertex
/// for its measured frequency. A long tonal asymptote can contaminate the row median and
/// leave a displaced normalised peak with no raw maximum in its three-bin neighbourhood.
/// Such a peak is useful for tracing, but cannot supply an unbiased frequency to the fit.
/// Only already-qualified normalised peaks can supply an alternative local vertex; there is
/// no search for another raw peak and no change to the normalised qualification.
#[allow(clippy::too_many_arguments)]
pub(crate) fn guided_raw_ridge_peak(
    spec: &Spec,
    j: usize,
    f_pred: f64,
    along: impl Fn(f64) -> f64,
    band: f64,
    noise_exclusion: f64,
    noise_band: f64,
    half: usize,
    min_snr: f64,
    min_z: f64,
    background: &[f32],
    position_band: f64,
) -> Option<(f64, f64, f64)> {
    profile_peak(
        spec,
        j,
        f_pred,
        along,
        band,
        noise_exclusion,
        noise_band,
        half,
        PeakChoice::NearestQualified {
            min_snr,
            min_z,
            position_band,
            require_raw_fallback: true,
        },
        Some(background),
    )
    .filter(|peak| peak.local_raw_vertex)
    .map(|peak| peak.values)
}

struct ProfilePeak {
    values: (f64, f64, f64),
    local_raw_vertex: bool,
    qualified: bool,
}

enum PeakChoice {
    #[cfg(test)]
    Strongest,
    StrongestQualified {
        min_snr: f64,
        min_z: f64,
    },
    NearestQualified {
        min_snr: f64,
        min_z: f64,
        position_band: f64,
        require_raw_fallback: bool,
    },
}

/// How far `prof[k]` stands above the shallower valley between it and a stronger bin. The
/// strongest bin has no such valley, so it is unlimited. Non-finite bins are skipped.
fn clearance(prof: &[f64], k: usize) -> f64 {
    let drop_to_stronger = |bins: &mut dyn Iterator<Item = &f64>| {
        let mut low = prof[k];
        for &v in bins {
            if v > prof[k] {
                return prof[k] - low;
            }
            if v < low {
                low = v;
            }
        }
        f64::INFINITY
    };
    drop_to_stronger(&mut prof[..k].iter().rev()).min(drop_to_stronger(&mut prof[k + 1..].iter()))
}

#[allow(clippy::too_many_arguments)]
fn profile_peak(
    spec: &Spec,
    j: usize,
    f_pred: f64,
    along: impl Fn(f64) -> f64,
    band: f64,
    noise_exclusion: f64,
    noise_band: f64,
    half: usize,
    choice: PeakChoice,
    background: Option<&[f32]>,
) -> Option<ProfilePeak> {
    let df = spec.df();
    let n_off = ((2.0 * noise_band + 0.5 * df) / df).floor() as usize + 1;
    let nt = spec.nt();
    // Every frequency offset uses the same integration times. Prepare their grid
    // coordinates once, retaining the original fractional weights and edge duplication.
    let path: Vec<_> = (0..=2 * half)
        .map(|k| {
            let k = (j as i64 + k as i64 - half as i64).clamp(0, nt as i64 - 1) as usize;
            (spec.time_sampler(spec.t[k]), along(spec.t[k]))
        })
        .collect();
    let need = 3usize.max(path.len() / 3);
    let mut prof = vec![f64::NAN; n_off];
    let mut offs = vec![0.0; n_off];
    for (o, (pv, ov)) in prof.iter_mut().zip(offs.iter_mut()).enumerate() {
        let off = -noise_band + o as f64 * df;
        *ov = off;
        let (mut sum, mut cnt) = (0.0f64, 0usize);
        for &(sampler, shift) in &path {
            if let Some(v) = sampler.and_then(|s| s.sample(f_pred + off + shift)) {
                sum += v as f64;
                cnt += 1;
            }
        }
        if cnt >= need {
            *pv = sum / cnt as f64;
        }
    }
    let good = prof.iter().filter(|v| v.is_finite()).count();
    if good < 10 {
        return None;
    }
    let mut kin: Option<usize> = None;
    let (mut n_in, mut noise) = (0usize, Vec::new());
    for o in 0..n_off {
        if !prof[o].is_finite() {
            continue;
        }
        if offs[o].abs() <= band {
            n_in += 1;
            if kin.is_none_or(|k| prof[o] > prof[k]) {
                kin = Some(o);
            }
        }
        if offs[o].abs() > noise_exclusion {
            noise.push(prof[o]);
        }
    }
    if n_in < 3 || noise.len() < 6 {
        return None;
    }
    let med = median_f64(&mut noise.clone());
    let mut dev: Vec<f64> = noise.iter().map(|x| (x - med).abs()).collect();
    let mad = 1.4826 * median_f64(&mut dev) + 1e-6;
    let peak_frequency = |k: usize| {
        let mut fhat = f_pred + offs[k];
        if k > 0 && k + 1 < n_off && prof[k - 1].is_finite() && prof[k + 1].is_finite() {
            let (a, b, cc) = (prof[k - 1], prof[k], prof[k + 1]);
            let den = a - 2.0 * b + cc;
            if den < 0.0 {
                fhat += 0.5 * (a - cc) / den * df;
            }
        }
        fhat
    };
    let qualifies = |k: usize, min_snr: f64, min_z: f64| {
        // Check the full profile, including the bins just outside the search band:
        // an increasing shoulder at the band edge is not an observed ridge peak.
        prof[k].is_finite()
            && prof[k - 1].is_finite()
            && prof[k + 1].is_finite()
            && prof[k] >= prof[k - 1]
            && prof[k] >= prof[k + 1]
            && (prof[k] > prof[k - 1] || prof[k] > prof[k + 1])
            && offs[k].abs() <= band
            && prof[k] - med >= min_snr
            && (prof[k] - med) / mad >= min_z
            && (peak_frequency(k) - f_pred).abs() <= band
            && clearance(&prof, k) >= min_snr
    };
    let position_gate = match &choice {
        PeakChoice::NearestQualified {
            min_snr,
            min_z,
            position_band,
            require_raw_fallback,
        } => Some((*min_snr, *min_z, *position_band, *require_raw_fallback)),
        _ => None,
    };
    let (mut k, qualified) = match choice {
        #[cfg(test)]
        PeakChoice::Strongest => (kin?, false),
        PeakChoice::StrongestQualified { min_snr, min_z } => {
            // The original winner is already strongest with the earliest-bin tie rule.
            // Keep an eligible one exactly, and scan alternatives only for an invalid peak.
            let peak = kin
                .filter(|&k| k > 0 && k + 1 < n_off && qualifies(k, min_snr, min_z))
                .or_else(|| {
                    (1..n_off - 1)
                        .filter(|&k| qualifies(k, min_snr, min_z))
                        .max_by(|&a, &b| prof[a].total_cmp(&prof[b]).then(b.cmp(&a)))
                });
            // Keep the original fallback only for choosing a seed direction. Its
            // SNR/z may be high even when it is an out-of-band tone's shoulder.
            (peak.or(kin)?, peak.is_some())
        }
        PeakChoice::NearestQualified { min_snr, min_z, .. } => (
            (1..n_off - 1)
                .filter(|&k| qualifies(k, min_snr, min_z))
                .min_by(|&a, &b| {
                    (peak_frequency(a) - f_pred)
                        .abs()
                        .total_cmp(&(peak_frequency(b) - f_pred).abs())
                        .then_with(|| prof[b].total_cmp(&prof[a]))
                        .then(a.cmp(&b))
                })?,
            true,
        ),
    };
    let measured_peak = |k: usize| {
        let mut fhat = peak_frequency(k);
        let mut local_raw_vertex = false;
        if let Some(background) = background.filter(|offsets| offsets.len() == spec.nf())
            && k > 0
            && k + 1 < n_off
        {
            // Normalisation selects the ridge above persistent hum, but its frequency-dependent
            // subtraction tilts the local peak. Restore only the three bins used for metrology,
            // after every normalised qualification gate, whose SNR/z stay on the normalised
            // profile. There is deliberately no climb to a raw maximum further out: on real
            // recordings it moved distances away from the ADS-B truth and raised wrong-date
            // evidence (CHANGELOG, "Restore only the three-bin correction").
            let raw = |o: usize| {
                let (mut sum, mut count) = (0.0, 0usize);
                for &(sampler, shift) in &path {
                    let fq = f_pred + offs[o] + shift;
                    if let Some(value) = sampler.and_then(|s| s.sample(fq)) {
                        let fi = ((fq - spec.f[0]) / df).min(spec.nf() as f64 - 1.000_001);
                        let row = fi as usize;
                        let weight = fi - row as f64;
                        let offset = background[row] as f64 * (1.0 - weight)
                            + background[row + 1] as f64 * weight;
                        sum += value as f64 + offset;
                        count += 1;
                    }
                }
                (count >= need).then_some(sum / count as f64)
            };
            // A raw maximum on a basin-boundary bin can still have its interpolated vertex
            // inside the basin; the whole [k - 1, k + 1] neighbourhood belongs to the selected
            // peak. A concave vertex within one bin and inside the band is a local correction.
            if let (Some(a), Some(b), Some(c)) = (raw(k - 1), raw(k), raw(k + 1)) {
                let curvature = a - 2.0 * b + c;
                let offset = 0.5 * (a - c) / curvature;
                if curvature < 0.0
                    && offset.is_finite()
                    && offset.abs() <= 1.0
                    && (offs[k] + offset * df).abs() <= band
                {
                    fhat = f_pred + offs[k] + offset * df;
                    local_raw_vertex = true;
                }
            }
        }
        (fhat, local_raw_vertex)
    };
    let (mut fhat, mut local_raw_vertex) = measured_peak(k);
    if let Some((min_snr, min_z, position_band, require_raw_fallback)) = position_gate
        && ((fhat - f_pred).abs() > position_band
            || (require_raw_fallback && !local_raw_vertex))
    {
        // The noise exclusion may span a whole spectral lobe while the actual
        // position tolerance is narrower. Restoring a local raw vertex can move
        // the nearest normalised peak outside that tolerance, or calibration can
        // require a local raw vertex that this peak does not have. Keep every valid
        // original winner exactly; otherwise consider only already-qualified
        // normalised peaks, with the same three-bin raw interpolation per peak.
        let (next, measured) = (1..n_off - 1)
            .filter(|&i| i != k && qualifies(i, min_snr, min_z))
            .map(|i| (i, measured_peak(i)))
            .filter(|(_, (f, raw_vertex))| {
                (*f - f_pred).abs() <= position_band && (!require_raw_fallback || *raw_vertex)
            })
            .min_by(|(a, _), (b, _)| {
                (peak_frequency(*a) - f_pred)
                    .abs()
                    .total_cmp(&(peak_frequency(*b) - f_pred).abs())
                    .then_with(|| prof[*b].total_cmp(&prof[*a]))
                    .then(a.cmp(b))
            })?;
        k = next;
        (fhat, local_raw_vertex) = measured;
    }
    let snr = prof[k] - med;
    Some(ProfilePeak {
        values: (fhat, snr, snr / mad),
        local_raw_vertex,
        qualified,
    })
}

#[allow(clippy::too_many_arguments)]
fn best_slope(
    spec: &Spec,
    j: usize,
    fc: f64,
    center: f64,
    span: f64,
    step: f64,
    p: &TraceParams,
    nb: f64,
    half: usize,
    seed_fallback: bool,
) -> Option<(f64, (f64, f64, f64))> {
    let mut best: Option<(f64, (f64, f64, f64))> = None;
    let mut qualified: Option<(f64, (f64, f64, f64))> = None;
    let n = ((2.0 * span + 1e-9) / step).floor() as usize + 1;
    for i in 0..n {
        let sl = center - span + i as f64 * step;
        if let Some(peak) = ridge_profile(
            spec,
            j,
            fc,
            sl,
            p.band,
            nb,
            half,
            PeakChoice::StrongestQualified {
                min_snr: p.min_snr,
                min_z: p.min_z,
            },
        ) {
            let r = peak.values;
            if best.is_none_or(|b| r.2 > b.1.2) {
                best = Some((sl, r));
            }
            if peak.qualified && qualified.is_none_or(|b| r.2 > b.1.2) {
                qualified = Some((sl, r));
            }
        }
    }
    // A weak peak with a tiny noise MAD can outrank a usable ridge by z alone.
    // Prefer an eligible slope; if none qualifies, retain the original direction
    // only for initializing a seed, never for accepting a measured point.
    if seed_fallback {
        qualified.or(best)
    } else {
        qualified
    }
}

/// A Hann main lobe spans 2 / window Hz on either side; a moving tone adds
/// half of its within-window sweep. Only a lobe wider than the existing search
/// band needs a different noise reference. Expand by whole bins so the original
/// in-band sampling lattice stays fixed, and never exceed the recorded span.
fn continuation_noise_reference(
    spec: &Spec,
    slope: f64,
    band: f64,
    noise_band: f64,
) -> Option<(f64, f64)> {
    let (df, win) = (spec.df(), spec.meta.win_s);
    let width = spec.f.last()? - spec.f.first()?;
    if !(df.is_finite()
        && df > 0.0
        && win.is_finite()
        && win > 0.0
        && slope.is_finite()
        && band.is_finite()
        && band > 0.0
        && noise_band.is_finite()
        && noise_band > band
        && width.is_finite()
        && noise_band < width)
    {
        return None;
    }
    let half_width = 2.0 / win + 0.5 * slope.abs() * win;
    if !(half_width > band && half_width < width) {
        return None;
    }
    let extra_bins = (((4.0 * half_width).max(noise_band) - noise_band) / df)
        .ceil()
        .min(((width - noise_band) / df).floor());
    let reference = noise_band + extra_bins * df;
    (reference.is_finite() && reference > half_width && reference <= width)
        .then_some((half_width, reference))
}

/// Retry only the continuation's same five slopes. The frequency band, local
/// vertex, valley clearance, SNR, robust-z and integration support stay fixed;
/// the signal's own broad spectral lobe no longer supplies its noise estimate.
#[allow(clippy::too_many_arguments)]
fn recovered_continuation_slope(
    spec: &Spec,
    j: usize,
    fc: f64,
    center: f64,
    p: &TraceParams,
    noise_band: f64,
    half: usize,
) -> Option<(f64, (f64, f64, f64))> {
    let tj = spec.t[j];
    let mut best: Option<(f64, (f64, f64, f64))> = None;
    for i in 0..=4 {
        let slope = center - 1.0 + i as f64 * 0.5;
        let Some((exclusion, reference)) =
            continuation_noise_reference(spec, slope, p.band, noise_band)
        else {
            continue;
        };
        if let Some(peak) = profile_peak(
            spec,
            j,
            fc,
            |t| slope * (t - tj),
            p.band,
            exclusion,
            reference,
            half,
            PeakChoice::StrongestQualified {
                min_snr: p.min_snr,
                min_z: p.min_z,
            },
            None,
        ) && peak.qualified
            && best.is_none_or(|b| peak.values.2 > b.1.2)
        {
            best = Some((slope, peak.values));
        }
    }
    best
}

/// Keep every qualified original seed direction. If its entire slope scan failed,
/// nearby observed peaks can supply a steeper direction: their motion must agree,
/// and the usual full integration must qualify it before it can guide the trace.
fn seed_slope(
    spec: &Spec,
    j: usize,
    frequency: f64,
    p: &TraceParams,
    noise_band: f64,
    half: usize,
) -> f64 {
    let original = best_slope(
        spec, j, frequency, 0.0, 25.0, 0.25, p, noise_band, half, true,
    )
    .map_or(0.0, |b| b.0);
    let observed = |frame, predicted, slope, support| {
        ridge_profile(
            spec,
            frame,
            predicted,
            slope,
            p.band,
            noise_band,
            support,
            PeakChoice::StrongestQualified {
                min_snr: p.min_snr,
                min_z: p.min_z,
            },
        )
        .filter(|peak| peak.qualified)
        .map(|peak| peak.values.0)
    };
    if observed(j, frequency, original, half).is_some() {
        return original;
    }
    let recover = |guide: f64| {
        if j == 0 || j + 1 >= spec.nt() {
            return None;
        }
        // Three-frame profiles retain the same in-band vertex, SNR, robust-z and
        // valley-clearance requirements. Shift their centers along the guide so
        // nearby moving peaks need not share the seed's frequency. The center
        // profile remains anchored to the original seed, and the resulting slope
        // comes from observed peaks, not from the guide itself.
        let nearby = |frame| {
            let predicted = if guide == 0.0 {
                frequency
            } else {
                frequency + guide * (spec.t[frame] - spec.t[j])
            };
            observed(frame, predicted, guide, 1)
        };
        let before = nearby(j - 1)?;
        let center = nearby(j)?;
        let after = nearby(j + 1)?;
        if !((before < center && center < after) || (before > center && center > after)) {
            return None;
        }
        let slope = (after - before) / (spec.t[j + 1] - spec.t[j - 1]);
        if !slope.is_finite() || slope.abs() <= 25.0 {
            return None;
        }
        // Apply the existing continuation's local slope search, full integration
        // and every original peak gate before testing the selected direction.
        let recovered = best_slope(
            spec, j, frequency, slope, 1.0, 0.5, p, noise_band, half, false,
        )?
        .0;
        // The neighboring profiles overlap. Require observed peaks at the ends
        // of the existing integration window too, so a brief descent followed
        // by a reset cannot lend its direction to an unsupported longer line.
        for frame in [j.saturating_sub(half), (j + half).min(spec.nt() - 1)] {
            let predicted = center + recovered * (spec.t[frame] - spec.t[j]);
            observed(frame, predicted, 0.0, 1)?;
        }
        Some(recovered)
    };
    // Preserve the existing recovery before trying the two endpoints of the
    // original slope scan. Each retry moves a neighboring center by only
    // 25 Hz/s times its frame offset, keeps every frequency/noise band intact,
    // and must pass the same full-window and endpoint checks above.
    recover(0.0)
        .or_else(|| recover(-25.0))
        .or_else(|| recover(25.0))
        .unwrap_or(original)
}

/// A failed seed can start on a chirp whose own spectral lobe fills the ordinary
/// noise reference. Require observed motion in three neighboring profiles, the
/// full integration and independent endpoints before lending it a direction.
/// This never initializes a seed that already established its own slope history.
fn recovered_seed_slope(
    spec: &Spec,
    j: usize,
    frequency: f64,
    p: &TraceParams,
    noise_band: f64,
    half: usize,
) -> Option<f64> {
    let last = j.checked_add(half)?;
    if half == 0 || j < half || last >= spec.nt() {
        return None;
    }
    let observed = |frame: usize, predicted, guide, lobe_slope| {
        let (exclusion, reference) =
            continuation_noise_reference(spec, lobe_slope, p.band, noise_band)?;
        profile_peak(
            spec,
            frame,
            predicted,
            |t| guide * (t - spec.t[frame]),
            p.band,
            exclusion,
            reference,
            1,
            PeakChoice::StrongestQualified {
                min_snr: p.min_snr,
                min_z: p.min_z,
            },
            None,
        )
        .filter(|peak| peak.qualified)
        .map(|peak| peak.values.0)
    };
    [0.0, -25.0, 25.0].into_iter().find_map(|guide| {
        let nearby = |frame| {
            observed(
                frame,
                frequency + guide * (spec.t[frame] - spec.t[j]),
                guide,
                guide,
            )
        };
        let before = nearby(j - 1)?;
        let center = nearby(j)?;
        let after = nearby(j + 1)?;
        if !((before < center && center < after) || (before > center && center > after)) {
            return None;
        }
        let slope = (after - before) / (spec.t[j + 1] - spec.t[j - 1]);
        // This retry repairs spectral broadening, not a direction outside the
        // original +/-25 Hz/s scan. A longer measurement window can spread an
        // ordinary chirp into its own noise reference too. The lobe-width check
        // and the same full-window/endpoint evidence decide whether it qualifies.
        if !slope.is_finite() {
            return None;
        }
        let recovered =
            recovered_continuation_slope(spec, j, frequency, slope, p, noise_band, half)?.0;
        for frame in [j - half, last] {
            let predicted = center + recovered * (spec.t[frame] - spec.t[j]);
            // These endpoint profiles do not follow the proposed slope. Their
            // independent peaks must actually occur at its predicted frequencies.
            observed(frame, predicted, 0.0, recovered)?;
        }
        Some(recovered)
    })
}

/// The initial seed occupies one history entry. Keep startup eligibility identical to
/// the point at which either tracing direction can estimate its own observed slope.
const MIN_SLOPE_HISTORY: usize = 8;

fn polyfit_slope(x: &[f64], y: &[f64]) -> f64 {
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx) * (a - mx);
    }
    if sxx > 0.0 { sxy / sxx } else { 0.0 }
}

/// Follow the ridge from each seed `(t, f)` in both directions.
pub fn ridge_trace(spec: &Spec, seeds: &[(f64, f64)], p: &TraceParams) -> Trace {
    ridge_trace_with_recovery(spec, seeds, p, true)
}

fn ridge_trace_with_recovery(
    spec: &Spec,
    seeds: &[(f64, f64)],
    p: &TraceParams,
    recover_lobes: bool,
) -> Trace {
    ridge_trace_with_seed_recovery(spec, seeds, p, recover_lobes, true)
}

// Keep the established continuation recovery separately selectable for the seed regressions.
fn ridge_trace_with_seed_recovery(
    spec: &Spec,
    seeds: &[(f64, f64)],
    p: &TraceParams,
    recover_lobes: bool,
    recover_seeds: bool,
) -> Trace {
    let nt = spec.nt();
    if nt < 3 {
        return Trace::default();
    }
    let nb = p.noise_band.unwrap_or(4.0 * p.band);
    let hop = spec.dt();
    let stop_frames = ((p.stop_s / hop).round() as usize).max(5);
    let half = ((p.integ_s / hop).round() as usize).max(1);
    let mut got: std::collections::BTreeMap<usize, (f64, f64)> = Default::default();
    let follow = |j0: usize,
                  fs,
                  slope0,
                  corroborated,
                  got: &mut std::collections::BTreeMap<usize, (f64, f64)>| {
        let mut established = false;
        for dir in [1i64, -1] {
            let (mut ht, mut hf) = (vec![spec.t[j0]], vec![fs]);
            let (mut j, mut misses) = (j0 as i64, 0usize);
            let (mut f_last, mut t_last) = (fs, spec.t[j0]);
            while j >= 0 && (j as usize) < nt {
                let ju = j as usize;
                let slope = if ht.len() >= MIN_SLOPE_HISTORY {
                    let k0 = ht.len().saturating_sub(p.slope_pts);
                    let tl = ht[ht.len() - 1];
                    let xs: Vec<f64> = ht[k0..].iter().map(|x| x - tl).collect();
                    polyfit_slope(&xs, &hf[k0..])
                } else {
                    slope0
                };
                let f_pred = f_last + slope * (spec.t[ju] - t_last);
                let res = best_slope(spec, ju, f_pred, slope, 1.0, 0.5, p, nb, half, false)
                    .or_else(|| {
                        // An established observed history retains its existing recovery.
                        // A new seed may borrow its corroborated slope only inside the
                        // independently observed integration window, until history forms.
                        let supported_seed = corroborated && ju.abs_diff(j0) <= half;
                        (recover_lobes && (ht.len() >= MIN_SLOPE_HISTORY || supported_seed))
                            .then(|| {
                                recovered_continuation_slope(spec, ju, f_pred, slope, p, nb, half)
                            })
                            .flatten()
                    })
                    .map(|b| b.1);
                match res {
                    Some((fhat, snr, z)) if snr >= p.min_snr && z >= p.min_z => {
                        let e = got.entry(ju).or_insert((fhat, snr));
                        // Every ordinary seed ran first. A recovered seed may fill
                        // missing frames, but cannot replace any original observation.
                        if !corroborated && e.1 < snr {
                            *e = (fhat, snr);
                        }
                        ht.push(spec.t[ju]);
                        hf.push(fhat);
                        established |= ht.len() >= MIN_SLOPE_HISTORY;
                        f_last = fhat;
                        t_last = spec.t[ju];
                        misses = 0;
                    }
                    _ => {
                        misses += 1;
                        if misses >= stop_frames {
                            break;
                        }
                    }
                }
                j += dir;
            }
        }
        // A few isolated points can precede a stalled startup. Until one direction
        // builds the existing slope history, they must not prevent an independently
        // corroborated seed from filling the still-unobserved frames.
        established
    };
    let mut missing = Vec::new();
    for &(ts, fs) in seeds {
        if ts < spec.t[0] || ts > spec.t[nt - 1] {
            continue;
        }
        let j0 = spec.frame_index(ts);
        let slope0 = seed_slope(spec, j0, fs, p, nb, half);
        if !follow(j0, fs, slope0, false, &mut got) && recover_lobes && recover_seeds {
            missing.push((j0, fs));
        }
    }
    for (j0, fs) in missing {
        if got.len() == nt {
            break;
        }
        if let Some(slope) = recovered_seed_slope(spec, j0, fs, p, nb, half) {
            follow(j0, fs, slope, true, &mut got);
        }
    }
    let mut tr = Trace::default();
    for (j, (f, s)) in got {
        tr.t.push(spec.t[j]);
        tr.f.push(f);
        tr.snr.push(s);
    }
    tr
}

/// Sample a hand-drawn polyline (sorted by time) at every frame between its ends.
pub fn polyline_trace(spec: &Spec, pts: &[(f64, f64)]) -> Trace {
    let mut pts = pts.to_vec();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut tr = Trace::default();
    if pts.len() < 2 {
        return tr;
    }
    for &tt in &spec.t {
        if tt < pts[0].0 || tt > pts[pts.len() - 1].0 {
            continue;
        }
        let k = pts.partition_point(|p| p.0 <= tt).clamp(1, pts.len() - 1);
        let (a, b) = (pts[k - 1], pts[k]);
        let ff = a.1 + (b.1 - a.1) * (tt - a.0) / (b.0 - a.0).max(1e-9);
        tr.t.push(tt);
        tr.f.push(ff);
        tr.snr
            .push(spec.bilinear(tt, ff).map_or(f64::NAN, |v| v as f64));
    }
    tr
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectro::SpecMeta;

    fn profile_spec(peaks: &[(f64, f64)]) -> Spec {
        spec_from_profile(|f| {
            0.2 * (1.7 * f).sin()
                + peaks
                    .iter()
                    .map(|&(center, height)| height * (-0.5 * ((f - center) / 0.5).powi(2)).exp())
                    .sum::<f64>()
        })
    }

    fn spec_from_profile(profile: impl Fn(f64) -> f64) -> Spec {
        let f: Vec<f64> = (0..=160).map(|i| 80.0 + 0.25 * i as f64).collect();
        let db = f.iter().flat_map(|&f| [profile(f) as f32; 3]).collect();
        Spec {
            t: vec![0.0, 1.0, 2.0],
            f,
            db,
            meta: SpecMeta {
                sr: 1000,
                win_s: 2.0,
                hop_s: 1.0,
                nfft: 4000,
                df: 0.25,
                fmin: 80.0,
                fmax: 120.0,
                norm: "analytic profile".into(),
            },
        }
    }

    /// Analytic spectral evidence for a received aircraft tone, a weaker steady
    /// interferer and low-level spectral texture following the aircraft. This is
    /// a ridge-selection fixture, not a synthesized PCM or localization result.
    fn qualified_slope_scene(aircraft_height: f64) -> (Spec, Vec<f64>) {
        let t: Vec<_> = (0..=400).map(|i| i as f64 * 0.1).collect();
        let f: Vec<_> = (0..=560).map(|i| 40.0 + i as f64 * 0.25).collect();
        let received: Vec<_> = t
            .iter()
            .map(|&heard| {
                // Solve heard = emitted + range / c independently of the model
                // used by detection, with emitted time relative to geometric CPA.
                let relative = heard - (20.0 - 1500.0 / 343.0);
                let (mut lo, mut hi) = (-1000.0, relative);
                for _ in 0..70 {
                    let emitted = 0.5 * (lo + hi);
                    let range = 1500.0_f64.hypot(100.0 * emitted);
                    if emitted + range / 343.0 < relative {
                        lo = emitted;
                    } else {
                        hi = emitted;
                    }
                }
                let emitted = 0.5 * (lo + hi);
                let range = 1500.0_f64.hypot(100.0 * emitted);
                100.0 * 343.0 / (343.0 + 100.0 * 100.0 * emitted / range)
            })
            .collect();
        let db = f
            .iter()
            .flat_map(|&frequency| {
                received.iter().map(move |&ridge| {
                    let offset = frequency - ridge;
                    (aircraft_height * (-0.5 * (offset / 0.5).powi(2)).exp()
                        + 2.0 * (-0.5 * ((frequency - 102.0) / 0.35).powi(2)).exp()
                        + 0.3 * (std::f64::consts::PI * offset).cos()) as f32
                })
            })
            .collect();
        (
            Spec {
                t,
                f,
                db,
                meta: SpecMeta {
                    sr: 1000,
                    win_s: 2.0,
                    hop_s: 0.1,
                    nfft: 4000,
                    df: 0.25,
                    fmin: 40.0,
                    fmax: 180.0,
                    norm: "analytic received Doppler ridge".into(),
                },
            },
            received,
        )
    }

    /// PCM from an emission-time trajectory solved independently by bisection.
    /// The carrier, speed and range keep every received frequency in the ordinary
    /// survey band. These are signal-recovery fixtures, not location accuracy.
    fn continuation_pcm_scene(moving: bool, amplitude: f64) -> (Spec, Vec<f64>) {
        continuation_pcm_scene_with_window(moving, amplitude, 2000.0, 0.5)
    }

    fn continuation_pcm_scene_with_window(
        moving: bool,
        amplitude: f64,
        d: f64,
        win_s: f64,
    ) -> (Spec, Vec<f64>) {
        let received = |heard: f64| {
            if !moving {
                return 400.0;
            }
            let (v, c) = (200.0, 343.0);
            let relative = heard - (30.0 - d / c);
            let (mut lo, mut hi) = (-1000.0, relative);
            for _ in 0..70 {
                let emitted = 0.5 * (lo + hi);
                if emitted + d.hypot(v * emitted) / c < relative {
                    lo = emitted;
                } else {
                    hi = emitted;
                }
            }
            let emitted = 0.5 * (lo + hi);
            400.0 * c / (c + v * v * emitted / d.hypot(v * emitted))
        };
        let sr = 4000u32;
        let duration = if moving { 60 } else { 20 };
        let (mut phase, mut rng) = (0.0, 77u32);
        let audio: Vec<f32> = (0..sr as usize * duration)
            .map(|i| {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                phase += std::f64::consts::TAU * received(i as f64 / sr as f64) / sr as f64;
                (amplitude * phase.sin() + 0.3 * (rng as f64 / u32::MAX as f64 - 0.5)) as f32
            })
            .collect();
        let (fmin, fmax) = if moving {
            (180.0, 1100.0)
        } else {
            (300.0, 500.0)
        };
        let mut spec =
            crate::spectro::stft_band_db(&audio, sr, win_s, 0.1, fmin, fmax, 0.25, 0.0).unwrap();
        spec.normalize_rows(None);
        let truth = spec.t.iter().map(|&time| received(time)).collect();
        (spec, truth)
    }

    #[test]
    fn free_continuation_recovers_a_steep_pcm_pass_without_replacing_original_points() {
        let (spec, received) = continuation_pcm_scene(true, 0.15);
        let p = TraceParams {
            integ_s: 1.5, // The free-reseed measurement caller's integration.
            ..Default::default()
        };
        assert!(received.iter().all(|&f| (35.0..=1100.0).contains(&f)));
        assert_eq!(spec.meta.nfft, 16_384);
        let j = spec.frame_index(14.05);
        let seeds = [(spec.t[j], received[j])];
        let original = ridge_trace_with_recovery(&spec, &seeds, &p, false);
        let recovered = ridge_trace(&spec, &seeds, &p);
        assert!(
            original.len() > 100,
            "the seed must establish a real observed ridge"
        );
        assert!(
            original.t.last().is_some_and(|&time| time < 22.0),
            "the original free trace must still lose the approaching side"
        );
        assert!(
            recovered.len() >= spec.nt() * 95 / 100,
            "recovered {} of {} observed frames",
            recovered.len(),
            spec.nt()
        );
        assert!(recovered.t.first().is_some_and(|&time| time < 1.0));
        assert!(recovered.t.last().is_some_and(|&time| time > 59.0));
        for ((&time, &frequency), &snr) in original.t.iter().zip(&original.f).zip(&original.snr) {
            let i = recovered.t.binary_search_by(|t| t.total_cmp(&time)).unwrap();
            assert_eq!(
                recovered.f[i], frequency,
                "changed an original frequency at {time}"
            );
            assert_eq!(recovered.snr[i], snr, "changed original evidence at {time}");
        }
        let errors: Vec<_> = recovered
            .t
            .iter()
            .zip(&recovered.f)
            .map(|(&time, &frequency)| frequency - received[spec.frame_index(time)])
            .collect();
        let rms = (errors.iter().map(|error| error * error).sum::<f64>()
            / recovered.len() as f64)
            .sqrt();
        assert!(rms < 1.5, "recovered physical-curve RMS {rms} Hz");
        assert!(
            errors.iter().all(|error| error.abs() < p.band),
            "recovered points left the physical ridge"
        );
        eprintln!(
            "physical PCM continuation: {} -> {} points, {rms:.6} Hz RMS",
            original.len(),
            recovered.len()
        );
    }

    #[test]
    fn a_spectrally_broadened_pcm_seed_recovers_the_complete_observed_pass() {
        let (spec, received) = continuation_pcm_scene(true, 0.15);
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let j = spec.frame_index(26.05);
        let seeds = [(spec.t[j], received[j])];
        let slope = (received[j + 1] - received[j - 1]) / (spec.t[j + 1] - spec.t[j - 1]);
        assert!(
            slope < -35.0,
            "the seed must lie on the steep observed drop: {slope}"
        );
        let original = ridge_trace_with_seed_recovery(&spec, &seeds, &p, true, false);
        assert!(
            original.is_empty(),
            "established-history recovery cannot start this broadened seed"
        );
        let direction = recovered_seed_slope(&spec, j, received[j], &p, 24.0, 15)
            .expect("independent local and endpoint evidence must support this seed");
        assert!((direction - slope).abs() < 3.0, "{direction} vs {slope}");
        let recovered = ridge_trace(&spec, &seeds, &p);
        assert!(
            recovered.len() >= spec.nt() * 95 / 100,
            "recovered {} of {} observed frames",
            recovered.len(),
            spec.nt()
        );
        assert!(recovered.t.first().is_some_and(|&time| time < 1.0));
        assert!(recovered.t.last().is_some_and(|&time| time > 59.0));
        let errors: Vec<_> = recovered
            .t
            .iter()
            .zip(&recovered.f)
            .map(|(&time, &frequency)| frequency - received[spec.frame_index(time)])
            .collect();
        let rms = (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt();
        assert!(
            rms < 1.5,
            "recovered seed's physical-curve RMS {rms} Hz"
        );
        assert!(errors.iter().all(|error| error.abs() < p.band));
        eprintln!(
            "broadened PCM seed: {} -> {} points, {rms:.6} Hz RMS",
            original.len(),
            recovered.len(),
        );

        // Ordinary seeds are all evaluated before recovery, including one that
        // appears later in the caller's list. A new seed cannot overwrite them.
        let established = spec.frame_index(14.05);
        for ordered in [
            [
                (spec.t[j], received[j]),
                (spec.t[established], received[established]),
            ],
            [
                (spec.t[established], received[established]),
                (spec.t[j], received[j]),
            ],
        ] {
            let old = ridge_trace_with_seed_recovery(&spec, &ordered, &p, true, false);
            assert!(old.len() >= spec.nt() * 95 / 100);
            let new = ridge_trace(&spec, &ordered, &p);
            assert_eq!(new.t, old.t);
            assert_eq!(new.f, old.f, "seed recovery changed an original frequency");
            assert_eq!(new.snr, old.snr, "seed recovery changed original evidence");
        }
    }

    #[test]
    fn isolated_points_do_not_block_a_corroborated_pcm_seed() {
        let (spec, received) = continuation_pcm_scene(true, 0.15);
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let j = spec.frame_index(25.45);
        let seeds = [(spec.t[j], received[j])];
        let original = ridge_trace_with_seed_recovery(&spec, &seeds, &p, true, false);
        // A few stray readings previously blocked recovery despite neither
        // direction reaching the existing history length (which includes its seed).
        assert!(!original.is_empty());
        assert!(original.len() + 1 < MIN_SLOPE_HISTORY);
        let recovered = ridge_trace(&spec, &seeds, &p);
        assert!(recovered.len() >= spec.nt() * 95 / 100);
        assert!(recovered.t.first().is_some_and(|&time| time < 1.0));
        assert!(recovered.t.last().is_some_and(|&time| time > 59.0));
        for ((&time, &frequency), &snr) in original.t.iter().zip(&original.f).zip(&original.snr) {
            let i = recovered
                .t
                .binary_search_by(|t| t.total_cmp(&time))
                .unwrap();
            assert_eq!(recovered.f[i], frequency);
            assert_eq!(recovered.snr[i], snr);
        }
        // Preserve even the original outliers. Only newly observed points must
        // follow the physical ridge; the ordinary robust fitter handles outliers.
        let added_errors: Vec<_> = recovered
            .t
            .iter()
            .zip(&recovered.f)
            .filter(|(time, _)| original.t.binary_search_by(|t| t.total_cmp(time)).is_err())
            .map(|(&time, &frequency)| frequency - received[spec.frame_index(time)])
            .collect();
        let rms =
            (added_errors.iter().map(|e| e * e).sum::<f64>() / added_errors.len() as f64).sqrt();
        assert!(rms < 1.5, "new physical observations: {rms} Hz RMS");
        assert!(added_errors.iter().all(|error| error.abs() < p.band));
        let fit = crate::fit::prepare_constant_velocity(
            &recovered.t,
            &recovered.f,
            343.0,
            crate::fit::Side::Both,
        )
        .expect("the recovered physical pass must support its ordinary fit");
        let best = fit.best();
        assert!((best.f0 - 400.0).abs() < 1.0, "{best:?}");
        assert!((best.v - 200.0).abs() < 2.0, "{best:?}");
        assert!((best.d - 2000.0).abs() < 50.0, "{best:?}");
        assert!((best.t0r - 30.0).abs() < 0.2, "{best:?}");
        assert!(best.rmse < 0.5, "{best:?}");
        assert!(fit.inlier_times().len() > 400);

        // A different seed already reaches the slope-history threshold in one
        // direction. Do not reopen it just because the other direction stalls.
        let j = spec.frame_index(25.05);
        let seeds = [(spec.t[j], received[j])];
        let original = ridge_trace_with_seed_recovery(&spec, &seeds, &p, true, false);
        assert!(original.len() + 1 >= MIN_SLOPE_HISTORY);
        assert!(original.t.iter().all(|&time| time > spec.t[j]));
        let unchanged = ridge_trace(&spec, &seeds, &p);
        assert_eq!(unchanged.t, original.t);
        assert_eq!(unchanged.f, original.f);
        assert_eq!(unchanged.snr, original.snr);
    }

    #[test]
    fn a_long_window_recovers_a_broadened_pcm_seed_within_the_original_slope_scan() {
        // An underestimated survey chirp can choose a longer measurement window.
        // This physically generated pass stays inside the original +/-25 Hz/s
        // seed scan, yet its lobe contaminates that scan's fixed noise reference.
        let (spec, received) = continuation_pcm_scene_with_window(true, 0.15, 4000.0, 2.0);
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let j = spec.frame_index(24.0);
        let seeds = [(spec.t[j], received[j])];
        let slope = (received[j + 1] - received[j - 1]) / (spec.t[j + 1] - spec.t[j - 1]);
        assert!((-25.0..-10.0).contains(&slope), "fixture chirp {slope}");
        assert!(
            received
                .iter()
                .all(|&frequency| (35.0..=1100.0).contains(&frequency))
        );
        let original = ridge_trace_with_seed_recovery(&spec, &seeds, &p, true, false);
        assert!(
            original.is_empty(),
            "the original seed must fail before history exists"
        );
        let direction = recovered_seed_slope(&spec, j, received[j], &p, 24.0, 15)
            .expect("the broadened ridge has neighboring and independent endpoint support");
        assert!(direction.abs() <= 25.0, "recovered direction {direction}");
        let recovered = ridge_trace(&spec, &seeds, &p);
        assert!(
            recovered.len() >= spec.nt() * 95 / 100,
            "recovered {} of {} observed frames",
            recovered.len(),
            spec.nt(),
        );
        assert!(recovered.t.first().is_some_and(|&time| time <= 1.1));
        assert!(recovered.t.last().is_some_and(|&time| time >= 58.9));
        let errors: Vec<_> = recovered
            .t
            .iter()
            .zip(&recovered.f)
            .map(|(&time, &frequency)| frequency - received[spec.frame_index(time)])
            .collect();
        let rms = (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt();
        assert!(rms < 1.5, "recovered physical-curve RMS {rms} Hz");
        assert!(errors.iter().all(|error| error.abs() < p.band));
        eprintln!(
            "long-window PCM seed: {} -> {} points, {rms:.6} Hz RMS",
            original.len(),
            recovered.len(),
        );

        for amplitude in [0.0, 0.15] {
            let (control, _) = continuation_pcm_scene_with_window(false, amplitude, 4000.0, 2.0);
            let seeds = [(10.0, 400.0)];
            let old = ridge_trace_with_seed_recovery(&control, &seeds, &p, true, false);
            let new = ridge_trace(&control, &seeds, &p);
            assert_eq!(new.t, old.t, "noise/hum control at amplitude {amplitude}");
            assert_eq!(new.f, old.f, "noise/hum control at amplitude {amplitude}");
            assert_eq!(new.snr, old.snr, "noise/hum control at amplitude {amplitude}");
        }
    }

    #[test]
    fn broadened_seeds_still_require_independent_motion_and_full_support() {
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        for kind in ["steady", "jump", "reset", "burst", "blank", "shoulder"] {
            let spec = seed_control_scene(|frame| match kind {
                "steady" => Some((1000.0, 18.0)),
                "jump" => Some((if frame < 40 { 1008.0 } else { 1000.0 }, 18.0)),
                "reset" => {
                    let phase = (frame as isize - 40 + 3).rem_euclid(8) as f64 - 3.0;
                    Some((1000.0 - 4.35 * phase, 18.0))
                }
                // Bright local motion alone cannot lend support to the missing endpoints.
                "burst" => (frame.abs_diff(40) <= 2)
                    .then_some((1000.0 - 4.35 * (frame as f64 - 40.0), 80.0)),
                "shoulder" => Some((1012.0 - 4.0 * (frame as f64 - 40.0), 80.0)),
                _ => None,
            });
            assert!(
                recovered_seed_slope(&spec, 40, 1000.0, &p, 24.0, 15).is_none(),
                "{kind} must not independently establish a broadened seed"
            );
            for j in [0, spec.nt() - 1] {
                assert!(
                    recovered_seed_slope(&spec, j, 1000.0, &p, 24.0, 15).is_none(),
                    "a clipped {kind} seed cannot borrow unobserved endpoints"
                );
            }
            let seeds = [(4.0, 1000.0)];
            let old = ridge_trace_with_seed_recovery(&spec, &seeds, &p, true, false);
            let new = ridge_trace(&spec, &seeds, &p);
            assert_eq!(new.t, old.t, "{kind}");
            assert_eq!(new.f, old.f, "{kind}");
            assert_eq!(new.snr, old.snr, "{kind}");
        }
    }

    #[test]
    fn long_window_seed_recovery_rejects_in_range_resets_and_bursts() {
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        for kind in ["reset", "burst"] {
            let mut spec = seed_control_scene(|frame| {
                if kind == "reset" {
                    let phase = (frame as isize - 40 + 3).rem_euclid(8) as f64 - 3.0;
                    Some((1000.0 - 1.8 * phase, 18.0))
                } else {
                    (frame.abs_diff(40) <= 2)
                        .then_some((1000.0 - 1.8 * (frame as f64 - 40.0), 80.0))
                }
            });
            spec.meta.win_s = 2.0;
            let (exclusion, reference) =
                continuation_noise_reference(&spec, -25.0, p.band, 24.0).unwrap();
            // These really do supply three qualified moving peaks inside the
            // newly admitted slope range. Short local motion alone is not enough.
            let observed = [39, 40, 41].map(|frame| {
                let predicted = 1000.0 - 25.0 * (spec.t[frame] - spec.t[40]);
                let peak = profile_peak(
                    &spec,
                    frame,
                    predicted,
                    |time| -25.0 * (time - spec.t[frame]),
                    p.band,
                    exclusion,
                    reference,
                    1,
                    PeakChoice::StrongestQualified {
                        min_snr: p.min_snr,
                        min_z: p.min_z,
                    },
                    None,
                )
                .unwrap();
                assert!(peak.qualified, "{kind} must supply observed neighboring peaks");
                peak.values.0
            });
            assert!(observed[0] > observed[1] && observed[1] > observed[2]);
            let slope = (observed[2] - observed[0]) / (spec.t[41] - spec.t[39]);
            assert!((-25.0..-10.0).contains(&slope), "{kind} slope {slope}");
            assert!(
                recovered_seed_slope(&spec, 40, 1000.0, &p, 24.0, 15).is_none(),
                "{kind} must not borrow missing full-window or endpoint support",
            );
        }
    }

    #[test]
    fn continuation_recovery_preserves_noise_hum_and_unsupported_seed_controls() {
        for amplitude in [0.0, 0.15] {
            let (spec, _) = continuation_pcm_scene(false, amplitude);
            let j = spec.frame_index(10.05);
            for integ_s in [1.5, 3.0] {
                let p = TraceParams {
                    integ_s,
                    ..Default::default()
                };
                let seeds = [(spec.t[j], 400.0)];
                let original = ridge_trace_with_recovery(&spec, &seeds, &p, false);
                let recovered = ridge_trace(&spec, &seeds, &p);
                assert!(
                    original.len() < 8,
                    "the PCM control must lack observed slope support"
                );
                assert_eq!(
                    recovered.t, original.t,
                    "amplitude {amplitude}, integration {integ_s}"
                );
                assert_eq!(recovered.f, original.f);
                assert_eq!(recovered.snr, original.snr);
            }
        }
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        for kind in ["steady", "jump", "reset", "burst", "blank", "shoulder"] {
            let spec = seed_control_scene(|frame| match kind {
                "steady" => Some((1000.0, 18.0)),
                "jump" => Some((if frame < 40 { 1008.0 } else { 1000.0 }, 18.0)),
                "reset" => {
                    let phase = (frame as isize - 40 + 3).rem_euclid(8) as f64 - 3.0;
                    Some((1000.0 - 4.35 * phase, 18.0))
                }
                "burst" => (frame == 40).then_some((1000.0, 18.0)),
                "shoulder" => Some((1010.0, 80.0)),
                _ => None,
            });
            let seeds = [(4.0, 1000.0)];
            let original = ridge_trace_with_recovery(&spec, &seeds, &p, false);
            let recovered = ridge_trace(&spec, &seeds, &p);
            assert_eq!(recovered.t, original.t, "{kind}");
            assert_eq!(recovered.f, original.f, "{kind}");
            assert_eq!(recovered.snr, original.snr, "{kind}");
            if !matches!(kind, "steady" | "jump") {
                assert!(recovered.is_empty(), "{kind}");
            }
        }
    }

    #[test]
    fn recovered_continuations_still_require_a_local_peak_and_full_support() {
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let shoulder = seed_control_scene(|frame| {
            Some((1012.0 - 4.0 * (frame as f64 - 40.0), 80.0))
        });
        assert!(
            recovered_continuation_slope(&shoulder, 40, 1000.0, -40.0, &p, 24.0, 15).is_none(),
            "a moving out-of-band shoulder is not an observed in-band ridge"
        );
        let burst = seed_control_scene(|frame| {
            (frame.abs_diff(40) <= 2)
                .then_some((1000.0 - 4.35 * (frame as f64 - 40.0), 12.0))
        });
        assert!(
            recovered_continuation_slope(&burst, 40, 1000.0, -43.5, &p, 24.0, 15).is_none(),
            "a short burst must still fail full-integration evidence"
        );
    }

    #[test]
    fn continuation_noise_reference_keeps_the_original_bin_lattice_and_bounds() {
        let mut spec = profile_spec(&[(100.0, 18.0)]);
        spec.meta.win_s = 0.5;
        let df = spec.df();
        let width = spec.f[spec.nf() - 1] - spec.f[0];
        for slope in [-65.0, -20.0, 20.0, 65.0] {
            let (exclusion, reference) =
                continuation_noise_reference(&spec, slope, 6.0, 24.0).unwrap();
            assert_eq!(
                exclusion,
                2.0 / spec.meta.win_s + 0.5 * slope.abs() * spec.meta.win_s
            );
            assert!(reference > exclusion && reference <= width);
            assert_eq!(((reference - 24.0) / df).fract(), 0.0);
            for i in 0..=192 {
                let original_offset = -24.0 + i as f64 * df;
                assert_eq!(((original_offset + reference) / df).fract(), 0.0);
            }
        }
        for slope in [0.0, 1e9, f64::NAN, f64::INFINITY] {
            assert!(continuation_noise_reference(&spec, slope, 6.0, 24.0).is_none());
        }
        for noise_band in [0.0, 6.0, width + 1.0, f64::NAN, f64::INFINITY] {
            assert!(continuation_noise_reference(&spec, -65.0, 6.0, noise_band).is_none());
        }
        for win in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            spec.meta.win_s = win;
            assert!(continuation_noise_reference(&spec, -65.0, 6.0, 24.0).is_none());
        }
        spec.meta.win_s = 0.5;
        spec.f[1] = spec.f[0];
        assert!(continuation_noise_reference(&spec, -65.0, 6.0, 24.0).is_none());
    }

    #[test]
    fn free_trace_recovers_a_qualified_ridge_beside_a_weak_high_z_tone() {
        let (spec, received) = qualified_slope_scene(4.0);
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let (j, half) = (200, 15);
        let mut candidates: Vec<_> = (0..=200)
            .filter_map(|i| {
                let slope = -25.0 + i as f64 * 0.25;
                ridge_peak(&spec, j, received[j], slope, p.band, 4.0 * p.band, half)
                    .map(|peak| (slope, peak))
            })
            .collect();
        candidates.sort_by(|a, b| b.1.2.total_cmp(&a.1.2));
        assert!(candidates[0].1.1 < p.min_snr);
        assert!(
            candidates
                .iter()
                .any(|(_, peak)| { peak.1 >= p.min_snr && peak.2 >= p.min_z })
        );
        let trace = ridge_trace(&spec, &[(spec.t[j], received[j])], &p);
        eprintln!(
            "qualified slope: old winner {:?}, traced {} points over {:.3} s",
            candidates[0],
            trace.len(),
            trace.span()
        );
        assert!(trace.t.first().is_some_and(|&t| t <= 12.0));
        assert!(trace.t.last().is_some_and(|&t| t >= 28.0));
        let rms = (trace
            .t
            .iter()
            .zip(&trace.f)
            .map(|(&time, &frequency)| (frequency - received[spec.frame_index(time)]).powi(2))
            .sum::<f64>()
            / trace.len() as f64)
            .sqrt();
        assert!(
            rms < spec.df(),
            "ridge RMS {rms} Hz exceeds one spectral bin"
        );
    }

    #[test]
    fn free_trace_keeps_a_physical_ridge_beside_an_out_of_band_shoulder() {
        // The aircraft's received frequencies are independently generated from
        // emission range and radial velocity. A brief broad interfering tone has
        // its peak outside the seed's search band, but its bright shoulder enters it.
        let (mut spec, received) = qualified_slope_scene(4.0);
        let nt = spec.nt();
        for (row, &frequency) in spec.db.chunks_mut(nt).zip(&spec.f) {
            for (value, &time) in row.iter_mut().zip(&spec.t) {
                *value += (80.0
                    * (-0.5 * ((frequency - 110.0) / 3.0).powi(2)).exp()
                    * (-0.5 * ((time - 20.0) / 0.6).powi(2)).exp())
                    as f32;
            }
        }
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let trace = ridge_trace(&spec, &[(20.0, received[200])], &p);
        let rms = (trace
            .t
            .iter()
            .zip(&trace.f)
            .map(|(&time, &frequency)| (frequency - received[spec.frame_index(time)]).powi(2))
            .sum::<f64>()
            / trace.len().max(1) as f64)
            .sqrt();
        eprintln!(
            "out-of-band shoulder: {} points, {:.3} s, {rms:.6} Hz RMS, endpoints {:?} {:?}",
            trace.len(),
            trace.span(),
            trace.t.first(),
            trace.t.last()
        );
        assert!(trace.t.first().is_some_and(|&t| t <= 12.0));
        assert!(trace.t.last().is_some_and(|&t| t >= 28.0));
        assert!(
            rms < spec.df(),
            "the trace abandoned the physical ridge: {rms} Hz"
        );
    }

    /// Received spectral evidence from an independently solved emission-time pass.
    /// This isolates ridge tracing; it is not a PCM/STFT or localization fixture.
    fn steep_seed_scene() -> (Spec, Vec<f64>) {
        physical_seed_scene(700.0, 200.0, 3500.0, (300.0, 1800.0))
    }

    fn physical_seed_scene(f0: f64, v: f64, d: f64, band: (f64, f64)) -> (Spec, Vec<f64>) {
        let t: Vec<_> = (0..=1200).map(|i| f64::from(i) * 0.1).collect();
        let nf = ((band.1 - band.0) / 0.5).round() as usize + 1;
        let f: Vec<_> = (0..nf).map(|i| band.0 + i as f64 * 0.5).collect();
        let received: Vec<_> = t
            .iter()
            .map(|&heard| {
                let relative = heard - (60.0 - d / 343.0);
                let (mut lo, mut hi) = (-1000.0, relative);
                for _ in 0..70 {
                    let emitted = 0.5 * (lo + hi);
                    let range = d.hypot(v * emitted);
                    if emitted + range / 343.0 < relative {
                        lo = emitted;
                    } else {
                        hi = emitted;
                    }
                }
                let emitted = 0.5 * (lo + hi);
                let range = d.hypot(v * emitted);
                f0 * 343.0 / (343.0 + v * v * emitted / range)
            })
            .collect();
        let db = f
            .iter()
            .flat_map(|&frequency| {
                received.iter().zip(&t).map(move |(&ridge, &time)| {
                    (18.0 * (-0.5 * ((frequency - ridge) / 4.0).powi(2)).exp()
                        + 0.08 * (1.7 * frequency).sin()
                        + 0.05 * (7.0 * frequency + 13.0 * time).cos()) as f32
                })
            })
            .collect();
        (
            Spec {
                t,
                f,
                db,
                meta: SpecMeta {
                    sr: 4000,
                    win_s: 0.5,
                    hop_s: 0.1,
                    nfft: 8000,
                    df: 0.5,
                    fmin: band.0,
                    fmax: band.1,
                    norm: "analytic received Doppler ridge".into(),
                },
            },
            received,
        )
    }

    #[test]
    fn free_trace_recovers_a_steep_physical_seed_from_observed_nearby_peaks() {
        let (spec, received) = steep_seed_scene();
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let j = 498;
        let slope = (received[j + 1] - received[j - 1]) / (spec.t[j + 1] - spec.t[j - 1]);
        assert!(slope < -40.0, "{slope}");
        let trace = ridge_trace(&spec, &[(spec.t[j], received[j])], &p);
        let rms = (trace
            .t
            .iter()
            .zip(&trace.f)
            .map(|(&time, &frequency)| (frequency - received[spec.frame_index(time)]).powi(2))
            .sum::<f64>()
            / trace.len().max(1) as f64)
            .sqrt();
        eprintln!(
            "steep physical seed: slope {slope:.6} Hz/s, {} points, endpoints {:?}, RMS {rms:.6} Hz",
            trace.len(),
            trace.t.first().zip(trace.t.last())
        );
        assert!(trace.t.first().is_some_and(|&t| t <= 40.0));
        assert!(trace.t.last().is_some_and(|&t| t >= 68.0));
        assert!(
            rms < spec.df(),
            "the recovered trace left its observed ridge: {rms} Hz"
        );
    }

    #[test]
    fn free_trace_recovers_a_fast_in_band_ridge_with_shifted_seed_profiles() {
        // Every received frequency is inside the ordinary 35--1100 Hz survey.
        // Bisection of emission time, independent of the production Doppler model,
        // puts the local chirp near -66 Hz/s: it moves farther than the 6 Hz seed
        // band in one 0.1 s hop. The fixed-frequency neighboring profiles lose it.
        let (spec, received) = physical_seed_scene(350.0, 230.0, 2000.0, (35.0, 1100.0));
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        assert!(received.iter().all(|&f| (35.0..=1100.0).contains(&f)));
        let j = 542;
        let slope = (received[j + 1] - received[j - 1]) / (spec.t[j + 1] - spec.t[j - 1]);
        assert!(slope * spec.dt() < -p.band, "{slope}");
        assert!(
            best_slope(&spec, j, received[j], 0.0, 25.0, 0.25, &p, 24.0, 15, false).is_none(),
            "the ordinary slope scan must not already supply the ridge"
        );
        assert!([j - 1, j + 1].into_iter().any(|frame| {
            ridge_profile(
                &spec,
                frame,
                received[j],
                0.0,
                p.band,
                24.0,
                1,
                PeakChoice::StrongestQualified {
                    min_snr: p.min_snr,
                    min_z: p.min_z,
                },
            )
            .is_none_or(|peak| !peak.qualified)
        }));
        let trace = ridge_trace(&spec, &[(spec.t[j], received[j])], &p);
        let rms = (trace
            .t
            .iter()
            .zip(&trace.f)
            .map(|(&time, &frequency)| (frequency - received[spec.frame_index(time)]).powi(2))
            .sum::<f64>()
            / trace.len().max(1) as f64)
            .sqrt();
        // This restores observed support for the existing free-reseed fit, which
        // needs 20 points. It does not claim a full two-sided measured aircraft.
        assert!(trace.len() >= 40, "{} recovered ridge points", trace.len());
        assert!(trace.span() >= 4.0, "{} s of observed ridge", trace.span());
        assert!(rms < 1.5, "recovered ridge RMS {rms} Hz");
    }

    #[test]
    fn slope_selection_preserves_eligible_winners_and_unqualified_seed_directions() {
        // The same physical fixture has a nonzero old winner. A deliberately
        // higher requested SNR leaves every candidate ineligible and must retain
        // that seed direction. The production default remains unchanged.
        for (height, min_snr) in [(4.0, 10.0), (40.0, 3.0)] {
            let p = TraceParams {
                min_snr,
                integ_s: 1.5,
                ..Default::default()
            };
            let (spec, received) = qualified_slope_scene(height);
            let mut original: Option<(f64, (f64, f64, f64))> = None;
            let mut eligible = 0;
            for i in 0..=200 {
                let slope = -25.0 + i as f64 * 0.25;
                if let Some(peak) = ridge_peak(&spec, 200, received[200], slope, p.band, 24.0, 15) {
                    if original.is_none_or(|best| peak.2 > best.1.2) {
                        original = Some((slope, peak));
                    }
                    eligible += usize::from(peak.1 >= p.min_snr && peak.2 >= p.min_z);
                }
            }
            let original = original.unwrap();
            if height == 4.0 {
                assert_eq!(eligible, 0, "no candidate meets the requested SNR");
                assert_ne!(original.0, 0.0, "the fallback must preserve a nonzero seed");
                assert!(ridge_trace(&spec, &[(20.0, received[200])], &p).is_empty());
            } else {
                assert!(original.1.1 >= p.min_snr && original.1.2 >= p.min_z);
            }
            assert_eq!(
                best_slope(
                    &spec,
                    200,
                    received[200],
                    0.0,
                    25.0,
                    0.25,
                    &p,
                    24.0,
                    15,
                    true
                ),
                Some(original)
            );
            assert_eq!(
                seed_slope(&spec, 200, received[200], &p, 24.0, 15),
                original.0,
                "the new initializer changed an original seed direction"
            );
        }
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let (mut blank, _) = qualified_slope_scene(0.0);
        assert!(ridge_trace(&blank, &[(20.0, 100.0)], &p).is_empty());
        blank.db.fill(0.0);
        assert!(ridge_trace(&blank, &[(20.0, 100.0)], &p).is_empty());
    }

    fn seed_control_scene(ridge: impl Fn(usize) -> Option<(f64, f64)>) -> Spec {
        let t: Vec<_> = (0..=80).map(|i| f64::from(i) * 0.1).collect();
        let f: Vec<_> = (0..=400).map(|i| 900.0 + f64::from(i) * 0.5).collect();
        let mut db = Vec::with_capacity(t.len() * f.len());
        for &frequency in &f {
            for (j, &time) in t.iter().enumerate() {
                let signal = ridge(j).map_or(0.0, |(center, height)| {
                    height * (-0.5 * ((frequency - center) / 4.0).powi(2)).exp()
                });
                db.push(
                    (signal
                        + 0.08 * (1.7 * frequency).sin()
                        + 0.05 * (7.0 * frequency + 13.0 * time).cos()) as f32,
                );
            }
        }
        Spec {
            t,
            f,
            db,
            meta: SpecMeta {
                sr: 4000,
                win_s: 0.5,
                hop_s: 0.1,
                nfft: 8000,
                df: 0.5,
                fmin: 900.0,
                fmax: 1100.0,
                norm: "analytic seed control".into(),
            },
        }
    }

    #[test]
    fn local_seed_motion_still_needs_full_integration_support() {
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let (j, frequency, slope) = (40, 1000.0, -43.5);
        // All three short profiles see a bright moving ridge, but it is present
        // for only five frames: its full-integration SNR stays below the gate.
        let spec = seed_control_scene(|frame| {
            (frame.abs_diff(j) <= 2)
                .then_some((frequency + slope * (frame as f64 - j as f64) * 0.1, 12.0))
        });
        let peaks: Vec<_> = (j - 1..=j + 1)
            .map(|frame| {
                ridge_profile(
                    &spec,
                    frame,
                    frequency,
                    0.0,
                    p.band,
                    24.0,
                    1,
                    PeakChoice::StrongestQualified {
                        min_snr: p.min_snr,
                        min_z: p.min_z,
                    },
                )
                .filter(|peak| peak.qualified)
                .expect("the short-lived ridge must supply nearby observed peaks")
                .values
                .0
            })
            .collect();
        assert!(peaks[0] > peaks[1] && peaks[1] > peaks[2]);
        let observed_slope = (peaks[2] - peaks[0]) / (spec.t[j + 1] - spec.t[j - 1]);
        assert!(observed_slope < -25.0, "{observed_slope}");
        assert!(
            best_slope(
                &spec,
                j,
                frequency,
                observed_slope,
                1.0,
                0.5,
                &p,
                24.0,
                15,
                false,
            )
            .is_none(),
            "short motion must still fail the full integration gate"
        );
        let original = best_slope(&spec, j, frequency, 0.0, 25.0, 0.25, &p, 24.0, 15, true)
            .unwrap()
            .0;
        assert_eq!(seed_slope(&spec, j, frequency, &p, 24.0, 15), original);
        assert!(ridge_trace(&spec, &[(spec.t[j], frequency)], &p).is_empty());
    }

    #[test]
    fn shifted_seed_profiles_still_require_full_and_endpoint_support() {
        let p = TraceParams {
            integ_s: 1.2,
            ..Default::default()
        };
        let (j, frequency, half) = (40, 1000.0, 12);
        for sign in [-1.0, 1.0] {
            for kind in ["reset", "burst"] {
                let spec = seed_control_scene(|frame| {
                    if kind == "burst" {
                        (frame.abs_diff(j) <= 2)
                            .then_some((frequency + sign * 6.8 * (frame as f64 - j as f64), 12.0))
                    } else {
                        let phase = (frame as isize - j as isize + 10).rem_euclid(20) as f64 - 10.0;
                        Some((frequency + sign * 6.8 * phase, 18.0))
                    }
                });
                let guide = sign * 25.0;
                let peaks: Vec<_> = (j - 1..=j + 1)
                    .map(|frame| {
                        ridge_profile(
                            &spec,
                            frame,
                            frequency + guide * (spec.t[frame] - spec.t[j]),
                            guide,
                            p.band,
                            24.0,
                            1,
                            PeakChoice::StrongestQualified {
                                min_snr: p.min_snr,
                                min_z: p.min_z,
                            },
                        )
                        .filter(|peak| peak.qualified)
                        .expect("the shifted short profiles must observe local motion")
                        .values
                        .0
                    })
                    .collect();
                let observed_slope = (peaks[2] - peaks[0]) / (spec.t[j + 1] - spec.t[j - 1]);
                assert!(sign * observed_slope > 25.0);
                let candidate = best_slope(
                    &spec,
                    j,
                    frequency,
                    observed_slope,
                    1.0,
                    0.5,
                    &p,
                    24.0,
                    half,
                    false,
                );
                if kind == "burst" {
                    assert!(candidate.is_none(), "a five-frame burst lacks full support");
                } else {
                    assert!(
                        candidate.is_some(),
                        "the reset must reach the independent endpoint check"
                    );
                }
                let original =
                    best_slope(&spec, j, frequency, 0.0, 25.0, 0.25, &p, 24.0, half, true)
                        .unwrap()
                        .0;
                assert_eq!(
                    seed_slope(&spec, j, frequency, &p, 24.0, half),
                    original,
                    "{kind}, sign {sign}: brief or resetting motion must not supply a seed"
                );
            }
        }
    }

    #[test]
    fn seed_recovery_preserves_stationary_jumping_and_resetting_controls() {
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let (j, frequency) = (40, 1000.0);
        for kind in ["steady", "single jump", "reset", "one-frame burst", "blank"] {
            let spec = seed_control_scene(|frame| match kind {
                "steady" => Some((frequency, 18.0)),
                "single jump" => Some((
                    if frame < j {
                        frequency + 8.0
                    } else {
                        frequency
                    },
                    18.0,
                )),
                "reset" => {
                    // The short overlapping profiles and full integration can
                    // accept one bright descent. Its endpoint frequencies have
                    // no observed support after the tone resets every 0.8 s.
                    let phase = (frame as isize - j as isize + 3).rem_euclid(8) as f64 - 3.0;
                    Some((frequency - 4.35 * phase, 18.0))
                }
                "one-frame burst" => (frame == j).then_some((frequency, 18.0)),
                _ => None,
            });
            for (frame, center) in [
                (j, frequency),
                (j, frequency + 50.0),
                (0, frequency),
                (80, frequency),
            ] {
                let original =
                    best_slope(&spec, frame, center, 0.0, 25.0, 0.25, &p, 24.0, 15, true)
                        .map_or(0.0, |peak| peak.0);
                assert_eq!(
                    seed_slope(&spec, frame, center, &p, 24.0, 15),
                    original,
                    "{kind}: unsupported recovery from frame {frame}, frequency {center}"
                );
            }
            if matches!(kind, "blank" | "one-frame burst") {
                assert!(ridge_trace(&spec, &[(spec.t[j], frequency)], &p).is_empty());
            }
        }
    }

    #[test]
    fn an_out_of_band_shoulder_can_seed_a_direction_but_never_a_point() {
        // Use the tracing cadence and full integration context, so the seed's
        // wide slope scan cannot alias the line between sparsely sampled frames.
        let (mut spec, _) = qualified_slope_scene(0.0);
        let nt = spec.nt();
        for (row, &frequency) in spec.db.chunks_mut(nt).zip(&spec.f) {
            row.fill((30.0 * (-0.5 * ((frequency - 107.0) / 2.0).powi(2)).exp()) as f32);
        }
        let p = TraceParams {
            integ_s: 1.5,
            ..Default::default()
        };
        let old = ridge_peak(&spec, 200, 100.0, 0.0, p.band, 24.0, 15).unwrap();
        assert!(old.1 >= p.min_snr && old.2 >= p.min_z, "{old:?}");
        assert_eq!(
            best_slope(&spec, 200, 100.0, 0.0, 0.0, 1.0, &p, 24.0, 15, true),
            Some((0.0, old)),
        );
        assert!(best_slope(&spec, 200, 100.0, 0.0, 0.0, 1.0, &p, 24.0, 15, false).is_none());
        assert!(ridge_trace(&spec, &[(20.0, 100.0)], &p).is_empty());
    }

    #[test]
    fn guided_peak_requires_a_qualified_local_maximum() {
        let p = TraceParams::default();
        for (near_height, expected) in [(6.0, 100.0), (2.0, 104.0)] {
            let spec = profile_spec(&[(100.0, near_height), (104.0, 12.0)]);
            let strongest = ridge_peak(&spec, 1, 100.1, 0.0, 5.0, 12.0, 1).unwrap();
            assert!((strongest.0 - 104.0).abs() < 0.1, "{strongest:?}");
            let guided = guided_ridge_peak(
                &spec,
                1,
                100.1,
                |_| 0.0,
                5.0,
                12.0,
                1,
                p.min_snr,
                p.min_z,
                None,
            )
            .unwrap();
            // A qualified nearer ridge wins despite being weaker. A nearer noise bump
            // below the unchanged SNR gate must not hide a valid, more distant ridge.
            assert!((guided.0 - expected).abs() < 0.1, "{guided:?}");
        }
        let edge = profile_spec(&[(105.5, 16.0)]);
        assert!(edge.bilinear(1.0, 105.0).unwrap() as f64 > p.min_snr);
        assert!(
            guided_ridge_peak(
                &edge,
                1,
                100.0,
                |_| 0.0,
                5.0,
                12.0,
                1,
                p.min_snr,
                p.min_z,
                None
            )
            .is_none(),
            "a strong band-edge shoulder is not a local maximum"
        );
    }

    /// A slope error smears a ridge into a broad hump, and ripple on the hump makes local
    /// maxima next to the model. Taking one would make the trace confirm its own model:
    /// on a real recording this lowered the fit RMS and took v and d far from the truth.
    #[test]
    fn guided_peak_ignores_ripple_on_a_stronger_ridge() {
        let p = TraceParams::default();
        let spec = spec_from_profile(|f| {
            12.0 * (-0.5 * ((f - 102.0) / 3.0).powi(2)).exp()
                + 0.5 * (std::f64::consts::TAU * f).sin()
        });
        let guided = guided_ridge_peak(
            &spec,
            1,
            100.0,
            |_| 0.0,
            5.0,
            12.0,
            1,
            p.min_snr,
            p.min_z,
            None,
        )
        .unwrap();
        assert!((guided.0 - 102.25).abs() < 0.15, "{guided:?}");
    }

    #[test]
    fn guided_frequency_is_invariant_to_sloping_row_normalisation() {
        let p = TraceParams::default();
        for center in [100.04, 100.13, 100.22] {
            for slope in [-0.4, 0.0, 0.4] {
                for baseline in [-65.0, 0.0, 35.0] {
                    // A concave log-spectrum has an independently known sub-bin vertex.
                    // Subtracting a linear row background moves that vertex by slope / 8.
                    let mut spec =
                        spec_from_profile(|f| (40.0 - 4.0 * (f - center).powi(2)).max(0.0));
                    let background: Vec<f32> = spec
                        .f
                        .iter()
                        .map(|f| (baseline + slope * (f - 100.0)) as f32)
                        .collect();
                    let nt = spec.nt();
                    for (row, offset) in spec.db.chunks_mut(nt).zip(&background) {
                        for value in row {
                            *value -= offset;
                        }
                    }
                    let peak = |offsets| {
                        guided_ridge_peak(
                            &spec,
                            1,
                            100.0,
                            |_| 0.0,
                            5.0,
                            12.0,
                            1,
                            p.min_snr,
                            p.min_z,
                            offsets,
                        )
                        .unwrap()
                    };
                    let normalized = peak(None);
                    let calibrated = peak(Some(background.as_slice()));
                    assert!(
                        (calibrated.0 - center).abs() < 2e-5,
                        "center={center}, slope={slope}, baseline={baseline}: {calibrated:?}"
                    );
                    assert_eq!((calibrated.1, calibrated.2), (normalized.1, normalized.2));
                    if slope != 0.0 {
                        assert!((normalized.0 - center).abs() > 0.045, "{normalized:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn background_restoration_keeps_a_sub_bin_vertex_inside_a_basin_boundary() {
        for direction in [-1.0, 1.0] {
            let level = |f: f64| match (((f - 100.0) / 0.25) * direction).round() as i32 {
                -2 => 16.0,
                -1 => 8.0,
                0 => 12.0,
                1 => 10.0,
                2 => 4.0,
                _ => 0.0,
            };
            let spec = spec_from_profile(level);
            let background: Vec<f32> = spec
                .f
                .iter()
                .map(|&f| {
                    let bin = (f - 100.0) / spec.df() * direction;
                    let raw = (12.225 - 2.5 * (bin + 0.7).powi(2)).max(0.0);
                    (raw - level(f)) as f32
                })
                .collect();
            let peak = |offsets| {
                guided_ridge_peak(&spec, 1, 100.0, |_| 0.0, 5.0, 12.0, 1, 3.0, 4.0, offsets)
                    .unwrap()
            };
            let normalized = peak(None);
            let restored = peak(Some(background.as_slice()));
            // The nearer normalised peak clears its separating valley by 4 dB.
            // Its raw neighbours [12, 11, 5] have a vertex at -0.7 bins, between
            // the selected bin and the valley at -1. Mirror both directions.
            let expected = 100.0 - 0.7 * spec.df() * direction;
            let normalized_vertex = 100.0 + spec.df() * direction / 6.0;
            assert!(
                (normalized.0 - normalized_vertex).abs() < 2e-5,
                "{normalized:?}"
            );
            assert!((restored.0 - expected).abs() < 2e-5, "{restored:?}");
            assert_eq!((restored.1, restored.2), (normalized.1, normalized.2));
        }
    }

    #[test]
    fn background_restoration_follows_the_curve_at_fractional_frequencies() {
        let center = 100.13;
        let along = |t: f64| 0.37 * (t - 1.0) + 0.19 * (t - 1.0).powi(2);
        let mut raw = spec_from_profile(|_| 0.0);
        let nt = raw.nt();
        for (row, &frequency) in raw.db.chunks_mut(nt).zip(&raw.f) {
            for (value, &time) in row.iter_mut().zip(&raw.t) {
                *value = (40.0 - 4.0 * (frequency - center - along(time)).powi(2)).max(0.0) as f32;
            }
        }
        let background: Vec<f32> = raw
            .f
            .iter()
            .map(|f| (-60.0 + 0.4 * (f - 100.0) + 0.01 * (f - 100.0).powi(2)) as f32)
            .collect();
        let mut normalized = raw.clone();
        for (row, offset) in normalized.db.chunks_mut(nt).zip(&background) {
            for value in row {
                *value -= offset;
            }
        }
        // Neither the guide nor the path lands on FFT bins. Reconstruction must restore
        // the background at each sampled frequency, including the curved path endpoints.
        let expected =
            guided_ridge_peak(&raw, 1, 100.07, along, 5.0, 12.0, 1, 3.0, 4.0, None).unwrap();
        let restored = guided_ridge_peak(
            &normalized,
            1,
            100.07,
            along,
            5.0,
            12.0,
            1,
            3.0,
            4.0,
            Some(&background),
        )
        .unwrap();
        assert!((expected.0 - center).abs() < 2e-5, "{expected:?}");
        assert!(
            (restored.0 - expected.0).abs() < 2e-5,
            "{restored:?} vs {expected:?}"
        );
    }

    #[test]
    fn noise_exclusion_keeps_the_original_peak_and_raw_position_bounds() {
        let outside = profile_spec(&[(105.5, 16.0)]);
        assert!(
            guided_ridge_peak_with_exclusion(
                &outside,
                1,
                100.0,
                |_| 0.0,
                5.0,
                8.0,
                12.0,
                1,
                3.0,
                4.0,
                None,
                5.0,
            )
            .is_none()
        );
        // The normalized vertex is inside the 5 Hz position band; restoring the
        // row background would move it just outside. A wider noise exclusion
        // must retain that vertex, as the original positional guard did.
        let spec = spec_from_profile(|f| (40.0 - 4.0 * (f - 104.95).powi(2)).max(0.0));
        let background: Vec<f32> = spec.f.iter().map(|f| (1.2 * (f - 100.0)) as f32).collect();
        let peak = guided_ridge_peak_with_exclusion(
            &spec,
            1,
            100.0,
            |_| 0.0,
            5.0,
            8.0,
            12.0,
            1,
            3.0,
            4.0,
            Some(&background),
            5.0,
        )
        .unwrap();
        assert!((peak.0 - 104.95).abs() < 2e-5, "{peak:?}");
    }

    #[test]
    fn raw_only_fallback_keeps_a_farther_qualified_local_vertex() {
        // The original peak restores outside the ten-Hz position bound. Its
        // nearest normalised fallback has a convex raw neighbourhood, while a
        // farther qualified peak has a local raw vertex just inside the bound.
        let f: Vec<_> = (0..35).map(|i| 100.0 - 16.95 + i as f64).collect();
        let mut normalized = [0.0_f32; 35];
        for (index, value) in [
            (6, 15.0),
            (7, 9.0),
            (8, 13.0),
            (9, -10.0),
            (25, 8.0),
            (26, 15.0),
            (27, 10.0),
        ] {
            normalized[index] = value;
        }
        let mut background = [0.0; 35];
        for (index, raw) in [
            (5, 0.0),
            (6, 3.02),
            (7, 4.0),
            (8, 0.0),
            (9, 4.0),
            (25, 0.0),
            (26, 3.02),
            (27, 4.0),
        ] {
            background[index] = raw - normalized[index];
        }
        let spec = Spec {
            t: vec![0.0, 1.0, 2.0],
            f,
            db: normalized.iter().flat_map(|&value| [value; 3]).collect(),
            meta: SpecMeta {
                sr: 1000,
                win_s: 1.0,
                hop_s: 1.0,
                nfft: 1000,
                df: 1.0,
                fmin: 83.05,
                fmax: 117.05,
                norm: "analytic qualified peaks with local raw vertices".into(),
            },
        };
        let measured = |position_band| {
            guided_raw_ridge_peak(
                &spec,
                1,
                100.0,
                |_| 0.0,
                12.0,
                12.0,
                16.95,
                1,
                3.0,
                4.0,
                &background,
                position_band,
            )
        };
        let original = measured(12.0).unwrap();
        assert!(original.0 > 110.0, "{original:?}");
        let recovered = measured(10.0).unwrap();
        let expected = 100.0 - 10.95 + 0.5 * (0.0 - 4.0) / (0.0 - 2.0 * 3.02 + 4.0);
        assert!((recovered.0 - expected).abs() < 2e-5, "{recovered:?}");
        assert!((recovered.0 - 100.0).abs() <= 10.0);
    }

    #[test]
    fn raw_calibration_recovers_a_physical_ridge_beside_an_unusable_nearer_vertex() {
        // Reuse independently solved reception frequencies, not a guide-generated trace.
        // A linear row background displaces the broad nearer peak's raw vertex by
        // 0.5 Hz, beyond its three-bin neighbourhood. The narrower aircraft peak's
        // 0.1 Hz correction is local and restores the known physical frequency.
        // This is spectral evidence only, not PCM or a localization result.
        for direction in [-1.0, 1.0] {
            for height in [0.0, 2.0, 30.0] {
                let (mut spec, received) = qualified_slope_scene(0.0);
                let background: Vec<f32> = spec
                    .f
                    .iter()
                    .map(|&f| (12.0 * direction * (f - 100.0)) as f32)
                    .collect();
                let nt = spec.nt();
                for (row, &frequency) in spec.db.chunks_mut(nt).zip(&spec.f) {
                    for (value, &ridge) in row.iter_mut().zip(&received) {
                        *value = ((30.0 - 12.0 * (frequency - ridge - 3.0 * direction).powi(2))
                            .max(0.0)
                            + (height - 60.0 * (frequency - ridge + 0.1 * direction).powi(2))
                                .max(0.0)) as f32;
                    }
                }
                for j in (0..nt).step_by(20) {
                    let along = |t: f64| received[spec.frame_index(t)] - received[j];
                    let read = |guide, raw_only| {
                        profile_peak(
                            &spec,
                            j,
                            guide,
                            along,
                            4.0,
                            4.0,
                            16.0,
                            15,
                            PeakChoice::NearestQualified {
                                min_snr: 3.0,
                                min_z: 4.0,
                                position_band: 4.0,
                                require_raw_fallback: raw_only,
                            },
                            Some(&background),
                        )
                    };
                    let guide = received[j] + 3.0 * direction;
                    let original = read(guide, false).unwrap();
                    assert!(!original.local_raw_vertex);
                    assert!((original.values.0 - guide).abs() < spec.df());
                    let calibrated = guided_raw_ridge_peak(
                        &spec,
                        j,
                        guide,
                        along,
                        4.0,
                        4.0,
                        16.0,
                        15,
                        3.0,
                        4.0,
                        &background,
                        4.0,
                    );
                    if height < 3.0 {
                        assert!(
                            calibrated.is_none(),
                            "an absent or sub-SNR alternative must not supply a raw frequency"
                        );
                    } else {
                        let calibrated = calibrated.unwrap();
                        assert!(
                            (calibrated.0 - received[j]).abs() < spec.df(),
                            "direction={direction}, frame={j}: {calibrated:?}"
                        );
                        // An eligible nearest original keeps its exact frequency and scores.
                        let eligible = read(received[j], false).unwrap();
                        assert!(eligible.local_raw_vertex);
                        let retained = read(received[j], true).unwrap();
                        assert!(retained.local_raw_vertex);
                        assert_eq!(retained.values, eligible.values);
                    }
                }
            }
        }
    }

    #[test]
    fn metrology_requires_a_raw_vertex_at_the_qualified_peak() {
        let spec = spec_from_profile(|f| (40.0 - 4.0 * (f - 100.0).powi(2)).max(0.0));
        let measured = |background: &[f32]| {
            guided_raw_ridge_peak(
                &spec,
                1,
                100.0,
                |_| 0.0,
                5.0,
                5.0,
                12.0,
                1,
                3.0,
                4.0,
                background,
                5.0,
            )
        };
        for slope in [-0.4, 0.0, 0.4] {
            let background: Vec<_> = spec
                .f
                .iter()
                .map(|f| (slope * (f - 100.0)) as f32)
                .collect();
            let peak = measured(&background).unwrap();
            // Adding a linear background to the known parabola moves its vertex by slope/8.
            assert!((peak.0 - (100.0 + slope / 8.0)).abs() < 2e-5, "{peak:?}");
        }
        for background in [
            spec.f
                .iter()
                .map(|f| (100.0 * (f - 100.0).powi(2)) as f32)
                .collect::<Vec<_>>(),
            spec.f.iter().map(|f| (8.0 * (f - 100.0)) as f32).collect(),
            spec.f
                .iter()
                .map(|f| (1000.0 * (-0.5 * ((f - 106.0) / 3.0).powi(2)).exp()) as f32)
                .collect(),
        ] {
            let normalized =
                guided_ridge_peak(&spec, 1, 100.0, |_| 0.0, 5.0, 12.0, 1, 3.0, 4.0, None).unwrap();
            let tracing = guided_ridge_peak(
                &spec,
                1,
                100.0,
                |_| 0.0,
                5.0,
                12.0,
                1,
                3.0,
                4.0,
                Some(&background),
            )
            .unwrap();
            assert_eq!(tracing, normalized);
            assert!(measured(&background).is_none());
        }
    }

    #[test]
    fn restored_background_cannot_create_or_relocate_a_qualified_ridge() {
        fn peak(spec: &Spec, offsets: Option<&[f32]>) -> Option<(f64, f64, f64)> {
            let p = TraceParams::default();
            guided_ridge_peak(
                spec,
                1,
                100.0,
                |_| 0.0,
                5.0,
                12.0,
                1,
                p.min_snr,
                p.min_z,
                offsets,
            )
        }
        let shoulder = profile_spec(&[(105.5, 16.0)]);
        let background: Vec<f32> = shoulder
            .f
            .iter()
            .map(|f| (100.0 * (-0.5 * ((f - 100.0) / 0.5).powi(2)).exp()) as f32)
            .collect();
        assert!(peak(&shoulder, None).is_none());
        assert!(peak(&shoulder, Some(background.as_slice())).is_none());

        let spec = profile_spec(&[(100.0, 12.0)]);
        let normalized = peak(&spec, None).unwrap();
        for background in [
            // Positive raw curvature has no peak to interpolate.
            spec.f
                .iter()
                .map(|f| (100.0 * (f - 100.0).powi(2)) as f32)
                .collect::<Vec<_>>(),
            // A remote vertex cannot move the selected peak outside its own neighbourhood.
            spec.f
                .iter()
                .map(|f| (100.0 * (f - 100.0)) as f32)
                .collect::<Vec<_>>(),
        ] {
            assert_eq!(peak(&spec, Some(background.as_slice())), Some(normalized));
        }

        // A flattened noise floor also ends the selected lobe. A persistent tone that
        // normalisation removed beyond it must not become the calibrated frequency.
        let isolated = spec_from_profile(|f| (40.0 - 4.0 * (f - 100.0).powi(2)).max(0.0));
        let normalized = peak(&isolated, None).unwrap();
        let hum: Vec<_> = isolated
            .f
            .iter()
            .map(|f| (1000.0 * (-0.5 * ((f - 106.0) / 3.0).powi(2)).exp()) as f32)
            .collect();
        assert_eq!(peak(&isolated, Some(hum.as_slice())), Some(normalized));

        // Even inside a broad selected lobe, the raw vertex must stay inside the
        // existing position band. Its 6 Hz shift here exceeds the 5 Hz guide band.
        let broad = spec_from_profile(|f| (120.0 - 2.0 * (f - 100.0).powi(2)).max(0.0));
        let normalized = peak(&broad, None).unwrap();
        let tilted: Vec<_> = broad
            .f
            .iter()
            .map(|f| (24.0 * (f - 100.0)) as f32)
            .collect();
        assert_eq!(peak(&broad, Some(tilted.as_slice())), Some(normalized));
    }
}
