//! Every overlay cloud a scan tool draws, by the id the viewport keeps it under. One enum, so two
//! overlays cannot share an id: the viewport keeps what it uploaded by id, and two that shared one
//! showed each other's colours (Free Form's shading and Find All's regions were both
//! `u64::MAX - 8`, Fit's and Clean Up's area marks, Select's and Edit Surface's). The numbers are
//! the ones the files wrote by hand before.

/// A scan overlay's cloud.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum Overlay {
    /// The deviation map.
    Deviation = 1,
    /// Scan's marks.
    Marks = 2,
    /// Find Symmetry's colouring by mismatch.
    Mismatch = 3,
    /// Clean Up's marks.
    Clean = 4,
    /// Edit Surface's fitted points.
    SurfaceFit = 5,
    /// Find All's shapes.
    Shapes = 6,
    /// The scan selection.
    Selection = 7,
    /// Find All's regions.
    Regions = 8,
    /// Split's pieces.
    Split = 9,
    /// Flatten's flat piece.
    Flatten = 10,
    /// Fit Patches' shading.
    Patches = 11,
    /// Flat Template's shading.
    Template = 12,
    /// A scan run's marks.
    Run = 13,
    /// Free Form's shading.
    FreeForm = 14,
    /// What a Select click would take.
    SelectHover = 15,
    /// Clean Up's area.
    CleanArea = 21,
    /// Fit's area.
    Fit = 22,
    /// Edit Surface's shading.
    SurfaceShade = 23,
    /// What Complete by Mirroring would add, shown before OK.
    Fill = 24,
    /// What the scanner did not see.
    Unseen = 31,
}

impl Overlay {
    /// The id the viewport keeps this overlay's cloud under: the top of the numbered ids, which no
    /// design counts up to, and never one of a design's random ids (their version bits are set).
    pub(crate) const fn id(self) -> u128 {
        (u64::MAX - self as u64) as u128
    }
}

#[cfg(test)]
mod tests {
    /// Every scan overlay takes its id here: one numbered by hand in its own file could repeat
    /// another's unseen.
    #[test]
    fn no_overlay_id_is_numbered_by_hand() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut by_hand = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            if text.lines().any(|l| l.trim_start().starts_with("const ") && ["= u64::MAX - ", "= u128::MAX - "].iter().any(|by| l.contains(by))) {
                by_hand.push(path.display().to_string());
            }
        }
        assert!(by_hand.is_empty(), "overlay ids numbered by hand, not through `Overlay`: {by_hand:?}");
    }
}
