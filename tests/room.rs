//! A voice that goes from one computer to another: `sing --share` says it, something as ymd and a
//! network carries it, and `hear` plays it with the music that is there.
//!
//! What `hear` plays can't be heard in a test, so its `Follower` is also used alone, with the
//! lines of a true `sing`, in a time that is made up. The music is there a slope: how high it is
//! says which place of the song it is.

use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use ymd_karaoke::args::{self, Args};
use ymd_karaoke::arrivals::{Line, MS};
use ymd_karaoke::clock::{Anchor, Clock, Moment};
use ymd_karaoke::events::Told;
use ymd_karaoke::follow::{BLOCK, Follower, Music, Start, Turn};
use ymd_karaoke::pace::{GIVEN, START};
use ymd_karaoke::packets::{Packet, STEP, Unpacker};
use ymd_karaoke::pitch::{self, Live};
use ymd_karaoke::reel::Reel;
use ymd_karaoke::resample::Resampler;
use ymd_karaoke::share::Share;

mod program;

use program::song::{self, MARTINILLO};
use program::{Folder, LONG, Singing, voice};

/// A line as it is said: its place and its packets.
type Said = (i64, Vec<String>);

/// Samples in a second.
const RATE: usize = 48_000;

fn said(line: &Value) -> Said {
    let packets = line["opus"].as_array().unwrap().iter();
    let packets = packets.map(|packet| packet.as_str().unwrap().to_owned());
    (line["ms"].as_i64().unwrap(), packets.collect())
}

/// At the rate of what is heard.
fn heard_as(sound: &[f32]) -> Vec<f32> {
    let sound: Vec<[f32; 1]> = sound.iter().map(|sample| [*sample]).collect();
    let (mut resampler, mut out) = (Resampler::new(song::RATE as u32, RATE as u32), Vec::new());
    resampler.push(&sound, &mut out);
    resampler.finish(&mut out);
    out.into_flattened()
}

/// Everything that `sing` says while the song sounds, from some place on.
fn sing(microphone: &Path, args: &[&str], from: i64, seconds: u64) -> Vec<(Instant, Value)> {
    let mut singing = Singing::sing(Some(microphone), args);
    singing.order(&json!({ "do": "seek", "ms": from }));
    singing.play(true);
    let lines = singing.listen("sound", Duration::from_secs(seconds));
    singing.order(&json!({ "do": "stop" }));
    assert!(singing.end().1);
    lines
}

/// Somebody who sings the whole song, as `sing --share` says it, and when it says each line, in
/// milliseconds since the song started. The sound is cut at some places for so many milliseconds,
/// and who sings goes back to where it is.
///
/// It is made with the pieces of `sing` and a time that is made up. A true `sing` cuts the sound
/// when the computer is so busy that it stops for half a second, and each time it would be other
/// lines.
fn sung(cuts: &[(i64, i64)]) -> Vec<(f64, Said)> {
    /// The microphone is open for this long before the song sounds, in milliseconds.
    const BEFORE: i64 = 20;
    /// What it takes for the device to be heard.
    const LATE: i64 = 20;
    const TICK: i64 = 10;
    let args = "sing --protocol 1 --song s --share 1".split(' ');
    let Ok(Args::Sing(args)) = args::parse(args.map(Into::into)) else {
        unreachable!()
    };
    let mut share = Share::new(&args).unwrap();
    share.start(Some(song::RATE as u32));

    let heard = |place: i64| {
        let before = cuts.iter().filter(|(at, _)| *at <= place);
        BEFORE + place + before.map(|(_, long)| long).sum::<i64>()
    };
    let samples = |ms: i64| ms as usize * song::RATE / 1000;
    let mut sound = vec![0.0; samples(BEFORE)];
    let voice = MARTINILLO.voice(0.0);
    for (ms, piece) in (0..).step_by(10).zip(voice.chunks(samples(10))) {
        // In a cut they go on for a moment, until they notice.
        let cut = samples(heard(ms)) - sound.len();
        sound.extend(voice[samples(ms)..].iter().take(cut));
        sound.extend(piece);
    }

    let moment = |ms: i64| Moment(ms * 1_000_000);
    let ago = |samples: usize, rate: u32| Duration::from_secs_f64(samples as f64 / f64::from(rate));
    let (mut clock, mut place) = (Clock::default(), 0);
    let mut resampler = Resampler::new(song::RATE as u32, pitch::RATE);
    let (mut live, mut lines) = (Live::default(), Vec::new());
    for (now, piece) in (TICK..).step_by(10).zip(sound.chunks(samples(TICK))) {
        while heard(place) <= now + LATE {
            clock.anchor(Anchor {
                place: moment(place).0,
                at: moment(heard(place)),
            });
            place += TICK;
        }
        let piece: Vec<[f32; 1]> = piece.iter().map(|sample| [*sample]).collect();
        share.hears(&piece, moment(now));
        let mut slow = Vec::new();
        resampler.push(&piece, &mut slow);
        let end = moment(now).before(ago(resampler.behind(), song::RATE as u32));
        live.push(&slow, |heard, before| {
            share.reads(
                heard.reading,
                true,
                heard.found,
                end.before(ago(before, pitch::RATE)),
            );
        });
        while let Some(shared) = share.next(&clock, 0).unwrap() {
            let line = json!({ "ms": shared.ms, "opus": shared.opus });
            lines.push(((now - BEFORE) as f64, said(&line)));
        }
    }
    lines
}

/// The same, in a computer that never stops.
static SUNG: LazyLock<Vec<Said>> =
    LazyLock::new(|| sung(&[]).into_iter().map(|(_, line)| line).collect());

/// The voice that they sing, at the rate of what is heard.
static VOICE: LazyLock<Vec<f32>> = LazyLock::new(|| heard_as(&MARTINILLO.voice(0.0)));

