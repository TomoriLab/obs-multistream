#![allow(clippy::expect_used)]

use obs_multistream_destinations::{Protocol, Target};

#[test]
fn srt_transport_options_stay_out_of_the_public_server_address() {
    let mut t = Target {
        protocol: Protocol::Srt,
        endpoint: "srt://relay.example.net:9000".into(),
        ..Target::default()
    };
    assert_eq!(
        t.server_url().expect("valid caller"),
        "srt://relay.example.net:9000"
    );
    for value in [0, u32::MAX] {
        assert!(
            Target {
                srt_latency_ms: value,
                ..t.clone()
            }
            .server_url()
            .is_err()
        );
        assert!(
            Target {
                srt_connect_timeout_ms: value,
                ..t.clone()
            }
            .server_url()
            .is_err()
        );
    }
    t.endpoint.push_str("?timeout=0");
    assert!(t.server_url().is_err());
}

#[test]
fn rtmp_and_srt_require_intentional_destination_bound_plaintext_consent() {
    for (protocol, endpoint) in [
        (Protocol::Rtmp, "rtmp://127.0.0.1:1935/live"),
        (Protocol::Srt, "srt://[::1]:9001"),
    ] {
        let mut t = Target {
            protocol,
            endpoint: endpoint.into(),
            srt_encrypted: false,
            ..Target::default()
        };
        assert!(t.server_url().is_err());
        t.allow_plaintext = true;
        assert!(t.server_url().is_ok());
    }
}

#[test]
fn canonicalization_does_not_change_the_public_application_path() {
    let valid = Target {
        endpoint: "rtmps://BROADCAST.Example.NET:443/live-a/b_1.2".into(),
        ..Target::default()
    };
    assert_eq!(
        valid.server_url().expect("public app"),
        "rtmps://broadcast.example.net:443/live-a/b_1.2"
    );
    for endpoint in [
        "rtmps://server/%2f",
        "rtmps://server/app%3Fkey%3Dtest",
        "rtmps://server/./live",
        "rtmps://server/a/../live",
        "rtmps://server//live",
        "rtmps://user:pass@server/live",
        "rtmps://@server/live",
        "rtmps://server:0/live",
        "rtmps://server:65536/live",
        "rtmps://server:/live",
        "rtmps://server/app?key=test",
        "rtmps://server/app#fragment",
        "rtmps://server/live\t",
        "rtmps://a\\b/live",
        "rtmps://server/app other",
        "rtmps://server/패스",
        "rtmps://-name/live",
        "rtmps://a..b/live",
        "rtmps://127.1/live",
        "rtmps://0x7f000001/live",
    ] {
        assert!(
            Target {
                endpoint: endpoint.to_string(),
                ..Target::default()
            }
            .server_url()
            .is_err(),
            "{endpoint}"
        );
    }
}
#[test]
fn server_url_always_emits_scheme_matching_selected_protocol() {
    // Mixed-case schemes must normalize to the exact selected transport scheme.
    for (protocol, endpoint, prefix) in [
        (Protocol::Rtmp, "RTMP://127.0.0.1/live", "rtmp://"),
        (
            Protocol::Rtmps,
            "RtMpS://ingest.example.com/live",
            "rtmps://",
        ),
        (Protocol::Srt, "SRT://relay.example.net:9000", "srt://"),
    ] {
        let target = Target {
            protocol,
            endpoint: endpoint.into(),
            allow_plaintext: protocol == Protocol::Rtmp,
            ..Target::default()
        };
        let url = target.server_url().expect("matching scheme must succeed");
        assert!(url.starts_with(prefix), "{url}");
    }
    for (protocol, endpoint) in [
        (Protocol::Rtmps, "rtmp://ingest.example.com/live"),
        (Protocol::Srt, "rtmps://relay.example.net:9000"),
        (Protocol::Rtmp, "http://127.0.0.1/live"),
    ] {
        let target = Target {
            protocol,
            endpoint: endpoint.into(),
            allow_plaintext: true,
            ..Target::default()
        };
        assert!(target.server_url().is_err(), "{endpoint}");
    }
}

#[test]
fn host_normalization_handles_ipv6_loopback_and_plain_rtmps_app_paths() {
    // Plain RTMPS hosts, loopback addresses, and bracketed IPv6 must normalize cleanly.
    for (protocol, endpoint, prefix) in [
        (
            Protocol::Rtmps,
            "rtmps://Ingest.Example.COM/live/",
            "rtmps://ingest.example.com/live/",
        ),
        (
            Protocol::Rtmps,
            "rtmps://[2001:DB8::1]:443/app",
            "rtmps://[2001:db8::1]:443/app",
        ),
        (
            Protocol::Rtmps,
            "rtmps://127.0.0.1/live",
            "rtmps://127.0.0.1/live",
        ),
        (Protocol::Srt, "srt://[::1]:9000", "srt://[::1]:9000"),
    ] {
        let target = Target {
            protocol,
            endpoint: endpoint.into(),
            ..Target::default()
        };
        let url = target.server_url().expect("normalized host must succeed");
        assert!(url.starts_with(prefix), "{url}");
    }
}

