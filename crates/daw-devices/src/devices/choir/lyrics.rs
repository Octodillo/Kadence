//! The sounds a choir can sing and how a note's lyric names them.
//!
//! A lyric is written in the International Phonetic Alphabet, one syllable
//! to a note: "la", "ɡlɔ", "aɪ", "stɹɛŋθ". [`Syllable::parse`] reads it
//! into the consonants before the vowel, the vowel or diphthong that is
//! held, and the consonants after. Nothing here makes a sound or knows
//! about time: [`super::phrase`] lays a syllable out over its note.

use std::cmp::Reverse;
use std::sync::LazyLock;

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
    ("ʧ", Sound::Ch),
    ("ʤ", Sound::Dj),
    ("g", Sound::G),
    ("r", Sound::R),
    ("ɾ", Sound::R),
    ("ʁ", Sound::R),
    ("ɫ", Sound::L),
    ("ɝ", Sound::Er),
    ("ɚ", Sound::Schwa),
    ("c\u{327}", Sound::X),
    ("ɒ", Sound::Aw),
    ("œ", Sound::Oe),
    ("ɐ", Sound::Schwa),
    ("ç", Sound::X),
];

/// Marks that say how a word is stressed or split, which a note already
/// settles: they are passed over.
const PASSED_OVER: &[char] = &['ˈ', 'ˌ', '.', '-', 'ˑ'];

/// The marks after a vowel that is held long: the IPA one and the colon
/// of a plain keyboard.
const LONG: &[char] = &['ː', ':'];

/// Whether `letter` is written on or between letters without being a
/// sound of its own: accents and other marks that combine with the letter
/// before them, tie bars, and characters of no width. A lyric says the
/// same with and without them as far as the choir can sing it.
fn is_a_mark(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}')
}

impl Sound {
    pub fn is_vowel(self) -> bool {
        self.manner() == Manner::Vowel
    }

    /// The sound `text` begins with and how many bytes spell it. Where two
    /// spellings fit, the longer one wins: "tʃ" is one sound.
    fn leading(text: &str) -> Option<(Sound, usize)> {
        Self::spelled(text).or_else(|| {
            // A capital of a plain keyboard is its small letter.
            let first = text.chars().next().filter(char::is_ascii_uppercase)?;
            let mut small = [0; 4];
            let small = first.to_ascii_lowercase().encode_utf8(&mut small);
            Self::spelled(small).map(|(sound, _)| (sound, first.len_utf8()))
        })
    }

    fn spelled(text: &str) -> Option<(Sound, usize)> {
        let first = text.chars().next()?;
        let from = SPELLINGS.partition_point(|&(begins, ..)| begins < first);
        let begun = SPELLINGS[from..].iter();
        begun
            .take_while(|&&(begins, ..)| begins == first)
            .find(|(_, ipa, _)| text.starts_with(ipa))
            .map(|&(_, ipa, sound)| (sound, ipa.len()))
    }
}

/// Every spelling the choir reads with the letter it begins with and its
/// sound, by that letter and then the longest first: the few that begin
/// with a letter are found without reading the rest, which an editor
/// that asks about every lyric in sight needs. Made when first asked
/// for, which is never while the choir sings: lyrics are read before
/// they are sent to it.
static SPELLINGS: LazyLock<Vec<(char, &str, Sound)>> = LazyLock::new(|| {
    let own = Sound::ALL.iter().map(|&sound| (sound.ipa(), sound));
    let begun = own.chain(ALSO.iter().copied()).filter_map(|(ipa, sound)| {
        let begins = ipa.chars().next()?;
        Some((begins, ipa, sound))
    });
    let mut all: Vec<_> = begun.collect();
    all.sort_by_key(|&(begins, ipa, _)| (begins, Reverse(ipa.len())));
    all
});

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
    /// second as the note ends ("aɪ"), or the first is brief and the
    /// second is held when that one is written long ("aɪː").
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
    /// How many written letters are not sung: letters the choir does not
    /// know, a third vowel, a vowel after the closing consonants, a
    /// consonant beyond [`MAX_CLUSTER`]. Marks that are passed over are
    /// not counted. It stops counting at 255.
    pub unsung: u8,
}