/// Music that says where it is, in seconds.
struct Slope(i64);

impl Music for Slope {
    fn jump(&mut self, place: i64) -> Result<(), Told> {
        self.0 = place;
        Ok(())
    }

    fn next(&mut self, music: &mut Reel<2>) -> Result<(), Told> {
        let frames = self.0..self.0 + STEP as i64;
        self.0 = frames.end;
        music.add(frames.map(|place| [place as f32 / RATE as f32; 2]));
        Ok(())
    }
}

/// What somebody heard.
struct Heard {
    /// The voice, each sample in the place of the music that sounded with it.
    voice: Vec<f32>,
    /// How long after it was sung each block was heard, in milliseconds.
    late: Vec<(i64, f64)>,
    jumps: usize,
    /// Blocks in which the music was not the one of their place, because it came or went.
    faded: usize,
    ended: bool,
}

/// Hears lines that arrive each one at its time, in milliseconds since the song started for who
/// sings, with a device so many times faster than the clock of the singer.
fn hear(lines: &[(f64, Said)], seconds: usize, speed: f64) -> Heard {
    let start = Start {
        after: None,
        length: (seconds * RATE) as i64,
    };
    let mut follower = Follower::new(Slope(0), start).unwrap();
    let mut heard = Heard {
        voice: vec![0.0; (seconds + 1) * RATE],
        late: Vec::new(),
        jumps: 0,
        faded: 0,
        ended: false,
    };
    let (mut lines, mut block) = (lines.iter().peekable(), Vec::new());
    // When it started, what the device was given since then, and where the last block ended.
    let (mut since, mut given, mut last) = (None, 0.0, 0.0);
    for ms in 0..(seconds as i64 + 10) * 1000 {
        let now = ms as f64;
        while let Some((_, (place, opus))) = lines.next_if(|(at, _)| *at <= now) {
            follower.take(Line::read(*place, opus).unwrap());
        }
        if lines.peek().is_none() {
            follower.end();
        }
        let long = BLOCK as f64 / MS as f64 / speed;
        while since.is_none_or(|since| since + given <= now + (GIVEN / MS) as f64) {
            let Turn::Sounds { place, speed: goes } = (match follower.next(&mut block).unwrap() {
                Turn::Ends(_) => {
                    heard.ended = true;
                    return heard;
                }
                turn => turn,
            }) else {
                break;
            };
            let since = *since.get_or_insert(now);
            let there = place / RATE as f64 * 1000.0;
            heard.late.push((there as i64, since + given - there));
            given += long;
            heard.jumps += usize::from(last != 0.0 && (place - last).abs() > BLOCK as f64);
            last = place + BLOCK as f64;
            // Where a jump comes and goes the sound is not whole.
            let middle = place + BLOCK as f64 / 2.0 * goes;
            if (f64::from(block[BLOCK / 2][2]) - middle / RATE as f64).abs() > 0.001 {
                heard.faded += 1;
                continue;
            }
            for (i, [voice, ..]) in block.iter().enumerate() {
                let place = (place + i as f64 * goes).round() as usize;
                if let Some(slot) = heard.voice.get_mut(place) {
                    *slot = *voice;
                }
            }
        }
    }
    heard
}

/// How many milliseconds later than `sung` it is, and how alike they are there, from 0 to 1.
fn apart(sung: &[f32], heard: &[f32]) -> (f64, f32) {
    const FAR: usize = 60 * MS as usize;
    let long = sung.len().min(heard.len()) - 2 * FAR;
    let power = |sound: &[f32]| sound.iter().step_by(5).map(|s| s * s).sum::<f32>();
    let middle = &sung[FAR..FAR + long];
    let alike = |late: usize| {
        let there = &heard[late..late + long];
        let both = middle.iter().zip(there).step_by(5);
        let both: f32 = both.map(|(a, b)| a * b).sum();
        both / (power(middle) * power(there)).sqrt().max(1e-9)
    };
    let best = |places: &mut dyn Iterator<Item = usize>| {
        let all = places.map(|late| (late, alike(late)));
        all.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
    };
    let (near, _) = best(&mut (0..=2 * FAR).step_by(6));
    let (late, alike) = best(&mut (near.saturating_sub(6)..=(near + 6).min(2 * FAR)));
    ((late as f64 - FAR as f64) / MS as f64, alike)
}

/// The same for each two seconds between two moments: the furthest, and the least alike.
fn furthest(sung: &[f32], heard: &[f32]) -> (f64, f32) {
    let (sung, _) = sung.as_chunks::<{ 2 * RATE }>();
    let (heard, _) = heard.as_chunks::<{ 2 * RATE }>();
    let parts = sung.iter().zip(heard);
    parts.fold((0.0, 1.0), |(far, least), (sung, heard)| {
        let (late, alike) = apart(sung, heard);
        (
            if late.abs() > f64::abs(far) {
                late
            } else {
                far
            },
            least.min(alike),
        )
    })
}

/// What somebody would notice of a voice, next to the one that was sung.
#[derive(Debug)]
struct Noticed {
    /// The furthest from its place, in milliseconds, and the least alike, in two seconds.
    late: f64,
    alike: f32,
    /// Milliseconds with hardly any voice where there is one, and with much more than there is.
    holes: usize,
    noise: usize,
}

fn notice(sung: &[f32], heard: &[f32]) -> Noticed {
    const PIECE: usize = 10 * MS as usize;
    let (late, alike) = furthest(sung, heard);
    let louds = |sound: &[f32]| -> Vec<f32> {
        let (pieces, _) = sound.as_chunks::<PIECE>();
        pieces.iter().map(|piece| loud(piece)).collect()
    };
    let (sung, heard) = (louds(sung), louds(heard));
    let (mut holes, mut noise) = (0, 0);
    // A voice that is 20 ms from its place is in it.
    for (near, heard) in sung.windows(5).zip(&heard[2..]) {
        let least = near.iter().copied().fold(f32::MAX, f32::min);
        let most = near.iter().copied().fold(0.0, f32::max);
        holes += 10 * usize::from(*heard < least / 4.0 && least > 0.02);
        noise += 10 * usize::from(*heard > most * 1.5 + 0.01);
    }
    Noticed {
        late,
        alike,
        holes,
        noise,
    }
}

