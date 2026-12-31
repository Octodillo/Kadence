//! How a singer makes each consonant: where the mouth narrows or shuts,
//! whether the voice sounds, how much air hisses through and whether the
//! way to the nose is open.
//!
//! A consonant is made in the mouth of the vowel beside it: the lips shut
//! for "m" while the tongue already lies where "a" needs it. So a
//! consonant here is a change to a vowel's mouth, not a mouth of its own.

use super::lyrics::{Manner, Sound};
use super::vowels::Mouth;

/// What a singer does at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pose {
    pub mouth: Mouth,
    /// How much of the voice sounds, 0 to 1.
    pub voice: f32,
    /// How loud air hisses at the narrowest place of the mouth.
    pub hiss: f32,
    /// How loud air rushes through the open voice box: h, and the puff
    /// after p, t and k.
    pub puff: f32,
}

impl Pose {
    /// A vowel: the voice alone, in this mouth.
    pub fn sung(mouth: Mouth) -> Self {
        Self {
            mouth,
            voice: 1.0,
            hiss: 0.0,
            puff: 0.0,
        }
    }

    /// The same mouth with no sound in it.
    pub fn silent(mouth: Mouth) -> Self {
        Self {
            voice: 0.0,
            ..Self::sung(mouth)
        }
    }

    /// The pose `t` of the way from this one to `to` (0 to 1).
    pub fn toward(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            mouth: self.mouth.toward(&to.mouth, t),
            voice: mix(self.voice, to.voice),
            hiss: mix(self.hiss, to.hiss),
            puff: mix(self.puff, to.puff),
        }
    }
}

/// The mouths a consonant is made from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Around {
    /// Of the vowel beside it.
    pub vowel: Mouth,
    /// Of the vowel a glide is on the way from ([`glides_from`]). Other
    /// sounds do not look at it.
    pub glide: Mouth,
}

/// The vowel that j and w are on the way from.
pub(crate) fn glides_from(sound: Sound) -> Option<Sound> {
    match sound {
        Sound::J => Some(Sound::I),
        Sound::W => Some(Sound::U),
        _ => None,
    }
}

/// Where the tongue touches the roof of the mouth, from the voice box (0)
/// to the lips (1): behind the teeth (θ), on the ridge behind them (t, s),
/// further back on the palate (ʃ), and with its back on the soft palate
/// (k), which is still in front of the way to the nose.
const TEETH: f32 = 0.93;
const RIDGE: f32 = 0.89;
const PALATE: f32 = 0.8;
const SOFT_PALATE: f32 = 0.62;

/// How far a mouth is shut for a hiss, and by a tongue that lets the
/// voice past its sides (l) or over it (ɹ).
const HISSING: f32 = 0.95;
const L_SHUT: f32 = 0.8;
const R_SHUT: f32 = 0.7;
/// The gap between lip and teeth for f and v, in cm².
const LIP_GAP: f32 = 0.1;

/// How much air hisses, next to the air of the voice. Set by measuring
/// what is heard inside a line next to a sung ɑ: s and ʃ carry, 12 and
/// 9 dB under the vowel, f and θ are faint, 20 dB under it. Those two
/// have no room in front of them that rings, so they take more air to be
/// heard at all.
const SHARP: f32 = 0.28;
const FAINT: f32 = 0.36;
/// The air of h, which is heard 16 dB under the vowel that it takes its
/// mouth from, and of the burst of a stop.
const BREATH: f32 = 0.18;
const BURST: f32 = 0.5;
/// How much of a hiss and of the voice is left when both sound at once
/// (z, v): the folds take up part of the air.
const VOICED_HISS: f32 = 0.5;
const VOICE_UNDER_HISS: f32 = 0.7;
/// How much of the voice sounds behind a mouth that is shut for b, d or ɡ.
const VOICE_BEHIND_STOP: f32 = 0.4;

