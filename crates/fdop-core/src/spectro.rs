//! Band-limited STFT spectrograms (frankenscipy `fsci_fft::rfft`), row-median normalisation,
//! bilinear sampling, binary save/load and PNG rendering with curve overlays.

use fsci_fft::{FftOptions, WorkerPolicy};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpecMeta {
    pub sr: u32,
    pub win_s: f64,
    pub hop_s: f64,
    pub nfft: usize,
    pub df: f64,
    pub fmin: f64,
    pub fmax: f64,
    /// How rows were normalised (e.g. "row-median over [t0,t1]").
    pub norm: String,
}

/// Spectrogram in dB, row-major `[f][t]` (one row per frequency bin).
#[derive(Clone, Debug)]
pub struct Spec {
    pub t: Vec<f64>,
    pub f: Vec<f64>,
    pub db: Vec<f32>,
    pub meta: SpecMeta,
}

/// Digitally empty STFT windows carry no background observation. Preserve the
/// full grid, including partially supported windows and nonfinite PCM. Complete
/// and wholly empty recordings need no mask and keep their original arithmetic.
pub(crate) fn pcm_frame_support(
    x: &[f32],
    sr: u32,
    win_s: f64,
    hop_s: f64,
    frames: usize,
) -> Option<Vec<bool>> {
    let win = (win_s * f64::from(sr)).round() as usize;
    let hop = ((hop_s * f64::from(sr)).round() as usize).max(1);
    let support: Vec<_> = (0..frames)
        .map(|i| {
            x[i * hop..i * hop + win]
                .iter()
                .any(|&sample| sample != 0.0)
        })
        .collect();
    let present = support.iter().filter(|&&observed| observed).count();
    (present > 0 && present < frames).then_some(support)
}

/// The time half of bilinear interpolation, reused while sampling many frequencies
/// along one integration frame. Keep the scalar sampler's f32 arithmetic and edge clamp.
#[derive(Clone, Copy)]
pub(crate) struct TimeSampler<'a> {
    spec: &'a Spec,
    t0: usize,
    wt: f32,
    df: f64,
}

impl TimeSampler<'_> {
    #[inline]
    pub(crate) fn sample(self, fq: f64) -> Option<f32> {
        let (nt, nf) = (self.spec.t.len(), self.spec.f.len());
        let fi = (fq - self.spec.f[0]) / self.df;
        if !(fi >= 0.0 && fi <= (nf - 1) as f64) {
            return None;
        }
        let fi = fi.min(nf as f64 - 1.000_001);
        let f0 = fi as usize;
        let (wt, wf) = (self.wt, (fi - f0 as f64) as f32);
        let a = self.spec.db[f0 * nt + self.t0];
        let b = self.spec.db[f0 * nt + self.t0 + 1];
        let c = self.spec.db[(f0 + 1) * nt + self.t0];
        let d = self.spec.db[(f0 + 1) * nt + self.t0 + 1];
        Some(a * (1.0 - wt) * (1.0 - wf) + b * wt * (1.0 - wf) + c * (1.0 - wt) * wf + d * wt * wf)
    }
}

impl Spec {
    pub fn nt(&self) -> usize {
        self.t.len()
    }
    pub fn nf(&self) -> usize {
        self.f.len()
    }
    #[inline]
    pub fn at(&self, fi: usize, ti: usize) -> f32 {
        self.db[fi * self.t.len() + ti]
    }
    pub fn row(&self, fi: usize) -> &[f32] {
        let nt = self.t.len();
        &self.db[fi * nt..(fi + 1) * nt]
    }
    pub fn dt(&self) -> f64 {
        if self.t.len() > 1 {
            self.t[1] - self.t[0]
        } else {
            self.meta.hop_s
        }
    }
    pub fn df(&self) -> f64 {
        if self.f.len() > 1 {
            self.f[1] - self.f[0]
        } else {
            self.meta.df
        }
    }

    /// Bilinear sample at (t, f); `None` outside the grid.
    #[inline]
    pub fn bilinear(&self, tq: f64, fq: f64) -> Option<f32> {
        let (nt, nf) = (self.t.len(), self.f.len());
        if nt < 2 || nf < 2 {
            return None;
        }
        let ti = (tq - self.t[0]) / self.dt();
        let fi = (fq - self.f[0]) / self.df();
        if !(ti >= 0.0 && fi >= 0.0 && ti <= (nt - 1) as f64 && fi <= (nf - 1) as f64) {
            return None;
        }
        let ti = ti.min(nt as f64 - 1.000_001);
        let fi = fi.min(nf as f64 - 1.000_001);
        let (t0, f0) = (ti as usize, fi as usize);
        let (wt, wf) = ((ti - t0 as f64) as f32, (fi - f0 as f64) as f32);
        let a = self.db[f0 * nt + t0];
        let b = self.db[f0 * nt + t0 + 1];
        let c = self.db[(f0 + 1) * nt + t0];
        let d = self.db[(f0 + 1) * nt + t0 + 1];
        Some(a * (1.0 - wt) * (1.0 - wf) + b * wt * (1.0 - wf) + c * (1.0 - wt) * wf + d * wt * wf)
    }

