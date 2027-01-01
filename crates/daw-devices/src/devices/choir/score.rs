//! The written notes a choir has been told of ahead of their time
//! ([`EventKind::NoteAhead`](daw_core::event::EventKind::NoteAhead)), and
//! what that lets it do: begin a syllable's consonants before the note,
//! take the time for them from the end of the note before, and sing a
//! line on in one breath.
//!
//! Notes are told of in the order they start. Each one that has a lyric
//! looks for the note it follows: the one that ends nearest to where it
//! starts. That note gives up some of its end ([`given_up`]), and where
//! no time is between the two, its singers sing the new note on.

use daw_core::event::NoteId;

use super::lyrics::{MAX_CLUSTER, Syllable};
use super::mouthing::same_until;
use super::phrase::{LONGEST, MAX_LEAD, MOVE, Plan, Room, given_up, lead, plan};
use crate::events::Ahead;

/// How long before a note the choir wants to hear of it, in seconds: by
/// then the note before it has not sung anything that the new note
/// changes. From where the new note's consonants begin back, that is the
/// closing consonants of the note before, the second vowel of a
/// diphthong and the mouth's move on from what it holds; a second
/// [`MAX_LEAD`] is for a diphthong that holds its second vowel (`aɪː`)
/// on a short note, whose brief first vowel the cut makes shorter.
pub const NOTICE: f64 = 2.0 * MAX_LEAD + MAX_CLUSTER as f64 * LONGEST + MOVE;
/// The most notes kept: those to come and those just over. One told of
/// past this is sung without its lyric.
const MAX_WRITTEN: usize = 128;
/// Less silence than this between two notes, in seconds, and the second
/// is sung on from the first.
const SUNG_ON: f64 = 0.01;
/// How far a note may run on into the next of its line, in seconds, as
/// notes played legato do. One that runs on further is another part.
const OVERLAP: f64 = 0.05;

/// Whether a note's plan is another than it was.
struct Relaid(bool);

/// A written note the choir knows of.
#[derive(Clone, Copy, Debug)]
pub(super) struct Written {
    pub id: NoteId,
    pub key: u8,
    pub velocity: f32,
    /// Its lasting name, which its lyric is filed under.
    uid: u64,
    syllable: Option<Syllable>,
    /// When it starts and ends, in frames on the choir's clock.
    start: u64,
    end: u64,
    room: Room,
    /// Its syllable laid out in the room it has now.
    pub plan: Option<Plan>,
    /// The note its singers sing it on from.
    pub after: Option<NoteId>,
    /// The note that follows it and takes some of its end.
    next: Option<NoteId>,
    /// Singers have begun it, which a lyric's consonants make them do
    /// ahead of the note.
    pub begun: bool,
    /// Its note on has come: until then a note off calls it off.
    pub started: bool,
    /// The singers that began it ahead were let go before its note on,
    /// by something other than a note off of its own.
    pub let_go: bool,
}

impl Written {
    fn lay_out(&mut self) {
        self.plan = self.syllable.map(|syllable| plan(&syllable, self.room));
    }

    /// Gives the next note's consonants `cut` of its end (see
    /// [`Room::cut`]), unless at `now` its singers are past where that
    /// changes what they sing: a mouth does not jump. Returns whether it
    /// gave, and then whether its plan is another now.
    fn cut_end(&mut self, cut: f64, now: u64, rate: f64) -> Option<Relaid> {
        let mut cut_so = *self;
        cut_so.room.cut = cut;
        cut_so.lay_out();
        let same_until = match (self.plan, cut_so.plan) {
            (Some(old), Some(new)) => same_until(&old, &new),
            _ => None,
        };
        let sung_to = (now as f64 - self.start as f64) / rate;
        if self.begun && same_until.is_some_and(|until| sung_to >= until) {
            return None;
        }
        *self = cut_so;
        Some(Relaid(same_until.is_some()))
    }

    /// When singers begin it: as far ahead of its start as its plan
    /// begins. A note without a lyric begins with its note on.
    fn begins(&self, rate: f64) -> Option<u64> {
        let ahead = (-self.plan?.start()).max(0.0);
        Some(self.start.saturating_sub((ahead * rate).ceil() as u64))
    }

