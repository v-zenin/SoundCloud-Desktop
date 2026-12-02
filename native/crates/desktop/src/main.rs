#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use iced::widget::{button, column, container, row, scrollable, slider, text};
use iced::{Element, Length, Subscription, Task, Theme};
use native_audio::{Action, Audio, Phase, Snapshot};
use player_core::{Queue, SUPPORTED_EXTENSIONS};
use std::path::PathBuf;
use std::time::Duration;

const PAGE_SIZE: usize = 50;

fn main() -> iced::Result {
    iced::application("SoundCloud Native | Local player", App::update, App::view)
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size((1100.0, 720.0))
        .run_with(|| (App::new(), Task::none()))
}

#[derive(Debug, Clone)]
enum Message {
    ChooseFiles,
    Files(Vec<PathBuf>),
    Play(usize),
    Toggle,
    Stop,
    Previous,
    Next,
    SeekPreview(u16),
    SeekCommit,
    Volume(u8),
    PageBack,
    PageForward,
    Tick,
}

struct App {
    audio: Option<Audio>,
    queue: Queue,
    snapshot: Snapshot,
    seq: u64,
    waiting: bool,
    choosing: bool,
    page: usize,
    volume: u8,
    seek: Option<u16>,
    notice: String,
}

impl App {
    fn new() -> Self {
        let (audio, notice) = match Audio::spawn() {
            Ok(audio) => (Some(audio), "Choose local music to begin.".into()),
            Err(error) => (None, format!("Cannot start audio worker: {error}")),
        };
        Self {
            audio,
            queue: Queue::default(),
            snapshot: Snapshot::default(),
            seq: 0,
            waiting: false,
            choosing: false,
            page: 0,
            volume: 80,
            seek: None,
            notice,
        }
    }

    fn theme(&self) -> Theme {
        Theme::Dark
    }

    fn subscription(&self) -> Subscription<Message> {
        // No periodic GUI wakeups while idle or paused.
        if self.waiting || self.snapshot.phase == Phase::Playing {
            iced::time::every(Duration::from_millis(150)).map(|_| Message::Tick)
        } else {
            Subscription::none()
        }
    }

    fn send(&mut self, action: Action) -> bool {
        let Some(audio) = &self.audio else {
            self.notice = "Audio worker is unavailable.".into();
            return false;
        };
        let seq = self.seq.saturating_add(1);
        match audio.send(seq, action) {
            Ok(()) => {
                self.seq = seq;
                self.waiting = true;
                true
            }
            Err(error) => {
                self.notice = error.into();
                false
            }
        }
    }

    fn play(&mut self, index: usize) {
        let Some(track) = self.queue.tracks().get(index) else {
            return;
        };
        let path = track.path.clone();
        if self.send(Action::Load { path, volume: f32::from(self.volume) / 100.0 }) {
            self.queue.select(index);
            self.seek = None;
            self.snapshot = Snapshot::default();
            self.notice = "Loading track...".into();
        }
    }