/// When each line arrives if the road is always as long: some 40 ms after it is said. `sing` says
/// it 180 ms after the last of its sound.
fn arrive(lines: &[Said]) -> Vec<(f64, Said)> {
    let when = |ms: i64| ms as f64 + 100.0 + 180.0 + 40.0;
    let lines = lines
        .iter()
        .map(|(ms, opus)| (when(*ms), (*ms, opus.clone())));
    lines.collect()
}

/// It arrives so many milliseconds later, but never before the one that was said sooner.
fn delay(lines: &mut [(f64, Said)], late: impl Fn(usize) -> f64) {
    let mut last = 0.0_f64;
    for (i, (at, _)) in lines.iter_mut().enumerate() {
        *at = (*at + late(i)).max(last);
        last = *at;
    }
}

/// Something that looks like chance, from 0 to 1.
fn chance(i: usize) -> f64 {
    (i * 7919 % 1009) as f64 / 1009.0
}

const SECONDS: usize = 19;

/// The part of the song that is compared, in samples: from the first phrase on.
fn compared(sound: &[f32]) -> &[f32] {
    &sound[2 * RATE..17 * RATE]
}

/// What a road does to the lines.
type Road = fn(&mut Vec<(f64, Said)>);

fn trembles(lines: &mut [(f64, Said)]) {
    delay(lines, |i| 250.0 * chance(i));
}

/// One of each twenty.
fn loses(lines: &mut Vec<(f64, Said)>) {
    let mut i = 0;
    lines.retain(|_| {
        i += 1;
        chance(i) > 0.05
    });
}

/// Each six seconds nothing comes for 800 ms, and then all at once.
fn bursts(lines: &mut [(f64, Said)]) {
    delay(lines, |i| (800.0 - (i % 60) as f64 * 100.0).max(0.0));
}

fn does_all(lines: &mut Vec<(f64, Said)>) {
    trembles(lines);
    loses(lines);
    bursts(lines);
}

#[test]
fn a_voice_falls_on_its_place_in_another_computer() {
    // How alike each two seconds are, the holes in 15 seconds, and from the mouth to the ears. Of
    // the 800 ms that are lost some is made up. A burst is longer than what is waited for.
    let roads: [(&str, Road, f64, f32, usize, f64); 7] = [
        ("it is clean", |_| {}, 1.0, 0.95, 0, 1000.0),
        ("it trembles", |lines| trembles(lines), 1.0, 0.95, 0, 1000.0),
        ("some are lost", loses, 1.0, 0.9, 300, 1000.0),
        (
            "it comes in bursts",
            |lines| bursts(lines),
            1.0,
            0.8,
            900,
            1000.0,
        ),
        ("a fast device", |_| {}, 1.0002, 0.95, 0, 1000.0),
        ("a slow device", |_| {}, 0.9998, 0.95, 0, 1000.0),
        ("all together", does_all, 1.0002, 0.8, 700, 1300.0),
    ];
    for (name, road, speed, alike, holes, long) in roads {
        let mut lines = arrive(&SUNG);
        road(&mut lines);
        let heard = hear(&lines, SECONDS, speed);
        let noticed = notice(compared(&VOICE), compared(&heard.voice));
        assert!(noticed.late.abs() < 5.0, "{name}: {noticed:?}");
        assert!(noticed.alike > alike, "{name}: {noticed:?}");
        assert!(noticed.holes <= holes, "{name}: {noticed:?}");
        assert_eq!(noticed.noise, 0, "{name}");
        assert!(heard.jumps == 0 && heard.faded <= 2, "{name}");
        assert!(heard.ended, "{name}");
        let latest = heard.late.iter().map(|(_, late)| *late).fold(0.0, f64::max);
        assert!(latest < long, "{name}: {latest} ms");
    }
}

#[test]
fn what_was_sung_before_a_cut_is_heard() {
    // The computer of who sings is so busy that the song stops there for a moment.
    let often: Vec<(i64, i64)> = (4000..15_000).step_by(2000).map(|at| (at, 25)).collect();
    let cuts = [12, 28, 40, 150, 300].map(|long| vec![(8050, long)]);
    for cuts in cuts.into_iter().chain([often]) {
        let sung = sung(&cuts);
        for pair in sung.windows(2) {
            let step = pair[1].1.0 - pair[0].1.0;
            assert!((0..=101).contains(&step), "{cuts:?}: {step}");
        }
        // For who listens nothing stopped. The voice that comes later than the 600 ms that they
        // have is lost once.
        let roads: [(&str, Road, usize, usize); 3] = [
            ("it is clean", |_| {}, 0, 50),
            ("it trembles", |lines| trembles(lines), 1, 300),
            ("some are lost", loses, 0, 400),
        ];
        for (name, road, jumps, holes) in roads {
            let mut lines: Vec<(f64, Said)> = sung.clone();
            for (at, _) in &mut lines {
                *at += 40.0;
            }
            road(&mut lines);
            let heard = hear(&lines, SECONDS, 1.0);
            let noticed = notice(compared(&VOICE), compared(&heard.voice));
            assert!(noticed.late.abs() < 20.0, "{cuts:?} {name}: {noticed:?}");
            assert!(noticed.holes <= holes, "{cuts:?} {name}: {noticed:?}");
            assert_eq!(noticed.noise, 0, "{cuts:?} {name}");
            assert!(heard.jumps <= jumps, "{cuts:?} {name}: {}", heard.jumps);
        }
    }
}

