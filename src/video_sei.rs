//! Strip SEI or private JPEG marker segments from the selected coded video stream.

use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

mod hevc_config;

#[derive(Clone, Copy)]
pub(crate) enum Codec {
    H264,
    Hevc,
    Mjpeg,
}

impl Codec {
    pub(crate) fn scrub_configuration(self, file: &std::fs::File) -> Result<(), String> {
        if let Self::Hevc = self {
            hevc_config::scrub(file)
                .map_err(|e| format!("cannot clean staged HEVC configuration: {e}"))?;
        }
        Ok(())
    }

    pub(crate) fn probe(path: &Path) -> Result<Self, String> {
        let output = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                fdop_core::audio::OFFLINE_INPUT_PROTOCOLS,
                "-select_streams",
                "V:0",
                "-show_entries",
                "stream=codec_name,extradata_size",
                "-of",
                "json",
            ])
            .arg(path)
            .output()
            .map_err(|e| format!("cannot probe the video stream: {e}"))?;
        if !output.status.success() || !output.stderr.is_empty() {
            return Err(format!(
                "video stream probe failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        // Program-based containers repeat stream records under each program.
        // The top-level streams array contains the selected stream just once.
        let document: serde_json::Value = serde_json::from_slice(&output.stdout)
            .map_err(|e| format!("cannot read video stream probe: {e}"))?;
        match document["streams"][0]["codec_name"].as_str() {
            Some("h264") => Ok(Self::H264),
            Some("hevc") => Ok(Self::Hevc),
            // Opaque JPEG decoder configuration can contain data outside the
            // coded pictures. We only know how to clean self-contained packets.
            Some("mjpeg") if document["streams"][0]["extradata_size"].is_null()
                || document["streams"][0]["extradata_size"].as_u64() == Some(0) => Ok(Self::Mjpeg),
            Some("mjpeg") => Err("cannot verify Motion JPEG with separate decoder configuration".into()),
            _ => Err("video metadata stripping requires H.264, HEVC or Motion JPEG video".into()),
        }
    }

    pub(crate) fn strip_filter(self) -> &'static str {
        match self {
            Self::H264 => "filter_units=remove_types=6",
            Self::Hevc => "filter_units=remove_types=39|40",
            // APP1 (EXIF/XMP), APP13 (Photoshop/IPTC) and COM (comments).
            Self::Mjpeg => "filter_units=remove_types=225|237|254",
        }
    }

    pub(crate) fn verify(self, path: &Path, source: &Path) -> Result<(), String> {
        // Inspect Annex B packets *and* the decoder configuration. filter_units
        // may preserve SEI arrays in an MP4's hvcC even after stripping packets.
        // dump_extra also exposes these arrays when the clip has no key packet.
        let (convert, mux) = match self {
            Self::H264 => ("h264_mp4toannexb,dump_extra=freq=all", "h264"),
            Self::Hevc => ("hevc_mp4toannexb,dump_extra=freq=all", "hevc"),
            Self::Mjpeg => return verify_mjpeg(source, path),
        };
        let mut child = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-abort_on",
                "empty_output_stream",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(path)
            .args([
                "-map",
                "0:V:0",
                "-c:v",
                "copy",
                "-bsf:v",
                convert,
                "-f",
                mux,
                "-",
                // Require a decodable coded picture in addition to inspecting the NALs.
                "-map",
                "0:V:0",
                "-frames:v",
                "1",
                "-f",
                "null",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot verify the staged video: {e}"))?;
        let stream = child.stdout.take().expect("piped video");
        std::thread::scope(|scope| {
            let scan = scope.spawn(move || self.inspect_nals(stream));
            let result = child
                .wait_with_output()
                .map_err(|e| format!("video verification: {e}"))?;
            scan.join()
                .map_err(|_| "video verification reader failed")??;
            if !result.status.success() || !result.stderr.is_empty() {
                return Err(format!(
                    "cannot verify the staged video ({}): {}",
                    result.status,
                    String::from_utf8_lossy(&result.stderr).trim()
                ));
            }
            Ok(())
        })
    }

    fn inspect_nals(self, mut stream: impl Read) -> Result<(), String> {
        let mut zeros = 0_u8;
        let mut header = false;
        let mut picture = false;
        let mut buffer = [0; 65536];
        loop {
            let n = stream
                .read(&mut buffer)
                .map_err(|e| format!("reading staged video: {e}"))?;
            if n == 0 {
                break;
            }
            for &byte in &buffer[..n] {
                if header {
                    let (sei, coded) = match self {
                        Self::Mjpeg => return Err("expected an Annex B video stream".into()),
                        Self::H264 => (byte & 31 == 6, matches!(byte & 31, 1..=5)),
                        Self::Hevc => (
                            matches!((byte >> 1) & 63, 39 | 40),
                            matches!((byte >> 1) & 63, 0..=9 | 16..=21),
                        ),
                    };
                    if sei {
                        return Err(
                            "staged video still carries SEI in its packets or codec configuration"
                                .into(),
                        );
                    }
                    picture |= coded;
                    header = false;
                } else if byte == 1 && zeros >= 2 {
                    header = true;
                }
                zeros = if byte == 0 {
                    zeros.saturating_add(1)
                } else {
                    0
                };
            }
        }
        if !picture || header {
            return Err(
                "staged video has no verifiable coded pictures or ends in a partial NAL header"
                    .into(),
            );
        }
        Ok(())
    }
}

/// Hash every decoded frame independently, including size, order and timing
/// relative to the first picture. Keep the frame records off the heap for long
/// recordings. A filter that drops a field or a picture must fail publication.
pub(crate) fn decoded_frame_hashes(path: &Path, filter: &str) -> Result<std::io::BufReader<std::fs::File>, String> {
    use std::io::Seek;
    let mut hashes = tempfile::tempfile().map_err(|e| format!("staging picture checksums: {e}"))?;
    let writer = hashes.try_clone().map_err(|e| e.to_string())?;
    let mut child = Command::new("ffmpeg")
        .env("AV_LOG_FORCE_NOCOLOR", "1")
        .args([
            "-nostdin", "-v", "repeat+level+warning", "-xerror", "-err_detect", "explode",
            "-abort_on", "empty_output_stream", "-protocol_whitelist",
            fdop_core::audio::OFFLINE_INPUT_PROTOCOLS, "-i",
        ])
        .arg(path)
        .args([
            "-map", "0:V:0", "-vf", filter, "-fps_mode", "passthrough",
            "-enc_time_base", "1:1000000", "-threads:v", "1",
            "-f", "framehash", "-hash", "sha256", "-",
        ])
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("checking decoded pictures: {e}"))?;
    let stderr = child.stderr.take().expect("piped FFmpeg diagnostics");
    let errors = fdop_core::audio::read_publication_errors(stderr);
    if errors.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| format!("waiting for picture checksums: {e}"))?;
    let errors = errors.map_err(|e| format!("reading decoder diagnostics: {e}"))?;
    if !status.success() || !errors.is_empty() {
        return Err(format!("cannot decode every picture ({status}): {errors}"));
    }
    hashes.rewind().map_err(|e| e.to_string())?;
    Ok(std::io::BufReader::new(hashes))
}

