//! A Scan Clean step can be Split Mesh (`{"op": "split", "cutter", "keep", "envelope", "facing"}`):
//! a scan an earlier step has already changed, cut by a plane (`{"kind": "plane", "point",
//! "normal"}`) or a curve on it (`{"kind": "curve", "points", "closed", "facing", "reach",
//! "ribbon"}`), in the scan's own frame, and the side `keep` (1 or -1) kept. When the design opens
//! the step cuts the scan the steps before it left. A scan no step has changed is still cut in
//! its Insert Mesh, as before. An older design has no such step and is not rewritten. The last
//! release opens a design with one with a warning about the newer format, keeps the step it can't
//! read and shows the scan without it.
//!
//! A Scan Clean step can also be Mirror Fill (`{"op": "mirror_fill", "point", "normal", "reach"}`):
//! Complete by Mirroring's plane (in the scan's own frame) and the reach given, if any. When the
//! design opens the step adds the scan's reflected triangles that land where it has nothing to
//! the scan itself. An older design keeps its Complete by Mirroring as the mesh import of its own
//! it always was (`<scan> Mirror Fill`), not rewritten. The last release opens a design with the
//! step with a warning about the newer format, keeps the step it can't read and shows the scan
//! without the fill.
