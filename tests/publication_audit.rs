#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn replaced_recording_cannot_receive_the_first_files_audit() {
    let dir = tempfile::tempdir().unwrap();
    // Equal-width mdta keys keep both files the same size.
    for (name, tag) in [
        ("input.mp4", "FrameNumber=0.0000"),
        ("replacement.mp4", "GPSLatitude=0.0000"),
    ] {
        let result = Command::new("ffmpeg")
            .current_dir(dir.path())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=16x16:d=0.2",
                "-c:v",
                "mpeg4",
                "-movflags",
                "use_metadata_tags",
                "-metadata",
                tag,
                name,
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let first = std::fs::metadata(dir.path().join("input.mp4")).unwrap();
    let second = std::fs::File::open(dir.path().join("replacement.mp4")).unwrap();
    assert_eq!(first.len(), second.metadata().unwrap().len());
    second.set_modified(first.modified().unwrap()).unwrap();

    // Return the real inventory of the first file, but swap the path before
    // the caller can proceed. Only this test's child sees the forwarding probe.
    let shim = dir.path().join("ffprobe");
    std::fs::write(
        &shim,
        concat!(
            "#!/bin/sh\nset -eu\n",
            "PATH=\"$ORIGINAL_PATH\" ffprobe \"$@\"\n",
            "if [ -f replacement.mp4 ]; then mv replacement.mp4 input.mp4; fi\n",
        ),
    )
    .unwrap();
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o700)).unwrap();
    let original = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths(
        std::iter::once(dir.path().to_owned()).chain(std::env::split_paths(&original)),
    )
    .unwrap();
    let audit = || {
        Command::new(env!("CARGO_BIN_EXE_fdop"))
            .current_dir(dir.path())
            .env("PATH", &path)
            .env("ORIGINAL_PATH", &original)
            .args([
                "detect",
                "input.mp4",
                "--fail-on-findings",
                "--offline",
                "--json",
            ])
            .output()
            .unwrap()
    };

    let mixed = audit();
    assert_eq!(mixed.status.code(), Some(2));
    assert!(mixed.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&mixed.stderr)
            .contains("input changed during the whole-file audit")
    );

    let stable = audit();
    assert_eq!(
        stable.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&stable.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&stable.stdout).unwrap();
    assert_eq!(report["location_tag_detected"], true);
    assert_eq!(report["review_required"], true);
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn a_missing_hls_segment_cannot_receive_a_clean_publication_audit() {
    let dir = tempfile::tempdir().unwrap();
    let made = Command::new("ffmpeg")
        .current_dir(dir.path())
        .args([
            "-nostdin", "-v", "error", "-f", "lavfi", "-i", "anullsrc=r=16000:cl=mono",
            "-t", "7", "-c:a", "aac", "-f", "hls", "-hls_time", "2", "-hls_list_size", "0",
            "-hls_segment_filename", "part-%02d.ts", "complete.m3u8",
        ])
        .output()
        .unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let playlist = std::fs::read_to_string(dir.path().join("complete.m3u8")).unwrap();
    assert!(playlist.contains("part-01.ts") && playlist.contains("part-02.ts"));
    std::fs::write(
        dir.path().join("incomplete.m3u8"),
        playlist.replace("part-01.ts", "unavailable.ts"),
    ).unwrap();
    let audit = |name: &str| {
        Command::new(env!("CARGO_BIN_EXE_fdop"))
            .current_dir(dir.path())
            .args(["detect", name, "--offline", "--fail-on-findings", "--json"])
            .output()
            .unwrap()
    };
    let complete = audit("complete.m3u8");
    assert_eq!(complete.status.code(), Some(0), "{}", String::from_utf8_lossy(&complete.stderr));
    let report: serde_json::Value = serde_json::from_slice(&complete.stdout).unwrap();
    assert_eq!(report["audio_stream_count"], 1);
    assert_eq!(report["review_required"], false);

    let partial = audit("incomplete.m3u8");
    assert_eq!(partial.status.code(), Some(2), "{}", String::from_utf8_lossy(&partial.stderr));
    assert!(partial.stdout.is_empty());
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn embedded_mp4_xmp_requires_review_until_removed_by_export() {
    use std::io::Write;

    let dir = tempfile::tempdir().unwrap();
    let run = |program: &str, args: &[&str]| {
        Command::new(program).current_dir(dir.path()).args(args).output().unwrap()
    };
    let made = run("ffmpeg", &[
        "-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=s=16x16:d=0.2",
        "-c:v", "mpeg4", "input.mp4",
    ]);
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    // Adobe XMP UUID box. Ordinary FFprobe tag discovery hides the entire packet.
    let uuid = [0xbe, 0x7a, 0xcf, 0xcb, 0x97, 0xa9, 0x42, 0xe8,
                0x9c, 0x71, 0x99, 0x94, 0x91, 0xe3, 0xaf, 0xac];
    let packet = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:exif="http://ns.adobe.com/exif/1.0/" exif:GPSLatitude="0,0N" /></rdf:RDF></x:xmpmeta>"#;
    {
        let mut file = std::fs::OpenOptions::new().append(true)
            .open(dir.path().join("input.mp4")).unwrap();
        file.write_all(&((24 + packet.len()) as u32).to_be_bytes()).unwrap();
        file.write_all(b"uuid").unwrap();
        file.write_all(&uuid).unwrap();
        file.write_all(packet).unwrap();
    }
    let fdop = env!("CARGO_BIN_EXE_fdop");
    let audit = |path: &str, expected: bool| {
        let result = run(fdop, &["detect", path, "--offline", "--fail-on-findings", "--json"]);
        assert_eq!(result.status.code(), Some(i32::from(expected)), "{}", String::from_utf8_lossy(&result.stderr));
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["embedded_xmp_detected"], expected);
        assert_eq!(report["review_required"], expected);
        assert_eq!(report["location_tag_detected"], false);
        for output in [&result.stdout, &result.stderr] {
            assert!(!String::from_utf8_lossy(output).contains("0,0N"));
        }
    };
    audit("input.mp4", true);
    let export = run(fdop, &["mute", "input.mp4", "--out", "clean.mp4"]);
    assert!(export.status.success(), "{}", String::from_utf8_lossy(&export.stderr));
    audit("clean.mp4", false);
}
