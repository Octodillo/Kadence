//! When each sound of a syllable is sung.
//!
//! A sung note is felt where its vowel begins, so the consonants before
//! the vowel are sung ahead of the note and the ones after it close the
//! note. [`plan`] works that out for one note from its syllable and the
//! room around it alone, so it gives the same answer wherever playback
//! starts. A note with no known end can be planned open, and [`close`]
//! plans its end; the choir does not do so, since only written notes
//! have lyrics and their length is known.
//!
//! Two notes in a row share the time where they meet. [`given_up`] says
//! how much of the earlier note the later one's consonants get, and both
//! plans are made with that number. On notes too short for their words a
//! plan can still run on past its room, by [`MAX_TAIL`] at most. There the
//! later syllable wins: a singer leaves a plan where the next one begins.

use super::lyrics::{Cluster, MAX_CLUSTER, Manner, Nucleus, Sound, Syllable};

/// The furthest ahead of its note a syllable may begin, in seconds: what a
/// choir that plays back must be able to see ahead.
pub const MAX_LEAD: f64 = 0.15;
/// The furthest a plan may run on past the room it was given, in seconds:
/// consonants that begin late on a note with no room ahead of it, and a
/// full cluster of the longest consonants that closes it, all hurried.
pub const MAX_TAIL: f64 = (MAX_LEAD + MAX_CLUSTER as f64 * LONGEST) * MOST_HURRY;
/// The least of a note left to what it holds while there is room for it.
const LEAST_HELD: f64 = 0.04;
/// The longest that the vowel of a diphthong that is not held gets: the
/// second as the note ends, or the first before a second that is held.
/// The mouth sets off for the second where that begins, and in this
/// time the singer's tube gets nine tenths of the way there.
pub(super) const MOVE: f64 = 0.12;
/// The largest share of what is held that this vowel may take.
const MOVE_SHARE: f64 = 0.4;
/// How far consonants may be hurried where there is no room for them.
const MOST_HURRY: f64 = 0.4;
/// The largest share of a note that the next note's consonants may get.
const MOST_GIVEN_UP: f64 = 0.5;
/// How long the longest consonant takes.
pub(super) const LONGEST: f64 = 0.11;

/// How long a consonant takes when nothing hurries it, in seconds.
fn takes(sound: Sound) -> f64 {
    match (sound.manner(), sound.voiced()) {
        (Manner::Vowel, _) => 0.0,
        (Manner::Glide | Manner::Liquid, _) => 0.06,
        (Manner::Nasal, _) => 0.07,
        (Manner::Fricative, true) => 0.08,
        (Manner::Fricative, false) => 0.1,
        (Manner::Stop, true) => 0.06,
        (Manner::Stop, false) => 0.075,
        (Manner::Affricate, _) => LONGEST,
    }
}

fn total(cluster: &Cluster) -> f64 {
    cluster
        .sounds()
        .iter()
        .fold(0.0, |sum, &sound| sum + takes(sound))
}

/// A time that is not a number, or is below zero, is no time.
fn clean(seconds: f64) -> f64 {
    if seconds > 0.0 { seconds } else { 0.0 }
}

/// How far ahead of its note `syllable` begins where it has the room.
pub fn lead(syllable: &Syllable) -> f64 {
    total(&syllable.onset).min(MAX_LEAD)
}

/// How much of the end of a note `length` seconds long goes to the
/// consonants that begin the next note, which want `wanted` seconds of it
/// (their [`lead`], less any silence between the two notes). Never more
/// than half the note, so a short note keeps its vowel.
pub fn given_up(length: f64, wanted: f64) -> f64 {
    clean(wanted).min(clean(length) * MOST_GIVEN_UP)
}

/// The time a syllable has. Seconds; what is not a number or below zero
/// counts as zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// Free time before the note for the consonants that begin it: the
    /// silence before it and what the note before it has [`given_up`].
    /// Infinite when nothing comes before.
    pub ahead: f64,
    /// How long the note is. Infinite for a note that is still held and
    /// whose end is not known: it is planned without an end ([`close`]).
    pub length: f64,
    /// What the consonants of the next note want of this one's end: the
    /// `wanted` of [`given_up`], which decides what they get.
    pub cut: f64,
}

