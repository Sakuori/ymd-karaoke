//! The program as ymd runs it, with a song made of arithmetic, an output that doesn't sound and a
//! file in the place of the microphone. No test opens a device.
//!
//! `YMD_KARAOKE_BIN` tests another copy of the program, such as the one of a package.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ymd_karaoke::delay::{TONES, tone};

#[path = "../examples/try/song.rs"]
mod song;

use song::MARTINILLO;

/// More than anything takes, even if the computer is busy.
const LONG: Duration = Duration::from_secs(60);

fn program() -> Command {
    let built = env!("CARGO_BIN_EXE_ymd-karaoke");
    let program = std::env::var_os("YMD_KARAOKE_BIN").map_or_else(|| built.into(), PathBuf::from);
    Command::new(program)
}

/// A folder of a test, gone when it ends.
struct Folder(PathBuf);

impl Folder {
    /// The name has a space, quotes and letters of others, as those of the people do.
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ymd {} «{n}» ñ 歌", std::process::id());
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str, body: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, body).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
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

fn run(args: &[&str], paths: &[(&str, &Path)]) -> Output {
    let mut command = program();
    command.args(args);
    for (name, path) in paths {
        command.arg(name).arg(path);
    }
    command.stdin(Stdio::null()).output().unwrap()
}

