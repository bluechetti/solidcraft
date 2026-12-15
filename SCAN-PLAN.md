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

**Status 2026-12-02 (Air, branch `air-fixes` off air-frame-stats f779093a6d; not pushed):** the
audit's fixes for the Air's rows (report: `~/Projects/scan-audit-air/AIR-FIXES-REPORT.md`).
- **Previews** (d14c138537): a superseded preview worker is let go (never begins, or hands
  nothing back); one worker per dialog works at a time; edits within 150 ms settle first; the last
  result stays drawn. **Test:** `cargo test -p solidcraft-ui-egui --lib two_quick_edits_leave_one_worker_and_show_the_last`
- **#9** (same commit): Fit's preview sends its tolerance in mm as OK does; preview == OK for the
  five shapes × held values, in an inch design. Radius from Scan shows a read only where the
  pointer rests. **Test:** `cargo test -p solidcraft-ui-egui --lib the_preview_of_each_held_value_is_what_ok_keeps`
- **#7** (0bae1cca70): Hole Table on a scan says why it numbers nothing; undo no longer revives
  stale tags. **Test:** `cargo test -p solidcraft-ui-egui --lib hole_table::tests::`
- **#10** (02c0f05c7b): Esc mid-drag puts the plane back, dialog stays open; Slice Surface's
  slice beside the window on a large design; arrow tests check the camera stays still.
  **Test:** `cargo test -p solidcraft-ui-egui --lib dialogs_scan_slice::`
- **#30, half** (4d1969a83b): scan notes and warnings said even when the body changed; Wrap's
  capped/tunnels and Furring's left-out battens said. Wrap and Furring still run on the window
  thread. **Test:** `cargo test -p solidcraft-ui-egui --lib a_scan_replys_note_and_warning_are_said_when_the_body_changed`
- **#13** baseline, one run each on this build, dev profile, MacBook Air. "Before" is taken from
  the numbers already written here and in the tests (not re-measured; no old tree was built):

  | Measure (180,000-triangle dome) | Before (recorded) | After, 2026-12-02 |
  |---|---|---|
  | Drag frame, free | 99 ms (housing, by hand); 16.5 ms after the fix | **17.6 ms** median (16.1–45.0) |
  | Drag frame, onto the scan | never timed | **56.7 ms** median (54.8–85.0) |
  | `scan.edit_surface` | 190 ms (by hand) | **38.4 ms** median (37.9–39.7) |

  Budget tests, no longer ignored: `an_edit_surface_drag_stays_within_its_budget` (free drag
  < 50 ms) and `edit_surface_command_stays_within_its_budget` (< 100 ms). The onto-the-scan drag
  is over 50 ms, so it stays a timing only. No GPU or in-app frame number yet.

**Status 2026-12-02 (Pro, branch `pro-fixes`)** off scan-gaps af4c16479d; seven commits of work
and a clippy fix (6764c115a8), not pushed or merged. `cargo xtask fast` on it: exit 1, six stages
red; only clippy was this branch's (two lines in the probes, fixed after the run). Tests 31,500
of 31,544: of the 44 that fail, 16 are listed and none of the rest traced to this branch (the
report lists them). Report: `~/Projects/scan-audit/PRO-FIXES-REPORT.md`; numbers and the probes that
took them: `~/Projects/scan-audit/PRO-MEASUREMENTS.md`.
- **Measured first** (d4f107558b, four `#[ignore]`d probes, `SOLIDCRAFT_SCANS=<corpus>`): the
  stack's 252.3 against 248.5 is gone since the axis was held to the scan, but eight of the rim's
  33 slabs stood 0.45 to 11.8 mm past the scan locally; the block's 2 mm is Extrude It 4 filling a
  step in the scan, read at the default 0.1 mm; on the helmet the kernel refused no trim in 45
  clicks: every refusal was the fork's own "outline crosses itself once thinned".
  **Test:** `cargo test -p solidcraft-engine --lib the_rims_stack_slab_by_slab_against_the_scan -- --ignored --nocapture`