    /// Prepare a fixed time for repeated frequency queries. The time coordinate is
    /// still computed from the grid, even for a frame centre: rounding it to an integer
    /// would change the original interpolation at non-dyadic timestamps and the last frame.
    pub(crate) fn time_sampler(&self, tq: f64) -> Option<TimeSampler<'_>> {
        let (nt, nf) = (self.t.len(), self.f.len());
        if nt < 2 || nf < 2 {
            return None;
        }
        let ti = (tq - self.t[0]) / self.dt();
        if !(ti >= 0.0 && ti <= (nt - 1) as f64) {
            return None;
        }
        let ti = ti.min(nt as f64 - 1.000_001);
        let t0 = ti as usize;
        Some(TimeSampler {
            spec: self,
            t0,
            wt: (ti - t0 as f64) as f32,
            df: self.df(),
        })
    }

    /// Subtract each row's median over frames `[a, b)` (whole row when `None`): stationary hum
    /// and the noise floor go to ~0 dB.
    pub fn normalize_rows(&mut self, frames: Option<(usize, usize)>) {
        let _ = self.normalize_rows_with_offsets(frames);
    }

    /// Retain the removed frequency-dependent background for sub-bin metrology. Ridge
    /// qualification still uses the normalised spectrum; restoring these offsets locally
    /// prevents a sloping row background from moving a measured spectral peak.
    pub(crate) fn normalize_rows_with_offsets(
        &mut self,
        frames: Option<(usize, usize)>,
    ) -> Vec<f32> {
        let nt = self.t.len();
        let (a, b) = frames.unwrap_or((0, nt));
        let (a, b) = (a.min(nt), b.min(nt).max(a.min(nt) + 1).min(nt));
        let offsets = self
            .db
            .par_chunks_mut(nt)
            .map(|row| {
                let mut tmp: Vec<f32> = row[a..b].to_vec();
                let m = median_f32(&mut tmp);
                for v in row.iter_mut() {
                    *v -= m;
                }
                m
            })
            .collect();
        self.meta.norm = format!(
            "row-median over t=[{:.1},{:.1}]",
            self.t[a],
            self.t[b.saturating_sub(1)]
        );
        offsets
    }

    /// The same row median and raw offsets, using only windows containing PCM
    /// when an exact support mask is available. Empty frames keep their raw floor
    /// relative to that background; they are not replaced with observations.
    pub(crate) fn normalize_rows_with_support(&mut self, support: Option<&[bool]>) -> Vec<f32> {
        let Some(support) = support else {
            return self.normalize_rows_with_offsets(None);
        };
        let offsets = self
            .db
            .par_chunks_mut(support.len())
            .map(|row| {
                let mut observed: Vec<_> = row
                    .iter()
                    .zip(support)
                    .filter_map(|(&value, &present)| present.then_some(value))
                    .collect();
                let median = median_f32(&mut observed);
                for value in row {
                    *value -= median;
                }
                median
            })
            .collect();
        self.meta.norm = format!(
            "row-median over {} nonzero PCM frames of {}",
            support.iter().filter(|&&present| present).count(),
            support.len(),
        );
        offsets
    }

    /// Sub-spectrogram over frames `[a, b)` and bins `[fa, fb)`.
    pub fn crop(&self, a: usize, b: usize, fa: usize, fb: usize) -> Spec {
        let nt = self.t.len();
        let (b, fb) = (b.min(nt), fb.min(self.f.len()));
        let mut db = Vec::with_capacity((b - a) * (fb - fa));
        for fi in fa..fb {
            db.extend_from_slice(&self.db[fi * nt + a..fi * nt + b]);
        }
        Spec {
            t: self.t[a..b].to_vec(),
            f: self.f[fa..fb].to_vec(),
            db,
            meta: self.meta.clone(),
        }
    }

    pub fn frame_index(&self, t: f64) -> usize {
        (((t - self.t[0]) / self.dt()).round().max(0.0) as usize)
            .min(self.t.len().saturating_sub(1))
    }
    pub fn bin_index(&self, f: f64) -> usize {
        (((f - self.f[0]) / self.df()).round().max(0.0) as usize)
            .min(self.f.len().saturating_sub(1))
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut w = std::io::BufWriter::new(std::fs::File::create(path)?);
        w.write_all(b"FDSPEC01")?;
        let meta = serde_json::to_vec(&self.meta).map_err(std::io::Error::other)?;
        w.write_all(&(meta.len() as u32).to_le_bytes())?;
        w.write_all(&meta)?;
        w.write_all(&(self.t.len() as u64).to_le_bytes())?;
        w.write_all(&(self.f.len() as u64).to_le_bytes())?;
        for v in &self.t {
            w.write_all(&v.to_le_bytes())?;
        }
        for v in &self.f {
            w.write_all(&v.to_le_bytes())?;
        }
        for v in &self.db {
            w.write_all(&v.to_le_bytes())?;
        }
        w.flush()
    }

    pub fn load(path: &Path) -> std::io::Result<Spec> {
        let mut r = std::io::BufReader::new(std::fs::File::open(path)?);
        let mut magic = [0u8; 8];
        r.read_exact(&mut magic)?;
        if &magic != b"FDSPEC01" {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "not an fdop spectrogram",
            ));
        }
        let mut b4 = [0u8; 4];
        r.read_exact(&mut b4)?;
        let mut mb = vec![0u8; u32::from_le_bytes(b4) as usize];
        r.read_exact(&mut mb)?;
        let meta: SpecMeta = serde_json::from_slice(&mb).map_err(std::io::Error::other)?;
        let mut b8 = [0u8; 8];
        r.read_exact(&mut b8)?;
        let nt = u64::from_le_bytes(b8) as usize;
        r.read_exact(&mut b8)?;
        let nf = u64::from_le_bytes(b8) as usize;
        let mut rd_f64 = |n: usize| -> std::io::Result<Vec<f64>> {
            let mut buf = vec![0u8; n * 8];
            r.read_exact(&mut buf)?;
            Ok(buf
                .as_chunks::<8>()
                .0
                .iter()
                .map(|c| f64::from_le_bytes(*c))
                .collect())
        };
        let t = rd_f64(nt)?;
        let f = rd_f64(nf)?;
        let mut buf = vec![0u8; nt * nf * 4];
        r.read_exact(&mut buf)?;
        let db = buf
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect();
        Ok(Spec { t, f, db, meta })
    }
}

