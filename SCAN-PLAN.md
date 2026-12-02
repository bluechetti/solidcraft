# Scan audit: ranked plan and who does what (2026-11-30)

Moved into the repository on 2026-12-01 from the Pro's `~/Projects/scan-audit/FINDINGS-PLAN.md`
(the findings themselves stay in `FINDINGS.md` there), so both Macs read and edit the same copy:
pull before editing, commit with the work. Each item's **Test:** line is the one command that
proves it, quick enough to run on every change (see SCAN-TESTING.md).

Ranked by what a person feels most, then by how much each costs. **Pro** is the MacBook Pro
session (heavy builds, the corpus, the rim, the audit tools). **Air** is the MacBook Air session
(modest hardware, UI and display work, performance checks). Each works on its own branch off
`scan-gaps` and stays out of the other's files (listed at the end). Nothing merges without the user.

**Status 2026-11-30 late:** rank 1 (X5) done by the Air (1a39829df4); rank 2 closed by the Pro
(a09f23f70c: none of the 34 no-effect steps was an app bug: sliders and number fields clicked as
check boxes, display toggles judged by the readout, buttons with nothing selected; Fit Cone's
0.5 mm likely a missed click, to see on the next logged run); rank 3 done by the Air; the paint
bug behind X3 (rank 4) fixed by the Air (b7913591b4: painted scans on Metal/indirect draws).
Find All on the rim, dev build: 54.5 s → 33.6 s with the same reply (3fb63e4551, 9558ff69a0); not yet re-timed in the profiling build (was 40.7 s).

**Status 2026-12-01 early (Pro):** rank 9's engine side done (d393a2c829, pushed): every
`scan.fit_*` takes `hold {axis, radius, half_angle, major, minor}`, keeps those values and fits
the rest again to the same region; the reply's rms/max/form error are for the edited shape. A
value the shape has not got is refused. Left for the Air: the fields in the Fit dialogs, calling
`scan.fit_* {keep: false, hold: …}` on each edit for the live shape and deviation.
CI rule checks (SCAN-CLEANUP step 1) fixed on scan-gaps, pushed: 26ca5fab08 (iPad windows and part
card tooltips through ui-kit; 21 stale app-geometry lines), 2754909d7e (the 10 new app-geometry
sites moved out of the UI: plane handle maths in `solidcraft_scan::plane_handle`, pointer hits in
`ui_kit::pointer`, meshes through `with_shown`). **The Air pulls before editing
`scan_shapes.rs`, `dialogs_scan_select.rs`, `dialogs_scan_slice.rs`, `scan_radius.rs` or
`plane_handle.rs`.** Full `cargo xtask ci` not yet run.

**Status 2026-12-01 morning (Pro):** on scan-gaps, pushed (to 55e6f1112d).
- **#5** (`55e6f1112d`): the rim's Revolve It was 0.85 mm off centre. `turning_axis` took each
  barrel cone's point at its apex (~1.4 m below the wheel); now slid along its own axis to the
  part. Rim: scan within 13.1 % → **35.2 %**, model within 17.4 % → 48.2 %. The rest is the
  barrel-only profile (hub and spoke web missing, volume 2.6 of 5.0 M mm³): next, the profile from
  the scan's own section where Find All's faces leave it bare. Air's paint fix is in, so the map
  can be looked at too.
- **#6** (`b10cb43975`): reproduced on the block. Reconstruct the Rest read 3 pieces and built
  nothing (only a cut proposed where the scan is out past the body), silently. Now its reply's
  note says so on the status line. Still open: the 2 mm extra slab is never cut back (signed
  rounds, SCAN-RESEARCH §5 fix 1).
- **#8** Pro half done: Radius from Scan's hover read was in f0aec18b92 with Fillet's preview.
- **#11** (`155b935177`): the trim fills narrow inlets (5 %, 15 % of the outline) before looser
  outlines, and never trims along one that crosses itself. Helmet, 45 clicks: good trims 41 → 44,
  both slivers gone. Not yet seen in the app clip.
