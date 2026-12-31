//! The shape of the mouth for each vowel and each kind of voice.

use super::lyrics::Sound;

/// A vocal tract in one position, as the few things a singer moves. Widths
/// are areas across the tube, in cm².
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mouth {
    /// Where the tongue is highest, from the voice box (0) to the lips (1).
    pub tongue: f32,
    /// The gap the tongue leaves there.
    pub gap: f32,
    /// The width behind the tongue.
    pub throat: f32,
    /// The width in front of it.
    pub front: f32,
    /// The opening of the lips.
    pub lips: f32,
    /// From the voice box to the lips, in cm.
    pub length: f32,
    /// Where the tongue goes up to the roof of the mouth for a consonant,
    /// with its tip or its back, on the same scale as `tongue`.
    pub touch: f32,
    /// How far it shuts the tube there: 0 for a vowel, 1 for a stop.
    pub shut: f32,
    /// How far the way to the nose is open: 0 for every sound but m, n
    /// and ŋ.
    pub nose: f32,
}

impl Default for Mouth {
    fn default() -> Self {
        SECTIONS[Section::Tenor as usize][row(Sound::Ah)].mouth
    }
}

impl Mouth {
    /// The position `t` of the way from this one to `to` (0 to 1).
    pub fn toward(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            tongue: mix(self.tongue, to.tongue),
            gap: mix(self.gap, to.gap),
            throat: mix(self.throat, to.throat),
            front: mix(self.front, to.front),
            lips: mix(self.lips, to.lips),
            length: mix(self.length, to.length),
            touch: mix(self.touch, to.touch),
            shut: mix(self.shut, to.shut),
            nose: mix(self.nose, to.nose),
        }
    }

    /// Whether this position is `to` as near as makes no difference to
    /// the ear: where a glide toward it may stop.
    pub fn reached(&self, to: &Self) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= REACHED * b.abs();
        // These two come to rest at nothing, which nothing is near in
        // proportion.
        let at = |a: f32, b: f32| (a - b).abs() <= REACHED;
        near(self.tongue, to.tongue)
            && near(self.gap, to.gap)
            && near(self.throat, to.throat)
            && near(self.front, to.front)
            && near(self.lips, to.lips)
            && near(self.length, to.length)
            && near(self.touch, to.touch)
            && at(self.shut, to.shut)
            && at(self.nose, to.nose)
    }

    /// The same position in the mouth of another singer, who is `build`
    /// unlike the first one (-1 to 1): no two mouths are the same, and
    /// that is much of what makes a choir sound like many people.
    pub fn built(mut self, build: f32) -> Self {
        self.throat *= 1.0 + BUILD_WIDTH * build;
        self.front *= 1.0 - BUILD_WIDTH * build;
        self.tongue += BUILD_TONGUE * build;
        self
    }

    /// The mouth as wide open as it goes: what the highest notes are sung
    /// on, whatever the vowel.
    fn wide(mut self) -> Self {
        self.front = WIDEST;
        self.lips = WIDEST_LIPS;
        self
    }
}

/// Where the tongue would touch the roof of the mouth while a vowel is
/// sung, which it does not.
pub(crate) const TOUCH_AT_REST: f32 = 0.9;

/// How near its goal a gliding mouth is taken to have reached it, as a
/// share of each of its measures.
const REACHED: f32 = 1e-3;

/// How unlike the first singer's a mouth can be: its widths as a ratio,
/// and the place of its tongue as a share of its length.
const BUILD_WIDTH: f32 = 0.12;
const BUILD_TONGUE: f32 = 0.015;

/// The widest a mouth and its lips open, in cm².
const WIDEST: f32 = 9.0;
const WIDEST_LIPS: f32 = 7.0;

/// How far above the lowest resonance of "ah" a note is, as a ratio, when
/// the mouth is as wide as it goes.
const WIDE_AT: f32 = 1.5;

/// A vowel as one kind of voice sings it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sung {
    /// The vowel, as [`Sound::ipa`] spells it.
    ipa: &'static str,
    mouth: Mouth,
    /// The two lowest resonances the mouth was shaped to give, in Hz:
    /// what a vowel is heard by. Measured on singers for five vowels and
    /// placed among those for the others ([`SECTIONS`]).
    resonances: (f32, f32),
}

