//! The program as ymd runs it, with a song made of arithmetic, an output that doesn't sound and a
//! file in the place of the microphone. No test opens a device.
//!
//! `YMD_KARAOKE_BIN` tests another copy of the program, such as the one of a package.

use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ymd_karaoke::delay::{TONES, tone};

mod program;

use program::song::{self, MARTINILLO};
use program::{Folder, LONG, Singing, lines, prepare, program, run, voice};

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
    let (song, broken) = (program::song(), Folder::new());
    for name in ["song.json", "voice.opus", "instrumental.opus"] {
        let mut body = std::fs::read(song.0.join(name)).unwrap();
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
    let (song, mut command) = (program::song(), program());
    command.args(["sing", "--protocol", "1", "--output", "silent", "--song"]);
    command
        .arg(&song.0)
        .arg("--microphone-file")
        .arg(microphone);
    let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut orders = child.stdin.take().unwrap();
    // Each one is answered with 40 bytes, and 64 KB fit until somebody reads them. The rest is
    // full after two seconds of singing.
    for _ in 0..1550 {
        writeln!(orders, r#"{{"do":"seek","ms":0}}"#).unwrap();
    }
    // It asks to pause when it is already stuck, and it is still there. If the computer is so
    // busy that it was not singing yet, it sings again, with less room each time.
    let play = r#"{"do":"play","microphone":true}"#;
    let (alive, pause) = (r#"{"do":"alive"}"#, r#"{"do":"pause"}"#);
    let start = Instant::now();
    let mut turns = (0..16).cycle();
    while child.try_wait().unwrap().is_none() {
        let order = match turns.next() {
            Some(0) => play,
            Some(1..8) => alive,
            _ => pause,
        };
        // It may be gone by now.
        writeln!(orders, "{order}").ok();
        std::thread::sleep(Duration::from_millis(500));
        assert!(start.elapsed() < LONG);
    }
    assert!(!child.wait().unwrap().success());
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
    // It comes back.
    singing.play(true);

    // ymd is gone. It closes the microphone well, which is before somebody has to end it.
    singing.orders = None;
    let done = json!({ "type": "done", "ended": false });
    assert_eq!(singing.end(), (done, true));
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
    let mut singing = Singing::with_song("sing", &args, &[]);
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
    let song = program::song();
    let before = (folder.names(), song.names());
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
    let after = (folder.names(), song.names());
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

/// Air at -28 decibels, always the same.
fn air(seconds: usize) -> Vec<f32> {
    let mut seed = 5_u32;
    let sample = |_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 16) as f32 / 32_768.0 - 1.0) * 0.07
    };
    (0..seconds * song::RATE).map(sample).collect()
}

fn levels(lines: &[(Instant, Value)]) -> impl Iterator<Item = f64> {
    lines
        .iter()
        .map(|(_, line)| line["level"].as_f64().unwrap())
}

#[test]
fn the_noise_of_the_room_is_taken_out() {
    let folder = Folder::new();
    let room = voice(&folder, &air(12));
    let second = Duration::from_secs(1);
    for (args, clean) in [(&["--clean", "1"][..], true), (&["--clean", "0"], false)] {
        let mut singing = Singing::sing(Some(&room), args);
        singing.play(true);
        // It takes more than a second to know it.
        singing.listen("voice", 2 * second);
        let voices = singing.listen("voice", second);
        assert!(voices.len() > 15);
        assert_eq!(
            levels(&voices).all(|level| level == 0.0),
            clean,
            "{voices:?}"
        );
        // After a pause it is known from the start.
        singing.order(&json!({ "do": "pause" }));
        singing.wait("paused");
        singing.play(true);
        let voices = singing.listen("voice", second);
        assert!(voices.len() > 15);
        assert_eq!(
            levels(&voices).all(|level| level == 0.0),
            clean,
            "{voices:?}"
        );
    }
}

#[test]
fn a_microphone_that_failed_has_no_noise_either() {
    let folder = Folder::new();
    // It is not there yet.
    let room = folder.0.join("mic.pcm");
    let mut singing = Singing::sing(Some(&room), &["--clean", "1"]);
    singing.order(&json!({ "do": "play", "microphone": true }));
    assert_eq!(singing.wait("paused")["why"], "microphone");
    voice(&folder, &air(12));
    singing.play(true);
    let second = Duration::from_secs(1);
    singing.listen("voice", 2 * second);
    let voices = singing.listen("voice", second);
    assert!(voices.len() > 15);
    assert!(levels(&voices).all(|level| level == 0.0), "{voices:?}");
}

#[test]
fn the_noise_does_not_hide_who_sings() {
    let folder = Folder::new();
    let sung = MARTINILLO.voice(0.0);
    let both: Vec<f32> = sung.iter().zip(air(20)).map(|(s, air)| s + air).collect();
    let microphone = voice(&folder, &both);
    let mut singing = Singing::sing(Some(&microphone), &["--clean", "1"]);
    singing.order(&json!({ "do": "seek", "ms": 1000 }));
    singing.play(true);
    let voices = singing.listen("voice", Duration::from_secs(4));
    // The first phrase, which starts at two seconds.
    let sung = voices.iter().filter(|(_, line)| {
        let ms = line["ms"].as_i64().unwrap();
        (2200..3900).contains(&ms)
    });
    let notes = sung.clone().filter(|(_, line)| !line["note"].is_null());
    let (notes, all) = (notes.count(), sung.count());
    assert!(all > 35 && notes * 10 > all * 8, "{notes} of {all}");
}

#[test]
fn listens_without_the_noise() {
    let folder = Folder::new();
    let room = voice(&folder, &air(6));
    let second = Duration::from_secs(1);
    for (clean, silent) in [("1", true), ("0", false)] {
        let file: &[(&str, &Path)] = &[("--microphone-file", &room)];
        let mut listening = Singing::start("listen", &["--clean", clean], file);
        listening.wait("ready");
        listening.listen("voice", 2 * second);
        let voices = listening.listen("voice", second);
        assert!(voices.len() > 15);
        assert_eq!(
            levels(&voices).all(|level| level == 0.0),
            silent,
            "{voices:?}"
        );
    }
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
