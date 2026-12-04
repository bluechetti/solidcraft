# Scan to CAD: research on the eight biggest gaps

Written 2026-11-27 against `main` at b97479150b. For each gap: what the code does now, the cause
(**confirmed** when measured or read directly in the code, **likely** when inferred), the fixes
ranked by payoff, and how to check each fix. The ground rules hold throughout: the papers below are
read for their methods only. No GPL code (OpenCASCADE, FreeCAD and the rest) was opened, and none
should be.

Two scans the gaps were reported on, the car rim and the Artec water pump, are not on this Mac. The
benches read `/proc`, so they were run on the Linux machine. Items 2 and 3 were reproduced here on
synthetic parts and their causes traced to the line. Item 1's cause is read from the code, but how
much each part of it costs needs the rim. Items 5–8 are causes inferred from the code, with
literature for the fixes.

**At a glance**

| # | Gap | Cause | Status |
|---|---|---|---|
| 1 | Rim at 97.8 % | Each patch fitted alone: 4 free points per patch, sides fixed from 7 samples, no parameter correction, G0. The crate's own `net_fit.rs` and `network.rs` already do this better | read in code |
| 2 | >~40k patches can't be kept | The 4M-item budget on records read from outside (`brep.rs:26`); a wrap is re-read from its own STEP, at ~110 items a patch | **reproduced** |
| 3 | Pump refused | `tidy`'s flips check new edges against a stale map, so two flips can make one edge of four faces on a thin wall | **reproduced, fix tested** |
| 4 | "3 of 6 parts wrong" | The 14 RulerCraft parts all pass today, but only on volume; the six named parts are not here | re-run |
| 5 | Multi-feature prisms | Global slab cutting, add-only rest rounds, a kernel join refusal | inferred |
| 6 | Loft, sweep, helix | Readers exist and are proposed; they miss non-round sections, curved spines and non-spring helices | read in code; notes are stale |
| 7 | Shells and draft | The shell needs a paired inner face for every wall; a drafted prism off the grid isn't built in its own frame | read in code |
| 8 | Fine noisy and faceted scans | Settings fixed per triangle, not per mm; faceted CAD meshes handled as if noisy | inferred |

---

## Speed with the same results: where the time goes and what to do (code read, 2026-12-02)

Asked for by the user: the slowest parts of scan to CAD made faster with no loss of accuracy.
Read in the code on the Air (scan-gaps 040105b637); **nothing built, run or timed**, so every
gain is an estimate and each idea names the check that would prove it. Rows 39–46 in SCAN-PLAN.md.
"Identical" means the reply or mesh is the same bit for bit, to be held by an equality test
before and after.

### Wrap on the own scan (1,497 s, 27 GB): the fallback is the cause, the meshing the symptom
- The held reduction sticks at 30,665 patches at any budget (above, "Wrap under its cap"). At
  those scales every rule that reads the budget passes (`reaches`, `covered`, the needle rule,
  `reduce.rs:685-760`), so only the budget-free ones can still refuse: the rim pinch
  (`reduce.rs:629`), rim to rim only to an end point (`:528`), the 5° corner floor `HELD_FLOOR`
  (`:716`), the turn-over test (`:679`), the link condition (`:660`), points locked on
  three-face edges (`:424`). A guess, not confirmed: rim strips one triangle wide, which can
  never collapse.
- Wrap then falls to the unheld reduction (`wrap_scan.rs:292`), which has no needle or sliver
  guard; `wrap_scan.rs:2136` notes such slivers make the mesher split their long sides without
  end. That is the likeliest reason `export_mesh` takes 15 minutes and 27 GB.
- **Fix:** count the collapses each rule refuses on the own scan; let the rule that holds them
  go within the budget; when no held try fits, keep the tightest held try, not the unheld one.
  Accuracy rises (53 mm at p99 today). **Check:** the own scan's Wrap inside 600 s and 8 GB,
  p99 within a few tolerances; the pump and the rim as now.
- Identical, small:
  - `FIT_TRIES` is 12 (`wrap_scan.rs:53`), not 5 as written above; two tries at a larger scale
    with the same count mean no budget will help: stop there.
  - The scan's tree is built twice (`wrap_scan.rs:2089`, `:2090`); `Under` can borrow the first.
  - `feet` (`wrap_scan.rs:782-801`) and `distances` (`:2212-2231`, run twice a round) each build
    a tree of the same patch grids: one tree a round.
  - The drawing check (`scan_wrap_scan.rs:163`) builds the whole Standard mesh, holds plan and
    mesh together (`body.rs:2875-2876`) and throws it away: mesh face by face and drop each, or
    keep the plan for the view. The view's plan is lenient where export is strict, so the second
    way needs the same refusals shown on the long-thin-face parts first.
- Not identical (goldens may move, budgets still held): later rounds going on from one tight
  first reduction, loosened per round, not from the scan each time (`wrap_scan.rs:2126`). Up to
  six full reductions saved on a wrap under its cap.
- Not traced: the wrap goes to STEP text and is read back by the feature
  (`scan_wrap_scan.rs:174-177`, `eval.rs:2929`), then measured again by the verdict.

### Rank 39, measured and built (2026-12-02): the holes hold it, not the rim's strips
Runs: `~/Projects/scan-audit/runs/row39-2026-12-02/` on the Pro; jobs `row39-*`. The reducer now
counts the collapses it refuses by rule (`reduce::Refused`, `Kept::refused`), and
`wrap_reduction_times` prints them with `SOLIDCRAFT_WRAP_REFUSED=<scale>`, with the pieces and the
loops of open edge of the scan and of what is left.
- **The own scan** (8,019,682 triangles, 4 m): 19 pieces, one of 7.4 M triangles; 92,360 open
  sides in **1,219 loops** (743 of 20 sides or fewer, 1,129 of 100 or fewer). The guess above
  (rim strips one triangle wide) was wrong, and so was "the rule that holds them".
- **Budgets × 100,000:** 14,313 triangles left, 36,830 patches. Refused: a corner under 5°
  345,634, a face turned 139,190, the link condition 19,075, the pinch 10,855, slivers 112,
  uncovered 45, **far from the scan 0**. Of the 1,219 loops 1,074 are down to three sides, which
  nothing can collapse; 11,461 of the 14,313 triangles touch the rim. A hole keeps its ring of
  triangles whatever the budget (a sphere with b triangular holes needs 5b − 4 triangles at the
  least), so no rule can be loosened: the cap cannot be reached with every hole kept.
- **Built:** the tries stop once budgets twice as large still lay nine tenths of the patches
  (`STALL`), and that earlier held try is kept over the cap (up to `MOST_HELD` = 60,000 patches),
  not the unheld reduction. One round's reducing on the own scan: 14 reductions → 4, its points
  within 65.2 → 12.5 mm of the scan.
- **End to end, release CLI** (the Pro, another session's `wrap-fast` running beside it):

  | The own scan's Wrap, tolerance 0.1 | Recorded 2026-12-01 | 2026-12-02 |
  |---|---|---|
  | Time | 1,497 s | 379 s |
  | Peak | 27.3 GB | 21.8 GB |
  | Scan within 0.1 mm | 30.9 % | 40.1 % |
  | p99, max | 52.9, 109.7 mm | 12.7, 61.9 mm |
  | Patches | 25,944 | 29,769 |
  | Validity check, failed tests | 398 (the Pro's run of 12-02) | 264 |

  The pump's Wrap is the same to the last digit (11,806 patches, 0.5704103788467271 within, p99
  2.8256530776807023; 362 s beside the other job, 243 s recorded alone).
- **Tried and taken out: the small holes filled first** (`holes::fill_rings`, holes up to 12
  median edges across: 959 filled in 3.9 s). The reduction then came under the cap, but only at
  budgets × 3,003 (1.2 m): 5,208 triangles, its points 73.8 mm off the scan, and the wrap refused
  ("joined the two sides of a wall"). The 260 larger holes still set a floor near the cap. A cap
  of 12,000 is simply far too few for this scan; under it is worse than over it.
- **Left:** the reply's warning says "the most patches bounded the wrap" of a wrap that is over
  them (the engine's file, in the Pro's hands on `wrap-speed`); the 21.8 GB is the drawing check.

### The wrap's 21.8 GB is the verdict's, not the drawing check's (measured, 2026-12-03)
With the held reduction kept, the own scan's Wrap stays under 6.5 GB for its first 375 s and
climbs to 21.8 GB in its last 15. `doc.open` of the saved wrap and `scan.verdict` alone
(`runs/row39-2026-12-02/verdict/`): 22.4 s, peak 20.8 GB. The verdict meshes the model within
`(tolerance / 4).min(FINE_CHORD)`, a thousandth of a millimetre whatever the model's size
(`cmd/scan.rs`, `FINE_CHORD`), then `deviation::measure` and `deviation::facing` each built
trees with their own copies of every triangle's corners (in the mesh's order and again in the
tree's while building; `facing` 26 trees of them).
- **Built (27f5840897):** the trees read the model's own triangles (`TriangleTree::over`, built
  without the copies; `over_some` for `facing`'s 26). The same trees, so the same numbers: the
  verdict's reply on the own scan's wrap is identical, 22.4 → 18.3 s, peak 20.8 → 17.3 GB.
  Less than hoped: the mesh itself is most of it.
- **Left:** the fine mesh measured against a batch of faces at a time and dropped (the plan kept,
  `TessPlan::evaluate` by range; `measure`, `facing` and `places` each taking the least over the
  batches). The same distances; the side of a point exactly as far from two faces may be read
  from the other. Or the chord by the model's size (not the same numbers).
- **Test:** `cargo test -p solidcraft-geom --lib a_tree_over_a_shared_mesh_finds_what_its_own_copy_finds`

### The verdict on exact faces: measured, not viable as the kernel is (2026-12-03)
The idea: a coarse mesh only finds the faces near each scan point, the kernel's exact solve
(`Body::nearest_face_within`) gives the distance. Timing `verdict_exact_cost` (branch
`verdict-exact`, `crates/engine/src/cmd/scan_tests.rs`) on the own scan's saved wrap (29,769 faces,
5.5 m across, 4,054,154 scan points, tolerance 0.1), release build on the Pro:

| Chord | Triangles | As a mesh | Meshed | Measured | Points within the chord of the tolerance / of 3 tolerances / of the surface |
|---|---|---|---|---|---|
| 0.025 | 10.1 M | 0.42 GB | 4.0 s | 1.6 s | 296,837 / 131,953 / 681,111 |
| 0.01 | 23.9 M | 0.98 GB | 4.3 s | 1.7 s | 117,203 / 52,781 / 369,581 |
| 0.0025 | 40.3 M | 1.64 GB | 6.1 s | 2.8 s | 29,247 / 13,331 / 111,818 |

- **The exact solve: 139 ms a point** among the faces within the chord-0.025 distance (slowest
  1.1 s), and **124.5 ms a point on 14 threads**: the kernel's point queries do not run side by
  side (a lock, likely; not found yet). Every point: 140 hours; the points near a line alone 15.
  Not viable until the query is both faster and parallel.
- **The exact distances lie up to 0.126 mm from the chord-0.025 mesh's** (4,003 points; 1 with no
  face within the mesh's distance plus twice the chord). Either the mesh is farther than its chord
  from the faces somewhere (wrap patches), or the exact solve stops at a face that is not the
  nearest. `clearance_to` relies on the chord bound. To find before trusting either.
