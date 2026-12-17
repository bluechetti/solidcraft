//! Find All and Reconstruct (#8615), after SurfaceCraft's Scan to CAD: `scan.find_all` cuts the
//! scan into regions, each a simple shape or freeform, and colours the scan by them;
//! `scan.reconstruct` reads what those shapes make (prisms, a turned part, repeats, round holes)
//! and proposes what to build. Each proposal is built as ordinary features, so the result is an
//! editable model: `scan.extrude_it` sketches a prism's profile off its walls and extrudes it,
//! `scan.revolve_it` sketches a turned part's profile off its faces held to its axis and revolves
//! it, `scan.cut_it` cuts a round hole, and `scan.pattern_it` repeats a cut hole as its row or
//! ring does. The first body built is new (`<scan> Reconstructed`) and each after joins it.

use cad_geom::det::DetMath as _;
use std::sync::Arc;

use cad_values::{Plane, Vec2, Vec3};
use serde_json::{Value, json};
use solidcraft_geom::prelude::*;
use solidcraft_scan::Scan;
pub use solidcraft_scan::fit::Shape;
use solidcraft_scan::profile::{self, Outline, Piece, Turned};
/// What Reconstruct reads off a scan, as its dialog lists it.
pub use solidcraft_scan::reconstruct::Reading;
use solidcraft_scan::reconstruct::{self, Layout};
use solidcraft_scan::segment::{self, Outcome};
use solidcraft_sketch::{ConstraintKind, Sketch};