    /// What it is told of again with at `now`: as a note player says it,
    /// but for a note whose start has passed, which then starts now at
    /// its written length.
    fn told_at(&self, now: u64) -> Ahead {
        Ahead {
            key: self.key,
            velocity: self.velocity,
            id: self.id,
            starts_in: self.start.saturating_sub(now) as u32,
            length: (self.end - self.start) as u32,
            uid: self.uid,
        }
    }
}

pub(super) struct Score {
    notes: Vec<Written>,
    /// Room for the notes that [`reword`](Self::reword) tells of again,
    /// so that it never allocates.
    again: Vec<Ahead>,
    /// Frames a second on the choir's clock.
    rate: f64,
}

impl Score {
    pub fn new() -> Self {
        Self {
            notes: Vec::with_capacity(MAX_WRITTEN),
            again: Vec::with_capacity(MAX_WRITTEN),
            rate: 48000.0,
        }
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
    }

    pub fn clear(&mut self) {
        self.notes.clear();
    }

    pub fn get_mut(&mut self, id: NoteId) -> Option<&mut Written> {
        self.notes.iter_mut().find(|note| note.id == id)
    }

    /// Takes in a note told of at `now`, with its lyric if it has one.
    /// Returns the note it follows when that one is now laid out anew.
    /// Never allocates.
    pub fn announce(
        &mut self,
        now: u64,
        ahead: Ahead,
        syllable: Option<Syllable>,
    ) -> Option<NoteId> {
        // Notes that ended too long ago to be followed.
        let kept_for = ((MAX_LEAD + OVERLAP) * self.rate) as u64;
        self.notes.retain(|note| now <= note.end + kept_for);
        self.notes.retain(|note| note.id != ahead.id);
        if self.notes.len() == MAX_WRITTEN {
            return None;
        }
        let notice = f64::from(ahead.starts_in) / self.rate;
        let start = now + u64::from(ahead.starts_in);
        let mut note = Written {
            id: ahead.id,
            key: ahead.key,
            velocity: ahead.velocity,
            uid: ahead.uid,
            syllable,
            start,
            end: start + u64::from(ahead.length),
            room: Room {
                ahead: notice,
                length: f64::from(ahead.length) / self.rate,
                cut: 0.0,
            },
            plan: None,
            after: None,
            next: None,
            begun: false,
            started: false,
            let_go: false,
        };
        let mut changed = None;
        let rate = self.rate;
        if let Some(syllable) = syllable
            && let Some(before) = self.followed_by(&note)
        {
            // Below zero where the note before runs on into this one: it
            // ends that much earlier, too.
            let gap = (start as f64 - before.end as f64) / rate;
            let wanted = lead(&syllable) - gap;
            note.after = (gap < SUNG_ON).then_some(before.id);
            before.next = Some(note.id);
            let gave = match before.plan {
                Some(_) => before.cut_end(wanted, now, rate),
                // A note without a lyric has no plan to cut. Its singers
                // are taken from it where the new note is sung on; after
                // a rest it is held to its end.
                None => note.after.map(|_| Relaid(false)),
            };
            // A note that can give no more has still given what it gave
            // to a note that was here before and was called off.
            let gives = gave.as_ref().map_or(before.room.cut, |_| wanted);
            let given = given_up(before.room.length, gives);
            note.room.ahead = (gap + given).clamp(0.0, notice);
            changed = gave.filter(|relaid| relaid.0).map(|_| before.id);
        }
        note.lay_out();
        self.notes.push(note);
        changed
    }

    /// The note `note` follows in its line: of those that end about where
    /// it starts and that nothing follows yet, the nearest in time, then
    /// in pitch.
    fn followed_by(&mut self, note: &Written) -> Option<&mut Written> {
        let rate = self.rate;
        let gap = |before: &Written| (note.start as f64 - before.end as f64) / rate;
        let fits = |before: &&mut Written| {
            before.start < note.start
                && before.next.is_none()
                && (-OVERLAP..=MAX_LEAD).contains(&gap(before))
        };
        let apart = |before: &&mut Written| {
            let frames = note.start.abs_diff(before.end);
            (frames, note.key.abs_diff(before.key))
        };
        self.notes.iter_mut().filter(fits).min_by_key(apart)
    }

