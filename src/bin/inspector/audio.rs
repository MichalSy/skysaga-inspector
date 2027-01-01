//! Vorschau für lose, unkomprimierte RIFF/WAVE-Dateien. Keine Container oder Soundbanks.
//! Wie bei der Bildvorschau bilden portable Pfadprüfungen keine Sandbox gegen
//! konkurrierende Änderungen durch einen feindlichen lokalen Prozess.

use super::load_job::LoadJob;
use eframe::egui;
use rodio::{OutputStream, OutputStreamBuilder, Sink, Source};
use skysaga_inspector::local;
use std::{
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

const MAX_PEAKS: usize = 512;
const INVALID_WAV: &str = "Ungültige oder unvollständige RIFF/WAVE-Datei.";
const UNSUPPORTED_WAV: &str = "Unterstützt werden unkomprimierte WAV-Dateien: Mono oder Stereo, 8 bis 192 kHz, PCM (8/16/24/32 Bit) oder IEEE Float (32 Bit).";
const INVALID_PATH: &str =
    "Keine reguläre WAV-Datei ohne Verlinkung innerhalb der gewählten Quelle.";
const TOO_LARGE: &str = "Die WAV-Datei überschreitet das Vorschau-Limit von 16 MiB.";

/// Prüft nur die Dateiendung.
pub fn is_wav_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
}

#[derive(Clone, Copy)]
enum Encoding {
    Pcm8,
    Pcm16,
    Pcm24,
    Pcm32,
    Float32,
}

impl Encoding {
    fn width(self) -> usize {
        match self {
            Self::Pcm8 => 1,
            Self::Pcm16 => 2,
            Self::Pcm24 => 3,
            Self::Pcm32 | Self::Float32 => 4,
        }
    }