#[test]
fn a_voice_stays_in_its_place_for_a_long_time() {
    // The same song many times. The two devices of the singer don't count the same either.
    const TIMES: usize = 20;
    const LONG: usize = 17;
    let once: Vec<&Said> = SUNG.iter().collect();
    let first = once[0].0;
    for (speed, stretch) in [(1.0002, 1.0002), (0.9998, 1.0), (1.0002, 0.9998)] {
        let lines: Vec<Said> = (0..TIMES * LONG * 10)
            .map(|i| {
                let ms = (first + 100 * i as i64) as f64 * stretch;
                let (_, opus) = once[i % (LONG * 10)];
                (ms.round() as i64, opus.clone())
            })
            .collect();
        let heard = hear(&arrive(&lines), TIMES * LONG + 1, speed);
        assert!(heard.jumps == 0 && heard.faded <= 2, "{}", heard.faded);
        for time in [0, TIMES / 2, TIMES - 1] {
            let start = (time * LONG * RATE) as f64 * stretch;
            let there = &heard.voice[start as usize + 2 * RATE..];
            let (late, alike) = furthest(&VOICE[2 * RATE..16 * RATE], there);
            assert!(late.abs() < 20.0, "{speed} {stretch} at {time}: {late} ms");
            // They never breathe, so the voice has to move by 10 ms while they sing.
            assert!(alike > 0.6, "{speed} {stretch} at {time}: {alike}");
        }
        // It never gets behind nor runs out of voice.
        let minute = heard.late.len() - 6000;
        let (from, to) = heard.late[minute..]
            .iter()
            .fold((f64::MAX, 0.0_f64), |(from, to), (_, late)| {
                (from.min(*late), to.max(*late))
            });
        assert!(from > 560.0 && to < 680.0, "{from} {to}");
    }
}

#[test]
fn if_the_road_gets_longer_it_goes_back_once() {
    let mut lines = arrive(&SUNG);
    delay(&mut lines, |i| if i < 60 { 0.0 } else { 900.0 });
    let heard = hear(&lines, SECONDS, 1.0);
    assert_eq!(heard.jumps, 1);
    // Some of the voice is lost, and then it is all there again.
    let after = 9 * RATE..17 * RATE;
    let (late, alike) = furthest(&VOICE[after.clone()], &heard.voice[after]);
    assert!(late.abs() < 20.0 && alike > 0.95, "{late} ms, {alike}");
}

#[test]
fn a_singer_that_stops_and_goes_on_is_heard_again() {
    // Somebody whose connection is cut for four seconds, in the middle of the song.
    let mut lines = arrive(&SUNG);
    lines.retain(|(at, _)| !(6000.0..10_000.0).contains(at));
    let start = Start {
        after: None,
        length: 19 * RATE as i64,
    };
    let (mut follower, mut block) = (Follower::new(Slope(0), start).unwrap(), Vec::new());
    for (_, (ms, opus)) in lines.iter().take_while(|(at, _)| *at < 6000.0) {
        follower.take(Line::read(*ms, opus).unwrap());
        // It plays what it has as it comes.
        for _ in 0..10 {
            follower.next(&mut block).unwrap();
        }
    }
    let mut blocks = 0;
    let turn = loop {
        match follower.next(&mut block).unwrap() {
            Turn::Sounds { .. } => blocks += 1,
            turn => break turn,
        }
    };
    assert_eq!(turn, Turn::Waits);
    // What it had, and two seconds of music.
    assert!((230..=260).contains(&blocks), "{blocks}");
}

#[test]
fn a_road_that_trembles_takes_nothing_from_the_voice() {
    let mut lines = arrive(&SUNG);
    delay(&mut lines, |i| chance(i) * 300.0);
    let heard = hear(&lines, SECONDS, 1.0);
    assert_eq!(heard.jumps, 0);
    let noticed = notice(compared(&VOICE), compared(&heard.voice));
    assert!(noticed.holes == 0 && noticed.noise == 0, "{noticed:?}");

    // After a jump it is as far behind the voice as when it started.
    let then = SUNG.iter().filter(|(ms, _)| *ms >= 10_000);
    let sung: Vec<Said> = SUNG[..40].iter().chain(then.take(40)).cloned().collect();
    let heard = hear(&arrive_in_turn(&sung), SECONDS, 1.0);
    assert_eq!(heard.jumps, 1);
    // Each line arrives when its end is sung.
    let away = 40.0 * 100.0 - sung[40].0 as f64 - 100.0;
    let (_, late) = heard.late.iter().find(|(there, _)| *there > 9000).unwrap();
    let behind = late - away - (START / MS) as f64;
    assert!(behind.abs() <= 110.0, "{behind}");
}

#[test]
fn a_singer_that_goes_somewhere_else_is_followed_at_once() {
    // Without a pause, which can be lost on the road.
    for (from, to) in [(9000, 6000), (15_000, 3000), (9000, 8000), (4000, 12_000)] {
        let before = from - 3000..from;
        let first = SUNG.iter().filter(|(ms, _)| before.contains(ms));
        let then = SUNG.iter().filter(|(ms, _)| *ms >= to).take(30);
        let sung: Vec<Said> = first.chain(then).cloned().collect();
        let heard = hear(&arrive_in_turn(&sung), SECONDS, 1.0);
        assert_eq!(heard.jumps, 1, "{from} to {to}");
        // Its first three lines say that it is there, and what sounded until then was given.
        let mut steps = heard.late.windows(2);
        let went = steps.position(|pair| (pair[1].0 - pair[0].0).abs() > 100);
        assert!(
            (250..=350).contains(&went.unwrap()),
            "{from} to {to}: {went:?}"
        );
        let there = (to as usize + 1000) * MS as usize..(to as usize + 2500) * MS as usize;
        let (late, alike) = furthest(&VOICE[there.clone()], &heard.voice[there]);
        assert!(late.abs() < 20.0, "{from} to {to}: {late} ms");
        assert!(alike > 0.9, "{from} to {to}: {alike}");
    }
}

