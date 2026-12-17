//! Contracts and result types for the commands in `cmd/scan_reconstruct.rs`: Find All and
//! Reconstruct.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Cut the whole scan into regions, each a plane, cylinder, sphere, cone or torus, or freeform,
/// and colour the scan by them in the viewport. A view and not an undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFindAllParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// false takes the colouring away. Default: true.
    #[serde(default)]
    pub show: Option<bool>,
    /// The least distance (mm) a shape may lie from the scan and still take it. Default: the
    /// scan's tolerance when one was set for it, else three times the scan's noise. Raise it for a
    /// scan that is smooth but off by more than its noise (a fused depth-camera scan).
    #[serde(default)]
    pub tolerance: Option<f64>,
    /// At most this many shapes in the reply, the largest (the shapes are read all the same, and
    /// keep their numbers). Default: every shape.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// A shape Find All found.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanShapeFound {
    /// Its number, from 0, as Reconstruct and its tools name it.
    pub index: usize,
    /// plane, cylinder, sphere, cone or torus.
    pub kind: String,
    /// The scan it covers: its area in mm² and its triangles.
    pub area: f64,
    pub triangles: usize,
    /// How far its triangles' corners lie from it: the root mean square, in mm.
    pub rms: f64,
    /// A plane's point, a cylinder's point on its axis, a sphere's or torus's centre, a cone's apex.
    pub point: [f64; 3],
    /// A point on the scan in the middle of the shape's region (the middle of its triangle nearest
    /// the region's middle): the one to give a tool's `point`, which `point` is not for a round
    /// shape (an axis, a centre or an apex lies off the scan).
    pub on_scan: [f64; 3],
    /// A plane's normal (out of the material), or a round's axis (a cone's toward its widening).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<[f64; 3]>,
    /// A cylinder's or sphere's radius, a torus's major radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// A torus's tube radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minor: Option<f64>,
    /// A cone's half-angle, in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub half_angle: Option<f64>,
    /// For a cylinder: whether it is a hole (the material round it) rather than a boss.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hole: Option<bool>,
}

/// What `scan.find_all` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFindAllResult {
    /// Whether the scan is coloured by its regions now.
    pub shown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The shapes, largest first.
    pub shapes: Vec<ScanShapeFound>,
    /// With `limit`: how many smaller shapes were left out of `shapes`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_shapes: usize,
    /// The freeform regions (no shape), and their area in mm².
    pub freeform: usize,
    pub freeform_area: f64,
    /// The share of the scan's area in shapes, 0–1.
    pub in_shapes: f64,
    /// The scan's noise and how close a shape had to lie, in mm.
    pub noise: f64,
    pub tolerance: f64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Read what the scan's shapes make: its prisms, a turned part, repeats and round holes, and
/// what to build first. Runs Find All when it has not run on this scan. Reads only.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanReconstructParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Read only the part of the scan selected (Select on Scan), as a part of its own: a boss,
    /// a turned feature or a hole of a part too busy to read whole. Default: false, the whole
    /// scan.
    #[serde(default)]
    pub selected: Option<bool>,
    /// Find All's least tolerance, as `scan.find_all` takes it (it reads again when it differs).
    #[serde(default)]
    pub tolerance: Option<f64>,
}

/// Reconstruct Selection: what the shapes make on the part of the scan selected, read as a part
/// of its own (Reconstruct with `selected`), and what to build. Reads only.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanReconstructSelectionParams {
    /// The mesh body. Default: the one selected on.
    #[serde(default)]
    pub body: Option<String>,
    /// Target solid body to propose cuts/holes/fillets against. Default: `<body Reconstructed>`.
    #[serde(default)]
    pub into: Option<String>,
    /// Read the selection as the plug that would fill it: a pocket the body has no room for,
    /// whose walls and floor face into the empty space, read as the prism of that space, and each
    /// prism proposed as a cut (`scan.extrude_it` with `plug` and `cut`). Default: false.
    #[serde(default)]
    pub plug: Option<bool>,
}

/// A prism Reconstruct reads.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanPrism {
    /// Its number, from 0, as `scan.extrude_it` takes it.
    pub index: usize,
    /// Along it (unit), and its middle, where its profile is sliced.
    pub direction: [f64; 3],
    pub middle: [f64; 3],
    /// How long it is, end to end, in mm.
    pub depth: f64,
    /// The shapes its sides are (by Find All's numbers), and its end planes.
    pub walls: Vec<usize>,
    pub ends: [usize; 2],
    /// Whether one end is no plane (a domed top): it is then as far as all its walls run.
    pub open: bool,
    /// How far its walls lean in from its low end to its high end, in degrees (a moulded part's
    /// draft): Extrude from Scan sketches it at its low end and extrudes it tapered. 0 for square walls.
    pub draft: f64,
    /// The walls that lean by another draft than `draft` (a drafted shell's cavity, its walls
    /// leaning the other way or square), and that draft in degrees: Extrude from Scan cuts each loop on
    /// them tapered by its own. Left out when every wall leans by `draft`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_walls: Option<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_draft: Option<f64>,
    /// When its outline repeats round its middle (a gear's teeth, a knob's lobes): how.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotational: Option<ScanRotational>,
}

