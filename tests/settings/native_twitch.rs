//! Exercise Twitch recommendations and official RTMPS selection on native_ipc's private Xvfb display.

use super::*;
use obs_multistream_destinations::{
    Encoding, NvencTuning, Platform, Target,
    wire::{HardwareDevice, ProgramFormat},
};
use obs_multistream_settings::recommend;
use std::sync::mpsc;

// Use the center of the two controls in the synthetic 1140×800 window.
const TWITCH_1080P50_BUTTON: (&str, &str) = ("377", "431");
const TWITCH_OFFICIAL_SERVER_BUTTON: (&str, &str) = ("355", "394");

const TWITCH_TARGET_ID: &str = "twitch-fixture";
const CUSTOM_APP_ENDPOINT: &str = "rtmps://stream.example.net/app";
const EPOCH: u64 = 4;
const SERIAL: u64 = 11;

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
        (EPOCH, SERIAL, expected_revision, expected_id)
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

    let device_id = format!("nv-{:064x}", 1u8);
    let device = HardwareDevice {
        encoder: Encoder::Nvenc,
        id: device_id.clone(),
        name: "Synthetic NVENC Fixture".into(),
    };
    let twitch_target = Target {
        id: TWITCH_TARGET_ID.into(),
        name: "Twitch Studio".into(),
        platform: Platform::Twitch,
        protocol: Protocol::Rtmps,
        endpoint: CUSTOM_APP_ENDPOINT.into(),
        encoding: Encoding {
            encoder: Encoder::Nvenc,
            nvenc_tuning: NvencTuning::Standard,
            device: Some(device_id.clone()),
            width: 1280,
            height: 720,
            video_kbps: 3_000,
            audio_kbps: 160,
            track: 2,
            keyframe_sec: 1,
            b_frames: 0,
            fps_divisor: 2,
        },
        ..Target::default()
    };
    let mut snapshot = Snapshot {
        epoch: EPOCH,
        serial: SERIAL,
        main_live: true,
        main_kbps: None,
        probing: false,
        delayed: false,
        config: Config {
            revision: 6,
            targets: vec![twitch_target],
            ..Config::default()
        },
        rows: vec![Row {
            id: TWITCH_TARGET_ID.into(),
            state: "idle".into(),
            detail: String::new(),
            kbps: None,
            drops: None,
            has_key: false,
            pending: false,
            running_encoding: None,
        }],
        encoders: vec![Encoder::Nvenc],
        devices: vec![device],
        program: Some(ProgramFormat {
            width: 1920,
            height: 1080,
            fps_num: 50,
            fps_den: 1,
            sample_rate: 48_000,
            channels: 2,
            hdr: false,
        }),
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

    // Verify Twitch 1080p50 edits only the draft until explicit Ctrl+S and preserves device, track and custom /app URL.
    key("ctrl+3")?;
    capture(&window, "twitch-recommendations")?;
    click(TWITCH_1080P50_BUTTON)?;
    assert!(
        commands.try_recv().is_err(),
        "Selecting Twitch 1080p50 must mutate only the draft"
    );
    capture(&window, "twitch-1080p50-draft")?;

    key("ctrl+s")?;
    let mut saved = expect_save(&commands, 6, 1)?;
    let target = find_target(&saved, TWITCH_TARGET_ID)?;
    assert_eq!(target.platform, Platform::Twitch);
    assert_eq!(target.protocol, Protocol::Rtmps);
    assert_eq!(target.endpoint, CUSTOM_APP_ENDPOINT);
    assert_eq!(target.encoding.encoder, Encoder::Nvenc);
    assert_eq!(target.encoding.nvenc_tuning, NvencTuning::P5);
    assert_eq!(target.encoding.device.as_deref(), Some(device_id.as_str()));
    assert_eq!(target.encoding.track, 2);
    assert_eq!(
        (target.encoding.width, target.encoding.height),
        (1920, 1080)
    );
    assert_eq!(target.encoding.video_kbps, 6_000);
    assert_eq!(target.encoding.audio_kbps, 96);
    assert_eq!(target.encoding.keyframe_sec, 2);
    assert_eq!(target.encoding.b_frames, 2);
    assert_eq!(target.encoding.fps_divisor, 1);

    saved.revision = 7;
    snapshot.config = saved;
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

    // Confirm the optional official-server action under Server updates only the draft endpoint and never embeds a stream key.
    key("ctrl+1")?;
    capture(&window, "twitch-server")?;
    click(TWITCH_OFFICIAL_SERVER_BUTTON)?;
    assert!(
        commands.try_recv().is_err(),
        "Applying the official Twitch RTMPS server must stay draft-only"
    );
    capture(&window, "twitch-official-server-draft")?;

    key("ctrl+s")?;
    let saved_server = expect_save(&commands, 7, 2)?;
    let target = find_target(&saved_server, TWITCH_TARGET_ID)?;
    assert_eq!(target.protocol, Protocol::Rtmps);
    assert_eq!(target.endpoint, recommend::TWITCH_RTMPS_SERVER);
    assert!(target.endpoint.ends_with("/app"));
    assert_eq!(target.encoding.device.as_deref(), Some(device_id.as_str()));
    assert_eq!(target.encoding.track, 2);

    // Reject an accidental key suffix rather than sending the untrusted address over IPC.
    snapshot.config = saved_server;
    snapshot.config.revision = 8;
    write_frame(
        &mut input,
        &Message::Reply {
            id: 2,
            ok: true,
            detail: String::new(),
        },
    )?;
    write_frame(&mut input, &Message::Status(snapshot))?;
    thread::sleep(Duration::from_millis(200));
    click(("550", "346"))?;
    key("ctrl+a")?;
    xdo(&[
        "type",
        "--delay",
        "5",
        "rtmps://stream.example.net/app/test-only-marker",
    ])?;
    key("ctrl+s")?;
    assert!(
        commands.recv_timeout(Duration::from_millis(400)).is_err(),
        "Private key suffix must be blocked before IPC"
    );
    input.flush()?;
    drop(input);
    if !child.0.wait()?.success() {
        return Err(io::Error::other("Settings process exited unsuccessfully"));
    }
    Ok(())
}
