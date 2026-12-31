//! A song in another key, as ymd asks for it: the program with a file in the place of the
//! microphone and an output that doesn't sound. What it says is always of the song as it was made.

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ymd_karaoke::score::{Difficulty, Heard, Moment, Score, USUAL, Word};
use ymd_karaoke::song::Sheet;

mod program;

use program::song::MARTINILLO;
use program::{Folder, LONG, Singing, lines, program, voice};

const ALL: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard];

fn number(line: &Value, field: &str) -> i64 {
    line[field].as_i64().unwrap()
}

fn is(line: &Value, kind: &str) -> bool {
    line["type"] == kind
}

/// All that it says for some time, while it says that ymd is there.
fn said(singing: &mut Singing, time: Duration) -> Vec<(Instant, Value)> {
    let end = Instant::now() + time;
    let mut said = Vec::new();
    while Instant::now() < end {
        singing.order(&json!({ "do": "alive" }));
        let tick = Instant::now() + Duration::from_millis(100);
        let left = || tick.saturating_duration_since(Instant::now());
        while let Ok(line) = singing.said.recv_timeout(left()) {
            said.push(line);
        }
    }
    said
}

/// Some orders at once, as when they wait for the program.
fn at_once(singing: &mut Singing, orders: &[Value]) {
    let orders: String = orders.iter().map(|order| format!("{order}\n")).collect();
    let input = singing.orders.as_mut().unwrap();
    input.write_all(orders.as_bytes()).unwrap();
    input.flush().unwrap();
}

fn key(semitones: i64) -> Value {
    json!({ "do": "key", "semitones": semitones })
}

/// In the middle of the words, how many notes are those of the song so many semitones higher, and
/// how many there are.
fn right(said: &[(Instant, Value)], higher: f64) -> (usize, usize) {
    let words = MARTINILLO.words().into_iter().flatten();
    let notes = MARTINILLO.phrases.iter().flat_map(|phrase| phrase.iter());
    let words: Vec<_> = words.zip(notes).collect();
    let near = |line: &Value| {
        let ms = number(line, "ms");
        let inside = |word: &program::song::Timed| (word.start + 120..word.end - 80).contains(&ms);
        let (_, (_, note, _)) = words.iter().find(|(word, _)| inside(word))?;
        let heard = line["note"].as_f64();
        Some(heard.is_some_and(|heard| (heard - f64::from(*note) - higher).abs() < 0.6))
    };
    let voices = said.iter().filter(|(_, line)| is(line, "voice"));
    let near: Vec<bool> = voices.filter_map(|(_, line)| near(line)).collect();
    (near.iter().filter(|right| **right).count(), near.len())
}

fn are_right(said: &[(Instant, Value)], higher: f64) {
    let (right, all) = right(said, higher);
    assert!(
        all > 10 && right * 10 >= all * 9,
        "{right} of {all} at {higher}"
    );
}

/// The points of what it said, in each difficulty.
fn points(folder: &Folder, said: &[Value]) -> [u32; 3] {
    let word = |word: &program::song::Timed| Word {
        start: word.start,
        end: word.end,
    };
    let phrases: Vec<Vec<Word>> = MARTINILLO
        .words()
        .iter()
        .map(|phrase| phrase.iter().map(word).collect())
        .collect();
    let Ok(sheet) = Sheet::read(&folder.0) else {
        panic!("there is no song");
    };
    let moments = sheet.melody.pitch.iter().zip(&sheet.melody.sure);
    let moment = |(pitch, sure): (&Option<f32>, &u8)| Moment {
        pitch: *pitch,
        sure: f32::from(*sure) / 100.0,
    };
    let melody: Vec<Moment> = moments.map(moment).collect();
    ALL.map(|difficulty| {
        let mut score = Score::new(&phrases, melody.clone(), difficulty, USUAL);
        for line in said.iter().filter(|line| is(line, "voice")) {
            score.hear(Heard {
                ms: number(line, "ms"),
                note: line["note"].as_f64().map(|note| note as f32),
                level: line["level"].as_f64().unwrap() as f32,
            });
        }
        score.passed(i64::MAX - 1000);
        score.points()
    })
}

/// Sings the song from its start to its end in a key, with who sings it so many semitones higher.
fn sing(semitones: i64, higher: f32) -> [u32; 3] {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(higher));
    let asked = semitones.to_string();
    let args = ["--key", &asked, "--voice", "0.5"];
    let mut singing = Singing::sing(Some(&microphone), &args);
    let mut said = vec![singing.play(true)];
    while !said.last().is_some_and(|line| is(line, "done")) {
        singing.order(&json!({ "do": "alive" }));
        said.push(singing.next().1);
    }
    assert_eq!(said.last().unwrap()["ended"], true);
    points(&program::song(), &said)
}