/// How a prism's outline repeats round its middle.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanRotational {
    /// How many times it repeats in one turn: a gear's tooth count.
    pub order: usize,
    /// The middle it repeats about, in the design (on the prism's middle slice).
    pub centre: [f64; 3],
    /// Twice its largest and its least distance from the middle, in mm: a gear's tip and root
    /// diameters.
    pub tip_diameter: f64,
    pub root_diameter: f64,
    /// Were it a spur gear of standard proportions, its module: the tip diameter over the tooth
    /// count plus two.
    pub module: f64,
}

/// Walls of one thickness, open at an end (a moulded housing, a tray): the prisms are read off
/// the outside, and Shell from Scan hollows the body they make.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanShell {
    /// How thick the walls are, in mm.
    pub thickness: f64,
    /// The inner faces, set aside when the prisms are read, and the faces the shell leaves open
    /// (by Find All's numbers).
    pub inner: Vec<usize>,
    pub open: Vec<usize>,
}

/// The part read as turned.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanTurned {
    /// A point on the axis and its direction (unit).
    pub point: [f64; 3],
    pub direction: [f64; 3],
    /// The shapes about the axis (by Find All's numbers), and the share of the shapes' area they cover.
    pub faces: Vec<usize>,
    pub share: f64,
}

/// Faces repeated evenly round a turned part's axis.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanSpokes {
    pub count: usize,
    pub faces: Vec<usize>,
    /// The share of the shapes' area they cover.
    pub share: f64,
}

/// A round hole no profile holds, to cut.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanHole {
    /// Its number, from 0, as `scan.cut_it` and `scan.pattern_it` take it.
    pub index: usize,
    /// The shape it is (by Find All's number).
    pub shape: usize,
    pub radius: f64,
    pub diameter: f64,
    /// On its axis at its mouth and as far in as the scan has it, and how deep that is, in mm.
    pub mouth: [f64; 3],
    pub bottom: [f64; 3],
    pub depth: f64,
    /// For the first of a row or ring of holes alike: how many there are, and `linear`,
    /// `circular` or `grid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// How Hole from Scan drills it, when it is more than a round hole Cut Hole from Scan cuts: counterbore,
    /// countersink, drilled (blind, with its drill point or a flat bottom) or tapped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<ScanHoleForm>,
}

/// A hole as one Hole feature makes it, its sizes read as designed (a diameter within a share of
/// the scan's tolerance of a round size is that size).
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanHoleForm {
    /// counterbore, countersink, drilled or tapped.
    pub kind: String,
    /// The bore's diameter, in mm.
    pub diameter: f64,
    /// Through the part, or blind to `depth` (mm, from the mouth to where the bore's wall ends).
    pub through: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// A blind hole's drill point, its full angle in degrees (180: a flat bottom).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip_angle: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cb_diameter: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cb_depth: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cs_diameter: Option<f64>,
    /// The countersink's full angle, in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cs_angle: Option<f64>,
    /// The thread whose tap drill the bore is (ISO metric coarse).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// The shapes it is made of, by Find All's numbers.
    pub faces: Vec<usize>,
}

/// Shapes alike and evenly spaced.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanRepeat {
    /// The kind of shape, and the shapes (by Find All's numbers) in order along the layout.
    pub kind: String,
    pub members: Vec<usize>,
    /// How many places the layout has: the members' count, or more for a ring of holes that runs
    /// on across places the scanner never saw (the pattern fills them).
    #[serde(default)]
    pub places: usize,
    /// linear, circular or grid.
    pub layout: String,
    /// A linear repeat's step, a circular one's angle (degrees) and axis, a grid's two steps and
    /// its columns and rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centre: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub across: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<usize>,
}

