//! A sound in another key at the same speed. It is made longer or shorter without moving its
//! notes, and then read faster or slower, which moves them and gives it back its length.
//!
//! To make it longer, moments of it are taken at one distance and left at another, each one over
//! the one before. A tone has to go on where the last moment left it, or both would cancel out:
//! each peak turns as much as it turned in the sound itself in that time, and what is around it
//! turns with it, so that it keeps its shape. Both sides turn the same, so they stay together.
//!
//! A blow has no tone to follow. It is always the middle of a moment, and that moment is left
//! exactly where it has to be heard, so it stays whole and does not get early or late.

use crate::blows::{Blows, SETTLED};
use crate::fft::{Transform, Wave, window};
use crate::key::Key;
use crate::pcm::Frame;
use crate::reel::Reel;
use crate::resample::{AROUND, Between};

/// The samples of a moment, and those between two of them once it is longer or shorter.
pub const SIZE: usize = 4096;
const HALF: i64 = SIZE as i64 / 2;
const HOP: i64 = 1024;
/// The samples in which a moment is over before the next blow.
const EDGE: i64 = 64;
/// The samples after its middle that a moment needs, so that no blow in it can still move.
const AHEAD: i64 = HALF + EDGE + SETTLED;
/// A tone is new in a blow if it is so many times louder than before it, as power.
const NEW: f32 = 2.0;
/// Less of the windows than this is an edge of the sound, where dividing would make a noise.
const LEAST: f32 = 0.1;
/// It does not turn.
const STILL: Wave = [1.0, 0.0];

pub struct Shifter {
    ratio: f64,
    /// What came in, and its blows.
    sound: Reel<2>,
    blows: Blows,
    transform: Transform,
    window: Vec<f32>,
    /// The tones of the last moment, as it was left, and where that was.
    left: Vec<Wave>,
    last: Option<i64>,
    /// Kept only to use their memory again.
    now: Vec<Wave>,
    before: Vec<Wave>,
    old: Vec<Wave>,
    work: Vec<Wave>,
    loud: Vec<f32>,
    peaks: Vec<usize>,
    turns: Vec<Wave>,
    /// What is made and the next moments still go over: both sides, and how much of the windows
    /// is in them.
    over: Vec<[f32; 3]>,
    /// What is made and whole.
    long: Reel<2>,
    between: Between,
    /// The next sample that goes out, and the one after the last.
    next: i64,
    end: Option<i64>,
}