    /// Takes out a note that will not start after all, at `now`. Returns
    /// the note it followed when that one has its whole length again.
    pub fn call_off(&mut self, id: NoteId, now: u64) -> Option<NoteId> {
        self.notes.retain(|note| note.id != id);
        let rate = self.rate;
        let before = self.notes.iter_mut().find(|note| note.next == Some(id))?;
        before.next = None;
        let relaid = before.cut_end(0.0, now, rate)?;
        relaid.0.then_some(before.id)
    }

    /// The track's words are others at `now`: `lyric` gives a note's by
    /// its lasting name. Where that changes the lyric of a note singers
    /// have not begun, every such note is taken out and told of again in
    /// the order they were, so that each is laid out on its new lyric and
    /// the notes around it give way to that one. A note singers have
    /// begun keeps its lyric: a mouth does not jump. Returns whether any
    /// note was told of again: the notes singers have begun may be laid
    /// out anew then. Never allocates.
    pub fn reword(&mut self, now: u64, lyric: impl Fn(u64) -> Option<Syllable>) -> bool {
        let waits = |note: &&Written| !note.begun;
        let mut waiting = self.notes.iter().filter(waits);
        if !waiting.any(|note| note.syllable != lyric(note.uid)) {
            return false;
        }
        self.again.clear();
        let waiting = self.notes.iter().filter(waits);
        self.again.extend(waiting.map(|note| note.told_at(now)));
        for at in 0..self.again.len() {
            self.call_off(self.again[at].id, now);
        }
        for at in 0..self.again.len() {
            let ahead = self.again[at];
            self.announce(now, ahead, lyric(ahead.uid));
        }
        true
    }

    /// The note `id` ended at `now`, when that is before its written end:
    /// a note that follows it is one that starts about now.
    pub fn ended(&mut self, id: NoteId, now: u64) {
        if let Some(note) = self.get_mut(id).filter(|note| note.started) {
            note.end = note.end.min(now);
        }
    }

    /// Every key, or the one named, was let go at `now` without naming
    /// a note: the notes on it that have started ended then, and those
    /// that singers had only begun are to be begun again at their note on.
    pub fn let_go(&mut self, key: Option<u8>, now: u64) {
        let on_key = |note: &&mut Written| key.is_none_or(|key| key == note.key);
        for note in self.notes.iter_mut().filter(on_key) {
            if note.started {
                note.end = note.end.min(now);
            } else {
                note.let_go = note.begun;
            }
        }
    }

    /// A note with a lyric that singers are to begin by `now`, marked as
    /// begun: the earliest first.
    pub fn due(&mut self, now: u64) -> Option<Written> {
        let rate = self.rate;
        let waiting = self.notes.iter_mut().filter(|note| !note.begun);
        let due = waiting
            .filter_map(|note| Some((note.begins(rate)?, note)))
            .filter(|(begins, _)| *begins <= now)
            .min_by_key(|(begins, _)| *begins);
        let (_, note) = due?;
        note.begun = true;
        Some(*note)
    }

    /// When the next note with a lyric is to be begun, if any waits.
    pub fn next_due(&self) -> Option<u64> {
        let waiting = self.notes.iter().filter(|note| !note.begun);
        waiting.filter_map(|note| note.begins(self.rate)).min()
    }