/// The lines of a program that hears, given each one at its time.
struct Hearing(Singing);

impl Hearing {
    fn start(args: &[&str]) -> Self {
        let mut all = vec!["--output", "silent"];
        all.extend(args);
        Self(Singing::with_song("hear", &all, &[]))
    }

    fn sound(&mut self, ms: i64, opus: &[String]) {
        self.0
            .order(&json!({ "do": "sound", "ms": ms, "opus": opus }));
    }

    /// Gives some lines in their time, and all that is said meanwhile.
    fn follow(&mut self, lines: &[Said]) -> Vec<(Instant, Value)> {
        let mut all = Vec::new();
        let start = Instant::now();
        for (i, (ms, opus)) in (0..).zip(lines) {
            self.sound(*ms, opus);
            let next = start + Duration::from_millis(100) * (i + 1);
            while let Ok(line) = self
                .0
                .said
                .recv_timeout(next.saturating_duration_since(Instant::now()))
            {
                all.push(line);
            }
        }
        all
    }

    /// The same, and all that is said until there is a line of a type.
    fn follow_until(&mut self, lines: &[Said], kind: &str) -> Vec<(Instant, Value)> {
        let mut all = self.follow(lines);
        let end = Instant::now() + LONG;
        while of(&all, kind).is_empty() {
            assert!(Instant::now() < end, "it does not say {kind}: {all:?}");
            self.0.order(&json!({ "do": "alive" }));
            all.extend(self.0.said.recv_timeout(Duration::from_millis(500)));
        }
        all
    }
}

fn of<'a>(lines: &'a [(Instant, Value)], kind: &str) -> Vec<&'a Value> {
    let lines = lines.iter().map(|(_, line)| line);
    lines.filter(|line| line["type"] == kind).collect()
}

/// The lines of the song from a place on.
fn from(ms: i64) -> &'static [Said] {
    let first = SUNG.iter().position(|(there, _)| *there >= ms).unwrap();
    &SUNG[first..]
}

#[test]
fn hears_from_when_there_is_enough_voice_to_the_end() {
    let mut hearing = Hearing::start(&["--shift", "500"]);
    let ready = hearing.0.wait("ready");
    // Its copy starts half a second later, so there is less of the song of the host.
    let length = ready["ms"].as_i64().unwrap();
    assert_eq!((ready["protocol"].as_i64(), length / 100), (Some(1), 185));

    let lines = from(3000);
    let start = Instant::now();
    let all = hearing.follow(&lines[..30]);
    let playing = of(&all, "playing");
    assert_eq!(playing.len(), 1, "{all:?}");
    let first = playing[0]["ms"].as_i64().unwrap();
    assert!((2990..3300).contains(&first), "{first}");
    assert_eq!(playing[0]["microphone"], false);
    let (when, _) = all.iter().find(|(_, l)| l["type"] == "playing").unwrap();
    let waited = when.duration_since(start).as_millis();
    assert!((480..1200).contains(&waited), "{waited}");
    let positions = of(&all, "position");
    assert!((17..=26).contains(&positions.len()), "{}", positions.len());
    let last = positions.last().unwrap()["ms"].as_i64().unwrap();
    // What it knows is until 6000.
    assert!((5000..5700).contains(&last), "{last}");
    assert!(all.iter().all(|(_, line)| line["type"] != "voice"));

    // The singer pauses, and goes on from somewhere else.
    hearing.0.order(&json!({ "do": "pause" }));
    let paused = hearing.0.wait("paused");
    assert_eq!(paused["why"], "asked");
    assert!((paused["ms"].as_i64().unwrap() - last).abs() < 400);
    hearing
        .0
        .order(&json!({ "do": "volume", "music": 0.2, "voice": 1 }));
    assert!(
        hearing
            .0
            .listen("position", Duration::from_millis(300))
            .is_empty()
    );
    let all = hearing.follow(&from(15_000)[..15]);
    let playing = of(&all, "playing");
    let place = playing[0]["ms"].as_i64().unwrap();
    assert!((14_990..15_300).contains(&place), "{place}");

    // And it leaves before the end.
    hearing.0.order(&json!({ "do": "end" }));
    let done = hearing.0.wait_for_the_end();
    assert_eq!(done, json!({ "type": "done", "ended": true }));
}

#[test]
fn after_the_end_the_song_is_heard_whole() {
    let mut hearing = Hearing::start(&[]);
    let length = hearing.0.wait("ready")["ms"].as_i64().unwrap();
    hearing.follow(from(16_500));
    hearing.0.order(&json!({ "do": "end" }));
    let mut last = 0;
    loop {
        hearing.0.order(&json!({ "do": "alive" }));
        let (_, line) = hearing.0.next();
        match line["type"].as_str().unwrap() {
            "position" => last = line["ms"].as_i64().unwrap(),
            "done" => break assert_eq!(line["ended"], true),
            _ => {}
        }
    }
    assert!(length - last < 200, "{last} of {length}");

    // With nothing to play there is nothing to wait for.
    let mut hearing = Hearing::start(&[]);
    hearing.0.wait("ready");
    hearing.0.order(&json!({ "do": "end" }));
    assert_eq!(
        hearing.0.end(),
        (json!({ "type": "done", "ended": true }), true)
    );
}