impl Room {
    /// A note of `length` seconds with nothing before or after it.
    pub fn alone(length: f64) -> Self {
        Self {
            ahead: f64::INFINITY,
            length,
            cut: 0.0,
        }
    }
}

/// What the mouth does over a stretch of time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sung {
    /// One sound, held or passed through.
    Sound(Sound),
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

/// The most spans a plan has: two clusters and the two of a diphthong.
pub const MAX_SPANS: usize = 2 * MAX_CLUSTER + 2;

/// A syllable laid out in time: spans end to end, earliest first, each
/// longer than nothing.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    start: f64,
    spans: [Span; MAX_SPANS],
    len: usize,
}

impl PartialEq for Plan {
    fn eq(&self, other: &Self) -> bool {
        self.start == other.start && self.spans() == other.spans()
    }
}

impl Plan {
    fn from(start: f64) -> Self {
        let blank = Span {
            sung: Sung::Unwritten,
            start,
            end: start,
        };
        Self {
            start,
            spans: [blank; MAX_SPANS],
            len: 0,
        }
    }

    pub fn spans(&self) -> &[Span] {
        &self.spans[..self.len]
    }

    /// The vowels that are sung, in their order. A lyric that names none
    /// has none here.
    pub fn vowels(&self) -> impl Iterator<Item = Sound> + '_ {
        let of = |span: &Span| match span.sung {
            Sung::Sound(sound) => sound.is_vowel().then_some(sound),
            Sung::Unwritten => None,
        };
        self.spans().iter().filter_map(of)
    }

    /// Where the plan begins, also when it has no span.
    pub fn start(&self) -> f64 {
        self.start
    }

    /// Where the last span ends.
    pub fn end(&self) -> f64 {
        self.spans().last().map_or(self.start, |span| span.end)
    }

    /// Adds `sung` after the last span, up to `end`. A stretch of no
    /// length is left out.
    fn then(&mut self, sung: Sung, end: f64) {
        let start = self.end();
        if end > start && self.len < MAX_SPANS {
            self.spans[self.len] = Span { sung, start, end };
            self.len += 1;
        }
    }

    /// Adds the consonants of `cluster` after the last span, sharing the
    /// time up to `end` by how long each takes. The last ends at `end`
    /// exactly.
    fn consonants(&mut self, cluster: &Cluster, end: f64) {
        let (start, all) = (self.end(), total(cluster));
        let mut sung = 0.0;
        for (i, &sound) in cluster.sounds().iter().enumerate() {
            sung += takes(sound);
            let last = i + 1 == cluster.sounds().len();
            let ends = if last {
                end
            } else {
                start + (end - start) * sung / all
            };
            self.then(Sung::Sound(sound), ends);
        }
    }

    /// Adds what the syllable holds, after the last span and up to `end`.
    fn hold(&mut self, nucleus: Nucleus, end: f64) {
        match nucleus {
            Nucleus::Unwritten => self.then(Sung::Unwritten, end),
            Nucleus::Held(sound) => self.then(Sung::Sound(sound), end),
            Nucleus::Moving {
                from,
                to,
                holds_second,
            } => {
                let start = self.end();
                let brief = MOVE.min(MOVE_SHARE * (end - start));
                let second_from = if holds_second {
                    start + brief
                } else {
                    end - brief
                };
                self.then(Sung::Sound(from), second_from);
                self.then(Sung::Sound(to), end);
            }
        }
    }
}