use super::CommandSpec;
use crate::params::{bad, bool_, str_};
use crate::schema::scan_reconstruct::ScanFitSample;
use crate::schema::scan_reconstruct::{
    ScanBuildResult, ScanChamferItParams, ScanChamferItResult, ScanChamfered, ScanCutBackItParams, ScanCutItParams, ScanEdgeChamfer, ScanEdgeRound,
    ScanExtrudeItParams, ScanFilletItParams, ScanFilletItResult, ScanFilleted, ScanFindAllParams, ScanFindAllResult, ScanHole, ScanHoleForm,
    ScanHoleItParams, ScanNestParams, ScanPatternItParams, ScanPrism, ScanReconstructParams, ScanReconstructResult, ScanReconstructSelectionParams,
    ScanRepeat, ScanRestParams, ScanRestResult, ScanRevolveItParams, ScanRotational, ScanShapeFound, ScanShapeItParams, ScanShell, ScanShellItParams,
    ScanSpokes, ScanStackItParams, ScanToCadParams, ScanToCadResult, ScanTurned, ScanWheelBuilt, ScanWheelLofted, ScanWheelSpoke,
};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const FIND_ALL_CONTRACT: TypedContract<ScanFindAllParams> = TypedContract::new();
const RECONSTRUCT_CONTRACT: TypedContract<ScanReconstructParams> = TypedContract::new();
const RECONSTRUCT_SELECTION_CONTRACT: TypedContract<ScanReconstructSelectionParams> = TypedContract::new();
const EXTRUDE_IT_CONTRACT: TypedContract<ScanExtrudeItParams> = TypedContract::new();
const REVOLVE_IT_CONTRACT: TypedContract<ScanRevolveItParams> = TypedContract::new();
const CUT_IT_CONTRACT: TypedContract<ScanCutItParams> = TypedContract::new();
const HOLE_IT_CONTRACT: TypedContract<ScanHoleItParams> = TypedContract::new();
const SHAPE_IT_CONTRACT: TypedContract<ScanShapeItParams> = TypedContract::new();
const STACK_IT_CONTRACT: TypedContract<ScanStackItParams> = TypedContract::new();
const CUT_BACK_IT_CONTRACT: TypedContract<ScanCutBackItParams> = TypedContract::new();
const REST_CONTRACT: TypedContract<ScanRestParams> = TypedContract::new();
const TO_CAD_CONTRACT: TypedContract<ScanToCadParams> = TypedContract::new();
const PATTERN_IT_CONTRACT: TypedContract<ScanPatternItParams> = TypedContract::new();
const FILLET_IT_CONTRACT: TypedContract<ScanFilletItParams> = TypedContract::new();
const CHAMFER_IT_CONTRACT: TypedContract<ScanChamferItParams> = TypedContract::new();
/// How far outside a prism's outline scan is still that prism's wall astray, as a share of the
/// part's size: further out it is another part of the thing, and Nest does not allow for it.
const NEST_ASTRAY: f64 = 0.01;
const NEST_CONTRACT: TypedContract<ScanNestParams> = TypedContract::new();
const SHELL_IT_CONTRACT: TypedContract<ScanShellItParams> = TypedContract::new();
/// What to try when the kernel refuses Shell from Scan's shell.
const SHELL_IT_FIX: &str = "run Shell from Scan before Fillet All from Scan (a round on the rim stops the kernel shelling a drafted body), or shell by hand with a thinner wall (solid.shell)";

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("scan.find_all", "Find All", crate::checked!("scan.find_all", find_all))
        .at("SCAN", "RECONSTRUCT")
        .icon("colored_components")
        .noundo()
        .contract(&FIND_ALL_CONTRACT)
        .output(output_schema_for::<ScanFindAllResult>)
        .params("body?: mesh body (default: the selected or only one); tolerance?: mm (the least distance a shape may lie from the scan and still take it; default: the scan's tolerance when one is set, else three times its noise, and on a coarse scan (triangles over a hundredth of its size long: a fused depth-camera scan) at least 0.4 of a triangle's edge; raise it for a scan smooth but off by more than its noise, as a fused depth-camera scan is); show?: bool (false takes the colouring away); limit?: n (only the n largest shapes in the reply, their numbers kept; `more_shapes` counts the rest): the whole scan cut into regions, each a plane, cylinder, sphere, cone or torus or freeform (the scan's noise sets how close a shape must lie), coloured in the viewport; a view and not an undo step → shapes [{index, kind, area, triangles, rms, point, on_scan, direction?, radius?, minor?, half_angle?, hole?}], more_shapes?, freeform, freeform_area, in_shapes, noise, tolerance"),
    CommandSpec::new("scan.reconstruct", "Reconstruct", crate::checked!("scan.reconstruct", read_scan))
        .at("SCAN", "RECONSTRUCT")
        .icon("auto_constrain")
        .noundo()
        .contract(&RECONSTRUCT_CONTRACT)
        .output(output_schema_for::<ScanReconstructResult>)
        .params("body?: mesh body (default: the selected or only one); tolerance?: mm (Find All read again with this least tolerance, as scan.find_all takes it); selected?: bool (default false: the whole scan; true: only the part of it selected, read as a part of its own, and each step proposed takes `selected`): what Find All's shapes make (it runs Find All first when it has not run on this scan): prisms (stretches of one section along a direction a plane faces), a turned part (most of the shapes about one axis), repeats (in a row, round an axis, in a grid, drilled along the radius) and the round holes no profile holds; reads only → shapes, in_shapes, prisms [{index, direction, middle, depth, walls, ends, open, draft (degrees the walls lean in, a moulded part's)}], turned? {point, direction, faces, share}, shell? {thickness, inner, open} (walls of one thickness, open at an end: Shell from Scan hollows the body), holes [{index, shape, radius, diameter, mouth, bottom, depth, repeat?, layout?}], repeats, built?, proposals [{command, params}], note?"),
    CommandSpec::new("scan.reconstruct_selection", "Reconstruct Selection", crate::checked!("scan.reconstruct_selection", read_selection))
        .at("SCAN", "RECONSTRUCT")
        .icon("auto_constrain")
        .noundo()
        .contract(&RECONSTRUCT_SELECTION_CONTRACT)
        .output(output_schema_for::<ScanReconstructResult>)
        .params("body?: mesh body (default: the one selected on): scan.reconstruct with selected: true, what the shapes make on the part of the scan selected, read as a part of its own (a boss, a turned feature, a hole of a part too busy to read whole), and the steps that build it, each with `selected`; refused with nothing selected; reads only → as scan.reconstruct"),
    CommandSpec::new("scan.reconstruct_rest", "Reconstruct the Rest", crate::checked!("scan.reconstruct_rest", rest::reconstruct_rest))
        .at("SCAN", "RECONSTRUCT")
        .icon("auto_constrain")
        .contract(&REST_CONTRACT)
        .output(output_schema_for::<ScanRestResult>)
        .params("body?: mesh body (default: the selected or only one); rounds?: 1 to 20 (default 6): after the steps Reconstruct proposes have built `<scan> Reconstructed`, what it leaves of the scan unexplained, piece by piece: each round selects the largest piece the body does not explain yet (scan.select unexplained), reads it as a part of its own (scan.reconstruct_selection) and runs the steps proposed for it, taking back each that is refused or leaves the body no closer to the scan (its fit verdict); a piece that adds nothing is passed over for the next, three in a row end it; the selection is cleared after; one undo step → body, solid, changed, note? (when nothing was kept: why), rounds [{piece, area, proposed, kept, taken_back [{command, why}], note?}] (a piece inside the body that nothing builds from is cut back to its flat face last, scan.cut_back_it), kept, stop (why it ended; a scan that could not be read against the body is said here), verdict?"),
    CommandSpec::new("scan.to_cad", "Scan to CAD", crate::checked!("scan.to_cad", rest::to_cad))
        .icon("auto_constrain")
        .contract(&TO_CAD_CONTRACT)
        .output(output_schema_for::<ScanToCadResult>)
        .params("body? (or scan?): mesh body (default: the selected or only one); clean?: bool (default true: the clean steps scan.survey names first: repair, remove floating, its tolerance, and denoise or fill holes when it names them); tolerance?: mm (set before Find All, instead of Survey's); rest?: 0 to 20 rounds of scan.reconstruct_rest after the proposed steps (default 6; 0: none); second_try?: bool (default true: where the route built nothing, the scan is wrapped instead, scan.wrap_scan, `second_try` in the reply saying so; a model the route built is always the result, shown, and where it does not hold the scan as the plan asks `next` points to the closest copy; false never wraps); square?: bool (default true: a scan nothing has placed yet (no Move of it) is squared to the world first, scan.quick_align, its own step; false builds where the scan lies); want?: editable|exact|best (the kind of model: editable as second_try false; exact wraps the scan whatever the route holds and keeps the wrap unless the features hold more, the other hidden beside it; best as second_try true; default: the plan's, scan.plan {want}, else best): the automatic route in one command, as the scripted benchmark runs it: scan.find_all, scan.reconstruct, each step it proposes run into `<scan> Reconstructed` (a step whose fit verdict is worse, or that is refused, taken back), the rest rounds, then, where the model falls short of the plan's target and the part can be stacked, Stacked Extrudes from Scan in the route's place, kept only when it builds a feature for each loop of its slices (not slabs) and holds more of the scan (`route_changed` in losses), then scan.verdict; one undo step. A scan in the wrong unit, or a wall or panel, builds nothing and says what to run in `next`. Run it first, then work on the verdict's places Every loss is listed whatever the verdict says (a step refused or taken back, a piece nothing built, a place the model is off by a feature's width, a tolerance too coarse to see small features). What it builds is edited by name: the base prism's depth is the parameter `thickness` (a plate) or `length`, each hole's size `hole1_diameter` (`hole1_cb_diameter`, `hole1_cb_depth`, `hole1_csk_diameter`) and so on, `_2` after a name that is taken; change one with parameters.change. → body, solid?, steps [{command, kept, verdict?, explained?, why?}], kept, rest?, verdict?, second_try? {kept: wrap|route, route, wrap?, route_body?, wrap_body?, why}, next, losses?[{code, severity (lost, degraded, note), subject, message, area?, at?}]"),
    CommandSpec::new("scan.extrude_it", "Extrude from Scan", crate::checked!("scan.extrude_it", fitted_extrude_it))
        .icon("extrude")
        .contract(&EXTRUDE_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); prism?: index of scan.reconstruct's prisms (default 0); into?: body to join (default: `<scan> Reconstructed`, made new when there is none); pattern?: bool (default true: a new prism whose outline repeats round its middle with lands on its tip circle, a gear, is the circle extruded, one gap cut through and the cut patterned, `count` in the reply; false: the whole outline in one sketch): the prism's profile sketched halfway along it off its walls exactly as fitted (lines and arcs from crossing to crossing, joins held tangent) and extruded symmetric to its depth; a drafted prism (its `draft` not 0) sketched at its low end and extruded tapered by its draft; one undo step A straight prism that starts a body has its depth as a parameter: `thickness` when it is no deeper than its outline is wide, else `length` (`_2` after a name that is taken); a joined or drafted prism keeps a number. → sketch, feature, solid, operation, lines, arcs, tangents, depth, fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.revolve_it", "Revolve from Scan", crate::checked!("scan.revolve_it", fitted_revolve_it))
        .icon("revolve")
        .contract(&REVOLVE_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); wall?: mm (one side of a skin, a profile open at both ends, `skin` in the reply: revolved as a surface and thickened this much away from the scanned side, not closed into a solid); spokes?: turned|patterned|each (a wheel: the web turned and its windows cut; one spoke lofted along its run and patterned; every spoke lofted from its own sections; lofted spokes kept only where the scan lies closer to them; default by the plan's want, editable: patterned, else each); into?: body to join (default: `<scan> Reconstructed`, made new when there is none): the turned part's profile sketched on a plane through its axis, each face held to the axis (cylinders level, ends upright, rounds tangent), and revolved all the way round, one undo step → sketch, feature, solid, operation, lines, arcs, tangents, count? and openings? (a wheel's windows), wheel? {profile: spliced|section|barrel_only, spoke_angle?, spokes [{angle, refused?, within?}], openings: kept|taken_back|not_cut|none, within_before?, within_after?, lofted? {form: patterned|each, kept, count?, sections?, within_turned?, within_lofted?, refused?}} (a wheel whose spokes were seen as windows: the spoke sectioned, each section refused and why, and the windows judged as a step of their own), fallbacks? [barrel_only_profile | openings_taken_back | spokes_not_lofted] (each also said in note or openings), note?, fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.cut_it", "Cut Hole from Scan", crate::checked!("scan.cut_it", fitted_cut_it))
        .icon("hole")
        .contract(&CUT_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); hole?: index of scan.reconstruct's holes (default 0); into?: body to cut (default: `<scan> Reconstructed`): a circle sketched square to the hole outside its mouth and cut as deep as the scan has the hole, one undo step → sketch, feature, solid, operation, depth, fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.cut_back_it", "Cut Back from Scan", crate::checked!("scan.cut_back_it", fitted_cut_back_it))
        .icon("extrude")
        .contract(&CUT_BACK_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body (default: the selected or only one); into?: body to cut (default: `<scan> Reconstructed`): where the body stands over a flat face of the scan (a slab the scan does not have, a step in the part the body fills), cuts the body back to that face. The piece of the scan selected gives the face (scan.select with `unexplained` selects a piece the body does not explain; one whose `side` is `extra` lies inside the body): the plane most of the piece lies on (at least half of it; the rest the steps that rise from it), as far over the scan as the body's material stands over it. Its outline is sketched on the face, grown a little past edges nothing rises from and held at the foot of a step, and cut away as far as the body stands over the face. Refused when the piece is not such a face, the face is under 10 tolerances square or a thousandth of the scan, or the body stands over it by no more than the tolerance or by more than a quarter of its size. Reconstruct the Rest runs it on a piece inside the body that nothing else builds from; one undo step → sketch, feature, solid, operation (cut), lines, depth (how far it cut), note, fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.hole_it", "Hole from Scan", crate::checked!("scan.hole_it", fitted_hole_it))
        .icon("hole")
        .contract(&HOLE_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); hole?: index of scan.reconstruct's holes (default: the first with a `form`); thread?: bool (default false: a bore the size of a tap drill drilled plain at that size, which the scan cannot tell from a tapped one; true: tapped with the thread its size suggests, listed); into?: body to drill (default: `<scan> Reconstructed`): a hole read as a Hole feature makes it (its `form`: counterbore, countersink, drilled blind with its drill point or a flat bottom, tapped) drilled with Hole at its mouth along its axis, through or as deep as the scan has it, the sizes read as designed; one undo step The hole's size is a parameter, `hole1_diameter` for hole 0 (`hole1_cb_diameter` and `hole1_cb_depth` for a counterbore, `hole1_csk_diameter` for a countersink); its depth stays a number. → feature, solid, operation, depth, fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.loft_it", "Loft from Scan", crate::checked!("scan.loft_it", fitted_loft_it))
        .icon("loft")
        .contract(&SHAPE_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to join (default: `<scan> Reconstructed`, made new when there is none): the part scan.reconstruct reads as sections lofted (its `loft`: no prism, turned part, pipe or coil read, every slice square to the direction it runs one closed loop; the direction two flat ends face apart along, else its longest): each section sketched as a closed fit-point spline through the slice's points, laid out from matching starts so the loft does not twist, and lofted end to end; one undo step → feature, solid, operation, depth (the length), fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.stack_it", "Stacked Extrudes from Scan", crate::checked!("scan.stack_it", fitted_stack_it))
        .icon("extrude")
        .contract(&STACK_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to join (default: `<scan> Reconstructed`, made new when there is none); direction?: [x,y,z] to stack along (default: the axis scan.reconstruct reads, `turned` or `partly_turned`; with none, whichever of the ways the part's walls stand and its largest planes face reads it in fewest slabs); features?: bool (default true: where the loops of the slices that last hold the slices, the part is built one feature for each loop for as long as it lasts, an outline or a pocket sketched once and extruded both ways to its two ends with its draft, a circle whose radius is in no line revolved, the rounds its walls end in filleted where the kernel builds them, `note` saying what was built; false: slabs always): the part read as slabs along that direction, off the scan's own sections: sliced square to the axis from end to end, the slices whose loops match and each lean in a line with height within the tolerance one slab; a slab that does not lean: its middle slice fitted as Section to Sketch fits a cut (lines and arcs, its holes too, the profiles that are material in the cut), sketched at the slab's low end and extruded to its high end; one whose loops lean (a cone, a drafted casting): each loop extruded tapered by its own draft, holes cut, straight where the kernel will not taper; nothing built for a slab stands more than two tolerances past the scan's own loops in the slab's lowest and highest slices: a tapered slab that would is built straight from its middle slice, and a straight one that would is built a step for each slice (`note` names them, `fallbacks` holds `slabs_in_steps`, and `lip_in_steps` when it is a turned part's end, which Revolve from Scan turns from a section); the slabs joined into one body, specks apart from it taken away; for a part whose shapes make no prism and no turned profile Revolve from Scan can build (a cast flange, a wheel's hub); one undo step → sketch (the last), feature (the last), solid, operation, lines, arcs, depth (the slabs' heights together), fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.pipe_it", "Pipe from Scan", crate::checked!("scan.pipe_it", fitted_pipe_it))
        .icon("pipe")
        .contract(&SHAPE_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to join (default: `<scan> Reconstructed`, made new when there is none): the bar bent along a flat path scan.reconstruct reads (its `pipe`: cylinders for the straight runs, tori of the same tube for the bends, each running on from the one before): the path through their axes sketched as lines and arcs, joined where a run touches a bend, and the bar's circle swept along it with Pipe; one undo step → sketch, feature, solid, operation, lines, arcs, depth (the path's length), fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.tubes_it", "Tubes from Scan", crate::checked!("scan.tubes_it", fitted_tubes_it))
        .icon("pipe")
        .contract(&SHAPE_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to join (default: `<scan> Reconstructed`, made new when there is none): the round tubes bent through space scan.reconstruct reads (its `tubes`: tori of one tube radius for the bends, cylinders for the straight stretches, each running on from the one before, in any direction; a manifold's runners): each tube's path a 3D spline through points along its axis (its own sketch, `Tube N Path`), the tube's circle swept along it with Pipe and joined into one body; one undo step → feature (the last), solid, operation, count (tubes swept), depth (their length together), note? (the tubes the kernel could not sweep), fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?}"),
    CommandSpec::new("scan.coil_it", "Coil from Scan", crate::checked!("scan.coil_it", fitted_coil_it))
        .icon("coil")
        .contract(&SHAPE_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to join (default: `<scan> Reconstructed`, made new when there is none): the coil spring scan.reconstruct reads (its `coil`: tori alike round one axis, each leaning by the helix's angle; the pitch that lines the wire up on one helix, the turns the scan's height holds, the hand): the wire's circle sketched where it starts, on the plane through the axis, and wound with Coil; one undo step → sketch, feature, solid, operation, depth (the height wound), fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.thread_it", "Thread from Scan", crate::checked!("scan.thread_it", fitted_thread_it))
        .icon("thread")
        .contract(&SHAPE_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to thread (default: `<scan> Reconstructed`): the screw thread scan.reconstruct reads (its `thread`: the flanks swept by one helical motion about the axis of a cylinder of the part, as deep as a thread's teeth for their pitch; its pitch, diameters, length and hand), cut as a modelled ISO metric thread (its `designation`, the nearest size within the scan's reading) on the body's cylinder about that axis, from the free end the teeth start at; one undo step → feature, solid, operation, depth (the thread's length), fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.pattern_it", "Pattern from Scan", crate::checked!("scan.pattern_it", fitted_pattern_it))
        .icon("pattern_circ")
        .contract(&PATTERN_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); hole?: index of scan.reconstruct's holes, one that repeats (default: the first that does); feature?: the cut to repeat (default: the one Cut Hole from Scan made for that hole): the cut repeated as the row or ring of holes is, with its count and spacing, one undo step → feature, solid, count, fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.fillet_it", "Fillet All from Scan", crate::checked!("scan.fillet_it", fitted_fillet_it))
        .icon("fillet")
        .contract(&FILLET_IT_CONTRACT)
        .output(output_schema_for::<ScanFilletItResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to fillet (default: `<scan> Reconstructed`): each round along an edge that scan.reconstruct reads and no profile holds (its `fillets`), measured off the scan as Fillet from Scan does at the edge of the body it rounds; the edges where a round fits the scan filleted at the radius measured (to 0.01 mm, edges within 3 % of each other at their mean: no rounding to a stock size), one Fillet for each radius, one undo step; an edge where the scan shows a sharp edge, or no edge of the body, is set aside → body, solid, fillets [{radius, edges, suggested? (the multiple of 0.5 mm it is near, not used)}], set_aside, features, fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.shell_it", "Shell from Scan", crate::checked!("scan.shell_it", fitted_shell_it))
        .icon("shell")
        .contract(&SHELL_IT_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to hollow (default: `<scan> Reconstructed`): the body hollowed to the thickness of the walls scan.reconstruct reads (its `shell`: planes in pairs facing apart, one behind the other, the same distance apart), the faces with no inner face behind them left open; run it after Extrude from Scan and before Fillet All from Scan; one undo step → feature, solid, operation, depth (the thickness), fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
    CommandSpec::new("scan.nest", "Nest", crate::checked!("scan.nest", nest))
        .icon("extrude")
        .contract(&NEST_CONTRACT)
        .output(output_schema_for::<ScanBuildResult>)
        .params("body?: mesh body; selected?: bool; prism?: index of scan.reconstruct's prisms (default 0; a prism with square walls: a drafted one is refused); clearance?: mm or a length expression such as a parameter's name (default 0.3 mm: the gap round the part and under it; the pocket follows it up to twice what it is built with, tight inside corners being cut square for that); allowance?: mm added to the clearance (default: measured, how far the scan stands proud of the fitted outline and of the end it sits on, so the least gap is the clearance; 0 for the clearance alone); margin?: mm of block round the part and under it (default 10); deep?: share of the part's depth the pocket holds (default 0.5); turned?: bool (default: true when Reconstruct reads a turned part and no prism): the prism's outline sketched (`Nest Pocket`), offset outward by the clearance as a sketch offset (so the pocket follows it), and cut into a block (`<scan> Nest`) drawn round it; a turned part (turned: true) lies on its side in a cradle instead: its profile revolved (`<scan> Nest Part`), every face of it offset outward by the clearance, and cut from a block whose top holds that share of the part's diameter (allowance 0); one undo step → sketch, feature (the cut), solid, depth (of the pocket, less the clearance), allowance, lines, arcs"),
    CommandSpec::new("scan.chamfer_it", "Chamfer All from Scan", crate::checked!("scan.chamfer_it", fitted_chamfer_it))
        .icon("chamfer")
        .contract(&CHAMFER_IT_CONTRACT)
        .output(output_schema_for::<ScanChamferItResult>)
        .params("body?: mesh body; selected?: bool (default false; true: the reading of the part of the scan selected, as scan.reconstruct with selected gave it); into?: body to chamfer (default: `<scan> Reconstructed`): each flat chamfer along an edge that scan.reconstruct reads and no profile holds (its `chamfers`), cut at the edge of the body it cuts at the distance its two faces give; one Chamfer for each distance, one undo step; an edge the kernel refuses is set aside A chamfer whose two legs differ (up to 4 to 1) is cut with two distances: the first along the face that faces up most, the second along the other (distance2). → body, solid, chamfers [{distance, edges}], set_aside, features, fit {solid, before?, after: {within, explained, rms, points}, verdict: first|better|same|worse, note?} (the body measured against a sample of the scan before and after the step)"),
];

/// What Find All found on a scan, and what Reconstruct reads off it: view state for the viewport
/// to colour, kept while the scan's mesh is the same (building from it leaves it so).
#[derive(Debug)]
pub struct ScanShapes {
    pub scan: String,
    fingerprint: u64,
    /// Where the scan's positions and triangles were held, and how many: the same storage is the
    /// same mesh, told without reading it.
    held: [usize; 4],
    pub outcome: Outcome,
    pub reading: Reading,
    /// Each triangle's region (an index into the outcome's segments), for colouring.
    pub regions: Vec<u32>,
    /// Whether the viewport colours the scan by its regions.
    pub shown: bool,
    /// What Reconstruct last read off the part of the scan selected (`selected`), if it has.
    pub region: Option<Arc<RegionShapes>>,
    /// The least tolerance Find All was asked to read with (0: its own from the scan's noise).
    pub least: f64,
}

/// What Reconstruct read off the part of a scan selected, and which selection that was.
#[derive(Debug)]
pub struct RegionShapes {
    /// One flag a triangle of the scan.
    selection: Arc<Vec<bool>>,
    pub region: reconstruct::Region,
    /// Read as the plug that would fill the selection (`plug`).
    plug: bool,
}

impl RegionShapes {
    /// Whether it was read off `selected`, as a plug or not.
    fn of(&self, selected: &Arc<Vec<bool>>, plug: bool) -> bool {
        self.plug == plug && (Arc::ptr_eq(&self.selection, selected) || *self.selection == **selected)
    }
}

/// The reading a Reconstruct step works from: the whole scan's, or (`selected`) the part of it
/// selected now.
/// The builders' questions answered from what each is about. While they are switched one at a
/// time, `SOLIDCRAFT_SCAN_OWN` (a list of form, step, speck, snap, guard) names more to try.
const OWN: solidcraft_scan::budget::Own = solidcraft_scan::budget::Own { form: false, step: true, speck: true, snap: false, guard: true };

fn own() -> solidcraft_scan::budget::Own {
    let mut own = OWN;
    if let Ok(more) = std::env::var("SOLIDCRAFT_SCAN_OWN") {
        for name in more.split(',') {
            match name.trim() {
                "form" => own.form = true,
                "step" => own.step = true,
                "speck" => own.speck = true,
                "snap" => own.snap = true,
                "guard" => own.guard = true,
                _ => {}
            }
        }
    }
    own
}

struct View {
    found: Arc<ScanShapes>,
    region: Option<Arc<RegionShapes>>,
}

impl View {
    fn reading(&self) -> &Reading {
        self.region.as_ref().map_or(&self.found.reading, |r| &r.region.reading)
    }

    /// The distances a builder reads this scan by ([`solidcraft_scan::budget::Measures`]): each
    /// question in [`OWN`] from what it is about (the scan's noise, triangles and tolerance), the
    /// rest from Find All's tolerance.
    fn measures(&self, s: &Session) -> solidcraft_scan::budget::Measures {
        let outcome = self.outcome();
        let scan = &self.found.scan;
        let edge = super::with_shown(s, scan, |pos, tri| solidcraft_scan::remesh::typical_edge(&self.scan(pos, tri))).unwrap_or(0.0);
        let scanned =
            solidcraft_scan::budget::Scanned { find_all: outcome.tolerance, noise: outcome.noise, tolerance: super::tolerance::of(s, scan), edge };
        solidcraft_scan::budget::Measures::of(scanned, own())
    }

    /// [`View::measures`] for a step that builds Find All's shapes (a prism, a hole, a nest):
    /// its guards, skins and margins stay at Find All's tolerance, the one its shapes were read at.
    /// Measured 2026-12-15: at the scan's tolerance instead, where that is coarser (the CAD meshes
    /// of the tests) a cut stopped short of the face it opens on, a box's cavity was not cut and
    /// the bracket's rest step was refused; where it is finer (the rim, 0.745 against 0.2) the rim
    /// held a little less (0.8523 for 0.8557). Stack It reads its own slices and keeps
    /// [`View::measures`].
    fn shape_measures(&self, s: &Session) -> solidcraft_scan::budget::Measures {
        solidcraft_scan::budget::Measures { guard: self.outcome().tolerance, ..self.measures(s) }
    }

    fn outcome(&self) -> &Outcome {
        self.region.as_ref().map_or(&self.found.outcome, |r| &r.region.outcome)
    }

    /// The scan the reading is of: the whole, or the part selected, on the scan's points.
    fn scan<'a>(&'a self, positions: &'a [Vec3], triangles: &'a [[u32; 3]]) -> Scan<'a> {
        match &self.region {
            Some(r) => Scan::new(positions, &r.region.triangles),
            None => Scan::new(positions, triangles),
        }
    }

    fn selected(&self) -> bool {
        self.region.is_some()
    }
}

/// The reading for `p`: the whole scan's ([`shapes`]), or with `selected` the part of it selected
/// now, read the first time it is asked for and kept while the selection and the scan are the
/// same.
fn view(s: &mut Session, p: &Value, cmd: &str, show: bool) -> Result<View> {
    let found = shapes(s, p, cmd, show)?;
    if !bool_(p, "selected").unwrap_or(false) {
        return Ok(View { found, region: None });
    }
    let selection = super::select::selected(s)
        .filter(|k| k.scan == found.scan && k.count > 0)
        .ok_or_else(|| bad(cmd, format!("nothing is selected on `{}`: select the part to rebuild first (Select on Scan)", found.scan)))?;
    let plug = bool_(p, "plug").unwrap_or(false);
    if let Some(region) = found.region.clone().filter(|r| r.of(&selection.selected, plug)) {
        return Ok(View { found, region: Some(region) });
    }
    let region = {
        let shown = super::shown_mesh(s, &found.scan).ok_or_else(|| bad(cmd, format!("`{}` is not a scan", found.scan)))?;
        let (positions, triangles) = (shown.positions.as_slice(), shown.triangles.as_slice());
        let read = if plug { reconstruct::read_region_inside } else { reconstruct::read_region };
        read(&Scan::new(positions, triangles), &found.outcome, &selection.selected)
            .ok_or_else(|| bad(cmd, format!("too little is selected on `{}` to read: select at least 50 of its triangles", found.scan)))?
    };
    let region = Arc::new(RegionShapes { selection: selection.selected.clone(), region, plug });
    let with = Arc::new(found.with(found.shown, Some(region.clone())));
    s.scan_shapes = Some(with.clone());
    Ok(View { found: with, region: Some(region) })
}

impl ScanShapes {
    /// Whether it was found on `scan` as it is now: the same storage (asked every frame, at no
    /// cost), else the same fingerprint.
    pub fn current(&self, s: &Session) -> bool {
        super::shown_mesh(s, &self.scan).is_some_and(|m| {
            let (p, t) = (m.positions.as_slice(), m.triangles.as_slice());
            held(p, t) == self.held || fingerprint(p, t) == self.fingerprint
        })
    }

    /// What Reconstruct read off the part of the scan selected now, if it has read it.
    pub fn selected_region(&self, s: &Session) -> Option<Arc<RegionShapes>> {
        let selection = super::select::selected(s).filter(|k| k.scan == self.scan && k.count > 0)?;
        self.region.clone().filter(|r| r.of(&selection.selected, r.plug))
    }

    /// The same, shown or not, with the reading of a part of it selected.
    fn with(&self, shown: bool, region: Option<Arc<RegionShapes>>) -> ScanShapes {
        ScanShapes {
            scan: self.scan.clone(),
            fingerprint: self.fingerprint,
            held: self.held,
            outcome: self.outcome.clone(),
            reading: self.reading.clone(),
            regions: self.regions.clone(),
            shown,
            region,
            least: self.least,
        }
    }
}

pub(super) fn held(positions: &[Vec3], triangles: &[[u32; 3]]) -> [usize; 4] {
    [positions.as_ptr() as usize, positions.len(), triangles.as_ptr() as usize, triangles.len()]
}

/// A cheap fingerprint of a mesh: its sizes and every position's and triangle's bits, folded.
pub(super) fn fingerprint(positions: &[Vec3], triangles: &[[u32; 3]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (positions.len() as u64) ^ ((triangles.len() as u64) << 32);
    let mut mix = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(0x0000_0100_0000_01b3).rotate_left(5);
    };
    for p in positions {
        mix(p.x.to_bits());
        mix(p.y.to_bits());
        mix(p.z.to_bits());
    }
    for t in triangles {
        mix(u64::from(t[0]) | (u64::from(t[1]) << 21) | (u64::from(t[2]) << 42));
    }
    h
}

fn run(s: &mut Session, id: &str, p: Value) -> Result<Value> {
    super::super::find_command(id).ok_or_else(|| EngineError::UnknownCommand(id.into()))?.run_nested(s, &p)
}

fn reply<T: serde::Serialize>(r: T) -> Result<Value> {
    serde_json::to_value(r).map_err(|e| EngineError::Other(e.to_string()))
}

/// The least tolerance Find All reads `scan` with: `tolerance` when given, else the scan's own
/// tolerance when one was set for it (`scan.tolerance`), else none (0: its own from the noise).
fn least_tolerance(s: &Session, p: &Value, scan: &str, cmd: &str) -> Result<f64> {
    match p.get("tolerance").filter(|v| !v.is_null()) {
        Some(v) => v.as_f64().filter(|t| t.is_finite() && *t > 0.0 && *t < 1e6).ok_or_else(|| bad(cmd, "`tolerance` must be a length in mm above 0")),
        None => Ok(if super::tolerance::is_set(s, scan) { super::tolerance::of(s, scan) } else { 0.0 }),
    }
}

/// Find All on the scan `p` names (or the selected or only one), kept in the session: what was
/// found before on the same mesh is used again.
pub(crate) fn shapes(s: &mut Session, p: &Value, cmd: &str, show: bool) -> Result<Arc<ScanShapes>> {
    let name = super::mesh_body_name(s, str_(p, "body").filter(|b| !b.trim().is_empty()), cmd)?;
    let least = least_tolerance(s, p, &name, cmd)?;
    // Find All reads again when its tolerance changed, Reconstruct only when given one; the build
    // steps take the reading they were proposed from, whatever it was read with.
    let reads = cmd == "scan.find_all" || (cmd.starts_with("scan.reconstruct") && p.get("tolerance").is_some_and(|v| !v.is_null()));
    if let Some(known) = s.scan_shapes.clone().filter(|k| k.scan == name && k.current(s) && (!reads || k.least == least)) {
        if known.shown || !show {
            return Ok(known);
        }
        let shown = Arc::new(known.with(true, known.region.clone()));
        s.scan_shapes = Some(shown.clone());
        return Ok(shown);
    }
    let (outcome, reading, print, at, regions) = {
        let state = s.model.state();
        let body = state.body(&name).ok_or_else(|| bad(cmd, format!("no body `{name}`")))?;
        if !body.body.is_mesh() {
            return Err(bad(cmd, format!("`{name}` is not a scan (a mesh body)")));
        }
        // Where the scan shows: what is read off it and built from it is where it is drawn.
        let shown = super::shown_mesh(s, &name).ok_or_else(|| bad(cmd, format!("`{name}` is not a scan (a mesh body)")))?;
        let (positions, triangles) = (shown.positions.as_slice(), shown.triangles.as_slice());
        if triangles.is_empty() {
            return Err(bad(cmd, format!("`{name}` has no triangles")));
        }
        let scan = Scan::new(positions, triangles);
        // Cancel (control.cancel, the app's Cancel) stops it at its next region.
        let stop = || solidcraft_kernel::watch::current().is_some_and(|w| w.cancelled());
        let outcome = segment::find_all(&scan, &segment::Options { least_tolerance: least, ..segment::Options::default() }, &stop);
        // The round holes along a turned part's axis Find All is too coarse to read (a wheel's studs).
        let (outcome, reading) = {
            let _span = solidcraft_profile::span("scan", "find all: holes along the axis");
            reconstruct::with_holes_seen(&scan, outcome)
        };
        let reading = reading.unwrap_or_else(|| {
            let _span = solidcraft_profile::span("scan", "find all: shapes read");
            reconstruct::read(&scan, &outcome)
        });
        let _span = solidcraft_profile::span("scan", "find all: regions and fingerprint");
        let mut regions = vec![u32::MAX; triangles.len()];
        for (k, segment) in outcome.segments.iter().enumerate() {
            for &t in &segment.triangles {
                if let Some(slot) = regions.get_mut(t) {
                    *slot = k as u32;
                }
            }
        }
        (outcome, reading, fingerprint(positions, triangles), held(positions, triangles), regions)
    };
    let found = Arc::new(ScanShapes { scan: name, fingerprint: print, held: at, outcome, reading, regions, shown: show, region: None, least });
    s.scan_shapes = Some(found.clone());
    Ok(found)
}

/// What Find All found on the scan `name` before, if that is still the scan as it is now.
pub(crate) fn shapes_known(s: &Session, name: &str) -> Option<Arc<ScanShapes>> {
    s.scan_shapes.clone().filter(|k| k.scan == name && k.current(s))
}

/// Find All's shapes alone (no holes along an axis, nothing read off them, nothing kept in the
/// session) on `scan`, a reduction of the scan `name`, read with that scan's tolerance.
pub(crate) fn shapes_on(s: &Session, name: &str, scan: &Scan, cmd: &str) -> Result<segment::Outcome> {
    let least = least_tolerance(s, &Value::Null, name, cmd)?;
    let stop = || solidcraft_kernel::watch::current().is_some_and(|w| w.cancelled());
    Ok(segment::find_all(scan, &segment::Options { least_tolerance: least, ..segment::Options::default() }, &stop))
}

fn at(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn kind_name(shape: &Shape) -> &'static str {
    match shape {
        Shape::Plane { .. } => "plane",
        Shape::Cylinder { .. } => "cylinder",
        Shape::Sphere { .. } => "sphere",
        Shape::Cone { .. } => "cone",
        Shape::Torus { .. } => "torus",
    }
}

fn shape_found(s: &Session, found: &ScanShapes, index: usize) -> Option<ScanShapeFound> {
    let segment = found.outcome.segments.get(index)?;
    let shape = segment.shape?;
    let mut out = ScanShapeFound {
        index,
        kind: kind_name(&shape).into(),
        area: segment.area,
        triangles: segment.triangles.len(),
        rms: segment.rms,
        point: [0.0; 3],
        on_scan: [0.0; 3],
        direction: None,
        radius: None,
        minor: None,
        half_angle: None,
        hole: None,
    };
    // A point on the scan in the region's middle: the middle of the region's triangle nearest the
    // mean of a sample of its triangles' middles.
    if let Some(mesh) = super::shown_mesh(s, &found.scan) {
        let scan = Scan::new(&mesh.positions, &mesh.triangles);
        let middle_of = |t: usize| scan.corners(t).map(|[a, b, c]| (a + b + c) / 3.0);
        let step = (segment.triangles.len() / 500).max(1);
        let sample: Vec<Vec3> = segment.triangles.iter().step_by(step).filter_map(|&t| middle_of(t)).collect();
        if !sample.is_empty() {
            let mean = sample.iter().fold(Vec3::ZERO, |a, &p| a + p) / sample.len() as f64;
            if let Some(nearest) = sample.iter().min_by(|a, b| a.dist(mean).total_cmp(&b.dist(mean))) {
                out.on_scan = at(*nearest);
            }
        }
    }
    match shape {
        Shape::Plane { point, normal } => (out.point, out.direction) = (at(point), Some(at(normal))),
        Shape::Cylinder { point, axis, radius } => {
            (out.point, out.direction, out.radius) = (at(point), Some(at(axis)), Some(radius));
            out.hole = super::shown_mesh(s, &found.scan).map(|m| {
                let scan = Scan::new(&m.positions, &m.triangles);
                reconstruct::is_round_hole(&scan, segment, reconstruct::outward(&scan))
            });
        }
        Shape::Sphere { center, radius } => (out.point, out.radius) = (at(center), Some(radius)),
        Shape::Cone { apex, axis, half_angle } => {
            (out.point, out.direction, out.half_angle) = (at(apex), Some(at(axis)), Some(half_angle.to_degrees()))
        }
        Shape::Torus { center, axis, major, minor } => {
            (out.point, out.direction, out.radius, out.minor) = (at(center), Some(at(axis)), Some(major), Some(minor))
        }
    }
    Some(out)
}

pub(super) fn find_all(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.find_all";
    if bool_(p, "show") == Some(false) {
        if let Some(known) = s.scan_shapes.take() {
            s.scan_shapes = Some(Arc::new(known.with(false, known.region.clone())));
        }
        return reply(ScanFindAllResult {
            shown: false,
            body: None,
            shapes: Vec::new(),
            more_shapes: 0,
            freeform: 0,
            freeform_area: 0.0,
            in_shapes: 0.0,
            noise: 0.0,
            tolerance: 0.0,
            param_warnings: Vec::new(),
        });
    }
    let found = shapes(s, p, cmd, true)?;
    let count = found.reading.faces.len();
    let freeform: Vec<&segment::Segment> = found.outcome.segments.iter().filter(|g| g.shape.is_none()).collect();
    let mut listed: Vec<ScanShapeFound> = (0..count).filter_map(|k| shape_found(s, &found, k)).collect();
    // `limit`: the largest shapes only (an agent reads 20 of a scan's hundreds), numbers kept.
    let limit = match p.get("limit") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().filter(|n| *n > 0).ok_or_else(|| bad(cmd, "`limit` must be a whole number of shapes, 1 or more"))?),
    };
    let mut more_shapes = 0;
    if let Some(limit) = limit.and_then(|n| usize::try_from(n).ok())
        && listed.len() > limit
    {
        listed.sort_by(|a, b| b.area.total_cmp(&a.area));
        more_shapes = listed.len() - limit;
        listed.truncate(limit);
    }
    reply(ScanFindAllResult {
        shown: true,
        body: Some(found.scan.clone()),
        shapes: listed,
        more_shapes,
        freeform: freeform.len(),
        freeform_area: freeform.iter().map(|g| g.area).sum(),
        in_shapes: found.outcome.in_shapes,
        noise: found.outcome.noise,
        tolerance: found.outcome.tolerance,
        param_warnings: Vec::new(),
    })
}

/// A step Reconstruct proposes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proposal {
    /// The turned part, revolved.
    Revolve,
    /// A prism (its index), extruded.
    Extrude(usize),
    /// A round hole (its index), cut.
    Cut(usize),
    /// A hole as a Hole feature makes it (its index), drilled.
    Hole(usize),
    /// A cut hole's row or ring (the hole's index), patterned.
    Pattern(usize),
    /// A prism's row or ring (the first prism's index), its extrusion patterned.
    PatternPrism(usize),
    /// The rounds along edges no profile holds, filleted.
    Fillet,
    /// A coil spring, wound.
    Coil,
    /// A screw thread, cut.
    Thread,
    /// A bar bent along a flat path, swept.
    Pipe,
    /// Round tubes bent through space, each swept.
    Tubes,
    /// The part as sections, lofted.
    Loft,
    /// The flat chamfers along edges no profile holds, chamfered.
    Chamfer,
    /// Walls of one thickness: the body shelled.
    Shell,
}

impl Proposal {
    pub fn command(&self) -> &'static str {
        match self {
            Proposal::Revolve => "scan.revolve_it",
            Proposal::Extrude(_) => "scan.extrude_it",
            Proposal::Cut(_) => "scan.cut_it",
            Proposal::Hole(_) => "scan.hole_it",
            Proposal::Pattern(_) | Proposal::PatternPrism(_) => "scan.pattern_it",
            Proposal::Fillet => "scan.fillet_it",
            Proposal::Coil => "scan.coil_it",
            Proposal::Thread => "scan.thread_it",
            Proposal::Pipe => "scan.pipe_it",
            Proposal::Tubes => "scan.tubes_it",
            Proposal::Loft => "scan.loft_it",
            Proposal::Chamfer => "scan.chamfer_it",
            Proposal::Shell => "scan.shell_it",
        }
    }

    /// Its command's parameters, on scan `body`; `selected` when it was read off the part of the
    /// scan selected.
    pub fn params(&self, body: &str, selected: bool) -> Value {
        let mut p = match *self {
            Proposal::Revolve
            | Proposal::Fillet
            | Proposal::Chamfer
            | Proposal::Shell
            | Proposal::Coil
            | Proposal::Thread
            | Proposal::Pipe
            | Proposal::Tubes
            | Proposal::Loft => {
                json!({"body": body})
            }
            Proposal::Extrude(k) | Proposal::PatternPrism(k) => json!({"body": body, "prism": k}),
            Proposal::Cut(k) | Proposal::Hole(k) | Proposal::Pattern(k) => json!({"body": body, "hole": k}),
        };
        if let (true, Some(map)) = (selected, p.as_object_mut()) {
            map.insert("selected".into(), Value::Bool(true));
        }
        p
    }
}

/// What Reconstruct proposes, in the order to build it: the turned part (when its profile can be
/// read), else each prism, the main body first; then each hole cut and, where it repeats,
/// patterned, and last the rounds no profile holds filleted, once there is a body to cut and
/// fillet: one a step above builds, or one `built` before.
pub fn proposals(reading: &Reading, built: bool) -> Vec<Proposal> {
    let mut out = Vec::new();
    if reading.coil.is_some() {
        out.push(Proposal::Coil);
    }
    if reading.pipe.is_some() {
        out.push(Proposal::Pipe);
    }
    if !reading.tubes.is_empty() {
        out.push(Proposal::Tubes);
    }
    if reading.loft.is_some() {
        out.push(Proposal::Loft);
    }
    if reading.revolve.is_some() && reading.turned_unread.is_none() {
        out.push(Proposal::Revolve);
    }
    // A prism of a row or ring alike is extruded once and patterned.
    let made_by_pattern: std::collections::BTreeSet<usize> = reading.prism_repeats.iter().flat_map(|r| r.members[1..].iter().copied()).collect();
    for k in (0..reading.prisms.len()).filter(|k| !made_by_pattern.contains(k)) {
        out.push(Proposal::Extrude(k));
        if reading.prism_repeats.iter().any(|r| r.members.first() == Some(&k)) {
            out.push(Proposal::PatternPrism(k));
        }
    }
    if out.is_empty() && !built {
        return out;
    }
    // The shell before the cuts and rounds: a round on the rim made first stops the kernel
    // shelling a drafted body, and a hole cut first would be walled round by the shell.
    if reading.shell.is_some() {
        out.push(Proposal::Shell);
    }
    for (k, hole) in reading.holes.iter().enumerate() {
        out.push(if hole.form.is_some() { Proposal::Hole(k) } else { Proposal::Cut(k) });
        if hole.repeat.is_some() {
            out.push(Proposal::Pattern(k));
        }
    }
    // A thread once the shank or bore it is cut on is built (an ISO metric size: Thread from Scan cuts no
    // other).
    if reading.thread.as_ref().is_some_and(|t| shapes::metric_designation(t).is_some()) {
        out.push(Proposal::Thread);
    }
    if !reading.fillets.is_empty() {
        out.push(Proposal::Fillet);
    }
    if !reading.chamfers.is_empty() {
        out.push(Proposal::Chamfer);
    }
    out
}

/// The ISO metric size of the screw thread Reconstruct reads (`M10x1.5`), when it reads one of an
/// ISO size.
pub fn thread_designation(reading: &Reading) -> Option<String> {
    reading.thread.as_ref().and_then(shapes::metric_designation)
}

/// How many bends the bar Reconstruct reads bent along a path has (none without one).
pub fn pipe_bends(reading: &Reading) -> usize {
    reading.pipe.as_ref().map_or(0, |p| p.pieces.iter().filter(|k| matches!(k, solidcraft_scan::pipe::Piece::Arc { .. })).count())
}

/// The body Reconstruct builds on scan `scan`.
pub(super) fn built_name(scan: &str) -> String {
    format!("{scan} Reconstructed")
}

/// Whether the body Reconstruct builds on scan `scan` is in the design, so its holes can be cut.
pub fn is_built(s: &Session, scan: &str) -> bool {
    s.model.state().body(&built_name(scan)).is_some()
}

/// The route by hand to a turned part about the axis through `point` along `direction`, as
/// commands with their numbers: a sketch on a plane through the axis, the scan's section drawn in
/// it, and a revolve about the axis once one side's profile is closed.
fn by_hand(scan: &str, point: &[f64; 3], direction: &[f64; 3]) -> String {
    let d = Vec3::new(direction[0], direction[1], direction[2]);
    let helper = if d.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let Some(across) = d.cross(helper).normalized() else { return String::new() };
    let v = |q: Vec3| format!("[{:.4}, {:.4}, {:.4}]", q.x, q.y, q.z);
    let p = format!("[{:.3}, {:.3}, {:.3}]", point[0], point[1], point[2]);
    format!(
        ". Build it by hand: `sketch.create {{\"plane\": {{\"origin\": {p}, \"x_dir\": {}, \"y_dir\": {}}}}}` (a plane through the axis), `scan.section_sketch {{\"body\": \"{scan}\"}}` to draw the scan's cut in it, close one side's profile, then `solid.revolve {{\"axis\": {{\"origin\": {p}, \"dir\": {}}}}}`",
        v(d),
        v(across),
        v(d)
    )
}

fn layout_name(layout: &Layout) -> &'static str {
    match layout {
        Layout::Linear { .. } => "linear",
        Layout::Circular { .. } => "circular",
        Layout::Grid { .. } => "grid",
    }
}

/// Reconstruct Selection: Reconstruct on the part of the scan selected.
pub(super) fn read_selection(s: &mut Session, p: &Value) -> Result<Value> {
    let mut p = p.clone();
    if let Some(map) = p.as_object_mut() {
        map.insert("selected".into(), Value::Bool(true));
    } else {
        p = json!({"selected": true});
    }
    // Named the scan selected on, unless told.
    if p.get("body").and_then(Value::as_str).is_none_or(|b| b.trim().is_empty())
        && let Some(on) = super::select::selected(s).filter(|k| k.count > 0)
        && let Some(map) = p.as_object_mut()
    {
        map.insert("body".into(), Value::String(on.scan.clone()));
    }
    read_scan(s, &p)
}

/// With no prism and no axis, a part at least this share in Find All's shapes ...
const STACK_IN_SHAPES: f64 = 0.3;
/// ... its largest plane at least this share of its area (a lumpy blob's few small planes are no
/// walls to stack along).
const STACK_PLANE_SHARE: f64 = 0.1;

pub(super) fn read_scan(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.reconstruct";
    let view = view(s, p, cmd, true)?;
    let found = &view.found;
    let reading = view.reading();
    let built = str_(p, "into").filter(|b| !b.trim().is_empty()).map_or_else(|| built_name(&found.scan), str::to_owned);
    let built = s.model.state().body(&built).is_some_and(|b| !b.body.is_mesh() && !b.is_surface()).then_some(built);
    // How each prism's outline repeats round its middle (a gear's teeth), read off its profile.
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    let repeating: Vec<Option<ScanRotational>> = {
        let shown = super::shown_mesh(s, &found.scan);
        reading
            .prisms
            .iter()
            .map(|prism| {
                let shown = shown.as_ref()?;
                let scan = view.scan(shown.positions.as_slice(), shown.triangles.as_slice());
                let (plane, outlines) = profile::prism_profile(&scan, view.outcome(), reading, prism).ok()?;
                let found = profile::rotational(&profile::ring(outlines.first()?), measures.form)?;
                // On the middle slice, where the profile was read (a drafted prism is sketched at its low end).
                let on_plane = plane.origin + plane.x * found.centre.x + plane.y * found.centre.y;
                let centre = on_plane + prism.direction * (prism.middle() - on_plane).dot(prism.direction);
                Some(ScanRotational {
                    order: found.order,
                    centre: at(centre),
                    tip_diameter: 2.0 * found.tip,
                    root_diameter: 2.0 * found.root,
                    module: 2.0 * found.tip / (found.order as f64 + 2.0),
                })
            })
            .collect()
    };
    let prisms: Vec<ScanPrism> = reading
        .prisms
        .iter()
        .zip(repeating)
        .enumerate()
        .map(|(index, (prism, rotational))| ScanPrism {
            index,
            direction: at(prism.direction),
            middle: at(prism.middle()),
            depth: prism.depth(),
            walls: prism.walls.clone(),
            ends: prism.ends,
            open: prism.open,
            draft: prism.draft.to_degrees(),
            other_walls: prism.other.as_ref().map(|(walls, _)| walls.clone()),
            other_draft: prism.other.as_ref().map(|(_, d)| d.to_degrees()),
            rotational,
        })
        .collect();
    let holes: Vec<ScanHole> = reading
        .holes
        .iter()
        .enumerate()
        .map(|(index, h)| ScanHole {
            index,
            shape: h.face,
            radius: h.radius,
            diameter: 2.0 * h.radius,
            mouth: at(h.mouth),
            bottom: at(h.bottom),
            depth: h.depth(),
            repeat: h.repeat.map(|r| r.0),
            layout: h.repeat.map(|r| layout_name(&r.1).to_string()),
            form: h.form.as_ref().map(hole_form),
        })
        .collect();
    let repeats = reading.repeats.iter().map(scan_repeat).collect();
    let as_turned = |r: &solidcraft_scan::reconstruct::Revolve| ScanTurned {
        point: at(r.axis.point),
        direction: at(r.axis.direction),
        faces: r.members.clone(),
        share: r.share,
    };
    let turned = reading.revolve.as_ref().map(as_turned);
    let partly_turned = reading.partly_turned.as_ref().map(as_turned);
    let spokes = reading.spokes.as_ref().map(|sp| ScanSpokes { count: sp.count, faces: sp.faces.clone(), share: sp.share });
    let body = found.scan.clone();
    let plug = view.selected() && bool_(p, "plug").unwrap_or(false);
    let mut proposals: Vec<Value> = proposals(reading, built.is_some())
        .iter()
        // Read as a plug, only its prisms are built: each cut from the body (a pocket).
        .filter(|k| !plug || matches!(k, Proposal::Extrude(_)))
        .map(|k| {
            let mut params = k.params(&body, view.selected());
            if let (true, Some(map)) = (plug, params.as_object_mut()) {
                map.insert("plug".into(), Value::Bool(true));
                map.insert("cut".into(), Value::Bool(true));
            }
            json!({"command": k.command(), "params": params})
        })
        .collect();
    // No route to a body on the whole scan (no prism, no turned part, nothing built): wrap it, the
    // freeform route, so there is always a model to judge.
    // A part with an axis (read as turned, its profile unreadable, or partly turned) is stacked
    // first: slabs along the axis off its sections hold a flange, a hub and their holes, which a
    // wrap only covers (2026-11-29: a 4-bolt flange housing and a wheel, both wrapped).
    // A part with no axis but read partly in planes (a cast bracket, a housing whose walls are
    // not planes all the way) is stacked along the way its walls stand.
    let shaped: f64 = reading.faces.iter().map(|f| f.area).sum();
    let whole = if reading.in_shapes > 0.0 { shaped / reading.in_shapes } else { 0.0 };
    let largest_plane =
        reading.faces.iter().filter(|f| matches!(f.shape, solidcraft_scan::fit::Shape::Plane { .. })).map(|f| f.area).fold(0.0, f64::max);
    let planar = reading.in_shapes >= STACK_IN_SHAPES && whole > 0.0 && largest_plane >= STACK_PLANE_SHARE * whole;
    let stack = !view.selected() && (reading.revolve.is_some() || reading.partly_turned.is_some() || planar);
    if proposals.is_empty() && built.is_none() && !view.selected() {
        if reading.prisms.is_empty() && stack {
            proposals.push(json!({"command": "scan.stack_it", "params": {"body": body}}));
        } else {
            proposals.push(json!({"command": "scan.wrap_scan", "params": {"body": body}}));
        }
    }
    let note = if reading.faces.is_empty() {
        Some("Find All found no shape on the scan: it is all freeform".to_string())
    } else if let (true, Some(why)) = (reading.prisms.is_empty(), &reading.turned_unread) {
        let route = reading.revolve.as_ref().map(|r| by_hand(&found.scan, &at(r.axis.point), &at(r.axis.direction))).unwrap_or_default();
        Some(format!(
            "the part turns about one axis, but Revolve from Scan cannot read its profile: {why}. Stacked Extrudes from Scan (`scan.stack_it`) builds it from its sections instead, as slabs along the axis{route}"
        ))
    } else if let (Some(sp), Some(r)) = (&reading.spokes, &reading.revolve) {
        Some(format!(
            "a wheel: {} spokes (`spokes`) repeat round the turned part's axis, {}; Revolve from Scan turns the rim and hub, then cuts one opening between the spokes (read off the scan seen along the axis) and patterns it {} times round the axis (`solid.pattern.circular`, axis {{\"origin\": [{:.3}, {:.3}, {:.3}], \"dir\": [{:.4}, {:.4}, {:.4}]}}); its reply's `openings` says what was cut",
            sp.count,
            if sp.faces.is_empty() {
                "seen as the windows between them along the axis (no face of theirs read)".to_owned()
            } else {
                format!("{:.0}% of the shapes", 100.0 * sp.share)
            },
            sp.count,
            r.axis.point.x,
            r.axis.point.y,
            r.axis.point.z,
            r.axis.direction.x,
            r.axis.direction.y,
            r.axis.direction.z
        ))
    } else if let (true, Some(r)) = (reading.prisms.is_empty(), &reading.partly_turned) {
        Some(format!(
            "no turned part: round shapes share an axis (`partly_turned`) but cover only {:.0}% of the shapes, the rest flat or free (a wheel's spokes){}",
            100.0 * r.share,
            by_hand(&found.scan, &at(r.axis.point), &at(r.axis.direction))
        ))
    } else if reading.prisms.is_empty() && reading.revolve.is_none() {
        let unread = match reading.unread_prisms {
            0 => String::new(),
            1 => " (one set of walls runs along one direction, but no slice halfway along it goes round them)".to_string(),
            n => format!(" ({n} sets of walls run along one direction, but no slice halfway along them goes round them)"),
        };
        Some(format!(
            "the shapes make no prism and no turned part{unread}: build from Fit Plane, Fit Cylinder and Section to Sketch, or with free forms"
        ))
    } else if let Some(held) = prisms_hold(reading).filter(|&h| h < FREEFORM_HELD && reading.revolve.is_none() && reading.tubes.is_empty()) {
        let of = if view.selected() { "what is selected" } else { "the scan" };
        Some(format!(
            "the prisms read hold only {:.0}% of {of} ({:.0}% of it is in shapes): it is mostly freeform (a casting's or a moulding's surfaces). Extrude from Scan builds its machined faces only; surface the rest with Fit Patches (`scan.fit_patches` on a region selected), a free form (`scan.free_form`) or Wrap Surface (`scan.wrap_surface`)",
            100.0 * held,
            100.0 * reading.in_shapes
        ))
    } else if view.outcome().in_shapes < 0.5 {
        let of = if view.selected() { "what is selected" } else { "the scan" };
        Some(format!("only {:.0}% of {of} is in shapes: the rest is freeform, for free forms", 100.0 * view.outcome().in_shapes))
    } else {
        None
    };
    reply(ScanReconstructResult {
        body,
        shapes: reading.faces.len(),
        in_shapes: reading.in_shapes,
        prisms,
        turned,
        partly_turned,
        spokes,
        holes,
        repeats,
        built,
        stack,
        proposals,
        fillets: reading.fillets.iter().map(|f| ScanEdgeRound { face: f.face, radius: f.radius, edge: at(f.edge) }).collect(),
        chamfers: reading
            .chamfers
            .iter()
            .map(|c| ScanEdgeChamfer {
                face: c.face,
                distance: c.distance,
                distance2: ((c.distance2 - c.distance).abs() > 1e-9).then_some(c.distance2),
                edge: at(c.edge),
            })
            .collect(),
        shell: reading.shell.as_ref().map(|w| ScanShell { thickness: w.thickness, inner: w.inner.clone(), open: w.open.clone() }),
        prism_repeats: reading.prism_repeats.iter().map(scan_repeat).collect(),
        coil: reading.coil.as_ref().map(shapes::coil_of),
        thread: reading.thread.as_ref().map(shapes::thread_of),
        pipe: reading.pipe.as_ref().map(shapes::pipe_of),
        tubes: reading.tubes.iter().map(shapes::tube_of).collect(),
        loft: reading.loft.as_ref().map(shapes::loft_of),
        note,
        param_warnings: Vec::new(),
    })
}

/// Below this share of the scan held by the prisms read, the part is mostly freeform.
const FREEFORM_HELD: f64 = 0.1;

/// The share of the scan the prisms read hold (their walls and ends), from the shapes' share of
/// it: `None` with no prism.
fn prisms_hold(reading: &reconstruct::Reading) -> Option<f64> {
    if reading.prisms.is_empty() || !(reading.in_shapes > 0.0) {
        return None;
    }
    let held: std::collections::BTreeSet<usize> = reading.prisms.iter().flat_map(|p| p.walls.iter().chain(&p.ends)).copied().collect();
    let area = |k: &usize| reading.faces.get(*k).map_or(0.0, |f| f.area);
    let shapes: f64 = reading.faces.iter().map(|f| f.area).sum();
    let total = shapes / reading.in_shapes;
    (total > 0.0).then(|| held.iter().map(area).sum::<f64>() / total)
}

/// A repeat as the reply lists it.
fn scan_repeat(r: &reconstruct::Repeat) -> ScanRepeat {
    let mut out = ScanRepeat {
        kind: format!("{:?}", r.kind).to_lowercase(),
        members: r.members.clone(),
        places: r.places,
        layout: layout_name(&r.layout).into(),
        step: None,
        angle: None,
        axis: None,
        centre: None,
        across: None,
        columns: None,
        rows: None,
    };
    match r.layout {
        Layout::Linear { step } => out.step = Some(at(step)),
        Layout::Circular { centre, axis, angle } => (out.centre, out.axis, out.angle) = (Some(at(centre)), Some(at(axis)), Some(angle.to_degrees())),
        Layout::Grid { step, across, columns, rows } => {
            (out.step, out.across, out.columns, out.rows) = (Some(at(step)), Some(at(across)), Some(columns), Some(rows))
        }
    }
    out
}

/// What a profile sketch was drawn with.
#[derive(Default)]
struct Drawn {
    lines: usize,
    arcs: usize,
    tangents: usize,
    /// Corners held to their mirror images.
    mirrored: usize,
}

impl Drawn {
    fn add(&mut self, more: &Drawn) {
        self.lines += more.lines;
        self.arcs += more.arcs;
        self.tangents += more.tangents;
        self.mirrored += more.mirrored;
    }
}

/// A piece's direction at its start (`at_end` false) or its end, along the outline.
fn piece_direction(piece: &Piece, from: Vec2, to: Vec2, at_end: bool) -> Option<Vec2> {
    match *piece {
        Piece::Line => (to - from).normalized(),
        Piece::Arc { center, ccw } => {
            let radial = if at_end { to - center } else { from - center };
            let tangent = radial.perp().normalized()?;
            Some(if ccw { tangent } else { -tangent })
        }
    }
}

/// How a profile's line is held, by its face and its two ends: level (`Some(true)`, along the
/// sketch's X), upright (`Some(false)`) or neither.
type Level<'a> = dyn Fn(Option<usize>, Vec2, Vec2) -> Option<bool> + 'a;

/// Outline `outline` drawn into the sketch: its corners shared by the pieces either side, each
/// line a line and each arc an arc, smooth joins held tangent. `level` holds each line level (along
/// the sketch's X) or upright, by its face and its two ends: for a turned profile.
fn draw(sk: &mut Sketch, outline: &Outline, level: &Level<'_>, drawn: &mut Drawn, mirror: Option<f64>) -> Result<()> {
    let n = outline.corners.len();
    if n < 2 {
        return Ok(());
    }
    // An outline that is its own mirror image (within `mirror`) is drawn so: a centre line, and
    // each corner held to its image across it, so one size moves both sides.
    let mirrors = mirror.map(|tolerance| profile::mirrored(outline, tolerance)).unwrap_or_default();
    let mirror_tolerance = mirror.unwrap_or(0.0);
    // Corners that come together are one point, and the piece between them none.
    let mut ids: Vec<usize> = Vec::with_capacity(n);
    for k in 0..n {
        if k > 0 && outline.corners[k].dist(outline.corners[k - 1]) < 1e-9 {
            ids.push(ids[k - 1]);
        } else {
            ids.push(sk.add_point(outline.corners[k], None)?);
        }
    }
    if outline.corners[n - 1].dist(outline.corners[0]) < 1e-9 {
        ids[n - 1] = ids[0];
    }
    let mut curves: Vec<(usize, usize)> = Vec::new();
    for k in 0..n {
        let (a, b) = (ids[k], ids[(k + 1) % n]);
        if a == b {
            continue;
        }
        let (from, to) = (outline.corners[k], outline.corners[(k + 1) % n]);
        let curve = match outline.pieces.get(k).copied().unwrap_or(Piece::Line) {
            Piece::Arc { center, ccw } => {
                // Sketch arcs run counter-clockwise: a clockwise one is the same arc from its end.
                let made = if ccw {
                    sk.add_arc(center, from, to, [None, Some(a), Some(b)], None)
                } else {
                    sk.add_arc(center, to, from, [None, Some(b), Some(a)], None)
                };
                match made {
                    Ok(c) => {
                        drawn.arcs += 1;
                        c
                    }
                    Err(_) => {
                        drawn.lines += 1;
                        sk.add_line_pts(a, b, None)?
                    }
                }
            }
            Piece::Line => {
                drawn.lines += 1;
                let line = sk.add_line_pts(a, b, None)?;
                match level(outline.faces.get(k).copied().flatten(), from, to) {
                    Some(true) => {
                        sk.add_constraint(ConstraintKind::Horizontal { l: line }, None)?;
                        // A line along the turning axis is held on it, level with the sketch's
                        // origin there: held only level, rounding the sizes above it moved it a
                        // hair across, and Revolve refused the profile as crossing its axis.
                        if a != 0 && from.y.abs() < 1e-9 && to.y.abs() < 1e-9 {
                            sk.add_constraint(ConstraintKind::HorizontalPoints { p: 0, q: a }, None)?;
                        }
                    }
                    Some(false) => {
                        sk.add_constraint(ConstraintKind::Vertical { l: line }, None)?;
                    }
                    None => {}
                }
                line
            }
        };
        curves.push((curve, k));
    }
    // Smooth joins where an arc meets anything: held tangent.
    let count = curves.len();
    for i in 0..count {
        let ((here, k), (there, j)) = (curves[i], curves[(i + 1) % count]);
        if count < 2 || here == there {
            continue;
        }
        let pieces = |k: usize| outline.pieces.get(k).copied().unwrap_or(Piece::Line);
        let arcy = matches!(pieces(k), Piece::Arc { .. }) || matches!(pieces(j), Piece::Arc { .. });
        let u = piece_direction(&pieces(k), outline.corners[k], outline.corners[(k + 1) % n], true);
        let v = piece_direction(&pieces(j), outline.corners[j], outline.corners[(j + 1) % n], false);
        if let (true, Some(u), Some(v)) = (arcy, u, v)
            && u.dot(v) > 3f64.to_radians().det_cos()
            && sk.add_constraint(ConstraintKind::Tangent { a: here, b: there }, None).is_ok()
        {
            drawn.tangents += 1;
        }
    }
    if !mirrors.is_empty() {
        let (lo, hi) = outline.corners.iter().fold((outline.corners[0], outline.corners[0]), |(lo, hi), c| {
            (Vec2::new(lo.x.min(c.x), lo.y.min(c.y)), Vec2::new(hi.x.max(c.x), hi.y.max(c.y)))
        });
        for mirror in mirrors {
            let (from, to) = if mirror.across {
                (Vec2::new(mirror.at, lo.y), Vec2::new(mirror.at, hi.y))
            } else {
                (Vec2::new(lo.x, mirror.at), Vec2::new(hi.x, mirror.at))
            };
            // The centre line brings no sizes of its own: its ends go as far as the outline's
            // lowest and highest corners (or leftmost and rightmost), and it lies on the sketch's
            // origin when the outline is centred there; else its place is one size.
            let along = |c: Vec2| if mirror.across { c.y } else { c.x };
            let least = (0..n).min_by(|&i, &j| along(outline.corners[i]).total_cmp(&along(outline.corners[j]))).unwrap_or(0);
            let most = (0..n).max_by(|&i, &j| along(outline.corners[i]).total_cmp(&along(outline.corners[j]))).unwrap_or(0);
            let (a, b) = (sk.add_point(from, None)?, sk.add_point(to, None)?);
            let line = sk.add_line_pts(a, b, None)?;
            if let Some(curve) = sk.curves.get_mut(line) {
                curve.construction = true;
            }
            let level =
                |p: usize, q: usize| if mirror.across { ConstraintKind::HorizontalPoints { p, q } } else { ConstraintKind::VerticalPoints { p, q } };
            let in_line =
                |p: usize, q: usize| if mirror.across { ConstraintKind::VerticalPoints { p, q } } else { ConstraintKind::HorizontalPoints { p, q } };
            sk.add_constraint(if mirror.across { ConstraintKind::Vertical { l: line } } else { ConstraintKind::Horizontal { l: line } }, None)?;
            sk.add_constraint(level(ids[least], a), None)?;
            sk.add_constraint(level(ids[most], b), None)?;
            if mirror.at.abs() <= mirror_tolerance {
                sk.add_constraint(in_line(0, a), None)?;
            }
            for (a, b) in mirror.pairs {
                if ids[a] != ids[b] && sk.add_constraint(ConstraintKind::Symmetric { p: ids[a], q: ids[b], l: line }, None).is_ok() {
                    drawn.mirrored += 1;
                }
            }
        }
    }
    Ok(())
}

/// A draft of `radians` in degrees as designed: within 0.05° of a whole, half or tenth of a degree,
/// that.
fn drafted(radians: f64) -> f64 {
    solidcraft_scan::hole_form::snapped(radians.to_degrees(), 0.05)
}

/// `plane` slid in itself so its origin is where the world's origin falls on it (along its X
/// only when `x_only`: a turned profile's X is its axis), and `outlines` moved with it, so the
/// profile's place is measured from the part's own origin, not from where the scan was read.
fn at_world_origin(plane: &Plane, outlines: &[Outline], x_only: bool) -> (Plane, Vec<Outline>) {
    let d = Vec3::ZERO - plane.origin;
    let by = Vec2::new(d.dot(plane.x), if x_only { 0.0 } else { d.dot(plane.y) });
    let moved = Plane { origin: plane.origin + plane.x * by.x + plane.y * by.y, ..*plane };
    let outlines = outlines
        .iter()
        .map(|o| Outline {
            corners: o.corners.iter().map(|c| *c - by).collect(),
            pieces: o
                .pieces
                .iter()
                .map(|p| match *p {
                    Piece::Arc { center, ccw } => Piece::Arc { center: center - by, ccw },
                    Piece::Line => Piece::Line,
                })
                .collect(),
            faces: o.faces.clone(),
        })
        .collect();
    (moved, outlines)
}

/// A sketch on `plane` named `name`, with `outlines` drawn in, its origin where the world's falls
/// on the plane (`x_only`: along the plane's X only), dimensioned from it, each size within `round`
/// of a round one read as designed; its id.
#[allow(clippy::too_many_arguments)]
fn sketch_outlines(
    s: &mut Session,
    plane: &Plane,
    name: &str,
    outlines: &[Outline],
    level: &Level<'_>,
    drawn: &mut Drawn,
    round: f64,
    x_only: bool,
) -> Result<u64> {
    // A prism's outline that is its own mirror image is first drawn held so (one size for both
    // sides); as before when the sketch does not come out fully held that way. Alike within the
    // scan's tolerance, of which `round` is the share sizes are read as designed within.
    if !x_only {
        let before = s.doc.clone();
        let mut tried = Drawn::default();
        let alike = round / solidcraft_scan::hole_form::SNAP_SHARE;
        match sketch_outlines_as(s, plane, name, outlines, level, &mut tried, round, x_only, Some(alike)) {
            Ok((id, finished)) if tried.mirrored > 0 && finished.dof == Some(0) && finished.warning.is_none() => {
                drawn.add(&tried);
                return Ok(id);
            }
            Ok((id, _)) if tried.mirrored == 0 => {
                drawn.add(&tried);
                return Ok(id);
            }
            _ => {
                s.doc = before;
                s.refresh();
            }
        }
    }
    sketch_outlines_as(s, plane, name, outlines, level, drawn, round, x_only, None).map(|(id, _)| id)
}

/// [`sketch_outlines`], with `mirror` (a tolerance) each outline that is its own mirror image
/// held so; the sketch's id and how it was finished.
#[allow(clippy::too_many_arguments)]
fn sketch_outlines_as(
    s: &mut Session,
    plane: &Plane,
    name: &str,
    outlines: &[Outline],
    level: &Level<'_>,
    drawn: &mut Drawn,
    round: f64,
    x_only: bool,
    mirror: Option<f64>,
) -> Result<(u64, super::section::Finished)> {
    let (plane, outlines) = at_world_origin(plane, outlines, x_only);
    let (plane, outlines) = (&plane, outlines.as_slice());
    let create = json!({"plane": {"origin": at(plane.origin), "x_dir": at(plane.x), "y_dir": at(plane.y)}, "name": name});
    let made = super::new_sketch(s, create)?;
    let id = made.get("sketch").and_then(Value::as_u64).ok_or_else(|| EngineError::Other("the sketch was not made".into()))?;
    if s.model.state().sketch(id).is_none() {
        s.refresh();
    }
    let result = super::super::sketch_store::update(s, id, |_, _, sk| {
        for outline in outlines {
            draw(sk, outline, level, drawn, mirror)?;
        }
        Ok(())
    });
    if let Err(e) = result {
        run(s, "sketch.cancel", json!({}))?;
        return Err(e);
    }
    // Dimensioned from its origin, as a profile drawn by hand is: its sizes are parameters.
    let finished = super::section::finish_dimensioned(s, true, Some(round))?;
    Ok((id, finished))
}

/// The profiles of sketch `id` that are material, when some are not: a profile inside a hole of
/// another is the hole itself (a disc where the part has a bore), one inside a hole of that is an
/// island again (a pin standing in the bore). Extrude takes every profile unless told, which would
/// fill each hole the profile has. `None` when every profile is material or the sketch is not
/// there.
pub(super) fn material_profiles(s: &mut Session, id: u64) -> Option<Vec<usize>> {
    // A sketch just finished has its profiles once the model is brought up to date.
    if s.model.state().sketch(id).is_none_or(|k| k.profiles.is_empty()) {
        s.refresh();
    }
    let state = s.model.state();
    let profiles = &state.sketch(id)?.profiles;
    let key = |curves: &[String]| {
        let mut k: Vec<String> = solidcraft_sketch::distinct_curves(curves);
        k.sort();
        k
    };
    let outers: Vec<Vec<String>> = profiles.iter().map(|p| key(&p.outer_curves)).collect();
    // Each profile's parent: the profile one of whose holes is its outer loop.
    let parent: Vec<Option<usize>> =
        outers.iter().map(|outer| profiles.iter().position(|q| q.hole_curves.iter().any(|h| key(h) == *outer))).collect();
    let depth = |mut k: usize| {
        let mut d = 0usize;
        while let Some(up) = parent.get(k).copied().flatten() {
            d += 1;
            if d > profiles.len() {
                break;
            }
            k = up;
        }
        d
    };
    let material: Vec<usize> = (0..profiles.len()).filter(|&k| depth(k) % 2 == 0).collect();
    (material.len() < profiles.len() && !material.is_empty()).then_some(material)
}

/// How a feature builds into the body Reconstruct builds: with `cut`, cut from `into` (default:
/// that body; a plug reading's pocket); else joining `into` (default: that body, when it is
/// there), else making it new.
fn into_params(s: &Session, scan: &str, p: &Value, cmd: &str) -> Result<(Value, String, &'static str)> {
    let named = str_(p, "into").filter(|b| !b.trim().is_empty()).map(str::to_owned);
    let state = s.model.state();
    if bool_(p, "cut").unwrap_or(false) {
        let target = named.unwrap_or_else(|| built_name(scan));
        let body = state.body(&target).ok_or_else(|| bad(cmd, format!("there is no `{target}` to cut: build the part first")))?;
        if body.body.is_mesh() {
            return Err(bad(cmd, format!("`{target}` is a mesh: cut a solid body")));
        }
        if body.is_surface() {
            return Err(bad(cmd, format!("`{target}` is a surface body: cut a solid body (pass fitted faces in `models` instead)")));
        }
        return Ok((json!({"operation": "cut", "targets": [target]}), target, "cut"));
    }
    match named {
        Some(into) => {
            let body = state.body(&into).ok_or_else(|| bad(cmd, format!("no body `{into}` to join")))?;
            if body.body.is_mesh() {
                return Err(bad(cmd, format!("`{into}` is a mesh: join a solid body")));
            }
            if body.is_surface() {
                return Err(bad(cmd, format!("`{into}` is a surface body: join a solid body (pass fitted faces in `models` instead)")));
            }
            Ok((json!({"operation": "join", "targets": [into]}), into, "join"))
        }
        None => {
            let built = built_name(scan);
            if state.body(&built).is_some() {
                Ok((json!({"operation": "join", "targets": [built]}), built, "join"))
            } else {
                Ok((json!({"operation": "new", "body_name": built}), built, "new"))
            }
        }
    }
}

fn merged(mut a: Value, b: Value) -> Value {
    if let (Some(a), Value::Object(b)) = (a.as_object_mut(), b) {
        a.extend(b);
    }
    a
}

/// A prism's profile (on `plane`, extruded square to it) put exactly onto the body `solid` it
/// joins where it nearly meets it: each corner within `reach` of one of the body's vertices moves
/// onto it, else within `reach` of one of its straight edges, onto that edge's line; an arc moves
/// only whole (both ends by one offset, its centre with them). A `square` prism's walls run square to the plane, so the body is seen along
/// the extrusion (a wall of a prism stacked on it); a drafted one's lean, so only the body's
/// vertices and edges in the plane itself count. Read each on its own from the scan, two
/// prisms' walls nearly in one plane end a few thousandths of a millimetre apart, which the
/// kernel's join can neither merge nor tell apart (it refuses).
fn snap_to_body(s: &Session, solid: &str, plane: &Plane, outlines: &mut [Outline], reach: f64, square: bool) {
    if !(reach.is_finite() && reach > 0.0) {
        return;
    }
    let state = s.model.state();
    let Some(body) = state.body(solid) else { return };
    let Ok(edges) = body.body.edges(reach * 1e-3) else { return };
    let flat = |p: Vec3| Vec2::new((p - plane.origin).dot(plane.x), (p - plane.origin).dot(plane.y));
    let normal = plane.x.cross(plane.y);
    let counts = |p: Vec3| square || (p - plane.origin).dot(normal).abs() <= reach;
    let mut vertices: Vec<Vec2> = Vec::new();
    let mut lines: Vec<(Vec2, Vec2)> = Vec::new();
    for e in &edges {
        let (Some(&a), Some(&b)) = (e.points.first(), e.points.last()) else { continue };
        let (fa, fb) = (flat(a), flat(b));
        vertices.extend([(a, fa), (b, fb)].into_iter().filter(|(p, _)| counts(*p)).map(|(_, f)| f));
        if !(counts(a) && counts(b)) {
            continue;
        }
        // A straight edge, not one running along the extrusion (seen end on, a point).
        let straight = e.points.iter().all(|p| p.dist_to_segment(a, b) <= reach * 1e-3);
        if straight && fa.dist(fb) > reach {
            lines.push((fa, fb));
        }
    }
    for o in outlines.iter_mut() {
        let n = o.corners.len();
        if n < 2 || o.pieces.len() != n {
            continue;
        }
        // Where each corner would go: onto the nearest vertex, else the nearest straight edge.
        let mut moved: Vec<Option<Vec2>> = o
            .corners
            .iter()
            .map(|&c| {
                let vertex = vertices.iter().copied().filter(|v| v.dist(c) <= reach).min_by(|a, b| a.dist(c).total_cmp(&b.dist(c)));
                vertex.or_else(|| {
                    lines
                        .iter()
                        .filter_map(|&(a, b)| {
                            let d = b - a;
                            let t = (c - a).dot(d) / d.dot(d);
                            let q = a + d * t;
                            ((0.0..=1.0).contains(&t) && q.dist(c) <= reach).then_some(q)
                        })
                        .min_by(|a, b| a.dist(c).total_cmp(&b.dist(c)))
                })
            })
            .collect();
        // An arc moves whole or not at all: both its ends by one offset (its centre with them),
        // else neither, so its centre still fits its ends. Settled until no arc is split.
        let offset = |k: usize, moved: &[Option<Vec2>]| moved[k].map(|t| t - o.corners[k]);
        loop {
            let mut changed = false;
            for k in 0..n {
                if !matches!(o.pieces[k], Piece::Arc { .. }) {
                    continue;
                }
                let next = (k + 1) % n;
                let agree = match (offset(k, &moved), offset(next, &moved)) {
                    (Some(a), Some(b)) => a.dist(b) <= reach * 1e-3,
                    (None, None) => true,
                    _ => false,
                };
                if !agree {
                    changed |= moved[k].take().is_some() | moved[next].take().is_some();
                }
            }
            if !changed {
                break;
            }
        }
        let read = (o.corners.clone(), o.pieces.clone());
        for (k, piece) in o.pieces.iter_mut().enumerate().take(n) {
            if let Piece::Arc { center, ccw } = *piece
                && let Some(by) = offset(k, &moved)
            {
                *piece = Piece::Arc { center: center + by, ccw };
            }
        }
        for (k, to) in moved.iter().enumerate() {
            if let Some(to) = to {
                o.corners[k] = *to;
            }
        }
        // Two neighbouring corners put on one point would leave a piece of no length: that outline
        // stays as read.
        if (0..n).any(|k| o.corners[k].dist(o.corners[(k + 1) % n]) <= reach * 1e-3) {
            (o.corners, o.pieces) = read;
        }
    }
}

/// A prism's profile may run past the scan's box by this share of the box's diagonal (a part's
/// draft, a round read sharp) before it is refused as misread.
const PROFILE_PAST_SCAN: f64 = 0.05;

/// The corner of `outlines` (in `plane`) farthest outside the box `(lo, hi)` and how far, when that
/// is more than [`PROFILE_PAST_SCAN`] of the box's diagonal.
fn past_scan(plane: &Plane, outlines: &[profile::Outline], (lo, hi): (Vec3, Vec3)) -> Option<(Vec3, f64)> {
    let grow = PROFILE_PAST_SCAN * (hi - lo).len();
    let off = |v: f64, a: f64, b: f64| (a - v).max(v - b).max(0.0);
    outlines
        .iter()
        .flat_map(|o| o.corners.iter())
        .map(|c| plane.origin + plane.x * c.x + plane.y * c.y)
        .map(|w| (w, off(w.x, lo.x, hi.x).max(off(w.y, lo.y, hi.y)).max(off(w.z, lo.z, hi.z))))
        .filter(|(_, by)| *by > grow)
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// The scan's box, least and most corner.
fn scan_box(scan: &Scan) -> (Vec3, Vec3) {
    let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in scan.positions {
        if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() {
            lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
    }
    (lo, hi)
}

pub(super) fn extrude_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.extrude_it";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let reading = view.reading();
    if reading.prisms.is_empty() {
        return Err(bad(cmd, "Reconstruct reads no prism on the scan: run Find All and see what it found"));
    }
    let index = p.get("prism").and_then(Value::as_u64).map_or(0, |k| k as usize);
    let prism = reading
        .prisms
        .get(index)
        .ok_or_else(|| bad(cmd, format!("there are {} prisms: `prism` is 0 to {}", reading.prisms.len(), reading.prisms.len() - 1)))?;
    let (plane, outlines) = {
        let shown = super::shown_mesh(s, &found.scan).ok_or_else(|| bad(cmd, format!("`{}` is not a scan", found.scan)))?;
        let (positions, triangles) = (shown.positions.as_slice(), shown.triangles.as_slice());
        let scan = view.scan(positions, triangles);
        let (plane, outlines) = profile::prism_profile(&scan, view.outcome(), reading, prism).map_err(|e| bad(cmd, e))?;
        // A profile that runs well past the scan is misread, not a part of it (T-LESS 06: a stray
        // corner 75 mm past the part's end, built and replied `first`): refused with where, before
        // anything is built.
        let past = past_scan(&plane, &outlines, scan_box(&scan));
        if let Some((w, by)) = past {
            return Err(bad(
                cmd,
                format!(
                    "prism {index}'s profile reaches {by:.1} mm past the scan (a corner at [{:.1}, {:.1}, {:.1}]): it was misread; build the others, then this part from a section (scan.section_sketch) and an extrude",
                    w.x, w.y, w.z
                ),
            ));
        }
        (plane, outlines)
    };
    // A drafted shell's outside and its cavity lean by two drafts (Reconstruct read each loop on
    // walls of one): the outline, and every loop leaning with it, is extruded tapered by its own,
    // and each loop that leans by the other is cut through that afterwards, tapered by its own.
    let lean = |o: &Outline| match &prism.other {
        Some((walls, other)) if o.faces.iter().flatten().any(|k| walls.contains(k)) => *other,
        _ => prism.draft,
    };
    let outer = outlines.first().map_or(prism.draft, lean);
    let (mut kept, mut cavities) = (Vec::new(), Vec::new());
    for (k, o) in outlines.into_iter().enumerate() {
        if k == 0 || lean(&o) == outer {
            kept.push(o);
        } else {
            let by = lean(&o);
            cavities.push((o, by));
        }
    }
    let outlines = kept;
    // Sketched at the low end and extruded tapered (by 0 too, an outside square round a drafted
    // cavity): any lean, not only the outside's.
    let tapered = prism.drafted();
    let (operation, solid, how) = into_params(s, &found.scan, p, cmd)?;
    // A prism joined to the body that touches it only along an edge (a cylinder head's boss
    // meeting its flange at a corner) is kept in the one body, not made a body of its own.
    let operation = if how == "join" { merged(operation, json!({"touching": "one_body"})) } else { operation };
    // A prism joined to the body already built meets it where the scan has them meet, exactly:
    // corners within the scan's tolerance of the body's put on it.
    let mut outlines = outlines;
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    if how == "join" {
        snap_to_body(s, &solid, &plane, &mut outlines, measures.form, !tapered);
    }
    let mut drawn = Drawn::default();
    // Sizes within a quarter of the scan's tolerance of a round size are read as designed, as
    // Hole from Scan reads a hole's.
    let round = solidcraft_scan::hole_form::SNAP_SHARE * measures.snap;
    let depth = solidcraft_scan::hole_form::snapped(prism.depth(), round);
    let (draft, name) = (outer, format!("Extrude from Scan {}", index + 1));
    // A pocket cut as the plug read off its open walls (one end with no face: the walls stop short
    // of the body's face they open on, where the body explains the scan) runs on through that
    // face, as far as the body goes there: cut only as far as the walls were read, it left a skin
    // over the pocket.
    let (plane, depth) = match (how == "cut" && prism.open && !tapered).then(|| out_of_body(s, &solid, prism, measures.guard)).flatten() {
        Some((toward, by)) => (Plane { origin: plane.origin + toward * (0.5 * by), ..plane }, depth + by),
        None => (plane, depth),
    };
    // A straight prism that starts a body is edited by its size: its depth is a parameter, `thickness` for a
    // plate (shallower than its outline is wide), `length` otherwise. A joined prism, a drafted one and a
    // part the scan has no outline for keep a plain number.
    let distance = (!tapered && how == "new")
        .then(|| {
            // The outline's extent, an arc counted as the whole circle it is part of (a round plate has one corner).
            let mut points: Vec<Vec2> = Vec::new();
            for o in &outlines {
                for (corner, piece) in o.corners.iter().zip(&o.pieces) {
                    points.push(*corner);
                    if let Piece::Arc { center, .. } = piece {
                        let d = *corner - *center;
                        let r = d.x.det_hypot(d.y);
                        points.extend([Vec2::new(center.x - r, center.y - r), Vec2::new(center.x + r, center.y + r)]);
                    }
                }
            }
            let width = |axis: fn(&Vec2) -> f64| {
                let (lo, hi) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(axis(c)), hi.max(axis(c))));
                hi - lo
            };
            let least = width(|c| c.x).min(width(|c| c.y));
            let base = if least.is_finite() && depth <= least { "thickness" } else { "length" };
            user_parameter(s, base, depth)
        })
        .flatten()
        .map_or_else(|| json!(depth), |name| json!(name));
    // A join is measured: one that adds no more than a skin the scan's tolerance thick over its
    // outline, a prism the body already holds, is taken back (its walls a hair off the body's
    // would leave slivers whose stray faces a later cut trips on).
    let held = |s: &Session| s.model.state().body(&solid).and_then(|b| solidcraft_kernel::measure(&b.body).ok()).map(|m| m.volume);
    let (before_join, volume_before) = (s.doc.clone(), if how == "join" { held(s) } else { None });
    let skin = outlines.first().map_or(0.0, |o| profile::area(&o.corners).abs()) * measures.guard;
    // The outlines sketched and extruded.
    let build = |s: &mut Session, outlines: &[Outline], drawn: &mut Drawn| -> Result<(u64, Value)> {
        let sketch = sketch_outlines(s, &plane, &format!("Prism Profile {}", index + 1), outlines, &|_, _, _| None, drawn, round, false)?;
        let mut extrude = if !tapered {
            json!({"sketch": sketch, "distance": distance, "direction": "symmetric", "name": name})
        } else {
            // Sketched at the low end, the walls leaning in (a positive draft) as it goes up.
            json!({"sketch": sketch, "distance": depth, "direction": "positive", "taper": format!("{} deg", -drafted(draft)),
                "corner": "preserve_curvature", "name": name})
        };
        if let Some(material) = material_profiles(s, sketch) {
            extrude["profiles"] = json!(material);
        }
        let feature = run(s, "solid.extrude", merged(extrude, operation.clone()))?;
        Ok((sketch, feature))
    };
    // A prism whose outline repeats round its middle (a gear, a knob, a spline) is its tip circle
    // extruded, the gap between two teeth cut through it and the cut patterned round, so that the
    // count is a number in the design; as its whole outline when the kernel refuses any of that.
    let repeat = (!tapered && how == "new" && bool_(p, "pattern").unwrap_or(true))
        .then(|| outlines.first().and_then(|o| profile::repeated(o, measures.form, |r| solidcraft_scan::hole_form::snapped(r, round))))
        .flatten();
    let mut count = None;
    let patterned = match repeat {
        Some(repeat) => {
            let before = s.doc.clone();
            let mut tried = Drawn::default();
            let made = (|| -> Result<(u64, Value)> {
                let disc = Outline {
                    corners: vec![repeat.centre + Vec2::X * repeat.tip, repeat.centre - Vec2::X * repeat.tip],
                    pieces: vec![profile::Piece::Arc { center: repeat.centre, ccw: true }; 2],
                    faces: vec![None; 2],
                };
                let whole: Vec<Outline> = std::iter::once(disc).chain(outlines.iter().skip(1).cloned()).collect();
                let made = build(s, &whole, &mut tried)?;
                let gap = sketch_outlines(
                    s,
                    &plane,
                    &format!("Prism Profile {} Gap", index + 1),
                    std::slice::from_ref(&repeat.gap),
                    &|_, _, _| None,
                    &mut tried,
                    round,
                    false,
                )?;
                let through = depth + 8.0 * measures.guard;
                let cut = run(
                    s,
                    "solid.extrude",
                    json!({"sketch": gap, "distance": format!("{through} mm"), "direction": "symmetric", "operation": "cut", "targets": [solid], "name": format!("{name} Gap")}),
                )?;
                let cut =
                    cut.get("name").and_then(Value::as_str).map(str::to_owned).ok_or_else(|| EngineError::Other("the gap was not cut".into()))?;
                let middle = plane.origin + plane.x * repeat.centre.x + plane.y * repeat.centre.y;
                run(
                    s,
                    "solid.pattern.circular",
                    json!({"features": [cut], "axis": {"origin": at(middle), "dir": at(prism.direction)}, "count": repeat.order, "name": format!("{name} Pattern")}),
                )?;
                Ok(made)
            })();
            match made {
                Ok(made) => {
                    drawn = tried;
                    count = Some(repeat.order);
                    Some(made)
                }
                Err(_) => {
                    s.doc = before;
                    s.refresh();
                    None
                }
            }
        }
        None => None,
    };
    // A drafted prism's rounds that the scan shows as cylinders (one radius all the way up: the
    // part was drafted, then filleted) are not sketched: tapered with the walls each would narrow
    // to a cone as it rises. The corners are extruded sharp and rounded by a Fillet of that
    // radius. A round the scan shows as a cone keeps its taper; so do all of them when the kernel
    // refuses the fillets.
    let sharp = (draft != 0.0)
        .then(|| {
            profile::sharpened(&outlines, |face| match reading.faces.get(face).map(|f| &f.shape) {
                Some(Shape::Cylinder { radius, .. }) => Some(*radius),
                _ => None,
            })
        })
        .filter(|(_, corners)| !corners.is_empty());
    let sharply = match sharp {
        Some((sharpened, corners)) => {
            let before = s.doc.clone();
            let mut tried = Drawn::default();
            let made = build(s, &sharpened, &mut tried).and_then(|made| {
                round_corners(s, &solid, &plane, &corners, draft, depth, round, &format!("{name} Rounds"))?;
                Ok(made)
            });
            match made {
                Ok(made) => {
                    drawn = tried;
                    Some(made)
                }
                Err(_) => {
                    s.doc = before;
                    s.refresh();
                    None
                }
            }
        }
        None => None,
    };
    let plain = patterned.is_none() && sharply.is_none() && !tapered;
    let (sketch, feature) = match patterned.or(sharply) {
        Some(made) => made,
        None => build(s, &outlines, &mut drawn)?,
    };
    // Each cavity leaning by its own draft, cut from the same low end as deep, its walls leaning
    // as the scan's: a hole's outline grows as the material round it narrows (a positive draft).
    for (k, (cavity, by)) in cavities.iter().enumerate() {
        let cut = sketch_outlines(
            s,
            &plane,
            &format!("Prism Profile {} Cavity {}", index + 1, k + 1),
            std::slice::from_ref(cavity),
            &|_, _, _| None,
            &mut drawn,
            round,
            false,
        )?;
        run(
            s,
            "solid.extrude",
            json!({"sketch": cut, "distance": depth, "direction": "positive", "taper": format!("{} deg", drafted(*by)),
                "corner": "preserve_curvature", "operation": "cut", "targets": [solid], "name": format!("{name} Cavity {}", k + 1)}),
        )?;
    }
    // Standing where its thickness parameters say, not at a world number: see `anchor`.
    if plain {
        anchor::anchor_prism(s, sketch, &solid, depth, measures.guard);
    }
    // A prism whose profile is in pieces (a cylinder head's gasket flange in two lobes) is
    // extruded into a body for each, and a prism joined to a body it does not touch (a boss the
    // scan shows apart from the flange, the casting between them freeform) into a body of its
    // own: each is joined into the one the steps after it build on (a join keeps pieces that
    // touch nothing in one body), so they are measured against the scan together, not left as
    // bodies of their own.
    if let Some(made) = feature.get("created_bodies").and_then(Value::as_array) {
        let others: Vec<String> = made.iter().filter_map(Value::as_str).filter(|b| *b != solid).map(str::to_owned).collect();
        if !others.is_empty() && s.model.state().body(&solid).is_some() {
            run(s, "solid.combine", json!({"operation": "join", "target": solid, "tools": others, "name": format!("{name} Pieces")}))?;
        }
    }
    if let (Some(before), Some(after)) = (volume_before, held(s))
        && after - before <= skin
    {
        s.doc = before_join;
        s.refresh();
        return reply(ScanBuildResult {
            body: found.scan.clone(),
            sketch: None,
            feature: Value::Null,
            solid,
            operation: how.into(),
            lines: 0,
            arcs: 0,
            tangents: 0,
            depth: Some(depth),
            count: None,
            openings: None,
            skin: None,
            allowance: None,
            changed: Some(false),
            note: Some(format!(
                "the body already holds prism {index}: joined, it added {:.3} mm³, no more than a skin the scan's tolerance thick over its outline, so nothing was built",
                (after - before).max(0.0)
            )),
            fit: None,
            wheel: None,
            fallbacks: Vec::new(),
            param_warnings: Vec::new(),
        });
    }
    // Pieces joined that touch nothing (kept in one body on purpose, so they are measured
    // together) are said: what holds them was not read, and a user or an agent should know the
    // body is not one solid yet (T-LESS 06's studs, standing on inner walls no prism holds).
    let pieces = s.model.state().body(&solid).and_then(|b| b.body.lumps().ok()).map_or(1, |l| l.len());
    let note = (pieces > 1).then(|| {
        format!(
            "`{solid}` is now {pieces} separate pieces: a prism here touches nothing built yet (what joins it to the rest was not read off the scan). Build what joins them (a section or a fit there), or undo this step"
        )
    });
    reply(ScanBuildResult {
        body: found.scan.clone(),
        sketch: Some(sketch),
        feature,
        solid,
        operation: how.into(),
        lines: drawn.lines,
        arcs: drawn.arcs,
        tangents: drawn.tangents,
        depth: Some(depth),
        count,
        openings: None,
        skin: None,
        allowance: None,
        changed: None,
        note,
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}

/// Nest (`scan.nest`): see [`ScanNestParams`].
pub(super) fn nest(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.nest";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let reading = view.reading();
    let turned = match p.get("turned").filter(|v| !v.is_null()) {
        None => reading.prisms.is_empty() && reading.revolve.is_some() && reading.turned_unread.is_none(),
        Some(v) => v.as_bool().ok_or_else(|| bad(cmd, "`turned` is true or false"))?,
    };
    if turned {
        return nest_turned(s, p, &view);
    }
    if reading.prisms.is_empty() {
        return Err(bad(
            cmd,
            "Reconstruct reads no prism on the scan, and a nest is cut from a prism's outline (or, `turned`, a turned part's profile): for another shape, section it (scan.section_sketch), offset the sketch and cut that from a block",
        ));
    }
    let index = p.get("prism").and_then(Value::as_u64).map_or(0, |k| k as usize);
    let prism = reading
        .prisms
        .get(index)
        .ok_or_else(|| bad(cmd, format!("there are {} prisms: `prism` is 0 to {}", reading.prisms.len(), reading.prisms.len() - 1)))?;
    if prism.drafted() {
        return Err(bad(
            cmd,
            format!(
                "prism {index} has drafted walls ({:.1} deg), and a nest's pocket is cut square: extrude its sketch tapered by hand",
                drafted(prism.most_lean())
            ),
        ));
    }
    let (clearance, margin, deep) = nest_sizes(p, cmd)?;
    let (plane, outlines) = {
        let shown = super::shown_mesh(s, &found.scan).ok_or_else(|| bad(cmd, format!("`{}` is not a scan", found.scan)))?;
        let (positions, triangles) = (shown.positions.as_slice(), shown.triangles.as_slice());
        profile::prism_profile(&view.scan(positions, triangles), view.outcome(), reading, prism).map_err(|e| bad(cmd, e))?
    };
    // The pocket's outline is offset in its sketch, and an offset cannot be made once a piece of
    // it has closed to nothing: the pieces that would by twice the clearance asked (short pieces at
    // tight inside corners) are left out, their neighbours run on to meet, so the pocket follows
    // the clearance up to twice what it is built with.
    let asked = s.doc.eval(&clearance, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("clearance: {e}")))?;
    if !(asked > 0.0) {
        return Err(bad(cmd, "`clearance` is a length above 0, in mm or as an expression"));
    }
    // The scan does not lie on the prism everywhere: where it stands proud of the outline (a flank
    // the fitted curve cuts inside of, a corner cut square just above) or of the end it sits on,
    // the pocket would be that much tighter than the clearance, so the offset and the depth are
    // the clearance and that allowance, measured here unless it is given. A larger offset closes more pieces, which may leave the scan prouder:
    // settled in a few turns.
    let given = match p.get("allowance").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(
            v.as_f64().filter(|a| a.is_finite() && *a >= 0.0 && *a <= 1.0e4).ok_or_else(|| bad(cmd, "`allowance` is a number of mm, 0 or more"))?,
        ),
    };
    let base = outlines.first().ok_or_else(|| bad(cmd, "the prism has no outline"))?;
    let half = 0.5 * prism.depth();
    // The part sits on the prism's low end: below the plane's origin (halfway along) when the
    // plane faces the way the prism runs.
    let seat = if plane.normal().dot(prism.direction) > 0.0 { (-half, 1.0) } else { (half, -1.0) };
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    let reach = (NEST_ASTRAY * reading.size).max(4.0 * measures.guard);
    let mut allowance = given.unwrap_or(0.0);
    let mut outline = profile::roomy(base, 2.0 * asked + allowance);
    if given.is_none() {
        let shown = super::shown_mesh(s, &found.scan).ok_or_else(|| bad(cmd, format!("`{}` is not a scan", found.scan)))?;
        let scan = view.scan(shown.positions.as_slice(), shown.triangles.as_slice());
        for _ in 0..4 {
            // Up to the next thousandth of a millimetre: the number is in the design's expressions.
            let proud = (profile::proud(&scan, &plane, &outline, -half, half, Some(seat), reach) * 1000.0).ceil() / 1000.0;
            if proud <= allowance {
                break;
            }
            allowance = proud;
            outline = profile::roomy(base, 2.0 * asked + allowance);
        }
    }
    let outline = &outline;
    let offset = if allowance > 0.0 { format!("({clearance}) + {allowance} mm") } else { format!("({clearance})") };
    let round = solidcraft_scan::hole_form::SNAP_SHARE * measures.snap;
    let depth = solidcraft_scan::hole_form::snapped(prism.depth(), round);
    let held = deep * depth;
    // Both sketches on the plane of the block's top: the profile's own plane (halfway along the
    // prism) slid along the prism to where the pocket opens. The pocket goes down from there
    // toward the prism's low end, and the clearance further.
    let normal = plane.x.cross(plane.y).normalized().ok_or_else(|| EngineError::Other("the profile's plane has no normal".into()))?;
    let top = Plane { origin: plane.origin + prism.direction * ((deep - 0.5) * depth), ..plane };
    let down = if normal.dot(prism.direction) > 0.0 { "negative" } else { "positive" };
    let ring = profile::ring(outline);
    let (lo, hi) =
        ring.iter().fold((ring[0], ring[0]), |(lo, hi), q| (Vec2::new(lo.x.min(q.x), lo.y.min(q.y)), Vec2::new(hi.x.max(q.x), hi.y.max(q.y))));
    let solid = format!("{} Nest", found.scan);
    if s.model.state().body(&solid).is_some() {
        return Err(bad(cmd, format!("`{solid}` is in the design already: change its clearance, or remove it first")));
    }
    let mut drawn = Drawn::default();
    // The block.
    let wall = Vec2::new(margin, margin);
    let (a, b) = (lo - wall, hi + wall);
    let block = Outline { corners: vec![a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)], pieces: vec![Piece::Line; 4], faces: vec![None; 4] };
    let (block_sketch, _) = sketch_outlines_as(s, &top, "Nest Block", &[block], &|_, _, _| None, &mut Drawn::default(), round, false, None)?;
    run(
        s,
        "solid.extrude",
        json!({"sketch": block_sketch, "distance": format!("{} mm", held + margin), "direction": down, "operation": "new", "body_name": solid, "name": "Nest Block"}),
    )?;
    // The pocket: the outline, and round it its offset by the clearance, kept as an offset.
    let (sketch, _) = sketch_outlines_as(s, &top, "Nest Pocket", std::slice::from_ref(outline), &|_, _, _| None, &mut drawn, round, false, None)?;
    let first = super::super::sketch_store::read(&s.doc, sketch)?
        .curves
        .iter()
        .find(|c| !c.construction)
        .map(|c| c.id.clone())
        .ok_or_else(|| EngineError::Other("the pocket's outline was not drawn".into()))?;
    // A point well outside the outline, in the sketch (which is measured from the world's origin).
    let outside = {
        let moved = at_world_origin(&top, std::slice::from_ref(outline), false).1;
        let far = moved[0].corners.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, c| Vec2::new(m.x.max(c.x), m.y.max(c.y)));
        far + (hi - lo) + Vec2::new(10.0 * margin, 10.0 * margin)
    };
    run(s, "sketch.edit", json!({"sketch": sketch}))?;
    if let Err(e) = run(s, "sketch.offset", json!({"curves": [first], "distance": offset, "side": [outside.x, outside.y], "chain": true})) {
        run(s, "sketch.cancel", json!({}))?;
        return Err(e);
    }
    run(s, "sketch.finish", json!({}))?;
    let feature = run(
        s,
        "solid.extrude",
        json!({"sketch": sketch, "distance": format!("{held} mm + {offset}"), "direction": down, "operation": "cut", "targets": [solid], "name": "Nest Pocket"}),
    )?;
    reply(ScanBuildResult {
        body: found.scan.clone(),
        sketch: Some(sketch),
        feature,
        solid,
        operation: "new".into(),
        lines: drawn.lines,
        arcs: drawn.arcs,
        tangents: drawn.tangents,
        depth: Some(held),
        count: None,
        openings: None,
        skin: None,
        allowance: Some(allowance),
        changed: None,
        note: None,
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}

/// Nest's clearance (an expression), margin and depth share, as given or by default.
fn nest_sizes(p: &Value, cmd: &str) -> Result<(String, f64, f64)> {
    let clearance = match p.get("clearance").filter(|v| !v.is_null()) {
        None => "0.3 mm".to_owned(),
        Some(Value::String(text)) if !text.trim().is_empty() => text.trim().to_owned(),
        Some(v) => match v.as_f64().filter(|c| c.is_finite() && *c > 0.0) {
            Some(c) => format!("{c} mm"),
            None => return Err(bad(cmd, "`clearance` is a length above 0, in mm or as an expression")),
        },
    };
    let number = |key: &str, default: f64, most: f64| match p.get(key).filter(|v| !v.is_null()) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && *x > 0.0 && *x <= most)
            .ok_or_else(|| bad(cmd, format!("`{key}` is a number above 0, at most {most}"))),
    };
    Ok((clearance, number("margin", 10.0, 1.0e4)?, number("deep", 0.5, 1.0)?))
}

