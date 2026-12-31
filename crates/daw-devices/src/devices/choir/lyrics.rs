//! The sounds a choir can sing and how a note's lyric names them.
//!
//! A lyric is written in the International Phonetic Alphabet, one syllable
//! to a note: "la", "ɡlɔ", "aɪ", "stɹɛŋθ". [`Syllable::parse`] reads it
//! into the consonants before the vowel, the vowel or diphthong that is
//! held, and the consonants after. Nothing here makes a sound or knows
//! about time: [`super::phrase`] lays a syllable out over its note.

/// How a sound is made, which decides how long it takes and how it joins
/// its neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manner {
    /// The open mouth that carries the note.
    Vowel,
    /// A vowel passed through on the way to another: j, w.
    Glide,
    /// l and r.
    Liquid,
    /// m, n, ŋ: the mouth shut, the nose open.
    Nasal,
    /// Air hissing through a narrow gap.
    Fricative,
    /// The mouth shut and let go.
    Stop,
    /// A stop let go into a hiss: tʃ, dʒ.
    Affricate,
}

macro_rules! sounds {
    ($($name:ident $ipa:literal $manner:ident $voiced:literal,)*) => {
        /// A sound of speech the choir knows, named by its IPA letter.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Sound {
            $(#[doc = $ipa] $name,)*
        }

        impl Sound {
            /// Every sound, in the order of a palette: vowels from front
            /// to back, then consonants by manner.
            pub const ALL: &'static [Sound] = &[$(Sound::$name,)*];

            /// The IPA spelling.
            pub fn ipa(self) -> &'static str {
                match self { $(Sound::$name => $ipa,)* }
            }

            pub fn manner(self) -> Manner {
                match self { $(Sound::$name => Manner::$manner,)* }
            }

            /// Whether the vocal folds sound through it.
            pub fn voiced(self) -> bool {
                match self { $(Sound::$name => $voiced,)* }
            }
        }
    };
}

sounds! {
    I "i" Vowel true,
    Ih "ɪ" Vowel true,
    Y "y" Vowel true,
    E "e" Vowel true,
    Eh "ɛ" Vowel true,
    Oe "ø" Vowel true,
    Ae "æ" Vowel true,
    A "a" Vowel true,
    Schwa "ə" Vowel true,
    Er "ɜ" Vowel true,
    Uh "ʌ" Vowel true,
    Ah "ɑ" Vowel true,
    Aw "ɔ" Vowel true,
    O "o" Vowel true,
    Uu "ʊ" Vowel true,
    U "u" Vowel true,
    J "j" Glide true,
    W "w" Glide true,
    L "l" Liquid true,
    R "ɹ" Liquid true,
    M "m" Nasal true,
    N "n" Nasal true,
    Ng "ŋ" Nasal true,
    F "f" Fricative false,
    V "v" Fricative true,
    Th "θ" Fricative false,
    Dh "ð" Fricative true,
    S "s" Fricative false,
    Z "z" Fricative true,
    Sh "ʃ" Fricative false,
    Zh "ʒ" Fricative true,
    X "x" Fricative false,
    H "h" Fricative false,
    P "p" Stop false,
    B "b" Stop true,
    T "t" Stop false,
    D "d" Stop true,
    K "k" Stop false,
    G "ɡ" Stop true,
    Ch "tʃ" Affricate false,
    Dj "dʒ" Affricate true,
}

/// Other spellings of the same sounds: letters of a plain keyboard and
/// near neighbours the choir sings alike.
const ALSO: &[(&str, Sound)] = &[
    ("t\u{361}ʃ", Sound::Ch),
    ("t\u{35c}ʃ", Sound::Ch),
    ("d\u{361}ʒ", Sound::Dj),
    ("d\u{35c}ʒ", Sound::Dj),
    ("g", Sound::G),
    ("r", Sound::R),
    ("ɾ", Sound::R),
    ("ɒ", Sound::Aw),
    ("œ", Sound::Oe),
    ("ɐ", Sound::Schwa),
    ("ç", Sound::X),
];

/// Marks that say how a word is stressed, split or tied, which a note
/// already settles: they are passed over.
const PASSED_OVER: &[char] = &['ˈ', 'ˌ', '.', '\u{361}', '\u{35c}', '\u{329}', '-', ' '];

/// The mark after a vowel that is held long.
const LONG: char = 'ː';

impl Sound {
    pub fn is_vowel(self) -> bool {
        self.manner() == Manner::Vowel
    }