#[test]
fn without_a_voice_it_waits_until_it_comes_back() {
    let mut hearing = Hearing::start(&[]);
    hearing.0.wait("ready");
    let lines = from(3000);
    let all = hearing.follow(&lines[..12]);
    assert_eq!(of(&all, "playing").len(), 1);
    // ymd is there, but no voice comes. The music goes on for two seconds.
    let start = Instant::now();
    let paused = loop {
        hearing.0.order(&json!({ "do": "alive" }));
        let (_, line) = hearing.0.next();
        if line["type"] == "paused" {
            break line;
        }
        assert_eq!(line["type"], "position");
    };
    let waited = start.elapsed().as_millis();
    assert!((2200..3300).contains(&waited), "{waited}");
    assert_eq!(paused["why"], "waiting");
    let place = paused["ms"].as_i64().unwrap();
    assert!((5900..6700).contains(&place), "{place}");
    assert!(
        hearing
            .0
            .listen("position", Duration::from_millis(300))
            .is_empty()
    );

    // Who sings went on meanwhile.
    let all = hearing.follow(&from(9000)[..15]);
    let again = of(&all, "playing")[0]["ms"].as_i64().unwrap();
    assert!((8990..9500).contains(&again), "{again}");
}

#[test]
fn it_goes_on_from_where_it_waited() {
    let mut hearing = Hearing::start(&[]);
    hearing.0.wait("ready");
    let place = |all: &[(Instant, Value)], kind| of(all, kind)[0]["ms"].as_i64().unwrap();
    let all = hearing.follow_until(&from(3000)[..12], "paused");
    let waited = place(&all, "paused");
    // It was the road, and not the singer: the voice comes from a second before that. It gives no
    // more than what it needs to start.
    let all = hearing.follow_until(&from(waited - 1000)[..19], "playing");
    let again = place(&all, "playing");
    let near = waited - 20..waited + 250;
    assert!(near.contains(&again), "{again} after {waited}");
}

#[test]
fn however_many_times_the_voice_stops_it_waits_for_the_same() {
    let mut hearing = Hearing::start(&[]);
    hearing.0.wait("ready");
    // With 100 ms less than it needs it does not start.
    let all = hearing.follow_until(&from(2000)[..5], "paused");
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].1["why"], "waiting");
    // To wait for more each time would only leave it further behind.
    for i in 2..5 {
        let all = hearing.follow_until(&from(3000 * i)[..7], "paused");
        assert_eq!(of(&all, "playing").len(), 1, "{i}: {all:?}");
    }
}

#[test]
fn what_is_out_of_the_song_opens_nothing() {
    // This output does not open, so it would be told.
    let args = ["--output", "nothing", "--shift", "5000"];
    let mut hearing = Hearing(Singing::with_song("hear", &args, &[]));
    let length = hearing.0.wait("ready")["ms"].as_i64().unwrap();
    for ms in [length, length + 1, 18_000, 1_000_000, -100] {
        hearing.sound(ms, &[]);
    }
    hearing.0.order(&json!({ "do": "stop" }));
    let (_, line) = hearing.0.next();
    assert_eq!(line, json!({ "type": "done", "ended": false }));
}

#[test]
fn it_closes_alone_without_ymd() {
    let mut hearing = Hearing::start(&[]);
    hearing.0.wait("ready");
    hearing.follow(&from(3000)[..10]);
    let paused = hearing.0.wait("paused");
    assert_eq!(paused["why"], "silence");
    hearing.0.orders = None;
    let done = json!({ "type": "done", "ended": false });
    assert_eq!(hearing.0.end(), (done, true));
}

#[test]
fn an_output_that_does_not_open_is_told_once() {
    let args = ["--output", "nothing"];
    let mut hearing = Hearing(Singing::with_song("hear", &args, &[]));
    hearing.0.wait("ready");
    let all = hearing.follow(&from(3000)[..25]);
    let paused = json!({ "type": "paused", "ms": 0, "why": "output" });
    assert_eq!(of(&all, "paused"), [&paused]);
    assert_eq!(all.len(), 1);
}

#[test]
fn who_hears_can_not_open_a_microphone() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let args = ["--output", "silent"];
    let microphone: (&str, &Path) = ("--microphone-file", &microphone);
    let (error, well) = Singing::with_song("hear", &args, &[microphone]).end();
    assert_eq!((&error["kind"], well), (&json!("internal"), false));
    for order in [
        json!({ "do": "play", "microphone": true }),
        json!({ "do": "share", "on": true }),
    ] {
        let mut hearing = Hearing::start(&[]);
        hearing.0.wait("ready");
        hearing.0.order(&order);
        let (error, well) = hearing.0.end();
        assert_eq!((&error["kind"], well), (&json!("internal"), false));
    }
}

#[test]
fn a_rude_singer_does_not_break_it() {
    let mut hearing = Hearing::start(&[]);
    hearing.0.wait("ready");
    let strange: [(i64, Vec<String>); 12] = [
        (-1, vec![]),
        (i64::MIN, vec!["AAAA".into(); 5]),
        (i64::MAX, vec!["AAAA".into(); 5]),
        (99_999_999, vec!["AAAA".into(); 5]),
        (18_999, vec!["AAAA".into(); 5]),
        (0, vec![String::new(); 1200]),
        (0, vec!["/".repeat(3900)]),
        (100, vec!["////".into(); 5]),
        (100, vec!["not base64 ñ".into(); 5]),
        (200, vec!["AAAA".into(); 400]),
        (5000, vec!["/38A".into(), "A".into()]),
        (0, vec!["eHh4".into(); 5]),
    ];
    for i in 0..3000 {
        let (ms, opus) = &strange[i % strange.len()];
        hearing.sound(*ms, opus);
    }
    // One line that never seems to end.
    let orders = hearing.0.orders.as_mut().unwrap();
    writeln!(
        orders,
        "{{\"do\":\"sound\",\"opus\":[\"{}",
        "A".repeat(200_000)
    )
    .unwrap();
    for (ms, opus) in [
        ("1e30", "[]"),
        ("99999999999999999999", "[]"),
        ("12300.5", "[]"),
        ("100", "[1]"),
        ("100", "null"),
        ("100", "[],\"more\":1"),
    ] {
        writeln!(orders, "{{\"do\":\"sound\",\"ms\":{ms},\"opus\":{opus}}}").unwrap();
    }
    hearing.0.order(&json!({ "do": "pause" }));
    while hearing
        .0
        .said
        .recv_timeout(Duration::from_millis(500))
        .is_ok()
    {}

    // And it still hears who sings well.
    let all = hearing.follow(&from(3000)[..15]);
    let place = of(&all, "playing")[0]["ms"].as_i64().unwrap();
    assert!((2990..3300).contains(&place), "{place}");
}