fn lines(output: &Output) -> Vec<Value> {
    let said = String::from_utf8(output.stdout.clone()).unwrap();
    said.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn prepare(folder: &Folder, voice: &[f32], music: &[f32]) -> Output {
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

/// The song that the tests sing, prepared only once. It stays in the folder of the build, as the
/// program itself.
static SONG: LazyLock<PathBuf> = LazyLock::new(|| {
    let folder = Folder::new();
    let output = prepare(&folder, &MARTINILLO.voice(0.0), &MARTINILLO.music());
    assert!(output.status.success(), "{:?}", lines(&output));
    let song = Path::new(env!("CARGO_TARGET_TMPDIR")).join("song");
    std::fs::create_dir_all(&song).unwrap();
    for name in folder.names() {
        std::fs::copy(folder.0.join(&name), song.join(&name)).unwrap();
    }
    song
});

/// The program while it runs.
struct Singing {
    child: Child,
    orders: Option<ChildStdin>,
    said: Receiver<(Instant, Value)>,
}

impl Singing {
    fn start(word: &str, args: &[&str], paths: &[(&str, &Path)]) -> Self {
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
        }
    }

    /// Sings the song of the tests with a file in the place of the microphone.
    fn sing(microphone: Option<&Path>, args: &[&str]) -> Self {
        let mut paths: Vec<(&str, &Path)> = vec![("--song", &SONG)];
        paths.extend(microphone.map(|path| ("--microphone-file", path)));
        let mut all = vec!["--output", "silent"];
        all.extend(args);
        let mut singing = Self::start("sing", &all, &paths);
        let ready = singing.wait("ready");
        assert_eq!(ready["protocol"], 1);
        assert!((18_900..19_100).contains(&ready["ms"].as_i64().unwrap()));
        singing
    }

    fn order(&mut self, order: &Value) {
        let orders = self.orders.as_mut().unwrap();
        writeln!(orders, "{order}").unwrap();
    }

    fn play(&mut self, microphone: bool) -> Value {
        self.order(&json!({ "do": "play", "microphone": microphone }));
        self.wait("playing")
    }

    fn next(&mut self) -> (Instant, Value) {
        self.said.recv_timeout(LONG).expect("it says nothing else")
    }

    /// The next line of a type.
    fn wait(&mut self, kind: &str) -> Value {
        loop {
            let (_, line) = self.next();
            if line["type"] == kind {
                return line;
            }
            assert!(line["type"] != "error" && line["type"] != "done", "{line}");
        }
    }

    /// All the lines of a type for some time, while it says that ymd is there.
    fn listen(&mut self, kind: &str, time: Duration) -> Vec<(Instant, Value)> {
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

    /// The last line, once the program is gone, and whether it says that it went well.
    fn end(mut self) -> (Value, bool) {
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

fn voice(folder: &Folder, sound: &[f32]) -> PathBuf {
    folder.file("mic.pcm", &song::pcm(sound))
}

#[test]
fn says_its_version() {
    let output = run(&["--version"], &[]);
    assert!(output.status.success());
    let said = String::from_utf8(output.stdout).unwrap();
    assert_eq!(said, format!("ymd-karaoke {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn leaves_a_song_ready() {
    let folder = Folder::new();
    let output = prepare(&folder, &MARTINILLO.voice(0.0), &MARTINILLO.music());
    let lines = lines(&output);
    assert!(output.status.success(), "{lines:?}");
    let total = lines[0]["total"].as_u64().unwrap();
    assert_eq!(
        lines[0],
        json!({ "type": "ready", "protocol": 1, "total": total })
    );
    let progress = &lines[1..lines.len() - 1];
    let done = progress.iter().map(|line| line["done"].as_u64().unwrap());
    assert!(done.is_sorted() && progress.len() > 10);
    assert_eq!(progress.last().unwrap()["done"], total);
    assert_eq!(lines.last().unwrap(), &json!({ "type": "done" }));
    assert_eq!(
        folder.names(),
        ["instrumental.opus", "song.json", "voice.opus"]
    );

    let sheet = std::fs::read(folder.0.join("song.json")).unwrap();
    let sheet: Value = serde_json::from_slice(&sheet).unwrap();
    assert_eq!(sheet["version"], 1);
    let ms = sheet["ms"].as_u64().unwrap();
    assert!((18_900..19_100).contains(&ms));
    // Half a second each beat.
    assert!((sheet["bpm"].as_f64().unwrap() - 120.0).abs() < 1.0);
    for beat in sheet["beats"].as_array().unwrap() {
        let late = beat.as_u64().unwrap() % 500;
        assert!(!(40..=460).contains(&late), "{beat}");
    }
    let count = |field: &Value| field.as_array().unwrap().len() as u64;
    assert_eq!(count(&sheet["loudness"]), ms.div_ceil(100));
    let melody = &sheet["melody"];
    assert_eq!(count(&melody["pitch"]), ms.div_ceil(10));
    assert_eq!(count(&melody["sure"]), ms.div_ceil(10));
    assert_eq!(melody["pitch"][50], Value::Null);
    assert!((melody["pitch"][225].as_f64().unwrap() - 60.0).abs() < 0.5);
    assert!(melody["sure"][225].as_u64().unwrap() > 90);
    let notes = sheet["notes"].as_array().unwrap();
    assert!((24..=34).contains(&notes.len()), "{}", notes.len());
    let ends = |note: &Value| note[0].as_u64().unwrap() < note[1].as_u64().unwrap();
    assert!(notes.iter().all(ends));
}

#[test]
fn says_what_is_wrong_with_the_tracks() {
    let good = song::pcm(&[0.1; 5000]);
    let cases: [(&[u8], &[u8], &str); 4] = [
        (&good, &good[..400], "audio"),
        (&good[..3], &good[..3], "audio"),
        (&[], &[], "audio"),
        (&good, &good, "disk"),
    ];
    for (voice, music, kind) in cases {
        let folder = Folder::new();
        let voice = folder.file("voice.pcm", voice);
        let music = folder.file("instrumental.pcm", music);
        if kind == "disk" {
            folder.file("voice.opus", b"mine");
        }
        let output = run(
            &["prepare", "--protocol", "1"],
            &[
                ("--voice", &voice),
                ("--instrumental", &music),
                ("--out", &folder.0),
            ],
        );
        let lines = lines(&output);
        assert!(!output.status.success());
        assert_eq!(lines.last().unwrap()["kind"], kind, "{lines:?}");
        assert!(!format!("{lines:?}").contains("ymd "), "{lines:?}");
    }
}

#[test]
fn says_what_is_wrong_with_the_song() {
    let missing = Folder::new();
    let old = Folder::new();
    old.file("song.json", br#"{"version":2,"other":true}"#);
    let broken = Folder::new();
    for name in ["song.json", "voice.opus", "instrumental.opus"] {
        let mut body = std::fs::read(SONG.join(name)).unwrap();
        if name == "voice.opus" {
            body.truncate(3000);
        }
        broken.file(name, &body);
    }
    for folder in [missing, old, broken] {
        let output = run(
            &["sing", "--protocol", "1", "--output", "silent"],
            &[("--song", &folder.0)],
        );
        assert!(!output.status.success());
        assert_eq!(lines(&output).last().unwrap()["kind"], "song");
    }
}

#[test]
fn an_argument_that_is_not_known_is_told() {
    let output = run(&["dance", "--protocol", "1"], &[]);
    assert!(!output.status.success());
    let lines = lines(&output);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["kind"], "internal");
}

#[test]
fn the_voice_falls_on_its_place_of_the_song() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut singing = Singing::sing(Some(&microphone), &[]);
    let playing = singing.play(true);
    assert_eq!(playing["microphone"], true);
    assert!(playing["ms"].as_i64().unwrap() < 500);
    singing.order(&json!({ "do": "seek", "ms": 7000 }));
    let playing = singing.wait("playing");
    assert!((7000..7500).contains(&playing["ms"].as_i64().unwrap()));
    // From 7 to 8 seconds the song is a G, and from 8 to 8.5 an E.
    let voices = singing.listen("voice", Duration::from_millis(1700));
    let (mut right, mut all) = (0, 0);
    for (_, line) in &voices {
        let wanted = match line["ms"].as_i64().unwrap() {
            7200..7950 => 67.0,
            8100..8450 => 64.0,
            _ => continue,
        };
        all += 1;
        let note = line["note"].as_f64();
        right += u32::from(note.is_some_and(|note| (note - wanted).abs() < 0.5));
        assert!((0.0..=1.0).contains(&line["level"].as_f64().unwrap()));
    }
    assert!(all > 20 && right * 10 > all * 9, "{right} of {all}");
    singing.order(&json!({ "do": "stop" }));
    let done = json!({ "type": "done", "ended": false });
    assert_eq!(singing.end(), (done, true));
}

#[test]
fn the_song_in_the_speakers_is_not_a_voice() {
    // The microphone hears the song that plays, ten decibels lower, with somebody or alone.
    let folder = Folder::new();
    let music = MARTINILLO.music();
    let sung = MARTINILLO.voice(0.0);
    let both = |loud: f32| -> Vec<f32> {
        let voice = sung.iter().map(|sample| sample * loud);
        voice.zip(&music).map(|(v, m)| v + m * 0.3).collect()
    };
    let alone = folder.file("alone.pcm", &song::pcm(&both(0.0)));
    let singer = folder.file("singer.pcm", &song::pcm(&both(1.0)));
    let heard = |microphone: &Path| {
        let mut singing = Singing::sing(Some(microphone), &["--music", "1"]);
        singing.order(&json!({ "do": "seek", "ms": 2000 }));
        singing.play(true);
        let voices = singing.listen("voice", Duration::from_secs(5));
        let notes = voices.iter().filter(|(_, line)| !line["note"].is_null());
        (notes.count(), voices.len())
    };
    let (alone, singer) = std::thread::scope(|scope| {
        let alone = scope.spawn(|| heard(&alone));
        let singer = heard(&singer);
        (alone.join().unwrap(), singer)
    });
    assert!(alone.0 * 10 < alone.1, "{alone:?}");
    assert!(singer.0 * 10 > singer.1 * 7, "{singer:?}");
}

#[test]
fn who_sings_the_same_as_the_original_voice_is_heard() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut singing = Singing::sing(Some(&microphone), &["--voice", "1"]);
    singing.play(true);
    // The first phrase starts at 2 seconds, and nobody breathes after it.
    let mut voices = singing.listen("voice", Duration::from_secs(7));
    voices.retain(|(_, line)| line["ms"].as_i64().unwrap() > 2200);
    let notes = voices.iter().filter(|(_, line)| !line["note"].is_null());
    let (notes, all) = (notes.count(), voices.len());
    assert!(all > 100 && notes * 10 > all * 9, "{notes} of {all}");
}

#[test]
fn the_delay_moves_the_voice() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut singing = Singing::sing(Some(&microphone), &["--delay", "300"]);
    singing.order(&json!({ "do": "seek", "ms": 7000 }));
    singing.wait("paused");
    singing.play(true);
    // The G is heard as if it had been sung before.
    let voices = singing.listen("voice", Duration::from_millis(900));
    let early = voices.iter().filter(|(_, line)| {
        let ms = line["ms"].as_i64().unwrap();
        ms < 7000
            && line["note"]
                .as_f64()
                .is_some_and(|n| (n - 67.0).abs() < 0.5)
    });
    assert!(early.count() > 4);
    singing.order(&json!({ "do": "delay", "ms": 0 }));
    let voices = singing.listen("voice", Duration::from_millis(300));
    assert!(voices.last().unwrap().1["ms"].as_i64().unwrap() > 7900);
}

#[test]
fn the_position_goes_with_the_clock() {
    let mut singing = Singing::sing(None, &[]);
    assert_eq!(singing.play(false)["microphone"], false);
    let positions = singing.listen("position", Duration::from_secs(2));
    assert!((15..=22).contains(&positions.len()), "{}", positions.len());
    let ms = |line: &(Instant, Value)| line.1["ms"].as_i64().unwrap();
    let (first, last) = (positions.first().unwrap(), positions.last().unwrap());
    let real = (last.0 - first.0).as_millis() as i64;
    assert!((ms(last) - ms(first) - real).abs() < 100);
}

#[test]
fn the_microphone_closes_with_the_song() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut singing = Singing::sing(Some(&microphone), &[]);
    singing.play(true);
    assert!(
        !singing
            .listen("voice", Duration::from_millis(500))
            .is_empty()
    );

    let asked = Instant::now();
    singing.order(&json!({ "do": "pause" }));
    let paused = singing.wait("paused");
    assert!(asked.elapsed() < Duration::from_secs(1));
    assert_eq!(paused["why"], "asked");
    // With `paused` it is already closed, so nothing else is heard.
    for kind in ["voice", "position"] {
        assert_eq!(singing.listen(kind, Duration::from_millis(400)), []);
    }
    let place = paused["ms"].as_i64().unwrap();
    let again = singing.play(true)["ms"].as_i64().unwrap();
    assert!(
        (place - 50..place + 300).contains(&again),
        "{place} {again}"
    );

    // And it closes when the song ends.
    singing.order(&json!({ "do": "seek", "ms": 18_500 }));
    singing.wait("playing");
    let done = singing.wait_for_the_end();
    assert_eq!(done, json!({ "type": "done", "ended": true }));
}

impl Singing {
    fn wait_for_the_end(&mut self) -> Value {
        loop {
            self.order(&json!({ "do": "alive" }));
            let (_, line) = self.next();
            if line["type"] == "done" {
                return line;
            }
            assert_ne!(line["type"], "paused", "{line}");
        }
    }
}

#[test]
fn going_to_the_end_ends_the_song() {
    let mut singing = Singing::sing(None, &[]);
    singing.play(false);
    singing.order(&json!({ "do": "seek", "ms": 99_000 }));
    let done = singing.wait_for_the_end();
    assert_eq!(done, json!({ "type": "done", "ended": true }));
}

#[test]
fn it_ends_if_nobody_reads_what_it_says() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut command = program();
    command.args(["sing", "--protocol", "1", "--output", "silent", "--song"]);
    command.arg(&*SONG).arg("--microphone-file").arg(microphone);
    let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut orders = child.stdin.take().unwrap();
    // Each one is answered with 40 bytes, and 64 KB fit until somebody reads them. The rest is
    // full after two seconds of singing.
    for _ in 0..1550 {
        writeln!(orders, r#"{{"do":"seek","ms":0}}"#).unwrap();
    }
    writeln!(orders, r#"{{"do":"play","microphone":true}}"#).unwrap();
    let start = Instant::now();
    // It asks to pause when it is already stuck, and it is still there.
    while child.try_wait().unwrap().is_none() {
        let order = if start.elapsed() < Duration::from_secs(4) {
            "alive"
        } else {
            "pause"
        };
        // It may be gone by now.
        writeln!(orders, r#"{{"do":"{order}"}}"#).ok();
        std::thread::sleep(Duration::from_millis(500));
        assert!(start.elapsed() < LONG);
    }
    let took = start.elapsed();
    assert!(!child.wait().unwrap().success());
    // Three seconds after the first pause, and not after the last one.
    assert!(took > Duration::from_secs(4), "{took:?}");
    assert!(took < Duration::from_secs(9), "{took:?}");
}

#[test]
fn it_closes_alone_without_ymd() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    // ymd is stuck: it is there, but it says nothing.
    let mut singing = Singing::sing(Some(&microphone), &[]);
    let asked = Instant::now();
    singing.play(true);
    let paused = singing.wait("paused");
    let took = asked.elapsed();
    assert_eq!(paused["why"], "silence");
    assert!(took >= Duration::from_millis(1900), "{took:?}");
    assert!(took < Duration::from_secs(4), "{took:?}");
    // It comes back.
    singing.play(true);

    // ymd is gone.
    singing.orders = None;
    let gone = Instant::now();
    let done = json!({ "type": "done", "ended": false });
    assert_eq!(singing.end(), (done, true));
    assert!(gone.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_microphone_that_is_unplugged_pauses_the_song() {
    let folder = Folder::new();
    // It ends before the song does.
    let microphone = voice(&folder, &[0.0; song::RATE]);
    let mut singing = Singing::sing(Some(&microphone), &[]);
    singing.order(&json!({ "do": "seek", "ms": 1500 }));
    singing.wait("paused");
    singing.play(true);
    assert_eq!(singing.wait("paused")["why"], "microphone");
    // It is still possible to sing with no points.
    assert_eq!(singing.play(false)["microphone"], false);
}

#[test]
fn without_a_microphone_it_says_why() {
    let missing = Folder::new();
    let mut singing = Singing::sing(Some(&missing.0.join("none")), &[]);
    singing.order(&json!({ "do": "play", "microphone": true }));
    let paused = singing.wait("paused");
    assert_eq!(
        paused,
        json!({ "type": "paused", "ms": 0, "why": "microphone" })
    );
    let args = ["--microphone", "nothing", "--output", "nothing"];
    let mut singing = Singing::start("sing", &args, &[("--song", &SONG)]);
    singing.wait("ready");
    singing.order(&json!({ "do": "play", "microphone": true }));
    assert_eq!(singing.wait("paused")["why"], "microphone");
    singing.order(&json!({ "do": "play", "microphone": false }));
    assert_eq!(singing.wait("paused")["why"], "output");
}

#[test]
fn only_numbers_come_out() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let before = (folder.names(), std::fs::read_dir(&*SONG).unwrap().count());
    let mut singing = Singing::sing(Some(&microphone), &["--voice", "1"]);
    singing.order(&json!({ "do": "seek", "ms": 3000 }));
    singing.play(true);
    let mut seen = 0;
    for _ in 0..60 {
        singing.order(&json!({ "do": "alive" }));
        let (_, line) = singing.next();
        let fields = line.as_object().unwrap();
        let known = match line["type"].as_str().unwrap() {
            "voice" => {
                seen += 1;
                fields.len() == 4
                    && line["ms"].is_i64()
                    && (line["note"].is_f64() || line["note"].is_null())
                    && line["level"].is_f64()
            }
            "position" => fields.len() == 2,
            "playing" | "paused" => fields.len() == 3,
            _ => false,
        };
        assert!(known, "{line}");
        assert!(line.to_string().len() < 100, "{line}");
    }
    assert!(seen > 20);
    singing.order(&json!({ "do": "stop" }));
    assert!(singing.end().1);
    let after = (folder.names(), std::fs::read_dir(&*SONG).unwrap().count());
    assert_eq!(before, after);
}

#[test]
fn an_order_that_is_not_known_ends_it() {
    let mut singing = Singing::sing(None, &[]);
    singing.order(&json!({ "do": "dance" }));
    let (error, well) = singing.end();
    assert_eq!((&error["kind"], well), (&json!("internal"), false));
}

#[test]
fn listens_before_singing() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0)[2 * song::RATE..]);
    let file: &[(&str, &Path)] = &[("--microphone-file", &microphone)];
    let mut listening = Singing::start("listen", &[], file);
    assert_eq!(
        listening.wait("ready"),
        json!({ "type": "ready", "protocol": 1 })
    );
    let voices = listening.listen("voice", Duration::from_secs(1));
    assert!((20..=35).contains(&voices.len()), "{}", voices.len());
    let loud = |(_, line): &&(Instant, Value)| line["level"].as_f64().unwrap() > 0.5;
    assert!(voices.iter().filter(loud).count() > 15);
    assert!(voices.iter().all(|(_, line)| line.get("ms").is_none()));
    // With nobody there it ends.
    let (error, well) = listening.end();
    assert_eq!((&error["kind"], well), (&json!("silence"), false));

    let mut listening = Singing::start("listen", &["--microphone", "nothing"], &[]);
    let (_, error) = listening.next();
    assert_eq!(error["kind"], "microphone");
    assert!(!listening.end().1);
}

/// Looks for the delay in what a file has, and gives all that is said.
fn delay(sound: &[f32]) -> (Vec<Value>, bool) {
    let folder = Folder::new();
    let microphone = voice(&folder, sound);
    let file: &[(&str, &Path)] = &[("--microphone-file", &microphone)];
    let mut testing = Singing::start("delay", &["--output", "silent"], file);
    let mut said = Vec::new();
    while !said
        .iter()
        .any(|line: &Value| line["type"] == "done" || line["type"] == "error")
    {
        testing.order(&json!({ "do": "alive" }));
        while let Ok((_, line)) = testing.said.recv_timeout(Duration::from_millis(200)) {
            said.push(line);
        }
    }
    assert_eq!(
        said[0],
        json!({ "type": "ready", "protocol": 1, "total": 8 })
    );
    let progress: Vec<&Value> = said.iter().filter(|l| l["type"] == "progress").collect();
    assert_eq!(progress.len(), 8);
    assert_eq!(progress[7]["done"], 8);
    (said, testing.end().1)
}

#[test]
fn finds_how_late_the_voice_comes() {
    let mut sound = vec![0.0; song::RATE * 9];
    let tone = tone(song::RATE as u32);
    for start in TONES {
        let start = (start + 150) as usize * song::RATE / 1000;
        for (slot, tone) in sound[start..].iter_mut().zip(&tone) {
            *slot += tone * 0.2;
        }
    }
    let (said, well) = delay(&sound);
    assert!(well);
    let ms = said[said.len() - 2]["ms"].as_i64().unwrap();
    assert!((ms - 150).abs() <= 10, "{ms}");
    assert_eq!(said.last().unwrap()["ended"], true);
}

#[test]
fn with_headphones_the_delay_is_not_heard() {
    let (said, well) = delay(&vec![0.0; song::RATE * 9]);
    assert!(!well);
    assert_eq!(said.last().unwrap()["kind"], "unheard");
}

#[test]
fn says_which_devices_there_are() {
    let output = run(&["devices", "--protocol", "1"], &[]);
    let lines = lines(&output);
    assert!(output.status.success(), "{lines:?}");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["protocol"], 1);
    for side in ["microphones", "outputs"] {
        let devices = lines[0][side].as_array().unwrap();
        let default = devices.iter().filter(|device| device["default"] == true);
        assert!(default.count() <= 1);
        let known = |device: &Value| device["id"].is_string() && device["name"].is_string();
        assert!(devices.iter().all(known));
    }
}