/// Lays `syllable` out over a note with `room` around it.
///
/// The consonants before the held sound end where the note starts and the
/// held sound begins there, exactly. The consonants after it end where
/// the note does, less what the next note is [`given_up`].
///
/// Where the room is too small, consonants are hurried, to [`MOST_HURRY`]
/// of their length at most, and are then late rather than unsung: with
/// less room ahead than that, the held sound begins after the start of
/// the note, and on a note too short for its closing consonants they run
/// on past its end. A plan never runs more than [`MAX_TAIL`] past its
/// room.
pub fn plan(syllable: &Syllable, room: Room) -> Plan {
    let onset = total(&syllable.onset);
    let ahead = lead(syllable).min(clean(room.ahead));
    let mut plan = Plan::from(-ahead);
    // The held sound is on the note unless its consonants cannot be
    // hurried into the room ahead.
    let opening = ahead.max(onset.min(MAX_LEAD) * MOST_HURRY);
    let held_from = if opening > ahead {
        opening - ahead
    } else {
        0.0
    };
    plan.consonants(&syllable.onset, held_from);

    let length = clean(room.length);
    if length == f64::INFINITY {
        plan.hold(syllable.nucleus, f64::INFINITY);
        return plan;
    }
    let free = (length - given_up(length, room.cut) - held_from).max(0.0);
    let coda = total(&syllable.coda);
    let closing = coda.min((free - LEAST_HELD).max(coda * MOST_HURRY));
    let held_to = held_from + (free - closing).max(0.0);
    plan.hold(syllable.nucleus, held_to);
    plan.consonants(&syllable.coda, held_to + closing);
    plan
}

