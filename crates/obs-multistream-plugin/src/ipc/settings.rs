//! Host side of the on-demand native settings window.
//!
//! Channel errors invalidate the entire session. The caller must drop a failed process
//! and compare the command epoch, ticket, and revision with the live controller state.

mod mailbox;

use std::env;
use std::io::{self, BufReader};
use std::path::Path;
use std::process::{Child, Command as ChildCommand, Stdio};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use mailbox::Mailbox;
use obs_multistream_destinations::wire::{Command, Message, Snapshot, read_frame, write_frame};

#[cfg(unix)]
use std::os::unix::net::UnixStream;

/// Owns one child and both pipe workers. Only the workers may wait for I/O.
pub struct SettingsProcess {
    child: Child,
    channel: Arc<Channel>,
    workers: Vec<JoinHandle<()>>,
}

struct Channel {
    mailbox: Mailbox,
    #[cfg(unix)]
    cancel: [UnixStream; 2],
}

impl Channel {
    fn close(&self) {
        self.mailbox.close();
        #[cfg(unix)]
        for stream in &self.cancel {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// The host resolves the helper from its trusted installation, never from a profile.
fn command_for(executable: &Path) -> io::Result<ChildCommand> {
    let name = format!("obs-multistream-settings{}", env::consts::EXE_SUFFIX);
    if !executable.is_absolute()
        || executable.file_name() != Some(name.as_ref())
        || !executable.symlink_metadata()?.is_file()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid settings executable",
        ));
    }
    let mut command = ChildCommand::new(executable);
    command.env_clear().stderr(Stdio::null());
    command.env("OBS_MULTISTREAM_LOCALE", obs_multistream_i18n::locale());
    if let Some(directory) = executable.parent() {
        command.current_dir(directory);
    }
    // Never forward arbitrary OBS credentials, plugin configuration or loader overrides.
    for key in [
        "PATH",
        "LANGUAGE",
        "LC_TIME",
        "LC_NUMERIC",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "LC_MESSAGES",
    ] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    #[cfg(unix)]
    let platform_vars = [
        "HOME",
        "USER",
        "TMPDIR",
        "DISPLAY",
        "XAUTHORITY",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
        "XDG_CONFIG_HOME",
        "XDG_CONFIG_DIRS",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_DIRS",
        "DBUS_SESSION_BUS_ADDRESS",
        "XMODIFIERS",
        "GTK_IM_MODULE",
    ];
    #[cfg(windows)]
    let platform_vars = [
        "SystemRoot",
        "SystemDrive",
        "ProgramData",
        "WINDIR",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
    ];
    for key in platform_vars {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW only suppresses a console. SW_HIDE could hide the actual GUI.
        command.creation_flags(0x0800_0000);
    }
    Ok(command)
}

impl SettingsProcess {
    pub fn launch(executable: &Path, initial: Snapshot) -> io::Result<Self> {
        let mut command = command_for(executable)?;
        #[cfg(unix)]
        let (read_end, mut write_end, cancel) = {
            use std::os::fd::OwnedFd;
            // Explicit shutdown can interrupt both workers even if another process
            // inadvertently retains a duplicate descriptor for the child's pipes.
            let (read_end, stdout) = UnixStream::pair()?;
            let (write_end, stdin) = UnixStream::pair()?;
            command
                .stdin(OwnedFd::from(stdin))
                .stdout(OwnedFd::from(stdout));
            let cancel = [read_end.try_clone()?, write_end.try_clone()?];
            (read_end, write_end, cancel)
        };
        #[cfg(not(unix))]
        command.stdin(Stdio::piped()).stdout(Stdio::piped());

        // Establish ownership before any fallible setup so partial launches also reap the child.
        let mut this = Self {
            child: command.spawn()?,
            channel: Arc::new(Channel {
                mailbox: Mailbox::default(),
                #[cfg(unix)]
                cancel,
            }),
            workers: Vec::with_capacity(2),
        };
        drop(command);
        #[cfg(not(unix))]
        let (read_end, mut write_end) = (
            this.child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("missing settings stdout"))?,
            this.child
                .stdin
                .take()
                .ok_or_else(|| io::Error::other("missing settings stdin"))?,
        );

        this.worker("obs-ms-reader", move |mailbox| {
            let mut input = BufReader::new(read_end);
            while let Some(command) = read_frame::<Command>(&mut input)? {
                mailbox.receive(command)?;
            }
            Ok(())
        })?;
        this.worker("obs-ms-writer", move |mailbox| {
            // Never coalesce the initial handshake with subsequent status changes.
            write_frame(&mut write_end, &Message::Status(initial))?;
            loop {
                write_frame(&mut write_end, &mailbox.next()?)?;
            }
        })?;
        Ok(this)
    }

    fn worker(
        &mut self,
        name: &str,
        run: impl FnOnce(&Mailbox) -> io::Result<()> + Send + 'static,
    ) -> io::Result<()> {
        let channel = Arc::clone(&self.channel);
        let worker = thread::Builder::new().name(name.into()).spawn(move || {
            // Never propagate arbitrary peer I/O errors or malformed frame data to the OBS log.
            let _ = run(&channel.mailbox);
            channel.close();
        })?;
        self.workers.push(worker);
        Ok(())
    }

    /// Enqueue without waiting for the child to read. A newer snapshot supersedes a pending one.
    pub fn send(&mut self, message: Message) -> io::Result<()> {
        self.channel.mailbox.push(message)
    }

    /// A disconnected child cannot authorize work remaining in its command queue.
    pub fn poll(&mut self) -> io::Result<Option<Command>> {
        if self.child.try_wait()?.is_some() || self.workers.iter().any(JoinHandle::is_finished) {
            self.channel.close();
        }
        self.channel.mailbox.poll()
    }
}

impl Drop for SettingsProcess {
    fn drop(&mut self) {
        self.channel.close();
        // Reap before joining to unblock pipes when the child is wedged or stopped reading.
        let _ = self.child.kill();
        let _ = self.child.wait();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/plugin/settings.rs"]
mod tests;
