//! How a singer's mouth moves through a syllable: from the plan of a
//! lyric ([`super::phrase`]) and the way each sound is made
//! ([`super::consonants`]) to what the singer does at each moment.
//!
//! Every sound has a pose it is held in. The mouth moves on to the next
//! one over the last moments of each span, so a sound is fully formed
//! where its span begins: the vowel at the start of the note. A stop is
//! let go the same way, with the burst of the air it held.

use super::consonants::{Around, BURST_OVER, Pose, burst, glides_from, held, let_go};
use super::lyrics::{Manner, Sound};
use super::phrase::{Plan, Span, Sung};
use super::vowels::Mouth;

/// How long the mouth takes from one sound to the next, in seconds, where
/// the span it leaves is long enough: never more than half of it.
const MOVES_ON: f64 = 0.025;
/// A stop is let go faster than that.
const LETS_GO: f64 = 0.015;
/// The share of tʃ and dʒ that is held shut before the hiss.
const HELD_SHUT: f64 = 0.4;

/// Eases from 0 to 1: no jolt where a move starts or ends.
fn eased(x: f64) -> f32 {
    let x = x.clamp(0.0, 1.0);
    (x * x * (3.0 - 2.0 * x)) as f32
}

fn is_stop(sung: Sung) -> Option<Sound> {
    match sung {
        Sung::Sound(sound) if sound.manner() == Manner::Stop => Some(sound),
        _ => None,
    }
}

/// The stop of `span` and when it is let go.
fn let_go_at(span: &Span) -> Option<(Sound, f64)> {
    is_stop(span.sung).map(|stop| (stop, moves_on_at(span)))
}

/// When the mouth begins to move on from `span`.
fn moves_on_at(span: &Span) -> f64 {
    let takes = if is_stop(span.sung).is_some() {
        LETS_GO
    } else {
        MOVES_ON
    };
    span.end - takes.min((span.end - span.start) / 2.0)
}

/// Whether the mouth keeps one pose for as long as `sung` lasts, until it
/// moves on.
fn is_still(sung: Sung) -> bool {
    match sung {
        Sung::Unwritten => true,
        Sung::Sound(sound) => sound.manner() != Manner::Affricate,
        Sung::Moving { .. } => true,
    }
}

/// Whether `sung` is what a syllable holds, not a consonant around it.
fn is_held(sung: &Sung) -> bool {
    match *sung {
        Sung::Unwritten | Sung::Moving { .. } => true,
        Sung::Sound(sound) => sound.is_vowel(),
    }
}

/// What the syllable of `spans` holds, in order.
fn holds(spans: &[Span]) -> impl Iterator<Item = Sung> + '_ {
    spans.iter().map(|span| span.sung).filter(is_held)
}

/// Until when two plans of one note have a singer do the same, `None`
/// when they are the same plan: how far a note that is being sung can be
/// laid out anew without a jump of the mouth.
pub(crate) fn same_until(a: &Plan, b: &Plan) -> Option<f64> {
    if a.start() != b.start() {
        return Some(f64::NEG_INFINITY);
    }
    let (ours, theirs) = (a.spans(), b.spans());
    // A consonant is made in the mouth of the vowel beside it, so where
    // one plan has no time left for a vowel that the other holds, its
    // consonants are others from the start.
    if !holds(ours).eq(holds(theirs)) {
        return Some(a.start());
    }
    let same = ours.iter().zip(theirs).take_while(|(a, b)| a == b).count();
    match (ours.get(same), theirs.get(same)) {
        (None, None) => None,
        // A sound that is still while it lasts is the same sound in a
        // longer span, until the mouth moves on from the shorter one.
        (Some(a), Some(b)) if a.sung == b.sung && a.start == b.start && is_still(a.sung) => {
            Some(moves_on_at(a).min(moves_on_at(b)))
        }
        // Another sound follows: the mouth moves on to it from the span
        // before, which is the same in both.
        _ => Some(
            same.checked_sub(1)
                .map_or(a.start(), |i| moves_on_at(&ours[i])),
        ),
    }
}

