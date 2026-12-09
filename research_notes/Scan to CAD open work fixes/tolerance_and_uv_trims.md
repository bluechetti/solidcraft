# The builders' tolerance on every reconstruction route (A), and Fit Surface's `trim_in_uv` as a default (B)

Read on `scan-gaps` at 416cc3578f, 2026-12-08. Code and git history only: nothing was built or run.
Repo sources are given as `path:line` links relative to the repository root. No GPL/LGPL/AGPL code and
no commercial CAD internals were opened. Where a literature claim could not be re-opened in this
session it is marked "recalled, not re-verified" and kept out of Cited Findings.

Reading aid, the four tolerances the code has today (all mm):

| Name | Where | Value |
|---|---|---|
| **judged tolerance** τ (`scan.tolerance`) | `crates/engine/src/cmd/scan_tolerance.rs` `resolved` | kept value; else 3 × noise rounded up to 0.01, never under 0.1, never "coarse" (≥ 2.5 % of size); else 0.1 |
| **Find All's tolerance** (`outcome.tolerance`) | `crates/scan/src/segment.rs:679-680, 918` | max(2.5 × noise, 0.001 × size, `least_tolerance`, 0.4 × edge on a coarse mesh) |
| **cut tolerance** (Section to Sketch) | `crates/engine/src/cmd/scan_section.rs:65-83` | kept τ (if set) max noise-tolerance; noise-tolerance = clamp(3 × cut noise, ≥ 0.1, ≤ 1 % of cut size) |
| **Fit's own** (`fit::tolerance`) | `crates/scan/src/fit.rs:197-199` | 0.0015 × extent (Fit Surface's `within` when none is given) |

---

## A1. How does Stack It take and use the tolerance? (trace of `scan.tolerance` from the command to the builders)

### Takeaway
Stack It reads the scan through one struct, `budget::Measures {form, step, speck, snap, guard}`, built in `View::measures` from four inputs (Find All's tolerance, noise, the judged tolerance, the typical triangle edge). But only **two of the five** questions are switched to "their own" source today (`guard` from the judged tolerance, `speck` from the triangles); `form`, `step` and `snap` still come from Find All's tolerance. "Stack It has it" is therefore true for guards and specks, not yet for the fit of its outlines.

### Cited Findings
- The judged tolerance is resolved in one place: kept in the design per scan; else three times the scan's noise (rounded up to 0.01 mm, never under `DEFAULT_MM` = 0.1, and replaced by the default when it would be "coarse", i.e. ≥ 2.5 % of the part's size); else the default. — [crates/engine/src/cmd/scan_tolerance.rs:66-99, 109-112](crates/engine/src/cmd/scan_tolerance.rs), [crates/scan/src/verdict.rs:52-57](crates/scan/src/verdict.rs), [crates/doc/src/scan_tolerance.rs:11](crates/doc/src/scan_tolerance.rs)
- Find All's tolerance is a different number: `max(noise_multiple × noise, form_share × size, least_tolerance, 1e-9)` with `noise_multiple` 2.5 and `form_share` 0.001, raised to 0.4 × edge when triangles are longer than 1 % of the size. `least_tolerance` is the kept `scan.tolerance` when one is set, else 0. — [crates/scan/src/segment.rs:52-67, 668-681, 918](crates/scan/src/segment.rs), [crates/engine/src/cmd/scan_reconstruct.rs:368-372](crates/engine/src/cmd/scan_reconstruct.rs)
- The recorded reason for the split: "Find All's tolerance answered all of them: on a rim 745 mm across it was 0.745 mm (a thousandth of the size), so the rim was sliced every 1.5 mm, lost every profile under 55 mm² and was guarded at 1.5 mm, then judged at 0.2 mm. Nothing a builder did could meet a tolerance it never saw." — [crates/scan/src/budget.rs:40-44](crates/scan/src/budget.rs)
- `Measures::of(Scanned{find_all, noise, tolerance, edge}, Own{..})` derives, when a question is switched on: `form = max(2.5 × noise, tolerance)`; `step = 0.5 × edge`; `speck = min(5 × edge, 10 × find_all)`; `snap = tolerance`; `guard = tolerance`. Switched off, each is `Measures::one(find_all)`: form = step = snap = guard = find_all, speck = 10 × find_all. — [crates/scan/src/budget.rs:62-110](crates/scan/src/budget.rs)
- The switch in force: `const OWN = Own { form: false, step: false, speck: true, snap: false, guard: true }`; the env var `SOLIDCRAFT_SCAN_OWN` (a list of `form, step, speck, snap, guard`) turns more on "while they are switched one at a time". — [crates/engine/src/cmd/scan_reconstruct.rs:216-235](crates/engine/src/cmd/scan_reconstruct.rs)
- `View::measures` is the only constructor on the engine side: `find_all: outcome.tolerance, noise: outcome.noise, tolerance: tolerance::of(s, scan), edge: remesh::typical_edge(scan)`. — [crates/engine/src/cmd/scan_reconstruct.rs:247-257](crates/engine/src/cmd/scan_reconstruct.rs)
- Callers of `view.measures`: Stack It ([crates/engine/src/cmd/scan_reconstruct_shapes.rs:155-156, 187-211, 245](crates/engine/src/cmd/scan_reconstruct_shapes.rs)) and Revolve It's hub holes ([crates/engine/src/cmd/scan_reconstruct.rs:2301-2302](crates/engine/src/cmd/scan_reconstruct.rs)). No other builder calls it.
- What scales with what inside Stack It (as read):

  | Guard | Source | Where |
  |---|---|---|
  | slices alike / a lean is a line within … | `form` | [crates/scan/src/stack.rs:243-256, 293, 335, 386](crates/scan/src/stack.rs) |
  | slice count: `length / (2 × step)`, clamped 8..240; refuse if `length ≤ 4 × step` | `step` (+ fixed counts) | [crates/scan/src/stack.rs:122-129, 270-274](crates/scan/src/stack.rs) |
  | least loop length / least profile area | `speck`, `speck²` | [crates/scan/src/stack.rs:276](crates/scan/src/stack.rs), [crates/scan/src/tracks.rs:336, 411](crates/scan/src/tracks.rs), [crates/engine/src/cmd/scan_reconstruct_shapes.rs:319, 534](crates/engine/src/cmd/scan_reconstruct_shapes.rs) |
  | a slab's end found by halving between slices down to … | `guard` | [crates/scan/src/stack.rs:350-351](crates/scan/src/stack.rs) |
  | a built slab may stand `WITHIN_SLICES` (2) × … past the scan's own slice box | `guard` | [crates/engine/src/cmd/scan_reconstruct_shapes.rs:441, 291, 579, 636](crates/engine/src/cmd/scan_reconstruct_shapes.rs) |
  | loop tracking: jump ≤ `MOST_SLOPE × step + 2 × form`; "still the same loop" within `form`, sides even within `max(3 × form, 0.5 × out)` | `form`, `step` | [crates/scan/src/tracks.rs:154-162, 337](crates/scan/src/tracks.rs) |
  | a track's straight middle fitted within 0.25 × form, then 0.5 × form | `form` | [crates/scan/src/tracks.rs:473](crates/scan/src/tracks.rs) |
  | end rounds read within `form` | `form` | [crates/scan/src/tracks.rs:258-265, 485](crates/scan/src/tracks.rs) |
  | outline fitted (`section::fitted` → `chain`) within … | `form` | [crates/engine/src/cmd/scan_reconstruct_tracks.rs:123-127, 194](crates/engine/src/cmd/scan_reconstruct_tracks.rs) |
  | a wall leaning less than … end to end is built square | `form` | [crates/engine/src/cmd/scan_reconstruct_tracks.rs:131](crates/engine/src/cmd/scan_reconstruct_tracks.rs) |
  | hub holes "alike": reach within `max(2 × form, 1 % of reach)`, ends within 1.5 × step | `form`, `step` | [crates/engine/src/cmd/scan_reconstruct_tracks.rs:500, 523-525](crates/engine/src/cmd/scan_reconstruct_tracks.rs) |

- Fixed numbers left in Stack It's own builder: `MOST_ROUND` 0.45 of wall height; "the track's own loop" within `0.1 × √area`; fillet radius and draft rounded to 0.01 (mm, °); `ALIKE_AREA` 0.1, `EVEN_STEP` 0.1, `HUB_SLICES` 60; a group is kept if `within` falls by no more than `0.002` (a literal, the same value as `WITHIN_STEP` in `scan_reconstruct.rs:2491`). — [crates/engine/src/cmd/scan_reconstruct_tracks.rs:31, 53, 131, 392, 462-468, 588](crates/engine/src/cmd/scan_reconstruct_tracks.rs)
- The verdict side has its own, separate type `Budget { tolerance }`: explained = max(0.5 mm, 5 τ), reach = 4 × explained, mesh chord = 0.1 τ, probe = 0.25 τ, feature = 5 edges wide, 2 rings. Commit d672a3e5ff introduced it; 83bc4b354d switched Stack It's guards and specks ("Guards and the smallest thing built no longer come from Find All's tolerance"). — [crates/scan/src/budget.rs:10-27, 118-150](crates/scan/src/budget.rs), `git show -s 83bc4b354d d672a3e5ff`

### Inferences
- With `OWN.form = false`, Stack It's outlines on the rim are still fitted at 0.745 mm (Find All's) while judged at 0.2 mm; with a kept `scan.tolerance` Find All's is ≥ the kept value, never below. So item 3 ("the other routes") should include finishing Stack It's own switch: `form`, `step`, `snap`.
- `form = max(2.5 σ, τ)` allows a *systematic* outline error of a whole τ wherever τ > 2.5 σ. Since snapping (0.25 τ), meshing for measurement (0.1 τ) and joints are added on top, a part fitted "within form" can fail a verdict judged at τ. See A3 for the split.
- Three different noise multiples exist for the same idea ("a faithful fit reads as on the scan"): 2.5 (`segment` `noise_multiple`, `budget::FORM_NOISE`), 3.0 (`scan_tolerance::for_noise`, `scan_section::NOISE_TIMES`, `fit::NOISE_MULTIPLE`). The default judged tolerance (3 σ) is therefore always above the form band (2.5 σ) and `form` collapses to τ whenever τ comes from noise.