/// What `scan.reconstruct` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanReconstructResult {
    pub body: String,
    /// How many shapes Find All found, and the share of the scan's area in them, 0–1.
    pub shapes: usize,
    pub in_shapes: f64,
    pub prisms: Vec<ScanPrism>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turned: Option<ScanTurned>,
    /// With no turned part: the axis round shapes still share when they cover a quarter of the
    /// shapes or more (a wheel's rim and hub, its spokes flat), to rebuild it about by hand (`note`
    /// says how).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partly_turned: Option<ScanTurned>,
    /// A turned part's faces repeated evenly round its axis (a wheel's spokes), left out of its
    /// profile: how many places, and the faces (by Find All's numbers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spokes: Option<ScanSpokes>,
    pub holes: Vec<ScanHole>,
    pub repeats: Vec<ScanRepeat>,
    /// The body Reconstruct builds, once Extrude from Scan or Revolve from Scan has made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<String>,
    /// Whether Stacked Extrudes from Scan can build the part as well: it turns about an axis (read
    /// as turned or partly), or it is a share in shapes with walls in planes. Scan to CAD builds it
    /// too where the route proposed falls short of the plan's target, and keeps the one that holds
    /// more of the scan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stack: bool,
    /// The next steps, as commands with their parameters, the body first: Revolve from Scan for a turned
    /// part, else Extrude from Scan for each prism, then Cut Hole from Scan and Pattern from Scan for the holes, and Fillet
    /// It last for the rounds no profile holds; Auto Surface when the whole scan gives none of them.
    pub proposals: Vec<Value>,
    /// The rounds along edges no profile holds, which Fillet All from Scan fillets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fillets: Vec<ScanEdgeRound>,
    /// The flat chamfers along edges no profile holds, which Chamfer All from Scan chamfers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chamfers: Vec<ScanEdgeChamfer>,
    /// Walls of one thickness open at an end, which Shell from Scan hollows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<ScanShell>,
    /// Prisms alike laid out evenly (a row of ribs, a ring of bosses): each the prisms' numbers,
    /// the first extruded and patterned by Pattern from Scan with `prism`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prism_repeats: Vec<ScanRepeat>,
    /// A coil spring, which Coil from Scan winds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coil: Option<ScanCoil>,
    /// A screw thread on a shank or in a bore, which Thread from Scan cuts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ScanThread>,
    /// A bar bent along a flat path, which Pipe from Scan sweeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipe: Option<ScanPipe>,
    /// Round tubes bent through space (a manifold's runners), longest first, which Tubes from Scan
    /// sweeps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tubes: Vec<ScanTube>,
    /// With nothing else read: the part as sections lofted, which Loft from Scan lofts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loft: Option<ScanLoft>,
    /// Said where the scan is mostly no shape, or nothing can be built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Extrude from Scan: a prism Reconstruct reads, built as an ordinary sketch of its profile (read off
/// its walls exactly as fitted, halfway along it) and an Extrude, symmetric to its depth. The
/// first body Reconstruct builds is new; each after joins it. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanExtrudeItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it (its numbers are that reading's). Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// Which of `scan.reconstruct`'s prisms, from 0. Default: the first.
    #[serde(default)]
    pub prism: Option<usize>,
    /// The body to join. Default: the body Reconstruct builds (`<scan> Reconstructed`), made new
    /// when there is none.
    #[serde(default)]
    pub into: Option<String>,
    /// A prism whose outline repeats round its middle (a gear's teeth, a knob's lobes;
    /// `scan.reconstruct`'s `rotational`) is built as its tip circle extruded, one gap cut through
    /// it and the cut patterned round (`count` in the reply; the pattern's count is a number in
    /// the design). False draws the whole outline in one sketch. Default: true.
    #[serde(default)]
    pub pattern: Option<bool>,
    /// With `selected`: the selection read as the plug that would fill it (as
    /// `scan.reconstruct_selection` with `plug` read it). Default: false.
    #[serde(default)]
    pub plug: Option<bool>,
    /// Cut the prism from the body Reconstruct builds (or `into`) instead of joining it: the
    /// pocket a plug reading shows. Default: false.
    #[serde(default)]
    pub cut: Option<bool>,
}

/// Revolve from Scan: the turned part Reconstruct reads, built as an ordinary sketch of its profile on a
/// plane through the axis (each face held to the axis) and a Revolve all the way round. Joins the
/// body Reconstruct builds, or makes it. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanRevolveItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it (its numbers are that reading's). Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// The body to join. Default: the body Reconstruct builds, made new when there is none.
    #[serde(default)]
    pub into: Option<String>,
    /// For a skin scanned from one side (the profile is open at both ends; `skin` in the reply
    /// says so): its wall thickness in mm. The profile is then revolved as a surface and thickened
    /// by this much away from the scanned side, instead of closed straight across into a solid.
    #[serde(default)]
    pub wall: Option<f64>,
    /// A wheel's spokes: `turned` (the web turned with the profile, the windows cut from it);
    /// `patterned` (one spoke lofted along its run through the scan's own sections and patterned
    /// round the axis: one feature to edit); `each` (every spoke lofted from its own sections: a
    /// cast wheel's spokes differ by a few tenths of a mm). Lofted spokes are kept only where the
    /// scan lies closer to them than to the turned web; `wheel.lofted` says. Default: the plan's
    /// `want` (editable: patterned; else each).
    #[serde(default)]
    pub spokes: Option<String>,
}

/// Cut Hole from Scan: a round hole Reconstruct reads, cut into the body it builds: a circle sketched square
/// to the hole outside its mouth and an Extrude cut as deep as the scan has the hole. One undo
/// step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanCutItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it (its numbers are that reading's). Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// Which of `scan.reconstruct`'s holes, from 0. Default: the first.
    #[serde(default)]
    pub hole: Option<usize>,
    /// The body to cut. Default: the body Reconstruct builds.
    #[serde(default)]
    pub into: Option<String>,
}

/// A coil spring as Reconstruct reads it.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanCoil {
    /// On the axis where the wire's centre starts, and the direction it climbs.
    pub base: [f64; 3],
    pub axis: [f64; 3],
    /// The coil's diameter (to the wire's centre) and the wire's, in mm.
    pub diameter: f64,
    pub wire: f64,
    /// The climb per turn (mm) and the turns.
    pub pitch: f64,
    pub turns: f64,
    /// A left-hand coil.
    pub clockwise: bool,
    /// The shapes it is read from, by Find All's numbers.
    pub faces: Vec<usize>,
}

