//! The settings window is never a server and has no key-store or network access.
use async_channel::{Receiver, Sender};
use obs_multistream_destinations::{
    Config, Control, Encoder, Encoding, Platform, Protocol, Target,
    wire::{self, Command, Message, Request, Row, Snapshot},
};
use obs_multistream_i18n::tr;
use obs_multistream_settings::recommend::{Plan, apply};
use std::{
    io::{self, IsTerminal},
    thread,
};

pub enum Backend {
    Ipc(Sender<Command>),
    Demo,
}

pub struct Session {
    pub initial: Snapshot,
    pub backend: Backend,
    pub updates: Option<Receiver<Message>>,
}

impl Session {
    pub fn open() -> io::Result<Self> {
        let mut args = std::env::args_os().skip(1);
        match (args.next(), args.next()) {
            (None, None) if !io::stdin().is_terminal() => Self::connect(),
            (Some(option), None) if option == "--demo" => Ok(Self {
                initial: demo(),
                backend: Backend::Demo,
                updates: None,
            }),
            _ => Err(io::ErrorKind::InvalidInput.into()),
        }
    }

    fn connect() -> io::Result<Self> {
        let Some(Message::Status(initial)) = wire::read_frame(&mut io::stdin().lock())? else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        initial
            .config
            .validate()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        let (messages, updates) = async_channel::bounded(8);
        let (outgoing, commands) = async_channel::bounded::<Command>(2);
        // Blocking stdio belongs to the workers. Neither the UI nor the OBS
        // render thread should wait for a pipe to drain.
        thread::Builder::new()
            .name("settings-reader".into())
            .spawn(move || {
                let mut input = io::stdin().lock();
                while let Ok(Some(message)) = wire::read_frame::<Message>(&mut input) {
                    if matches!(&message, Message::Status(s) if s.config.validate().is_err())
                        || messages.send_blocking(message).is_err()
                    {
                        break;
                    }
                }
            })?;
        let abort = updates.clone();
        thread::Builder::new()
            .name("settings-writer".into())
            .spawn(move || {
                while let Ok(command) = commands.recv_blocking() {
                    if wire::write_frame(&mut io::stdout().lock(), &command).is_err() {
                        abort.close();
                        break;
                    }
                }
            })?;
        Ok(Self {
            initial,
            backend: Backend::Ipc(outgoing),
            updates: Some(updates),
        })
    }
}

fn demo() -> Snapshot {
    let targets = vec![
        Target {
            id: "chzzk".into(),
            name: tr("settings.demo.chzzk").into(),
            protocol: Protocol::Rtmp,
            endpoint: "rtmp://studio.example.net/live".into(),
            platform: Platform::Chzzk,
            control: Control::Linked,
            auto_start: true,
            allow_plaintext: true,
            encoding: apply(Plan::Native1080, Platform::Chzzk, &Encoding::default())
                .unwrap_or_default(),
            ..Target::default()
        },
        Target {
            id: "youtube".into(),
            name: "YouTube".into(),
            endpoint: "rtmps://ingest.example.net/live2".into(),
            platform: Platform::YouTube,
            control: Control::Linked,
            auto_start: true,
            encoding: apply(Plan::Native1080, Platform::YouTube, &Encoding::default())
                .unwrap_or_default(),
            ..Target::default()
        },
        Target {
            id: "relay".into(),
            name: tr("settings.demo.relay").into(),
            endpoint: "srt://relay.example.net:9000".into(),
            protocol: Protocol::Srt,
            encoding: Encoding {
                width: 1280,
                height: 720,
                video_kbps: 3000,
                track: 2,
                ..Encoding::default()
            },
            ..Target::default()
        },
    ];
    let rows = targets
        .iter()
        .map(|t| Row {
            id: t.id.clone(),
            state: "idle".into(),
            detail: String::new(),
            kbps: None,
            drops: None,
            has_key: t.id != "relay",
            pending: false,
            running_encoding: None,
        })
        .collect();
    Snapshot {
        epoch: 1,
        serial: 1,
        config: Config {
            revision: 1,
            targets,
            ..Config::default()
        },
        rows,
        main_live: true,
        main_kbps: None,
        devices: vec![
            wire::HardwareDevice {
                encoder: Encoder::Nvenc,
                name: "NVIDIA GeForce RTX 5080".into(),
                id: format!("nv-{}", "a".repeat(64)),
            },
            wire::HardwareDevice {
                encoder: Encoder::Vaapi,
                name: "Intel Arc Graphics".into(),
                id: format!("va-{}", "b".repeat(64)),
            },
        ],
        probing: false,
        program: Some(obs_multistream_destinations::wire::ProgramFormat {
            width: 1920,
            height: 1080,
            fps_num: 60,
            fps_den: 1,
            sample_rate: 48_000,
            channels: 2,
            hdr: false,
        }),
        delayed: false,
        encoders: vec![Encoder::Nvenc, Encoder::Qsv, Encoder::Vaapi],
    }
}

/// A demo never accepts credentials or initiates a real connection.
pub fn simulate(snapshot: &Snapshot, command: Command) -> [Message; 2] {
    let mut next = snapshot.clone();
    let ok = match command.request {
        Request::Save(mut config) => {
            config.revision = next.config.revision.saturating_add(1);
            next.rows = config
                .targets
                .iter()
                .map(|t| {
                    let unchanged = next
                        .config
                        .targets
                        .iter()
                        .any(|old| old.id == t.id && old.binding() == t.binding());
                    if unchanged && let Some(row) = next.rows.iter().find(|x| x.id == t.id) {
                        return row.clone();
                    }
                    Row {
                        id: t.id.clone(),
                        state: "idle".into(),
                        detail: String::new(),
                        kbps: None,
                        drops: None,
                        has_key: false,
                        pending: false,
                        running_encoding: None,
                    }
                })
                .collect();
            next.config = config;
            true
        }
        Request::RefreshDevices => true,
        Request::Start(ids) => {
            for row in &mut next.rows {
                if ids.contains(&row.id) {
                    row.state = "live".into();
                }
            }
            true
        }
        Request::Forget(_) | Request::Credential(_) | Request::Activate => false,
    };
    [
        Message::Reply {
            id: command.id,
            ok,
            detail: if ok {
                tr("settings.demo.changed")
            } else {
                tr("settings.demo.key_disabled")
            }
            .into(),
        },
        Message::Status(next),
    ]
}
