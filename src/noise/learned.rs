//! How loud the noise of a room is in each tone.
//!
//! It goes by two things: what is left while there is no note, which is the air and the fans, and
//! what sounds almost always as loud, which is a machine that whistles. Nobody holds a note for
//! so long without breathing.

use crate::noise::Found;

/// The blocks without a note that are remembered, and the first ones that are enough.
const QUIET: usize = 200;
const FIRST: usize = 10;
/// Each so many of them it is found out again.
const AGAIN: usize = 5;
/// The noise is what so many of each hundred blocks are under, and as they are the quiet ones, so
/// many times that.
const UNDER: usize = 12;
const OVER: f32 = 2.0;

/// The blocks where a machine is looked for: some 24 seconds. It starts with half of them.
const LONG: usize = 180;
/// A machine is there all but these of each hundred blocks.
const AWAY: usize = 30;
/// Its loud moments, all but the loudest of each hundred, are not so many times over those.
const LOUD: usize = 80;
const EVEN: f32 = 5.0;
/// How much more than that is taken out.
const MACHINE: f32 = 1.2;
/// The tones that are looked at each time, out of all: nothing has to wait for the rest.
const PART: usize = 64;

/// What the quiet groups of tones have of the noise when all of it is there.
const USUAL: f32 = 0.6;
/// The groups of tones that are needed to tell.
const GROUPS: usize = 8;

/// How loud each tone is, when it is all that is left of a microphone.
#[derive(Debug, Default)]
pub struct Curve(Vec<f32>);

/// How the windows come.
#[derive(Clone, Copy)]
pub struct Pace {
    pub tones: usize,
    /// Windows in a block without a note, and in one where a machine is looked for.
    pub quiet: usize,
    pub long: usize,
    /// Tones at each side that a whistle moves.
    pub wide: usize,
    /// Tones that are looked at together to find out how much noise there is.
    pub group: usize,
    /// How much of each window goes into that.
    pub speed: f32,
}

pub struct Learned {
    pace: Pace,
    quiet: Quiet,
    machine: Machine,
    noise: Vec<f32>,
    /// How much of the noise is there, from nothing to all.
    now: f32,
    /// It is kept only to use its memory again.
    shares: Vec<f32>,
}

impl Learned {
    /// It goes on from a curve, if there is one.
    pub fn new(pace: Pace, Curve(mut noise): Curve) -> Self {
        noise.resize(pace.tones, 0.0);
        Self {
            pace,
            quiet: Quiet::new(pace, &noise),
            machine: Machine::new(pace, &noise),
            noise,
            now: 1.0,
            shares: Vec::new(),
        }
    }

    /// Forgets all but the curve.
    pub fn curve(self) -> Curve {
        Curve(self.noise)
    }

    /// Takes how loud each tone of a window is, whether there is a note in it, and whether that is
    /// somebody for sure.
    pub fn learn(&mut self, power: &[f32], Found { note, voice }: Found) {
        self.quiet.learn(power, note);
        if !voice {
            self.machine.learn(power);
        }
        let both = self.quiet.power.iter().zip(&self.machine.power);
        for (noise, (quiet, machine)) in self.noise.iter_mut().zip(both) {
            *noise = quiet.max(*machine);
        }
    }

    /// How loud each tone of the noise is when all of it is there.
    pub fn noise(&self) -> &[f32] {
        &self.noise
    }

    /// How much of it is there now. A microphone that turns itself down while somebody sings turns
    /// the noise down too, and a machine can be turned off. A voice is only in some tones, so it
    /// goes by the groups with the least.
    pub fn now(&mut self, power: &[f32]) -> f32 {
        let groups = power.chunks(self.pace.group);
        let groups = groups.zip(self.noise.chunks(self.pace.group)).skip(1);
        self.shares.clear();
        self.shares.extend(groups.filter_map(|(power, noise)| {
            let noise: f32 = noise.iter().sum();
            (noise > 0.0).then(|| power.iter().sum::<f32>() / noise)
        }));
        if self.shares.len() < GROUPS {
            return 1.0;
        }
        let now = (under(&mut self.shares, 25) / USUAL).min(1.0);
        self.now += (now - self.now) * self.pace.speed;
        self.now
    }
}