/// Lines that arrive one after another, wherever they are from.
fn arrive_in_turn(lines: &[Said]) -> Vec<(f64, Said)> {
    let times = (0..).map(|i| f64::from(i) * 100.0);
    times.zip(lines.iter().cloned()).collect()
}

/// The sound of some lines, one after another.
fn sound(lines: &[Said]) -> Vec<f32> {
    let mut unpacker = Unpacker::new().unwrap();
    let mut sound = Vec::new();
    for (_, opus) in lines {
        for packet in opus {
            let packet = Packet::read(packet).unwrap();
            sound.extend(unpacker.sound(&packet).unwrap().unwrap());
        }
        sound.resize(sound.len() + (5 - opus.len()) * STEP, 0.0);
    }
    sound
}

fn loud(sound: &[f32]) -> f32 {
    (sound.iter().map(|s| s * s).sum::<f32>() / sound.len().max(1) as f32).sqrt()
}

#[test]
fn a_line_every_100_ms_says_the_place_and_the_voice() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let lines = sing(&microphone, &["--share", "1"], 0, 18);
    let lines: Vec<Said> = lines.iter().map(|(_, line)| said(line)).collect();
    // In a busy computer the last ones don't get here in time.
    assert!(lines.last().unwrap().0 > 16_500, "{:?}", lines.last());
    for pair in lines.windows(2) {
        let step = pair[1].0 - pair[0].0;
        assert!((0..150).contains(&step), "{step}");
    }
    // Each one has all of the voice, and in its place.
    let mut there = vec![0.0; 20 * RATE];
    for ((ms, _), sound) in lines.iter().zip(sound(&lines).chunks(5 * STEP)) {
        let place = (*ms * MS) as usize;
        there[place..place + sound.len()].copy_from_slice(sound);
    }
    let noticed = notice(&VOICE[2 * RATE..16 * RATE], &there[2 * RATE..16 * RATE]);
    assert!(noticed.late.abs() < 20.0, "{noticed:?}");
    assert!(noticed.holes <= 50 && noticed.noise <= 50, "{noticed:?}");
    // Before the first phrase nobody sings.
    let silent = lines.iter().take_while(|(ms, _)| *ms < 1800);
    assert!(silent.clone().count() > 15);
    assert!(silent.clone().all(|(_, opus)| opus.is_empty()));
    let sung = lines
        .iter()
        .filter(|(ms, opus)| *ms > 2000 && !opus.is_empty());
    assert!(sung.clone().all(|(_, opus)| opus.len() == 5));
    // The start of the first word is there: its consonant is noise.
    let first = lines.iter().position(|(_, opus)| !opus.is_empty()).unwrap();
    let start = lines[first].0;
    let word = sound(&lines[first..first + 5]);
    let from = ((2000 - start) * MS) as usize;
    let word = loud(&word[from..from + 960]);
    let wanted = loud(&VOICE[2 * RATE..2 * RATE + 960]);
    assert!(word > wanted * 0.7, "{word} of {wanted}");

    let bytes: usize = sung
        .clone()
        .flat_map(|(_, opus)| opus)
        .map(|t| t.len() * 3 / 4)
        .sum();
    let text: usize = sung
        .clone()
        .map(|line| json!(line).to_string().len() + 20)
        .sum();
    let bits = |bytes: usize| bytes * 80 / sung.clone().count();
    assert!((15_000..26_000).contains(&bits(bytes)), "{}", bits(bytes));
    assert!(bits(text) < 45_000, "{}", bits(text));
}

#[test]
fn the_voice_stops_at_once() {
    stops_at_once("0");
}

#[test]
fn the_voice_stops_at_once_without_the_noise_too() {
    stops_at_once("1");
}