/// A screw thread as Reconstruct reads it.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanThread {
    /// A point on its axis and the axis' direction.
    pub point: [f64; 3],
    pub axis: [f64; 3],
    /// The climb per turn, in mm.
    pub pitch: f64,
    /// right or left.
    pub hand: String,
    /// The diameters over the crests and at the roots, in mm.
    pub major: f64,
    pub minor: f64,
    /// How far along its axis the teeth run, in mm.
    pub length: f64,
    /// In a bore rather than on a shank.
    pub internal: bool,
    /// The ISO metric size it is (`M10x1.5`), when it is one: what Thread from Scan cuts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designation: Option<String>,
    /// The shapes its flanks are, by Find All's numbers.
    pub faces: Vec<usize>,
}

/// A bar bent along a flat path, as Reconstruct reads it.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanPipe {
    /// The bar's diameter, in mm.
    pub diameter: f64,
    /// How many lines and arcs the path is.
    pub lines: usize,
    pub arcs: usize,
    /// How long the path is, in mm.
    pub length: f64,
    /// The shapes it is read from, by Find All's numbers.
    pub faces: Vec<usize>,
}

/// A round tube bent through space.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanTube {
    /// The tube's diameter, in mm.
    pub diameter: f64,
    /// How long its path is, in mm, and where it starts and ends (on its axis).
    pub length: f64,
    pub start: [f64; 3],
    pub end: [f64; 3],
    /// How many bends and straight stretches it is read from.
    pub bends: usize,
    pub straights: usize,
    /// The shapes it is read from, by Find All's numbers.
    pub faces: Vec<usize>,
}

/// A part read as sections lofted.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanLoft {
    /// The direction it runs, and whether its ends are faces the scan has (flat ends).
    pub direction: [f64; 3],
    pub capped: bool,
    /// How many sections, and how long it is end to end, in mm.
    pub sections: usize,
    pub length: f64,
    /// Each section that is longer than it is thick, as a wing's or a blade's is described: a
    /// wing's chord, twist and thickness from root to tip.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stations: Vec<ScanLoftStation>,
}

/// One section of a lofted part, read as a wing's.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScanLoftStation {
    /// How far along the part from its first section, in mm.
    pub at: f64,
    /// The section's chord (its two points farthest apart), in mm, and the angle of its chord line
    /// about the part's direction, in degrees from the first station's.
    pub chord: f64,
    pub twist: f64,
    /// The most it measures across its chord, in mm and as a share of the chord, and where along
    /// the chord from the leading edge that is (0–1).
    pub thickness: f64,
    pub thickness_share: f64,
    pub thickest_at: f64,
    /// The most its middle lies off the chord line, as a share of the chord (0 for a section alike
    /// both sides).
    pub camber_share: f64,
    /// The leading edge, in the design.
    pub leading: [f64; 3],
    /// The NACA four-digit section it is, within the scan's tolerance, when it is one ("0015").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub naca: Option<String>,
}

/// Loft from Scan, Pipe from Scan or Coil from Scan: the part as sections lofted, as a bar swept along its path, or as
/// a coil, built as Reconstruct reads it. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanShapeItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it. Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// The body to join. Default: the body Reconstruct builds, made new when there is none.
    #[serde(default)]
    pub into: Option<String>,
}

/// Stacked Extrudes from Scan: the part as slabs off the scan's own sections, along its axis or a direction. One
/// undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanStackItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it. Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// The body to join. Default: the body Reconstruct builds, made new when there is none.
    #[serde(default)]
    pub into: Option<String>,
    /// The direction to stack along. Default: the axis Reconstruct reads; with none, whichever way
    /// the part's walls stand or its largest planes face reads it in fewest slabs.
    #[serde(default)]
    pub direction: Option<[f64; 3]>,
    /// Build one feature for each loop of the slices for as long as it lasts, where those loops
    /// hold the slices. Default: true; false builds slabs always.
    #[serde(default)]
    pub features: Option<bool>,
}

/// Reconstruct the Rest: what the body Reconstruct built leaves of the scan unexplained, read and
/// built piece by piece, each step that leaves the body further from the scan taken back. One undo
/// step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanRestParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Target solid body to build/join/cut into. Default: `<body Reconstructed>`, or the unique
    /// closed solid in `models` when `<body Reconstructed>` does not exist.
    #[serde(default)]
    pub into: Option<String>,
    /// Existing model bodies (solids and fitted faces/surfaces) to count as already modeled when
    /// deciding what geometry is missing, judging each step's fit, and reading the final verdict.
    /// Default when omitted (and `into` is omitted): selected non-mesh bodies, else `[solid]`.
    #[serde(default)]
    pub models: Option<Vec<String>>,
    /// How many pieces to read and build at most, 1 to 20. Default: 6.
    #[serde(default)]
    pub rounds: Option<u64>,
}

