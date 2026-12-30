//! The program as a child, and the song that the tests sing.

// Each file of tests uses a part of it.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[path = "../../examples/try/song.rs"]
pub mod song;

use self::song::MARTINILLO;

/// More than anything takes, even if the computer is busy.
pub const LONG: Duration = Duration::from_secs(60);

pub fn program() -> Command {
    let built = env!("CARGO_BIN_EXE_ymd-karaoke");
    let program = std::env::var_os("YMD_KARAOKE_BIN").map_or_else(|| built.into(), PathBuf::from);
    Command::new(program)
}

/// A folder of a test, gone when it ends.
pub struct Folder(pub PathBuf);

impl Folder {
    /// The name has a space, quotes and letters of others, as those of the people do.
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ymd {} «{n}» ñ 歌", std::process::id());
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn file(&self, name: &str, body: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, body).unwrap();
        path
    }

    pub fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).unwrap();
        let name = |entry: std::io::Result<std::fs::DirEntry>| entry.unwrap().file_name();
        let mut names: Vec<String> = entries.map(|e| name(e).into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

pub fn run(args: &[&str], paths: &[(&str, &Path)]) -> Output {
    let mut command = program();
    command.args(args);
    for (name, path) in paths {
        command.arg(name).arg(path);
    }
    command.stdin(Stdio::null()).output().unwrap()
}

pub fn lines(output: &Output) -> Vec<Value> {
    let said = String::from_utf8(output.stdout.clone()).unwrap();
    said.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

pub fn prepare(folder: &Folder, voice: &[f32], music: &[f32]) -> Output {
    let voice = folder.file("voice.pcm", &song::pcm(voice));
    let music = folder.file("instrumental.pcm", &song::pcm(music));
    let output = run(
        &["prepare", "--protocol", "1"],
        &[
            ("--voice", &voice),
            ("--instrumental", &music),
            ("--out", &folder.0),
        ],
    );
    std::fs::remove_file(voice).unwrap();
    std::fs::remove_file(music).unwrap();
    output
}

/// The song that the tests sing. Those of a process that sing at the same time share it, and it is
/// gone with the last one. Another process has its own.
pub fn song() -> Arc<Folder> {
    static SONG: Mutex<Weak<Folder>> = Mutex::new(Weak::new());
    let mut shared = SONG.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(song) = shared.upgrade() {
        return song;
    }
    let song = Arc::new(Folder::new());
    let output = prepare(&song, &MARTINILLO.voice(0.0), &MARTINILLO.music());
    assert!(output.status.success(), "{:?}", lines(&output));
    *shared = Arc::downgrade(&song);
    song
}

/// The program while it runs.
pub struct Singing {
    pub child: Child,
    pub orders: Option<ChildStdin>,
    pub said: Receiver<(Instant, Value)>,
    /// The song that it has open, if it is that of the tests.
    song: Option<Arc<Folder>>,
}

impl Singing {
    pub fn start(word: &str, args: &[&str], paths: &[(&str, &Path)]) -> Self {
        let mut command = program();
        command.args([word, "--protocol", "1"]).args(args);
        for (name, path) in paths {
            command.arg(name).arg(path);
        }
        let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (sender, said) = mpsc::channel();
        std::thread::spawn(move || {
            for line in out.lines() {
                let line = serde_json::from_str(&line.unwrap()).unwrap();
                if sender.send((Instant::now(), line)).is_err() {
                    break;
                }
            }
        });
        let orders = child.stdin.take();
        Self {
            child,
            orders,
            said,
            song: None,
        }
    }

    /// The same, with the song of the tests.
    pub fn with_song(word: &str, args: &[&str], paths: &[(&str, &Path)]) -> Self {
        let song = song();
        let mut all: Vec<(&str, &Path)> = vec![("--song", &song.0)];
        all.extend(paths);
        let mut singing = Self::start(word, args, &all);
        singing.song = Some(song);
        singing
    }

    /// Sings the song of the tests with a file in the place of the microphone.
    pub fn sing(microphone: Option<&Path>, args: &[&str]) -> Self {
        let microphone = microphone.map(|path| ("--microphone-file", path));
        let mut all = vec!["--output", "silent"];
        all.extend(args);
        let mut singing = Self::with_song("sing", &all, microphone.as_slice());
        let ready = singing.wait("ready");
        assert_eq!(ready["protocol"], 1);
        assert!((18_900..19_100).contains(&ready["ms"].as_i64().unwrap()));
        singing
    }

    pub fn order(&mut self, order: &Value) {
        let orders = self.orders.as_mut().unwrap();
        writeln!(orders, "{order}").unwrap();
    }

    pub fn play(&mut self, microphone: bool) -> Value {
        self.order(&json!({ "do": "play", "microphone": microphone }));
        self.wait_there("playing")
    }

    pub fn next(&mut self) -> (Instant, Value) {
        self.said.recv_timeout(LONG).expect("it says nothing else")
    }

    /// The next line of a type.
    pub fn wait(&mut self, kind: &str) -> Value {
        loop {
            let (_, line) = self.next();
            if line["type"] == kind {
                return line;
            }
            assert!(line["type"] != "error" && line["type"] != "done", "{line}");
        }
    }

    /// The same, while it says that ymd is there: in a busy computer a device can take longer to
    /// open than what the program waits for an order.
    pub fn wait_there(&mut self, kind: &str) -> Value {
        let end = Instant::now() + LONG;
        loop {
            assert!(Instant::now() < end, "it does not say {kind}");
            match self.said.recv_timeout(Duration::from_millis(500)) {
                Ok((_, line)) if line["type"] == kind => return line,
                Ok((_, line)) => {
                    assert!(line["type"] != "error" && line["type"] != "done", "{line}");
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => panic!("it is gone"),
            }
            self.order(&json!({ "do": "alive" }));
        }
    }

    /// All the lines of a type for some time, while it says that ymd is there.
    pub fn listen(&mut self, kind: &str, time: Duration) -> Vec<(Instant, Value)> {
        let end = Instant::now() + time;
        let mut heard = Vec::new();
        while Instant::now() < end {
            self.order(&json!({ "do": "alive" }));
            let tick = Instant::now() + Duration::from_millis(100);
            while let Ok(line) = self
                .said
                .recv_timeout(tick.saturating_duration_since(Instant::now()))
            {
                heard.extend(Some(line).filter(|(_, line)| line["type"] == kind));
            }
        }
        heard
    }

    /// The line that says that it is done, while it says that ymd is there.
    pub fn wait_for_the_end(&mut self) -> Value {
        loop {
            self.order(&json!({ "do": "alive" }));
            let (_, line) = self.next();
            if line["type"] == "done" {
                return line;
            }
            assert_ne!(line["type"], "paused", "{line}");
        }
    }

    /// The last line, once the program is gone, and whether it says that it went well.
    pub fn end(mut self) -> (Value, bool) {
        let mut last = Value::Null;
        while let Ok((_, line)) = self.said.recv_timeout(LONG) {
            last = line;
        }
        (last, self.child.wait().unwrap().success())
    }
}

impl Drop for Singing {
    fn drop(&mut self) {
        // It is already gone when the test went well.
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

pub fn voice(folder: &Folder, sound: &[f32]) -> PathBuf {
    folder.file("mic.pcm", &song::pcm(sound))
}
