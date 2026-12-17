#![allow(clippy::expect_used)]

use obs_multistream_destinations::wire::{HardwareDevice, Request, Row, Snapshot};
use obs_multistream_destinations::{Config, Control, Encoder, Encoding, Platform, Target};
use obs_multistream_settings::editor::Editor;

use super::DeviceMenu;

fn hw(encoder: Encoder, id: &str, name: &str) -> HardwareDevice {
    let prefix = if encoder == Encoder::Nvenc {
        "nv"
    } else {
        "va"
    };
    HardwareDevice {
        encoder,
        id: format!("{prefix}-{}", id.repeat(64)),
        name: name.to_owned(),
    }
}

fn row(id: &str, state: &str, pending: bool) -> Row {
    Row {
        id: id.to_owned(),
        state: state.to_owned(),
        detail: String::new(),
        kbps: None,
        drops: None,
        has_key: true,
        pending,
        running_encoding: None,
    }
}

fn target(id: &str, platform: Platform, encoder: Encoder, device: Option<&str>) -> Target {
    Target {
        id: id.to_owned(),
        name: id.to_owned(),
        endpoint: "rtmps://studio.example.net/live".into(),
        control: Control::Linked,
        platform,
        encoding: Encoding {
            encoder,
            device: device.map(str::to_owned),
            ..Encoding::default()
        },
        ..Target::default()
    }
}

fn snapshot(
    targets: Vec<Target>,
    rows: Vec<Row>,
    devices: Vec<HardwareDevice>,
    probing: bool,
) -> Snapshot {
    Snapshot {
        epoch: 1,
        serial: 1,
        config: Config {
            revision: 1,
            targets,
            ..Config::default()
        },
        rows,
        program: None,
        main_live: false,
        main_kbps: None,
        delayed: false,
        encoders: vec![Encoder::Nvenc, Encoder::Vaapi, Encoder::Qsv],
        devices,
        probing,
    }
}

#[test]
fn missing_device_id_leaves_selection_unset_until_explicit_navigation() {
    let default_platform = Target::default().platform;
    let mut editor = Editor::new(snapshot(
        vec![target(
            "t1",
            default_platform,
            Encoder::Vaapi,
            Some("/dev/dri/renderD129"),
        )],
        vec![row("t1", "idle", false)],
        vec![hw(Encoder::Vaapi, "a", "AMD Radeon RX")],
        false,
    ));

    let mut menu = DeviceMenu::new(&editor).expect("vaapi menu should open");
    // Missing hardware IDs must not silently highlight Automatic or another GPU.
    assert_eq!(menu.selected, None);
    assert_eq!(menu.active, None);
    assert_eq!(menu.rows.len(), 1);

    menu.step(0);
    assert_eq!(menu.active, None);

    menu.step(1);
    assert_eq!(menu.active, Some(0));

    menu.choose(&mut editor, 0)
        .expect("explicitly choosing Automatic should succeed");
    let encoding = editor.editing_encoding().expect("current encoding");
    assert_eq!(encoding.encoder, Encoder::Vaapi);
    assert_eq!(encoding.device, None);
}

#[test]
fn duplicate_model_names_distinguish_devices_by_opaque_id() {
    let default_platform = Target::default().platform;
    let devices = vec![
        hw(Encoder::Nvenc, "0", "NVIDIA GeForce RTX 4090"),
        hw(Encoder::Nvenc, "1", "NVIDIA GeForce RTX 4090"),
    ];
    let mut editor = Editor::new(snapshot(
        vec![target(
            "t1",
            default_platform,
            Encoder::Nvenc,
            Some(&format!("nv-{}", "1".repeat(64))),
        )],
        vec![row("t1", "idle", false)],
        devices,
        false,
    ));

    let menu = DeviceMenu::new(&editor).expect("nvenc menu should open");
    // Row 0 is Automatic, so matching opaque id "1" must select row 2 rather than row 1.
    assert_eq!(menu.selected, Some(2));
    assert_eq!(menu.active, Some(2));

    menu.choose(&mut editor, 1)
        .expect("choosing first GPU should succeed");
    assert_eq!(
        editor
            .editing_encoding()
            .expect("current encoding")
            .device
            .as_deref(),
        Some(format!("nv-{}", "0".repeat(64)).as_str())
    );
}