/// One piece Reconstruct the Rest read: which piece (0 the largest left), its area in mm², the
/// steps proposed for it and those kept.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanRestRound {
    pub piece: usize,
    pub area: f64,
    pub proposed: Vec<String>,
    pub kept: Vec<String>,
    /// Why nothing was proposed for it, when Reconstruct could not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The steps proposed for it and not kept, each with why: refused (the refusal), no closer
    /// (the fit's verdict, `same` or `worse`), or not tried (a cut where the model lacks material).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken_back: Vec<ScanRestTakenBack>,
}

/// A step Reconstruct the Rest proposed for a piece and did not keep, and why.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanRestTakenBack {
    pub command: String,
    pub why: String,
}

/// What Reconstruct the Rest did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanRestResult {
    /// The scan and the body built on it.
    pub body: String,
    pub solid: String,
    /// All model bodies counted together (solids and fitted faces) when more than one body is
    /// measured.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    pub rounds: Vec<ScanRestRound>,
    /// How many steps were kept in all, and why it stopped.
    pub kept: usize,
    pub stop: String,
    /// False when no step was kept: the body is as it was.
    pub changed: bool,
    /// With nothing kept, what was read and why nothing was built, in a sentence for the status
    /// line (a run that changes nothing is no failure, but it must say so).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Whether the body is done, as `scan.verdict` says it (absent when it could not be read).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Scan to CAD: the whole automatic route in one command, as the scripted benchmark runs it:
/// Survey's clean steps, Find All, Reconstruct and each step it proposes (a step that leaves the
/// body further from the scan, or is refused, taken back), six rounds of Reconstruct the Rest, then
/// the verdict. One undo step. An agent or a person starts from its result and its verdict.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanToCadParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The same as `body`.
    #[serde(default)]
    pub scan: Option<String>,
    /// Run the clean steps Survey names first (Repair, Remove Floating, the tolerance it
    /// suggests, and Denoise or Fill Holes when it names them). Default: true.
    #[serde(default)]
    pub clean: Option<bool>,
    /// The scan's tolerance in mm, set before Find All (instead of the one Survey suggests).
    #[serde(default)]
    pub tolerance: Option<f64>,
    /// Rounds of Reconstruct the Rest after the proposed steps, 0 to 20 (0: none). Default: 6.
    #[serde(default)]
    pub rest: Option<u64>,
    /// Whether a part the route builds nothing of is wrapped instead (Auto Surface). A model the
    /// route built is always the result, shown, whatever it holds; `next` points to the closest
    /// copy (`want: exact`) where it falls short. Default: true. False never wraps.
    #[serde(default)]
    pub second_try: Option<bool>,
    /// The kind of model wanted: editable (the route's features, whatever they hold of the scan:
    /// as `second_try: false`) | exact (the closest copy: the scan is wrapped as well, and the
    /// wrap kept unless the features hold as much; the other stays hidden beside it) | best (the
    /// features where the route builds any, else the wrap, as `second_try` says). Default:
    /// the plan's (`scan.plan {want}`), else best.
    #[serde(default)]
    pub want: Option<String>,
    /// Square the scan to the world first (Align to Own Axes) when nothing has placed it yet (no Move of
    /// it). Default: true; false builds the part where the scan lies.
    #[serde(default)]
    pub square: Option<bool>,
}

/// One step Scan to CAD ran: the command, whether it is in the design, and for a build step its
/// fit verdict and the share of the scan the body explains after it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanToCadStep {
    pub command: String,
    pub kept: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explained: Option<f64>,
    /// Why it was not kept: the step's error, "worse" or "changed nothing" (taken back).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// Something the scan shows that the model does not hold, or holds worse: one line of Scan to CAD's loss report.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ScanLoss {
    /// What kind of loss, as a fixed word: `nothing_built`, `step_refused`, `step_taken_back`, `set_aside`,
    /// `rest_step_not_kept`, `unexplained_piece`, `out_of_tolerance`, `not_on_the_scan`, `feature_failed`,
    /// `missing_feature`, `extra_material`, `coarse_tolerance`.
    pub code: String,
    /// `lost`: a feature the scan shows is not in the model. `degraded`: it is there, partly or off. `note`: a
    /// reading that may hide a loss, or a step taken back that may have been redundant.
    pub severity: String,
    /// Where: a step's target (`hole 2`, `prism 1`), a command, or `model`.
    pub subject: String,
    /// What happened, in words, with the sizes.
    pub message: String,
    /// The size of the place in mm², when the loss is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    /// A point at it, when the loss is a place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
}

/// Scan to CAD's second try: the scan wrapped because the route's own model held too little of
/// it, and which of the two is in the design.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanSecondTry {
    /// `wrap` (the wrap is in the design, the route's features taken out) or `route` (the
    /// route's model is, the wrap taken back).
    pub kept: String,
    /// What each holds: the least of the two shares within the tolerance, the scan of the model
    /// and the model of the scan (the route's 0 when it built none; the wrap's absent when the
    /// wrap was refused).
    pub route: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrap: Option<f64>,
    /// The route's body, where it built one, and the wrap's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrap_body: Option<String>,
    /// Why, in words.
    pub why: String,
}

