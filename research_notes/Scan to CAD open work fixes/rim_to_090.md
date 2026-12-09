# rim-whole from 0.8135 to 0.90: root causes and the lasting design

Scope: code read on branch `scan-gaps` at 416cc3578f (nothing built or run). Repo facts cite the file; literature cites a URL. Three papers were read in substance (Liu/Pottmann/Wang 2006, Hofer et al. 2005, Bartoň/Pottmann/Wallner 2014); the Cardiff/SZTAKI papers (Benkő, Kós, Lukács, Várady, Martin) could only be read at abstract level (the repository returned 403, the publisher a login), and are marked so.

Budget, for orientation: 18.65 points of the scan are out. The form reading splits them as `model_off` 6.0, `unmatched` 4.0, `shape_far_off` 3.2, `unread` 3.1, `shape_off` 2.2, `extent_off` 0.3 (SCAN-PLAN.md:387-395). 0.90 needs 8.65 of them back.

## 1. The spokes' inner ends at the hub (about 3 points)

### Takeaway
The miss is built in on purpose: the loft's sections are shrunk away from the scan by a rule that depends only on distance from the axis, and the hub is a median body of revolution cut off square at the windows' near edge, so the ring where spokes, window crotches and hub merge is held by neither body. The lasting construction is a sector solid (one spoke clipped to its own symmetry wedge, following the scan with no inset), cut transversally by the revolved hub, patterned, with the crotch and the junction made by blends.

