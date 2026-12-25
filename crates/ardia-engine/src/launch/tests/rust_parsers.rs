use super::*;

const RUST_PARSERS: [&str; 3] = [
    "UseRustCborParser",
    "UseRustCborWriter",
    "HttpChunkedDecoderInRust",
];

#[test]
fn every_launch_parses_passkey_cbor_and_chunked_replies_in_rust() {
    for background in [false, true] {
        let mut options = LaunchOptions::new("/tmp/x");
        options.background = background;
        let args = options.to_args();
        for parser in RUST_PARSERS {
            assert!(
                enabled_features(&args).contains(&parser.to_owned()),
                "{parser}: {args:?}"
            );
            assert!(
                !disabled_features(&args).contains(&parser.to_owned()),
                "{parser}: {args:?}"
            );
        }
    }
}

#[test]
fn a_users_switch_turns_off_one_rust_parser_and_keeps_the_others() {
    for off in RUST_PARSERS {
        let mut options = LaunchOptions::new("/tmp/x");
        options.extra_switches = strings(&[&format!("--disable-features={off}")]);
        let args = options.to_args();
        for parser in RUST_PARSERS {
            assert_eq!(
                enabled_features(&args).contains(&parser.to_owned()),
                parser != off,
                "{parser}: {args:?}"
            );
            assert_eq!(
                disabled_features(&args).contains(&parser.to_owned()),
                parser == off,
                "{parser}: {args:?}"
            );
        }
    }
}

#[test]
fn the_rust_image_decoders_stay_off_while_they_draw_partial_files_differently() {
    let args = LaunchOptions::new("/tmp/x").to_args();
    for decoder in ["RustyJpegFeature", "RustyIcoFeature"] {
        assert!(
            !enabled_features(&args).contains(&decoder.to_owned()),
            "{decoder}: {args:?}"
        );
    }
}