- **No silent fallbacks** (58b27f9ede): Revolve It replies `wheel` (the spoke sectioned, each
  section refused and why, the windows judged as a step) and `fallbacks`, and says when it built
  the barrel alone; Fit Surface names the outline it trimmed along and each one refused; Wrap Scan
  replies `checks` (the kernel's validity check; self-intersection `unknown`).
  **Test:** `cargo test -p solidcraft-engine --lib revolve_it_names_the_spoke_it_sectioned_and_says_when_it_builds_the_barrel_alone`
- **#6** (d49d896826): `scan.cut_back_it` cuts the body back to a flat face of the scan it stands
  over; Reconstruct the Rest runs it last on a piece inside the body. The corpus block's 2 mm is
  gone. Open: a slab under five tolerances is still no piece.
  **Test:** `cargo test -p solidcraft-engine --lib reconstruct_rest_cuts_a_slab_the_scan_does_not_have_back_to_its_face`
- **`chain.rs`** (dd3055efda): an arc must bend 1.5 tolerances, be sampled closely enough to show
  it, and stay under 50 chords of radius. `an_stl_section_is_fitted…` passes and left
  `tests/KNOWN_FAILING_TESTS` with two more; the 48-gon's 6.9933 and the moved component still fail.
  **Test:** `cargo test -p solidcraft-scan --lib chain::`
- **Stack It** (09ad7595c7): a slab is held to the scan's own loops in its lowest and highest
  slices; past them it is not tapered, or built a step a slice. Rim `rim-whole`: 52.5 → 56.2 %,
  slabs past the scan 8 → 4 (slab 13 still 7.1 mm). `now` in `tests/scan-jobs.toml` not re-recorded.
  **Test:** `cargo test -p solidcraft-scan --lib stack::`
- **#5** (1081ad75d2): every spoke's section is turned and measured, the best kept. Rim
  `rim-revolve`: 61.9 → 62.9 % (target 0.70 still short: spokes and lips).
  **Test:** `cargo test -p solidcraft-engine --lib revolve_it_keeps_the_spoke_whose_section_the_scan_lies_closest_to`
- **#11** (45b5527e52): the trim's outline is thinned closer where thinning makes it cross; helmet
  first-try trims 19 → 24 of 45. The other 19 need another outline, not the kernel's probe.
- **For the Air:** `crates/ui-egui/src/scan_workspace.rs` got one line (`scan.cut_back_it` in a
  test's list of built commands); the new command has a label in 8 locales
  (`assets/locales/pending/scan-cut-back-it.json`, unreviewed) and no button.
- **Not mine, failing at the branch point too and in no list:** `schemas_and_the_key_check_agree`
  (Reduce's `within`), `a_noisy_scans_chamfers_that_read_alike…`, and two heavy Scan to CAD tests
  (`…reports_no_losses…`, `…rebuilds_the_known_designs_where_the_part_is`: fillet 0.79 mm off).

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

### Ranks 17–36: hidden state and surprises (code audit, 2026-12-01)

Two read-only passes over the code (clean and place, fit and reconstruct, surfaces and flat
tools, the check stage, the Scan tab's UI), the first pass's claims then checked by a third read
that tried to refute them. Nothing was run: each row's **Test:** is the test to write first. A
person leaving sure of a wrong model ranks first. "Decide" rows change a default and wait for the user.

**Trust: the model looks right and is not**

| # | Finding | Who | Size | Done when |
|---|---|---|---|---|
| 17 | **Verdict "done" where Deviation fails.** `judge` needs 90 % (machined) within both ways (`crates/scan/src/verdict.rs:88-148`); Deviation needs 95 % and ≤ 0.1 % far off (`scan.rs:1210-1213`). `met` is set before the `unseen` issue is added | Pro | S | Verdict also needs Deviation's `passes`; an unseen share above the gap blocks `met`. **Test:** a model missing a boss on 8 % of the scan: Deviation fails, Verdict not met |
| 18 | **Deviation and Verdict judge at different tolerances.** The button measures at 3 × noise when none is kept (`ui-egui/src/scan_deviation.rs:87`); Verdict at the kept one or 0.1 mm | Air | S | Both read one tolerance, and the legend says where it came from (kept, from noise, default) |
| 19 | **A missing feature reads as unpainted, not red.** Points past 4 × limit are NaN (`scan/src/deviation.rs:41`), painted the plain scan colour (`scan_paint.rs:77`), out of the legend, the rms and "within %" | Air | S | NaN painted as "too far" (theme token) with a legend row and its share; "within %" counts them as out. **Test:** UI test, a box scan against a model short of one end *Done 2026-12-01 (Air): own colour (`analysis.deviation_unmeasured`), a key row with its share, counted out of "within". **Test:** `cargo test -p solidcraft-ui-egui --lib a_part_too_far_to_measure_is_painted_keyed_and_counted_out`* |
| 20 | **Neither card names what was compared.** Map legend and verdict card print no scan or model name; the model is "the one shown solid", so hiding a body changes a fresh reading | Air | S | Both print `scan → model` *Done 2026-12-01 (Air) for the map's key and the verdict card, which also says "and N more" for what it leaves out. **Test:** `cargo test -p solidcraft-ui-egui --lib scan_deviation::`* |
| 21 | **Scan to CAD swaps the features for a wrap unseen.** `scan_reconstruct_rest.rs:417-444` deletes the route's features when the wrap holds 2 % more; `second_try` is not shown anywhere in ui-egui and cannot be turned off from the dialog (the hint still says "builds the model as features"). Also left in SCAN-PLAN's 12-01 midday status | Air (card, tick box); **decide**: swap, or keep both and hide the worse | S | The verdict card says which was kept and why; the dialog has the tick box *Decided by the user 2026-12-01 as proposed; done (Air).* Both kept, the one holding less hidden; Scan to CAD's dialog has Try a wrap too and says after OK what it cleaned and which body is shown. *Changed by the user 2026-12-10 (RE-UX round 1): a model the route built is always shown; the scan is wrapped only when nothing was built or `want: exact` is asked, and `next` points to it.* **Test:** `cargo test -p solidcraft-engine --lib scan_to_cad_keeps_the_model_it_built` |
| 22 | **An "ignore" region stops being ignored** once the triangles change (`engine/src/cmd/scan_plan.rs:700`: `continue` on a count mismatch) | Pro | S | Verdict issue "region X no longer fits the scan: mark it again" |
| 23 | **"Nothing is unseen" when it cannot be worked out** (`ui-egui/src/scan_unseen.rs:59`; `Source::Changed` → `None`) | Air | S | Separate message: "cannot tell after scaling or cleaning in place" *Done 2026-12-01 (Air). **Test:** `cargo test -p solidcraft-ui-egui --lib the_button_paints_a_filled_hole_and_takes_it_away`* |
| 24 | **Inspection checks re-read their nominal** from the model each time (`inspection_plan.rs:151`): Ø6 becomes Ø8 after an edit, the old ± kept | Pro | M | Nominal stored at add; a changed model flags the check "nominal was Ø6, model now Ø8" |

**Hidden state: what a click acts on**

| # | Finding | Who | Size | Done when |
|---|---|---|---|---|
| 25 | **The scan selection outlives everything.** Esc's `select.clear` leaves `scan_selection` (`engine/src/lib.rs:2286`); it then scopes Find Symmetry (`scan.rs:699`), Split with no cutter, the Area row of five dialogs, and which scan every tool targets | Air | S | Esc with nothing else open clears it; the status line shows "N triangles selected on X · Esc clears" while one exists. **Test:** UI scenario, brush, Esc, Find Symmetry reads the whole scan *Done 2026-12-15 (Air, 2915787b64 + fixes, branch `air-ui-25-38`): Esc with nothing else open clears the scan selection with the ordinary one (`scan_selection::clear`); while one exists a sticky status line says "N triangles selected on X · Esc clears" and goes with it (another message takes its place and gives it back; closed by hand it stays closed for that selection). The cloud (point) selection is not cleared. **Test:** `cargo test -p solidcraft-ui-egui --lib esc_clears_the_scan_selection_and_find_symmetry_reads_the_whole_scan`* |
| 26 | **Five click modes stack and ignore Esc** (Remove Markers, Length on Scan, Radius, Pin Deviation, Add Check: thread-locals, `viewport.rs:10026-10066`; one click fires all armed) and stay armed in other workspaces | Air | S | Arming one ends the others; Esc, another tool and leaving the workspace end them. **Test:** arm two, one click adds one thing *Done 2026-12-01 (Air): `sketch_tools::CLICK_MODES`. **Test:** `cargo test -p solidcraft-ui-egui --lib one_click_tool_at_a_time_and_each_way_out_ends_it`* |
| 27 | **Another tool discards the open dialog's work** (Edit Surface drags, Curve on Scan points, Align by Points pairs; `lib.rs:3615`) and cancels a running OK (`:3458`) | Air; **decide** | M | A dialog with work asks "Keep, Discard, Back"; a running OK is not cancelled by a tool click *Decided by the user 2026-12-01 as proposed; done (Air).* The dialog asks Discard / Back; a Scan tool's OK still computing is not cancelled by a tool click. **Test:** `cargo test -p solidcraft-ui-egui --lib another_tool_asks_before_the_points_are_thrown_away` |
| 28 | **A dialog's Tolerance row rewrites the scan's tolerance** on OK, even untouched when it started from noise (`scan_fidelity.rs:182-189`): later fits, Wrap, Verdict follow | Air; **decide** | S | Untouched never keeps; a typed one keeps only with a "Keep for this scan" tick *Decided by the user 2026-12-01 as proposed; done (Air).* Keep for this scan tick, shown once the value differs. **Test:** `cargo test -p solidcraft-ui-egui --lib dialogs_scan_patches::` |
| 29 | **Renaming a scan drops its tolerance, plan and kept selections** (`doc/src/document.rs:5690` `rename_body_keys`) | Air (doc, small) | S | Rename carries all three. **Test:** doc unit test *Done 2026-12-01 (Air). **Test:** `cargo test -p solidcraft-doc --lib a_renamed_scan_keeps_its_tolerance_plan_and_selections`* |
| 30 | **Wrap Scan and Furring Strips run on the click with no dialog**, on the window thread (not in `deferred.rs`'s list); Wrap's `capped`, `tunnels_closed`, `warning` never shown; Furring's strips are mesh bodies, so later tools refuse "N scans" | Air (run beside the window, reply shown); Pro (Furring bodies not counted as scans) | S | Both beside the window with progress; their warnings on the status line |
| 31 | **Survey's Mesh Units step does nothing**: `dialogs_scan_survey.rs:132` starts the id without its params, `mesh.units {}` is refused | Air | S | The step runs with its params. **Test:** UI test, tiny scan, the step scales it *Done 2026-12-01 (Air): the step is two buttons, Metres and Inches. **Test:** `cargo test -p solidcraft-ui-egui --lib the_units_step_scales_a_tiny_scan`* |

**Engine results that change what was made earlier**

| # | Finding | Who | Size | Done when |
|---|---|---|---|---|
| 32 | **A scan Move bakes into earlier sketches and planes** (`scan_made_from.rs:198-217`) with no inverse: delete, suppress or roll back the Move and they stay moved; only undo restores | Pro; **decide** (carry them in the Move feature as bodies are) | M | Deleting the Move returns them. **Test:** stand, section, delete the Move, the section is back *Decided by the user 2026-12-01 as proposed; done (Air).* `Document::scan_placed` records what each scan Move placed; delete and suppress put it back, lifting the suppression places it again. Rolling the timeline back before the Move still does not. **Test:** `cargo test -p solidcraft-engine --lib what_a_scans_move_placed_goes_back_when_the_move_does` |
| 33 | **Refit to Scan after a Move lands off the scan**: the recipe's points stay pre-Move, the fit is written without `unmoved` (`scan_refit.rs:177-184`); and with Drop hand edits a multi-face surface keeps one face (`:50-60`, `:181`) | Pro | M | Refit un-moves the recipe and the fit; a multi-face network refuses discard. **Test:** free form, stand on base, refit: rms unchanged |
| 34 | **Unasked value changes in Reconstruct**: a plain hole at a tap-drill size is threaded (`hole_form.rs:256`, `unwrap_or(true)`), Fillet It rounds to 0.5 mm (`scan_fillet.rs:22`), Cut It snaps axes and makes near-through holes through; one-click Scan to CAD shows none | Pro; **decide** (plain by default, measured kept, rounded offered) | S | Replies carry `measured` beside each changed value; Scan to CAD's card lists them *Decided by the user 2026-12-01 as proposed; done (Air).* Hole It drills plain by default (`thread: true` taps); Fillet It fillets at the measured radius (0.01 mm, chains within 3 % as one) and replies `suggested`. Seen at once: the block test's R 2 rounds read **1.84** (the scan reads rounds small), so the measured value is now the one built and 2.0 only offered; worth a look at Fillet from Scan's measure. Cut It's snapping not changed. **Test:** `cargo test -p solidcraft-engine --lib rounds_across_a_prism_are_filleted_back` |
| 35 | **Second runs stack**: Revolve It, Cut It, Hole It, Wrap add `Cut It 1.2`, `Wrap2`, a second revolve; to_cad takes back only `worse` (`scan_reconstruct_rest.rs:368`), not `same` | Pro | S | A step whose verdict is `same` is taken back; Wrap Scan says "Wrap1 is already this scan's wrap" |
| 36 | **Small ones**: Roll onto Scan forgets `grow` (`scan_flatten.rs:36`); Remesh offset/shell and Combine replace the scan (**decide**: a new body); Split after any clean refused as "clean it before that" (`scan_clean.rs:71`); Export Drawings writes 7–8 files for one name (`scan_panel_export.rs:345`); Slice Surface with nothing picked takes the newest non-mesh body, a solid too (`scan_slice.rs:64`); Reduce `within` returns a result past its distance after four tries with no word (uncommitted, `reduce.rs:123-141`) | Pro, Air for export's file list | S each | Each with its own test *Remesh offset and shell decided and done (Air): a body of its own (`<scan> Offset`, `<scan> Shell`, the step's `into`), still following its parameter; the scan left as it is. Combine unchanged. The new body is a mesh, so a later scan command with no scan named or selected refuses "2 scans" (as Furring's strips do, rank 30). **Test:** `cargo test -p solidcraft-engine --lib a_scan_is_offset_by_a_parameter`* |

Not changed: the Scan tab's 82 tools and their near-duplicate names (9 "Align…", 7 cuts and sections,
8 surface makers). The usability test (SCAN-USABILITY-TEST.md) comes before any renaming; only the
ribbon's "Align Scans" for `scan.register` beside the id `scan.align_scans` is worth fixing now.

### Ranks 37–38: mesh clean-up held to a tolerance (Air, 2026-12-01)

Done on the Air: Reduce Mesh to a tolerance (7f1bee63f9: the surface held within a distance of
the scan, measured both ways, the farthest said) and Tidy Rim (`scan.tidy_rim`: loose triangles
and rows off the open edges, the rim evened out within a distance).

| # | Finding | Who | Size | Done when |
|---|---|---|---|---|
| 37 | **Reducing is one thread**: a held reduction asks the scan's tree at every collapse tried, minutes at 10 M triangles (Wrap's rank-14 timeouts; now Reduce Mesh's tolerance too). Reduce blocks of the scan side by side with their seam points held, then one pass over the seams; skip the tree when the quadric alone is over the budget. Changes which triangles are kept, so Wrap's recorded results may move: `reduce.rs` is the Pro's | Pro | L | A 10 M-triangle tolerance reduce and the pump's Wrap at least 4× faster, within tolerance as measured; Wrap's patch counts and deviations within tolerance of today's |
| 38 | **Quick Align's 90° turns**: a laid scan that is the wrong way round has no quick fix but Move | Air | S | Turn buttons (±90° about X, Y, Z) in Quick Align's dialog, each one Move; scenario test *Done 2026-12-15 (Air, 2915787b64 + fixes, branch `air-ui-25-38`) as decided (3. **Rank 38**): `scan.turn {body?, about: x\|y\|z, quarters?}` turns about the middle of the scan's box by an exact matrix through `solid.move`, then sets its lowest point on Z = 0. Turn Scan is a Close-only panel (−90° / +90° / 180° per axis, each one Move), a tool in ALIGN, and opens after Align to Own Axes and Stand on Base started from the window; a command opens nothing. **Test:** `cargo test -p solidcraft-engine --lib scan_turn_by_quarters_is_exact`; `cargo test -p solidcraft-ui-egui --lib turn_scan_opens`* |

**Test:** `cargo test -p solidcraft-scan --lib -- reduce:: rim::`; `cargo test -p solidcraft-engine --lib -- reduce_to_a_tolerance tidy_rim_takes`

Already in hand outside this list: Stack It's lip on the rim and Find All's stage profile (Pro);
the viewport frame rate on the Air, supersampling and mesh LOD (Air).

### Ranks 39–46: faster with the same results (code read on the Air, 2026-12-02)

Research only, nothing built or timed: SCAN-RESEARCH.md, "Speed with the same results". Every
row but 39 and the last half of 41 must give the same reply or mesh bit for bit, held by an
equality test before and after; 39 makes the wrap closer to the scan. Owners are proposals.

| # | Finding | Who | Size | Done when |
|---|---|---|---|---|
| 39 | **The own scan's Wrap falls to the unheld reduction** (the held one sticks at 30,665 patches at any budget), whose slivers the drawing check then meshes for 15 minutes and 27 GB. Count the collapses each budget-free rule refuses; let that rule go within the budget; with no held try under the cap, keep the tightest held try | Pro | M | The own scan's Wrap inside 600 s and 8 GB, p99 within a few tolerances (53 mm now); the pump and the rim as now *Done 2026-12-02 (from the Air, run on the Pro; `reduce.rs`, `wrap_scan.rs`): the cause is the scan's 1,219 holes, each keeping a ring of triangles whatever the budget (a floor near 30,700 patches; no rule to loosen). The tries stop when the count does (4 reductions, not 14) and the held try is kept over the cap. The own scan's Wrap, release CLI, the Pro under another job's load: 1,497 → **379 s**, 27.3 → 21.8 GB, within 0.1 mm 30.9 → **40.1 %**, p99 52.9 → **12.7 mm**, max 109.7 → 61.9 mm, 29,769 patches. The pump's Wrap the same to the last digit (11,806 patches, 57.04 %, p99 2.83). Filling the small holes first was tried and taken out (SCAN-RESEARCH.md). Left: the reply's warning still says the most patches bounded a wrap that is over them; the memory is the drawing check's (rank 41, in hand on the Pro's `wrap-speed`). **Test:** `cargo test -p solidcraft-scan --lib a_scan_of_many_holes_keeps_its_held_reduction_over_the_cap`; the refusals by rule: `SOLIDCRAFT_WRAP_STL=… SOLIDCRAFT_WRAP_REFUSED=100000 cargo test -p solidcraft-scan --lib wrap_reduction_times -- --ignored --nocapture`* |
| 40 | **The held reduction, same mesh, faster**: verdicts on threads taken in the heap's order; a witness triangle for `reaches`; the rules that need no tree first; the tree's query without an allocation, double box distances or 64-byte nodes. Before rank 37's blocks, and may make them unneeded. Rank 37's "skip the tree when the quadric is over the budget" is not exact: dropped | Pro | L | `Reduced` equal before and after on a fixed scan; `wrap_reduction_times` and the pump's Wrap at least 4× faster |
| 41 | **Wrap builds the same things twice**: the scan's tree (`wrap_scan.rs:2089-2090`), the patch grids' tree three times a round, tries that go on after the count stops moving, a drawing check that holds the whole mesh to say yes or no. Then (mesh may move, budgets held): later rounds from one tight first reduction | Pro | M | The same wraps; the pump's peak under 15 GB; a reductions-per-wrap count in the reply's timings |
| 42 | **Scan to CAD measures the same model against the same scan four or five times** (`scan_reconstruct_rest.rs:114`, `:429`, `:447`, `:459`/`:499`), and each build step samples the body before and after though the before is the last step's after (`scan_step_fit.rs:24`) | Pro | M | A test counts the verdicts in `to_cad`; replies equal; the rim's Scan to CAD timed before and after |
| 43 | **Stack It welds the whole scan for every section** (`section.rs:126`) and cuts up to 240 slices one after another (`stack.rs:274`) | Pro | S–M | Weld once (`section_welded`), slices on `par::map`; `Stack` equal on the rim; Stack It's 123 s down |
| 44 | **Find All's set-up is one thread** (`segment.rs:180`, `:400`, `:817`, `:1198-1200`; `smoothed` clones `across` up to 64 times) | Pro | M | Find All's reply identical; the spans "read: set up" and "read: seed order" before and after |
| 45 | **The drag onto the scan refits 2,500 points on one thread every frame** (`surface_edit.rs:222-318`): 56.7 ms against a 50 ms budget | Air | S | The feet on `par::map`, control points equal to the serial ones; the onto-the-scan drag in the 50 ms budget test *Done 2026-12-02 (Air; `crates/scan/src/surface_edit.rs`, `dialogs_scan_surface.rs`): the drag onto the scan 56.7 → **27.8 ms** median (27.1–56.4), the free drag 18.1 ms; the feet of points no free control point reaches and `basis` on fixed arrays not done (not needed for the budget). **Test:** `cargo test -p solidcraft-scan --lib a_refit_is_the_same_on_one_thread_as_on_many`; `cargo test -p solidcraft-ui-egui --lib an_edit_surface_drag_stays_within_its_budget`* |
| 46 | **Wrap and Furring still hold the window** (rank 30's other half) and say nothing while they work | Air (the move), Pro (stages and cancel in `reduce.rs`, `wrap_scan.rs`) | M | Both in `computed_whole` (`deferred.rs:176-205`), a stage per round and per reduction, Cancel ends a reduction; a test as in `apply_off_thread_tests.rs` *The Air's half done 2026-12-02 (`deferred.rs`, `scan_workspace.rs`): both in `computed_whole`, so their row in the operations panel and its Cancel come with it. Left for the Pro: the stages and the cancel poll inside a reduction (a cancelled Wrap runs on unseen to its next check, which it has none of yet). **Test:** `cargo test -p solidcraft-ui-egui --lib wrap_and_furring_are_computed_beside_the_window`* |

Suggested order: 39, 40, 42–43, 45, then 41, 44, 46.

### Wheel route and (u, v) trims, proved by tests (Pro, branch `wheel-trim-tests`, 2026-12-03)

Decides the size of #5 (the rim) and #11 (the trim). Q1: does the kernel build drafted and lofted
pocket cuts on a wheel body, patterned round the axis (v0.54.0, noisy loops, rounds)? Q2: can a
trimmed face be built from loops in the surface's own (u, v)? Report:
`~/Projects/scan-audit/WHEEL-TRIM-REPORT.md`.

| Part | Who | Files | Status |
|---|---|---|---|
| A: wheel cases | Pro | `crates/engine/src/cmd/wheel_cases_tests.rs` (new), `crates/engine/src/cmd/mod.rs` (one line), `.config/nextest.toml`; corpus `cov-wheel-*` | done 2026-12-03: 8 cases pass (blind pocket and its round analytic to 7 digits, every pattern exact); the noisy-loops case misses 0.2 mm (0.32 worst, 99.94 % within); 9 cases in solidcore's corpus. **Test:** `cargo test -p solidcraft-engine --lib wheel_cases_tests::` |
| B: `sheet_from_trimmed_surface`, `trim_in_uv` | Pro | `crates/kernel/src/trimmed_sheet.rs`, `trimmed_sheet_tests.rs`, `crates/kernel/src/lib.rs`; `crates/engine/src/cmd/scan.rs`, `scan_fit_face.rs`, `scan_surface.rs`, `scan_tests.rs`, `schema/scan.rs` | done 2026-12-04: the entry (11 tests); `scan.fit_surface {trim, trim_in_uv}` off by default: dome 1,251.05 of 1,252.46 mm² (outline route 1,265.34); helmet 43 of 43 fitted clicks trimmed either way, 32 s against 48 s. The record's tolerance is 2.001 × the gap measured (the kernel's check holds an edge within half its record tolerance): no gap refusals left (were 6); dome 1,253.09. **Test:** `cargo test -p solidcraft-kernel --lib trimmed_sheet::`; `cargo test -p solidcraft-engine --lib fit_surface_trims_in_the_surfaces_own_uv` |
| Fixes (2026-12-04): mesher, noisy loops, Section | Pro | `solidcore/crates/solidcore/src/nurbs/knots.rs`, `nurbs_crv.rs`; `crates/engine/src/cmd/wheel_cases_tests.rs`; `crates/scan/src/section.rs`, `crates/scan/Cargo.toml` | done: an unclamped pcurve meshes (the basis at a domain end, clamped knots only); Section closes a loop a scan's missing or folded triangles break (8–9 pieces → 1) and its walk goes straight through an edge three triangles share (the wheel scan's 40 sections all close; **`cargo xtask scan-jobs` not re-run on it**); noisy loops 0.32 → 0.129 mm, asserted at 0.2. **Test:** `cargo test -p solidcraft-scan --lib section::`; `cargo test -p solidcraft-kernel --lib trimmed_sheet::`; `cargo test -p solidcraft-engine --lib wheel_cases_tests::` |

No hot file is touched.

### A cast part as features, not slabs (Pro, branch `bracket-features`, 2026-12-07)

Found by looking at `bracket-editable`'s model close up: it met its numbers as 23 slabs, 11 of them
steps 0.4 mm apart standing in for rounds, every loop sketched again in each slab (49 timeline
steps, 1,618 faces). Find All reads 31 % of this casting as shapes and no prism, so Stack It builds
it, and Stack It cut a slab wherever any loop changed.

| Part | Files | Status |
|---|---|---|
| The reading: each loop of the slices followed for as long as it lasts (a track), its middle in a line (draft), its ends as rounds, a circle in no line as a turned profile, ends on the scan's flats | `crates/scan/src/tracks.rs` (new), `crates/scan/src/lib.rs` | done: the bracket reads as 19 loops holding 96 % of its slices. **Test:** `cargo test -p solidcraft-scan --lib tracks::` |
| The build: one sketch and one extrude (both ways from its middle, tapered), cut or revolve for each track; the rounds filleted, each kept where the kernel builds it; `features: false` for slabs | `crates/engine/src/cmd/scan_reconstruct_tracks.rs` (new), `scan_reconstruct_shapes.rs`, `scan_reconstruct.rs`, `schema/scan_reconstruct.rs` | done: 19 features, 17 of 18 edge loops filleted, 278 faces. **Test:** `cargo test -p solidcraft-engine --lib -- stack_it scan_to_cad reconstruct_the_rest` |

`bracket-editable` by its loops: scan within 87.8 %, model within 84.0 % (as slabs 91.1 and 88.4 %).
Short of 90 by what a constant fillet and a straight wall cannot hold: the cast lettering, the
ribs' run-outs into the boss (580 mm²), the wide blend round the boss's foot.

**Open:** a rib whose top slopes (the run-outs); a blend whose radius changes round a loop; whether
`bracket-editable`'s recorded numbers move down to these (the user's decision: the target stays 0.9).

Status of the rows above, 2026-12-05 to 12-07 (`scan-gaps` at 933ed961d2): ranks 6, 18 and 35
built; Stack It's guards, steps and slab ends at the judged tolerance; the wheel's windows follow
their wall and its barrel comes from between the spokes (`rim-revolve` 68.2 %); ranks 22, 24 and 33
built on `left-correctness`, picked onto `left-fixes`, not merged. The newest
`~/Projects/scan-audit/RESEARCH-*.md` holds what is open.

### What is open, and the order (2026-12-08, `scan-gaps` at 77d6b4e24c)

Read from the commits and `tests/scan-jobs.toml`, not run again. Ranks 22, 24 and 33 are merged.
The rule for every row (the user, 2026-12-07): build the ideal feature, keep it only where it fits
the scan, report the part's own deviation apart from the model's; a target is never lowered and
never met by steps.

| Job | Target | Now | Left |
|---|---|---|---|
| `rim-whole` | 0.9 | 0.8125 | the spokes' inner ends at the hub (about 3 points), the spokes' roots into the barrel, the barrel's lips; `~/Projects/scan-audit/RESEARCH-2026-12-07-rim-to-90.md` |
| `bracket-editable` | 0.9 / 0.9, at most 400 faces | 0.8782 / 0.8403, 278 | cast lettering, the ribs' run-outs, the blend round the boss's foot |

Every other job meets its target. Only these two parts drive the builders.

Order (the user's "go ahead", 2026-12-08):

1. **The verdict tells "model wrong" from "part deviates".** Built 2026-12-08 (branch
   `verdict-form`): `scan.verdict`'s `form`, and `scan.deviation {form: true}`. Each scan point is
   read against the model face nearest it and the least-squares plane, cylinder, cone, sphere or
   torus of that face's kind on the scan. A reading only: the verdict is judged as before.
   Files: `crates/scan/src/form.rs` (new), `deviation.rs`; `crates/engine/src/cmd/scan_form.rs`
   (new), `scan.rs`, `scan_plan.rs`, `schema/scan.rs`, `schema/scan_plan.rs`.
   **Test:** `cargo test -p solidcraft-scan --lib form::`;
   `cargo test -p solidcraft-engine --lib the_verdict_tells`

   | Share of the scan | `rim-whole` | `bracket-editable` |
   |---|---|---|
   | within 0.2 mm | 0.812 | 0.878 |
   | `model_off`: a face of that kind placed or sized otherwise holds it | 0.060 | 0.083 |
   | `shape_off`: beyond even the best such face, within 0.6 mm | 0.022 | 0.035 |
   | `shape_far_off`: farther (a feature the model lacks) | 0.032 | 0.003 |
   | `extent_off`: on the face's own surface past its edge | 0.003 | 0.001 |
   | `unread`: on a face with no such shape | 0.031 | 0.000 |
   | `unmatched`: too far to measure | 0.040 | 0.000 |

   Scripts and replies: `/Volumes/ProFixesBuild/runs/form/`. The bracket's worst: a cone 36.5°
   in the model, 40.0° on the scan; a cylinder of radius 30.05, 29.91 on the scan. The rim's: its
   rounds (tori) up to 0.7 mm off. A torus has many freedoms: "another torus holds it" says less
   than it does of a cylinder. Not built: the verdict counting `shape_off` apart from the model's
   share (it only reads it); a best shape for revolved and swept faces (`unread`).
   **What the bracket's faces said (2026-12-08, branch `face-refit`):** Stack It read a draft on
   17 of its 19 loops (1.1° to 5.1°) and built every one square. Seven lean less than the
   tolerance end to end. For the other ten the kernel refused the tapered extrude ("tapered
   profiles where an arc meets another edge at a corner", upstream #831: an arc must meet its
   neighbours tangent to 1e-6) and the builder went on square without a word.
   - Said now: Stack It's note names each drafted loop built square, and why.
   - `chain`: a round beside a straight side is fitted as a circle touching it (both sides for a
     round between two), kept where its points stay within the tolerance. Files:
     `crates/scan/src/chain.rs`. **Test:** `cargo test -p solidcraft-scan --lib chain::`
   - A loop the kernel will not taper is extruded square and its walls leant by a Draft feature
     about its sketch plane, the way the scan lies nearer, kept only where nearer than square.
     Files: `crates/engine/src/cmd/scan_reconstruct_tracks.rs`. Four of the ten are drafted so.
   - `bracket-editable`: 0.8782 / 0.8403 to **0.8846 / 0.8491**, 274 faces, 238 s (155 s);
     `rim-whole` 0.8135. Every other job as recorded (`cargo xtask scan-jobs`, 22 met, 3 short).
   - **The six loops still square** (Outlines 1 and 4, Pockets 12, 13, 17, 18): the kernel's
     Draft refuses each ("the offset is refused at face N: how far its neighbours extend to meet
     it has no certified bound"; face 11 for four pockets, likely their side along the turned
     boss). Stack It's note now gives this reason loop by loop. Leaning only the walls the kernel
     leans alone was tried and dropped: three more loops leant on 2 or 3 walls of 7 to 10, and the
     bracket held less (0.8838 / 0.8467, 288 s). The lasting fix is the kernel's: a tapered
     profile through an arc's corner (#831), and Draft's refusal above.
   - **2026-12-09, the taper's cause confirmed and an interim built.** As
     `reports/Scan to CAD open work fixes.md` reads it, the refusal is not a limit on arcs at
     corners: a D profile extrudes tapered one way from its sketch and is refused only with
     `distance2` (`solid.extrude` run both ways on the Pro). Until the kernel tapers both ways at
     once (the report's step 3a), Stack It builds a refused loop as two tapered extrudes from
     the one sketch, up and down; the Draft fallback stays behind it. All ten refused loops
     build drafted, all 18 edge loops are filleted: `bracket-editable` **0.8909 / 0.8574**, 277
     faces, 143 s (238 s). `cargo xtask scan-jobs`: 24 met, 3 short, 0 worse; 352 scan and
     inspection tests pass, the known blade test fails. The draft was worth 0.6 and 0.8 points:
     the bracket is still short, on its model side most. **Test:**
     `cargo test -p solidcraft-engine --lib stack_it_builds_a_drafted_loop_whose_arc_meets` (the kernel tapers the loop itself since 2026-12-09, below)
   - **2026-12-09, the model side by face and cause (the report's step 1, first reading).**
     `form.model` in `scan.verdict` and `scan.deviation {form: true}`: the model's surface as
     shares that add up to 1 (`within`, `near_off` the scan beyond the tolerance and within
     `far`, `far_off` farther but within reach, `no_scan` none within reach, `unchecked` past
     the open rim), the features whose faces hold what is off, and the worst faces. The same
     places and distances as `model_within`. Files: `crates/scan/src/deviation.rs`;
     `crates/engine/src/cmd/scan_form.rs`, `scan.rs`, `schema/scan.rs`. **Test:**
     `cargo test -p solidcraft-scan --lib the_model_side`;
     `cargo test -p solidcraft-engine --lib the_verdict_tells`

     | Model side | `bracket-editable` | `rim-whole` |
     |---|---|---|
     | within | 0.857 | 0.809 |
     | near_off | 0.116 | 0.081 |
     | far_off | 0.027 | 0.071 |
     | no_scan | 0.000 | 0.040 |

     The bracket, by feature: Stack Turned 5 (the boss) 0.046 on six faces, Outline 3 0.025
     (one plane of 409 mm² up to 0.8 mm off), Outline 4 0.011, Outline 1 0.008, Outline 2 0.007,
     each drafted pocket 0.003 to 0.005. The rim: Barrel 0.090, Revolve It (hub and web) 0.052,
     the five spokes 0.009 each, Hub Hole 1 0.008; one barrel torus has 14,100 mm² with no scan
     within reach, up to 14 mm off. `cargo xtask scan-jobs`: 24 met, 3 short, 0 worse, the times
     as before. Not built of step 1: per-face statistics and `weak`; the relief `detail` class.
   - **2026-12-09, a turned profile fitted again to the whole part (the report's step 3b, a
     first stage).** `chain::refit`: an outline as its joints and each arc's bow, settled
     together by least squares on every scan point beside it (Gauss-Newton), so its pieces meet
     whatever they come to; kept only where it holds more of the points, leaves the outline
     nowhere by more than its points were looked for, and turns no piece round. `turned_fit`
     folds the scan about the axis and keeps what goes round over half the turn (a spoke, a rib
     or a pocket's wall does not). Used by Stack It's turned tracks and by
     `scan.section_sketch {axis}` (its reply's `refit` says what it did, or why not). Files:
     `crates/scan/src/chain.rs`, `turned_fit.rs` (new); `crates/engine/src/cmd/scan_section.rs`,
     `scan_reconstruct_tracks.rs`, `schema/scan.rs`. **Test:**
     `cargo test -p solidcraft-scan --lib -- chain:: turned_fit::`
     - `bracket-editable` 0.8933 / 0.8582 (0.8909 / 0.8574): the boss's profile, 27,784 of
       48,138 points within the tolerance (24,203), moved at most 0.35 mm. `rim-whole` 0.8151
       (0.8135): the hub's, 16,050 of 16,854 (14,812), and three of the spliced profiles.
       `cargo xtask scan-jobs`: 24 met, 3 short, 0 worse.
     - **The barrel is not fitted again:** it would leave its outline by 0.71 mm, past the
       0.6 its points are looked for within, and the refusal says where. Looked at on
       2026-12-09: 35 of its 37 pieces move under 0.3 mm; the two that ask for 0.71 are the
       front lip's tip, a round of r 2.45 at [z -64.1, r 248.4] with 1,649 points, and the
       lip's end face beside it with none (it lies beyond the reach of the scan's own).
     - **Following it made the rim worse, and is not kept** (two stashes on the Pro,
       `git stash list` in `wrap-wt`). The move taken nine tenths of the reach and fitted
       again, up to four passes, each holding more of the folded points: 0.8091 / 0.7963; with
       smooth joints held smooth in the solve as well, 0.8112 / 0.7980 (0.8146 / 0.8119 as
       pushed).
     - **Why, as far as it is known.** A profile is now judged as the verdict judges, both ways,
       on all the scan beside it at the scan's tolerance (`turned_fit::judged`; said in the
       refit's words, it decides nothing). So judged, the barrel fitted again is worse: the
       scan on it 88.5 % for 88.7, it on the scan 91.8 % for 92.8. The fit was holding more of
       the all-round points at the cut's 0.1 mm and losing more at the scan's 0.2: the lip's
       0.71 mm is not a correction to make. As a gate the judgement was tried and not kept: with
       one pass the rim read 0.8146 / 0.8117 (0.02 points under, on the model's side); with
       four, 0.8156 / 0.8043, though the hub and a spliced profile were judged nearer both ways.
       The rim built on a profile moved that far is not nearer: its spokes and holes are built
       to meet the profile as cut (Hub Hole 1's off share rose from 0.007 to 0.012). **So a
       profile cannot be judged alone: what decides is the body built on it**, as
       `step_fit::sample` reads it for the other builders' steps.
     - Tried first and replaced: each piece fitted alone and the joints put where the fits
       meet. On the rim's 60 to 78 pieces a piece with no points ran 1.8 mm off with its
       neighbours' joints, and the rim built on it read 0.790 for 0.813.
     - Not built of 3b: the axis in the same solve; tangency held in the solve (rounds are
       tangent where the cut's fit made them so, and the solve may part them); pieces split or
       merged under the tolerance; the part's own out-of-round by height.
   - **2026-12-09, weak faces and detail (the rest of the report's step 1).** `form` gains
     `weak` (beyond the tolerance on a face with too little of the scan on it to settle a shape:
     fewer independent readings than the shape's freedoms and one, or a freedom unsure by more
     than half the tolerance, from the fit's covariance and the scan's noise) and `detail` (a
     small, low, flat-topped patch with a step all round on a face that otherwise fits:
     lettering, a mark), with `details`, `read_faces`, `weak_faces`, and on each misplaced face
     its scan area, readings, rms, noise and unsure. The verdict's note `detail_unbuilt` says
     it from 0.2 %; detail is judged as before (decision 2). Files: `crates/scan/src/form.rs`;
     `crates/engine/src/cmd/scan_form.rs`, `scan_plan.rs`, `schema/scan.rs`. **Test:**
     `cargo test -p solidcraft-scan --lib form::`;
     `cargo test -p solidcraft-engine --lib the_verdict_tells`

     | Share of the scan | `bracket-editable` | `rim-whole` |
     |---|---|---|
     | within | 0.893 | 0.815 |
     | `model_off` | 0.040 | 0.033 |
     | `shape_off` / `shape_far_off` | 0.023 / 0.003 | 0.009 / 0.012 |
     | `detail` (patches) | 0.004 (23) | 0.000 (12) |
     | `weak` (faces of those read) | 0.036 (128 of 268) | 0.059 (144 of 176) |
     | `unread` / `unmatched` | 0.000 / 0.000 | 0.031 / 0.040 |

     The bracket's lettering is 0.4 points at most (the largest patch 28 mm², 0.5 mm proud, on
     face 115): less than the report's guess of 0.3 to 1. Half the faces of each model and more
     are weak, so the earlier `model_off` (0.083 and 0.060) was partly slivers no shape can be
     read from. The detail rule's numbers (`DETAIL_*` in `form.rs`) and the weak rule's half
     tolerance are proposals, measured on these two parts only. Not built: which faces are weak
     and whether the rule is too strict on short arcs; the noise ceiling; `part_off` and
     `kind_off` (the report's step 7); the `Leant` result for Draft.
   - **2026-12-09, Stack It's switches one at a time (the report's step 2, measured only).**
     `SOLIDCRAFT_SCAN_OWN`, replies in `/Volumes/ProFixesBuild/runs/form/*.own-*.out.json`:

     | Switch | `bracket-editable` | `rim-whole` |
     |---|---|---|
     | as pushed | 0.8933 / 0.8582 | 0.8146 / 0.8119 |
     | `form` | the same | 0.8155 / 0.8127 |
     | `step` | 0.9008 / 0.8344 (165 s) | 0.8218 / 0.8195 (472 s for 349) |
     | `snap` | the same | the same |
     | all three | 0.9008 / 0.8344 | 0.8221 / 0.8125 |

     `step` is the one that moves anything: the rim gains 0.7 points both ways, the bracket
     passes 0.9 on the scan and loses 2.4 points of its model. Not switched: what the finer
     slices add to the bracket's model is not looked at yet. `form` and `snap` change next to
     nothing on these two parts.
   - **2026-12-09, `step` switched on (the report's step 2).** Stack It slices by the scan's
     triangles (half an edge; 0.14 mm on the bracket for 0.40, 0.4 on the rim for 0.75). Three
     things had to change first, each found by the switch making a job worse:
     - `tracks`: a wall's lean was read over three slices or more, however close. At 0.14 mm the
       round at the edge of the bracket's 1 mm layers read as drafts of 39° and 33°, and the
       boss's foot stood 0.2 mm off its flat (model side 0.8344 for 0.8582). The counts now mean
       slices no closer than twice the tolerance (`tracks::coarse`); a track's least length
       stays two slices as they are (held to the distance as well, the 6,300 mm² layer 1 mm
       thick was dropped: 0.765 / 0.665).
     - `budget`: the own step is no wider than Find All's, as the speck is not (an exact mesh's
       block was sliced every 7.5 mm, one loop).
     - Stack It's slabs are sliced as before (`scan_reconstruct_shapes.rs`): the rim's 240
       slabs were refused by the kernel's join. Joining them one at a time was tried and taken
       out: 45 minutes, and each refused join left a failed feature.
     - `bracket-editable` **0.9069 / 0.8633**, 353 faces, 184 s (the scan side meets 0.9; 25
       more loops are built, 0.3 mm tall: lettering and the pocket floors' rounds); `rim-whole`
       and `rim-revolve` **0.8224**; `rim-stacked` 0.6000 in 264 s. `cargo xtask scan-jobs`: 25
       met, 2 short, 0 worse. Files: `crates/scan/src/tracks.rs`, `budget.rs`;
       `crates/engine/src/cmd/scan_reconstruct.rs`, `scan_reconstruct_shapes.rs`. Not built: a
       test of its own for `coarse`; `form` and `snap` (they move nothing here); the other
       routes behind the same switches.
   - **2026-12-09, the weak rule corrected.** By each freedom's own variance every cone was
     weak (a drafted wall's apex lies metres away: the bracket's 47 cones, median 265 mm
     unsure). A face is weak now by the surface's own place where the scan is (the covariance
     carried onto the surface, as the report says), or too few readings. `weak_kinds` in the
     reply gives the weak faces by kind and reason. On `scan-gaps` as it stands:

     | Share of the scan | `bracket-editable` | `rim-whole` |
     |---|---|---|
     | `model_off` | 0.055 | 0.056 |
     | `shape_off` / `shape_far_off` | 0.033 / 0.003 | 0.018 / 0.026 |
     | `detail` (patches) | 0.001 (8) | 0.000 (33) |
     | `weak` (faces of those read) | 0.000 (70 of 334, all for too few readings) | 0.006 (82 of 205) |

     So weak faces are many and hold next to nothing; the table of the first rule above
     overstated them. The bracket's detail fell to 0.1 % in 8 patches: with the finer slices
     Stack It builds most of the lettering as loops.
   - **2026-12-09, the kernel tapers an arc at a corner (the report's step 3a).**
     `offset_segments` (`crates/kernel/src/build.rs`) carries an arc that meets a line or
     another arc at a corner round its own moved circle to where that crosses its moved
     neighbour (`carrier`, `crossings`, `arc_between`); an arc at a corner with a free curve
     is still refused. A quarter disc tapered from below its profile to above it has its exact
     volume to 1e-6. Stack It's ten D-shaped loops on the bracket are one tapered extrude each
     (the two-extrude and Draft fallbacks stay for what the kernel still refuses):
     `bracket-editable` 0.9069 / 0.8632, 352 faces: cleaner, not closer. **Test:**
     `cargo test -p solidcraft-kernel --lib tapered`;
     `cargo test -p solidcraft-engine --lib stack_it_builds_a_drafted_loop_whose_arc_meets`.
     Kernel lib: 1,661 pass, 6 fail as before the change (four blend and corner tests, a round
     round a boss's foot, the fan diagonals).
   - **2026-12-10, the boss read round and the thin loops gone (the 12-10 research, report 2,
     decisions 4 and 5).** A turned track's radii are read again on the scan that goes round
     the turn (`turned_fit::round_radii`: wall-facing points over half the turn, within ten
     tolerances), where a slice is short of that wall by more than half the tolerance: the
     bracket's boss has eight ribs round its foot that pulled each slice's middle off the axis,
     and its foot came out 25.1 to 25.7 for 26.2. Where that profile builds nothing the slices'
     stands. And a track less tall than twice the tolerance is no feature (`tracks::THIN_TRACK`):
     the 25 loops 0.2 to 0.4 mm tall that 0.14 mm slices made of pocket-floor rounds and
     lettering are gone. `bracket-editable` **0.9048 / 0.8677**, **218 faces** (0.9069 / 0.8632,
     353); the boss's far-off model share 1.4 % to 0.1 %. Thin loops alone gave 0.8990 / 0.8576.
     `cargo xtask scan-jobs`: 25 met, 2 short, 0 worse. Files: `crates/scan/src/turned_fit.rs`,
     `tracks.rs`; `crates/engine/src/cmd/scan_reconstruct_tracks.rs`. **Test:**
     `cargo test -p solidcraft-scan --lib -- a_boss_with_ribs a_layer_thinner`.
   - **2026-12-10, the stack levelled to the flats: measured, not kept.** `stack::levelled` (the
     area-weighted normal of the flats within 2.5° of the direction, kept within 1°; test
     `a_direction_is_levelled_to_the_flats_square_to_it`) turns the bracket's direction by about
     0.1°. Everything levelled: **0.9115 / 0.8212** (0.9048 / 0.8677): the caps gain 0.7 points of
     the scan, but the boss, revolved about the stack's direction, stands off its scan (far off
     0.1 % to 3.4 %). The turned track about the direction as first read, the rest levelled: the
     boss built nothing (0.8327 / 0.8757). So the levelling waits for a turned feature's own axis
     (report 1, B5: the axis in the solve); `levelled` is kept for it, used nowhere yet.
   - **2026-12-11, a turned track's axis through its own wall.** `turned_fit::own_centre`: the
     wall-facing scan within ten tolerances of the profile, one circle (Kåsa's, then again
     without what lies past the tolerance), in the plane square to the stack. The boss's axis
     had gone through its slices' loops' middles, pulled off by the eight ribs round its foot;
     about it the wall went round nowhere, and `round_radii` found it at few heights.
     `bracket-editable` **0.9224 / 0.8870**, 227 faces (0.9048 / 0.8677, 218). With the stack
     levelled as well: 0.9290 / 0.8630, Outline 4's plate face (under the ribs) far off: the
     levelling still waits, now for the ribs. `cargo xtask scan-jobs`: 25 met, 1 short, 1 better,
     0 worse. Files: `crates/scan/src/turned_fit.rs`; `crates/engine/src/cmd/scan_reconstruct_tracks.rs`.
     **Test:** `cargo test -p solidcraft-scan --lib a_boss_with_ribs`. Next of report 2: flats by
     place, an extruded outline fitted to all its wall, then `scan.fit_features`; the ribs
     (step 6) before the levelling.
   - **2026-12-11, "flats by place" looked at, not built.** Every track's ends printed on the
     bracket (`SC_DEBUG_FLATS`, a run only): the flats are at -11.79, -9.63, -8.38, -7.42, -5.12,
     -1.86, 0.27 and 6.91, and no end moves more than 0.23 mm to one; each lands on its own
     feature's flat. The research's "a cap takes another feature's level, up to 0.6 mm" was an
     inference and does not happen here, so Outline 3's plate face up to 0.8 mm off is not that
     (the tilt the levelling reads is likelier). Next: `scan.fit_features`, then the ribs.
   - **2026-12-11, `scan.fit_features` (Fit Features to Scan, report 2 level 2, decision 1: a
     command of its own).** The features holding the most of the model off the scan (the
     verdict's `form.model.features`, twelve at most) have each value (depth, draft, radius, and
     Stack It's rounds of the same loop) stepped a tolerance or half a degree at a time each way,
     again while it helps; a step is kept only where neither side of `step_fit::sample` loses
     and the two gain together. Values only, one undo step, a time limit (120 s). On the
     bracket after Stack It: 5 min **0.9245 / 0.8906** (Outline 4's draft halves 1.87° to 2.87°
     and -1.87° to -3.37°); all 38 values (84 tries, 819 s, about 10 s a try: each rebuilds the
     ~40 features after it) 0.9255 / 0.8916, also Pocket 14's draft -3.69° to -5.69° and a round
     1.89 to 1.69. Past 5 minutes it adds 0.1 point a side. At its 120 s on a busy Pro (about 19 s
     a try) it made 7 tries: 0.9234 / 0.8891; a try's speed is the lasting fix. Not in the Scan to
     CAD route yet.
     **Faster (2026-12-11, evening).** A try was 10 to 15 s, of which measuring 0.15 s: the rest
     the rebuild, 9.2 s of 11.4 the bracket's 35 rounds (`diagnostics.profile`). The values of
     the features before the rounds are now searched with the timeline rolled back to the first
     round after them (the marker refreshed, `Session::refresh`, as a nested roll is not
     evaluated), then all built again: kept where both sides agree better than before; where a
     round then fails, the values put back the last first until none does; else all put back.
     Then, as time allows, the same values with every feature built (without its rounds a
     part's edges stand sharp where the scan is round, and a value stops short), then the
     rounds' radii. A step that makes a feature fail is never kept. Bracket at 120 s: 65 tries,
     **0.9253 / 0.8918** (7 tries, 0.9234 / 0.8891 before); 300 s 0.9259 / 0.8923. **Test:**
     `cargo test -p solidcraft-engine --lib fit_features`.
     **A step of Scan to CAD (2026-12-12).** After the build and the rest rounds, where the
     verdict names features holding the model off the scan, and not when the closest copy is
     asked for (the wrap replaces the model: `bracket-copy` spent 146 s for nothing); its time
     the build's, 10 to 120 s. `bracket-editable` **0.927 / 0.8942**, 272 faces (227), 287 s
     (about 140). `rim-automatic` tries and changes nothing, about 2 to 5 minutes longer.
     `cargo xtask scan-jobs`: 23 met, 4 short, 0 worse. Files: `crates/engine/src/cmd/scan_fit_features.rs`,
     `schema/scan_fit_features.rs`. **Test:**
     `cargo test -p solidcraft-engine --lib fit_features_sets_a_depth_read_wrong_back`.
     **Its time (2026-12-12).** No try begun that would end past its time, and none once a try
     has taken a quarter of it: the rim's fit step 45 s (one try of 33 s), not 167 s (two of
     80 s). Stopping after 12 tries that keep nothing saved the rim nothing and cost the bracket
     0.2 point, and was taken out.
   - **The boss's ribs (2026-12-12).** Round the boss of a Stack It part, `turned_fit::ribs`
     reads where only a few places round the ring just outside its wall have surface above its
     foot: each a rib where both its sides are read, with its width, its top falling outwards,
     the floor its sides go down to and the crown across its top (a circle fitted across). The
     bracket's seven: 2.7 to 2.9 wide, full-round crowns, sides down to the pockets' floor at
     about -5. Each is lofted through up to four sections across it, from inside the boss's
     wall to where its top comes down to the boss's foot, joined, and kept only where both
     sides agree better. Its width and crown are named values (`rib_5_1_width`, `_crown`) the
     sections share, for a person to edit; Fit Features to Scan follows a section's dimension to
     the value it names. Tried first: Rib features with flat tops (0.1 point less of the model
     each, 37 to 195 s each) and rounding their crowns (refused by the kernel on every rib: "the
     blend would break through a wall into the hollow behind it"). `bracket-editable` **0.9326 /
     0.8988**, 302 faces; `cargo xtask scan-jobs` before the named values: 25 met, 4 short, 0
     worse. Fit Features to Scan now searches what is built after the rounds (the ribs) in its
     pass with every feature built, not in the pass rolled back before them. The ribs' values
     are not tried on the bracket: the verdict names its eight features holding the most of the
     model off the scan, and no rib is among them. Files: `crates/scan/src/turned_fit.rs`,
     `crates/engine/src/cmd/scan_reconstruct_tracks.rs`, `scan_fit_features.rs`. **Test:**
     `cargo test -p solidcraft-scan --lib ribs_round_a_boss`.
     **The levelling tried again after the ribs (2026-12-12): worse, not kept.** The stack's
     direction (the boss's axis on the bracket) levelled to the flats: **0.7773 / 0.8153**
     (0.9326 / 0.8988). The slices read along the turned direction give other tracks, and
     Extrude from Scan 3 stands 7.5 % of the model far off. `stack::levelled` stays unused.
     **The refused crown fillet, as a repro (2026-12-12).** In `/Volumes/ProFixesBuild/runs/fillet-repro`
     (`real1.26.json` … `real0.4.json`, on `runs/ribs/bracket-ribs.sc`, the bracket with its ribs
     as flat-topped Rib features): `solid.fillet` on rib F229's two top edges is refused at 1.26,
     0.98 and 0.7 mm ("the blend would break through a wall into the hollow behind it") and at
     0.4 mm ("it builds at a radius of 0.179722 mm"). The message is honest: that rib's sides
     stand about 1.2 mm in its middle and run out to nothing where its top comes down to the
     plate, so a round of one radius along the whole edge cannot fit; it would need a round that
     runs out (a variable radius). The same rib on a plain plate with full-height sides rounds at
     every radius (`f0.json` … `f2.json`). Not a kernel fault; a missing blend kind, for upstream.
   - **The part's own deviation, told apart from the model's faults (2026-12-12, the user's pick
     (b) of `~/Projects/scan-audit/PROPOSAL-2026-12-12-part-deviation.md`).** `part_deviation::tilts`:
     a model plane whose scan reads surely (500 readings or more, unsure under a tenth of the
     tolerance) as the same plane turned 0.02° to 0.5°, the turn moving it no more than three
     tolerances, and parallel in the model to another of its planes, is the part's. The turn is
     about the point under the middle of the scan on the face, so a depth read wrong stays the
     model's. The deviation reads `form.part_deviation`; `scan_within_aside` / `model_within_aside`
     measure again with the turns set aside (scan points from the turned face, the model's places
     moved onto it). The verdict is met by those, with the issue `part_deviation` saying so, only
     where the plain shares alone kept it from the target; a feature-wide place off, a failed
     feature or an open region still fail it. Nothing of the model changes. Only the faces that
     turn as one are the part's (`agreeing`): two turns agree when their difference moves neither
     face by more than a quarter of the tolerance at its farthest point (0.064° over a plate's
     45 mm at 0.2 mm), or lies within three of the two readings' uncertainties; the largest such
     set by area is the part's, the rest stay the model's. The bracket: of 12 faces turned 0.08°
     to 0.47°, 3 turn as one (0.12°, 0.13°, 0.17°; 5,123 mm² of the scan); **93.7 % / 90.4 %**
     with them aside (93.3 / 89.9); still not met, for one place a feature wide off
     (`feature_off`). Files:
     `crates/scan/src/part_deviation.rs`, `crates/engine/src/cmd/scan_form.rs`, `scan.rs`,
     `scan_plan.rs`. **Test:** `cargo test -p solidcraft-scan --lib part_deviation`,
     `cargo test -p solidcraft-engine --lib the_verdict_tells_a_part_turned_a_little`.
   - **Find All's seeds spread, the other feature route, and the pump's mating faces
     (2026-12-13, the pump session).** Find All's 600 seeds went deepest first and, on the water
     pump, spent themselves on its freeform before its gasket face (25 % in shapes, the gasket
     freeform). Now the deepest of each cell of a grid one seed reach across goes first
     (`segment.rs`), and a plane read off a smaller patch is kept where it grows to the full
     patch's scale (`SMALLER_KINDS`): the pump 45 % in shapes with the gasket a plane, Find All
     8 s to 5.5 s; rim-whole/revolve 0.8496 to 0.8557, rim-automatic 0.846/0.8418 to
     0.8537/0.8500. *Tried and not kept:* the most seeds scaled to cover the scan 12 times over
     (to 20,000): the pump 51 %, Find All 9.4 s, bracket-editable 0.9422/0.9135, but the rims
     0.8513 and 0.8508/0.8465, and slower; without the spread (depth order), bracket-editable
     0.6294/0.4045 and pump-copy 0.0002/0.3495 (the route change below was not in yet).
     More shapes made Reconstruct read prisms on two cast parts, and Scan to CAD kept the
     extrude whatever it held. Now, where the route with its rest rounds falls short of the
     target and the part can be stacked, Stack It is built in its place and kept when it builds
     a feature for each loop (not slabs: `slabs` in its `fallbacks`) and holds more
     (`route_changed`): bracket-editable 0.9367/0.9042, 284 faces. A model of features holding
     under a tenth of the scan counts as nothing built where a wrap is allowed; pump-copy asks
     `want: exact`. Fit Features to Scan's budget is the kept model's own build time.
     **Mating faces** (`scan.mating`, `crates/scan/src/mating.rs`): a part's large planes with
     round holes in them, holes seen through the part along the normal (whole, and within 12 mm
     of the face) and the openings in the face itself, each read off its wall, holes drilled
     alike snapped to one size (`bolt_pattern::sizes`), each hole's own deviation, a pattern only
     where one fits. The exact copy's reply carries them as `mating`: a wrap holds them only as
     surface (cutting Hole features into the pump's wrap left half-freeform bores no hole reader
     sees, 2026-12-13). The pump's gasket face: 6,870 mm², flatness 0.054; 8 of its 9 bolt holes
     (one hidden yet), six Ø 6.848 (−0.126 to +0.127) and two Ø 7.248. PUMP-FITMENT's Ø 6.18 was
     read off a 0.25 mm grid at the face, about a cell narrow. **Test:**
     `cargo test -p solidcraft-engine --lib a_flanges_mating_faces`,
     `cargo test -p solidcraft-scan --lib bolt_pattern mating`, `scan_to_cad`.
   - **A pump to edit: parked (the user, 2026-12-14).** The plan (scan-audit
     `PLAN-2026-12-14-pump-editable.md`, B: the wrap for the casting, an exact flange, Hole features
     sharing `bolt_hole_diameter`) stopped at its first step. Measured, the pump in its own frame:
     the flange is no one thickness (the bolt holes' walls 8.1 to 13.7 mm deep), holes 2 and 8
     counterbored about 4 mm (Ø about 8.2), the outline 1 mm under the gasket one closed loop of 47
     curves (about 170 × 150 mm) with 8 bore loops and 8 bolt circles. The kernel refuses every
     plane cut through the wrap's side walls: the flange's outline and a slab wider than the flange,
     1, 2 and 3 mm under the gasket ("the intersection loop is left open across the cut"), 5 and
     8 mm ("no radial sector of the edge takes the new edge use"). So the flange cannot take the
     wrap's place, and C (fitted patches joined to exact faces) carries the same risk. Hole
     features on the wrap alone were not taken: they leave half-freeform bores `inspect.holes`
     does not read. Notes: scan-audit `pump-editable/MEASURE-2026-12-14.md`. **Filed upstream
     (2026-12-14): tangency-labs/solidcraft#32736**, a generated repro (a ridged, noisy cylinder
     wrapped into 4,558 bicubic patches, valid; a box slab cut refused at 5 of 9 heights, on
     upstream main 71c04c695e too); its inputs on the fork's data-only branch
     `issue-data/planecut-2026-12-14`; draft and files in scan-audit `planecut/`. The
     `bool_repro` example was also posted on #31236. The pump to edit waits on that fix.
   - **The rim's spokes joined to the hub in one step (2026-12-13, the pump session).** Revolve
     from Scan's lofted spokes, each from its own sections, are lofted as bodies of their own and
     joined to the hub together (one Combine), not one by one into the growing body: rim-whole's
     Revolve from Scan 512 s to 343 s on the Pro, the step's fit the same (0.8557), the verdict
     0.8537 / 0.8500 as before (to 5e-5). *Patterns over repeated cuts, tried:* one spoke lofted
     and patterned round the axis (`spokes: patterned`) took 293 s but held 0.8154 / 0.8137: the
     rim's five spokes differ on the scan by about 4 points' worth, so each keeps its own
     sections (the pattern stays the editable route's form).
   - **Wrap speed, stage 2: parked (the user, 2026-12-13: stage 1 only, every scan under 5 min on
     the Air).** Measured and not built: a speculative parallel drain (the held reduction's
     collapses tried K at a time, committed in pop order; ~15-20 s on the Air's pump, ~20 h);
     closing tunnels on a first reduction instead of the full scan; the thinned path kept at the
     normal patch cap (kept at 60,000 patches it held more of the pump, 0.9945 / 0.9895 against
     0.9701 / 0.9625, and of the rim, but was slower and a hair worse on the bracket).
   - **A memo of proven B-spline coincidences: no gain, parked (2026-12-14, Air speed #8).**
     Proofs of `certify_nurbs_full_coincidence` kept by both surfaces' content and the tolerance
     (`Proof::BsplineCoincidence`, `proved_once`); the rim's design byte-identical. Before the
     spokes' batched join it cut the slowest spoke join 170 s to 143 s; after it, side by side
     under one load, nothing: `smlib_boolean_union_all` 157.3 s against 157.5 s, the hub holes'
     extrudes 171.0 against 170.3 s, the verdict 0.8537 / 0.8498 either way. The batched join no
     longer proves the same pairs again. Local branch `coincide-memo` (87f35fcc30), not pushed.
     The rim's time is now the union of the batched spokes (85 s in one call) and the hub holes'
     booleans (#15, parked).
   - **The bracket's worst feature-wide place: a pocket corner fitted too tight; corner fit parked
     (2026-12-14).** The place (178 mm², 0.89 mm missing at [21.7, -22.4, 2.6]) is Pocket from
     Scan 14's floor-to-wall edge, side l4 at x 22.8: the scan has a floor round of r about 2.0
     there, the model is sharp. Stack It tried the round (r 1.97 read for the loop's floor end):
     the loop whole and then this edge and its corner alone were refused, "the rolling ball does
     not fit a face it rolls on" at the corner face F33:side:a3. That corner is a cone (the walls'
     draft, 4.26°) whose radius at the floor is (6.76 + 13.94) × tan 4.26° = 1.54, smaller than
     the ball. The scan's corner there is r 3 to 7.7 (horizontal cuts at z 8.5 to 11.5), the
     model's 1.67 to 1.90: the outline's fit made it tight. The cause is in `chain::chain`: pieces
     are taken longest first, so a corner's two neighbours run into it as far as the tolerance
     lets them and leave the round its last few points; on a shallow corner (two sides turning
     about 35°) any radius from about 1.7 to 6 holds within 0.2 mm, and the few points give a
     tight one. *Tried, parked:* each round with a neighbour each side fitted again to touch both
     (lines or arcs) at the radius that fits it and its neighbours best (each neighbour measured
     only up to where the round takes over), kept where it fits better and every point is within
     the tolerance (a 35° corner of r 5 with noise: 4.85, 7.38 before). On the corpus it was
     worse: bracket-editable 0.9353 / 0.9008 (0.9367 / 0.9042), rim-automatic 0.8517 / 0.8479
     (0.8537 / 0.8499), 271 faces; and clippy refuses its `f64::exp2`. Local branch
     `corner-fit-parked` (49e894c7a5). Open: why fitting the corners to their points loses a
     little on both parts (each refit is judged on its own corner's points, not on what the
     extrude then builds; a round now touching its neighbours moves where the wall's draft starts);
     the fallback is capping a loop end's round at its tightest concave corner there (a ball can
     be no wider than the corner it rolls through), computed up front.
   - **One named depth for pockets alike: built (2026-12-15, branch `pocket-depth`, 86e30d05f8a).**
     Stack It groups straight pockets whose depth below their sketch plane is within a quarter of
     the tolerance (`hole_form::SNAP_SHARE`, as Hole from Scan snaps sizes) and cuts each group to
     one user parameter, `pocket_depth`, `pocket_depth_2` ... (the group's mean), named when its
     first pocket is built and taken out again if Stack It gives up; the note says which share it.
     Fit Features to Scan moves it as one (`names_one`). The bracket: 4 named depths over 11 pocket
     dimensions (3.2309 mm the one of 14, 16 and 18); bracket-editable 284 faces, 0.9371 / 0.9046
     (recorded 0.9367 / 0.9042), rim-stacked 0.5828 (same). Targeted check only (the two Stack It
     jobs; the Stack It and pocket tests); not yet in a batch's `xtask fast`. **Test:**
     `cargo test -p solidcraft-engine --lib stack_it_names_one_depth_for_pockets_alike`
   - *(Was next, the reasoning:)* **One named depth for pockets the scan holds alike.** Pockets 14, 16 and 18 of the
     bracket share the depth below their sketch plane (3.2309113584472042) as three literal
     copies. The scan holds it for 16 and 18 within 0.2 mm, and for 14 about 0.14 mm shallower
     on average (floor cuts at x 30 to 38), still within. By the patterns rule (one feature, sizes
     snapped equal where the scan supports it) they should read one named user parameter: with
     literals Fit Features to Scan moves pocket 14 alone and the three stop being equal. Stack It
     writes the shared value as a parameter the pockets' extents name; Fit Features already
     moves a named value as one (`names_one`). Its own scan-jobs gate.
   - **Certified partials from the points near the parameter: parked (2026-12-14).** The
     bracket's refused round (10 edges, r 1.08, "the geometry limits the radius to 0.1284 mm")
     walks 4 face loops on its own fitted blend sheets (13,536 and 14,000 points, a pole), each
     4,212 to 5,022 `certified_partials` calls. Each call read the whole net; read from the 16
     points whose basis is not zero there (the same table to the bit), a walk takes 0.5 s for
     4.1 to 4.9 s and the refusal 27.6 s of CPU for 48 s, upstream main, the same refusal. About
     two thirds of a walk's calls repeat a parameter it asked before (1,400 to 1,674 distinct of
     4,212 to 5,022, 194 to 215 within 1e-6): a second waste, not touched. Not filed upstream:
     solidcore takes a speed-up only on a case slow for users that anyone can open, and the
     bracket is the user's own scan. A dome tried as a public case (a 3 × 3, 140 × 96 B-spline cap
     with its apex row collapsed, a boss rounded beside the apex,
     `/Volumes/ProFixesBuild/runs/dome/make_dome.py`) is refused in 3.6 s and its walks ask
     `certified_partials` nothing: the pole is on the round's own sheet, not on a face it starts
     from. Not in the fork either (kernel divergence, and no whole-run gain on the scans). Ready
     to resume with a public case: branch `windowed-partials-upstream` (99d2394017, on upstream
     0c85c54157), drafts `/Volumes/ProFixesBuild/runs/determ/UPSTREAM-{ISSUE,PR}-windowed-partials.md`.
   - Step 0's rim run (`/Volumes/ProFixesBuild/runs/form/region-2026-12-08.out`): 81.4 %; of
     18.6 points out the barrel's lips and flanges hold 8.6 (5.8 of them at h -60 to -40, where
     the spokes join), the spokes 4.7, the hub 3.6, the skins 1.7.
   - Not done: fitting each built face's size and place again after the build (the first idea);
     the faces' own best shapes disagree too much on small faces to drive it.
2. **More real scans as jobs** with targets (the pump, the helmet), so a fix is held by more than
   two parts. **The pump is a job (2026-12-08, `pump-copy`):** Scan to CAD built nothing of it,
   for two faults, both mended.
   - The wrap's pieces meet at one point, and the network sew refused it ("bodies touch only at
     a vertex"). `sew_network_touching` (kernel) gives each piece a vertex of its own there, as
     `sew_touching` does; Wrap falls back to it and says so. Files: `crates/kernel/src/sew.rs`,
     `lib.rs`; `crates/engine/src/cmd/scan_wrap_scan.rs`. **Test:**
     `cargo test -p solidcraft-kernel --lib two_boxes_of_patches`
   - Scan to CAD answered "nothing was built", no model and no verdict, beside a wrap its own
     route had kept. The route's wrap is now the model. Files:
     `crates/engine/src/cmd/scan_reconstruct_rest.rs`. **Test:**
     `cargo test -p solidcraft-engine --lib scan_to_cad_names_the_wrap`
   - The pump: scan within 0.968, model within 0.9583 (both met), 401 s. `cargo xtask scan-jobs`:
     24 met, 3 short, 0 worse.
   - **Open on the pump:** the wrap is bound by the most patches (the tolerance asks for about
     30,000); the verdict is not done for eight places a feature wide (the worst 51 mm², 2.8 mm);
     the wrapped body fails the kernel's validity check (below).
   - **A capped wrap fails the kernel's validity check (looked at 2026-12-08, not mended).** The
     rim's wrap (10,992 patches) fails on one edge, 0.0008 mm off its surface; the pump's on
     about sixteen, up to 0.002 mm; the bracket's (3,972, not capped) passes. It is not the
     touching sew: the rim's and the pump's own wraps never used it, and two boxes sewn corner
     to corner pass the check (`two_boxes_of_patches…`).
     - What Wrap hands the sew is clean: every shared side is the same on both its patches to
       the last digit (47,016 sides on the pump), no side is shorter than 0.015 mm, and each
       short-sided patch passes alone and with its neighbours.
     - Halving the rim's patches and then leaving them out one by one
       (`cargo run -p solidcraft-kernel --example net_group -- nets.txt`, new) ends at **one
       patch that fails alone**, of ordinary size (sides 11.5, 1.2, 5.4 and 8.7 mm). One corner
       of it is 17° wide and its normal there is 169° from the other three: the patch curls
       over within that corner. Its short side drawn a tenth of the way towards straight, it
       passes. The kernel's `regular` certifies it and Wrap's `checks_out` takes it.
     - Tried and taken out again: a rule that a net's corners must face the way the net does.
       In the layout it cost the pump its fit (0.984 to 0.929 of the scan within 0.2 mm, 49
       findings for 27); in the fit alone the pump still lost (0.977, 56 findings) and the rim
       still failed. The rule fires on more than the bad patches, and the mending it sets off
       (sides straightened, nets laid as before the fit) does not mend them.
     - Kept: the example above, and the reproducers in `~/Projects/scan-audit/runs/`
       (`ring-rim-80.txt`, 80 patches; `least-rim.txt`, 12, the seventh of which fails alone).
       **Next:** read off the failing patches on the pump (sixteen, not one) what they share
       before any rule; whether the kernel should refuse such a patch at the sew is the
       kernel's question.
   The helmet waits for step 7: its job is the trim's own check, and its clicks are read off the
   mesh by a test today (`the_helmets_fit_surface_trims_click_by_click`), not written as points a
   job can take.
3. **The builders' tolerance on the other routes** (`scan_reconstruct.rs`, `profile.rs`,
   `chain.rs`, `scan_section.rs`); Stack It has it.
   - **2026-12-15, branch `builders-tolerance` (255774c205c, then the guards back):** every
     distance Extrude It, Nest, Revolve It, Shell It, Cut It, Pattern It and Chamfer It read off
     Find All's tolerance now asks the scan's `Measures` by its question (form: 6 places, snap: 7,
     guard: 8), through `View::shape_measures`. No number changes: form and snap are still off in
     `OWN` (§1: form on cost the rim), and the guards stay at Find All's tolerance. **Measured, not
     kept:** guards at the scan's tolerance broke 5 tests where it is coarser than Find All's (a
     cut short of its face, a box's cavity not cut, the bracket's rest step refused) and on the
     rim, where it is finer, took the rim built 0.8557 to 0.8523 and rim-automatic 0.8537 / 0.8499
     to 0.8514 / 0.8477 (32 met, 3 short, 0 worse). Their guards cover how far Find All's shapes
     are off, so they stay at the tolerance those shapes were read at. Reconstruct tests 475 of
     475, clippy clean. Left: `profile.rs` (`prism_profile`, `turned_profile` take the `Outcome`
     and read its tolerance as the form) and `chain.rs`/`scan_section.rs` still take one number;
     switching their form question is the §1 form result again. `SOLIDCRAFT_SCAN_OWN` stays.
     **Test:** `cargo nextest run --cargo-profile fast -p solidcraft-engine -E 'test(/scan|reconstruct|extrude_it|cut_it|nest/)'`
4. **The wheel**, then **the bracket**, as in the table.
5. **Wrap:** cancel first, then the other six (12-05 research §5). None built.
   *2026-12-15 (Pro, branch `wrap-cancel`, b450fd2251f, 5c278ad6d68, 99b3ff1131b): the first, Cancel,
   built, with rank 46's Pro half.* Auto Surface's reductions (`reduce::reduce_watched`, and
   `reduce_held_kept` with its `loosened`) say how far they are and ask the watch over their
   thread every 256 steps of the drain, stopping at `Stopped::Cancelled`; the wrap asks between its
   rounds, tries and steps (tidy, layout, refit's rounds, the even tries) and gives
   `WrapError::Cancelled`; `scan.wrap_scan` asks between thinning, Find All, the tunnels, sewing
   and keeping (`EngineError::Cancelled`), and says each step; Furring Strips asks and says each
   band and strip (`FurringError::Cancelled`). Other reductions (Reduce Mesh, Find All's coarse
   look) never ask. Never cancelled, the same results: the tests compare collapse for collapse
   and patch for patch, and the Air's scan jobs (profiling CLI, jobs `wc-jobs`, `wc-base`) give
   the same numbers before (9ead28d9ccb) and after: pump-copy 0.9648 / 0.9577 (recorded 0.968 /
   0.9583, already so before), bracket-copy 0.9998 / 0.9997 (recorded 0.9998 / 0.9998), rim-copy
   0.9867 / 0.9864 (as recorded); all met. Left: the other six of §5.
   **Test:** `cargo test -p solidcraft-scan --lib -- a_cancel_ends_a_reduction_promptly_and_no_cancel_changes_nothing a_cancelled_wrap_stops_at_once_and_an_uncancelled_one_is_the_same a_cancelled_plan_stops_at_its_next_step`
6. **Speed with the same results:** ranks 40, 42, 43's slices, 44, 41, after Wrap's cancel (both
   rewrite `Reducer::run`).
7. **Fit Surface's `trim_in_uv`:** its own check, report only, the helmet as a job; the default
   flips only once that stays clean.
8. **Air:** rank 25 (Esc clears the scan selection), rank 38 (quarter turns, as buttons in the
   tool options after Quick Align and Stand on Base), 16a, 16c, Bolt Pattern's help and labels, the
   overnight tour.

Upstream: Scan to CAD goes in as a workspace behind a `scan` feature that is on by default (the
user, again on 2026-12-08). The release and wasm sizes with and without it are not measured yet.
Parked until both jobs meet 0.9: the 37 tool ideas
(`~/Projects/scan-audit/RESEARCH-2026-12-07-missing-tools.md`).

Not checked: whether c87f7a61f3 (`left-correctness`, the median section's barrel) is still wanted
after 72377f3a08; rank 44's state.

### Decisions (2026-12-08; the user: "just do the best", so each is the research's recommendation)

Reasons, alternatives and what would change each: `reports/Scan to CAD open decisions.md`. Nothing
below is built. Every threshold is a proposal until measured.

1. **`met` never counts the part's own deviation by measurement.** No plan switch for it.
   `part_off`, `kind_off`, `weak` and `scan_held` are reported beside today's numbers and are
   records in scan-jobs, never targeted checks. Deviation leaves the judged share only inside a
   region a person marks (`deviates`), only under `replacement` or `worn`, never under `copy`; that
   role is built last, after the bench shows no model error credited as `part_off`. An agent may
   not lower `target`, change `process` or add `ignore` regions without the user's say.
2. **Lettering and other detail (relief, pattern, seam, mark) is always detected, reported apart
   and judged.** It leaves the share only by a region the verdict proposes and a person marks:
   built (Emboss) or `ignore` with a reason. `ignore` must come off the model share too (today
   scan side only). `bracket-editable` is a copy: its lettering stays judged.
3. **Rank 38:** one command `scan.turn {body?, about, quarters?}` (an exact matrix through
   `solid.move`, then rest on the grid) and a Close-only "Turn Scan" panel: opens after Quick
   Align and Stand on Base when started from the UI, and is a tool in ALIGN. Quick Align stays one
   click. A programmatic call opens nothing.
4. **The pump is held to 0.9 / 0.9 within 0.2 mm**, with its gasket face and bolt holes in a job
   of their own. For any new job: the scan sets the tolerance, the request sets the share, the
   process sets neither. The code's 0.85 process default is left alone.
5. **`trim_in_uv` is the one long-term route but does not flip now.** First: a test of Edit
   Surface on a (u, v) sheet (it reads as dropping the trim), the dialog and jobs sending the
   route by name, and a `trimmed.check` for both routes. The flip waits for zero clicks worse and
   zero untrimmed; the outline route stays as the fallback on refusal.
6. **Upstream:** a comment on #8615 soon, not after 0.9, offering small PRs per step (kernel
   fixes first, the automatic route last); `scan` on in the shipped apps, off in library crates,
   asked as a question. Before it: merge current upstream `main`, take a size. **Not sent without
   the user's yes on the exact text.** Provenance is stated as it is (SCAN-FORK.md): not decided
   here.

## Who edits what: own tasks, not files

Decided 2026-12-02 (the user): the Pro/Air file lists are replaced by task ownership. Each row in
`~/Projects/scan-audit/FINDINGS-PLAN.md` names its owner, Pro or Air; the owner may edit any file the
task needs.

1. Before starting a task: pull `scan-gaps`, and write on the task's row the files you'll touch.
2. Hot files, one Mac at a time (claim them on the row, release when pushed):
   `crates/scan/src/reconstruct.rs`, `crates/engine/src/cmd/scan_reconstruct.rs`, and the kernel's
   round code (`solidcore/src/blend/`).
3. When the task is done: push. The other Mac pulls before its next task.
