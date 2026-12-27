# Scan to CAD

The **SCAN** tab turns a scan (a mesh or a point cloud made by measuring a real part) into
ordinary parametric geometry: planes and cylinders fitted to it, sketches cut from it, smooth
surfaces drawn over it, and a check of the result against the scan. Its panels run in the order
the work goes: INSERT, CLEAN, ALIGN, RECONSTRUCT, FREEFORM, SKETCH, MEASURE and CHECK. A panel
shows its most used tools as buttons; the rest are in its drop-down.

Each panel has a page of its own with a short clip of every tool at work:
[Clean](scan-clean.md), [Align](scan-align.md), [Reconstruct](scan-reconstruct.md),
[Freeform](scan-freeform.md), [Sketch](scan-sketch.md) and [Check](scan-check.md).

A scan stays a mesh body. Everything built from it is a normal feature on the timeline, so
changing the scan's position or a fitted dimension rebuilds what depends on it.

## Big scans

Scans of 50 million to 200 million triangles open and edit. Beyond what the window can draw at
once it shows a simplified copy (its level of detail follows the zoom), while every command reads
the full scan. A few things help:

- A scan file above the import limit is refused with the limit in the message; start SolidCraft
  with `--max-file-size` to raise it, or reduce the scan first with **Reduce Mesh**
  (`scan.reduce`).
- **OK** in a scan dialog computes beside the window, so the window keeps responding.
- On a scan of more than 300 000 triangles the previews of **New Free Form**, **Fit Patches**
  and **Flat Template** are worked out beside the window too: the last preview stays drawn and
  the dialog says *Refining…* until the new one arrives. The preview works from a thinned sample
  of the scan, so it stays quick however big the scan is.
- Commands that must look at every triangle (**Find All**, **Repair**, **Denoise**) take
  seconds to minutes on the biggest scans; use **Select** and **Reconstruct Selection** to work
  on part of one.

## The quick route

**RECONSTRUCT → Scan to CAD** (`scan.to_cad`) does the whole route in one go and gives you a
draft to edit: it tidies the scan, squares it to the world when nothing has placed it yet, finds
its shapes, builds the part as ordinary features (Extrude, Revolve, Hole, Fillet) and ends with
the **Model vs Scan Check**: how much of the scan the model holds, and the places it does not.
The status bar says which stage it is on. What it builds is yours to edit like any other model;
the steps below are how you fix the places the check names, or build a part by hand from the
start. Where it builds nothing it wraps the scan in a freeform surface instead; ask for that
**Closest copy (wrap)** in its dialog when you want a copy rather than features.

## Step by step

**1. Bring the scan in.** **INSERT → Insert Mesh** reads STL, OBJ, PLY, 3MF and glTF; **Point
Clouds** reads clouds. A part that comes in tiny was probably measured in another unit: the import asks, or says
so in a note.

**2. Clean it.** ([Clean a scan](scan-clean.md) shows each tool at work.) **Repair Mesh** closes cracks and removes faces that pass through each other,
**Fill Holes** closes gaps, **Floating** removes stray pieces, **Denoise** smooths measurement
noise, and **Reduce Mesh** and **Remesh** change the triangle count.

**3. Put it where the part goes.** **3-2-1 Align** squares the part to the world from three flat
faces you click: the base face becomes the XY plane with the part above it, the second sets X,
the third sets Y, and their corner is the origin. Planes you fitted before move with the scan.
**Align** offers the other ways (onto another scan, onto the CAD model, by matching points, or
**Align to Own Axes** in one click); command search finds each of them by name too. **Stand on
Base**, **Combine Scans**, **Center** and **Symmetry** (find the plane the part mirrors in and
**Square to Symmetry**) are in the drop-down. In **Align to Scan**, **Align All Scans** and
**Combine Scans** the first scan you pick stays put and the others move onto it (with none picked,
the scan inserted first); their rows say **Stays put** and **Moves**, and the view tags the one
held **Held**. **Mirror Fill**
completes a part that was scanned from one side only.

**4. Fit shapes.** **Fit Plane**, **Fit Cylinder**, **Fit Sphere**, **Fit Cone** and **Fit
Torus** fit a shape to the triangles you click, with the error shown. **Find All** finds them
all, and **Reconstruct** (`scan.reconstruct`) proposes the solid features they make together:
**Extrude from Scan**, **Revolve from Scan**, **Cut Hole from Scan**, **Pattern from Scan** and **Fillet All from Scan**. Each proposal is
checked against the scan before it is kept. Find All's shapes can be picked with **Select** and
kept by a name; a kept region can be fitted again, and an **Extrude** can run up to it.
**Convert Mesh**, for a clean mesh of a part rather than a scan, is on the SURFACE tab's MESH
panel.