- **The mesh is not most of the 22 GB.** At 0.0025 the mesh is 1.6 GB; at the verdict's 0.001,
  likely 2.5 to 3 GB. The rest is the trees over it (a measure tree, 26 more for `facing`, each
  node a 48-byte f64 box per two to four triangles), the copies made while building them, and the
  plan evaluated beside the mesh it makes. Leaner trees (f32 boxes rounded outward, larger leaves,
  one tree with each node's ways marked in place of 26) give the same answers now that ties go to
  the first triangle (`nearest2_first`), and every scan tool's trees with them.

### The 0.126 mm between the exact distances and the mesh: the mesh, at faces that hit the refinement's cap (2026-12-03, Pro)
Measured with `crates/kernel/examples/chord_probe.rs` on the own scan's wrap as it is laid now
(30,853 patches, 5,467 mm across; the patches from `wrap_bench`'s `WRAP_DUMP`, sewn as Wrap Scan
sews them, meshed by `Body::mesh` as the verdict meshes its model). Every triangle's middle is
measured to its own patch by the probe's own closest point (a grid, then Gauss-Newton), not the
kernel's.

| Chord asked | Triangles | Faces whose mesh lies past the chord | Worst | The plan's own `over_tolerance` |
|---|---|---|---|---|
| 0.025 | 10,959,882 | 92 (53 past two chords, 31 past five) | 2.13 mm | 106 faces, worst sag 2.95 mm |
| 0.0025 | 39,833,129 | (158 past 0.0055 mm) | 2.13 mm | 197 faces, worst sag 2.94 mm |
| 0.001 | 39,833,129 (the same mesh) | (158 past 0.0055 mm) | 2.13 mm | 197 faces |

- **It is the mesh.** The faces past the chord each have 40,0xx triangles: the sag refinement
  stopped at its cap (`MAX_REFINE`, 20,000 points a face, `Cap::Refine`). They are the wrap's
  folded and wavy patches, 0.1 % of its area: 105 faces off by more than 0.025 mm, 43 by more than
  0.1, 16 by more than 0.3, 3 by more than 1.
- **The mesher says so and nothing reads it.** Each such face is in `PlanStats::over_tolerance`
  with its measured sag. `Body::mesh` drops the stats; the verdict's "distances read are the
  surface's to a thousandth of a millimetre" and `clearance_to`'s `chord` take the chord asked.
- **The exact solve is right.** `Body::nearest_face_within` at 300 triangle middles (the 150 worst
  faces and 150 across the rest), against the probe's own closest point: the same at 251, nearer
  at 49 (another patch nearer than the triangle's own), never farther, never none (130 ms each).
- **The chord has a floor.** Never finer than a millionth of the body
  (`solidcore-tess/src/tolerance.rs`): on this 5.5 m wrap 0.0055 mm, so the verdict's 0.001 mm
  and 0.0025 mm give one and the same mesh. Harmless against 0.1 mm, but not what the comment says.
- **To do:** the mesh given with what it really holds (the chord used, and the faces over it with
  their sag), and the verdict to read that: say the faces and how far, and give `clearance_to` the
  bound that is true at the points it asks about. The share within the tolerance moves by 0.1 %
  of the area at most; a deepest or nearest distance can be off by the worst sag.


### The verdict's trees: one, built once, its nodes 36 bytes; faces evaluated a batch at a time: 17.0 to 9.1 GB, 26 to 17 s (2026-12-03, Pro)
Measured first, on the own scan's wrap as saved by the thinning-first Wrap (55,469,569 triangles
at the verdict's chord; `runs/wrap-speed-2026-12-02/verdict/`, resident memory read at each
stage): 2.4 GB with the design open, 8.5 after the model is meshed, 17.8 after `measure_over`,
a peak of 19.8 in `facing`. The mesh itself is 2.3 GB of that; the trees were the 9 GB on top:
a node was 64 bytes, the halves of a tree split side by side were joined into a new list at
every level (all the nodes copied again each time), and `facing` sorted the same triangles into
26 more trees.
- **Built:** `TriangleTree` nodes hold their box in single precision, each side rounded outward
  (36 bytes); a tree's nodes are made once at their greatest count and each half writes its own
  part; `TriangleTree::over_kinds` takes each triangle's kind and every node knows the kinds
  under it, so `nearest_of(p, kinds, reach)` finds in the one tree what a tree of those
  triangles alone found. `deviation::Model` is that tree with the faces' 26 ways as kinds:
  `measure_on` and `facing_on` share it, and `facing` no longer searches past its reach or
  past the face it already has.
- **Ties:** `nearest` now gives, of triangles exactly as near, the first in the mesh (the rule
  `verdict-pieces` has as `nearest2_first`), so the answer does not depend on how the tree was
  built. A point over an edge is as far from the faces on both sides; which of them it was read
  against was whichever the search met first.
- **Result, same file:** peak 19.8 → 13.1 GB, `scan.verdict` 26.1 → 16.9 s. The reply is the
  same but for the areas of three places, 0.012 % smaller (128,409 → 128,393 mm²): the ties.
  Run with the old rule in the new tree they differ from the old trees' too (128,408): the
  areas always turned on which of two equal faces was met first.
- **The meshing stage, measured:** 2.4 GB before the plan, 5.0 with it (its lists are 1.1 GB;
  the rest is what the mesher freed, still resident), 6.2 with every face's points evaluated,
  8.4 once they are joined into the 2.3 GB mesh. **Built:** `TessPlan::evaluate` evaluates and
  joins 1,024 faces at a time (`EVALUATE_BATCH`); a body of fewer is evaluated as before. The
  stage ends at 7.2 GB, the verdict's reply the same.
- **Resident is not what is held:** a freed list stays in the resident figure (`ps`) on macOS;
  the 1.3 GB of centres a tree is split by is still counted after it is dropped. By the
  footprint (`top`'s MEM, what Activity Monitor shows; `verdict/foot.sh`) the verdict's peak is
  **17.0 GB before all of this and 9.1 GB after** (resident 18.5 and 10.9).
- **What is left of the 9 GB:** the design open (2.4), the mesh (2.3), the plan while it is
  evaluated (1.1 and what the mesher left), the tree (1.5; 1.5 more while it is built). Lower
  than that is a coarser chord (`FINE_CHORD` asks a micron of a model 5.5 m long, 55 million
  triangles; not the same numbers) or `verdict-pieces`' mesh a run of faces at a time.
- **Checked:** `cargo xtask fast -p solidcraft-geom -p solidcraft-scan` 1,114 tests pass; the
  engine's scan, compare, deviation and verdict tests 364 of 365 (the one,
  `edit_surface_command_stays_within_its_budget`, a timing that fails without this too);
  `cargo test -p solidcore-tess` in `solidcore/` passes.
- **Tests:** `cargo test -p solidcraft-geom --lib compare` (`a_tree_of_kinds_finds_what_a_tree_of_each_kinds_triangles_finds`,
  `of_triangles_exactly_as_near_the_first_in_the_mesh_is_taken`).

### The verdict names the model's faces its mesh lies off; its mesh within a tenth of the tolerance (2026-12-03, Pro)
- **Built:** `Body::mesh_measured` gives the mesh with the faces the mesher measured past the
  chord (`PlanStats::over_tolerance`, which `Body::mesh` drops). `scan.deviation` replies
  `model_mesh_off {faces, worst, share}` for those farther off than a quarter of the tolerance
  (the share is of the surface those faces are; the part of each that lies off is far less:
  0.1 % of the area where 0.3 % of the faces were named, above), and `scan.verdict` says it as
  the issue `model_mesh_off`, which does not fail the verdict. On the own scan's saved wrap:
  295 faces, the worst 9.70 mm, those faces 11.6 % of the surface.
- **The chord by the tolerance, not a micron (measured):** same wrap, tolerance 0.1 mm.

  | chord | footprint | `scan.verdict` | scan within | model within | worst place |
  |---|---|---|---|---|---|
  | 0.001 asked (0.0055, today) | 9.0 GB | 17.6 s | 30.10 % | 22.7 % | 128,393 mm² |
  | tolerance / 10 (0.01) | 5.7 GB | 12.9 s | 30.12 % | 21.4 % | 128,576 mm² |
  | tolerance / 4 (0.025) | 3.9 GB | 8.7 s | 30.21 % | 21.9 % | 129,612 mm² |

  The scan's share moves 0.03 of a point at a tenth of the tolerance. The model's share moves
  over a point and not one way: it is read at places sampled off the mesh's triangles, so
  another mesh is another sample (`deviation::places`); that share carries about a point of
  sampling noise today, whatever the chord. Runs: `runs/wrap-speed-2026-12-02/verdict/chord.sh`.
- **The model's share was not sampling noise.** `deviation::places` took the middles of evenly
  spaced triangles of a mesh finer than its places, each standing for its own area alone; it
  now takes the small triangles a run at a time, a place standing for the whole run, never
  across two faces. With that the wrap's model share still reads 22.3 / 19.5 / 21.6 % at the
  three chords: it follows the faces meshed off (295, 259 and 199 of them, 11.6 / 23.5 / 15.9 %
  of the surface), which differ at each chord. The wrap's folded patches, not the chord.
- **Clean models, same three chords** (`verdict/clean.sh`, recipes' stages with their models
  built): holes, housing and pipe read the same to four places; the spring's model share
  77.51 → 77.59 %, the manifold's 6.31 → 6.43 %; the scan's shares the same; the verdict
  2.78 → 1.04 s on the manifold, 0.77 → 0.12 s on the spring.
- **Built:** the verdict's model is meshed within a tenth of the tolerance
  (`CHORD_OF_TOLERANCE`), not a micron. Own scan's wrap: 9.0 → about 6 GB, 17.6 → 12.7 s.
- **Test:** `cmd::scan::tests::faces_meshed_farther_off_than_a_quarter_of_the_tolerance_are_named`,
  `deviation::tests::places_on_a_fine_mesh_stand_for_all_of_its_surface`. Engine and scan tests of scan,
  deviation, verdict and places: 461 of 462 (the same timing test).

### The wrap's faces that mesh off: the whole fit was thrown away for two patches that folded (2026-12-03, Pro)
Why a few hundred of the own scan's wrap's faces cannot be meshed closely, researched on its
patches (`wrap_bench`'s `WRAP_DUMP`, `WRAP_COARSE`; `runs/wrap-speed-2026-12-02/folds/`).
- **What the patches are like:** of 30,853, in 3,161 the normal turns more than 90° from the
  patch's own mean, in 9,851 more than 60°; a third rise more than a fifth of their size off
  their corners. The faces that mesh off are among these (78 % of them turn past 60°).
- **Not thin walls, not the wrong side:** 98.2 % of the coarse mesh's area faces as the scan
  nearest it does; 2 % of the scan has its other side within 7 mm. Choosing each scan point's
  patch by which way it faces (tried in the fit) changed nothing here.
- **The folds in the coarse mesh are the scan's:** at 86 % of its edges folded past 135° (1,162,
  7.4 % of them, 1 % of the area, median 5.7 mm long) the scan's normals within reach point all
  ways. Features a few millimetres across, far smaller than a patch on a scan that asks
  1,097,497 patches of the 60,000 a wrap may have.
- **The cause of most of it:** the fit of the whole network (`refit`: least squares with a
  bending weight, which is what smooths the patches laid one by one) returned nothing when any
  net still folded after mending. Two of 30,853 did, so every patch stayed as laid, and the
  25 s the fit took bought nothing.
- **Built:** a net that still folds is laid as it was before the fit, its sides with it, and
  the nets beside it checked again (`UNFIT_ROUNDS`); the rest keep their fit. Same build, one
  run each:

  | | fit thrown away | fit kept |
  |---|---|---|
  | scan within 0.1 mm of the patches (Wrap's own) | 43.5 % | 57.3 % |
  | verdict: scan within / model within | 42.9 % / 39.7 % | 46.5 % / 44.3 % |
  | faces meshed past a quarter of the tolerance | 141, up to 7.08 mm | 24, up to 0.69 mm |
  | validity tests failed | 301 | 30 |
  | triangles at chord 0.01 | 24.1 M | 13.6 M |
  | patches turning past 90° / 60° | 3,161 / 9,851 | 2,165 / 5,190 |
  | Wrap Scan, peak footprint | 209 s, 7.8 GB | 204 s, 6.8 GB |

  (Times with another session compiling on the machine, load 70: against each other only.)
- **Left:** 2,165 patches still turn past 90°: the scan's small features under patches too
  large for them. That is the cap (18 times more patches asked than a wrap may have), not the
  fit; the layout by features (creases kept as patch sides) is what would address it.
- **Checked:** `cargo xtask fast -p solidcraft-scan`.

### A capped wrap's coarse mesh: its small holes closed and its triangles made even (2026-12-03, Pro)
What is left after the fit is kept (above): patches that curl, faces the mesher cannot follow,
a body that fails validity. Researched on the own scan (`runs/wrap-speed-2026-12-02/folds/`).
- **Tried and dropped, each measured:** choosing each scan point's patch by which way it faces
  (no change: the scan has one side); stiffening and then flattening a net that turns past 80°
  as one that folds is (more faces meshed off, 28 → 47, and 54.9 % within, not 57.6); the
  coarse mesh from Remesh's even grid (66–75 % within but 99 % of the scan only within 29–39 mm,
  and a body that would not sew: vertices where two sheets touch).
- **What the coarse mesh is:** 12,273 triangles, 5,347 of its 7,012 vertices on a rim. 1,219
  rims; 1,117 of them of four vertices or fewer, 1,154 shorter than 200 mm. 84 % of the
  triangles touch a rim, 47 % have an angle under 20°, and 88 % of those touch a rim. The
  reduction keeps every hole's rim, so cut to the most patches it is rings of slivers round a
  thousand small holes; what is left of it follows the scan's features in crumples.
- **Built (`scan/src/even.rs`, `wrap_scan::evened`: a capped wrap's coarse mesh, when a quarter
  or more of its triangles have an angle under 20°):**
  1. Holes no wider than a side of its triangles are closed (`close_small_holes`: a rim round a
     hole, not round the outside of a small piece). The command replies `holes_closed`.
  2. The mesh is made even (`even`): sizes from the mesh itself, graded; long sides split,
     short ones collapsed, sides flipped to even the corners, vertices relaxed along the surface
     and put back on the scan; into about as many patches as the reduction would have laid.
     A crease is where the scan's own normal jumps between two triangles' middles, not where a
     coarse mesh merely turns (it turns as much on any rounded part); creases and rims keep
     their line and their corners; a jag or a crumple smaller than half the size asked is
     passed over, and a triangle may turn if it then faces as the scan under it does.
- **Own scan, Wrap Scan as a command, same day's build each:**

  | | before today | fit kept | evened, default | evened, `max_patches` 60,000 |
  |---|---|---|---|---|
  | patches | 30,670 | 30,670 | 30,834 | 52,215 |
  | scan within 0.1 mm of the patches | 43.5 % | 57.3 % | 66.5 % | 85.8 % |
  | 99 % of the scan within | 8.80 mm | 8.66 mm | 11.50 mm | 1.23 mm |
  | farthest | | 73 mm | 109 mm | 12.3 mm |
  | verdict, scan / model within | 42.9 / 39.7 % | 46.5 / 44.3 % | 52.5 / 51.5 % | 64.3 / 63.5 % |
  | faces meshed past a quarter of the tolerance | 141, 7.08 mm | 24, 0.69 mm | 11, 0.31 mm | 3, 0.05 mm |
  | validity tests failed | 301 | 30 | 13 | 12 |
  | holes closed | | | 1,093 | 1,054 |
  | time, peak footprint | 209 s, 7.8 GB | 204 s, 6.8 GB | 144 s, 5.6 GB | 166 s, 6.5 GB |

  (Times against each other only: another session's builds ran beside the first two.)
- **Only a reduction that is mostly slivers:** a closed blob's capped reduction (6 to 12 % of
  its triangles slivers, no rim) held 99.5 % of its scan and, evened, 99.47 %
  (`the_whole_network_fitted_at_once_holds_the_scan_at_a_capped_patch_count`): its sizes follow
  the scan's detail more closely than even ones do. The own scan's is 47 % slivers.
- **The tail at the default, found and mended:** as first built, 99 % of the scan lay within
  11.5 mm, not 8.7, and the farthest point 109 mm off. Every 20th scan point measured
  (`wrap_bench`'s `WRAP_FAR`): 93 % of the points more than 5 mm off, and all of those more than
  20 mm off, are where the coarse mesh has no surface at all, in the old wrap as in the new;
  the new one had more of them beyond 20 mm (0.29 % of the scan, not 0.16 %), on the small pieces
  that lie apart and within 15 mm of the rim. Two causes in `even`: a small piece's last
  triangles could be collapsed away, and a rim's vertex gave way wherever both its sides were
  under half the size asked (up to 20 mm). Now a piece's last triangles stay and a rim gives
  way by no more than 0.15 of the size (`RIM_OFF`). Wrap Scan as a command after it:

  | | fit kept | evened, default | evened, `max_patches` 60,000 |
  |---|---|---|---|
  | patches | 30,670 | 30,800 | 52,541 |
  | scan within 0.1 mm | 57.3 % | 66.9 % | 86.1 % |
  | 99 % of the scan within / farthest | 8.66 / 73 mm | 8.30 / 73 mm | 1.21 / 12.5 mm |
  | verdict, scan / model within | 46.5 / 44.3 % | 52.7 / 51.6 % | 64.9 / 64.2 % |
  | faces meshed past a quarter of the tolerance | 24, 0.69 mm | 8, 0.80 mm | 5, 0.13 mm |
  | validity tests failed | 30 | 9 | 2 |
  | time, peak footprint | 204 s, 6.8 GB | 142 s, 5.7 GB | 184 s, 7.1 GB |

  The table above this one is the first build's.
- **Left, in order:** (1) the scan's parts the coarse mesh has no surface for (2 % of it more
  than 5 mm off, old and new): the reduction's; and sizes by the fit's own error, finer where
  the patches miss; (2) the holes are closed after the
  reduction has spent its triangles on their rims; closed before it, the triangles go to the
  surface; (3) a wrap that meets its tolerance is not evened: its patches' corners are as they
  were (39 % with one under 30°); (4) the 12 validity failures left.
- **Tests:** `even::tests` (needles made even; a ridge kept; only holes smaller than asked
  closed). `cargo xtask fast -p solidcraft-scan`, the engine's wrap and scan tests.

### What is left of the capped wrap, researched: close the holes before reducing; the cap, not the fit, sets the result (2026-12-03 night, Pro)
Measured on the own scan with `wrap_bench` (experiments not kept in the code;
`runs/wrap-speed-2026-12-02/folds/cover*.sh`, `first.sh`).
- **Where the scan is left bare:** the held reduction, not the fit. Scan points farther than
  5 mm from the coarse mesh: 24.4 % at `max_patches` 12,000 (budgets scaled 196 times, 19.6 mm),
  0.05 % at 60,000 (scaled 20 times). The patches' fit brings most back; the 2 % it cannot are
  what was reported as the tail.
- **The cap does not do what it says, because of the rims.** Asked 12,000 it lays 30,853 (the
  holes' rims cannot be reduced), 99 % within 8.2 mm; asked 30,000 it lays 28,866 by the unheld
  cut, 99 % within 51 mm; asked 60,000 it lays 53,317, 89.6 % within the tolerance, 99 % within
  0.55 mm. The rims take about 30,000 patches whatever is asked.
- **Holes closed before the reduction** (`close_small_holes` on the working scan, 40 mm: 1,074
  closed in 0.1 s), nothing else changed, no evening:

  | `max_patches` | patches laid | within 0.1 mm | 99 % within | farthest |
  |---|---|---|---|---|
  | 12,000 | 12,495 | 17.1 % | 148 mm | 320 mm |
  | 30,000 | 26,402 | 70.5 % | 2.14 mm | 10.3 mm |
  | 60,000 | 48,544 | 91.1 % | 0.41 mm | 5.5 mm |

  The cap is then kept, and 26,000 patches do more than 31,000 did (66.9 %, 8.3 mm). 12,000
  cannot hold this scan at all; they only seemed to because 30,853 were laid.
- **Evening costs accuracy wherever the reduction is sound.** On top of holes closed first:
  64.5 % not 70.5 at 30,000, 88.1 % not 91.1 at 60,000; without them at 60,000, 85.5 % not 89.6.
  It mends shape (triangles under 0.35: 843 not 1,511) and was a gain only on the reduction the
  rims had wrecked. A reduction by error puts its triangles where the error is; even ones of the
  same number do not.
- **The validity failures:** 9 at the default: 5 corners where a patch's two sides are
  parallel, 2 nets that double back, a gap of 0.0034 against 0.0027, a face with sides that
  partly coincide. About 50 patches have a corner under 2° or over 178°, whatever the cap or
  the evening (49 to 74); their shortest side is about 1.3 mm where patches are 4 to 8: the
  coarse mesh's few triangles far smaller than their neighbours, which nothing collapses
  because a crease or a rim holds their vertices.
- **The sharp sides left are real:** 92.5 % of the coarse mesh's sides that turn past 40° lie
  in chains longer than five triangle sizes (the wall's ribs), and 93 % of its slivers lie
  along them: the narrow bands between two bend lines, which are thin whatever lays them.
- **Recommended, in order:** (1) close the holes smaller than the triangles the cap affords
  before the reduction, in place of after it; (2) a wrap that cannot reach its tolerance takes
  the most patches a wrap may have, and says what a smaller number would have held; (3) keep
  the evening for a reduction that is still mostly slivers after (1), expected rare, and check
  it is not worse before keeping its result; (4) collapse a triangle far smaller than those
  round it even at a crease or rim (it moves the crease by less than a tenth of the size), for
  the degenerate corners. Not researched: wraps that meet their tolerance.

### Built: holes closed before the reduction, the most patches when the tolerance is out of reach (2026-12-03 night, Pro)
The four steps recommended above, built (`wrap_scan::without_small_holes`, `wrap_core`;
`even::without_degenerate`; `scan_wrap_scan.rs`). Own scan, Wrap Scan as a command:

| | default (takes 60,000) | `max_patches` 30,000 |
|---|---|---|
| patches, holes closed | 48,647, 1,034 | 25,907, 1,077 |
| scan within 0.1 mm of the patches | 91.4 % | 69.7 % |
| 99 % of the scan within / farthest | 0.39 / 6.0 mm | 2.26 / 11.0 mm |
| verdict, scan / model within | 71.1 / 70.3 % | 57.9 / 57.2 % |
| faces meshed past a quarter of the tolerance | 11, 0.26 mm | 9, 0.35 mm |
| validity tests failed | 12 | 8 |
| Wrap Scan, peak footprint | 216 s, 5.7 GB | 186 s, 4.8 GB |

(Times with other sessions' jobs running beside them.) The day began at 43.5 % within, 99 %
within 8.8 mm, 301 validity failures.
- **The validity failures, found and mended: the body passes the kernel's check.** Each patch
  asked alone (`kernel/examples/net_validity.rs`, 48,480 in 78 s): the check refuses a net for
  two things a fitted net does. Its control points double back: two successive steps of a row
  or column lean more than about 170° against each other (the twelve refused were the twelve
  past 170°, cosine under -0.985, and no other net was). Or a corner is flat: its two sides
  within half a degree of one line (six). Both are the fit's bending of the sides, not the
  coarse mesh's triangles, so `without_degenerate` had not touched them. `refit` now mends a
  net that fails either (`checks_out`, at 160° and 2°) as it does one that folds: stiffer, then
  its sides straight, then as it was laid. After it no patch is refused for either, the whole
  body's check passes, and the wrap holds as much (91.4 %, 99 % within 0.40 mm).
- **Checked:** scan tests 555 of 555; the engine's wrap, scan and schema tests 1,356 of 1,357
  (`edit_surface_command_stays_within_its_budget`, a timing that fails without this).

### The held reduction (`Reducer::run`): four identical speed-ups before blocks
1. **Verdicts on threads, taken in the heap's order.** `collapse` (`reduce.rs:621`) split into a
   read-only verdict and an apply; a batch of live entries judged with `par::map`, applied in
   order, an entry whose points an earlier apply touched judged again, the rest put back when
   the heap's top now comes first. The same argument as Find All's seeds (9558ff69a0). Refusals
   change nothing, so the late stage runs fully side by side. Guess 3–6× on the Pro.
2. **A witness for `reaches`** (`reduce.rs:199`, `compare.rs:431`). The question is whether any
   triangle lies within the bound, and mostly one does: keep for each point the triangle that
   last said yes, try the witnesses of the two ends and the fan first, walk the tree on a miss.
   Whichever triangle proves it, the answer is the same. Guess 2–4× on the guard.
3. **The rules that need no tree first.** The guard asks the tree about the point, each face's
   middle and each side's midpoint, and only then runs the needle (`reduce.rs:733-750`) and
   `covered` (`:752-756`) tests. The same tests in another order: most gain where refusals rule
   (the own scan, every `Kept::loosened` re-seed).
4. **The tree's own costs** (`compare.rs:431-466`): a `Vec::with_capacity(64)` per query (`:438`)
   to a fixed array; each child's box distance worked out at push and again at pop; a child over
   the limit pushed anyway; `Node` (`:323`) near 64 bytes with f64 boxes (f32 boxes rounded
   outward, triangles still judged in f64). Guess 1.3–2× together.
5. Smaller: `fan` and `sides` are new `Vec`s per try (`reduce.rs:694-696`) and the turn-over loop
   (`:663-683`) repeats the guard's cross products; `seed` (`:575`) pushes edges one at a time
   where `purge` heapifies; `reduce_within_tolerance` (`:113`) welds and rebuilds on each of four
   tries.
- **Rank 37 as written, corrected.** "Skip the tree when the quadric alone is over the budget" is
  not exact: the quadric is an area-weighted distance to the merged faces' planes, not a bound on
  the distance to the scan. It would refuse collapses the guard allows. Dropped. Reducing in
  blocks keeps the tolerance but changes the mesh; left until 1–4 are timed, which may reach 4×.
- **Check:** `cargo test -p solidcraft-scan --lib wrap_reduction_times -- --ignored --nocapture`;
  a new test in `reduce.rs` that `Reduced` is equal before and after on a fixed scan;
  `sweep.py --timeouts-only`.

### Scan to CAD, Stack It and Find All on the rim (243 s, 123 s, 14.7 s): work done twice
All identical.
- **The verdict four or five times.** `scan.verdict` meshes the model at a quarter of the
  tolerance, builds its tree and measures every scan point (`cmd/scan.rs:1330`,
  `deviation.rs:35`). `to_cad` runs it at the end of `reconstruct_rest`
  (`scan_reconstruct_rest.rs:114`), again on the unchanged model (`:429`), on the wrap (`:447`),
  then one of those again (`:459` or `:499`). `KeptVerdict::current` (`scan_plan.rs:378`) already
  tests the design; it must match the model's name too. Guess 10–40 s on the rim.
- **Each build step measures the body twice.** `with_fit` (`scan_step_fit.rs:24`) samples before
  and after; the before of one step is the after of the last, and each sample meshes the solid,
  builds its tree and works out the scan's `places` again (`:96-118`). Keep the last sample;
  keep the scan's `places` beside `scan_tree` (`scan_select.rs:160`). Guess half the step-fit time.
- **Stack It welds the whole scan for every section.** `section::section` welds on each call
  (`section.rs:126`); Stack It calls it per slab and per step slice
  (`scan_reconstruct_shapes.rs:253`, `:491`). Weld once, call `section_welded`. Guess 5–20 s.
- **Up to 240 slices one after another** (`stack.rs:274`, `section.rs:151`), again per direction
  in `stack::best` (`stack.rs:451`): `par::map` over the slices, the triangles sorted by their
  span along the axis so a plane meets only those it crosses.
- **Find All's set-up on one thread:** `Reading::new` (`segment.rs:180`), `geometry` (`:400`),
  `coarse` (`:817`), `depths` and the seed sort (`:1198-1200`); `coarser`'s carry-back (`:785`);
  on noisy scans `smoothed` (`:980`) calls `reading.on` up to 64 times, each cloning `across`.
  The spans "read: set up" and "read: seed order" time it.
- Not read: the rest rounds' `scan.select {unexplained}` (`scan_reconstruct_rest.rs:17`, `:61`,
  `:75`), likely meshing the solid again; Stack It's sketch, dimension and extrude per slab.

### In the window
- **The drag onto the scan (56.7 ms):** the 39 ms over the free drag is `edit::refit`, each
  frame, on one thread (`dialogs_scan_surface.rs:409`, `:1261-1288`; `surface_edit.rs:222-318`):
  three rounds of 2,500 feet, each up to 12 Newton steps, `basis` allocating at each
  (`:40-57`). The feet on `par::map` as `covered_facing` has them (`:176`), summed in order:
  identical, guess near 25 ms. Then the feet of points no free control point reaches found once
  a drag; `basis` on fixed arrays. **Check:** `edit_surface_drag_frame_times`, a test that the
  refit's control points equal the serial ones, then the onto-the-scan drag joins the 50 ms
  budget test.
- **Wrap and Furring off the window thread (rank 30's other half):** add `scan.wrap_scan` and
  `scan.furring` to `computed_whole` (`deferred.rs:176-205`); a test as in
  `apply_off_thread_tests.rs`. They have no `progress::stage` and no cancel poll
  (`wrap_scan.rs`, `reduce.rs`, `furring.rs`): a stage per round and per reduction, a poll in
  `Reducer::run`.
- Idle frames: the selection's highlight (`scan_selection.rs:49`) and Find All's colours
  (`scan_shapes.rs:155`) are kept. Not checked: the deviation map, the scan's upload, whether
  `Key`'s equality (`scan_shapes.rs:42`) compares pointers or the regions.

## The plan's unresearched items, researched on 2026-12-01 (ranks 5, 13, 14)

SCAN-PLAN.md's open items that had no cause or fix written down. Research only: nothing here is
built yet. The one red test left over, `an_stl_section_is_fitted_with_the_parts_lines_arcs_and_circles`,
is in `tests/KNOWN_FAILING_TESTS` (this fork's mesh sections, on purpose): nothing to research.

### Rank 13, the engine side: `scan.edit_surface` takes 0.19 s (measured, cause confirmed)
- **Measured** on the Air, one control point moved on an 8 × 8 Fit Surface, a 180,000 triangle
  dome: 186–198 ms a call. By stage: `surface::covered` 159 ms, `surface_edit::distance` 36 ms;
  reading the surface, the STEP text, `write_back` with its refresh, and undo are each under
  0.5 ms. On a 3,200 triangle dome: 39 ms (22 + 16).
- **Cause:** both find a foot on the surface for each scan point one by one, on one thread.
  `covered_facing` (surface_edit.rs:163) does it for up to 24,000 triangle middles (three times
  `REFIT_POINTS`), then `distance` (surface_edit.rs:196) again for the 6,162 kept. Each foot is a
  search of 100 guesses and up to 12 Gauss–Newton steps. It runs on every edit while the design
  has a scan, refit or not, only for the reply's rms and max.
- **It is once per OK, not per frame.** The drag (the "very slow" a person felt) was the Air's
  fix, 99 → 16.5 ms a frame. This is what is left when the dialog's OK runs the command.
- **Fix, tried:** the feet found side by side with `crate::par::map` (in order, as
  `network::shade_values` does since 00f2153d84). 190 → **37 ms** (covered 31, distance 6.4) on
  the Air, rms and max the same to the last digit. The patch was not kept (the Pro's file).
- **Further, not tried:** `distance` could start each foot from the (u, v) `covered` found, and
  the pass over every triangle for the box (what is left of the 31 ms) could use the scan's grid.
- **Check:** an ignored timing beside the Air's (`edit_surface_drag_frame_times`): the command
  on the 180,000 triangle dome under 50 ms, its reply's rms and max unchanged.

### Rank 5, the rim's Revolve It: the section route works (measured; none of the three suspects)
Scripts and output: `~/Projects/scan-audit/runs/rim-round-2026-12-01/` on the Pro (`ceiling5.out`,
`section.out`).
- **The old 13–18 % was the axis-point bug** 55e6f1112d fixed, not the cast, the curves or the
  verdict. One raw half-section revolved (simulated; share of the scan within 0.2 mm): 21–28 %
  with the axis 0.85 mm off; 52–69 % about Revolve It's axis now; 65.5–77 % about an axis fitted
  again to the barrel (72–77 % through a spoke centre).
- **Out of round: no.** The barrel over 34 height bands: ovality 0.05 mm median. But it is
  0.09 mm off centre about Revolve It's axis, 0.23 mm at the far lip: the axis leans 0.065°.
  `turning_axis` (reconstruct.rs:1040) averages its members' directions and takes any plane
  within 5°; a 3,730 mm² plane 4° off gives about a third of the lean, cone 1's own 0.13° most of
  the rest.
- **Fitted curves: no.** With the product's own commands (`scan.section_sketch` with `loops`
  through the barrel wall at 84°, `solid.revolve` about the refitted axis): one outline of 45 arcs
  and 10 lines, **66.2 % of the scan within 0.2 mm**, 67 % of the model, no windows cut yet
  (Revolve It 35.2 %, Stack It 52.9 %).
- **The verdict: a bound, not a fault.** The barrel is 74.5 % of the scan's area, the hub 10.0 %,
  the spokes 15.5 %. Every scan vertex counts, so hub and spokes score as out today. Best single
  section by zone: barrel 86–90 %, hub 50–60 %, spokes at most 29 % (crowned, not turned). A pure
  revolve tops out near 75 %.
- **Fix, in order:**
  1. The axis fitted again on the scan: loose planes left out of the direction, then centre and
     lean fitted to the turned faces' triangles (the first harmonic of r round the axis, band by
     band; one pass leaves 0.008°). On today's model alone: 38.7 → 51.6 % in the same measure.
  2. On a wheel (`spokes` set), the profile from `scan.section_sketch`'s main loop on the turned
     plane at a spoke centre, not from Find All's faces (`turned_profile_of`, profile.rs:2097).
     The angles are there: `wheel::spokes_seen` (wheel.rs:188), `between_spokes` (profile.rs:2261);
     the recipe by hand is at scan_reconstruct.rs:672.
  3. The window cut and pattern as now (`wheel::opening`, wheel.rs:149).
  4. The spokes need something else (worth at most 4.5 points to a revolve): Stack It's slabs on
     the spoke band only, or a fitted surface.
- **Built 2026-12-01 (steps 1 to 3):** the rim's Revolve It 34.2 % → 37.4 % with the axis held to
  the scan, → **61.9 %** with the profile from the section through a spoke and the five windows
  cut (rms 0.85 mm: the spokes, revolved as a disc and cut, are where it is off). Under the 66 %
  of the hand recipe, which cut no windows and took another spoke.
- **Check:** the rim off centre under 0.1 mm at both lips; Revolve It 65 % or more of the scan
  within 0.2 mm; one solid; 5 windows 72° apart.
- **Not known:** the score once the windows are cut from the section body; whether the section's
  loop closes at every spoke angle (tried at 84° only); why cone 1 fits 0.13° off. Line numbers
  are the Air's checkout; scan-gaps is ahead.

### Rank 14, the sweep's timeouts: Wrap reduces the whole scan again and again, on one thread (measured)
Runs and stacks: `~/Projects/scan-audit/runs/timeouts-2026-12-01/` on the Pro (`work/*/sample-*.txt`,
a stack every 110 s; the release CLI of 34fedd8c79; limit 780 s).

| Run | Result | Where the time was |
|---|---|---|
| Scan to CAD, pump | ok in 664 s, 6.6 GB | Reconstruct first, then Wrap's reduction at 440 s; `regular_nets` on 15 threads at 660 s |
| Wrap, pump | not done at 780 s, 6.2 GB | `Reducer::run` on one thread at 110–550 s; meshing the patches on 15 threads at 660 s |
| Wrap, own scan | not done at 780 s, 6.1 GB | `Reducer::run` on one thread in every stack to 770 s |

- **Slow, not stuck.** Scan to CAD on the pump finishes a minute past the sweep's 600 s; the
  pump's Wrap was past the reduction and on its patches when stopped.
- **Cause:** `wrap` (wrap_scan.rs:2112) calls `reduce_once` each round, and each call starts
  `reduce::reduce_held` (reduce.rs:94) from the full scan: once at scale 1, then up to
  `FIT_TRIES` = 5 more at other scales to land under the patch cap, in up to `ROUNDS` = 7 rounds.
  A reduction is one thread, and under `Reducer::run` the time is `TriangleTree::nearest`
  (compare.rs:403): every collapse tried is measured against the original scan. The code's own
  note: at 10 M triangles each reduction is minutes.
- **Fix, best payoff first** (none tried):
  1. One reduction shared by the tries. A collapse allowed under a budget is allowed under a
     looser one, so a try at a larger scale can go on from the tighter try's mesh, not from the
     scan; and a later round can start from a first reduction held to a small share of the
     tolerance. To settle first: whether going on gives the same mesh as starting over (the
     heap's order differs), and whether the goldens hold.
  2. The guard's measuring side by side: the candidates of a batch of edges that share no
     triangle measured on threads, taken in the heap's order (as Find All's seeds, 9558ff69a0).
  3. Progress and Cancel while reducing, so a long Wrap reads as working.
- **Check:** `sweep.py --timeouts-only`: the three runs above under 600 s, each wrap's patch
  count and deviation within tolerance of today's; a reductions-per-wrap count in the reply's
  timings, to see the tries fall.
- **Built and run again, 2026-12-01** (fa8b670ea2; the release CLI of a0095d2d17 on the Pro, limit
  780 s; `runs/timeouts-after-2026-12-01/`, `runs/timeouts-own-2026-12-01/`):

  | Run | Before | After |
  |---|---|---|
  | Scan to CAD, pump | 664 s | 187 s, 6.5 GB |
  | Wrap, pump | not done at 780 s | 245 s, 15.1 GB |
  | Wrap, door mirror (8 M) | over 600 s on 11-29 | refused at 181 s: "the coarse mesh joined the two sides of a wall thinner than the tolerance near (175.6, 101.2, 256.1): a smaller tolerance keeps them apart" |
  | Wrap, own scan | not done at 780 s | not done at 780 s; done in 1,497 s with a 1,500 s limit, 27.3 GB |

- **The own scan's Wrap is another cause, found in its stacks.** The reduction is over inside
  150 to 600 s. From 600 s to the end, 15 threads are in `Body::export_mesh` called from
  `wrap_scan` (scan_wrap_scan.rs:163): the check that the wrap can be drawn, meshed at Standard
  quality, with the memory climbing from 4 to 27 GB. The wrap it is meshing is not one to keep:
  capped at 25,944 patches where the 0.1 mm tolerance asks for 1,092,645, 30.9 % of the scan
  within 0.1 mm, p99 52.9 mm, max 109.7 mm.
  - **Fix (not built; a choice of behaviour):** before the drawing check, a capped wrap that
    holds the scan this badly is answered at once with what the cap can hold (the reply's
    `holds` tolerance and `patches_wanted`), not meshed first; and the drawing check meshes
    coarsely (it asks whether the faces can be followed, not for a fine mesh), with the fine
    mesh left to the view.
  - **Check:** the own scan's Wrap answers inside 600 s and under 8 GB; the pump's and the rim's
    wraps as now.
- **Not known:** why the pump's Wrap peaks at 15 GB (the same drawing check is the first place to
  look); whether the door mirror's refusal is new (its earlier run never got that far); the
  `point` variants, not run.

### Read in the code, 2026-12-01 (afternoon): Select Polygon, Wrap's rounds and its refusal, Flatten
Causes found by reading, none run yet; each names the test that would confirm it.

**Select Polygon's scattered patches (rank 16a): the depth test, confirmed in the code.**
- `Topology::seen_inside` (crates/scan/src/selection.rs:566) fills a depth picture of at most
  1,024 cells across the polygon's box: each cell keeps the nearest depth of any triangle over its
  middle. A triangle is taken when its own middle is no deeper than its cell's nearest depth plus
  `2 × edge + 2 × cell` (line 629).
- On a face that leans away from the view, the depth across one cell runs on by the cell's size
  times the slope. Where a cell is larger than the scan's triangles (a polygon drawn large on a
  fine scan), a face leaning more than about 63° has most of each cell's triangles deeper than
  that allowance: only the nearest strip of every cell is taken. That is the scattered patches on
  the bunny's ear, whose sides lean away.
- The other way, the far side of anything thinner than `2 × edge + 2 × cell` passes the test and
  is taken with the near side (an ear, a fin, a sheet).
- The polygon itself is already a screen polygon (dialogs_scan_select.rs:547 lays the screen
  corners on a plane through the view's target); SCAN-UX-16.md's "corners are 3D hit points" is
  out of date. Only middles count (line 574).
- **Fix:** judge a triangle against the surface seen at its own place, not against its cell's
  nearest depth. Each cell keeps which triangle is nearest at its middle; a triangle is seen when
  it owns a cell, or when its middle lies no deeper than the plane of its cell's owner taken at
  that middle, plus the scan's roughness (`2 × edge`). The slope cancels. And a triangle facing
  away from the view is never seen (unless `through`), which drops the far side of thin parts.
  "Any part inside" (a triangle with a corner inside the polygon) is SCAN-UX-16.md's rule, a
  separate small change at line 574.
- **Check:** a scan-crate test: a fine plate leaning 75° from the view under a large polygon, all
  of its triangles inside taken (it fails today); a thin fin seen face on, its far side not taken.

**Wrap under its cap still reduces the scan once a round, up to seven (rank 14, what is left).**
- Each round halves the budgets round the scan points the patches miss (`tighten`,
  wrap_scan.rs:324, `TIGHTEN` = 0.5) and `reduce_once` starts from the scan again. A reduction
  kept (`reduce::Kept`, fa8b670ea2) can only go on to looser budgets, and a round's are tighter.
- **Fix:** reduce the scan once to the tightest budgets any round can reach (`START × tol ×
  TIGHTEN^(ROUNDS − 1)`, a thirty-second of the first round's) and keep that; each round then
  goes on from it to its own budgets, every one looser than the kept ones. `Kept::loosened`
  takes one factor for all points: it needs a sister that takes a budget a point, each at least
  the kept one. The first reduction costs about what one costs now (the guard asks about every
  collapse tried either way); the rounds cost the further collapses only.
- **Check:** `wrap_reduction_times` on the uncapped ball: the reducing of a wrap of several
  rounds near one reduction's time, the patches and the share within as now.

**Wrap refuses a capped scan with a thin wall at once (the door mirror).**
- When a round's coarse mesh has a side of more than two faces, an uncapped wrap halves the
  budgets round that place and tries again; a capped one stops (`if capped || round == ROUNDS {
  break }`, wrap_scan.rs, in the rounds' loop) and answers `WrapError::Sides`. The cap's scaled
  budgets are what joined the wall's two sides, and nothing holds them down there.
- **Fix to try:** round a joined side, hold the budgets to the unscaled ones (the cap's scale
  not applied to the points near it) and reduce again, as the uncapped rounds do; refuse only
  when the sides still join at the tolerance itself. Whether the door mirror's wall is thinner
  than its tolerance is being measured.

**Flatten's "dashed oval on the floor" (rank 16c): it is all the command makes.**
- `scan.flatten` (crates/engine/src/cmd/scan_flatten.rs:230) unrolls the region onto the world's
  XY plane beside the scan and sketches only the pattern's outline there, in `Flat Pattern`
  (line 254). Nothing is filled and the view is not framed on it.
- `flattened` (line 218) is public and gives the flat triangles, so the dialog can draw the flat
  piece filled as its preview and frame the view on scan and pattern together with no new
  command: SCAN-UX-16.md's proposal as it stands, UI work only.

### The rim after the section route: where the 38 % still out is, and what to do next (measured, 2026-12-01)
Scripts and output: `~/Projects/scan-audit/runs/rim-spokes-2026-12-01/` on the Pro
(`zones-revolve.out`). Revolve It at 5e4ba05613, 61.9 % reproduced on the Pro.

| Zone | Share of the scan | Within 0.2 mm | Out, in points of the whole |
|---|---|---|---|
| Spoke band (r 110–195) | 15.4 % | 12.4 % | 13.5 |
| Barrel skins | 52.9 % | 83.8 % | 8.6 |
| Barrel lips and flanges | 21.8 % | 54.0 % | 10.0 |
| Hub | 9.9 % | 48.2 % | 5.1 |

- **The spoke band is no disc with windows.** 61 % of it is more than 3 mm off, most of that
  scan lying inside the model's disc: only about 9° either side of a spoke's centre fits, the
  rest is sloped pockets running down to small windows.
- **The window cut harms the barrel.** The same section with no windows cut: 64.9 % against
  62.8 %; the barrel skins 87.3 % against 83.8 %. `cut_openings` (scan_reconstruct.rs) extrudes
  twice the wheel's depth both ways, so the window's outline grazes the barrel's inner skin
  along all its height. The outline itself is right (within 0 to 0.8 mm of the scan's edge).
- **The spoke's angle is a small lever and a fragile one.** By hand, 6° to 18° off a spoke's
  centre: 64.6 % (the engine's) to 66.1 %. At 24° the main loop is a fragment (5.6 %), and
  `section_revolved` would take it: it asks only for one outline, and that reply had `left_out`
  1 and `closed_on_axis` 2. **A fault in 5e4ba05613 to mend.**
- **The barrel's near misses are the largest cheap part:** 12.6 points of the scan lie 0.2 to
  0.5 mm off on the barrel, one spoke's section standing for the whole turn (the barrel's
  ceiling was 86–90 %).
- Reconstruct the Rest builds nothing on it after (3 pieces, all freeform).

**Next, in order:**
1. The windows cut only through the disc's own depth where they are (the section's front and
   back there, plus the tolerance). Measured: +2.1 points.
2. The barrel's part of the profile from the middle of several half-sections (`turned_sliced`,
   profile.rs, cuts eight already), the spoke's section kept for hub and web. Up to about +6
   points; not measured.
3. The section guarded (`left_out` 0, one loop closed on the axis), each spoke tried and the
   best fit kept. About +1.5 points.
4. The pockets as cuts patterned by the wheel's count, read as the plug Reconstruct the Rest
   already reads (`plug`, scan_reconstruct_rest.rs), which reads prisms only today: it needs a
   stacked or lofted reading of a sloped plug. The long piece: 13.5 + 5 points lie there.

   Other routes looked at for the spokes: Stack It on the band alone (commands there, no way to
   select a band round the axis, about 30 features); a fitted surface a pocket (no command cuts
   a solid with it; a sculpted face); a loft of spoke sections (each slice must be one closed
   loop, and these spokes run into the disc: does not apply); a wrap of one sector (Wrap takes
   the whole scan; a dumb surface, and Scan to CAD's whole wrap gives 98.6 % already).
- **Built 2026-12-01, steps 1 and 3 in part:** the section is taken only as one closed outline
  with nothing left beside it, each spoke tried in turn; the windows are cut through the depth of
  their own wall (the scan at the outline's middle half, `wheel::Opening::depth`). The rim by
  `cargo xtask scan-jobs`: 0.6186 → **0.6189**, rms 0.846 → 0.834 mm. So the depth as read does
  not give the 2.1 points: most likely the scan at the outline runs down the sloped pockets and
  the depth read is nearly the wheel's. To look at next: the depth it read, and cutting the
  window only where the scan is seen through.
- **Check:** `rim-revolve` in tests/scan-jobs.toml near its 0.7 after steps 1 to 3; the barrel
  skins 87 % or more with the windows cut.
- **Not known:** what step 2 gains; whether the kernel builds drafted pocket cuts on this body;
  what the hub's misses are (stud holes or pockets behind it).

**Stack It's lip, as the code is now.** The earlier fix is in, another way: `specks`
(scan_reconstruct_shapes.rs, 0c4d436388) decides contact by exact boxes and the kernel's join of
neighbouring slabs, and the later note says the overhang "is not specks". The suspect is lip slab
29: it leans, the kernel would not taper it, and it was built straight. Open first step: a slab
built straight is trimmed or rebuilt from its neighbour's outline when its area jumps.
`axis_on_scan` moves Stack It's default direction by about 0.05°: its numbers may shift.

**Reconstruct the Rest's extra slab (rank 6), as the code is now.** The signed reading is partly
there: `scan.select {unexplained}` gives each piece's `side`, `reconstruct_rest` reads an `extra`
piece again as a plug and refuses cuts on `missing` ones, the deviation reply has `volume_above`
and `volume_below`. Missing is the slab: one flat scan face inside the body reads as "no prism"
and nothing is proposed. First step: an `extra` piece that is one plane with the body's material
past it proposes cutting the body back to that plane, kept only on a better fit; the block test
of b10cb43975 holds it.

### Wrap under its cap, measured on real scans (2026-12-01, evening)
From runs a stopped research session left on the Pro (`/tmp/w4`, jobs `w4-modes` and
`w4-own-cap`; the test switch it used is kept as
`~/Projects/scan-audit/runs/wrap-cap-2026-12-01/cap-modes.patch`). Not read by that session: the
reading here is from its logs alone.

**The pump, capped at 12,000 patches (the tolerance asks for 71,303): going on from the last try
is the best of the three, and the fastest.**

| How the cap is reached | Scale of the budgets | Scan within tolerance | p99 | Wrap's time |
|---|---|---|---|---|
| Held, each try going on from the last (fa8b670ea2, as now) | × 19.8 | **57.0 %** | 2.83 mm | 243 s |
| Held, each try from the scan again (as before) | × 25.5 | 32.1 % | 4.71 mm | 544 s |
| Unheld, straight to the cap (the old last resort) | – | 46.8 % | 5.90 mm | 512 s |

So the bumpy ball's fall (92.5 → 82.8 %) is not what real capped wraps do: on the pump the new
way holds nearly twice as much of the scan as the old. That worry is closed.

**The own scan: the held reduction never gets under the cap, at any budget.** Its tries, the
budgets scaled 96 to 8,351,022 times: 37,149 patches, then 30,903, 30,670, and 30,665 for every
try after, against a cap of 12,000. No budget is what holds it: something else refuses the
collapses (the held reduction keeps open rims, `keep_rim`, and refuses slivers and needles; the
scan has 28 tunnels closed and much open edge). With no try under the cap, Wrap falls to the
unheld reduction, and that is the wrap that lies 53 mm off at p99 and 110 mm at worst, then
takes 15 minutes to mesh.
- **Fix to try:** find what holds the 30,665 (count the collapses refused by each rule on the
  own scan: rim, sliver, needle, sides); most likely the rim's points, to be let go along the rim
  within the budget. And when no held try fits, say so and keep the tightest held try over the
  cap (30,665 patches, near the scan) before falling to one that is not held at all.
- **Check:** the own scan's capped wrap within a few tolerances at p99, not 53 mm; the pump as in
  the table.

## Real parts, as people use them: audit of 2026-11-29, known failures

Six real scans were each given the job a person would bring, worked over MCP with only the bundled
skill, and recorded. The videos, the grading and every finding are outside the repo, in
`~/Projects/scan-audit/` (`REAL-TASKS.md`, `FINDINGS.md`, `runs/real-2026-11-29/`).

| Job | Before | After this round |
|---|---|---|
| Car rim (Artec), spacer: PCD, bore, hub face | Scan to CAD built nothing; done by hand with sections | Stack It builds a body with the hub's 6 stud holes and bore; 30 % within 0.2 mm (see caveats) |
| Water pump, adaptor plate off the gasket face | Done by hand (rays, Fit Plane, Section to Sketch) | Unchanged |
| Limb model, check socket | Failed: Offset Surface on a 3,174-patch wrap ran 46 min | Unchanged |
| Van wall, sheet-cut panel | Mostly: pieces 2458 mm on 2440 mm sheets | Unchanged |
| Car door (Rigil cloud), skin surface | Failed: Fit Patches rms 0.5–4 mm past 80 mm | Unchanged |
| Flange housing (Artec), copy as scanned | Scan to CAD built nothing; Section to Sketch drew a 260 mm circle on a 92 mm part | Stack It: 89.2 % of the scan within 0.2 mm (target 90 %); the sketch is right |

**Fixed in this round:**
- **Section to Sketch's inside-out arc.** A short arc between long shallow ones, held tangent to them, was slid past its own end by the solve and drawn the long way round: the flange's 3° arc became a whole 260 mm circle, and its extrude a disc with the part as a hole in it. `unfold` (scan_section.rs) now drops the tangents of any arc the solve flips, as it drops folds. A fitted piece whose ends cross is also made a line (chain.rs).
- **Scan to CAD gave up on mixed parts.** A part read as turned whose profile Revolve It cannot read, with no prism read, was handed to Wrap Scan. **Stack It** (`scan.stack_it`) is proposed instead: the part sliced along its axis, alike slices grouped into slabs, each slab's middle slice fitted as Section to Sketch fits it (holes included) and extruded over the slab. Scan to CAD falls back to Wrap Scan when Stack It is refused.

**Known failures and caveats, still open:**
- **Stack It on a part whose outline changes all along** (the rim's barrel): slabs of 4 % area change make a staircase, up to 4 mm proud of the scan, and the top of the rim's barrel came out capped, with two stray thin discs beside it. Being looked into; `note` in its reply lists the slabs.
- **Stack It needs an axis**: only proposed when Reconstruct reads a turned or partly turned part. A cast part with no round shapes still goes to Wrap Scan.
- **Find All misses small holes on big scans** (the rim's stud holes, the pump's bolt holes): it reads 24–38 % of those scans.
- **Fit Cylinder and Fit Cone on a small or tapered hole** fit a sideways axis; every failed fit leaves a construction item behind.
- **Stand on Base** lists only resting positions, never a part's largest flat face; Quick Align leaves a casting's gasket face 7.6° off.
- **Section to Sketch makes every loop a body**: a section through a part with an impeller or other bosses gives stray bodies and filled discs; there is no way to pick the loops.
- **Offset Surface / Thicken on a wrap of thousands of patches** runs for tens of minutes on one core; Cancel takes 2–3 minutes to act and shows nothing meanwhile.
- **Flat Template's panel** lays out pieces longer than its sheet (2458 on 2440 mm), its PDF text overlaps, some fixing points have a negative gap, and Export does not create its folder.
- **Mesh from Points** leaves tens of thousands of tangled edges Repair does not fix; Fit Patches spills past a panel's edges and gets worse with region size.
- **MCP script mode (the default)** gives no scan guidance and says to call a `pending` tool it does not have.
- **The demo shots' new checks** (NO PREVIEW, SILENT, SLOW, COLOUR LOST, DIALOG MOVED, MISSED CLICK, and Rebuild's steps unticked by command) are not yet run on a full recording.

## The open items: causes and fixes, researched late on 2026-11-29

Nothing in the code was changed for this. The runs used
`/Volumes/SolidCraftBuilds/audit-target/release/solidcraft-cli`, built at 15:51 from the working
tree with Stack It, on the real rim and pump. **Confirmed** means measured or read in the code,
**likely** means inferred.

### Stack It on the rim: four causes, all confirmed
Re-run: `quick_align`, tolerance 0.2, `find_all`, `reconstruct`, `stack_it`, then
`sketch.inspect` on every `Stack Slab` (138 s, 1.5 GB peak). It gives 32 slabs, 30.0 % within, and a
body of 5.59 M mm³ against the scan's 5.02 M. The body's box reaches y 325.7 and x −269.3; the
scan's stops at ±248.5.

1. **The two discs are whole circles fitted to slivers.**
   - Slab 32 is the outboard lip: z 229–232, 19 loops, 2,179 mm². Its sketch has circle `c4`
     (r 65, centre 312 mm off the axis) and `c6` (r 34). These are the discs in the pictures, and
     they are part of the main body (2 shells), not its two small bodies.
   - Where the plane grazes the lip it cuts thin closed slivers. `chain::chain` makes a closed run
     one `Outline::Circle` when every point lies within the tolerance of the best circle
     (chain.rs:408). It never asks whether the points go round that circle, and a short sliver lies
     within 0.2 mm of circles of many radii.
   - **Fix:** a closed run is a whole circle only when it also goes round: its own area within a
     few tolerances × its length of πr², or its points sweeping the circle, which `circle_fit`
     already measures for open spans. Test in chain.rs: a 30 × 0.3 mm closed sliver along an arc of
     r 248 is not a circle. Section to Sketch gains the same guard.
2. **The cap is every profile extruded.**
   - Slab 32's 33 curves cross each other and make 67 profiles. `material_profiles`
     (scan_reconstruct.rs:1200) finds each profile's parent by matching its outer curves exactly to
     another profile's hole curves.
   - Crossing curves split the regions, so no parent matches and every profile reads depth 0. It
     then returns `None`, and the extrude takes all 67, the inner regions of 67,390 and
     48,533 mm² included: a 3 mm lid. Slabs 23–31 (two clean circles each) match and are right.
   - **Fix:** decide each profile from the section itself. Take a point inside the profile and
     count the slice's closed rings round it, as `stack::slice` counts area: odd is material, even
     is not. A profile that cannot be decided is left out and named in the note, never "all".
3. **The staircase comes from the `alike` test's reach.**
   - A slice stays in its slab while its box corners lie within `2·tol + 1 % of the size` of the
     slab's first slice (`stack.rs` `alike`). On the rim that is 0.4 + 6.1 = 6.5 mm, about 4.6 mm of
     radius.
   - Find All reads the barrel as two cones, 8.1° and 8.3°. Slabs 23–25 run 38.7, 38.7 and
     26.8 mm, their inner circles r 211, 216.6 and 221.3. Each slab is its middle slice extruded
     straight, so its ends stand 2–4 mm off; the verdict's extra material is 3.99 mm off.
   - **Fix a (general):** tie the reach to the tolerance, not the size, and let each loop of a slab
     lean. Fit each loop's offset from the middle outline against height. Where it is a line within
     the tolerance, give that loop its own draft, as `Prism::other` does for the drafted shell
     (d6413e8707): the outside extruded with its draft, each hole cut with its own. A cone is then
     one slab. Cast parts, which Stack It is for, have draft too.
   - **Fix b (turned parts):** Reconstruct reads 96.5 % of the rim's shapes about one axis.
     Build the turned part from a section through the axis instead:
     - `scan.section_sketch {axis, angle}` already draws the half profile, and the `by_hand` note
       already spells out the route.
     - Take the angle where the half section has least material (through a window) and revolve its
       closed loops (barrel and hub).
     - Stack It then adds only what the revolve lacks (the spokes), slab by slab, each slice minus
       the revolve's own section.
     - This is how a wheel is modelled, and the barrel comes out exact.
4. **The two small bodies are specks with nothing under them.**
   - `(1)`: 0.0003 mm³ at (149.8, 150.7, z 42–45), from a 0.78 mm² profile.
   - `(2)`: 302 mm³ at y −234, z −0.8 to 2.2, a 46 × 13 mm segment from slab 1 (the inboard
     lip).
   - **Fix:**
     - leave out profiles under about (10·tol)²;
     - keep the largest lump, and drop lumps under 1 % of its volume, naming them in the note;
     - trim the stack at an end slab whose loops jump against its neighbour's (slab 32: 19 against
       2), a grazing cut, or extrude that slab from its neighbour's outline.
- **Check:** the same script. The body should be one solid with one shell, its box within the
  scan's plus the tolerance, and within should rise from 30 %. Fixes 1, 2 and 4 remove the discs,
  the cap and the specks; 3a or 3b the staircase.

### Stack It needs an axis
- **Confirmed:** `read_scan` proposes `scan.stack_it` only when the reading has `revolve` or
  `partly_turned`, and `stack_it` refuses without one.
- **Fix:** give `scan.stack_it` a `direction`, and let Reconstruct choose one when there is no axis.
  - Candidates:
    - the normals of Find All's largest planes;
    - the scan's principal axes (Quick Align's);
    - the direction most square to the scan's normals: the least eigenvector of Σ area · n nᵀ, its
      caps' normals dropped and solved again. This is the infinite-pitch case of the line-complex
      test `coil::read_by_motion` already uses.
  - Read the stack along each (sections only: at most 240, seconds each). Keep the one with the
    fewest slabs for the slices it holds, or the most within on a sample, and propose it instead of
    Wrap Scan.
- Stack It also needs closed slices: a scan seen from one side gives none. The refusal should say so.
- **Check:** the flange housing turned 25° off every axis, the drafted covers, and a cast bracket
  with no round shape.

### The tour flags and untick-by-command: what must happen before the run
- `~/Projects/scan-audit/bin` (BUILT.txt) and `solidcraft-wt` are at d30c3954e4, before both
  commits. Rebuild and update them first.
- **The wheel's clip will stop as it is.** It still asks to untick `scan.fillet_it`
  (doc_shots.py:3219). Rebuild no longer offers Fillet It, and since Stack It may offer another
  route, so `untick_step` raises "Reconstruct offers no scan.fillet_it step". Drop that untick, or
  untick only when it is offered.
- Calibrate the flags on two shots before a full night. One where a person saw no preview (Remesh or
  Select Region) must flag NO PREVIEW; one with a preview (Fit Cylinder) must not. Then run
  `tools/run_overnight.sh`.

### Still open from the real-part jobs

**Find All misses small holes on big scans (confirmed in the code, numbers from the rim).**
- Every scale follows the scan's size (`segment::Options`). On the rim (extent 742 mm):
  - tolerance 0.74 mm (`form_share` 0.1 %). The `tolerance` asked (0.2) is only a floor
    (`least_tolerance`), so the larger one wins;
  - seed reach 30 mm (4 %);
  - least area 1,010 mm² (0.1 % of the area);
  - 600 seeds at most.
- A stud hole (Ø18.5 × ~15 mm, about 870 mm²) is under the least area. A seed in it reaches over its
  rim onto the face, and a shape read at a smaller reach must grow to the full patch's area
  (`GROWN_SHARE` 1.0, about 2,800 mm²).
- **Fix, best first:**
  1. A hole reader from sections, the way the holes were found by hand in R1, R2 and R6. For each
     plane Find All reads, or the face clicked:
     - section at a few depths below it;
     - circles that line up across the depths are holes, their axis along the plane's normal;
     - the radius against depth tells a straight hole, a taper, a counterbore or a lug seat.

     Each hole is then refitted on its own triangles from that axis. This gives the bolt pattern
     (count, PCD, sizes and bore) people asked for: Hole Table on a scan.
  2. Size Find All's least area and reach by the tolerance and the triangles, not by the part.
     Measure `GROWN_SHARE` against the shape's own size, and run a second round of seeds at a
     smaller reach in what is left freeform.
- **Check:** the rim's 6 stud holes and bore, and the pump's 9 bolt holes; the known parts read no
  less.

**Fit Cylinder and Fit Cone on a small or tapered hole (confirmed in the code).**
- `fit.rs` `cylinder()` takes its axis start from the patch's normals alone (the direction they
  spread least in), and tries that one start. On a hole seen in part, or with a conical seat, the
  normals spread less round the axis than along it, so that direction lies sideways. Gauss–Newton
  then settles on a sideways cylinder: 16.5 and 11.8 mm for one 18.5 mm hole.
- `cone()` already tries three starts and keeps the closest. The start's reach is 3 % of the size
  (22 mm on the rim), more than the hole.
- **Fix:**
  - try several axis starts (least spread, the normal of the face round the hole's rim, square to
    the circle of normals) and keep the closest;
  - refuse a fit whose region's normals are not square to its axis (mean |n·axis| over about 15°)
    or that covers less than about 90° of the circle, saying which;
  - a Fit Hole that fits a cylinder, a cone, and a cylinder with a cone (a lug seat) along the
    face's normal, from the section reader above.
- **The "construction item left behind":** `fit_shape` keeps an axis only once the fit returns a
  shape, so the stray items are the wrong fits. Refusing those keeps nothing. Until then, the skill
  should say `keep: false` for a trial fit.

**The main flat face (confirmed on the pump).**
- `scan.bases` on the pump, before and after Quick Align, gives 5 resting poses and 3 axes, and no
  flat face.
- `flat_faces` (base.rs:309) keeps a face only when two things hold:
  - it is at least 3 % of the scan's area;
  - every triangle of it lies within 2.5 % of the extent of the outermost point that way.

  A gasket face with the impeller and bosses standing past it fails the second. It also groups
  normals within 18° greedily, on a 100k-triangle sample.
- **Fix:** find planes by where they lie, not only by which way they face. Bin the triangles by
  normal and by offset along it (n·p), grow the largest bins with `grow_face` (it exists, for a
  clicked face), and list them by area and flatness, outermost or not ("6,779 mm², flat to
  0.05 mm"). Quick Align gains "square to the largest flat face" from the same list.
- **Check:** the pump's gasket face first in the list, and Quick Align square to it within 0.1°.

**Which section loops to keep (confirmed, from the code and R2).**
- Section to Sketch makes every closed loop a profile, and the extrude takes them all. The pump
  plate's impeller disc is a loop inside the opening (depth 2); the 5 bosses are loops apart from
  the main outline.
- **Fix:** decide loops by the section's even-odd count, the same rule as Stack It's fix 2. Then
  keep the largest outline and its holes by default, and drop islands inside holes and loops apart
  from it. List what was left out; `loops: all`, or loops picked by a point, bring them back. The
  dialog shows kept loops filled and dropped ones dashed (the preview rule, X1).

**Offset Surface and Thicken on a wrap, and Cancel (confirmed in the code; how the 46 min split is
not measured).**
- `offset_faces` (kernel surfaces.rs:809) offsets each face exactly through SMLib, one at a time on
  one thread, then stitches them all: 3,174 patches at about 0.9 s each.
- The kernel has a cancel-and-progress watch (`crate::watch`, checked in 15 places: STEP reading,
  measure). The offset never checks it, so Cancel waits for the stage to end.
- **Fix:**
  1. **Cheap:** check the watch and report progress for each face and while stitching, offset the
     faces in parallel (`par.rs`), and have Cancel say "Stopping…" at once.
  2. **The real fix:** offset a wrap in the scan crate, not face by face in the kernel. A wrap's
     network shares its sides. Fit the same network again to the scan's points moved along their
     normals by the offset; `refit` already solves the whole network. The offset keeps the
     topology and needs no stitching. A thicken is the two skins and a strip along the open rim.
     Refuse an offset larger than the scan's curvature radius, where it would fold.
  3. A Socket tool for R3 (relief, wall, trim line) on top of 2.
- **Check:** run `--profile` on Offset Surface of a 300-patch wrap to split SMLib's offsets from
  the stitch, before choosing. Target: R3's limb at 1 mm and 5 mm in under a minute.

**The van panel (confirmed in the code).**
- **Pieces past the sheet:** `seams_for` (panel.rs:1048) scores a layout as
  `1000 × seams + 20 × mm past the sheet − 10 × seams between rows`. One more seam costs 1,000 and
  18 mm past costs 360, so the 2,458 mm pieces win. Seams are also tried only beside rows of holes,
  at most three each way.
- **Fix:** a piece past the sheet should not be a choice. Rank by mm past first, then by seams.
  Where no seam by a row of holes fits, add plain seams where the sheet ends.
- **The smaller faults:**
  - the PDF's text laid out by measured widths;
  - a fixing with a negative gap moved along its batten to where the wall is not proud, else
    flagged;
  - `scan.panel_export` creating its folder.
- **Check:** R4's wall gives no piece over 2,440 mm; a test in panel.rs with a panel 2 % longer
  than the sheet.

**Mesh from Points and Fit Patches (likely, from the code).**
- `poisson.rs` draws the surface with surface nets (one vertex per cell), then drops the vertices
  whose density is low.
  - One vertex per cell joins two sheets that pass through one cell (a thin part, or two scan
    passes not lined up) into edges of three or more faces.
  - Dropping vertices one by one leaves bow-ties and fins where kept parts meet at a point. Repair
    does not undo either.
- **Fix:**
  - after the trim, a clean-up: split each non-manifold vertex and edge by its fans, and drop
    crumbs;
  - if it still tangles, an extraction that is manifold by construction: marching cubes with a
    consistent case table, or manifold dual contouring (Schaefer, Ju & Warren 2007);
  - on the door, line the passes up first so the cloud is one layer.
- **Fit Patches** grows its region by distance from the click, on a fixed 10 × 10 net. **Fix:**
  stop the growth at creases (Find All's crease test), and add points to the net where the residual
  is high.
- **Check:** R5's door gives no edge of three faces after Mesh from Points.

**MCP script mode (confirmed).**
- A still-running call's error is the shared `STILL_RUNNING` text, which names the `pending` tool.
  Script mode lists only `run`, `design` and `look`.
- `scx::INSTRUCTIONS` is already about the 2,048 characters Claude clients keep, so there is no room
  for scan guidance there.
- `STEP_SECONDS` (30 s) limits the Python, not the command it calls, so the 133 s Scan to CAD ran
  on.
- **Fix:**
  - word the still-running error for script mode's own tools, and add a `wait()` to the prelude;
  - add `help('scan')` to the prelude, printing the scan skill's short route;
  - the instructions gain only that word, with another line shortened;
  - a reply that inserts a mesh ends "a scan: help('scan')".

### Done the same evening
Each fix has a regression test that fails without it (checked by running it against the old code).

| Item | Done | Measured |
|---|---|---|
| Stack It's discs | `chain::chain`: a closed run is a whole circle only when its own area is within 2 × 2πr × tol of πr² | test: a 30 × 0.3 mm sliver along r 248 |
| Stack It's lid | `material_in_section`: a profile is built when a point inside it lies inside an odd number of the cut's closed loops; under (10·tol)² left out | test: two crossing circles keep the two crescents, not the lens (the old rule kept all three) |
| Stack It's specks | Bodies the stack leaves apart under 1 % of its volume are removed (`Stack It Specks`), larger ones named in the note | the rim: 12 removed, one body, one shell |
| Stack It's staircase (3a) | `stack::alike`: each loop's offset from the slab's first slice (area change over length) fitted as a line in height, within half a tolerance, its box where the line puts it within two, slope at most 1. A leaning slab is built from its cut a tenth of a slice above its foot: alike loops (same depth, same taper to 0.01°) share a sketch and one tapered extrude, holes cut. A taper the kernel refuses is built straight; a slab whose outline it refuses either way goes the straight route | test: a tube drafted −14° outside and +5.7° in the bore is one slab, walls within 0.05 mm at every height (straight slabs only: fails) |
| The van panel | `seams_for`: ranked by mm past the sheet first, then seams; plain seams (where a sheet ends, halves to quarters) tried, each counting 1500 against 1000 for a seam by a row | test: 3964 × 1000 mm wall, with no holes (was one piece, 3954 mm) and with a column at 1503 |
| Script mode | `HOST_TOOLS` gains `pending` and `skill_reference`; the prelude gains `wait()` and `guide(topic)`; a still-running reply is worded for `wait()`; the instructions name `guide('scan')` (2,045 characters); `docs/mcp.md` | tests: the wording, `wait()`, `guide('scan')` |
| The main flat face | `base::planes_anywhere`: triangles binned by facing (~5°) and offset (4 touch tolerances), the 12 largest bins grown with `grow_face`, faced out by their winding; the largest not already offered is ranked among the bases by steadiness, replacing a resting pose that stands the same way | test: a plate's top under a 40 mm boss is offered (it was not) |
| Offset and Cancel (cheap fix) | `offset_faces` checks the kernel watch and reports progress before each face | test: progress (0, 2), (1, 2); cancelled says `offset cancelled` |
| The skill | `reference.md`: `keep: false` for trial fits, a sideways axis is a wrong fit, holes read off sections, the flat-face base | — |

**The rim with Stack It now** (same script as above): one body, one shell, its box inside the
scan's (x −247.7 to 248.5 against ±248.5), 5.30 M mm³ against the scan's 5.02 M (was 5.59 M).
**56.2 % of the scan within 0.2 mm (was 30.0 %)**, explained 85.6 %, rms 0.84 mm. 20 slabs lean
and are tapered. Six (4, 7, 10, 13, 14, 31) have loops the kernel would not taper, built straight.
- **Slower:** Stack It took 405 s (was about 120 s), 311 s of it booleans: each slab's joins
  measure the whole growing body again. **Next:** build the slabs as bodies of their own and join
  them once at the end (`solid.combine`), or join them in a tree.
- **What is left on the rim:** the spoke face (slabs 7–22, 7–16 loops each), stacked straight where
  the spokes curve, and the six slabs built straight. Fix b (revolve the turned part from a section
  through the axis, stack only the spokes) is the next step for wheels.

### The rest, done on 2026-11-30
Each fix again has a regression test that fails without it (run against the old code), unless
said.

| Item | Done | Measured |
|---|---|---|
| Fit Cylinder's sideways axis | `fit::cylinder` starts from each of the three ways the normals spread, keeps the closest whose normals lie square to its axis (mean \|n·axis\| ≤ sin 15°) | test: strips of a hole's wall 20–60° round, 4–15 mm deep, rough to 0.1 mm, fit along the hole or not at all. The old fit passed this test too: the synthetic strips do not reproduce the rim's case |
| Holes read off cuts | `fit::hole_by_sections`: the axis tried square to the wall's normal along each way the normals round the point spread; the cut's loop round the point that is the roundest circle gives it; cuts either side of about the same size set the axis through their centres. Fit Cylinder falls back to it when the grown fit is refused at a point | test: a lug hole Ø 18.5 × 4 mm under a tapered seat, tilted: axis within 0.5°, radius within 0.05 mm. **The rim's stud hole:** clicked at four places round it, with and without `radius` 10: the old build refused four times and fitted four axes lying sideways (Ø 12.6–13.2); now all eight give Ø 18.51–18.53 along the hub's axis (within 2°), the axis through the same point within 0.2 mm. Sections at z 76–80 read Ø 18.48–18.87 |
| Stack It with no axis | `stack::directions` (the way the walls stand, from the normals with the caps' left out; the normals' spread; the largest planes' normals), `stack::best` (fewest slabs for the length held); `scan.stack_it` takes `direction`; Reconstruct proposes it (not Wrap Scan) for a part with no prism and no axis, 30 % in shapes, its largest plane 10 % of them | tests: an L bracket turned 25° and 17° is one slab along its walls, within 1 % of its volume |
| A sparse cut's corners | `chain::fitted`: a run that turns more than 45° between two chords each longer than two tolerances is no arc (a CAD mesh's cut has a point or two a side: an L's corner became a half circle of r 7.6, 7 % too much volume) | the bracket test above |
| Stack It's speed | Every slab after the first is built as bodies of its own; specks (under 1 % of the stack, their box apart from every other's) removed; the rest joined in one `solid.combine` | **the rim: 113 s (was 405 s), booleans 49 s (were 311 s)**. But within 52.9 % (was 56.2 %) and the box reaches y 252.3 (the scan 248.5): a speck is now taken off only when nothing is near it, so slivers by the lip stay. Next: a speck test by volume against what it touches, not by boxes |
| Which section loops | `scan.section_sketch` `loops`: `all` (default), `main` (the largest closed loop and the loops right inside it), or points (the smallest loop round each, with its holes); `left_out` in the reply | test: a plate, its hole, a pin in the hole and a boss apart: 4 outlines, `main` 2, the pin's point 1 |
| Mesh from Points' tangles | `poisson::manifold` after the trim: Repair Mesh's rule for an edge of three or more triangles, pinches taken off (the smaller fans), and each piece wound one way (`wound_alike`, the way most of it was). A first try copied a pinched vertex per fan instead: Survey, Repair and Wrap weld the copies back, and the door kept all 48,538 | tests: two passes of a wavy plate 0.15 mm apart (12 overfull edges, 1,763 tangled, 12 pinches before; none after); a plate with three rim triangles wound backwards (24 tangled before, none after). **The door's cloud (5.4 M points): 48,538 tangled edges → 4,031**, rms to the points 0.21 mm as before, 103 s. The 4,031 left are not explained yet |
| Offsets of a scan | **Already there:** `scan.remesh {"offset", "shell"}` makes a scan again off its surface, or a closed hollow part joined along open rims. The audit's agent offset a wrap face by face instead. The skill now routes it there (an `offset.rs` was written and removed as a duplicate) | **R3's limb (453 k triangles): `remesh {offset 1, shell 4}` 5.6 s, `wrap_scan {tolerance 0.3}` 26.8 s: one closed solid, 6,390 patches, all of the shell within 0.3 mm** (the kernel offset of a wrap ran 46 minutes and never finished). The wall's thickness at probes, and the trim line, not checked |
| The wheel's clip | `doc_shots.py`: the wheel no longer unticks Fillet It, which Rebuild does not offer (it would stop the shot) | — |
| Flat Template's test | After the sliver fix, a Box cut-out (four corners, which always lie on one circle) is four lines, not its circumscribed circle; the test found the outline as "the curves before the first circle". It now takes the largest profile's outer loop | — |

**Benchmark** (full, run twice: after the hole and cylinder changes, and on the tree with every
commit above): 28 pass, 6 fail, 7 missed pass, 1 not scanned, as locked; the first run moved one
run's numbers (flange s0.02-turned-25, model to scan max 0.218 → 0.238 mm against a 0.4 bar, still
a pass, the same steps), the second matched the lock.

**Still open after this round:**
- Find All's own scales (least area and seed reach a share of the part): the stud holes are now
  read by Fit Cylinder's fallback and by sections, but Find All still misses them, so Reconstruct
  builds no holes from them. A pass of the section hole reader over each plane Find All reads would
  give Reconstruct the holes.
- The rim: within 52.9 % with Stack It. The spokes are stacked straight; fix 3b (revolve the turned
  part from a section through the axis, stack only the spokes) is the next step.
- Quick Align square to the largest flat face, now that the bases list it.
- The van panel's PDF layout, negative-gap fixings and the export folder.
- The tour recording: the audit's `bin/` and `solidcraft-wt` must be rebuilt from this branch first.

### Suggested order
1. Stack It fixes 1, 2 and 4: small and confirmed, and one rerun of the rim proves them. Then 3a.
2. The van panel's seam score: a line or two and a test.
3. Script mode's still-running wording and `help('scan')`.
4. Flat faces by plane bins, then the section hole reader with the fits' extra axis starts.
5. The offset's watch checks, then the wrap's own offset.
6. Stack It's direction without an axis, and 3b's turned route.
7. The tour run, once its build and the wheel's untick are updated.
8. Mesh from Points' clean-up.

## Evening of 2026-11-30: CI fixed, Find All faster, the rim's turned profile researched

Committed on scan-gaps and pushed (c1cfe6c5bc..a09f23f70c). Measured on the Pro; the rim is
Artec's car rim (2.5 M triangles).

| Item | Done | Measured |
|---|---|---|
| `cargo xtask mesh-decisions` failed on Thread It | The blank's phase read by exact rays (`raycast_face`), the scan's through `with_shown`; `coil::tooth_phase` (the first harmonic of how far each point lies from the axis) | `helix_phase` read the same thread 0.42 rad off; `tooth_phase` agrees within 0.02 rad on facets, rays and the scan. The kernel refuses joining a threaded blank turned 0.05, 0.1 or 0.22 rad (0.42 joins; one turned by almost nothing ran 15 min): turns under 0.05 rad are skipped, a refused turned join falls back to the blank as cut |
| Stack It left refused extrudes in the timeline | `feature_or_take_back`: a refused feature is deleted before the step goes on another way | The rim: 12 failed features (slabs 3, 4, 7, 10, 29, 31, "the draft closes the wall before the far end") gone; the design saves; Stack It 123.4 s against 124.8 s |
| Find All: holes along the axis | The six stud holes fitted at once, one weld for every cut, the reading not made twice | Holes and reading 9.3 s → 3.9 s, the same 7 cylinders |
| Find All: shapes from seeds (31 of 41 s, one core) | Seeds tried a batch at a time on threads, taken in order; a try whose visits reached a triangle taken since is redone | Find All 54.5 s → 33.6 s (dev build), its reply identical |
| Audit "dead options" (34 steps) | None was an app bug: sliders and number fields clicked as check boxes, display toggles judged by the readout, buttons with nothing selected. Number fields publish `dialog:number:<label>`, sliders `dialog:slider_value:<label>` | — |
| Fork CI queued for hours | Upstream asks for Blacksmith runners; repo variable `CI_RUNNER=ubuntu-latest`, three workflows read it | Runs start. Failing before today: RustSec advisories, solidcore panic-site inventory and WR-1, vendored egui fmt, a runner shut down on the SolidCore test archive, `ui-containers` on `apps/solidcraft-ios` |

**The rim's Revolve It (FINDINGS rank 5): the planned fix does not apply.**
- `scan.revolve_it` thickens a one-sided skin only when the turned profile has an open side
  (`closing`). On the rim it has none (`skin` empty), so `wall` changes nothing. The rim's wall
  reads 6.2 mm median (p05 4.6, p95 34; 3,692 of 4,000 places). Revolve It as proposed: 13.1 %
  of the scan within 0.2 mm, 17.4 % of the model.
- The scan's own half section (`scan.section_sketch {axis, angle}`) revolved, six angles over a
  spoke's 72°: 13–18 % within at every angle (0°: one outline of 50 pieces; 36° and 48°: three).
  With the axis exactly along Z instead of the fitted one (0.09° off): 14.3 % and 16.3 %. So
  neither the axis nor which faces Find All read explains it: a revolved section misses most
  of the rim by more than 0.2 mm, while Stack It, slice by slice, has 52.9 % within.
- Not yet known why: the cast rim out of round, the section's fitted curves, or how the
  verdict scores a spoked body. The deviation map would show it, but on this flow it does not
  appear on screen (the Air session is bisecting the steps). Picked up again after that.

## The weak results and the open items: causes and fixes, researched on 2026-11-30

Nothing in the code was changed for this. **Confirmed** means measured or read in the code,
**likely** means inferred. Two runs on the real rim used `target/release/solidcraft-cli` built at
01:17 on 2026-11-30 (this branch): `quick_align`, tolerance 0.2, `find_all`, `reconstruct`,
`revolve_it` (1.6 GB peak); and the aligned scan exported and looked at along its axis.

### Two findings that change the plan
1. **The socket recipe in the skill is wrong by the wall's thickness (confirmed in the code).**
   - `remesh::shell` puts the outer skin at `offset` and the inner one at `offset − wall`
     (remesh.rs:751–752).
   - So `{"offset": 1, "shell": 4}`, as the skill says and R3 was run, makes a wall from 3 mm
     *inside* the limb to 1 mm outside it. The cavity is 3 mm too tight, not 1 mm of relief.
   - "All of the shell within 0.3 mm" measured the wrap against the shell mesh, so it could not
     show this.
   - **Fix:**
     - A socket with 1 mm relief and a 4 mm wall is `{"offset": 5, "shell": 4}`: outside at
       +5, inside at +1. Correct `reference.md` line 91 and say the rule (the inside is
       `offset − shell`).
     - Better, give `shell` a side, or a `relief`, so the numbers read as a prosthetist says
       them. It is a new parameter, so old designs keep their result.
   - **Check:** `scan.deviation` of the limb against the inner skin reads +1.0 mm, not −3.
2. **The wheel route already exists, but Reconstruct never takes it on the rim (confirmed, run).**
   - Reconstruct reads the rim as turned: 96.5 % of the *shapes* lie about one axis, but only
     38 % of the scan is in shapes. It proposes Revolve It, with no `spokes`.
   - Revolve It then builds the wheel with its windows filled: **11.3 % within 0.2 mm**,
     explained 57 %, rms 1.10 mm.
   - Spokes are only looked for when `revolve` is `None` (reconstruct.rs:2393). The wheel route
     never runs on a wheel that reads as turned: `wheel::opening` and Revolve It's
     opening-cut-and-pattern (scan_reconstruct.rs:2066–2073).
   - **Seen along the axis** (the aligned scan rastered at 2 mm, enclosed empty pieces):
     - the bore: 4,448 mm²;
     - **5 spoke windows**, 3,956–4,008 mm² each, centres r 167.5–169.9 mm, at 44.2°, 116.6°,
       188.7°, 260.3° and 332.0° (72° ± 0.5° apart);
     - **6 stud holes**, 196–204 mm² each, centres r 68.6–71.0 mm, 60° apart: a 6 × 139.7 PCD.

     `wheel::opening` already does this rastering; it only lacks the count.
   - **Fix:** when `revolve` is set, also read the openings along its axis. Several alike
     enclosed pieces evenly round it are spokes: `Spokes { count, angles }` from the pieces'
     centres, with no Find All faces needed.
     - `turned_profile_open` already takes the profile between spokes (`between_spokes(angles)`).
     - Revolve It already cuts one opening and patterns it.
     - Check what reads `Spokes::faces`: it would be empty on this route.
   - ~~This replaces fix 3b~~ **Measured after the fix (2026-11-30): it does not.** Reconstruct
     now reads 5 spokes and Revolve It cuts the 5 windows, but within rose only from 11.3 % to
     12.8 % (rms 1.10 → 0.85 mm), the body 2.64 M mm³ against the scan's 5.02 M.
     - Half-sections of the scan and the revolve, through a window and through a spoke, show
       why: the turned profile is the barrel alone (r 197–248). It is drawn from Find All's turned
       faces, and on the rim those are the barrel's two cones and a cylinder; the hub and the
       spoke web are freeform, so they are in no face and not in the profile.
     - **Next:** a turned profile from the scan's own half-section through a spoke where the faces
       leave it bare (the section loops of hub, spoke and barrel, as `scan.section_sketch
       {axis, angle}` draws them), revolved, then the windows cut. Not started: the spokes curve,
       so a cut through one may not give clean loops. Until then Stack It (52.9 %) is the better
       route for this rim.
   - **Check:** the rim's within against Stack It's 52.9 %; one solid; 5 windows, 72° apart.

### Stack It: accuracy and the 4 mm past the scan (confirmed in the code)
- Before the speed-up, the slabs were joined one by one, and bodies left *apart from the body
  after the join* under 1 % of its volume were removed (`stray_pieces`). Now each slab is a body,
  and a piece is a speck only when its *box* comes within 2 tolerances of no other piece's box
  (`specks`, scan_reconstruct_shapes.rs:517).
- On a wheel every slab is a ring, and a ring's box covers the whole disc. A sliver by the lip
  always lies inside some ring's box, so it is never a speck. That is why the box now reaches
  y 252.3 against the scan's 248.5.
- **Likely:** the slivers also explain most of within falling from 56.2 % to 52.9 %. Not measured:
  listing the bodies `specks` keeps and rerunning without them would show it.
- **Fix:** decide contact from the stack itself, with no extra booleans.
  - Pieces touch only across a slab boundary: slab k's top plane is slab k+1's foot.
  - Two pieces touch when their profiles on that plane overlap. The profiles are the sketches'
    own exact curves; a leaning slab's top is its foot moved in or out by height × tan(draft).
  - Take the pieces joined to the main solid that way. Any group apart from it, under 1 % of the
    stack, is removed and named in the note, as before.
  - Doing the join first and then reading `Body::lumps()` would also tell. But no command removes
    a lump from a body (`solid.remove` takes whole bodies), so it needs a new feature.
- **Check:** the rim, as in the round above: the box inside the scan's plus the tolerance,
  within back to about 56 %, time still near 113 s.

### The door's 4,031 tangled edges (likely; a diagnostic decides)
- Survey's `tangled_edges` is `unfillable_edges + crack_edges` (survey.rs:137), read after
  points a hair apart are welded (`welded_within`, HAIR = 1e-6 × the size, about 1.5 µm on the
  door).
  - An open edge is unfillable when the ring walk can't close it.
  - The walk is directed: a triangle running a→b wants the ring to run b→a (holes.rs:99–107).
- `poisson::manifold` leaves three ways for an open edge to dead-end:
  1. **A piece that cannot be wound one way.** Two sheets meshed through one cell with a twist
     make a band with no consistent winding. `wound_alike` walks it breadth-first and keeps its
     winding as found (poisson.rs:1076). Along the seam the rim's open edges run head to head.
  2. **Triangles a weld makes degenerate.** `survey_with` drops a triangle two of whose corners
     weld to one point. Its neighbours' edges then open, with no ring to join.
  3. **Pinches made again by the weld.** Survey welds before counting. Two surface-nets
     vertices that close together, in different pieces, become one vertex with two fans.
     `manifold` took that pinch off before the weld, so it saw none.
- The unit test counts with `holes::survey`, which does no hair weld and no crack count
  (poisson.rs:1348). It is not the number the door reports.
- **Next, before a fix:**
  - Run Mesh from Points on the door (103 s), then sort the unfillable edges into the three
    kinds: seam edges of `wound_alike` (two triangles running an edge the same way), edges of a
    degenerate triangle, and open edges at a vertex with other than two of them after the weld.
  - Make the test count as Survey does (`survey_with` and `welded_within`).
- **Fixes, by kind:**
  1. Find the seam edges after `wound_alike` and take off the smaller side's triangles along the
     seam, as pinches are taken off. Copying points does not work: every later tool welds them
     back.
  2. Weld at the hair *inside* `manifold`, before taking pinches off. It then sees what Survey,
     Repair and Wrap see.
  3. Falls out of 2.
- If the band of seams is wide, the cloud is two layers: line the passes up first (register the
  door's passes) or use the manifold extraction the earlier notes name.

### The socket's wall and trim line (the tools exist; not run)
- **Wall:** `scan.wall_thickness {"samples": 2000, "below": 3.7}` on the shell mesh.
  - Both skins are level sets of one signed distance field. They cannot fold or cross, and they
    stand exactly `wall` apart, except in the strip along the rim.
  - Expect 4.0 mm within a cell everywhere but that strip. Read the strip with `probes` along it.
- **Relief:** as finding 1, `scan.deviation` of the limb to the inner skin.
- **Trim line:** today the shell follows wherever the scan stops.
  - The trim route is `scan.curve_on_scan {"points": […], "closed": true}`, then
    `scan.split {"curve": …}` keeping the limb side, then `scan.remesh {"offset": 5, "shell": 4}`
    on the kept part.
  - **Not checked:** whether `shell` pairs the split's clean rim with its inside rim (it pairs
    long rims by their middles, `RIM_REACH` 2.5 cells).
  - Run it on R3's limb with a trim 40 mm under the top.

### The two tests that pass on the old code
- **The hole-wall strips test.** It fits a clean strip of wall alone (`fit_region` on its own
  triangles).
  - On the rim, Fit Cylinder grows the region round the click by `HOLE_REACH` × the scan's size
    (3 % of 742 mm = 22 mm): wider than the hole. So the region takes in the seat cone and the
    hub face. That is what laid the axis sideways, and the strips have neither.
  - **Fix:** the lug-hole part the `hole_by_sections` test already builds (Ø 18.5 × 4 mm under
    a tapered seat in a hub), with a far triangle so its size is a wheel's. Click it through
    `fit` with grow, as Fit Cylinder does, and check it fails on b6c86fc04d^.
  - Or a crop of the real rim round one stud hole. The rim is Artec's, CC BY 3.0: a crop may be
    kept with a row in `attribution/pending/` (the ground-rules skill covers test data).
- **The no-axis Stack It test.** A new parameter can't fail on old code, but the behaviour it
  replaced can.
  - Assert what Reconstruct *proposes* for the turned L bracket: `scan.stack_it` with a
    `direction`.
  - The old code proposed `scan.wrap_scan`, so that assert fails there.

### Find All's small holes (confirmed on the rim, above)
- **For a part with an axis** (turned, partly turned, or Stack It's direction), a through hole
  along the axis is an enclosed empty piece of the scan seen along it. That is the same
  rastering as the wheel: on the rim, the 6 stud holes and the bore.
  - Each piece's centre seeds `fit::hole_by_sections`, which reads the exact radius and axis
    (Ø 18.51–18.53 measured). The 2 mm raster reads them small (200 mm², about Ø 16), so it
    only finds them, never sizes them.
  - The holes go to Reconstruct's `holes`, and `repeats` makes the ring.
  - One raster pass costs seconds, and it is the same pass the wheel fix needs.
- **For blind holes and parts with no axis:** the section reader planned earlier. Cut under each
  of Find All's large planes; circles that line up across the cuts are holes.
- **Check:** the rim's 6 holes on a 139.7 PCD, and its bore; the pump's 9 bolt holes (blind or
  off-axis, so the second reader); the known parts read no fewer.

### Quick Align square to the largest flat face (confirmed in the code)
- `place::quick_align` uses the spread's axes, then turns each axis to the smallest box
  (place.rs:192). Faces play no part, so the pump's gasket face stays 7.6° off.
- **Fix:** `scan.quick_align {"square_to": "box" | "flat_face" | [x,y,z]}`, default `box`, so
  results don't change.
  - `flat_face`: Z along the largest face `base::planes_anywhere` gives; a point grows the face
    there with `grow_face`.
  - Then the existing box search, about Z only, sets X and Y.
- **Check:** the pump square to its gasket face within 0.1°; a test with a plate under a tall
  boss.

### The van panel (confirmed in the code)
- **Negative gaps.** A fixing takes flat metal anywhere from 30 mm proud of the panel's back to
  45 mm behind it: `(-HOLE_PROUD..=FIX_DEEPEST).contains(&-face)` (panel.rs:1551). `HOLE_PROUD`
  is the frame holes' allowance, reused.
  - **Fix:** search the whole window for metal at or behind the panel first (behind ≥ 0, less
    the noise).
  - Where only proud metal is found, keep the least proud and flag it in the reply. The PDF's
    gap column then says "proud 6 mm".
  - Give the most proud of all fixings in the reply, the distance the panel's `plane` would have
    to move out.
  - **Test:** in panel.rs, metal 5 mm proud where the fixing is wanted and flat 15 mm behind
    30 mm along. The fixing goes on the metal behind.
- **The PDF's text.** It is drawn as real glyph outlines, but every position is fixed
  (scan_panel_export.rs):
  - the check column at x 145, whatever the pieces lines' width (:584);
  - corner columns 26 mm wide under a heading wider than one column, and the holes table at
    `MARGIN + cols × 26 + 6` (:779–795);
  - lines wrapped by characters (`wrap(line, 70)`), not by width.

  **Fix:** measure each string with the same `paper_text` that draws it. Place each column at
  its widest entry or heading plus a gap, start the checks after the widest pieces line (or under
  it), and wrap by width. **Test:** lay out a page with a "LONGER THAN THE SHEET" line and
  one-column corners; no two text boxes overlap and none leaves the page.
- **The folder.** `vfs::write` is plain `std::fs::write` (io/src/vfs.rs:39).
  - **Fix:** a `vfs::create_dir_all` (a no-op on the web), called once before the export writes
    its files.
  - **Test:** export into a folder that isn't there.

### The tour recording (what must happen first)
- `scan-audit/bin` is built from d30c3954e4. `solidcraft-wt` is at 2ab4446ed4, on branch
  `scan-audit-fixes`. Neither has this round.
- Steps:
  1. `t7 up`. Move the worktree to this branch's head, build release into the T7 image, copy
     both binaries to `bin/`, and update `BUILT.txt`.
  2. `VAN_WALL` defaults to `/Volumes/T7/…/Scan2.stl`: keep the T7 mounted all night, or copy
     the file to the Mac and point `VAN_WALL` at it.
  3. Calibrate on two shots first: Remesh or Select Region must flag NO PREVIEW, and Fit
     Cylinder must not. Then `tools/run_overnight.sh`.

### Suggested order
1. The socket line in the skill (one line), then its relief and wall checked on R3.
2. The wheel: openings along the axis give `spokes`, and the stud holes in the same pass.
3. Stack It's contact test from the stack's own profiles.
4. The van panel's three faults: each small and tested.
5. The door's diagnostic, then the fix it points to.
6. Quick Align `square_to`.
7. The two tests made to fail on the old code.
8. The tour, once its build is current.

### Done on 2026-11-30, the third round
Committed on scan-gaps, not pushed (23b2404cf2..b04f531d1f). Each fix's test was run against the
old code and fails there, unless said. The scan crate's tests (509) and the engine's scan tests
(306) pass; clippy is clean on both crates. The full scan benchmark matches the macOS lock (28
pass, 6 fail, 7 missed pass, 1 not scanned; no run's numbers moved).

| Item | Done | Measured |
|---|---|---|
| The socket recipe | `reference.md`: a socket 1 mm clear with a 4 mm wall is `{"offset": 5, "shell": 4}` (the inside is at `offset − shell`) | **R3's limb:** wall median 4.001 mm (p05 3.998, p95 4.006, 2,979 samples; 2.4 mm only on the open rim's strip); the limb 1.000 mm from the inside (rms 1.002). With `{offset 1, shell 4}` the inside was 3 mm into the limb |
| The wheel's spokes | `wheel::spokes_seen`: three or more alike openings, not round, at one radius and evenly round the axis; Reconstruct takes them as `spokes` when the part reads as turned and Find All gave none | **The rim:** 5 spokes; Revolve It cuts the 5 windows. Within 11.3 % → 12.8 %, rms 1.10 → 0.85 mm: the turned profile is the barrel alone (see finding 2). Test: five windows found between the spokes; round holes and a plain ring give none |
| Holes Find All is too coarse for | `reconstruct::with_holes_seen` (called after Find All): round openings seen along a turned part's axis, each read by `fit::hole_by_sections` and its wall grown (`fit::hole_wall`) over that cylinder, taken from whatever region held it, added as a shape | **The rim:** one Ø 18.6 hole repeated six times round the hub's axis (none before). Test: a 500 mm disc whose six Ø 18.5 holes Find All does not read |
| Stack It's specks | Contact by exact geometry: exact boxes (`kernel::apart`), then the kernel's union of the two is one piece; only neighbouring slabs tried | **The rim:** 3 specks taken away the box test kept; 113.6 s; within 52.9 % and the box to y 252.3, both unchanged: **the overhang is not specks**. Likely slab 29 at the lip (27,568 mm² against its neighbours' 7,000–8,500, a grazing cut the kernel would not taper, built straight); the rim's body cannot be exported to check (a spline face does not tessellate). No test fails on the old code |
| The van panel | Fixings take metal at or behind the panel first, else the least proud, said as "PROUD n"; the drawing's lists and tables placed by measured text widths (`paper::text_width`), notes wrapped to the page; Export makes its folder | Tests fail on the old code: fixings 5 mm proud; the overview's note 288.7 mm wide on a 279.4 mm page; "No such file or directory" |
| Quick Align | `square_to: box` (default, as before) `\| flat_face \| [x,y,z]`: face down on the largest flat face (`base::planes_anywhere`) or the one grown at the point, turned about Z to its smallest box | Test: a plate under a block leaning 30°, turned anywhere: by its box over 1° off, squared to its face within 0.1°. Not run on the pump |
| The door | **Re-measured first:** on this branch with all 5.37 M points, Survey reads **105** tangled edges, not 4,031 (the 4,031 was another build or another count). Sorted: no hair welds, no collapsed triangles, no edge of three triangles, no pinch; **3 edges both their triangles run the same way** (a twisted piece) and 4 vertices where the rim runs head to head; the ring walk drops each ring it cannot close. `poisson::manifold` now takes one triangle off at each such edge and winds again | **The door: 0 tangled edges**, 7 triangles of 6.66 M taken off, rms 0.217 mm as before, 126 s. Test: a band with a half twist (the old clean-up left 96 edges in no ring) |
| Stack It's help | 44 words → 30 (the scan help test's limit) | `scan_help_is_two_short_sentences` |

**Corrections to the round before:**
- The no-axis Stack It test does fail on the old code: before 058e061df1, `scan.stack_it` refused a
  part with no axis ("Reconstruct reads no axis to stack the part along"), and the test calls it
  with no `direction`.
- The hole-wall test still passes on the old fit. A wheel-sized synthetic lug hole (the fit's start
  reaching 21 mm, onto the seat and the hub face) fits along the hole on the old fit too, at four
  clicks: a clean surface does not reproduce the rim. A crop of the real rim round one stud hole
  would (the rim is Artec's, CC BY 3.0: a crop may be kept with an attribution row); not added.

**Still open:**
- The rim: Revolve It's profile from the scan's half-section through a spoke where Find All read no
  faces (hub, spoke web); and Stack It's lip slab 29 (trim the stack at a slab whose area jumps, or
  build it from its neighbour's outline).
- Quick Align `square_to: flat_face` on the real pump.
- `ui-egui`'s `every_scan_overlay_has_its_own_cloud_id` fails on this branch (scan regions and
  Free Form share `u64::MAX - 8`); `round_the_click_smooths_only_there` failed once and passed on
  the next run. This round touched no file they read; neither was run at b89b78940c.
- The tour recording: the audit's build and worktree rebuilt from this branch first.

## Work on 2026-11-29: every item, what was found and what was done

Measured on this Mac with synthetic parts. The rim and the pump are still on the Linux machine.
Each fix is its own commit on `scan-gaps`, with a regression test that fails without it.

| # | Item | What was found | What was done |
|---|---|---|---|
| 1 | The failing test (`a_cut_opens…`) | A blind hole's last stretch read again was 0.0008 mm narrower and a hair off the bore a prism holds; the kernel refused the two near faces | Cut It finishes a bore on that bore's own axis and radius, from the step (`d55569b458`) |
| 2 | Wraps past 36k patches | No test | A heavy test: 58,770 patches, kept, saved, opened (`964465ae25`, `d9827d8bc5`) |
| 3 | Four known parts checked by volume only | Their exact parts can be read off `generate_known.py` | All 14 held within 0.05 mm both ways (`3508879ea0`) |
| 4 | Pocket read with no ring | Three readings tied; one with an open U won on 1e-13 of rounding | Ties go to the reading whose walls go round, and a plug's open end is cut through (`18d42964b3`) |
| 5 | Patch corners near 0° | 40 thin-wall cases (slabs 0.05–1 mm, a 0.2 mm tube, 0.3 mm vanes; two noise levels; four tolerances) all sew | Watched, no failing case, not changed |
| 6 | Rim accuracy | A G1 penalty across sides lowered "within" at every weight (blob 99.97 → 99.89 %, torus 99.67 → 99.08 % at weight 1). The cap search swung between 590 and 5,800 patches on a fine blob and kept 590 (12.7 % within) | G1 not kept. Cap search by log-log secant: 1,804 patches (33.8 %); torus 1,968 (`c73ad60e2a`) |
| 7 | The pump | Needs the Linux machine (later the same day: both scans found on this Mac, see below) | — |
| 8 | Slow opening of a big wrap | Not the format: the save keeps no model while the parts' background check runs (46 s for 58,770 patches). Opening then takes 38 s; with the model, 1.6 s. A blocking wait in `file.save` would freeze the window when an agent drives the app | The wrap says so, with how long (`d9827d8bc5`) |
| 9 | Stacked-prism join | Exact stacks join (24,000 and 22,724.5 mm³); the refusal came from levels read thousandths apart, which `reconstruct::shared` now snaps | No kernel case left to file |
| 10 | Snapping read features | Already there: `profile::as_designed` (0.5° square or parallel, rounds within 1.5 % one radius), `hole_form::snapped`, `shared` | Nothing to add |
| 11 | Threads and other helices | A thread's flanks are swept by one helical motion: M10 × 1.5 read as pitch 1.516 after refitting, axis to 0.0006. Cut wherever its groove starts, the thread was half a pitch off the scan with the volume right | `coil::read_thread` and `scan.thread_it` (`fba9aa3acd`); then a blank of its own turned into phase (area-weighted helix phase, at the pitch cut) and joined face to face; flanks read as spheres on CAD meshes taken too. Noisy scan: 96.6 % within; CAD mesh: 0.011 mm mean from the part |
| 12 | Shells without paired inner faces | An open box of 2, 4 and 3 mm walls is read as stacked prisms, the cavity their inner loop: rebuilt within 1 % | Held by a test (`e8d2cbc620`); a drafted shell of uneven walls is still the open case |
| 13 | Find All, fine noisy | Noise as large as the triangles: nothing found (all of it at 0.2 mm triangles) | Read on a copy reduced to three times the noise: 96 % in shapes, all 9 faces (`e60ece087f`) |
| 13 | Find All, CAD meshes | All 14 known parts and 3 more CAD meshes: everything in shapes in 0.1–0.4 s | No separate path needed |
| 14 | The window | `scan.to_cad` and `scan.verdict` are on no ribbon. Ribbon commands run on the window thread, and Scan to CAD takes seconds to minutes | Designed, not built: run it on a copy of the session beside the window (`feature_edit.rs` does this), then show the verdict as a card in the Scan workspace. Needs UI scenarios and screenshots |

**New findings to act on**
- **A CAD mesh of a thread reads as noisy in Find All alone.** `rod.stl`, an exported modelled
  M10, gets 0.17 mm of noise and a 0.43 mm tolerance from Find All's own reading (Survey reads it
  right, 0.0027 mm, and Scan to CAD uses that). Thread It no longer depends on it: a thread is read
  when its teeth stand out of the tolerance's band.
- **Thread It's scan limit.** At 0.5 mm triangles (three a pitch for M10), only 68 % of the flanks
  fit one helix and the pitch reads 1.35, so no thread is read. A scan has to resolve the teeth,
  about a quarter of the pitch per triangle.
- **Scan benchmark (all 12 pass).** Eight runs moved from the lock. The largest is bracket at
  σ = 0.1, model to part 0.007 → 0.035 mm (the bar is 0.15). It reads the same at d73464f129, before
  any of today's commits: the drift predates them (the lock is from 11-21). Bless it only with its
  own cause found.
- **Tooling.** The `target/fast` profile folder disappeared during the session (a release CLI
  stands in), and clippy and xtask twice ran stale builds until their sources were touched.

---

## The four items: fixed and measured, evening of 2026-11-29

| Item | Found | Done |
|---|---|---|
| Benchmark drift | The lock's own commit (26989d1948), run on this Mac, gives the same drift: 26 of 42 runs differ from the Linux lock and 5 change status (bracket σ 0.3 pass → fail, four missing-surface runs missed pass → fail). The platform is the cause, not a commit | The lock is per platform: `tests/scan-bench.lock.macos-aarch64.json` on macOS arm64, `tests/scan-bench.lock.json` stays Linux x86_64 (`LOCK` in `xtask/src/scan_bench.rs`), blessed on the working tree with the fixes below |
| What the commits since 11-21 changed (Mac against Mac) | 23 of 42 runs move; one changes status, chamfered prism σ 0.3 fail → pass; the largest move is drilled shaft σ 0.3, part to model 0.25 → 0.36 mm, still a pass | Nothing to undo |
| Drafted shell with uneven walls | `section_of` took one mean lean per slab | Each slab may have two drafts (`Prism::other`): split at the widest gap between the walls' leans, the gap more than `SAME_DRAFT`, each group alike; the profile refuses a loop on walls of both; Extrude It tapers the outside by its own draft and cuts each cavity tapered by its own. A drafted reading within `LEAST_NEW` of the square one's area, in fewer prisms, is taken (the square cavity: 13,200 against 13,252 mm², 2 prisms against 5). Tests: `a_drafted_cover_whose_cavity_leans_the_other_way_is_rebuilt`, `a_drafted_cover_with_a_square_cavity_is_rebuilt`. On the benchmark it moved one run, flange turned 25°, still a pass with the same steps |
| Verdict met at a coarse tolerance | 276-triangle CAD box: Survey set 13.12 mm, the model was 29 % short, verdict met | The coarse rule (2.5 % of the part's size) is in `verdict.rs` once, used by the verdict (`coarse_tolerance` issue, next: Scan Tolerance) and by Scan to CAD's note. Test: `a_tolerance_too_coarse_to_see_features_is_not_done`. No benchmark run changed |
| Scan to CAD and the verdict in the window | Cancel on a scan command computed whole beside the window dropped the job, but its thread ran on | The worker runs under the job's `Progress` (Cancel stops it, its row shows the step). Scan to CAD is a Scan Run dialog (the scan, Tidy the scan first, Pieces to try), OK computed beside the window and cancellable, and not previewed. Then the Scan Verdict dialog opens on the verdict it read, which now comes back with the copy. Scan Verdict is a dialog of its own (card shared with the agent chat: `scan_verdict_card.rs`, Show turns the view to a place, next steps open their tools). Both on the ribbon: Scan to CAD first in RECONSTRUCT, Scan Verdict in CHECK |
| The pump | — | Wrapped with the defaults (`solidcraft-cli`, `scan.wrap_scan {}`): **one closed solid**, 11,592 patches, no edge of three faces. Only 27.7 % within the scan's 0.1 mm tolerance: it asks for about 71,000 patches, more than a wrap may have; 99 % within 6.85 mm. 25 min, 17 GB peak. Next: tolerance 0.2 and `max_patches` 60,000 |
| The rim | — | `wrap_bench car-rim.stl 0.2 10910`: **98.75 % within 0.2 mm** (was 97.8 %) at 9,716 patches, p99 0.217 mm, worst 1.41 mm; no edge of three faces; 137 s, 2.1 GB. Still short of the 99.5 % the other parts reach |
| In the running app | — | Driven over the control channel on the 3°/3° drafted cover: Scan to CAD on the ribbon, its dialog, OK as an operation, the model built with its cavity cut, Scan Verdict opened on "done", 100 % both ways. Screenshots: `~/Projects/scan-audit/results/2026-11-29-window/`. Not shown there: Cancel on a long run (the part took a second) |

The benches read memory from `/proc`; on macOS they print 0 and run on: `/usr/bin/time -l` gives the peak.

Older and not from this work: `schema::scan_reconstruct::tests::schemas_and_the_key_check_agree` fails at 6c0c29140d (`plug` in the schema, not in the key check). `scan.thread_it` was missing from the Scan tab test's built list (added).

## The four items still open: research, later on 2026-11-29

Nothing in the code was changed for this. The drafted-shell numbers below come from
`target/ci/solidcraft-cli`, built from `scan-gaps` at 02:00 on 11-29.

### Item 7, the rim and the pump: no longer blocked
- Both scans are on this Mac, restored from the T7 by the Scan audit:
  `~/Projects/scan-audit/corpus-restore/Projects/scan-test-corpus/artec-open/car-rim.stl` and
  `water-pump.ply`.
- Checked intact:
  - the rim's 2,500,000 triangles match its size, (125,000,084 − 84) / 50;
  - the pump's header (4,070,884 vertices, 8,146,012 faces) adds up to its 154,749,032 bytes.
- What stands in the way is small. `wrap_bench` and `find_all_bench` read memory from
  `/proc/self/status`, which only Linux has. On macOS the peak can come from `getrusage`.
  Without that change, the CLI can run `scan.wrap_scan` on the pump as it is.
- **Next:**
  1. Wrap the pump. Is `sew: nonmanifold edge contact` gone since the stale-map fix?
  2. Run `wrap_bench` on the rim at 10,910 patches. Did the whole-network refit raise it from
     97.8 %? That decides whether more accuracy work is needed (G1 was already not kept).

### Item 14, Scan to CAD and the verdict in the window: most of it exists
- **The background job is already there.** `computed_whole` in `crates/ui-egui/src/deferred.rs`
  runs Survey, Find All, Reconstruct and the aligning tools on a copy of the design beside the
  window: a row in the operations panel, and the design takes the copy once it is in.
  `scan.to_cad` and `scan.verdict` go on that list.
- **The dialog is already there.** `dialogs_scan_run.rs` is the small "name what it works on, OK
  runs it" dialog. Scan to CAD fits it, with its choices: clean, rest rounds, tolerance.
- **The verdict card follows the Survey dialog.** Survey keeps its reply on the session (current
  while the design is unchanged) and lists next steps as buttons. The card shows:
  - met or not done;
  - the scan's and the model's shares within, against the target;
  - the worst three places, each one framing the view on its `at`;
  - `next` as buttons.
- **A real gap: Cancel does not stop the work.** For a `computed_whole` job, `cancel_computing`
  drops the job, but the `scan` thread runs on to the end: unlike the history and delete-check
  threads, it has no `Progress` watch. For a job of minutes it needs one. Otherwise a cancelled
  run keeps a core busy, and a second run can start beside it.
- **On the web** there is no worker thread (`begin_deferred` runs at once on wasm), so it
  freezes there. Decide whether to hide it on the web or accept that.
- Then: put `scan.to_cad` on the RECONSTRUCT panel and `scan.verdict` on CHECK. Add UI scenarios
  and screenshots.

### A drafted shell with uneven walls: cause confirmed
Five 60 × 40 × 25 mm open-bottom parts, each:
- built as an extrude from the XY sketch (`taper` −3°, narrowing upward), with a 22 mm cavity cut
  from a rectangle at x 2–58, y 4–36 (walls of 2, 4 and 3 mm);
- exported, remeshed with `scan.remesh {cell: 0.5, sharp: true}` (about 106k triangles), and put
  through `scan.to_cad`.

| Part | True volume (mm³) | Built (mm³) | Within | Verdict |
|---|---|---|---|---|
| Uneven walls, no draft | 20,576 | 20,576 | 100 % | met |
| Outside drafted 3°, no cavity | 56,782 | 56,782 | 100 % | met |
| Outside 3°, square cavity | 17,358 | 18,755 | 76 % | not done |
| Outside 3°, cavity 3° | 19,551 | 6,481 (the top plate only) | 34 % | not done |
| Outside 3°, cavity 5° | 20,975 | 18,707 | 39 % | not done |

- **Cause.** Draft alone works and uneven walls alone work; only the two together fail.
  `section_of` (`reconstruct.rs`) takes one mean lean for all the walls of a slab, and its own
  note says so: "a shelled part's outside and inside lean opposite ways, so its walls together are
  square or nothing."
- **Fix.** Give each wall loop of a slab its own draft: the outside one way, each cavity its own,
  each loop's walls within `SAME_DRAFT` of their own mean. Extrude It then builds a tapered
  extrude of the outside and a tapered cut for each cavity. The kernel builds both, as the parts
  above were built with exactly these commands.
- **Test.** The 3° / 3° and 3° / square cases, next to
  `a_box_of_walls_of_several_thicknesses_is_hollowed_by_its_cavity`.
- **A second problem found.** On the uneven-wall box's raw CAD mesh (276 triangles, before
  remeshing), Survey set a 13.12 mm tolerance. Scan to CAD built 14,590 of 20,576 mm³ and the
  verdict said **met**. The `coarse_tolerance` loss was in the losses, but a met verdict on a part
  29 % short is the silently wrong result the benchmark forbids. The verdict should not say met
  when the tolerance is that coarse.

### Benchmark drift: the most likely cause not tested yet
- The lock was last written on 11-21 at 26989d1948, when the benches ran on the Linux PC (x86).
  The runs that differ were on this Mac (arm64). Nobody has run the lock's own commit here.
- The noise is made with the platform's `ln` and `cos` (`crates/testkit/src/scan_degrade.rs`,
  `gaussian`): glibc on Linux, Apple's libm here. These can differ in the last bit. The lock is
  compared exactly, to 6 decimals, so a last-bit change in the noise can flip a fitting decision,
  as bracket's 0.007 → 0.035 mm looks like.
- **Test:** in a worktree at 26989d1948, `cargo xtask scan-bench --cases bracket`.
  - The same drift there: the platform is the cause. Make the noise platform-independent (a
    pure-Rust `ln` and `cos` in testkit; the pipeline's own maths still differs), or keep one lock
    for each platform.
  - The lock's numbers there: bisect the 113 first-parent commits from 26989d1948 to d73464f129
    (about seven runs).

---

## Status on 2026-11-28, and what to do next

Re-checked on `scan-gaps` at d73464f129 (after the v0.51.2 merge). Part of each fix below already
landed in a0cfe24749. This section says what is **in and verified**, what is **in but not
verified**, and what is **still open**, with a concrete next step for each open item. The sections
after it are the 11-27 research. Where they are now out of date, it is noted there.

**Already failing before any of this:** `a_cut_opens_on_the_face_it_opened_on_when_the_plate_is_made_thicker`
fails on d73464f129 with the working tree stashed. It is not in `tests/KNOWN_FAILING_TESTS`.

**Tests run today (release):**
- `solidcraft-scan`: all 19 `wrap_scan` and `coil` tests pass (5 s). Among them:
  `a_wall_thinner_than_the_tolerance_leaves_no_side_of_more_than_two_faces` and
  `the_whole_network_fitted_at_once_holds_the_scan_at_a_capped_patch_count`.
- `solidcraft-engine`: these pass (294 s in all):
  - `wrap_scan_sews_a_wall_thinner_than_its_tolerance`, which alone takes over 60 s;
  - `a_drafted_housing_off_the_grids_axes_is_built_back_along_its_own_direction`;
  - `scan_to_cad_rebuilds_the_known_parts_to_their_volume`;
  - `scan_to_cad_rebuilds_the_known_designs_where_the_part_is`;
  - `a_spring_is_wound_back_with_coil_it`.

**New measurement: thin slabs.** 40 × 30 mm slabs at six thicknesses (0.05 to 1.0 mm), gridded
at 0.25 mm, f32, plus 0.01 and 0.03 mm noise on the 0.05 and 0.3 mm slabs. Each was wrapped at
0.2 mm, first with `wrap_bench` (wrap only), then with `solidcraft-cli` `scan.wrap_scan`, which
sews and certifies.
- **All 10 sew into one solid.** None has an edge of three or more faces. In every one, 99.98–100 %
  of the scan is within 0.2 mm.
- The 11-27 "0.3 mm: patch 213 folds over itself" no longer happens on these slabs.
- Patches with near-degenerate corners are still made: 0.0° on the 0.05 mm slab with 0.01 mm noise,
  0.3–2.5° on several others, and up to 179° at the other end. They passed the sewing's check here,
  but they are the next thing to break. The generator is
  `/private/tmp/claude-501/-Users-bluechetti-Projects-SolidCraft/33ae95d0-cb74-4c58-afd0-0a085fe63638/scratchpad/gen_slab.py`;
  copy it somewhere durable to keep it.
- **Fixed later on 11-28: the verdict reported "missing" places along a thin wall's rim** that the
  wrap does not have. On the 0.3 mm slabs it gives depths of 1.6–1.9 mm (more than five times the wall's own
  thickness) at the rims (x = 0, y = 0, y = 30, z = 0.3). Meanwhile the wrap's own scan-to-patches
  maximum is 0.16 mm. Three of the ten verdicts read `not_done` for this reason. The likely cause
  is not a ray. Traced: `deviation::facing` measures each point beyond the tolerance again, to the
  nearest model face facing the way the scan does there. It then spreads outward from every point
  that came out beyond. A sharp rim corner's normal leans halfway between the top and the side, and
  the nearest patch facing that way lay 1.2–1.9 mm along the rim. The fix: keep a re-measured
  distance only when the point lies square off the face it found (`SQUARE_OFF`, 25°), as a dent's
  floor lies under the face the material left. Test:
  `a_thin_slabs_wrap_has_no_place_deeper_than_it_lies_off_the_scan`, which fails without the fix
  (a place 1.18 mm deep, the wrap within 0.18 mm).

| # | In and verified | In, not verified | Still open: next step |
|---|---|---|---|
| 1 | Whole-network least-squares refit with foot-point parameter correction (`refit`, `solve_network`, `wrap_scan.rs:911`): 97.9 → 99.5 % on a bumpy-sphere test, no patch folds | The car rim (on Linux) | Measure the rim; then G1 penalty; then inner knots |
| 2 | Item budget follows the input: `validate_read` (STEP: 64 items an entity; native file: `MAX_VALUES`) | No test past 36k patches; no hostile test for the STEP bound | End-to-end slow test; hostile test; native body in place of STEP |
| 3 | Flips check the edges made in the same pass (`tidy`); a round with an overfull side is retried, else `WrapError::Sides` names the place | The pump (on Linux) | Make the on-scan check facing-aware; degenerate patch corners; rim verdict (above) |
| 4 | Two-way check of 0.05 mm against the true part for 10 known designs | 4 parts with no `.solidcraft.json` are held to volume only | Name the "six CAD-export parts" or drop the line in `SCAN-FORK.md` |
| 5 | Fixed later on 11-28: a pocket the body fills is read as a plug and cut, when its own reading proposes nothing (test `reconstruct_rest_cuts_a_pocket_the_body_fills`) | — | Kernel case for the stacked-prism join; a pocket read with no ring grown reads no prism |
| 6 | Spring from normals alone (`coil::read_by_motion`) | — | Threads, twisted bars, non-round sweeps, curved-spine lofts |
| 7 | Drafted prism off the grid keeps its own direction (tested 5° off) | — | Cavity subtraction for imperfect shells |
| 8 | — | — | Faceted-CAD path; coarse copy for fine noisy scans |

### 1. Wrap accuracy: what to do next
1. **Measure first.** Run `wrap_bench` on the car rim at 10,910 patches on the Linux machine. The
   99.5 % comes from a synthetic blob, so the rim result decides whether to do anything more. Time
   the refit too. It runs 3 rounds of up to 400 conjugate-gradient steps with a Jacobi
   (diagonal-only) preconditioner, and nobody has timed it at 36k–60k patches. If it is slow, the
   cheap improvement is a block-Jacobi preconditioner (each patch's 16 × 16 block inverted)
   before reaching for a sparse Cholesky.
2. **G1, as a linear soft penalty in the same solve.** Across each shared side, take the
   boundary point `b_i` and the next row in on both patches, `p_i` and `q_i`. Add the row
   `(p_i − b_i) + α (q_i − b_i) = 0`, weighted, with α fixed per side from the current net
   (|p − b| / |q − b|). This keeps the system linear (Eck & Hoppe get G1 by construction; a
   penalty is what a scan's tolerance needs). `network.rs` `tangency_across` already builds such rows.
   - Skip crease sides (the faces' dihedral past `CREASE`).
   - At corners where other than four patches meet, exact G1 with bicubics is impossible (the
     vertex enclosure problem; Peters, arXiv 1703.06717). The penalty just leaves a small residual
     there, which is fine at a scan's tolerance, but don't assert exact G1 in tests.
3. **Inner knots** (5 × 5 points, one inner knot each way) only after 1–2, and only if the rim
   still falls short. Two costs:
   - Neighbours must agree on a shared side's knots, so the refinement has to be uniform, or
     spread along whole strips of quads.
   - It costs about 1.5× the record items a patch, which eats into item 2's headroom.

### 2. Large wraps: what is left
- The new ceilings are about 78k patches (native file: 20M values at 257 a patch) and about 93k
  (256 MB). `MOST_PATCHES` = 60k fits under both.
- **Opening is still slow.** Re-reading the STEP costs about 1.3 ms a patch, so a 60k wrap with
  no cache takes about 80 s on every open.
- **Next:**
  1. A slow end-to-end test past 36k patches: wrap, save, open, and compare body for body.
  2. A hostile test: a short STEP that claims many items is refused.
  3. Then keep a `ScanSurface` as a native body blob, with STEP written only on export. The
     pattern exists: `Import` already holds `records` with empty `step`. But
     `step_in/records.rs:429` still calls `validate` with the 4M cap, so it would need
     `validate_read` too. This is a design-format change, so it needs its own file in
     `crates/doc/src/format/pending/`.

### 3. Thin walls: what is left
- **The on-scan check in `tidy` does not look at which way the scan faces** (`wrap_scan.rs:1113`
  is nearest distance only). On a thin wall the far skin passes it, which is how the two skins get
  joined. The fix is a nearest-facing query: the nearest scan triangle whose normal is within
  `FACING` of the coarse face's.
- `Under::under` has the opposite problem. It takes the nearest triangle, and if that one faces
  away it gives `None` rather than looking for the nearest one that faces the right way. On a wall
  thinner than the tolerance, places then fail. The same nearest-facing query fixes both.
- **Correction to 11-27:** `fair_corners` does not have `tidy`'s stale-map bug. After each change
  it marks every face round the changed points as touched, so a second flip cannot make the same
  edge in one pass. `overfull_side` catches it anyway.
- **Tried and not kept (11-28):** the facing-aware check in `tidy`, `fair_corners` and the
  collapses. It changed nothing on the ten slabs (both versions left 0 edges of three faces). With
  the stale-map fix turned off, the thin-wall test still passed with and without it, because the
  retry of a round with an overfull side hides the difference. With no case where it changes the
  result, and an extra search on every check, it was backed out. Bring it back with a case it
  fixes, such as the pump.
- **Next:**
  1. A minimum patch-corner angle in `fair_corners`'s acceptance, or a split, aimed at the
     0–2.5° corners measured above.
  2. Then the pump.

### 4. Known parts: what is left
`hole-block`, `parallel-bracket`, `sphere-seat` and `stepped-cylinder` have only a `.json` answer,
no `.solidcraft.json`, so they are held to volume alone. Either write their designs as commands
(10 minutes each) so the 0.05 mm two-way check covers all 14, or check against the answer's
dimensions. In `SCAN-FORK.md`, replace "Three of six clean CAD-export test parts" with what is
true now, or name that set.

### 5. Multi-feature prisms: what is left
1. **Correction, and done.** The table row above was wrong this morning.
   - aa35bd9190 had taken the plug reading back out. The rest rounds and the schema still passed
     `plug`, but nothing read it.
   - Why it read no prism: the selection's triangles and the sign were both turned over, but the
     planes were not. Find All faces every plane out of the material (`segment.rs:1083`), so the
     pocket's floor still faced up into the plug and was never its bottom.
   - Now `read_region_inside` turns over the triangles and the planes, and keeps the whole scan's
     sign.
   - The rest rounds read an inside piece as it is first. A missing hole is also scan inside the
     body, and reads as a hole, so it would otherwise be lost: forced to a plug, it broke four
     tests. Only when that reading proposes nothing is the piece read again as a plug.
   - Test: `reconstruct_rest_cuts_a_pocket_the_body_fills`.
   - Still open: read with no ring grown, the pocket reads no prism ("no slice halfway goes round
     them"). With the ring grown it reads one, along Y, and cuts the right pocket.
2. **Stacked-prism join.** The refusal is the boolean's "upstream status" code
   (`scan_refusal.rs:23` maps it to words). Save the two prisms of the counterbore plate as STEP,
   reproduce the join with plain `solid.*` commands, and file it in
   `tests/kernel-cases/booleans/`. Under the kernel rules a valid join must not be refused, so it
   is a kernel fix, not a scan workaround.
3. **There is no beautify step.** `constrain.rs` is the Free Form editor's point constraints, not
   a cleanup of rebuilt features. Reconstruct only snaps levels (`reconstruct.rs:650`) and groups
   lines within 5° (`:946`). Snapping near-parallel or square walls, equal radii and coaxial holes
   (Benkő et al. [6], Martin et al. [7]) is new work.
4. **Recent work worth reading for its methods:**
   - MiCADangelo (arXiv 2510.23429, 2025): constrained sketch-extrude sequences from scans, with
     the scan's fine detail kept.
   - Point2Primitive (arXiv 2505.02043): sketch curves predicted directly from point clouds.
   - CADFit (arXiv 2605.01171): optimises a construction sequence for volume overlap. It builds
     on an LGPL kernel: read the paper only, never its code.

### 6. Helical and swept parts: what is left
- `read_by_motion` reads only a whole spring: at least 90 % of the surface on one motion
  (`LEAST_MOTION_SHARE`), with a round wire.
- Run the same `motion` fit **per region** (Find All's freeform regions) to read threads, augers
  and twisted bars.
- For sweeps whose section is not round, and lofts along a curved spine: place slicing planes from
  a skeleton (Krissler et al., JCDE 2017), fit each section with `profile.rs`, and sweep or loft
  through them.
- Zhao (Applied Sciences 2024, 14(14):6183) treats extrude, revolve, sweep and loft as one family
  of swept bodies driven by a section and a path. That is a good frame for one reader in place of
  four. It too uses an LGPL kernel: read the paper only.

### 8. Find All: correction and next step
The 11-27 description is out of date. Since 2026-11-20 (42e6ebfa05), the noise patch grows to
`NOISE_TRIANGLES` = 80 triangles (out to four times the reach), and seeds fit up to
`PATCH_POINTS` = 3,000 points. The causes and fixes still stand.
- `survey::cad_drawn` exists and `fit.rs` uses it, but `find_all` never does. The faceted-CAD path
  (fix 2) is therefore a new branch at the top of `find_all`.
- Its method is in Váša et al. (GRAPP 2019): CAD-exported vertices lie exactly on their surfaces.
  Sandia's SAND2018 STL-to-B-rep report has the same "maximal same-surface triangle sets" step.

### Not researched yet
The other `SCAN-FORK.md` gaps were not looked at: 18 clicks from scan to STEP, the verdict not
shown in the window, and wrapped faces that are not editable features.

---

## 1. Organic parts: Wrap Scan 97.8 % within 0.2 mm on the car rim, others 99.5 % at the same patch count

**What it does now** (`crates/scan/src/wrap_scan.rs`)
- Each side of each quad is one cubic Bézier. Its ends are put *on* the scan, and its two inner
  control points are fitted to the heights of **7 places along the straight chord**, at fixed
  parameters t = k/8 (`side`, line 339).
- Each patch is one bicubic Bézier. Its 12 border points come from the sides, fixed. Only the **4
  inner points** are fitted, to **64 places** (an 8 × 8 grid), with fixed (u, v) (`fit_inner`,
  line 412). Its second pass re-projects the same (u, v) along the coarse normal; the parameters
  themselves never move to the foot points.
- A place's "point under" is the nearest scan triangle to the place, with the height taken along
  the coarse face's normal (`Under::under`, line 316), not where the surface's own normal meets it.
- Continuity across sides is G0 only.
- Once the patch count hits `max_patches`, the rounds stop (`capped`), so at a fixed patch count
  accuracy depends only on how well each patch is fitted.

**Cause** (confirmed from the code; the share of the gap each part makes is likely, not measured)
1. **Few degrees of freedom, fitted one piece at a time.** A patch has 16 control points but only 4
   of them see the scan's area. The 12 border points are fixed beforehand from a line of 7 samples
   each, which cannot see the surface either side of the side. So error builds up along the sides.
   Tools that reach 99.5 % at the same patch count almost certainly use more control points per
   patch (B-spline patches with inner knots) and fit the network as a whole.
2. **Corners interpolate the scan**, so the noise at each corner goes straight into the surface.
3. **Fixed parameters and a height measured along the coarse normal** (point-distance minimisation
   with no parameter correction). Where a patch leans away from its coarse triangle's normal, the
   residuals are measured the wrong way and the fit is biased. On a rim's spokes and lip that is
   most of the surface.
4. **64 samples per patch**, whatever the number of scan points under it, so detail finer than an
   eighth of a patch is aliased.
5. **G0 creases** between patches make kinks on smooth regions. Those cost the "within" share
   along every side.

**The better fit is already in this crate.** `crates/scan/src/net_fit.rs` (Fit Patches) fits a
bicubic net to scan points in all three directions by least squares, held smooth by the thin-plate
bending of its net, and moves each point's place to its foot on the surface between rounds
(Hoschek's parameter correction; Weiss, Andor, Renner and Várady 2002). `crates/scan/src/network.rs`
(Free Form networks) solves shared points of faces that share whole sides as one least-squares
problem, with tangency rows across smooth seams (`tangency_across`, line 1450). Wrap Scan uses
neither: it has its own weaker fit (`side`, `fit_inner`). So most of fixes 1, 2 and 4 below are
reuse, not new algorithms.

**Fixes, best payoff first**
1. **One global least-squares fit of the whole network** (Eck & Hoppe 1996, see [2]). Unknowns:
   every control point, with shared side points shared and corners free. Data: every scan vertex,
   or an even sample of several per patch, each with its own (u, v) on its patch. Add a small
   thin-plate (bending) term as the regulariser in place of the Coons hold. It is one sparse
   system (about 3 × (control points) unknowns). Sparse Cholesky or conjugate gradients solves it;
   a 12,000-patch wrap has about 120k–200k unknowns, which is fine. It removes causes 1, 2 and 4
   at once.
2. **Parameter correction / squared-distance minimisation.** Alternate solving the control points
   with projecting each data point to its foot point on the current patch (Hoschek's parameter
   correction). Better still, use SDM, which minimises the squared distance through a
   curvature-informed quadratic approximation and converges much faster than point-distance
   minimisation, and is stable where the tangent-distance variant is not (Wang, Pottmann, Liu,
   TOG 2006 [1]; extended to surfaces in Liu Yang's thesis and Cheng et al. TVCG 2007 [3]). It
   removes cause 3.
3. **More degrees of freedom per patch at the same count.** Let each quad be a bicubic B-spline
   with 1–3 inner knots each way (C² inside: 5 × 5 to 7 × 7 control points), raised per patch
   where its residual is high. The same face count holds 2–4× the shape. For a fair comparison
   with other tools this matters most: the comparison is "at the same patch count", not at the
   same number of control points.
4. **G1 across sides.** Add the tangent-plane conditions across each shared side as soft
   penalties in the same solve (`network.rs` already builds such rows for Free Form networks:
   `tangency_across`, line 1450). Leave sharp sides out, using `straighten_sharp_corners`' crease test. Eck & Hoppe
   get G1 by a surface-spline construction; a penalty is simpler and good enough for a scan's
   tolerance.
5. **A better layout** (a longer-term step). Quads from a cross field aligned to the principal
   curvature directions (Campen & Kobbelt 2014 [4]; trimmed-NURBS fitting on a field-aligned quad
   layout, arXiv 2410.14318 [5]) need fewer patches than three quads per coarse triangle for the
   same error. Do this only after fixes 1–3: the fit, not the layout, is what loses most now.

**Check:** `wrap_bench` on the car rim at 10,910 patches: `within` at 0.2 mm before and after
each fix, plus `max` and the time taken. Run the engine test
`wrap_scan_makes_a_closed_scan_one_solid_within_its_tolerance` on a sphere, and also hold the
volume to a tighter bar (the facet sag is 0.04 mm; the patches should come close to it).

---

## 2. A wrapped body of more than about 40,000 patches cannot be saved

**Cause (confirmed by reproducing it).** It is not the save. A wrap past about 36,000 patches is
refused *when the feature is added*, before any save:

> `STEP import: no bodies (solid 'Body1': not imported: the record is invalid: portable B-rep: item budget)`

(A 20 mm sphere scan of 145,200 triangles, `scan.wrap_scan` at tolerance 0.0005 with
`max_patches` 60,000, failed this way after 64 s.)

How it happens:
1. Wrap Scan sews the patches, writes the body out as **STEP text**
   (`scan_wrap_scan.rs:165`, `step_export`) and keeps the text in a `ScanSurface` feature
   (`document.rs:2842`). Evaluating the feature reads that STEP back in.
2. A record read from outside the kernel (STEP, or the native body file) is checked by
   `Brep::validate()`, which caps it at **`MAX_ITEMS` = 4,000,000 items**
   (`solidcore/crates/solidcore-record/src/brep.rs:26`, `Budget::input`, lines 339–348). Every
   control point, knot, vertex, face and edge counts as one item.
3. A wrap patch costs about 110 items: its surface has 16 points and 16 knots, and its two edges
   each have a 3D curve and two pcurves of 4 points and 8 knots. 4,000,000 / ~110 ≈ **36,000
   patches**, the limit reported as "about 40,000".
4. The model cache can't hold the body either. `encode_native_body` and `decode_native_body` both
   run `solidcore_record::native::check` → `validate()`, the same 4M budget
   (`solidcore-record/src/native.rs:103`).

What was ruled out (measured on wraps of 904 and 9,278 patches; costs are exactly linear):

| Limit | Cost per patch | Patches at the limit |
|---|---|---|
| Record item budget, 4M items (`brep.rs:26`) | ~110 items | **~36,000: this is the one** |
| Native file values, 20M (`native.rs:25`) | 257 values | ~78,000 |
| Native file bytes, 256 MB (`native.rs:21`) | 2,885 bytes | ~93,000 |
| Embedded STEP part, 512 MB (`limits.rs`, `MAX_STEP_BYTES`) | ~1,950 bytes | ~275,000 |
| Design file | none on the desktop | — |

A cost that grows with patch count also shows up on opening: re-importing the STEP took **12.1 s for
9,278 patches** (1.3 ms a patch), so a design with a 36,000-patch wrap and no usable cache spends
about a minute or more re-reading it on every open.

**Fixes, best payoff first**
1. **Make the budget follow the input's size, not a fixed count.** The budget exists to bound the
   work on hostile input before anything walks it. That bound holds just as well if the item limit
   is proportional to the bytes being read (an item needs at least a few bytes of STEP or native
   binary), while the bytes stay bounded by the file limits. For example:
   `limit = max(MAX_ITEMS, bytes / 4)`. This removes the cap for real files without opening a hole,
   and follows the pattern already used for `max_manifest()` (#20724). Add hostile tests: a short
   file that claims many items is still refused.
2. **Don't round-trip a just-built body through STEP.** The sewn body was built by the kernel in
   memory, so `validate_built()` applies to it (`brep.rs:772`). Keep it as the feature's
   evaluated result directly, and store it in the design as a native body part (as meshes are
   stored as `.mesh` blobs), with STEP only for export. That also removes the minute-long STEP
   re-import on open.
3. **Fewer items per patch.** Merge regular blocks of patches into one multi-span B-spline face
   (n × m Bézier patches → one surface with inner knots), which removes most of the inner edges and
   their pcurves. That roughly halves the items, makes the body smaller, and makes tessellation and
   booleans faster too. It is the "multi-block" step of arXiv 2410.14318 [5], and with item 1's G1
   fit it becomes the natural form of the result.
4. **Stopgap now: cap and say so.** `MOST_PATCHES` is 60,000 (`scan_wrap_scan.rs:65`) but nothing
   above ~36,000 can be kept. Until fix 1 lands, cap `max_patches` at what the budget allows (or
   check the item count before the STEP step), and say why in the reply instead of failing after
   the whole wrap ran.

**Check:** the reproduction above as a test (it takes about a minute in release, so mark it like
the other slow scan tests), then save, open, and compare the body number for number. Add a hostile
test for fix 1.

---

## 3. The water pump is refused: an edge shared by three faces

**Cause (confirmed on a synthetic part; the pump itself still to be checked).** The refusal is the
kernel's `sew: nonmanifold edge contact` (`crates/kernel/src/sew.rs:1078`). It reproduces on a
closed 40 × 30 × **0.05 mm** slab wrapped at tolerance **0.2 mm**:

| Slab | Tolerance | Result |
|---|---|---|
| 0.05 mm | 0.2 | **refused: `nonmanifold edge contact`** |
| 0.1 mm | 0.2 | solid, 316 patches |
| 0.3 mm | 0.2 | **refused: `patch 213 folds over itself`** (a second, separate failure) |
| 1.0 mm | 0.2 | solid, 444 patches |
| 0.05 mm | 0.05 | solid, 1,048 patches |

So it happens where a wall is much thinner than the tolerance, which a pump's vanes and webs are.

How it happens, traced step by step:
1. The scan is fine and the reduced coarse mesh is fine: no edge of three faces after `reduce_once`.
2. **`tidy`'s edge flips make the bad edge** (`crates/scan/src/wrap_scan.rs:782–835`). Each pass
   builds the edge map `by_edge` once, then flips many pairs. A flip is refused if its new edge
   already exists, but it is only checked against the map from *the start of the pass*. Edges the
   pass itself has just made are not in it. Two flips in one pass that make the same new edge (two
   pairs with the same two opposite corners) leave that edge with four faces.
3. On a thin wall this is easy to hit: the flip's own "still on the scan" checks (`on_scan`,
   nearest distance ≤ tolerance) are met by the *other* skin of the wall, so flips that join the
   two skins across the wall pass. In the reproduction the edge runs from a top corner
   (z = 0.05) to a bottom corner (z = 0).
4. The patch layout then gives that edge's side four patches, and the sewing refuses it.

Checked: with one extra check (a set of the edges made in this pass, tested beside `by_edge`), the
same input gives **0** edges of three faces and every patch side used exactly twice, against 1 and 2
without it. (It was checked in the scan crate, on the scan as the engine reads it: f32-rounded, as
an STL import does. Without the rounding the same slab happened not to trigger it.)

**Fixes, best payoff first**
1. **Track the edges each flip pass makes** in `tidy` (`wrap_scan.rs:798`) and in `fair_corners`
   (`wrap_scan.rs:1349`, the same stale-map pattern), and refuse a flip whose new edge is in
   either. A few lines. Regression test (in `wrap_scan.rs`'s tests, the area file): the 0.05 mm slab
   above, its coordinates rounded to f32, at tolerance 0.2, must give a coarse mesh with no edge of
   three faces, and the engine test must sew it into one solid.
2. **Don't let a flip or collapse join the two skins of a thin wall.** Test "on the scan" against
   the scan *on the same side*: the nearest scan triangle must face within ~72° of the faces' own
   normal, as `Under::under` already demands with `FACING`. That keeps a 0.05 mm wall a wall in the
   coarse mesh, instead of zipping it together.
3. **Check the coarse mesh before laying patches** (cheap, O(edges)): if any edge has more than two
   faces, say where, instead of failing in the sewing. Also make the kernel's message name the
   place.
4. **Separately, the 0.3 mm "patch folds over itself"** is a second failure on thin walls, worth its
   own trace. The likely cause is a patch whose inner points are pulled toward the far skin, the same
   cross-wall confusion as fix 2.
5. **Optionally, sew the network by its own connectivity** rather than by rounded positions
   (`Builder::edge`, `sew.rs:276`, keys on a 1e-6 mm grid). Wrap Scan knows which two quads share
   each side. It doesn't fix this bug, whose edge is wrong in the topology itself, but it removes a
   class of false matches between sides that only happen to coincide.

**Check:** the regression test above; then the pump on the Linux machine, where the refusal should
either go or move to a place fix 3 names.

---

## 4. The six clean CAD-export test parts (block, holes, gear)

**Re-run today:** `scan_to_cad_rebuilds_the_known_parts_to_their_volume` passes: **all 14 RulerCraft
known-answer parts** are rebuilt to within 0.25 % of the scan's volume (8.4 s).

**But:**
- The "six clean CAD-export parts (block, holes, gear)" in `SCAN-FORK.md` are not in the repo or on
  this Mac, and no commit names them. They are a different set from the 14 RulerCraft parts (no
  gear among those). Re-run them on the machine that has them, or say in `SCAN-FORK.md` which set
  the line means.
- **The test holds volume only.** Two wrong models can have the right volume (a chamfer the wrong
  way round, as the chamfer test itself notes; a hole moved). The answers in
  `tests/fixtures/rulercraft-known/*.json` and `*.solidcraft.json` hold the true dimensions and
  bounds. Compare against them: the bounding box, hole diameters and positions (from
  `body_topology`'s cylinders), face counts by kind, and a two-way distance from the rebuilt body
  to the answer design's own body (the scan-bench `position` bar already does this for
  `tests/scan-cases`).
- **Update `SCAN-FORK.md`** with the result: "14 of 14 known-answer parts rebuild within 0.25 % by
  volume", with the caveat until the stronger checks exist.

---

## 5. Reconstruct on multi-feature prismatic parts: shells, open bottoms, many small features come out mm off with material missing

**What it does now** (`crates/scan/src/reconstruct.rs`): along each direction a plane faces, the part
is cut into slabs at every level where a plane faces that way or a wall ends. Slabs one after
another with the same walls make one extrusion. A turned reading, repeats and holes are added on
top. Scan to CAD then runs Reconstruct the Rest (`scan_reconstruct_rest.rs`), greedy rounds that
read the largest unexplained piece and keep a step only when it improves the result.

**Causes** (likely; each is suggested by the code and the known-problem notes)
1. **Slab cutting is global.** Every small feature's levels cut slabs across the *whole* part along
   that direction, so many small features break one prism into many short ones. One mis-read wall
   in any slab then breaks a run, and material goes missing between slabs.
2. **The kernel refuses some joins of prisms stacked on a shared plane** (known problem: "the faces
   could not be joined where they meet"), so a correct reading is dropped.
3. **The rest rounds only add.** They pick the largest *unexplained* piece of scan, which is scan
   outside the model, so model material outside the scan (a wrong extra) is never cut back.
4. **Shells** depend on item 7's limits.

**Fixes, best payoff first**
1. **Signed residual rounds.** In Reconstruct the Rest, read both ways: scan outside the model →
   add (extrude or boss), model outside the scan → cut (pocket or hole). The deviation map already
   has `volume_below`/`volume_above` and per-region `side`. This is the closed loop
   ("analysis by synthesis") most practical pipelines use, and it targets "material missing"
   directly.
2. **Local feature reading before global slabs.** Read the main body first, with only the planes
   and walls that cover a large share of the area (an envelope prism or a turned body). Then read
   each small feature as its own prism *relative to the face it sits on* (a boss or pocket: its
   walls, its floor, and the face it starts from). This is the extrusion-cylinder decomposition
   that Point2Cyl [9] learns. Here it can be read directly from Find All's faces, because
   each feature's walls and floor are already fitted.
3. **Fix the stacked-prism join in the kernel** (`solidcraft-kernel-rules`: valid input never
   becomes a refusal). Two prisms sharing a plane face are a coplanar-face boolean case. Merge the
   coplanar faces before the join, or build the stack as one profile per level. A kernel test case
   in `tests/kernel-cases` fixes the behaviour.
4. **Beautify with constraints after reading** (Benkő, Kós, Várady et al. CAGD 2002 [6]; Martin et
   al. CAD 2004 [7]). Snap near-parallel or near-perpendicular walls, coaxial holes and equal radii
   to exact relations, choosing a consistent subset by degrees of freedom. A few tenths of a degree
   on a long wall is the "several millimetres off" at the far end. `crates/scan/src/constrain.rs`
   exists, so check what it already covers before adding.
5. **For a small number of primitives, search a CSG tree globally** (InverseCSG, SIGGRAPH Asia
   2018 [8]). Once the faces are fitted, which union or difference of their half-spaces
   explains the scan is a discrete search. It is worth it only for parts with few faces, since it
   doesn't scale like the greedy route.

**Check:** add multi-feature cases to `tests/scan-cases` (a plate with 8–12 bosses and pockets of
two depths, an open-bottom box with ribs) and run `cargo xtask scan-bench` at all three noise
levels. The bench's `position` bar against the true part is the right measure.

---

## 6. Lofted, swept and helical parts (a blade, a bent bar, a spring)

**Correction first:** this gap is narrower than both `SCAN-FORK.md` and the skill's "Known
problems" say. Reconstruct *does* propose `scan.coil_it`, `scan.pipe_it`, `scan.tubes_it` and
`scan.loft_it` (`crates/engine/src/cmd/scan_reconstruct.rs:559`, `proposals`, added in 097e8bbc83 on
2026-11-13, the same day the "proposes nothing yet" note was written). What limits them is what each
reader needs:

| Reader | Reads | Gives up when |
|---|---|---|
| Coil It (`coil.rs`) | a spring from Find All's **tori**, alike and on one axis | fewer than `LEAST_PIECES` tori, as on a fine wire or a noisy scan where Find All reads none |
| Pipe It (`pipe.rs`) | a **round** bar bent in **one plane**, from cylinders and tori | the section is not round, or the path leaves its plane |
| Tubes It (`tubes.rs`) | round tubes bent in 3D, from cylinders and tori | the section is not round |
| Loft It (`loft.rs`) | sections along a **straight** direction (end planes, or the longest) | a slice is not one closed loop; the part curves along its length |

So the open cases are: helical surfaces that are not springs (a screw thread, an auger, a twisted
bar); a bent bar or rib whose section is not round; a loft along a curved spine (a curved blade);
and anything where Find All does not first read the tori and cylinders the readers build on (item 8).

**Methods**
1. **One test for helical, turned and extruded surfaces, from normals alone.** Every surface swept
   by a rigid motion has its normals in one *linear line complex*. Fit a linear complex to the
   scan's (point, normal) lines: a 6 × 6 eigenvalue problem, whose smallest eigenvector gives the
   motion's axis and pitch. Pitch 0 means a surface of revolution, an infinite pitch an extrusion,
   and anything else a helix (Pottmann & Randrup, *Computing* 1998 [10]; Pottmann, Hofer,
   Odehnal & Wallner, ECCV 2004 [11], tested on gear wheels). It needs no Find All shapes, so Coil
   It can start from it when no tori are read, and threads, augers and twisted bars come out of the
   same test, with the pitch as an editable parameter. Andrews & Séquin (CAD 2013 [12]) generalise
   it to any motion linear in its parameters (spirals, similarities), by a generalised eigenvalue
   problem, region by region.
2. **Sweeps of any section along a 3D path.** Generalise Pipe and Tubes: slice square to the path
   at intervals, fit each slice's section with the profile fitter (`profile.rs`), check the sections
   are alike, and sweep that profile along the path through their centres (the Purdue CAD 2012
   method [13]). Where Find All leaves the region freeform, start the path from the region's
   skeleton.
3. **Lofts along a curved spine.** Let Loft It slice square to a fitted spine curve instead of one
   straight direction. Place the stations where the section changes most, not evenly. Reconstruct
   already notices that a lofted part looks like drafted prisms at its flat ends
   (`reconstruct.rs:2454`); that is the place to try the curved-spine loft.
4. **Update the notes.** Change the known-problem line in `skills/solidcraft-scan-to-cad/reference.md`
   and `SCAN-FORK.md` to say what is actually missing (the four cases above).

**Check:** synthetic parts with known answers, made with SolidCraft's own coil, sweep and loft and
turned into noisy scans by the scan-bench generator: an M10 thread, a twisted flat bar, a
rectangular bar bent in 3D, a curved blade. Check pitch, radius, path and sections against the
answers.

---

## 7. Shells: read only where every flat outside wall has an inner face behind it; drafted prisms only within 0.1° of the grid

**What it does now:** a shell's walls are pairs of facing planes of one thickness (`shell_of`,
`reconstruct.rs:1787`, needs `LEAST_SHELL_SIDES` 3 directions and `LEAST_SHELL_SHARE` 50 % of the
flat area). A drafted prism's direction is snapped onto X, Y or Z when it is within `ON_GRID`, and
left as it is otherwise: "the kernel shells a tapered body reliably only so" (`reconstruct.rs:864`,
`on_grid` at `:678`).

**Fixes**
1. **Drafted prisms off the grid: build in the prism's own frame, then move it.** Rotate the
   profile and direction so that the prism runs along Z, build and shell it there (where the
   kernel is reliable), then place it with one rigid `solid.move`. Alternatively, run
   `scan.align_datum` on the scan before Reconstruct and move the result back. Either way the
   limit goes, and the "stand the scan on its base first" advice in the skill becomes automatic.
   Separately, file a kernel case for the off-axis tapered shell: it is a kernel bug by the
   kernel rules (valid input never becomes a refusal).
2. **Shells without a perfect inner face behind every wall: subtract the cavity instead of
   shelling.** Read the inner faces as a second prism (or set of prisms) of their own, the cavity,
   and cut it from the outer one. That handles walls of differing thickness, ribs and bosses
   inside, an open bottom, and walls whose inner face Find All missed. The cavity's walls are
   simply where the scan says. Then *beautify*: if all the wall pairs are one thickness within
   `SAME_WALL`, replace the cut with a Shell feature, so the thickness is one editable parameter.
3. **Find the missing inner faces with rays, not with Find All's faces.** `scan.wall_thickness`
   already shoots rays into the material. Use it to pair each outside wall with whatever is behind
   it, so a wall whose inner face Find All read as freeform, or split, still pairs.

**Check:** the scan-bench `rounded-block` and a new open-bottom drafted box at 0°, 3° and 7° from
the grid, all three noise levels.

---

## 8. Find All reads less on fine, noisy scans and on faceted CAD STLs

**What it does now** (`crates/scan/src/segment.rs`): the noise is read as the 30th percentile of a
quadric's spread over 200 patches, each capped at **400 triangles**. A shape must lie within 2.5 ×
noise of every corner it takes. A coarse scan (long triangles) is subdivided first and the result
carried back (`find_all`, line 692). A noisy one is read again on a copy smoothed with its edges
kept.

**Causes (likely)**
- **Fine and noisy:** the work is set per triangle (a 400-triangle noise patch, 48-triangle seeds,
  every *corner* within the band), so a very fine scan has tiny patches where the noise swamps the
  curvature. A cylinder's patch reads as a plane, or as nothing. The smoothed-copy fallback rounds
  chamfers and small features (the module's own note).
- **Faceted CAD STLs:** the triangles' corners lie exactly *on* the true surface and the flat
  facets inside it. Subdividing adds points that lie off the surface by the sag, which is why each
  shape is fitted again on the scan's own triangles afterwards. Meanwhile the triangles are long and
  thin, so few lie in a seed's reach.

**Fixes**
1. **Fine noisy scans: read on a coarser copy, the mirror of the subdivided copy.** Remesh or reduce
   the scan to an even edge length of a few times the noise (or to the Mitra–Nguyen optimal
   neighbourhood size from noise, curvature and density [14]). Run Find All there, carry back with
   `carried_back`, and refit on the full scan. Averaging many points into each coarse vertex cuts
   the noise by about √n without rounding creases, as the edge-kept smoothing does. `reduce_held`
   and `remesh` are already there.
2. **Faceted CAD STLs: a path of their own.** Survey can already tell a CAD mesh (`cad_drawn`).
   For such a mesh:
   - fit shapes to the **vertices only** (they are exact), never to triangle samples;
   - grow regions across edges whose **dihedral angle stays consistent** (a tessellated cylinder's
     strip has the same angle at every edge across it; a crease is a jump), so long thin
     triangles join their strip at once;
   - classify the region by fitting all five kinds to its vertices, with a tolerance near the
     file's precision (f32: about 1e-6 × size), not near a noise.
   This is the case Váša et al. treat in "Analytic Surface Detection in CAD Exported Models"
   (GRAPP 2019 [15]): CAD-exported vertices lie exactly on the analytic surfaces, so the
   problem differs from scans. See also Bénière et al., CAD 2013 [16], for a full pipeline from
   industrial meshes to B-rep. This should be faster than the subdivided copy and read more,
   because nothing is added.
3. **Optional, for very large or very noisy scans:** efficient RANSAC on points (Schnabel, Wahl &
   Klein, CGF 2007 [17]: planes, spheres, cylinders, cones and tori, millions of points in under a
   minute, robust to outliers) as a seed generator for the existing region growing, not a
   replacement. Hierarchical face clustering (Attene et al., 2006 [18]) is the alternative
   bottom-up route.

**Check:** `find_all_bench` on a T-LESS CAD model and on the same part's noisy scan, compared on
`in_shapes`, number of faces read and time. Add a fine-scan variant to `tests/scan-bench.toml`
(`edge = 0.1` at `sigma = 0.1`).

---

## Suggested order

1. **Item 3, fix 1** (track the edges a flip pass makes): a few lines with a known reproduction,
   and it turns a hard refusal into a result.
2. **Item 2, fix 4 then fix 1**: cap and explain first (an hour), then the size-relative budget
   (small, in solidcore-record, with hostile tests), then fix 2.
3. **Item 4**: stronger known-part checks. Cheap, and every later change is measured against
   them.
4. **Item 1, fixes 1–2** (global fit with parameter correction): the biggest accuracy gain, and
   item 2's G1 and merging steps build on it.
5. **Item 7, fix 1**, then **item 8, fix 2**, then **item 5, fix 1**.
6. **Item 6**: fix the notes now (they understate what exists), then the line-complex test (small,
   and it covers springs, threads and twisted bars at once).

---

## Sources

1. [Wang, Pottmann, Liu: Fitting B-spline curves to point clouds by curvature-based squared distance minimization (TOG 2006)](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2006/wpl_curves_06/wpl_curves_06.html)
2. [Eck, Hoppe: Automatic reconstruction of B-spline surfaces of arbitrary topological type (SIGGRAPH 1996)](https://hhoppe.com/proj/bspline/), [PDF](https://hhoppe.com/bspline.pdf)
3. [Cheng et al.: Design and analysis of optimization methods for subdivision surface fitting (TVCG 2007)](https://i.cs.hku.hk/~kykwong/publications/ksdcheng_tvcg2007.pdf); [Liu Yang thesis (SDM for B-spline surfaces)](https://i.cs.hku.hk/GraphicsGroup/publications/thesis/Liu%20Yang_Thesis.pdf)
4. [Campen, Kobbelt: Quad layout embedding via aligned parameterization (CGF 2014)](https://www.graphics.rwth-aachen.de/media/papers/campen_cgf2014_preprint.pdf)
5. [Scalable field-aligned reparameterization for trimmed NURBS (arXiv 2410.14318)](https://arxiv.org/pdf/2410.14318)
6. [Benkő, Kós, Várady, Andor, Martin: Constrained fitting in reverse engineering (CAGD 2002)](https://orca.cardiff.ac.uk/1812/1/ConstrainedFitting.pdf)
7. [Martin, Benkő, Kós, Várady: Constraints for beautification of reverse engineered geometric models](https://orca.cardiff.ac.uk/id/eprint/1849/1/choosing_constraints.pdf); [Recognizing geometric patterns for beautification (SMI 2001)](https://orca.cardiff.ac.uk/31752/1/GeometricPatterns.pdf)
8. [Du et al.: InverseCSG (SIGGRAPH Asia 2018)](https://inversecsg.csail.mit.edu)
9. [Uy et al.: Point2Cyl, point clouds to extrusion cylinders (CVPR 2022)](https://arxiv.org/abs/2112.09329)
10. [Pottmann, Randrup: Rotational and helical surface approximation for reverse engineering (Computing 1998)](https://orbit.dtu.dk/en/publications/rotational-and-helical-surface-approximation-for-reverse-engineer/)
11. [Pottmann et al.: Line geometry for 3D shape understanding and reconstruction (ECCV 2004)](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2005/hopsw_line_05/paper_docs/line.pdf)
12. [Andrews, Séquin: Generalized, basis-independent kinematic surface fitting (CAD 2013); Andrews' thesis](https://www2.eecs.berkeley.edu/Pubs/TechRpts/2013/EECS-2013-103.pdf)
13. [Reverse 3D modeling of swept components from meshes (CAD 2012, Purdue)](https://engineering.purdue.edu/cdesign/wp/wp-content/uploads/2012/05/reverse_3d_modeling_cad2012.pdf)
14. [Mitra, Nguyen: Estimating surface normals in noisy point cloud data](https://graphics.stanford.edu/courses/cs348n-22-winter/PapersReferenced/normal_estimation_ijcga_04.pdf)
15. [Analytic surface detection in CAD exported models (GRAPP 2019)](https://www.scitepress.org/Papers/2019/73967/73967.pdf); [Sandia SAND2018 STL to B-rep](https://www.osti.gov/servlets/purl/1508703)
16. [Bénière et al.: A comprehensive process of reverse engineering from 3D meshes to CAD models (CAD 2013)](https://hal-lirmm.ccsd.cnrs.fr/lirmm-00857347/document)
17. [Schnabel, Wahl, Klein: Efficient RANSAC for point-cloud shape detection (CGF 2007)](https://cg.cs.uni-bonn.de/backend/v1/files/publications/schnabel-2007-efficient.pdf)
18. [Attene, Falcidieno, Spagnuolo: Hierarchical mesh segmentation based on fitting primitives (Visual Computer 2006)](https://doi.org/10.1007/s00371-006-0375-x)
19. [G1-smooth splines on quad meshes with 4-split macro-patch elements (arXiv 1703.06717)](https://arxiv.org/pdf/1703.06717)
20. [MiCADangelo: fine-grained reconstruction of constrained CAD models from 3D scans (arXiv 2510.23429)](https://arxiv.org/html/2510.23429v1)
21. [Point2Primitive (arXiv 2505.02043)](https://arxiv.org/html/2505.02043v3); [CADFit (arXiv 2605.01171)](https://arxiv.org/html/2605.01171)
22. [Zhao: Reconstructing solid CAD features from a segmented manifold triangular mesh (Applied Sciences 2024)](https://doaj.org/article/dab903749f8f41eea2931451a6da0d85)
23. [Krissler et al.: cross-sectional shape recovery of 3D branching structures from point clouds (JCDE 2017)](https://www.bohrium.com/paper-details/automated-cross-sectional-shape-recovery-of-3d-branching-structures-from-point-cloud/813085619252101121-3918); [Purdue swept components (CAD 2012)](https://engineering.purdue.edu/cdesign/wp/wp-content/uploads/2012/05/reverse_3d_modeling_cad2012.pdf)
