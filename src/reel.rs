//! A piece of a sound that knows its place in the song. The places are samples of 48 kHz.

pub struct Reel<const C: usize> {
    sound: Vec<[f32; C]>,
    from: i64,
}

impl<const C: usize> Reel<C> {
    pub fn new(from: i64) -> Self {
        Self {
            sound: Vec::new(),
            from,
        }
    }

    /// The place of what is added next.
    pub fn end(&self) -> i64 {
        self.from + self.sound.len() as i64
    }

    pub fn add(&mut self, sound: impl IntoIterator<Item = [f32; C]>) {
        self.sound.extend(sound);
    }

    pub fn last(&self) -> [f32; C] {
        self.sound.last().copied().unwrap_or([0.0; C])
    }

    /// Leaves out what is before a place.
    pub fn forget(&mut self, before: i64) {
        let count = usize::try_from(before - self.from).unwrap_or(0);
        let count = count.min(self.sound.len());
        self.sound.drain(..count);
        self.from += count as i64;
    }

    /// Adds up the samples from a place on, each one as much as it counts. What is missing is
    /// silence.
    pub fn sum(&self, from: i64, weights: &[f32]) -> [f32; C] {
        let skipped = usize::try_from(self.from - from).unwrap_or(0);
        let start = usize::try_from(from - self.from).unwrap_or(0);
        let sound = self.sound.get(start..).unwrap_or_default();
        let mut sum = [0.0; C];
        for (weight, sample) in weights.iter().skip(skipped).zip(sound) {
            for (sum, value) in sum.iter_mut().zip(sample) {
                *sum += weight * value;
            }
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sample_has_its_place() {
        let mut reel = Reel::new(100);
        reel.add((100..200).map(|i| [i as f32]));
        assert_eq!(reel.end(), 200);
        assert_eq!(reel.sum(150, &[0.0, 1.0]), [151.0]);
        reel.forget(150);
        reel.forget(20);
        assert_eq!(reel.sum(150, &[0.0, 1.0]), [151.0]);
        // Out of it there is silence.
        assert_eq!(reel.sum(148, &[1.0, 1.0, 1.0]), [150.0]);
        assert_eq!(reel.sum(199, &[1.0, 1.0, 1.0]), [199.0]);
        assert_eq!(reel.sum(300, &[1.0]), [0.0]);
        assert_eq!(reel.sum(0, &[1.0]), [0.0]);
        reel.forget(1000);
        assert_eq!((reel.end(), reel.last()), (200, [0.0]));
    }
}