pub fn median_f32(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let k = v.len() / 2;
    let (_, m, _) = v.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    *m
}

pub fn median_f64(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let k = v.len() / 2;
    let (_, m, _) = v.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    *m
}

/// Periodic Hann window (scipy `get_window("hann", n)`).
pub fn hann(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos())
        .collect()
}

// Bound extra column-major storage independently of recording duration. Very wide bands
// still need one column; FFT scratch remains separate and private to each Rayon worker.
const STFT_BLOCK_FRAMES: usize = 256;
const STFT_BLOCK_VALUES: usize = (4 * 1024 * 1024) / std::mem::size_of::<f32>();

/// Hann STFT of `x` (sample rate `sr`), zero-padded so bins are <= `df_max` Hz, restricted to
/// `[fmin, fmax]`. Frame centres are `t_offset + (i*hop + nwin/2)/sr`. Returns raw dB
/// (power / (sum w)^2); call [`Spec::normalize_rows`] afterwards.
#[allow(clippy::too_many_arguments)]
pub fn stft_band_db(
    x: &[f32],
    sr: u32,
    win_s: f64,
    hop_s: f64,
    fmin: f64,
    fmax: f64,
    df_max: f64,
    t_offset: f64,
) -> Result<Spec, String> {
    let srf = sr as f64;
    let nwin = (win_s * srf).round() as usize;
    let hop = ((hop_s * srf).round() as usize).max(1);
    if nwin < 8 || x.len() < nwin {
        return Err(format!(
            "audio ({} samples) shorter than one {win_s} s window",
            x.len()
        ));
    }
    let nfft = nwin.max((srf / df_max).ceil() as usize).next_power_of_two();
    let df = srf / nfft as f64;
    let b0 = (fmin / df).ceil() as usize;
    let b1 = ((fmax / df).floor() as usize).min(nfft / 2);
    if b1 <= b0 + 1 {
        return Err("empty frequency band".into());
    }
    let nb = b1 - b0 + 1;
    let nfr = (x.len() - nwin) / hop + 1;
    let w = hann(nwin);
    let wsum: f64 = w.iter().sum();
    let norm = wsum * wsum;
    let opts = FftOptions::default().with_workers(WorkerPolicy::Exact(1));
    // Transform a bounded set of frames, then copy them into the final row-major
    // output. Keeping every column until the end would double the spectrogram's
    // storage and allocate a separate vector for every frame in a long recording.
    let block_frames = (STFT_BLOCK_VALUES / nb)
        .clamp(1, STFT_BLOCK_FRAMES)
        .min(nfr);
    let mut cols = vec![0f32; nb * block_frames];
    let mut db = vec![0f32; nb * nfr];
    for first in (0..nfr).step_by(block_frames) {
        let frames = block_frames.min(nfr - first);
        let block = &mut cols[..nb * frames];
        block.par_chunks_mut(nb).enumerate().for_each_init(
            || vec![0.0f64; nfft],
            |buf, (i, col)| {
                let s = (first + i) * hop;
                // Timestamp gaps and delayed tracks can contain hours of digital silence.
                // Keep their complete time grid and exact power floor without an FFT.
                // A partly supported window or nonfinite sample still takes the full path.
                if x[s..s + nwin].iter().all(|&sample| sample == 0.0) {
                    col.fill(-200.0);
                    return;
                }
                for (k, b) in buf.iter_mut().enumerate() {
                    *b = if k < nwin {
                        x[s + k] as f64 * w[k]
                    } else {
                        0.0
                    };
                }
                let spec = fsci_fft::rfft(buf, &opts).unwrap_or_default();
                for (fi, v) in col.iter_mut().enumerate() {
                    let (re, im) = spec.get(b0 + fi).copied().unwrap_or((0.0, 0.0));
                    *v = (10.0 * ((re * re + im * im) / norm + 1e-20).log10()) as f32;
                }
            },
        );
        drain_fft_traces();
        db.par_chunks_mut(nfr).enumerate().for_each(|(fi, row)| {
            for (ti, v) in row[first..first + frames].iter_mut().enumerate() {
                *v = block[ti * nb + fi];
            }
        });
    }
    let t = (0..nfr)
        .map(|i| t_offset + (i * hop) as f64 / srf + nwin as f64 / (2.0 * srf))
        .collect();
    let f = (b0..=b1).map(|k| k as f64 * df).collect();
    Ok(Spec {
        t,
        f,
        db,
        meta: SpecMeta {
            sr,
            win_s,
            hop_s: hop as f64 / srf,
            nfft,
            df,
            fmin,
            fmax,
            norm: "raw dB".into(),
        },
    })
}