impl Sung {
    const fn new(
        ipa: &'static str,
        [tongue, gap, throat, front, lips]: [f32; 5],
        length: f32,
        resonances: (f32, f32),
    ) -> Self {
        let mouth = Mouth {
            tongue,
            gap,
            throat,
            front,
            lips,
            length,
            touch: TOUCH_AT_REST,
            shut: 0.0,
            nose: 0.0,
        };
        Self {
            ipa,
            mouth,
            resonances,
        }
    }

    fn toward(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            ipa: self.ipa,
            mouth: self.mouth.toward(&to.mouth, t),
            resonances: (
                mix(self.resonances.0, to.resonances.0),
                mix(self.resonances.1, to.resonances.1),
            ),
        }
    }
}

/// The vowels the choir can be set to, for notes without a lyric, ordered
/// as the mouth moves: from closed and back to closed
/// and front, through open in the middle, so a glide between neighbours
/// passes no third vowel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vowel {
    Oo,
    Oh,
    Ah,
    Eh,
    Ee,
}

impl Vowel {
    pub const LABELS: &'static [&'static str] = &["Oo", "Oh", "Ah", "Eh", "Ee"];

    pub fn from_index(i: usize) -> Self {
        match i {
            0 => Self::Oo,
            1 => Self::Oh,
            2 => Self::Ah,
            3 => Self::Eh,
            _ => Self::Ee,
        }
    }

    /// The sound of speech this vowel is.
    pub fn sound(self) -> Sound {
        match self {
            Self::Oo => Sound::U,
            Self::Oh => Sound::O,
            Self::Ah => Sound::Ah,
            Self::Eh => Sound::E,
            Self::Ee => Sound::I,
        }
    }
}

/// A kind of voice, low to high.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Bass,
    Tenor,
    Alto,
    Soprano,
}

/// The key at the middle of each section's range (G2, G3, F4, E5), in
/// [`Section`] order: where [`Voices::Auto`] sings purely as that section.
const SECTION_CENTRES: [f32; 4] = [43.0, 55.0, 65.0, 76.0];

/// Which voices sing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Voices {
    /// The section a note's pitch belongs to, blending between neighbours.
    Auto,
    Sopranos,
    Altos,
    Tenors,
    Basses,
}

impl Voices {
    pub const LABELS: &'static [&'static str] = &["Auto", "Sopranos", "Altos", "Tenors", "Basses"];

    pub fn from_index(i: usize) -> Self {
        match i {
            0 => Self::Auto,
            1 => Self::Sopranos,
            2 => Self::Altos,
            3 => Self::Tenors,
            _ => Self::Basses,
        }
    }

    /// How these voices sing `vowel` on a note on `key`. A sound that is
    /// no vowel is sung as the mouth at rest.
    fn sung(self, vowel: Sound, key: f32) -> Sung {
        let vowel = row(vowel);
        let of = |section: Section| SECTIONS[section as usize][vowel];
        match self {
            Self::Sopranos => of(Section::Soprano),
            Self::Altos => of(Section::Alto),
            Self::Tenors => of(Section::Tenor),
            Self::Basses => of(Section::Bass),
            Self::Auto => {
                let above = SECTION_CENTRES.iter().position(|&centre| key < centre);
                match above {
                    Some(0) => SECTIONS[0][vowel],
                    None => SECTIONS[SECTIONS.len() - 1][vowel],
                    Some(hi) => {
                        let (lo_key, hi_key) = (SECTION_CENTRES[hi - 1], SECTION_CENTRES[hi]);
                        let t = (key - lo_key) / (hi_key - lo_key);
                        SECTIONS[hi - 1][vowel].toward(&SECTIONS[hi][vowel], t)
                    }
                }
            }
        }
    }

    /// The mouth of these voices on `vowel`, for a note on `key` that
    /// sounds at `hz`.
    ///
    /// A voice has little strength above its lowest resonance, so singers
    /// open the mouth once a note passes it: the vowel turns toward "ah",
    /// the most open of the vowels measured on singers, and above that
    /// the mouth opens as wide as it goes. It is why the words of a high
    /// soprano line are hard to make out. A vowel that is more open than
    /// "ah" already (a) only widens.
    pub fn mouth(self, vowel: Sound, key: f32, hz: f32) -> Mouth {
        let sung = self.sung(vowel, key);
        let ah = self.sung(Sound::Ah, key);
        let share = |from: f32, to: f32| ((hz - from) / (to - from).max(1.0)).clamp(0.0, 1.0);
        let (lowest, top) = (sung.resonances.0, ah.resonances.0);
        let opened = if lowest < top {
            // Only as far as the note asks: the resonance stays just
            // above it.
            sung.mouth.toward(&ah.mouth, share(lowest, top))
        } else {
            sung.mouth
        };
        let widens_from = lowest.max(top);
        opened.toward(&ah.mouth.wide(), share(widens_from, widens_from * WIDE_AT))
    }
}

