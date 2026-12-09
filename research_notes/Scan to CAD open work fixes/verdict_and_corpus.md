# Scan to CAD: the verdict's "model wrong" vs "part deviates", and a wider set of real-scan jobs

Researched 2026-12-08 on branch `scan-gaps` (416cc3578f). Repo read only; no cargo run, no dataset
downloaded, no GPL/LGPL/AGPL source opened, nothing taken from a commercial CAD or inspection
product. Repo findings cite the file; web findings cite the page. Where a design is proposed it is
under "Inferences" and is this researcher's, not a source's. Thresholds proposed there are
starting values to calibrate on the synthetic bench, not measured facts.

---

## A1. How metrology separates form from size, location and orientation, and what the verdict's pass criterion should be

### Takeaway
Metrology separates them by *association*: fit an ideal feature of the nominal kind to the measured
points; the fitted feature's parameters and pose carry size, location and orientation, and the
residuals to it are form. `form.rs` already does exactly this (`model_off` = parameters/pose,
`shape_off` = residual). But `shape_off` today mixes "the part is off its shape" with "the model
has the wrong kind of face or lacks a feature", so it must not be added to the pass share as it
stands: on `bracket-editable` 0.8846 + 0.035 would read 0.92 and "meet" 0.9 with no builder change,
while SCAN-PLAN says what is left there is cast lettering, rib run-outs and a blend (features the
model lacks). Recommended: keep `scan_within`/`model_within` and their targets untouched; add a
guarded `part_off` (a strict subset of `shape_off`) and a separately reported `scan_held = within +
part_off`, held by its own scan-jobs checks.