#[test]
fn stale_device_list_reorder_and_rename_invalidate_menu_without_leaking_id() {
    let default_platform = Target::default().platform;
    let devices = vec![
        hw(Encoder::Nvenc, "0", "NVIDIA GeForce RTX 4090"),
        hw(Encoder::Vaapi, "a", "AMD Radeon RX"),
    ];
    let mut editor = Editor::new(snapshot(
        vec![target("t1", default_platform, Encoder::Auto, None)],
        vec![row("t1", "idle", false)],
        devices,
        false,
    ));

    let menu = DeviceMenu::new(&editor).expect("auto menu should open");
    assert_eq!(menu.selected, Some(0));
    assert_eq!(menu.active, Some(0));
    assert!(menu.current(&editor));

    // Reordering invalidates row indices and must reject selection without exposing opaque IDs.
    editor.snapshot.devices.reverse();
    assert!(!menu.current(&editor));
    let err = menu
        .choose(&mut editor, 2)
        .expect_err("reordered device list must fail");
    assert!(!err.contains(&format!("va-{}", "a".repeat(64))));
    assert_eq!(
        editor.editing_encoding().expect("current encoding").encoder,
        Encoder::Auto
    );
    assert_eq!(
        editor.editing_encoding().expect("current encoding").device,
        None
    );

    // Restoring order and renaming a device must also invalidate the open menu.
    editor.snapshot.devices.reverse();
    assert!(menu.current(&editor));
    editor
        .snapshot
        .devices
        .get_mut(1)
        .expect("second device should exist")
        .name = "AMD Radeon RX (Renamed)".to_owned();
    assert!(!menu.current(&editor));
}

#[test]
fn stale_encoder_and_snapshot_metadata_invalidate_menu() {
    let default_platform = Target::default().platform;
    let devices = vec![
        hw(Encoder::Nvenc, "0", "NVIDIA GeForce RTX 4090"),
        hw(Encoder::Vaapi, "a", "AMD Radeon RX"),
    ];
    let mut editor = Editor::new(snapshot(
        vec![
            target("t1", default_platform, Encoder::Auto, None),
            target("t2", default_platform, Encoder::Auto, None),
        ],
        vec![row("t1", "idle", false), row("t2", "idle", false)],
        devices,
        false,
    ));

    let menu = DeviceMenu::new(&editor).expect("auto menu should open");
    assert!(menu.current(&editor));

    // Changing the backend in draft invalidates a menu opened for Auto.
    editor
        .draft
        .targets
        .first_mut()
        .expect("first target should exist")
        .encoding
        .encoder = Encoder::Vaapi;
    assert!(!menu.current(&editor));
    let err = menu
        .choose(&mut editor, 1)
        .expect_err("stale encoder must fail");
    assert!(!err.contains(&format!("va-{}", "a".repeat(64))));
    assert_eq!(
        editor.editing_encoding().expect("current encoding").encoder,
        Encoder::Vaapi
    );
    assert_eq!(
        editor.editing_encoding().expect("current encoding").device,
        None
    );

    // Restore encoder and verify epoch, serial, revision, and destination changes invalidate.
    editor
        .draft
        .targets
        .first_mut()
        .expect("first target should exist")
        .encoding
        .encoder = Encoder::Auto;
    assert!(menu.current(&editor));

    editor.snapshot.epoch += 1;
    assert!(!menu.current(&editor));
    editor.snapshot.epoch -= 1;

    editor.snapshot.serial += 1;
    assert!(!menu.current(&editor));
    editor.snapshot.serial -= 1;

    editor.snapshot.config.revision += 1;
    assert!(!menu.current(&editor));
    editor.snapshot.config.revision -= 1;

    editor.selected = Some("t2".to_owned());
    assert!(!menu.current(&editor));
}