The ordinary features work on the scan too. **Extrude** can run to a fitted plane or to a kept
region on either side; a plane fitted to a face meant to be parallel is taken as parallel (the
reply says so). **Fillet**'s *From Scan → Measure Radius* reads the round the scan shows along the
picked edges. While Extrude, Revolve or Fillet is open, *Scan at New Faces* says how much of the
scan beside the new faces lies within the tolerance, as you change the values.

**5. Draw on it.** **Section to Sketch** (`scan.section_sketch`) cuts the scan with a plane and
sketches the cut as lines and arcs fitted to it. **Curve on Scan** (`scan.curve_on_scan`) lays a
smooth 3D curve along the scan through the points you click, or along a stroke you drag. It is on
the SCAN tab and on the SKETCH tab while a 3D sketch is edited; the curve goes into that sketch,
or into a 3D sketch named `Scan Curves`. **Sections Along Curve** cuts a section at intervals
along a curve.

**6. Make smooth surfaces.** **Fit Surface** fits one B-spline surface to a region. **New Free
Form** makes a surface by hand over the scan: place its corners, then drag the points that lie on
it. **Add Face** grows it across an open edge, **Wrap Surface** wraps a tube round a scan,
**Merge Surfaces** joins two, and **Edit Surface** moves points with falloff, snaps them to the
scan and refits round them. Each of these is kept as a **scan surface** (the Scan Surface
feature in the history), and double-clicking one there opens Edit Surface. Edit Surface opens with
a dragged point staying on the scan under the pointer and the points round it following; its
**Starts with** choice opens it with the other points staying put, lifted off the scan, or on the
control net with snapping off, and is kept for next time. An open edge under the pointer shows an
arrow: drag it to pull a new face out of that edge onto the scan. Double-click an edge first to
choose its whole run, and the arrow pulls all of it; hold Shift to go straight on, off the scan. **New Piece** starts
another face anywhere on the scan while you edit: click its four corners, then pull and shape it
like the rest. **Join Edges** closes a gap: click two open edges and a face joins them, on the scan
where there is some and spanning smoothly over a hole in it; letting an edge's arrow go on the other
edge does the same. Double-click an edge and drag it onto another to make the two one, with no new
face. OK keeps each piece that is not joined to the others as a surface of its own.
Right-click a point to fit the selection to the scan, or an edge (or a point on it) to add, join,
crease or split it.
**Add Row Here** on an edge puts one more row of points right across the net from that spot, for
detail just where you need it; the surface stays as it is until you move them.
**Split at Edge** follows a shared edge across regular corners to the boundary; the marked cut
becomes separate surface bodies when you press OK, with no change to the faces' shape. **Show
Finished Surface** (Shift+F) hides the editing grid and handles until you toggle it again.

With several points chosen, drag the ring round them to turn them or the square beside it to scale
them; the panel takes typed values and other axes. The guide lines through the choice move it along X,
Y or Z, or along the way the surface faces. **Same X**, **Same Y** and **Same Z** in the right-click
menu line the points up.
Hold Alt once a drag has begun, or tick **Fine drag**, to move a tenth as far as the pointer. With
**Snap to scan** set to **Straight along normal**, points drop straight onto the scan and those over a
hole stay where they are. **Crease at Point** sharpens a shared edge at the chosen point alone, fading
out along the edge. **See-through scan** shows the faces behind the scan while you edit.

**7. Finish the surfaces.** The FREEFORM panel's drop-down also has **Trim**, **Stitch**, **Patch** and
**Thicken**, the same commands as on the SURFACE tab, so a scan surface can be trimmed to a
curve, stitched to its neighbours into a closed body and thickened without leaving the SCAN tab.

**8. Check it.** **Deviation** colours the scan by its distance from your model.
**Surface Check** finds folds, pinches and crossings in a surface. **Zebra** and **Curvature**
show how smoothly neighbouring surfaces meet and where a surface bends sharply. **Section**
cuts the model. **Compare Bodies**, which sets the model beside another solid, is on the INSPECT
tab.

## The same checks and keys in every tool

**One tolerance per scan.** *Scan tolerance* is how far off the scan's surface still counts as on
it. It is kept in the design for that scan (`scan.tolerance`, default 0.1 mm) and set once: the
**Scan tolerance** row of New Free Form, Edit Surface, Fit Surface, Fit Patches and Flat Template
shows it. A change made there is that tool's alone, unless you tick **Keep for this scan**: then OK
keeps it for the scan, and the next tool opens with it. **Deviation** uses it too. A tool that keeps
a value of its own for how far what it makes may stray (Section to Sketch, Sections Along Curve,
Curve on Scan, Curve from Selection Edge, Convert Mesh, Reduce Mesh to a distance) calls it **Fit
within**: that is not the scan tolerance.

