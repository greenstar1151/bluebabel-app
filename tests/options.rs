use std::ffi::OsString;
use std::path::PathBuf;

use bluebabel_app::Options;

fn parse(args: &[&str]) -> Result<Options, String> {
    Options::from_args(args.iter().map(OsString::from))
}

/// An absolute path on every platform, which a fixed spelling would not be.
fn directory() -> PathBuf {
    std::env::temp_dir().join("traces")
}

#[test]
fn sessions_are_traced_only_when_a_directory_is_given() {
    assert_eq!(parse(&[]).unwrap(), Options::default());
    assert_eq!(parse(&[]).unwrap().trace_directory, None);
    let directory = directory();
    let options = parse(&["--trace-sessions", directory.to_str().unwrap()]).unwrap();
    assert_eq!(options.trace_directory, Some(directory));
}

#[test]
fn arguments_the_app_does_not_define_are_skipped() {
    let directory = directory();
    let options = parse(&[
        "-NSDocumentRevisionsDebugMode",
        "YES",
        "--trace-sessions",
        directory.to_str().unwrap(),
        "extra",
    ])
    .unwrap();
    assert_eq!(options.trace_directory, Some(directory));
}

#[test]
fn the_trace_directory_must_be_an_absolute_path() {
    for args in [
        &["--trace-sessions"][..],
        &["--trace-sessions", "traces"],
        &["--trace-sessions", ""],
    ] {
        assert_eq!(
            parse(args).unwrap_err(),
            "--trace-sessions needs the absolute path of a directory"
        );
    }
}
