//! When each sound of a syllable is sung.
//!
//! A sung note is felt where its vowel begins, so the consonants before
//! the vowel are sung ahead of the note and the ones after it close the
//! note. [`plan`] works that out for one note from its syllable and its
//! length alone, so it gives the same answer wherever playback starts.

use super::lyrics::{Cluster, MAX_CLUSTER, Manner, Nucleus, Sound, Syllable};

/// The furthest ahead of its note a syllable may begin, in seconds: what a
/// choir that plays back must be able to see ahead.
pub const MAX_LEAD: f64 = 0.15;
/// The least of a note left to what it holds while there is room for it.
const LEAST_HELD: f64 = 0.04;
/// The longest the mouth takes from one vowel of a diphthong to the other,
/// and the largest share of what is held it may take.
const MOVE: (f64, f64) = (0.12, 0.4);
/// How far closing consonants may be hurried on a note too short for them.
const MOST_HURRY: f64 = 0.4;

/// How long a consonant takes when nothing hurries it, in seconds.
fn length(sound: Sound) -> f64 {
    match (sound.manner(), sound.voiced()) {
        (Manner::Vowel, _) => 0.0,
        (Manner::Glide | Manner::Liquid, _) => 0.06,
        (Manner::Nasal, _) => 0.07,
        (Manner::Fricative, true) => 0.08,
        (Manner::Fricative, false) => 0.1,
        (Manner::Stop, true) => 0.06,
        (Manner::Stop, false) => 0.075,
        (Manner::Affricate, _) => 0.11,
    }
}

fn total(cluster: &Cluster) -> f64 {
    cluster.sounds().iter().copied().map(length).sum()
}

/// How far ahead of its note `syllable` begins: the caller cuts as much
/// off the end of a note that runs up to it.
pub fn lead(syllable: &Syllable) -> f64 {
    total(&syllable.onset).min(MAX_LEAD)
}

/// What the mouth does over a stretch of time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sung {
    /// One sound, held or passed through.
    Sound(Sound),
    /// On the way from one vowel to another.
    Moving { from: Sound, to: Sound },
    /// The vowel the choir is set to.
    Unwritten,
}

/// A stretch of a syllable. Times are seconds from the start of the note,
/// below zero ahead of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub sung: Sung,
    pub start: f64,
    pub end: f64,
}

/// The most spans a syllable has: two clusters and a diphthong.
pub const MAX_SPANS: usize = 2 * MAX_CLUSTER + 3;

/// A syllable laid out in time: spans end to end, earliest first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    spans: [Span; MAX_SPANS],
    len: usize,
}

impl Plan {
    pub fn spans(&self) -> &[Span] {
        &self.spans[..self.len]
    }

    /// Adds `sung` after the last span, up to `end`. A stretch of no
    /// length is left out.
    fn then(&mut self, sung: Sung, end: f64) {
        let start = self.end();
        if end > start {
            self.spans[self.len] = Span { sung, start, end };
            self.len += 1;
        }
    }

    fn end(&self) -> f64 {
        self.spans()
            .last()
            .map_or(self.spans[0].start, |span| span.end)
    }

    /// Adds the consonants of `cluster`, each `hurry` times its length.
    fn consonants(&mut self, cluster: &Cluster, hurry: f64) {
        for &sound in cluster.sounds() {
            self.then(Sung::Sound(sound), self.end() + length(sound) * hurry);
        }
    }
}

/// Lays `syllable` out over a note `length` seconds long, of which the
/// last `cut` seconds belong to the consonants that begin the next note
/// ([`lead`] of its syllable, less any silence between the two notes).
///
/// The held sound begins on the note. The consonants before it end there,
/// and the ones after it end with the note. On a note too short for all
/// of it, the closing consonants are hurried first, and then run past the
/// end of the note rather than go unsung.
pub fn plan(syllable: &Syllable, length: f64, cut: f64) -> Plan {
    let onset = total(&syllable.onset);
    let ahead = onset.min(MAX_LEAD);
    let blank = Span {
        sung: Sung::Unwritten,
        start: -ahead,
        end: -ahead,
    };
    let mut plan = Plan {
        spans: [blank; MAX_SPANS],
        len: 0,
    };
    if onset > 0.0 {
        plan.consonants(&syllable.onset, ahead / onset);
    }

    let room = (length - cut.max(0.0)).max(0.0);
    let coda = total(&syllable.coda);
    let closing = coda.min((room - LEAST_HELD).max(coda * MOST_HURRY));
    let held = (room - closing).max(0.0);
    hold(&mut plan, syllable.nucleus, held);
    if coda > 0.0 {
        plan.consonants(&syllable.coda, closing / coda);
    }
    plan
}