/// What Scan to CAD did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanToCadResult {
    /// The scan, and the body built on it (absent when nothing could be built).
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solid: Option<String>,
    pub steps: Vec<ScanToCadStep>,
    /// How many build steps are in the design.
    pub kept: usize,
    /// Reconstruct the Rest's reply, when `rest` asked for rounds and there was a body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest: Option<serde_json::Value>,
    /// Whether the body is done, as `scan.verdict` says it (absent when there is no body).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<serde_json::Value>,
    /// The second try, when the route's own model fell short and the scan was wrapped too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second_try: Option<ScanSecondTry>,
    /// The faces the part mates by, as `scan.mating` reads them off the scan (its large flat faces
    /// with round holes in them, the holes sized), where the closest copy was asked for: a wrap
    /// holds them only as surface, so they are said as measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mating: Option<serde_json::Value>,
    /// What to do next, in words: why nothing was built, or that the verdict lists what is open.
    pub next: String,
    /// What the scan shows that the model does not hold, or holds worse, each with a code, a severity and where
    /// (absent when nothing was lost). Shown whatever the verdict says: a verdict reads against a target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<ScanLoss>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Hole from Scan: a hole Reconstruct reads as a Hole feature makes it (a counterbore, a countersink, a
/// blind hole's drill point or flat bottom, a tap drill), drilled into the body it builds with
/// Hole at its mouth, along its axis, with the sizes read as designed. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanHoleItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it (its numbers are that reading's). Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// Which of `scan.reconstruct`'s holes, from 0. Default: the first with a `form`.
    #[serde(default)]
    pub hole: Option<usize>,
    /// Drill a bore the size of a tap drill as a tapped hole (its thread listed on the feature).
    /// Default: true; false drills it plain at its diameter.
    #[serde(default)]
    pub thread: Option<bool>,
    /// The body to drill. Default: the body Reconstruct builds.
    #[serde(default)]
    pub into: Option<String>,
}

/// Pattern from Scan: the first of a row or ring of holes, once cut, repeated by a pattern of its cut
/// with the repeat's count and spacing. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanPatternItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it (its numbers are that reading's). Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// Which of `scan.reconstruct`'s holes, from 0: one that repeats. Default: the first that does.
    #[serde(default)]
    pub hole: Option<usize>,
    /// Or which of `scan.reconstruct`'s prisms, from 0: the first of a row or ring of prisms
    /// alike (its `prism_repeats`), whose extrusion is repeated.
    #[serde(default)]
    pub prism: Option<usize>,
    /// The cut to repeat. Default: the one Cut Hole from Scan made for that hole.
    #[serde(default)]
    pub feature: Option<String>,
    /// Target solid body. Default: `<body Reconstructed>`.
    #[serde(default)]
    pub into: Option<String>,
}

/// A round along an edge of the part that no profile Reconstruct sketches holds.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanEdgeRound {
    /// The shape it is, as Find All numbers them.
    pub face: usize,
    /// Its radius as fitted, in mm.
    pub radius: f64,
    /// A point on the sharp edge of the model it rounds, where Fillet All from Scan measures it.
    pub edge: [f64; 3],
}

/// Fillet All from Scan: the rounds along edges Reconstruct reads that no profile holds, each measured off
/// the scan at the edge of the built body it rounds, as Fillet from Scan measures, and the edges
/// where a round fits filleted at the radius measured: one Fillet for each radius. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanFilletItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it (its numbers are that reading's). Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// The body to fillet. Default: the body Reconstruct builds.
    #[serde(default)]
    pub into: Option<String>,
}

/// One radius Fillet All from Scan filleted at (as measured off the scan, to a hundredth of a millimetre), how
/// many edges, and the round size it is near (a multiple of 0.5 mm), offered and not used.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFilleted {
    pub radius: f64,
    pub edges: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested: Option<f64>,
}

/// What Fillet All from Scan returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFilletItResult {
    /// The scan, and the body filleted.
    pub body: String,
    pub solid: String,
    /// Each radius measured, with how many edges it filleted.
    pub fillets: Vec<ScanFilleted>,
    /// How many rounds were set aside: the scan shows the edge sharp there, or the body has no
    /// edge where the round is.
    pub set_aside: usize,
    /// The Fillet features made.
    pub features: Vec<Value>,
    /// `false` when no round the scan shows fits better than the body's sharp edge: the body is as
    /// it was, and `note` says why. Left out when a fillet was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How close the body is to the scan before and after the step (absent when it could not be
    /// measured).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<ScanStepFit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// How close a body is to the scan, read both ways on samples spread evenly over the scan's surface
