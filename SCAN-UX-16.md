# #16 "To look at": how other apps do it (2026-12-01)

Stills: ~/solidcraft-jobs/judge-16/*.png (from run 2026-11-29-0802). Research by 4 web agents;
some rows were from search snippets or recall, marked so in their reports. Waiting on the
user's own sentence for each before anything is sized.

## 1. Select Polygon ("very weird")
Seen: outline round the bunny's head picked scattered blue patches on the ear; two ways to finish.
Others (MeshInspector, PowerShape, Artec, CloudCompare, Meshmixer): the outline is a flat
screen polygon projected down the view; one close (click first point with a snap cursor, or
Enter); Backspace undoes a corner, Esc cancels; Shift adds / Ctrl removes, listed on the panel;
"Select through" named and visible; any triangle touched counts; one strong colour.
Ours (crates/scan/src/selection.rs `seen_inside`): corners are 3D hit points re-projected; a
triangle counts only if its middle is inside, and the visible test is a coarse depth grid.
Likely cause of the patches: the depth grid (and middles-only), to check with a test on the bunny.
Proposal: screen-space outline, Enter/first-point close (drop the extra button or make it Enter),
Backspace/Esc, modifier keys, "any part inside" rule, finer/real depth test.

## 2. Flatten ("kinda weird")
Seen: the result is a small dashed oval on the floor, away from the part; nothing looks flat.
Others (Rhino Squish, SolidWorks Surface Flatten, Onshape, Blender UV, ExactFlat): the flat
piece is a visible filled object beside the part (or a 2D view next to it), with a stretch
colour map plus legend on both 3D and flat; DXF export; dialog says what OK makes.
Proposal: flat patch filled and placed beside the part, camera framed on it; stretch colours on
both; plain wording ("Region: 10 mm round the click", "Keep edge lengths (less stretch, may
tear)"); "Creates sketch Flat Pattern beside the part"; Export DXF; later seams/relief cuts.

## 3. Range Radius ("confusing")
Seen: no panel; a hover label "R5.00 mm · outside · 93°" that vanishes; jargon.
Others (Fusion, Meshmixer, Rhino Curvature, Control X): hover previews, click pins a label that
stays and lists in a panel; the fitted arc/cylinder is drawn; fit error shown; "no round here"
stated; Rhino's min-radius colour map for "rounds under R".
Proposal: click to pin, a Radii list (copy, zoom to, compare two), draw the fitted arc + region,
words "Convex round R5, turns 93°" / "Concave", "±0.04 mm", explicit "no round here".

## 4. E2E Holes Plate ("makes no sense")
Seen: almost every frame looks the same (solid sits on the scan, colours stay when hidden,
the 8→12 mm change barely shows, legend is a wall of text).
Others (Design X, ScanTo3D, Fusion): regions as a named list, solid a separate body with its
own look, deviation its own step with colour bar + one-line pass summary.
Proposal: Find All counts per type ("6 cylinders, 1 plane…"); Rebuild rows flash their region;
after OK the scan goes ghost/translucent and the solid one flat colour; hiding the scan hides
its colours (rank 3, done since); hole labels (rank 7); deviation as a compact bar +
"98.7 % within ±0.1 mm" + 2–3 worst points; the edit as before/after: zoom to the hole,
"Ø8 → Ø12" tag, pass % delta.

## Keeping SolidCraft's own look (added 2026-12-01)
Rule: borrow the other apps' *intent*, build it from parts SolidCraft already has; nothing new-looking.
- Select Polygon → behave like the view's box select (viewport.rs `box_window`/`box_crossing`):
  same colours, same window-vs-crossing idea ("all inside" vs "touched"), same modifiers as the
  model (Shift-click adds, Ctrl/Cmd toggles). Close with first corner or Enter; Backspace/Esc.
- Flatten → its result opens like sheet metal's Flat Pattern (dialogs_sheet.rs "a flat view of
  the part"), with that view's DXF export; the dialog previews through preview.rs (new surface
  tinted) like every feature dialog.
- Range Radius → feeds Quick Measure (quick_measure.rs: bottom-right readout, click copies)
  instead of a floating label of its own; the round under the pointer highlighted as a
  preselection; the arc drawn like a sketch construction line.
- Holes Plate → after OK, the scan drawn like preview.rs's translucent ghost and the solid as a
  normal body; hole labels = Hole Table (rank 7); before/after via ui-kit `compare.rs` wipe;
  deviation legend in the existing status/toast styling, one line.
