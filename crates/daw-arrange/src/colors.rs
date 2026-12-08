//! The colour of each track, wherever it is shown: its clips and lanes in
//! the arrange view, its header, its notes and lanes in the piano roll.

use daw_model::{Project, Track, TrackId};

use crate::scene::Rgba;

/// The colours tracks get when the model gives them none, by their place in
/// the project: Breeze's accent hues.
const AUTOMATIC: [Rgba; 8] = [
    Rgba::rgb(0x3d, 0xae, 0xe9),
    Rgba::rgb(0x27, 0xae, 0x60),
    Rgba::rgb(0xf6, 0x74, 0x00),
    Rgba::rgb(0x9b, 0x59, 0xb6),
    Rgba::rgb(0xda, 0x44, 0x53),
    Rgba::rgb(0x1a, 0xbc, 0x9c),
    Rgba::rgb(0xfd, 0xbc, 0x4b),
    Rgba::rgb(0x2e, 0x86, 0xc1),
];

/// Every track of the project with its colour, in project order.
pub fn track_colors(project: &Project) -> impl Iterator<Item = (&Track, Rgba)> {
    let tracks = project.tracks.iter().enumerate();
    tracks.map(|(row, track)| {
        let color = match track.color {
            Some(c) => Rgba::rgb(c.0, c.1, c.2),
            None => AUTOMATIC[row % AUTOMATIC.len()],
        };
        (&**track, color)
    })
}

/// The colour of one track, while it exists.
pub fn track_color(project: &Project, track: TrackId) -> Option<Rgba> {
    let mut colors = track_colors(project);
    colors.find(|(t, _)| t.id == track).map(|(_, color)| color)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use daw_model::{Color, TrackKind};

    use super::*;

    #[test]
    fn a_track_keeps_its_own_colour_and_the_others_go_by_place() {
        let mut project = Project::new("t");
        for (name, color) in [("a", None), ("b", Some(Color(1, 2, 3))), ("c", None)] {
            let mut track = Track::new(TrackKind::Instrument, name);
            track.color = color;
            project.tracks.push(Arc::new(track));
        }
        let colors: Vec<Rgba> = track_colors(&project).map(|(_, c)| c).collect();
        assert_eq!(colors, [AUTOMATIC[0], Rgba::rgb(1, 2, 3), AUTOMATIC[2]]);
        let last = project.tracks[2].id;
        assert_eq!(track_color(&project, last), Some(AUTOMATIC[2]));
    }
}
