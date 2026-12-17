//! Exercise CI.ME recommendations on native_ipc's private Xvfb display with synthetic fixtures.

use super::*;
use obs_multistream_destinations::{
    Encoding, Platform, Target,
    wire::{HardwareDevice, ProgramFormat},
};
use std::sync::mpsc;

// Hit the centers of the two draft actions on the synthetic 1140×800 window.
const CIME_PREMIUM_BUTTON: (&str, &str) = ("385", "355");
const CIME_UHD_STABLE_BUTTON: (&str, &str) = ("765", "387");

const CIME_TARGET_ID: &str = "cime-fixture";
const PEER_TARGET_ID: &str = "peer-fixture";
const CIME_ENDPOINT: &str = "rtmps://cime-fixture.example.net/live";
const PEER_ENDPOINT: &str = "rtmps://peer-fixture.example.net/live";

fn synthetic_nvenc(index: u8) -> HardwareDevice {
    HardwareDevice {
        encoder: Encoder::Nvenc,
        id: format!("nv-{index:064x}"),
        name: "Synthetic NVENC Fixture".into(),
    }
}

fn idle_row(id: &str) -> Row {
    Row {
        id: id.into(),
        state: "idle".into(),
        detail: String::new(),
        kbps: None,
        drops: None,
        has_key: false,
        pending: false,
        running_encoding: None,
    }
}

fn program_uhd_60(hdr: bool) -> ProgramFormat {
    ProgramFormat {
        width: 3840,
        height: 2160,
        fps_num: 60_000,
        fps_den: 1_001,
        sample_rate: 48_000,
        channels: 2,
        hdr,
    }
}

fn find_target<'a>(config: &'a Config, id: &str) -> io::Result<&'a Target> {
    config
        .targets
        .iter()
        .find(|target| target.id == id)
        .ok_or_else(|| io::Error::other(format!("Missing target {id}")))
}

fn expect_save(
    commands: &mpsc::Receiver<Frame>,
    expected_revision: u64,
    expected_id: u64,
) -> io::Result<Config> {
    let frame = commands
        .recv_timeout(Duration::from_secs(3))
        .map_err(|_| io::Error::other("Expected explicit Save after Ctrl+S"))?;
    assert_eq!(
        (frame.epoch, frame.serial, frame.revision, frame.id),
        (3, 9, expected_revision, expected_id)
    );
    let Request::Save(config) = frame.request else {
        return Err(io::Error::other("Expected Request::Save"));
    };
    Ok(config)
}

