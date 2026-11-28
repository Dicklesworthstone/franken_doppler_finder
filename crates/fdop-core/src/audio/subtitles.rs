//! Inspect embedded text captions for explicitly labelled GPS coordinate pairs.
use super::AudioProbe;
use serde::Serialize;
use std::io::{self, BufRead, Read};
use std::process::Stdio;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleStatus {
    NoRecognizedCoordinates,
    CoordinatesDetected,
    Uninspected,
}

#[derive(Debug, Serialize)]
pub struct SubtitleAudit {
    pub stream_index: u64,
    pub codec: String,
    pub status: SubtitleStatus,
}

impl SubtitleAudit {
    pub fn requires_review(&self) -> bool {
        self.status != SubtitleStatus::NoRecognizedCoordinates
    }
}

impl AudioProbe<'_> {
    /// Inspect each subtitle separately without retaining or reporting its text.
    pub fn audit_subtitles(&self) -> Result<Vec<SubtitleAudit>, String> {
        let streams = self.complete["streams"].as_array().ok_or("missing stream inventory")?;
        let mut results = Vec::new();
        for stream in streams.iter().filter(|s| s["codec_type"] == "subtitle") {
            let index = stream["index"].as_u64().ok_or("subtitle stream lacks an index")?;
            let codec = stream["codec_name"].as_str().unwrap_or("unknown");
            let status = match codec {
                "mov_text" | "subrip" | "ass" | "ssa" | "webvtt" | "text" => {
                    self.scan_subtitle_stream(index).unwrap_or(SubtitleStatus::Uninspected)
                }
                _ => SubtitleStatus::Uninspected,
            };
            results.push(SubtitleAudit { stream_index: index, codec: codec.to_owned(), status });
        }
        Ok(results)
    }

    fn scan_subtitle_stream(&self, index: u64) -> io::Result<SubtitleStatus> {
        // Use the same nested-input protocol policy as the whole-file probe. Map
        // its absolute stream index, so alternate subtitle tracks are independent.
        let mut child = self.access.command("ffmpeg")
            .args(["-nostdin", "-v", "error", "-xerror", "-i"])
            .arg(self.path)
            .args(["-map", &format!("0:{index}"), "-c:s", "srt", "-f", "srt", "pipe:1"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let stdout = child.stdout.take().expect("piped subtitles");
        let mut stderr = child.stderr.take().expect("piped diagnostics");
        std::thread::scope(|scope| {
            // Decoder errors can include caption text. Drain without retaining it.
            let diagnostics = scope.spawn(move || io::copy(&mut stderr, &mut io::sink()));
            let result = scan_subrip(io::BufReader::new(stdout));
            if result.is_err() {
                let _ = child.kill();
            }
            let status = child.wait()?;
            let error_bytes = diagnostics.join().map_err(|_| io::Error::other("subtitle error reader failed"))??;
            if !status.success() || error_bytes > 0 {
                return Ok(SubtitleStatus::Uninspected);
            }
            result
        })
    }
}

fn labelled_value(text: &str, label: &str, limit: f64) -> bool {
    text.match_indices(label).any(|(i, _)| {
        if i > 0 && (text.as_bytes()[i - 1].is_ascii_alphanumeric() || text.as_bytes()[i - 1] == b'_') {
            return false;
        }
        let rest = text[i + label.len()..].trim_start();
        let Some(rest) = rest.strip_prefix([':', '=']) else { return false };
        let number = rest.trim_start().split(|c: char| !(c.is_ascii_digit() || matches!(c, '+' | '-' | '.')))
            .next().unwrap_or("");
        number.parse::<f64>().is_ok_and(|v| v.abs() <= limit)
    })
}

// Counters and coordinate flags live for one cue. Bound even a single malformed
// line, and withhold a clean result on skipped bytes or invalid UTF-8.
const MAX_LINE_BYTES: usize = 64 * 1024;

fn scan_subrip(mut input: impl BufRead) -> io::Result<SubtitleStatus> {
    let mut line = Vec::new();
    let mut in_cue = false;
    let mut saw_text = false;
    let mut incomplete = false;
    let (mut lat, mut lon, mut found) = (false, false, false);
    loop {
        line.clear();
        let n = input.by_ref().take((MAX_LINE_BYTES + 1) as u64).read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if n > MAX_LINE_BYTES {
            incomplete = true;
            if line.last() != Some(&b'\n') {
                input.skip_until(b'\n')?;
            }
            continue;
        }
        let Ok(line) = std::str::from_utf8(&line) else {
            incomplete = true;
            continue;
        };
        let text = line.trim();
        if text.is_empty() {
            (in_cue, lat, lon) = (false, false, false);
        } else if !in_cue {
            if text.contains(" --> ") {
                in_cue = true;
            } else if !text.bytes().all(|c| c.is_ascii_digit()) {
                incomplete = true;
            }
        } else {
            saw_text = true;
            let text = text.to_ascii_lowercase();
            lat |= labelled_value(&text, "latitude", 90.0) || labelled_value(&text, "lat", 90.0);
            lon |= labelled_value(&text, "longitude", 180.0) || labelled_value(&text, "lon", 180.0)
                || labelled_value(&text, "lng", 180.0);
            found |= lat && lon;
        }
    }
    Ok(if found {
        SubtitleStatus::CoordinatesDetected
    } else if incomplete || !saw_text {
        SubtitleStatus::Uninspected
    } else {
        SubtitleStatus::NoRecognizedCoordinates
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const HEADER: &str = "1\n00:00:00,000 --> 00:00:01,000\n";

    #[test]
    fn unscannable_subtitle_tracks_require_review() {
        let unavailable = std::path::Path::new("absent-subtitle-source-for-test.mkv");
        let probe = AudioProbe {
            path: unavailable,
            complete: serde_json::json!({"streams": [
                {"index": 0, "codec_type": "video"},
                {"index": 1, "codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle"},
                {"index": 2, "codec_type": "subtitle", "codec_name": "subrip"}
            ]}),
            ordinary: Default::default(),
            audit_widths: Vec::new(),
            access: super::super::InputAccess::Offline,
        };
        let tracks = probe.audit_subtitles().unwrap();
        assert_eq!(tracks.len(), 2);
        assert!(tracks.iter().all(SubtitleAudit::requires_review));
        assert!(tracks.iter().all(|track| track.status == SubtitleStatus::Uninspected));
    }

    #[test]
    fn matches_only_paired_labels_within_a_cue_and_drains_to_eof() {
        let state = |s: &str| scan_subrip(s.as_bytes()).unwrap();
        let late = format!("{HEADER}Ordinary words.\n\n{HEADER}[LATITUDE: -20.7]\n[Longitude: +150.2]");
        assert_eq!(state(&late), SubtitleStatus::CoordinatesDetected);
        for text in ["plat: 2 lon: 3", "lat: 91 lon: 3", "lat: 2 longitude: 181"] {
            assert_eq!(state(&format!("{HEADER}{text}")), SubtitleStatus::NoRecognizedCoordinates);
        }
        assert_eq!(state(&format!("{HEADER}lat: 2\n\n{HEADER}lon: 3")), SubtitleStatus::NoRecognizedCoordinates);
        assert_eq!(state(""), SubtitleStatus::Uninspected);
        assert_eq!(state(&format!("{HEADER}{}", "x".repeat(MAX_LINE_BYTES + 1))), SubtitleStatus::Uninspected);
        assert_eq!(scan_subrip(&b"1\n00:00:00,000 --> 00:00:01,000\n\xff\n"[..]).unwrap(), SubtitleStatus::Uninspected);
    }
}