/// How `sound` is held, in a mouth that is otherwise as `around` says. A
/// stop is held shut; what follows when it is let go is [`let_go`] and
/// [`burst`]. A vowel is sung in the mouth of `around.vowel`.
pub(crate) fn held(sound: Sound, around: &Around) -> Pose {
    use Sound::*;
    let vowel = around.vowel;
    let touching = |touch: f32, shut: f32| Mouth {
        touch,
        shut,
        ..vowel
    };
    let lips = |lips_shut: f32| Mouth { lips_shut, ..vowel };
    let mouth = match sound {
        // The vowel that it is on the way from, passed through.
        J => around.glide,
        W => Mouth {
            lips_shut: 0.6,
            ..around.glide
        },
        L => touching(RIDGE, L_SHUT),
        R => Mouth {
            lips_shut: 0.5,
            ..touching(PALATE - 0.04, R_SHUT)
        },
        M | P | B => lips(1.0),
        N | T | D => touching(RIDGE, 1.0),
        Ng | K | G => touching(SOFT_PALATE, 1.0),
        Ch | Dj => touching(PALATE, 1.0),
        F | V => lips((1.0 - LIP_GAP / vowel.lips).max(0.0)),
        Th | Dh => touching(TEETH, HISSING),
        S | Z => touching(RIDGE, HISSING),
        Sh | Zh => Mouth {
            lips_shut: 0.3,
            ..touching(PALATE, HISSING)
        },
        X => touching(SOFT_PALATE, HISSING),
        _ => vowel,
    };
    let hiss = match sound {
        S | Z | Sh | Zh => SHARP,
        X => 0.6 * SHARP,
        F | V | Th | Dh => FAINT,
        _ => 0.0,
    };
    let voiced = sound.voiced();
    match sound.manner() {
        Manner::Vowel | Manner::Glide | Manner::Liquid => Pose::sung(mouth),
        Manner::Nasal => Pose::sung(Mouth { nose: 1.0, ..mouth }),
        Manner::Fricative if sound == H => Pose {
            puff: BREATH,
            ..Pose::silent(mouth)
        },
        Manner::Fricative => Pose {
            mouth,
            voice: if voiced { VOICE_UNDER_HISS } else { 0.0 },
            hiss: if voiced { VOICED_HISS * hiss } else { hiss },
            puff: 0.0,
        },
        Manner::Stop | Manner::Affricate => Pose {
            voice: if voiced { VOICE_BEHIND_STOP } else { 0.0 },
            ..Pose::silent(mouth)
        },
    }
}

/// What a stop that does not open straight into the next sound is let go
/// into: tʃ and dʒ into their hiss.
pub(crate) fn let_go(sound: Sound, around: &Around) -> Option<Pose> {
    match sound {
        Sound::Ch => Some(held(Sound::Sh, around)),
        Sound::Dj => Some(held(Sound::Zh, around)),
        _ => None,
    }
}

/// How long the burst of a stop rises and how fast it and the puff after
/// it die away, in seconds.
const BURST_RISE: f32 = 0.002;
const BURST_FALL: f32 = 0.008;
const PUFF_RISE: f32 = 0.006;
const PUFF_FALL: f32 = 0.02;
/// How long after p, t or k is let go the voice starts, and how long it
/// takes to come in.
const VOICE_AFTER: (f32, f32) = (0.012, 0.03);
/// After this long nothing of a burst is left.
pub(crate) const BURST_OVER: f32 = 0.15;