#[test]
fn disabled_selection_rejects_unsupported_probing_pending_and_active_chzzk() {
    let default_platform = Target::default().platform;
    let devices = vec![
        hw(Encoder::Nvenc, "0", "NVIDIA GeForce RTX 4090"),
        hw(Encoder::Vaapi, "a", "AMD Radeon RX"),
    ];

    for unsupported in [
        Encoder::Qsv,
        Encoder::Amf,
        Encoder::VideoToolbox,
        Encoder::Main,
    ] {
        let editor = Editor::new(snapshot(
            vec![target("t1", default_platform, unsupported, None)],
            vec![row("t1", "idle", false)],
            devices.clone(),
            false,
        ));
        assert!(DeviceMenu::new(&editor).is_none());
    }

    let probing_editor = Editor::new(snapshot(
        vec![target("t1", default_platform, Encoder::Nvenc, None)],
        vec![row("t1", "idle", false)],
        devices.clone(),
        true,
    ));
    assert!(DeviceMenu::new(&probing_editor).is_none());

    let mut chzzk_editor = Editor::new(snapshot(
        vec![target("t1", Platform::Chzzk, Encoder::Nvenc, None)],
        vec![row("t1", "idle", false)],
        devices,
        false,
    ));
    let menu = DeviceMenu::new(&chzzk_editor).expect("idle CHZZK menu should open");
    assert!(menu.current(&chzzk_editor));

    // Active CHZZK destinations lock encoding changes and invalidate any open menu.
    chzzk_editor
        .snapshot
        .rows
        .first_mut()
        .expect("row should exist")
        .state = "live".to_owned();
    assert!(!menu.current(&chzzk_editor));
    assert!(DeviceMenu::new(&chzzk_editor).is_none());
    assert!(menu.choose(&mut chzzk_editor, 1).is_err());

    // Probing or an in-flight request must also invalidate and block reopening.
    chzzk_editor
        .snapshot
        .rows
        .first_mut()
        .expect("row should exist")
        .state = "idle".to_owned();
    chzzk_editor.snapshot.probing = true;
    assert!(!menu.current(&chzzk_editor));
    chzzk_editor.snapshot.probing = false;

    let _ = chzzk_editor
        .issue(Request::Forget("t1".to_owned()))
        .expect("idle committed target should accept request");
    assert!(chzzk_editor.pending());
    assert!(!menu.current(&chzzk_editor));
    assert!(DeviceMenu::new(&chzzk_editor).is_none());
    assert!(menu.choose(&mut chzzk_editor, 1).is_err());
}

#[test]
fn clamped_keyboard_navigation_never_wraps() {
    let default_platform = Target::default().platform;
    let devices = vec![
        hw(Encoder::Nvenc, "0", "NVIDIA GeForce RTX 4090"),
        hw(Encoder::Nvenc, "1", "NVIDIA GeForce RTX 4080"),
    ];
    let editor = Editor::new(snapshot(
        vec![target("t1", default_platform, Encoder::Nvenc, Some("9"))],
        vec![row("t1", "idle", false)],
        devices,
        false,
    ));

    // Up from None enters at the last hardware row (N = 2), then clamps at both ends.
    let mut from_up = DeviceMenu::new(&editor).expect("nvenc menu should open");
    assert_eq!(from_up.active, None);
    from_up.step(-1);
    assert_eq!(from_up.active, Some(2));
    from_up.step(1);
    assert_eq!(from_up.active, Some(2));
    from_up.step(-1);
    assert_eq!(from_up.active, Some(1));
    from_up.step(-1);
    assert_eq!(from_up.active, Some(0));
    from_up.step(-1);
    assert_eq!(from_up.active, Some(0));
    from_up.step(100);
    assert_eq!(from_up.active, Some(2));
    from_up.step(-100);
    assert_eq!(from_up.active, Some(0));

    // Down from None enters at row 0 (Automatic).
    let mut from_down = DeviceMenu::new(&editor).expect("nvenc menu should open");
    assert_eq!(from_down.active, None);
    from_down.step(1);
    assert_eq!(from_down.active, Some(0));
}
#[test]
fn raw_identifiers_and_driver_paths_never_become_display_labels() {
    let automatic = super::display_name(&[], 0);
    for raw in ["0", "/dev/dri/renderD128", "renderD128", r"\\?\PCI\device"] {
        let card = hw(Encoder::Vaapi, "e", raw);
        let shown = super::display_name(&[card], 1);
        assert!(!shown.contains(raw));
        assert_ne!(shown, automatic);
    }
    let mut card = hw(Encoder::Nvenc, "a", "NVIDIA GeForce RTX 5080");
    assert_eq!(
        super::display_name(std::slice::from_ref(&card), 1),
        card.name
    );
    card.name = card.id.to_ascii_uppercase();
    assert_ne!(
        super::display_name(std::slice::from_ref(&card), 1),
        card.name
    );
    let cards = [
        hw(Encoder::Nvenc, "a", "Same studio model"),
        hw(Encoder::Nvenc, "b", "Same studio model"),
    ];
    assert_ne!(
        super::display_name(&cards, 1),
        super::display_name(&cards, 2)
    );
}
