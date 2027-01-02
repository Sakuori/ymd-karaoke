//! Lets through only what somebody sings, so that others don't hear the music of the speakers nor
//! the room. `leak` says what is a voice, some time after it sounded: that is why what goes out
//! waits, and why the start of a word is not lost.
//!
//! With the noise of the room out, it is known whether somebody sings, and that is needed too.

use std::collections::VecDeque;

use crate::pitch::Reading;

/// Samples in a millisecond.
const MS: i64 = 48;
/// Readings in a row that have to be a voice, one of them with a note: a leak that is taken for a
/// voice is alone.
const SURE: u32 = 2;
/// How long before the first of them it opens, and how long after the last one it closes. A word
/// starts with less than a note, and has some silence inside.
const BEFORE: i64 = 60 * MS;
const AFTER: i64 = 120 * MS;
/// The same when it is known that somebody sings. That is found out some time after the word
/// starts, and a voice that gets lost in the noise comes back.
const EARLIER: i64 = 130 * MS;
const LATER: i64 = 1000 * MS;
/// With so many readings in a row where only the song is left, 100 ms, it doesn't wait for that:
/// the others would hear the speakers.
const ALONE: u32 = 3;
/// How long the sound takes to come and to go.
const COMES: f32 = 10.0 * MS as f32;
const GOES: f32 = 150.0 * MS as f32;

/// How much quieter than the usual a voice can be to open it, and to keep it open. A level of 0.1
/// is 6 decibels.
const OPENS: f32 = 0.4;
const STAYS: f32 = 0.5;
/// Nobody is quieter than this.
const NOBODY: f32 = 0.1;
/// How loud a voice usually is, until one is heard: -20 decibels.
const USUAL: f32 = 0.67;
/// How much of each louder and of each quieter note goes into that.
const LOUDER: f32 = 0.2;
const QUIETER: f32 = 0.005;

/// All the places are samples since the microphone opened.
pub struct Gate {
    usual: f32,
    /// Nothing of before this place goes through.
    since: i64,
    /// The first reading of those that may be a voice, how many there are, and whether there is a
    /// note.
    maybe: Option<(i64, u32, bool)>,
    /// Somebody is singing.
    open: bool,
    /// From where to where it is open. The last one can still grow.
    spans: VecDeque<(i64, i64)>,
    /// The last readings in a row where only the song was left.
    alone: u32,
    /// How much goes through now.
    gain: f32,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            usual: USUAL,
            since: 0,
            maybe: None,
            open: false,
            spans: VecDeque::new(),
            gain: 0.0,
            alone: 0,
        }
    }
}

impl Gate {
    /// Closes it at once, and nothing of before a place goes through any more. How loud the voice
    /// is does not change.
    pub fn shut(&mut self, since: i64) {
        *self = Self {
            usual: self.usual,
            since,
            ..Self::default()
        };
    }

    /// Takes what was heard at a place, with the leak already out. If that is not known yet, it
    /// doesn't open.
    pub fn hears(&mut self, at: i64, reading: Reading, known: bool) {
        let voice = self.is_loud(reading, self.open);
        let note = reading.note;
        if self.open {
            if voice {
                self.stays(at);
            } else if self.spans.back().is_none_or(|(_, until)| at > *until) {
                self.open = false;
            }
            return;
        }
        if !voice || !known || at < self.since {
            self.maybe = None;
            return;
        }
        let (first, count, sung) = self.maybe.unwrap_or((at, 0, false));
        let (count, sung) = (count + 1, sung || note.is_some());
        self.maybe = Some((first, count, sung));
        if count >= SURE && sung {
            self.maybe = None;
            self.open = true;
            let from = (first - BEFORE).max(self.since);
            self.spans.push_back((from, at + AFTER));
        }
    }

    /// The same, once the noise is out and it is known whether it is a voice.
    pub fn finds(&mut self, at: i64, reading: Reading, known: bool, voice: bool) {
        let last = self.spans.back_mut().filter(|(_, until)| *until >= at);
        if reading.level <= 0.0 {
            self.alone += 1;
            if self.alone >= ALONE
                && let Some((_, until)) = last
            {
                *until = at;
            }
            return;
        }
        self.alone = 0;
        let open = last.is_some();
        // Somebody in the next room is a voice too.
        let loud = self.is_loud(reading, open);
        if !voice || !loud || !known || at < self.since {
            return;
        }
        let (from, until) = ((at - EARLIER).max(self.since), at + LATER);
        match self.spans.back_mut() {
            Some((_, last)) if *last >= from => *last = until,
            _ => self.spans.push_back((from, until)),
        }
    }

