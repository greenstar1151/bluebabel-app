#![cfg(target_os = "macos")]

use std::process::Command;

#[test]
fn disconnected_discovery_waits_for_baseband() {
    let temp = tempfile::tempdir().expect("create native test directory");
    let fixture = temp.path().join("baseband");
    check(
        "compile discovery fixture",
        Command::new("xcrun")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args([
                "--sdk",
                "macosx",
                "clang",
                "-fobjc-arc",
                "-fblocks",
                "native/discovery.m",
                "tests/fixtures/baseband.m",
                "-framework",
                "Foundation",
                "-framework",
                "CoreFoundation",
                "-framework",
                "IOBluetooth",
                "-o",
            ])
            .arg(&fixture),
    );
    check("run discovery fixture", &mut Command::new(fixture));
}

fn check(step: &str, command: &mut Command) {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{step}: {error}"));
    assert!(
        output.status.success(),
        "{step}: {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