/// The vowel a consonant in span `at` is made in the mouth of: the one
/// that follows it, or else the one before it.
fn vowel_beside(spans: &[Span], at: usize, unwritten: Sound) -> Sound {
    let vowel = |span: &Span, leaving: bool| match span.sung {
        Sung::Unwritten => Some(unwritten),
        Sung::Sound(sound) => sound.is_vowel().then_some(sound),
        Sung::Moving { from, to } => Some(if leaving { to } else { from }),
    };
    let after = spans[at..].iter().find_map(|span| vowel(span, false));
    after
        .or_else(|| spans[..at].iter().rev().find_map(|span| vowel(span, true)))
        .unwrap_or(unwritten)
}

/// What a singer does `t` seconds from the start of a note that sings
/// `plan`. `unwritten` is the vowel of a lyric that names none, and
/// `mouth_of` the singer's mouth for a vowel on this note.
pub(crate) fn pose_at(
    plan: &Plan,
    t: f64,
    unwritten: Sound,
    mouth_of: impl Fn(Sound) -> Mouth,
) -> Pose {
    let spans = plan.spans();
    let Some(last) = spans.len().checked_sub(1) else {
        return Pose::sung(mouth_of(unwritten));
    };
    let at = spans.iter().position(|span| t < span.end).unwrap_or(last);
    // The mouths the sound of span `i` is made from, when it is `sound`.
    let around = |i: usize, sound: Sound| {
        let vowel = mouth_of(vowel_beside(spans, i, unwritten));
        Around {
            vowel,
            glide: glides_from(sound).map_or(vowel, &mouth_of),
        }
    };
    // The pose of span `i` at `t`, which matters for the two kinds that
    // change while they last.
    let pose = |i: usize, t: f64| {
        let span = &spans[i];
        let through = (t - span.start) / (span.end - span.start);
        match span.sung {
            Sung::Unwritten => Pose::sung(mouth_of(unwritten)),
            // The mouth has set off for the second vowel: the tube takes
            // its time getting there.
            Sung::Moving { to, .. } => Pose::sung(mouth_of(to)),
            Sung::Sound(sound) if sound.is_vowel() => Pose::sung(mouth_of(sound)),
            Sung::Sound(sound) => {
                let around = around(i, sound);
                let shut = held(sound, &around);
                match let_go(sound, &around) {
                    Some(hiss) => {
                        let opening = (through - HELD_SHUT) / (1.0 - HELD_SHUT) * 4.0;
                        shut.toward(&hiss, eased(opening))
                    }
                    None => shut,
                }
            }
        }
    };

    let span = &spans[at];
    let moves_on = moves_on_at(span);
    let moved = eased((t - moves_on) / (span.end - moves_on));
    let here = pose(at, t.min(span.end));
    let mut now = if at < last {
        here.toward(&pose(at + 1, spans[at + 1].start), moved)
    } else if let Some(stop) = is_stop(span.sung) {
        // The last stop of a syllable is let go into the open mouth.
        here.toward(&Pose::silent(around(at, stop).vowel), moved)
    } else {
        here
    };

    // Past the end of the lyric the air is spent: a hiss stops there, and
    // what is left of the voice is the note's to let die away.
    let spent = eased((t - spans[last].end) / LETS_GO);
    now.hiss *= 1.0 - spent;
    now.puff *= 1.0 - spent;

    // What every stop adds whose letting go still sounds.
    for (stop, since) in spans[..=at].iter().filter_map(let_go_at) {
        let (hiss, puff, voice) = burst(stop, (t - since) as f32);
        now.hiss += hiss;
        now.puff += puff;
        now.voice *= voice;
    }
    now
}