/// What so many of each hundred are under. It leaves them in another order.
fn under(all: &mut [f32], percent: usize) -> f32 {
    let place = all.len() * percent / 100;
    if place >= all.len() {
        return 0.0;
    }
    *all.select_nth_unstable_by(place, f32::total_cmp).1
}

/// How loud each tone was in the last blocks. Those of a tone are together.
struct Blocks {
    long: usize,
    all: Vec<f32>,
    /// How many there are, and where the next one goes.
    count: usize,
    next: usize,
    /// The one that is being made, and its windows.
    sum: Vec<f32>,
    windows: usize,
}

impl Blocks {
    fn new(tones: usize, long: usize) -> Self {
        Self {
            long,
            all: vec![0.0; tones * long],
            count: 0,
            next: 0,
            sum: vec![0.0; tones],
            windows: 0,
        }
    }

    /// Adds a window, and is true when a block of so many is over.
    fn add(&mut self, power: &[f32], windows: usize) -> bool {
        for (sum, power) in self.sum.iter_mut().zip(power) {
            *sum += power / windows as f32;
        }
        self.windows += 1;
        self.windows == windows
    }

    /// Keeps the block, with each tone as loud as the loudest of those around it.
    fn keep(&mut self, wide: usize) {
        for (tone, row) in self.all.chunks_exact_mut(self.long).enumerate() {
            let around = tone.saturating_sub(wide)..self.sum.len().min(tone + wide + 1);
            let around = self.sum.get(around).unwrap_or_default();
            if let Some(slot) = row.get_mut(self.next) {
                *slot = around.iter().copied().fold(0.0, f32::max);
            }
        }
        self.next = (self.next + 1) % self.long;
        self.count = (self.count + 1).min(self.long);
        self.drop();
    }

    /// Leaves the block that was being made.
    fn drop(&mut self) {
        self.sum.fill(0.0);
        self.windows = 0;
    }

    /// Leaves in `some` the blocks of a tone.
    fn of(&self, tone: usize, some: &mut Vec<f32>) {
        let from = tone * self.long;
        some.clear();
        some.extend_from_slice(self.all.get(from..from + self.count).unwrap_or_default());
    }
}

/// What is left while there is no note.
struct Quiet {
    windows: usize,
    blocks: Blocks,
    /// How many there have been, until it is known.
    seen: usize,
    some: Vec<f32>,
    power: Vec<f32>,
}

impl Quiet {
    fn new(pace: Pace, noise: &[f32]) -> Self {
        Self {
            windows: pace.quiet,
            blocks: Blocks::new(pace.tones, QUIET),
            seen: 0,
            some: Vec::with_capacity(QUIET),
            power: noise.to_vec(),
        }
    }

    fn learn(&mut self, power: &[f32], note: bool) {
        if note {
            self.blocks.drop();
            return;
        }
        if !self.blocks.add(power, self.windows) {
            return;
        }
        self.blocks.keep(0);
        self.seen += 1;
        if self.seen < FIRST || !self.seen.is_multiple_of(AGAIN) {
            return;
        }
        for (tone, slot) in self.power.iter_mut().enumerate() {
            self.blocks.of(tone, &mut self.some);
            *slot = OVER * under(&mut self.some, UNDER);
        }
    }
}

/// What sounds almost always as loud.
struct Machine {
    windows: usize,
    wide: usize,
    blocks: Blocks,
    /// The next tone that is looked at.
    next: usize,
    some: Vec<f32>,
    power: Vec<f32>,
}

impl Machine {
    fn new(pace: Pace, noise: &[f32]) -> Self {
        Self {
            windows: pace.long,
            wide: pace.wide,
            blocks: Blocks::new(pace.tones, LONG),
            next: 0,
            some: Vec::with_capacity(LONG),
            power: noise.to_vec(),
        }
    }