/// Ends a note that was planned without an end, `at` seconds after its
/// start: a diphthong that held its first vowel moves to its second, and
/// the closing consonants follow, unhurried.
pub fn close(syllable: &Syllable, at: f64) -> Plan {
    let mut plan = Plan::from(clean(at));
    if let Nucleus::Moving {
        to,
        holds_second: false,
        ..
    } = syllable.nucleus
    {
        plan.then(Sung::Sound(to), plan.end() + MOVE);
    }
    plan.consonants(&syllable.coda, plan.end() + total(&syllable.coda));
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(ipa: &str, length: f64, cut: f64) -> Plan {
        let room = Room {
            cut,
            ..Room::alone(length)
        };
        plan(&Syllable::parse(ipa), room)
    }

    fn span_of(plan: &Plan, sung: Sung) -> Span {
        *plan.spans().iter().find(|span| span.sung == sung).unwrap()
    }

    fn sings(plan: &Plan, sound: Sound) -> bool {
        plan.spans()
            .iter()
            .any(|span| span.sung == Sung::Sound(sound))
    }

    fn close_to(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    const LYRICS: [&str; 12] = [
        "",
        "a",
        "la",
        "stɹɛŋθ",
        "maɪ",
        "maɪːn",
        "m",
        "tʃɜtʃ",
        "aŋkθs",
        "vfflaɪː",
        "spstɹaɪmpst",
        "tʃtʃtʃtʃatʃtʃtʃtʃ",
    ];
    const TIMES: [f64; 12] = [
        0.0,
        1e-12,
        0.01,
        0.05,
        0.125,
        0.2,
        1.0,
        30.0,
        f64::INFINITY,
        -1.0,
        f64::NAN,
        1e16,
    ];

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
        assert_eq!(span_of(&plan, Sung::Sound(Sound::Eh)).start, 0.0);
        assert_eq!(plan.end(), 1.0);
        assert!(close_to(plan.start(), -0.235_f64.min(MAX_LEAD)));
    }

    #[test]
    fn the_held_sound_begins_at_exactly_the_start_of_the_note() {
        for ipa in LYRICS {
            let syllable = Syllable::parse(ipa);
            let plan = planned(ipa, 1.0, 0.0);
            let held = plan.spans()[syllable.onset.sounds().len()];
            assert_eq!(held.start, 0.0, "{ipa}");
        }
        // Also the first vowel of a diphthong that holds its second.
        let held = span_of(&planned("vfflaɪː", 1.0, 0.0), Sung::Sound(Sound::A));
        assert_eq!((held.start, held.end), (0.0, MOVE));
    }

    #[test]
    fn spans_run_end_to_end_within_bounds_whatever_the_room() {
        for ipa in LYRICS {
            let syllable = Syllable::parse(ipa);
            for length in TIMES {
                for cut in TIMES {
                    for ahead in TIMES {
                        let room = Room { ahead, length, cut };
                        let plan = plan(&syllable, room);
                        let told = format!("{ipa} {room:?}");
                        assert!(plan.spans().len() <= MAX_SPANS, "{told}");
                        assert!(plan.start() >= -MAX_LEAD && plan.start() <= 0.0, "{told}");
                        let mut at = plan.start();
                        for span in plan.spans() {
                            assert_eq!(span.start, at, "{told}");
                            assert!(span.end > span.start, "{told}");
                            at = span.end;
                        }
                        if length.is_finite() {
                            let room = clean(length) - given_up(length, cut);
                            assert!(
                                plan.end() <= room + MAX_TAIL + 1e-9,
                                "{told}: {}",
                                plan.end()
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_plan_has_at_most_two_clusters_and_a_diphthong() {
        let fullest = planned("spstɹaɪmpst", 2.0, 0.0);
        assert_eq!(fullest.spans().len(), MAX_SPANS);
    }

    #[test]
    fn a_long_cluster_begins_no_earlier_than_the_choir_can_see() {
        let syllable = Syllable::parse("spstɹa");
        assert_eq!(lead(&syllable), MAX_LEAD);
        assert_eq!(planned("spstɹa", 1.0, 0.0).start(), -MAX_LEAD);
        // A short one takes what it needs.
        assert_eq!(lead(&Syllable::parse("la")), 0.06);
        assert_eq!(lead(&Syllable::parse("a")).to_bits(), 0.0_f64.to_bits());
    }

    #[test]
    fn consonants_are_hurried_into_the_room_ahead_and_are_late_without_any() {
        let syllable = Syllable::parse("sa");
        let with = |ahead| {
            let room = Room {
                ahead,
                ..Room::alone(1.0)
            };
            plan(&syllable, room)
        };
        let vowel = |plan: &Plan| span_of(plan, Sung::Sound(Sound::A));
        // Room for all of it, and room for half: the vowel is on the note.
        assert_eq!((with(1.0).start(), vowel(&with(1.0)).start), (-0.1, 0.0));
        assert_eq!((with(0.05).start(), vowel(&with(0.05)).start), (-0.05, 0.0));
        // None: the consonant is hurried as far as it goes, then the vowel waits.
        assert_eq!(with(0.0).start(), 0.0);
        assert!(close_to(vowel(&with(0.0)).start, 0.1 * MOST_HURRY));
        assert!(close_to(vowel(&with(0.01)).start, 0.1 * MOST_HURRY - 0.01));
    }

    #[test]
    fn the_next_notes_consonants_take_the_end_of_this_one() {
        let alone = planned("lan", 1.0, 0.0);
        let followed = planned("lan", 1.0, 0.1);
        assert_eq!(alone.end(), 1.0);
        assert!(close_to(followed.end(), 0.9));
        let n = |plan: &Plan| span_of(plan, Sung::Sound(Sound::N));
        assert!(close_to(
            n(&alone).end - n(&alone).start,
            n(&followed).end - n(&followed).start
        ));
    }

    #[test]
    fn a_short_note_gives_up_half_at_most_and_keeps_its_vowel() {
        assert_eq!(given_up(1.0, 0.15), 0.15);
        assert_eq!(given_up(0.125, 0.15), 0.0625);
        assert_eq!(given_up(f64::INFINITY, 0.15), 0.15);
        assert_eq!(given_up(0.125, f64::NAN), 0.0);
        // A run of sixteenths at 120 beats a minute: each syllable gets what
        // the one before it gave up, and each still sings its vowel.
        let syllable = Syllable::parse("stɹa");
        let given = given_up(0.125, lead(&syllable));
        let room = Room {
            ahead: given,
            length: 0.125,
            cut: lead(&syllable),
        };
        let plan = plan(&syllable, room);
        assert_eq!(plan.start(), -given);
        let vowel = span_of(&plan, Sung::Sound(Sound::A));
        assert_eq!(vowel.start, 0.0);
        assert_eq!(vowel.end, 0.125 - given);
    }

    #[test]
    fn a_diphthong_moves_as_the_note_ends_or_at_once() {
        let (first, second) = (Sung::Sound(Sound::A), Sung::Sound(Sound::Ih));
        let late = planned("maɪ", 1.0, 0.0);
        assert_eq!(span_of(&late, first).start, 0.0);
        assert_eq!(span_of(&late, second).start, 0.88);
        assert_eq!(span_of(&late, second).end, 1.0);

        // Held on its second vowel, it still begins on its first.
        let early = planned("maɪː", 1.0, 0.0);
        assert_eq!(span_of(&early, first).start, 0.0);
        assert_eq!(span_of(&early, second).start, 0.12);
        assert_eq!(span_of(&early, second).end, 1.0);

        // On a short note the vowel that is not held takes its share and
        // no more.
        let short = planned("aɪ", 0.1, 0.0);
        assert!(close_to(span_of(&short, second).start, 0.06));
        let short = planned("aɪː", 0.1, 0.0);
        assert!(close_to(span_of(&short, second).start, 0.04));
    }

    #[test]
    fn a_short_note_hurries_its_closing_consonants_and_then_runs_over() {
        let unhurried = total(&Syllable::parse("aŋkθs").coda);
        // Room for all of it.
        let roomy = planned("aŋkθs", unhurried + 0.2, 0.0);
        assert!(close_to(span_of(&roomy, Sung::Sound(Sound::A)).end, 0.2));
        // Hurried: the vowel keeps its least and the note still ends on time.
        let tight = planned("aŋkθs", 0.2, 0.0);
        assert!(close_to(
            span_of(&tight, Sung::Sound(Sound::A)).end,
            LEAST_HELD
        ));
        assert_eq!(tight.end(), 0.2);
        // Too short even so: no vowel, and the consonants run over.
        let tiny = planned("aŋkθs", 0.05, 0.0);
        assert!(!sings(&tiny, Sound::A));
        assert!(close_to(tiny.end(), unhurried * MOST_HURRY));
    }

    #[test]
    fn the_furthest_a_plan_runs_over_is_the_stated_tail() {
        let room = Room {
            ahead: 0.0,
            length: 0.0,
            cut: 0.0,
        };
        let worst = plan(&Syllable::parse("tʃtʃtʃtʃatʃtʃtʃtʃ"), room);
        assert!(close_to(worst.end(), MAX_TAIL));
    }

    #[test]
    fn a_note_without_a_known_end_is_held_open_and_closed_later() {
        let syllable = Syllable::parse("laɪn");
        let open = plan(&syllable, Room::alone(f64::INFINITY));
        let sung: Vec<_> = open.spans().iter().map(|span| span.sung).collect();
        assert_eq!(sung, [Sung::Sound(Sound::L), Sung::Sound(Sound::A)]);
        assert_eq!(open.end(), f64::INFINITY);

        let closed = close(&syllable, 2.0);
        let spans = [
            Span {
                sung: Sung::Sound(Sound::Ih),
                start: 2.0,
                end: 2.0 + MOVE,
            },
            Span {
                sung: Sung::Sound(Sound::N),
                start: 2.0 + MOVE,
                end: 2.0 + MOVE + 0.07,
            },
        ];
        assert_eq!(closed.spans(), spans);

        // A second vowel written long is reached at once and held open.
        let early = plan(&Syllable::parse("laɪːn"), Room::alone(f64::INFINITY));
        assert_eq!(early.spans().last().unwrap().sung, Sung::Sound(Sound::Ih));
        assert_eq!(close(&Syllable::parse("laɪːn"), 2.0).spans().len(), 1);
        // Nothing to close.
        assert!(close(&Syllable::parse("la"), 2.0).spans().is_empty());
        assert_eq!(close(&Syllable::parse("la"), 2.0).start(), 2.0);
    }

    #[test]
    fn a_length_that_is_no_time_is_a_note_of_no_length() {
        for length in [f64::NAN, -1.0] {
            assert_eq!(planned("lan", length, 0.0), planned("lan", 0.0, 0.0));
        }
        assert_eq!(planned("lan", 1.0, f64::NAN), planned("lan", 1.0, 0.0));
        assert_eq!(planned("lan", 1.0, -3.0), planned("lan", 1.0, 0.0));
    }

    #[test]
    fn nothing_written_holds_the_choirs_vowel_for_the_note() {
        let plan = planned("", 0.5, 0.0);
        let whole = Span {
            sung: Sung::Unwritten,
            start: 0.0,
            end: 0.5,
        };
        assert_eq!(plan.spans(), [whole]);
        assert!(planned("", 0.0, 0.0).spans().is_empty());
    }
}
