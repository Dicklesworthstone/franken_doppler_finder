//! Remove SEI arrays from decoder configuration in the staged FFmpeg MP4.
//! Keep box and media offsets stable, including fast-start chunk offsets.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

fn malformed() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid staged HEVC decoder configuration",
    )
}

// ISO/IEC 14496-15 HEVCDecoderConfigurationRecord. Each array has a type,
// a two-byte NAL count and a two-byte length before each NAL.
fn compact_arrays(data: &mut [u8]) -> io::Result<usize> {
    if data.len() < 23 || data[0] != 1 {
        return Err(malformed());
    }
    let mut read = 23;
    let mut write = 23;
    let mut kept = 0;
    for _ in 0..data[22] {
        let start = read;
        let header = data.get(read..read + 3).ok_or_else(malformed)?;
        let kind = header[0] & 63;
        let count = u16::from_be_bytes([header[1], header[2]]);
        read += 3;
        for _ in 0..count {
            let len = data.get(read..read + 2).ok_or_else(malformed)?;
            let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
            read += 2;
            let nal = data.get(read..read + len).ok_or_else(malformed)?;
            if nal.len() < 2 || (nal[0] >> 1) & 63 != kind {
                return Err(malformed());
            }
            read += len;
        }
        if !matches!(kind, 39 | 40) {
            data.copy_within(start..read, write);
            write += read - start;
            kept += 1;
        }
    }
    if read != data.len() {
        return Err(malformed());
    }
    data[22] = kept;
    Ok(write)
}

fn scrub_record(file: &mut &File, start: u64, header: u64, size: u64) -> io::Result<()> {
    // Bound allocations even if an encoder passes through an unreasonable
    // decoder record. Audio/video sample payloads are never read here.
    if size > 16 * 1024 * 1024 {
        return Err(malformed());
    }
    let mut data = vec![0; (size - header) as usize];
    file.read_exact(&mut data)?;
    let used = compact_arrays(&mut data)?;
    let removed = data.len() - used;
    if removed == 0 {
        return Ok(());
    }
    if removed < 8 {
        return Err(malformed());
    }
    // Replace the removed bytes with a zero-filled sibling 'free' box.
    // Merely shortening hvcC would leave private payloads in the file.
    data[used..].fill(0);
    data[used..used + 4].copy_from_slice(&(removed as u32).to_be_bytes());
    data[used + 4..used + 8].copy_from_slice(b"free");
    let new_size = header + used as u64;
    if header == 16 {
        file.seek(SeekFrom::Start(start + 8))?;
        file.write_all(&new_size.to_be_bytes())?;
    } else {
        file.seek(SeekFrom::Start(start))?;
        file.write_all(&(new_size as u32).to_be_bytes())?;
        file.seek(SeekFrom::Start(start + header))?;
    }
    file.write_all(&data)
}

// Only descend the movie sample-description path. Never interpret an hvcC
// byte sequence found in media data or another track's arbitrary payload.
fn scan(file: &mut &File, mut pos: u64, end: u64, depth: u8) -> io::Result<bool> {
    let mut found = false;
    while pos < end {
        if end - pos < 8 {
            return Err(malformed());
        }
        file.seek(SeekFrom::Start(pos))?;
        let mut box_header = [0; 8];
        file.read_exact(&mut box_header)?;
        let short = u32::from_be_bytes(box_header[..4].try_into().unwrap());
        let (header, size) = match short {
            0 => (8, end - pos),
            1 if end - pos >= 16 => {
                let mut wide = [0; 8];
                file.read_exact(&mut wide)?;
                (16, u64::from_be_bytes(wide))
            }
            n => (8, u64::from(n)),
        };
        if size < header || size > end - pos {
            return Err(malformed());
        }
        let skip = match (depth, &box_header[4..]) {
            (0, b"moov") | (1, b"trak") | (2, b"mdia") | (3, b"minf") | (4, b"stbl") => Some(0),
            (5, b"stsd") => Some(8), // FullBox and entry count
            (6, b"hev1" | b"hvc1" | b"dvhe" | b"dvh1") => Some(78), // VisualSampleEntry
            (7, b"hvcC") => {
                scrub_record(file, pos, header, size)?;
                found = true;
                None
            }
            _ => None,
        };
        if let Some(skip) = skip {
            if header + skip > size {
                return Err(malformed());
            }
            found |= scan(file, pos + header + skip, pos + size, depth + 1)?;
        }
        pos += size;
    }
    Ok(found)
}

pub(super) fn scrub(mut file: &File) -> io::Result<()> {
    let size = file.metadata()?.len();
    if !scan(&mut file, 0, size, 0)? {
        return Err(malformed());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(arrays: &[&[u8]]) -> Vec<u8> {
        let mut bytes = vec![0; 23];
        bytes[0] = 1;
        bytes[22] = arrays.len() as u8;
        for array in arrays {
            bytes.extend_from_slice(array);
        }
        bytes
    }

    #[test]
    fn preserves_parameter_sets_between_prefix_and_suffix_sei() {
        let vps = [0xa0, 0, 1, 0, 2, 64, 1];
        let pps = [0xa2, 0, 1, 0, 2, 68, 1];
        let prefix = [39, 0, 2, 0, 3, 78, 1, 128, 0, 3, 78, 1, 128];
        let suffix = [40, 0, 1, 0, 3, 80, 1, 128];
        let mut config = record(&[&prefix, &vps, &suffix, &pps]);
        let used = compact_arrays(&mut config).unwrap();
        assert_eq!(&config[..used], record(&[&vps, &pps]));
        assert_eq!(compact_arrays(&mut config[..used]).unwrap(), used);
    }

    #[test]
    fn rejects_truncated_or_mislabelled_nals_and_trailing_data() {
        for array in [
            &[39, 0, 1, 0, 4, 78, 1][..],
            &[32, 0, 1, 0, 3, 78, 1, 128],
            &[39, 0, 0, 0xff],
        ] {
            assert!(compact_arrays(&mut record(&[array])).is_err());
        }
    }
}
