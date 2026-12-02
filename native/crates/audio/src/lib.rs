//! Dedicated audio-control worker. The UI never opens an audio device, decodes
//! media or waits for a seek. Only bounded commands and small snapshots cross
//! the thread boundary; Rodio owns the actual device callback.
#![forbid(unsafe_code)]

use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::fs::File;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Playing,
    Paused,
    Ended,
    Failed,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub ack: u64,
    pub phase: Phase,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum Action {
    Load { path: PathBuf, volume: f32 },
    Pause,
    Resume,
    Stop,
    Seek(Duration),
    Volume(f32),
}

#[derive(Debug)]
struct Command {
    seq: u64,
    action: Action,
}

pub struct Audio {
    tx: SyncSender<Command>,
    shared: Arc<Mutex<Snapshot>>,
    worker: JoinHandle<()>,
}

impl Audio {
    pub fn spawn() -> std::io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(32);
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let worker_state = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("native-audio-control".into())
            .spawn(move || run(rx, worker_state))?;
        Ok(Self { tx, shared, worker })
    }

    pub fn send(&self, seq: u64, action: Action) -> Result<(), &'static str> {
        self.tx
            .try_send(Command { seq, action })
            .map_err(|error| match error {
                TrySendError::Full(_) => "Audio is busy; please retry.",
                TrySendError::Disconnected(_) => "Audio worker stopped.",
            })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn is_alive(&self) -> bool {
        !self.worker.is_finished()
    }
}

fn publish(shared: &Mutex<Snapshot>, state: &Snapshot) {
    *shared.lock().unwrap_or_else(|error| error.into_inner()) = state.clone();
}

fn gain(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn run(rx: Receiver<Command>, shared: Arc<Mutex<Snapshot>>) {
    let mut device: Option<MixerDeviceSink> = None;
    let mut player: Option<Player> = None;
    let mut state = Snapshot::default();

    loop {
        let command = if state.phase == Phase::Playing {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(command) => Some(command),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(command) => Some(command),
                Err(_) => break,
            }
        };

        if let Some(command) = command {
            state.ack = command.seq;
            state.error = None;
            match command.action {
                Action::Load { path, volume } => {
                    player.take();
                    state.position = Duration::ZERO;
                    state.duration = None;
                    let result = (|| -> Result<(Player, Option<Duration>), String> {
                        let file = File::open(&path)
                            .map_err(|e| format!("Cannot open file: {e}"))?;
                        let source = Decoder::try_from(file)
                            .map_err(|e| format!("Cannot decode audio: {e}"))?;
                        let duration = source.total_duration();
                        if device.is_none() {
                            device = Some(
                                DeviceSinkBuilder::open_default_sink()
                                    .map_err(|e| format!("Audio device unavailable: {e}"))?,
                            );
                        }
                        let output = device.as_ref().ok_or("Audio device unavailable")?;
                        let new_player = Player::connect_new(output.mixer());
                        new_player.set_volume(gain(volume));
                        new_player.append(source);
                        Ok((new_player, duration))
                    })();

                    match result {
                        Ok((new_player, duration)) => {
                            player = Some(new_player);
                            state.duration = duration;
                            state.phase = Phase::Playing;
                        }
                        Err(error) => {
                            state.phase = Phase::Failed;
                            state.error = Some(error);
                            device.take();
                        }
                    }
                }
                Action::Pause => {
                    if let Some(active) = &player {
                        active.pause();
                        state.position = active.get_pos();
                        state.phase = Phase::Paused;
                    }
                }
                Action::Resume => {
                    if let Some(active) = &player {
                        active.play();
                        state.phase = Phase::Playing;
                    }
                }
                Action::Stop => {
                    player.take();
                    device.take();
                    state = Snapshot { ack: command.seq, ..Snapshot::default() };
                }
                Action::Seek(position) => {
                    if let Some(active) = &player {
                        let position = state.duration.map_or(position, |d| position.min(d));
                        match active.try_seek(position) {
                            Ok(()) => state.position = active.get_pos(),
                            Err(error) => state.error = Some(format!("Seek failed: {error}")),
                        }
                    }
                }
                Action::Volume(volume) => {
                    if let Some(active) = &player {
                        active.set_volume(gain(volume));
                    }
                }
            }
        }

        if state.phase == Phase::Playing {
            if let Some(active) = &player {
                if active.empty() {
                    state.position = state.duration.unwrap_or_else(|| active.get_pos());
                    state.phase = Phase::Ended;
                } else {
                    state.position = active.get_pos();
                }
            }
        }
        if state.phase == Phase::Ended {
            player.take();
            device.take();
        }
        publish(&shared, &state);
    }
    drop(player);
    drop(device);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_is_finite_and_bounded() {
        assert_eq!(gain(-1.0), 0.0);
        assert_eq!(gain(2.0), 1.0);
        assert_eq!(gain(f32::NAN), 0.0);
        assert_eq!(gain(0.5), 0.5);
    }

    #[test]
    fn missing_file_is_reported_without_opening_audio_device() {
        let audio = Audio::spawn().expect("worker");
        let missing = std::env::temp_dir().join(format!(
            "sc-native-missing-{}-{}.mp3",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        audio.send(1, Action::Load { path: missing, volume: 1.0 }).expect("send");
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let state = audio.snapshot();
            if state.ack == 1 {
                assert_eq!(state.phase, Phase::Failed);
                assert!(state.error.is_some());
                break;
            }
            assert!(std::time::Instant::now() < deadline, "worker did not respond");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