/// and over the body's, each standing for its share of the area.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanFitSample {
    /// The share of the scan's surface within the scan's tolerance of the body's surface, and within
    /// the limit (five tolerances, at least 0.5 mm): the part of the scan the body explains.
    pub within: f64,
    pub explained: f64,
    /// The share of the body's surface farther than the limit from the scan: material, or a face,
    /// the scan does not have (a face the scanner did not see counts too).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<f64>,
    /// The share of the body's surface within the scan's tolerance of the scan: with `within`, the
    /// agreement of the two at one tolerance, read both ways.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_on: Option<f64>,
    /// Root mean square distance over the scan within reach of the body (mm), by area.
    pub rms: f64,
    /// The places on the scan read.
    pub points: usize,
    /// The body's volume (mm³, absent for a body that encloses none) and how many faces it has:
    /// what tells a step that changed the body from one that left it as it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<usize>,
}

/// How a Reconstruct step changed the fit of the body it builds to the scan.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanStepFit {
    /// The body measured, before the step (absent when the step made it) and after.
    pub solid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<ScanFitSample>,
    pub after: ScanFitSample,
    /// first (the step made the body), better, same or worse.
    pub verdict: String,
    /// Whether the step changed the body at all (its volume or its faces); absent when the step
    /// made it or that cannot be told. A step that reads `same` and changed nothing built nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    /// What to do about a step that made the fit worse, or changed nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Nest: a block with a pocket the scanned part seats in, from the prism Reconstruct reads: the
/// prism's outline sketched, offset outward by `clearance` (an offset the sketch keeps, so the
/// pocket follows the clearance) and cut into a block drawn round it. An ordinary solid: it
/// fillets, shells and takes pins. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanNestParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected. Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// Which of `scan.reconstruct`'s prisms, from 0. Default: the first.
    #[serde(default)]
    pub prism: Option<usize>,
    /// The gap left round the part and under it: a length in mm, or an expression (a parameter's
    /// name, so that changing the parameter rebuilds the nest). Default: 0.3 mm. The pocket follows
    /// it up to twice what it is built with: pieces of the outline that an offset that far would
    /// close to nothing (tight inside corners) are cut square, where the gap is the smaller by up
    /// to 0.42 of the corner's own round.
    #[serde(default)]
    #[schemars(with = "Option<Value>")]
    pub clearance: Option<Value>,
    /// How much more than the clearance the pocket is cut, round the part and under it, in mm,
    /// for scan standing proud of the prism fitted to it. Default: measured, the furthest the
    /// scan lies outside the outline offset or past the end it sits on (replied as `allowance`),
    /// so the least gap is the clearance and the usual gap that much more. 0: the clearance alone.
    #[serde(default)]
    pub allowance: Option<f64>,
    /// How much block is left round the part and under it, in mm. Default: 10.
    #[serde(default)]
    pub margin: Option<f64>,
    /// The share of the part's depth the pocket holds, above 0 to 1. Default: 0.5.
    #[serde(default)]
    pub deep: Option<f64>,
    /// Nest the turned part Reconstruct reads, lying on its side: its profile revolved, every
    /// face offset by the clearance, cut from a block. Default: true when Reconstruct reads a
    /// turned part and no prism.
    #[serde(default)]
    pub turned: Option<bool>,
}

/// Cut Back from Scan: where the body stands over a flat face of the scan (a slab the scan does not
/// have), the body cut back to that face over the piece of the scan selected. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanCutBackItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// The body to cut. Default: `<scan> Reconstructed`.
    #[serde(default)]
    pub into: Option<String>,
}

/// What Extrude from Scan, Revolve from Scan, Cut Hole from Scan, Cut Back from Scan and Pattern from Scan return.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanBuildResult {
    /// The scan.
    pub body: String,
    /// The sketch made (none for Pattern from Scan), and the feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<u64>,
    pub feature: Value,
    /// The body built, and how: new, join or cut.
    pub solid: String,
    pub operation: String,
    /// The profile's lines and arcs, and joins held tangent.
    pub lines: usize,
    pub arcs: usize,
    pub tangents: usize,
    /// The depth extruded or cut, in mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// How many places a pattern makes (for Revolve from Scan on a wheel: the openings cut between its
    /// spokes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// Revolve from Scan on a wheel: the openings between its spokes, cut and patterned round the axis,
    /// or why they were not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openings: Option<String>,
    /// Revolve from Scan on a profile open at both ends (one side of a skin): how it was built, the
    /// profile closed straight across into a solid or (`wall`) revolved as a surface and thickened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<String>,
    /// Nest: how far the scan stands proud of the outline the pocket is offset from or of the end
    /// it sits on, in mm, added to the clearance so the gap is the clearance there too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance: Option<f64>,
    /// Extrude from Scan joining a prism the body already holds: `false`, nothing built, and `note` says
    /// so (absent when the step built its feature).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How close the body is to the scan before and after the step (absent when it could not be
    /// measured).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<ScanStepFit>,
    /// Revolve from Scan on a wheel whose spokes were seen as the windows between them: which profile
    /// was built, each spoke's section tried, and what became of the windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wheel: Option<ScanWheelBuilt>,
    /// What the step fell back to, by name, each also said in `note` or `openings`; empty when it
    /// built what it set out to. `barrel_only_profile`: a wheel's profile is Find All's faces
    /// alone, its hub and spokes missing. `openings_taken_back`: a wheel's windows were cut and
    /// taken out again, the scan fitting worse with them. `slabs`: Stacked Extrudes from Scan built
    /// the part as slabs, a body for each run of slices, not a feature for each loop. `slabs_in_steps`: Stacked Extrudes from Scan built a slab
    /// a step for each slice, one straight slab standing past the scan's own slices.
    /// `lip_in_steps`: such a slab is at a turned part's end, a lip Revolve from Scan turns better.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// What Revolve from Scan built of a wheel ([`ScanBuildResult::wheel`]).
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanWheelBuilt {
    /// `spliced`: the hub and web from the scan's own section through a spoke, the barrel from
    /// its sections between the spokes; `section`: the section through a spoke alone, where the
    /// splice was refused;
    /// `barrel_only`: Find All's faces alone (no spoke's section closed, or `wall` was given).
    pub profile: String,
    /// The spoke whose section is the profile: its angle round the axis, in degrees, as
    /// `scan.section_sketch` takes `angle` with the wheel's axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoke_angle: Option<f64>,
    /// Each spoke's section tried, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spokes: Vec<ScanWheelSpoke>,
    /// The windows between the spokes: `kept` (cut and patterned), `taken_back` (cut, then taken
    /// out because the scan fitted worse with them), `not_cut` (`openings` says why) or `none`.
    pub openings: String,
    /// The share of the scan within its tolerance of the body before the windows were cut and
    /// with them cut (absent when none was cut or the body could not be measured).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_before: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_after: Option<f64>,
    /// The spokes lofted along their run, tried after the turned web (absent when not tried:
    /// `spokes: turned`, or the profile was not spliced).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lofted: Option<ScanWheelLofted>,
}