### Cited Findings
- ISO 1101:2017 states that by default the reference feature association (for form) is the minimax (Chebyshev) association without constraints; least squares (Gaussian), with or without material constraints, minimum circumscribed and maximum inscribed are alternative association elements. — [ISO 1101:2017 full text, archive.org](https://archive.org/stream/ISO11012017TolerancesOfFormOrientationLocationAndRunOut/ISO%201101-2017%20Tolerances%20of%20form,%20orientation,%20location%20and%20run-out_djvu.txt); [CETISO ISO GPS handbook](https://cetiso.fr/wp-content/uploads/Livret_de_cotation_iso/Handbook-ISO-GPS-Dimensioning-Cetiso-EN.pdf?v=1.20)
- For size (ISO 14405-1) the associated perfect feature is by default built with a least-squares criterion. — [Wikipedia, Geometrical Product Specification and Verification](https://wikipedia.com/wiki/Geometrical_Products_Specification)
- NIST (Shakarji and Srinivasan): fitting "is called an association operation" in the tolerancing standards; unconstrained least squares was long general practice but only recently the standardised operation, Chebyshev fitting having dominated the standards. — [NIST publication page](https://www.nist.gov/node/741181)
- Least squares is the L2 norm (minimises squared deviations); minimum zone is the L-infinity (Chebyshev) norm. A minimum-zone fit finds the smallest zone that contains the points, so a least-squares evaluation reports a larger form value (it is "more conservative"). — [Digital Surf guide](https://guide.digitalsurf.com/en/guide-leveling-form-removal.html); [Hexagon documentation, Profile of a Surface](https://docs.hexagonmi.com/pcdmis/2023.1/en/helpcenter/mergedProjects/core/geometric_tolerances/Profile_of_a_Surface.htm) (a commercial product's public help page, read for the definition only; no data or text taken)
- NIST's reference Chebyshev / maximum-inscribed / minimum-circumscribed algorithms start from a least-squares fit and refine from it. — [NIST, search result for Shakarji 2004](https://www.nist.gov/node/741536)
- The NIST Algorithm Testing System's reference least-squares fits cover planes, lines, spheres, 2D and 3D circles, cylinders, cones and tori; all minimise the sum of squared orthogonal distances; the non-linear ones use Levenberg-Marquardt with parameters normalised each step (axis to unit length; a cylinder's/cone's axis point moved to the point nearest the origin; the cone parametrised by a point on the axis, the distance `s` from it to the cone and the semi-angle, not by its apex). Parameter counts as written: sphere 4, cylinder 7 written / 5 free, cone 8 written / 6 free, torus 8 written / 7 free. — [Shakarji 1998, J. Res. NIST 103(6) 633](https://nvlpubs.nist.gov/nistpubs/jres/103/6/j36sha.pdf)
- Same paper: "Some of the most difficult problems are cylinders or cones sampled over a small patch"; failure to converge was seen only on pathological problems (a circle through collinear points); robustness is credited to the choice of parameters and, for cylinders and cones, restarting the search after a first solution. It gives a "gradient test for correctness": at the computed minimum the gradient of the objective must be zero, with the derivatives for every geometry (Appendix B). — [Shakarji 1998](https://nvlpubs.nist.gov/nistpubs/jres/103/6/j36sha.pdf)
- NIST 2013: non-uniformly sampled points with unweighted least squares "can lead to erroneous results" (hence weighted total least squares). — [NIST search summary](https://www.nist.gov/node/1268856)
- The ATS has a data generator with form-error models (Algeo and Hopp, "Form Error Models of the NIST Algorithm Testing System", NISTIR 4740, 1992), cited as ref. [7]. — [Shakarji 1998](https://nvlpubs.nist.gov/nistpubs/jres/103/6/j36sha.pdf)
- Repo, today's reading: each scan point beyond the tolerance of the model is classed by the nearest model face's best least-squares shape of the same kind: `extent_off` if within tolerance of the model's own unbounded surface; `model_off` if within tolerance of the best shape; `shape_off` if within `far`; else `shape_far_off`; `unread` if the face has no shape or fewer than `LEAST_TRIANGLES = 8` scan triangles wholly on it. The best fit starts from the model's shape (`fit::refined`), is refitted once without triangles beyond `far`, on at most `FIT_POINTS = 4000` sampled points, and the model's own shape stands if it holds more area. — `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/form.rs` (lines 22-27, 79-180)
- Repo: `far` is 3 tolerances (`FAR_TOLERANCES = 3.0`). — `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/cmd/scan.rs` (line 1231)
- Repo: the verdict's `judge` fails on `scan_within < target` and `model_within < target`, and separately on any place "a feature wide" beyond the tolerance (`feature_off`) however high the share; the form reading only adds a `face_off` note when `model_off >= 0.005`. — `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/verdict.rs` (lines 116-161); `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/cmd/scan_plan.rs` (lines 416-418, 539-549)
- Repo: measured split. `rim-whole`: within 0.812, model_off 0.060, shape_off 0.022, shape_far_off 0.032, extent_off 0.003, unread 0.031, unmatched 0.040. `bracket-editable`: 0.878, 0.083, 0.035, 0.003, 0.001, 0.000, 0.000. Bracket's worst faces: a cone 36.5° in the model, 40.0° on the scan; a cylinder of radius 30.05, 29.91 on the scan. Rim's: tori up to 0.7 mm off. Stated weakness: a torus has many freedoms. — `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (lines 378-401)
- Repo: what is left on the bracket is "cast lettering, the ribs' run-outs, the blend round the boss's foot"; the user's rule: "report the part's own deviation apart from the model's; a target is never lowered and never met by steps". — `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (lines 365-372)
- Repo: the plan's target defaults by process: 0.90 machined, sheet, unknown; 0.85 castings, prints, worn; 0.75 freeform. — `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/schema/scan_plan.rs` (lines 22-24)
- Repo: constrained refits already exist: `fit::Hold { axis, radius, half_angle, major, minor }` and `fit::refit_held`; `Fitted` already carries `rms`, `max`, `form_error` (spread of signed distances, "as a form tolerance reads it") and `arc` ("A small arc fits a radius poorly"). — `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/fit.rs` (lines 144-168, 561-566, 636)
- Primitive detection literature uses statistical tests to decide whether two fitted primitives are the same surface or whether a cylinder can be replaced by a plane (Boulch and Marlet, ICPR 2014); RANSAC-style fitting can produce "ghost" cones from cylinder plus background points. — [Boulch and Marlet 2014](https://imagine.enpc.fr/~marletr/publi/ICPR-2014-Boulch-Marlet.pdf); [BAGSFit, arXiv 1810.01604](https://arxiv.org/pdf/1810.01604v1.pdf)

### Inferences
**Mapping metrology to the split.** `model_off` is the standards' size + location + orientation
deviation (the associated feature differs from nominal); `extent_off` is a boundary error (also
the model's); `shape_off` is the form deviation only *if the kind is right*. Least squares is the
right association here even though ISO 1101's form default is minimax: a minimax zone on millions
of noisy points is set by the two worst points, least squares is unique and stable, NIST's own
minimax references start from it, and it errs on the conservative side. Say so in the doc comment
and report an rms-based form value, not a range.

**Why `shape_off` cannot simply be added to the pass share.** Three different causes land in it:
(1) the part's form error (out of round, bowed, warped casting), (2) the model's face is of the
wrong kind (a cylinder where the part has a cone or a drafted wall), (3) a small feature the model
lacks that sits within 3 tolerances (lettering, a run-out, a blend). Only (1) is the part's. The
bracket's own numbers show (2)/(3) dominate there.

**Proposed criterion (specific).**
1. `scan_within`, `model_within`, their targets and every existing scan-jobs check stay exactly as
   they are. Nothing that passes or fails today changes.
2. `form` gains `part_off` (subset of `shape_off` that passes every guard below), `kind_off`
   (another kind holds it: the model's), and `weak` (face too small or ill-conditioned to read);
   `shape_off` keeps only the unattributed rest. Shares still add to 1.
3. The verdict reports `scan_held = scan_within + part_off` and an issue/note `part_off` naming the
   worst face ("bore, face 12: 0.31 mm out of round over 2 lobes; no cylinder holds it"). Whether
   `met` may use `scan_held` is the user's decision; recommended as an explicit opt-in on the plan
   (per scan), never the default, because it changes what "met" means.
4. scan-jobs holds `scan_held` with its *own* check beside the old one (same 0.9), plus `part_off`
   as a record. The old check keeps its target; nothing is lowered.

**Guards (each one removes a way to abuse `part_off`).**
- *Kind is confirmed, by nested alternatives.* Before a face's `shape_off` area may be `part_off`,
  fit the next richer kinds to the same region and class the area as `kind_off` (the model's) if
  one holds it: plane -> cylinder / cone / sphere; cylinder -> cone (drafted wall, the bracket's
  case) and torus; cone -> torus; sphere -> torus. Nested least-squares models allow an F-type
  test, `F = ((RSS_simple - RSS_rich)/(p_rich - p_simple)) / (RSS_rich/(n_eff - p_rich))`, but with
  10^5 points every difference is "significant", so the decision must be on effect size at the
  tolerance: the richer kind must hold at least X of the face's `shape_off` area within tolerance
  (start X = 0.5) *and* pass the F-test with an effective sample count.
- *Effective sample count.* Mesh vertices of a scan are not independent (the scanner's fusion
  smooths over neighbours). Use `n_eff = face scan area / patch area`, patch = (3 x mean edge)^2,
  the same scale `noise_round` reads (`fit.rs` 874), in every statistic.
- *The residual looks like form, not like a feature.* Form error of a made surface is smooth and
  of low order (lobing round an axis, bow along it, a plate's warp). Test: on the residuals to the
  best shape fit a low-order model (cylinder/cone: harmonics 2..6 round the axis times linear along;
  plane: a quadric in the plane's coordinates; sphere/torus: low harmonics in its two angles). It
  must explain most of the residual variance above the noise (start: >= 0.7) for the area to be
  `part_off`. Lettering, a run-out or a pad is localised and fails this; it stays `shape_off`.
  (This is the idea behind undulations-per-revolution filtering in roundness measurement; see Gaps:
  ISO 12181 was not read.)
- *Bounded magnitude.* Already `<= far` (3 tolerances) by construction; keep.
- *Conditioning / minimum data.* A face is read only if `n_eff >= 10 x p` (p = 3 plane, 4 sphere, 5
  cylinder, 6 cone, 7 torus) and the fitted shape's 2-sigma band over the face (from the fit's
  covariance, A3) is under half the tolerance; cylinders/cones also need `arc` above a floor.
  Otherwise the face is `weak`, earning neither `model_off` nor `part_off`. This replaces
  `LEAST_TRIANGLES = 8`, and it is what stops "met by steps": a model of many slivers has only weak
  faces and earns no credit.
- *Torus over-freedom: staged freedoms.* Fit in stages with `refit_held` and attribute to the first
  stage that holds the area: (0) model as is; (1) minor radius free only (a fillet radius is
  wrong: 1 number); (2) + centre along the axis and major radius, axis held (3 numbers); (3) all 7.
  Stages 1-2 are `model_off` with the changed number named. Stage 3 counts as `model_off` only when
  the torus spans a wide arc both ways (start: >= 90° of the minor circle and >= 60° round the
  axis); otherwise `weak`. A fillet's stage-3 torus should also be required to stay tangent (within
  a few degrees) to the best shapes of the two neighbour faces, as `chain.rs` does in 2D for a round
  beside a straight side (SCAN-PLAN line 408). The same staging gives a better note for every kind
  ("radius only", "axis moved 0.2 mm", "tilted 0.4°") and uses fewer freedoms first, which is the
  degrees-of-freedom penalty in practice (an AIC/BIC score would do the same job; staging is easier
  to explain to a user).
- *The `feature_off` rule stays.* A place a feature wide beyond tolerance still fails the verdict
  (`verdict.rs` 143-152) unless every point of it is `part_off`; then it is said as `part_off`.
- *Per-process ceiling on credited `part_off`* (start: machined 0.02, moulded/die-cast 0.05, sand
  cast/forged/printed/worn 0.10, sheet 0.10; unknown 0.02). Beyond it the excess is not credited.
  These numbers are proposals; no source gives them.

### Gaps
- ISO 1101's modifier letters (C minimax, G least squares, N minimum circumscribed, X maximum inscribed) were stated by the search tool from memory, not confirmed in a fetched page; the default (minimax, unconstrained) *was* confirmed.
- ISO 10360-6 (Gaussian associated-feature software testing) and ASME B89.4.10 were not read; only that the NIST ATS supported B89.4.10 is sourced. No reference data sets (point sets with certified fit parameters) were located that are openly licensed; PTB/NIST reference-pair services exist per general knowledge but were not verified.
- ASME Y14.5 (Rule #1, form controlled by size limits) was not sourced in this run.
- ISO 12181/12180/12781 (roundness, cylindricity, flatness; UPR filters) were not read; the "low-order residual" guard rests on general metrology practice, not on a cited clause.
- No source was found that prescribes F-test / AIC / BIC thresholds for primitive kind selection on scans; Boulch and Marlet's test was seen only as a search snippet.
- Whether 0.5 / 0.7 / 10 x p / the ceilings are right is unknown until run on the synthetic bench (A4).

---

## A2. A best-fit shape for revolved and swept faces, so `unread` goes to zero

### Takeaway
Give every non-analytic face a family to be fitted in, in staged freedoms like the torus: (a) a
revolved face = its own profile about a free axis, then its profile's dimensions free; (b) an
extruded face = its own 2D profile along a free direction; (c) any other face (spline, loft, sweep)
= the model's own face moved rigidly plus a uniform offset. Line geometry (Pottmann and Randrup)
gives the free axis from the scan's normals by one eigenproblem. After that `unread` holds nothing
but points with no face, and small faces go to `weak`.

### Cited Findings
- Repo: the kernel reports only plane, cylinder, cone, sphere, torus as analytic (`FaceSurface`); everything else is `FaceSurfaceKind::Spline` ("a torus held as a spline is a torus here"). `scan_form.rs` builds shapes only from `face_surface`, so every revolved-profile, swept or spline face is `unread`. — `/Users/bluechetti/Projects/SolidCraft/crates/kernel/src/surface_kind.rs` (lines 17-106); `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/cmd/scan_form.rs` (lines 20-44)
- Repo: `unread` is 0.031 of the rim (a revolved part) and 0.000 of the bracket. — `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (line 394)
- Pottmann and Randrup, "Rotational and Helical Surface Approximation for Reverse Engineering", Computing 60(4) 307-322, 1998: line geometry applied to the set of surface normals; estimate the data points' normals, fit a linear line complex to them; the approximation in line space "requires the solution of a general eigenvalue problem"; a good fit recovers the rotational or helical axis. Cones of revolution are a subclass of surfaces of revolution, which are a subclass of helical surfaces. — [DTU Orbit record](https://orbit.dtu.dk/en/publications/rotational-and-helical-surface-approximation-for-reverse-engineer/); [Pottmann et al., line geometry for 3D shape understanding (TU Wien)](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2005/hopsw_line_05/paper_docs/line.pdf)
- The line-geometry methods were tested on real data (antique pottery, gear wheels, an ankle joint surface). — [Pottmann et al. 2005](https://www.geometrie.tuwien.ac.at/ig/publications/oldpub/2005/hopsw_line_05/paper_docs/line.pdf)
- NIST's cylinder, cone and torus distance functions are all built from two utilities: `f` = distance to the axis line and `g` = signed distance to a plane square to the axis (cylinder `f - r`; cone `f cos(psi) + g sin(psi) - s`; torus `sqrt(g^2 + (f - r)^2) - R`), with their derivatives in the axis's point and direction. — [Shakarji 1998](https://nvlpubs.nist.gov/nistpubs/jres/103/6/j36sha.pdf)
- Repo: the pieces already present: `fit.rs` has `circle_of_normals` (cone start from normals), a generic Gauss-Newton `settle<S, N>` with a row function per shape and `solve_linear<N>`; `chain.rs` fits a section as lines and arcs; Revolve It builds a turned body "from the scan's own section". — `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/fit.rs` (lines 1219, 1298, 1564); `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (lines 408-410); `/Users/bluechetti/Projects/SolidCraft/tests/scan-jobs.toml` (lines 201-203)

### Inferences
**Revolved face, profile held (the direct analogue of the cylinder fit).** Unknowns: the axis line
(4) and a shift along it (1) = 5; turning about the axis changes nothing. Distance of a point:
`(f, g)` in the axis frame (NIST's two utilities), then the 2D signed distance to the profile
curve. The Jacobian row is the profile's 2D normal `(n_r, n_z)` chained through the NIST derivatives
of `f` and `g`. It drops into `settle` as one more row function. Stage 2 adds one number, a uniform
radial offset of the profile ("every diameter 0.1 too large"); stage 3 frees the profile's own
dimensions (its lines' and arcs' sizes, same segment count as the model's sketch) by refitting the
(f, g) point set with `chain`. What no axisymmetric surface holds is `shape_off`: for a wheel this
is exactly the sculpted spokes and any run-out of the barrel.

**Free axis from normals (start value and a check).** For each sampled scan point `p` with unit
normal `n`, the normal line has Plücker coordinates `(n, p x n)`. A surface of revolution's normals
all meet the axis, so with unknown `(c, c̄)`: minimise `sum (c̄ . n + c . (p x n))^2` under
`|c| = 1`, a 6x6 generalised symmetric eigenproblem. Axis direction `c`, a point on it
`(c x c̄)/|c|^2`, pitch `(c . c̄)/|c|^2` (near zero for a revolve, non-zero for a helix/thread).
The count of small eigenvalues tells the kind (one: revolved or helical; two: a cylinder, which
also slides; three: sphere or plane), which doubles as a kind check for `kind_off`. Centre the
points and scale them to unit size first, and use area weights (NIST's warning on non-uniform
sampling). The formulas here are from general knowledge of the method; only "normals -> linear
complex -> generalised eigenproblem -> axis" is confirmed by the sources read.

**Extruded (swept straight) face.** Every normal is square to the direction `d`: `d` is the
eigenvector of `sum w n n^T` with the smallest eigenvalue. Then 5 freedoms with the profile held
(direction 2, the profile's 2D rigid move 3), plus a uniform 2D offset as stage 2. A drafted wall
shows as a constant tilt between normals and `d` (the cone/`kind_off` case).

**Swept along a path (pipe, rail sweep).** A round section: distance = distance to the spine curve
less `r`; stage 1 frees `r`, stage 2 the spine's rigid move. Other sections fall to the general case.

**Any other face (spline, loft, Fit Surface patch).** The family is the model's own face moved
rigidly (6) and offset uniformly (1). Fit by iterated closest point of that face's scan points to
that face only. This is the "profile of a surface with no datum" idea: free the pose, keep the
shape. It needs no new distance code: apply the inverse move to the scan points and query the
existing model tree restricted to the face's triangles. Null freedoms must be removed by an
eigen-analysis of the normal matrix (a nearly flat or nearly round spline face slides on itself);
directions with tiny eigenvalues are held at zero.

**Where the model data comes from (decision needed).** Either (i) the kernel grows
`face_revolution(body, face) -> (axis, profile)` and `face_extrusion(...)` beside `face_surface`
(a kernel operation, so it belongs in `solidcore` via `solidcore-ops` under the layers rule), or
(ii) the engine reads axis and profile from the feature that made the face (a Revolve/Extrude and
its sketch). (ii) is exact and needs no kernel work but misses imported bodies; (i) is the general
answer. The rigid+offset fallback needs neither, so it can land first and already empties `unread`.

**Rule check.** The hard rule says model decisions use exact geometry and meshes only for display,
export and previews. This is a *reading* (like `scan.deviation`, which already measures against the
model's mesh), but the staged fit should take axis/profile from exact geometry, and
`cargo xtask mesh-decisions` must be confirmed not to count the per-face tree query as a decision.

### Gaps
- The Pottmann-Randrup paper itself was not opened (publisher page); details beyond the abstract-level statements are from general knowledge and marked so above.
- How the kernel stores a revolved face (B-spline of revolution vs a tagged surface) was not read (`solidcore/` not opened), so the cost of option (i) is unknown.
- No source was found on choosing the weight between point residuals and normal residuals in a combined revolved fit; the proposal uses normals only for the start.
- Helical faces (threads) are not covered beyond the pitch test.

---

## A3. Reporting uncertainty: scanner noise vs form deviation, and when a face is too small to read

### Takeaway
Report three things beside each form number: the scan's local noise sigma, the form deviation with
the noise taken out in quadrature, and the fitted parameters' own uncertainty from the fit's
covariance with an effective sample count. A face is "too small to read" when that uncertainty,
carried onto the surface, is a large part of the tolerance, not when it has fewer than 8 triangles.
Also report the "noise ceiling": the share a perfect model could reach at this noise and tolerance.

### Cited Findings
- Repo: noise is already read per region: `noise_round` fits a quadric to small patches (60 triangles) and takes "the lower middle of how far their points stray from it" (a patch over an edge does not count); the automatic tolerance is `NOISE_MULTIPLE = 3.0` times noise; `denoise.rs` reads noise off sharp edges and converts a median absolute deviation to a standard deviation. — `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/fit.rs` (lines 197-208, 866-880); `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/denoise.rs` (lines 27-43)
- Repo: the synthetic bench adds Gaussian noise of sigma 0.02 / 0.1 / 0.3 mm along the scan's normals and reads "within" at `max(3 sigma, 0.1)`; its calibration note: "the scan's noisiest of some 60,000 points is 4.5 sigma off a perfect model", so the `max` bar was moved from 5 to 6 sigma. — `/Users/bluechetti/Projects/SolidCraft/tests/scan-bench.toml` (lines 1-21, 69-76)
- Repo: `Fitted.form_error` is "the spread of the vertices' signed distances from the shape, largest less smallest". — `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/fit.rs` (lines 153-155)
- NIST: small patches of cylinders and cones are among the hardest fits. — [Shakarji 1998](https://nvlpubs.nist.gov/nistpubs/jres/103/6/j36sha.pdf)
- Structured-light measurement noise is dominated by camera noise and can be predicted from a camera signal model (EMVA 1288). — [Fischer, Petz, Tutsch, J. Sens. Sens. Syst. 6, 145 (2017)](https://jsss.copernicus.org/articles/6/145/2017/jsss-6-145-2017.pdf)
- Depth-sensor noise is modelled as lateral and axial components fitted against the distance to the surface and the surface's angle. — [arXiv 2402.16514](https://arxiv.org/pdf/2402.16514.pdf)
- A structured-light error model linear in the view angle (n.v), the light angle (n.l) and the projector distance explained measured error better than a prior model, at 200-400 mm. — [Springer, doi 10.1007/978-3-319-59126-1_12](https://dx.doi.org/10.1007/978-3-319-59126-1_12)
- VDI/VDE 2634-2 and ISO 10360-13 define length and probing tests for structured-light systems; NIST found the ISO 10360-13 length tests more sensitive to the system's model parameters. — [NIST](https://www.nist.gov/node/1877436)
- A real structured-light rig's residual depth errors are at millimetre-to-submillimetre scale from calibration and triangulation errors (NYU scanner-sim). — [scanner-sim project page](https://geometryprocessing.github.io/scanner-sim/)

### Inferences
- **Per face, report:** `points`, `n_eff`, `noise` (sigma, mm, from `noise_round` on that face's region), `rms_model` and `rms_best` (to the model's and the best shape), `form = sqrt(max(0, rms_best^2 - noise^2))`, and a robust peak value (the 0.3 % to 99.7 % spread of signed residuals after a 3-edge-length median smoothing) instead of the raw range: `form_error`'s largest-less-smallest grows with the point count by itself, as the bench's 4.5-sigma note shows.
- **"Not told from noise":** form is reported as a number only when `rms_best > 1.5 x noise` (start value); below it the reply says "form below the scan's noise (sigma 0.04 mm)".
- **Parameter uncertainty:** the Gauss-Newton normal matrix `J^T J` is already built in `settle`. Covariance `C = s^2 (J^T W J)^-1` with `s^2 = RSS/(n_eff - p)`. Report `radius ± 2 sigma_r`, `tilt ± 2 sigma`. The model's face is `model_off` *in a parameter* only when the difference exceeds its 2-sigma: the bracket's "30.05 vs 29.91" would then carry a ± that says whether 0.14 mm is real.
- **Too small to read (`weak`):** carry `C` onto the surface: band(p) = `2 sqrt(j(p)^T C j(p))` with `j` the distance's Jacobian row at p. If the largest band over the face exceeds half the tolerance, or `n_eff < 10 p`, or a cylinder/cone/torus arc is under its floor, the face is `weak`. This single rule covers "few points", "small arc" and "torus with too much freedom" (its covariance is large exactly then).
- **Noise ceiling:** for Gaussian noise the share within tolerance of a perfect model is `erf(tol / (sigma sqrt 2))`: 0.997 at tol = 3 sigma, 0.954 at 2 sigma, 0.683 at 1 sigma. Report it as `form.noise_ceiling`, area-weighted over faces. A target above the ceiling cannot be met by any model; the verdict should say so instead of "out_of_tolerance". (Formula from standard statistics; no page fetched for it.)
- **Scanner accuracy is separate from noise.** Noise is read from the scan; systematic error (scale, registration drift between passes, as on `door-passes-apart`) is not visible in one scan. The plan could take an optional `scanner_accuracy` (the maker's stated accuracy) and the reply should state that deviations under it are not attributable to part or model.

### Gaps
- No noise figure for the Artec scans in the corpus was found (the scanner models and their stated accuracies were not read from Artec's pages, which refused automated fetches).
- VDI/VDE 2634 and ISO 10360-13/-8 texts were not read; only their existence and NIST's comparison are sourced.
- No published sigma(angle, distance) formula calibrated for handheld structured-light or laser-line scanners was found; the three papers give model forms, not constants for these devices.
- How much meshing/fusion correlates neighbouring vertices (the right patch size for `n_eff`) is unmeasured; (3 x edge)^2 is a guess to calibrate on the bench.

---

## A4. What changes in `form.rs`, `deviation.rs`, the schemas and scan-jobs, and the tests that hold them

### Takeaway
About six small steps, each landing with its own tests and none changing a current verdict:
per-face statistics and `weak`; staged fits; `kind_off`; the rigid+offset fallback then revolved
and extruded fits; `part_off` and `scan_held`; scan-jobs records. The synthetic bench gets
form-error cases with known truth so the split itself is scored.

### Cited Findings
- Repo: files of the form reading: `crates/scan/src/form.rs`, `crates/scan/src/deviation.rs` (`measure_on_faces`, `NO_FACE`, `point_areas`, `shares`), `crates/engine/src/cmd/scan_form.rs`, `scan.rs`, `scan_plan.rs`, `schema/scan.rs` (`ScanForm`, `ScanFormFace`), `schema/scan_plan.rs`. Tests: `cargo test -p solidcraft-scan --lib form::`; `cargo test -p solidcraft-engine --lib the_verdict_tells`. — `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (lines 382-385)
- Repo: `form.rs` has six unit tests on a synthetic tube (bore too small; out of round; both; a pad the model lacks; scan past a face's edge; no shape / too far); the engine test is `the_verdict_tells_a_face_of_the_wrong_size_from_a_part_off_its_shape`. — `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/form.rs` (lines 182-299); `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/cmd/scan_tests.rs` (line 705)
- Repo: the reply names at most 5 faces (`MOST_FACES`), with `radius`, `half_angle`, `tilt` for best and model. — `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/cmd/scan_form.rs` (lines 17-91)
- Repo: schema key lists are asserted in tests (`assert_keys(... ["body", "form", "model", "scan", "tolerance"])`). — `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/schema/scan_plan.rs` (line 244)
- Repo: scan-jobs: a check reads one number by JSON pointer from one step's reply; `at_least` or `at_most` (not both) or neither (a record); outcomes met / short / better / WORSE (fails) / unrecorded / record; default slack 0.01; "recorded as met and now short of the target: worse, whatever the slack"; `--record "why"` rewrites `now`; a scan absent or of another hash is "not run", never a failure. — `/Users/bluechetti/Projects/SolidCraft/xtask/src/scan_jobs.rs` (lines 1-19, 33-35, 96-116, 142-144)
- Repo: scan-bench rule: "a case either meets its bars, or its commands refuse or warn"; `silent_wrong_allowed = 0`; bars are only tightened. — `/Users/bluechetti/Projects/SolidCraft/tests/scan-bench.toml` (lines 1-4, 64-67)
- Repo rules: regression tests go in existing area files, never per-bug files; no unwrap/expect/panic outside tests, input is hostile; commands need I/O schemas. — `/Users/bluechetti/Projects/SolidCraft/AGENTS.md`
- NIST's gradient test: at a computed least-squares minimum the objective's gradient is zero; derivatives given for plane, line, sphere, circles, cylinder, cone, torus. — [Shakarji 1998, Appendix B](https://nvlpubs.nist.gov/nistpubs/jres/103/6/j36sha.pdf)

### Inferences
**`crates/scan/src/fit.rs`**
- `settle` (or a wrapper) also returns the normal matrix so a caller can form the covariance; add `pub fn covariance(...)` and `pub fn band(shape, cov, p)`.
- Add `axis_from_normals` (6x6 line-complex eigenproblem) and `direction_from_normals` (3x3).
- Add row functions for "revolved, profile held" and "extruded, profile held".
- Tests in `fit.rs`: NIST's gradient-is-zero check for each of the five kinds and the two new ones; a 30° arc of a cylinder with sigma 0.05 reports a radius sigma above the tolerance; `axis_from_normals` recovers a known axis on a vase-shaped revolve at sigma 0.1 within 0.1°.

**`crates/scan/src/form.rs`**
- `enum Best { Analytic(Shape), Revolved { axis, profile }, Extruded { direction, profile }, Moved { rigid, offset } }` with `distance(p)`; `read` takes `&BTreeMap<u32, Family>` instead of `Shape`.
- `Split` gains `part_off`, `kind_off`, `weak`; `unread` keeps only faces with no family.
- `FaceOff` becomes `FaceRead` for every read face: `kind`, `stage` (which freedoms held it), `points`, `n_eff`, `noise`, `rms_model`, `rms_best`, `form`, `peak`, changed parameters with ± 2 sigma, `lobes` (dominant harmonic) when `part_off`.
- `best_shape` becomes the staged ladder; `LEAST_TRIANGLES` gives way to the conditioning rule.
- New unit tests beside the six there (same synthetic-tube style, all with a known answer):
  1. `noise_alone_is_neither_the_models_nor_the_parts`: a perfect bore at sigma = tol/3: `model_off + part_off + kind_off < 0.01`.
  2. `a_tapered_bore_is_the_wrong_kind_not_the_part`: a 2° cone against a cylinder model: `kind_off` high, `part_off` = 0.
  3. `a_three_lobed_bore_is_the_parts`: `part_off` high, `lobes == 3`.
  4. `lettering_on_a_bore_is_not_the_parts`: small pads 0.4 mm proud over 5 % of the wall: stays `shape_off`, `part_off` = 0.
  5. `a_sliver_face_is_weak`: a 20° arc strip: `weak`, no `model_off`.
  6. `a_model_of_steps_earns_nothing`: a cone scanned, modelled as 20 stacked cylinders 1 mm tall: every face `weak` or `kind_off`, `part_off` = 0.
  7. `a_fillet_of_the_wrong_radius_names_its_radius`: torus stage 1 holds it; `stage == "minor"`.
  8. `a_short_fillet_any_torus_holds_is_weak`: 40° x 30° torus patch with noise.
  9. `a_revolve_off_its_axis_is_the_models`, `a_revolve_out_of_round_is_the_parts`.
  10. `a_bowed_plate_is_the_parts`, `a_plate_with_a_step_is_not`.
  11. `the_shares_add_to_one` on every case (already asserted as `whole`).
- Hostile input: empty scan, NaN values, face ids out of range, zero-area triangles: no panic (the existing `hostile_params_never_panic` style).

**`crates/scan/src/deviation.rs`**
- `Model` exposes each face's triangle range (or a per-face tree) so `Moved` can measure to one face; `measure_on_faces` unchanged. `shares` unchanged. Optionally a `Shares.held` beside `within`.

**`crates/scan/src/verdict.rs`**
- `Reading` gains `part_off: f64` and `count_part_off: bool` (false by default). `judge` is unchanged when false; when true it compares `scan_within + min(part_off, ceiling)` with the target and adds a `part_off` note either way. A `feature_off` place wholly `part_off` is said as `part_off`.

**Engine: `scan_form.rs`, `scan_plan.rs`, `schema/scan.rs`, `schema/scan_plan.rs`**
- `ScanForm` adds `part_off`, `kind_off`, `weak`, `noise`, `noise_ceiling`; `ScanFormFace` adds `stage`, `points`, `form`, `peak`, `uncertainty`, `lobes`, and `changed: [{name, model, scan, plus_minus}]`. All new fields `#[serde(default, skip_serializing_if = ...)]` so old replies still parse (the verdict re-reads `form` with `serde_json::from_value`, `scan_plan.rs` 539).
- `ScanVerdictResult` adds `scan_held`; issue codes `part_off` (note) and `kind_off` (note with "make this face a cone of half angle 2.1°").
- `ScanPlanParams` adds `count_part_off` (default false) and optional `scanner_accuracy`. Under the UX-defaults rule the default stays as today; turning it on by default would need the maintainer talk.
- Update the `assert_keys` schema tests; extend `the_verdict_tells_...` with: a lobed bore gives `scan_held > scan_within` and the same `met` as before unless `count_part_off`.
- New UI strings (issue details) go to `assets/locales/pending/<slug>.json`.

**`tests/scan-bench.toml` + `xtask/src/scan_bench.rs` (synthetic, known truth)**
- New variants at sigma 0.02 and 0.1: `lobed-3` (bores 3 lobes, 2 tol peak), `bowed` (largest plane bowed 2 tol), `taper-1` (cylinders made 1° cones), `fillet-r` (fillets 20 % larger), `axis-off` (revolve axis moved 2 tol), `lettering` (raised text). Each has an expected class; the bar is a confusion matrix: at least 0.8 of the injected area in the expected class and under 0.02 of an unperturbed case's area in any "off" class. NISTIR 4740's form-error models are the precedent for such generators.
- `silent_wrong_allowed = 0` extends naturally: a case where `part_off` credits an injected *model* error is a silent wrong.

**`tests/scan-jobs.toml`**
- Add, per job that runs `scan.verdict`/`scan.to_cad`: records (no target) for `/verdict/form/part_off`, `/verdict/form/kind_off`, `/verdict/form/weak`, `/verdict/form/noise_ceiling`; a targeted check `/verdict/form/unread` `at_most = 0.005`; and `/verdict/scan_held` `at_least` the job's existing target. Existing checks untouched.
- For `rim-whole` (which reads `/fit/after/within` from `scan.revolve_it`), add a `scan.verdict` step so the form numbers are recorded for it too.
- `xtask/src/scan_jobs.rs` needs no change for this; B3 lists the two small additions the wider corpus wants.

**Order.** (1) per-face stats + covariance + `weak` (pure reading); (2) staged analytic fits + `kind_off`; (3) `Moved` fallback, `unread` -> 0; (4) revolved/extruded families; (5) `part_off`, `scan_held`, records in scan-jobs; (6) the opt-in in the plan, after the bench's confusion matrix is clean.

### Gaps
- `crates/scan/src/deviation.rs` was outlined (signatures) but not read line by line; whether `Model` already keeps per-face triangle ranges is unverified.
- `xtask/src/scan_bench.rs` and the scan generator's flags were only skimmed; the cost of adding form-error variants is an estimate.
- The schema-conversion state of `scan.verdict` in `crates/engine/src/schema/unconverted.txt` was not checked.
- Run time of staged fits on 1,600-face models was not measured (nothing was run); `FIT_POINTS = 4000` per face bounds it.

---

## B1. What the repo already knows of "the pump" and "the helmet"

### Takeaway
The pump is Artec's water pump (CC BY), already fetched by the corpus script and on this Mac, with
a long measured history but no `[[scan]]`/`[[job]]` entry. The helmet is the Smithsonian's French
Adrian helmet (CC0), used by an ignored measurement test and the book, with no fetch script, no
hash and no copy on this Mac. A fourth Artec scan, the four-cylinder engine, is fetched and used by
no job.

### Cited Findings
- Pump: `water-pump.ply`, 8.1 million triangles, "a thin-walled casting", from `water-pump.zip` at Artec's CDN pinned by version id and archive SHA-256 `03f01eca...9e39`, inner file `Water pump SP2.ply`. — `/Users/bluechetti/Projects/SolidCraft/tools/scan-corpus/README.md`; `/Users/bluechetti/Projects/SolidCraft/tools/scan-corpus/fetch-artec-corpus.sh` (line 19)
- Pump header: 4,070,884 vertices, 8,146,012 faces, 154,749,032 bytes. — `/Users/bluechetti/Projects/SolidCraft/SCAN-RESEARCH.md` (line 1484)
- Pump on this Mac: `~/scan-corpus/water-pump.ply`, 154,749,032 bytes, SHA-256 `789be32cff90c1d3c5ad9d15d44c22e0800b341efb2b805946fbc900fc5aa661` (computed 2026-12-08 for these notes; the size matches the header figure above). `~/scan-corpus` holds only `car-rim.stl`, `water-pump.ply` and a work folder: `industrial-part.obj`, the engine and the helmet are not on this Mac. — local listing, `~/scan-corpus`
- Pump, measured so far: Scan to CAD 664 s -> 187 s (6.5 GB); Wrap not done at 780 s -> 245 s (15.1 GB peak, cause not known); default Wrap gave one closed solid of 11,592 patches with 27.7 % within the scan's 0.1 mm tolerance (it asks for about 71,000 patches), 99 % within 6.85 mm; capped at 12,000 patches where the tolerance asks 71,303. — `/Users/bluechetti/Projects/SolidCraft/SCAN-RESEARCH.md` (lines 593-640, 780, 1465); `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (line 77)
- Pump, what a person wants from it: an adaptor plate off the gasket face ("done by hand: rays, Fit Plane, Section to Sketch"); its 9 bolt holes (Find All misses small holes on big scans); the gasket face (6,779 mm², flat to 0.05 mm) first among bases and Quick Align square to it within 0.1° (it was left 7.6° off); a section whose loops inside the opening (the impeller) are left out. — `/Users/bluechetti/Projects/SolidCraft/SCAN-RESEARCH.md` (lines 815, 828, 959, 980-996, 1317-1328); `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/base.rs` (line 130); `/Users/bluechetti/Projects/SolidCraft/crates/scan/src/place.rs` (line 467)
- Pump, earlier refusal: Wrap refused it for an edge shared by three faces where a wall is much thinner than the tolerance (vanes, webs); fixed in `tidy`'s flips. — `/Users/bluechetti/Projects/SolidCraft/SCAN-RESEARCH.md` (lines 21, 1888-1943); `/Users/bluechetti/Projects/SolidCraft/SCAN-FORK.md` (line 47)
- Helmet: "the Smithsonian's Adrian helmet", file `smithsonian/french_adrian_helmet/2017-111-9_FrenchAdrianHelmet-RENDER.obj` under `SOLIDCRAFT_SCANS`, inserted with `units: "m", origin: true`; the test `the_helmets_fit_surface_trims_click_by_click` is `#[ignore]`, "prints, asserts nothing": Fit Surface with Trim at 45 clicks over the dome (radii 60 and 80 mm, the top with 40 mm). — `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/cmd/scan_tests.rs` (lines 5000-5021)
- Helmet results so far: good trims 41 -> 44 of 45; the kernel refused no trim in 45; the fit itself is good (0.41-0.88 mm rms); 24 of 45 areas had outlines refused before a fix. — `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (lines 45, 141, 164, 222); `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/cmd/scan_fit_face.rs` (line 271)
- Helmet licence as the repo states it: "a helmet from the Smithsonian's open access collection (CC0)". — `/Users/bluechetti/Projects/SolidCraft/docs/book/src/guide/scan-sketch.md` (line 8)
- Plan for both: item 2 "More real scans as jobs with targets (the pump, the helmet)"; item 7 "Fit Surface's `trim_in_uv`: its own check, report only, the helmet as a job". — `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (lines 422-431)
- scan-jobs today: four scans (`car-rim`, `industrial-part`, two private door clouds) and nine jobs; "Only these two parts drive the builders." — `/Users/bluechetti/Projects/SolidCraft/tests/scan-jobs.toml`; `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (line 374)
- The MCP skill folder for scan-to-CAD (`skills/solidcraft-scan-to-cad/SKILL.md`, `reference.md`) does not mention the pump or the helmet (grep found no match). — `/Users/bluechetti/Projects/SolidCraft/skills/solidcraft-scan-to-cad/`

### Inferences
- **Pump jobs that follow from the record** (each a job "in the person's words"):
  1. `pump-gasket-plate`: "An adaptor plate that bolts to this pump's gasket face." Steps: insert, `scan.quick_align {square_to: flat_face}`, `scan.bolt_pattern` or Find All, a section at the face. Checks: gasket face tilt after align `at_most 0.1` (deg); bolt holes found `at_least 9` and `at_most 9`; face flatness record.
  2. `pump-copy`: "Copy this as scanned." `scan.to_cad`, verdict both ways at the casting target 0.85 by the plan's own default for `sand_cast_forged_or_printed` (or 0.9 if the user keeps one bar for all; the user's call, set before the first run).
  3. `pump-editable`: the same with `want: editable`; expected far short; recorded, not tuned to.
  4. `pump-wrap-time`: seconds and peak memory as `at_most` checks (187 s / 245 s are on record).
  The `[[scan]]` entry can be written today: path `water-pump.ply`, the SHA-256 above, `from` the fetch script, licence line as the rim's.
- **Helmet jobs:** `helmet-dome-surface`: "A smooth surface of the dome to design a liner on" (Fit Surface at fixed clicks, `/within`, `/folds`, like `door-skin`); and plan item 7's `trim_in_uv` check as a record. Thin sheet steel, free-form: it is the corpus's free-form/pressed-sheet part. It needs: a fetch script (`tools/scan-corpus/fetch-smithsonian.sh`), the file's SHA-256, the object's page URL in `from`, and an ATTRIBUTION note if any picture or crop is committed (CC0 asks for none; the repo's habit of crediting the source in the book is good practice).
- The engine (`four-cylinder-engine.ply`, 10 M triangles, "many parts in one scan") is already licensed and fetched: a natural job is refusal/segmentation ("this is several parts: say so"), like `door-passes-apart` checks that a problem is *told*.
- `bracket-*` jobs cannot run on this Mac until `industrial-part.obj` is fetched here.

### Gaps
- The helmet's Smithsonian object URL / id and its SHA-256 are not in the repo files read; the file is not on this Mac. `~/Projects/scan-audit/` (named by SCAN-PLAN as holding the audit and research files) was not listed or read.
- Whether the pump's Wrap still peaks at 15 GB is "not known" in the repo itself.
- The rim's and pump's scanner model and stated accuracy are not recorded in the repo.

---

## B2. Openly licensed real scans of mechanical parts that a script may fetch and use unmodified

### Takeaway
The dependable sources are few: Artec's own sample scans (CC BY; the industrial set has more than
the four already pinned), the Smithsonian's CC0 3D models (few mechanical), and the user's own
scans published by the user. The well-known research "scan/CAD" sets are mostly synthetic or
encumbered: CC3D needs a signed institutional agreement and is virtual scans; Fusion 360 Gallery is
non-commercial and from a commercial CAD product; ABC/DeepCAD are CAD models owned by their Onshape
authors. Two real-scan research sets are worth a licence check by a maintainer: T-LESS (CC BY 4.0,
30 industrial objects with CAD) and GenCAD-3D's 51 printed-and-laser-scanned parts.

### Cited Findings
| Source | Real scans? | Licence as found | Attribution / conditions | Suitability | Status |
|---|---|---|---|---|---|
| Artec sample scans (car rim, industrial part, water pump, engine: already pinned) | real, handheld structured light | CC BY: the archive's licence file says 3.0 Unported, the pages say 4.0 | credit Artec Group / Artec 3D and link back; say if changed | high: castings, large meshes | in repo |
| Artec, further industrial models: Turbine (Space Spider), Dual-clutch gearbox HD (Eva), Crankshaft HD, Industrial compressor HD, Transmission case (Point), Transmission (Point), a blast-furnace gas engine | real | the Turbine page: "Under Creative Commons license v4, attribution to Artec 3D and a link back to our website is all you need"; others not individually confirmed | as above; check each archive's licence file | high: turned (crankshaft), bladed free-form (turbine), housings | candidates; per-page check needed |
| Smithsonian Open Access 3D (helmet already used) | real (museum digitisation) | CC0 | none required; CC0 covers copyright only, third-party rights may remain | medium: few machine parts; good free-form/sheet | helmet in use; others unlisted |
| T-LESS | real: each of 30 industry-relevant objects has a manual CAD model and a model reconstructed from RGB-D images | CC BY 4.0 per the BOP dataset listing | cite/credit; confirm on the official download page | medium-low: electrical fittings, textureless, but RGB-D accuracy is coarse; has CAD truth | unverified at source |
| GenCAD-3D scans | real: 51 3D-printed, laser-scanned parts with aligned CAD programs (~700 MB) | "MIT" reported second-hand | shapes derive from DeepCAD (Onshape/ABC) models whose copyright is their creators' | medium: printed prismatic parts with ground-truth CAD; provenance question | unverified; maintainer decision |
| NYU scanner-sim (Koch et al.) | both: physical structured-light captures and simulated ones | data CC BY 4.0, except 7 textured models under their creators' CC licences; code partly BSD-3-Clear, partly GPL 3.0 | data only; the code must not be opened (GPL) | low: raw HDR image stacks, not meshes; objects not shown to be machine parts | not recommended |
| CC3D (Univ. Luxembourg) | virtual scans of 50k+ CAD models through Artec's pipeline | licence agreement "must be requested and signed", by the institution's research office | no scripted fetch | none | excluded |
| Fusion 360 Gallery | CAD, not scans | "only for non-commercial research purposes"; full redistribution not allowed | from a commercial CAD product's users | none (licence, and the hard rule on commercial CAD data) | excluded |
| ABC | CAD, not scans (1 M models from Onshape) | no dataset licence stated; "The copyright of the CAD models is owned by their creators"; Onshape Terms of Use 1.g.ii | per-model ownership | none | excluded |
| DeepCAD | CAD programs (178,238), derived from ABC | inherits ABC's question | | none | excluded |
| PC2Model (Zenodo 17581812) | 137 point-cloud-to-model samples, mostly simulated, some real; LiDAR scale | CC BY 4.0 (paper side) | | low: building/plant scale | not a fit |
| IRIS (Zenodo 13777859) | LiDAR clouds of pipes, valves, pumps with CAD reference | not shown | | low: plant scale, LiDAR noise | unverified |
| IEC3D-AD | structured-light clouds of 15 industrial component types, normal and defective | not shown | | possibly useful for "part deviates" cases | unverified |
| CADENA-Bench | 3,396 mechanical parts from MCB, TMCAD, CADNet | not shown | | CAD/mesh, not confirmed scans | unverified |

- Artec terms and model names. — [Artec, Turbine](https://www.artec3d.com/3d-models/turbine); [Artec, industrial design and manufacturing listing](https://www.artec3d.com/3d-models/industrial-design-and-manufacturing); [Dual-clutch gearbox HD](https://artec3d.com/3d-models/dual-clutch-gearbox-hd); [Crankshaft HD](https://artec3d.com/3d-models/crankshaft-hd); [Industrial compressor HD](https://www.artec3d.com/3d-models/industrial-compressor-hd); [gas engine](https://www.artec3d.com/de/3d-models/ggm11); [Eva scan page (licence wording)](https://artec3d.com/3d-models/eva-scan)
- Repo on the Artec licence: "CC BY 3.0 Unported by the licence file in each archive (the pages state CC BY 4.0). They are used unmodified. Anything made from them that is committed or published (a crop, a reduced copy, a picture) carries the same credit and says that it was changed. SolidCraft is not connected with, sponsored or endorsed by Artec Group." The script saves each archive's licence text beside the model. — `/Users/bluechetti/Projects/SolidCraft/tools/scan-corpus/README.md`
- Smithsonian: CC0 items "can be used commercially without any attribution, permission, or fee"; "CC0 only applies to copyright so you may still need someone else's permission"; 3D formats include glTF, glb, OBJ (150k and full-resolution). — [Smithsonian Open Access FAQ](https://dashboard.si.edu/openaccess/faq); [Smithsonian Open Access](https://www.si.edu/OPENACCESS); [3d.si.edu CC0 listing](https://3d.si.edu/cc0?page=12)
- T-LESS. — [T-LESS project page](https://cmp.felk.cvut.cz/t-less); [BOP datasets listing](https://bop.felk.cvut.cz/datasets); [paper, arXiv 1701.05498](https://arxiv.org/pdf/1701.05498.pdf)
- GenCAD-3D. — [arXiv 2509.15246](https://arxiv.org/pdf/2509.15246); [CoLab summary naming the Hugging Face file and "MIT"](https://www.colabsoftware.com/post/gencad-3d-generating-editable-cad-programs-from-scans-and-meshes)
- NYU scanner-sim. — [project page](https://geometryprocessing.github.io/scanner-sim/)
- CC3D. — [CC3D dataset page](https://cvi2.uni.lu/cc3d-dataset/); [SHARP 2023 paper](https://openaccess.thecvf.com/content/ICCV2023W/SHARP/papers/Mallis_SHARP_Challenge_2023_Solving_CAD_History_and_pArameters_Recovery_from_ICCVW_2023_paper.pdf)
- Fusion 360 Gallery licence. — [LICENSE.md](https://raw.githubusercontent.com/AutodeskAILab/Fusion360GalleryDataset/master/LICENSE.md)
- ABC. — [ABC dataset page](https://deep-geometry.github.io/abc-dataset/)
- PC2Model, IRIS, IEC3D-AD, CADENA. — [ISPRS archives paper](https://isprs-archives.copernicus.org/articles/XLIX-B2-2026/1175/2026/isprs-archives-XLIX-B2-2026-1175-2026.pdf); [Zenodo 13777859](https://zenodo.org/records/13777859); [arXiv 2511.03267](https://arxiv.org/pdf/2511.03267); [CADENA-Bench](https://huggingface.co/datasets/kulibinai/cadena-bench)
- Repo: scan-jobs already records private scans honestly: "the fork author's own scan; not distributed", looked up by path and held to a SHA-256. — `/Users/bluechetti/Projects/SolidCraft/tests/scan-jobs.toml` (lines 36-48)

### Inferences
- **Process for adding a scan (one checklist, per file):** (1) a person opens the source page and confirms the licence on that page and in the archive; (2) the fetch script pins URL + version id + archive SHA-256 and saves the licence text beside the file, as `fetch-artec-corpus.sh` does; (3) `[[scan]]` gets `paths`, the unpacked file's `sha256`, `from`, `licence`; (4) README table row; (5) the file is used unmodified and never committed; any committed picture, crop or reduced copy gets an `attribution/pending/<slug>.md` row with the credit and "changed"; (6) for CC BY 3.0 vs 4.0 doubt, credit to the stricter reading (name, link, licence, changes); (7) no source whose data came out of a commercial CAD product, no dataset needing a signed agreement, no "non-commercial" licence (SolidCraft is MIT OR Apache-2.0 and its tests must be runnable by anyone).
- **Artec's site refuses automated page reads** (HTTP 202 with an empty body to a plain client in this run), though the CDN downloads in the script work with pinned version ids. The model list above comes from search results; a maintainer has to open each page in a browser, read the licence, and copy the CDN archive name and version id. That is not to be worked around.
- **Best next four from Artec, by what they add:** Crankshaft HD (turned + forged, long axis: the missing "turned" class), Turbine (bladed free-form about an axis), Dual-clutch gearbox or Transmission case (thin-walled die-cast housing, machined faces and bores), Industrial compressor (assembly: a "say it is several parts" job). All still castings/forgings; none is machined prismatic or sheet metal.
- **The classes no open source covers (machined prismatic, sheet-metal bracket, thin-walled plastic) are best filled by own scans of parts the user owns**, released by the user under CC0 or CC BY with caliper/micrometer sizes written into the job (as the rim's 6 x 139.7 and Ø 18.5 are). An own scan of an own-designed part has no third-party rights at all and gives real ground truth. A scan of a bought commodity part (a bearing housing, a standard flange) is normally fine as a measurement of a useful article, but that is a legal judgement for the maintainer, not established here.
- T-LESS's reconstructed models would serve as a "coarse consumer-grade scan" tier with CAD truth, if the licence is confirmed on its own page.
- Thingiverse/Printables-type sites: models there are almost all CAD/sculpts, each under its uploader's licence; not a scan source (the brief's own note; nothing found to contradict it).

### Gaps
- Artec's listing pages could not be read by the tools (bot protection); file formats, sizes, triangle counts and per-archive licence files for the candidate models are unverified. The Turbine is the only further model whose CC BY v4 wording was seen (in a search snippet).
- No NIST dataset of real scans of mechanical parts with reference CAD was found in this run (not searched exhaustively; NIST's additive-manufacturing benchmark data were not checked).
- Smithsonian CC0 3D models of machine parts (engines, tools, instruments) were not enumerated; the search surfaced only general pages.
- T-LESS's licence was seen on BOP's listing, not on the official download page; MVTec ITODD's licence was not found.
- GenCAD-3D's dataset card was not opened; "MIT" is second-hand, and whether MIT can be validly applied to scans of prints of Onshape users' models is unresolved.
- University scan sets with CAD truth for metrology (e.g. artefact scans from metrology institutes) were not found; none can be recommended.
- Zenodo records' licence fields (IRIS, IEC3D-AD) were not opened.

---

## B3. The mix of parts, how many, and how targets and regressions are held

### Takeaway
Aim for about 12 scans in the scripted corpus: two per process class the plan already names
(machined, moulded/die-cast, sand-cast/forged/printed, sheet, free-form, turned as its own shape
class), one of each pair used for tuning and one held out. Targets are written before the first
run from the plan's own per-process defaults and then only tightened; the existing
met/short/better/WORSE machinery already enforces "never worse". The synthetic bench is where
"part deviates" has known truth, so it gains form-error and more realistic noise variants.

### Cited Findings
- Repo: today two parts drive every builder (the rim and the bracket, both castings by one scanner maker), plus one private sheet-metal door in two clouds. — `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (line 374); `/Users/bluechetti/Projects/SolidCraft/tests/scan-jobs.toml` (lines 22-48)
- Repo: the plan's process classes and default targets: machined, moulded_or_die_cast, sand_cast_forged_or_printed, sheet, worn, freeform, unknown; 0.90 / 0.85 / 0.75. — `/Users/bluechetti/Projects/SolidCraft/crates/engine/src/schema/scan_plan.rs` (lines 22-24)
- Repo: scan-jobs semantics that already hold regressions: WORSE fails the run; a check recorded as met that falls short is WORSE whatever the slack; `--record "why"` is the only way to accept a worse value, with the reason written into the manifest; a job with no `steps` is listed as "no script" "so that it is not forgotten"; "A target is never lowered to make a job pass". — `/Users/bluechetti/Projects/SolidCraft/xtask/src/scan_jobs.rs` (lines 10-19, 96-116, 234); `/Users/bluechetti/Projects/SolidCraft/tests/scan-jobs.toml` (lines 8-16)
- Repo: the synthetic bench: classes `prismatic` and `turned`; sigma 0.02 / 0.1 / 0.3 mm Gaussian along normals, fixed seed, triangles about 0.5 mm; variants `missing-10`, `missing-30`, `turned-25`, `specks`; bars per sigma for within / rms / max / radius / position / angle / volume / scale / features; "Calibrated once on the first full run ... then only tightened"; 18 cases at calibration. — `/Users/bluechetti/Projects/SolidCraft/tests/scan-bench.toml`
- Repo: run cost: `rim-whole` and the bracket jobs have `seconds_max` 1800-2400; the bracket-editable run took 238 s; the pump 187-245 s and up to 15 GB. — `/Users/bluechetti/Projects/SolidCraft/tests/scan-jobs.toml`; `/Users/bluechetti/Projects/SolidCraft/SCAN-PLAN.md` (lines 77, 414)
- Research benchmarks pair real scans with CAD in small numbers because real scanning "introduces artifacts that are nontrivial to virtually replicate": GenCAD-3D holds out 51 real scans for evaluation only; CC3D's 50k are virtual scans. — [arXiv 2509.15246](https://arxiv.org/pdf/2509.15246); [CC3D](https://cvi2.uni.lu/cc3d-dataset/)
- For diffuse objects a physically based structured-light simulation was reported "indistinguishable from real data"; real rigs show calibration and triangulation errors at mm-to-sub-mm scale. — [scanner-sim](https://geometryprocessing.github.io/scanner-sim/)
- Noise depends on distance and surface angle, with separate lateral and axial parts. — [arXiv 2402.16514](https://arxiv.org/pdf/2402.16514.pdf); [doi 10.1007/978-3-319-59126-1_12](https://dx.doi.org/10.1007/978-3-319-59126-1_12)
- NIST's testing system separates a data generator with form-error models, reference algorithms and a comparator. — [Shakarji 1998](https://nvlpubs.nist.gov/nistpubs/jres/103/6/j36sha.pdf)

### Inferences
**Proposed corpus (12 scripted scans; T = tuned on, H = held out).**

| Class (shape / process) | T | H | Source |
|---|---|---|---|
| Cast, turned + free-form | car rim (have) | Artec turbine | Artec CC BY |
| Cast, prismatic with ribs | industrial part / bracket (have) | water pump (have, unscripted) | Artec CC BY |
| Die-cast thin-walled housing | Artec transmission case or gearbox | Artec compressor housing | Artec CC BY (to confirm) |
| Turned / forged shaft | Artec crankshaft | own scan: a turned shaft or pulley | Artec; own |
| Machined prismatic | own scan: a milled block with pockets and holes, sizes known | own scan: a second machined part | own (CC0 by the user) |
| Sheet metal | car door (have, private) | own scan: a bent bracket; Smithsonian helmet (pressed sheet, free-form) | own; CC0 |
| Thin-walled plastic (moulded, drafted) | own scan: a moulded housing | own scan: a second | own |
| Free-form | helmet dome (CC0) | a second Smithsonian CC0 object | CC0 |
| Many parts in one scan (must be told) | four-cylinder engine (have) | Artec compressor | Artec |

Six to eight of these exist or are one licence check away; the machined, sheet and plastic rows
need the user's scanner. Two per class is the least that lets one be held out; a fix that moves a
class's tuned part and not its held-out part is fitted to the part, not general.

**Setting targets.**
- Before a job's first run, write its target from the plan's process default (0.90 / 0.85 / 0.75) or the user's single bar (0.9 has been the user's call so far: SCAN-PLAN line 354), and its job-specific numbers from physical truth (a bolt circle, a bore, a face count ceiling). Commit that before recording `now`: the first `--record` then shows honestly how far short it is.
- Dimension checks need truth from outside the scan: caliper sizes for own parts, published sizes for standard features (the rim's 139.7 PCD is the model).
- Targets only tighten. A job nothing does yet stays in the file with no `steps`.
- Every `scan.to_cad`/`scan.verdict` job also records the form split (A4) so "part deviates" is visible per part.

**Holding regressions.**
- Add to `[[scan]]`/`[[job]]` an optional `tier = "tuned" | "held-out"` and a `--tier` filter in `xtask/src/scan_jobs.rs` (a small change: one field, one filter). Day-to-day work runs `--tier tuned` (or `--only`), by the "one heavy job per Mac" habit; held-out jobs run at milestones only (before a merge to `main`, weekly via `scjob`), and their numbers are never looked at while tuning. A held-out WORSE fails like any other.
- Accept a builder change when: no check is WORSE anywhere; and the held-out set's median `scan_within` does not fall. Record with the reason.
- Add `class = "..."` to `[[scan]]` and print a per-class summary line, so "22 met, 3 short" does not hide that all three short are one class.
- Time and memory are checks too (`seconds_max` exists; add peak memory as a record where the CLI reports it): the pump's 15 GB matters on a 16-24 GB Mac.

**Synthetic noisy scans from known CAD (the bench).** Keep what is there; add:
1. *Form-error variants with known truth* (A4): lobed bores, bowed plates, taper, wrong fillet radius, axis off, lettering. These are the only cases where the verdict's model/part split can be scored exactly.
2. *More classes*: `cast` (drafted walls 1-3°, all edges filleted, a parting line step), `sheet` (constant thickness, bends, springback of 0.5-2° as the injected "part deviates"), `moulded` (thin walls, draft, sink of 0.05-0.2 mm opposite ribs as form error). Each generated from SolidCraft's own models (no third-party data).
3. *A more realistic scanner model* as variants, not replacing the sigma levels: sigma growing with the incidence angle (sigma0 / cos(theta), capped); noise correlated over about 3 edge lengths (smoothed, as fused scans are); edges rounded by a kernel of about one edge length (the bench already allows half an edge on `max`); occlusion (no data where a hole is deeper than about 2 diameters or a line of sight is missing); a second pass misregistered by 0.05-0.2 mm over part of the surface; a scale error of 0.05 %. The constants are proposals to tune against the real rim and bracket scans' own statistics (noise from `noise_round`, edge rounding measured at a known sharp edge), since no source gives them for these scanners.
4. The rule `silent_wrong_allowed = 0` and "bars only tighten" carry over unchanged.

**Why both real and synthetic.** Real scans show what breaks (lettering, run-outs, thin vanes,
passes apart) but have no truth for "is it the model or the part"; synthetic scans have truth but
only the faults someone thought to inject. The form split should be developed on synthetic truth
and then *recorded* (not judged) on the real jobs until the two agree in kind.

### Gaps
- No source was found that states how many parts or which class mix makes a reverse-engineering fix "general"; the table is a judgement from the plan's own process classes and what is licensed. Benchmark papers use tens of real scans for evaluation, not a principled number.
- Realistic noise constants for the scanners behind the corpus are not published in what was read; the variants' numbers need calibration on the scans themselves.
- Whether the user's scanner can capture a machined (shiny) part and a thin plastic part without spray was not established; it decides whether those rows are fillable.
- Whether `solidcraft-cli` reports peak memory for a check to read was not checked.
- The Artec candidates' sizes are unknown; a 10 M-triangle scan per job at 3-10 minutes each puts a full run of about 25 jobs near an hour or more on one Mac (estimate from the recorded 155-664 s runs, not measured).