/// fsci-fft appends a trace record per transform to a global log; drain it so long runs do
/// not accumulate memory.
pub fn drain_fft_traces() {
    let _ = fsci_fft::take_transform_traces();
}

/// A curve to draw over a spectrogram image.
pub struct Overlay {
    pub points: Vec<(f64, f64)>,
    pub color: [u8; 3],
    /// Draw as dots (trace samples) rather than a polyline (model curves).
    pub dots: bool,
}

fn colormap(x: f32) -> [u8; 3] {
    // perceptual "inferno"-like ramp: black -> purple -> orange -> pale yellow
    const STOPS: [(f32, [f32; 3]); 6] = [
        (0.0, [0.0, 0.0, 4.0]),
        (0.2, [40.0, 11.0, 84.0]),
        (0.4, [101.0, 21.0, 110.0]),
        (0.6, [188.0, 55.0, 84.0]),
        (0.8, [249.0, 142.0, 9.0]),
        (1.0, [252.0, 255.0, 164.0]),
    ];
    let x = x.clamp(0.0, 1.0);
    for w in STOPS.windows(2) {
        let (a, b) = (w[0], w[1]);
        if x <= b.0 {
            let u = (x - a.0) / (b.0 - a.0);
            return [
                (a.1[0] + u * (b.1[0] - a.1[0])) as u8,
                (a.1[1] + u * (b.1[1] - a.1[1])) as u8,
                (a.1[2] + u * (b.1[2] - a.1[2])) as u8,
            ];
        }
    }
    [252, 255, 164]
}

/// Axis decoration for [`render_png_axes`].
#[derive(Clone, Debug, Default)]
pub struct Axes {
    /// Drawn above the plot.
    pub title: String,
    /// Y ticks as (value in `spec.f` units, label); `None` = automatic ticks on `spec.f` in Hz.
    pub y_ticks: Option<Vec<(f64, String)>>,
}

/// Render to PNG (low frequencies at the bottom). Large spectrograms are max-pooled down to at
/// most `max_w` x `max_h` pixels. dB is mapped linearly over [vmin, vmax].
pub fn render_png(
    spec: &Spec,
    path: &Path,
    overlays: &[Overlay],
    vmin: f32,
    vmax: f32,
    max_w: usize,
    max_h: usize,
) -> Result<(), String> {
    if spec.nt() == 0 || spec.nf() == 0 {
        return Err("empty spectrogram".into());
    }
    let (w, h, img) = render_rgb(spec, overlays, vmin, vmax, max_w, max_h);
    write_png_rgb(path, w, h, &img)
}