### Gaps
- `SOLIDCRAFT_SCAN_OWN` results (what `form`/`step`/`snap` do to `rim-whole` and `bracket-editable` when switched on) are not recorded in the repo; `~/Projects/scan-audit/` is not on this Mac. Whether they were tried and regressed is unknown.
- `remesh::typical_edge` and `survey::noise` were not read: how robust σ and h are on point-cloud-derived or CAD meshes is not verified here (the `speck` cap at `10 × find_all` exists because `edge` is meaningless on CAD meshes: [budget.rs:104-106](crates/scan/src/budget.rs)).

---

## A2. Audit: every fixed number in the other routes that should follow the tolerance, the noise or the size

### Takeaway
The other routes do not use `Measures` at all. `scan_reconstruct.rs` and `reconstruct.rs`/`profile.rs` read `view.outcome().tolerance` / `outcome.tolerance` (Find All's: on a large clean part a thousandth of its size, not the judged tolerance) at ~40 sites, plus a second family of guards that are fixed shares of the part's size (0.2 % to 5 %) and a third of fixed angles applied whatever the length. `chain.rs` is already purely tolerance-driven but takes one number for two questions and does not re-check its output. `scan_section.rs` has its own noise-derived tolerance with an absolute 0.1 mm floor and never asks `Measures`.

### Cited Findings

**`crates/engine/src/cmd/scan_reconstruct.rs` (Extrude It, Cut It, Hole It, Revolve It, Nest, Shell It, Pattern It)**

| Line | Number | Guards | Class | Should be |
|---|---|---|---|---|
| [781](crates/engine/src/cmd/scan_reconstruct.rs) | `profile::rotational(.., outcome.tolerance)` | an outline repeats round its middle | Find All's tol. | `form` |
| [1547](crates/engine/src/cmd/scan_reconstruct.rs) | `snap_to_body(.., outcome.tolerance, ..)` | profile corners put on the body | Find All's | `snap` (a share of τ) |
| [1552, 1891, 2023, 2338, 2993, 3301, 3714](crates/engine/src/cmd/scan_reconstruct.rs) | `SNAP_SHARE (0.25) × outcome.tolerance` | sizes read "as designed" (rounded) | Find All's | `0.25 × snap`, snap from τ. On the rim this rounds within 0.19 mm, almost the whole judged 0.2 |
| [1217-1221](crates/engine/src/cmd/scan_reconstruct.rs) | `alike = round / SNAP_SHARE` | mirror halves alike | Find All's (via round) | `form` |
| [1559, 3458-3468](crates/engine/src/cmd/scan_reconstruct.rs) | `out_of_body(.., tolerance)`; `step = tolerance.max(1e-3)`; `reach = 0.25 × body.size()` | probing how far an open prism runs out of the body | Find All's; 1e-3 mm absolute; size share | `Budget::probe()` (0.25 τ) as Cut Back already uses; reach from the prism's own depth |
| [1595, 1769](crates/engine/src/cmd/scan_reconstruct.rs) | `skin = area × outcome.tolerance` | a join adding less than a skin is "already held" | Find All's | `guard` (τ) |
| [1641](crates/engine/src/cmd/scan_reconstruct.rs) | `through = depth + 8 × outcome.tolerance` | cut-through overshoot | Find All's, ×8 | `guard`-multiple, named constant |
| [1734, 3321](crates/engine/src/cmd/scan_reconstruct.rs) | `anchor_prism / anchor_cut(.., tolerance)`, `2 × margin + tolerance` | dimensions anchored to body faces | Find All's | `snap` |
| [1873](crates/engine/src/cmd/scan_reconstruct.rs) | `max(NEST_ASTRAY 0.01 × size, 4 × tolerance)` | Nest: wall scan astray | size share + Find All's | noise-based (k σ) with a `guard` floor |
| [2931](crates/engine/src/cmd/scan_reconstruct.rs) | `tolerance = max(0.004 × size, 0.05)` then `chain(.., tolerance)`; `through … + 2 × tolerance` (2939-2940) | a wheel window's outline fit and its cut depth | **hidden modelling decision**: size share with an absolute 0.05 mm floor, ignores τ and σ | `form` (and the same share the wheel's profile gets, `WHEEL_FIT_SHARE`) |
| [2427, 2649, 2787](crates/engine/src/cmd/scan_reconstruct.rs) | `WHEEL_FIT_SHARE 0.5 × tolerance::of` | wheel profile fit | **judged τ, correct source** | keep; name it in the budget |
| [2635, 2705-2712](crates/engine/src/cmd/scan_reconstruct.rs) | `SPOKE_FIT_SHARE 0.25 × τ` (up to 1 × τ "loose") | spoke section spline fit | judged τ | keep; name it |
| [2491](crates/engine/src/cmd/scan_reconstruct.rs) | `WITHIN_STEP 0.002` | "no fall" in the share within | dimensionless, measurement repeatability | keep; one constant (also literal at `scan_reconstruct_tracks.rs:588`) |
| [2487](crates/engine/src/cmd/scan_reconstruct.rs) | `TURNED_WEB_HOLDS 0.9` | verdict target reused | policy | read the verdict's target, not a copy |
| [1456](crates/engine/src/cmd/scan_reconstruct.rs) | `PROFILE_PAST_SCAN 0.05` of the box diagonal | profile refused as misread | size share (sanity) | fine as a gross-error check; not a tolerance |
| [3246-3252, 3272-3283, 3403, 3435-3452, 3482-3491](crates/engine/src/cmd/scan_reconstruct.rs) | `square_to_entry`, `on_bore`, `parallel_to_the_bore`, `entry_on_body(.. + tolerance)` | a hole snapped square to its face / onto an existing bore; `angle × length ≤ tolerance` | Find All's, but the *form* is right (angle × reach ≤ distance) | `snap` |
| [3308](crates/engine/src/cmd/scan_reconstruct.rs) | `skin = 2 × outcome.tolerance` | near-through hole made through | Find All's | `2 × guard` — changes model (blind → through): reported value needed |
| [370](crates/engine/src/cmd/scan_reconstruct.rs) | `t < 1e6` | parameter sanity | safe | — |
| [759-763, 963](crates/engine/src/cmd/scan_reconstruct.rs) | `STACK_IN_SHAPES 0.3`, `STACK_PLANE_SHARE 0.1`, `FREEFORM_HELD 0.1` | route choice | dimensionless shares | policy, not tolerance |

**`crates/scan/src/profile.rs`**

| Line | Number | Guards | Class | Should be |
|---|---|---|---|---|
| [1920](crates/scan/src/profile.rs) | `reach = 0.005 × size` | how far a cut point may be from a wall / a crossing from a gap (passed to `outline_of`, `prism_outlines_sided`) | **size share** (3.7 mm on the rim; 0.1 mm on a 20 mm part) | `max(k σ, form)`, plus edge `h` where it bridges gaps in the cut |
| [1923, 1956](crates/scan/src/profile.rs) | `tolerance = outcome.tolerance` → `Fill{tolerance}` | gap fill between walls fitted by `chain` | Find All's | `form` |
| [1926, 1944](crates/scan/src/profile.rs) | `level_reach = max(4 × tol, reach) + …`; `step > 4 × tol` | other-level slices | Find All's + size | `form`, `step` |
| [2127](crates/scan/src/profile.rs) | `n.y ≤ 0.01 × size` | a turned profile's point "at the axis" | size share | `max(snap, k σ)`; on-axis is a modelling decision that closes the profile |
| [2181](crates/scan/src/profile.rs) | `turned_outline(.., 0.05 × size)` | meetings of turned faces | size share (5 %) | gap-bridging reach; should be bounded by neighbouring feature size, report when used |
| [2187, 2222](crates/scan/src/profile.rs) | `turned_sliced(.., 0.005 × size, outcome.tolerance, ..)` | sliced turned profile | size + Find All's | `form`/`step` |
| [2200](crates/scan/src/profile.rs) | `explained_share(.., max(outcome.tolerance, 0.005 × size))` | choosing between two profiles by share explained | Find All's max size share | **the judged τ** (it is a mini-verdict; judged at 3.7 mm on the rim today) |
| [2293-2295, 2379](crates/scan/src/profile.rs) | `cell = max(0.5 × tol, size / 1500, 1e-6)` | median section grid | tol + size cap + absolute | `max(0.5 × form, h)`; cap is a cost guard — say so in the reply when it binds |
| [2432, 2442](crates/scan/src/profile.rs) | simplify at `0.75 × cell`; `near = max(tol, 1.5 × cell, min(reach, 2 × tol))` | median section corners | derived | keep, from `form` |
| [2043, 2668](crates/scan/src/profile.rs) | `SLIVER_SHARE 0.002` of size | a profile line shorter is a sliver, dropped | **size share; hidden modelling decision** (1.5 mm on the rim) | `speck` (feature width from the triangles) — the same question Stack It answers with `speck` |
| [2091-2093](crates/scan/src/profile.rs) | `SMALL_FACE_SHARE 0.03`, `MOST_DROPPED 3` | small turned faces left out | area share | `speck_area`; report what was dropped |
| [376](crates/scan/src/profile.rs) | `clear > 4 × tolerance` | a corner rounded "as the rest" | tol multiple | `form` |
| [499, 562](crates/scan/src/profile.rs) | `within = max(tol, REPEATS_WITHIN 0.1 × rise)` | rotational repeat | tol + shape share | `form` |
| [860, 905, 913](crates/scan/src/profile.rs) | `2 × tol`, `4 × tol`, `max(0.1 × tip, 8 × tol)` | repeated tooth outline | tol multiples | `form`; name the multiples |
| [1179, 1205, 1234](crates/scan/src/profile.rs) | `2 × gap + 4 × reach`; `max(4 × tol, reach)`; `2 × tol` | crossings and fills | mixed | from `form` and `h` |
| [155](crates/scan/src/profile.rs) | `SNAP_SQUARE 0.0087 rad` (0.5°) | lines made square/parallel to the largest wall | **fixed angle whatever the length: hidden modelling decision** (a 100 mm side moves 0.87 mm) | angle allowed = `atan(snap / length)`, as `scan_section.rs:220-243` already does for level lines |
| [157, 327](crates/scan/src/profile.rs) | `SAME_ROUND 0.015`, `ROUNDS_ALIKE 0.02` (shares of radius) | radii made equal | relative | allowed if `ΔR × (1 − cos(sweep/2))` … i.e. the moved arc stays within `snap`; else keep measured |
| [72, 75, 77, 410](crates/scan/src/profile.rs) | `ALONG 0.174`, `CROSSING 0.035`, `TOUCHING 0.05 × r`, `RUNS_ALONG` | classification angles | recognition thresholds | fine as recognition; `TOUCHING` should be a distance (`form`) not 5 % of r |
| [1423](crates/scan/src/profile.rs) | `ABOUT 1e-3 rad` | a face "about" the axis | fixed angle | angle × face reach ≤ `form` |
| [221-222, 434, 520, 543, 940, 1301, 1322, 1330, 1406, 1596, 1603](crates/scan/src/profile.rs) | `1e-9 … 1e-18` | zero determinants, coincident points, empty weights | **safe numerics** | leave (ideally relative to extent) |
| [1237, 1248, 1801, 2215](crates/scan/src/profile.rs) | `1e-9` mm point coincidence | "same point" | safe numerics | leave |

