//! Inspect original Motion JPEG packets, including markers between scans and in later frames.
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    NoTargetMarkers,
    MetadataDetected,
    Uninspected,
}

#[derive(serde::Serialize)]
pub(crate) struct MjpegAudit {
    pub(crate) stream_index: u64,
    pub(crate) status: Status,
}

pub(crate) fn audit(path: &Path, streams: &[fdop_core::audio::MotionJpegStream], offline: bool) -> Vec<MjpegAudit> {
    streams.iter().map(|stream| {
        let stream_index = stream.stream_index;
        let result = inspect_mjpeg_file(path, &format!("0:{stream_index}"), offline);
        let status = match result {
            Ok(true) => Status::MetadataDetected,
            Ok(false) if stream.has_decoder_configuration => Status::Uninspected,
            Ok(false) => Status::NoTargetMarkers,
            Err(_) => Status::Uninspected,
        };
        MjpegAudit { stream_index, status }
    }).collect()
}

pub(crate) fn inspect_mjpeg_file(path: &Path, selector: &str, offline: bool) -> Result<bool, String> {
    let mut cmd = Command::new("ffmpeg");
    cmd.env("AV_LOG_FORCE_NOCOLOR", "1");
    cmd.args(["-nostdin", "-nostats", "-v", "repeat+level+warning", "-xerror",
              "-abort_on", "empty_output_stream"]);
    if offline {
        cmd.args(["-protocol_whitelist", fdop_core::audio::OFFLINE_INPUT_PROTOCOLS]);
    }
    // Copy each original packet. Decoding to images would discard the very markers being audited.
    let mut child = cmd.arg("-i").arg(path)
        .args(["-map", selector, "-c:v", "copy", "-f", "image2pipe", "pipe:1"])
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|e| format!("cannot start Motion JPEG stream inspection: {e}"))?;
    let packets = child.stdout.take().expect("piped packets");
    let diagnostics = child.stderr.take().expect("piped diagnostics");
    std::thread::scope(|scope| {
        let log = scope.spawn(move || fdop_core::audio::read_publication_errors(diagnostics));
        let result = inspect_mjpeg_stream(BufReader::new(packets));
        // A rejected stream may still be producing packets. Terminate and reap it.
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().map_err(|e| format!("Motion JPEG inspection: {e}"))?;
        let errors = log.join().map_err(|_| "Motion JPEG diagnostics reader failed")?
            .map_err(|e| format!("Motion JPEG diagnostics: {e}"))?;
        let found = result.map_err(|e| format!("invalid Motion JPEG packet stream: {e}"))?;
        if !status.success() || !errors.is_empty() {
            return Err("FFmpeg could not inspect the complete Motion JPEG stream".into());
        }
        Ok(found)
    })
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn byte(input: &mut impl Read) -> io::Result<u8> {
    let mut value = [0];
    input.read_exact(&mut value)?;
    Ok(value[0])
}

fn inspect_mjpeg_stream(mut input: impl BufRead) -> io::Result<bool> {
    let mut saw_frame = false;
    let mut found = false;
    while !input.fill_buf()?.is_empty() {
        let mut start = [0; 2];
        input.read_exact(&mut start)?;
        if start != [0xff, 0xd8] {
            return Err(invalid("expected a JPEG start of image"));
        }
        let mut in_scan = false;
        let mut saw_header = false;
        let mut saw_scan = false;
        loop {
            if in_scan {
                // Stuffed FF00 and restart markers belong to compressed image data.
                input.skip_until(0xff)?;
            } else if byte(&mut input)? != 0xff {
                return Err(invalid("expected a JPEG marker"));
            }
            let mut marker = byte(&mut input)?;
            while marker == 0xff {
                marker = byte(&mut input)?;
            }
            match marker {
                0x00 | 0xd0..=0xd7 if in_scan => continue,
                0xd9 if saw_scan => break,
                0x00 | 0xd0..=0xd9 => return Err(invalid("unexpected standalone JPEG marker")),
                0x01 => continue, // TEM has no segment length
                _ => {}
            }
            let mut size = [0; 2];
            input.read_exact(&mut size)?;
            let payload = u16::from_be_bytes(size).checked_sub(2)
                .ok_or_else(|| invalid("invalid JPEG segment length"))?;
            let consumed = io::copy(&mut input.by_ref().take(u64::from(payload)), &mut io::sink())?;
            if consumed != u64::from(payload) {
                return Err(invalid("incomplete JPEG segment"));
            }
            found |= matches!(marker, 0xe1 | 0xed | 0xfe); // APP1, APP13, COM
            if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                if payload < 9 {
                    return Err(invalid("incomplete JPEG frame header"));
                }
                saw_header = true;
            }
            // DNL may interrupt an entropy-coded scan to specify the line count.
            in_scan = marker == 0xda || (in_scan && marker == 0xdc);
            if marker == 0xda {
                if !saw_header || payload < 6 {
                    return Err(invalid("invalid JPEG scan header"));
                }
                saw_scan = true;
            }
        }
        saw_frame = true;
    }
    if !saw_frame {
        return Err(invalid("empty Motion JPEG stream"));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Marker framing for a single-component baseline image, including stuffed and restart bytes.
    const HEADER: &[u8] = &[
        0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0,
        0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0,
    ];
    const DATA: &[u8] = &[0x17, 0xff, 0x00, 0xe1, 0xff, 0xd0, 0x11, 0xff, 0xd9];

    #[test]
    fn checks_later_frames_and_markers_between_scans() {
        let plain = [HEADER, DATA].concat();
        assert!(!inspect_mjpeg_stream(plain.as_slice()).unwrap());
        for marker in [0xe1, 0xed, 0xfe] {
            let packet = [0xff, marker, 0, 4, 0xff, 0xd8];
            let second = [HEADER, &DATA[..7], &packet, &HEADER[15..], DATA].concat();
            let bytes = [plain.as_slice(), &second].concat();
            assert!(inspect_mjpeg_stream(BufReader::with_capacity(1, &bytes[..])).unwrap());
        }
        // Bytes resembling an APP1 inside an unrelated length-delimited APP2 are payload.
        let embedded = [&HEADER[..2], &[0xff, 0xe2, 0, 4, 0xff, 0xe1], &HEADER[2..], DATA].concat();
        assert!(!inspect_mjpeg_stream(embedded.as_slice()).unwrap());
    }

    #[test]
    fn refuses_empty_incomplete_and_unframed_data_even_after_a_full_image() {
        let plain = [HEADER, DATA].concat();
        for suffix in [&[0xff][..], HEADER, &[0xff, 0xd8, 0xff, 0xe1, 0, 1], &[0, 0]] {
            let bytes = [plain.as_slice(), suffix].concat();
            assert!(inspect_mjpeg_stream(bytes.as_slice()).is_err());
        }
        assert!(inspect_mjpeg_stream(&[][..]).is_err());
        assert!(inspect_mjpeg_stream(&plain[..plain.len() - 2]).is_err());
    }
}