- **#13** waits: the Air was unreachable this morning and has no Free Form timings yet.
- **#14/#15** (`9c7f06ba80` for doc_shots.py; tools/ here): labels not positions, a click log
  per shot, Free Form / Reconstruct Selection / Fit Cylinder clips rewritten (not yet run in the
  app); sweep.py recipes: 68/68 past parameter checking, all run OK on one scan
  (runs/recipes-2026-12-01/t6); `--timeouts-only --limit --sample-every` for the 7 timeouts.
  **Before the overnight run:** move `solidcraft-wt` from 34fedd8c79 to the new commit.
- **Stack It's lip:** the far bodies are gone (box y 252.3 against the scan's 248.5, was 325.7);
  3.8 mm past is still there. Model within 45.2 %.
- **Find All, profiling build:** not re-timed: the runs (52.9, 50.2, 127.5 s) overlapped another
  session's engine tests (load 137). Retime when the Pro is quiet; the release CLI read it in 14.7 s.
- Fit-hold job failures: the schema one was fixed before d393a2c829 was committed; the other is
  `an_stl_section_is_fitted…` (sketch, not scan), not looked at.

**Status 2026-12-01 (Air):** on air-frame-stats, pushed (to 65c4cb43d7, scan-gaps merged in).
- **#9** (`cc10b8eada`): the Fit dialog's values are fields; a typed one is held, the rest
  refitted live beside the window, the region coloured by its distance from the edited shape; OK
  keeps the hold; Fit all values again lets go. The engine's fit preview takes `hold` too.
  **Test:** `cargo test -p solidcraft-ui-egui --lib a_diameter_typed_over_a_fit_is_kept`
- **#5** (Air, in the Pro's files: pull before editing `reconstruct.rs` or `scan_reconstruct.rs`):
  the rim's Revolve It **34.2 % → 61.9 %** of the scan within 0.2 mm (Stack It 52.9 %), five
  windows cut. The turned axis is held to the scan under the round faces (`axis_on_scan`: 37.4 %
  alone); a wheel whose spokes were only seen as windows takes its profile from the scan's
  section through a spoke. Left: the spokes themselves (crowned, not turned; a revolve tops out
  near 75 %), and the `rim-revolve` job in `tests/scan-jobs.toml` not yet run by `cargo xtask scan-jobs`.
  **Test:** `cargo test -p solidcraft-engine --lib a_spoked_wheel_is_revolved_from_its_section_through_a_spoke`
- **#14** (Air, in the Pro's files: pull before editing `reduce.rs`, `wrap_scan.rs` or
  `crates/geom/src/compare.rs`): Wrap's reducing was the timeouts. The guard now asks the scan a
  yes or no (`TriangleTree::reaches`), the same mesh ten times as fast, and a capped wrap's tries
  go on from the last one. The rim, one round's reducing: 254 s → 26 s; Scan to CAD on the rim
  98.6 % of the scan within 0.2 mm (98.3 % recorded), 243 s on the Air. The sweep's runs again on
  the Pro: Scan to CAD on the pump 664 → 187 s, its Wrap done in 245 s, the door mirror refused
  with a reason at 181 s. **The own scan's Wrap still takes 1,497 s and 27 GB**: not the
  reduction now but `export_mesh` in `wrap_scan` (the check that the wrap can be drawn), on a
  capped wrap that holds 31 % of the scan (SCAN-RESEARCH.md, rank 14: a fix proposed, a choice
  of behaviour, not built). Also left: a capped ball fell 92.5 → 82.8 % (it used to fall to the
  unheld reduction), to watch on real capped wraps; a wrap under its cap still reduces once a
  round, up to seven; the guard on threads not tried.
  **Test:** `cargo test -p solidcraft-scan --lib wrap_reduction_times -- --ignored --nocapture`
- **#10** (`d17bb8d1e3`): Split's envelope has a handle beside the cutter plane (Split and Slice
  already had the plane arrow). No box dragger: no scan dialog takes a box yet. Holes Plate waits
  on #16. **Test:** `cargo test -p solidcraft-ui-egui --lib the_envelopes_arrow_sets_its_thickness`