/// How many vowels there are: the sounds of [`Sound::ALL`] up to its
/// first consonant.
const VOWELS: usize = Sound::J as usize;

/// The row of a vowel in [`SECTIONS`]. Any other sound has the row of the
/// mouth at rest.
fn row(vowel: Sound) -> usize {
    let row = vowel as usize;
    if row < VOWELS {
        row
    } else {
        Sound::Schwa as usize
    }
}

/// The mouths of sung vowels, by [`Section`] then vowel, in the order of
/// [`Sound::ALL`].
///
/// Five of them (i, e, ɑ, o, u) have resonances measured on trained
/// singers: the long-published table that most voice synthesizers start
/// from (the one in the Csound manual, among others). The other vowels of
/// speech were not measured. They are placed among those five: part of
/// the way, in pitch, from one to another, or one of them with rounded
/// lips. Two helper points fill what the five lack: the open front
/// corner of the vowels (ɑ with its second resonance raised), which is a
/// and bounds ɛ and æ, and their middle (half way from e to ɑ), which is
/// ə. Where they lie is a first choice, to be tuned by ear.
///
/// Each mouth was found by a search for the shape whose tube
/// ([`super::tube`]) rings at its frequencies at 44.1, 48 and 96 kHz,
/// near the shape of the next lower voice or of the vowels it lies
/// between, so that neighbours stay alike and blend ([`Voices::Auto`]).
/// `tools/fit_choir_mouths.py` does the placing and the search and prints
/// the rows below as they stand; the tests of this module hold the shapes
/// to the frequencies.
#[rustfmt::skip]
static SECTIONS: [[Sung; VOWELS]; 4] = [
    // Bass
    [
        Sung::new("i", [0.77, 0.292, 6.238, 2.617, 1.462], 18.2, (250.0, 1750.0)),
        Sung::new("ɪ", [0.783, 0.733, 5.511, 3.721, 1.276], 18.2, (316.0, 1684.0)),
        Sung::new("y", [0.661, 0.28, 6.561, 2.536, 0.797], 18.2, (250.0, 1488.0)),
        Sung::new("e", [0.766, 1.782, 4.771, 4.216, 1.519], 18.2, (400.0, 1620.0)),
        Sung::new("ɛ", [0.621, 0.989, 2.935, 4.581, 2.73], 18.2, (491.0, 1519.0)),
        Sung::new("ø", [0.694, 1.642, 4.136, 4.91, 0.843], 18.2, (400.0, 1377.0)),
        Sung::new("æ", [0.607, 0.718, 1.879, 5.658, 3.585], 18.2, (562.0, 1455.0)),
        Sung::new("a", [0.589, 0.573, 1.282, 6.607, 4.745], 18.2, (630.0, 1404.0)),
        Sung::new("ə", [0.613, 0.768, 2.817, 6.167, 2.022], 18.2, (490.0, 1298.0)),
        Sung::new("ɜ", [0.608, 0.674, 2.148, 6.361, 2.631], 18.2, (535.0, 1334.0)),
        Sung::new("ʌ", [0.6, 0.515, 1.934, 8.145, 2.208], 18.2, (542.0, 1162.0)),
        Sung::new("ɑ", [0.33, 0.355, 2.241, 6.632, 2.521], 18.2, (600.0, 1040.0)),
        Sung::new("ɔ", [0.373, 0.329, 3.902, 5.825, 1.358], 18.2, (490.0, 883.0)),
        Sung::new("o", [0.412, 0.309, 4.66, 7.141, 0.731], 18.2, (400.0, 750.0)),
        Sung::new("ʊ", [0.599, 0.195, 3.019, 8.545, 0.865], 18.2, (381.0, 849.0)),
        Sung::new("u", [0.422, 0.082, 3.695, 7.322, 0.523], 18.2, (350.0, 600.0)),
    ],
    // Tenor
    [
        Sung::new("i", [0.764, 0.324, 5.109, 2.484, 1.717], 17.2, (290.0, 1870.0)),
        Sung::new("ɪ", [0.783, 0.741, 5.204, 3.577, 1.404], 17.2, (341.0, 1783.0)),
        Sung::new("y", [0.653, 0.311, 5.414, 2.439, 0.905], 17.2, (290.0, 1590.0)),
        Sung::new("e", [0.783, 1.701, 5.165, 4.141, 1.496], 17.2, (400.0, 1700.0)),
        Sung::new("ɛ", [0.59, 0.992, 3.161, 3.937, 3.016], 17.2, (509.0, 1586.0)),
        Sung::new("ø", [0.678, 1.655, 4.617, 4.495, 0.826], 17.2, (400.0, 1445.0)),
        Sung::new("æ", [0.563, 0.747, 2.007, 4.599, 4.223], 17.2, (597.0, 1515.0)),
        Sung::new("a", [0.534, 0.625, 1.369, 5.158, 5.851], 17.2, (682.0, 1458.0)),
        Sung::new("ə", [0.582, 0.77, 3.041, 5.318, 2.205], 17.2, (510.0, 1355.0)),
        Sung::new("ɜ", [0.568, 0.688, 2.303, 5.304, 2.986], 17.2, (565.0, 1390.0)),
        Sung::new("ʌ", [0.557, 0.526, 2.069, 6.844, 2.474], 17.2, (576.0, 1210.0)),
        Sung::new("ɑ", [0.383, 0.359, 2.005, 5.895, 3.159], 17.2, (650.0, 1080.0)),
        Sung::new("ɔ", [0.408, 0.327, 3.587, 5.986, 1.452], 17.2, (510.0, 930.0)),
        Sung::new("o", [0.422, 0.343, 4.974, 6.64, 0.66], 17.2, (400.0, 800.0)),
        Sung::new("ʊ", [0.577, 0.182, 3.406, 7.968, 0.861], 17.2, (385.0, 866.0)),
        Sung::new("u", [0.441, 0.08, 3.723, 8.137, 0.48], 17.2, (350.0, 600.0)),
    ],
    // Alto
    [
        Sung::new("i", [0.656, 0.285, 5.572, 3.617, 1.206], 15.4, (350.0, 1700.0)),
        Sung::new("ɪ", [0.671, 0.618, 6.529, 4.569, 1.043], 15.4, (374.0, 1649.0)),
        Sung::new("y", [0.713, 0.267, 4.162, 5.132, 0.542], 15.4, (350.0, 1445.0)),
        Sung::new("e", [0.672, 1.392, 7.221, 5.464, 0.978], 15.4, (400.0, 1600.0)),
        Sung::new("ɛ", [0.632, 0.85, 3.332, 6.071, 1.982], 15.4, (559.0, 1578.0)),
        Sung::new("ø", [0.707, 1.212, 4.862, 7.888, 0.54], 15.4, (400.0, 1360.0)),
        Sung::new("æ", [0.594, 0.689, 1.832, 6.448, 3.184], 15.4, (698.0, 1564.0)),
        Sung::new("a", [0.548, 0.637, 1.089, 6.65, 5.153], 15.4, (840.0, 1552.0)),
        Sung::new("ə", [0.625, 0.687, 2.988, 7.751, 1.597], 15.4, (566.0, 1356.0)),
        Sung::new("ɜ", [0.603, 0.634, 2.13, 7.429, 2.281], 15.4, (650.0, 1422.0)),
        Sung::new("ʌ", [0.349, 0.412, 2.573, 8.036, 2.287], 15.4, (673.0, 1249.0)),
        Sung::new("ɑ", [0.352, 0.208, 1.849, 7.607, 4.378], 15.4, (800.0, 1150.0)),
        Sung::new("ɔ", [0.395, 0.225, 3.401, 8.2, 1.603], 15.4, (600.0, 959.0)),
        Sung::new("o", [0.401, 0.193, 5.62, 8.492, 0.777], 15.4, (450.0, 800.0)),
        Sung::new("ʊ", [0.653, 0.155, 3.616, 9.0, 0.56], 15.4, (373.0, 943.0)),
        Sung::new("u", [0.397, 0.087, 4.222, 9.0, 0.313], 15.4, (325.0, 700.0)),
    ],
    // Soprano
    [
        Sung::new("i", [0.802, 0.249, 8.49, 4.212, 0.737], 14.6, (270.0, 2140.0)),
        Sung::new("ɪ", [0.804, 0.66, 8.375, 5.512, 0.598], 14.6, (307.0, 2069.0)),
        Sung::new("y", [0.753, 0.234, 7.321, 4.351, 0.427], 14.6, (270.0, 1819.0)),
        Sung::new("e", [0.769, 1.521, 9.0, 5.43, 0.734], 14.6, (350.0, 2000.0)),
        Sung::new("ɛ", [0.668, 0.773, 4.162, 5.917, 1.782], 14.6, (519.0, 1785.0)),
        Sung::new("ø", [0.762, 1.05, 6.402, 8.078, 0.457], 14.6, (350.0, 1700.0)),
        Sung::new("æ", [0.623, 0.622, 2.135, 6.893, 2.726], 14.6, (675.0, 1654.0)),
        Sung::new("a", [0.568, 0.566, 1.196, 7.696, 4.169], 14.6, (840.0, 1552.0)),
        Sung::new("ə", [0.656, 0.632, 3.697, 7.438, 1.45], 14.6, (529.0, 1517.0)),
        Sung::new("ɜ", [0.634, 0.579, 2.522, 7.62, 2.022], 14.6, (622.0, 1529.0)),
        Sung::new("ʌ", [0.357, 0.459, 2.543, 9.0, 1.791], 14.6, (651.0, 1321.0)),
        Sung::new("ɑ", [0.364, 0.164, 1.921, 9.0, 4.169], 14.6, (800.0, 1150.0)),
        Sung::new("ɔ", [0.369, 0.159, 4.185, 9.0, 1.599], 14.6, (600.0, 959.0)),
        Sung::new("o", [0.369, 0.125, 7.485, 9.0, 0.786], 14.6, (450.0, 800.0)),
        Sung::new("ʊ", [0.66, 0.159, 4.218, 9.0, 0.481], 14.6, (367.0, 991.0)),
        Sung::new("u", [0.416, 0.088, 5.156, 8.169, 0.281], 14.6, (325.0, 700.0)),
    ],
];

