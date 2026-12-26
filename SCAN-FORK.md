# Scan to CAD: a work-in-progress fork of SolidCraft

This branch is [SolidCraft](https://github.com/tangency-labs/solidcraft), merged up to v0.51.2, with a
Scan workspace added on top: tools that turn a 3D scan (a mesh or point cloud) into CAD. It is shared
so it can be built and tried. It is not an upstream release, and nothing here is endorsed by the
SolidCraft maintainers.

## Build and run

Build it yourself, the same as upstream. (No prebuilt builds are offered: LICENSE-BRAND asks for the
maintainers' permission before a modified build is handed out under SolidCraft's name and look.)
See README.md and docs/building.md:

```sh
cargo run --release -p solidcraft            # the desktop app; Workspace › Scan
cargo run --release -p solidcraft-cli -- commands | grep '"id": "scan\.'   # the scan commands
```

Open or insert a scan (STL, OBJ, PLY, 3MF, or a point cloud: PTX, E57, LAS/LAZ, PLY, PCD, XYZ),
switch to the Scan workspace and start with **Survey Scan**: it reads the scan and proposes what to
run next.

## Two routes

- **Reconstruct** (`scan.reconstruct`, with Find All): for machined, prismatic parts. Finds planes,
  cylinders, holes and cuts, and builds an editable solid of exact faces.
- **Wrap Scan** (`scan.wrap_scan`): for cast and organic parts. Wraps the whole scan in one network
  of patches sewn into a closed solid.

Around them: clean-up (repair, reduce, denoise, fill holes, remove floating parts), alignment and
registration, fitting (plane, cylinder, sphere, cone, torus, free-form surfaces), sections and
curves on the scan, deviation maps and a verdict against the scan, and a report.

## Where it stands

Measured results and known failures, with how they were measured, are in
[SCAN-RESEARCH.md](SCAN-RESEARCH.md); the synthetic benchmark is in
[docs/parity/report.md](docs/parity/report.md).

Works well:
- Machined parts from synthetic scans: in the benchmark made on macOS arm64 at `6c0c29140d`
  (with uncommitted changes), 28 of 42 runs pass and none passes while wrong. Of the rest, 6 fail (4
  with surface missing from the scan, 2 at 0.3 mm of noise), 7 are built right but not passed by
  Scan Deviation, and in 1 what falls short was never scanned.
- Wrap Scan on a real industrial part scan: 99.9 % of the surface within 0.2 mm, volume off by
  0.04 %.
- Large scans: tens of millions of triangles import and display (28M triangles: 7 s, 3.2 GB).
- Clean CAD meshes: all 14 known-answer parts (`tests/fixtures/rulercraft-known`: plates, holes,
  chamfers, fillets, counterbores, a stepped cylinder, a sphere seat) rebuild within 0.05 mm of the
  true part, both ways.

Not there yet:
- Organic parts with many details: a car rim reaches 98.75 % within 0.2 mm at 9,716 patches (other
  tools reach 99.5 %). A water pump scan, once refused, wraps at the default settings
  into one closed solid, but only 27.7 % of it is within 0.1 mm at 11,592 patches (25 minutes, 17 GB
  of memory at the peak).
- Large wraps are slow to reopen if saved too soon: Wrap Scan lays at most 60,000 patches, and a
  58,770-patch wrap opens in 1.6 s once saved after its background check, 38 s if saved before it.
- Wrapped surfaces are freeform patches, not editable features.
- The click count from scan to STEP was high (18) when last counted, before Scan to CAD and Scan
  Verdict were put on the Scan tab.
- More failures on real scans: "Real parts, as people use them" in SCAN-RESEARCH.md.

## Differences from upstream you may notice

- Scans, point clouds and designs have no size limit on the desktop.
- Fit Curves to Mesh Section on a mesh body uses the Scan workspace's section fit (within a scan's
  noise), not upstream's STL section fit (#20659). Four tests that fail on this path are listed in
  `tests/KNOWN_FAILING_TESTS`: three expect upstream's fit, and in one a moved component's mesh is
  cut in the wrong frame.
- A large mesh (over 50,000 triangles) is highlighted on the GPU rather than copied.

## Credits

- SolidCraft and its contributors: everything this builds on (MIT OR Apache-2.0; the look and the
  name under LICENSE-BRAND).
- [d0pawlus/SurfaceCraft](https://github.com/d0pawlus/SurfaceCraft) (MIT OR Apache-2.0): Wrap
  Scan's rounds and quad layout, the held mesh reduction, the handle closer and the hole filler's
  crossing test and membrane are adapted from it, and `tools/scan-corpus/fetch-artec-corpus.sh` is
  its script; see `attribution/pending/scan-wrap-scan.md` and `scan-surfacecraft-round-2.md`.
- "SurfaceCraft" elsewhere in `crates/scan` means this fork's author's own earlier, private app
  of that name, from which most of the scan tools were ported.
- The scans in the documentation videos are credited in `attribution/pending/` (T-LESS and YCB
  under CC BY 4.0, the Stanford 3D Scanning Repository, Smithsonian Open Access CC0).
