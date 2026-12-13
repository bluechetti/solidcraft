//! The scan to CAD commands, added to the command list in one call (see `gather_command_specs`).
//! A new scan command module is listed here, not in `mod.rs`, so an upstream release that edits
//! that list does not conflict with this fork's scan work.

use super::{CommandSpec, scan};

pub(super) fn extend(v: &mut Vec<&'static CommandSpec>) {
    v.extend(scan::COMMANDS.iter());
    v.extend(scan::mesh::COMMANDS.iter());
    v.extend(scan::align::COMMANDS.iter());
    v.extend(scan::bolt_pattern::COMMANDS.iter());
    v.extend(scan::fillet::COMMANDS.iter());
    v.extend(scan::fit_features::COMMANDS.iter());
    v.extend(scan::flatten::COMMANDS.iter());
    v.extend(scan::furring::COMMANDS.iter());
    v.extend(scan::mating::COMMANDS.iter());
    v.extend(scan::patches::COMMANDS.iter());
    v.extend(scan::plan::COMMANDS.iter());
    v.extend(scan::reconstruct::COMMANDS.iter());
    v.extend(scan::refit::COMMANDS.iter());
    v.extend(scan::section_read::COMMANDS.iter());
    v.extend(scan::select::COMMANDS.iter());
    v.extend(scan::thickness::COMMANDS.iter());
    v.extend(scan::split::COMMANDS.iter());
    v.extend(scan::survey::COMMANDS.iter());
    v.extend(scan::template::COMMANDS.iter());
    v.extend(scan::wrap_scan::COMMANDS.iter());
    v.extend(scan::panel_export::COMMANDS.iter());
    v.extend(scan::tolerance::COMMANDS.iter());
}
