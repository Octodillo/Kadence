//! The sounds the Choir can sing, laid out for picking: the palette by
//! the field a lyric's sounds are typed in, for those without an IPA
//! keyboard.

use daw_devices::devices::choir::lyrics::{Manner, Sound};

/// The most sounds in a row, which keeps the palette narrower than the
/// smallest window. A kind with more goes on in a row of its own.
const ROW: usize = 10;

/// The mark after a vowel that is held long, offered with the vowels:
/// after a diphthong's second vowel it makes that one the held one.
const LONG: &str = "ː";

/// The first vowel of the second row: the vowels go from the front of the
/// mouth to the back, and this is where the middle begins.
const MIDDLE: Sound = Sound::Schwa;

/// Which row of the palette a sound is in.
fn row_of(sound: Sound) -> usize {
    let position = |s| Sound::ALL.iter().position(|&each| each == s);
    match sound.manner() {
        Manner::Vowel if position(sound) < position(MIDDLE) => 0,
        Manner::Vowel => 1,
        Manner::Glide | Manner::Liquid | Manner::Nasal => 2,
        Manner::Fricative => 3,
        Manner::Stop | Manner::Affricate => 4,
    }
}

/// The palette's rows, each the IPA spellings of its sounds in the
/// Choir's own order: vowels from the front of the mouth to the middle,
/// those from the middle to the back with the mark of a long vowel, then
/// the consonants that sing (glides, l and r, nasals), those that hiss,
/// and those that stop.
pub fn rows() -> Vec<Vec<&'static str>> {
    let mut rows = vec![Vec::new(); 5];
    for &sound in Sound::ALL {
        rows[row_of(sound)].push(sound.ipa());
    }
    rows[1].push(LONG);
    wrapped(rows, ROW)
}

/// `rows` with none longer than `most`: what is over goes on in the
/// next row.
fn wrapped(rows: Vec<Vec<&'static str>>, most: usize) -> Vec<Vec<&'static str>> {
    let parts = rows.iter().flat_map(|row| row.chunks(most));
    parts.map(<[_]>::to_vec).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_devices::devices::choir::lyrics::{Nucleus, Syllable};

    #[test]
    fn every_sound_of_the_choir_is_offered_once_in_its_order() {
        let offered: Vec<&str> = rows().concat();
        let mut sounds: Vec<&str> = Sound::ALL.iter().map(|s| s.ipa()).collect();
        // The long mark follows the last vowel.
        let vowels = Sound::ALL.iter().filter(|s| s.is_vowel()).count();
        sounds.insert(vowels, LONG);
        assert_eq!(offered, sounds);
    }

    #[test]
    fn the_rows_keep_kinds_apart_and_fit() {
        let rows = rows();
        assert_eq!(rows[0], ["i", "ɪ", "y", "e", "ɛ", "ø", "æ", "a"]);
        assert_eq!(rows[1], ["ə", "ɜ", "ʌ", "ɑ", "ɔ", "o", "ʊ", "u", "ː"]);
        assert_eq!(rows[2], ["j", "w", "l", "ɹ", "m", "n", "ŋ"]);
        assert_eq!(rows[3].first(), Some(&"f"));
        assert_eq!(rows[4].last(), Some(&"dʒ"));
        assert_eq!(rows.len(), 5);
        // The front end is given a row as its sounds parted by spaces.
        assert!(rows.iter().flatten().all(|sound| !sound.contains(' ')));
        assert!(rows.iter().all(|row| !row.is_empty() && row.len() <= ROW));
    }

    #[test]
    fn a_kind_with_more_sounds_than_fit_goes_on_in_the_next_row() {
        let rows = wrapped(vec![vec!["a", "b", "c", "d", "e"], vec!["f"]], 2);
        assert_eq!(rows, [vec!["a", "b"], vec!["c", "d"], vec!["e"], vec!["f"]]);
    }

    #[test]
    fn what_is_picked_is_sung_as_it_is_written() {
        // Each offered vowel alone and each consonant before a vowel is
        // read back as the sound it names; the long mark after a
        // diphthong's second vowel makes that one the held one. (After
        // anything else the mark is passed over.)
        for &sound in Sound::ALL {
            let ipa = if sound.is_vowel() {
                sound.ipa().to_owned()
            } else {
                format!("{}a", sound.ipa())
            };
            let read = Syllable::parse(&ipa);
            assert_eq!(read.unsung, 0, "{ipa}");
            if sound.is_vowel() {
                assert_eq!(read.nucleus, Nucleus::Held(sound), "{ipa}");
            } else {
                assert_eq!(read.onset.sounds(), [sound], "{ipa}");
            }
        }
        let long = Syllable::parse(&format!("aɪ{LONG}"));
        assert_ne!(long, Syllable::parse("aɪ"));
        assert_eq!(long.unsung, 0);
        assert_eq!(Syllable::parse(&format!("a{LONG}")), Syllable::parse("a"));
    }
}