impl Syllable {
    /// Reads a lyric written in IPA. Whatever cannot be sung is counted
    /// in [`Syllable::unsung`] and the rest is sung.
    /// Not for the audio thread: the first reading makes the table of
    /// spellings.
    pub fn parse(ipa: &str) -> Self {
        let mut syllable = Self::default();
        let mut rest = ipa;
        // Whether the letter just read was the second vowel of a
        // diphthong, which a long mark right after it makes the held one.
        let mut after_second = false;
        while let Some(letter) = rest.chars().next() {
            let passed = PASSED_OVER.contains(&letter) || letter.is_whitespace();
            let sound = Sound::leading(rest).filter(|_| !passed);
            let Some((sound, bytes)) = sound else {
                rest = &rest[letter.len_utf8()..];
                if LONG.contains(&letter) {
                    syllable.hold_second_if(after_second);
                } else if is_a_mark(letter) {
                    // A mark on the letter before it: that letter is
                    // still the one just read.
                    continue;
                } else if !passed {
                    syllable.unsung = syllable.unsung.saturating_add(1);
                }
                after_second = false;
                continue;
            };
            rest = &rest[bytes..];
            let vowels_before = syllable.vowels();
            if !syllable.take(sound) {
                syllable.unsung = syllable.unsung.saturating_add(1);
            }
            after_second = vowels_before == 1 && syllable.vowels() == 2;
        }
        syllable.hold_a_consonant();
        syllable
    }

    /// How many vowels the syllable holds so far.
    fn vowels(&self) -> usize {
        match self.nucleus {
            Nucleus::Unwritten => 0,
            Nucleus::Held(_) => 1,
            Nucleus::Moving { .. } => 2,
        }
    }

    fn hold_second_if(&mut self, after_second: bool) {
        if after_second && let Nucleus::Moving { holds_second, .. } = &mut self.nucleus {
            *holds_second = true;
        }
    }

    /// Puts the next written sound in its place. False when there is none.
    fn take(&mut self, sound: Sound) -> bool {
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
                true
            }
            (true, Nucleus::Moving { .. }) => false,
        }
    }

    /// A syllable written without a vowel holds its first consonant that
    /// can carry a note, as in a hum ("m"). Where none can ("t", "ʃ"), the
    /// consonants are followed by the vowel the choir is set to. Only the
    /// first [`MAX_CLUSTER`] consonants are looked at: the rest were not
    /// kept.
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
        for tied in ["t͡ʃa", "t͜ʃa", "ʧa"] {
            assert_eq!(Syllable::parse(tied).onset, cluster(&[Sound::Ch]), "{tied}");
        }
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
        // The mark counts only right after the second vowel.
        assert_eq!(Syllable::parse("maɪ?ː").nucleus, moving(false));
        assert_eq!(Syllable::parse("maɪ ː").nucleus, moving(false));
        assert_eq!(Syllable::parse("maɪnː").nucleus, moving(false));
        // An accent on that vowel does not come between them.
        assert_eq!(Syllable::parse("maɪ\u{301}ː").nucleus, moving(true));
    }

    #[test]
    fn stress_and_syllable_marks_and_plain_letters_are_understood() {
        assert_eq!(Syllable::parse("ˈglɔ."), Syllable::parse("ɡlɔ"));
        assert_eq!(Syllable::parse("ri"), Syllable::parse("ɹi"));
        assert_eq!(Syllable::parse(" la "), Syllable::parse("la"));
        assert_eq!(Syllable::parse("LA"), Syllable::parse("la"));
        assert_eq!(Syllable::parse("ai:"), Syllable::parse("aiː"));
        assert_eq!(Syllable::parse("bɝd"), Syllable::parse("bɜd"));
    }

    #[test]
    fn marks_on_a_letter_are_neither_sung_nor_counted() {
        for marked in ["ɑ\u{303}", "ɑ\u{301}", "\u{feff}ɑ", "ɑ\u{200d}"] {
            assert_eq!(Syllable::parse(marked), Syllable::parse("ɑ"), "{marked:?}");
        }
        // The same letter written as one character or as two.
        assert_eq!(Syllable::parse("ic\u{327}"), Syllable::parse("iç"));
        assert_eq!(Syllable::parse("iç").coda, cluster(&[Sound::X]));
    }

    #[test]
    fn a_note_holds_one_syllable_however_it_is_split() {
        // A break between two vowels does not make two syllables.
        assert_eq!(Syllable::parse("a.ɪ"), Syllable::parse("aɪ"));
        // A second word's vowel has no note to be sung on.
        let two = Syllable::parse("la la");
        assert_eq!(two.coda, cluster(&[Sound::L]));
        assert_eq!(two.unsung, 1);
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
        // Only among the consonants that were kept.
        let crowded = Syllable::parse("spstm");
        assert_eq!(crowded.nucleus, Nucleus::Unwritten);
        assert_eq!(crowded.unsung, 1);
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
        let endless = "?".repeat(1000);
        assert_eq!(Syllable::parse(&endless).unsung, u8::MAX);
    }
}