    fn tick(&mut self) {
        let Some(audio) = &self.audio else {
            self.waiting = false;
            return;
        };
        if !audio.is_alive() {
            self.waiting = false;
            self.snapshot.phase = Phase::Failed;
            self.notice = "Audio worker stopped; restart the application.".into();
            return;
        }
        let next = audio.snapshot();
        if next.ack < self.seq {
            return;
        }
        let ended = next.phase == Phase::Ended && self.snapshot.phase != Phase::Ended;
        self.waiting = false;
        self.snapshot = next;
        if let Some(error) = &self.snapshot.error {
            self.notice.clone_from(error);
        } else {
            self.notice = match self.snapshot.phase {
                Phase::Idle => "Stopped.",
                Phase::Playing => "Playing local file.",
                Phase::Paused => "Paused.",
                Phase::Ended => "End of queue.",
                Phase::Failed => "Playback failed.",
            }.into();
        }
        if ended {
            if let Some(index) = self.queue.next_index() {
                self.play(index);
            }
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ChooseFiles => {
                if self.choosing {
                    return Task::none();
                }
                self.choosing = true;
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .add_filter("Audio", SUPPORTED_EXTENSIONS)
                            .pick_files()
                            .await
                            .unwrap_or_default()
                            .into_iter()
                            .map(|file| file.path().to_owned())
                            .collect()
                    },
                    Message::Files,
                );
            }
            Message::Files(paths) => {
                self.choosing = false;
                if !paths.is_empty() {
                    let added = self.queue.add(paths);
                    self.notice = format!("Added {added} file(s).");
                }
            }
            Message::Play(index) => self.play(index),
            Message::Toggle => {
                if !self.waiting {
                    match self.snapshot.phase {
                        Phase::Playing => { self.send(Action::Pause); }
                        Phase::Paused => { self.send(Action::Resume); }
                        _ => {
                            if let Some(index) = self.queue.current().or(self.queue.next_index()) {
                                self.play(index);
                            }
                        }
                    }
                }
            }
            Message::Stop => {
                if self.send(Action::Stop) {
                    self.seek = None;
                }
            }
            Message::Previous => {
                if let Some(index) = self.queue.previous_index() {
                    self.play(index);
                }
            }
            Message::Next => {
                if let Some(index) = self.queue.next_index() {
                    self.play(index);
                }
            }
            Message::SeekPreview(value) => self.seek = Some(value),
            Message::SeekCommit => {
                if let (Some(value), Some(duration)) = (self.seek.take(), self.snapshot.duration) {
                    self.send(Action::Seek(duration.mul_f64(f64::from(value) / 1000.0)));
                }
            }
            Message::Volume(value) => {
                self.volume = value;
                if self.snapshot.phase == Phase::Playing || self.snapshot.phase == Phase::Paused || self.waiting {
                    self.send(Action::Volume(f32::from(value) / 100.0));
                }
            }
            Message::PageBack => self.page = self.page.saturating_sub(1),
            Message::PageForward => {
                if (self.page + 1) * PAGE_SIZE < self.queue.tracks().len() {
                    self.page += 1;
                }
            }
            Message::Tick => self.tick(),
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let count = self.queue.tracks().len();
        let pages = count.div_ceil(PAGE_SIZE).max(1);
        let start = self.page * PAGE_SIZE;
        let choose = button(text("Add music files"))
            .on_press_maybe((!self.choosing).then_some(Message::ChooseFiles));
        let mut tracks = column![].spacing(6);
        for (index, track) in self.queue.tracks().iter().enumerate().skip(start).take(PAGE_SIZE) {
            let marker = if self.queue.current() == Some(index) { ">" } else { " " };
            tracks = tracks.push(
                button(text(format!("{marker}  {:>3}.  {}", index + 1, track.title())))
                    .width(Length::Fill)
                    .on_press(Message::Play(index)),
            );
        }
        if count == 0 {
            tracks = tracks.push(text("No tracks yet. Add MP3, AAC/M4A, FLAC, OGG Vorbis or WAV files."));
        }
        let active_title = self.queue.current()
            .and_then(|index| self.queue.tracks().get(index))
            .map_or_else(|| "Nothing selected".into(), |track| track.title());

        let transport = row![
            button("Previous").on_press_maybe(self.queue.previous_index().map(|_| Message::Previous)),
            button(if self.snapshot.phase == Phase::Playing { "Pause" } else { "Play" })
                .on_press_maybe((!self.waiting && count > 0).then_some(Message::Toggle)),
            button("Stop").on_press(Message::Stop),
            button("Next").on_press_maybe(self.queue.next_index().map(|_| Message::Next)),
            text(format!("Volume {}%", self.volume)),
            slider(0..=100, self.volume, Message::Volume).width(Length::Fixed(140.0)),
        ].spacing(10);

        let progress: Element<'_, Message> = if let Some(duration) = self.snapshot.duration.filter(|d| !d.is_zero()) {
            let ratio = (self.snapshot.position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0);
            let position = self.seek.unwrap_or((ratio * 1000.0) as u16);
            row![
                text(format_time(duration.mul_f64(f64::from(position) / 1000.0))),
                slider(0..=1000, position, Message::SeekPreview).on_release(Message::SeekCommit),
                text(format_time(duration)),
            ].spacing(10).into()
        } else {
            text(format_time(self.snapshot.position)).into()
        };

        container(column![
            text("SOUNDCLOUD NATIVE").size(28),
            text("Local player prototype • no accounts, no remote services").size(14),
            row![choose, text(format!("{count} tracks"))].spacing(12),
            row![
                button("Previous page").on_press_maybe((self.page > 0).then_some(Message::PageBack)),
                text(format!("Page {} / {pages}", self.page + 1)),
                button("Next page").on_press_maybe((self.page + 1 < pages).then_some(Message::PageForward)),
            ].spacing(10),
            scrollable(tracks).height(Length::Fill),
            text(active_title).size(20),
            progress,
            transport,
            text(&self.notice).size(14),
        ].spacing(15))
            .padding(24)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

fn format_time(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