**One Detail row, one Area row.** New Free Form, Wrap Surface, Fit Surface and Fit Patches set how
many control points their surface has in one **Detail** row, with the count it comes to beside it
(Wrap Surface keeps its Low, Medium and Fine). The tools that work on part of the scan choose it in
one **Area** row: the whole piece, grown from the click, round the click or what is selected, as
far as each tool can. Two tools grow otherwise than by Select's region angle and name it so: Fit
Surface's **Whole face** grows until the surface turns away, Fit Shape's **As far as the shape
fits** while the scan is the shape within the tolerance.

**One answer to "is this still faithful?"** While you work, those tools colour the scan under
their result by its distance from it (the same colours and key as **Deviation**) and say one line:
root mean square, mean, the worst distance each way, and the share within the tolerance. Flat
Template colours the wall by how far it stands off the template's plane and counts only the wall
outside the cut-outs, so a flat wall reads as within tolerance and the outlet does not count
against it.

Every scan colouring names its colours in the same key in the view's corner: Deviation, the
tools' own colouring, Find All, **Unseen Surface** (in a colour of its own, apart from every colour
of Deviation's scale) and **Measure Checks**' tags. The same key names Compare Bodies' red and
green (*Only in a*, *Only in b*), face colours it writes into the design, while a body it coloured
is shown.

**Clicks snap.** A click on a scan in New Free Form, Curve on Scan, Flat Template and Fit
Patches lands on the nearest corner, edge or crease of the scan, or point of a curve already drawn
on it, when one is within a few pixels, and a marker names it before you click. Hold the snap-suppress
key (Ctrl or Alt by default) to click exactly where the pointer is; **Preferences › Tools ›
Clicks on a scan snap** turns it off. On a scan too big to analyse on the spot it snaps to
curve points only, until a selection tool has read the scan.

**The same keys.** Shift adds to what is chosen and Ctrl or Alt takes away, with a click or a
brush, in Edit Surface and Select. Shift and the wheel size the soft selection; Ctrl+Shift and the
wheel size the brush (Edit Surface's Smoothing Brush and Select's brush). In Edit Surface, Undo (Ctrl+Z, or the
key it is bound to) takes back its last change, as Undo Last Change does; with none left, it
undoes the design.

**Update after a re-scan.** A surface made by New Free Form or by Fit Patches (from a click) keeps
its recipe in the design: the scan, the command with its parameters, and where the fit put each
control point. **Update from Scan** (`scan.refit`; called Refit to Scan before, and search finds
it by that name too) fits it again on the scan as it is now (a new scan, or one moved or cleaned
earlier in the timeline) and moves each point you dragged by hand the same way on the new fit, so a
re-scan does not cost your edits. A surface reshaped so its net changed (a face or a row added)
asks for `discard_edits`.

## Selecting part of a scan

**Select** picks triangles with a brush, a polygon or a smooth region; **Inside Curve** picks
those inside a curve on the scan. **Keep Selection** and **Delete Selection** cut the scan down, and **Reconstruct
Selection** and **Curve from Selection** work on the selected part only.

## Scan Health

**Scan Health** (SCAN › INSERT menu) takes a first look at a scan without changing it: its size
along its own directions, its noise, holes, floating pieces and edges to repair, and, once Find
All has read it, how much of it is simple shapes. Below that it lists the next steps in the order
the work goes, each with its reason and a button that opens that tool. Open it again after
cleaning and after Find All: the route it suggests follows what they found.

## With an agent

An agent working through SolidCraft's [MCP server](mcp.md) reads the bundled skill
`solidcraft-scan-to-cad` and starts on a scan with **Scan Health** (`scan.survey`). Scan Health
changes nothing. It reports the scan's size along its own directions, its noise, its holes,
floating pieces and open edges, whether it is a wall or a panel, and, once Find All has run, how
much of it is planes, cylinders and other shapes. Its `next` field lists the commands to run next
in the order the work goes, each with the reason and parameters to start from. For example, it
leaves a wall's holes open, because on a wall they are the frame's own holes, and it suggests
Denoise only when the noise is a real share of the scan's tolerance.

## Terms

The terms used here (*scan*, *scan surface*, *curve on scan*, *deviation*, *section*, *Free
Form*) are in the [glossary](../reference/glossary.md).
