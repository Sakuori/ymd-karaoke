//! The points. Pure arithmetic with no sound inside, so that it can be tested with nobody
//! singing. The program does not use it: it is here to be tested with it, and it belongs to
//! `ymd-core`.
//!
//! A song has 10 000 points: 9000 for its words, each one for as long as it lasts, and 1000 for
//! the phrases that are whole. The octave does not matter. A word without a clear note only asks
//! for a voice to be heard, and as anybody can do that, it is worth a third.

/// How far one can be from the melody.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    Normal,
    Hard,
}

impl Difficulty {
    /// Up to how many semitones away everything counts, and from how many nothing does. In
    /// between it falls little by little.
    fn reach(self) -> (f32, f32) {
        match self {
            Self::Easy => (1.25, 2.25),
            Self::Normal => (1.0, 2.0),
            Self::Hard => (0.5, 1.25),
        }
    }

    /// How much of a moment counts when it is that far from the melody.
    fn counts(self, apart: f32) -> f32 {
        let (all, nothing) = self.reach();
        ((nothing - apart) / (nothing - all)).clamp(0.0, 1.0)
    }
}

/// When a word of the lyrics is sung, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Word {
    pub start: i64,
    pub end: i64,
}

/// A moment of the melody of the original voice. There is one for each 10 ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    /// In semitones.
    pub pitch: Option<f32>,
    /// How sure the pitch is, from 0 to 1.
    pub sure: f32,
}

/// A moment of who sings: what the program says as `voice`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub ms: i64,
    pub note: Option<f32>,
    /// From 0 to 1.
    pub level: f32,
}

/// How a phrase went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Perfect,
    Good,
    Almost,
    Missed,
}

impl Verdict {
    fn of(share: f32) -> Self {
        match share {
            0.9.. => Self::Perfect,
            WHOLE.. => Self::Good,
            0.4.. => Self::Almost,
            _ => Self::Missed,
        }
    }
}

const FOR_WORDS: f32 = 9000.0;
const FOR_PHRASES: f32 = 1000.0;
/// The share of a phrase that makes it whole.
const WHOLE: f32 = 0.7;
/// The milliseconds of a moment of the melody.
const STEP: i64 = 10;
/// A moment this sure has a clear note, and a word needs this share of them to have one.
const SURE: f32 = 0.7;
const CLEAR: f32 = 0.5;
/// The share of a word that was right from which it starts to count, and the one that is enough:
/// a voice takes some time to arrive, and by chance some of it is always right.
const NOTHING: f32 = 0.35;
const ENOUGH: f32 = 0.75;
/// The share of the melody of a word that has to be sung, at least.
const ASKED: f32 = 0.8;
/// How much of a word without a note has to have a voice, and what it is worth next to one with
/// a note.
const SPOKEN: f32 = 0.5;
const SPEECH: f32 = 1.0 / 3.0;
/// How early or late a moment can be, in moments of the melody.
const SLACK: i64 = 5;
/// How much quieter than the loud parts of who sings a voice can be: 18 decibels, since a level
/// is 60 of them.
const QUIETER: f32 = 0.3;
/// No voice is quieter than this.
const QUIETEST: f32 = 0.2;
/// How loud a voice is thought to be before it is heard, and how many moments that is worth:
/// two seconds.
pub const USUAL: f32 = 0.67;
const TRUST: u32 = 60;
/// The most moments of the melody that a moment of who sings can be. After a hole nothing was
/// heard in between.
const LONGEST: i64 = 6;
/// When a phrase is over, some of its moments are still on their way.
const LATE: i64 = 200;

/// A word, and how it is going. It counts in moments of the melody.
#[derive(Debug, Clone)]
struct Part {
    phrase: usize,
    /// The first moment, and the one after the last.
    start: i64,
    end: i64,
    /// How many of its moments have a clear note. Nothing if it only asks for a voice.
    clear: Option<f32>,
    /// The moments with a voice, and how many of them were right.
    sung: f32,
    right: f32,
}

impl Part {
    fn long(&self) -> f32 {
        (self.end - self.start) as f32
    }

    /// How much of the song it is.
    fn worth(&self) -> f32 {
        let long = self.long();
        self.clear.map_or(long * SPEECH, |_| long)
    }