fn times(a: Wave, b: Wave) -> Wave {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

fn back([re, im]: Wave) -> Wave {
    [re, -im]
}

fn power([re, im]: Wave) -> f32 {
    re * re + im * im
}

/// A tone of both sides, which is seen in two places: one for each way to turn.
fn pair(tones: &[Wave], i: usize) -> [Wave; 2] {
    [i, (SIZE - i) % SIZE].map(|i| tones.get(i).copied().unwrap_or_default())
}

fn loud(tones: &[Wave], i: usize) -> f32 {
    pair(tones, i).map(power).iter().sum()
}

/// How much a tone turned from one moment to another. The louder side counts more.
fn since([before, mirror]: [Wave; 2], [now, now_mirror]: [Wave; 2]) -> Wave {
    let (a, b) = (times(now, back(before)), times(back(now_mirror), mirror));
    let turn = [a[0] + b[0], a[1] + b[1]];
    let long = power(turn).sqrt();
    if long > f32::MIN_POSITIVE {
        turn.map(|part| part / long)
    } else {
        STILL
    }
}

/// How much of each sample of a moment is kept when it is over so many samples after its middle.
fn kept(cut: Option<i64>) -> impl Iterator<Item = f32> {
    let cut = cut.map_or(i64::MAX, |cut| cut + HALF);
    (0..SIZE as i64).map(move |i| (cut - i).clamp(0, EDGE) as f32 / EDGE as f32)
}

impl Shifter {
    pub fn new(key: Key) -> Self {
        let ratio = key.ratio();
        Self {
            ratio,
            sound: Reel::new(0),
            blows: Blows::default(),
            transform: Transform::new(SIZE),
            window: window(SIZE),
            left: vec![[0.0; 2]; SIZE],
            last: None,
            now: Vec::new(),
            before: Vec::new(),
            old: Vec::new(),
            work: Vec::new(),
            loud: Vec::new(),
            peaks: Vec::new(),
            turns: Vec::new(),
            over: vec![[0.0; 3]; SIZE],
            long: Reel::new(-HALF),
            between: Between::faster(ratio),
            next: 0,
            end: None,
        }
    }

    /// Takes the next samples, and leaves in `out` those that are ready. Each one that comes out
    /// is of the same moment as the one that went in with its number.
    pub fn push(&mut self, sound: &[Frame], out: &mut Vec<Frame>) {
        self.sound.add(sound.iter().copied());
        self.blows.look(sound);
        while self.step() {}
        self.read(out);
    }

    /// Leaves in `out` what was waiting for more sound. In all, as many as went in.
    pub fn finish(&mut self, out: &mut Vec<Frame>) {
        self.end.get_or_insert(self.sound.end());
        self.push(&vec![[0.0; 2]; 3 * SIZE], out);
    }

    /// Makes the next moment, if all of its sound is there.
    fn step(&mut self) -> bool {
        let at = self.last.map_or(0, |last| last + HOP);
        let usual = self.short(at);
        if usual + AHEAD > self.blows.looked() {
            return false;
        }
        let after = self.last.map_or(i64::MIN, |last| self.short(last));
        let blow = self.blows.take(after, usual);
        let (middle, place) = match blow {
            Some(blow) => (blow, ((blow as f64 * self.ratio).round() as i64).min(at)),
            None => (usual, at),
        };
        // It always goes forward.
        let place = self.last.map_or(place, |last| place.max(last + 1));
        let cut = self.blows.after(middle);
        self.look(middle, cut);
        std::mem::swap(&mut self.now, &mut self.work);
        // The same sound just before, as far from it as the last moment is: how much each tone
        // turns in that time is seen, and not guessed.
        self.look(middle - self.last.map_or(HOP, |last| place - last), None);
        std::mem::swap(&mut self.before, &mut self.work);
        if blow.is_some() {
            // What there was before the blow, with nothing of it.
            self.look(middle - HALF, None);
            std::mem::swap(&mut self.old, &mut self.work);
        }
        self.turn(blow.is_some());
        self.leave(place, cut.map(|cut| cut - middle));
        self.last = Some(place);
        self.sound.forget(middle - HALF - 2 * HOP);
        true
    }

    /// The place of the sound that goes at one of the longer one.
    fn short(&self, place: i64) -> i64 {
        (place as f64 / self.ratio).round() as i64
    }

    /// Leaves in `work` the tones around a place. The left side is one part of each number and the
    /// right one is the other, so both are done at once. After `cut` there is silence.
    fn look(&mut self, middle: i64, cut: Option<i64>) {
        let first = middle - HALF;
        let sound = self.sound.from(first).zip(&self.window);
        let seen = sound.zip(kept(cut.map(|cut| cut - middle)));
        let seen = seen.map(|((sample, window), kept)| sample.map(|side| side * window * kept));
        self.transform.run(seen, &mut self.work);
    }

    /// Finds the tones of `now` that are louder than those next to them.
    fn find_peaks(&mut self) {
        let count = SIZE / 2 + 1;
        self.loud.clear();
        self.loud.extend((0..count).map(|i| loud(&self.now, i)));
        self.peaks.clear();
        self.peaks.extend((0..count).filter(|i| {
            let around = i.saturating_sub(2)..(i + 3).min(count);
            let around = self.loud.get(around).unwrap_or_default();
            let here = self.loud.get(*i);
            here.is_some_and(|here| around.iter().all(|other| other <= here))
        }));
    }

    /// Turns the tones of `now` to go on from those of the last moment.
    fn turn(&mut self, blow: bool) {
        self.find_peaks();
        // What is between two peaks goes with the nearest one.
        let halfway = |two: &[usize]| two.iter().sum::<usize>() / 2 + 1;
        let ends = self.peaks.windows(2).map(halfway).chain([SIZE / 2 + 1]);
        self.turns.clear();
        for (peak, end) in self.peaks.iter().zip(ends) {
            // What a blow brings starts again, and what was already there goes on.
            let is_new = self.last.is_none()
                || blow && loud(&self.now, *peak) > NEW * loud(&self.old, *peak);
            let turn = if is_new {
                STILL
            } else {
                since(pair(&self.before, *peak), pair(&self.left, *peak))
            };
            self.turns.resize(end, turn);
        }
        self.turns.resize(SIZE / 2 + 1, STILL);
        let (low, high) = self.now.split_at_mut(SIZE / 2);
        let pairs = low.iter_mut().skip(1).zip(high.iter_mut().rev());
        for ((tone, mirror), turn) in pairs.zip(self.turns.iter().skip(1)) {
            *tone = times(*tone, *turn);
            *mirror = times(*mirror, back(*turn));
        }
    }

    /// Leaves the sound of `now` around a place, over the moments before it.
    fn leave(&mut self, place: i64, cut: Option<i64>) {
        // No other moment gets before the start of this one.
        let whole = usize::try_from(place - HALF - self.long.end()).unwrap_or(0);
        let whole = self
            .over
            .drain(..whole.min(SIZE))
            .map(|[left, right, windows]| {
                let share = 1.0 / windows.max(LEAST);
                [left * share, right * share]
            });
        self.long.add(whole);
        self.over.resize(SIZE, [0.0; 3]);
        // The way back is the same one with the numbers turned around.
        self.transform
            .run(self.now.iter().copied().map(back), &mut self.work);
        let made = self.work.iter().zip(&self.window).zip(kept(cut));
        for ([left, right, windows], ((sample, window), kept)) in self.over.iter_mut().zip(made) {
            let share = window / SIZE as f32;
            *left += sample[0] * share;
            *right -= sample[1] * share;
            *windows += window * window * kept;
        }
        std::mem::swap(&mut self.left, &mut self.now);
    }

    /// Reads what is whole at another speed.
    fn read(&mut self, out: &mut Vec<Frame>) {
        let end = self.end.unwrap_or(i64::MAX);
        let near = AROUND as i64;
        while self.next < end {
            let place = self.next as f64 * self.ratio;
            let middle = place as i64;
            if middle + near >= self.long.end() {
                break;
            }
            out.push(self.long.sum(middle + 1 - near, self.between.at(place)));
            self.next += 1;
        }
        self.long
            .forget((self.next as f64 * self.ratio) as i64 + 1 - near);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracks::RATE;
    use crate::tracks::tests::{play, track};
    use std::f64::consts::TAU;

    const SECOND: usize = RATE as usize;

    /// Each one with its hertz and how loud it is.
    type Tones = Vec<(f64, f64)>;

    fn keys(semitones: impl IntoIterator<Item = i64>) -> impl Iterator<Item = Key> {
        semitones
            .into_iter()
            .map(|semitones| Key::try_from(semitones).unwrap())
    }

    fn moved_in(key: Key, sound: &[Frame], piece: usize) -> Vec<Frame> {
        let (mut shifter, mut out) = (Shifter::new(key), Vec::new());
        for piece in sound.chunks(piece) {
            shifter.push(piece, &mut out);
        }
        shifter.finish(&mut out);
        assert_eq!(out.len(), sound.len());
        out
    }

    /// As the song comes: a packet after another.
    fn moved(key: Key, sound: &[Frame]) -> Vec<Frame> {
        moved_in(key, sound, 960)
    }

    /// Tones of so many hertz, each one that loud, the same on both sides.
    fn tones(tones: &[(f64, f64)], count: usize) -> Vec<Frame> {
        let sample = |i: usize| {
            let time = i as f64 / f64::from(RATE);
            let tones = tones
                .iter()
                .map(|(hertz, loud)| loud * (TAU * hertz * time).sin());
            [tones.sum::<f64>() as f32; 2]
        };
        (0..count).map(sample).collect()
    }

    struct Noise(u32);

    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 16) as f32 / 32_768.0 - 1.0
        }
    }

    /// How loud a side is, as power.
    fn power(sound: &[Frame], side: usize) -> f32 {
        let sum: f32 = sound.iter().map(|frame| frame[side] * frame[side]).sum();
        sum / sound.len() as f32
    }

    /// How far it is from a tone, in cents: how much it turns more or less than it from one tenth
    /// of a second to the next, all of them together and the one that differs most.
    fn cents(sound: &[Frame], hertz: f64) -> (f64, f64) {
        const LONG: usize = SECOND / 5;
        const STEP: usize = SECOND / 20;
        let turn = TAU * hertz / f64::from(RATE);
        let phase = |start: usize| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, [left, _]) in sound[start..start + LONG].iter().enumerate() {
                let window = 0.5 - 0.5 * (TAU * i as f64 / LONG as f64).cos();
                let (sin, cos) = (turn * (start + i) as f64).sin_cos();
                re += f64::from(*left) * window * cos;
                im -= f64::from(*left) * window * sin;
            }
            im.atan2(re)
        };
        let phases: Vec<f64> = (0..=sound.len() - LONG).step_by(STEP).map(phase).collect();
        let cents = |turned: f64| 1200.0 * (1.0 + turned / STEP as f64 / turn).log2();
        let half = TAU / 2.0;
        let turned = phases
            .windows(2)
            .map(|two| (two[1] - two[0] + half).rem_euclid(TAU) - half);
        let turned: Vec<f64> = turned.collect();
        let all = cents(turned.iter().sum::<f64>() / turned.len() as f64);
        let worst = turned.iter().map(|turned| cents(*turned).abs());
        (all.abs(), worst.fold(0.0, f64::max))
    }

    fn hertz(note: f64) -> f64 {
        440.0 * ((note - 69.0) / 12.0).exp2()
    }

    #[test]
    fn each_note_is_the_one_that_it_has_to_be() {
        // Tones alone, a chord, and voices: what is heard as their note is the lowest of them.
        let alone = [55.0, 73.4, 110.0, 220.0, 440.0, 880.0, 1760.0, 3520.0];
        let mut sounds: Vec<(Tones, Vec<f64>)> = alone
            .iter()
            .map(|hertz| (vec![(*hertz, 0.5)], vec![*hertz]))
            .collect();
        let chord = [57.0, 61.0, 64.0].map(hertz);
        sounds.push((chord.map(|hertz| (hertz, 0.2)).to_vec(), chord.to_vec()));
        for note in [33.0, 45.0, 57.0, 69.0] {
            let one = |h: i32| (hertz(note) * f64::from(h), 0.2 / f64::from(h));
            let under = |tone: &(f64, f64)| tone.0 < 12_000.0;
            let voice = (1..30).map(one).take_while(under).collect();
            sounds.push((voice, vec![hertz(note)]));
        }
        std::thread::scope(|scope| {
            for key in keys((-6..=6).filter(|key| *key != 0)) {
                let sounds = &sounds;
                scope.spawn(move || {
                    for (sound, wanted) in sounds {
                        let out = moved(key, &tones(sound, SECOND));
                        for hertz in wanted {
                            let hertz = hertz * key.ratio();
                            let inside = &out[SECOND / 10..SECOND * 9 / 10];
                            let (all, worst) = cents(inside, hertz);
                            // Three cents are what is asked, and it is far from them.
                            assert!(all < 0.5 && worst < 3.0, "{key:?} {hertz}: {all} {worst}");
                        }
                    }
                });
            }
        });
    }

    #[test]
    fn a_tone_is_as_loud_as_it_was() {
        for key in keys([-6, -1, 1, 6]) {
            let sound = tones(&[(220.0, 0.3), (1000.0, 0.1)], SECOND);
            let (before, after) = (power(&sound, 0), power(&moved(key, &sound), 0));
            assert!(
                (after / before - 1.0).abs() < 0.05,
                "{key:?}: {after} {before}"
            );
        }
    }

    /// Blows of noise, never at the same distance, over some music or alone, as a track has them.
    fn blows(name: &str, music: f64) -> (Vec<Frame>, Vec<usize>) {
        let bed = [(110.0, music), (220.0, music), (277.2, music)];
        let (mut sound, mut noise) = (tones(&bed, 20 * SECOND), Noise(7));
        let (mut places, mut place) = (Vec::new(), SECOND / 2);
        while place + SECOND < sound.len() {
            for (i, frame) in sound[place..place + 5760].iter_mut().enumerate() {
                let sample = noise.next() * (-(i as f32) / 960.0).exp() * 0.5;
                *frame = frame.map(|side| side + sample);
            }
            places.push(place);
            place += SECOND * 9 / 20 + ((noise.next() + 1.0) * 3000.0) as usize;
        }
        let mut sound = play(&track(name, &sound), 0);
        sound.truncate(20 * SECOND);
        (sound, places)
    }

    /// When a blow near a place gets to half of its strength, in milliseconds. The high tones are
    /// those that show it.
    fn when(sound: &[Frame], place: usize) -> f64 {
        let near = &sound[place - 2400..place + 4800];
        let steps: Vec<f32> = near.windows(2).map(|two| two[1][0] - two[0][0]).collect();
        let loud = |piece: &[f32]| (piece.iter().map(|s| s * s).sum::<f32>()).sqrt();
        let loud: Vec<f32> = steps.windows(24).map(loud).collect();
        let smooth: Vec<f32> = loud.windows(96).map(|piece| piece.iter().sum()).collect();
        let most = smooth.iter().copied().fold(0.0, f32::max);
        let place = smooth.iter().position(|loud| *loud > most / 2.0).unwrap();
        place as f64 / 48.0
    }

    #[test]
    fn the_blows_stay_in_their_place() {
        for (name, music) in [("blows", 0.0), ("band", 0.05)] {
            let (sound, places) = blows(name, music);
            for key in keys([-6, -3, -1, 1, 3, 6]) {
                let out = moved(key, &sound);
                let late = |place: &usize| when(&out, *place) - when(&sound, *place);
                let late: Vec<f64> = places.iter().map(late).collect();
                let worst = late.iter().map(|late| late.abs()).fold(0.0, f64::max);
                assert!(worst < 5.0, "{name} {key:?}: {worst} ms");
                // They don't get later and later.
                let (first, second) = late.split_at(late.len() / 2);
                let mean = |late: &[f64]| late.iter().sum::<f64>() / late.len() as f64;
                let drift = mean(second) - mean(first);
                assert!(drift.abs() < 0.5, "{name} {key:?}: {drift} ms");
            }
        }
    }

    #[test]
    fn the_blows_are_not_lost_among_the_rest() {
        let (sound, places) = blows("strong", 0.0);
        let strength = |sound: &[Frame]| -> f32 {
            let first = places.iter().map(|place| &sound[*place..place + 480]);
            first.map(|piece| power(piece, 0)).sum()
        };
        for (key, least) in keys([-6, -1, 1, 6]).zip([-3.0, -0.5, -0.5, -3.5]) {
            let decibels = 10.0 * (strength(&moved(key, &sound)) / strength(&sound)).log10();
            assert!((least..1.0).contains(&decibels), "{key:?}: {decibels}");
        }
    }

    #[test]
    fn both_sides_stay_together() {
        for key in keys([-6, 3]) {
            // The same on both sides is the same in the end, to the last bit.
            let same: Vec<Frame> = tones(&[(220.0, 0.3), (330.0, 0.2)], SECOND);
            let out = moved(key, &same);
            assert!(out.iter().all(|[left, right]| (left - right).abs() < 1e-5));
            // One against the other is what the voice leaves when it is taken out of the middle.
            let against: Vec<Frame> = same.iter().map(|[left, _]| [*left, -left]).collect();
            let out = moved(key, &against);
            assert!(out.iter().all(|[left, right]| (left + right).abs() < 1e-5));
            let inside = &out[SECOND / 10..SECOND * 9 / 10];
            let (all, worst) = cents(inside, 220.0 * key.ratio());
            assert!(all < 0.5 && worst < 3.0, "{key:?}: {all} {worst}");
            // And what is only on one side stays there.
            let left: Vec<Frame> = same.iter().map(|[left, _]| [*left, 0.0]).collect();
            let out = moved(key, &left);
            assert!(power(&out, 1) < 1e-9, "{}", power(&out, 1));
            assert!((power(&out, 0) / power(&left, 0) - 1.0).abs() < 0.05);
        }
    }

    #[test]
    fn a_song_of_any_length_keeps_it() {
        let mut noise = Noise(1);
        let loud: Vec<Frame> = (0..3 * SIZE)
            .map(|_| [noise.next(), noise.next()])
            .collect();
        for key in keys([-6, 1, 6]) {
            for count in [0, 1, 100, 960, SIZE - 1, SIZE, 2 * SIZE + 7, 3 * SIZE] {
                let out = moved(key, &loud[..count]);
                assert!(out.as_flattened().iter().all(|sample| sample.is_finite()));
                assert!(count < SIZE || power(&out, 0) > 0.1, "{key:?} {count}");
            }
            // It does not matter how it comes.
            let whole = moved(key, &loud);
            assert_eq!(moved_in(key, &loud, 7), whole);
            assert_eq!(moved_in(key, &loud, loud.len()), whole);
        }
    }

    #[test]
    fn silence_is_silence() {
        for key in keys([-6, 6]) {
            let out = moved(key, &vec![[0.0; 2]; SECOND]);
            assert!(out.iter().all(|frame| *frame == [0.0; 2]));
        }
    }

    #[test]
    fn what_is_not_a_number_does_not_stop_it() {
        // No track gives it, and if one did the song would go on.
        let mut sound = tones(&[(220.0, 0.3)], SECOND);
        for (place, wrong) in [(9000, f32::NAN), (9500, f32::INFINITY), (9501, -f32::MAX)] {
            sound[place] = [wrong; 2];
        }
        for key in keys([-6, 6]) {
            let out = moved(key, &sound);
            let after = &out[SECOND / 2..SECOND * 9 / 10];
            assert!((power(after, 0) / 0.045 - 1.0).abs() < 0.05, "{key:?}");
        }
    }

    #[test]
    fn it_does_not_keep_the_song() {
        let (sound, _) = blows("long", 0.05);
        for key in keys([-6, 6]) {
            let (mut shifter, mut out) = (Shifter::new(key), Vec::new());
            let mut most = 0;
            for piece in sound.chunks(960) {
                out.clear();
                shifter.push(piece, &mut out);
                most = most.max(shifter.sound.kept() + shifter.long.kept());
            }
            assert!(most < 5 * SIZE, "{key:?}: {most}");
            assert_eq!(shifter.over.len(), SIZE);
        }
    }

    #[test]
    fn the_first_sound_comes_soon() {
        // What has to be there before it is far less than the half second that the player keeps.
        for key in keys([-6, 1, 6]) {
            let (mut shifter, mut out, mut given) = (Shifter::new(key), Vec::new(), 0);
            while out.is_empty() {
                shifter.push(&[[0.1; 2]; 48], &mut out);
                given += 48;
            }
            assert!(given < SECOND / 5, "{key:?}: {given}");
        }
    }
}
