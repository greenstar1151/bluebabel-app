#![cfg(target_os = "macos")]

use std::process::Command;

#[test]
fn disconnected_discovery_waits_for_baseband() {
    run_fixture("native/discovery.m", "tests/fixtures/baseband.m");
}

#[test]
fn reconnect_preserves_framework_channel_ownership() {
    run_fixture("native/channel.m", "tests/fixtures/reconnect.m");
}

fn run_fixture(source: &str, test: &str) {
    let temp = tempfile::tempdir().expect("create native test directory");
    let fixture = temp.path().join("test");
    check(
        "compile native fixture",
        Command::new("xcrun")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args([
                "--sdk",
                "macosx",
                "clang",
                "-fobjc-arc",
                "-fblocks",
                source,
                test,
                "-framework",
                "CoreBluetooth",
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
    check(test, &mut Command::new(fixture));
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