    /// How well it was sung, from 0 to 1.
    fn share(&self) -> f32 {
        match self.clear {
            Some(clear) => {
                let share = self.right / self.sung.max(clear * ASKED);
                ((share - NOTHING) / (ENOUGH - NOTHING)).clamp(0.0, 1.0)
            }
            None if self.sung >= self.long() * SPOKEN => 1.0,
            None => 0.0,
        }
    }
}

/// How loud who sings is.
#[derive(Debug)]
struct Loudness {
    /// How many moments had each level.
    counts: [u32; 101],
    all: u32,
}

impl Loudness {
    fn new(usual: f32) -> Self {
        let mut loudness = Self {
            counts: [0; 101],
            all: 0,
        };
        loudness.add(usual, TRUST);
        loudness
    }

    fn add(&mut self, level: f32, moments: u32) {
        let place = (level.clamp(0.0, 1.0) * 100.0).round() as usize;
        if let Some(count) = self.counts.get_mut(place) {
            *count += moments;
            self.all += moments;
        }
    }

    /// Nine out of ten of their moments are quieter than this.
    fn loud(&self) -> f32 {
        let mut left = self.all / 10;
        let loud = self.counts.iter().rposition(|count| {
            let here = *count > left;
            left = left.saturating_sub(*count);
            here
        });
        loud.unwrap_or(0) as f32 / 100.0
    }

    /// The quietest that is still a voice, for somebody who is at least as loud as `usual`.
    fn gate(&self, usual: f32) -> f32 {
        (self.loud().max(usual) - QUIETER).max(QUIETEST)
    }
}

/// The points of somebody who sings a song.
#[derive(Debug)]
pub struct Score {
    difficulty: Difficulty,
    melody: Vec<Moment>,
    /// In the order in which they are sung.
    parts: Vec<Part>,
    /// When each phrase ends, in milliseconds.
    ends: Vec<i64>,
    loudness: Loudness,
    /// The least that who sings can be. The song may show that they are louder, and never that
    /// they are quieter: with nobody singing, that would be the music of the speakers.
    usual: f32,
    /// The first word that can still be sung, and the first phrase without a verdict.
    part: usize,
    phrase: usize,
    /// The furthest moment that was heard.
    last: Option<i64>,
}

impl Score {
    /// `phrases` are the words of each one, in order. `usual` is how loud who sings is thought
    /// to be before they start: `USUAL`, or better, what was seen while they tried the microphone,
    /// with no music. Somebody louder than `USUAL` can still sing softly.
    pub fn new(
        phrases: &[Vec<Word>],
        melody: Vec<Moment>,
        difficulty: Difficulty,
        usual: f32,
    ) -> Self {
        let mut parts = Vec::new();
        let mut ends = Vec::new();
        for words in phrases {
            let phrase = ends.len();
            let words = words.iter().filter(|word| word.end > word.start.max(0));
            let mut last = None;
            for word in words {
                let start = word.start.max(0) / STEP;
                let end = (word.end / STEP).max(start + 1);
                let clear = between(&melody, start, end).filter(|moment| is_clear(moment));
                let clear = clear.count() as f32;
                let enough = clear >= CLEAR * (end - start) as f32;
                last = last.max(Some(word.end));
                parts.push(Part {
                    phrase,
                    start,
                    end,
                    clear: enough.then_some(clear),
                    sung: 0.0,
                    right: 0.0,
                });
            }
            ends.extend(last);
        }
        parts.sort_by_key(|part| part.start);
        let usual = usual.min(USUAL);
        Self {
            difficulty,
            melody,
            parts,
            ends,
            loudness: Loudness::new(usual),
            usual,
            part: 0,
            phrase: 0,
            last: None,
        }
    }

    /// Takes what was heard, and says if it is loud enough to be who sings. It is worth all the
    /// moments since the last one. With a longer delay the voice goes back to where it already
    /// was, and no moment counts twice.
    pub fn hear(&mut self, heard: Heard) -> bool {
        let now = (heard.ms + STEP / 2).div_euclid(STEP);
        let from = self.last.map_or(now - 2, |last| last.max(now - LONGEST)) + 1;
        self.last = self.last.max(Some(now));
        if heard.note.is_some() && heard.level > 0.0 {
            self.loudness.add(heard.level, 1);
        }
        if heard.level < self.loudness.gate(self.usual) {
            return false;
        }
        let over = self.parts.iter().skip(self.part);
        self.part += over.take_while(|part| part.end <= from).count();
        for place in from..=now {
            let counts = self.counts(place, heard.note);
            let near = self.parts.iter_mut().skip(self.part);
            let near = near.take_while(|part| part.start <= place);
            for part in near.filter(|part| place < part.end) {
                match (part.clear, counts) {
                    (None, _) => part.sung += 1.0,
                    (Some(_), Some(counts)) => {
                        part.sung += 1.0;
                        part.right += counts;
                    }
                    (Some(_), None) => {}
                }
            }
        }
        true
    }