#[test]
fn who_sings_in_the_new_key_has_the_points_of_the_original() {
    // It takes as long as the song, so all of them sing at the same time.
    let song = program::song();
    let [original, keys, old] = std::thread::scope(|scope| {
        let sing = |all: &[(i64, f32)]| -> Vec<_> {
            let sing =
                |(semitones, higher)| (semitones, scope.spawn(move || sing(semitones, higher)));
            all.iter().copied().map(sing).collect()
        };
        let all = [
            sing(&[(0, 0.0)]),
            sing(&[(3, 3.0), (-3, -3.0), (6, 6.0), (-6, -6.0)]),
            sing(&[(3, 0.0), (-6, 0.0)]),
        ];
        let join = |(semitones, thread): (i64, std::thread::ScopedJoinHandle<_>)| {
            (semitones, thread.join().unwrap())
        };
        all.map(|threads| threads.into_iter().map(join).collect::<Vec<_>>())
    });
    println!("{original:?} {keys:?} {old:?}");
    let original: [u32; 3] = original[0].1;
    assert!(
        original.iter().all(|points| *points >= 9000),
        "{original:?}"
    );
    for (semitones, points) in keys {
        for (points, original) in points.into_iter().zip(original) {
            let apart = points.abs_diff(original);
            assert!(apart <= 300, "{semitones}: {points} {original}");
        }
    }
    for (semitones, points) in old {
        assert_eq!(points, [0; 3], "{semitones}");
    }
    drop(song);
}

#[test]
fn the_key_changes_while_it_sounds() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut singing = Singing::sing(Some(&microphone), &[]);
    singing.play(true);
    singing.order(&json!({ "do": "seek", "ms": 2000 }));
    singing.wait_there("playing");
    let before = said(&mut singing, Duration::from_millis(1500));
    are_right(&before, 0.0);

    let mut place = before;
    for (semitones, others) in [(2, None), (-3, Some(5)), (0, Some(-1))] {
        // With some at once only the last one is used, and what comes between them is done.
        let others = others.map(|other| {
            [
                key(other),
                json!({ "do": "volume", "music": 1, "voice": 0 }),
            ]
        });
        let orders: Vec<Value> = others
            .into_iter()
            .flatten()
            .chain([key(semitones)])
            .collect();
        at_once(&mut singing, &orders);
        let after = said(&mut singing, Duration::from_millis(2000));
        // It is told once, with the microphone open, and it never stops.
        let playing: Vec<_> = after
            .iter()
            .filter(|(_, line)| is(line, "playing"))
            .collect();
        assert_eq!(playing.len(), 1, "{semitones}");
        assert!(!after.iter().any(|(_, line)| is(line, "paused")));
        assert_eq!(playing[0].1["microphone"], true);
        // It goes on from the last place that it told, however long the computer took to do it.
        let first = after.iter().position(|(_, line)| is(line, "playing"));
        let (old, new) = after.split_at(first.unwrap());
        let mut told = place.iter().chain(old).map(|(_, line)| line);
        let last = told.rfind(|line| is(line, "position")).unwrap();
        let (here, there) = (number(last, "ms"), number(&new[0].1, "ms"));
        assert!((here - 60..here + 250).contains(&there), "{here} {there}");
        // The singer goes on as before, so against the song they are that much lower.
        are_right(new, -semitones as f64);
        let voices = |said: &[(Instant, Value)]| -> Vec<i64> {
            let voices = said.iter().filter(|(_, line)| is(line, "voice"));
            voices.map(|(_, line)| number(line, "ms")).collect()
        };
        assert!(voices(old).iter().all(|ms| *ms < there + 100));
        assert!(voices(new).iter().all(|ms| *ms > there - 200));
        place = after;
    }

    // The one that it already is, or going away and back, changes nothing.
    at_once(&mut singing, &[key(0)]);
    at_once(&mut singing, &[key(4), key(0)]);
    let same = said(&mut singing, Duration::from_millis(700));
    assert!(!same.iter().any(|(_, line)| is(line, "playing")));
    are_right(&same, 0.0);
}

