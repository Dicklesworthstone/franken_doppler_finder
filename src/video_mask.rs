//! Opaque, display-oriented rectangular masks for a lossless RGB video export.

use crate::video_sei::{self, Codec};
use fdop_core::audio;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;
use std::process::{Command, Stdio};
use std::str::FromStr;

#[derive(Clone, Debug)]
pub struct VideoMask {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl FromStr for VideoMask {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("invalid video mask '{value}': use X,Y,WIDTH,HEIGHT in display pixels");
        let mut fields = value.split(',');
        let mut number = || {
            let field = fields.next().ok_or_else(invalid)?.trim();
            field.parse::<u32>().map(|v| v as usize).map_err(|_| invalid())
        };
        let (x, y, width, height) = (number()?, number()?, number()?, number()?);
        if fields.next().is_some() || width == 0 || height == 0
            || x.checked_add(width).is_none() || y.checked_add(height).is_none()
        {
            return Err(invalid());
        }
        Ok(Self { x, y, width, height })
    }
}

fn mask_filter(masks: &[VideoMask]) -> String {
    // RGB has no chroma subsampling. A one-pixel-wide box therefore covers
    // exactly the requested display pixels, including on odd image dimensions.
    // Dropping alpha directly would expose RGB stored under transparent pixels.
    // Convert to packed RGBA first for the usual full-range RGB conversion,
    // then composite on black before exporting the opaque H.264 picture.
    let mut filter = String::from("format=rgba,format=gbrap,premultiply=inplace=1,format=rgb24");
    for m in masks {
        filter.push_str(&format!(
            ",drawbox=x={}:y={}:w={}:h={}:color=black:t=fill", m.x, m.y, m.width, m.height
        ));
    }
    filter.push_str(",sidedata=mode=delete");
    filter
}

pub(crate) fn configure(cmd: &mut Command, masks: &[VideoMask]) -> Result<(), String> {
    if masks.is_empty() {
        return Err("video masking requires at least one rectangle".into());
    }
    cmd.arg("-vf").arg(mask_filter(masks));
    cmd.args([
        "-c:v", "libx264rgb", "-qp", "0", "-pix_fmt", "rgb24",
        "-fps_mode:v", "passthrough", "-enc_time_base:v", "demux",
        "-bsf:v", Codec::H264.strip_filter(),
    ]);
    Ok(())
}

fn display_size(manifest: &mut BufReader<std::fs::File>) -> Result<(usize, usize), String> {
    for line in manifest.by_ref().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if let Some(value) = line.strip_prefix("#dimensions 0: ") {
            let size = value.split_once('x').and_then(|(w, h)| {
                Some((w.parse::<usize>().ok()?, h.parse::<usize>().ok()?))
            }).filter(|&(w, h)| w > 0 && h > 0);
            manifest.rewind().map_err(|e| e.to_string())?;
            return size.ok_or_else(|| "unreadable masked picture dimensions".into());
        }
        if !line.starts_with('#') {
            break;
        }
    }
    Err("missing masked picture dimensions".into())
}

fn check_bounds(masks: &[VideoMask], (width, height): (usize, usize)) -> Result<(), String> {
    for m in masks {
        if m.x + m.width > width || m.y + m.height > height {
            return Err(format!(
                "video mask {},{},{},{} extends outside the {width}x{height} displayed picture",
                m.x, m.y, m.width, m.height
            ));
        }
    }
    Ok(())
}

/// Inspect the actual stored pixels independently of FFmpeg's drawbox filter.
/// Read one packed RGB row at a time and check every mask across every frame.
fn black_pixels(
    mut rgb: impl BufRead,
    (width, height): (usize, usize),
    masks: &[VideoMask],
) -> Result<(), String> {
    check_bounds(masks, (width, height))?;
    let bytes = width.checked_mul(3).ok_or("masked picture row is too wide")?;
    let mut row = Vec::new();
    row.try_reserve_exact(bytes).map_err(|e| e.to_string())?;
    row.resize(bytes, 0_u8);
    let mut frames = 0_u64;
    while !rgb.fill_buf().map_err(|e| e.to_string())?.is_empty() {
        for y in 0..height {
            rgb.read_exact(&mut row).map_err(|e| format!("incomplete masked picture: {e}"))?;
            for m in masks {
                if (m.y..m.y + m.height).contains(&y)
                    && row[3 * m.x..3 * (m.x + m.width)].iter().any(|&v| v != 0)
                {
                    return Err(format!("video mask exposes nonblack pixels in frame {}", frames + 1));
                }
            }
        }
        frames += 1;
    }
    if frames == 0 {
        return Err("no decoded masked pictures".into());
    }
    Ok(())
}

