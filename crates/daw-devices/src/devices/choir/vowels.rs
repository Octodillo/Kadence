//! The shape of the mouth for each vowel and each kind of voice.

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
}

impl Default for Mouth {
    fn default() -> Self {
        SECTIONS[Section::Tenor as usize][Vowel::Ah as usize].mouth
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
        }
    }

    /// Whether this position is `to` as near as makes no difference to
    /// the ear: where a glide toward it may stop.
    pub fn reached(&self, to: &Self) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= REACHED * b.abs();
        near(self.tongue, to.tongue)
            && near(self.gap, to.gap)
            && near(self.throat, to.throat)
            && near(self.front, to.front)
            && near(self.lips, to.lips)
            && near(self.length, to.length)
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
    mouth: Mouth,
    /// The two lowest resonances measured on singers, in Hz: what the
    /// mouth was shaped to give, and what a vowel is heard by.
    resonances: (f32, f32),
}

impl Sung {
    const fn new(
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
        };
        Self { mouth, resonances }
    }

    fn toward(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            mouth: self.mouth.toward(&to.mouth, t),
            resonances: (
                mix(self.resonances.0, to.resonances.0),
                mix(self.resonances.1, to.resonances.1),
            ),
        }
    }
}

/// The vowels, ordered as the mouth moves: from closed and back to closed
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

    /// How these voices sing `vowel` on a note on `key`.
    fn sung(self, vowel: Vowel, key: f32) -> Sung {
        let of = |section: Section| SECTIONS[section as usize][vowel as usize];
        match self {
            Self::Sopranos => of(Section::Soprano),
            Self::Altos => of(Section::Alto),
            Self::Tenors => of(Section::Tenor),
            Self::Basses => of(Section::Bass),
            Self::Auto => {
                let above = SECTION_CENTRES.iter().position(|&centre| key < centre);
                match above {
                    Some(0) => SECTIONS[0][vowel as usize],
                    None => SECTIONS[SECTIONS.len() - 1][vowel as usize],
                    Some(hi) => {
                        let (lo_key, hi_key) = (SECTION_CENTRES[hi - 1], SECTION_CENTRES[hi]);
                        let t = (key - lo_key) / (hi_key - lo_key);
                        SECTIONS[hi - 1][vowel as usize].toward(&SECTIONS[hi][vowel as usize], t)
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
    /// whose resonance is the highest, and above that the mouth opens as
    /// wide as it goes. It is why the words of a high soprano
    /// line are hard to make out.
    pub fn mouth(self, vowel: Vowel, key: f32, hz: f32) -> Mouth {
        let sung = self.sung(vowel, key);
        let ah = self.sung(Vowel::Ah, key);
        let share = |from: f32, to: f32| ((hz - from) / (to - from).max(1.0)).clamp(0.0, 1.0);
        let (lowest, top) = (sung.resonances.0, ah.resonances.0);
        // Only as far as the note asks: the resonance stays just above it.
        let opened = sung.mouth.toward(&ah.mouth, share(lowest, top));
        opened.toward(&ah.mouth.wide(), share(top, top * WIDE_AT))
    }
}

/// The mouths of sung vowels, by [`Section`] then [`Vowel`].
///
/// The resonances are the long-published measurements of trained singers
/// that most voice synthesizers start from (the table in the Csound
/// manual, among others). Each mouth was found by a search for the shape
/// whose tube ([`super::tube`]) rings at those frequencies at 44.1, 48 and
/// 96 kHz, starting from the shape of the next lower voice so that
/// neighbours stay alike and blend ([`Voices::Auto`]). The tests of this
/// module hold the shapes to the measurements.
static SECTIONS: [[Sung; 5]; 4] = [
    // Bass
    [
        Sung::new([0.422, 0.082, 3.695, 7.322, 0.523], 18.2, (350.0, 600.0)),
        Sung::new([0.412, 0.309, 4.66, 7.141, 0.731], 18.2, (400.0, 750.0)),
        Sung::new([0.33, 0.355, 2.241, 6.632, 2.521], 18.2, (600.0, 1040.0)),
        Sung::new([0.766, 1.782, 4.771, 4.216, 1.519], 18.2, (400.0, 1620.0)),
        Sung::new([0.77, 0.292, 6.238, 2.617, 1.462], 18.2, (250.0, 1750.0)),
    ],
    // Tenor
    [
        Sung::new([0.441, 0.08, 3.723, 8.137, 0.48], 17.2, (350.0, 600.0)),
        Sung::new([0.422, 0.343, 4.974, 6.64, 0.66], 17.2, (400.0, 800.0)),
        Sung::new([0.383, 0.359, 2.005, 5.895, 3.159], 17.2, (650.0, 1080.0)),
        Sung::new([0.783, 1.701, 5.165, 4.141, 1.496], 17.2, (400.0, 1700.0)),
        Sung::new([0.764, 0.324, 5.109, 2.484, 1.717], 17.2, (290.0, 1870.0)),
    ],
    // Alto
    [
        Sung::new([0.397, 0.087, 4.222, 9.0, 0.313], 15.4, (325.0, 700.0)),
        Sung::new([0.401, 0.193, 5.62, 8.492, 0.777], 15.4, (450.0, 800.0)),
        Sung::new([0.352, 0.208, 1.849, 7.607, 4.378], 15.4, (800.0, 1150.0)),
        Sung::new([0.672, 1.392, 7.221, 5.464, 0.978], 15.4, (400.0, 1600.0)),
        Sung::new([0.656, 0.285, 5.572, 3.617, 1.206], 15.4, (350.0, 1700.0)),
    ],
    // Soprano
    [
        Sung::new([0.416, 0.088, 5.156, 8.169, 0.281], 14.6, (325.0, 700.0)),
        Sung::new([0.369, 0.125, 7.485, 9.0, 0.786], 14.6, (450.0, 800.0)),
        Sung::new([0.364, 0.164, 1.921, 9.0, 4.169], 14.6, (800.0, 1150.0)),
        Sung::new([0.769, 1.521, 9.0, 5.43, 0.734], 14.6, (350.0, 2000.0)),
        Sung::new([0.802, 0.249, 8.49, 4.212, 0.737], 14.6, (270.0, 2140.0)),
    ],
];

#[cfg(test)]
mod tests {
    use super::super::tube::tests::resonances;
    use super::*;

    const VOWELS: [Vowel; 5] = [Vowel::Oo, Vowel::Oh, Vowel::Ah, Vowel::Eh, Vowel::Ee];

    /// The two lowest resonances of a mouth's tube.
    fn rings_at(mouth: &Mouth, rate: f32) -> (f32, f32) {
        let found = resonances(mouth, rate, 150.0, 3500.0);
        (found[0], found[1])
    }

    #[test]
    fn every_mouth_rings_where_its_vowel_was_measured() {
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
            for vowel in VOWELS {
                let between = Voices::Auto.sung(vowel, key);
                let (first, second) = rings_at(&between.mouth, 48000.0);
                let (lo, hi) = (
                    SECTIONS[i][vowel as usize].resonances,
                    SECTIONS[i + 1][vowel as usize].resonances,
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
        let ah = |voices: Voices, key| voices.sung(Vowel::Ah, key);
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
            Voices::Tenors.sung(Vowel::Ee, 30.0),
            Voices::Tenors.sung(Vowel::Ee, 90.0)
        );
    }

    #[test]
    fn the_mouth_opens_toward_ah_as_the_note_passes_its_lowest_resonance() {
        let sopranos = Voices::Sopranos;
        let oo = sopranos.sung(Vowel::Oo, 60.0);
        let ah = sopranos.sung(Vowel::Ah, 60.0);
        let (lowest, top) = (oo.resonances.0, ah.resonances.0);
        assert_eq!(sopranos.mouth(Vowel::Oo, 60.0, lowest), oo.mouth);
        assert_eq!(sopranos.mouth(Vowel::Oo, 60.0, top).lips, ah.mouth.lips);
        let lips: Vec<f32> = [220.0, 325.0, 400.0, 600.0, 800.0, 1000.0, 1300.0]
            .map(|hz| sopranos.mouth(Vowel::Oo, 60.0, hz).lips)
            .to_vec();
        assert!(lips.windows(2).all(|w| w[0] <= w[1]), "{lips:?}");
        assert_eq!(lips[6], WIDEST_LIPS);
        // The first resonance rises with it.
        let low = rings_at(&sopranos.mouth(Vowel::Oo, 60.0, 200.0), 48000.0).0;
        let high = rings_at(&sopranos.mouth(Vowel::Oo, 60.0, 1300.0), 48000.0).0;
        assert!(high > low * 2.0, "{low} to {high}");
    }

    #[test]
    fn another_build_is_another_mouth_of_the_same_vowel() {
        let ee = SECTIONS[Section::Tenor as usize][Vowel::Ee as usize];
        assert_eq!(ee.mouth.built(0.0), ee.mouth);
        for build in [-1.0, 1.0] {
            let (first, second) = rings_at(&ee.mouth.built(build), 48000.0);
            let (f1, f2) = ee.resonances;
            assert!((first / f1 - 1.0).abs() < 0.2 && (second / f2 - 1.0).abs() < 0.2);
            assert_ne!(ee.mouth.built(build), ee.mouth);
        }
    }

    #[test]
    fn labels_match_the_variants() {
        for (i, vowel) in VOWELS.into_iter().enumerate() {
            assert_eq!(Vowel::from_index(i), vowel);
            assert_eq!(vowel as usize, i);
        }
        assert_eq!(VOWELS.len(), Vowel::LABELS.len());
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
}
