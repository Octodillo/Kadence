//! What no voice holds still: a singer's pitch and strength wander a
//! little all the time, without a period, and a note that does not is
//! heard as a machine's.

use crate::dsp::{OnePole, white};

/// How fast the wanderings change: above this, in Hz, they fall away.
const WAVER_HZ: f32 = 3.0;

/// Two wanderings of one singer, each a row of random numbers smoothed
/// twice, stepped once for every update of the singer's pitch. They go
/// as far and as fast at every rate of stepping, but not the same way:
/// a faster stepping draws more numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Waver {
    noise: u32,
    /// How much of each new random number the smoothing takes in, and
    /// what brings the result to a usual distance of 1 from the middle.
    takes: f32,
    scale: f32,
    /// The two smoothings of each wandering.
    smoothed: [[OnePole; 2]; 2],
}

impl Waver {
    /// The furthest a wandering goes, in its usual distances from the
    /// middle.
    pub const FURTHEST: f32 = 3.0;

    /// Starts both in the middle, to follow from `seed` at `steps` steps
    /// a second.
    pub fn start(&mut self, seed: u32, steps: f32) {
        let takes = 1.0 - (-std::f32::consts::TAU * WAVER_HZ / steps).exp();
        let keeps = 1.0 - takes;
        // The power two such smoothings in a row leave of numbers spread
        // evenly from -1 to 1, whose own is a third.
        let left = takes.powi(4) * (1.0 + keeps * keeps) / (1.0 - keeps * keeps).powi(3) / 3.0;
        *self = Self {
            noise: seed | 1,
            takes,
            scale: left.sqrt().recip(),
            smoothed: Default::default(),
        };
    }

    /// The next of both: each around 0, usually about 1 away from it and
    /// never more than [`Self::FURTHEST`].
    #[inline]
    pub fn step(&mut self) -> [f32; 2] {
        let mut out = [0.0; 2];
        for (smoothed, out) in self.smoothed.iter_mut().zip(&mut out) {
            let once = smoothed[0].process(white(&mut self.noise), self.takes);
            let twice = smoothed[1].process(once, self.takes);
            *out = (twice * self.scale).clamp(-Self::FURTHEST, Self::FURTHEST);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minute of both wanderings at 3000 steps a second.
    fn minute(seed: u32) -> Vec<[f32; 2]> {
        let mut waver = Waver::default();
        waver.start(seed, 3000.0);
        (0..180_000).map(|_| waver.step()).collect()
    }

    fn usual_distance(of: impl Iterator<Item = f32>) -> f32 {
        let all: Vec<f32> = of.collect();
        let mean = all.iter().sum::<f32>() / all.len() as f32;
        (all.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / all.len() as f32).sqrt()
    }

    #[test]
    fn both_wander_about_one_away_from_the_middle_at_every_rate() {
        for steps in [2500.0, 3000.0, 6250.0] {
            let mut waver = Waver::default();
            waver.start(7, steps);
            let all: Vec<[f32; 2]> = (0..(steps * 120.0) as usize)
                .map(|_| waver.step())
                .collect();
            for which in 0..2 {
                let mean = all.iter().map(|v| v[which]).sum::<f32>() / all.len() as f32;
                let usual = usual_distance(all.iter().map(|v| v[which]));
                assert!(mean.abs() < 0.2, "{steps}: {mean}");
                assert!((0.9..1.1).contains(&usual), "{steps}: {usual}");
                assert!(all.iter().all(|v| v[which].abs() <= Waver::FURTHEST));
            }
        }
    }

    #[test]
    fn they_change_slowly_and_at_the_same_speed_at_every_rate() {
        // How far one is from where it was a hundredth of a second ago.
        let moves = |steps: f32| {
            let mut waver = Waver::default();
            waver.start(7, steps);
            let all: Vec<f32> = (0..(steps * 60.0) as usize)
                .map(|_| waver.step()[0])
                .collect();
            let apart = (steps / 100.0) as usize;
            usual_distance(all.windows(apart + 1).map(|w| w[apart] - w[0]))
        };
        let (slow, fast) = (moves(2500.0), moves(6250.0));
        assert!((0.05..0.3).contains(&slow), "{slow}");
        assert!((0.8..1.25).contains(&(fast / slow)), "{slow} and {fast}");
    }

    #[test]
    fn the_two_differ_and_follow_from_the_seed_alone() {
        let (one, same, other) = (minute(7), minute(7), minute(9));
        assert_eq!(one, same);
        assert_ne!(one, other);
        // Not each other, right way up or upside down.
        let together: f32 = one.iter().map(|v| v[0] * v[1]).sum::<f32>() / one.len() as f32;
        assert!(together.abs() < 0.3, "{together}");
    }

    #[test]
    fn a_wandering_starts_in_the_middle() {
        let mut waver = Waver::default();
        waver.start(7, 3000.0);
        let first = waver.step();
        assert!(first.iter().all(|v| v.abs() < 0.01), "{first:?}");
    }
}