/// Until when [`pose_at`] gives the pose it gives at `t`: the time the
/// mouth moves on from a sound that is held still, and `t` itself where
/// something is moving. A singer that holds a vowel has nothing to work
/// out until then, and none after its lyric is over.
pub(crate) fn still_until(plan: &Plan, t: f64) -> f64 {
    let spans = plan.spans();
    // No stop that was let go still sounds.
    let bursts = spans.iter().filter_map(let_go_at);
    let quiet = bursts
        .map(|(_, since)| since + f64::from(BURST_OVER))
        .all(|over| t >= over || t < over - f64::from(BURST_OVER));
    let Some(span) = spans.iter().find(|span| t < span.end) else {
        // After the lyric, once the air is spent.
        let spent = spans.last().is_none_or(|last| t >= last.end + LETS_GO);
        return if spent && quiet { f64::INFINITY } else { t };
    };
    if is_still(span.sung) && quiet && t >= span.start {
        moves_on_at(span).max(t)
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::choir::lyrics::Syllable;
    use crate::devices::choir::phrase::{Room, plan};
    use crate::devices::choir::vowels::Voices;

    fn mouth_of(sound: Sound) -> Mouth {
        Voices::Tenors.mouth(sound, 55.0, 196.0)
    }

    fn sung(ipa: &str, length: f64) -> Plan {
        plan(&Syllable::parse(ipa), Room::alone(length))
    }

    fn at(plan: &Plan, t: f64) -> Pose {
        pose_at(plan, t, Sound::Ah, mouth_of)
    }

    #[test]
    fn the_vowel_is_fully_formed_where_the_note_starts() {
        for ipa in ["la", "ma", "sa", "ta", "stɹa", "tʃa", "a"] {
            let plan = sung(ipa, 0.5);
            assert_eq!(
                at(&plan, 0.0).mouth,
                mouth_of(Sound::A),
                "{ipa}: {:?}",
                plan.spans()
            );
            assert_eq!(at(&plan, 0.2), Pose::sung(mouth_of(Sound::A)), "{ipa}");
        }
    }

    #[test]
    fn a_lyric_without_a_vowel_is_sung_on_the_vowel_of_the_choir() {
        let plan = sung("", 0.5);
        assert_eq!(at(&plan, 0.1), Pose::sung(mouth_of(Sound::Ah)));
        let hummed = sung("m", 0.5);
        let m = at(&hummed, hummed.start() + 0.01);
        assert_eq!((m.mouth.lips, m.mouth.nose), (0.0, 1.0));
        assert_eq!(m.mouth.tongue, mouth_of(Sound::Ah).tongue);
    }

    #[test]
    fn two_plans_are_the_same_until_the_time_given_whatever_differs() {
        let lyrics = [
            "",
            "ɑ",
            "lɑ",
            "ɑt",
            "tɑt",
            "m",
            "stɹɑŋks",
            "aɪ",
            "aɪː",
            "splaɪnts",
            "tʃaɪːtʃ",
            "dʒɑdʒ",
            "aɪːŋkts",
            "pɑp",
            "hm",
        ];
        let cuts = [0.0, 0.01, 0.03, 0.06, 0.1, 0.15];
        let mut differ = 0;
        for ipa in lyrics {
            let syllable = Syllable::parse(ipa);
            for length in [0.03, 0.08, 0.12, 0.2, 0.3, 0.45, 0.7, 1.2] {
                for ahead in [0.0, 0.04, 0.2] {
                    let planned = |cut| plan(&syllable, Room { ahead, length, cut });
                    for (a, b) in cuts
                        .iter()
                        .flat_map(|&a| cuts.map(|b| (planned(a), planned(b))))
                    {
                        let Some(until) = same_until(&a, &b) else {
                            assert_eq!(a, b);
                            continue;
                        };
                        assert_ne!(a, b);
                        assert_eq!(same_until(&b, &a), Some(until));
                        differ += 1;
                        let mut t = a.start();
                        while t < until {
                            for unwritten in [Sound::Ah, Sound::I] {
                                let pose = |plan| pose_at(plan, t, unwritten, mouth_of);
                                assert_eq!(pose(&a), pose(&b), "{ipa} {length} {ahead} at {t}");
                            }
                            t += 0.0007;
                        }
                    }
                }
            }
        }
        assert!(differ > 1000, "{differ}");
        // And no earlier than need be: a vowel held for longer is the
        // same until the mouth moves on from the shorter one.
        let (long, short) = (sung("lɑ", 1.0), sung("lɑ", 0.9));
        assert_eq!(same_until(&long, &short), Some(0.9 - MOVES_ON));
        // Plans that begin at different times have nothing the same.
        let late = plan(
            &Syllable::parse("lɑ"),
            Room {
                ahead: 0.0,
                length: 1.0,
                cut: 0.0,
            },
        );
        assert_eq!(same_until(&long, &late), Some(f64::NEG_INFINITY));
    }

    #[test]
    fn the_mouth_never_jumps() {
        for ipa in [
            "la",
            "stɹɛŋθ",
            "tʃɜtʃ",
            "aɪ",
            "waʊ",
            "hæpt",
            "ŋkθs",
            "dʒʌdʒd",
            "bɔɪz",
            "tʃkpe",
            "vkbltʃ",
            "ɑkt",
        ] {
            for length in [0.6, 0.12] {
                let plan = sung(ipa, length);
                let step = 0.0005;
                let mut before = at(&plan, plan.start() - 0.01);
                let mut t = plan.start() - 0.01;
                while t < plan.end() + 0.1 {
                    t += step;
                    let now = at(&plan, t);
                    let (a, b) = (before.mouth, now.mouth);
                    // Half a millisecond is a fiftieth of the fastest move
                    // of sounds that have their time; hurried ones may
                    // move three times as fast.
                    let hurry = if length < 0.5 { 3.0 } else { 1.0 };
                    let far = |x: f32, y: f32, most: f32| (x - y).abs() > most * hurry;
                    let jumped = far(a.lips, b.lips, 0.6)
                    || far(a.shut, b.shut, 0.1)
                    || far(a.nose, b.nose, 0.1)
                    || far(a.tongue, b.tongue, 0.03)
                    || far(a.touch, b.touch, 0.03)
                    || far(a.gap, b.gap, 0.5)
                    || far(before.voice, now.voice, 0.1)
                    // A burst rises in 2 ms, the puff after it in 6.
                    || far(before.hiss, now.hiss, 0.15)
                    || far(before.puff, now.puff, 0.1);
                    assert!(!jumped, "{ipa} at {t}: {before:?} to {now:?}");
                    before = now;
                }
            }
        }
    }

    #[test]
    fn after_the_lyric_no_air_is_left() {
        for ipa in ["ɑs", "ɑf", "ɑh", "ɑz", "ɑkt", "ɑp"] {
            let plan = sung(ipa, 0.5);
            let after = at(&plan, plan.end() + 0.2);
            assert_eq!((after.hiss, after.puff), (0.0, 0.0), "{ipa}");
            assert_eq!(still_until(&plan, plan.end() + 0.2), f64::INFINITY, "{ipa}");
        }
        // A hiss that ends a lyric is over 30 ms after it.
        let plan = sung("ɑs", 0.5);
        assert!(at(&plan, plan.end() - 0.02).hiss > 0.2);
        assert_eq!(at(&plan, plan.end() + 0.03).hiss, 0.0);
    }

    #[test]
    fn a_stop_is_shut_and_then_let_go_with_a_burst() {
        let plan = sung("ta", 0.5);
        let t = plan.spans()[0];
        let held = at(&plan, t.start + 0.01);
        assert_eq!((held.mouth.shut, held.voice, held.hiss), (1.0, 0.0, 0.0));
        let let_go = at(&plan, t.end - LETS_GO + 0.003);
        assert!(let_go.hiss > 0.2, "{let_go:?}");
        assert!(let_go.mouth.shut < 1.0);
        // The voice waits for the puff, and is all there soon after.
        assert!(at(&plan, 0.0).voice < 0.5);
        assert!(at(&plan, 0.0).puff > 0.0);
        assert_eq!(at(&plan, 0.2), Pose::sung(mouth_of(Sound::A)));
        // b does not hold it back.
        assert!(at(&sung("ba", 0.5), 0.0).voice > 0.95);
    }

    #[test]
    fn the_last_stop_of_a_syllable_opens_into_silence() {
        let plan = sung("at", 0.5);
        let after = at(&plan, plan.end() + 0.05);
        assert_eq!(after.voice, 0.0);
        assert_eq!(after.mouth.shut, 0.0);
        assert!(after.hiss < 1e-2, "{after:?}");
        // Any other sound is held to the end, and fades with the note.
        let hummed = sung("am", 0.5);
        let after = at(&hummed, hummed.end() + 0.05);
        assert_eq!((after.mouth.lips, after.voice), (0.0, 1.0));
    }

    #[test]
    fn a_pose_holds_for_as_long_as_it_is_said_to() {
        for ipa in [
            "lɑ",
            "stɹaɪndʒ",
            "ɑt",
            "tʃi",
            "pɑp",
            "m",
            "aɪː",
            "ɑs",
            "hju",
            "kɑ",
            "tɑ",
            "ɑkn",
            "xk",
        ] {
            for length in [0.019, 0.03, 0.05, 0.1, 0.4, 2.0] {
                let plan = sung(ipa, length);
                let mut still = 0;
                for step in 0..2000 {
                    let t = plan.start() - 0.01 + f64::from(step) * 0.0013;
                    let until = still_until(&plan, t);
                    assert!(until >= t, "{ipa}");
                    let later = [0.25, 0.5, 0.999].map(|part| t + (until.min(t + 5.0) - t) * part);
                    for later in later {
                        assert_eq!(
                            at(&plan, later),
                            at(&plan, t),
                            "{ipa} {length}: {t} {later}"
                        );
                    }
                    still += usize::from(until > t);
                }
                assert!(still > 0, "{ipa} {length}: never still");
            }
        }
        // A held vowel is still for nearly all of its note.
        let plan = sung("lɑ", 2.0);
        assert!(still_until(&plan, 0.01) > 1.9);
    }

    #[test]
    fn ch_is_shut_first_and_hisses_after() {
        let plan = sung("tʃa", 0.5);
        let ch = plan.spans()[0];
        let length = ch.end - ch.start;
        let shut = at(&plan, ch.start + 0.2 * length);
        assert_eq!((shut.mouth.shut, shut.hiss), (1.0, 0.0));
        let hissing = at(&plan, ch.start + 0.7 * length);
        assert!(
            hissing.hiss > 0.2 && hissing.mouth.shut < 1.0,
            "{hissing:?}"
        );
    }

    #[test]
    fn a_consonant_before_the_vowel_takes_its_mouth_and_one_after_keeps_it() {
        let plan = sung("maɪm", 0.6);
        let (first, last) = (plan.spans()[0], *plan.spans().last().unwrap());
        let before = at(&plan, first.start + 0.005).mouth;
        let after = at(&plan, last.end - 0.001).mouth;
        assert_eq!(before.tongue, mouth_of(Sound::A).tongue);
        assert_eq!(after.tongue, mouth_of(Sound::Ih).tongue);
    }

    #[test]
    fn a_diphthong_sets_off_for_its_second_vowel() {
        let plan = sung("aɪ", 0.6);
        let moving = plan
            .spans()
            .iter()
            .find(|span| matches!(span.sung, Sung::Moving { .. }))
            .unwrap();
        // The way there is the tube's, which glides.
        for t in [moving.start + 0.03, (moving.start + moving.end) / 2.0] {
            assert_eq!(at(&plan, t).mouth, mouth_of(Sound::Ih), "{t}");
        }
        assert_eq!(at(&plan, moving.start - 0.03).mouth, mouth_of(Sound::A));
        assert_eq!(still_until(&plan, moving.start + 0.03), moves_on_at(moving));
    }
}