pub(super) fn exercise() -> io::Result<()> {
    let mut child = Reap(
        Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
            .env("OBS_MULTISTREAM_LOCALE", "en")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut input = child
        .0
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("Missing settings stdin"))?;
    let mut output = BufReader::new(
        child
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Missing settings stdout"))?,
    );
    let (sender, commands) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(Some(frame)) = read_frame::<Frame>(&mut output) {
            if sender.send(frame).is_err() {
                break;
            }
        }
    });

    let device = synthetic_nvenc(1);
    let device_id = device.id.clone();
    let cime_target = Target {
        id: CIME_TARGET_ID.into(),
        name: "CI.ME Studio".into(),
        platform: Platform::Cime,
        endpoint: CIME_ENDPOINT.into(),
        encoding: Encoding {
            encoder: Encoder::Nvenc,
            device: Some(device_id.clone()),
            width: 1280,
            height: 720,
            video_kbps: 4_500,
            audio_kbps: 160,
            track: 2,
            keyframe_sec: 2,
            b_frames: 2,
            fps_divisor: 2,
            ..Encoding::default()
        },
        ..Target::default()
    };
    let peer_target = Target {
        id: PEER_TARGET_ID.into(),
        name: "Relay".into(),
        platform: Platform::Custom,
        endpoint: PEER_ENDPOINT.into(),
        encoding: Encoding {
            encoder: Encoder::Nvenc,
            device: Some(device_id.clone()),
            track: 3,
            ..Encoding::default()
        },
        ..Target::default()
    };

    let mut snapshot = Snapshot {
        epoch: 3,
        serial: 9,
        main_live: true,
        main_kbps: None,
        probing: false,
        delayed: false,
        config: Config {
            revision: 4,
            targets: vec![cime_target.clone(), peer_target.clone()],
            ..Config::default()
        },
        rows: vec![idle_row(CIME_TARGET_ID), idle_row(PEER_TARGET_ID)],
        encoders: vec![Encoder::Nvenc],
        devices: vec![device],
        program: Some(program_uhd_60(false)),
    };
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;

    let window = xdo(&[
        "search",
        "--sync",
        "--onlyvisible",
        "--name",
        "^OBS Multistream",
    ])?;
    xdo(&["windowsize", &window, "1140", "800"])?;
    xdo(&["windowfocus", &window])?;
    let key = |keys: &str| xdo(&["key", keys]);
    let click = |(x, y): (&str, &str)| xdo(&["mousemove", "--window", &window, x, y, "click", "1"]);

    // Open the Recommendations tab and verify CI.ME Premium mutates only the draft until Ctrl+S.
    key("ctrl+3")?;
    capture(&window, "cime-recommendations")?;
    click(CIME_PREMIUM_BUTTON)?;
    assert!(
        commands.try_recv().is_err(),
        "Selecting CI.ME Premium must mutate only the draft without transferring slots"
    );
    capture(&window, "cime-premium-draft")?;

    key("ctrl+s")?;
    let mut saved_premium = expect_save(&commands, 4, 1)?;
    let saved_cime = find_target(&saved_premium, CIME_TARGET_ID)?;
    assert_eq!(saved_cime.platform, Platform::Cime);
    assert_eq!(saved_cime.endpoint, CIME_ENDPOINT);
    assert_eq!(saved_cime.encoding.encoder, Encoder::Nvenc);
    assert_eq!(
        saved_cime.encoding.device.as_deref(),
        Some(device_id.as_str())
    );
    assert_eq!(saved_cime.encoding.track, 2);
    assert_eq!(
        (saved_cime.encoding.width, saved_cime.encoding.height),
        (1920, 1080)
    );
    assert_eq!(saved_cime.encoding.video_kbps, 8_500);
    assert_eq!(saved_cime.encoding.audio_kbps, 320);
    assert_eq!(saved_cime.encoding.keyframe_sec, 1);
    assert_eq!(saved_cime.encoding.fps_divisor, 1);
    assert_eq!(find_target(&saved_premium, PEER_TARGET_ID)?, &peer_target);

    saved_premium.revision = 5;
    snapshot.config = saved_premium;
    write_frame(
        &mut input,
        &Message::Reply {
            id: 1,
            ok: true,
            detail: String::new(),
        },
    )?;
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    thread::sleep(Duration::from_millis(200));

    // Switch the synthetic program to HDR so 4K CI.ME becomes unsupported.
    // A stale click on the 4K Stable coordinate must neither mutate the draft nor commit on Ctrl+S.
    snapshot.program = Some(program_uhd_60(true));
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    thread::sleep(Duration::from_millis(200));
    capture(&window, "cime-hdr-unsupported")?;
    click(CIME_UHD_STABLE_BUTTON)?;
    assert!(
        commands.try_recv().is_err(),
        "Stale click after HDR program update must not send commands"
    );
    key("ctrl+s")?;
    assert!(
        commands.recv_timeout(Duration::from_millis(500)).is_err(),
        "Stale click on unsupported HDR 4K preset must not commit a Save"
    );

    // Restore SDR 3840x2160 60000/1001 and verify 4K Stable remains draft-only until explicit Ctrl+S.
    snapshot.program = Some(program_uhd_60(false));
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    thread::sleep(Duration::from_millis(200));
    click(CIME_UHD_STABLE_BUTTON)?;
    assert!(
        commands.try_recv().is_err(),
        "Selecting CI.ME 4K Stable must mutate only the draft until explicit save"
    );
    capture(&window, "cime-uhd-stable-draft")?;

    key("ctrl+s")?;
    let saved_uhd = expect_save(&commands, 5, 2)?;
    let saved_cime = find_target(&saved_uhd, CIME_TARGET_ID)?;
    assert_eq!(saved_cime.platform, Platform::Cime);
    assert_eq!(saved_cime.endpoint, CIME_ENDPOINT);
    assert_eq!(saved_cime.encoding.encoder, Encoder::Nvenc);
    assert_eq!(
        saved_cime.encoding.device.as_deref(),
        Some(device_id.as_str())
    );
    assert_eq!(saved_cime.encoding.track, 2);
    assert_eq!(
        (saved_cime.encoding.width, saved_cime.encoding.height),
        (3840, 2160)
    );
    assert_eq!(saved_cime.encoding.video_kbps, 25_000);
    assert_eq!(saved_cime.encoding.audio_kbps, 320);
    assert_eq!(saved_cime.encoding.keyframe_sec, 1);
    assert_eq!(saved_cime.encoding.b_frames, 0);
    assert_eq!(
        saved_cime.encoding.nvenc_tuning,
        obs_multistream_destinations::NvencTuning::P5
    );
    assert_eq!(saved_cime.encoding.fps_divisor, 1);
    assert_eq!(find_target(&saved_uhd, PEER_TARGET_ID)?, &peer_target);
    assert!(saved_uhd.limits.is_none());
    assert!(saved_uhd.presets.is_empty());

    input.flush()?;
    drop(input);
    if !child.0.wait()?.success() {
        return Err(io::Error::other("Settings process exited unsuccessfully"));
    }
    Ok(())
}