/// Nest for a turned part: it lies on its side in a cradle. Its profile is revolved into a body
/// of its own (`<scan> Nest Part`), every face of that offset outward by the clearance (so the
/// pocket follows it), and the body cut from a block drawn round the axis, its top where the
/// pocket holds `deep` of the part's diameter, `margin` of block round and under it.
fn nest_turned(s: &mut Session, p: &Value, view: &View) -> Result<Value> {
    let cmd = "scan.nest";
    let found = &view.found;
    let reading = view.reading();
    if reading.revolve.is_none() {
        return Err(bad(cmd, "Reconstruct reads no turned part on the scan, and `turned` nests one"));
    }
    let (clearance, margin, deep) = nest_sizes(p, cmd)?;
    let asked = s.doc.eval(&clearance, solidcraft_doc::expr::Kind::Length).map_err(|e| bad(cmd, format!("clearance: {e}")))?;
    if !(asked > 0.0) {
        return Err(bad(cmd, "`clearance` is a length above 0, in mm or as an expression"));
    }
    let (plane, outline, held) = {
        let shown = super::shown_mesh(s, &found.scan).ok_or_else(|| bad(cmd, format!("`{}` is not a scan", found.scan)))?;
        let scan = view.scan(shown.positions.as_slice(), shown.triangles.as_slice());
        profile::turned_profile(&scan, view.outcome(), reading).map_err(|e| bad(cmd, e))?
    };
    let solid = format!("{} Nest", found.scan);
    let part = format!("{} Nest Part", found.scan);
    for name in [&solid, &part] {
        if s.model.state().body(name).is_some() {
            return Err(bad(cmd, format!("`{name}` is in the design already: change its clearance, or remove it first")));
        }
    }
    // The part's reach along the axis and out from it, in the profile's plane (X along the axis).
    let ring = profile::ring(&outline);
    let (lo, hi, radius) =
        ring.iter().fold((f64::INFINITY, f64::NEG_INFINITY, 0.0_f64), |(lo, hi, r), q| (lo.min(q.x), hi.max(q.x), r.max(q.y.abs())));
    if !(hi > lo && radius > 0.0) {
        return Err(bad(cmd, "the turned profile has no length or no radius"));
    }
    let level = turned_level(&held);
    let mut drawn = Drawn::default();
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    let round = solidcraft_scan::hole_form::SNAP_SHARE * measures.snap;
    let sketch = sketch_outlines(s, &plane, "Nest Part Profile", std::slice::from_ref(&outline), &level, &mut drawn, round, true)?;
    run(s, "solid.revolve", json!({"sketch": sketch, "axis": "x", "operation": "new", "body_name": part, "name": "Nest Part"}))?;
    let faces: Vec<Value> = run(s, "model.faces", json!({"body": part}))?
        .get("faces")
        .and_then(Value::as_array)
        .map(|f| f.iter().filter_map(|face| face.get("name").cloned()).filter(|n| !n.is_null()).collect())
        .unwrap_or_default();
    if faces.is_empty() {
        return Err(EngineError::Other("the turned part's faces have no names to offset".into()));
    }
    run(s, "solid.offset_face", json!({"faces": faces, "distance": format!("({clearance})"), "body": part, "name": "Nest Clearance"}))?;
    // The block: square to the way down (the world's -Z, or across the profile when the axis is
    // upright), its top where the pocket holds `deep` of the diameter.
    let axis = plane.x;
    let down = (-Vec3::Z - axis * (-Vec3::Z).dot(axis)).normalized().unwrap_or(-plane.y);
    let up = -down;
    let across = up.cross(axis).normalized().ok_or_else(|| EngineError::Other("the axis has no way across".into()))?;
    let top = Plane { origin: plane.origin + up * ((2.0 * deep - 1.0) * radius), x: axis, y: across };
    let room = margin + asked;
    let (a, b) = (Vec2::new(lo - room, -(radius + room)), Vec2::new(hi + room, radius + room));
    let block = Outline { corners: vec![a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)], pieces: vec![Piece::Line; 4], faces: vec![None; 4] };
    let (block_sketch, _) = sketch_outlines_as(s, &top, "Nest Block", &[block], &|_, _, _| None, &mut Drawn::default(), round, false, None)?;
    let normal = axis.cross(across);
    let way = if normal.dot(up) > 0.0 { "negative" } else { "positive" };
    let depth = 2.0 * deep * radius;
    run(
        s,
        "solid.extrude",
        json!({"sketch": block_sketch, "distance": format!("{} mm + ({clearance})", depth + margin), "direction": way, "operation": "new", "body_name": solid, "name": "Nest Block"}),
    )?;
    let feature = run(s, "solid.combine", json!({"target": solid, "tools": [part], "operation": "cut", "name": "Nest Pocket"}))?;
    reply(ScanBuildResult {
        body: found.scan.clone(),
        sketch: Some(sketch),
        feature,
        solid,
        operation: "new".into(),
        lines: drawn.lines,
        arcs: drawn.arcs,
        tangents: drawn.tangents,
        depth: Some(depth),
        count: None,
        openings: None,
        skin: None,
        allowance: Some(0.0),
        changed: None,
        note: None,
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}

/// How a turned profile's pieces are held, by the faces they are on (`held`): a cylinder's piece
/// level along the axis, an end's upright, the axis's own along it; a piece with no face off the
/// axis bridges a gap the scan's faces leave, and is held neither way.
fn turned_level(held: &std::collections::BTreeMap<usize, Turned>) -> impl Fn(Option<usize>, Vec2, Vec2) -> Option<bool> + '_ {
    move |face: Option<usize>, from: Vec2, to: Vec2| match face.and_then(|k| held.get(&k)) {
        None if face.is_none() => (from.y.abs() < 1e-9 && to.y.abs() < 1e-9).then_some(true),
        None => Some(true),
        Some(Turned::Cylinder { .. }) => Some(true),
        Some(Turned::Plane { .. }) => Some(false),
        Some(_) => None,
    }
}