#[cfg(test)]
mod tests {
    use super::super::tube::tests::resonances;
    use super::*;

    const SET_TO: [Vowel; 5] = [Vowel::Oo, Vowel::Oh, Vowel::Ah, Vowel::Eh, Vowel::Ee];

    /// The two lowest resonances of a mouth's tube.
    fn rings_at(mouth: &Mouth, rate: f32) -> (f32, f32) {
        let found = resonances(mouth, rate, 150.0, 3500.0);
        (found[0], found[1])
    }

    #[test]
    fn every_mouth_rings_where_its_vowel_belongs() {
        for rate in [44100.0, 48000.0, 96000.0] {
            for section in &SECTIONS {
                for sung in section {
                    let (first, second) = rings_at(&sung.mouth, rate);
                    let (f1, f2) = sung.resonances;
                    let off = (first / f1).ln().abs().max((second / f2).ln().abs());
                    assert!(off < 0.09, "{sung:?} at {rate}: {first} and {second} Hz");
                }
            }
        }
    }

    #[test]
    fn auto_between_two_sections_still_sings_the_vowel() {
        for (i, centres) in SECTION_CENTRES.windows(2).enumerate() {
            let key = (centres[0] + centres[1]) / 2.0;
            for &vowel in &Sound::ALL[..VOWELS] {
                let between = Voices::Auto.sung(vowel, key);
                let (first, second) = rings_at(&between.mouth, 48000.0);
                let (lo, hi) = (
                    SECTIONS[i][row(vowel)].resonances,
                    SECTIONS[i + 1][row(vowel)].resonances,
                );
                let within = |hz: f32, a: f32, b: f32| hz > a.min(b) * 0.85 && hz < a.max(b) * 1.15;
                assert!(
                    within(first, lo.0, hi.0) && within(second, lo.1, hi.1),
                    "{vowel:?} at key {key}: {first} and {second} Hz"
                );
            }
        }
    }