fn stops_at_once(clean: &str) {
    // Each part of the song has a note of its own, so it is known when each sound was sung.
    let tone = |i: usize| {
        let time = i as f32 / song::RATE as f32;
        let hertz = [220.0, 330.0, 440.0][((time - 1.0) / 2.0).clamp(0.0, 2.0) as usize];
        (std::f32::consts::TAU * hertz * time).sin() * 0.3
    };
    let folder = Folder::new();
    let sung: Vec<f32> = (0..8 * song::RATE).map(tone).collect();
    let microphone = voice(&folder, &sung);
    let mut singing = Singing::sing(
        Some(&microphone),
        &["--share", "1", "--music", "0", "--clean", clean],
    );
    singing.play(true);
    let before = singing.listen("sound", Duration::from_millis(2500));
    assert_eq!(said(&before.last().unwrap().1).1.len(), 5);

    singing.order(&json!({ "do": "share", "on": false }));
    let cut = Instant::now();
    let muted = singing.listen("sound", Duration::from_millis(2800));
    // At most one that was already said when the order arrived. A computer can be so busy that all
    // the lines come late: then this one can too.
    let waits = |lines: &[(Instant, Value)]| {
        let pairs = lines.windows(2).map(|pair| pair[1].0 - pair[0].0);
        pairs.max().unwrap()
    };
    let late = waits(&before).max(waits(&muted));
    let voiced: Vec<bool> = muted
        .iter()
        .map(|(_, line)| line["opus"] != json!([]))
        .collect();
    let last = voiced.iter().filter(|voiced| **voiced).count();
    assert!(voiced[last..].iter().all(|voiced| !voiced), "{voiced:?}");
    let allowed = late.as_millis() as usize / 100;
    assert!(last <= allowed.max(1), "{last} in {late:?}");
    assert!(last == 0 || muted[last - 1].0 < cut + late);
    assert!(muted.len() > 24);
    // The points go on.
    assert!(
        !singing
            .listen("voice", Duration::from_millis(200))
            .is_empty()
    );

    singing.order(&json!({ "do": "share", "on": true }));
    let after = singing.listen("sound", Duration::from_millis(1500));
    let after: Vec<Said> = after.iter().map(|(_, line)| said(line)).collect();
    let heard = sound(&after);
    let power = |hertz: f32| {
        let (mut a, mut b) = (0.0, 0.0);
        for (i, sample) in heard.iter().enumerate() {
            let turn = std::f32::consts::TAU * hertz * i as f32 / RATE as f32;
            (a, b) = (a + sample * turn.sin(), b + sample * turn.cos());
        }
        2.0 * a.hypot(b) / heard.len() as f32
    };
    assert!(power(440.0) > 0.15, "{}", power(440.0));
    for muted in [220.0, 330.0] {
        assert!(power(muted) < 0.003, "{muted}: {}", power(muted));
    }
}

#[test]
fn who_is_silent_next_to_the_speakers_sends_nothing() {
    // The music gets into the microphone ten decibels lower, with somebody or alone.
    let folder = Folder::new();
    let music = MARTINILLO.music();
    let sung = MARTINILLO.voice(0.0);
    let both = |loud: f32| -> Vec<f32> {
        let voice = sung.iter().map(|sample| sample * loud);
        voice.zip(&music).map(|(v, m)| v + m * 0.3).collect()
    };
    let alone = folder.file("alone.pcm", &song::pcm(&both(0.0)));
    let singer = folder.file("singer.pcm", &song::pcm(&both(1.0)));
    let args = ["--share", "1", "--music", "1"];
    let hears = |microphone: &Path| {
        let lines = sing(microphone, &args, 0, 7);
        let lines: Vec<Said> = lines.iter().map(|(_, line)| said(line)).collect();
        sound(&lines)
    };
    let (alone, singer) = std::thread::scope(|scope| {
        let alone = scope.spawn(|| hears(&alone));
        let singer = hears(&singer);
        (alone.join().unwrap(), singer)
    });
    assert!(alone.len() > 6 * RATE);
    // Under -60 decibels, and what is in the microphone is at -28.
    assert!(loud(&alone) < 0.001, "{}", loud(&alone));
    let wanted = loud(&VOICE[3 * RATE..6 * RATE]);
    let singer = loud(&singer[3 * RATE..6 * RATE]);
    assert!(singer > wanted * 0.8, "{singer} of {wanted}");
}

#[test]
fn who_is_silent_next_to_a_fan_sends_nothing() {
    let mut chance = 5_u32;
    let air = (0..18 * song::RATE).map(|_| {
        chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((chance >> 16) as f32 / 32_768.0 - 1.0) * 0.05
    });
    let air: Vec<f32> = air.collect();
    let sung = MARTINILLO.voice(0.0);
    let both: Vec<f32> = sung
        .iter()
        .zip(&air)
        .map(|(voice, air)| voice + air)
        .collect();
    let folder = Folder::new();
    let alone = folder.file("alone.pcm", &song::pcm(&air));
    let singer = folder.file("singer.pcm", &song::pcm(&both));
    let args = ["--share", "1", "--clean", "1"];
    let hears = |microphone: &Path| {
        let lines = sing(microphone, &args, 0, 7);
        let lines: Vec<Said> = lines.iter().map(|(_, line)| said(line)).collect();
        sound(&lines)
    };
    let (alone, singer) = std::thread::scope(|scope| {
        let alone = scope.spawn(|| hears(&alone));
        let singer = hears(&singer);
        (alone.join().unwrap(), singer)
    });
    assert!(alone.len() > 6 * RATE);
    assert_eq!(loud(&alone), 0.0);
    // The first phrase is heard as it was sung, and the start of its first word too.
    for (from, to) in [(2000, 2060), (2000, 6000)] {
        let part = from as usize * RATE / 1000..to as usize * RATE / 1000;
        let (heard, wanted) = (loud(&singer[part.clone()]), loud(&VOICE[part]));
        assert!(heard > wanted * 0.6, "{heard} of {wanted} from {from}");
    }
}

#[test]
fn without_its_argument_nothing_is_shared() {
    let folder = Folder::new();
    let microphone = voice(&folder, &MARTINILLO.voice(0.0));
    let mut singing = Singing::sing(Some(&microphone), &[]);
    singing.order(&json!({ "do": "seek", "ms": 3000 }));
    singing.play(true);
    assert!(singing.listen("sound", Duration::from_secs(1)).is_empty());
    singing.order(&json!({ "do": "share", "on": true }));
    let (error, well) = singing.end();
    assert_eq!((&error["kind"], well), (&json!("internal"), false));

    // With it, and with nobody to hear, there is still a place.
    let mut singing = Singing::sing(None, &["--share", "1"]);
    singing.play(false);
    let lines = singing.listen("sound", Duration::from_secs(1));
    assert!((6..=9).contains(&lines.len()), "{}", lines.len());
    assert!(lines.iter().all(|(_, line)| line["opus"] == json!([])));
    // And in pause there is nothing.
    singing.order(&json!({ "do": "pause" }));
    singing.wait("paused");
    assert!(
        singing
            .listen("sound", Duration::from_millis(400))
            .is_empty()
    );
}