/// [`render_png`] plus a title, a recording-time axis (m:ss) and a frequency axis.
#[allow(clippy::too_many_arguments)]
pub fn render_png_axes(
    spec: &Spec,
    path: &Path,
    overlays: &[Overlay],
    vmin: f32,
    vmax: f32,
    max_w: usize,
    max_h: usize,
    axes: &Axes,
) -> Result<(), String> {
    if spec.nt() == 0 || spec.nf() == 0 {
        return Err("empty spectrogram".into());
    }
    let (w, h, plot) = render_rgb(spec, overlays, vmin, vmax, max_w, max_h);
    let (sc, gw, gh) = (2usize, fdop_types::font::GLYPH_W, fdop_types::font::GLYPH_H);
    let (left, right, top, bottom) = (
        14 + 6 * (gw + 1) * sc,
        12,
        10 + gh * sc + 8,
        12 + gh * sc + 8,
    );
    let (cw, ch) = (w + left + right, h + top + bottom);
    let bg = [22u8, 22, 28];
    let fg = [225u8, 225, 230];
    let mut img: Vec<u8> = bg.iter().copied().cycle().take(cw * ch * 3).collect();
    for y in 0..h {
        let d = ((y + top) * cw + left) * 3;
        img[d..d + w * 3].copy_from_slice(&plot[y * w * 3..(y + 1) * w * 3]);
    }
    let mut cv = Canvas {
        w: cw,
        h: ch,
        rgb: &mut img,
    };
    cv.text(left as i64, 8, &axes.title, sc, fg);
    // time axis
    let (t0, t1) = (spec.t[0], spec.t[spec.nt() - 1]);
    let step = nice_step(
        (t1 - t0) / 9.0,
        &[
            1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0,
        ],
    );
    let mut tk = (t0 / step).ceil() * step;
    while tk <= t1 + 1e-9 {
        let x = left as i64 + ((tk - t0) / (t1 - t0).max(1e-9) * (w - 1) as f64).round() as i64;
        let y = (top + h) as i64;
        cv.vline(x, y, y + 5, fg);
        let s = mmss(tk);
        let tw = (s.chars().count() * (gw + 1) * sc) as i64;
        cv.text(x - tw / 2, y + 8, &s, sc, fg);
        tk += step;
    }
    // frequency axis
    let (f0, f1) = (spec.f[0], spec.f[spec.nf() - 1]);
    let ticks = axes.y_ticks.clone().unwrap_or_else(|| {
        let st = nice_step(
            (f1 - f0) / 6.0,
            &[
                0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 250.0, 500.0,
            ],
        );
        let mut v = Vec::new();
        let mut fk = (f0 / st).ceil() * st;
        while fk <= f1 + 1e-9 {
            v.push((
                fk,
                if st < 1.0 {
                    format!("{fk:.1}")
                } else {
                    format!("{fk:.0}")
                },
            ));
            fk += st;
        }
        v
    });
    for (fv, lab) in ticks {
        if !(f0..=f1).contains(&fv) {
            continue;
        }
        let y =
            top as i64 + ((1.0 - (fv - f0) / (f1 - f0).max(1e-12)) * (h - 1) as f64).round() as i64;
        cv.hline(left as i64 - 6, left as i64 - 1, y, fg);
        let tw = (lab.chars().count() * (gw + 1) * sc) as i64;
        cv.text(
            left as i64 - 9 - tw,
            y - (gh * sc / 2) as i64 + 1,
            &lab,
            sc,
            fg,
        );
    }
    cv.text(4, 8, "Hz", sc, fg);
    write_png_rgb(path, cw, ch, &img)
}

struct Canvas<'a> {
    w: usize,
    h: usize,
    rgb: &'a mut [u8],
}

