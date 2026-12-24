//! Dictation is opt-in. Only the model download ever uses the network.
//! The helper owns the audio and exits on stdin EOF, including a terminal close.
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
    time::{Duration, Instant},
};

const MODEL: &str = "ggml-small.bin";
const SIZE: u64 = 487_601_967;
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.bin";
const HASH: &str = "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b";

pub(crate) enum Output {
    Text(String),
    Ready,
}
enum Event {
    Download(u64),
    Installed,
    Started(Worker),
    Line(String),
}
type Events = Sender<Result<Event>>;
struct Worker(Child);
impl Worker {
    fn start(exe: PathBuf, dir: PathBuf, tx: &Events) -> Result<()> {
        let mut cmd = Command::new(exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut worker = Worker(
            cmd.current_dir(dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .context("Cannot start cdesk-voice")?,
        );
        let stdout = worker.0.stdout.take().context("Missing speech output")?;
        // The UI starts recording only after receiving the handle. Cancelling
        // during startup drops the handle without ever opening the microphone.
        if tx.send(Ok(Event::Started(worker))).is_ok() {
            for line in BufReader::new(stdout).lines() {
                if tx.send(Ok(Event::Line(line?))).is_err() {
                    break;
                }
            }
        }
        Ok(())
    }
    fn send(&mut self, command: &[u8]) -> Result<()> {
        self.0
            .stdin
            .as_mut()
            .context("Voice input closed")?
            .write_all(command)
            .context("Voice helper stopped")
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn install(dir: PathBuf, tx: &Events) -> Result<()> {
    crate::data::private(&dir)?;
    let response = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(25))
        .build()
        .get(URL)
        .call()
        .map_err(|_| anyhow::anyhow!("Cannot download Whisper Small. Check your connection."))?;
    let mut src = response.into_reader();
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    let mut total = 0;
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(total <= SIZE, "Unexpected model size");
        hash.update(&buf[..n]);
        tmp.write_all(&buf[..n])?;
        if tx.send(Ok(Event::Download(total))).is_err() {
            return Ok(());
        }
    }
    ensure!(
        total == SIZE && format!("{:x}", hash.finalize()) == HASH,
        "Whisper Small download failed verification. Retry."
    );
    tmp.persist(dir.join(MODEL))?;
    let _ = tx.send(Ok(Event::Installed));
    Ok(())
}

#[derive(Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    Downloading(u64),
    Starting,
    Recording,
    Decoding,
}
pub struct Voice {
    dir: PathBuf,
    exe: PathBuf,
    stage: State,
    since: Instant,
    levels: [u8; 10],
    rx: Option<Receiver<Result<Event>>>,
    worker: Option<Worker>,
}
impl Voice {
    pub(crate) fn new(home: &Path) -> Self {
        Self {
            dir: home.join("voice"),
            exe: std::env::current_exe()
                .map(|p| {
                    p.with_file_name(if cfg!(windows) {
                        "cdesk-voice.exe"
                    } else {
                        "cdesk-voice"
                    })
                })
                .unwrap_or_default(),
            stage: State::Idle,
            since: Instant::now(),
            levels: [0; 10],
            rx: None,
            worker: None,
        }
    }
    pub fn active(&self) -> bool {
        self.stage != State::Idle
    }
    pub(crate) fn dictating(&self) -> bool {
        self.active() && !matches!(self.stage, State::Downloading(_))
    }
    pub(crate) fn installed(&self) -> bool {
        self.dir
            .join(MODEL)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == SIZE)
    }
    fn enter(&mut self, stage: State) {
        self.stage = stage;
        self.since = Instant::now();
    }
    pub(crate) fn cancel(&mut self) {
        self.rx = None;
        self.worker = None;
        self.enter(State::Idle);
    }
    pub(crate) fn start(&mut self, _fixture: bool) -> Result<()> {
        ensure!(!self.active(), "Voice is busy");
        ensure!(self.exe.is_file(), "Missing cdesk-voice. Reinstall cdesk.");
        let installed = self.installed();
        #[cfg(any(test, feature = "fixtures"))]
        ensure!(
            installed || !_fixture,
            "Network disabled for test workspaces."
        );
        self.levels.fill(0);
        if installed && let Some(worker) = &mut self.worker {
            if worker.send(b"record\n").is_ok() {
                self.enter(State::Starting);
                return Ok(());
            }
            self.cancel();
        }
        self.worker = None;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.enter(if installed {
            State::Starting
        } else {
            State::Downloading(0)
        });
        let (dir, exe) = (self.dir.clone(), self.exe.clone());
        thread::spawn(move || {
            let result = if installed {
                Worker::start(exe, dir, &tx)
            } else {
                install(dir, &tx)
            };
            if let Err(e) = result {
                let _ = tx.send(Err(e));
            }
        });
        Ok(())
    }
    pub(crate) fn stop(&mut self) -> Result<()> {
        if self.stage == State::Starting {
            self.cancel();
        } else if self.stage == State::Recording {
            let result = self
                .worker
                .as_mut()
                .context("Voice helper stopped")?
                .send(b"stop\n");
            if result.is_err() {
                self.cancel();
            } else {
                self.enter(State::Decoding);
            }
            result?;
        }
        Ok(())
    }
    fn event(&mut self, event: Event) -> Result<Option<Output>> {
        match event {
            Event::Download(n) => self.stage = State::Downloading(n),
            Event::Installed => {
                self.cancel();
                return Ok(Some(Output::Ready));
            }
            Event::Started(mut worker) => {
                worker.send(b"record\n")?;
                self.worker = Some(worker);
            }
            Event::Line(line) => {
                if let Some(message) = line.strip_prefix("error ") {
                    bail!("{message}");
                }
                if line == "recording" && self.stage == State::Starting {
                    self.enter(State::Recording);
                } else if line == "limit" {
                    self.stop()?;
                } else if let Some(level) = line.strip_prefix("level ") {
                    self.levels.rotate_left(1);
                    self.levels[9] = level.parse::<u8>()?.min(8);
                } else if let Some(text) = line
                    .strip_prefix("text en ")
                    .or_else(|| line.strip_prefix("text fr "))
                {
                    ensure!(self.stage == State::Decoding, "Unexpected transcript");
                    self.enter(State::Idle);
                    return Ok(Some(Output::Text(text.trim().into())));
                }
            }
        }
        Ok(None)
    }
    pub(crate) fn poll(&mut self) -> Result<Option<Output>> {
        let result = self.receive();
        if result.is_err() {
            self.cancel();
        }
        result
    }
    fn receive(&mut self) -> Result<Option<Output>> {
        let elapsed = self.since.elapsed().as_secs();
        match self.stage {
            State::Idle => {
                if self.worker.is_some() && elapsed >= 180 {
                    self.cancel();
                }
                return Ok(None);
            }
            State::Starting if elapsed > 12 => bail!("Cannot start the default microphone."),
            State::Recording if elapsed >= 120 => self.stop()?,
            State::Decoding if elapsed > 180 => bail!("Voice transcription timed out."),
            _ => {}
        }
        while let Some(rx) = &self.rx {
            let event = match rx.try_recv() {
                Ok(event) => event?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    bail!("Voice helper stopped. Check microphone access and AVX2 support.")
                }
            };
            if let Some(output) = self.event(event)? {
                return Ok(Some(output));
            }
        }
        Ok(None)
    }
    pub(crate) fn status(&self, key: &str, spinner: char) -> Option<String> {
        let seconds = self.since.elapsed().as_secs();
        Some(match self.stage {
            State::Idle => return None,
            State::Downloading(bytes) => format!(
                "{spinner} Whisper Small  {} / 465 MiB    Esc Cancel",
                bytes >> 20
            ),
            State::Starting => format!("{spinner} Opening microphone    Esc Cancel"),
            State::Recording => {
                let meter: String = self
                    .levels
                    .iter()
                    .map(|n| ['·', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][*n as usize])
                    .collect();
                format!(
                    "Rec {meter} {:02}:{:02}    {key} Stop    Esc Cancel",
                    seconds / 60,
                    seconds % 60
                )
            }
            State::Decoding => format!("{spinner} Transcribing locally    Esc Cancel"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{App, FormKind, Screen},
        data::{Settings, Workspace},
        input::{InputMode, TextInput},
    };
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(app: &mut App, code: KeyCode) -> Result<()> {
        app.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn dictate_at_selection_preserving_later_edits() {
        let mut input = TextInput::new(InputMode::Area, "Ajoute une note.");
        input.select(7, 15);
        input.start_dictation();
        input.finish_dictation(" un résumé ");
        assert_eq!(input.text, "Ajoute un résumé.");
        input.select(input.text.len(), input.text.len());
        input.start_dictation();
        input.insert(" Then test.");
        input.finish_dictation("Vérifie ça.");
        assert_eq!(input.text, "Ajoute un résumé. Vérifie ça. Then test.");
        assert_eq!(input.cursor, input.text.len());
        let mut line = TextInput::new(InputMode::Line, "");
        line.start_dictation();
        line.finish_dictation("Code\nreview");
        assert_eq!(line.text, "Code review");
    }
    #[test]
    fn protect_secrets_and_keep_fixture_offline() -> Result<()> {
        let mut app = App::new(Workspace::fixture()?)?;
        app.voice.dir = app.ws.home.join("no-model");
        app.voice.exe = std::env::current_exe()?;
        key(&mut app, KeyCode::Char('n'))?;
        app.focused_input().unwrap().masked = true;
        assert!(
            key(&mut app, KeyCode::F(8))
                .unwrap_err()
                .to_string()
                .contains("API keys")
        );
        app.focused_input().unwrap().masked = false;
        assert!(
            key(&mut app, KeyCode::F(8))
                .unwrap_err()
                .to_string()
                .contains("test workspaces")
        );
        assert!(!app.voice.active() && app.voice.rx.is_none());
        Ok(())
    }
    #[test]
    fn cancel_or_finish_never_sends() -> Result<()> {
        let mut app = App::new(Workspace::fixture()?)?;
        key(&mut app, KeyCode::Enter)?;
        app.insert("Existing");
        let (tx, rx) = mpsc::channel();
        app.voice.rx = Some(rx);
        app.voice.enter(State::Starting);
        app.focused_input().unwrap().start_dictation();
        tx.send(Ok(Event::Line("recording".into())))?;
        tx.send(Ok(Event::Line("level 8".into())))?;
        app.drain();
        assert!(app.voice.status("F8", ' ').unwrap().contains("█"));
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT))?;
        assert!(app.live.is_empty());
        key(&mut app, KeyCode::Esc)?;
        assert!(!app.voice.active() && !app.exit);
        assert!(tx.send(Ok(Event::Line("text en stale".into()))).is_err());
        assert_eq!(app.focused_input().unwrap().text, "Existing");
        let (tx, rx) = mpsc::channel();
        app.voice.rx = Some(rx);
        app.voice.enter(State::Decoding);
        app.focused_input().unwrap().start_dictation();
        tx.send(Ok(Event::Line("text fr Bonjour à tous.".into())))?;
        app.drain();
        assert_eq!(
            app.focused_input().unwrap().text,
            "Existing Bonjour à tous."
        );
        assert!(!app.voice.active() && app.live.is_empty());
        Ok(())
    }
    #[test]
    fn voice_test_field_and_key_conflicts() -> Result<()> {
        let mut app = App::new(Workspace::fixture()?)?;
        app.screen = Screen::Settings;
        app.menu = app
            .settings_items()
            .iter()
            .position(|s| *s == "Voice input")
            .unwrap();
        key(&mut app, KeyCode::Enter)?;
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::VoiceTest);
        app.insert("Discard");
        key(&mut app, KeyCode::Esc)?;
        assert!(app.form.is_none() && app.live.is_empty());
        let mut cfg = Settings::default();
        cfg.review_keys.insert("Viewed".into(), "F8".into());
        cfg.normalize_dictation_key();
        assert_ne!(cfg.keys["Dictate"], "F8");
        assert_eq!(cfg.review_keys["Viewed"], "F8");
        Ok(())
    }
}