#[test]
fn rejects_raw_flags_malformed_hosts_and_port_overflows() {
    // Reject raw SRT flags, malformed hosts, missing SRT ports, and port overflows.
    let overlong_label = format!("rtmps://{}/live", "a".repeat(64));
    for (protocol, endpoint) in [
        (Protocol::Srt, "srt://relay.example.net:9000/app"),
        (Protocol::Srt, "srt://relay.example.net:9000?latency=50"),
        (Protocol::Srt, "srt://relay.example.net"),
        (Protocol::Srt, "srt://relay.example.net:65536"),
        (Protocol::Rtmps, "rtmps://name-/live"),
        (Protocol::Rtmps, "rtmps://2001:db8::1/live"),
        (Protocol::Rtmps, "rtmps:///live"),
        (Protocol::Rtmps, "rtmps://ingest.example.com:99999/live"),
        (Protocol::Rtmps, overlong_label.as_str()),
    ] {
        let target = Target {
            protocol,
            endpoint: endpoint.into(),
            ..Target::default()
        };
        assert!(target.server_url().is_err(), "{endpoint}");
    }
}

#[test]
fn binding_tracks_identity_destination_and_security_not_display_or_bitrate() {
    // Credential bindings must ignore UI or encoder edits while invalidating on security changes.
    let base = Target {
        id: "t1".into(),
        name: "Primary".into(),
        endpoint: "rtmps://ingest.example.com/live".into(),
        ..Target::default()
    };
    let mut cosmetic = base.clone();
    cosmetic.name = "Renamed".into();
    cosmetic.encoding.video_kbps = 9000;
    assert_eq!(cosmetic.binding(), base.binding());

    for variant in [
        Target {
            id: "t2".into(),
            ..base.clone()
        },
        Target {
            protocol: Protocol::Rtmp,
            ..base.clone()
        },
        Target {
            endpoint: "rtmps://ingest.example.com/other".into(),
            ..base.clone()
        },
        Target {
            endpoint: "rtmps://backup.example.com/live".into(),
            ..base.clone()
        },
        Target {
            allow_plaintext: true,
            ..base.clone()
        },
        Target {
            srt_encrypted: false,
            ..base.clone()
        },
    ] {
        assert_ne!(variant.binding(), base.binding());
    }
}

#[test]
fn srt_caller_honors_the_maximum_connection_deadline() {
    let mut srt = Target {
        protocol: Protocol::Srt,
        endpoint: "srt://localhost:9000".into(),
        ..Target::default()
    };
    srt.srt_connect_timeout_ms = 15_000;
    assert!(srt.server_url().is_ok());
    srt.srt_connect_timeout_ms = 15_001;
    assert!(srt.server_url().is_err());
}

#[test]
fn native_resolution_accepts_only_the_validated_host_without_port_or_ipv6_brackets() {
    for (endpoint, expected) in [
        ("rtmps://[::1]:443/live", "::1"),
        ("rtmps://Ingest.Example.Net:443/live", "ingest.example.net"),
        ("rtmps://127.0.0.1/app", "127.0.0.1"),
    ] {
        let target = Target {
            endpoint: endpoint.into(),
            ..Target::default()
        };
        assert_eq!(target.host_name().expect("normalized name"), expected);
    }
    let ambiguous = Target {
        endpoint: "rtmps://host@127.0.0.1/live".into(),
        ..Target::default()
    };
    assert!(ambiguous.host_name().is_err());
}

#[test]
fn srt_latency_never_overflows_the_handshake_field() {
    let mut t = Target {
        protocol: Protocol::Srt,
        endpoint: "srt://[::1]:55000".into(),
        ..Default::default()
    };
    t.srt_latency_ms = 65_535;
    assert!(t.server_url().is_ok());
    t.srt_latency_ms = 65_536;
    assert!(t.server_url().is_err());
}

#[test]
fn srt_adapter_gets_the_same_validated_port_as_the_public_address() {
    let target = Target {
        protocol: Protocol::Srt,
        endpoint: "srt://[::1]:9001".into(),
        ..Target::default()
    };
    assert_eq!(target.srt_port().expect("caller port"), 9001);
    assert!(
        Target {
            protocol: Protocol::Rtmps,
            endpoint: "rtmps://localhost:443/live".into(),
            ..Target::default()
        }
        .srt_port()
        .is_err()
    );
}
