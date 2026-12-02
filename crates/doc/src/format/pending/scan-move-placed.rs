//! A design saves `scan_placed`: for each Move of a scan, the feature ids of the sketches and
//! constructions made from the scan that the Move placed again with it. Deleting or suppressing
//! the Move puts them back where they were. Older designs have none: deleting such a Move leaves
//! those sketches where the Move put them, as it always did. The last release opens a design with
//! it with a warning about the newer format and keeps what it can't read.
