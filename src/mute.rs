//! Export a video with a cleaned soundtrack or a selectively muted audio recording.

use fdop_core::audio;
use std::path::{Path, PathBuf};
use std::io::Read;
use std::process::{Command, Stdio};
use std::str::FromStr;

pub(crate) fn local_media(path: &Path) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    if !path.is_file() {
        return Err(format!("expected a local media file: {}", path.display()));
    }
    Ok(path)
}

/// Half-open interval in seconds on the same container clock as an audio audit.
#[derive(Clone, Debug)]
pub struct SilenceRange {
    start: f64,
    end: f64,
    // Padding reached the end of the 4 kHz audit. Follow the native track to
    // its actual EOF, which may fall between two audit samples.
    through_end: bool,
}

impl SilenceRange {
    pub(crate) fn measured(start: f64, end: f64, through_end: bool) -> Self {
        Self { start, end, through_end }
    }
}

impl FromStr for SilenceRange {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let error = || format!("invalid silence range '{value}': use START..END in seconds with 0 <= START < END");
        let (start, end) = value.split_once("..").ok_or_else(error)?;
        let start = start.parse::<f64>().map_err(|_| error())?;
        let end = end.parse::<f64>().map_err(|_| error())?;
        if !start.is_finite() || !end.is_finite() || start < 0.0 || end <= start {
            return Err(error());
        }
        Ok(Self { start, end, through_end: false })
    }
}

/// Intervals to silence on the native sample clock. Only samples entirely
/// inside an approved range may be audible.
fn sample_intervals(ranges: &[SilenceRange], rate: u32, keep: bool) -> Result<Vec<(u64, u64)>, String> {
    let mut intervals = Vec::with_capacity(ranges.len());
    for range in ranges {
        if !range.start.is_finite() || !range.end.is_finite() || range.start < 0.0 || range.end <= range.start {
            return Err("invalid silence range boundaries".into());
        }
        let start = range.start * f64::from(rate);
        let end = range.end * f64::from(rate);
        if rate == 0 || end > (1_u64 << 53) as f64 {
            return Err("silence range exceeds the supported sample clock".into());
        }
        // Merge approved windows before rounding. A sample crossing two
        // touching windows is completely contained in their union.
        intervals.push(if keep { (start, end) } else { (start.floor(), end.ceil()) });
    }
    intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged = Vec::<(f64, f64)>::new();
    for (start, end) in intervals {
        if let Some(last) = merged.last_mut() && start <= last.1 {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    if !keep {
        return Ok(merged.into_iter().map(|(start, end)| (start as u64, end as u64)).collect());
    }
    let mut cuts = Vec::with_capacity(merged.len() + 1);
    let mut cursor = 0;
    for (start, end) in merged {
        let (start, end) = (start.ceil() as u64, end.floor() as u64);
        if start >= end {
            return Err("keep range contains no complete sample at the selected audio rate".into());
        }
        if start > cursor {
            cuts.push((cursor, start));
        }
        cursor = end;
    }
    // The last interval is open. Its nominal end marks the minimum
    // decoded length, so a keep range can end exactly at the last sample.
    cuts.push((cursor, cursor));
    Ok(cuts)
}

// Check the decoded export itself, including every channel, up to the last requested
// sample. Stream through a fixed buffer even for multi-hour recordings.
fn verify_silence(
    path: &Path,
    intervals: &[(u64, u64)],
    through_end: bool,
    probe: &audio::AudioProbe<'_>,
    info: &audio::MediaInfo,
) -> Result<(), String> {
    let channels = info.channels;
    let frame_bytes = u64::from(channels) * 4;
    let &(last_start, end) = intervals.last().expect("nonempty silence ranges");
    if channels == 0 || end.checked_mul(frame_bytes).is_none() {
        return Err("invalid audio dimensions for silence verification".into());
    }
    let minimum_frames = if through_end && end != last_start {
        // The decoded audit duration is quantized to 1/4000 s; converting its
        // end back to the native clock also rounds outward by up to one sample.
        let rounding = u64::from(info.sample_rate) / 4000 + 1;
        end.saturating_sub(rounding).max(last_start + 1)
    } else {
        end
    };
    let mut cmd = Command::new("ffmpeg");
    // MP4 edit lists and packet gaps can put a decoded sample at a different
    // playback time than its position in a raw PCM dump. Verify on the staged
    // file's container-relative clock, including silence before the first packet.
    let clock = probe.clock_resampler(info, info.sample_rate);
    let mut filter = format!("asetpts=PTS-({})/TB,{clock}", info.start_time_s);
    if !through_end {
        filter.push_str(&format!(",atrim=end_sample={end}"));
    }
    cmd.args(["-nostdin", "-v", "error", "-xerror", "-copyts", "-protocol_whitelist", "file", "-i"])
        .arg(path).args(["-map", "0:a:0", "-af", &filter, "-f", "s32le", "-"])
        .stdout(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("cannot verify redacted audio: {e}"))?;
    let mut pcm = child.stdout.take().unwrap();
    let mut buffer = [0_u8; 32768];
    let mut offset = 0_u64;
    let mut next = 0;
    let checked = (|| -> Result<(), String> {
        loop {
            let count = pcm.read(&mut buffer).map_err(|e| e.to_string())?;
            if count == 0 { break; }
            let limit = offset + count as u64;
            while let Some(&(start, end)) = intervals.get(next) {
                let start = start * frame_bytes;
                let end = if through_end && next + 1 == intervals.len() {
                    u64::MAX
                } else {
                    end * frame_bytes
                };
                if start >= limit { break; }
                let lo = (start.max(offset) - offset) as usize;
                let hi = (end.min(limit) - offset) as usize;
                if buffer[lo..hi].iter().any(|&b| b != 0) {
                    return Err("export verification found sound in a requested silence range".into());
                }
                if end > limit { break; }
                next += 1;
            }
            offset = limit;
        }
        if offset / frame_bytes < minimum_frames {
            return Err("silence range extends beyond the selected audio timeline".into());
        }
        Ok(())
    })();
    drop(pcm);
    if checked.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    checked?;
    if !status.success() {
        return Err(format!("decoding the redacted audio failed ({status})"));
    }
    Ok(())
}

/// Detect changes to local media between inventory, subsequent decodes and publication.
#[derive(PartialEq, Eq)]
pub(crate) struct SourceRevision {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl SourceRevision {
    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        let meta = path.metadata().map_err(|e| format!("cannot inspect {}: {e}", path.display()))?;
        Self::from_metadata(meta)
    }

    /// FFmpeg also accepts URLs, pipes and other inputs with no regular local file.
    pub(crate) fn regular_file(path: &Path) -> Result<Option<Self>, String> {
        path.metadata().ok().filter(std::fs::Metadata::is_file)
            .map(Self::from_metadata).transpose()
    }

    fn from_metadata(meta: std::fs::Metadata) -> Result<Self, String> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().map_err(|e| e.to_string())?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        })
    }

    fn check(&self, path: &Path) -> Result<(), String> {
        if self != &Self::read(path)? {
            return Err("input changed during the audio audit or export".into());
        }
        Ok(())
    }
}

pub(crate) fn validate_destination(out: &Path, retain_original_audio: bool) -> Result<bool, String> {
    let extension = out.extension().unwrap_or_default();
    let audio_only = extension.eq_ignore_ascii_case("m4a");
    if audio_only && !retain_original_audio {
        return Err("an .m4a export needs --keep-audio, --keep-range, --silence-range or --silence-detected".into());
    }
    if !audio_only && !extension.eq_ignore_ascii_case("mp4") {
        return Err("mute output must be a new .mp4 or .m4a file".into());
    }
    if out.try_exists().map_err(|e| e.to_string())? {
        return Err(format!("output already exists: {}", out.display()));
    }
    Ok(audio_only)
}

