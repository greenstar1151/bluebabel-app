use std::ffi::OsString;
use std::path::PathBuf;

use bluebabel_app::Options;

fn parse(args: &[&str]) -> Result<Options, String> {
    Options::from_args(args.iter().map(OsString::from))
}

#[test]
fn sessions_are_traced_only_when_a_directory_is_given() {
    assert_eq!(parse(&[]).unwrap(), Options::default());
    assert_eq!(parse(&[]).unwrap().trace_directory, None);
    let options = parse(&["--trace-sessions", "/var/tmp/traces"]).unwrap();
    assert_eq!(
        options.trace_directory,
        Some(PathBuf::from("/var/tmp/traces"))
    );
}

#[test]
fn arguments_the_app_does_not_define_are_skipped() {
    let options = parse(&[
        "-NSDocumentRevisionsDebugMode",
        "YES",
        "--trace-sessions",
        "/var/tmp/traces",
        "extra",
    ])
    .unwrap();
    assert_eq!(
        options.trace_directory,
        Some(PathBuf::from("/var/tmp/traces"))
    );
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