    #[test]
    fn auto_is_each_section_at_its_centre_and_beyond_the_ends() {
        let ah = |voices: Voices, key| voices.sung(Sound::Ah, key);
        assert_eq!(ah(Voices::Auto, 20.0), ah(Voices::Basses, 20.0));
        assert_eq!(ah(Voices::Auto, 43.0), ah(Voices::Basses, 43.0));
        assert_eq!(ah(Voices::Auto, 55.0), ah(Voices::Tenors, 55.0));
        assert_eq!(ah(Voices::Auto, 65.0), ah(Voices::Altos, 65.0));
        assert_eq!(ah(Voices::Auto, 76.0), ah(Voices::Sopranos, 76.0));
        assert_eq!(ah(Voices::Auto, 120.0), ah(Voices::Sopranos, 120.0));
    }

    #[test]
    fn a_fixed_section_does_not_change_with_the_key() {
        assert_eq!(
            Voices::Tenors.sung(Sound::I, 30.0),
            Voices::Tenors.sung(Sound::I, 90.0)
        );
    }

    #[test]
    fn the_mouth_opens_toward_ah_as_the_note_passes_its_lowest_resonance() {
        let sopranos = Voices::Sopranos;
        let oo = sopranos.sung(Sound::U, 60.0);
        let ah = sopranos.sung(Sound::Ah, 60.0);
        let (lowest, top) = (oo.resonances.0, ah.resonances.0);
        assert_eq!(sopranos.mouth(Sound::U, 60.0, lowest), oo.mouth);
        assert_eq!(sopranos.mouth(Sound::U, 60.0, top).lips, ah.mouth.lips);
        let lips: Vec<f32> = [220.0, 325.0, 400.0, 600.0, 800.0, 1000.0, 1300.0]
            .map(|hz| sopranos.mouth(Sound::U, 60.0, hz).lips)
            .to_vec();
        assert!(lips.windows(2).all(|w| w[0] <= w[1]), "{lips:?}");
        assert_eq!(lips[6], WIDEST_LIPS);
        // The first resonance rises with it.
        let low = rings_at(&sopranos.mouth(Sound::U, 60.0, 200.0), 48000.0).0;
        let high = rings_at(&sopranos.mouth(Sound::U, 60.0, 1300.0), 48000.0).0;
        assert!(high > low * 2.0, "{low} to {high}");
    }