/// Adds what the syllable holds, from the start of the note for `held`
/// seconds.
fn hold(plan: &mut Plan, nucleus: Nucleus, held: f64) {
    match nucleus {
        Nucleus::Unwritten => plan.then(Sung::Unwritten, held),
        Nucleus::Held(sound) => plan.then(Sung::Sound(sound), held),
        Nucleus::Moving {
            from,
            to,
            holds_second,
        } => {
            let moving = MOVE.0.min(MOVE.1 * held);
            let begins = if holds_second { 0.0 } else { held - moving };
            plan.then(Sung::Sound(from), begins);
            plan.then(Sung::Moving { from, to }, begins + moving);
            plan.then(Sung::Sound(to), held);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(ipa: &str, length: f64, cut: f64) -> Plan {
        plan(&Syllable::parse(ipa), length, cut)
    }

    fn span_of(plan: &Plan, sung: Sung) -> Span {
        *plan.spans().iter().find(|span| span.sung == sung).unwrap()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn the_vowel_begins_on_the_note_and_consonants_frame_it() {
        let plan = planned("stɹɛŋθ", 1.0, 0.0);
        let sung: Vec<_> = plan.spans().iter().map(|span| span.sung).collect();
        let sounds = [
            Sound::S,
            Sound::T,
            Sound::R,
            Sound::Eh,
            Sound::Ng,
            Sound::Th,
        ];
        assert_eq!(sung, sounds.map(Sung::Sound));
        let vowel = span_of(&plan, Sung::Sound(Sound::Eh));
        assert!(close(vowel.start, 0.0));
        assert!(close(plan.spans().last().unwrap().end, 1.0));
        assert!(plan.spans()[0].start < 0.0);
    }

    #[test]
    fn spans_run_end_to_end_whatever_the_note() {
        for ipa in [
            "",
            "a",
            "la",
            "stɹɛŋθ",
            "maɪ",
            "maɪːn",
            "m",
            "tʃɜtʃ",
            "ŋkθs",
        ] {
            for length in [0.0, 0.01, 0.05, 0.2, 1.0, 30.0] {
                for cut in [0.0, 0.1, 0.5] {
                    let plan = planned(ipa, length, cut);
                    for pair in plan.spans().windows(2) {
                        assert!(close(pair[0].end, pair[1].start), "{ipa} {length} {cut}");
                    }
                    for span in plan.spans() {
                        assert!(span.end > span.start, "{ipa} {length} {cut}");
                    }
                    assert!(
                        plan.spans()
                            .first()
                            .is_none_or(|first| first.start >= -MAX_LEAD - 1e-9)
                    );
                }
            }
        }
    }

    #[test]
    fn a_long_cluster_begins_no_earlier_than_the_choir_can_see() {
        let syllable = Syllable::parse("spstɹa");
        assert!(close(lead(&syllable), MAX_LEAD));
        assert!(close(
            planned("spstɹa", 1.0, 0.0).spans()[0].start,
            -MAX_LEAD
        ));
        // A short one takes what it needs.
        assert!(close(lead(&Syllable::parse("la")), 0.06));
        assert!(close(lead(&Syllable::parse("a")), 0.0));
    }

    #[test]
    fn the_next_notes_consonants_take_the_end_of_this_one() {
        let alone = planned("lan", 1.0, 0.0);
        let followed = planned("lan", 1.0, 0.1);
        assert!(close(alone.spans().last().unwrap().end, 1.0));
        assert!(close(followed.spans().last().unwrap().end, 0.9));
        let n = |plan: &Plan| span_of(plan, Sung::Sound(Sound::N));
        assert!(close(
            n(&alone).end - n(&alone).start,
            n(&followed).end - n(&followed).start
        ));
    }

    #[test]
    fn a_diphthong_moves_as_the_note_ends_or_at_once() {
        let moving = Sung::Moving {
            from: Sound::A,
            to: Sound::Ih,
        };
        let late = planned("maɪ", 1.0, 0.0);
        assert!(close(span_of(&late, moving).start, 0.88));
        assert!(close(span_of(&late, moving).end, 1.0));
        assert!(
            !late
                .spans()
                .iter()
                .any(|span| span.sung == Sung::Sound(Sound::Ih))
        );

        let early = planned("maɪː", 1.0, 0.0);
        assert!(close(span_of(&early, moving).start, 0.0));
        assert!(close(span_of(&early, Sung::Sound(Sound::Ih)).end, 1.0));
        assert!(
            !early
                .spans()
                .iter()
                .any(|span| span.sung == Sung::Sound(Sound::A))
        );

        // On a short note the move takes its share and no more.
        let short = planned("aɪ", 0.1, 0.0);
        assert!(close(span_of(&short, moving).start, 0.06));
    }

    #[test]
    fn a_short_note_hurries_its_closing_consonants_and_then_runs_over() {
        let unhurried = total(&Syllable::parse("aŋkθs").coda);
        // Room for all of it.
        let roomy = planned("aŋkθs", unhurried + 0.2, 0.0);
        assert!(close(span_of(&roomy, Sung::Sound(Sound::A)).end, 0.2));
        // Hurried: the vowel keeps its least and the note still ends on time.
        let tight = planned("aŋkθs", 0.2, 0.0);
        assert!(close(
            span_of(&tight, Sung::Sound(Sound::A)).end,
            LEAST_HELD
        ));
        assert!(close(tight.spans().last().unwrap().end, 0.2));
        // Too short even so: no vowel, and the consonants run over.
        let tiny = planned("aŋkθs", 0.05, 0.0);
        assert!(
            !tiny
                .spans()
                .iter()
                .any(|span| span.sung == Sung::Sound(Sound::A))
        );
        assert!(close(
            tiny.spans().last().unwrap().end,
            unhurried * MOST_HURRY
        ));
    }

    #[test]
    fn nothing_written_holds_the_choirs_vowel_for_the_note() {
        let plan = planned("", 0.5, 0.0);
        assert_eq!(
            plan.spans(),
            [Span {
                sung: Sung::Unwritten,
                start: 0.0,
                end: 0.5
            }]
        );
        assert!(planned("", 0.0, 0.0).spans().is_empty());
    }
}
