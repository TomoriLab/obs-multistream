//! Exercise the production combobox on native_ipc's private Xvfb display with synthetic devices.
use super::*;
use obs_multistream_destinations::{Control, Target, wire::HardwareDevice};
use std::sync::mpsc;

fn card(encoder: Encoder, index: u8, name: &str) -> HardwareDevice {
    let prefix = if encoder == Encoder::Nvenc {
        "nv"
    } else {
        "va"
    };
    HardwareDevice {
        encoder,
        id: format!("{prefix}-{index:064x}"),
        name: name.into(),
    }
}

pub(super) fn exercise() -> io::Result<()> {
    let mut child = Reap(
        Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
            .env("OBS_MULTISTREAM_LOCALE", "en")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut input = child.0.stdin.take().expect("settings input");
    let mut output = BufReader::new(child.0.stdout.take().expect("settings output"));
    let (sender, commands) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(Some(frame)) = read_frame::<Frame>(&mut output) {
            if sender.send(frame).is_err() {
                break;
            }
        }
    });
    let mut snapshot = Snapshot {
        epoch: 2,
        serial: 7,
        main_live: true,
        main_kbps: None,
        program: None,
        delayed: false,
        probing: false,
        config: Config {
            revision: 3,
            targets: vec![Target {
                id: "studio".into(),
                name: "Studio".into(),
                control: Control::Linked,
                endpoint: "rtmps://studio.example.net/live".into(),
                ..Target::default()
            }],
            ..Config::default()
        },
        rows: vec![Row {
            id: "studio".into(),
            state: "idle".into(),
            detail: String::new(),
            kbps: None,
            drops: None,
            has_key: false,
            pending: false,
            running_encoding: None,
        }],
        encoders: vec![Encoder::Nvenc, Encoder::Qsv, Encoder::Vaapi],
        devices: vec![
            card(Encoder::Nvenc, 1, "NVIDIA GeForce RTX 5080"),
            card(Encoder::Vaapi, 2, "Intel Arc Graphics"),
        ],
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
    let click = |x: &str, y: &str| xdo(&["mousemove", "--window", &window, x, y, "click", "1"]);
    key("ctrl+2")?;
    click("570", "248")?;
    capture(&window, "gpu-list")?;
    key("Down")?;
    key("ctrl+Return")?;
    key("Escape")?;
    key("ctrl+s")?;
    assert!(
        commands.try_recv().is_err(),
        "Modified Enter or Escape committed a GPU"
    );

    // A background click dismisses the popup and returns keyboard focus to the selector.
    click("570", "248")?;
    click("150", "75")?;
    key("Return")?;
    key("End")?;
    key("Return")?;
    capture(&window, "gpu-chosen")?;
    key("Tab")?;
    key("Return")?;
    let first = commands
        .recv_timeout(Duration::from_secs(3))
        .expect("Refresh from dirty draft");
    assert_eq!(
        (first.epoch, first.serial, first.revision, first.id),
        (2, 7, 3, 1)
    );
    assert_eq!(first.request, Request::RefreshDevices);
    snapshot.probing = true;
    write_frame(
        &mut input,
        &Message::Reply {
            id: first.id,
            ok: true,
            detail: String::new(),
        },
    )?;
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    thread::sleep(Duration::from_millis(200));
    click("570", "248")?;
    key("Return")?;
    assert!(commands.try_recv().is_err());

    // The selected device disappeared. An unqualified Enter may not silently reset to Auto.
    snapshot.probing = false;
    snapshot.devices.clear();
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    thread::sleep(Duration::from_millis(200));
    click("570", "248")?;
    key("Return")?;
    key("Escape")?;
    capture(&window, "gpu-unavailable")?;
    snapshot.devices = (0..12)
        .map(|id| card(Encoder::Vaapi, id + 10, &format!("Intel Arc fixture {id}")))
        .collect();
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    thread::sleep(Duration::from_millis(200));
    click("570", "248")?;
    key("End")?;
    capture(&window, "gpu-scroll")?;
    snapshot.devices.reverse();
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    thread::sleep(Duration::from_millis(200));
    key("Return")?;
    assert!(commands.try_recv().is_err());
    click("570", "248")?;
    key("End")?;
    key("Up")?;
    key("Down")?;
    key("Return")?;
    assert!(commands.try_recv().is_err());
    key("ctrl+s")?;
    let saved = commands
        .recv_timeout(Duration::from_secs(3))
        .expect("Explicit Save");
    let Request::Save(config) = saved.request else {
        return Err(io::Error::other("Expected Save"));
    };
    let selected = &config.targets.first().expect("destination").encoding;
    assert_eq!(selected.encoder, Encoder::Vaapi);
    assert_eq!(
        selected.device.as_ref(),
        snapshot.devices.last().map(|d| &d.id)
    );
    drop(input);
    assert!(child.0.wait()?.success());
    Ok(())
}