#[test]
fn in_pause_it_only_keeps_the_key() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut singing = Singing::sing(Some(&microphone), &["--key", "1"]);
    let nothing = |singing: &mut Singing| {
        let said = said(singing, Duration::from_millis(400));
        assert!(said.is_empty(), "{said:?}");
    };
    nothing(&mut singing);
    singing.order(&key(5));
    nothing(&mut singing);
    singing.order(&json!({ "do": "seek", "ms": 6000 }));
    assert_eq!(singing.wait("paused")["ms"], 6000);
    singing.play(true);
    are_right(&said(&mut singing, Duration::from_millis(2000)), -5.0);

    // Another place is in the same key.
    singing.order(&json!({ "do": "seek", "ms": 10_000 }));
    let playing = singing.wait_there("playing");
    assert!((10_000..10_500).contains(&number(&playing, "ms")));
    are_right(&said(&mut singing, Duration::from_millis(2000)), -5.0);

    // The microphone closes as soon as always, also if the key was just asked.
    let asked = Instant::now();
    at_once(&mut singing, &[key(-2), json!({ "do": "pause" })]);
    let paused = singing.wait("paused");
    assert!(asked.elapsed() < Duration::from_secs(1));
    assert_eq!(paused["why"], "asked");
    nothing(&mut singing);
    let again = singing.play(true);
    let place = number(&paused, "ms");
    assert!((place - 50..place + 300).contains(&number(&again, "ms")));
    are_right(&said(&mut singing, Duration::from_millis(2000)), 2.0);
    let asked = Instant::now();
    singing.order(&key(-1));
    singing.wait_there("playing");
    singing.order(&json!({ "do": "pause" }));
    singing.wait("paused");
    assert!(asked.elapsed() < Duration::from_secs(2));
    nothing(&mut singing);
}

#[test]
fn the_new_key_sounds_soon() {
    let mut singing = Singing::sing(None, &[]);
    singing.play(false);
    let mut took = Vec::new();
    for semitones in [1, -6, 6, -1, 3] {
        said(&mut singing, Duration::from_millis(300));
        let asked = Instant::now();
        singing.order(&key(semitones));
        singing.wait_there("playing");
        took.push(asked.elapsed());
    }
    // What it needs is what the fastest one took: the rest is what else the computer does.
    let fastest = took.iter().min().unwrap();
    assert!(*fastest < Duration::from_millis(300), "{took:?}");
}

#[test]
fn a_voice_that_comes_late_is_not_taken_for_one_in_the_new_key() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut singing = Singing::sing(Some(&microphone), &["--delay", "400"]);
    singing.order(&json!({ "do": "seek", "ms": 6000 }));
    singing.play(true);
    said(&mut singing, Duration::from_millis(700));
    singing.order(&key(2));
    let there = number(&singing.wait_there("playing"), "ms");
    // What is heard now was sung with what sounded before.
    let voices = singing.listen("voice", Duration::from_millis(1000));
    let first = number(&voices[0].1, "ms");
    assert!(
        (there - 50..there + 300).contains(&first),
        "{there} {first}"
    );
}

#[test]
fn it_ends_the_same_in_any_key() {
    let mut singing = Singing::sing(None, &["--key", "-6"]);
    singing.order(&json!({ "do": "seek", "ms": 18_700 }));
    singing.play(false);
    singing.order(&key(6));
    let done = json!({ "type": "done", "ended": true });
    assert_eq!(singing.wait_for_the_end(), done);

    // At the very end there is nothing to sound.
    let mut singing = Singing::sing(None, &["--key", "3"]);
    singing.play(false);
    at_once(
        &mut singing,
        &[json!({ "do": "seek", "ms": 99_000 }), key(1)],
    );
    assert_eq!(singing.wait_for_the_end(), done);
}

#[test]
fn a_key_that_there_is_not_ends_it() {
    let song = program::song();
    for wrong in ["7", "-7", "1.5", "x", "99999999999999999999"] {
        let mut command = program();
        command.args([
            "sing",
            "--protocol",
            "1",
            "--output",
            "silent",
            "--key",
            wrong,
        ]);
        let output = command.arg("--song").arg(&song.0).output().unwrap();
        assert!(!output.status.success());
        let lines = lines(&output);
        assert_eq!((lines.len(), &lines[0]["kind"]), (1, &json!("internal")));
    }
    for wrong in [json!(7), json!(-7), json!(0.5), json!("1"), Value::Null] {
        let mut singing = Singing::sing(None, &[]);
        singing.order(&json!({ "do": "key", "semitones": wrong }));
        let started = Instant::now();
        let (error, well) = singing.end();
        assert_eq!((&error["kind"], well), (&json!("internal"), false));
        assert!(started.elapsed() < LONG);
    }
}