/// The sharp `corners` of a drafted prism just extruded (`depth` up from `plane`, its walls
/// leaning in by `draft` radians) rounded on `solid`: one Fillet for each radius, read as designed
/// within `round`, each corner's edge found halfway up, where the lean has moved it in.
fn round_corners(
    s: &mut Session,
    solid: &str,
    plane: &Plane,
    corners: &[profile::SharpCorner],
    draft: f64,
    depth: f64,
    round: f64,
    name: &str,
) -> Result<()> {
    let up = plane.x.cross(plane.y).normalized().ok_or_else(|| EngineError::Other("the profile's plane has no normal".into()))?;
    // Rounds whose radii the scan reads within a little of each other are one radius, as the
    // rounds a profile holds are (`profile::SAME_ROUND`): their mean, read as designed.
    let mut sorted: Vec<&profile::SharpCorner> = corners.iter().collect();
    sorted.sort_by(|a, b| a.radius.total_cmp(&b.radius));
    let mut groups: Vec<Vec<&profile::SharpCorner>> = Vec::new();
    for corner in sorted {
        match groups.last_mut() {
            Some(group) if corner.radius <= group[0].radius * (1.0 + profile::SAME_ROUND) => group.push(corner),
            _ => groups.push(vec![corner]),
        }
    }
    let several = groups.len() > 1;
    for (n, group) in groups.into_iter().enumerate() {
        let mean = group.iter().map(|c| c.radius).sum::<f64>() / group.len() as f64;
        let radius = solidcraft_scan::hole_form::snapped(mean, round);
        let edges: Vec<[f64; 3]> = group
            .iter()
            .map(|corner| {
                let halfway = corner.moved(0.5 * depth * draft.det_tan());
                at(plane.origin + plane.x * halfway.x + plane.y * halfway.y + up * (0.5 * depth))
            })
            .collect();
        let name = if several { format!("{name} {}", n + 1) } else { name.to_owned() };
        run(s, "solid.fillet", json!({"edges": edges, "radius": format!("{radius} mm"), "body": solid, "tangent_chain": false, "name": name}))?;
    }
    Ok(())
}