- **#7** (`001911291c`): tags were drawn at each hole and kept through hiding (b2d7be8c93); each now
  publishes `hole_table:<n>` and a test holds it to its hole on screen.
  **Test:** `cargo test -p solidcraft-ui-egui --lib the_button_numbers_the_holes_and_takes_them_away`
- **#8** Air half done (08cd956d0a, a06fd3bfd8, 15d0a73c79): one Preview switch; Remesh draws its
  cells; Select Region lights what a click takes. Left: the tour's NO PREVIEW flag on the next run.
- **#13** (`00f2153d84`, `65c4cb43d7`): Edit Surface's drag was 99 ms a frame (5–8 fps) on the
  housing; now 16.5 ms median (16.1–45.5) on a 180,000 triangle dome, the drag's own work, no GPU.
  The command itself was 190 ms (the scan under the surface found one point at a time): 37 ms
  with the points found side by side, the reply the same (`crates/scan/src/surface_edit.rs`, the
  Pro's file: pull before editing it).
  **Test:** `cargo test -p solidcraft-engine --lib edit_surface_command_times -- --ignored --nocapture`
  **Test:** `cargo test -p solidcraft-ui-egui --lib edit_surface_drag_frame_times -- --ignored --nocapture`
- Engine scan tests: the 14 slowest marked heavy in `.config/nextest.toml` (a local run of
  `cmd::scan::` was 14.5 min, 65 % of it in 15 tests); see SCAN-TESTING.md.

Already done (see FINDINGS.md for the finding): Wrap stiffness (the tour's fault: `e3e851f354`),
the Align and Flat Template shots, the macOS bench lock, Scan to CAD Cancel, the units notice
(Air's `d16b428`, on `air-frame-stats`).

**Status 2026-12-01 midday (Pro), a second line of work beside the ranked items:** real scans
now have checks in the repository. `cargo xtask scan-jobs --scans DIR` runs the jobs in
`tests/scan-jobs.toml` (a person's words, the commands, numbers with a target and the value
recorded), and is the **Test:** for each of these, with `--only <job>`:
- Mesh from Points warns of passes lying millimetres apart (0a753749b2). Job `door-passes-apart`.
- Fit Patches: a tolerance goes on to as many control points as it takes, up to 100 each way on
  a banded solve, and the reply says the share within (625fe2a90d, c9949d117d). Job `door-skin`:
  a whole door skin 97.3 % within 0.3 mm.
- Bolt Pattern, `scan.bolt_pattern` (6554b82b8d). Job `rim-bolt-pattern`: 6 on 139.64, 1 s. Not
  on the ribbon: **left for the Air**, a button, help text and the holes labelled in the view.
- Scan to CAD's second try: a part its route builds badly is wrapped too and the wrap kept when
  it holds clearly more; `second_try: false` keeps the route's features. Jobs `rim-automatic`
  (25 → 98 %), `bracket-copy` (88 → 100 %), `bracket-editable` (88 %, short). **Left for the
  Air:** a tick box for it in the Scan to CAD dialog, and `second_try.why` on the verdict card.
- Still short: `rim-whole` by Stack It (53 % of 90), `bracket-editable` (88 % of 90).

**Status 2026-12-01 evening (Pro):** `air-frame-stats` merged into scan-gaps (to 834be81779).
- **#16b** Range Radius (`61aee789a4`): the read goes to Quick Measure's corner (a click copies
  it), the round is drawn as its fitted arc, the words are "Outside round" / "Inside round", the
  fit, and "No round here". **Test:** `cargo test -p solidcraft-ui-egui --lib scan_radius::`
- **#16a** Select Polygon, the Pro's half (`crates/scan/src/selection.rs` `seen_inside`): a
  triangle is judged against the surface seen at its own place (each cell's depth carried along
  the picture's slope), one facing the other way from what its cell shows is behind it, any
  corner inside the polygon counts, and lone specks of 8 triangles or fewer inside the polygon
  are dropped. A plate leaning 75° under a large polygon: 50,200 of 80,000 triangles → all; a
  0.3 mm fin: 1,800 far-side triangles → 0. The Stanford bunny (`bun_zipper.ply`), a box round
  the ears and head from two sides: 37 and 12 pieces → 3 and 3, hidden triangles taken (by ray)
  850 → 286 and 869 → 287. **Left for the Air:** the outline (closed by its first corner or
  Enter, Backspace, Esc, Shift adds, Ctrl/Cmd toggles) and a UI scenario.
  **Test:** `cargo test -p solidcraft-scan --lib selection::tests::a_polygon`

## Ranked

| # | Finding | Who | Size | Done when |
|---|---|---|---|---|
| 1 | **X5 hidden steps**: Select Like works only after Find All, and nothing says so | Air | S | Select Like runs Find All itself (or offers the button in its dialog); a ui-egui test opens Select Like on a scan with no Find All and gets regions |
| 2 | **Dead options** (R): Select Region 4 steps, Select 7, Denoise, Reduce, Floating, Mirror, Symmetry 2–4 each change nothing | Pro first, then split | M | Pro classifies each step from the tour logs: option ignored (bug), result unchanged on that scan (test scan's fault), or no readout (UI). Bugs fixed with a test; UI readouts go to Air |
| 3 | **Scan display**: hiding the scan leaves Find All's colours on screen | Air | S | Colours hide with the scan; test |
| 4 | **X3 deviation colour doesn't stay** (Check Deviation; none while Free Form edits) | Air | M | The map stays until turned off and redraws during a Free Form edit |
| 5 | **E2E Wheel / Revolve It** 12.8 % within. *2026-11-30: `wall` does not apply (no open side); a revolved true section is 13–18 % at any angle; on hold until the deviation map shows on the rim (SCAN-RESEARCH.md, evening of 11-30)* | Pro | M | Rebuild reads the wall (`scan.wall_thickness`) and passes it; rim within up from 12.8 % (with Stack It's lip, in progress) |
| 6 | **Reconstruct the Rest "looked like it failed"** | Pro | S–M | Reproduce on the wheel clip's part; a real failure fixed, or its reply made to say what it did |
| 7 | **Hole Table**: label each hole in the view, at the hole | Air | S | Labels drawn at each hole; scenario test |
| 8 | **X1 no preview** (Remesh, Clean Up, Select Region, Fillet from Scan, Reconstruct Radius, Free Form Slice) | Air: the shared Preview toggle + Remesh + Select Region. Pro: Fillet from Scan, Radius | L | Each dialog draws its result while open with a Preview on/off; the tour's NO PREVIEW flag gone for those tools |
| 9 | **X2 fitted values can't be edited** (Find All, Fit Cylinder, every Fit). *Engine done 2026-12-01 (d393a2c829): `hold` on every fit; the Air's fields to do* | Pro (engine: refit with given values), Air (the fields) | L | A fit opens with radius/axis/length fields; editing one updates the shape and its deviation live |
| 10 | **X4 draggers** (Split Envelope none, Free Form Slice bad, Holes Plate) | Air | L | One shared plane/box dragger at frame rate on the Air, recompute after release |
| 11 | **Fit Patches / Fit Surface fail badly** (Quads refuses a region with a hole or more than one edge; the helmet) *2026-11-30, Fit Surface on the helmet, researched: the fit is good (0.41–0.88 mm rms); the clip hides the scan itself after OK, and the 60 mm radius it typed never took (40.36 shown). The trim is the fault: the Adrian helmet's crest makes a narrow inlet in the area; at 60 mm the kernel refuses the close outline ("no line interval classifies into the face"), and the 4× looser one it accepts crosses itself 4 times (a broken sheet). Texture seams are not the cause (welding changed nothing); keeping the thinned outline from crossing is not enough (the kernel refuses the clean fine one too). Next: fill narrow inlets in the area before the outline (or trim round the click), then retry.* | Pro | L | The helmet and their own clips fit within tolerance, or refuse with a reason that says what to select |
| 12 | **Curve on Scan** reads a corner in the middle of a curve. *Done 2026-11-30 (d5d3bcaa25): the snap judged a crease by two noisy triangles; now by the surface each side (0 false creases on a noisy sheet, 304 before)* | Pro | M | Repro on the clip's scan; corner test |
| 13 | **Free Form very slow** | Air measures (frame and edit times), Pro fixes the engine side | M | Times before and after, on the Air |
| 14 | **Sweep timeouts** (Scan to CAD and Wrap on the pump, Scan.stl, the 8 M door) and **68 commands never past "invalid parameters"** | Pro | M | A recipe per command in sweep.py; the timeouts timed with the profiler |
| 15 | **Audit scripts**: rows picked by label, each click's target logged, Free Form / Reconstruct Selection / Fit Cylinder clips rewritten | Pro | M | Before the next overnight run (which waits for the user) |
| 16 | **"To look at"**: Select Polygon "very weird", Flatten "kinda weird", Range Radius "confusing", E2E Holes Plate "makes no sense". *2026-12-01: the user said to use the proposals in SCAN-UX-16.md as they stand; sized below (16a–16d)* | see below | – | see below |

### Rank 16, sized (2026-12-01: "use the proposals", SCAN-UX-16.md)

Built from parts SolidCraft already has, as that file's last section says. In the order a person
feels them: a wrong result first, then what is unclear.

| # | Tool | Who | Size | Done when |
|---|---|---|---|---|
| 16a | **Select Polygon** picks scattered patches | Pro (`crates/scan/src/selection.rs`: the depth test, "any part inside"), then Air (the outline, keys) | M | First a test on the bunny that fails on the patches (likely cause: the coarse depth grid and middles-only in `seen_inside`). Then: the outline a screen polygon like the view's box select, closed by its first corner or Enter, Backspace takes a corner back, Esc cancels, Shift adds and Ctrl/Cmd toggles; a UI scenario |
| 16b | **Range Radius** reads as jargon and vanishes | Pro (in hand: `scan_radius.rs`, `quick_measure.rs`) | M | The read goes to Quick Measure's readout; a click pins it; the round under the pointer is lit and its arc drawn; the words say convex or concave, the error, and "no round here" |
| 16c | **Flatten** shows a dashed oval away from the part | Air | M now, L with the rest | Now: the flat piece filled, beside the part, the camera framed on both, the dialog's words plain, and what OK makes said. Later: stretch colours on both with a legend, DXF through the sheet metal Flat Pattern's export |
| 16d | **Holes Plate walkthrough** frames all look the same | Air | M | After OK the scan is drawn as a translucent ghost and the solid as a body; Find All says counts by type; the deviation legend is one line (share within, the worst places); an edited hole shows "Ø8 → Ø12". Ranks 3 and 7 (colours hide with the scan, hole labels) are done |

Already in hand outside this list: Stack It's lip on the rim and Find All's stage profile (Pro);
the viewport frame rate on the Air, supersampling and mesh LOD (Air).

## Files each side stays in

- **Air:** `crates/ui-egui/src/` viewport and display files (`viewport.rs`, `frame_rate.rs`,
  `control.rs`, `scan_regions.rs`, `scan_shapes.rs`, `scan_deviation.rs`, `hole_table.rs`,
  `dialogs_scan_select.rs`, `dialogs_scan_clean.rs` for previews), `crates/viewport*`,
  `crates/ui-kit/` (the shared Preview toggle and dragger), `crates/scan/src/segment.rs`
  (Find All spans, until handed back).
- **Pro:** `crates/scan/src/` except `segment.rs` (`stack.rs`, `wheel.rs`, `reconstruct.rs`,
  `fit*.rs`, `patches*`, `curve*`), `crates/engine/src/cmd/scan_*.rs`,
  `crates/ui-egui/src/dialogs_scan_fit.rs`, `dialogs_scan_fillet.rs`, `dialogs_scan_free_form.rs`,
  `examples/demo/doc_shots.py`, everything in `~/Projects/scan-audit/`.
- A file both need: say so first, and the one who started on it finishes before the other starts.