/// A wheel's spokes lofted along their run ([`ScanWheelBuilt::lofted`]).
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanWheelLofted {
    /// `patterned` (one spoke, patterned) or `each` (every spoke from its own sections).
    pub form: String,
    /// Whether the body is the one with lofted spokes: the scan lies closer to it than to the
    /// turned web with its windows.
    pub kept: bool,
    /// How many spokes were lofted, and the sections of each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<usize>,
    /// The share of the scan within its tolerance of the body with the turned web, and with the
    /// lofted spokes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_turned: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_lofted: Option<f64>,
    /// Why the lofted spokes were not built (the first step refused).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// One spoke's section tried for a wheel's profile.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanWheelSpoke {
    /// Its angle round the axis, in degrees, as `scan.section_sketch` takes `angle`.
    pub angle: f64,
    /// Why its section could not be turned into the wheel (absent when it was).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The share of the scan within its tolerance of what the section turned into (absent when
    /// it was refused or not measured).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<f64>,
}

#[cfg(test)]
#[path = "scan_reconstruct_tests.rs"]
mod tests;

/// A flat chamfer along an edge of the part that no profile Reconstruct sketches holds.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanEdgeChamfer {
    /// The shape it is, as Find All numbers them.
    pub face: usize,
    /// How far it cuts back along the face that faces up most of the two it joins, in mm (along each when they are
    /// even).
    pub distance: f64,
    /// How far it cuts back along the other face, in mm. Given only when the two legs differ; else `distance` is both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance2: Option<f64>,
    /// A point on the sharp edge of the model it cuts, where Chamfer All from Scan finds that edge.
    pub edge: [f64; 3],
}

/// Chamfer All from Scan: the flat chamfers along edges Reconstruct reads that no profile holds, cut at the
/// edge of the built body they cut, at the distance read off the scan's two faces: one Chamfer for
/// each distance. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanChamferItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it (its numbers are that reading's). Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// The body to chamfer. Default: the body Reconstruct builds.
    #[serde(default)]
    pub into: Option<String>,
}

/// Shell from Scan: the body Reconstruct builds hollowed to the thickness of the scan's walls, the faces
/// with no inner face behind them left open. One undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ScanShellItParams {
    /// The mesh body. Default: the selected mesh body, else the design's only one.
    #[serde(default)]
    pub body: Option<String>,
    /// Build from the reading of the part of the scan selected, as `scan.reconstruct` with
    /// `selected` gave it. Default: false, the whole scan's.
    #[serde(default)]
    pub selected: Option<bool>,
    /// The body to hollow. Default: the body Reconstruct builds.
    #[serde(default)]
    pub into: Option<String>,
}

/// One distance Chamfer All from Scan chamfered at, and how many edges.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanChamfered {
    /// Along the face that faces up most, in mm.
    pub distance: f64,
    /// Along the other face, in mm. Given only for a chamfer whose legs differ; else `distance` is both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance2: Option<f64>,
    pub edges: usize,
}

/// What Chamfer All from Scan returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanChamferItResult {
    /// The scan, and the body chamfered.
    pub body: String,
    pub solid: String,
    /// Each distance read, with how many edges it chamfered.
    pub chamfers: Vec<ScanChamfered>,
    /// How many chamfers were set aside: the kernel refused the edge.
    pub set_aside: usize,
    /// The Chamfer features made.
    pub features: Vec<Value>,
    /// How close the body is to the scan before and after the step (absent when it could not be
    /// measured).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<ScanStepFit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
