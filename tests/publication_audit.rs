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