impl Canvas<'_> {
    fn put(&mut self, x: i64, y: i64, c: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            let k = (y as usize * self.w + x as usize) * 3;
            self.rgb[k..k + 3].copy_from_slice(&c);
        }
    }
    fn vline(&mut self, x: i64, y0: i64, y1: i64, c: [u8; 3]) {
        for y in y0..=y1 {
            self.put(x, y, c);
        }
    }
    fn hline(&mut self, x0: i64, x1: i64, y: i64, c: [u8; 3]) {
        for x in x0..=x1 {
            self.put(x, y, c);
        }
    }
    fn text(&mut self, x: i64, y: i64, s: &str, scale: usize, c: [u8; 3]) {
        let adv = ((fdop_types::font::GLYPH_W + 1) * scale) as i64;
        for (i, ch) in s.chars().enumerate() {
            for gy in 0..fdop_types::font::GLYPH_H {
                for gx in 0..fdop_types::font::GLYPH_W {
                    if fdop_types::font::pixel(ch, gx, gy) {
                        for dy in 0..scale as i64 {
                            for dx in 0..scale as i64 {
                                self.put(
                                    x + i as i64 * adv + (gx * scale) as i64 + dx,
                                    y + (gy * scale) as i64 + dy,
                                    c,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Smallest step from `steps` that is at least `raw` (the last one if none is).
fn nice_step(raw: f64, steps: &[f64]) -> f64 {
    steps
        .iter()
        .copied()
        .find(|&s| s >= raw)
        .unwrap_or(steps[steps.len() - 1])
}

/// Recording time as m:ss (h:mm:ss past an hour).
pub fn mmss(t: f64) -> String {
    let s = t.max(0.0).round() as i64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Pixels of the plot area: max-pooled down to `max_w` x `max_h`, and stretched (nearest) to at
/// least 360 px tall so that narrow frequency bands stay readable.
fn render_rgb(
    spec: &Spec,
    overlays: &[Overlay],
    vmin: f32,
    vmax: f32,
    max_w: usize,
    max_h: usize,
) -> (usize, usize, Vec<u8>) {
    let (nt, nf) = (spec.nt(), spec.nf());
    let w = nt.min(max_w).max(1);
    let h = nf.max(max_h.min(360)).min(max_h).max(1);
    let mut img = vec![0u8; w * h * 3];
    for py in 0..h {
        let f_lo = (h - 1 - py) * nf / h;
        let f_hi = ((h - py) * nf / h).max(f_lo + 1);
        for px in 0..w {
            let t_lo = px * nt / w;
            let t_hi = ((px + 1) * nt / w).max(t_lo + 1);
            let mut m = f32::NEG_INFINITY;
            for fi in f_lo..f_hi {
                for ti in t_lo..t_hi {
                    m = m.max(spec.at(fi, ti));
                }
            }
            let c = colormap((m - vmin) / (vmax - vmin));
            img[(py * w + px) * 3..(py * w + px) * 3 + 3].copy_from_slice(&c);
        }
    }
    let (t0, t1) = (spec.t[0], spec.t[nt - 1]);
    let (f0, f1) = (spec.f[0], spec.f[nf - 1]);
    let to_px = |t: f64, f: f64| -> Option<(i64, i64)> {
        if !(t.is_finite() && f.is_finite()) || t < t0 || t > t1 || f < f0 || f > f1 {
            return None;
        }
        let x = ((t - t0) / (t1 - t0) * (w - 1) as f64).round() as i64;
        let y = ((1.0 - (f - f0) / (f1 - f0)) * (h - 1) as f64).round() as i64;
        Some((x, y))
    };
    let mut put = |x: i64, y: i64, c: [u8; 3]| {
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
            let k = (y as usize * w + x as usize) * 3;
            img[k..k + 3].copy_from_slice(&c);
        }
    };
    for ov in overlays {
        let mut prev: Option<(i64, i64)> = None;
        for &(t, f) in &ov.points {
            let p = to_px(t, f);
            match (p, ov.dots) {
                (Some((x, y)), true) => {
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)] {
                        put(x + dx, y + dy, ov.color);
                    }
                }
                (Some((x, y)), false) => {
                    if let Some((px, py)) = prev {
                        let n = (x - px).abs().max((y - py).abs()).max(1);
                        for s in 0..=n {
                            let xx = px + (x - px) * s / n;
                            let yy = py + (y - py) * s / n;
                            put(xx, yy, ov.color);
                            put(xx, yy + 1, ov.color);
                        }
                    }
                    prev = Some((x, y));
                }
                (None, _) => prev = None,
            }
        }
    }
    (w, h, img)
}

pub fn write_png_rgb(path: &Path, w: usize, h: usize, rgb: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(rgb).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_time_samples_match_scalar_interpolation_bit_for_bit() {
        for (nt, nf) in [(2, 2), (3, 41), (67, 161)] {
            for origin in [0.0, 1234.125, 1_000_000_000.0] {
                for (dt, df) in [(0.1, 0.25), (0.25, 0.1)] {
                    let spec = Spec {
                        t: (0..nt).map(|i| origin + i as f64 * dt).collect(),
                        f: (0..nf).map(|i| 80.0 + i as f64 * df).collect(),
                        db: (0..nt * nf)
                            .map(|i| (17.0 * (i as f64 * 0.731).sin()) as f32)
                            .collect(),
                        meta: SpecMeta {
                            sr: 4000,
                            win_s: 0.5,
                            hop_s: dt,
                            nfft: 16_384,
                            df,
                            fmin: 80.0,
                            fmax: 80.0 + (nf - 1) as f64 * df,
                            norm: "sampling oracle".into(),
                        },
                    };
                    let mut times: Vec<_> = (0..=3 * (nt - 1))
                        .map(|i| origin + i as f64 / 3.0 * dt)
                        .collect();
                    times.extend_from_slice(&spec.t);
                    times.extend([
                        spec.t[0].next_down(),
                        spec.t[nt - 1].next_up(),
                        f64::NAN,
                        f64::NEG_INFINITY,
                        f64::INFINITY,
                    ]);
                    let mut frequencies: Vec<_> = (0..=3 * (nf - 1))
                        .map(|i| 80.0 + i as f64 / 3.0 * df)
                        .collect();
                    frequencies.extend_from_slice(&spec.f);
                    frequencies.extend([
                        spec.f[0].next_down(),
                        spec.f[nf - 1].next_up(),
                        f64::NAN,
                        f64::NEG_INFINITY,
                        f64::INFINITY,
                    ]);
                    for tq in times {
                        let sampler = spec.time_sampler(tq);
                        for &fq in &frequencies {
                            assert_eq!(
                                sampler.and_then(|s| s.sample(fq)).map(f32::to_bits),
                                spec.bilinear(tq, fq).map(f32::to_bits),
                                "grid {nt}x{nf}, origin {origin}, steps {dt}/{df}, query {tq}/{fq}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn prepared_time_sampling_keeps_nonfinite_values_and_degenerate_grids() {
        let mut spec = Spec {
            t: vec![0.0, 0.1, 0.2],
            f: vec![80.0, 80.25, 80.5],
            db: vec![
                0.0,
                -0.0,
                2.0,
                f32::NAN,
                f32::INFINITY,
                1.0,
                -1.0,
                7.0,
                -5.0,
            ],
            meta: SpecMeta {
                sr: 4000,
                win_s: 0.5,
                hop_s: 0.1,
                nfft: 16_384,
                df: 0.25,
                fmin: 80.0,
                fmax: 80.5,
                norm: String::new(),
            },
        };
        for t in [0.0, 0.05, 0.1, 0.2] {
            for f in [80.0, 80.125, 80.25, 80.5] {
                assert_eq!(
                    spec.time_sampler(t)
                        .and_then(|s| s.sample(f))
                        .map(f32::to_bits),
                    spec.bilinear(t, f).map(f32::to_bits)
                );
            }
        }
        for n in [1, 0] {
            spec.t.truncate(n);
            assert!(spec.time_sampler(0.0).is_none());
            assert!(spec.bilinear(0.0, 80.0).is_none());
        }
        spec.t = vec![0.0, 0.1, 0.2];
        for n in [1, 0] {
            spec.f.truncate(n);
            assert!(spec.time_sampler(0.0).is_none());
            assert!(spec.bilinear(0.0, 80.0).is_none());
        }
    }

    #[test]
    fn blocked_stft_matches_direct_frames_bit_for_bit() {
        let sr = 512u32;
        let nwin = 128usize;
        let hop = 16usize;
        // A single frame, multiple full blocks with a tail, nonzero frequency
        // origins, zero padding, and a wide band that hits the byte budget first.
        for (nfr, fmin, fmax, df_max, offset, source) in [
            (1usize, 40.0, 160.0, 1.0, -4.25, "chirp"),
            (513, 0.0, 256.0, 1.0, 23.125, "chirp"),
            (257, 37.0, 181.0, 0.5, 0.0, "chirp"),
            (259, 0.0, 256.0, 0.0625, 2000.0, "chirp"),
            (513, 37.0, 181.0, 0.5, 23.125, "gapped aircraft"),
            (259, 0.0, 256.0, 1.0, -4.25, "signed silence"),
            (1, 0.0, 256.0, 1.0, 0.0, "nonfinite"),
            (1, 0.0, 256.0, 1.0, 0.0, "tiny signal"),
            (1, 0.0, 256.0, 1.0, 0.0, "hann edge"),
        ] {
            let mut rng = 0x1234_5678u32;
            let x: Vec<f32> = (0..nwin + (nfr - 1) * hop)
                .map(|i| {
                    match source {
                        "gapped aircraft" => {
                            // Starts and ends inside a block, so both transition frames
                            // and scratch reused after a silent block are exercised.
                            if !(4123..6139).contains(&i) {
                                return 0.0;
                            }
                            let t = i as f64 / sr as f64;
                            let tau = crate::physics::retarded_tau(
                                t,
                                10.0 - 900.0 / 343.0,
                                90.0,
                                900.0,
                                343.0,
                            );
                            let range = crate::physics::cv_radial(tau, 90.0, 900.0).0;
                            return (900.0 / range * (std::f64::consts::TAU * 100.0 * tau).sin())
                                as f32;
                        }
                        "signed silence" => return if i % 2 == 0 { 0.0 } else { -0.0 },
                        "nonfinite" => return if i == 63 { f32::NAN } else { 0.0 },
                        "tiny signal" => return if i == 63 { f32::from_bits(1) } else { 0.0 },
                        "hann edge" => return if i == 0 { 1.0 } else { 0.0 },
                        _ => {}
                    }
                    rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let noise = rng as f64 / u32::MAX as f64 - 0.5;
                    let t = i as f64 / sr as f64;
                    ((2.0 * std::f64::consts::PI * (41.0 * t + 3.0 * t * t)).sin()
                        + 0.2 * (2.0 * std::f64::consts::PI * 147.0 * t).sin()
                        + 0.1 * noise) as f32
                })
                .collect();
            let actual = stft_band_db(&x, sr, 0.25, 0.03125, fmin, fmax, df_max, offset).unwrap();
            let nfft = nwin
                .max((sr as f64 / df_max).ceil() as usize)
                .next_power_of_two();
            let df = sr as f64 / nfft as f64;
            let b0 = (fmin / df).ceil() as usize;
            let b1 = ((fmax / df).floor() as usize).min(nfft / 2);
            assert_eq!(actual.nt(), nfr);
            assert_eq!(actual.nf(), b1 - b0 + 1);
            assert_eq!(actual.meta.nfft, nfft);
            assert_eq!(
                actual.f,
                (b0..=b1).map(|k| k as f64 * df).collect::<Vec<_>>()
            );
            let w = hann(nwin);
            let wsum: f64 = w.iter().sum();
            let norm = wsum * wsum;
            let opts = FftOptions::default().with_workers(WorkerPolicy::Exact(1));
            for ti in 0..nfr {
                let mut buf = vec![0.0f64; nfft];
                for k in 0..nwin {
                    buf[k] = x[ti * hop + k] as f64 * w[k];
                }
                let fft = fsci_fft::rfft(&buf, &opts).unwrap_or_else(|error| {
                    // The public STFT already represents rejected nonfinite FFTs
                    // by its power floor; ordinary oracle failures remain errors.
                    assert_eq!(source, "nonfinite", "{error:?}");
                    Vec::new()
                });
                for (fi, k) in (b0..=b1).enumerate() {
                    let (re, im) = if source == "nonfinite" && fft.is_empty() {
                        (0.0, 0.0)
                    } else {
                        fft[k]
                    };
                    let expected = (10.0 * ((re * re + im * im) / norm + 1e-20).log10()) as f32;
                    assert_eq!(
                        actual.at(fi, ti).to_bits(),
                        expected.to_bits(),
                        "frame {ti}, bin {k}, {nfr} frames, df_max {df_max}, {source}"
                    );
                }
                assert_eq!(
                    actual.t[ti],
                    offset + (ti * hop) as f64 / sr as f64 + nwin as f64 / (2.0 * sr as f64)
                );
                if ti % STFT_BLOCK_FRAMES == 0 {
                    drain_fft_traces();
                }
            }
            drain_fft_traces();
        }
    }

    #[test]
    fn tone_lands_in_right_bin_and_normalises() {
        let sr = 4000u32;
        let x: Vec<f32> = (0..sr as usize * 20)
            .map(|i| (2.0 * std::f64::consts::PI * 123.4 * i as f64 / sr as f64).sin() as f32)
            .collect();
        let mut s = stft_band_db(&x, sr, 1.0, 0.25, 40.0, 700.0, 0.25, 0.0).unwrap();
        assert_eq!(s.meta.nfft, 16384);
        let mid = s.nt() / 2;
        let (mut best, mut bf) = (f32::MIN, 0.0);
        for fi in 0..s.nf() {
            if s.at(fi, mid) > best {
                best = s.at(fi, mid);
                bf = s.f[fi];
            }
        }
        assert!((bf - 123.4).abs() < 0.3, "raw peak at {bf}");
        s.normalize_rows(None);
        let v = s.bilinear(s.t[mid], 123.4).unwrap();
        assert!(v.abs() < 1.0, "row-normalised constant tone ~0 dB, got {v}");
        assert!((s.t[0] - 0.5).abs() < 1e-12);
    }
}
