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