/// What letting go of a stop adds to the pose, `since` seconds after the
/// mouth began to open: the hiss of the air that was held, the puff that
/// follows p, t and k, and how much of the voice has come in by then (1
/// for a voiced stop, which never held it back).
pub(crate) fn burst(sound: Sound, since: f32) -> (f32, f32, f32) {
    let lasts = (0.0..BURST_OVER).contains(&since);
    if sound.manner() != Manner::Stop || !lasts {
        return (0.0, 0.0, 1.0);
    }
    let swell =
        |rise: f32, fall: f32| (since / rise).min(1.0) * (-(since - rise).max(0.0) / fall).exp();
    let hiss = BURST * swell(BURST_RISE, BURST_FALL);
    if sound.voiced() {
        (0.6 * hiss, 0.0, 1.0)
    } else {
        let (after, takes) = VOICE_AFTER;
        let voice = ((since - after) / takes).clamp(0.0, 1.0);
        (hiss, swell(PUFF_RISE, PUFF_FALL), voice)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::devices::choir::vowels::Voices;

    /// The mouths `sound` is made from beside `vowel`.
    pub(crate) fn around(sound: Sound, vowel: Sound) -> Around {
        let of = |sound| Voices::Tenors.mouth(sound, 55.0, 196.0);
        Around {
            vowel: of(vowel),
            glide: of(glides_from(sound).unwrap_or(vowel)),
        }
    }

    fn consonants() -> impl Iterator<Item = Sound> {
        Sound::ALL.iter().copied().filter(|sound| !sound.is_vowel())
    }

    #[test]
    fn every_consonant_changes_the_mouth_or_the_sound_of_its_vowel() {
        let around = |sound| around(sound, Sound::Ah);
        let vowel = Pose::sung(around(Sound::Ah).vowel);
        for sound in consonants() {
            assert_ne!(held(sound, &around(sound)), vowel, "{}", sound.ipa());
        }
        for &sound in Sound::ALL.iter().filter(|sound| sound.is_vowel()) {
            assert_eq!(held(sound, &around(sound)), vowel, "{}", sound.ipa());
        }
    }

    #[test]
    fn a_consonant_is_made_in_the_mouth_of_its_vowel() {
        // The tongue is where the vowel needs it while the lips make m.
        for vowel in [Sound::I, Sound::Ah, Sound::U] {
            let around = around(Sound::M, vowel);
            let m = held(Sound::M, &around).mouth;
            assert_eq!((m.tongue, m.gap), (around.vowel.tongue, around.vowel.gap));
            assert_eq!((m.lips_shut, m.nose), (1.0, 1.0));
        }
    }

    #[test]
    fn the_voice_sounds_where_the_sound_is_voiced() {
        let around = |sound| around(sound, Sound::Ah);
        for sound in consonants() {
            let pose = held(sound, &around(sound));
            assert_eq!(pose.voice > 0.0, sound.voiced(), "{}", sound.ipa());
            let airy = pose.hiss > 0.0 || pose.puff > 0.0;
            assert_eq!(airy, sound.manner() == Manner::Fricative, "{}", sound.ipa());
        }
    }

    #[test]
    fn only_m_n_and_ng_open_the_nose() {
        let around = |sound| around(sound, Sound::Ah);
        for sound in consonants() {
            let nasal = sound.manner() == Manner::Nasal;
            assert_eq!(
                held(sound, &around(sound)).mouth.nose > 0.0,
                nasal,
                "{}",
                sound.ipa()
            );
        }
    }

    #[test]
    fn stops_shut_the_mouth_and_pairs_shut_it_in_the_same_place() {
        let around = |sound| around(sound, Sound::Ah);
        let shut = |sound| {
            let mouth = held(sound, &around(sound)).mouth;
            (mouth.lips_shut == 1.0, mouth.shut == 1.0, mouth.touch)
        };
        for sound in consonants() {
            let (lips, tongue, _) = shut(sound);
            let stops = matches!(
                sound.manner(),
                Manner::Stop | Manner::Affricate | Manner::Nasal
            );
            assert_eq!(lips || tongue, stops, "{}", sound.ipa());
        }
        use Sound::*;
        for (one, other) in [
            (P, B),
            (T, D),
            (K, G),
            (S, Z),
            (F, V),
            (Th, Dh),
            (Sh, Zh),
            (Ch, Dj),
        ] {
            assert_eq!(
                held(one, &around(one)).mouth,
                held(other, &around(other)).mouth,
                "{} and {}",
                one.ipa(),
                other.ipa()
            );
        }
        assert_eq!(shut(M), shut(P));
        assert_eq!(shut(N), shut(T));
        assert_eq!(shut(Ng), shut(K));
    }

    #[test]
    fn a_burst_is_short_and_the_voice_waits_after_p_t_and_k() {
        for sound in [Sound::P, Sound::T, Sound::K, Sound::B, Sound::D, Sound::G] {
            assert_eq!(burst(sound, -0.01), (0.0, 0.0, 1.0));
            let (hiss, _, _) = burst(sound, BURST_RISE);
            assert!(hiss > 0.2, "{}: {hiss}", sound.ipa());
            let (late, puff, _) = burst(sound, BURST_OVER - 0.001);
            assert!(late < 1e-3 && puff < 1e-2, "{}", sound.ipa());
            assert_eq!(burst(sound, BURST_OVER), (0.0, 0.0, 1.0));
            let (_, puff, voice) = burst(sound, 0.01);
            assert_eq!(puff > 0.0, !sound.voiced(), "{}", sound.ipa());
            assert_eq!(voice < 1.0, !sound.voiced(), "{}", sound.ipa());
        }
        assert_eq!(burst(Sound::S, 0.005), (0.0, 0.0, 1.0));
    }

    #[test]
    fn ch_and_dj_are_let_go_into_their_hiss() {
        let around = |sound| around(sound, Sound::Ah);
        assert_eq!(
            let_go(Sound::Ch, &around(Sound::Ch)),
            Some(held(Sound::Sh, &around(Sound::Sh)))
        );
        assert_eq!(
            let_go(Sound::Dj, &around(Sound::Dj)),
            Some(held(Sound::Zh, &around(Sound::Zh)))
        );
        assert_eq!(let_go(Sound::T, &around(Sound::T)), None);
    }
}
