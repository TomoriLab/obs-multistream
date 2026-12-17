#![forbid(unsafe_code)]
#![deny(unused)]

use std::env;
use std::io::{self, BufRead, Write};
use std::thread;
use std::time::Duration;

const FOCUS: &str = "{\"version\":1,\"payload\":\"focus\"}\n";
const REPLY: &str =
    "{\"version\":1,\"payload\":{\"reply\":{\"id\":2,\"ok\":true,\"detail\":\"ready\"}}}\n";

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_line(reader: &mut impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    (reader.read_line(&mut line)? != 0)
        .then_some(line)
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "unexpected EOF"))
}

fn parse_epoch(line: &str) -> io::Result<u64> {
    let rest = line
        .strip_suffix('\n')
        .and_then(|body| body.strip_prefix(r#"{"version":1,"payload":{"status":{"epoch":"#))
        .ok_or_else(|| invalid("invalid initial status"))?;
    let (digits, tail) = rest
        .split_once(',')
        .ok_or_else(|| invalid("missing comma"))?;
    if !tail.ends_with("}}}") {
        return Err(invalid("malformed status frame"));
    }
    digits.parse().map_err(|_| invalid("invalid epoch"))
}

fn send_command(writer: &mut impl Write, epoch: u64, id: u64) -> io::Result<()> {
    writeln!(
        writer,
        r#"{{"version":1,"payload":{{"epoch":{epoch},"serial":0,"revision":0,"id":{id},"request":"activate"}}}}"#
    )?;
    writer.flush()
}

fn allow_broken_pipe(result: io::Result<()>) -> io::Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(error),
    }
}

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let epoch = parse_epoch(&read_line(&mut input)?)?;

    match epoch {
        1 => {
            send_command(&mut output, epoch, 1)?;
            if read_line(&mut input)? != FOCUS {
                return Err(invalid("expected focus"));
            }
            send_command(&mut output, epoch, 2)?;
            if read_line(&mut input)? != REPLY {
                return Err(invalid("expected ready reply"));
            }
            send_command(&mut output, epoch, 3)?;
        }
        2 => output
            .write_all(b"{malformed\n")
            .and_then(|()| output.flush())?,
        3 => {
            send_command(&mut output, epoch, 1)?;
            send_command(&mut output, epoch, 1)?;
        }
        4 => {
            let alive = std::fs::File::create_new("alive")?;
            alive.lock()?;
            send_command(&mut output, epoch, 1)?;
            // Sleep past parent teardown timeouts so Drop must kill unresponsive children.
            thread::sleep(Duration::from_secs(15));
            return Ok(());
        }
        5 => {
            for id in 1..=512 {
                if !allow_broken_pipe(send_command(&mut output, epoch, id))? {
                    break;
                }
            }
        }
        6 => return Ok(()),
        7 => send_command(&mut output, epoch, 0)?,
        8 => {
            // Ignore BrokenPipe because the parent closes the pipe on oversized frames.
            let payload = vec![b' '; 150 * 1024];
            allow_broken_pipe(output.write_all(&payload).and_then(|()| output.flush()))?;
        }
        9 => {
            if env::var_os("CARGO_MANIFEST_DIR").is_some() || env::var_os("PATH").is_none() {
                return Err(invalid("forbidden env inherited"));
            }
            send_command(&mut output, epoch, 1)?;
        }
        _ => return Err(invalid("unknown epoch")),
    }

    let mut scratch = String::new();
    while input.read_line(&mut scratch)? != 0 {
        scratch.clear();
    }
    Ok(())
}