    fn sample(self, bytes: &[u8]) -> f32 {
        match self {
            Self::Pcm8 => (f32::from(bytes[0]) - 128.0) / 128.0,
            Self::Pcm16 => f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32768.0,
            Self::Pcm24 => {
                i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) as f32 / 2147483648.0
            }
            Self::Pcm32 => i32::from_le_bytes(bytes.try_into().unwrap()) as f32 / 2147483648.0,
            Self::Float32 => {
                let sample = f32::from_le_bytes(bytes.try_into().unwrap());
                if sample.is_finite() {
                    sample.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Format {
    encoding: Encoding,
    channels: u16,
    rate: u32,
}

impl Format {
    fn frame_bytes(self) -> usize {
        self.encoding.width() * usize::from(self.channels)
    }

    fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        let base = bytes.get(..16).ok_or(INVALID_WAV)?;
        if bytes.len() != 16 && bytes.get(16..) != Some(&[0, 0]) {
            return Err(UNSUPPORTED_WAV);
        }
        let u16_at = |at| u16::from_le_bytes(base[at..at + 2].try_into().unwrap());
        let u32_at = |at| u32::from_le_bytes(base[at..at + 4].try_into().unwrap());
        let encoding = match (u16_at(0), u16_at(14)) {
            (1, 8) => Encoding::Pcm8,
            (1, 16) => Encoding::Pcm16,
            (1, 24) => Encoding::Pcm24,
            (1, 32) => Encoding::Pcm32,
            (3, 32) => Encoding::Float32,
            _ => return Err(UNSUPPORTED_WAV),
        };
        let format = Self {
            encoding,
            channels: u16_at(2),
            rate: u32_at(4),
        };
        if !(1..=2).contains(&format.channels) || !(8000..=192000).contains(&format.rate) {
            return Err(UNSUPPORTED_WAV);
        }
        let frame_bytes = format.frame_bytes() as u32;
        if u32::from(u16_at(12)) != frame_bytes || u32_at(8) != format.rate * frame_bytes {
            return Err(INVALID_WAV);
        }
        Ok(format)
    }
}

fn wav_header(bytes: &[u8]) -> bool {
    bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WAVE")
}

struct Wave {
    bytes: Vec<u8>,
    data: Range<usize>,
    format: Format,
}

impl Wave {
    fn load(root: &Path, relative: &Path) -> Result<Self, String> {
        if !is_wav_path(relative) {
            return Err("Nur lose WAV-Dateien werden unterstützt.".into());
        }
        let bytes =
            local::read_media(root, relative, wav_header).map_err(|error| match error.kind() {
                io::ErrorKind::InvalidInput => INVALID_PATH.into(),
                io::ErrorKind::InvalidData => TOO_LARGE.into(),
                io::ErrorKind::Unsupported => INVALID_WAV.into(),
                _ => format!("WAV-Datei konnte nicht gelesen werden: {error}"),
            })?;
        Self::parse(bytes).map_err(str::to_owned)
    }

    fn parse(bytes: Vec<u8>) -> Result<Self, &'static str> {
        if !wav_header(&bytes)
            || u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as u64 + 8 != bytes.len() as u64
        {
            return Err(INVALID_WAV);
        }
        let mut at = 12;
        let mut format = None;
        let mut data = None;
        while at < bytes.len() {
            let header = bytes.get(at..at + 8).ok_or(INVALID_WAV)?;
            let size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
            let start = at + 8;
            let end = start.checked_add(size).ok_or(INVALID_WAV)?;
            let chunk = bytes.get(start..end).ok_or(INVALID_WAV)?;
            match &header[..4] {
                b"fmt " if format.is_none() => format = Some(Format::parse(chunk)?),
                b"data" if format.is_some() && data.is_none() => data = Some(start..end),
                b"fmt " | b"data" => return Err(INVALID_WAV),
                _ => {}
            }
            at = end + size % 2;
            if at > bytes.len() {
                return Err(INVALID_WAV);
            }
        }
        let format = format.ok_or(INVALID_WAV)?;
        let data = data.ok_or(INVALID_WAV)?;
        if data.is_empty() || data.len() % format.frame_bytes() != 0 {
            return Err(INVALID_WAV);
        }
        Ok(Self {
            bytes,
            data,
            format,
        })
    }

    fn info(&self) -> WaveInfo {
        let frames = self.data.len() / self.format.frame_bytes();
        let count = frames.min(MAX_PEAKS);
        let peaks = (0..count)
            .map(|index| {
                let offset = |part| {
                    let frame = (part as u64 * frames as u64 / count as u64) as usize;
                    self.data.start + frame * self.format.frame_bytes()
                };
                let (start, end) = (offset(index), offset(index + 1));
                self.bytes[start..end]
                    .chunks_exact(self.format.encoding.width())
                    .map(|bytes| self.format.encoding.sample(bytes))
                    .fold((1.0_f32, -1.0_f32), |(lo, hi), value| {
                        (lo.min(value), hi.max(value))
                    })
            })
            .collect();
        WaveInfo {
            format: self.format,
            peaks,
            duration: self.duration(),
        }
    }

    fn duration(&self) -> Duration {
        Duration::from_secs_f64(
            self.data.len() as f64 / self.format.frame_bytes() as f64 / f64::from(self.format.rate),
        )
    }
}

struct WaveSource {
    wave: Arc<Wave>,
    cursor: usize,
}

impl Iterator for WaveSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cursor >= self.wave.data.end {
            return None;
        }
        let end = self.cursor + self.wave.format.encoding.width();
        let sample = self
            .wave
            .format
            .encoding
            .sample(&self.wave.bytes[self.cursor..end]);
        self.cursor = end;
        Some(sample)
    }
}

impl Source for WaveSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.wave.format.channels
    }
    fn sample_rate(&self) -> u32 {
        self.wave.format.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        Some(self.wave.duration())
    }
}

struct WaveInfo {
    format: Format,
    peaks: Vec<(f32, f32)>,
    duration: Duration,
}

enum Command {
    Play,
    Stop,
}

enum Event {
    Playing,
    Finished,
    Stopped,
    PlaybackError(String),
}

#[derive(PartialEq, Eq)]
enum PlaybackState {
    Idle,
    Starting,
    Playing,
    Stopping,
}

