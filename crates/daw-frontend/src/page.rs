//! The pages that have a timeline of their own.

/// The page a command is for, where it means something else on each: Cut,
/// Copy and Paste, Loop, Select Loop Range. Each page has its own
/// selection, and the other's is not in sight there, so it does not
/// count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The arrangement: clips, a time range over every track, and the
    /// automation points of the lanes there. The Mix page counts as this
    /// one.
    Arrange,
    /// The note editor: notes, its time range, and the automation points
    /// of the lanes under them.
    Notes,
}

/// Whether the note editor lists a track of `kind` beside the notes: the
/// tracks whose content shows there, an instrument's notes and an audio
/// track's clips. A bus has neither; the arrangement lists it. (The
/// master is not among the tracks: the list has it below them.)
pub fn beside_notes(kind: daw_model::TrackKind) -> bool {
    kind.takes_notes() || kind.takes_clips()
}

#[cfg(test)]
mod tests {
    use daw_model::TrackKind;

    use super::*;

    #[test]
    fn the_tracks_with_notes_or_clips_are_listed_beside_the_notes() {
        assert!(beside_notes(TrackKind::Instrument));
        assert!(beside_notes(TrackKind::Audio));
        assert!(!beside_notes(TrackKind::Bus));
    }
}
