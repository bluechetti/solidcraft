//! A Remesh step with an offset or a shell keeps `into`, the name of the body it makes of its
//! result: the offset or shell is a body of its own beside the scan, and the scan is left as it
//! is. Older designs have no `into`: their offset or shell step makes the scan again as that
//! surface, as it always did. The last release opens a design with `into` with a warning about the
//! newer format and keeps what it can't read, so its offset or shell replaces the scan there.