pub(super) fn revolve_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.revolve_it";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let spokes = view.reading().spokes.as_ref().map(|sp| sp.count);
    let axis = view.reading().revolve.as_ref().map(|r| r.axis);
    let (profile, opening) = {
        let shown = super::shown_mesh(s, &found.scan).ok_or_else(|| bad(cmd, format!("`{}` is not a scan", found.scan)))?;
        let (positions, triangles) = (shown.positions.as_slice(), shown.triangles.as_slice());
        let scan = view.scan(positions, triangles);
        let profile = profile::turned_profile_open(&scan, view.outcome(), view.reading());
        // A wheel: one opening between its spokes, read off the scan seen along the axis.
        let opening = match (spokes, &axis) {
            (Some(count), Some(axis)) => Some(solidcraft_scan::wheel::opening(&scan, axis, count).ok_or(count)),
            _ => None,
        };
        // The window's wall through the web, for a cut that follows it.
        let wall = match (&opening, &axis) {
            (Some(Ok(opening)), Some(axis)) => solidcraft_scan::wheel::window_wall(&scan, axis, opening),
            _ => None,
        };
        (profile, opening.map(|o| o.map(|opening| Window { opening, wall })))
    };
    let wall = match p.get("wall").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(v.as_f64().filter(|w| w.is_finite() && *w > 0.0).ok_or_else(|| bad(cmd, "`wall` is a thickness in mm, above 0"))?),
    };
    let (operation, solid, how) = into_params(s, &found.scan, p, cmd)?;
    let form = spokes_form(s, &found.scan, p, cmd)?;
    // A wheel whose spokes were only seen as the windows between them: Find All read no face on
    // its spokes, nor on the hub they run to, so the faces' profile is the barrel alone (a car
    // rim, 2026-12-01: 35 % of the scan within 0.2 mm). Its profile is the scan's own section
    // through a spoke, the windows cut from what that turns into. The faces' profile when no
    // spoke's section closes or turns.
    let seen: Vec<f64> = view.reading().spokes.as_ref().filter(|sp| sp.faces.is_empty()).map(|sp| sp.angles.clone()).unwrap_or_default();
    let mut sectioned = None;
    // The design before the wheel was built, and where the planes between the spokes are (radians
    // round the axis; degrees as Section to Sketch turns its plane): what lofted spokes start from.
    let mut lofting: Option<(_, Vec<f64>, Vec<f64>)> = None;
    // Each spoke's section tried, and why it was refused: a wheel built from its faces alone
    // says so, with the first refusal (the errors were dropped, and the barrel built with no word:
    // scan audit of 2026-12-02).
    let mut tried: Vec<ScanWheelSpoke> = Vec::new();
    if let Some(axis) = axis.as_ref().filter(|_| wall.is_none()) {
        let before = s.keep_design();
        // Every spoke's section is turned and measured against the scan, and the one the scan
        // lies closest to is kept: the first to close was taken, whatever it held (a cast rim's
        // spokes differ by a casting mark, a valve hole, a patch the scanner missed: 64.6 to
        // 66.1 % of the scan within 0.2 mm by the spoke, 2026-12-01). The first of equals.
        let (mut best, mut best_score) = (None, f64::NEG_INFINITY);
        let mut not_spliced: Option<String> = None;
        // Where the planes through the axis pass between the spokes: the middle of each window
        // and a few degrees either side, for the barrel's own section.
        let between_round: Vec<f64> =
            profile::between_spokes(&seen).iter().flat_map(|&window| BETWEEN_SPOKES.iter().map(move |off| window + off.to_radians())).collect();
        let between: Vec<f64> = between_round.iter().map(|&angle| solidcraft_scan::wheel::spoke_turn(axis, angle)).collect();
        lofting = Some((before.clone(), between_round, between.clone()));
        for &angle in &seen {
            // The spoke's angle as Section to Sketch takes it with this axis (`angle`), so the
            // section can be made again by hand.
            let turn = solidcraft_scan::wheel::spoke_turn(axis, angle);
            // Spliced first; the spoke's own section whole where the splice is refused.
            let spliced = section_revolved(s, &found.scan, axis, angle, &between, &operation);
            let tried_one = match spliced {
                Ok(made) => Ok((made, true)),
                Err(e) => {
                    not_spliced.get_or_insert_with(|| e.to_string());
                    s.put_back_design(&before);
                    section_revolved(s, &found.scan, axis, angle, &[], &operation).map(|made| (made, false))
                }
            };
            match tried_one {
                Ok((made, spliced)) => {
                    let within = super::step_fit::sample(s, &found.scan, &solid).map(|fit| fit.within);
                    tried.push(ScanWheelSpoke { angle: turn, refused: None, within });
                    let score = within.unwrap_or(0.0);
                    if score > best_score {
                        (best, best_score) = (Some((s.keep_design(), made, turn, spliced, angle)), score);
                    }
                }
                Err(e) => tried.push(ScanWheelSpoke { angle: turn, refused: Some(e.to_string()), within: None }),
            }
            s.put_back_design(&before);
        }
        if let Some((doc, made, turn, spliced, round)) = best {
            s.put_back_design(&doc);
            sectioned = Some((made, turn, spliced.then_some(String::new()).ok_or(not_spliced.unwrap_or_default()), round));
        }
    }
    if let Some(((mut sketch, mut feature, mut drawn), angle, spliced, round)) = sectioned {
        // How far from the axis the windows begin and end: where a lofted spoke leaves the hub
        // and meets the barrel.
        let reach = opening
            .as_ref()
            .and_then(|o| o.as_ref().ok())
            .map(|window| window.opening.outline.iter().fold((f64::INFINITY, 0.0_f64), |(near, far), p| (near.min(p.len()), far.max(p.len()))));
        let window: Option<Window> = opening.as_ref().and_then(|o| o.as_ref().ok()).cloned();
        let cut = openings_judged(s, &found.scan, opening, axis, spokes, &solid);
        let (mut count, mut openings) = (cut.count, cut.said.clone());
        let mut fallbacks = cut.fallbacks();
        let mut built = cut.wheel(if spliced.is_ok() { "spliced" } else { "section" }, Some(angle), tried);
        // The spokes lofted along their run, the hub and the barrel turned apart: kept where the
        // scan lies closer to that body than to the turned web with its windows.
        let mut lofted_said = String::new();
        // Not where the turned web already holds the scan (a wheel whose spokes are a plain web
        // with windows: 97.9 % within tolerance turned): there is nothing for a loft to gain, and
        // a refused loft would be said as a fallback from a body that needs none.
        let within_turned =
            if form != SpokesForm::Turned && spliced.is_ok() { super::step_fit::sample(s, &found.scan, &solid).map(|fit| fit.within) } else { None };
        let web_holds = within_turned.is_some_and(|within| within >= TURNED_WEB_HOLDS);
        if let (true, true, Some((start, between_round, between)), Some((near, far)), Some(axis)) =
            (form != SpokesForm::Turned && !web_holds, spliced.is_ok(), lofting, reach, axis.as_ref())
        {
            let turned = s.keep_design();
            s.put_back_design(&start);
            let wheel = WheelRead { axis, round, seen: &seen, between_round: &between_round, between: &between, near, far, window: window.as_ref() };
            // The spokes with their roots flared into the barrel's flange, and carried straight
            // into its wall as before: each built and measured, the one the scan lies closer to
            // kept (the flare's sections may be more than a loft takes).
            let flared = lofted_spokes(s, &found.scan, &solid, &operation, &wheel, form, true);
            let within_flared = flared.as_ref().ok().and_then(|_| super::step_fit::sample(s, &found.scan, &solid)).map(|fit| fit.within);
            let flare_refused = flared.as_ref().err().map(ToString::to_string);
            let flared_doc = s.keep_design();
            s.put_back_design(&start);
            let plain = lofted_spokes(s, &found.scan, &solid, &operation, &wheel, form, false);
            let within_plain = plain.as_ref().ok().and_then(|_| super::step_fit::sample(s, &found.scan, &solid)).map(|fit| fit.within);
            let flare_kept =
                matches!((within_flared, within_plain), (Some(f), Some(p)) if f > p) || (within_flared.is_some() && within_plain.is_none());
            let (made, within_lofted) = if flare_kept {
                s.put_back_design(&flared_doc);
                (flared, within_flared)
            } else {
                (plain, within_plain)
            };
            let kept = matches!((within_turned, within_lofted), (Some(t), Some(l)) if l > t + WITHIN_STEP);
            let form_name = if form == SpokesForm::Patterned { "patterned" } else { "each" };
            let percent = |w: Option<f64>| w.map_or_else(|| "an unmeasured share".to_owned(), |w| format!("{:.1} %", 100.0 * w));
            let (sections, refused) = match made {
                Ok(lofted) if kept => {
                    lofted_said = format!(
                        "; its spokes are lofted along their run through the scan's own sections ({}), joined to the hub and the barrel turned apart: {} of the scan within tolerance, {} with the web turned and its windows cut; their roots {}",
                        if form == SpokesForm::Patterned { "one spoke, patterned round the axis" } else { "each spoke from its own" },
                        percent(within_lofted),
                        percent(within_turned),
                        if flare_kept {
                            format!("flared into the barrel's flange ({} with them carried straight into its wall)", percent(within_plain))
                        } else if let Some(why) = &flare_refused {
                            format!("carried straight into the barrel's wall (flared into its flange they were not built: {why})")
                        } else {
                            format!("carried straight into the barrel's wall ({} with them flared into its flange)", percent(within_flared))
                        }
                    );
                    (sketch, feature, drawn) = (lofted.sketch, lofted.feature, lofted.drawn);
                    count = Some(seen.len());
                    openings = Some(format!("the {} windows are the gaps between the lofted spokes: none is cut", seen.len()));
                    (lofted.sections, None)
                }
                Ok(lofted) => {
                    lofted_said = format!(
                        "; lofted spokes were built and not kept: {} of the scan within tolerance with them, {} with the web turned",
                        percent(within_lofted),
                        percent(within_turned)
                    );
                    (lofted.sections, None)
                }
                Err(e) => {
                    lofted_said = format!("; its spokes were not lofted along their run ({e}): the web is turned and its windows cut");
                    (Vec::new(), Some(e.to_string()))
                }
            };
            if !kept {
                s.put_back_design(&turned);
                fallbacks.push("spokes_not_lofted".to_owned());
            }
            built.lofted = Some(ScanWheelLofted {
                form: form_name.to_owned(),
                kept,
                count: (!sections.is_empty()).then_some(seen.len()),
                sections,
                within_turned,
                within_lofted,
                refused,
            });
        }
        // The hub's holes, whichever body was kept: stud holes and the like, off the scan's slices.
        let near = reach.map(|(near, _)| near);
        if let (Some(near), Some(axis)) = (near, axis.as_ref()) {
            let measures = view.measures(s);
            let holes = tracks::hub_holes(s, &view, &found.scan, &solid, axis, near, &measures)?;
            lofted_said.push_str(&holes);
        }
        let wheel = Some(built);
        return reply(ScanBuildResult {
            body: found.scan.clone(),
            sketch: Some(sketch),
            feature,
            solid,
            operation: how.into(),
            lines: drawn.lines,
            arcs: drawn.arcs,
            tangents: drawn.tangents,
            depth: None,
            count,
            openings,
            skin: None,
            allowance: None,
            changed: None,
            note: Some(format!(
                "a wheel: its profile is the scan's own section through a spoke, the one at {angle:.1}° round the axis as scan.section_sketch takes `angle`{}{}{lofted_said} (the hub and spokes have no face Find All reads)",
                chosen_of(wheel.as_ref()),
                match &spliced {
                    Ok(_) => ", its barrel from the sections between the spokes (`between`), joined at the barrel's inner skin".to_owned(),
                    Err(why) => format!(", the barrel as that one section has it (not spliced with the sections between the spokes: {why})"),
                }
            )),
            fit: None,
            wheel,
            fallbacks,
            param_warnings: Vec::new(),
        });
    }
    let (plane, outline, held, closing) = profile.map_err(|e| bad(cmd, e))?;
    let level = turned_level(&held);
    let mut drawn = Drawn::default();
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    let round = solidcraft_scan::hole_form::SNAP_SHARE * measures.snap;
    let sketch = sketch_outlines(s, &plane, "Turned Profile", std::slice::from_ref(&outline), &level, &mut drawn, round, true)?;
    // One side of a skin, its thickness given: the profile without the line that closes it,
    // revolved as a surface and thickened away from the scanned side. Of the two ways to thicken,
    // that is the one whose body is the smaller across (the scanned side is the outside of the
    // closed profile: thickened that way the body grows past it). The solid when any of it fails.
    let ends = closing.map(|k| {
        let moved = at_world_origin(&plane, std::slice::from_ref(&outline), true).1;
        let corners = &moved[0].corners;
        [corners[k], corners[(k + 1) % corners.len()]]
    });
    let skinned = match (wall, ends) {
        (Some(wall), Some(ends)) => {
            let before = s.keep_design();
            let built = skin(s, sketch, ends, wall, &solid, &operation);
            if built.is_err() {
                s.put_back_design(&before);
            }
            Some(built)
        }
        _ => None,
    };
    let (feature, skin) = match skinned {
        Some(Ok(feature)) => {
            (feature, Some(format!("one side of a skin: revolved as a surface and thickened {} mm away from the scanned side", wall.unwrap_or(0.0))))
        }
        other => {
            let revolve = merged(json!({"sketch": sketch, "axis": "x", "name": "Revolve from Scan"}), operation);
            let feature = run(s, "solid.revolve", revolve)?;
            let skin = match (other, closing) {
                (Some(Err(e)), _) => Some(format!("one side of a skin, but it could not be thickened ({e}): closed straight across into a solid")),
                (_, Some(_)) => Some("one side of a skin: closed straight across what the scan never saw into a solid; `wall` (its thickness in mm) builds it as a thickened surface".to_owned()),
                _ => None,
            };
            (feature, skin)
        }
    };
    let cut = openings_judged(s, &found.scan, opening, axis, spokes, &solid);
    let (count, openings) = (cut.count, cut.said.clone());
    let mut fallbacks = cut.fallbacks();
    // A wheel whose spokes were seen as windows only, built from the faces after all: the hub and
    // spokes are in no face, so the profile is the barrel's, and the reply says which spoke's
    // section was refused first and why.
    let (note, wheel) = if seen.is_empty() {
        (None, None)
    } else {
        fallbacks.insert(0, "barrel_only_profile".to_owned());
        let why = match (wall, tried.first()) {
            (Some(_), _) => "`wall` builds one side of a skin from the faces, so no spoke's section was tried".to_owned(),
            (None, Some(first)) => format!(
                "no section through a spoke could be turned into it (the first of {}, at {:.1}° round the axis: {})",
                tried.len(),
                first.angle,
                first.refused.as_deref().unwrap_or("refused")
            ),
            (None, None) => "the reading gives no axis to section it through".to_owned(),
        };
        (
            Some(format!(
                "a wheel, built from the faces Find All reads alone: its hub and spokes are in none of them, so they are missing from the body; {why}. Section it by hand (scan.section_sketch with `axis` and `angle`) and revolve that"
            )),
            Some(cut.wheel("barrel_only", None, tried)),
        )
    };
    reply(ScanBuildResult {
        body: found.scan.clone(),
        sketch: Some(sketch),
        feature,
        solid,
        operation: how.into(),
        lines: drawn.lines,
        arcs: drawn.arcs,
        tangents: drawn.tangents,
        depth: None,
        count,
        openings,
        skin,
        allowance: None,
        changed: None,
        note,
        fit: None,
        wheel,
        fallbacks,
        param_warnings: Vec::new(),
    })
}