    #[test]
    fn another_build_is_another_mouth_of_the_same_vowel() {
        let ee = SECTIONS[Section::Tenor as usize][row(Sound::I)];
        assert_eq!(ee.mouth.built(0.0), ee.mouth);
        for build in [-1.0, 1.0] {
            let (first, second) = rings_at(&ee.mouth.built(build), 48000.0);
            let (f1, f2) = ee.resonances;
            assert!((first / f1 - 1.0).abs() < 0.2 && (second / f2 - 1.0).abs() < 0.2);
            assert_ne!(ee.mouth.built(build), ee.mouth);
        }
    }

    #[test]
    fn the_table_has_the_row_of_every_vowel_and_no_other_sound() {
        assert_eq!(
            VOWELS,
            Sound::ALL.iter().filter(|sound| sound.is_vowel()).count()
        );
        for (i, &sound) in Sound::ALL.iter().enumerate() {
            assert_eq!(sound as usize, i);
            assert_eq!(sound.is_vowel(), i < VOWELS, "{sound:?}");
            let own_row = row(sound) == i;
            assert_eq!(own_row, sound.is_vowel(), "{sound:?}");
        }
        // Each row is the mouth of the vowel that leads to it.
        for section in &SECTIONS {
            for (sung, sound) in section.iter().zip(Sound::ALL) {
                assert_eq!(sung.ipa, sound.ipa());
            }
        }
        // A consonant is sung on as the mouth at rest.
        assert_eq!(
            Voices::Tenors.sung(Sound::M, 60.0),
            Voices::Tenors.sung(Sound::Schwa, 60.0)
        );
    }