pub struct AudioViewer {
    relative: PathBuf,
    request: Option<LoadJob<(Arc<Wave>, WaveInfo)>>,
    loaded: Option<(Arc<Wave>, WaveInfo)>,
    commands: Option<Sender<Command>>,
    events: Option<Receiver<Event>>,
    wants_playback: Arc<AtomicBool>,
    state: PlaybackState,
    error: Option<String>,
}

impl AudioViewer {
    /// Lädt Datei und Wellenform nebenläufig. Das Audiogerät bleibt bis zum Klick auf Play geschlossen.
    pub fn new(ctx: &egui::Context, root: &Path, relative: &Path) -> Self {
        let path = relative.to_owned();
        let root = root.to_owned();
        let job = LoadJob::start(ctx, move |cancel| {
            let wave = Arc::new(Wave::load(&root, &path)?);
            cancel.check().map_err(|e| e.to_string())?;
            let info = wave.info();
            Ok((wave, info))
        });
        Self {
            relative: relative.to_owned(),
            request: Some(job),
            loaded: None,
            commands: None,
            events: None,
            wants_playback: Arc::new(AtomicBool::new(false)),
            state: PlaybackState::Idle,
            error: None,
        }
    }

    fn start_player(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let Some((wave, _)) = &self.loaded else {
            return Err("WAV noch nicht geladen.".into());
        };
        let wave = wave.clone();
        let (commands, command_rx) = mpsc::channel();
        let (event_tx, events) = mpsc::channel();
        let flag = self.wants_playback.clone();
        let ctx = ctx.clone();
        thread::Builder::new()
            .name("wav-player".into())
            .spawn(move || {
                playback_loop(wave, &command_rx, &flag, |event| {
                    let sent = event_tx.send(event).is_ok();
                    if sent {
                        ctx.request_repaint();
                    }
                    sent
                });
            })
            .map_err(|err| format!("Audiovorschau konnte nicht gestartet werden: {err}"))?;
        self.commands = Some(commands);
        self.events = Some(events);
        Ok(())
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        if let Some(result) = self.request.as_ref().and_then(LoadJob::poll) {
            self.request = None;
            match result {
                Ok(data) => self.loaded = Some(data),
                Err(err) => self.error = Some(err),
            }
        }
        for event in self.events.iter().flat_map(Receiver::try_iter) {
            match event {
                Event::Stopped => self.state = PlaybackState::Idle,
                _ if self.state == PlaybackState::Stopping => {}
                Event::Playing => self.state = PlaybackState::Playing,
                Event::Finished => self.state = PlaybackState::Idle,
                Event::PlaybackError(err) => {
                    self.error = Some(err);
                    self.state = PlaybackState::Idle;
                }
            }
        }
        ui.label(self.relative.display().to_string());
        if let Some(err) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
        let Some((_, info)) = &self.loaded else {
            if self.error.is_none() {
                ui.spinner();
                ui.label("WAV wird geladen ...");
            }
            return;
        };
        ui.label(format!(
            "{:.2} s | {} Hz | {} Kanal/Kanäle",
            info.duration.as_secs_f64(),
            info.format.rate,
            info.format.channels
        ));
        paint_waveform(ui, &info.peaks);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.state == PlaybackState::Idle, egui::Button::new("Play"))
                .clicked()
            {
                self.error = None;
                if self.commands.is_none()
                    && let Err(error) = self.start_player(ui.ctx())
                {
                    self.error = Some(error);
                    return;
                }
                self.set_playback(true);
            }
            if ui
                .add_enabled(
                    matches!(self.state, PlaybackState::Starting | PlaybackState::Playing),
                    egui::Button::new("Stop"),
                )
                .clicked()
            {
                self.set_playback(false);
            }
            match self.state {
                PlaybackState::Starting => {
                    ui.label("Öffne Audiogerät ...");
                }
                PlaybackState::Playing => {
                    ui.label("Wiedergabe läuft");
                }
                PlaybackState::Stopping => {
                    ui.label("Stoppe ...");
                }
                PlaybackState::Idle => {}
            }
        });
    }

    fn set_playback(&mut self, play: bool) {
        self.wants_playback.store(play, Ordering::Relaxed);
        let (command, state) = if play {
            (Command::Play, PlaybackState::Starting)
        } else {
            (Command::Stop, PlaybackState::Stopping)
        };
        if self
            .commands
            .as_ref()
            .is_some_and(|c| c.send(command).is_ok())
        {
            self.state = state;
        } else {
            self.error = Some("Audiovorschau ist nicht mehr verfügbar.".into());
            self.state = PlaybackState::Idle;
        }
    }
}