/// The share of the scan's tolerance a wheel's sectioned profile is fitted within.
const WHEEL_FIT_SHARE: f64 = 0.5;

/// How far either side of a window's middle (degrees) a wheel's barrel is sectioned between the
/// spokes: five planes to a window, clear of the spokes' flanks.
const BETWEEN_SPOKES: [f64; 5] = [-5.0, -2.5, 0.0, 2.5, 5.0];

/// How the spoke sectioned was chosen, for the note: of how many, and how the others held.
fn chosen_of(wheel: Option<&ScanWheelBuilt>) -> String {
    let Some(wheel) = wheel else { return String::new() };
    let held: Vec<f64> = wheel.spokes.iter().filter_map(|k| k.within).collect();
    let refused = wheel.spokes.iter().filter(|k| k.refused.is_some()).count();
    let (low, high) = held.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), w| (l.min(*w), h.max(*w)));
    match (held.len(), refused) {
        (0 | 1, 0) => String::new(),
        (0 | 1, n) => format!(", the only one of {} whose section closed", n + held.len()),
        (n, 0) => format!(
            ", the one of {n} the scan lies closest to ({:.1} % of it within tolerance before the windows; the others from {:.1} %)",
            100.0 * high,
            100.0 * low
        ),
        (n, r) => format!(
            ", the one of {n} the scan lies closest to ({:.1} % of it within tolerance before the windows; the others from {:.1} %; {r} more did not close)",
            100.0 * high,
            100.0 * low
        ),
    }
}

/// What became of a wheel's openings ([`openings_judged`]).
struct OpeningsJudged {
    /// How many were cut and kept.
    count: Option<usize>,
    /// What the reply's `openings` says.
    said: Option<String>,
    /// `kept`, `taken_back`, `not_cut` or `none`.
    state: &'static str,
    /// The share of the scan within its tolerance of the body before the cut and with it.
    within: Option<(f64, f64)>,
}

impl OpeningsJudged {
    fn fallbacks(&self) -> Vec<String> {
        if self.state == "taken_back" { vec!["openings_taken_back".to_owned()] } else { Vec::new() }
    }

    fn wheel(&self, profile: &str, spoke_angle: Option<f64>, spokes: Vec<ScanWheelSpoke>) -> ScanWheelBuilt {
        ScanWheelBuilt {
            profile: profile.to_owned(),
            spoke_angle,
            spokes,
            openings: self.state.to_owned(),
            within_before: self.within.map(|w| w.0),
            within_after: self.within.map(|w| w.1),
            lofted: None,
        }
    }
}

/// A wheel's turned web with its windows holding at least this share of the scan within its
/// tolerance (the verdict's default target) is the wheel: its spokes are not lofted.
const TURNED_WEB_HOLDS: f64 = 0.9;

/// A fall in the share of the scan within its tolerance smaller than this is no fall: the two
/// measurements read the same places, and a mesh of the body made again moves a share by less.
const WITHIN_STEP: f64 = 0.002;

/// Whether a wheel's openings, cut, leave the scan no farther from the body than it was: the
/// share of the scan within its tolerance has not fallen. Not judged by the share of the body's
/// surface the scan lacks, as other steps are: a window cut straight through where the casting's
/// pocket walls slope adds walls the scan does not have, and by that measure a real rim's five
/// windows were taken out again with the scan's share unchanged (62.9 % both ways, 2026-12-02).
fn openings_hold(before: &ScanFitSample, after: &ScanFitSample) -> bool {
    after.within >= before.within - WITHIN_STEP
}

/// [`openings_cut`], judged as a step of its own: the body is measured against the scan before
/// the openings are cut and after, and a cut that lowers the share of the scan within its
/// tolerance is taken out again and said (a car rim, 2026-12-01: 64.9 % of the scan within 0.2 mm without the windows,
/// 62.8 % with them cut through all its height, and they were kept: a first build's verdict is
/// always "first"). A cut the kernel refuses part-way leaves nothing behind either.
fn openings_judged(
    s: &mut Session,
    scan: &str,
    opening: Option<std::result::Result<Window, usize>>,
    axis: Option<solidcraft_scan::reconstruct::Axis>,
    spokes: Option<usize>,
    solid: &str,
) -> OpeningsJudged {
    let asked = opening.is_some();
    let to_cut = matches!(opening, Some(Ok(_))) && axis.is_some();
    let before = if to_cut { super::step_fit::sample(s, scan, solid) } else { None };
    let kept = s.keep_design();
    let back = move |s: &mut Session| {
        s.put_back_design(&kept);
    };
    judged(s, scan, solid, asked, before, back, |s| openings_cut(s, opening, axis, spokes, solid))
}

/// The judging of [`openings_judged`], with the cut given: `before` is the body measured before
/// it, `back` puts the design back as it was then.
fn judged(
    s: &mut Session,
    scan: &str,
    solid: &str,
    asked: bool,
    before: Option<ScanFitSample>,
    back: impl FnOnce(&mut Session),
    cut: impl FnOnce(&mut Session) -> (Option<usize>, Option<String>),
) -> OpeningsJudged {
    let (count, said) = cut(s);
    let Some(n) = count else {
        // Not cut: nothing of a try is left in the design (the opening's sketch was, when the
        // kernel refused the cut after it).
        if said.is_some() {
            back(s);
        }
        return OpeningsJudged { count: None, said, state: if asked { "not_cut" } else { "none" }, within: None };
    };
    let (Some(before), Some(after)) = (before, super::step_fit::sample(s, scan, solid)) else {
        return OpeningsJudged { count, said, state: "kept", within: None };
    };
    let within = Some((before.within, after.within));
    if openings_hold(&before, &after) {
        return OpeningsJudged { count, said, state: "kept", within };
    }
    back(s);
    let tolerance = super::tolerance::of(s, scan);
    let said = format!(
        "{n} openings between the spokes were cut and taken out again: with them {:.1} % of the scan lies within {tolerance} mm of the body, without them {:.1} % (their outline or depth does not match the scan's); cut them by hand from a section (scan.section_sketch)",
        100.0 * after.within,
        100.0 * before.within
    );
    OpeningsJudged { count: None, said: Some(said), state: "taken_back", within }
}

/// A wheel's openings between its spokes cut from `solid` and patterned round `axis`: how many,
/// and what to say of them.
fn openings_cut(
    s: &mut Session,
    opening: Option<std::result::Result<Window, usize>>,
    axis: Option<solidcraft_scan::reconstruct::Axis>,
    spokes: Option<usize>,
    solid: &str,
) -> (Option<usize>, Option<String>) {
    match (opening, axis) {
        (Some(Ok(window)), Some(axis)) => match cut_openings(s, &window, &axis, spokes.unwrap_or(window.opening.alike), solid) {
            Ok((n, true)) => (
                Some(n),
                Some(format!(
                    "{n} openings between the spokes cut through it, each a loft along the window's own wall as the scan has it through the web, and patterned round the axis"
                )),
            ),
            Ok((n, false)) => (Some(n), Some(format!("{n} openings between the spokes cut through it and patterned round the axis"))),
            Err(e) => (None, Some(format!("the openings between the spokes were not cut: {e}"))),
        },
        (Some(Err(count)), _) => {
            (None, Some(format!("the scan seen along the axis does not show {count} openings alike between the spokes, so none were cut")))
        }
        _ => (None, None),
    }
}

/// How a wheel's spokes are built (`spokes`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum SpokesForm {
    Turned,
    Patterned,
    Each,
}

/// `spokes` as given, else by the kind of model the plan asks for: one spoke patterned is one
/// feature to edit; each spoke from its own sections holds a cast wheel's spokes as they are.
fn spokes_form(s: &Session, scan: &str, p: &Value, cmd: &str) -> Result<SpokesForm> {
    match str_(p, "spokes").map(str::trim) {
        Some("turned") => Ok(SpokesForm::Turned),
        Some("patterned") => Ok(SpokesForm::Patterned),
        Some("each") => Ok(SpokesForm::Each),
        Some(_) => Err(bad(cmd, "`spokes` is turned, patterned or each")),
        None if s.doc.scan_plans.get(scan).and_then(|plan| plan.want) == Some(solidcraft_doc::scan_plan::Want::Editable) => Ok(SpokesForm::Patterned),
        None => Ok(SpokesForm::Each),
    }
}

/// What a wheel's lofted spokes are read from: its axis, the spoke its profile was sectioned
/// through (`round`, radians round the axis), every spoke seen, the planes between them (radians,
/// and degrees as Section to Sketch turns its plane), and how far from the axis the windows begin
/// and end.
struct WheelRead<'a> {
    axis: &'a solidcraft_scan::reconstruct::Axis,
    round: f64,
    seen: &'a [f64],
    between_round: &'a [f64],
    between: &'a [f64],
    near: f64,
    far: f64,
    /// The window between the spokes, cut from the hub before the spokes are lofted onto it.
    window: Option<&'a Window>,
}

/// [`lofted_spokes`]'s body: the hub's sketch and revolve, what was drawn, and each spoke's
/// sections.
struct LoftedSpokes {
    sketch: u64,
    feature: Value,
    drawn: Drawn,
    sections: Vec<usize>,
}

/// The share of the scan's tolerance a spoke's section may stray from the spline fitted to it.
const SPOKE_FIT_SHARE: f64 = 0.25;

/// A wheel with its spokes lofted: the hub turned from the spliced profile no farther out than
/// the windows' near edge, each spoke a loft through the scan's own sections square to its run
/// ([`solidcraft_scan::spoke`]) joined to it (one spoke patterned, or each from its own), and the
/// barrel, as the sections between the spokes have it, turned onto the spokes' ends. The windows
/// are what is left between the spokes: a window cut through lofted faces is what the kernel
/// refuses (`wheel_cases_tests`). Every loft's and the barrel's gain in volume is measured: a
/// loft whose skin folds leaves a body the kernel's check passes with nothing added. Why not,
/// with the design as it was left for the caller to put back.
fn lofted_spokes(
    s: &mut Session,
    scan: &str,
    solid: &str,
    operation: &Value,
    wheel: &WheelRead,
    form: SpokesForm,
    flare: bool,
) -> Result<LoftedSpokes> {
    let cmd = "scan.revolve_it";
    let axis = wheel.axis;
    let tolerance = super::tolerance::of(s, scan);
    let fit = WHEEL_FIT_SHARE * tolerance;
    let angles: Vec<f64> = if form == SpokesForm::Each { wheel.seen.to_vec() } else { vec![wheel.round] };
    let spokes = super::with_shown(s, scan, |p, t| {
        let scan = Scan::new(p, t);
        let turns: Vec<f64> = wheel.between_round.iter().map(|b| b - wheel.round).collect();
        let splice = solidcraft_scan::wheel::splice(&scan, &solidcraft_scan::spoke::through(axis, wheel.round), &turns, fit)?;
        solidcraft_scan::spoke::spokes(&scan, axis, &angles, wheel.near, wheel.far, &|height| splice.wall(height), tolerance, flare)
    })
    .unwrap_or(Err("the body is not a scan"))
    .map_err(|why| bad(cmd, why))?;
    let about = json!({"origin": at(axis.point), "dir": at(axis.direction)});
    let turn = solidcraft_scan::wheel::spoke_turn(axis, wheel.round);
    // A part of the spliced profile sketched and turned: its sketch, the revolve's reply, what
    // was drawn.
    let turned = |s: &mut Session, part: &str, name: &str, operation: Value| -> Result<(u64, Value, Drawn)> {
        let mut ask = json!({"body": scan, "axis": about, "angle": turn, "loops": "main", "tolerance": fit, "between": wheel.between, "part": part});
        if part == "hub" {
            ask["within"] = json!(wheel.near);
        }
        let cut = run(s, "scan.section_sketch", ask).map_err(|e| bad(cmd, format!("the wheel's {part}: {e}")))?;
        let sketch = cut.get("sketch").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "the section's sketch was not made"))?;
        let read = |key: &str| cut.get(key).and_then(Value::as_u64);
        if read("outlines") != Some(1) || read("left_out") != Some(0) {
            return Err(bad(cmd, format!("the wheel's {part} is not one closed outline")));
        }
        let count = |key: &str| cut.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        let drawn = Drawn { lines: count("lines"), arcs: count("arcs"), tangents: count("tangents"), ..Drawn::default() };
        let feature = run(s, "solid.revolve", merged(json!({"sketch": sketch, "axis": "x", "name": name}), operation))
            .map_err(|e| bad(cmd, format!("the wheel's {part}, turned: {e}")))?;
        Ok((sketch, feature, drawn))
    };
    let volume = |s: &Session| -> Option<f64> {
        let state = s.model.state();
        crate::kernel::measure(&state.body(solid)?.body).ok().map(|m| m.volume)
    };
    let grown = |s: &Session, before: Option<f64>, what: &str| -> Result<Option<f64>> {
        let after = volume(s);
        match (before, after) {
            (Some(before), Some(after)) if after > before => Ok(Some(after)),
            _ => Err(bad(cmd, format!("{what} added nothing to the body"))),
        }
    };
    let join = json!({"operation": "join", "targets": [solid]});
    let (sketch, feature, drawn) = turned(s, "hub", "Revolve from Scan", operation.clone())?;
    // The windows cut from the hub along their own walls: turned, the hub's rim is round out to
    // the windows' near edge at every height, where a cast wheel's windows slope in at their
    // inner edge (a car rim's to 115 mm on the front of a hub turned to 126.5: the hub's rim 8 to
    // 11 mm proud of the scan at every window, 2026-12-12). Where the kernel refuses the cut, the
    // hub stays as turned.
    if let Some(window) = wheel.window {
        let before = s.keep_design();
        if cut_openings(s, window, axis, wheel.seen.len(), solid).is_err() {
            s.put_back_design(&before);
        }
    }
    let mut size = volume(s);
    let mut counts = Vec::new();
    let mut used: Vec<u64> = Vec::new();
    // The spokes lofted as bodies of their own, joined to the hub together.
    let mut apart: Vec<String> = Vec::new();
    for (index, spoke) in spokes.iter().enumerate() {
        let mut sections = Vec::new();
        for (k, section) in spoke.sections.iter().enumerate() {
            let origin = axis.point + spoke.out * section.station;
            let name = format!("Spoke {} Section {}", index + 1, k + 1);
            let made =
                super::new_sketch(s, json!({"plane": {"origin": at(origin), "x_dir": at(spoke.across), "y_dir": at(axis.direction)}, "name": name}))?;
            let id = made.get("sketch").and_then(Value::as_u64).ok_or_else(|| EngineError::Other("the sketch was not made".into()))?;
            let points: Vec<[f64; 2]> = section.ring.iter().map(|q| [q.x, q.y]).collect();
            // As close as a quarter of the tolerance; looser, up to the whole of it, where a loop
            // is too sharp for that.
            let mut fitted = Ok(Value::Null);
            for loose in [1.0, 2.0, 4.0] {
                fitted = run(
                    s,
                    "sketch.spline.fit_tolerance",
                    json!({"points": points, "tolerance": loose * SPOKE_FIT_SHARE * tolerance, "periodic": true}),
                );
                if fitted.is_ok() {
                    break;
                }
            }
            if let Err(e) = fitted {
                let _ = run(s, "sketch.cancel", json!({}));
                return Err(bad(
                    cmd,
                    format!(
                        "section {} of spoke {} (at {:.1} mm from the axis) is not a loop a spline follows: {e}",
                        k + 1,
                        index + 1,
                        section.station
                    ),
                ));
            }
            // Held where the scan has them, as Loft from Scan holds a section's points.
            super::super::sketch_store::update(s, id, |_, _, sk| {
                for point in 1..sk.points.len() {
                    sk.add_constraint(solidcraft_sketch::ConstraintKind::Fix { p: point }, None)?;
                }
                Ok(())
            })?;
            run(s, "sketch.finish", json!({}))?;
            sections.push(json!({"sketch": id}));
        }
        counts.push(sections.len());
        let name = if form == SpokesForm::Patterned { "Spoke".to_owned() } else { format!("Spoke {}", index + 1) };
        used.extend(sections.iter().filter_map(|k| k.get("sketch").and_then(Value::as_u64)));
        // Each spoke from its own sections is a body of its own, and the spokes are joined to the
        // hub at the end in one step: joined one by one, each join cut the whole growing body
        // again (a car rim's five spokes, twice over for the two root forms: 43 joins, 149 s of
        // its 416, 2026-12-13). The spokes do not meet one another, only the hub.
        if form == SpokesForm::Each {
            let body = super::mesh::free_body_name(s, &format!("{solid} {name}"));
            run(s, "solid.loft", json!({"sections": sections, "operation": "new", "body_name": body, "name": name}))
                .map_err(|e| bad(cmd, format!("spoke {}, lofted: {e}", index + 1)))?;
            apart.push(body);
            continue;
        }
        let loft = run(s, "solid.loft", json!({"sections": sections, "operation": "join", "targets": [solid], "name": name}))
            .map_err(|e| bad(cmd, format!("spoke {}, lofted onto the hub: {e}", index + 1)))?;
        size = grown(s, size, "a lofted spoke")?;
        if form == SpokesForm::Patterned {
            let name = loft.get("name").and_then(Value::as_str).unwrap_or("Spoke").to_owned();
            run(s, "solid.pattern.circular", json!({"features": [name], "axis": about, "count": wheel.seen.len(), "name": "Spokes"}))
                .map_err(|e| bad(cmd, format!("the lofted spoke, patterned: {e}")))?;
            size = grown(s, size, "the pattern of the lofted spoke")?;
        }
    }
    if !apart.is_empty() {
        run(s, "solid.combine", json!({"target": solid, "tools": apart, "operation": "join", "name": "Spokes"}))
            .map_err(|e| bad(cmd, format!("the lofted spokes, joined to the hub: {e}")))?;
        size = grown(s, size, "the lofted spokes")?;
    }
    turned(s, "barrel", "Barrel", join)?;
    grown(s, size, "the barrel turned onto the spokes' ends")?;
    // The sections are the lofts' now: left shown, their 18 loops a spoke draw lines across every
    // spoke, and the wheel looks built of slices (2026-12-08). Hidden last: a sketch opened after
    // shows the others again.
    for id in used {
        if !s.visibility.hidden_sketches.contains(&id) {
            s.visibility.hidden_sketches.push(id);
        }
    }
    Ok(LoftedSpokes { sketch, feature, drawn, sections: counts })
}

/// A wheel's turned body from the scan's own half section through the spoke at `angle` round
/// `axis` (radians, as the reading's spokes give theirs): the section's
/// largest closed outline on that side of the axis, sketched and revolved about it; with
/// `between` (degrees, as Section to Sketch takes `between`), spliced: the barrel from the
/// sections there. The sketch,
/// the revolve's reply and what was drawn; why not, with the design as it was left for the caller
/// to put back.
fn section_revolved(
    s: &mut Session,
    scan: &str,
    axis: &solidcraft_scan::reconstruct::Axis,
    angle: f64,
    between: &[f64],
    operation: &Value,
) -> Result<(u64, Value, Drawn)> {
    let cmd = "scan.revolve_it";
    let turn = solidcraft_scan::wheel::spoke_turn(axis, angle);
    // The profile's lines and arcs may stray half the scan's tolerance from the section, the
    // other half left to the scan's own noise: fitted to within the whole of it, a barrel's
    // gently curved skin was drawn straight, 0.2 to 0.4 mm inside the scan for a third of its
    // height (a car rim, 2026-12-07).
    let fit = WHEEL_FIT_SHARE * super::tolerance::of(s, scan);
    let mut ask =
        json!({"body": scan, "axis": {"origin": at(axis.point), "dir": at(axis.direction)}, "angle": turn, "loops": "main", "tolerance": fit});
    if !between.is_empty() {
        ask["between"] = json!(between);
    }
    let cut = run(s, "scan.section_sketch", ask)?;
    let sketch = cut.get("sketch").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "the section's sketch was not made"))?;
    // One closed outline and nothing beside it: at an angle that misses the spoke the hub and
    // the barrel are two outlines, and the larger alone is half a wheel.
    let read = |key: &str| cut.get(key).and_then(Value::as_u64);
    if read("outlines") != Some(1) || read("left_out") != Some(0) || read("closed_on_axis") != Some(1) {
        return Err(bad(cmd, "the section through the spoke is not one closed outline from hub to barrel"));
    }
    let count = |key: &str| cut.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let drawn = Drawn { lines: count("lines"), arcs: count("arcs"), tangents: count("tangents"), ..Drawn::default() };
    let feature = run(s, "solid.revolve", merged(json!({"sketch": sketch, "axis": "x", "name": "Revolve from Scan"}), operation.clone()))?;
    Ok((sketch, feature, drawn))
}