**`crates/scan/src/chain.rs`** (every public function takes `tolerance`; no size shares)

| Line | Number | Guards | Class | Note |
|---|---|---|---|---|
| [127, 234](crates/scan/src/chain.rs) | back-tracking slack `3 × tolerance` (line), `3 × tol / r` (arc) | points in order along the fit | tol multiple | this is a *noise* question: `3 σ` along-track, not τ |
| [185](crates/scan/src/chain.rs) | `radius < 1000 × max(extent, tolerance)` | a circle is a circle | relative | fine |
| [198, 207-215](crates/scan/src/chain.rs) | `ARC_SAGITTAS 1.5`, `MOST_RADIUS_CHORDS 50` | arc vs line | derived (line holds an arc up to 1.5 tol of bend) | principled, documented |
| [255-258](crates/scan/src/chain.rs) | `widest² > 8 × r × tol` | points dense enough to show the arc | derived (chord sagitta c²/8r) | principled |
| [268-277](crates/scan/src/chain.rs) | chords `> 2 × tol`, `ARC_TURN 45°` | a corner in an arc | tol + fixed angle | fine |
| [341, 349, 479](crates/scan/src/chain.rs) | `TOUCHING 0.25`, `0.5°`, `1°` | joint type | fixed angles | recognition |
| [388, 411-413](crates/scan/src/chain.rs) | `TANGENT_RESIZE 2.0`; tangent circle kept if all points within `tolerance` | tangent rounds | tol | good pattern: "keep the ideal only where it fits" |
| [665, 669](crates/scan/src/chain.rs) | `1e-6` mm | duplicate points | absolute, safe for mm-scale parts | fine (polyline uses `tolerance` at 579-583, an inconsistency) |
| [682](crates/scan/src/chain.rs) | `|area − π r²| ≤ 2 × τ × 2πr` | whole circle | derived | fine |
| [728-733](crates/scan/src/chain.rs) | joint search `near = max(chord, 4 × tol) / 2` | where two fits meet | tol | — |
| [545-567, 726-739](crates/scan/src/chain.rs) | **no check after the joints move**: `joint()` moves ends, `piece()` re-centres the arc on the chord's bisector and sets `radius = center.dist(from)` | the output chain | **missing guard** | the emitted pieces are never re-measured against the points; the spans were within tolerance, the pieces are not proven to be |
| [289-290](crates/scan/src/chain.rs) | acceptance: max point-to-fit distance `≤ tolerance` | span fit | one number for noise and form | see A3: split into inlier band (σ) and form allowance (share of τ) |

**`crates/engine/src/cmd/scan_section.rs`**

| Line | Number | Guards | Class | Should be |
|---|---|---|---|---|
| [26](crates/engine/src/cmd/scan_section.rs) | `TOLERANCE 0.1` mm | least default cut tolerance | **absolute mm** (same value as `DEFAULT_MM`, not shared) | `scan_tolerance::resolved` |
| [30](crates/engine/src/cmd/scan_section.rs) | `NOISE_TIMES 3.0` | default = 3 × cut noise | noise multiple (2.5 elsewhere) | one constant in `budget` |
| [33](crates/engine/src/cmd/scan_section.rs) | `MOST_SHARE 0.01` of the cut's size | cap on the noise tolerance | size share | `verdict::COARSE_SHARE` is the same idea at 2.5 %: one rule |
| [55-62](crates/engine/src/cmd/scan_section.rs) | `≥ 16` offsets; median / 0.83 | cut noise σ | estimator | fine; a second noise estimator beside `survey::noise` |
| [81-83](crates/engine/src/cmd/scan_section.rs) | `is_set ? max(τ, noise_tol) : noise_tol` | cut tolerance | uses `is_set`, not `resolved` | a scan whose τ comes "from_noise" gets a different number here than in the verdict |
| [97, 538-541](crates/engine/src/cmd/scan_section.rs) | `OUTLINE_SHARE 0.002 × extent` max 0.1; silhouette cell `0.5 × tol`; `tol.max(2 × cell)` | whole-outline (silhouette) fit | size share + absolute | `form`, cell from `h` |
| [184, 311](crates/engine/src/cmd/scan_section.rs) | `SMOOTH 3°` | joins held tangent | **fixed angle: modelling decision** (the sketch solver then slides touch points by `r × angle`; `unfold` at 337-388 exists to undo the worst of it) | tangent only if making it so moves the pieces ≤ `snap` (chain.rs `tangent_arcs` already tests this on the points) |
| [192-193, 241](crates/engine/src/cmd/scan_section.rs) | `LEVEL_MOVE 0.02` mm, `LEVEL_LEAST 0.001°`, clamp to 1° | a line held level/upright | absolute mm when no `round` | `snap`; the comment at 220-224 records the failure of a fixed 1° (a 0.7° barrel cone drawn a cylinder, 0.2–0.3 mm inside the scan) |
| [426, 437](crates/engine/src/cmd/scan_section.rs) | `SPARSE_RUN 16`; sparse when `cut_noise` is `None` | chain vs polyline | sampling count | density test `h` vs `form` (chain.rs 255-258 has the right form) |
| [439, 904](crates/engine/src/cmd/scan_section.rs) | run length `> 10 × tolerance` | specks dropped | tol multiple | `speck` |
| [610, 652](crates/engine/src/cmd/scan_section.rs) | `half(.., 2 × tol)`; `held_to_axis(outline, tol)` | half profile kept on its side; joins within tol of the axis put on it | tol | `snap` (a join moved up to a whole tolerance) |
| [700](crates/engine/src/cmd/scan_section.rs) | `SNAP_SHARE × tolerance` | rounding of sizes | cut tol | `0.25 × snap` |
| [102-128](crates/engine/src/cmd/scan_section.rs) | 64 chords a circle, 16 an arc | ring for containment tests | fixed count | derive from sagitta ≤ `form` (minor) |
| [181, 769](crates/engine/src/cmd/scan_section.rs) | `ALONG_REACH 0.1 × extent` | a cut near the curve | size share (search reach) | fine |
| [163](crates/engine/src/cmd/scan_section.rs) | `-1e-9` | arc dips below axis | safe numeric | — |