    /// How right a note is at a moment. Nothing if there is nothing to compare.
    fn counts(&self, place: i64, note: Option<f32>) -> Option<f32> {
        let note = note?;
        let now = between(&self.melody, place, place + 1).next()?;
        if !is_clear(now) {
            return None;
        }
        let near = between(&self.melody, place - SLACK, place + SLACK + 1);
        let apart = near.filter_map(|moment| Some(apart(moment.pitch?, note)));
        Some(self.difficulty.counts(apart.fold(f32::MAX, f32::min)))
    }

    /// The song goes by this place: gives the phrases that are over, and how they went.
    pub fn passed(&mut self, ms: i64) -> Vec<(usize, Verdict)> {
        let over = self.ends.iter().skip(self.phrase);
        let count = over.take_while(|end| **end + LATE < ms).count();
        let first = self.phrase;
        self.phrase += count;
        (first..self.phrase)
            .map(|phrase| (phrase, Verdict::of(self.share(phrase))))
            .collect()
    }

    /// The points so far.
    pub fn points(&self) -> u32 {
        let (won, whole) = shares(self.parts.iter());
        if whole == 0.0 {
            return 0;
        }
        let phrases = (0..self.ends.len()).filter(|phrase| self.share(*phrase) >= WHOLE);
        let phrases = phrases.count() as f32 / self.ends.len() as f32;
        // It is never under zero nor over 10 000.
        (FOR_WORDS * won / whole + FOR_PHRASES * phrases).round() as u32
    }

    /// How much of a phrase was sung well, from 0 to 1.
    fn share(&self, phrase: usize) -> f32 {
        let (won, whole) = shares(self.parts.iter().filter(|part| part.phrase == phrase));
        if whole == 0.0 { 0.0 } else { won / whole }
    }
}

fn shares<'a>(parts: impl Iterator<Item = &'a Part>) -> (f32, f32) {
    parts.fold((0.0, 0.0), |(won, whole), part| {
        (won + part.share() * part.worth(), whole + part.worth())
    })
}

fn is_clear(moment: &Moment) -> bool {
    moment.sure >= SURE && moment.pitch.is_some()
}

/// The moments of the melody from one place to another, those that there are.
fn between(melody: &[Moment], from: i64, to: i64) -> impl Iterator<Item = &Moment> {
    let place = |place: i64| usize::try_from(place).unwrap_or(0).min(melody.len());
    let (from, to) = (place(from), place(to));
    melody.get(from..to).unwrap_or_default().iter()
}