    /// The sound `text` begins with and how many bytes spell it. Where two
    /// spellings fit, the longer one wins: "tʃ" is one sound.
    fn leading(text: &str) -> Option<(Sound, usize)> {
        let spelled = Sound::ALL.iter().map(|&sound| (sound.ipa(), sound));
        spelled
            .chain(ALSO.iter().copied())
            .filter(|(ipa, _)| text.starts_with(ipa))
            .max_by_key(|(ipa, _)| ipa.len())
            .map(|(ipa, sound)| (sound, ipa.len()))
    }
}

/// The most consonants on one side of a vowel ("stɹ", "ŋkθs").
pub const MAX_CLUSTER: usize = 4;

/// Consonants sung one after another.
#[derive(Clone, Copy, Debug)]
pub struct Cluster {
    sounds: [Sound; MAX_CLUSTER],
    len: u8,
}

impl Default for Cluster {
    fn default() -> Self {
        Self {
            sounds: [Sound::H; MAX_CLUSTER],
            len: 0,
        }
    }
}

impl PartialEq for Cluster {
    fn eq(&self, other: &Self) -> bool {
        self.sounds() == other.sounds()
    }
}

impl Eq for Cluster {}

impl Cluster {
    pub fn sounds(&self) -> &[Sound] {
        &self.sounds[..usize::from(self.len)]
    }

    /// Adds a sound, unless the cluster is full.
    fn push(&mut self, sound: Sound) -> bool {
        let Some(place) = self.sounds.get_mut(usize::from(self.len)) else {
            return false;
        };
        *place = sound;
        self.len += 1;
        true
    }

    /// Takes the sounds from `at` on out of the cluster.
    fn split_off(&mut self, at: usize) -> Cluster {
        let mut rest = Cluster::default();
        for &sound in &self.sounds()[at..] {
            rest.push(sound);
        }
        self.len = at as u8;
        rest
    }
}

/// What a syllable holds for the length of its note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Nucleus {
    /// Nothing was written: the vowel the choir is set to.
    #[default]
    Unwritten,
    /// One sound: a vowel, or a consonant that can be held ("m", "z").
    Held(Sound),
    /// A diphthong. The first vowel is held and the mouth moves to the
    /// second as the note ends ("aɪ"), or it moves at once and holds the
    /// second when that one is written long ("aɪː").
    Moving {
        from: Sound,
        to: Sound,
        holds_second: bool,
    },
}

/// One note's lyric: consonants, what is held, consonants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Syllable {
    pub onset: Cluster,
    pub nucleus: Nucleus,
    pub coda: Cluster,
    /// How many written sounds are not sung: letters the choir does not
    /// know, a third vowel, a consonant beyond [`MAX_CLUSTER`].
    pub unsung: u8,
}

impl Syllable {
    /// Reads a lyric written in IPA. Whatever cannot be sung is counted
    /// in [`Syllable::unsung`] and the rest is sung.
    pub fn parse(ipa: &str) -> Self {
        let mut syllable = Self::default();
        let mut rest = ipa;
        // The vowel written last, for a long mark that follows it.
        let mut second_is_last = false;
        while let Some(letter) = rest.chars().next() {
            if letter == LONG {
                if second_is_last
                    && let Nucleus::Moving { holds_second, .. } = &mut syllable.nucleus
                {
                    *holds_second = true;
                }
                rest = &rest[letter.len_utf8()..];
                continue;
            }
            if PASSED_OVER.contains(&letter) || letter.is_whitespace() {
                rest = &rest[letter.len_utf8()..];
                continue;
            }
            let Some((sound, bytes)) = Sound::leading(rest) else {
                syllable.unsung = syllable.unsung.saturating_add(1);
                rest = &rest[letter.len_utf8()..];
                continue;
            };
            rest = &rest[bytes..];
            second_is_last = false;
            if !syllable.take(sound, &mut second_is_last) {
                syllable.unsung = syllable.unsung.saturating_add(1);
            }
        }
        syllable.hold_a_consonant();
        syllable
    }

    /// Puts the next written sound in its place. False when there is none.
    fn take(&mut self, sound: Sound, second_is_last: &mut bool) -> bool {
        let after_vowel = self.coda.len > 0;
        match (sound.is_vowel(), self.nucleus) {
            (false, Nucleus::Unwritten) => self.onset.push(sound),
            (false, _) => self.coda.push(sound),
            (true, _) if after_vowel => false,
            (true, Nucleus::Unwritten) => {
                self.nucleus = Nucleus::Held(sound);
                true
            }
            (true, Nucleus::Held(from)) => {
                self.nucleus = Nucleus::Moving {
                    from,
                    to: sound,
                    holds_second: false,
                };
                *second_is_last = true;
                true
            }
            (true, Nucleus::Moving { .. }) => false,
        }
    }