    /// Whether `pick` of each sound is below that of the next.
    fn rising(
        of: impl Fn(Sound) -> (f32, f32),
        sounds: &[Sound],
        pick: fn((f32, f32)) -> f32,
    ) -> bool {
        sounds
            .windows(2)
            .all(|pair| pick(of(pair[0])) < pick(of(pair[1])))
    }

    const OPENING_FRONT: [Sound; 6] = [
        Sound::I,
        Sound::Ih,
        Sound::E,
        Sound::Eh,
        Sound::Ae,
        Sound::A,
    ];
    const OPENING_BACK: [Sound; 5] = [Sound::U, Sound::Uu, Sound::O, Sound::Aw, Sound::Ah];
    const BACK_TO_FRONT: [Sound; 8] = [
        Sound::U,
        Sound::O,
        Sound::Aw,
        Sound::Ah,
        Sound::Uh,
        Sound::Schwa,
        Sound::Eh,
        Sound::Ih,
    ];

    /// Where the vowels that were not measured are placed: in the order
    /// of the mouth's movements between the measured ones.
    #[test]
    fn placed_vowels_lie_between_the_measured_ones() {
        for section in &SECTIONS {
            let placed = |sound: Sound| section[row(sound)].resonances;
            // The mouth opens: the first resonance rises.
            assert!(rising(placed, &OPENING_FRONT, |r| r.0));
            assert!(rising(placed, &OPENING_BACK, |r| r.0));
            assert!(rising(placed, &[Sound::Schwa, Sound::Er, Sound::A], |r| r.0));
            // The tongue goes forward: the second rises.
            assert!(rising(placed, &BACK_TO_FRONT, |r| r.1));
            assert!(rising(
                placed,
                &[
                    Sound::Uh,
                    Sound::A,
                    Sound::Ae,
                    Sound::Eh,
                    Sound::E,
                    Sound::I
                ],
                |r| r.1
            ));
            assert!(rising(
                placed,
                &[Sound::U, Sound::O, Sound::Uu, Sound::Schwa],
                |r| r.1
            ));
            // Rounded lips lower it and leave the first.
            for (rounded, plain) in [(Sound::Y, Sound::I), (Sound::Oe, Sound::E)] {
                assert!(placed(rounded).1 < placed(plain).1);
                assert_eq!(placed(rounded).0, placed(plain).0);
            }
        }
    }

    /// The mouths keep the main lines of that order in what they ring at,
    /// where the fit has room: the vowels a step or more apart.
    #[test]
    fn the_mouths_ring_in_the_order_of_their_vowels() {
        for section in &SECTIONS {
            let rung = |sound: Sound| rings_at(&section[row(sound)].mouth, 48000.0);
            assert!(rising(
                rung,
                &[Sound::I, Sound::E, Sound::Eh, Sound::Ae, Sound::A],
                |r| r.0
            ));
            assert!(rising(
                rung,
                &[Sound::U, Sound::O, Sound::Aw, Sound::Ah],
                |r| r.0
            ));
            assert!(rising(
                rung,
                &[
                    Sound::U,
                    Sound::Aw,
                    Sound::Ah,
                    Sound::Uh,
                    Sound::Schwa,
                    Sound::Eh
                ],
                |r| r.1
            ));
            assert!(rising(
                rung,
                &[Sound::Uh, Sound::A, Sound::Ae, Sound::I],
                |r| r.1
            ));
            assert!(rung(Sound::Y).1 < rung(Sound::I).1 && rung(Sound::Oe).1 < rung(Sound::E).1);
            assert!(rung(Sound::O).1 < rung(Sound::Uu).1);
        }
    }