/// How many semitones there are between two notes if the octave doesn't matter: 6 at most.
fn apart(a: f32, b: f32) -> f32 {
    let apart = (a - b).rem_euclid(12.0);
    apart.min(12.0 - apart)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard];

    fn word(start: i64, end: i64) -> Word {
        Word { start, end }
    }

    /// A melody made of notes: when each one ends, and its pitch.
    fn melody(notes: &[(i64, Option<f32>)]) -> Vec<Moment> {
        let mut melody = Vec::new();
        for (end, pitch) in notes {
            let sure = if pitch.is_some() { 0.9 } else { 0.0 };
            melody.resize(
                (end / STEP) as usize,
                Moment {
                    pitch: *pitch,
                    sure,
                },
            );
        }
        melody
    }

    /// Two phrases of two words, and the second word of the last one is spoken.
    fn song(difficulty: Difficulty) -> Score {
        let phrases = [
            vec![word(1000, 1500), word(1500, 2000)],
            vec![word(3000, 3500), word(3500, 4000)],
        ];
        let melody = melody(&[
            (1000, None),
            (1500, Some(60.0)),
            (2000, Some(64.0)),
            (2300, None),
            // Nobody sings this one: it is of the choir.
            (2600, Some(70.0)),
            (3000, None),
            (3500, Some(62.0)),
        ]);
        Score::new(&phrases, melody, difficulty, USUAL)
    }

    /// Sings from one moment to another, thirty times in a second.
    fn sing(score: &mut Score, from: i64, to: i64, note: Option<f32>, level: f32) {
        for ms in (from..to).step_by(33) {
            score.hear(Heard { ms, note, level });
        }
    }

    #[test]
    fn all_that_was_asked_is_ten_thousand() {
        for difficulty in ALL {
            let mut score = song(difficulty);
            assert_eq!(score.points(), 0);
            sing(&mut score, 1000, 1500, Some(60.0), 0.7);
            // An octave lower is the same note.
            sing(&mut score, 1500, 2000, Some(52.0), 0.7);
            // One phrase of two, and two words of three and a third.
            assert_eq!(score.points(), 5900);
            assert_eq!(score.passed(2100), []);
            assert_eq!(score.passed(2300), [(0, Verdict::Perfect)]);
            sing(&mut score, 3000, 3500, Some(62.0), 0.7);
            sing(&mut score, 3500, 4000, None, 0.7);
            assert_eq!(score.points(), 10_000);
            assert_eq!(score.passed(9000), [(1, Verdict::Perfect)]);
            assert_eq!(score.passed(9000), []);
        }
    }

    #[test]
    fn silence_is_nothing() {
        for level in [0.0, 0.15] {
            let mut score = song(Difficulty::Easy);
            sing(&mut score, 0, 5000, Some(60.0), level);
            assert_eq!(score.points(), 0);
            let missed = [(0, Verdict::Missed), (1, Verdict::Missed)];
            assert_eq!(score.passed(9000), missed);
        }
    }

    #[test]
    fn what_is_much_quieter_than_the_voice_is_not_the_voice() {
        // The speakers are 20 decibels under who sings.
        let mut score = song(Difficulty::Normal);
        sing(&mut score, 1000, 1500, Some(60.0), 0.8);
        sing(&mut score, 1500, 2000, Some(64.0), 0.45);
        assert!((2000..3000).contains(&score.points()), "{}", score.points());
    }

    /// A single word of three minutes.
    fn long(usual: f32) -> Score {
        let melody = melody(&[(180_000, Some(60.0))]);
        let words = [vec![word(0, 180_000)]];
        Score::new(&words, melody, Difficulty::Normal, usual)
    }

    #[test]
    fn a_quiet_voice_that_was_tried_is_a_voice_from_the_start() {
        // Far from the microphone.
        let mut score = long(0.3);
        sing(&mut score, 0, 180_000, Some(60.0), 0.25);
        assert!(score.points() > 9000, "{}", score.points());
    }

    #[test]
    fn the_speakers_never_become_the_voice() {
        // With nobody singing, what is heard for the whole song is the song.
        let mut score = long(USUAL);
        sing(&mut score, 0, 180_000, Some(60.0), 0.33);
        assert_eq!(score.points(), 0);
    }

    #[test]
    fn what_counts_as_a_voice_follows_who_sings() {
        let loud = |ms, level| Heard {
            ms,
            note: Some(60.0),
            level,
        };
        let mut score = long(USUAL);
        assert!(!score.hear(loud(0, USUAL - QUIETER - 0.02)));
        assert!(score.hear(loud(33, USUAL - QUIETER + 0.02)));
        // Somebody louder makes of that the room, and not a voice.
        sing(&mut score, 300, 8000, Some(60.0), 0.9);
        assert!(!score.hear(loud(8100, 0.55)));
        assert!(score.hear(loud(8200, 0.65)));
        // Shouting while they tried it does not mean that they will shout.
        let mut score = long(0.95);
        assert!(score.hear(loud(0, 0.4)));
    }

    #[test]
    fn no_moment_counts_twice() {
        // The delay can grow while it plays, and then the voice goes back to where it already was.
        let sung = |times: usize| {
            let melody = melody(&[(2000, Some(60.0))]);
            let words = [vec![word(0, 2000)]];
            let mut score = Score::new(&words, melody, Difficulty::Normal, USUAL);
            for _ in 0..times {
                sing(&mut score, 0, 800, Some(60.0), 0.7);
            }
            let some = score.points();
            // From where it had not been yet, it goes on counting.
            sing(&mut score, 500, 2000, Some(60.0), 0.7);
            (some, score.points())
        };
        let once = sung(1);
        assert!((1..5000).contains(&once.0), "{once:?}");
        assert_eq!(once.1, 10_000);
        assert_eq!([sung(2), sung(3)], [once; 2]);
    }

    #[test]
    fn a_spoken_word_only_asks_for_time() {
        let words = [vec![word(1000, 2000)]];
        for (until, points) in [(1200, 0), (1450, 0), (1600, 10_000), (2000, 10_000)] {
            for note in [None, Some(50.0)] {
                let mut score = Score::new(&words, Vec::new(), Difficulty::Hard, USUAL);
                sing(&mut score, 1000, until, note, 0.6);
                assert_eq!(score.points(), points, "{until}");
            }
        }
    }

    #[test]
    fn a_spoken_word_is_worth_a_third() {
        // There are three words with a note, and a spoken one: three and a third.
        let mut spoken = song(Difficulty::Normal);
        sing(&mut spoken, 3500, 4000, None, 0.7);
        assert_eq!(spoken.points(), 900);
        let mut sung = song(Difficulty::Normal);
        sing(&mut sung, 3000, 3500, Some(62.0), 0.7);
        // Its phrase is also whole.
        assert_eq!(sung.points(), 2700 + 500);
    }

    #[test]
    fn the_points_fall_little_by_little() {
        for difficulty in ALL {
            let mut before = 10_000;
            for tenths in 0..=30 {
                let words = [vec![word(0, 1000)]];
                let melody = melody(&[(1000, Some(60.0))]);
                let mut score = Score::new(&words, melody, difficulty, USUAL);
                let off = tenths as f32 / 10.0;
                sing(&mut score, 0, 1000, Some(60.0 - off), 0.7);
                let points = score.points();
                // The phrase that is no longer whole is a step of 1000.
                assert!(
                    points <= before && before - points <= 4000,
                    "{off}: {points}"
                );
                before = points;
            }
            assert_eq!(before, 0);
        }
    }

    #[test]
    fn a_harder_song_asks_for_more() {
        let points = |difficulty, off: f32| {
            let mut score = song(difficulty);
            sing(&mut score, 1000, 1500, Some(60.0 + off), 0.7);
            sing(&mut score, 1500, 2000, Some(64.0 + off), 0.7);
            score.points()
        };
        assert_eq!(ALL.map(|difficulty| points(difficulty, 0.4)), [5900; 3]);
        let [easy, normal, hard] = ALL.map(|difficulty| points(difficulty, 1.4));
        assert!(easy > normal && normal > hard, "{easy} {normal} {hard}");
        assert_eq!(ALL.map(|difficulty| points(difficulty, 3.0)), [0; 3]);
    }

    #[test]
    fn a_little_early_or_late_is_not_wrong() {
        for late in [-50, 50] {
            let mut score = song(Difficulty::Hard);
            sing(&mut score, 1000 + late, 1500 + late, Some(60.0), 0.7);
            sing(&mut score, 1500 + late, 2000 + late, Some(64.0), 0.7);
            assert_eq!(score.passed(2500), [(0, Verdict::Perfect)], "{late}");
        }
        let mut score = song(Difficulty::Easy);
        sing(&mut score, 1400, 1900, Some(60.0), 0.7);
        assert_eq!(score.points(), 0);
    }

    #[test]
    fn each_phrase_says_how_it_went() {
        for (until, verdict) in [
            (1400, Verdict::Perfect),
            (1270, Verdict::Good),
            (1200, Verdict::Almost),
            (1100, Verdict::Missed),
        ] {
            let phrase = [vec![word(1000, 1500)]];
            let melody = melody(&[(1500, Some(60.0))]);
            let mut score = Score::new(&phrase, melody, Difficulty::Normal, USUAL);
            sing(&mut score, 1000, until, Some(60.0), 0.7);
            assert_eq!(score.passed(9999), [(0, verdict)], "{until}");
        }
    }

    #[test]
    fn a_strange_song_does_not_break_it() {
        let strange = Moment {
            pitch: Some(f32::NAN),
            sure: f32::INFINITY,
        };
        for (phrases, melody) in [
            (vec![], vec![]),
            (vec![vec![]], vec![strange; 10]),
            (vec![vec![word(100, 100)]], vec![]),
            (vec![vec![word(500, 100), word(-90, 90)]], vec![strange; 10]),
        ] {
            let mut score = Score::new(&phrases, melody, Difficulty::Easy, f32::NAN);
            sing(&mut score, -100, 1000, Some(f32::INFINITY), 1.0);
            assert!(score.points() <= 10_000);
            score.passed(i64::MAX - 1000);
        }
    }
}
