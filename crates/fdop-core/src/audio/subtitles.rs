//! Inspect embedded text captions for coordinate labels and camera/GNSS telemetry.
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

// Older camera captions use GPS(a,b,altitude), sometimes with a unit on
// altitude. Either axis order occurs; we need only establish that a pair exists.
fn has_gps_tuple(lower: &str) -> bool {
    lower.split_inclusive(')').any(|part| {
        let Some((label, values)) = part.strip_suffix(')').and_then(|s| s.rsplit_once('(')) else {
            return false;
        };
        let Some(prefix) = label.trim_end().strip_suffix("gps") else {
            return false;
        };
        if prefix.ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            return false;
        }
        let mut fields = values.split(',').map(str::trim);
        let coordinate = |s: &str| s.parse::<f64>().ok().map(f64::abs);
        let (Some(a), Some(b)) = (fields.next().and_then(coordinate), fields.next().and_then(coordinate)) else {
            return false;
        };
        let altitude_ok = fields.next().is_none_or(|s| {
            s.strip_suffix('m').unwrap_or(s).trim_end().parse::<f64>().is_ok_and(f64::is_finite)
        });
        a <= 180.0 && b <= 180.0 && (a <= 90.0 || b <= 90.0) && altitude_ok && fields.next().is_none()
    })
}

// NMEA latitude is ddmm[.fraction]; longitude is dddmm[.fraction].
fn nmea_angle(value: &str, degree_digits: usize, limit: u16) -> bool {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.len() != degree_digits + 2
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || value.ends_with('.')
    {
        return false;
    }
    let (degrees, minutes) = whole.split_at(degree_digits);
    let degrees = degrees.parse::<u16>().expect("validated decimal digits");
    minutes < "60" && (degrees < limit || (degrees == limit && minutes == "00" && fraction.bytes().all(|b| b == b'0')))
}

fn nmea_position(record: &str) -> SubtitleStatus {
    use SubtitleStatus::*;
    let (body, tail) = record.split_once('*').unwrap_or((record, ""));
    let mut fields = body.split(',');
    let id = fields.next().unwrap_or("");
    if id.len() != 5 || !id.bytes().all(|b| b.is_ascii_uppercase()) {
        return NoRecognizedCoordinates;
    }
    let kind = &id[2..];
    if !matches!(kind, "GGA" | "GLL" | "RMC") {
        return NoRecognizedCoordinates;
    }
    if kind != "GLL" {
        fields.next(); // UTC precedes the pair in GGA and RMC.
    }
    let active_rmc = kind == "RMC" && fields.next() == Some("A");
    let (Some(lat), Some("N" | "S"), Some(lon), Some("E" | "W")) =
        (fields.next(), fields.next(), fields.next(), fields.next()) else {
        return NoRecognizedCoordinates;
    };
    if !nmea_angle(lat, 2, 90) || !nmea_angle(lon, 3, 180) {
        return NoRecognizedCoordinates;
    }
    let fix = match kind {
        "GGA" => matches!(fields.next(), Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8")),
        "GLL" => fields.nth(1) == Some("A"), // UTC, then status
        _ => active_rmc,
    };
    let checksum = body.bytes().fold(0, |sum, b| sum ^ b);
    let checksum_ok = tail.get(..2).filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|s| u8::from_str_radix(s, 16).ok()) == Some(checksum)
        && !tail.as_bytes().get(2).is_some_and(u8::is_ascii_alphanumeric);
    if fix && checksum_ok {
        CoordinatesDetected
    } else {
        // A void fix or damaged sentence can still disclose a previous position.
        Uninspected
    }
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
            // The NMEA checksum covers the original case-sensitive bytes.
            for record in text.split('$').skip(1) {
                match nmea_position(record) {
                    SubtitleStatus::CoordinatesDetected => found = true,
                    SubtitleStatus::Uninspected => incomplete = true,
                    SubtitleStatus::NoRecognizedCoordinates => {}
                }
            }
            let text = text.to_ascii_lowercase();
            lat |= labelled_value(&text, "latitude", 90.0) || labelled_value(&text, "lat", 90.0);
            lon |= labelled_value(&text, "longitude", 180.0) || labelled_value(&text, "lon", 180.0)
                || labelled_value(&text, "lng", 180.0);
            found |= (lat && lon) || has_gps_tuple(&text);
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

    fn caption_status(text: &str) -> SubtitleStatus {
        scan_subrip(format!("{HEADER}{text}\n").as_bytes()).unwrap()
    }

    #[test]
    fn camera_gps_fields_require_a_complete_labelled_tuple() {
        for text in [
            "ISO:100 GPS(180.00,-90.00,17) BAROMETER:1.9",
            "<font>gPs ( -90.00, 180.00, -2.1M )</font>",
            "GPS(0,+180)",
        ] {
            assert_eq!(caption_status(text), SubtitleStatus::CoordinatesDetected);
        }
        for text in [
            "GPS enabled, shutter (2, 3)", "myGPS(1,2,3)", "check_gps(1,2)",
            "GPS(91,-92,5)", "GPS(30,181)", "GPS(NaN,0)", "GPS(1,2,3,4)",
            "GPS(2,3 stars)", "GPS(2,3", "(2,3,4)",
        ] {
            assert_eq!(caption_status(text), SubtitleStatus::NoRecognizedCoordinates, "{text}");
        }
    }

    #[test]
    fn nmea_positions_distinguish_valid_fixes_from_unverified_coordinates() {
        use SubtitleStatus::*;
        let sentence = |body: &str| {
            let checksum = body.bytes().fold(0, |sum, b| sum ^ b);
            format!("${body}*{checksum:02X}")
        };
        // Synthetic pole/antimeridian positions with independently computed checksums.
        let gga = "$GPGGA,000000,0000.000,N,18000.000,E,1,08,1.0,0.0,M,0.0,M,,*72";
        let rmc = "$GPRMC,000000,A,9000.000,S,00000.000,W,000.0,000.0,010100,000.0,W*62";
        for line in [gga, rmc] {
            assert_eq!(caption_status(&format!("<i>{line}</i>")), CoordinatesDetected);
        }
        assert_eq!(caption_status(&sentence("GNGLL,9000.0,S,18000.00,W,123519,A")), CoordinatesDetected);
        for line in [
            sentence("GPGLL,9000,S,18000,W,123519,V"),
            sentence("GPGGA,123519,0000,N,00000,E,0"),
            rmc.replace("*62", "*ff"), rmc.replace("*62", ""), format!("{rmc}00"),
        ] {
            assert_eq!(caption_status(&line), Uninspected, "{line}");
        }
        assert_eq!(caption_status(&format!("{} {gga}", rmc.replace("*62", "*00"))), CoordinatesDetected);
        for body in [
            "GPRMC,123519,V,,,,,,,", "GPTXT,123519,A,0000,N,00000,E",
            "GNRMC,123519,A,9000.1,N,00000,E", "GNGLL,0000,N,18000.1,E,123519,A",
            "GNGLL,4860,N,00000,E,123519,A", "GNGLL,487,N,00000,E,123519,A",
            "GNGLL,9000,W,00000,E,123519,A",
        ] {
            assert_eq!(caption_status(&sentence(body)), NoRecognizedCoordinates, "{body}");
        }
    }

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
            require_clean_decode: true,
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