    /// No two vowels of a voice are so alike that they would be heard as
    /// one: placed, and as the mouths ring.
    #[test]
    fn every_vowel_of_a_voice_can_be_told_from_the_others() {
        let alike = |a: (f32, f32), b: (f32, f32), within: f32| {
            (a.0 / b.0).ln().abs() < within && (a.1 / b.1).ln().abs() < within
        };
        for section in &SECTIONS {
            let rung = section.map(|sung| rings_at(&sung.mouth, 48000.0));
            for (i, one) in section.iter().enumerate() {
                for (j, other) in section.iter().enumerate().skip(i + 1) {
                    let told = format!("{} and {}", one.ipa, other.ipa);
                    assert!(!alike(one.resonances, other.resonances, 0.06), "{told}");
                    assert!(
                        !alike(rung[i], rung[j], 0.03),
                        "{told}: {:?} and {:?}",
                        rung[i],
                        rung[j]
                    );
                }
            }
        }
    }

    /// The mouth moves little from one pitch to the next, whatever the
    /// vowel: no vowel flips to another as a note or a pitch bend passes
    /// a resonance.
    #[test]
    fn the_mouth_moves_smoothly_as_the_pitch_rises() {
        let measures = |m: Mouth| [m.tongue, m.gap, m.throat, m.front, m.lips, m.length];
        for voices in [
            Voices::Basses,
            Voices::Tenors,
            Voices::Altos,
            Voices::Sopranos,
        ] {
            for &vowel in &Sound::ALL[..VOWELS] {
                let mut before = voices.mouth(vowel, 60.0, 100.0);
                for hz in 101..1500 {
                    let now = voices.mouth(vowel, 60.0, hz as f32);
                    for (a, b) in measures(before).into_iter().zip(measures(now)) {
                        assert!(
                            (a / b).ln().abs() < 0.05,
                            "{voices:?} {vowel:?} at {hz} Hz: {a} to {b}"
                        );
                    }
                    before = now;
                }
            }
        }
    }

    /// A vowel more open than "ah" has no reason to turn toward it.
    #[test]
    fn the_most_open_vowel_only_widens() {
        let sopranos = Voices::Sopranos;
        let (a, ah) = (
            sopranos.sung(Sound::A, 60.0),
            sopranos.sung(Sound::Ah, 60.0),
        );
        assert!(a.resonances.0 > ah.resonances.0);
        assert_eq!(sopranos.mouth(Sound::A, 60.0, a.resonances.0), a.mouth);
        let above = sopranos.mouth(Sound::A, 60.0, a.resonances.0 + 20.0);
        assert!((above.tongue - a.mouth.tongue).abs() < 0.02, "{above:?}");
        assert!(above.lips >= a.mouth.lips);
        assert_eq!(sopranos.mouth(Sound::A, 60.0, 2000.0), ah.mouth.wide());
    }

    #[test]
    fn labels_match_the_variants() {
        for (i, vowel) in SET_TO.into_iter().enumerate() {
            assert_eq!(Vowel::from_index(i), vowel);
            assert_eq!(vowel as usize, i);
            assert!(vowel.sound().is_vowel());
        }
        assert_eq!(SET_TO.len(), Vowel::LABELS.len());
        let all = [
            Voices::Auto,
            Voices::Sopranos,
            Voices::Altos,
            Voices::Tenors,
            Voices::Basses,
        ];
        for (i, voices) in all.into_iter().enumerate() {
            assert_eq!(Voices::from_index(i), voices);
        }
        assert_eq!(all.len(), Voices::LABELS.len());
    }

    #[test]
    fn a_mouth_that_opens_again_after_a_consonant_comes_to_rest() {
        let vowel = Mouth::default();
        for shut in [Mouth { shut: 1.0, ..vowel }, Mouth { nose: 1.0, ..vowel }] {
            let mut mouth = shut;
            let mut steps = 0;
            while !mouth.reached(&vowel) {
                mouth = mouth.toward(&vowel, 0.1);
                steps += 1;
                assert!(steps < 100, "{mouth:?}");
            }
        }
    }
}