fn verify_mjpeg(source: &Path, path: &Path) -> Result<(), String> {
    if !matches!(Codec::probe(path)?, Codec::Mjpeg) {
        return Err("expected self-contained Motion JPEG output".into());
    }
    // Inspect the staged packets independently of FFmpeg's marker filter.
    if crate::jpeg_metadata::inspect_mjpeg_file(path, "0:V:0", true)? {
        return Err("staged Motion JPEG video still carries APP1, APP13 or comment metadata".into());
    }

    let filter = "setpts=PTS-STARTPTS";
    compare_frame_hashes(decoded_frame_hashes(source, filter)?, decoded_frame_hashes(path, filter)?)
}

pub(crate) fn compare_frame_hashes(
    before: impl std::io::BufRead,
    after: impl std::io::BufRead,
) -> Result<(), String> {
    let mut before = before.lines();
    let mut after = after.lines();
    let mut last_pts = None;
    loop {
        let expected = before.next().transpose().map_err(|e| e.to_string())?;
        let actual = after.next().transpose().map_err(|e| e.to_string())?;
        if expected != actual {
            return Err("video export changed its decoded pictures or timing".into());
        }
        let Some(record) = expected else {
            break;
        };
        // A reinitialized FFmpeg filter graph can reset PTS to zero midstream.
        // Two such manifests can match despite different picture display times.
        if let Some(fields) = record.strip_prefix("0,") {
            let pts = fields.split(',').nth(1)
                .and_then(|value| value.trim().parse::<i64>().ok())
                .ok_or("video verification found an unreadable picture timestamp")?;
            if last_pts.is_some_and(|previous| pts <= previous) {
                return Err("video verification found duplicate or regressing picture timestamps".into());
            }
            last_pts = Some(pts);
        }
    }
    if last_pts.is_none() {
        return Err("video verification produced no picture checksums".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_empty_or_header_only_manifests_cannot_verify_pictures() {
        for empty in [&b""[..], &b"#format: frame checksums\n#hash: SHA256\n"[..]] {
            assert!(compare_frame_hashes(empty, empty).is_err());
        }
    }

    #[test]
    fn picture_timestamps_must_advance_from_any_start() {
        let first = "0, 1000000, 1000000, 0, 64, hash1\n";
        for (second, valid) in [(1500000, true), (1000000, false), (500000, false)] {
            let both = format!("{first}0, {second}, {second}, 0, 64, hash2\n");
            assert_eq!(compare_frame_hashes(both.as_bytes(), both.as_bytes()).is_ok(), valid);
        }
    }

    #[test]
    fn checks_suffix_sei_across_read_boundaries_and_requires_coded_pictures() {
        let mut stream = vec![0_u8, 0, 1, 2, 1, 0x80]; // HEVC TRAIL_R picture
        stream.resize(65534, 0xaa);
        stream.extend([0, 0, 1, 80, 1, 0x80]); // HEVC suffix SEI
        assert!(
            Codec::Hevc
                .inspect_nals(stream.as_slice())
                .unwrap_err()
                .contains("SEI")
        );
        assert!(
            Codec::H264
                .inspect_nals(&[0, 0, 1, 0x67, 0x42, 0][..])
                .is_err()
        );
        assert!(Codec::H264.inspect_nals(&[][..]).is_err());
    }
}
