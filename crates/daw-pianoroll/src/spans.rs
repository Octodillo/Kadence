//! Stretches along one line (of time on a key, of pixels on a row) and
//! what of the line they take.

/// The stretches that take up parts of one line. Before anything is asked
/// they are put in order and overlapping ones made one, so a question is
/// answered without a look at each: with the whole song in view that is
/// every note of a key.
#[derive(Default)]
pub(crate) struct Spans {
    /// From and to.
    spans: Vec<(i64, i64)>,
    /// Some came in since the stretches were last put in order.
    unsettled: bool,
}

impl Spans {
    /// Takes a stretch in.
    pub fn add(&mut self, from: i64, to: i64) {
        self.spans.push((from, to));
        self.unsettled = true;
    }

    /// Orders the stretches by start, which also orders their ends: no
    /// two overlap after it.
    fn settle(&mut self) {
        self.unsettled = false;
        self.spans.sort_unstable();
        self.spans.dedup_by(|next, kept| {
            let overlap = next.0 < kept.1;
            if overlap {
                kept.1 = kept.1.max(next.1);
            }
            overlap
        });
    }

    /// The first stretch that ends after `at`: the one that starts
    /// earliest of those that do.
    fn reaching(&mut self, at: i64) -> Option<(i64, i64)> {
        if self.unsettled {
            self.settle();
        }
        let reaching = self.spans.partition_point(|&(_, to)| to <= at);
        self.spans.get(reaching).copied()
    }

    /// Whether some of `from` to `to` is taken.
    pub fn covers(&mut self, from: i64, to: i64) -> bool {
        self.reaching(from).is_some_and(|(start, _)| start < to)
    }

    /// How much of the line is free from `at` on: none where `at` is
    /// taken, and `None` when nothing is in the way at all.
    pub fn free_from(&mut self, at: i64) -> Option<i64> {
        let (start, _) = self.reaching(at)?;
        Some((start - at).max(0))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn covered(notes: impl IntoIterator<Item = (i64, i64)>) -> Spans {
        let mut covered = Spans::default();
        for (start, length) in notes {
            covered.add(start, start + length);
        }
        covered
    }

    #[test]
    fn a_note_is_covered_by_a_note_that_sounds_during_it() {
        // Lengths and gaps of every kind, from a fixed scramble of numbers.
        let mut seed = 7u64;
        let mut next = |below: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % below
        };
        let above: Vec<_> = (0..200).map(|_| (next(1_000), next(40))).collect();
        let mut spans = covered(above.iter().copied());
        for _ in 0..2_000 {
            let (start, length) = (next(1_100) - 50, next(40));
            let overlaps = |&(s, l): &(i64, i64)| s < start + length && start < s + l;
            let expected = above.iter().any(overlaps);
            assert_eq!(
                spans.covers(start, start + length),
                expected,
                "{start} for {length}"
            );
        }
    }

    #[test]
    fn a_long_song_in_view_is_not_searched_note_by_note() {
        // Notes with gaps between them, so none makes one stretch with
        // its neighbour.
        let count = 200_000;
        let mut spans = covered((0..count).map(|k| (k * 10, 5)));
        assert!(!spans.covers(-10, -5));
        assert_eq!(spans.spans.len(), count as usize);
        let start = Instant::now();
        let under = (0..count).filter(|k| spans.covers(k * 10 + 7, k * 10 + 9));
        assert_eq!(under.count(), 0);
        // A look at every stretch for every note would be 40 000 million
        // looks; this is 200 000 searches.
        assert!(start.elapsed().as_millis() < 500, "{:?}", start.elapsed());
    }

    #[test]
    fn what_is_taken_and_what_is_free_of_a_line() {
        let mut line = Spans::default();
        for (from, to) in [(40, 50), (10, 20), (15, 30)] {
            line.add(from, to);
        }
        assert!(line.covers(0, 11));
        assert!(!line.covers(0, 10), "an end is not part of a stretch");
        assert!(line.covers(25, 26), "two that overlap are one");
        assert!(!line.covers(30, 40));
        assert_eq!(line.free_from(0), Some(10));
        assert_eq!(line.free_from(12), Some(0));
        assert_eq!(line.free_from(30), Some(10));
        assert_eq!(line.free_from(50), None);
        assert_eq!(Spans::default().free_from(0), None);
    }
}