**`crates/scan/src/reconstruct.rs`**
- Uses `outcome.tolerance` (Find All's) for every distance decision: `same_surfaces`, `shared` levels, `hole_by_sections_welded`, `hole_wall`, `coil::read`, `axis_on_skin`, `hole_form::read`, `repeats`, `holes`, `loft::read_within` — [crates/scan/src/reconstruct.rs:2435-2460, 2595-2644, 2697, 2775-2794, 2835, 2851, 2942-2986, 3031](crates/scan/src/reconstruct.rs)
- Size shares used as distances: `WALL_START 0.03`, `ON_THE_AXIS 0.05`, `MOST_WALL 0.15`, `CHAMFER_MOST 0.08`, `CHAMFER_LEAST 0.002`, `SKIN_BAND 0.01 × outer` (with `SKIN_BAND_TOLERANCES 4`), cylinder `radius < 0.1 × size` — [crates/scan/src/reconstruct.rs:43, 93-96, 288-289, 323, 365, 508, 1025, 1175-1176, 1221, 2180, 2364](crates/scan/src/reconstruct.rs)
- Mixed tol + feature-size guards (the right shape, wrong tolerance source): `2 × tol + 0.1 × radius` (1850), `max(0.1 × radius, 2 × tol)` (2086), `4 × tol + 0.05 × max(r, s)` (2460) — [crates/scan/src/reconstruct.rs](crates/scan/src/reconstruct.rs)
- Fixed angles and relative equalities that decide the model: `SAME_DIRECTION` (~2°), `SQUARE` (~2°), `SAME_DRAFT` 0.009 rad, `LEAST_DRAFT` 0.005 rad ("a mean lean smaller than this is no draft"), `SAME_RADIUS` 2 %, `SAME_AREA` 15 %, `EVEN` 3 %, `ON_GRID` 0.00175, `SAME_HOLE_RADIUS` 15 %, `SAME_DEPTH` 2 %, `AXIS_MOVE` 0.05, `AXIS_LEAN` 0.0175 — [crates/scan/src/reconstruct.rs:29-101, 738-741, 1116-1126, 2073-2077, 3074](crates/scan/src/reconstruct.rs)
- Contrast, already length-aware: Stack It builds a wall square only when `|slope × height| ≤ tolerance` — [crates/engine/src/cmd/scan_reconstruct_tracks.rs:130-131](crates/engine/src/cmd/scan_reconstruct_tracks.rs), [crates/scan/src/stack.rs:46-48](crates/scan/src/stack.rs)

**Elsewhere, same class**
- Fit Surface's trim tolerance when none is given is `fit::tolerance(extent) = 0.0015 × extent` (not `scan.tolerance`). — [crates/engine/src/cmd/scan.rs:1876](crates/engine/src/cmd/scan.rs), [crates/scan/src/fit.rs:196-199](crates/scan/src/fit.rs)

### Inferences
- **Safe absolute numerics** (leave): determinant/zero-length guards `1e-9…1e-18`, point coincidence `1e-9`/`1e-6` mm, parameter sanity `1e6`, iteration counts (`TANGENT_ROUNDS`, `UNFOLD_ROUNDS`, `END_HALVINGS`), sample caps (`EXPLAINED_SAMPLE`, `OUTLINE_SAMPLE`, `MEDIAN_SLICES`).
- **Hidden modelling decisions** (they change which model is built, silently): (1) every `outcome.tolerance` site, because the builders then work to a tolerance up to several times the judged one on large clean parts; (2) size-share distances — `reach = 0.005 × size`, `SLIVER_SHARE`, `0.01 × size` on-axis, `0.004 × size` window fit, `OUTLINE_SHARE`; (3) fixed-angle snaps applied whatever the length — `SNAP_SQUARE`, `SMOOTH`, `LEAST_DRAFT`, `SAME_DIRECTION`/`SQUARE`, `ABOUT`; (4) relative equalities — `SAME_ROUND`, `SAME_RADIUS`, `EVEN`; (5) absolute mm — `TOLERANCE 0.1`, `LEVEL_MOVE 0.02`, the `0.05` floor at 2931, `LEAST_EXPLAINED 0.5`.
- Rule that sorts them: *a number is a modelling decision if changing it by 2× can move a built face by more than the judged tolerance.* Those must come from the budget; recognition thresholds (is this a wall of the prism? is this a corner?) may stay dimensionless but should be followed by a "kept only where it fits within τ" test, which is the user's stated rule of 2026-12-07 and what `tangent_arcs` and `drafted` already do.
- The uses of the constants in `reconstruct.rs` lines 29-101 were classified from their doc comments and the grep of `tolerance`/`size` sites; each one's call sites were not traced individually.

### Gaps
- `crates/scan/src/hole_form.rs`, `fit.rs`, `coil.rs`, `loft.rs`, `spoke.rs`, `wheel.rs`, `section.rs`, `silhouette.rs`, `wall_outline.rs`, `scan_reconstruct_rest.rs`, `scan_reconstruct_anchor.rs`, `scan_fillet.rs` take a tolerance from these callers and have their own constants (e.g. `hole_form::SAME_AXIS 0.2`, "at least this share of a millimetre"); they were not audited.
- Line numbers are from 416cc3578f and will drift.

---

## A3. The principled scheme: one budget type, derived guards, and an error-budget split

### Takeaway
Extend the existing `budget::Measures`/`Scanned` rather than add a type: carry four measured inputs (judged tolerance τ, noise σ, sampling h, size L) to every route through `View::measures`, and derive every distance from them by *question*. Separate two things the code currently merges into one "tolerance": the **inlier band** (which points belong to a shape — a noise question, k × σ, as RANSAC's ε and region growing's residual threshold are) and the **form allowance** (how far the *fitted ideal* may sit systematically off the scan — a share of τ). Split τ between fit, snap and measurement so the stages cannot each spend all of it.

### Cited Findings
- Efficient RANSAC (Schnabel, Wahl, Klein 2007) accepts a point for a candidate shape by three tests: within an ε band of the surface, its normal within an angle α of the shape's normal, and membership of the largest connected component in the shape's parameter-space bitmap; candidates are generated until the probability of having missed the largest shape falls under a user threshold. — [Computer Graphics Forum 26(2), EG digital library](https://diglib.eg.org/handle/10.2312/CGF.v26i2pp214-226); parameter roles as documented by an MIT-licensed reimplementation: [RANSAC.jl docs](https://csertegt3.github.io/RANSAC.jl/v0.3/ransac)
- In the original paper, before a shape is extracted it is refitted by least squares to the compatible points within 3 ε of it (as reported by the reimplementation's documentation, which skips that step). — [RANSAC.jl docs](https://csertegt3.github.io/RANSAC.jl/v0.3/ransac)
- That documentation recommends a separate ε and α per primitive type ("easier to fine-tune") and gives no rule tying ε to noise or sampling density. — [RANSAC.jl docs](https://csertegt3.github.io/RANSAC.jl/v0.3/ransac)
- Region growing with a smoothness constraint (Rabbani, van den Heuvel, Vosselman 2006) computes normals and plane-fit residuals from local neighbourhoods and grows regions from low-residual seeds; later authors report it "worked well for the high accurate point clouds" and is "problematic in case of low accurate point clouds". — [ISPRS Archives XXXVI-5, pp. 248-253](https://www.isprs.org/proceedings/XXXVI/part5/paper/RABB_639.pdf); [TU Delft record](https://repository.tudelft.nl/record/uuid:a99fa0af-cc47-48b3-b907-01b30d5cce0e)
- Tolerance-band curve fitting exists in exact form: Drysdale, Rote and Sturm give an algorithm that finds a sequence of circular arcs (and biarcs) staying inside a given tolerance region around a polygonal curve with the *minimum* number of arcs, in O(n² log n). — [Rote's publication page, Comput. Geom. 41 (2008) 31-47](https://page.mi.fu-berlin.de/rote/Papers/abstract/Approximation+of+an+open+polygonal+curve+with+a+minimum+number+of+circular+arcs+and+biarcs.html)
- A noted limit of that method: to guarantee optimality it only considers biarcs that start and end at input points with prescribed tangents, "a severe restriction". — [Baran, Lehtinen, Popović 2010](https://homes.cs.washington.edu/~jovan/papers/baran-2010-scs.pdf)
- SolidCraft's own Find All already follows the RANSAC convention: "A shape must lie within this many times the scan's noise of every corner it takes: 2.5, within which nearly 99 % of the points of a surface with that noise lie." — [crates/scan/src/segment.rs:25-29](crates/scan/src/segment.rs)
- The repo's existing shares of τ, scattered: size rounding 0.25 (`hole_form::SNAP_SHARE`), measuring-mesh chord 0.1 (`CHORD_OF_TOLERANCE`), probe 0.25, wheel profile fit 0.5 (`WHEEL_FIT_SHARE`), spoke spline 0.25 (`SPOKE_FIT_SHARE`), track middle 0.25 then 0.5. — [crates/scan/src/hole_form.rs:25-26](crates/scan/src/hole_form.rs), [crates/scan/src/budget.rs:17-22](crates/scan/src/budget.rs), [crates/engine/src/cmd/scan_reconstruct.rs:2426-2427, 2634-2635](crates/engine/src/cmd/scan_reconstruct.rs), [crates/scan/src/tracks.rs:473](crates/scan/src/tracks.rs)
- The pass rule the builders are ultimately judged by: Verdict needs 90 % (machined) within τ both ways; Deviation needs 95 % and ≤ 0.1 % far off. — [SCAN-PLAN.md rank 17](SCAN-PLAN.md)
- `chain.rs` documents the bias this matters for: the algebraic (Kåsa) circle fit "leans small on a short noisy arc", hence its Gauss–Newton refinement on true distances. — [crates/scan/src/chain.rs:136-137](crates/scan/src/chain.rs)

### Inferences
**(1) One type, four inputs.** Keep `Scanned` as the measured facts and add the size: `Scanned { tolerance τ (+ its Source), noise σ, edge h, size L, find_all }`. Keep `Measures` as the derived answers and make it the *only* thing builders may read (no `outcome().tolerance`, no `scan.extent()` shares). `View::measures` is already the single constructor; `scan_section.rs` needs the same (a cut has its own σ from `cut_noise`, so `Scanned` for a cut = scan's τ, cut's σ, cut's point spacing).

**(2) Derived guards, by question** (proposed; names extend what exists):

| Question | Field | From | Why |
|---|---|---|---|
| Does this point belong to this shape? (segmentation, span growth, "in order" slack) | `inlier` | `k × σ`, k = 2.5; floor at a small share of τ for noise-free meshes | RANSAC ε / region-growing residual: a statistical band on noise, independent of how good the model must be |
| How far may the fitted ideal sit off the scan's local mean? | `form` | `f_fit × τ`, not below what noise makes observable (`~σ/√n` per span) | this is the systematic error the verdict sees |
| How far may a value be moved to a designed one (round size, square, tangent, on-axis, coaxial, equal radii)? | `snap` | `f_snap × τ`, applied as a *displacement* test: `angle × length`, `ΔR × …`, never a bare angle or ratio | makes snaps length-aware (the barrel-cone and `SNAP_SQUARE` cases) |
| How far may the body stand past the scan? | `guard` | τ (as now) | |
| Smallest thing built | `speck` | `min(5 h, share of L)` (as now) | a sampling question |
| Slice / probe spacing | `step` | `0.5 h`, bounded by cost caps that are *reported* when they bind | a sampling question |
| Gap-bridging / search reach | `reach` | multiples of `h` and of the neighbouring feature's size; never of L | today's `0.005 × size` |
| Gross-error sanity | — | shares of L are fine (`PROFILE_PAST_SCAN`, `COARSE_SHARE`) | not tolerances |
| Measuring mesh chord, probe | `Budget` | 0.1 τ, 0.25 τ (as now) | |

**(3) Error-budget split (derivation, own arithmetic).** A scan point's distance to the built model is `b + n`: `b` the systematic offset of the model there (fit + snap + joint move + measuring chord) and `n ~ N(0, σ)` the noise. The share within τ is `Φ((τ−b)/σ) − Φ((−τ−b)/σ)`. For the share to reach 95 % (Deviation's pass) needs `b ≤ τ − 1.645 σ`; for 90 % (Verdict) `b ≤ τ − 1.28 σ`. Consequences:
- When τ is the default "from noise" (3 σ), the whole systematic budget is `b ≤ 1.36 σ ≈ 0.45 τ` for 95 %. Today's shares already sum to more than that on the wheel route (fit 0.5 + round 0.25 + chord 0.1 = 0.85 τ worst case), and `form = max(2.5 σ, τ)` allows `b = τ` outright. This is a concrete, checkable reason "a target is never met" on some faces even when every stage is "within tolerance".
- Proposal: `budget_sys = τ − z × σ` (z from the verdict's target share), then `form = 0.5 × budget_sys`, `snap = 0.25 × budget_sys`, joints/tangency `0.15 × budget_sys`, chord `0.1 × budget_sys` (linear sum = worst case; root-sum-square would be looser and is defensible when the terms are independent, but stages here are sequential on the same face, so linear is the honest bound). When `budget_sys ≤ 0` (τ < z σ) the builder must say the tolerance is below what the scan's noise supports, not silently fit at something else.
- `inlier` stays `2.5 σ` regardless of τ: a kept τ tighter than the noise must not starve segmentation of points; a τ looser than the noise must not let a shape swallow its neighbours (today `least_tolerance` raises Find All's band to the kept τ, [scan_reconstruct.rs:371](crates/engine/src/cmd/scan_reconstruct.rs)).

**(4) Fitting under a Hausdorff bound.** `chain.rs` is a greedy "longest span that fits" (doubling + bisection) with max point-to-fit distance ≤ tolerance — a one-sided test (points → curve). The other side (curve → points) is only partly covered by the density rule at 255-258. To make the bound real: (a) accept spans by `inlier` on single points *and* `form` on a smoothed residual (median or windowed mean over ≥ ~5 points), so noise does not eat the form allowance; (b) after joints, tangency and re-centring, re-measure the *emitted* pieces against the run's points both ways and report `max_off`; where it exceeds `form`, fall back to the un-snapped joint (the "keep the ideal only where it fits" rule `tangent_arcs` uses); (c) the greedy scheme is not minimal — Drysdale–Rote–Sturm shows a minimum-arc solution in a tolerance band is computable, but its restriction to arcs through input points makes it a poor match for noisy data; the least-squares greedy fit is the right family, the missing part is the final two-sided check.

**(5) Snaps as displacements.** Every "made square / level / tangent / coaxial / equal" decision becomes: compute the ideal, measure how far the affected geometry moves (`length × sin(Δangle)`, `|ΔR|`, axis offset + `tilt × reach`), accept iff ≤ `snap`, and reply `measured` beside the value (the rank-34 decision of 2026-12-01 already requires `measured` in replies). `scan_section.rs:240-242` (`atan(round / longest)`) and `scan_reconstruct.rs:3252, 3452, 3491` (`angle × length ≤ tolerance`) are the in-repo precedents.

**(6) Migration without a flag day.** `Own` already exists for switching one question at a time, with `SOLIDCRAFT_SCAN_OWN` for trials. Add the other routes behind the same switches; record `cargo xtask scan-jobs` per switch. A shrinking list in `xtask` of files allowed to read `outcome().tolerance` or `extent()` for a distance (the pattern of `xtask/mesh-decisions/` and `schema/unconverted.txt`) would hold the line.

**(7) Reporting.** `Measures` (and which `Source` τ had) belongs in every builder's reply, as `scan.tolerance`'s `source` is already; a cap that binds (`MOST_SLICES`, `MEDIAN_MOST_CELLS`, `speck ≤ 10 × find_all`) should be said.

- Recalled, not re-verified in this session: Rabbani et al. parametrise region growing by a neighbour count k, a smoothness angle θ_th and a residual threshold r_th commonly set as a high percentile of the sorted residuals; Chernov & Lesort (2005) analyse the small-radius bias of the Kåsa fit on short arcs; Várady, Martin & Cox (1997, "Reverse engineering of geometric models — an introduction") lay out the segment → classify → fit → B-rep pipeline and note that constrained fitting (parallel, perpendicular, tangent, concentric) must be decided against the accuracy of the data.

### Gaps
- The Schnabel et al. PDF could not be fetched (404 at the Bonn mirror); the bitmap-resolution parameter β (tied to sampling distance in the paper) and its recommended values are not cited here. The 3 ε refit is cited through a reimplementation's documentation, not the paper itself.
- The Rabbani PDF downloaded as binary and could not be read as text here; its exact parameter values are not cited.
- No source was found (or sought in depth) that prescribes a numeric split of a tolerance between segmentation, fitting and snapping in reverse engineering; the split above is a derivation, to be validated on the two jobs.
- Whether the verdict's "within" is one-sided or two-sided per point, and how `survey::noise` relates to the σ of point-to-model residuals on a perfect model (it may differ by the mesh's smoothing), was not checked; the 1.645 σ margin should be calibrated on a synthetic part with known noise.

---

## A4. What tests hold it, and where they go

### Takeaway
Scale and halving properties, placed in the area files that already exist: `budget.rs`, `chain.rs`, `stack.rs`, `tracks.rs` test modules for the pure parts; `scan_reconstruct_tests.rs` and `scan_tests.rs` for commands; `tests/scan-jobs.toml` for the real parts. The floors that deliberately break scale invariance (`DEFAULT_MM` 0.1, `LEAST_EXPLAINED` 0.5) must be avoided in property tests by giving a kept tolerance.

### Cited Findings
- Existing homes: `budget::tests` (`a_builders_distances_come_from_what_each_is_about`, `every_distance_comes_from_the_one_tolerance`), `chain::tests` at line 743, `stack::tests` at 557, `tracks::tests` at 540, `profile::tests` at 2687, `reconstruct::tests` at 3115; engine: `crates/engine/src/cmd/scan_reconstruct_tests.rs`, `scan_tests.rs`. — [crates/scan/src/budget.rs:220-250](crates/scan/src/budget.rs), [crates/scan/src/chain.rs:743](crates/scan/src/chain.rs), [crates/scan/src/stack.rs:557](crates/scan/src/stack.rs), [crates/scan/src/tracks.rs:540](crates/scan/src/tracks.rs)
- Project rule: "Regression tests in existing area files, never per-bug files (#3226)". — [AGENTS.md](AGENTS.md)
- Real-scan jobs carry a target and a recorded value; "a target is never lowered to make a job pass". — [tests/scan-jobs.toml:1-20](tests/scan-jobs.toml)
- Absolute floors that a ×10 test will trip unless a tolerance is kept: `DEFAULT_MM = 0.1`, `LEAST_EXPLAINED = 0.5`, `scan_section::TOLERANCE = 0.1`, `LEVEL_MOVE = 0.02`. — [crates/doc/src/scan_tolerance.rs:11](crates/doc/src/scan_tolerance.rs), [crates/scan/src/budget.rs:14](crates/scan/src/budget.rs), [crates/engine/src/cmd/scan_section.rs:26, 192](crates/engine/src/cmd/scan_section.rs)

### Inferences
Proposed tests (names in the repo's sentence style):
1. `budget::tests` — *a scan ten times the size with ten times the tolerance, noise and edge reads ten times every distance*: `Measures::of(scale(s, 10), own) == scale(Measures::of(s, own), 10)` for every `Own` combination; and *halving the tolerance halves form, snap and guard and leaves inlier, step and speck*.
2. `chain::tests` — *a chain of a run scaled ten times at ten times the tolerance is the same chain scaled*: same piece kinds and counts, coordinates × 10 within 1e-9 relative; *every piece emitted lies within the tolerance of its points, and every point within it of a piece* (the two-sided check, on the rounded-rectangle, slot and noisy-arc fixtures already there); *at half the tolerance no piece strays farther than before* (max deviation monotone; piece count may only grow).
3. `stack::tests` / `tracks::tests` — the stepped block and drafted boss fixtures at ×10 with `Measures` ×10 give the same slabs/tracks ×10 (slice counts equal unless a cap binds; assert the cap is reported).
4. `profile::tests` — a prism's outline at ×10: same walls, no sliver dropped at one scale and kept at the other (this fails today wherever `0.005 × size` and `SLIVER_SHARE` meet a tolerance that did not scale — which is the point).
5. `scan_reconstruct_tests.rs` — *Extrude It, Revolve It and Stack It on a part and on the same part ten times the size, tolerance kept at ten times, build the same features*: feature list equal, each dimension × 10, `fit.after.within` equal within `WITHIN_STEP`. And *with the tolerance halved the builders' reply shows form and snap halved and no value was rounded farther than snap* (uses the `measured` fields from rank 34).
6. `scan_reconstruct_tests.rs` — *a line is made square only where that moves its ends no farther than the snap*: a 100 mm wall 0.4° off square stays as measured at τ = 0.2, a 10 mm one is squared.
7. `scan_tests.rs` (Section to Sketch) — *a section's tolerance is the scan's, whatever its source*: kept, from_noise and default each give the reply's `tolerance` consistent with `scan.tolerance`'s answer.
8. An `xtask` list check (shrinking) for `outcome().tolerance` / `extent()`-as-distance sites.
9. `tests/scan-jobs.toml` — no new targets; record `rim-whole`, `bracket-editable`, `rim-revolve` per `Own` switch with the reason line.
- Per the memory note on fast, targeted testing: each of these runs by name; none needs a whole-package run.

### Gaps
- Whether nextest's "heavy" list (`.config/nextest.toml`) needs the ×10 engine tests added was not checked.
- Fixtures for a noisy scaled part (noise ×10 as well) do not obviously exist in `scan_reconstruct_tests.rs`; not searched.

---

## B1. What `trim_in_uv` does today, the default it would replace, and the failures recorded

### Takeaway
Default (`trim: true` alone) is the **outline route**: the region's boundary is projected onto the region's mean plane, thinned, sketched as polylines and used to cut the sheet with `surface.trim`, with six fallbacks that fill inlets and loosen the outline up to 64×. `trim_in_uv` carries the same boundary to its feet on the fitted surface, tidies and thins it in averaged-mm (u, v), and hands loops to a new kernel entry that builds the face directly; five tries. On the helmet both trim 43 of 43 fitted clicks; the (u, v) route is faster (32 s vs 48 s) and closer in area, but 40 of its 43 wins are the "corners kept" polyline try, and its closeness to the scan's edge is not measured anywhere.

### Cited Findings
- Parameter: `trim_in_uv` defaults to `false`; with `trim && trim_in_uv`, if every try is refused the sheet is kept untrimmed with a warning and "the outline route is not then tried: the two are measured side by side". — [crates/engine/src/cmd/scan.rs:1840-1842, 1878-1918](crates/engine/src/cmd/scan.rs)
- The tolerance both routes trim within: the call's `tolerance`, else `fit::tolerance(extent)` = 0.15 % of the scan's extent. — [crates/engine/src/cmd/scan.rs:1876](crates/engine/src/cmd/scan.rs), [crates/scan/src/fit.rs:196-199](crates/scan/src/fit.rs)
- **Outline route**: `region_plane` (area-weighted mean normal) → `outlines`: boundary loops in the plane; optional `closed_ring` fills inlets narrower than `close × size`; Douglas–Peucker thinning with `eps = max(2 × tol, 0.004 × size, median edge)`, grown ×1.5 until ≤ 400 corners, re-thinned at ½, ¼, ⅛ if the result crosses itself; holes under 0.5 % of the outline's area filled → polylines in a sketch → `surface.trim` keeping the piece under the pick. Tries `TRIM_TRIES = [(1,0), (1,0.05), (1,0.15), (4,0.15), (16,0.15), (64,0.15)]` (looser ×, inlet share). A later try's warning states the cost: "the trim line may lie up to {2 × within × loose} mm off the area's edge", "the surface runs over a gap the scan has no points in". — [crates/engine/src/cmd/scan_fit_face.rs:27-35, 224-327](crates/engine/src/cmd/scan_fit_face.rs), [crates/engine/src/cmd/scan.rs:1966-2069](crates/engine/src/cmd/scan.rs)
- **(u, v) route**, step by step — [crates/engine/src/cmd/scan_fit_face.rs:484-683](crates/engine/src/cmd/scan_fit_face.rs):
  1. surface clamped; a single scale per direction = mean `|S_u|`, `|S_v|` over a 5 × 5 grid of the domain ("(u, v) scaled by these is in mm").
  2. each boundary-loop vertex → `surface_edit::foot` (closest point); a point with no foot refuses the whole trim.
  3. runs of feet lying on one domain edge collapsed to their two ends (slack `1e-9`).
  4. loops sorted by area; holes ≤ `LEAST_HOLE` (0.5 %) of the outline's area dropped ("filled"); `uv_ring::untangled` cuts off self-overlap lobes holding ≤ 0.5 % of the area.
  5. tries `UV_TRIES = [(1.0, smooth), (1.0, corners), (0.25, smooth), (0.25, corners), (0.0, corners)]`: Douglas–Peucker at `thinned × tolerance` in scaled (u, v), untangled again, un-scaled and clamped to the domain; refused if a loop has < 3 corners or the total exceeds `UV_MOST` = 1600.
  6. "smooth" = one closed C1 cubic **through** the thinned points (Catmull–Rom tangents); "corners" = one degree-1 piece per segment.
  7. `sheet_from_trimmed_surface`, then validity (record + kernel), meshing at `max(tol, 0.01)`, measuring, and keeping in the design through STEP — any failure is a refused try.
- The kernel entry: loops checked in (u, v) on a polyline of ≥ 64 points per knot span (closed, in domain, no self-crossing, no mutual crossing, holes inside the outer and not nested, winding fixed: outer counter-clockwise, holes clockwise). Each piece becomes an edge whose 3D curve is a cubic Hermite spline through `S(c(t))` on the piece's own parameter, spans halved until the measured gap ≤ `tolerance / 2.001`; the body's tolerance is `2.001 × gap`. The piece itself is kept as the pcurve. — [crates/kernel/src/trimmed_sheet.rs:1-27, 35-50, 68-217, 267-352](crates/kernel/src/trimmed_sheet.rs)
- Why 2.001: the kernel's check holds an edge within half the record tolerance of its face; a record that carried the gap itself failed with "Bad Gap: Edge/Surface gap across Edgeuse larger than tol (offset=0.0628, tolerance=0.0357)". — [crates/kernel/src/trimmed_sheet.rs:39-45](crates/kernel/src/trimmed_sheet.rs)
- The fitted surface is a bicubic B-spline started as heights over the region's PCA plane (bounding rectangle + 1 % pad), then refitted with each point moved to its foot (`net_fit`); a region with > 5 % of its area facing < 0.2 (cosine) to the plane is refused as wrapping. So the surface is never closed or periodic. — [crates/scan/src/surface.rs:1-9, 99-172](crates/scan/src/surface.rs)
- **Recorded results** — [SCAN-PLAN.md: rank 11, statuses of 2026-12-01/02, "Wheel route and (u, v) trims" Part B](SCAN-PLAN.md); `git show -s 1d5309bbf8 a9157819f5`:
  - Outline route on the helmet, before fixes: at 60 mm the kernel refused the close outline ("no line interval classifies into the face"); the 4× looser one "crosses itself 4 times (a broken sheet)". After inlet filling (155b935177): good trims 41 → 44 of 45. After closer thinning (45b5527e52): first-try trims 19 → 24 of 45; "the other 19 need another outline, not the kernel's probe". Measured 2026-12-02: "the kernel refused no trim in 45 clicks: every refusal was the fork's own 'outline crosses itself once thinned'".
  - Side by side (1d5309bbf8): outline 43 trimmed (24 first try, 19 with inlets filled), 48 s; (u, v) 43 trimmed (40 on try 2, corners kept), 0 untrimmed, 32 s; 2 fits refused either way. Sheet area against a disc of the click's radius: median 4.9 % off (outline), 1.3 % ((u, v)).
  - Dome with a round hole, closed form 1,252.46 mm²: (u, v) 1,251.05, later 1,253.09 with the smooth loop winning; outline route 1,265.34.
  - (u, v) failures: before lobes were cut, 26 trimmed and 17 refused as self-crossing; 92 lobes cut over 43 clicks, median largest 1.8 mm, "one 94.6 mm long sliver"; "the smooth-loop try never won on the helmet (37 cross themselves, 5 leave the domain)"; the kernel's gap check read up to 1.9 × the entry's gap on 5 tries (fixed by `RECORD_OVER_GAP`: Bad Gap refusals 6 → 0); two smooth sheets "could not be read back from STEP ('given pcurve: portable B-rep: spline degree or size')" (now a refused try); after the fix, 40 on try 2 and 3 on try 4.
- Tests that hold it: `fit_surface_trims_in_the_surfaces_own_uv` (dome: route, one hole, gap ≤ 0.1, one feature, area within one grid step × both perimeters of the closed form, validity, one undo; and the outline route to the same bound); 11 kernel tests in `trimmed_sheet_tests.rs`; the helmet is an `#[ignore]`d measurement that "prints, asserts nothing". — [crates/engine/src/cmd/scan_tests.rs:1215-1296, 4999-5130](crates/engine/src/cmd/scan_tests.rs), [crates/kernel/src/trimmed_sheet_tests.rs](crates/kernel/src/trimmed_sheet_tests.rs)

### Inferences
Weak points of the (u, v) route as written (from the code, not from runs):
1. **Thinning "in mm" is true only on average.** One scale per direction ignores how `|S_u|`, `|S_v|` vary over the patch and the shear `S_u · S_v`. The fit admits triangles down to cos = 0.2 from the plane, so local stretch can differ several-fold from the mean; `thinned × tolerance` is then several tolerances in 3D on the steep side.
2. **Nothing measures the trim against the scan's edge in 3D.** `tolerance` given to the kernel bounds edge-to-surface gap (`C(t)` vs `S(c(t))`); it says nothing about how far `S(c(t))` is from the region's boundary. `gap_mm` in the reply can be read as trim accuracy; it is not.
3. **The smooth try interpolates.** A Catmull–Rom cubic through thinned points overshoots at corners and tight turns: that is the "37 cross themselves, 5 leave the domain". Points are clamped to the domain, the curve between them is not. No approximation, no corner detection, no deviation check against the unthinned ring.
4. **The winning try is a polyline**: up to 1,600 degree-1 edges and vertices on one face, each a kernel edge. Fine for display, heavy for offset, thicken, boolean and STEP.
5. **Silent area changes**: lobes up to 0.5 % of the area are cut and small holes filled; the reply gives counts and the largest lobe's size, not the area or where. The outline route's inlet filling has a warning; this has none.
6. **Self-crossing is tested on samples** (64 per span) and `segments_meet` returns `None` for parallel segments (`den == 0.0`), so collinear overlaps and near-tangent touches between samples are not caught; there is no minimum-clearance test, only crossing.
7. **Feet are found independently per vertex** (`foot` starts from the nearest of a sample grid): no continuity along the loop, and `Foot::inside` is unused here.
8. Narrow inlets (the helmet crest) are not closed in (u, v); the route relies on the kernel accepting any non-crossing loop, however thin the neck.

### Gaps
- `WHEEL-TRIM-REPORT.md`, `PRO-MEASUREMENTS.md` and the per-click logs live in `~/Projects/scan-audit/` on the other Mac and were not readable here; the numbers above are those copied into SCAN-PLAN and the commit messages.
- `wall_outline::closed_ring`, `crosses_itself`, `net_fit`, `surface_check::trouble` and `surface.trim`'s kernel side were not read.
- Why the two clicks' fits are refused "either way" is not recorded in the repo.

---

## B2. The right method for trimming a fitted NURBS surface in parameter space

### Takeaway
Keep the architecture (loops in (u, v) are the pcurves; the 3D edge is fitted to `S∘c` and the record tolerance covers the gap) — it is the standard construction. Change how the loop is made: project the boundary with continuity, **approximate** it (not interpolate) by piecewise B-splines split at detected corners, with the error measured in 3D through the surface's first fundamental form, inside a band no tighter than the boundary's own uncertainty (about one triangle edge), and prove non-crossing and clearance on the curve. Seams and periodic surfaces do not arise for Fit Surface today but must be designed in before other fits reuse the entry.

### Cited Findings
- Trimming is approximate by nature: it "cannot practically be performed exactly within CAGD applications. Thus, the final object possesses small gaps and overlaps between its surfaces." — [Marussig & Hughes, "A Review of Trimming in Isogeometric Analysis", Arch. Comput. Methods Eng. 25 (2018), open access](https://pmc.ncbi.nlm.nih.gov/articles/PMC6209080)
- For a curve given in the parameter domain of a tensor-product B-spline surface, Renner & Weiss give one exact and two approximate methods to compute its 3D image; the exact one is "stable and efficient" but suffers from "the quite high degree of exact curves on surfaces"; one approximation builds on the exact solution, the other is "a specific least-squares method with weights derived from the surface geometry". — [Renner & Weiss, Computer-Aided Design 36(4) (2004) 351-362, DOI 10.1016/S0010-4485(03)00100-3](https://unpaywall.org/10.1016%2FS0010-4485%2803%2900100-3); [SZTAKI record](https://eprints.sztaki.hu/3607/)
- Weiss, Andor, Renner & Várady address single-B-spline fitting where "data points are irregularly distributed over topologically irregular domains" and tight tolerances are required; their stated results are "algorithms to compute a good initial parametrisation, a fitting strategy to maintain tight tolerances and smoothness simultaneously, to handle weakly defined control points and a shape dependent knot refinement procedure". — [Computer Aided Geometric Design 19(1) (2002) 19-42, DOI 10.1016/S0167-8396(01)00086-3](https://scispace.com/papers/advanced-surface-fitting-techniques-37x150ekoh); [dblp](https://dblp.uni-trier.de/rec/journals/cagd/WeissARV02.html)
- Floater's parametrisation maps a surface triangulation to a planar one by solving linear systems of convex combinations, with weights chosen so that the map "locally preserves the shape of the surface triangulation"; with positive weights and a convex parameter boundary no triangle flips. — [Floater, CAGD 14 (1997) 231-250, abstract](https://www.bohrium.com/paper-details/parametrization-and-smooth-approximation-of-surface-triangulations/812409506645409793-2691); [Floater & Hormann survey lecture notes (UiO)](https://uio.no/studier/emner/matnat/math/MAT-INF4160/h13/undervisningsmateriale/parameterization.pdf)
- Ma & Kruth parametrise irregularly measured points for least-squares B-spline fitting by projecting them onto a base surface built from boundary or section curves; later work (Azariadis) iterates the base surface. — [Ma & Kruth, Computer-Aided Design 27(9) (1995) 663-675, MaRDI record](https://portal.mardi4nfdi.de/wiki/Publication:1902436); [secondary description](https://dspace.zcu.cz/bitstream/11025/29741/1/Moon.pdf)
- Alpha shapes define the shape of a planar point set as a family indexed by α (α = 0 gives the convex hull) and are subgraphs of the Delaunay triangulation. — [Edelsbrunner, Kirkpatrick, Seidel, IEEE Trans. Inf. Theory 29(4) (1983) 551-559; overview](https://www.Wikipedia.org/wiki/Alpha_shape); [Edelsbrunner's 2011 survey](https://pub.ista.ac.at/~edels/Papers/2011-04-AlphaShapes.pdf)
- In SolidCraft the region is a set of mesh triangles, so its boundary is read from connectivity (edges used once), not from an alpha shape. — [crates/engine/src/cmd/scan_fit_face.rs:123-163](crates/engine/src/cmd/scan_fit_face.rs)
- The dome test itself treats the boundary as known only to one grid step: its area bound is "the width of the triangles' steps (one grid step, 1 mm) along both edges". — [crates/engine/src/cmd/scan_tests.rs:1215-1222](crates/engine/src/cmd/scan_tests.rs)

### Inferences
**Method, in order.**

1. **Boundary, with its uncertainty.** Loops from connectivity (as now). Split a loop at any vertex it passes twice (pinch) topologically, before any geometry — today this is left to `untangled`'s geometric lobe-cutting. The loop is a staircase of triangle edges: the region's true edge is known to about ± h (one edge length). Set the trim band `ε_trim = max(τ_trim, c × h)` with c ≈ 0.5–1; any curve inside that band is as faithful as the staircase, so smoothing within it is legitimate and is what removes the jaggedness that causes self-crossings. (Alpha shapes are the tool when the input is a point cloud with no connectivity — relevant to `pointcloud.insert` jobs, where α should be a small multiple of the point spacing; not needed here.)

2. **Morphology before fitting.** Close inlets and open necks narrower than `2 r` in the surface metric (r tied to `ε_trim`, and reported as area filled / cut), the same intent as the outline route's `closed_ring`, so the loop given to the kernel has a guaranteed minimum clearance instead of "does not cross".

3. **Projection with continuity.** Closest-point projection per boundary vertex, but marched along the loop: start each Newton solve from the previous vertex's (u, v); reject a foot whose distance exceeds a reach (a few fit-rms) or which jumps in (u, v) by more than the 3D step allows — that catches wrong-side feet on a thin shell. For a closed or periodic surface, unwrap the parameter along the loop (add or subtract the period to stay nearest the previous point) and compute the loop's winding number in each periodic direction: 0 → an ordinary loop (shift it into one period); ± 1 → a belt loop that, with its partner, bounds a band (the face then needs a seam edge used twice, or the surface re-seamed away from the region). Poles need a degenerate edge. Fit Surface's graph-like patch has none of these today ([surface.rs:1-9](crates/scan/src/surface.rs)); the kernel entry should refuse closed surfaces explicitly until this exists.

4. **Corners.** Detect corners on the projected, band-smoothed loop (turning angle over a window of several h, measured in 3D), split there. `chain.rs` has the machinery for 2D runs (spans, joints, `cornered`); the same logic applies in the tangent-plane metric.

5. **Approximating pcurves under a 3D tolerance.** For each piece between corners, least-squares fit a cubic B-spline `c(t) = (u(t), v(t))` to the feet, chord-length parametrised by 3D arc length, with residuals weighted by the first fundamental form `G = [[S_u·S_u, S_u·S_v], [S_u·S_v, S_v·S_v]]` so that `‖Δ‖_G` is mm (this is Renner & Weiss's "weights derived from the surface geometry", and replaces the single average scale). Start with few control points; insert knots where the 3D deviation `‖S(c(t_i)) − q_i‖` exceeds `ε_trim`; stop when within band. Then apply parameter correction (re-project `q_i` onto the curve) and refit once or twice. End conditions: C0 at corners, periodic C2 on a cornerless loop. Standard tools: global least-squares approximation with knot insertion to a tolerance (Piegl & Tiller, *The NURBS Book*, ch. 9 — recalled, not re-verified here).

6. **Degree of the true edge.** Substituting a degree-d pcurve into a bidegree (m, n) surface gives a 3D curve of degree d (m + n): 6 for a straight pcurve on a bicubic, 18 for a cubic one (own arithmetic, consistent with Renner & Weiss's "quite high degree"). So the 3D edge must be an approximation; the existing cubic Hermite fit with measured gap and `record = 2.001 × gap` is the right shape. Improvement: take `dC/dt = S_u u′ + S_v v′` analytically instead of finite differences with `h = 1e-6 (b − a)` ([trimmed_sheet.rs:277-289](crates/kernel/src/trimmed_sheet.rs)).

7. **Proof of validity on the curve.** Non-self-intersection and loop–loop separation must hold for the splines, not for 64 samples a span: subdivide to Bézier pieces, use convex-hull / bounding-box rejection and recurse until pieces are flat within a (u, v) tolerance, then segment tests that also handle collinear overlap; require a minimum clearance (in mm through G) between non-adjacent parts, not merely no crossing. If a fitted piece fails, raise its knot count locally or fall back to the polyline for that piece only — per-piece fallback instead of the present whole-loop try ladder.

8. **Consistency of the three curves (SSI-style).** For one face: pcurve `c`, 3D edge `C`, with `max ‖C(t) − S(c(t))‖ ≤ gap` and edge tolerance ≥ 2 × gap (done). When two fitted faces come to share an edge (neighbouring patches, or a patch against an analytic face), there is one `C` and two pcurves, each within the edge tolerance of `C` on its own surface, vertices' tolerance ≥ their edges'; the 3D curve is the master and each pcurve is obtained by projecting it — otherwise the two faces' own trims leave the gap/overlap Marussig & Hughes describe. The single-face entry should record per-edge gaps so a later sew can use them.

9. **Parametrisation distortion as a number.** Report `max σ_max(J) / σ_min(J)` (J = [S_u S_v]) and the range of `|S_u|`, `|S_v|` over the trimmed domain; refuse or re-fit when anisotropy is extreme. For regions that wrap (refused today as `Wraps`), a Floater-type mesh parametrisation of the region followed by base-surface re-projection is the route in Weiss et al. and Ma & Kruth; that is a Fit Surface extension, not a trim change.

- Recalled, not re-verified: Douglas–Peucker simplification does not preserve simplicity (it can create self-intersections; topology-preserving variants exist, e.g. Saalfeld 1999), which is exactly the failure both routes hit after thinning; STEP represents a trimmed edge with a 3D curve and optional pcurves per face (`surface_curve`/`seam_curve`), with a flag for which representation is preferred.

### Gaps
- The Marussig & Hughes sections on model-space vs parameter-space curves, STEP's master representation and loop orientation could not be extracted (the PMC page served a bot check; the full-text XML is 2 MB and only its first 300 kB, up to the B-spline preliminaries, was read). Only the introduction's statement is cited.
- Renner & Weiss and Weiss et al. full texts are paywalled; only abstracts were read. The exact-degree formula above is derived, not quoted.
- *The NURBS Book* was not opened online; chapter references are from memory.
- No measurement exists in the repo of how much (u, v) stretch varies over the helmet's fitted patches; item 1 of the weak points is argued from the code's admission rule, not observed.

---

## B3. What "its own check, report only" should measure, and the helmet as a job

### Takeaway
A `trim_check` block computed for **both** routes from exact geometry (the surface, the pcurves, the region's triangles), never refusing: loop validity and clearance; two-sided 3D distance between the trim edge and the region's boundary; area against the region's with a perimeter × band bound; coverage and spill (region not under the sheet; sheet with no region under it); what was filled or cut, in mm²; edge count and quality. The helmet is a good job because it is free-form, has a crest that makes narrow inlets, is a thin shell, and already has a fixed 45-click script with recorded outcomes for both routes.

### Cited Findings
- What the reply carries today for the (u, v) route: `{route, smooth, corners, holes, holes_filled, loops_cut, largest_cut_mm, gap_mm, area_mm2}`, plus `trim_outline {attempt, looser, inlets_filled}` and `trim_refusals`. — [crates/engine/src/schema/scan.rs:1008-1018](crates/engine/src/schema/scan.rs), [crates/engine/src/cmd/scan.rs:1901-1909](crates/engine/src/cmd/scan.rs)
- `gap_mm` is the record tolerance (2.001 × edge-to-surface gap), not a distance to the scan. — [crates/engine/src/cmd/scan_fit_face.rs:479-480, 678](crates/engine/src/cmd/scan_fit_face.rs)
- The helmet script: the Smithsonian's French Adrian helmet (`smithsonian/french_adrian_helmet/2017-111-9_FrenchAdrianHelmet-RENDER.obj` under `SOLIDCRAFT_SCANS`), inserted in metres, turned 90° about X, rested on the grid; 21 directions (3 rings at 65°, 45°, 25° up × 7 round) × radii 60 and 80 mm, plus the top at 40, 60, 80 mm; each click run for both routes from a checkpoint; prints, asserts nothing. — [crates/engine/src/cmd/scan_tests.rs:4999-5130](crates/engine/src/cmd/scan_tests.rs)
- Why the helmet is hard, as recorded: "the fit is good (0.41–0.88 mm rms) … The trim is the fault: the Adrian helmet's crest makes a narrow inlet in the area". — [SCAN-PLAN.md rank 11](SCAN-PLAN.md)
- Job format: JSON `steps`, checks as a JSON pointer `value` into a reply with `at_least`/`at_most` and a recorded `now`; a job nothing does yet is written with no `steps`; no helmet job exists (no match for "helmet" in `tests/scan-jobs.toml`). — [tests/scan-jobs.toml:1-20, 53-120](tests/scan-jobs.toml)
- `surface_edit::covered` already finds the scan under a surface (foot inside, within reach, facing within 45°, on the majority side so "the far side of a thin part" does not count). — [crates/scan/src/surface_edit.rs:153-163](crates/scan/src/surface_edit.rs)
- Hard rule: model decisions use exact geometry; meshes only for display, export, previews. — [AGENTS.md](AGENTS.md)

### Inferences
**The check (`trimmed.check`, same fields for both routes; band = max(trim tolerance, median boundary edge h)):**

| Group | Field | How (exact geometry) | Clean when |
|---|---|---|---|
| Loops | `closed`, `crossings` (self and mutual), `in_domain`, `winding_ok` | on the pcurves by subdivision, not samples | true / 0 |
| | `least_clearance_mm` | min distance between non-adjacent parts of all loops, through the surface metric | ≥ band |
| Edge vs scan | `edge_off_max_mm`, `edge_off_p95_mm` | each region-boundary vertex → nearest point of the trim edge (3D) | max ≤ 2 × band, p95 ≤ band |
| | `edge_stray_max_mm` | points along the trim edge → nearest boundary segment (the other side of the Hausdorff distance) | ≤ 2 × band |
| Area | `area_mm2`, `region_area_mm2`, `area_bound_mm2 = perimeter × band` | sheet from `measure`; region = area of its triangles' feet on the surface (not the noisy mesh area) | \|difference\| ≤ bound |
| Coverage | `region_outside` (share of region triangles whose middle's foot is outside the trim) | point-in-loops in (u, v) | ≤ ~1 % (boundary triangles) |
| | `sheet_unbacked_mm2` (sheet area with no region triangle under it within reach) | quadrature of `|S_u × S_v|` over the trimmed domain against the region's footprint | ≤ bound; lists what `holes_filled`, inlet filling and `loops_cut` added or removed, in mm² |
| Fit inside trim | `within` (share of region points within τ of the trimmed sheet), `rms`, `max` | feet, restricted to inside the trim | as the fit's own |
| Edge quality | `edges`, `shortest_edge_mm`, `sharpest_joint_deg`, `gap_mm`, `record_tolerance_mm` | from the record | shortest ≥ band; edges in the tens, not hundreds |
| Parametrisation | `stretch_min`, `stretch_max`, `anisotropy_max` | from J over the trimmed domain | reported only |
| Process | `attempt`, `seconds`, kernel validity, STEP round trip | as now | attempt 1 |

Report only: nothing here refuses; a `check.clean: bool` summarises against the bounds, and the warning line says which bound was missed. Because the outline route gets the same block, the two are compared on trim accuracy, which no existing number does (area vs "a disc of the click's radius" is a proxy that rewards any round sheet).

**Why the helmet is a good job.** Free-form doubly curved surface with no analytic answer; a crest whose foot makes concave, narrow inlets in the grown area (the failure that drove rank 11); a thin shell, so the far side lies within a couple of millimetres and wrong-side feet are possible; an open rim, so some click areas meet the scan's own boundary; a public scan with a path already in the corpus convention; and a fixed click script whose history (26 → 43 of 43 for (u, v); 41 → 44 → 43 for the outline) is written down. Its weakness as the *only* job: one object, one scanner, convex dome — the door skin (`door-skin`, flat-ish panel with real holes and steps) and a part with a true interior hole in the clicked area should be added before a default changes.

**The job** (`helmet-trim`, and a twin `helmet-trim-outline` as a record with no target): the 45 clicks as steps `scan.fit_surface {trim: true, trim_in_uv: true}`; checks aggregated over clicks. `scan-jobs` checks read one reply by pointer, so either the xtask learns an aggregate ("share of steps where `/trimmed/check/clean`") or a small report-only command runs the script and replies the aggregate; the first keeps commands honest. Proposed targets (never to be lowered once set; values to be recorded from the first run, shown here as the shape, not as measured facts):
- trimmed: 43 of 43 fitted clicks (as recorded now); untrimmed 0;
- `check.clean` on ≥ 95 % of trimmed clicks; `crossings` 0 on all;
- `edge_off_p95_mm` ≤ band and `edge_off_max_mm` ≤ 2 × band on ≥ 95 %;
- `sheet_unbacked_mm2` ≤ bound on ≥ 95 %, and no single cut lobe above the band in width (the 94.6 mm sliver would show here);
- first-try share recorded (now 0 of 43 for (u, v): try 2 or 4 wins), with a target once the smooth approximation exists;
- median `edges` per sheet recorded; time ≤ the outline route's.

### Gaps
- No run was made: every target above is a proposal; the present values of `edge_off`, `sheet_unbacked` and `least_clearance` on the helmet are unknown because nothing computes them yet.
- How many of the helmet's 45 click areas reach the scan's open rim or contain real holes is not recorded.
- Whether `cargo xtask scan-jobs` can express a per-step aggregate was not checked beyond the header and first jobs of `tests/scan-jobs.toml`.

---

## B4. Criteria for flipping the default

### Takeaway
The flip is a changed default under the project's own rule: it needs the maintainer's decision, a legacy value in the design format so designs saved with the outline route rebuild as they did, and the PR's `Changes a default: yes - …` line. Technically it should wait until the check is clean on the helmet and at least two other real scans, the smooth try wins most clicks, and refusal falls back to the outline route instead of leaving the sheet untrimmed.

### Cited Findings
- "Old designs keep their old result. When a change would alter what an existing design builds, the design format records the old behaviour as a legacy value … New designs get the new behaviour. Do this through a design-format change, not a setting." — [.agents/skills/solidcraft-preferences/SKILL.md](.agents/skills/solidcraft-preferences/SKILL.md)
- "A choice people switch while they work … goes in that tool's options panel … It never goes in Preferences." and "Don't add a preference to keep a disputed or broken behaviour around". — [.agents/skills/solidcraft-preferences/SKILL.md](.agents/skills/solidcraft-preferences/SKILL.md)
- The PR line: `Changes a default: yes - <what changes>, old behaviour kept behind setting <name>`; "A `yes` waits for a maintainer's decision"; `pr-checks.yml` fails a description without the line. — [.agents/skills/solidcraft-preferences/SKILL.md](.agents/skills/solidcraft-preferences/SKILL.md)
- Hard rules: "UX defaults change only after a maintainer talk (legacy value, tool options, `Changes a default:`)"; "One new file per design-format change in `crates/doc/src/format/pending/`". — [AGENTS.md](AGENTS.md)
- The two routes store different things: the outline route makes a Scan Surface feature, a sketch ("Fit Surface Outline") and a Trim feature; the (u, v) route keeps one Scan Surface feature holding the already trimmed sheet as STEP ("one feature, no sketch and no Trim"). — [crates/engine/src/cmd/scan.rs:1886-1942](crates/engine/src/cmd/scan.rs), [crates/engine/src/cmd/scan_tests.rs:1277](crates/engine/src/cmd/scan_tests.rs)
- The plan's own condition: "the default flips only once that stays clean." — [SCAN-PLAN.md, open order item 7](SCAN-PLAN.md)

### Inferences
**Technical gate (all of):**
1. `trim_check` exists for both routes and is in the reply; the helmet job and at least two more (the door skin; a part whose clicked area has a real hole and a concave edge) are in `tests/scan-jobs.toml` with recorded values.
2. On those jobs the (u, v) route is clean (B3 bounds) on ≥ 95 % of clicks for several consecutive recordings, is never worse than the outline route on `edge_off` and `sheet_unbacked` for the same click, and trims every click the outline route trims.
3. The smooth (approximating) loop wins on the first try for most clicks; polyline sheets with hundreds of edges are the exception and are said in the warning.
4. A (u, v) refusal falls back to the outline route (today it keeps the sheet untrimmed by design, for side-by-side measuring), so no click that trims today stops trimming.
5. STEP export/import, save/reopen number-for-number, undo as one step, and at least one downstream operation on the trimmed sheet (thicken or offset, trim again, mesh export) pass on helmet sheets — the "could not be read back from STEP" class must be gone, not just turned into a refused try.
6. Timing no worse than the outline route (32 s vs 48 s recorded on the helmet).

**Process gate:**
- Whether it is a "changed default" in the skill's sense is arguable (a more correct result from the same button is listed under "Not defaults: bug fixes and more correct results"), but the outcome differs visibly — one feature instead of three, no editable outline sketch, a different trim line — and AGENTS.md says UX defaults change only after a maintainer talk; treat it as `yes`.
- Legacy value: Scan Surface features are stored results, so an existing design does not re-run the fit on open; what needs the legacy value is anything that *replays* `scan.fit_surface` (Refit to Scan, a recorded command, a macro/agent script relying on the Outline sketch and Trim feature existing). The format change records which route a Fit Surface step used; steps without it mean the outline route. One file in `crates/doc/src/format/pending/`.
- The switch for people who want the old behaviour while working (an editable outline sketch is a real reason) belongs in Fit Surface's tool options, not Preferences; the command keeps `trim_in_uv: false` as an explicit value so scripts can pin it.
- PR line: `Changes a default: yes - Fit Surface with Trim trims in the surface's own (u, v) and keeps one feature, old behaviour kept behind setting <the Fit Surface option / the legacy value's name>`.
- Loss to state plainly in the talk: the outline route leaves a sketch the user can edit and re-trim; the (u, v) route's trim is baked into the kept sheet. An "edit trim" path (re-run with a different region, or convert the trim loop to a curve on the surface) should exist or be scheduled before the flip.

### Gaps
- Whether Refit to Scan or any other command replays `scan.fit_surface` with `trim` (and so truly needs the legacy value) was not traced; `scan_refit.rs` was not read.
- The maintainer's view is unknown; nothing in the repo records a discussion of this default.
- "Several consecutive recordings" and "95 %" are proposals; the plan says only "stays clean".