    fn learn(&mut self, power: &[f32]) {
        if self.blocks.add(power, self.windows) {
            self.blocks.keep(self.wide);
        }
        if self.blocks.count < LONG / 2 {
            return;
        }
        for _ in 0..self.power.len().div_ceil(PART) {
            self.blocks.of(self.next, &mut self.some);
            let least = under(&mut self.some, AWAY);
            let loud = under(&mut self.some, LOUD);
            if let Some(slot) = self.power.get_mut(self.next) {
                *slot = if loud < least * EVEN {
                    least * MACHINE
                } else {
                    0.0
                };
            }
            self.next = (self.next + 1) % self.power.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACE: Pace = Pace {
        tones: 129,
        quiet: 5,
        long: 12,
        wide: 1,
        group: 8,
        speed: 0.1,
    };
    /// The windows until the machines are looked for, and until all the tones are.
    const HALF: usize = 90 * 12;
    const ROUND: usize = 129;

    /// Windows where each tone is as loud as it says for its number and that of the window.
    fn learn(
        learned: &mut Learned,
        windows: usize,
        note: bool,
        loud: impl Fn(usize, usize) -> f32,
    ) {
        for window in 0..windows {
            let power: Vec<f32> = (0..PACE.tones).map(|tone| loud(tone, window)).collect();
            learned.learn(&power, Found { note, voice: false });
        }
    }

    #[test]
    fn what_is_left_without_a_note_is_noise() {
        let mut learned = Learned::new(PACE, Curve::default());
        // Half a second is needed.
        learn(&mut learned, 49, false, |tone, _| tone as f32);
        assert!(learned.noise().iter().all(|noise| *noise == 0.0));
        learn(&mut learned, 1, false, |tone, _| tone as f32);
        assert_eq!(learned.noise()[10], 10.0 * OVER);
        // Somebody who sings is not.
        learn(&mut learned, 500, true, |_, window| {
            (window % 50) as f32 * 9.0
        });
        assert_eq!(learned.noise()[10], 10.0 * OVER);
    }

    #[test]
    fn what_sounds_almost_always_as_loud_is_a_machine() {
        // The tone 20 goes on with a breath now and then, and the 60 comes and goes.
        let sounds = |tone: usize, window: usize| match tone {
            20 if window % 240 < 200 => 8.0,
            60 if window % 100 < 40 => 8.0,
            _ => 0.01,
        };
        let mut learned = Learned::new(PACE, Curve::default());
        learn(&mut learned, HALF - 1, true, sounds);
        assert!(learned.noise().iter().all(|noise| *noise == 0.0));
        learn(&mut learned, 2 * HALF + ROUND, true, sounds);
        // It moves, so the next ones are too.
        for tone in 19..=21 {
            let noise = learned.noise()[tone];
            assert!((noise - 8.0 * MACHINE).abs() < 1e-4, "{tone}: {noise}");
        }
        assert!(learned.noise()[60] < 0.1, "{}", learned.noise()[60]);
    }

    #[test]
    fn it_goes_on_from_a_curve() {
        let mut learned = Learned::new(PACE, Curve::default());
        learn(&mut learned, 50, false, |tone, _| tone as f32);
        let before = learned.noise().to_vec();
        let mut learned = Learned::new(PACE, learned.curve());
        assert_eq!(learned.noise(), before);
        // While somebody sings it has nothing better.
        learn(&mut learned, 100, true, |_, _| 500.0);
        assert_eq!(learned.noise(), before);
        // And once the room is heard again, that is what counts.
        learn(&mut learned, HALF + ROUND, false, |_, _| 0.5);
        assert_eq!(learned.noise()[10], 0.5 * OVER);
    }

    #[test]
    fn it_knows_how_much_of_the_noise_is_there() {
        let mut learned = Learned::new(PACE, Curve::default());
        learn(&mut learned, 50, false, |_, _| 1.0);
        let now = |learned: &mut Learned, loud: &dyn Fn(usize) -> f32| {
            let power: Vec<f32> = (0..PACE.tones).map(loud).collect();
            (0..100).fold(0.0, |_, _| learned.now(&power))
        };
        // The noise is some times what is usual.
        assert!(now(&mut learned, &|_| 1.3) > 0.99);
        // It turned itself down, or the fan was turned off.
        assert!((now(&mut learned, &|_| 0.3) - 0.25).abs() < 0.01);
        assert!(now(&mut learned, &|_| 0.0) < 0.001);
        // A voice is only in some tones.
        let sung = |tone: usize| if tone % 20 < 5 { 900.0 } else { 0.3 };
        assert!((now(&mut learned, &sung) - 0.25).abs() < 0.01);
    }
}