fn verify_black(path: &Path, size: (usize, usize), masks: &[VideoMask]) -> Result<(), String> {
    let mut child = Command::new("ffmpeg")
        .env("AV_LOG_FORCE_NOCOLOR", "1")
        .args(["-nostdin", "-v", "repeat+level+warning", "-xerror", "-err_detect", "explode",
            "-abort_on", "empty_output_stream", "-protocol_whitelist", "file", "-i"])
        .arg(path)
        .args(["-map", "0:V:0", "-pix_fmt", "rgb24", "-threads:v", "1",
            "-fps_mode:v", "passthrough", "-f", "rawvideo", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot decode masked video: {e}"))?;
    let pixels = child.stdout.take().expect("piped masked video");
    let stderr = child.stderr.take().expect("piped mask diagnostics");
    std::thread::scope(|scope| {
        let diagnostics = scope.spawn(move || audio::read_publication_errors(stderr));
        let check = black_pixels(BufReader::new(pixels), size, masks);
        if check.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().map_err(|e| format!("waiting for masked video: {e}"))?;
        let errors = diagnostics.join().map_err(|_| "mask diagnostic reader failed")?
            .map_err(|e| e.to_string())?;
        check?;
        if !status.success() || !errors.is_empty() {
            return Err(format!("cannot verify the masked video ({status}): {errors}"));
        }
        Ok(())
    })
}

pub(crate) fn verify(staged: &Path, source: &Path, masks: &[VideoMask]) -> Result<(), String> {
    if masks.is_empty() || !matches!(Codec::probe(staged)?, Codec::H264) {
        return Err("expected a masked H.264 video".into());
    }
    Codec::H264.verify(staged, source)?;
    // A packet-copy or partial decode cannot certify a redaction. Compare the
    // full displayed reference after masking to every decoded output picture.
    let expected_filter = format!("{},setpts=PTS-STARTPTS", mask_filter(masks));
    let mut expected = video_sei::decoded_frame_hashes(source, &expected_filter)?;
    let size = display_size(&mut expected)?;
    check_bounds(masks, size)?;
    let actual = video_sei::decoded_frame_hashes(staged, "format=rgb24,setpts=PTS-STARTPTS")?;
    video_sei::compare_frame_hashes(expected, actual)
        .map_err(|e| format!("masked pictures or their timing could not be verified: {e}"))?;
    verify_black(staged, size, masks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_require_complete_integer_rectangles() {
        for invalid in ["0,0,0,1", "-1,0,2,2", "2.1,0,2,2", "1,2,3", "0,0,1,1,2"] {
            assert!(invalid.parse::<VideoMask>().is_err(), "{invalid}");
        }
        let outside = "2,0,2,1".parse::<VideoMask>().unwrap();
        assert!(check_bounds(&[outside], (3, 2)).is_err());
    }

    #[test]
    #[ignore = "requires FFmpeg with FFV1, libx264rgb and ffprobe"]
    fn transparent_source_pixels_cannot_reappear_outside_the_mask() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("layers.rgba");
        let source = dir.path().join("source.mkv");
        let staged = dir.path().join("masked.mp4");
        let rgba = [200, 10, 100, 0, 200, 10, 100, 127, 50, 60, 70, 255, 10, 200, 5, 255];
        std::fs::write(&raw, rgba.repeat(8)).unwrap();
        let ffmpeg = || {
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-nostdin", "-v", "error"]);
            cmd
        };
        let made = ffmpeg().args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s", "4x4", "-r", "2", "-i"])
            .arg(raw).args(["-c:v", "ffv1", "-pix_fmt", "bgra"]).arg(&source).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));

        let masks = ["2,0,1,4".parse().unwrap()];
        let mut export = ffmpeg();
        export.arg("-i").arg(&source).args(["-map", "0:V:0"]);
        configure(&mut export, &masks).unwrap();
        let made = export.arg(&staged).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        verify(&staged, &source, &masks).unwrap();
        let rgb = ffmpeg().arg("-i").arg(staged).args(["-map", "0:V:0", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
            .output().unwrap();
        assert!(rgb.status.success(), "{}", String::from_utf8_lossy(&rgb.stderr));
        // Transparent, half-transparent, explicitly masked, and opaque pixels.
        assert_eq!(rgb.stdout, [0, 0, 0, 100, 5, 50, 0, 0, 0, 10, 200, 5].repeat(8));
    }

    #[test]
    fn overlapping_masks_check_every_component_of_the_last_frame() {
        let masks = ["0,0,2,1".parse().unwrap(), "1,0,1,2".parse().unwrap()];
        let mut rgb = [0; 3 * 2 * 3 * 2];
        rgb[3 * 5] = 159; // outside both masks
        assert!(black_pixels(&rgb[..], (3, 2), &masks).is_ok());
        rgb[3 * (6 + 4) + 2] = 1; // blue channel, last frame, second rectangle
        assert!(black_pixels(&rgb[..], (3, 2), &masks).is_err());
        assert!(black_pixels(&rgb[..17], (3, 2), &masks).is_err());
        assert!(black_pixels(&[][..], (3, 2), &masks).is_err());
    }
}