impl Drop for AudioViewer {
    fn drop(&mut self) {
        self.wants_playback.store(false, Ordering::Relaxed);
        // Die geschlossene Command-Verbindung beendet den Worker ohne blockierendes Join.
    }
}

fn paint_waveform(ui: &mut egui::Ui, peaks: &[(f32, f32)]) {
    let (rect, painter) = ui.allocate_painter(
        egui::vec2(ui.available_width(), 100.0),
        egui::Sense::hover(),
    );
    let rect = rect.rect;
    let center = rect.center().y;
    let height = rect.height() * 0.48;
    let style = ui.visuals();
    painter.rect_filled(rect, 4.0, style.faint_bg_color);
    painter.hline(
        rect.x_range(),
        center,
        style.widgets.noninteractive.bg_stroke,
    );
    let stroke = egui::Stroke::new(1.0_f32, style.text_color());
    let point = |x, sample: f32| egui::pos2(x, center - sample * height);
    let mut previous = None;
    for (index, &(lo, hi)) in peaks.iter().enumerate() {
        let x = rect.left() + (index as f32 + 0.5) / peaks.len() as f32 * rect.width();
        let mid = point(x, (lo + hi) * 0.5);
        if let Some(last) = previous {
            painter.line_segment([last, mid], stroke);
        }
        painter.line_segment([point(x, lo), point(x, hi)], stroke);
        previous = Some(mid);
    }
}

struct Playback {
    sink: Sink,
    _stream: OutputStream,
    errors: Receiver<rodio::cpal::StreamError>,
}

impl Playback {
    fn open() -> Result<Self, rodio::StreamError> {
        let (tx, errors) = mpsc::sync_channel(1);
        let mut stream = OutputStreamBuilder::from_default_device()?
            .with_error_callback(move |error| {
                let _ = tx.try_send(error);
            })
            .open_stream()?;
        stream.log_on_drop(false);
        let sink = Sink::connect_new(stream.mixer());
        Ok(Self {
            sink,
            _stream: stream,
            errors,
        })
    }
}

fn playback_loop(
    wave: Arc<Wave>,
    commands: &Receiver<Command>,
    wants_playback: &AtomicBool,
    publish: impl Fn(Event) -> bool,
) {
    let mut playback: Option<Playback> = None;
    let mut running = false;
    loop {
        let command = if running {
            commands.recv_timeout(Duration::from_millis(50))
        } else {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let event = match command {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                let Some(current) = &playback else {
                    return;
                };
                if let Ok(err) = current.errors.try_recv() {
                    playback = None;
                    running = false;
                    Event::PlaybackError(format!("Fehler am Audiogerät: {err}"))
                } else if current.sink.empty() {
                    // Stream behalten, damit das Gerät seine letzten gepufferten Samples ausgibt.
                    running = false;
                    Event::Finished
                } else {
                    continue;
                }
            }
            Ok(Command::Stop) => {
                playback = None;
                running = false;
                Event::Stopped
            }
            Ok(Command::Play) => {
                if !wants_playback.load(Ordering::Relaxed) {
                    continue;
                }
                drop(playback.take());
                running = false;
                let opened = Playback::open();
                if !wants_playback.load(Ordering::Relaxed) {
                    continue;
                }
                match opened {
                    Ok(current) => {
                        current.sink.append(WaveSource {
                            wave: Arc::clone(&wave),
                            cursor: wave.data.start,
                        });
                        playback = Some(current);
                        running = true;
                        Event::Playing
                    }
                    Err(err) => Event::PlaybackError(format!(
                        "Standard-Audiogerät konnte nicht geöffnet werden: {err}"
                    )),
                }
            }
        };
        if !publish(event) {
            return;
        }
    }
}
