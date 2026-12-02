//! A scan's clean steps gain Tidy Rim (`{"op": "tidy_rim", "ears", "rows", "even", "holes"}`):
//! triangles hanging on the scan's open edges taken off, rows of triangles taken off the rim, and
//! the rim evened out within a distance. Older designs have no such step. The last release opens
//! a design with one with a warning about the newer format and keeps what it can't read.
