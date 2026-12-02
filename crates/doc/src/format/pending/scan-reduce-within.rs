//! A Reduce Mesh step of a scan can keep a tolerance: `within`, in mm, how far the reduced surface
//! may lie from the scan as the step met it, measured as a distance both ways. Older designs have
//! none: their steps reduce to their share, count or error limit, as they always did. The last
//! release opens a design with a tolerance with a warning about the newer format and keeps what it
//! can't read.