### Cited Findings
- The hub is the set of half-plane cells inside at half or more of 12 planar cuts evenly round the axis (`HUB_TURNS = 12`), then kept only out to `within` = the windows' near edge, "its outer end square across" — `crates/scan/src/wheel.rs:652-659, 705-728, 780-790`; called with `within: wheel.near` in `crates/engine/src/cmd/scan_reconstruct.rs:2664-2667`.
- That hub held 63.9 % of the hub's scan within 0.2 mm (58.3 % before), 9.8 % of it over 3 mm off — commit 77d6b4e24c message. The hub is 9.9 % of the scan's area (SCAN-RESEARCH.md:707-712), so about 3.6 points of the whole are still out on the hub.
- Extending the hub 20 % past the windows' inner corners and cutting the corners from it was tried and was worse (79.3 %) — commit 77d6b4e24c.
- A spoke is read as closed loops in parallel planes square to its run; a loop is the spoke's while its box is at most 1.6 times the middle loop's (`ALONE_MOST`), and the walk inward stops at the first loop wholly within `near + 2 tolerance` of the axis — `crates/scan/src/spoke.rs:205-252`.
- Every section is then drawn in from the scan: the first loop by 5 tolerances (at least 1 mm) all round; the others by 0.75 tolerance at the hub's rim, ramping to zero only 25 tolerances (5 mm) outside it and growing to 1 mm over 40 tolerances inside. The amount is a function of each point's distance from the axis alone and moves the point toward the middle of the loop's box — `crates/scan/src/spoke.rs:43-50, 261-294`.
- The stated reason: where the loop is the hub's own section "the loft and the turned hub are two fits of one surface, a few hundredths apart, and the kernel cannot join bodies whose faces nearly coincide" — `crates/scan/src/spoke.rs:261-266`.
- At most 18 sections per loft, neighbours differing at most 15 % in width or thickness (loosened up to 4x), because "across one span of a larger change the loft's skin overshoots and the body has no volume" — `crates/scan/src/spoke.rs:55-62, 345-375`.
- Sections are periodic splines fitted to a quarter of the tolerance, loosened to the whole of it if refused — `crates/engine/src/cmd/scan_reconstruct.rs:2705-2717`.
- A spoke alone, away from its ends, is fine: 98.9 % of a spoke within 0.2 mm of a loft through its own sections — `crates/scan/src/spoke.rs:4-7`.
- No blend is built at either end of a spoke; `lofted_spokes` is revolve hub, loft and join, optional pattern, revolve barrel — `crates/engine/src/cmd/scan_reconstruct.rs:2692-2754`.
- "A window cut through lofted faces is what the kernel refuses" — `crates/engine/src/cmd/scan_reconstruct.rs:2641-2642`.
- Reverse-engineering practice orders the work primaries first: Benkő/Martin/Várady list "linear extrusions and surfaces of revolution with smooth, constrained profiles" as one of four key components, and blends are recovered after the primary surfaces (abstract level) — [Benkő, Martin, Várady 2001, via search record](https://bvbvf1.bib-bvb.de/vufind/PrimoRecord/cdi_proquest_miscellaneous_26774526); [Kós, Martin, Várady 2000](https://eprints.sztaki.hu/2459/).

### Inferences
- Root cause A (inset by radius). Between `near` and `near + 5 mm` every point of the spoke's loop, including its flanks (the window's inner-corner walls, which no other body holds), is moved up to 0.15 mm off the scan before the spline (0.05-0.2 mm) and the loft are added: three quarters of the 0.2 mm budget is spent by design. Inside `near` the loft is 0.15-1 mm under the scan and relies on the hub.
- Root cause B (the hub is not a body of revolution there). Inside `near` the median hub is lower than the spoke ridges and higher than the grooves that run on over it; the hub's square end at `r = near` is a cylinder standing in for the U-shaped crotch between two spokes, which it touches at one point per window. The failed "20 % further out" trial is the same fact seen from the other side: in that ring nothing is revolved.
- Root cause C (aliasing). Twelve cuts sample a 6-fold feature (the stud holes) at two phases and a 12-fold one at one; "half or more" then rests on a tie. A fold of all points by angle has no such phase.
- Root cause D (no blends). The spoke-to-hub junction of a cast wheel is a fillet; a plain union leaves a sharp edge where the scan has a round of several mm.
- Lasting construction:
  1. Segment by residual, not radius. Fit the revolved hub first (section 2's profile fit). A scan point belongs to the hub if it is within tolerance of that revolved surface; a spoke section uses only the other points. This replaces `INSET_*`.
  2. Sector sections. Clip each cut to the spoke's own wedge (the two half-planes at ±π/N about its middle line, N from `spokes_seen`). Where spokes merge, the loop closes along the wedge planes instead of failing `alone`; neighbours meet on exact shared planes, which is the well-posed coincident case, and one sector patterned N times is the whole spider. The crotch is then part of the section, read from the scan.
  3. Transversal ends. Where a section's arc lies on the hub's revolved surface (step 1), replace that arc by a continuation that dives under the hub at a definite angle (tangent extension of the flanks, a flat bottom several mm inside). The union's intersection curve is then where the spoke's own faces cross the hub's, and no two faces nearly coincide. Same at the barrel.
  4. Blends last: measure a rolling-ball radius on the spoke/hub intersection loop from the scan (`crates/scan/src/fillet.rs::measure` already fits one round between an edge's two faces, station by station) and build it; keep it only where it holds the scan.
  5. Files: `crates/scan/src/spoke.rs` (`spoke_welded`: wedge clip, membership-driven end treatment, drop `INSET_*`), `crates/scan/src/wheel.rs` (`Splice::hub`: the revolved hub from the folded fit, no square end), `crates/engine/src/cmd/scan_reconstruct.rs::lofted_spokes` (sector solid, pattern, then `scan.fillet_it`-style blends), and in `solidcore/` whatever the union of sector pieces on shared planes and the loft's end condition need.

### Gaps
- The current per-region table (hub, spoke band, lips) after the lofted build is not in the repo; the "about 3 points" is the plan's figure. `the_rims_revolve_by_region_against_the_scan` (`crates/engine/src/cmd/scan_reconstruct_tests.rs:3039`) prints it and should be run first.
- Whether the kernel merges coplanar faces of N sector solids into one body, and whether `solid.loft` accepts end tangency or guide curves, was not checked.
- Kós/Martin/Várady's and Benkő's algorithms were not read in full; the blend steps above are standard rolling-ball geometry, not quoted from them.

## 2. The spokes' roots into the barrel, and the barrel's lips; fitting a revolved profile

### Takeaway
The root is missing by construction (the last free loop is carried straight into the wall; the flare "is not followed"), and the barrel's profile is a rasterised majority outline of a few planar cuts, fitted greedily piece by piece, which is why the form reading finds its tori up to 0.7 mm from where a torus would hold the scan. The lasting fix is one orthogonal-distance fit of a tangent-continuous line/arc generatrix to all of the barrel's scan points folded into the (z, r) half-plane, with the axis refined in the same solve, and the root made as a measured blend.

### Cited Findings
- Past the last loop the cut gives the spoke alone, "the last loop is carried straight on, narrowing inside the barrel's wall ... The root's own flare into the barrel's flange is not followed" — `crates/scan/src/spoke.rs:9-13, 295-341`.
- Why: the flare "changes too fast between sections for a loft the kernel takes, and a root turned across the spoke's width lies on the loft's own faces, which the kernel cannot join" — `crates/scan/src/spoke.rs:297-300`.
- The barrel is the cells inside at half or more of the cuts between the spokes (five planes per window at -5, -2.5, 0, 2.5, 5 degrees), on a grid of a quarter of the fit tolerance (or size/6000), its outline taken off the staircase with `simplify_ring(0.75 cell)` and resampled every four cells — `crates/scan/src/wheel.rs:592-595, 692-704, 829-857`; `crates/engine/src/cmd/scan_reconstruct.rs:2429-2431`.
- That outline is then fitted by `chain`: cut where curvature changes, each piece a least-squares line or circle, "each end put where its fit meets the next one's", at no finer than two cells — `crates/scan/src/chain.rs:1-8`; `crates/engine/src/cmd/scan_section.rs:540-541`. The fit tolerance is half the scan's (`WHEEL_FIT_SHARE = 0.5`) — `crates/engine/src/cmd/scan_reconstruct.rs:2427, 2783-2787`.
- Evidence that the pieces, not the part, are off: `model_off` is 6.0 % of the rim, and "the rim's: its rounds (tori) up to 0.7 mm off" — SCAN-PLAN.md:390, 398-399. Revolved arcs become kernel tori, so these are the profile's arcs.
- The barrel's skins are already good: 96.8 % within 0.2 mm after the level-line and axis fixes; the axis is 0.006 mm off the skin's own — commit 72377f3a08. Lips and flanges were 21.8 % of the scan and 54.0 % within on 2026-12-01 (older build) — SCAN-RESEARCH.md:707-712.
- Liu, Pottmann and Wang fit a surface of revolution by taking the axis from the line-geometric method as an initial guess, the generatrix as a B-spline (r(u), z(u)) whose control points enter linearly, and minimising squared orthogonal distance while the data is re-registered in the same iteration; axial translation and rotation about the axis are excluded from the motion — [Liu, Pottmann, Wang 2006, section 4.1](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2006/lpw_3dshape_06/paper_docs/shape.pdf).
- They report that after the combined optimisation the data rotated into the profile plane "is much thinner than the one obtained in the initial fit via line geometry", and that separating the motion from the profile "is a further source of errors" — same source, sections 1 and 4.1.
- They hold constraints exactly by parametrising the model so that every parameter value satisfies them ("an unconstrained optimization problem for the parameters of the model"), and show the combined solve converging faster than alternating position and shape — same source, section 4.3.1.
- Benkő, Kós, Várady, Andor and Martin give a numerical method for fitting many surfaces at once under automatically generated constraints, resolving conflicts between them (abstract level) — [Constrained fitting in reverse engineering, CAGD 19(3) 2002](https://eprints.sztaki.hu/2967/).
- For swept regions the fitting problem reduces to a curve-fitting problem after projecting the 3D points, plus constraint equations for continuity (search-result summary of the Cardiff paper, not read in full) — [Benkő, Martin, Várady 2001](https://bvbvf1.bib-bvb.de/vufind/PrimoRecord/cdi_proquest_miscellaneous_26774526).

### Inferences
- Root cause of the lips: (a) the generatrix sees 25 polylines' occupancy, not the tens of thousands of points on the lips, so nothing averages the scan's noise along the 2π of redundancy; (b) grid quantisation plus staircase removal plus a 2-cell floor blur radii of a few mm; (c) the chain is greedy and local: each arc is fitted alone and joined G0, so a short lip arc between long neighbours absorbs their end errors (a 0.7 mm torus error is typical of a short arc whose radius and centre trade off); (d) thin lips show both skins 2-4 mm apart, and a point-only outline cannot tell them apart where noise bridges them.
- Design: `turned_fit` (new module in `crates/scan/src/`, used by `scan.section_sketch {between, part}` at `crates/engine/src/cmd/scan_section.rs:585` and by `profile::turned_profile_open`):
  1. Fold: every scan point and normal to (z, r, n_z, n_r) about the axis; weight by point area. Keep a point for the revolved body only if its (z, r) cell is occupied over most of the turn (hub, lips) or over the window angles (inner skin behind the spokes); this generalises `between` and `HUB_TURNS`.
  2. Initial segmentation: today's `chain` on the median outline (it already gives lines, arcs and breakpoints).
  3. Global solve: the generatrix as a chain defined by start point, start heading and per piece (length, curvature), with a heading jump only at declared corners. Tangency is then true by construction (the Liu/Pottmann/Wang way of holding constraints). Minimise weighted orthogonal 2D distance of all folded points (assignment by nearest piece with agreeing folded normal, which separates the two skins), Gauss-Newton with Levenberg-Marquardt damping and a robust loss; four axis parameters (two tilts, two shifts) in the same solve.
  4. Model selection under tolerance: split a piece where a run of residuals exceeds the fit tolerance, merge two pieces when one line or arc holds both within it, re-solve; stop when stable. Round radii to the plan's step only after convergence, then re-solve the rest with them held (`fit::Hold` exists for shapes: `crates/scan/src/fit.rs:561-636`).
  5. Report per piece: rms, share within tolerance, and the out-of-round of the part there (spread of r over angle at fixed z), so a bent lip is said as the part's and not chased.
- The root: after the spoke passes transversally through the barrel's inner skin (the present tip already does), the flare is a blend between the spoke's flanks and the barrel's revolved face. Measure it with `fillet::measure` on the intersection loop; where the radius varies along the loop (wide at the faces, tight at the flanks), it needs a variable-radius rolling-ball blend, which SCAN-PLAN.md:353 already lists as open for the bracket ("a blend whose radius changes round a loop"). One kernel feature serves both parts.
- Expected yield (estimate, not measured): most of the 6.0 `model_off` points sit on revolved faces and are what a correct profile recovers; the root blend takes from `shape_far_off` (3.2).

### Gaps
- No current number for lips alone or for the roots alone; the 54 % predates the splice and the half-tolerance fit.
- Whether `solidcore-blend` builds a variable-radius blend was not established (a test comment mentions a variable radius; no command parameter for one was found).
- How much of the lips' miss is the part's own runout cannot be said until the fold's per-height spread is computed.
- I found no paper giving a tolerance-driven line/arc generatrix algorithm end to end; step 4 is assembled from the constrained-fitting and SDM sources above.

## 3. The form reading: `unread` 3.1 %, `shape_far_off` 3.2 %, `unmatched` 4.0 %

### Takeaway
`unread` exists because `form.rs` knows five analytic shapes only; lofted and spline-revolved faces need two more "best of its kind" fits: a best-fit surface of revolution (axis plus free generatrix) and, for freeform faces, a best-fit rigid placement of the model's own face. `shape_far_off` and `unmatched` are not fitting questions: they are features the wheel route never builds, and need a residual round on that route.

### Cited Findings
- `form::read` takes `shapes: BTreeMap<u32, Shape>` built only from kernel planes, cylinders, cones, spheres and tori; a point beyond tolerance on any other face is `unread` — `crates/scan/src/form.rs:79-113`; `crates/engine/src/cmd/scan_form.rs:20-26`.
- `best_shape` refits from the model's shape with `fit::refined`, refits again without points beyond `far`, and keeps the model's shape unless the fitted one holds more area — `crates/scan/src/form.rs:155-180`.
- Not built: "a best shape for revolved and swept faces (`unread`)" — SCAN-PLAN.md:400-401.
- The verdict's distances are to a mesh of the model at a chord budget — `crates/scan/src/deviation.rs:32-41, 85-100`; `crates/engine/src/cmd/scan_step_fit.rs:144-152`. Points farther than `reach` are `unmatched`.
- The wheel job runs `scan.reconstruct` then `scan.revolve_it` and no rest rounds — `tests/scan-jobs.toml:158-167`. Revolve It adds only the stud holes after the body — `crates/engine/src/cmd/scan_reconstruct.rs:2298-2304`.
- A linear line complex fitted to surface normals finds the generating motion: minimise the sum of squared moments of the normals, a quadratic form whose small eigenvalues and eigenvectors give the surface type and its axis; one small eigenvalue with the rotation case is a general surface of revolution; RANSAC over seven normal elements makes it robust — [Hofer, Odehnal, Pottmann, Steiner, Wallner 2005, sections 3-4](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2005/hopsw_line_05/paper_docs/line.pdf).
- The original line-geometry method for rotational and helical surfaces works on estimated normals and solves a general eigenvalue problem — [Pottmann and Randrup 1998, Computing 60(4)](https://orbit.dtu.dk/en/publications/rotational-and-helical-surface-approximation-for-reverse-engineer/).
- Normal-based methods "lack the desired precision" when normals are poor; the remedy is orthogonal-distance refinement of axis and profile together — [Liu, Pottmann, Wang 2006, section 1](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2006/lpw_3dshape_06/paper_docs/shape.pdf).
- The same paper gives the registration step used for a fixed surface: minimise squared distances to local quadratic approximants (tangent planes when close) over a linearised rigid motion — same source, sections 2.1-2.2.
- For general sweeps of a planar profile, detection and approximation "have not been solved" in closed form; Bartoň, Pottmann and Wallner need an exhaustive search over planar cuts plus global optimisation — [Detection and reconstruction of freeform sweeps, Eurographics 2014](https://www.geometrie.tuwien.ac.at/ig/publications/2014/sweep2014/sweep2014.pdf).

### Inferences
- On the rim the `unread` faces are the lofts (spokes, window walls): the barrel and hub revolve lines and arcs, which are analytic and already read.
- Extend `form.rs` with a face-form enum beside `Shape`:
  - `Revolved { axis, generatrix }` for faces revolved from a spline, and as an optional second reading for any revolved face: start from the model's axis (or the 6x6 line-complex eigenvector on the region's normals when there is none), then section 2's folded fit with a cubic B-spline r(z) and the four axis parameters. Two readings fall out: same generatrix with a free axis ("placed otherwise", `model_off`), free generatrix on the model's axis ("profile off").
  - `Extruded { direction, profile }`: direction as the smallest eigenvector of the normals' covariance, profile as a 2D curve of the projected points.
  - `Free`: the model's own face moved rigidly. Unknowns are the six of a small motion; each Gauss-Newton step is a 6x6 system over (foot point, normal, distance) triples supplied by the engine from the exact face (a closure, as `spoke::spokes` takes `wall`). If a rigid move of the face holds the scan, it is `model_off` with the move reported; if not, `shape_off`. This is the metrology split of location from form and needs no new surface class.
  - General sweeps are not worth a "kind" of their own (Bartoň et al.); the `Free` reading covers them.
  - Keep the guard at `form.rs:179` (a fit stands only if it holds more than the model) for every new kind: a free generatrix has many freedoms, as the plan already notes for tori.
- `shape_far_off` and `unmatched` on the rim: by code, the candidates are the spoke roots' flare (never built), the crotches at the hub, and whatever lies on the back of the spokes and hub (ribs, pockets) and at single places (valve hole, marks). The general feature is a residual round on the wheel route: cluster the scan beyond `far`, fold the clusters by the wheel's N; a cluster present in every sector is one sector feature to build and pattern, a single one goes to Reconstruct the Rest (`crates/engine/src/cmd/scan_reconstruct_rest.rs`).

### Gaps
- Which faces carry the 3.1 %, 3.2 % and 4.0 % was not read (replies are on the unreachable machine, `/Volumes/ProFixesBuild/runs/form/`).
- The value of `reach`, and whether the mesh's chord error is small against 0.2 mm on the lofted faces, was not checked.

## 4. Tori up to 0.7 mm off: robust torus fitting, or blends fitted as blends

### Takeaway
A free seven-parameter torus on a narrow strip is ill-conditioned whatever the solver; the code's own start (a 41-step sweep of tube radii, each with a circle fitted to the points stepped back along their normals) is sound but leans on normals where they are worst. The lasting answer is to remove the freedoms: a round of a revolved profile is an arc of the generatrix tangent to its neighbours (one unknown, its radius), and a blend between two fitted faces is a rolling ball (one unknown, its radius).

### Cited Findings
- `fit::torus`: for each tube radius tried and each normal sign, the points stepped back along their normals should lie on the middle circle; the radius whose stepped points lie closest to a circle in space starts a seven-parameter settle — `crates/scan/src/fit.rs:1418-1475`.
- The plan's own caution: "A torus has many freedoms: 'another torus holds it' says less than it does of a cylinder" — SCAN-PLAN.md:399-400.
- `chain` already fits a round beside a straight side as a circle touching it (both sides for a round between two), kept where its points stay within tolerance — `crates/scan/src/chain.rs:397-545`; SCAN-PLAN.md:408-410. It does so piece by piece after the greedy cut, not in one solve.
- `fit::Hold` can hold a torus's axis, major and minor in a refit — `crates/scan/src/fit.rs:561-601`.
- `fillet::measure` fits one round between an edge's two faces in the plane square to the edge, reports the fit against a sharp edge and the radius station by station — `crates/scan/src/fillet.rs:1-5, 178`.
- Lukács, Marshall and Martin give least-squares fits for spheres, cylinders, cones and tori designed not to diverge when a parameter tends to infinity (abstract level) — [Faithful least-squares fitting, ECCV 1998](https://doi.org/10.1007/BFb0055697).
- Kós, Martin and Várady compare algorithms for recovering constant-radius rolling-ball blends as a step of final model building, after the primaries; a companion paper treats variable radius (abstract level) — [CAGD 17(2) 2000](https://eprints.sztaki.hu/2459/); [variable radius](https://eprints.sztaki.hu/2648).
- GlobFit fits primitives locally, then learns and enforces global relations (orientation, placement, equality) in a constrained optimisation — [Li et al., SIGGRAPH 2011](https://geometry.stanford.edu/lgl_2024/papers/lwcscm-gfcfpdgr-11/lwcscm-gfcfpdgr-11.pdf).

### Inferences
- For the rim every torus is coaxial with the wheel. Its axis and centre line are not unknowns: in the folded (z, r) plane it is a circle, and tangent to its two neighbours it has one freedom. Section 2's global chain fit is therefore the torus fix; no 3D torus fit is needed on a turned part.
- For the form reading, read a torus face with the model's axis held (`Hold { axis }`) as well as free, and count `model_off` from the held one when the face is part of a revolve: "a coaxial torus tangent to its neighbours holds it" is the claim a number in the sketch can mend.
- For true blends (spoke to hub, spoke to barrel, bracket's boss foot): the ball of radius ρ touches both primaries, so its centre lies on the intersection of the two faces offset by ρ, and the blend surface is the envelope of the ball. Fit ρ by minimising the scan points' distance to that envelope with both primaries fixed (one unknown; a second if a linear variation along the edge is allowed). Points near the rails, where blend and primary are indistinguishable, carry almost no information on ρ; weight by distance from both primaries. `fillet::measure` is this in section form; the missing parts are running it on the wheel route's intersection loops and a kernel blend whose radius varies.
- If a free torus fit is still wanted (Find All), prefer a start from the fold: estimate the axis with the line complex on the region's normals, fold, fit a 2D circle. That uses positions for the tube and normals only for the axis.

### Gaps
- The formulas of the "faithful" torus distance and the blend-radius methods compared by Kós et al. were not readable; no accuracy figures from them are quoted.
- Which of the rim's torus faces are the 0.7 mm ones (lip curl, bead hump, drop-centre rounds) is in the unreachable replies.

## 5. Cyclic symmetry and constrained fitting in the literature

### Takeaway
The literature's consistent order is: find the generating motion or symmetry, fit the regular (primary) surfaces under constraints in one solve, then blends, then the rest. For an N-fold part that means folding the scan into one sector (and across the sector's mirror plane where there is one), fitting one sector, and patterning it; the repo detects N but still fits per cut and per spoke.

### Cited Findings
- The repo reads N and the windows' angles from the scan seen along the axis (`spokes_seen`: 3 to 24 windows alike, evenly stepped within 15 %) — `crates/scan/src/wheel.rs:216-270`.
- It then picks the one spoke whose turned section scores best, and lofts each spoke from its own sections (`SpokesForm::Each`, the default unless the plan wants an editable model) or one spoke patterned — `crates/engine/src/cmd/scan_reconstruct.rs:2178-2223, 2598-2609, 2650`.
- Spokes differ by "a casting mark, a valve hole, a patch the scanner missed: 64.6 to 66.1 % of the scan within 0.2 mm by the spoke" — `crates/engine/src/cmd/scan_reconstruct.rs:2178-2181`.
- Symmetry detection by voting: match local signatures in pairs, accumulate the implied transformations in transformation space, cluster, verify — [Mitra, Guibas, Pauly, SIGGRAPH 2006](https://graphics.stanford.edu/~niloy/research/approx_symmetry/approx_symm_sig_06.html).
- A 2022 CAGD paper builds rotational-symmetry detection on reflectional methods and notes that rotational detectors are scarce by comparison (search-result summary; the file was unreachable) — [Hruda et al.](https://otik.uk.zcu.cz/bitstream/11025/50949/2/Hruda%20a%20kol.CAGD%20paper.pdf).
- Benkő and Várady segment "conventional engineering objects" (simple analytic surfaces, linear extrusions, surfaces of revolution) in three phases, and the resulting structure "provides the basis for constrained surface fitting" — [CAD 36(6) 2004, record](https://dblp.uni-trier.de/rec/journals/cad/BenkV04.html).
- Constrained fitting yields models "accurate enough for CAD import" that reproduce regularities and symmetries (abstract level) — [Benkő et al. 2002](https://eprints.sztaki.hu/2967/).
- Liu, Pottmann and Wang note that most authors embed constraints as penalty terms, and instead keep them exactly by choosing an adapted coordinate system and a parametric model — [section 1.1 and 4.3.1](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2006/lpw_3dshape_06/paper_docs/shape.pdf).
- Line-element geometry recognises rotational, helical, spiral, cylindrical and conical surfaces by fitting linear subspaces, and with PCA and RANSAC segments composite objects by surface type — [Hofer et al. 2005, abstract and section 4](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2005/hopsw_line_05/paper_docs/line.pdf).

### Inferences
- On a wheel the axis is known to 0.006 mm, so symmetry detection reduces to one dimension: N from `spokes_seen`, the phase by maximising the overlap of the scan with itself turned by 2π/N (a 1D correlation of the unrolled occupancy), and a mirror half-plane per sector by the same test under reflection. No transformation-space voting is needed; Mitra et al. matters for parts with no axis.
- Fold-then-fit is the general feature: map every point to θ mod 2π/N (and reflect, if mirrored). The sector then holds N (or 2N) times the samples, so noise falls by about √N, and gaps in one spoke are filled by the others. Fit sections, window walls and blends on the folded cloud. Robust statistics over the N copies (median across copies at each place) separate the design from the per-spoke deviations (casting mark, valve hole), which are then reported as the part's own or built as single features. This also ends the "which spoke scores best" search and makes `patterned` at least as close as `each`.
- Kept only where it fits: compare the patterned sector's share within tolerance with the per-spoke build, as `lofted_spokes` already compares lofted with turned (`WITHIN_STEP`).
- Suggested order, each step general and each kept only where it holds more of the scan:
  1. Run the region test for today's table.
  2. `turned_fit`: folded, G1, tolerance-driven generatrix with axis refinement (barrel, lips, hub; replaces free tori).
  3. Spoke ends by membership instead of `INSET_*`; wedge-clipped sector sections.
  4. Fold by N; one sector patterned.
  5. Blends measured on the junction loops (needs a variable radius in the kernel).
  6. `form.rs`: `Revolved`, `Extruded`, `Free` readings; a residual round on the wheel route.
- Layering: the fold, the generatrix fit and the sector reading are scan reading (`crates/scan/src/`); near-coincident-face union, loft end conditions, cuts through lofted faces and variable-radius blends are kernel-wide and belong in `solidcore/` (AGENTS.md hard rules).

### Gaps
- No source was found that describes "fit one sector, pattern it" for scanned cyclic parts as a published algorithm; it is argued here from the symmetry and constrained-fitting literature.
- Mills/Langbein/Marshall/Martin's approximate-symmetry and beautification papers were not reached.
- Whether this rim's spokes are mirror-symmetric (directional wheels are not) is unknown.
