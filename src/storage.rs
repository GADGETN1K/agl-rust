use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};

pub enum MoveEvent {
    Copied(Sender<bool>),
    Finished(Result<(), String>),
}

pub fn relocate(
    source: PathBuf,
    target: PathBuf,
    prefix: bool,
    extra_games: Vec<PathBuf>,
) -> Receiver<MoveEvent> {
    let (events, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let result = (|| {
            let mut child = Command::new("python3")
                .args(["-I", "-c", include_str!("../vendor/game-move.py")])
                .arg(source)
                .arg(target)
                .arg(if prefix { "prefix" } else { "game" })
                .args(extra_games)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| error.to_string())?;
            if let Some(output) = child.stdout.take() {
                let mut line = String::new();
                if BufReader::new(output).read_line(&mut line).is_ok() && line.trim() == "copied" {
                    let (decision, reply) = mpsc::channel();
                    if events.send(MoveEvent::Copied(decision)).is_ok()
                        && reply.recv().unwrap_or(false)
                    {
                        if let Some(input) = child.stdin.as_mut() {
                            let _ = input.write_all(b"commit\n");
                        }
                    }
                }
            }
            drop(child.stdin.take());
            let output = child
                .wait_with_output()
                .map_err(|error| error.to_string())?;
            if output.status.success() {
                Ok(())
            } else {
                let error = String::from_utf8_lossy(&output.stderr);
                Err(error.trim().to_owned())
            }
        })();
        let _ = events.send(MoveEvent::Finished(result));
    });
    receiver
}
