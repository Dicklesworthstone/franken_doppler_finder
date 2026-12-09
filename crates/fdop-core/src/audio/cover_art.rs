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
        Ok(jpeg_metadata_status(&jpeg))
    }
}

fn jpeg_metadata_status(jpeg: &[u8]) -> CoverArtStatus {
    match jpeg_exif_gps(jpeg) {
        Some(true) => CoverArtStatus::GpsTagDetected,
        Some(false) if !jpeg_requires_review(jpeg) => CoverArtStatus::NoRecognizedGpsTag,
        _ => CoverArtStatus::Uninspected,
    }
}

// FFprobe reads the first TIFF image directory, but JPEG EXIF can also carry
// a linked image directory for a thumbnail. Inspect original APP1 segments,
// honoring segment lengths and JPEG's byte stuffing between progressive scans.
fn jpeg_exif_gps(jpeg: &[u8]) -> Option<bool> {
    let mut rest = jpeg.strip_prefix(&[0xff, 0xd8])?;
    let mut in_scan = false;
    while !rest.is_empty() {
        if in_scan {
            rest = &rest[rest.iter().position(|&b| b == 0xff)?..];
        }
        rest = rest.strip_prefix(&[0xff])?;
        while let Some(r) = rest.strip_prefix(&[0xff]) {
            rest = r;
        }
        let (&marker, tail) = rest.split_first()?;
        rest = tail;
        match marker {
            0x00 | 0xd0..=0xd7 if in_scan => continue,
            0xd9 => return rest.is_empty().then_some(false),
            0x01 => continue,
            0x00 | 0xd0..=0xd8 => return None,
            _ => {}
        }
        let (length, data) = rest.split_first_chunk::<2>()?;
        let size = usize::from(u16::from_be_bytes(*length)).checked_sub(2)?;
        let (payload, tail) = data.split_at_checked(size)?;
        if marker == 0xe1
            && let Some(tiff) = payload.strip_prefix(b"Exif\0\0")
            && exif_has_gps_directory(tiff)?
        {
            return Some(true);
        }
        rest = tail;
        in_scan = marker == 0xda;
    }
    None
}

fn exif_has_gps_directory(tiff: &[u8]) -> Option<bool> {
    let little = match tiff.get(..4)? {
        b"II\x2a\0" => true,
        b"MM\0\x2a" => false,
        _ => return None,
    };
    let word = |bytes| if little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) };
    let long = |bytes| if little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) };
    let directory = |offset: u32| {
        if offset < 8 {
            return None;
        }
        let (count, data) = tiff.get(offset as usize..)?.split_first_chunk::<2>()?;
        let (entries, tail) = data.split_at_checked(12 * usize::from(word(*count)))?;
        let next = long(*tail.first_chunk::<4>()?);
        Some((entries, next))
    };
    let mut offset = long(tiff.get(4..8)?.try_into().ok()?);
    let mut remaining = tiff.len();
    loop {
        let (entries, next) = directory(offset)?;
        // A legal chain of disjoint directories fits in this one APP1. Charge
        // every table visit so cycles/overlaps cannot multiply inspection work.
        remaining = remaining.checked_sub(6 + entries.len())?;
        for field in entries.chunks_exact(12) {
            if word(field[..2].try_into().ok()?) == 0x8825 {
                // GPSInfo is one LONG offset. Report the GPS metadata tag only,
                // never its coordinates. Broken or empty pointers require review.
                if word(field[2..4].try_into().ok()?) != 4 || long(field[4..8].try_into().ok()?) != 1 {
                    return None;
                }
                let (gps, _) = directory(long(field[8..12].try_into().ok()?))?;
                return (!gps.is_empty()).then_some(true);
            }
        }
        if next == 0 {
            return Some(false);
        }
        offset = next;
    }
}

fn jpeg_requires_review(jpeg: &[u8]) -> bool {
    if !jpeg.starts_with(&[0xff, 0xd8]) || !jpeg.ends_with(&[0xff, 0xd9]) {
        return true;
    }
    // APP segments can also occur between image scans. FFprobe's JPEG frame
    // tags omit XMP APP1 and Photoshop APP13 metadata, even on a clean decode.
    jpeg.windows(2).enumerate().any(|(i, marker)| {
        let Some(payload) = jpeg.get(i + 4..) else {
            return false;
        };
        if marker == [0xff, 0xe1] {
            return payload.starts_with(b"http://ns.adobe.com/xap/1.0/\0")
                || payload.starts_with(b"http://ns.adobe.com/xmp/extension/\0");
        }
        if marker != [0xff, 0xed] || !payload.starts_with(b"Photoshop 3.0\0") {
            return false;
        }
        let length = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        // JPEG lengths include their own two bytes. Never borrow bytes from
        // the next marker to complete a truncated Photoshop resource.
        length
            .checked_sub(2)
            .and_then(|size| payload.get(..size))
            .and_then(|p| p.strip_prefix(b"Photoshop 3.0\0"))
            .is_none_or(photoshop_requires_review)
    })
}