    /// Whether it is as loud as who sings usually is. It gets used to each note.
    fn is_loud(&mut self, reading: Reading, open: bool) -> bool {
        let Reading { note, level } = reading;
        if note.is_some() && level > 0.0 {
            let share = if level > self.usual { LOUDER } else { QUIETER };
            self.usual += (level - self.usual) * share;
        }
        let under = if open { STAYS } else { OPENS };
        level >= (self.usual - under).max(NOBODY)
    }

    fn stays(&mut self, at: i64) {
        match self.spans.back_mut() {
            Some((_, until)) => *until = at + AFTER,
            None => self.spans.push_back((at, at + AFTER)),
        }
    }

    /// Leaves in silence what is not a voice, from that place on. They have to come in order.
    pub fn pass(&mut self, from: i64, sound: &mut [[f32; 1]]) {
        for (place, [sample]) in (from..).zip(sound) {
            while self
                .spans
                .pop_front_if(|(_, until)| *until < place)
                .is_some()
            {}
            let open = self.spans.front().is_some_and(|(since, _)| *since <= place);
            let step = if open { 1.0 / COMES } else { -1.0 / GOES };
            self.gain = (self.gain + step).clamp(0.0, 1.0);
            *sample *= self.gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::leak::tests::{band, drums, mix, original, room, singer, told_at};

    /// What goes through of a sound that is always 1, with a reading each 33 ms.
    fn passes(levels: &[(Option<f32>, f32)], known: bool) -> Vec<f32> {
        let mut gate = Gate::default();
        for (i, (note, level)) in levels.iter().enumerate() {
            let reading = Reading {
                note: *note,
                level: *level,
            };
            gate.hears(i as i64 * 33 * MS, reading, known);
        }
        let mut sound = vec![[1.0]; levels.len() * 33 * MS as usize];
        gate.pass(0, &mut sound);
        sound.into_flattened()
    }

    fn at(sound: &[f32], ms: i64) -> f32 {
        sound[(ms * MS) as usize]
    }

    const SILENCE: (Option<f32>, f32) = (None, 0.0);
    const VOICE: (Option<f32>, f32) = (Some(60.0), 0.7);
    const BREATH: (Option<f32>, f32) = (None, 0.5);
    const LOUD: Reading = Reading {
        note: VOICE.0,
        level: VOICE.1,
    };
    const FAR: Reading = Reading {
        note: VOICE.0,
        level: 0.15,
    };
    const NOTHING: Reading = Reading {
        note: None,
        level: 0.0,
    };

    #[test]
    fn opens_before_the_voice_and_closes_after_it() {
        // It starts with a consonant at 330 ms, and ends at 660.
        let mut levels = vec![SILENCE; 30];
        levels[10] = BREATH;
        levels[11..=20].fill(VOICE);
        let sound = passes(&levels, true);
        assert_eq!(at(&sound, 265), 0.0);
        assert_eq!(at(&sound, 285), 1.0);
        assert_eq!(at(&sound, 775), 1.0);
        assert!((at(&sound, 855) - 0.5).abs() < 0.02, "{}", at(&sound, 855));
        assert_eq!(at(&sound, 935), 0.0);
        // Never a step that clicks.
        assert!(sound.is_sorted_by(|a, b| (a - b).abs() < 0.003));
    }

    #[test]
    fn a_silence_inside_a_word_does_not_close_it() {
        let mut levels = vec![VOICE; 20];
        levels[8..11].fill(SILENCE);
        let sound = passes(&levels, true);
        assert!(
            sound[20 * MS as usize..]
                .iter()
                .all(|sample| *sample == 1.0)
        );
    }

    #[test]
    fn what_is_alone_has_no_note_or_is_not_known_does_not_open_it() {
        let mut alone = vec![SILENCE; 20];
        alone[5] = VOICE;
        alone[9] = VOICE;
        for (levels, known) in [
            (alone, true),
            (vec![BREATH; 20], true),
            (vec![(Some(60.0), 0.2); 10], true),
            (vec![VOICE; 20], false),
        ] {
            let sound = passes(&levels, known);
            assert!(sound.iter().all(|sample| *sample == 0.0));
        }
    }

    #[test]
    fn gets_used_to_a_quiet_microphone() {
        // It is at -46 decibels, and after a while it is known that it is not the room.
        let sound = passes(&[(Some(60.0), 0.23); 60], true);
        assert_eq!(at(&sound, 1500), 1.0);
    }

    #[test]
    fn once_shut_nothing_goes_through() {
        let mut gate = Gate::default();
        let (note, level) = VOICE;
        for i in 0..10 {
            gate.hears(i * 33 * MS, Reading { note, level }, true);
        }
        let mut sound = [[1.0]; 960];
        gate.pass(100 * MS, &mut sound);
        assert_eq!(sound[959], [1.0]);
        gate.shut(200 * MS);
        for i in 0..10 {
            gate.hears(i * 33 * MS, Reading { note, level }, true);
        }
        let mut sound = [[1.0]; 9600];
        gate.pass(120 * MS, &mut sound);
        assert_eq!(sound[..3840], [[0.0]; 3840]);
        assert!(sound[3900][0] < 0.2 && sound[5000] == [1.0]);

        // What was heard before says nothing of what comes after.
        gate.shut(350 * MS);
        for i in 0..10 {
            gate.hears(i * 33 * MS, Reading { note, level }, true);
        }
        let mut sound = [[1.0]; 9600];
        gate.pass(350 * MS, &mut sound);
        assert_eq!(sound, [[0.0]; 9600]);
    }

    #[test]
    fn who_sings_for_sure_opens_it() {
        let mut gate = Gate::default();
        gate.shut(450 * MS);
        // What was sung before it was shut doesn't count.
        for ms in [400, 500, 900, 1600] {
            gate.finds(ms * MS, LOUD, true, true);
        }
        // Nor what is not a voice, what is not known yet and who is far away.
        gate.finds(1700 * MS, LOUD, true, false);
        gate.finds(1700 * MS, LOUD, false, true);
        gate.finds(1700 * MS, FAR, true, true);
        let mut sound = vec![[1.0]; 3000 * MS as usize];
        gate.pass(0, &mut sound);
        let sound = sound.into_flattened();
        assert_eq!(at(&sound, 449), 0.0);
        assert_eq!(at(&sound, 461), 1.0);
        assert_eq!(at(&sound, 2599), 1.0);
        assert_eq!(at(&sound, 2760), 0.0);
    }

    #[test]
    fn with_only_the_song_left_it_closes_sooner() {
        // A single reading can be wrong, and three in a row are not.
        for (rests, closes) in [(1, 1100), (3, 300)] {
            let mut gate = Gate::default();
            gate.finds(100 * MS, LOUD, true, true);
            for i in 0..rests {
                gate.finds((234 + i * 33) * MS, NOTHING, true, false);
            }
            let mut sound = vec![[1.0]; 1500 * MS as usize];
            gate.pass(0, &mut sound);
            let sound = sound.into_flattened();
            assert_eq!(at(&sound, closes - 1), 1.0, "{rests}");
            assert_eq!(at(&sound, closes + 155), 0.0, "{rests}");
        }
    }

    /// How loud what goes through is against what was heard, in decibels, from a second on.
    fn through(sound: &[f32], voice: &[f32], music: &[f32], gains: [f32; 2], from: usize) -> f32 {
        let mut gate = Gate::default();
        for (ms, reading, known) in told_at(sound, voice, music, gains) {
            gate.hears(ms * MS, reading, known);
        }
        let heard = |second: usize| second * 16_000;
        // Three samples for each one of 16 kHz.
        let mut passes: Vec<[f32; 1]> = sound.iter().flat_map(|s| [[*s]; 3]).collect();
        gate.pass(0, &mut passes);
        let power = |sound: &[f32]| sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32;
        let passes = passes.into_flattened();
        let left = power(&passes[3 * heard(from)..]) / power(&sound[heard(from)..]);
        10.0 * left.max(1e-9).log10()
    }

    #[test]
    fn the_speakers_do_not_go_through() {
        let silence = vec![0.0; 160_000];
        for (name, music) in [("band", band()), ("drums", drums())] {
            for loud in [0.33, 0.1, 0.03] {
                let alone = mix(&silence, &room(&music, 500), loud);
                let left = through(&alone, &[], &music, [0.0, 1.0], 0);
                assert!(left < -30.0, "{name} at {loud}: {left} dB");
            }
            // With the original voice too, until it is known how it arrives it can be taken for
            // somebody.
            for guide in [0.04, 0.25, 1.0] {
                let song = room(&mix(&music, &original(), guide), 500);
                let alone = mix(&silence, &song, 0.3);
                let left = through(&alone, &original(), &music, [guide, 1.0], 3);
                assert!(left < -30.0, "{name} with {guide}: {left} dB");
            }
        }
    }

    #[test]
    fn who_sings_goes_through_with_the_speakers_and_without() {
        for loud in [0.0, 0.2] {
            let sung = mix(&singer(0.15), &room(&band(), 500), loud);
            let left = through(&sung, &[], &band(), [0.0, 1.0], 1);
            assert!(left > -1.0, "with {loud}: {left} dB");
        }
    }
}