type AudioAudit = fn(&audio::AudioProbe<'_>, &[audio::MediaInfo]) -> Result<(), String>;

#[derive(Default)]
pub(crate) struct ExportChecks {
    pub strip_video_sei: bool,
    pub video_masks: Vec<crate::video_mask::VideoMask>,
    pub audio_audit: Option<AudioAudit>,
    pub keep_audio: bool,
    pub keep_ranges: Vec<SilenceRange>,
    pub audio_channel: Option<usize>,
}

pub(crate) fn export(
    media: &Path,
    out: &Path,
    soundtrack: Option<&Path>,
    silence_ranges: &[SilenceRange],
    audio_stream: Option<usize>,
    audited_source: Option<&SourceRevision>,
    checks: ExportChecks,
) -> Result<(), String> {
    if soundtrack.is_some() && !silence_ranges.is_empty() {
        return Err("choose a replacement soundtrack or silence ranges".into());
    }
    if checks.keep_audio && (soundtrack.is_some() || !silence_ranges.is_empty()) {
        return Err("--keep-audio conflicts with a replacement soundtrack or silence ranges".into());
    }
    let keep = !checks.keep_ranges.is_empty();
    if keep && (checks.keep_audio || soundtrack.is_some() || !silence_ranges.is_empty()) {
        return Err("choose --keep-range on its own or select a different audio mode".into());
    }
    let retain_original_audio = checks.keep_audio || keep || !silence_ranges.is_empty();
    if (audio_stream.is_some() || checks.audio_channel.is_some()) && !retain_original_audio {
        return Err("selecting an audio stream or channel requires an original audio mode".into());
    }
    let audio_only = validate_destination(out, retain_original_audio)?;
    let masking = !checks.video_masks.is_empty();
    if masking && audio_only {
        return Err("--mask-video requires an MP4 video destination".into());
    }
    if checks.strip_video_sei && audio_only {
        return Err("--strip-video-metadata requires an MP4 video destination".into());
    }
    let media = local_media(media)?;
    if let Some(source) = audited_source {
        source.check(&media)?;
    }
    // Mask verification decodes the same source again to compare displayed pictures.
    let mask_source = masking.then(|| SourceRevision::read(&media)).transpose()?;
    let video_codec = (checks.strip_video_sei && !masking)
        .then(|| crate::video_sei::Codec::probe(&media)).transpose()?;
    let soundtrack = soundtrack.map(local_media).transpose()?;
    if let Some(track) = &soundtrack {
        if *track == media {
            return Err("the replacement soundtrack must come from a separate file".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let source = media.metadata().map_err(|e| e.to_string())?;
            let audio = track.metadata().map_err(|e| e.to_string())?;
            if (source.dev(), source.ino()) == (audio.dev(), audio.ino()) {
                return Err("the replacement soundtrack must come from a separate file".into());
            }
        }
    }

    // Stage beside the destination so the checked file can be installed without
    // copying it or overwriting a destination created while FFmpeg was running.
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staged = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("cannot stage export for {}: {e}", out.display()))?;
    let mut original_audio = None;
    // The audit produces chronologically ordered, merged ranges. Only its
    // final range can designate the actual end of the retained stream.
    let through_end = keep || silence_ranges.last().is_some_and(|r| r.through_end);
    let mut cmd = Command::new("ffmpeg");
    cmd.env("AV_LOG_FORCE_NOCOLOR", "1");
    if retain_original_audio {
        let probe = audio::AudioProbe::open_offline(&media)?;
        let stream = audio_stream.unwrap_or(0);
        let info = probe.selected_info(audio::AudioSelection {
            stream,
            channel: checks.audio_channel,
        })?;
        let layout = match checks.audio_channel {
            Some(_) => Some("mono".to_owned()),
            None => probe.declared_channel_layout(stream).map(str::to_owned),
        };
        if checks.keep_audio && info.channels > 2 && layout.is_none() {
            return Err("cannot verify the speaker layout of an unlabeled multichannel track with --keep-audio".into());
        }
        let ranges = if keep { checks.keep_ranges.as_slice() } else { silence_ranges };
        let intervals = sample_intervals(ranges, info.sample_rate, keep)?;
        let clock = probe.clock_resampler(&info, info.sample_rate);
        // Shift every stream by the same epoch; the video is still packet-copied.
        // A mid-stream layout/rate change must not reset the sample index or
        // move the requested cuts. With reinitialization disabled FFmpeg rejects
        // audio frames that no longer match its configured input.
        cmd.args(["-copyts", "-itsoffset", &format!("{:.6}", -info.start_time_s),
            &format!("-reinit_filter:a:{stream}"), "0"]);
        probe.configure_input_seek(&mut cmd, &info, 0.0);
        original_audio = Some((info, clock, intervals, layout));
    }
    cmd.args([
        "-nostdin",
        "-v",
        "repeat+level+warning",
        "-xerror",
        "-abort_on",
        "empty_output_stream",
        "-protocol_whitelist",
        audio::OFFLINE_INPUT_PROTOCOLS,
        "-i",
    ])
    .arg(&media);
    if let Some(track) = &soundtrack {
        cmd.args(["-protocol_whitelist", audio::OFFLINE_INPUT_PROTOCOLS, "-i"]).arg(track);
    }
    // Uppercase V excludes cover art. Explicit input numbers prevent FFmpeg
    // from choosing any camera audio or any picture from the replacement.
    if audio_only {
        cmd.arg("-vn");
    } else {
        cmd.args(["-map", "0:V:0"]);
        if masking {
            crate::video_mask::configure(&mut cmd, &checks.video_masks)?;
        } else {
            cmd.args(["-c:v", "copy"]);
            if let Some(codec) = video_codec {
                cmd.args(["-bsf:v", codec.strip_filter()]);
            }
        }
    }
    if soundtrack.is_some() {
        // Anchor the replacement's first sample to the export timeline. Silence
        // padding makes the copied video's final packet determine the end in both
        // directions, even when the replacement would have ended much earlier.
        cmd.args([
            "-map",
            "1:a:0",
            "-c:a",
            "aac",
            "-af",
            "asetpts=PTS-STARTPTS,apad",
            "-shortest",
        ]);
    } else if let Some((info, clock, intervals, _)) = &original_audio {
        let mut filter = match checks.audio_channel {
            Some(n) => format!("pan=mono|c0=c{n},{clock}"),
            None => clock.clone(),
        };
        if !intervals.is_empty() {
            let ranges = intervals.iter().enumerate().map(|(i, (start, end))| {
                if through_end && i + 1 == intervals.len() {
                    format!("gte(n,{start})")
                } else {
                    format!("gte(n,{start})*lt(n,{end})")
                }
            }).collect::<Vec<_>>().join("+");
            filter.push_str(&format!(",aeval='if({ranges},0,val(ch))':c=same"));
        }
        // ALAC keeps silence exact at a cut, without ringing or encoder delay.
        cmd.args(["-map", &format!("0:a:{}", info.audio_stream), "-af", &filter, "-c:a", "alac"]);
    } else {
        cmd.arg("-an");
    }
    let mut child = cmd
        .args([
            "-sn",
            "-dn",
            "-map_metadata",
            "-1",
            "-map_metadata:s",
            "-1",
            "-map_chapters",
            "-1",
            "-write_tmcd",
            "0",
            "-movflags",
            "+faststart",
            "-f",
            if audio_only { "ipod" } else { "mp4" },
            "-y",
        ])
        .arg(staged.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg not runnable ({e}); install ffmpeg"))?;
    // The staged file can be perfectly decodable even if the demuxer skipped
    // part of an input. Drain the producer's diagnostics before accepting it.
    let stderr = child.stderr.take().expect("piped FFmpeg export diagnostics");
    let errors = audio::read_publication_errors(stderr);
    if errors.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| format!("waiting for media export: {e}"))?;
    let errors = errors.map_err(|e| format!("reading media export diagnostics: {e}"))?;
    if !status.success() || !errors.is_empty() {
        return Err(format!("media export failed ({status}): {errors}"));
    }
    if let Some(codec) = video_codec {
        codec.scrub_configuration(staged.as_file())?;
    }
    let (staged_probe, audit) = audio::AudioProbe::for_offline_audit(staged.path())?;
    let expected_layout = if audio_only {
        audit.single_audio_without_chapters
    } else if soundtrack.is_some() || original_audio.is_some() {
        audit.video_with_soundtrack_without_chapters
    } else {
        audit.single_video_without_chapters
    };
    if audit.embedded_xmp_detected {
        return Err("export verification found embedded XMP metadata".into());
    }
    if !expected_layout || audit.location_tag_detected {
        return Err("export verification failed: unexpected streams, chapters or location tags".into());
    }
    if masking {
        crate::video_mask::verify(staged.path(), &media, &checks.video_masks)?;
    } else if let Some(codec) = video_codec {
        codec.verify(staged.path(), &media)?;
    }
    if let Some((info, _, intervals, layout)) = original_audio {
        let audio = &audit.streams[0];
        let channels = if checks.audio_channel.is_some() { 1 } else { info.channels };
        if audio.audio_codec != "alac" || audio.channels != channels || audio.sample_rate != info.sample_rate {
            return Err("export verification found a changed audio format".into());
        }
        // ALAC supports a subset of FFmpeg's layouts. In particular, 6.1 can
        // become 6.1(back) with seven channels in a different speaker order.
        if let Some(expected) = layout && staged_probe.declared_channel_layout(0) != Some(expected.as_str()) {
            return Err(format!("export verification found a changed speaker layout (source {expected}, output {})",
                staged_probe.declared_channel_layout(0).unwrap_or("unknown")));
        }
        if !intervals.is_empty() {
            verify_silence(staged.path(), &intervals, through_end, &staged_probe, audio)?;
        }
    }
    if let Some(check) = checks.audio_audit {
        check(&staged_probe, &audit.streams)?;
    }
    if let Some(source) = audited_source.or(mask_source.as_ref()) {
        source.check(&media)?;
    }
    staged
        .persist_noclobber(out)
        .map_err(|e| format!("cannot publish {}: {}", out.display(), e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_input_invalidates_an_existing_audit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording");
        std::fs::write(&path, b"before").unwrap();
        let revision = SourceRevision::read(&path).unwrap();
        revision.check(&path).unwrap();
        std::fs::write(&path, b"modified").unwrap();
        let out = dir.path().join("edited.m4a");
        assert!(export(&path, &out, None, &["0..1".parse().unwrap()], None, Some(&revision), ExportChecks::default())
            .unwrap_err().contains("input changed"));
        assert!(!out.exists());
    }

    #[test]
    fn range_parser_and_outward_rounding() {
        for bad in ["", "0-1", "1..1", "-1..2", "1..inf", "NaN..2", "2..1", "0..1..2"] {
            assert!(bad.parse::<SilenceRange>().is_err(), "{bad}");
        }
        let ranges: Vec<_> = ["1.00001..1.5", "0.25001..0.5", "0.5..1.1", "2..3.1"]
            .map(|s| s.parse().unwrap()).into();
        assert_eq!(sample_intervals(&ranges, 100, false).unwrap(), [(25, 150), (200, 310)]);
    }

    #[test]
    fn keep_ranges_round_inward_and_silence_the_complement() {
        let ranges = ["1.002..2.009", "0.128..0.507", "0.48..1.5", "3..4"]
            .map(|s| s.parse().unwrap());
        assert_eq!(sample_intervals(&ranges, 100, true).unwrap(), [(0, 13), (200, 300), (400, 400)]);
        let touching = ["0..0.004", "0.004..0.5"].map(|s| s.parse().unwrap());
        assert_eq!(sample_intervals(&touching, 100, true).unwrap(), [(50, 50)]);
        assert!(sample_intervals(&["0.001..0.008".parse().unwrap()], 100, true).is_err());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn keep_windows_verify_head_gaps_and_tail_on_the_movie_clock() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("interview.mkv");
        let made = ffmpeg().args(["-f", "lavfi", "-i", "color=s=32x24:r=10:d=2",
            "-itsoffset", "0.25", "-f", "lavfi", "-i", "aevalsrc=0.125|0.25:s=8000:d=1:c=stereo",
            "-map", "0:v", "-map", "1:a", "-c:v", "mpeg4", "-c:a", "pcm_s16le"])
            .arg(&media).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let keep = |windows: &[&str]| ExportChecks {
            keep_ranges: windows.iter().map(|s| s.parse().unwrap()).collect(),
            ..Default::default()
        };
        for ext in ["m4a", "mp4"] {
            let output = dir.path().join(format!("approved.{ext}"));
            // The partial boundary samples must be silent. The first two
            // approved windows overlap and the input audio has a 250 ms delay.
            let windows = ["0.8..1", "0.50001..0.65", "0.6..0.70009"];
            export(&media, &output, None, &[], None, None, keep(&windows)).unwrap();
            let pcm = ffmpeg().arg("-i").arg(&output)
                .args(["-map", "0:a:0", "-f", "s16le", "-"]).output().unwrap();
            assert!(pcm.status.success());
            assert_eq!(pcm.stdout.len(), 10_000 * 4);
            for (i, frame) in pcm.stdout.chunks_exact(4).enumerate() {
                let actual = [i16::from_le_bytes([frame[0], frame[1]]), i16::from_le_bytes([frame[2], frame[3]])];
                let permitted = (4001..5600).contains(&i) || (6400..8000).contains(&i);
                assert_eq!(actual, if permitted { [4096, 8192] } else { [0, 0] }, "{ext} sample {i}");
            }
            if ext == "mp4" {
                assert_eq!(decoded_video_hash(&media), decoded_video_hash(&output));
            }
        }
        let all = dir.path().join("through-end.m4a");
        export(&media, &all, None, &[], None, None, keep(&["0..1.25"])).unwrap();
        let refused = dir.path().join("too-long.m4a");
        assert!(export(&media, &refused, None, &[], None, None, keep(&["0..1.251"])).is_err());
        assert!(!refused.exists());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn silences_requested_samples_on_the_recording_clock_in_every_primary_channel() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("camera.mkv");
        // Container starts at 4 s, primary stereo audio starts 0.5 s later and
        // has a 0.5 s packet gap. An alternate microphone would leak every cut.
        let made = ffmpeg().args(["-f", "lavfi", "-i", "testsrc2=s=32x24:r=10:d=5",
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=8000:duration=3.5",
            "-f", "lavfi", "-i", "sine=frequency=333:sample_rate=8000:duration=5",
            "-map", "0:v", "-map", "1:a", "-map", "2:a",
            "-filter:a:0", "asetnsamples=n=800:p=0,aselect='lt(n,10)+gte(n,15)',pan=stereo|c0=c0|c1=-1*c0,asetpts=PTS+0.5/TB",
            "-c:v", "mpeg4", "-c:a", "pcm_s16le", "-output_ts_offset", "4",
            "-metadata", "location=private-source-marker"])
            .arg(&media).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let ranges = ["2.650875..2.778", "0.750125..0.875"];
        let out = dir.path().join("redacted.mp4");
        export(&media, &out, None, &ranges.map(|s| s.parse().unwrap()), None, None, ExportChecks::default()).unwrap();
        let inventory = audio::probe_audio_inventory(&out).unwrap();
        assert!(inventory.video_with_soundtrack_without_chapters);
        assert!(!inventory.location_tag_detected);
        assert_eq!(inventory.streams[0].channels, 2);
        assert_eq!(decoded_video_hash(&out), decoded_video_hash(&media));
        for channel in 0..2 {
            let selection = audio::AudioSelection { stream: 0, channel: Some(channel) };
            let mut expected = audio::decode_with_selection(&media, 0.0, None, 8000, selection).unwrap();
            assert_eq!(expected.len(), 32_000);
            assert!(expected[..4_000].iter().all(|&s| s == 0.0));
            assert!(expected[12_000..16_000].iter().all(|&s| s == 0.0));
            for span in [6_001..7_000, 21_207..22_224] {
                assert!(expected[span.clone()].iter().any(|s| s.abs() > 0.1));
                expected[span].fill(0.0);
            }
            let actual = audio::decode_with_selection(&out, 0.0, None, 8000, selection).unwrap();
            assert_eq!(actual.len(), expected.len());
            assert!(actual.iter().zip(expected).all(|(a,b)| (a-b).abs() < 1e-7));
        }
        // An unedited interval has signal. The publication check must notice it
        // even though the stereo pair cancels exactly when downmixed to mono.
        let (probe, audit) = audio::AudioProbe::for_offline_audit(&out).unwrap();
        assert!(verify_silence(&out, &[(8_000, 8_800)], false, &probe, &audit.streams[0]).is_err());
        // Primary audio ends at 4 s but the video continues to 5 s.
        let refused = dir.path().join("refused.mp4");
        assert!(export(&media, &refused, None, &["3.9..4.1".parse().unwrap()], None, None, ExportChecks::default()).is_err());
        assert!(!refused.exists());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn verifies_staged_silence_on_the_movie_clock_when_audio_starts_late() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("delayed.mp4");
        // The first 2000 audio samples have signal, the next 2000 are silent.
        // Their movie times are 0.25..0.5 and 0.5..0.75 seconds respectively.
        let made = ffmpeg()
            .args(["-f", "lavfi", "-i", "color=s=32x24:r=8:d=1.5",
                "-itsoffset", "0.25", "-f", "lavfi", "-i",
                "aevalsrc=if(lt(n\\,2000)\\,0.5\\,0):s=8000:d=1",
                "-map", "0:v", "-map", "1:a", "-c:v", "mpeg4", "-c:a", "alac"])
            .arg(&file).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let (probe, audit) = audio::AudioProbe::for_offline_audit(&file).unwrap();
        let info = &audit.streams[0];
        assert_eq!(info.sample_rate, 8000);
        verify_silence(&file, &[(0, 2000), (4000, 6000)], false, &probe, info).unwrap();
        let error = verify_silence(&file, &[(2000, 4000)], false, &probe, info).unwrap_err();
        assert!(error.contains("found sound"), "{error}");
        // The audio ends at 1.25 s and the video continues to 1.5 s. The
        // verification timeline restores packet delays without padding the tail.
        let tail = verify_silence(&file, &[(9600, 10400)], false, &probe, info).unwrap_err();
        assert!(tail.contains("extends beyond"), "{tail}");
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn audit_padding_follows_the_native_tail_between_two_audit_samples() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("odd.wav");
        let made = ffmpeg().args(["-f", "lavfi", "-i", "aevalsrc=0.5:s=8000:d=2",
                "-af", "atrim=end_sample=8001", "-c:a", "pcm_s16le"])
            .arg(&media).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let audit = audio::decode_with_selection(&media, 0.0, None, 4000, audio::AudioSelection::default()).unwrap();
        assert_eq!(audit.len(), 4001);
        let audit_end = audit.len() as f64 / 4000.0;
        for (file, end) in [("rounded-up.m4a", audit_end), ("rounded-down.m4a", 1.0)] {
            let out = dir.path().join(file);
            export(&media, &out, None, &[SilenceRange::measured(0.5, end, true)], None, None, ExportChecks::default()).unwrap();
            let native = audio::decode_with_selection(&out, 0.0, None, 8000, audio::AudioSelection::default()).unwrap();
            assert_eq!(native.len(), 8001);
            assert!(native[..4000].iter().all(|&v| v > 0.4));
            assert!(native[4000..].iter().all(|&v| v == 0.0));
        }

        // A manually entered cut keeps its exact end check. A materially short
        // native recording also fails when the audit had requested its tail.
        let refused = dir.path().join("refused.m4a");
        let manual = "0.5..1.00025".parse().unwrap();
        for range in [manual, SilenceRange::measured(0.5, 1.01, true)] {
            let error = export(&media, &refused, None, &[range], None, None, ExportChecks::default()).unwrap_err();
            assert!(error.contains("extends beyond"), "{error}");
            assert!(!refused.exists());
        }
    }

    fn ffmpeg() -> Command {
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-nostdin", "-v", "error"]);
        cmd
    }

    #[test]
    #[ignore = "requires ffmpeg with libx264 and ffprobe"]
    fn redacts_an_encrypted_offline_recording_and_reads_its_replacement_audio() {
        let dir = tempfile::tempdir().unwrap();
        let playlist = dir.path().join("camera.m3u8");
        // Keep the HLS demuxer's default extension restrictions in force.
        let key = dir.path().join("local-key.ts");
        std::fs::write(&key, b"0123456789abcdef").unwrap();
        std::fs::write(dir.path().join("keyinfo"), "local-key.ts\nlocal-key.ts\n").unwrap();
        let made = ffmpeg().current_dir(dir.path()).args([
            "-f", "lavfi", "-i", "testsrc2=size=32x24:rate=5:duration=2",
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=16000:duration=2",
            "-c:v", "libx264", "-threads", "1", "-g", "5", "-c:a", "aac",
            "-f", "hls", "-hls_time", "1", "-hls_list_size", "0", "-hls_key_info_file",
            "keyinfo", "-hls_segment_filename", "part-%02d.ts", "camera.m3u8",
        ]).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let edited = dir.path().join("edited.m4a");
        export(&playlist, &edited, None, &["0.5..1".parse().unwrap()], None, None,
            ExportChecks::default()).unwrap();
        let pcm = audio::decode_with_selection(&edited, 0.0, None, 16000, Default::default()).unwrap();
        assert!(pcm[4000..8000].iter().any(|x| x.abs() > 0.05));
        assert!(pcm[8000..16000].iter().all(|&x| x == 0.0));
        assert!(pcm[16000..20000].iter().any(|x| x.abs() > 0.05));

        let silent = dir.path().join("silent.mp4");
        export(&playlist, &silent, None, &[], None, None, strip_sei()).unwrap();
        assert_eq!(decoded_video_hash(&silent), decoded_video_hash(&playlist));
        let replaced = dir.path().join("replacement.mp4");
        export(&silent, &replaced, Some(&playlist), &[], None, None, ExportChecks::default()).unwrap();
        let pcm = audio::decode_with_selection(&replaced, 0.0, None, 16000, Default::default()).unwrap();
        assert!(pcm[8000..16000].iter().any(|x| x.abs() > 0.05));

        std::fs::rename(key, dir.path().join("unavailable-key")).unwrap();
        let refused = dir.path().join("missing-key.mp4");
        assert!(export(&silent, &refused, Some(&playlist), &[], None, None, ExportChecks::default()).is_err());
        assert!(!refused.exists());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn skipped_input_segment_prevents_publication_of_an_otherwise_valid_export() {
        let dir = tempfile::tempdir().unwrap();
        let playlist = dir.path().join("recording.m3u8");
        let generated = ffmpeg().current_dir(dir.path()).args([
            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=16000:duration=7",
            "-c:a", "aac", "-f", "hls", "-hls_time", "2", "-hls_list_size", "0",
            "-hls_segment_filename", "part-%02d.ts", "recording.m3u8",
        ]).output().unwrap();
        assert!(generated.status.success(), "{}", String::from_utf8_lossy(&generated.stderr));

        let keep_track = || ExportChecks { keep_audio: true, ..Default::default() };
        let complete = dir.path().join("complete.m4a");
        export(&playlist, &complete, None, &[], None, None, keep_track()).unwrap();
        // Leave the first and last segment playable. The HLS demuxer may skip
        // the missing middle segment and still report a successful remux.
        std::fs::rename(dir.path().join("part-01.ts"), dir.path().join("held.ts")).unwrap();
        let incomplete = dir.path().join("incomplete.m4a");
        assert!(export(&playlist, &incomplete, None, &[], None, None, keep_track()).is_err());
        assert!(!incomplete.exists());
    }

    fn decoded_video_hash(path: &Path) -> Vec<u8> {
        let result = ffmpeg()
            .arg("-i")
            .arg(path)
            .args(["-map", "0:V:0", "-f", "hash", "-"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        result.stdout
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn exports_only_redacted_primary_audio_from_sound_or_video_recordings() {
        let dir = tempfile::tempdir().unwrap();
        let chapters = dir.path().join("markers.txt");
        std::fs::write(&chapters, ";FFMETADATA1\nlocation=private-source-marker\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\ntitle=private-chapter-marker\n").unwrap();
        for video in [false, true] {
            let media = dir.path().join(if video { "camera.mkv" } else { "memo.mka" });
            let out = media.with_extension("m4a");
            let mut make = ffmpeg();
            make.args(["-f", "lavfi", "-i",
                "aevalsrc=0.5*sin(2*PI*320*t)|0.5*cos(2*PI*440*t):s=8000:d=1",
                "-f", "lavfi", "-i", "sine=frequency=912:duration=1",
                "-f", "ffmetadata", "-i"]).arg(&chapters);
            if video {
                make.args(["-f", "lavfi", "-i", "color=s=32x24:r=10:d=1", "-map", "3:v", "-c:v", "mpeg4"]);
            }
            let made = make.args(["-map", "0:a", "-map", "1:a", "-c:a", "pcm_s16le",
                "-map_metadata", "2", "-map_chapters", "2", "-metadata:s:a:0",
                "title=private-track-marker"]).arg(&media).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let original = audio::probe_audio_inventory(&media).unwrap();
            assert_eq!(original.streams.len(), 2);
            assert!(original.location_tag_detected);
            assert!(!original.single_audio_without_chapters);

            let cut = ["0.250125..0.375375".parse().unwrap()];
            export(&media, &out, None, &cut, None, None, ExportChecks::default()).unwrap();
            let audit = audio::probe_audio_inventory(&out).unwrap();
            assert!(audit.single_audio_without_chapters);
            assert!(!audit.location_tag_detected);
            assert_eq!(audit.streams[0].audio_codec, "alac");
            assert_eq!(audit.streams[0].channels, 2);
            assert_eq!(audit.streams[0].sample_rate, 8000);
            let metadata = Command::new("ffprobe")
                .args(["-v", "error", "-show_format", "-show_streams", "-show_chapters"])
                .arg(&out).output().unwrap();
            assert!(metadata.status.success());
            assert!(!String::from_utf8_lossy(&metadata.stdout).contains("private-"));
            let samples = |file: &Path| {
                let pcm = ffmpeg().arg("-i").arg(file)
                    .args(["-map", "0:a:0", "-f", "s16le", "-"]).output().unwrap();
                assert!(pcm.status.success());
                pcm.stdout
            };
            // 8 kHz stereo s16: compare every interleaved sample and length,
            // including the samples directly on either side of the cut.
            let mut expected = samples(&media);
            assert_eq!(expected.len(), 8000 * 4);
            let span = &mut expected[2001 * 4..3003 * 4];
            assert!(span.iter().any(|&b| b != 0));
            span.fill(0);
            assert_eq!(samples(&out), expected);
            assert!(export(&media, &out, None, &cut, None, None, ExportChecks::default()).is_err());
        }
        let memo = dir.path().join("memo.mka");
        let refused = dir.path().join("refused.m4a");
        assert!(export(&memo, &refused, None, &[], None, None, ExportChecks::default()).is_err());
        assert!(export(&memo, &refused, Some(&memo), &[], None, None, ExportChecks::default()).is_err());
        assert!(export(&memo, &refused, None, &["0.9..1.1".parse().unwrap()], None, None, ExportChecks::default()).is_err());
        assert!(!refused.exists());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn exports_the_selected_delayed_microphone_with_and_without_cuts() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("microphones.mkv");
        let made = ffmpeg()
            .args(["-f", "lavfi", "-i", "testsrc2=s=32x24:r=4:d=2",
                "-f", "lavfi", "-i", "sine=frequency=955:sample_rate=16000:duration=2",
                "-itsoffset", "0.5", "-f", "lavfi", "-i",
                "aevalsrc=0.5*sin(2*PI*320*t)|0.5*cos(2*PI*440*t):s=8000:d=1",
                "-map", "0:v", "-map", "1:a", "-map", "2:a",
                "-metadata:s:a:1", "location=private-microphone-marker",
                "-c:v", "mpeg4", "-c:a", "pcm_s16le", "-output_ts_offset", "3"])
            .arg(&media).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let cut = ["0.750125..0.875375".parse().unwrap()];
        for (filename, keep_audio) in [
            ("cut.mp4", false), ("cut.m4a", false), ("whole.mp4", true), ("whole.m4a", true),
        ] {
            let out = dir.path().join(filename);
            let ranges = if keep_audio { &[][..] } else { &cut[..] };
            export(&media, &out, None, ranges, Some(1), None, ExportChecks {
                keep_audio, ..Default::default()
            }).unwrap();
            let audit = audio::probe_audio_inventory(&out).unwrap();
            assert!(!audit.location_tag_detected);
            assert_eq!(audit.streams.len(), 1);
            assert_eq!(audit.streams[0].sample_rate, 8000);
            assert_eq!(audit.streams[0].channels, 2);
            assert_eq!(audit.streams[0].audio_codec, "alac");
            if filename.ends_with(".mp4") {
                assert!(audit.video_with_soundtrack_without_chapters);
                assert_eq!(decoded_video_hash(&out), decoded_video_hash(&media));
            } else {
                assert!(audit.single_audio_without_chapters);
            }
            for channel in [Some(0), Some(1)] {
                let mut expected = audio::decode_with_selection(&media, 0.0, None, 8000,
                    audio::AudioSelection { stream: 1, channel }).unwrap();
                assert_eq!(expected.len(), 12_000);
                assert!(expected[..4000].iter().all(|&s| s == 0.0));
                assert!(expected[6001..7003].iter().any(|s| s.abs() > 0.1));
                if !keep_audio {
                    expected[6001..7003].fill(0.0);
                }
                let actual = audio::decode_with_selection(&out, 0.0, None, 8000,
                    audio::AudioSelection { stream: 0, channel }).unwrap();
                assert_eq!(actual, expected);
            }
        }
        let refused = dir.path().join("refused.mp4");
        assert!(export(&media, &refused, None, &cut, Some(2), None, ExportChecks::default()).is_err());
        assert!(export(&media, &refused, None, &[], Some(0), None, ExportChecks::default()).is_err());
        let keep = || ExportChecks { keep_audio: true, ..Default::default() };
        assert!(export(&media, &refused, None, &[], Some(2), None, keep()).is_err());
        assert!(export(&media, &refused, None, &cut, None, None, keep()).is_err());
        assert!(export(&media, &refused, Some(&media), &[], None, None, keep()).is_err());
        assert!(!refused.exists());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn exports_only_the_selected_channel_with_and_without_cuts() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("interview.wav");
        let made = ffmpeg().args(["-f", "lavfi", "-i",
            "aevalsrc=0.125|0.25:s=8000:d=1:c=stereo", "-c:a", "pcm_s16le"])
            .arg(&src).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        for channel in [0, 1] {
            for cut in [false, true] {
                let out = dir.path().join(format!("ch{channel}-{cut}.m4a"));
                let cuts = if cut { vec!["0.25..0.5".parse().unwrap()] } else { vec![] };
                export(&src, &out, None, &cuts, None, None, ExportChecks {
                    keep_audio: !cut, audio_channel: Some(channel), ..Default::default()
                }).unwrap();
                let pcm = ffmpeg().arg("-i").arg(&out)
                    .args(["-map", "0:a", "-f", "s16le", "-"]).output().unwrap();
                assert!(pcm.status.success());
                assert_eq!(pcm.stdout.len(), 8000 * 2);
                for (i, bytes) in pcm.stdout.chunks_exact(2).enumerate() {
                    let expected = if cut && (2000..4000).contains(&i) { 0 }
                        else if channel == 0 { 4096 } else { 8192 };
                    assert_eq!(i16::from_le_bytes([bytes[0], bytes[1]]), expected);
                }
            }
        }
        let absent = dir.path().join("absent.m4a");
        assert!(export(&src, &absent, None, &[], None, None, ExportChecks {
            keep_audio: true, audio_channel: Some(2), ..Default::default()
        }).is_err());
        assert!(!absent.exists());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn whole_track_export_preserves_speaker_assignments_or_withholds_the_file() {
        let dir = tempfile::tempdir().unwrap();
        for (name, layout, tones) in [
            ("stereo", "stereo", "0.1|0.2"),
            ("surround", "6.1", "0.1|0.2|0.3|0.4|0.5|0.6|0.7"),
        ] {
            let input = dir.path().join(format!("{name}.wav"));
            let output = dir.path().join(format!("{name}.m4a"));
            let signal = format!("aevalsrc={tones}:s=8000:d=0.25:c={layout}");
            let made = ffmpeg().args(["-f", "lavfi", "-i", &signal, "-c:a", "pcm_s16le"])
                .arg(&input).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let source = audio::AudioProbe::open_offline(&input).unwrap();
            if name == "surround" {
                assert_eq!(source.declared_channel_layout(0), Some(layout));
            }
            let result = export(&input, &output, None, &[], None, None,
                ExportChecks { keep_audio: true, ..Default::default() });
            if name == "surround" && let Err(error) = &result {
                // FFmpeg builds whose ALAC encoder selects 6.1(back) must refuse it.
                assert!(error.contains("changed speaker layout"), "{error}");
                assert!(!output.exists());
                continue;
            }
            result.unwrap();
            let staged = audio::AudioProbe::open_offline(&output).unwrap();
            assert_eq!(staged.declared_channel_layout(0), Some(layout));
            let samples = |file: &Path| {
                let pcm = ffmpeg().arg("-i").arg(file).args(["-f", "s16le", "-"]).output().unwrap();
                assert!(pcm.status.success());
                pcm.stdout
            };
            assert_eq!(samples(&input), samples(&output));
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn exports_only_primary_video_without_tags_or_chapters() {
        let root = tempfile::tempdir().unwrap();
        let media = root.path().join("camera.mkv");
        let metadata = root.path().join("chapters.txt");
        std::fs::write(&metadata, ";FFMETADATA1\nlocation=private-format-marker\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=400\ntitle=private-chapter-marker\n").unwrap();
        let result = ffmpeg()
            .args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=32x24:r=10:d=0.4",
                "-f",
                "lavfi",
                "-i",
                "color=red:s=32x24:r=10:d=0.4",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=300:duration=0.4",
                "-f",
                "ffmetadata",
                "-i",
            ])
            .arg(&metadata)
            .args([
                "-map",
                "0:v",
                "-map",
                "1:v",
                "-map",
                "2:a",
                "-map",
                "2:a",
                "-map_metadata",
                "3",
                "-map_chapters",
                "3",
                "-metadata:s:v:0",
                "location=private-stream-marker",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
            ])
            .arg(&media)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let original = audio::probe_audio_inventory(&media).unwrap();
        assert_eq!(original.streams.len(), 2);
        assert!(original.location_tag_detected);
        let out = root.path().join("silent.mp4");
        export(&media, &out, None, &[], None, None, ExportChecks::default()).unwrap();
        let inspect = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_format",
                "-show_chapters",
                "-show_streams",
                "-of",
                "json",
            ])
            .arg(&out)
            .output()
            .unwrap();
        assert!(inspect.status.success());
        let doc: serde_json::Value = serde_json::from_slice(&inspect.stdout).unwrap();
        assert_eq!(doc["streams"].as_array().unwrap().len(), 1);
        assert_eq!(doc["streams"][0]["codec_type"], "video");
        assert_eq!(doc["chapters"].as_array().unwrap().len(), 0);
        assert!(
            !String::from_utf8(inspect.stdout)
                .unwrap()
                .contains("private-")
        );
        assert_eq!(decoded_video_hash(&out), decoded_video_hash(&media));

        // A second export cannot replace a completed output. Using the original
        // MP4 as its own destination also leaves its bytes untouched.
        let bytes = std::fs::read(&out).unwrap();
        assert!(export(&media, &out, None, &[], None, None, ExportChecks::default()).is_err());
        assert!(export(&out, &out, None, &[], None, None, ExportChecks::default()).is_err());
        assert_eq!(std::fs::read(&out).unwrap(), bytes);
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn flags_possible_telemetry_in_silent_video_and_checks_the_export() {
        let root = tempfile::tempdir().unwrap();
        let clock = root.path().join("clock.mp4");
        assert!(
            ffmpeg()
                .args([
                    "-f",
                    "lavfi",
                    "-i",
                    "color=s=32x24:r=2:d=1",
                    "-c:v",
                    "mpeg4",
                    "-timecode",
                    "00:00:00:00"
                ])
                .arg(&clock)
                .status()
                .unwrap()
                .success()
        );
        let clean_control = audio::probe_audio_inventory(&clock).unwrap();
        assert!(clean_control.possible_location_telemetry.is_empty());
        assert!(!clean_control.single_video_without_chapters); // Extra timecode track.

        // Mark the synthetic data track as metadata, then set its sample format.
        // The harmless timecode sample stays in place: there is no GPS payload.
        let mut bytes = std::fs::read(&clock).unwrap();
        let handler_at = bytes
            .windows(16)
            .position(|w| &w[..4] == b"hdlr" && &w[12..] == b"tmcd")
            .expect("timecode media handler")
            + 12;
        bytes[handler_at..handler_at + 4].copy_from_slice(b"meta");
        let tag_at = bytes
            .windows(20)
            .position(|w| &w[..4] == b"stsd" && &w[16..] == b"tmcd")
            .expect("timecode sample description")
            + 16;
        for tag in ["gpmd", "camm"] {
            bytes[tag_at..tag_at + 4].copy_from_slice(tag.as_bytes());
            let media = root.path().join(format!("{tag}.mp4"));
            std::fs::write(&media, &bytes).unwrap();
            let audit = audio::probe_audio_inventory(&media).unwrap();
            assert!(audit.streams.is_empty());
            assert!(!audit.location_tag_detected);
            assert!(!audit.single_video_without_chapters);
            assert_eq!(
                audit.possible_location_telemetry,
                [audio::TelemetryTrack {
                    stream_index: 1,
                    codec_tag: tag.to_owned()
                }]
            );
            let out = root.path().join(format!("{tag}-muted.mp4"));
            export(&media, &out, None, &[], None, None, ExportChecks::default()).unwrap();
            let checked = audio::probe_audio_inventory(&out).unwrap();
            assert!(checked.single_video_without_chapters);
            assert!(checked.possible_location_telemetry.is_empty());
        }
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn replacement_audio_preserves_video_timing_and_excludes_other_soundtracks() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("camera.mp4");
        // Video starts half a second after the original audio. The second source
        // track and generated timecode must also disappear from the published copy.
        let camera = ffmpeg()
            .args(["-itsoffset", "0.5", "-f", "lavfi", "-i", "testsrc2=s=32x24:r=10:d=1.5",
                "-f", "lavfi", "-i", "sine=frequency=330:duration=2", "-map", "0:v", "-map", "1:a",
                "-map", "1:a", "-fps_mode", "passthrough", "-c:v", "mpeg4", "-c:a", "aac",
                "-timecode", "00:00:00:00", "-metadata", "location=private-source-marker",
                "-movflags", "use_metadata_tags"]).arg(&media).output().unwrap();
        assert!(camera.status.success(), "{}", String::from_utf8_lossy(&camera.stderr));
        let timing = |path: &Path| {
            let packets = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0",
                "-show_packets", "-show_entries", "packet=pts_time,duration_time", "-of", "csv=p=0"])
                .arg(path).output().unwrap();
            assert!(packets.status.success());
            String::from_utf8(packets.stdout).unwrap()
        };
        let original_packets = timing(&media);
        assert!(original_packets.starts_with("0.500000,"));
        assert_eq!(original_packets.lines().count(), 15);
        for (label, duration, padded) in [("short", "0.7", true), ("long", "4", false)] {
            let replacement = dir.path().join(format!("{label}.mka"));
            let soundtrack = ffmpeg().args(["-itsoffset", "0.25", "-f", "lavfi", "-i"])
                .arg(format!("sine=frequency=880:duration={duration}"))
                .args(["-f", "lavfi", "-i", "sine=frequency=1230:duration=4", "-map", "0:a",
                    "-map", "1:a", "-c:a", "pcm_s16le", "-metadata:s:a:0", "location=private-replacement-marker"])
                .arg(&replacement).output().unwrap();
            assert!(soundtrack.status.success(), "{}", String::from_utf8_lossy(&soundtrack.stderr));
            let out = dir.path().join(format!("{label}.mp4"));
            export(&media, &out, Some(&replacement), &[], None, None, ExportChecks::default()).unwrap();
            assert_eq!(timing(&out), original_packets);
            assert_eq!(decoded_video_hash(&out), decoded_video_hash(&media));
            let inventory = audio::probe_audio_inventory(&out).unwrap();
            assert!(inventory.video_with_soundtrack_without_chapters);
            assert!(!inventory.single_video_without_chapters);
            assert!(!inventory.location_tag_detected);
            assert_eq!(inventory.streams[0].audio_codec, "aac");
            let decoded = ffmpeg().arg("-i").arg(&out).args(["-map", "0:a:0", "-ac", "1",
                "-ar", "8000", "-f", "f32le", "-"]).output().unwrap();
            assert!(decoded.status.success());
            let pcm: Vec<f64> = decoded.stdout.chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()) as f64).collect();
            assert!((15_760..=16_240).contains(&pcm.len()), "{label}: {}", pcm.len());
            // At 8 kHz these 100 ms windows contain whole periods of all three
            // tones. Measure amplitude at each known frequency independently of phase.
            let amplitude = |start: usize, hz: f64| {
                let (mut sin, mut cos) = (0.0, 0.0);
                for (i, &x) in pcm[start..start + 800].iter().enumerate() {
                    let phase = std::f64::consts::TAU * hz * i as f64 / 8000.0;
                    sin += x * phase.sin();
                    cos += x * phase.cos();
                }
                2.0 * sin.hypot(cos) / 800.0
            };
            assert!(amplitude(800, 880.0) > 0.08, "{label}: missing replacement at start");
            assert!(amplitude(800, 330.0) < 0.002 && amplitude(800, 1230.0) < 0.002);
            if padded {
                assert!(pcm[12_000..12_800].iter().all(|x| x.abs() < 0.001));
            } else {
                assert!(amplitude(12_000, 880.0) > 0.08);
            }
        }
        let refused = dir.path().join("refused.mp4");
        assert!(export(&media, &refused, Some(&media), &[], None, None, ExportChecks::default()).is_err());
        #[cfg(unix)]
        {
            let alias = dir.path().join("alias.mp4");
            std::fs::hard_link(&media, &alias).unwrap();
            assert!(export(&media, &refused, Some(&alias), &[], None, None, ExportChecks::default()).is_err());
        }
        let silent = dir.path().join("silent.mp4");
        export(&media, &silent, None, &[], None, None, ExportChecks::default()).unwrap();
        assert!(export(&media, &refused, Some(&silent), &[], None, None, ExportChecks::default()).is_err());
        assert!(!refused.exists());
    }

    #[test]
    #[ignore = "requires ffmpeg and ffprobe"]
    fn audio_publication_check_reads_the_staged_channels_before_install() {
        // This policy checks digital silence in each channel of the *finished* file.
        // The source always has sound, including when the second export passes.
        fn require_silent_channels(probe: &audio::AudioProbe<'_>, streams: &[audio::MediaInfo]) -> Result<(), String> {
            assert_eq!(streams.len(), 1);
            let info = &streams[0];
            assert_eq!(info.audio_codec, "alac");
            assert_eq!(info.channels, 2);
            for ch in 0..2 {
                let selection = audio::AudioSelection { stream: 0, channel: Some(ch) };
                let pcm = audio::decode_probed(probe, 0.0, None, info.sample_rate, selection)?;
                assert_eq!(pcm.len(), 8000);
                if pcm.iter().any(|&s| s != 0.0) {
                    return Err(format!("sound remains in staged channel {ch}"));
                }
            }
            Ok(())
        }
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("two-channels.wav");
        let generated = ffmpeg().args(["-f", "lavfi", "-i",
            "aevalsrc=0|0.25*cos(2*PI*400*t):s=8000:d=1", "-c:a", "pcm_s16le"])
            .arg(&media).output().unwrap();
        assert!(generated.status.success(), "{}", String::from_utf8_lossy(&generated.stderr));
        let dest = dir.path().join("checked.m4a");
        let apply = |span: &str| export(&media, &dest, None, &[span.parse().unwrap()],
            None, None, ExportChecks { audio_audit: Some(require_silent_channels), ..Default::default() });
        assert_eq!(apply("0..0.25").unwrap_err(), "sound remains in staged channel 1");
        assert!(!dest.exists());
        apply("0..1").unwrap();
        assert!(audio::probe_audio_inventory(&dest).unwrap().single_audio_without_chapters);
    }

    #[test]
    #[ignore = "requires ffmpeg with libx264rgb and ffprobe"]
    fn masks_display_pixels_and_retains_edited_audio_in_the_published_mp4() {
        let root = tempfile::tempdir().unwrap();
        let media = root.path().join("camera.mkv");
        let made = ffmpeg().args(["-f", "lavfi", "-i", "testsrc=size=64x48:rate=4:duration=2",
            "-f", "lavfi", "-i", "sine=sample_rate=8000:duration=2", "-c:v", "ffv1",
            "-c:a", "pcm_s16le"]).arg(&media).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let mask = |value: &str| ExportChecks {
            video_masks: vec![value.parse().unwrap()], ..Default::default()
        };
        let out = root.path().join("masked.mp4");
        let cuts = ["0.25..0.75".parse().unwrap()];
        export(&media, &out, None, &cuts, None, None, mask("3,5,11,13")).unwrap();
        let (probe, audit) = audio::AudioProbe::for_offline_audit(&out).unwrap();
        assert!(audit.video_with_soundtrack_without_chapters);
        verify_silence(&out, &[(2000, 6000)], false, &probe, &audit.streams[0]).unwrap();

        let refused = root.path().join("outside.mp4");
        assert!(export(&media, &refused, None, &[], None, None, mask("60,5,11,13"))
            .unwrap_err().contains("outside"));
        assert!(!refused.exists());
    }

    fn strip_sei() -> ExportChecks {
        ExportChecks { strip_video_sei: true, ..Default::default() }
    }

    fn video_packet_times(path: &Path) -> Vec<u8> {
        let out = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "V:0", "-show_packets",
                "-show_entries", "packet=pts_time,dts_time,duration_time", "-of", "csv=p=0"])
            .arg(path).output().unwrap();
        assert!(out.status.success() && !out.stdout.is_empty());
        out.stdout
    }

    fn contains_bytes(path: &Path, needle: &[u8]) -> bool {
        std::fs::read(path).unwrap().windows(needle.len()).any(|s| s == needle)
    }

    #[test]
    #[ignore = "requires ffmpeg with libx264 and ffprobe"]
    fn strips_h264_sei_in_each_video_export_mode() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("camera.mp4");
        let marker = b"fdop-synthetic-camera-marker";
        let made = ffmpeg().args(["-f", "lavfi", "-i", "testsrc2=s=64x48:r=8:d=1",
            "-f", "lavfi", "-i", "sine=d=1:r=8000", "-c:v", "libx264", "-bf", "0", "-threads:v", "1",
            "-bsf:v", "h264_metadata=sei_user_data=12345678-1234-1234-1234-123456789abc+fdop-synthetic-camera-marker",
            "-c:a", "aac"]).arg(&media).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        assert!(contains_bytes(&media, marker));
        let timing = video_packet_times(&media);
        let frames = decoded_video_hash(&media);
        let ordinary = dir.path().join("ordinary.mp4");
        export(&media, &ordinary, None, &[], None, None, ExportChecks::default()).unwrap();
        assert!(contains_bytes(&ordinary, marker));
        let track = dir.path().join("narration.wav");
        assert!(ffmpeg().args(["-f", "lavfi", "-i", "sine=d=1:r=16000"])
            .arg(&track).status().unwrap().success());
        let ranges = ["0.25..0.5".parse().unwrap()];
        for (name, replacement, cuts) in [
            ("silent", None, &[][..]), ("dubbed", Some(track.as_path()), &[][..]),
            ("edited", None, &ranges[..]),
        ] {
            let out = dir.path().join(format!("{name}.mp4"));
            export(&media, &out, replacement, cuts, None, None, strip_sei()).unwrap();
            assert!(!contains_bytes(&out, marker), "{name}");
            assert_eq!(video_packet_times(&out), timing, "{name}");
            assert_eq!(decoded_video_hash(&out), frames, "{name}");
            assert!(export(&media, &out, replacement, cuts, None, None, strip_sei()).is_err());
        }
        let refused = dir.path().join("audio.m4a");
        assert!(export(&media, &refused, None, &ranges, None, None, strip_sei()).is_err());
        assert!(!refused.exists());
        let unsupported = dir.path().join("mpeg4.mp4");
        assert!(ffmpeg().args(["-f", "lavfi", "-i", "color=s=32x24:d=1", "-c:v", "mpeg4"])
            .arg(&unsupported).status().unwrap().success());
        let refused = dir.path().join("refused.mp4");
        assert!(export(&unsupported, &refused, None, &[], None, None, strip_sei())
            .unwrap_err().contains("H.264, HEVC or Motion JPEG"));
        assert!(!refused.exists());
    }

    #[test]
    #[ignore = "requires ffmpeg with the Motion JPEG encoder and ffprobe"]
    fn scrubs_private_jpeg_markers_after_the_first_picture() {
        let dir = tempfile::tempdir().unwrap();
        let frame = dir.path().join("frame%02d.jpg");
        let made = ffmpeg()
            .args(["-f", "lavfi", "-i", "testsrc2=s=64x48:r=2:d=1.5",
                "-c:v", "mjpeg", "-threads:v", "1"])
            .arg(frame)
            .output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        // APP1 XMP and APP13 Photoshop/IPTC can contain locations on any
        // picture. The JPEG decoder need not expose these values as frame tags.
        let xmp = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta>private-frame-site</x:xmpmeta>";
        let iptc = b"Photoshop 3.0\0iim-private-city";
        let comment = b"private-camera-comment";
        let mut stream = Vec::new();
        for i in 1..=3 {
            let jpeg = std::fs::read(dir.path().join(format!("frame{i:02}.jpg"))).unwrap();
            assert!(jpeg.starts_with(&[0xff, 0xd8]));
            stream.extend_from_slice(&jpeg[..2]);
            if i > 1 {
                for (marker, payload) in [(0xe1, xmp.as_slice()), (0xed, iptc.as_slice()), (0xfe, comment.as_slice())] {
                    stream.extend([0xff, marker]);
                    stream.extend(((payload.len() + 2) as u16).to_be_bytes());
                    stream.extend_from_slice(payload);
                }
            }
            stream.extend_from_slice(&jpeg[2..]);
        }
        let raw = dir.path().join("frames.mjpeg");
        std::fs::write(&raw, stream).unwrap();
        let media = dir.path().join("camera.mp4");
        assert!(ffmpeg().args(["-f", "mjpeg", "-r", "2", "-i"]).arg(raw)
            .args(["-c:v", "copy"]).arg(&media).status().unwrap().success());
        let old = dir.path().join("ordinary.mp4");
        export(&media, &old, None, &[], None, None, ExportChecks::default()).unwrap();
        let clean = dir.path().join("clean.mp4");
        export(&media, &clean, None, &[], None, None, strip_sei()).unwrap();
        for marker in [xmp.as_slice(), iptc.as_slice(), comment.as_slice()] {
            assert!(contains_bytes(&old, marker));
            assert!(!contains_bytes(&clean, marker));
        }
        assert_eq!(decoded_video_hash(&media), decoded_video_hash(&clean));
        assert_eq!(video_packet_times(&media), video_packet_times(&clean));
        let codec = crate::video_sei::Codec::Mjpeg;
        assert!(codec.verify(&old, &media).unwrap_err().contains("APP1"));
        // Even fully scrubbed pictures must not publish if a later one was lost.
        let short = dir.path().join("short.mp4");
        assert!(ffmpeg().arg("-i").arg(&clean).args(["-c:v", "copy", "-frames:v", "1"])
            .arg(&short).status().unwrap().success());
        assert!(codec.verify(&short, &media).unwrap_err().contains("pictures or timing"));
    }

    #[test]
    #[ignore = "requires ffmpeg with libx265 and ffprobe"]
    fn strips_hevc_sei_from_both_packets_and_decoder_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, format: &str| {
            let path = dir.path().join(name);
            let made = ffmpeg().args(["-f", "lavfi", "-i", "testsrc2=s=64x48:r=8:d=1",
                "-c:v", "libx265", "-x265-params", "pools=none:frame-threads=1:log-level=error:info=1",
                "-f", format]).arg(&path).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            path
        };
        // x265's unregistered SEI includes its encoder information. With
        // global headers the MP4 muxer carries that NAL in its hvcC record.
        let marker = b"x265 (build";
        let headers = make("headers.mp4", "mp4");
        assert!(contains_bytes(&headers, marker));
        let out = dir.path().join("headers-stripped.mp4");
        export(&headers, &out, None, &[], None, None, strip_sei()).unwrap();
        assert!(!contains_bytes(&out, marker));
        assert_eq!(decoded_video_hash(&out), decoded_video_hash(&headers));
        assert_eq!(video_packet_times(&out), video_packet_times(&headers));

        // In a transport stream the encoder puts the same SEI in the coded
        // packets. Remux it to MP4 to keep the input and output clocks comparable.
        let transport = make("inband.ts", "mpegts");
        let input = dir.path().join("inband.mp4");
        let remuxed = ffmpeg().arg("-i").arg(&transport).args(["-c:v", "copy"])
            .arg(&input).output().unwrap();
        assert!(remuxed.status.success(), "{}", String::from_utf8_lossy(&remuxed.stderr));
        assert!(contains_bytes(&input, marker));
        let out = dir.path().join("inband-stripped.mp4");
        export(&input, &out, None, &[], None, None, strip_sei()).unwrap();
        assert!(!contains_bytes(&out, marker));
        assert_eq!(decoded_video_hash(&out), decoded_video_hash(&input));
        assert_eq!(video_packet_times(&out), video_packet_times(&input));
    }

    #[test]
    #[ignore = "requires ffmpeg"]
    fn audio_only_source_cannot_publish_an_empty_video() {
        let root = tempfile::tempdir().unwrap();
        let media = root.path().join("sound.wav");
        assert!(
            ffmpeg()
                .args(["-f", "lavfi", "-i", "sine=duration=0.1"])
                .arg(&media)
                .status()
                .unwrap()
                .success()
        );
        let out = root.path().join("silent.mp4");
        assert!(export(&media, &out, None, &[], None, None, ExportChecks::default()).is_err());
        assert!(!out.exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }
}