fn photoshop_requires_review(mut resources: &[u8]) -> bool {
    while !resources.is_empty() {
        // Image Resource Block: signature, ID, even-padded Pascal name,
        // big-endian data size, then even-padded data.
        let Some((header, after_header)) = resources.split_first_chunk::<7>() else {
            return true;
        };
        if &header[..4] != b"8BIM" {
            return true;
        }
        let id = u16::from_be_bytes([header[4], header[5]]);
        if matches!(id, 0x0404 | 0x0422 | 0x0423 | 0x0424) {
            // IPTC IIM (including city/sublocation), EXIF, or XMP.
            return true;
        }
        let name_bytes = usize::from(header[6]);
        let name_and_pad = name_bytes + (1 + name_bytes) % 2;
        let Some((size, data)) = after_header
            .get(name_and_pad..)
            .and_then(|r| r.split_first_chunk::<4>())
        else {
            return true;
        };
        let length = u32::from_be_bytes(*size) as usize;
        let Some(rest) = data.get(length..).and_then(|r| r.get(length % 2..)) else {
            return true;
        };
        resources = rest;
    }
    false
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

    #[test]
    fn linked_exif_images_in_jpeg_covers_report_gps_without_reading_values() {
        use super::{jpeg_metadata_status as status, CoverArtStatus::*};
        for little in [false, true] {
            let word = |n: u16| if little { n.to_le_bytes() } else { n.to_be_bytes() };
            let long = |n: u32| if little { n.to_le_bytes() } else { n.to_be_bytes() };
            let mut tiff = if little { b"II" } else { b"MM" }.to_vec();
            tiff.extend(word(42));
            tiff.extend(long(8));
            tiff.extend(word(0)); // Primary IFD: no GPS tag here.
            tiff.extend(long(14));
            tiff.extend(word(1)); // Second IFD: GPSInfo -> GPS directory.
            tiff.extend(word(0x8825));
            tiff.extend(word(4));
            tiff.extend(long(1));
            tiff.extend(long(32));
            tiff.extend(long(0));
            tiff.extend(word(1));
            tiff.extend(word(2)); // GPSLatitude, three unsigned rationals.
            tiff.extend(word(5));
            tiff.extend(long(3));
            tiff.extend(long(50));
            tiff.extend(long(0));
            for n in [0, 1, 0, 1, 0, 1] {
                tiff.extend(long(n));
            }
            let packet = |tiff: &[u8]| {
                let mut jpeg = Vec::from([0xff, 0xd8, 0xff, 0xe1]);
                jpeg.extend(((tiff.len() + 8) as u16).to_be_bytes());
                jpeg.extend(b"Exif\0\0");
                jpeg.extend(tiff);
                jpeg.extend([0xff, 0xd9]);
                jpeg
            };
            assert_eq!(status(&packet(&tiff)), GpsTagDetected);
            let gps_packet = packet(&tiff);
            // APP1 after a scan, including a stuffed FF and restart marker.
            let mut multi = b"\xff\xd8\xff\xda\0\x02\x12\xff\0\xe1\xff\xd0".to_vec();
            multi.extend(&gps_packet[2..]);
            assert_eq!(status(&multi), GpsTagDetected);
            // The same bytes inside an unrelated length-delimited segment are data.
            let mut unrelated = Vec::from([0xff, 0xd8, 0xff, 0xe2]);
            unrelated.extend((gps_packet.len() as u16 + 2).to_be_bytes());
            unrelated.extend(gps_packet);
            unrelated.extend([0xff, 0xd9]);
            assert_eq!(status(&unrelated), NoRecognizedGpsTag);

            tiff[28..32].copy_from_slice(&long(14));
            tiff[16..18].copy_from_slice(&word(0x010e)); // ordinary tag + cyclic next IFD
            assert_eq!(status(&packet(&tiff)), Uninspected);
            tiff[28..32].copy_from_slice(&long(0));
            assert_eq!(status(&packet(&tiff)), NoRecognizedGpsTag);
            tiff[10..14].copy_from_slice(&long(u32::MAX));
            assert_eq!(status(&packet(&tiff)), Uninspected);
        }
    }

    fn photoshop_jpeg(resources: &[u8]) -> Vec<u8> {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xed];
        jpeg.extend(((2 + b"Photoshop 3.0\0".len() + resources.len()) as u16).to_be_bytes());
        jpeg.extend(b"Photoshop 3.0\0");
        jpeg.extend(resources);
        jpeg.extend([0xff, 0xd9]);
        jpeg
    }

    #[test]
    fn photoshop_location_containers_require_cover_review() {
        // A resolution block with an odd-length resource name and padded data,
        // followed by IPTC dataset 2:90 (city). A clean frame-tag read omits it.
        let resolution = b"8BIM\x03\xed\x01x\x00\x00\x00\x03abc\x00";
        let mut resources = resolution.to_vec();
        assert!(!jpeg_requires_review(&photoshop_jpeg(&resources)));
        resources.extend(b"8BIM\x04\x04\x00\x00\x00\x00\x00\x09\x1c\x02\x5a\x00\x04Town\x00");
        assert!(jpeg_requires_review(&photoshop_jpeg(&resources)));
        for id in [0x0422_u16, 0x0423, 0x0424] {
            let mut resource = b"8BIM".to_vec();
            resource.extend(id.to_be_bytes());
            resource.extend([0; 6]);
            assert!(jpeg_requires_review(&photoshop_jpeg(&resource)));
        }
        // An unfinished block, including a missing data pad, cannot clear a cover.
        for partial in [b"8BIM".as_slice(), &resolution[..resolution.len() - 1]] {
            assert!(jpeg_requires_review(&photoshop_jpeg(partial)));
        }
        let mut truncated = photoshop_jpeg(&resources);
        truncated[4..6].copy_from_slice(&5_u16.to_be_bytes());
        assert!(jpeg_requires_review(&truncated));
    }
}