    /// A syllable written without a vowel holds its first consonant that
    /// can carry a note, as in a hum ("m"). Where none can ("t", "ʃ"), the
    /// consonants are followed by the vowel the choir is set to.
    fn hold_a_consonant(&mut self) {
        if self.nucleus != Nucleus::Unwritten {
            return;
        }
        let carries = |sound: &Sound| {
            sound.voiced()
                && matches!(
                    sound.manner(),
                    Manner::Nasal | Manner::Liquid | Manner::Fricative
                )
        };
        if let Some(at) = self.onset.sounds().iter().position(carries) {
            let mut rest = self.onset.split_off(at);
            self.nucleus = Nucleus::Held(rest.sounds[0]);
            self.coda = rest.split_off(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cluster(sounds: &[Sound]) -> Cluster {
        let mut cluster = Cluster::default();
        for &sound in sounds {
            assert!(cluster.push(sound));
        }
        cluster
    }

    #[test]
    fn every_sound_is_read_back_from_its_own_spelling() {
        for &sound in Sound::ALL {
            assert_eq!(
                Sound::leading(sound.ipa()),
                Some((sound, sound.ipa().len()))
            );
        }
    }

    #[test]
    fn a_syllable_is_consonants_a_vowel_and_consonants() {
        let read = Syllable::parse("stɹɛŋθ");
        assert_eq!(read.onset, cluster(&[Sound::S, Sound::T, Sound::R]));
        assert_eq!(read.nucleus, Nucleus::Held(Sound::Eh));
        assert_eq!(read.coda, cluster(&[Sound::Ng, Sound::Th]));
        assert_eq!(read.unsung, 0);
    }

    #[test]
    fn two_letters_that_spell_one_sound_are_one_sound() {
        let read = Syllable::parse("tʃɜtʃ");
        assert_eq!(read.onset, cluster(&[Sound::Ch]));
        assert_eq!(read.coda, cluster(&[Sound::Ch]));
        assert_eq!(Syllable::parse("t͡ʃa").onset, cluster(&[Sound::Ch]));
    }

    #[test]
    fn a_diphthong_holds_its_first_vowel_unless_the_second_is_long() {
        let moving = |holds_second| Nucleus::Moving {
            from: Sound::A,
            to: Sound::Ih,
            holds_second,
        };
        assert_eq!(Syllable::parse("maɪ").nucleus, moving(false));
        assert_eq!(Syllable::parse("maɪː").nucleus, moving(true));
        assert_eq!(Syllable::parse("maːɪ").nucleus, moving(false));
    }

    #[test]
    fn stress_and_syllable_marks_and_plain_letters_are_understood() {
        assert_eq!(Syllable::parse("ˈglɔ."), Syllable::parse("ɡlɔ"));
        assert_eq!(Syllable::parse("ri"), Syllable::parse("ɹi"));
        assert_eq!(Syllable::parse(" la "), Syllable::parse("la"));
    }

    #[test]
    fn nothing_written_is_the_vowel_the_choir_is_set_to() {
        assert_eq!(Syllable::parse(""), Syllable::default());
        assert_eq!(Syllable::parse("").nucleus, Nucleus::Unwritten);
        // Consonants alone come before it.
        let read = Syllable::parse("t");
        assert_eq!(read.onset, cluster(&[Sound::T]));
        assert_eq!(read.nucleus, Nucleus::Unwritten);
    }

    #[test]
    fn a_hum_holds_its_consonant() {
        assert_eq!(Syllable::parse("m").nucleus, Nucleus::Held(Sound::M));
        let read = Syllable::parse("pzt");
        assert_eq!(read.onset, cluster(&[Sound::P]));
        assert_eq!(read.nucleus, Nucleus::Held(Sound::Z));
        assert_eq!(read.coda, cluster(&[Sound::T]));
    }

    #[test]
    fn what_cannot_be_sung_is_counted_and_the_rest_is_sung() {
        let read = Syllable::parse("la?ʘ");
        assert_eq!(read.unsung, 2);
        assert_eq!(read.nucleus, Nucleus::Held(Sound::A));
        // A third vowel, a vowel after the last consonants, a fifth consonant.
        assert_eq!(Syllable::parse("aɪə").unsung, 1);
        assert_eq!(Syllable::parse("ata").unsung, 1);
        let crowded = Syllable::parse("spstɹa");
        assert_eq!(crowded.unsung, 1);
        assert_eq!(crowded.onset.sounds().len(), MAX_CLUSTER);
    }
}
