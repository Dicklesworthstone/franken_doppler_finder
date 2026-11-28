//! Inspect the metadata of attached cover images without exposing its values.
use super::AudioProbe;
use serde::Serialize;
use std::io::{self, Read};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverArtStatus {
    NoRecognizedGpsTag,
    GpsTagDetected,
    Uninspected,
}

#[derive(Debug, Serialize)]
pub struct CoverArtAudit {
    pub stream_index: u64,
    pub codec: String,
    pub status: CoverArtStatus,
}

impl CoverArtAudit {
    pub fn requires_review(&self) -> bool {
        self.status != CoverArtStatus::NoRecognizedGpsTag
    }
}

impl AudioProbe<'_> {
    /// An MP3 APIC or MP4 covr can hold its own EXIF tags. These are frame
    /// metadata and are absent from the container and stream tag inventory.
    pub fn audit_cover_art(&self) -> Result<Vec<CoverArtAudit>, String> {
        let streams = self.complete["streams"]
            .as_array()
            .ok_or("missing stream inventory")?;
        let mut results = Vec::new();
        for stream in streams.iter().filter(|s| {
            s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_u64() == Some(1)
        }) {
            let index = stream["index"]
                .as_u64()
                .ok_or("cover art lacks a stream index")?;
            let codec = stream["codec_name"].as_str().unwrap_or("unknown");
            // For example, the PNG decoder can return a clean frame while
            // silently skipping an eXIf chunk. Only inspect supported formats.
            let status = if codec == "mjpeg" {
                self.inspect_jpeg_cover(index)
                    .unwrap_or(CoverArtStatus::Uninspected)
            } else {
                CoverArtStatus::Uninspected
            };
            results.push(CoverArtAudit {
                stream_index: index,
                codec: codec.to_owned(),
                status,
            });
        }
        Ok(results)
    }

    fn inspect_jpeg_cover(&self, index: u64) -> io::Result<CoverArtStatus> {
        const MAX_REPORT: u64 = 64 * 1024;
        const ENTRIES: &str = concat!(
            "frame=stream_index:frame_tags=GPSLatitude,GPSLongitude,",
            "GPSDestLatitude,GPSDestLongitude,GPSAreaInformation"
        );
        let mut probe = self.access.command("ffprobe");
        probe
            .args(["-v", "error", "-select_streams", &index.to_string()])
            .args(["-read_intervals", "%+#1", "-max_pixels", "16777216"])
            .args(["-show_entries", ENTRIES, "-of", "json"])
            .arg(self.path);
        let Some(data) = bounded_output(probe, MAX_REPORT)? else {
            return Ok(CoverArtStatus::Uninspected);
        };
        let report: serde_json::Value = serde_json::from_slice(&data)?;
        let Some([frame]) = report["frames"].as_array().map(Vec::as_slice) else {
            return Ok(CoverArtStatus::Uninspected);
        };
        if frame["stream_index"].as_u64() != Some(index) {
            return Ok(CoverArtStatus::Uninspected);
        }
        let has_gps = frame["tags"].as_object().is_some_and(|tags| {
            tags.values()
                .any(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
        });
        if has_gps {
            return Ok(CoverArtStatus::GpsTagDetected);
        }

        // The decoder omits JPEG XMP, even when it contains GPS coordinates.
        // Read one original image packet so re-encoding cannot discard its APP1s.
        let mut copy = self.access.command("ffmpeg");
        copy.args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "33554432",
            "-i",
        ])
        .arg(self.path)
        .args([
            "-map",
            &format!("0:{index}"),
            "-frames:v",
            "1",
            "-c:v",
            "copy",
            "-f",
            "image2pipe",
            "pipe:1",
        ]);
        let Some(jpeg) = bounded_output(copy, 16 * 1024 * 1024)? else {
            return Ok(CoverArtStatus::Uninspected);
        };
        Ok(if jpeg_requires_review(&jpeg) {
            CoverArtStatus::Uninspected
        } else {
            CoverArtStatus::NoRecognizedGpsTag
        })
    }
}

fn jpeg_requires_review(jpeg: &[u8]) -> bool {
    if !jpeg.starts_with(&[0xff, 0xd8]) || !jpeg.ends_with(&[0xff, 0xd9]) {
        return true;
    }
    // Scan the entire packet, including APP1s between image scans. Only look
    // at the identifying bytes after the marker and its two-byte length.
    jpeg.windows(2).enumerate().any(|(i, marker)| {
        marker == [0xff, 0xe1]
            && jpeg.get(i + 4..).is_some_and(|body| {
                body.starts_with(b"http://ns.adobe.com/xap/1.0/\0")
                    || body.starts_with(b"http://ns.adobe.com/xmp/extension/\0")
            })
    })
}

fn bounded_output(mut cmd: Command, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let output = child.stdout.take().expect("piped cover art output");
    let mut stderr = child.stderr.take().expect("piped diagnostics");
    std::thread::scope(|scope| {
        let diagnostics = scope.spawn(move || io::copy(&mut stderr, &mut io::sink()));
        let mut data = Vec::new();
        let read = output.take(limit + 1).read_to_end(&mut data);
        if read.is_err() || data.len() as u64 > limit {
            let _ = child.kill();
        }
        let status = child.wait()?;
        let errors = diagnostics
            .join()
            .map_err(|_| io::Error::other("cover art error reader failed"))??;
        read?;
        Ok((status.success() && errors == 0 && data.len() as u64 <= limit).then_some(data))
    })
}

#[cfg(test)]
mod tests {
    use super::jpeg_requires_review;

    #[test]
    fn ordinary_and_extended_xmp_in_cover_art_require_review() {
        for kind in [
            &b"http://ns.adobe.com/xap/1.0/\0"[..],
            &b"http://ns.adobe.com/xmp/extension/\0"[..],
        ] {
            let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
            jpeg.extend(((kind.len() + 2) as u16).to_be_bytes());
            jpeg.extend(kind);
            jpeg.extend([0xff, 0xd9]);
            assert!(jpeg_requires_review(&jpeg));
        }
        assert!(jpeg_requires_review(&[]));
        assert!(jpeg_requires_review(&[0xff, 0xd8]));
        assert!(!jpeg_requires_review(
            b"\xff\xd8\xff\xe1\x00\x08Exif\x00\x00\xff\xd9"
        ));
    }
}