    /// The note `id` as it is laid out now, when singers have begun it.
    pub fn sung_now(&self, id: NoteId) -> Option<Plan> {
        let note = self.notes.iter().find(|note| note.id == id)?;
        note.plan.filter(|_| note.begun)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48000.0;

    fn frames(seconds: f64) -> u64 {
        (seconds * RATE).round() as u64
    }

    /// A score that is told of `(lyric, key, start, length)` in seconds,
    /// each as far ahead as the choir asks, or at frame 0. Notes are
    /// numbered from 0 in the order given, and begun when they are due.
    fn told(notes: &[(&str, u8, f64, f64)]) -> Score {
        let mut score = Score::new();
        for (i, &note) in notes.iter().enumerate() {
            let now = frames(note.2).saturating_sub(frames(NOTICE));
            while score.due(now).is_some() {}
            tell(&mut score, now, i as NoteId, note);
        }
        score
    }

    fn tell(
        score: &mut Score,
        now: u64,
        id: NoteId,
        (ipa, key, start, length): (&str, u8, f64, f64),
    ) -> Option<NoteId> {
        let ahead = Ahead {
            key,
            velocity: 0.8,
            id,
            starts_in: (frames(start) - now) as u32,
            length: frames(length) as u32,
            uid: id as u64,
        };
        let syllable = (!ipa.is_empty()).then(|| Syllable::parse(ipa));
        score.announce(now, ahead, syllable)
    }

    fn note(score: &mut Score, id: NoteId) -> Written {
        *score.get_mut(id).expect("the note is kept")
    }

    fn plan_of(score: &mut Score, id: NoteId) -> Plan {
        note(score, id).plan.expect("the note has a lyric")
    }

    #[test]
    fn the_choir_asks_for_less_than_a_second() {
        assert!((0.5..1.0).contains(&NOTICE), "{NOTICE}");
    }

    #[test]
    fn a_syllable_begins_ahead_of_its_note_by_its_consonants() {
        let mut score = told(&[("stɑ", 60, 2.0, 1.0), ("ɑ", 60, 2.5, 1.0)]);
        let lead = lead(&Syllable::parse("stɑ"));
        assert!(lead > 0.05);
        assert_eq!(plan_of(&mut score, 0).start(), -lead);
        // The first waits to be begun, then the second, which begins on
        // its note.
        assert_eq!(score.next_due(), Some(frames(2.0) - frames(lead)));
        assert!(score.due(frames(2.0) - frames(lead) - 1).is_none());
        assert_eq!(score.due(frames(2.0) - frames(lead)).map(|n| n.id), Some(0));
        assert_eq!(score.next_due(), Some(frames(2.5)));
    }

    #[test]
    fn a_note_told_of_late_begins_no_earlier_than_it_was_told() {
        let mut score = Score::new();
        tell(&mut score, frames(1.0), 0, ("stɑ", 60, 1.0, 1.0));
        assert_eq!(plan_of(&mut score, 0).start(), 0.0);
        assert_eq!(score.next_due(), Some(frames(1.0)));
    }

    #[test]
    fn a_note_without_a_lyric_waits_for_its_note_on() {
        let mut score = told(&[("", 60, 1.0, 1.0)]);
        assert_eq!(note(&mut score, 0).plan, None);
        assert_eq!(score.next_due(), None);
        assert!(score.due(frames(3.0)).is_none());
    }

    #[test]
    fn the_note_before_gives_up_its_end_and_is_sung_on_from() {
        let mut score = told(&[("lɑ", 60, 1.0, 1.0)]);
        let whole = plan_of(&mut score, 0);
        let now = frames(2.0) - frames(NOTICE);
        while score.due(now).is_some() {}
        let changed = tell(&mut score, now, 1, ("stɑ", 62, 2.0, 1.0));
        assert_eq!(changed, Some(0), "its singers are told");
        let wanted = lead(&Syllable::parse("stɑ"));
        let cut = plan_of(&mut score, 0);
        assert!((cut.end() - (1.0 - wanted)).abs() < 1e-9, "{}", cut.end());
        assert_eq!(whole.end(), 1.0);
        let second = note(&mut score, 1);
        assert_eq!(second.after, Some(0));
        assert!((second.plan.unwrap().start() + wanted).abs() < 1e-9);
    }

    #[test]
    fn a_rest_makes_a_new_breath_and_its_time_goes_to_the_consonants() {
        let wanted = lead(&Syllable::parse("stɑ"));
        // A rest shorter than the consonants: the note gives up the rest.
        let rest = wanted / 2.0;
        let mut score = told(&[("lɑ", 60, 1.0, 1.0), ("stɑ", 62, 2.0 + rest, 1.0)]);
        assert_eq!(note(&mut score, 1).after, None);
        let end = plan_of(&mut score, 0).end();
        assert!((end - (1.0 - (wanted - rest))).abs() < 1e-9, "{end}");
        assert!((plan_of(&mut score, 1).start() + wanted).abs() < 1e-9);
        // A longer rest: the note keeps its end.
        let mut score = told(&[("lɑ", 60, 1.0, 1.0), ("stɑ", 62, 2.0 + 2.0 * wanted, 1.0)]);
        assert_eq!(plan_of(&mut score, 0).end(), 1.0);
        assert!((plan_of(&mut score, 1).start() + wanted).abs() < 1e-9);
    }

    #[test]
    fn each_part_of_a_chord_follows_its_own_line() {
        let mut score = told(&[
            ("lɑ", 60, 1.0, 1.0),
            ("lɑ", 72, 1.0, 1.0),
            ("li", 74, 2.0, 1.0),
            ("li", 59, 2.0, 1.0),
            // Only one note can follow a note.
            ("li", 60, 2.0, 1.0),
        ]);
        assert_eq!(note(&mut score, 2).after, Some(1));
        assert_eq!(note(&mut score, 3).after, Some(0));
        assert_eq!(note(&mut score, 4).after, None);
    }

    #[test]
    fn a_note_that_runs_on_far_into_the_next_is_another_part() {
        let mut score = told(&[("lɑ", 60, 1.0, 1.04), ("li", 62, 2.0, 1.0)]);
        assert_eq!(note(&mut score, 1).after, Some(0), "played legato");
        let mut score = told(&[("lɑ", 60, 1.0, 1.5), ("li", 62, 2.0, 1.0)]);
        assert_eq!(note(&mut score, 1).after, None);
        assert_eq!(plan_of(&mut score, 0).end(), 1.5);
    }

    #[test]
    fn a_note_without_a_lyric_is_sung_on_from_and_keeps_its_end() {
        let mut score = told(&[("", 60, 1.0, 1.0)]);
        let now = frames(2.0) - frames(NOTICE);
        assert_eq!(tell(&mut score, now, 1, ("stɑ", 62, 2.0, 1.0)), None);
        let second = note(&mut score, 1);
        assert_eq!(second.after, Some(0));
        assert!(second.plan.unwrap().start() < 0.0);
        // And a note without a lyric follows nothing: it is a new voice.
        let mut score = told(&[("lɑ", 60, 1.0, 1.0), ("", 62, 2.0, 1.0)]);
        assert_eq!(note(&mut score, 1).after, None);
        assert_eq!(plan_of(&mut score, 0).end(), 1.0);
    }

    #[test]
    fn a_note_called_off_gives_the_note_before_its_end_back() {
        let mut score = told(&[("lɑ", 60, 1.0, 1.0), ("stɑ", 62, 2.0, 1.0)]);
        assert!(plan_of(&mut score, 0).end() < 1.0);
        let now = frames(2.0) - frames(NOTICE) + 10;
        assert_eq!(score.call_off(1, now), Some(0));
        assert_eq!(plan_of(&mut score, 0).end(), 1.0);
        assert!(score.get_mut(1).is_none());
        // Another note can follow it now.
        tell(&mut score, now, 2, ("li", 64, 2.0, 1.0));
        assert_eq!(note(&mut score, 2).after, Some(0));
        // Calling off a note that is not known changes nothing.
        assert_eq!(score.call_off(77, now), None);
    }

    /// The lyrics of `notes`, under the names [`told`] gives them.
    fn lyrics(notes: &[&str]) -> impl Fn(u64) -> Option<Syllable> {
        let lyrics: Vec<_> = notes
            .iter()
            .map(|ipa| (!ipa.is_empty()).then(|| Syllable::parse(ipa)))
            .collect();
        move |note| lyrics.get(note as usize).copied().flatten()
    }

    fn laid_out(score: &mut Score, id: NoteId) -> (f64, f64, Option<NoteId>) {
        let note = note(score, id);
        let plan = note.plan.expect("the note has a lyric");
        (plan.start(), plan.end(), note.after)
    }

    #[test]
    fn a_lyric_written_after_its_note_was_told_of_is_laid_out_as_if_told_with_it() {
        let line = [("lɑ", 60, 1.0, 1.0), ("", 62, 2.0, 1.0), ("", 64, 3.0, 1.0)];
        let mut score = told(&line);
        // Half a second before the second note, when the first is sung.
        let now = frames(1.5);
        assert!(note(&mut score, 0).begun && !note(&mut score, 1).begun);
        assert_eq!(plan_of(&mut score, 0).end(), 1.0);
        assert!(score.reword(now, lyrics(&["lɑ", "stɑ", "li"])));

        let with = [
            ("lɑ", 60, 1.0, 1.0),
            ("stɑ", 62, 2.0, 1.0),
            ("li", 64, 3.0, 1.0),
        ];
        let mut wanted = told(&with);
        for id in 0..3 {
            assert_eq!(laid_out(&mut score, id), laid_out(&mut wanted, id), "{id}");
        }
        assert!(plan_of(&mut score, 0).end() < 1.0);
        // Its consonants are still to come, and come.
        assert!(!note(&mut score, 1).begun);
        assert!(score.due(now).is_none());
        assert_eq!(score.due(frames(2.0)).map(|note| note.id), Some(1));
    }

    /// Every waiting note is told of again, not only the one whose lyric
    /// is another: that one gives way to the note after it, too.
    #[test]
    fn a_note_that_gets_a_lyric_between_two_that_keep_theirs_gives_way_to_the_next() {
        let line = |second| {
            [
                ("lɑ", 60, 1.0, 1.0),
                (second, 62, 2.0, 1.0),
                ("stɑ", 64, 3.0, 1.0),
            ]
        };
        let mut score = told(&line(""));
        assert!(score.reword(frames(1.5), lyrics(&["lɑ", "li", "stɑ"])));
        let mut wanted = told(&line("li"));
        for id in 0..3 {
            assert_eq!(laid_out(&mut score, id), laid_out(&mut wanted, id), "{id}");
        }
        assert!(plan_of(&mut score, 1).end() < 1.0);
    }

    /// The note before is closing for the old lyric and can give no
    /// more: the new lyric has the time that one gave.
    #[test]
    fn a_lyric_changed_as_the_note_before_closes_has_the_room_that_one_gave() {
        let mut score = told(&[("lɑst", 60, 1.0, 1.0), ("stɑ", 62, 2.0, 1.0)]);
        let gave = 1.0 - plan_of(&mut score, 0).end();
        assert!(gave > 0.1, "{gave}");
        assert!(score.reword(frames(1.72), lyrics(&["lɑst", "mi"])));
        assert_eq!(
            1.0 - plan_of(&mut score, 0).end(),
            gave,
            "it is past the change"
        );
        let second = note(&mut score, 1);
        assert!((second.room.ahead - gave).abs() < 1e-9, "{:?}", second.room);
        assert!(second.plan.unwrap().start() < -0.03, "the m is sung ahead");
    }

    #[test]
    fn a_lyric_taken_off_a_note_gives_the_note_before_its_end_back() {
        let mut score = told(&[("lɑ", 60, 1.0, 1.0), ("stɑ", 62, 2.0, 1.0)]);
        assert!(plan_of(&mut score, 0).end() < 1.0);
        assert!(score.reword(frames(1.5), lyrics(&["lɑ", ""])));
        assert_eq!(plan_of(&mut score, 0).end(), 1.0);
        let second = note(&mut score, 1);
        assert!(second.plan.is_none() && !second.begun);
        assert_eq!(score.next_due(), None);
    }

    #[test]
    fn words_that_change_no_waiting_note_leave_the_score_as_it_is() {
        let line = [("lɑ", 60, 1.0, 1.0), ("stɑ", 62, 2.0, 1.0)];
        let mut score = told(&line);
        let before = format!("{:?}", score.notes);
        // The same words, and another lyric for the note being sung: a
        // mouth does not jump.
        for words in [["lɑ", "stɑ"], ["mi", "stɑ"], ["", "stɑ"]] {
            assert!(!score.reword(frames(1.5), lyrics(&words)));
            assert_eq!(format!("{:?}", score.notes), before);
        }
        // Nor does it once singers have begun the second note's s.
        let begins = frames(2.0 + plan_of(&mut score, 1).start()) + 1;
        assert_eq!(score.due(begins).map(|note| note.id), Some(1));
        let before = format!("{:?}", score.notes);
        assert!(!score.reword(begins, lyrics(&["lɑ", "li"])));
        assert_eq!(format!("{:?}", score.notes), before);
    }

    #[test]
    fn singers_past_the_change_keep_their_plan_and_the_next_note_is_late() {
        // The second note is told of when the first is in its last sound.
        let mut score = told(&[("lɑt", 60, 1.0, 1.0)]);
        let whole = plan_of(&mut score, 0);
        let now = frames(1.98);
        while score.due(now).is_some() {}
        assert_eq!(tell(&mut score, now, 1, ("stɑ", 62, 2.0, 1.0)), None);
        assert_eq!(plan_of(&mut score, 0), whole);
        let second = note(&mut score, 1);
        assert_eq!(second.after, Some(0));
        assert_eq!(second.plan.unwrap().start(), 0.0, "no room ahead of it");
        // Calling it off changes nothing either.
        assert_eq!(score.call_off(1, now), None);

        // Told of while the first holds its vowel, the end is still open.
        let mut score = told(&[("lɑt", 60, 1.0, 1.0)]);
        let now = frames(1.5);
        while score.due(now).is_some() {}
        assert_eq!(tell(&mut score, now, 1, ("stɑ", 62, 2.0, 1.0)), Some(0));
        assert!(plan_of(&mut score, 0).end() < 1.0);
    }

    /// A score told of `first` for `length` seconds and then of `next`,
    /// `gap` seconds after its end, both with full notice: the room
    /// `next` got ahead of it, when the choir's clock says `first` ends
    /// and `next` begins, and whether the plan of `first` runs to where
    /// its room ends.
    fn met(first: &str, length: f64, gap: f64, next: &str) -> Option<(f64, f64, f64, bool)> {
        let follows = 1.0 + length + gap;
        if follows <= 1.0 {
            return None;
        }
        let mut score = told(&[(first, 60, 1.0, length), (next, 62, follows, 1.0)]);
        let begins = plan_of(&mut score, 1).start();
        let first = note(&mut score, 0);
        let (ends, fits) = first.plan.map_or((length, true), |plan| {
            let given = given_up(length, first.room.cut);
            (plan.end(), (plan.end() - (length - given)).abs() < 1e-9)
        });
        Some((-begins, 1.0 + ends, follows + begins, fits))
    }

    #[test]
    fn the_notice_asked_for_is_enough_for_the_note_before_to_give_way() {
        let lyrics = [
            "lɑ",
            "ɑt",
            "stɹɑŋks",
            "aɪ",
            "aɪː",
            "splaɪnts",
            "aɪːŋkts",
            "aɪːmpst",
            "tʃaɪːtʃ",
            "m",
        ];
        let nexts = ["ɑ", "lɑ", "sɑ", "tʃɑ", "stɹɑ", "splɑ"];
        for (first, next) in lyrics
            .iter()
            .flat_map(|a| nexts.iter().map(move |b| (a, b)))
        {
            let lead = lead(&Syllable::parse(next));
            for (length, gap) in (1..=400)
                .map(|i| f64::from(i) * 0.005)
                .flat_map(|length| [-0.04, 0.0, 0.005, 0.07, 0.15].map(|gap| (length, gap)))
            {
                let Some((room, ends, begins, fits)) = met(first, length, gap, next) else {
                    continue;
                };
                let case = format!("{first} {length} {gap} {next}");
                let given = given_up(length, lead - gap);
                let wanted = (gap + given).clamp(0.0, lead);
                assert!((room - wanted).abs() < 1e-6, "{case}: {room} of {wanted}");
                // The one ends where the other begins, unless a rest is
                // between them or the first is too short for its words.
                if fits && gap + given >= 0.0 && gap < lead {
                    assert!((ends - begins).abs() < 1e-6, "{case}: {ends} {begins}");
                }
            }
        }
    }

    #[test]
    fn a_diphthong_that_holds_its_second_vowel_gives_way_like_any_other() {
        // The note was begun before the next one was told of, and its
        // first vowel is over soon. That is the same vowel for as long
        // as it lasts in a shorter note too: the way to the second is no
        // planned line that a shorter note would bend.
        for length in (1..=400).map(|i| f64::from(i) * 0.005) {
            let (room, ..) = met("aɪːtʃtʃtʃtʃ", length, 0.0, "stɹɑ").unwrap();
            let given = given_up(length, lead(&Syllable::parse("stɹɑ")));
            assert!((room - given).abs() < 1e-9, "{length}: {room}");
        }
    }

    #[test]
    fn a_note_that_runs_on_into_the_next_ends_where_that_one_begins() {
        let (room, ends, begins, _) = met("lɑt", 1.0, -0.03, "stɑ").unwrap();
        let lead = lead(&Syllable::parse("stɑ"));
        assert!((room - lead).abs() < 1e-9);
        assert!((ends - begins).abs() < 1e-9 && (ends - (1.97 - lead)).abs() < 1e-9);
    }

    #[test]
    fn after_a_rest_a_note_without_a_lyric_gives_nothing() {
        let (room, ..) = met("", 1.0, 0.03, "stɑ").unwrap();
        assert!((room - 0.03).abs() < 1e-9, "{room}");
    }

    #[test]
    fn a_note_told_of_late_gets_no_more_room_than_the_time_left() {
        let mut score = told(&[("lɑt", 60, 1.0, 1.0)]);
        let whole = plan_of(&mut score, 0);
        while score.due(frames(1.5)).is_some() {}
        // Told of as it starts: nothing is asked of the note before.
        assert_eq!(
            tell(&mut score, frames(2.0), 1, ("stɑ", 62, 2.0, 1.0)),
            None
        );
        assert_eq!(plan_of(&mut score, 0), whole);
        assert_eq!(plan_of(&mut score, 1).start(), 0.0);
        // Told of 40 ms ahead, after a note without a lyric whose singers
        // it takes: it begins then, not earlier.
        let mut score = told(&[("", 60, 1.0, 1.0)]);
        tell(&mut score, frames(1.96), 1, ("stɑ", 62, 2.0, 1.0));
        assert!((plan_of(&mut score, 1).start() + 0.04).abs() < 1e-9);
        assert_eq!(score.next_due(), Some(frames(1.96)));
    }

    #[test]
    fn a_note_that_ended_early_is_followed_from_where_it_ended() {
        // The first is written to 3.0 s and its key is let go at 1.0 s.
        let mut score = told(&[("lɑ", 62, 0.5, 2.5), ("lɑ", 50, 2.0, 1.0)]);
        score.get_mut(0).unwrap().started = true;
        score.get_mut(1).unwrap().started = true;
        score.ended(0, frames(1.0));
        score.ended(77, frames(1.0));
        // Told again later, it still ended when it first did.
        score.ended(0, frames(1.4));
        tell(&mut score, frames(1.0), 3, ("li", 64, 1.05, 0.2));
        assert_eq!(note(&mut score, 3).after, None, "a rest of 50 ms");
        assert_eq!(note(&mut score, 0).next, Some(3), "but it follows");
        tell(
            &mut score,
            frames(3.0) - frames(NOTICE),
            2,
            ("li", 60, 3.0, 1.0),
        );
        assert_eq!(note(&mut score, 2).after, Some(1));
        // A note that has not started has not ended; one that ended at
        // its written end stays as it was.
        let mut score = told(&[("lɑ", 62, 0.5, 2.5)]);
        score.let_go(None, frames(1.0));
        score.get_mut(0).unwrap().started = true;
        score.let_go(Some(61), frames(1.0));
        score.let_go(None, frames(3.2));
        tell(&mut score, frames(3.0) - 10, 1, ("li", 60, 3.0, 1.0));
        assert_eq!(note(&mut score, 1).after, Some(0));
        score.let_go(None, frames(2.0));
        score.call_off(1, frames(2.0));
        tell(&mut score, frames(3.0) - 10, 2, ("li", 60, 3.0, 1.0));
        assert_eq!(note(&mut score, 2).after, None);
    }

    #[test]
    fn a_full_score_takes_no_more_notes_and_old_notes_make_room() {
        let mut score = Score::new();
        for id in 0..MAX_WRITTEN as NoteId + 5 {
            tell(&mut score, 0, id, ("lɑ", (id % 100) as u8, 0.5, 1.0));
        }
        assert!(score.get_mut(MAX_WRITTEN as NoteId - 1).is_some());
        assert!(score.get_mut(MAX_WRITTEN as NoteId).is_none());
        assert_eq!(score.notes.capacity(), MAX_WRITTEN);
        // Once those are over, others are taken.
        tell(&mut score, frames(3.0), 500, ("lɑ", 60, 3.5, 1.0));
        assert_eq!(score.notes.len(), 1);
        // A note told of again is kept once.
        tell(&mut score, frames(3.0), 500, ("li", 60, 3.6, 1.0));
        assert_eq!(score.notes.len(), 1);
    }
}