/// The turned profile in `sketch` without its closing line (the line whose ends are `ends`, in the
/// sketch), revolved as a surface about the sketch's X and thickened by `wall` into `solid`, on
/// the side that leaves the body smaller across. The thickened feature's reply.
fn skin(s: &mut Session, sketch: u64, ends: [Vec2; 2], wall: f64, solid: &str, operation: &Value) -> Result<Value> {
    let cmd = "scan.revolve_it";
    let curves: Vec<String> = {
        let drawn = super::super::sketch_store::read(&s.doc, sketch)?;
        let off = |c: &solidcraft_sketch::Curve| match c.kind {
            solidcraft_sketch::CurveKind::Line { a, b } => match (drawn.point(a), drawn.point(b)) {
                (Some(p), Some(q)) => (p.dist(ends[0]) + q.dist(ends[1])).min(p.dist(ends[1]) + q.dist(ends[0])),
                _ => f64::INFINITY,
            },
            _ => f64::INFINITY,
        };
        let live: Vec<&solidcraft_sketch::Curve> = drawn.curves.iter().filter(|c| !c.construction).collect();
        let closing = live.iter().copied().min_by(|a, b| off(a).total_cmp(&off(b))).filter(|c| off(c) <= 0.02 * ends[0].dist(ends[1]).max(1.0));
        let closing = closing.ok_or_else(|| bad(cmd, "the line closing the profile is not in its sketch"))?;
        live.iter().filter(|c| c.id != closing.id).map(|c| c.id.clone()).collect()
    };
    let sheet = format!("{solid} Skin");
    let across = |s: &mut Session, thickness: f64| -> Result<(f64, Value)> {
        run(s, "surface.revolve", json!({"sketch": sketch, "curves": curves, "axis": "x", "name": "Revolve from Scan", "body_name": sheet}))?;
        let made = run(
            s,
            "surface.thicken",
            merged(json!({"bodies": [sheet], "thickness": format!("{thickness} mm"), "name": "Revolve from Scan Wall"}), operation.clone()),
        )?;
        let state = s.model.state();
        let body = state.body(solid).ok_or_else(|| bad(cmd, "the skin was not thickened into a body"))?;
        let bbox = solidcraft_kernel::measure(&body.body).map_err(|e| EngineError::Other(e.to_string()))?.bbox;
        Ok(((bbox.max - bbox.min).len(), made))
    };
    let before = s.keep_design();
    let (one, made) = across(s, wall)?;
    let kept = s.keep_design();
    s.put_back_design(&before);
    match across(s, -wall) {
        Ok((other, made)) if other < one => Ok(made),
        _ => {
            s.put_back_design(&kept);
            Ok(made)
        }
    }
}

/// A window between a wheel's spokes: its outline seen along the axis, and its wall through the
/// web where the scan shows it.
#[derive(Clone)]
struct Window {
    opening: solidcraft_scan::wheel::Opening,
    wall: Option<solidcraft_scan::wheel::WindowWall>,
}

/// One opening between a wheel's spokes cut through `solid` and patterned `count` times round
/// the axis: how many there are after, and whether each follows the window's wall. Where the
/// scan shows the wall through the web, the cut is a loft between the wall's outline at the web's
/// two faces (seen along the axis a window is only as wide as its narrowest height, and its wall
/// near that outline a few millimetres of the web: a car rim's windows were cut 7 mm into a web
/// 35 mm thick, 2026-12-07); else, or when the kernel refuses the loft, the outline seen along
/// the axis is cut straight through.
fn cut_openings(s: &mut Session, window: &Window, axis: &solidcraft_scan::reconstruct::Axis, count: usize, solid: &str) -> Result<(usize, bool)> {
    if let Some(wall) = &window.wall {
        let before = s.keep_design();
        if let Ok(n) = loft_openings(s, wall, &window.opening, axis, count, solid) {
            return Ok((n, true));
        }
        s.put_back_design(&before);
    }
    straight_openings(s, &window.opening, axis, count, solid).map(|n| (n, false))
}

/// [`cut_openings`]'s loft: the wall's two outlines, each a closed spline on its own sketch
/// square to the axis at its height, lofted as a cut and patterned.
fn loft_openings(
    s: &mut Session,
    wall: &solidcraft_scan::wheel::WindowWall,
    opening: &solidcraft_scan::wheel::Opening,
    axis: &solidcraft_scan::reconstruct::Axis,
    count: usize,
    solid: &str,
) -> Result<usize> {
    let mut sections = Vec::new();
    for ((height, ring), name) in [(&wall.low, "Spoke Opening Low"), (&wall.high, "Spoke Opening High")] {
        let origin = axis.point + axis.direction * *height;
        let made = super::new_sketch(s, json!({"plane": {"origin": at(origin), "x_dir": at(opening.x), "y_dir": at(opening.y)}, "name": name}))?;
        let sketch = made.get("sketch").and_then(Value::as_u64).ok_or_else(|| EngineError::Other("the sketch was not made".into()))?;
        let points: Vec<[f64; 2]> = ring.iter().map(|q| [q.x, q.y]).collect();
        if let Err(e) = run(s, "sketch.spline.fit_point", json!({"points": points, "periodic": true})) {
            let _ = run(s, "sketch.cancel", json!({}));
            return Err(e);
        }
        // Held where the wall's model has them, as Loft from Scan holds a section's points.
        super::super::sketch_store::update(s, sketch, |_, _, sk| {
            for point in 1..sk.points.len() {
                sk.add_constraint(solidcraft_sketch::ConstraintKind::Fix { p: point }, None)?;
            }
            Ok(())
        })?;
        run(s, "sketch.finish", json!({}))?;
        sections.push(json!({"sketch": sketch}));
    }
    let cut = run(s, "solid.loft", json!({"sections": sections, "operation": "cut", "targets": [solid], "name": "Spoke Opening"}))?;
    let name = cut.get("name").and_then(Value::as_str).unwrap_or("Spoke Opening").to_owned();
    run(
        s,
        "solid.pattern.circular",
        json!({"features": [name], "axis": {"origin": at(axis.point), "dir": at(axis.direction)}, "count": count, "name": "Spoke Openings"}),
    )?;
    Ok(count)
}

/// [`cut_openings`]'s straight cut: the outline seen along the axis fitted with lines and arcs in
/// a sketch square to the axis, cut through the wheel, and patterned.
fn straight_openings(
    s: &mut Session,
    opening: &solidcraft_scan::wheel::Opening,
    axis: &solidcraft_scan::reconstruct::Axis,
    count: usize,
    solid: &str,
) -> Result<usize> {
    let cmd = "scan.revolve_it";
    let size = opening.outline.iter().map(|p| p.len()).fold(0.0_f64, f64::max);
    let tolerance = (0.004 * size).max(0.05);
    let fitted =
        solidcraft_scan::chain::chain(&opening.outline, true, tolerance).ok_or_else(|| bad(cmd, "the opening's outline could not be fitted"))?;
    // Through the opening's own wall and no further, where the scan shows it: cut through all
    // the wheel, an opening that reaches the barrel took a strip off the barrel's inner skin
    // along all its height (a car rim, 2026-12-01: the barrel 87 % within 0.2 mm before the
    // openings were cut, 84 % after).
    let (level, through) = match opening.depth {
        Some((low, high)) => (0.5 * (low + high), (high - low) + 2.0 * tolerance),
        None => (opening.front, 2.0 * (opening.front - opening.back).abs() + 2.0 * tolerance),
    };
    let origin = axis.point + axis.direction * level;
    let made =
        super::new_sketch(s, json!({"plane": {"origin": at(origin), "x_dir": at(opening.x), "y_dir": at(opening.y)}, "name": "Spoke Opening"}))?;
    let sketch = made.get("sketch").and_then(Value::as_u64).ok_or_else(|| EngineError::Other("the sketch was not made".into()))?;
    if s.model.state().sketch(sketch).is_none() {
        s.refresh();
    }
    let mut added = super::section::Added::default();
    if let Err(e) = super::super::sketch_store::update(s, sketch, |_, _, sk| super::section::draw(sk, &[(fitted, true)], &mut added)) {
        run(s, "sketch.cancel", json!({}))?;
        return Err(e);
    }
    super::section::finish_dimensioned(s, true, None)?;
    let cut = run(
        s,
        "solid.extrude",
        json!({"sketch": sketch, "distance": format!("{through} mm"), "direction": "symmetric", "operation": "cut", "targets": [solid], "name": "Spoke Opening"}),
    )?;
    let name = cut.get("name").and_then(Value::as_str).unwrap_or("Spoke Opening").to_owned();
    run(
        s,
        "solid.pattern.circular",
        json!({"features": [name], "axis": {"origin": at(axis.point), "dir": at(axis.direction)}, "count": count, "name": "Spoke Openings"}),
    )?;
    Ok(count)
}

/// The body to cut a hole into or pattern in: `into`, else the body Reconstruct builds.
fn built_body(s: &Session, scan: &str, p: &Value, cmd: &str) -> Result<String> {
    let name = str_(p, "into").filter(|b| !b.trim().is_empty()).map_or_else(|| built_name(scan), str::to_owned);
    match s.model.state().body(&name) {
        Some(b) if !b.body.is_mesh() && !b.is_surface() => Ok(name),
        Some(b) if b.is_surface() => Err(bad(cmd, format!("`{name}` is a surface body: cut a solid body"))),
        Some(_) => Err(bad(cmd, format!("`{name}` is a mesh: cut a solid body"))),
        None => Err(bad(cmd, format!("there is no `{name}` yet: build it first with Extrude from Scan or Revolve from Scan"))),
    }
}

/// Shell from Scan: the body Reconstruct builds hollowed to the thickness of the scan's walls, each face
/// with no inner face behind it (an end of the main prism) left open.
pub(super) fn shell_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.shell_it";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let shell = view
        .reading()
        .shell
        .clone()
        .ok_or_else(|| bad(cmd, "Reconstruct reads no walls of one thickness open at an end: the part is solid, or its inside is not scanned"))?;
    let solid = built_body(s, &found.scan, p, cmd)?;
    let faces: Vec<[f64; 3]> = shell.points.iter().map(|q| at(*q)).collect();
    // Read as designed, as Extrude from Scan reads its depth: 2 mm, not the 2.000021 the scan measures.
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    let thickness = solidcraft_scan::hole_form::snapped(shell.thickness, solidcraft_scan::hole_form::SNAP_SHARE * measures.snap);
    let made = run(s, "solid.shell", json!({"faces": faces, "thickness": format!("{thickness} mm"), "body": solid, "name": "Shell from Scan"}))
        .map_err(|e| super::refusal::refused_trying(cmd, "the kernel could not hollow the body to the scan's walls", &e.to_string(), SHELL_IT_FIX))?;
    reply(ScanBuildResult {
        body: found.scan.clone(),
        sketch: None,
        feature: made,
        solid,
        operation: "shell".into(),
        lines: 0,
        arcs: 0,
        tangents: 0,
        depth: Some(thickness),
        count: None,
        openings: None,
        skin: None,
        allowance: None,
        changed: None,
        note: None,
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}

/// The name Cut Hole from Scan gives the cut of hole `index`.
fn cut_name(index: usize) -> String {
    format!("Cut Hole from Scan {}", index + 1)
}

/// The name for a new cut of hole `index`: [`cut_name`], or where a cut of another reading (a part
/// of the scan selected and built before) has it, `Cut Hole from Scan 1.2`, `Cut Hole from Scan 1.3` and so on, so that
/// Pattern from Scan repeats this cut and not that one.
fn free_cut_name(s: &Session, index: usize) -> String {
    let base = cut_name(index);
    let taken = |n: &str| s.doc.features.iter().any(|f| f.name == n);
    if !taken(&base) {
        return base;
    }
    (2..).map(|k| format!("{base}.{k}")).find(|n| !taken(n)).unwrap_or(base)
}

/// The latest cut of hole `index` Cut Hole from Scan or Hole from Scan made ([`free_cut_name`]): the one Pattern from Scan
/// repeats.
fn last_cut_name(s: &Session, index: usize) -> String {
    // The names designs saved before 2026-12-11 gave them (`Cut It 1`, `Hole It 1`) are found too.
    let names = [cut_name(index), hole_name(index), format!("Cut It {}", index + 1), format!("Hole It {}", index + 1)];
    let of = |name: &str| {
        names
            .iter()
            .any(|base| name == base || name.strip_prefix(base.as_str()).and_then(|k| k.strip_prefix('.')).is_some_and(|k| k.parse::<u32>().is_ok()))
    };
    s.doc.features.iter().rev().find(|f| of(&f.name)).map_or_else(|| names[0].clone(), |f| f.name.clone())
}

/// The name Hole from Scan gives the hole of hole `index`.
fn hole_name(index: usize) -> String {
    format!("Hole from Scan {}", index + 1)
}

/// A user parameter holding `value` mm, named `base` (`base_2`, `base_3` ... when the name is taken), so that
/// what Scan to CAD builds can be edited by name: the first free name, or `None` when none of twenty is.
fn user_parameter(s: &mut Session, base: &str, value: f64) -> Option<String> {
    (1..=20).find_map(|k| {
        let name = if k == 1 { base.to_owned() } else { format!("{base}_{k}") };
        run(s, "parameters.add", json!({"name": name, "expression": format!("{value} mm")})).ok().map(|_| name)
    })
}

/// A hole's form as the reply lists it.
fn hole_form(f: &solidcraft_scan::hole_form::Formed) -> ScanHoleForm {
    let kind = if f.counterbore.is_some() {
        "counterbore"
    } else if f.countersink.is_some() {
        "countersink"
    } else if f.thread.is_some() {
        "tapped"
    } else {
        "drilled"
    };
    ScanHoleForm {
        kind: kind.into(),
        diameter: 2.0 * f.radius,
        through: f.depth.is_none(),
        depth: f.depth,
        tip_angle: f.tip.map(f64::to_degrees),
        cb_diameter: f.counterbore.map(|c| 2.0 * c.0),
        cb_depth: f.counterbore.map(|c| c.1),
        cs_diameter: f.countersink.map(|c| 2.0 * c.0),
        cs_angle: f.countersink.map(|c| c.1.to_degrees()),
        thread: f.thread.map(str::to_owned),
        faces: f.faces.iter().copied().collect(),
    }
}

/// Where the line through `mouth` along `inward` (unit) first enters the body `solid`, from
/// outside it up to `reach` past the mouth, by the body's exact point classification: sampled
/// along the line, then halved down to the face. `None` when the line meets no material there.
fn entry_on_body(s: &Session, solid: &str, mouth: Vec3, inward: Vec3, reach: f64) -> Option<Vec3> {
    use solidcraft_kernel::PointClass;
    let state = s.model.state();
    let body = &state.body(solid)?.body;
    // A start outside the body, back along the axis from the mouth.
    let size = body.size().max(1.0);
    let mut back = reach.max(1.0);
    let start = loop {
        let a = mouth - inward * back;
        if body.classify_point(a).ok()? == PointClass::Outside {
            break a;
        }
        back *= 2.0;
        if back > 4.0 * size {
            return None;
        }
    };
    let end = mouth + inward * reach;
    const STEPS: usize = 64;
    let samples: Vec<Vec3> = (0..=STEPS).map(|k| start + (end - start) * (k as f64 / STEPS as f64)).collect();
    let classes = body.classify_points(&samples).ok()?;
    let first = classes.iter().position(|c| *c != PointClass::Outside).filter(|&i| i > 0)?;
    if classes[first] == PointClass::OnBoundary {
        return Some(samples[first]);
    }
    let (mut out, mut inside) = (samples[first - 1], samples[first]);
    for _ in 0..48 {
        let mid = (out + inside) * 0.5;
        match body.classify_point(mid).ok()? {
            PointClass::OnBoundary => return Some(mid),
            PointClass::Outside => out = mid,
            PointClass::Inside => inside = mid,
        }
    }
    Some((out + inside) * 0.5)
}

/// Hole from Scan: a hole read as a Hole feature makes it, drilled with Hole at its mouth along its axis.
pub(super) fn hole_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.hole_it";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let reading = view.reading();
    let index = match p.get("hole").and_then(Value::as_u64) {
        Some(k) => k as usize,
        None => reading.holes.iter().position(|h| h.form.is_some()).ok_or_else(|| {
            bad(cmd, "Reconstruct reads no counterbore, countersink, blind or tapped hole: cut round holes with Cut Hole from Scan")
        })?,
    };
    let hole = reading
        .holes
        .get(index)
        .ok_or_else(|| bad(cmd, format!("there are {} holes: `hole` is 0 to {}", reading.holes.len(), reading.holes.len().saturating_sub(1))))?;
    let solid = built_body(s, &found.scan, p, cmd)?;
    // A plain round hole is drilled as it is, flat at the bottom, as deep as the scan has it.
    let plain;
    let form = match &hole.form {
        Some(f) => f,
        None => {
            plain = solidcraft_scan::hole_form::Formed {
                bore: hole.face,
                radius: hole.radius,
                mouth: hole.mouth,
                inward: (hole.bottom - hole.mouth).normalized().ok_or_else(|| bad(cmd, "the hole has no depth on the scan"))?,
                bottom: hole.bottom,
                counterbore: None,
                countersink: None,
                depth: Some(hole.depth()),
                tip: Some(std::f64::consts::PI),
                thread: None,
                faces: std::collections::BTreeSet::from([hole.face]),
            };
            &plain
        }
    };
    // The hole starts where its axis enters the body built so far: the mouth the scan shows can lie
    // a little above that body's face or inside it, and a hole must start on a face.
    let reach = form.depth.unwrap_or_else(|| hole.depth()).max(2.0 * form.radius);
    let start = entry_on_body(s, &solid, form.mouth, form.inward, reach)
        .ok_or_else(|| bad(cmd, format!("the hole's axis does not run into `{solid}` near its mouth on the scan: build the part it is in first")))?;
    let mut params = json!({"position": at(start), "direction": at(form.inward), "targets": [solid], "name": free_hole_name(s, index)});
    // A size as the parameter that holds it, or as the number when no name is free.
    let size =
        |s: &mut Session, base: &str, value: f64| user_parameter(s, base, value).map_or_else(|| json!(format!("{value} mm")), |name| json!(name));
    // Plain unless asked: a scan cannot see a thread, and a plain hole the size of a tap drill was
    // tapped unasked (scan audit, rank 34).
    match bool_(p, "thread").unwrap_or(false).then_some(form.thread).flatten() {
        Some(thread) => params["thread"] = json!(thread),
        // Its size is a parameter, `hole1_diameter` for the first hole, so it is edited by name.
        None => params["diameter"] = size(s, &format!("hole{}_diameter", index + 1), 2.0 * form.radius),
    }
    if let Some((r, depth)) = form.counterbore {
        params["type"] = json!("counterbore");
        params["cb_diameter"] = size(s, &format!("hole{}_cb_diameter", index + 1), 2.0 * r);
        params["cb_depth"] = size(s, &format!("hole{}_cb_depth", index + 1), depth);
    } else if let Some((r, angle)) = form.countersink {
        params["type"] = json!("countersink");
        params["cs_diameter"] = size(s, &format!("hole{}_csk_diameter", index + 1), 2.0 * r);
        params["cs_angle"] = json!(format!("{} deg", angle.to_degrees()));
    }
    if let Some(depth) = form.depth {
        params["depth"] = json!(format!("{depth} mm"));
        if let Some(tip) = form.tip {
            params["tip_angle"] = json!(format!("{} deg", tip.to_degrees()));
        }
    }
    let feature = run(s, "solid.hole", params).map_err(|e| {
        let text = e.to_string();
        if text.contains("SMLib") || text.contains("solidcore") {
            super::refusal::refused(cmd, "the kernel could not drill the hole the scan shows", &text)
        } else {
            bad(cmd, text)
        }
    })?;
    reply(ScanBuildResult {
        body: found.scan.clone(),
        sketch: None,
        feature,
        solid,
        operation: "cut".into(),
        lines: 0,
        arcs: 0,
        tangents: 0,
        depth: Some(form.depth.unwrap_or_else(|| form.mouth.dist(form.bottom))),
        count: None,
        openings: None,
        skin: None,
        allowance: None,
        changed: None,
        note: None,
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}

/// The name for a new hole of hole `index`, as [`free_cut_name`] for a cut.
fn free_hole_name(s: &Session, index: usize) -> String {
    let base = hole_name(index);
    let taken = |n: &str| s.doc.features.iter().any(|f| f.name == n);
    if !taken(&base) {
        return base;
    }
    (2..).map(|k| format!("{base}.{k}")).find(|n| !taken(n)).unwrap_or(base)
}

/// `inward` (a hole's axis read off the scan, into the material) as the body's planar face at the
/// hole's `mouth` faces into it, when that face is within the scan's `tolerance` of the mouth and
/// the read axis so near its normal that, over the hole's `depth`, the two part by no more than
/// the tolerance: a short bore read through noise comes out a few tenths of a degree off its
/// face's normal (the scan benchmark's flange, its four bolt holes 0.1° to 0.6° off at noise
/// 0.1), which the scan cannot tell from square. Else `inward` as it is.
fn square_to_entry(s: &Session, solid: &str, mouth: Vec3, inward: Vec3, depth: f64, tolerance: f64) -> Vec3 {
    let state = s.model.state();
    let Some(body) = state.body(solid) else { return inward };
    let Some((distance, face)) = body.body.nearest_face(mouth) else { return inward };
    let Some(plane) = body.body.planar_face(face).filter(|_| distance <= tolerance) else { return inward };
    let Some(into) = plane.y.cross(plane.x).normalized() else { return inward };
    if inward.dot(into) > 0.0 && inward.cross(into).len() * depth <= tolerance { into } else { inward }
}

pub(super) fn cut_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.cut_it";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let reading = view.reading();
    if reading.holes.is_empty() {
        return Err(bad(cmd, "Reconstruct reads no round hole to cut"));
    }
    let index = p.get("hole").and_then(Value::as_u64).map_or(0, |k| k as usize);
    let hole = reading
        .holes
        .get(index)
        .ok_or_else(|| bad(cmd, format!("there are {} holes: `hole` is 0 to {}", reading.holes.len(), reading.holes.len() - 1)))?;
    let solid = built_body(s, &found.scan, p, cmd)?;
    // Along the grid's axis when it is that near it, as Hole from Scan drills: a hole a few thousandths
    // of a degree off leaves the kernel ellipses it cannot convert within its tolerance.
    let inward = (hole.bottom - hole.mouth).normalized().ok_or_else(|| bad(cmd, "the hole has no depth on the scan"))?;
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    let inward = solidcraft_scan::reconstruct::on_grid(square_to_entry(s, &solid, hole.mouth, inward, hole.depth(), measures.form));
    // The rest of a bore the body already has part of (a blind hole a prism's outline holds down
    // to a step, its last stretch left): cut on that bore's own axis at its own radius. Read again
    // off the scan it came out 0.0008 mm narrower and a hair off the axis, and the kernel refused
    // two faces that close.
    // It starts where the bore's material starts along its axis (the step the bore stops at), not
    // inside the bore: there two cylinders of one radius would lie on each other, which the kernel
    // refuses as well.
    let bore = on_bore(s, &solid, hole.mouth, inward, hole.radius, measures.form).and_then(|(origin, along, radius)| {
        let onto = |p: Vec3| origin + along * (p - origin).dot(along);
        let (mouth, bottom) = (onto(hole.mouth), onto(hole.bottom));
        let start = entry_on_body(s, &solid, mouth, along, (bottom - mouth).dot(along).max(0.0) + measures.guard)?;
        Some((onto(start), bottom, along, radius))
    });
    let (mouth, bottom, inward, radius) = bore.unwrap_or((hole.mouth, hole.bottom, inward, hole.radius));
    // Started a little outside the mouth, so the cut begins clear of the material; a bore's rest
    // right at the step its bore stops at.
    let margin = if bore.is_some() { 0.0 } else { (0.01 * reading.size).max(0.5) };
    let (x, y) = {
        let x = inward.any_perp().normalized().unwrap_or(Vec3::X);
        (x, inward.cross(x))
    };
    let plane = Plane { origin: mouth - inward * margin, x, y };
    let circle = Outline {
        corners: vec![Vec2::new(radius, 0.0), Vec2::new(-radius, 0.0)],
        pieces: vec![Piece::Arc { center: Vec2::ZERO, ccw: true }; 2],
        faces: vec![None; 2],
    };
    let mut drawn = Drawn::default();
    let round = solidcraft_scan::hole_form::SNAP_SHARE * measures.snap;
    let sketch = sketch_outlines(s, &plane, &format!("Hole {}", index + 1), &[circle], &|_, _, _| None, &mut drawn, round, false)?;
    // The sketch's normal (x × y) points into the hole.
    // A hole read off what the body leaves unexplained is short at its ends: the wall's last
    // stretch beside each face of the body lies within the tolerance of that face and counts as
    // explained by it. So a hole whose bottom is within two tolerances of coming out of the body
    // goes through: cut to its bottom alone, it kept a skin a fraction of a millimetre thick.
    let skin = 2.0 * measures.guard;
    let through = s
        .model
        .state()
        .body(&solid)
        .is_some_and(|b| matches!(b.body.classify_point(bottom + inward * skin), Ok(solidcraft_kernel::PointClass::Outside)));
    let depth = (bottom - mouth).dot(inward) + margin + if through { skin + margin } else { 0.0 };
    // A hole that goes through, with none of the body past where it comes out, is cut Through
    // All: the designer's "through", so it stays through when the part is made thicker. Cut to its
    // depth on a tilted plate it came out blind at 16 mm thick (a fixed 12.56 mm; RE-UX research
    // 2026-12-10). Where more of the body lies further along (a second wall) it keeps its depth,
    // so the cut does not run on into material the scan shows whole.
    let through_all = through && {
        // Along the part's size, in at most 48 steps; a point outside the body's box is outside
        // it, unclassified (each classify on a degenerate body can take a good part of a second).
        let reach = reading.size.max(skin);
        let step = (reading.size / 48.0).max(skin).max(1e-3);
        let state = s.model.state();
        state.body(&solid).is_some_and(|b| {
            let Ok(bounds) = b.body.exact_bounds() else { return false };
            let bounds = bounds.inflated(skin);
            let mut along = skin;
            let mut clear = true;
            while clear && along <= reach {
                let at = bottom + inward * along;
                clear = !bounds.contains(at) || matches!(b.body.classify_point(at), Ok(solidcraft_kernel::PointClass::Outside));
                along += step;
            }
            clear
        })
    };
    let params = if through_all {
        json!({"sketch": sketch, "distance": depth, "through_all": true, "operation": "cut", "targets": [solid], "name": free_cut_name(s, index)})
    } else {
        json!({"sketch": sketch, "distance": depth, "operation": "cut", "targets": [solid], "name": free_cut_name(s, index)})
    };
    let feature = run(s, "solid.extrude", params)?;
    // Opening on the face it opens on, and through to the face it comes out of: see `anchor`.
    anchor::anchor_cut(s, sketch, &solid, 2.0 * margin + measures.guard, measures.guard);
    reply(ScanBuildResult {
        body: found.scan.clone(),
        sketch: Some(sketch),
        feature,
        solid,
        operation: "cut".into(),
        lines: 0,
        arcs: drawn.arcs,
        tangents: 0,
        depth: Some(depth),
        count: None,
        openings: None,
        skin: None,
        allowance: None,
        changed: None,
        note: None,
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}

pub(super) fn pattern_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.pattern_it";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let reading = view.reading();
    if let Some(k) = p.get("prism").and_then(Value::as_u64).map(|k| k as usize) {
        let repeat = reading
            .prism_repeats
            .iter()
            .find(|r| r.members.first() == Some(&k))
            .ok_or_else(|| bad(cmd, format!("prism {k} does not repeat: Reconstruct reads no row or ring of prisms alike starting with it")))?;
        let name = format!("Extrude from Scan {}", k + 1);
        let feature_name = str_(p, "feature")
            .filter(|f| !f.trim().is_empty())
            .map(str::to_owned)
            // Or as designs saved before 2026-12-11 named it.
            .or_else(|| {
                let old = format!("Extrude It {}", k + 1);
                s.doc.features.iter().rev().find(|f| f.name == name || f.name == old).map(|f| f.name.clone())
            })
            .ok_or_else(|| bad(cmd, format!("there is no `{name}`: extrude prism {k} first with Extrude from Scan")))?;
        let solid = built_body(s, &found.scan, p, cmd)?;
        let count = repeat.places;
        let feature = repeat_feature(s, cmd, &feature_name, count, &repeat.layout)?;
        return reply(ScanBuildResult {
            body: found.scan.clone(),
            sketch: None,
            feature,
            solid,
            operation: "pattern".into(),
            lines: 0,
            arcs: 0,
            tangents: 0,
            depth: None,
            count: Some(count),
            openings: None,
            skin: None,
            allowance: None,
            changed: None,
            note: None,
            fit: None,
            wheel: None,
            fallbacks: Vec::new(),
            param_warnings: Vec::new(),
        });
    }
    let index = match p.get("hole").and_then(Value::as_u64) {
        Some(k) => k as usize,
        None => {
            reading.holes.iter().position(|h| h.repeat.is_some()).ok_or_else(|| bad(cmd, "Reconstruct reads no row or ring of holes to pattern"))?
        }
    };
    let hole = reading
        .holes
        .get(index)
        .ok_or_else(|| bad(cmd, format!("there are {} holes: `hole` is 0 to {}", reading.holes.len(), reading.holes.len().saturating_sub(1))))?;
    let (count, layout) = hole.repeat.ok_or_else(|| bad(cmd, format!("hole {index} does not repeat: cut it with Cut Hole from Scan alone")))?;
    let feature_name = str_(p, "feature").filter(|f| !f.trim().is_empty()).map_or_else(|| last_cut_name(s, index), str::to_owned);
    if !s.doc.features.iter().any(|f| f.name == feature_name) {
        return Err(bad(cmd, format!("there is no `{feature_name}`: cut the hole first with Cut Hole from Scan")));
    }
    let solid = built_body(s, &found.scan, p, cmd)?;
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    let layout = parallel_to_the_bore(s, &solid, hole.mouth, hole.radius, layout, measures.form);
    let pattern = repeat_feature(s, cmd, &feature_name, count, &layout)?;
    reply(ScanBuildResult {
        body: found.scan.clone(),
        sketch: None,
        feature: pattern,
        solid,
        operation: "pattern".into(),
        lines: 0,
        arcs: 0,
        tangents: 0,
        depth: None,
        count: Some(count),
        openings: None,
        skin: None,
        allowance: None,
        changed: None,
        note: None,
        fit: None,
        wheel: None,
        fallbacks: Vec::new(),
        param_warnings: Vec::new(),
    })
}

/// A ring of holes turned about the axis of the bore cut for its first (the body's cylinder of
/// the hole's `radius` whose axis passes the hole's `mouth`, both within the scan's `tolerance`),
/// when that axis and the ring's read axis part by no more than the tolerance over the ring's
/// radius: a bolt circle's holes run parallel to its axis, and the ring's axis read from the
/// holes' places through noise is a few tenths of a degree off, which turned every copy that far
/// off square (the scan benchmark's flange at noise 0.1, its copies 0.35° to 0.49° off while
/// the hole they copy was square). Any other layout, or none such bore, as it is.
fn parallel_to_the_bore(s: &Session, solid: &str, mouth: Vec3, radius: f64, layout: Layout, tolerance: f64) -> Layout {
    let Layout::Circular { centre, axis, angle } = layout else { return layout };
    let state = s.model.state();
    let Some(body) = state.body(solid) else { return layout };
    let bore = body.body.record().faces.iter().find_map(|f| match &f.surface {
        solidcraft_kernel::api::record::brep::Surface::Cylinder { frame, radius: r } if (r - radius).abs() <= tolerance => {
            let [x, y, o] = [frame.x_axis, frame.y_axis, frame.origin].map(|a| Vec3::new(a[0], a[1], a[2]));
            let along = x.cross(y).normalized()?;
            let off = mouth - o;
            ((off - along * off.dot(along)).len() <= tolerance).then_some(along)
        }
        _ => None,
    });
    let Some(bore) = bore else { return layout };
    let bore = if bore.dot(axis) < 0.0 { -bore } else { bore };
    let out = mouth - centre;
    let reach = (out - axis * out.dot(axis)).len();
    if bore.cross(axis).len() * reach <= tolerance { Layout::Circular { centre, axis: bore, angle } } else { layout }
}

/// The way out of `prism`'s open end (along its direction, away from its end face) and how far its
/// outline's middle there runs on in `solid` before it leaves it, plus the `tolerance`: steps of the
/// tolerance, up to a quarter of the body's size. `None` when it does not leave it that soon.
fn out_of_body(s: &Session, solid: &str, prism: &reconstruct::Prism, tolerance: f64) -> Option<(Vec3, f64)> {
    use solidcraft_kernel::PointClass;
    let state = s.model.state();
    let body = &state.body(solid)?.body;
    let d = prism.direction.normalized()?;
    // The end with the face lies at the prism's origin; the open one at the other.
    let (toward, open) = if prism.low.abs() <= prism.high.abs() { (d, prism.high) } else { (-d, prism.low) };
    let at = prism.middle() + d * (open - 0.5 * (prism.low + prism.high));
    let step = tolerance.max(1e-3);
    let reach = 0.25 * body.size();
    let mut by = 0.0;
    while by <= reach {
        if body.classify_point(at + toward * by).ok()? == PointClass::Outside {
            return Some((toward, by + step));
        }
        by += step;
    }
    None
}

/// The bore of `solid` a hole read at `mouth` along `inward` with `radius` continues: a cylinder of
/// the body's within `tolerance` of that radius whose axis runs along `inward` (within the
/// tolerance over the radius) and passes within the tolerance of the mouth. Its axis' point and
/// direction (pointing along `inward`) and its radius.
fn on_bore(s: &Session, solid: &str, mouth: Vec3, inward: Vec3, radius: f64, tolerance: f64) -> Option<(Vec3, Vec3, f64)> {
    let state = s.model.state();
    let body = state.body(solid)?;
    body.body.record().faces.iter().find_map(|f| match &f.surface {
        solidcraft_kernel::api::record::brep::Surface::Cylinder { frame, radius: r } if (r - radius).abs() <= tolerance && *r > 0.0 => {
            let [x, y, o] = [frame.x_axis, frame.y_axis, frame.origin].map(|a| Vec3::new(a[0], a[1], a[2]));
            let along = x.cross(y).normalized()?;
            let along = if along.dot(inward) < 0.0 { -along } else { along };
            let off = mouth - o;
            (along.cross(inward).len() * r <= tolerance && (off - along * off.dot(along)).len() <= tolerance).then_some((o, along, *r))
        }
        _ => None,
    })
}

/// Feature `feature_name` repeated `count` times as `layout` lays them out.
fn repeat_feature(s: &mut Session, cmd: &str, feature_name: &str, count: usize, layout: &Layout) -> Result<Value> {
    Ok(match *layout {
        Layout::Circular { centre, axis, .. } => {
            run(s, "solid.pattern.circular", json!({"features": [feature_name], "axis": {"origin": at(centre), "dir": at(axis)}, "count": count}))?
        }
        Layout::Linear { step } => {
            let dir = step.normalized().ok_or_else(|| bad(cmd, "the row of holes has no step"))?;
            run(s, "solid.pattern.rectangular", json!({"features": [feature_name], "dir1": at(dir), "count1": count, "spacing1": step.len()}))?
        }
        Layout::Grid { step, across, columns, rows } => {
            let (one, two) = (
                step.normalized().ok_or_else(|| bad(cmd, "the grid has no step"))?,
                across.normalized().ok_or_else(|| bad(cmd, "the grid has no step"))?,
            );
            run(
                s,
                "solid.pattern.rectangular",
                json!({"features": [feature_name], "dir1": at(one), "count1": columns, "spacing1": step.len(), "dir2": at(two), "count2": rows, "spacing2": across.len()}),
            )?
        }
    })
}

/// Fillet All from Scan: the rounds along edges Reconstruct reads that no profile holds, each measured off the
/// scan at the edge of the built body it rounds (Fillet from Scan's measure, one edge at a time,
/// so one the scan shows sharp is set aside rather than refusing the rest). Edges running on
/// tangentially into each other (a prism's end, its outline of lines and arcs) are one chain, and
/// a round cannot stop part way along one, so each chain is filleted whole, at the radius measured
/// most often along it: one Fillet for each radius, all one undo step.
/// The point half way along a polyline by its length (a straight edge's line is its two ends,
/// and either end is where it meets the next edge).
fn halfway_along(line: &[Vec3]) -> Option<Vec3> {
    let total: f64 = line.windows(2).map(|w| w[0].dist(w[1])).sum();
    let mut left = 0.5 * total;
    for w in line.windows(2) {
        let step = w[0].dist(w[1]);
        if step >= left && step > 0.0 {
            return Some(w[0] + (w[1] - w[0]) * (left / step));
        }
        left -= step;
    }
    line.first().copied()
}

pub(super) fn fillet_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.fillet_it";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let rounds = view.reading().fillets.clone();
    let solid = built_body(s, &found.scan, p, cmd)?;
    // Nothing to fillet is no failure: the body stays as it is, and the steps after this one in a
    // batch still run.
    let nothing = |solid: String, set_aside: usize, note: String| {
        reply(ScanFilletItResult {
            body: found.scan.clone(),
            solid,
            fillets: Vec::new(),
            set_aside,
            features: Vec::new(),
            changed: Some(false),
            note: Some(note),
            fit: None,
            param_warnings: Vec::new(),
        })
    };
    if rounds.is_empty() {
        return nothing(solid, 0, "Reconstruct reads no round along an edge that its other steps leave sharp".into());
    }
    // The body's edges as Fillet from Scan reads them, for their tangent chains.
    let surface = {
        let state = s.model.state();
        let body = state.body(&solid).ok_or_else(|| bad(cmd, format!("no body `{solid}`")))?;
        body.body
            .mesh(&solidcraft_kernel::MeshTolerance::chord(super::fillet::CHORD))
            .map_err(|e| bad(cmd, format!("`{solid}` could not be meshed: {e}")))?
    };
    // Each chain (its edges), a point on it, and the radii measured along it.
    let mut chains: Vec<(Vec<usize>, [f64; 3], Vec<f64>)> = Vec::new();
    let mut set_aside = 0;
    for round in &rounds {
        let edge = at(round.edge);
        let Ok((_, _, edges, measured)) = super::fillet::measured(s, &json!({"body": solid, "scan": found.scan, "edges": [edge]}), cmd) else {
            set_aside += 1;
            continue;
        };
        let Some(&e) = edges.first() else { continue };
        // A point on the body's own edge: the one read off the scan's faces is where those faces
        // meet, which the body's edge may sit a little off, nearer another edge or farther than
        // Fillet's pick reaches (T-LESS 19: no edge there).
        let on_edge = surface.edges.get(e).and_then(|line| halfway_along(line)).map_or(edge, at);
        match chains.iter_mut().find(|c| c.0.contains(&e)) {
            // As measured: rounding to 0.5 mm (1.2 filleted at 1.0) was unasked (scan audit, rank 34).
            Some(chain) => chain.2.push(measured.fitted),
            None => chains.push((surface.tangent_chain(e, 2f64.to_radians()), on_edge, vec![measured.fitted])),
        }
    }
    if chains.is_empty() {
        let note = format!("none of the {} rounds Reconstruct reads fits the scan better than a sharp edge of `{solid}` there", rounds.len());
        return nothing(solid, rounds.len(), note);
    }
    // Each chain's radius, the middle of those measured along it; chains within 3 % (and 0.02 mm)
    // of each other are one radius, their mean to a hundredth of a millimetre, one Fillet. A chain
    // is picked edge by edge, as read on the sharp body, and filleted without following tangents:
    // once one radius is built, a chain followed from the next would run on through that round's
    // ends and round edges the scan shows sharp (two radii a corner, 0.79 mm too much).
    let mut each: Vec<(f64, Vec<[f64; 3]>)> = chains
        .iter()
        .filter_map(|(chain, edge, radii)| {
            let mut r = radii.clone();
            r.sort_by(f64::total_cmp);
            let mut picks: Vec<[f64; 3]> = chain.iter().filter_map(|i| surface.edges.get(*i).and_then(|line| halfway_along(line))).map(at).collect();
            if picks.is_empty() {
                picks.push(*edge);
            }
            r.get(r.len() / 2).map(|m| (*m, picks))
        })
        .collect();
    each.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut groups: Vec<Vec<(f64, Vec<[f64; 3]>)>> = Vec::new();
    for (r, edge) in each {
        match groups.last_mut() {
            Some(g) if g.first().is_some_and(|(first, _)| r - first <= (0.03 * first).max(0.02)) => g.push((r, edge)),
            _ => groups.push(vec![(r, edge)]),
        }
    }
    let by_radius: Vec<(f64, Vec<Vec<[f64; 3]>>)> = groups
        .into_iter()
        .map(|g| {
            let mean = g.iter().map(|(r, _)| r).sum::<f64>() / g.len().max(1) as f64;
            ((mean * 100.0).round() / 100.0, g.into_iter().map(|(_, e)| e).collect())
        })
        .collect();
    let suggested = |radius: f64| {
        let round = super::fillet::STEP.max((radius / super::fillet::STEP).round() * super::fillet::STEP);
        ((round - radius).abs() > 1e-9).then_some(round)
    };
    let run_fillet = super::super::find_command("solid.fillet").ok_or_else(|| EngineError::UnknownCommand("solid.fillet".into()))?;
    // A Fillet the kernel refuses is taken back, so the next is tried on the body as it was.
    let fillet = |s: &mut Session, radius: f64, edges: &[[f64; 3]]| -> Result<Value> {
        let before = s.doc.clone();
        let made = run_fillet
            .run_nested(s, &json!({"edges": edges, "radius": format!("{radius} mm"), "body": solid, "tangent_chain": false, "fit": "reduce"}));
        if made.is_err() {
            s.doc = before;
            s.refresh();
        }
        made
    };
    let (mut fillets, mut features, mut refused, mut first_refusal) = (Vec::new(), Vec::new(), 0, None);
    for (radius, chains) in by_radius {
        // All the chains of one radius as one Fillet; if the kernel refuses that, each alone.
        let edges: Vec<[f64; 3]> = chains.concat();
        let tries: Vec<Vec<[f64; 3]>> = match fillet(s, radius, &edges) {
            Ok(made) => {
                fillets.push(ScanFilleted { radius, edges: chains.len(), suggested: suggested(radius) });
                features.push(made);
                continue;
            }
            Err(_) if chains.len() > 1 => chains,
            Err(e) => {
                refused += 1;
                first_refusal.get_or_insert(e.to_string());
                continue;
            }
        };
        for one in tries {
            match fillet(s, radius, &one) {
                Ok(made) => {
                    fillets.push(ScanFilleted { radius, edges: 1, suggested: suggested(radius) });
                    features.push(made);
                }
                Err(e) => {
                    refused += 1;
                    first_refusal.get_or_insert(e.to_string());
                }
            }
        }
    }
    if fillets.is_empty() {
        return Err(bad(cmd, format!("the kernel could fillet none of the edges the scan shows round: {}", first_refusal.unwrap_or_default())));
    }
    reply(ScanFilletItResult {
        body: found.scan.clone(),
        solid,
        fillets,
        set_aside: set_aside + refused,
        features,
        changed: None,
        note: None,
        fit: None,
        param_warnings: Vec::new(),
    })
}

#[cfg(test)]
#[path = "scan_reconstruct_tests.rs"]
mod tests;

/// Chamfer All from Scan: the flat chamfers Reconstruct reads along edges no profile holds, cut on the built
/// body at the distance each one's two faces give, one Chamfer for each distance. A chamfer the
/// kernel refuses is taken back and the rest tried; it is set aside.
pub(super) fn chamfer_it(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "scan.chamfer_it";
    let view = view(s, p, cmd, false)?;
    let found = &view.found;
    let chamfers = view.reading().chamfers.clone();
    if chamfers.is_empty() {
        return Err(bad(cmd, "Reconstruct reads no chamfer along an edge that its other steps leave sharp"));
    }
    let solid = built_body(s, &found.scan, p, cmd)?;
    // Chamfers that read alike are one Chamfer of one distance, as drawn: each distance is taken
    // as designed (the roundest of a whole, a half and a tenth of a millimetre within a quarter
    // of the scan's tolerance, as a hole's sizes are), and those still within that reach of each
    // other share the least of them. Read to the micron instead, a scan's noise made every edge
    // of one chamfer its own feature, and the kernel refuses an edge once the edges it ends on
    // are cut.
    // The distances this step reads the scan by, each for its own question ([`View::shape_measures`]).
    let measures = view.shape_measures(s);
    let reach = solidcraft_scan::hole_form::SNAP_SHARE * measures.snap;
    let snap = |d: f64| solidcraft_scan::hole_form::snapped(d, reach);
    let mut read: Vec<((f64, f64), [f64; 3])> = chamfers.iter().map(|c| ((snap(c.distance), snap(c.distance2)), at(c.edge))).collect();
    read.sort_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)));
    let mut groups: Vec<((f64, f64), Vec<[f64; 3]>)> = Vec::new();
    for (distances, edge) in read {
        match groups.last_mut() {
            Some((kept, edges)) if distances.0 - kept.0 <= reach && (distances.1 - kept.1).abs() <= reach => edges.push(edge),
            _ => groups.push((distances, vec![edge])),
        }
    }
    let run_chamfer = super::super::find_command("solid.chamfer").ok_or_else(|| EngineError::UnknownCommand("solid.chamfer".into()))?;
    // A chamfer of two distances gives the first along the face that faces up most, and the second along the other
    // (a Chamfer's own order); a chamfer with even legs is one distance.
    let chamfer = |s: &mut Session, (distance, distance2): (f64, f64), edges: &[[f64; 3]]| -> Result<Value> {
        let before = s.doc.clone();
        let mut params = json!({"edges": edges, "distance": format!("{distance} mm"), "body": solid, "tangent_chain": false});
        if (distance - distance2).abs() > reach {
            params["distance2"] = json!(format!("{distance2} mm"));
        }
        let made = run_chamfer.run_nested(s, &params);
        if made.is_err() {
            s.doc = before;
            s.refresh();
        }
        made
    };
    let (mut done, mut features, mut refused, mut first_refusal) = (Vec::new(), Vec::new(), 0, None);
    for (distance, edges) in groups {
        // All the edges of one distance as one Chamfer; if the kernel refuses that, each alone.
        let tries: Vec<Vec<[f64; 3]>> = match chamfer(s, distance, &edges) {
            Ok(made) => {
                done.push(ScanChamfered {
                    distance: distance.0,
                    distance2: ((distance.1 - distance.0).abs() > reach).then_some(distance.1),
                    edges: edges.len(),
                });
                features.push(made);
                continue;
            }
            Err(_) if edges.len() > 1 => edges.iter().map(|e| vec![*e]).collect(),
            Err(e) => {
                refused += 1;
                first_refusal.get_or_insert(e.to_string());
                continue;
            }
        };
        for one in tries {
            match chamfer(s, distance, &one) {
                Ok(made) => {
                    done.push(ScanChamfered {
                        distance: distance.0,
                        distance2: ((distance.1 - distance.0).abs() > reach).then_some(distance.1),
                        edges: 1,
                    });
                    features.push(made);
                }
                Err(e) => {
                    refused += 1;
                    first_refusal.get_or_insert(e.to_string());
                }
            }
        }
    }
    if done.is_empty() {
        return Err(super::refusal::refused(
            cmd,
            "the kernel could chamfer none of the edges the scan shows cut",
            &first_refusal.unwrap_or_default(),
        ));
    }
    reply(ScanChamferItResult {
        body: found.scan.clone(),
        solid,
        chamfers: done,
        set_aside: refused,
        features,
        fit: None,
        param_warnings: Vec::new(),
    })
}

macro_rules! fitted {
    ($($name:ident => $step:ident),* $(,)?) => {
        $(fn $name(s: &mut Session, p: &Value) -> Result<Value> {
            super::step_fit::with_fit(s, p, concat!("scan.", stringify!($step)), $step)
        })*
    };
}

fitted!(
    fitted_extrude_it => extrude_it,
    fitted_revolve_it => revolve_it,
    fitted_cut_it => cut_it,
    fitted_cut_back_it => cut_back_it,
    fitted_hole_it => hole_it,
    fitted_loft_it => loft_it,
    fitted_stack_it => stack_it,
    fitted_pipe_it => pipe_it,
    fitted_tubes_it => tubes_it,
    fitted_coil_it => coil_it,
    fitted_thread_it => thread_it,
    fitted_pattern_it => pattern_it,
    fitted_fillet_it => fillet_it,
    fitted_chamfer_it => chamfer_it,
    fitted_shell_it => shell_it,
);

#[path = "scan_reconstruct_shapes.rs"]
mod shapes;
use shapes::{coil_it, loft_it, pipe_it, stack_it, thread_it, tubes_it};

#[path = "scan_reconstruct_tracks.rs"]
mod tracks;

#[path = "scan_reconstruct_cut_back.rs"]
mod cut_back;
use cut_back::cut_back_it;

#[path = "scan_reconstruct_rest.rs"]
mod rest;

#[path = "scan_reconstruct_anchor.rs"]
mod anchor;
