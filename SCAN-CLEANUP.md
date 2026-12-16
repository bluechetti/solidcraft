# Scan to CAD: clean-up audit (2026-11-29)

An audit of the fork's scan code on `scan-gaps` at `2ab4446ed4` plus the uncommitted working tree.
Nothing was deleted or changed by the audit; every item below is still to do.

Scope: 247 fork-added files, about 132,000 lines: `crates/scan`, the engine's `scan_*` commands and
schemas, the `ui-egui` scan dialogs and overlays, and the doc, mcp, geom, testkit, xtask and
solidcore additions. VR, XR, iOS and `vendor/` were left out.

Method: scripted sweeps over every file (lint allows, debug prints, commented-out code, panics,
public items with no references, identical function bodies, function lengths), with each hit read
by hand. It is pattern-based, not a line-by-line review, so near-duplicates that differ by a name
or a constant are not all found.

## 0. Found on the way: the engine's tests do not compile

`cargo check -p solidcraft-engine --tests` fails:

```
error[E0560]: struct `AnalysisColors` has no field named `deviation`
   --> crates/engine/src/view_palette_tests.rs:218:9
    = note: all struct fields are already assigned
```

`crates/color/src/analysis.rs:16` declares `pub deviation: [[f32; 3]; 5]`, and `Cargo.lock` holds one
`solidcraft-color`. The cause was not found. Until it is, the engine's test target is not linted and
its tests do not run.

**Solved in the second pass: the source is fine, the build directory is stale.** See "Second pass"
at the end.

## 1. Dead code and leftovers

Clean: the scan crate (all targets) and the engine library compile without warnings. No
commented-out code, no TODO/FIXME, no `dbg!`/`println!` outside tests and examples, no
`unwrap`/`expect`/`panic!` in non-test code, no `allow(dead_code)`, no stray temporary files.

### Safe to delete (no callers anywhere, tests included)

- `refine_net`, `crates/engine/src/cmd/scan_surface.rs:1102`
- `face_about`, `crates/scan/src/profile.rs:1466`
- the `lean_of` method, `crates/scan/src/reconstruct.rs:149`

### Check first

- `ScanSmooth`, `crates/engine/src/schema/scan.rs:1062`: no references. The `smooth` parameter
  documented at line 947 describes the same shape and may be meant to use it.
- Public functions only their own tests call: `even_spacing` (`crates/scan/src/constrain.rs:223`),
  `loop_through` (`crates/scan/src/pattern.rs:330`), `edge_deviation`
  (`crates/scan/src/boundary_face.rs:416`). Unwired features or leftovers.
- `roughness` (`crates/scan/src/symmetry.rs:553`) and `edge_mismatch` (`symmetry.rs:614`) have
  identical bodies and different doc comments. One is redundant, or one was meant to differ (a
  latent bug).
- `crates/scan/examples/flatten_bench.rs` says "Not committed" on its first line and is tracked.
- `crates/engine/src/cmd/scan.rs:4` and `crates/ui-egui/src/scan_workspace.rs:83` speak of "tools
  not built yet"; whether any placeholder is left was not checked.
- Two `eprintln!` in tests print bench numbers: `crates/scan/src/cage_fit.rs:563`,
  `crates/scan/src/network.rs:2126`.

### Keep

- `SCAN-FORK.md`, `SCAN-RESEARCH.md`, the three bench examples in `crates/scan/examples/`, and the
  fork's lines in `tests/KNOWN_FAILING_TESTS`. Fork-only: keep them out of upstream PRs.

## 2. Simplification with no behaviour change

### Identical helpers: one `pub(crate)` copy in `crates/scan/src/lib.rs`

| Helper | Copies |
|---|---|
| `unit(v: Vec3)` | `coil.rs:53`, `hole_form.rs:92`, `pipe.rs:77`, `reconstruct.rs:477`, `tubes.rs:155` |
| `pair(a, b)` (an edge's key) | `holes.rs:21`, `repair.rs:45`, `section.rs:121`, `selection.rs:70`, `subdivide.rs:38` |
| `solve3` | `inspect_plan.rs:125` copies `symmetry.rs:919`, already `pub(crate)` |
| `inside` and `to_segment` | `silhouette.rs:131,136`, `wheel.rs:124,129` |
| `to_plane` | `panel.rs:134`, `template.rs:182` |
| `cross` | `cage.rs:364`, `constrain.rs:282` |
| `beside` | `segment.rs:221`, `selection.rs:369` |

`net_fit.rs:138` also has a `unit`, of a number (clamped to 0..1): a different thing under the same
name; rename it when the others are folded.

### Engine (`crates/engine/src/cmd/`)

- `unused`: `scan_slice.rs:101`, `scan_split.rs:348`
- `scans`: `scan_align_passes.rs:104`, `scan_mesh.rs:60`
- `to_value`: `scan_plan.rs:56`, `scan_section_read.rs:31`
- `middle`: `scan_refit.rs:83` copies `crates/scan/src/align.rs:102`
- `scan_surface.rs:1085-1108`: six one-line functions forwarding to `solidcraft_scan::net`
  (`duplicate_line`, `remove_line`, `crease_line`, `uncrease_line`, `refine_net`, `creases`). If the
  UI may reach the scan crate only through the engine, a `pub use` does the same; check the layering
  rule first.

### UI (`crates/ui-egui/src/`)

- `wrap_point`: `dialogs_scan_free_form.rs:690`, `dialogs_scan_surface.rs:479`
- `scan_at`: `dialogs_scan_curve.rs:163`, `dialogs_scan_select.rs:434`
- `with_store`: `scan_paint.rs:118`, `scan_triangles.rs:37`
- `same_ends`: `dialogs_scan_surface.rs:2098` copies `crates/scan/src/network.rs:1787`
- Test fixtures: `dome_stl` (`dialogs_scan_free_form.rs:951`, `dialogs_scan_surface.rs:3386`),
  `tube_stl` (`dialogs_scan_curve.rs:352`, `scan_snap.rs:320`). Also in tests of the scan crate:
  `draw` (`fit.rs:1882`, `segment.rs:1545`), `snapper` (`network.rs:2035`, `symmetric.rs:463`).

### The single-slot caches

Nine are written out the same way (lock, compare the key, unlock, build, lock, store):

- `PIECES`, `SURVEY`: `crates/engine/src/cmd/scan_clean.rs:105,150`
- `PROJECTOR`: `crates/engine/src/cmd/scan_curve.rs:36`
- `TOPOLOGY`, `TREE`: `crates/engine/src/cmd/scan_select.rs:143,160`
- `LAST`: `crates/engine/src/cmd/scan_unseen.rs:55`, `crates/doc/src/scan_clean.rs:471`
- `STORE`: `crates/ui-egui/src/scan_paint.rs:116`, `crates/ui-egui/src/scan_triangles.rs:35`

One type replaces them:

```rust
pub(crate) struct OneSlot<K, V>(Mutex<Option<(K, Arc<V>)>>);
impl<K: PartialEq, V> OneSlot<K, V> {
    pub const fn new() -> Self { Self(Mutex::new(None)) }
    pub fn get_or_build(&self, key: K, build: impl FnOnce() -> V) -> Arc<V> {
        if let Ok(slot) = self.0.lock() && let Some((k, v)) = slot.as_ref() && *k == key { return v.clone(); }
        let built = Arc::new(build());
        if let Ok(mut slot) = self.0.lock() { *slot = Some((key, built.clone())); }
        built
    }
}
```

### Leave alone

The per-file `fn reply`, `fn run` and `fn tr`. Upstream has 169 of the same `reply`/`run` helpers in
its non-scan command files, and `tr` in its own dialogs: house style. Folding them would only widen
the fork's diff.

## 3. Idioms and anti-patterns

- **Cache keys by address.** `PIECES`, `SURVEY` and `PROJECTOR` key on
  `positions.as_ptr() as usize` and the length. `PROJECTOR` holds the mesh's `Arc`, so its address
  cannot be reused. `PIECES` and `SURVEY` hold only the result, so a new mesh of the same point count
  at the same address would be answered from the old entry. Hold the `Arc<Mesh>` in the slot, or use
  the fingerprint `mesh_key` that `TOPOLOGY` already uses (`scan_select.rs:145`). This one is a bug
  fix, not a zero-change refactor.
- **Parameters read twice.** The engine's scan commands use `p.get("…")` 159 times and `from_value`
  4 times, while `schema/scan*.rs` declares typed structs for the same parameters: two sources of
  truth, and the unused `ScanSmooth` is a symptom. Deserialising into the schema struct once per
  handler is cleaner; check how upstream's handlers do it before converting.
- **Errors flattened to strings.** The scan crate has 31 error enums of its own, but above it:
  73 `Result<_, String>`, 97 `EngineError::Other(…)`, 43 `map_err(|e| e.to_string())`,
  23 `map_err(Clone::clone)`. A `From` impl per scan error into `EngineError` lets `?` replace most.
- **Colliding names.** Two `FitError` (`fit.rs:172`, `cage_fit.rs:55`) and two `WrapError`
  (`wrap.rs:67`, `wrap_scan.rs:116`) in one crate.
- **A misleading `tr`.** `crates/ui-egui/src/dialogs_scan.rs:98` defines `tr` as `tr_label`; the other
  25 scan dialogs define it as `solidcraft_ui_text::tr`.
- **Long functions.** Of 2,662 non-test functions, 77 are over 100 lines and 11 over 200:

  | Lines | Function | Where |
  |---|---|---|
  | 348 | `remesh_offset` | `crates/scan/src/remesh.rs:385` |
  | 344 | `template_covering` | `crates/scan/src/wall_outline.rs:585` |
  | 334 | `export` | `crates/engine/src/cmd/scan_panel_export.rs:71` |
  | 320 | `extrude_it` | `crates/engine/src/cmd/scan_reconstruct.rs:1403` |
  | 314 | `review_rows` | `crates/ui-egui/src/dialogs_scan_template.rs:1053` |
  | 296 | `edit_surface` | `crates/engine/src/cmd/scan_surface.rs:665` |
  | 271 | `work` | `crates/doc/src/scan_clean.rs:531` |
  | 254 | `read_deviation` | `crates/engine/src/cmd/scan.rs:1267` |
  | 251 | `draw` | `crates/ui-egui/src/dialogs_scan_surface.rs:3127` |
  | 230 | `register` | `crates/scan/src/register.rs:939` |
  | 209 | `outline_of` | `crates/scan/src/profile.rs:1068` |

- **Long argument lists.** 15 functions carry `allow(clippy::too_many_arguments)`; most pass the
  same bundle (scan, tolerance, reach, bounds), which a small context struct would replace:
  `why_not` and `trimmed_to_region` (`cmd/scan.rs:1527,1810`), `added_face`
  (`cmd/scan_free_form.rs:283`), `drawings` (`cmd/scan_panel_export.rs:498`), `sketch_outlines` and
  `sketch_outlines_as` (`cmd/scan_reconstruct.rs:1123,1161`), `lean_slab`
  (`cmd/scan_reconstruct_shapes.rs:275`), `template_face` (`cmd/scan_template.rs:357`), `settle`
  (`scan/free_form.rs:133`), `solid` (`scan/furring.rs:1021`), `extrusions` and `stacked`
  (`scan/reconstruct.rs:498,773`), `refine` (`scan/register.rs:488`), `solve_network`
  (`scan/wrap_scan.rs:827`), `own_or_set` (`ui-egui/dialogs_scan_surface.rs:546`).

## 4. Structure and naming

- **Stale crate docs.** `crates/scan/src/lib.rs` documents 32 of its 72 modules. Not listed:
  boundary_face, cage, cage_fit, coil, constrain, defeature, face_options, furring, handles,
  hole_form, hull, inserts, inspect_plan, loft, markers, merge, metrology, net_fit, panel, par,
  pattern, pipe, progress, relate, remesh_area, selection, silhouette, stack, subdivide,
  surface_line, survey, symmetric, tubes, unseen, verdict, wall_outline, wheel, wrap, wrap_planes,
  wrap_scan. The `Cargo.toml` description still says "placing a scanned mesh".
- **Confusable module names.**
  - `wrap` (the Wrap Surface tool) / `wrap_scan` / `wrap_planes`: `wrap` → `wrap_surface`
  - `net` / `network` / `net_fit`
  - `fit` / `cage_fit`
  - `symmetry` (a scan's mirror plane) / `symmetric` (Free Form symmetry)
  - `pattern` (copies of Free Form faces), while Reconstruct's hole patterns are in `reconstruct.rs`
  - `inspect_plan` in the scan crate / `inspection_plan` in the engine and the UI
- **A flat crate.** 72 modules at one level. Grouped into directories, with `pub use` so every path
  still works:

  | Directory | Modules |
  |---|---|
  | `mesh/` | repair, reduce, denoise, remesh, remesh_area, subdivide, holes, handles, pieces, defeature, mirror_fill, poisson |
  | `place/` | base, place, align, register, symmetry, markers |
  | `fit/` | fit, relate, fillet, surface, patches |
  | `free_form/` | free_form, net, net_fit, network, cage, cage_fit, constrain, pattern, symmetric, boundary_face, face_options, merge, surface_edit, surface_line, wrap |
  | `reconstruct/` | segment, reconstruct, profile, chain, section, hole_form, pipe, tubes, coil, loft, stack, wheel |
  | `wrap_scan/` | wrap_scan, wrap_planes |
  | `check/` | deviation, verdict, survey, metrology, inspect_plan, unseen, surface_check |
  | `wall/` | template, wall_outline, panel, inserts, furring, silhouette |

  Left at the top: `lib.rs` (`Scan`, `UnionFind`, `welded`, the shared helpers), `par`, `progress`,
  `hull`, `selection`, `split`, `curve`, `flatten`.
- **Wall and furring code.** The `wall/` group is about 4,700 lines of one domain in the general
  crate. On its own it is easy to hold back from the upstream pieces.
- **Oversized files.** `profile.rs` (3,779), `reconstruct.rs` (3,177), `network.rs` (2,656),
  `wrap_scan.rs` (2,629), `panel.rs` (2,443); `dialogs_scan_surface.rs` (4,604, beside a submodule
  directory of three files); `cmd/scan.rs` (2,386: symmetry, placing, deviation and the primitive
  fits in one); `cmd/scan_tests.rs` (4,633).
- **Engine module names.** `scan_align_passes.rs` is mounted as `mod align`; the `#[path]` list at
  `cmd/scan.rs:2286-2373` goes out of order at the end (`refusal` after `wrap_scan`, then
  `surface`, `step_fit`, `survey`). `cargo xtask lists` was not run.
- **Keep the flat layout in the engine and the UI.** `scan_*.rs` with `#[path]` and
  `dialogs_scan_*.rs` follow upstream's own convention.

## Order of work

1. The engine test build (section 0).
2. The three dead items and the "check first" list (section 1).
3. The duplicated helpers (section 2), then `OneSlot` with the cache-key fix (section 3).
4. Names and the crate's docs; the directory regrouping alongside the upstream PR split.
5. Typed parameters and error conversions, once upstream's way is confirmed.

---

# Second pass (2026-11-29, later the same day)

Same tree: `scan-gaps` at `2ab4446ed4` plus 16 uncommitted files. Nothing was deleted or changed.

What this pass did that the first did not:

- parsed every fork-added Rust file (266 files, 133,937 lines) into items and test modules, so
  "used only by tests" and "outside tests" are counted, not estimated;
- compared function bodies with their names taken out, so copies under different names show;
- ran clippy on the scan, engine, doc, ui-egui, mcp, testkit and geom crates, all targets, in a
  clean build directory, and a second run with twenty stricter lints;
- read the uncommitted diff by hand;
- checked the non-Rust files: message catalogs, guide media, icons, fixtures, the MCP Python
  vocabulary, the command ids named in the docs.

Everything in the first pass still stands unless it is corrected below.

## 0. The engine test build: a stale build directory

`target/debug` holds three builds of `solidcraft-color`. Two of them (built 2026-11-28 15:40 and
15:45) have no `deviation` field. `crates/color/src/analysis.rs` is dated 2026-11-23 13:32, older
than those builds, so cargo takes them as fresh and never rebuilds. `solidcraft-theme` fails the
same way (`crates/theme/src/palettes.rs:531,566`), which the first pass did not see.

In a clean build directory the theme crate builds, and clippy passes on all seven crates with all
targets, tests included, without a warning. So there is nothing to fix in the source.

To clear it: `cargo clean -p solidcraft-color` (or `touch crates/color/src/analysis.rs`).

464 tracked files under `crates/` carry that same date. Any of them that changed and was put back
between two builds could be stale in the same way; a full `cargo clean` rules it out.

## 1. Dead code and leftovers

Confirmed clean by parsing: outside test modules the fork's files have no `unwrap`, `expect`,
`panic!`, `todo!` or `unreachable!`; the only prints are two in `xtask/src/scan_bench.rs` (a
command-line tool); the only `unsafe` is in `apps/solidcraft/src/native_signal_unix.rs` and
`apps/solidcraft-cli/src/scx_worker.rs`, neither of them scan code. No tracked temporary files; the
only untracked file is this one.

### Safe to delete (new)

- `fit_preview`, `crates/engine/src/cmd/scan.rs:976`: only two doc comments name it.
- `denoise_study`, `crates/engine/src/cmd/scan_mesh.rs:203`: only a doc comment names it.
- `let _ = v;`, `crates/scan/src/pipe.rs:118`: bind `let (u, _) = in_plane(axis)` instead.
- `let _ = t;`, `crates/scan/src/handles.rs:521`: the loop needs the index only in its filter;
  `triangles.iter().zip(&dead).filter(|(_, dead)| !**dead)` needs no silencing.

The first pass's three (`refine_net`, `face_about`, `lean_of`) are still there.

### Check first (new)

- **A threshold twice what its comment says.** `crates/engine/src/cmd/scan_reconstruct.rs:1515`
  works out `skin` as `profile::area(..).abs() * tolerance`. `profile::area` returns twice the area
  (see section 3); every other caller halves it. The comment says "a skin the scan's tolerance thick
  over its outline", which is half of what the code allows. Either the code or the comment is wrong.
- **Public functions only tests call**, each a short form of a fuller function the code uses:
  `dot_moved` (`crates/scan/src/network.rs:1036`), `prism_outlines` (`profile.rs:241`),
  `points_region` (`selection.rs:1300`), `deform_surface` (`crates/geom/src/deform.rs:450`),
  `crossing_count` (`repair.rs:230`, also one bench). Mark them `#[cfg(test)]` or have the tests
  call the fuller one. With the first pass's `even_spacing` and `edge_deviation` that makes seven.
- **An unused parameter silenced**: `let _ = app;` in `chosen_rows`
  (`crates/ui-egui/src/dialogs_scan_surface.rs:1883`) and at
  `crates/ui-egui/src/scan_markers.rs:81`. Drop the parameter unless a caller's table needs the
  shape.
- **Two commands for one job?** Upstream v0.51.2 has its own `scan.align` (3-2-1 datum alignment,
  `cmd/scan_align.rs`, `dialogs_scan_align.rs`). The fork has `scan.align_datum` ("Align to Datum
  Planes", `scan_align_passes.rs:63`). Decide which stays before upstreaming.
- **Four catalog keys spelt the other way**: `cmd.scan.panel_proposals`, `cmd.scan.panel_export`,
  `cmd.scan.furring`, `cmd.scan.furring_proposals`. The fork's other command keys are
  `cmd.scan_<name>`. Both spellings are looked up (`crates/ui-text/src/lib.rs:323`), so nothing is
  broken.
- **25 of the 96 `scan.*` commands are not named in the scan skill**
  (`skills/solidcraft-scan-to-cad/`), among them `scan.stack_it`, `scan.wrap_scan`, `scan.split`,
  `scan.flatten`, `scan.report` and `scan.unseen`. Meant, or behind?

### Keep (checked, not dead)

- **Catalog keys that no source file spells out** (117 of 955): `help.<command id>` keys are built
  from the id, and a label is translated by its English text, so a key such as
  `ui.ribbon_reconstruct` is in use although nothing names it. A key cannot be shown dead by
  searching for it.
- All 70 guide media files, the 6 icons, the fixtures, `tests/scan-cases` and the bench lock files
  are referenced.
- `_design`, `_begin`, `_end` in `crates/mcp/src/scx/prelude.py`: called by name from
  `sandbox.rs`.

## 2. Simplification with no behaviour change

### Corrections to the first pass's table

Four pairs were listed under one name but are copies under two names:

| First pass said | It is |
|---|---|
| `wrap_point` twice | `wrap_point` (`dialogs_scan_free_form.rs:690`) = `clicked` (`dialogs_scan_surface.rs:479`) |
| `middle` copies `align.rs:102` | `middle` (`scan_refit.rs:83`) = `centroid` (`scan/src/align.rs:102`) |
| `same_ends` twice | `same_ends` (`network.rs:1787`) = `same_edge_within` (`dialogs_scan_surface.rs:2098`) |
| `beside` twice | `beside` (`segment.rs:221`) = `neighbours` (`selection.rs:369`) |

### New families of copies

- **Distance from a point to a segment: 14 places.** Five named helpers: `to_segment`
  (`silhouette.rs:136`, `wheel.rs:129`), `off_segment` (`surface_line.rs:149`), `segment_distance`
  (`panel.rs:995`), `line_distance` (`wall_outline.rs:379`). Nine written inline:
  `boundary_face.rs:405`, `curve.rs:225`, `inspect_plan.rs:245`, `mirror_fill.rs:222`,
  `profile.rs:2252`, `reconstruct.rs:1588`, `split.rs:867` and `882`, `surface_line.rs:223`. One
  pair in `lib.rs` covers them:

  ```rust
  /// How far along `a`–`b` (0 to 1) the point nearest `p` lies.
  pub(crate) fn along_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
      let ab = b - a;
      let l2 = ab.dot(ab);
      if l2 > 0.0 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 }
  }
  pub(crate) fn off_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
      p.dist(a + (b - a) * along_segment(p, a, b))
  }
  ```

  and the same two for `Vec2`.
- **Two directions square to a normal: 9 places written by hand**, though `lib.rs:185` has
  `in_plane` (36 callers) and `Vec3::any_perp` exists (24 callers):
  `scan/src/section.rs:279`, `selection.rs:205` and `990`, `template.rs:175`, `wall_outline.rs:56`,
  `engine/src/cmd/scan_free_form.rs:520`, `scan_reconstruct.rs:657`, `scan_section_read.rs:55`,
  `ui-egui/src/dialogs_scan_surface.rs:3325`. Also a private `frame` in `inspect_plan.rs:50` that
  is `in_plane` by another route. The engine and UI sites need `in_plane` made `pub`.
- **A polygon's area: 5 versions.** `profile::area` (`profile.rs:1006`, twice the signed area),
  `chain::enclosed` (`chain.rs:190`, uncommitted), `area(&Run)` (`section.rs:310`), `area`
  (`engine/src/cmd/scan_fit_face.rs:166`), and `Ring::of` (`stack.rs`, uncommitted). See section 3
  for the one to keep.
- **A scan's surface area: 3 versions**, and a triangle's area written inline 26 times
  (`(b - a).cross(c - a).len() / 2.0`): `surface_area` (`base.rs`, uncommitted), `area`
  (`register.rs:934`), and the loop in `surface_centre` (`lib.rs:193`). Two methods on `Scan`
  replace them: `triangle_area(t) -> f64` and `area() -> f64`.
- `smallest_corner` (`reduce.rs:715`) = `smallest_angle` (`wrap_scan.rs:1486`).
- `kind_name` (`engine/src/cmd/scan_reconstruct.rs:386`) = `kind_name` (`scan_together.rs:37`):
  make it a method on `Shape` in the scan crate.
- `free_cut_name` (`scan_reconstruct.rs:2285`) and `free_hole_name` (`:2485`) differ in one call:
  `fn free_name(s: &Session, base: String) -> String`.
- `gpu_marks`: `dialogs_scan.rs:199` = `dialogs_scan_flatten.rs:172`, and
  `dialogs_scan_clean.rs:234` = `dialogs_scan_split.rs:347`.
- **`CleanStep` has three matches over the same eight variants** (`command`, `title`, `base_name`,
  `crates/doc/src/scan_clean.rs:165-200`). One match returning the three together keeps a new step
  to one line:

  ```rust
  fn names(&self) -> (&'static str, &'static str, &'static str) {
      match self {
          CleanStep::RemoveFloating { .. } => ("scan.remove_floating", "Remove Floating Pieces", "RemoveFloating"),
          // ...
      }
  }
  pub fn command(&self) -> &'static str { self.names().0 }
  ```

- **"Cancel the sketch if drawing failed" is written out 6 times**:
  `scan_reconstruct_shapes.rs:43, 209, 357, 472, 596` and `scan_fit_face.rs:70`.

  ```rust
  fn drawn_or_cancelled<T>(s: &mut Session, drawn: Result<T>) -> Result<T> {
      if drawn.is_err() {
          let _ = run(s, "sketch.cancel", json!({}));
      }
      drawn
  }
  ```

- **"Inside an even or odd number of the other loops" is worked out 3 times**: `slice`
  (`stack.rs`), and `lean_slab` and `material_in_section` (`scan_reconstruct_shapes.rs`,
  uncommitted). One `profile::loops_around(rings, point) -> usize` serves all three. The same two
  files also each hold the "nearest ring by middle and size" cost (`matched` in `stack.rs`, the
  `cost` closure in `lean_slab`).
- **Test fixtures copied between test files**: `subdivided` (4 engine test files, two versions),
  `field` (`network.rs:2011` = `symmetric.rs:438`; `surface.rs:317` = `surface_edit.rs:486`),
  `cuboid` (`lib.rs:355` = `loft.rs:569`), `dome`, `turned`, `positions_of`, `volume`. With the
  first pass's `dome_stl`, `tube_stl`, `draw` and `snapper`: one `#[cfg(test)] mod fixtures` in the
  scan crate and one shared helper module for the engine's scan tests.
- **8 clones that are not needed** (clippy's `redundant_clone`):
  `engine/src/cmd/scan_furring.rs:183`, `scan_plan.rs:293, 313, 359`,
  `scan_reconstruct_shapes.rs:240`, `scan_section_read.rs:210`, `scan_thickness.rs:106`,
  `scan/src/panel.rs:687`.

### Leave alone (house style, counted this time)

- State in `thread_local!` (29 blocks in the scan UI; upstream's UI has 55).
- `let _ = app.run(..)` in the UI (upstream has 236).
- `Result<_, String>` in dialogs (91): these are messages a dialog holds to show.

## 3. Idioms and anti-patterns

- **`profile::area` returns twice the area.** Its doc says so, its name does not, and every caller
  must remember to halve it; one does not (section 1). Rename it `twice_signed_area`, or better
  return the signed area and drop the `/ 2.0` at the callers that halve. The second is a
  behaviour change only at `scan_reconstruct.rs:1515`, which needs deciding anyway.
- **The numbers in the first pass's error paragraph were too high.** Outside tests:
  `Result<_, String>` is 8 in the scan crate (`profile.rs` 5, `loft.rs` 2, `stack.rs` 1), 10 in the
  engine and 5 in mcp; the other 91 are the dialogs above. `EngineError::Other` 97,
  `map_err(|e| e.to_string())` 43, `map_err(Clone::clone)` 22. The `From` impls are still the fix,
  for a smaller job.
- **Parameters read by hand: 213 `p.get(..)`** outside tests against 3 `from_value` (the first pass
  counted 159).
- **A failure turned into "nothing found".** `with_shown(..).unwrap_or_default()` at
  `scan_reconstruct_shapes.rs:200` and `316`: a body that is not a scan gives no runs and the
  command goes on to say the slab has no outline. Line 163 of the same function already turns the
  same `None` into "is not a scan". There are 114 `unwrap_or_default()` outside tests; these two
  are the ones read.
- **Module paths by counting `super`.** 88 `super::super::` and 5 `super::super::super::` outside
  tests, 25 of them in `scan_reconstruct_shapes.rs`. `use crate::sketch_store;` and
  `use crate::cmd::scan::{section, with_shown};` at the top say where things are and survive a
  move.
- **The uncommitted Stack It work** (`scan_reconstruct_shapes.rs`, `stack.rs`):
  - `stack_it` carries ten running totals in three tuples
    (`feature, sketch, made, lines, arcs, depth`, `empty, straight, leaned`, `skipped`). A
    `struct Tally` with a `note(&self) -> String` method takes the totals and the 25 lines that
    turn them into words.
  - `lean_slab` takes 8 arguments (the 16th `allow(clippy::too_many_arguments)`), and passes loops
    about as `(usize, i64, Outline)` and `(usize, i64, Vec<(Outline, bool)>)`. A
    `struct Loop { inside: usize, taper_centideg: i64, outline: Outline }` names the fields; the
    `bool` is always `true` where it is built.
  - `Slab` has a field `leans` and a method `leans(tolerance)`. Call the method `is_tapered`.
  - `LEAST_PROFILE_TOLERANCES` is used as a length (a loop's length, `:317`) and squared as an area
    (`:217`): two constants.
  - `slice` returns `(f64, usize, Vec<Ring>)` where the `usize` is the `Vec`'s length, and `Slice`
    keeps both `loops` and `rings`.
  - `planes_anywhere` (`base.rs`) keys a map by `(i32, i32, i32, i64)` to `(f64, usize, f64)`:
    a `struct Bin { area, seed, seed_area }` reads better than `bin.0`, `bin.1`, `bin.2`.
- **Stricter lints, for what they are worth.** They are not the project's lints, and upstream's own
  crates score more per line. In the fork's files: 111 hits. Besides the 8 clones: 8 matches with
  identical arms, 3 functions that wrap a value in `Option` or `Result` they never fail with
  (`scan/src/fit.rs:449`, `ui-egui/src/dialogs_scan_select.rs:421`,
  `dialogs_surface_check.rs:144`), 5 dialog structs with more than three `bool`s.
- **Long functions, recounted.** Of 2,965 functions outside tests, 96 are over 100 lines and 14
  over 200. Missing from the first table: `read_signed` (344, `scan/src/reconstruct.rs:2306`),
  `fair_corners` (305, `wrap_scan.rs:1595`), `drawings` (202, `scan_panel_export.rs:498`).

## 4. Structure and naming

- **`scan_align_tests.rs` does not test `scan_align.rs`.** `cmd/scan_align.rs` is upstream's
  (`scan.align`). The fork's alignment code is `scan_align_passes.rs`, mounted as `scan::align`,
  with its tests in `scan_align_tests.rs`. Rename the tests `scan_align_passes_tests.rs` and the
  module `align_passes`.
- **Commands registered away from their code.**
  - `cmd/scan.rs` registers Clean Up, Repair, Fill Holes, Remove Markers, Remove and Fill, Reduce
    and Remove Floating Pieces; `scan_clean.rs` registers none.
  - `scan.section` is registered in `scan_section_read.rs`; `scan_section.rs` registers none.
  - `scan.register` ("Align to Scan") is in `scan_mesh.rs`, not with the other alignments.
  - `scan.verdict` and `scan.known_size` are in `scan_plan.rs`.
  - `scan.panel_proposals` is in `scan_template.rs`; `scan.panel_export` has its own file.
- **One tool, two names.** The ribbon says "Rebuild" (`ui.ribbon_reconstruct`); the command, its
  files and the skill say "Reconstruct"; the guide page uses both (5 and 4 times).
- **Overworked words.** `area` is the name of 14 different functions and closures in the scan
  crate (a polygon's, a triangle's, a scan's, a group's). `lean` now has `Lean`, `Leaned`,
  `LeanSlab`, `lean_slab`, `leans`, `leans()` and the dead `lean_of`. `line_distance`
  (`wall_outline.rs:379`) measures to a segment.
- **Crate docs, recounted.** `crates/scan/src/lib.rs` leaves 38 of its 72 modules out.
- **Not scan, but on this branch.** The added files include `native_signal_unix.rs`,
  `scx_worker.rs`, `crates/mcp/src/scx/`, `tablet.rs`, `stereo.rs`, `second_view.rs` and
  `crates/workspace-hack`. Keep them out of the scan pieces when upstreaming.
- **Format-only hunks in the uncommitted work.** `scan_section.rs` is changed only by a line
  wrap, and `stack.rs` and `scan_reconstruct.rs` have the same beside real changes: the commit
  before was not run through `cargo fmt`. Format in a commit of its own.

## Order of work, revised

1. `cargo clean -p solidcraft-color`, then run the engine's tests: they have not run since the
   stale build appeared.
2. Decide `scan_reconstruct.rs:1515` (the doubled threshold), then make `profile::area` return the
   area.
3. Delete: the five dead functions and the two silenced bindings.
4. Fold the copies: the first pass's helpers, then the segment distance, `in_plane`, the areas,
   and the test fixtures.
5. Tidy the uncommitted Stack It work before it is committed (`Tally`, `Loop`, the names).
6. Renames (`scan_align_passes_tests.rs`, "Rebuild" or "Reconstruct") and the crate docs; the
   directory regrouping alongside the upstream split.
7. Typed parameters and error conversions.

---

# Third pass (2026-11-29, evening)

Tree: `scan-gaps` at `43506c831c` (five commits after the first two passes) plus uncommitted work.
Nothing was deleted or changed by this pass.

**Nothing from the first two passes has been applied.** Every item above is still open: the five
dead functions, `ScanSmooth`, the seven test-only public functions and all the copies are where they
were. Line numbers above have drifted in the files the five commits touched.

**The tree moved under the audit.** At the start two files were modified (`cmd/scan.rs`,
`scan/src/fit.rs`); by the end five were (`scan_reconstruct.rs`, `scan_reconstruct_shapes.rs` and
`stack.rs` too). Another session is editing. The three later files were not read in their new state.

What this pass did that the others did not:

- read the fork's changes **inside upstream files** (322 files outside `vendor/`, 20,677 added
  lines); the first two passes looked only at files the fork added;
- looked for unused enum variants, struct fields, constants and types, not only functions;
- looked for **blocks** repeated inside functions (seven lines or more), not only whole functions;
- checked every command against the help list, the catalogs, the ribbon, the tests, the skill and
  the book;
- checked doc links, ignored tests, environment switches, unused dependencies and the Python files;
- read the uncommitted cylinder work (`hole_by_sections`) by hand.

## 0. Found on the way

- **Three help texts without an entry in the help list.** `help.scan.thread_it`,
  `help.scan.tubes_it` and `help.scan.tolerance` are in `assets/locales/pending/`, and none of the
  three ids is in `DOCUMENTED` (`crates/ui-egui/src/command_help.rs`).
  `every_help_message_is_for_a_documented_command` compares the two sets for equality, so it
  should fail. `scan.to_cad` and `scan.verdict` are on the ribbon (`workspace.rs:981`, `:1047`)
  with no help at all, which `every_toolbar_command_has_help` should refuse unless they are marked
  planned. **Not confirmed by a run:**
  `cargo test -p solidcraft-ui-egui --lib command_help` did not compile in `target/debug`, on the
  stale `solidcraft-color` of the second pass and a second stale crate, `solidcraft-control`
  (`no method named on_progress` on `Ticket`; the source has it at `crates/control/src/cancel.rs:89`).
  So `cargo clean -p solidcraft-color -p solidcraft-control` comes first, and the UI crate's tests
  have not run in this build directory since those went stale.
- **Redefine knows six of the eight clean steps.** `crates/engine/src/cmd/edit.rs:3302` lists
  `scan.remove_floating`, `fill_holes`, `reduce`, `repair`, `denoise` and `remesh` by hand.
  `CleanStep::command()` has eight: `scan.remove_markers` and `scan.remove_and_fill` are missing.
  Either those two steps cannot be redefined on purpose, or the list was not kept up. Asking
  `CleanStep` for the list (section 2) settles it either way.

## 1. Dead code and leftovers

Clean again: no ignored tests in scan code, no `should_panic`, no tracked temporary or backup
files, no build flags, environment switches only in the bench examples, no unused dependency in the
scan, engine, doc, mcp or testkit crates (`cargo machete`). The sweep for unused variants, fields,
constants and types found only `ScanSmooth`, already listed.

### Safe to delete (new)

- `solve6`, `crates/scan/src/segment.rs:557`: the same lines as `fit::solve_linear` with 6 written
  for `N`. Make `solve_linear` `pub(crate)` and call it.
- The doc link to `EDGE_SHARE`, `crates/scan/src/panel.rs:289`: no such constant; only `EDGE_BAND`
  exists. Fix the comment.

### Check first (new)

- `solve_dense`, `crates/scan/src/relate.rs:440`: a private copy of the `pub(crate)` one at
  `lib.rs:288`, written a little differently (same arithmetic in the same order). `align.rs`,
  `coil.rs` and `fillet.rs` already call the shared one.
- **Commands no test names**: `scan.fit_cone`, `scan.fit_torus`, `scan.furring`,
  `scan.furring_proposals`, `scan.mesh_from_points`, `inspect.surface_check`, `view.show_hide`.
  The scan crate's own tests may cover the mathematics; nothing runs the command.
- **31 of the fork's 103 commands are not in the scan skill** (the second pass counted 25), now
  with `scan.stack_it`, `scan.wrap_scan`, `scan.remove_markers`, `scan.remove_and_fill`,
  `scan.clean_up` and the five `inspect.*` commands.
- `view.show_hide` is registered in a file the fork added and nothing in the UI names it.

### Keep (checked, not dead)

- The 215 functions of `examples/demo/doc_shots.py` and the helpers of `prelude.py`: called by
  name.
- Schema fields nothing reads as a field (`keep_half`, `check_within`, `discard_edits`, the
  variants of `ScanAlignMethod`): the handlers read them by their string names.
- Dated notes in comments ("a car wheel's stud holes, 2026-11-29"): upstream's own files have 36;
  house style.

## 2. Simplification with no behaviour change

### In upstream files (each of these also shrinks the merge surface)

- **The scan's view state is ten fields on `Session`, each written out in six places.**
  `crates/engine/src/lib.rs` adds `scan_deviation`, `hole_table`, `inspection`, `scan_shapes`,
  `scan_survey`, `scan_verdict`, `scan_selection`, `cloud_selection`, `cloud_index` and
  `scan_base_cycle` to the struct, to `new`, to the copy made for computing, and three times over
  in `accept_commands`. One struct holds them:

  ```rust
  /// What the scan tools last read, for the viewport and dialogs. Not design, not an undo step.
  #[derive(Default, Clone)]
  pub struct ScanView {
      pub deviation: Option<Arc<cmd::scan::DeviationMap>>,
      pub shapes: Option<Arc<cmd::scan::reconstruct::ScanShapes>>,
      // ...
  }
  impl ScanView {
      /// What a copy made for computing starts with.
      fn carried(&self) -> Self { /* the five that go with the copy */ }
      /// Take from `computed` what its commands changed since `source`.
      fn adopt(&mut self, source: &Self, computed: Self, design: &Session) { /* ... */ }
  }
  ```

  Upstream's `Session` then gains one field, `scan: ScanView`, and three one-line calls.
- **Four closures that are one function.** `accept_commands` (`lib.rs:4364-4374`) defines `at`,
  `picked`, `chosen` and `indexed`, the same body for four types:

  ```rust
  fn replaced<T>(was: &Option<Arc<T>>, now: &Option<Arc<T>>) -> bool {
      was.as_ref().map(Arc::as_ptr) != now.as_ref().map(Arc::as_ptr)
  }
  ```

- **The clean steps listed by hand** in `edit.rs:3302` (section 0): a
  `CleanStep::COMMANDS: &[&str]` beside `command()` and `|| CleanStep::COMMANDS.contains(&cid)`.
- **"This dialog only closes" is matched three times** in `dialogs.rs` (`action_labels` `:5522`,
  `has_ok` `:5648`, `enter_applies` `:6348`), each naming `ScanSurvey`, `ScanVerdict` and
  `ScanAlignChoose`. One `fn only_closes(kind: &Kind) -> bool`.
- **Two lists of the scan dialogs that must be kept alike.** `works_on_the_scan`
  (`dialogs.rs:1855`, 22 kinds) and `scan_card` (`:5486`, 28 kinds) differ by six kinds. Write the
  second as the first plus those six, so a new tool is added once.

### In the scan crate

- **Eight linear solvers.** `solve_linear<N>` (`fit.rs:1395`), `solve<N>` (`constrain.rs:372`),
  `solve6` (`segment.rs:557`), `solve3` (`symmetry.rs:919`), `solve3` (`inspect_plan.rs:125`),
  `solve4` (`wrap_scan.rs:485`, right-hand sides are points), `solve_dense` twice. One
  `solve_linear<N>` and one `solve_dense` in `lib.rs` cover all but `solve4`.
  **Correction to the first pass:** the two `solve3` are not copies. `symmetry.rs` calls a
  determinant under 1e-30 singular; `inspect_plan.rs` scales the limit by the matrix. Folding
  those two changes which near-singular systems are refused, so it is not a zero-change step.
- **The 3 × 3 sum of products is written out 27 times** (26 committed, one more in the
  uncommitted `hole_by_sections`): the loop
  `for (row, di) in m.iter_mut().zip(d) { for (cell, dj) in row.iter_mut().zip(d) { *cell += di * dj } }`
  in `fit.rs` (5), `fit/points.rs` (2), `base.rs` (2), `register.rs` (2), `poisson.rs`,
  `flatten.rs`, `mirror_fill.rs`, `symmetry.rs`, `place.rs`, `surface.rs`, `free_form.rs`,
  `selection.rs`, `segment.rs`, `surface_line.rs`, `net_fit.rs`, `stack.rs`, `markers.rs`,
  `split.rs`. Most are followed by `inertia::principal`.

  ```rust
  /// The sum of `w · v vᵀ` over `vectors`: what `inertia::principal` reads the directions from.
  pub(crate) fn spread(vectors: impl IntoIterator<Item = (Vec3, f64)>) -> [[f64; 3]; 3]
  /// The points' middle and their spread about it.
  pub(crate) fn spread_about_middle(points: &[Vec3]) -> Option<(Vec3, [[f64; 3]; 3])>
  ```

  `plane_through` (`free_form.rs:548`), the head of `quadric_spread_of` (`segment.rs:516`) and
  `net_fit.rs:99` are the second one, line for line.
- **Five circle fits**: `kasa` (`fit.rs:1376`, weighted), `kasa` (`constrain.rs:545`),
  `fit_circle` (`panel.rs:140`), `circle_through` (`profile.rs:1283`), `circle_fit`
  (`chain.rs:200`). All are the linear fit on squared distances; they differ in when they give up
  and in whether they refine afterwards. The two named `kasa` can share one now. The rest are a
  "check first": one fit with the refinement as a second step is the goal, but the give-up limits
  differ, so results at the edge would move.

### In the engine and the UI

- **Two replies that are one.** `ScanAlignModelResult` (`schema/scan_align_passes.rs:180`) and
  `ScanRegisterResult` (`schema/scan_mesh.rs:43`) have the same fields but one (`model` / `to`),
  and `scan_align_passes.rs:414` and `scan_mesh.rs:109` fill them with the same 14 lines. One
  struct with `#[serde(flatten)]` for the shared part, and one `fn aligned_reply(found, feature)`.
- **The wheel is read three times.** `dialogs_scan_select.rs:176`, `dialogs_scan_surface.rs:2230`
  and `:2269` each walk `egui::Event::MouseWheel`, turn lines and pages into points and add them
  up; they differ only in which keys must be held.
  `fn wheel_points(ctx, line: f32, held: impl Fn(&egui::Modifiers) -> bool) -> Option<f32>`.
  `navigation.rs:317` already converts the units and may serve.
- **"Show what is kept, or start the job, or take its result" is written three times**:
  `dialogs_scan_patches.rs:123-150`, `dialogs_scan_template.rs:305-330`,
  `dialogs_scan_free_form.rs:225`. `scan_job` has `spawn` and `poll`; it wants one more function
  that holds the `shown` / `pending` pair and does this dance.
- **The tests wait for those jobs with the same kind of loop nine times** (`for _ in 0..500 {
  h.frames(1); if done { break } sleep(10 ms) }`): `dialogs_scan_clean.rs:1006`, `dialogs_scan_patches.rs:423`,
  `dialogs_scan_free_form.rs:1046`, `dialogs_scan_reconstruct.rs:457`, `dialogs_scan_run.rs:947`,
  and four in `dialogs_scan_denoise.rs`. One test helper `frames_until(&mut h, |app| ..)`.
- **`PAINT_MOST = 1_000_000` three times**: `scan_dots.rs:28` (public), `scan_regions.rs:28`,
  `scan_selection.rs:24`. Use the public one.
- Shorter repeats worth a look when the file is next open: `scan_reconstruct_anchor.rs:102` and
  `:175` (9 lines), `scan_reconstruct.rs:2871` and `:2969` (8), `doc/src/scan_clean.rs:767` and
  `:789` (8), `scan_template.rs:157` and `:942` (7), `network.rs:1404` and `:1984` (9),
  `dialogs_scan_survey.rs:48` and `dialogs_scan_verdict.rs:53` (9), `dialogs_scan_section.rs:107`
  and `dialogs_scan_sections.rs:90` (7).

## 3. Idioms and anti-patterns

- **A quarter of the scan crate's public items are public for nobody.** 120 of its 690 top-level
  `pub` items are never named outside the crate (most in `furring.rs`, `profile.rs`,
  `reconstruct.rs`, `panel.rs`, `network.rs`). The compiler does not report an unused `pub` item,
  which is why three passes of searching were needed to find eight dead functions. Made
  `pub(crate)`, the compiler reports them from then on. This is the one change that keeps the
  crate clean without another audit. (In the UI crate it is 80 of 190.)
- **The uncommitted cylinder fallback** (`cmd/scan.rs:2024`, `fit.rs:346`):
  - It throws the first refusal away. When the grown fit and the cuts both fail, the user is told
    only "no fit", not why the first was refused. It also looks up the picked point for every
    kind of shape, fitted or not. Cleaner:

    ```rust
    let fitted = match fitted {
        Err(refused) if kind == Kind::Cylinder => point
            .or_else(|| picked_point(s, &mesh.body))
            .and_then(|at| fit::hole_by_sections(&scan, at, tolerance).ok())
            .ok_or(refused),
        other => other,
    };
    ```

    This changes which message is shown when both fail; say so in the commit.
  - `hole_by_sections` passes a cut about as `(Vec3, f64, f64, Vec<usize>)` and the best one as
    `Option<(Vec3, (Vec3, f64, f64, Vec<usize>))>`, read as `found.2` and `b.1.2`. A
    `struct Cut { centre: Vec3, radius: f64, rms: f64, triangles: Vec<usize> }`.
  - `HOLE_REACH * extent * 0.05`: the twentieth is explained in the doc of `HOLE_REACH` but is a
    bare number in the code. A constant of its own.
  - Its tests are a second test module in `fit.rs` (`hole_wall_tests`, beside `tests`).
    `reconstruct.rs` and `scan_deviation.rs` have two as well. One per file.
- **Behaviour decided by the spelling of a command id.** `id.starts_with("scan.")` chooses
  behaviour in five places: `ui-egui/src/lib.rs:2219` (a "nothing changed" note becomes a status
  line), `control_job.rs:443` (runs beside the window), `edit.rs:3322` (drops `in_place`),
  `scan_made_from.rs:25`, and a test. `inspect.surface_check` or a renamed command silently gets
  the other behaviour. A function per question on the command (`made_from_a_scan(id)`,
  `heavy(id)`) in one place says what is meant.
- **One dialog, fourteen tools, seven tables keyed by string.** `dialogs_scan_run.rs` matches on
  the command id in five places (`:204` title, `:265` inputs, `:310` and `:662` rows, `:746`
  parameters), and keeps two more lists of ids (`COMMANDS`, `PLACING`), for its 14 commands. A table of rows, one per tool, keeps a tool's facts together:

  ```rust
  struct Tool { id: &'static str, title: &'static str, placing: bool, heavy: bool,
                rows: fn(&mut SolveApp, &mut egui::Ui, &mut ScanRun) -> bool,
                params: fn(&SolveApp, &ScanRun) -> Value }
  const TOOLS: &[Tool] = &[ /* one line per tool */ ];
  ```

- **Every command now runs inside the scan crate's progress reporter.** `Session::execute`
  (`engine/src/lib.rs:3544`) wraps each command, scan or not, in
  `solidcraft_scan::progress::reporting`. It works, but the general command path now depends on
  the scan crate for something that is not about scans. `progress` belongs beside the kernel's
  `watch`, which it feeds.
- **`crates/doc` depends on `crates/scan`** (`doc/Cargo.toml:20`), so the document model cannot be
  built without the scan mathematics. If the planned `scan` feature is to switch the crate off,
  this edge and the hooks in `lib.rs`, `dialogs.rs` and `format.rs` are what it must gate. There is
  no `cfg(feature = "scan")` anywhere yet.

## 4. Structure and naming

- **Two ways to make a scan dialog.** 32 tools have a `Kind` variant each, and each variant is
  named in eight tables across `dialogs.rs` and `dialogs_dense.rs` (the enum, `start`, `title`,
  `commands`, `command`, `rows`, `works_on_the_scan`, `scan_card`): about 230 lines inside
  upstream's two largest dialog files. 14 more tools share the one `Kind::ScanRun`. The per-tool
  variants are upstream's way; `ScanRun` is the fork's and costs upstream's files nothing per
  tool. New simple tools belong in `ScanRun`; whether to move simple old ones (`ScanFloating`,
  `ScanHoles`, `ScanReduce`, `ScanCleanUp`, `ScanDenoise`) is a question for the upstream split.
- **The largest edits inside upstream files** (added / removed lines). These were listed, not read
  line by line; each is a place a release merge can conflict:

  | File | Lines | What |
  |---|---|---|
  | `crates/viewport-gpu/src/view.rs` | +845 / −117 | |
  | `crates/kernel/src/meshbody.rs` | +824 / −215 | welding and winding rewritten in parallel; `MAX_TRIANGLES` 20 → 250 million; outlines |
  | `crates/geom/src/simplify.rs` | +819 / −3 | |
  | `crates/ui-egui/src/viewport.rs` | +679 / −40 | |
  | `crates/io/src/design.rs` | +302 / −52 | |
  | `crates/ui-egui/src/dialogs.rs` | +286 / −15 | the tables above |
  | `crates/io/src/ply.rs` | +275 / −21 | |
  | `crates/engine/src/lib.rs` | +211 / −9 | the view state above |

  `meshbody.rs` is a rewrite in place of upstream's code, not an addition beside it. New code in a
  file of the fork's own (`meshbody_weld.rs`, `meshbody_outline.rs`), called from a few changed
  lines, would merge without conflict. Not all 20,677 lines are scan work: `blend_corner.rs`
  (+708), `agent_chat/` and `sketch_constraints.rs` are other projects on this branch.
- **`fit` is half a directory.** `crates/scan/src/fit.rs` (2,078 lines, growing) has one submodule,
  `fit/points.rs`. The cylinder work is the natural second: `fit/cylinder.rs` for `cylinder`,
  `CylinderState`, `hole_by_sections` and its constants and tests.
- **One label, two commands**: "Align" is `scan.align_scans` and `solid.align`; "Reduce Mesh" is `scan.reduce` and `mesh.reduce`. The
  command search shows two rows that read the same.
- **Commands without help that the ribbon or a dialog shows**: `scan.to_cad`, `scan.verdict`,
  `scan.wall_thickness`, `scan.align_datum`, `scan.section`, `scan.panel_export`,
  `scan.panel_proposals`, `scan.add_face`, `scan.mirror_free_form`. Agent-only ones (`scan.bases`,
  `scan.plan`, `scan.plan_region`, `scan.known_size`, `scan.edit_net`) need none, but nothing
  marks them agent-only: `workspace::AGENT_ONLY` has three ids and no `scan.*`.
- Still true from before: the crate's description ("placing a scanned mesh"), the 38 modules
  missing from its docs, `scan_align_tests.rs` testing `scan_align_passes.rs`.

## Order of work, third revision

1. `cargo clean -p solidcraft-color -p solidcraft-control`, run `cargo test -p solidcraft-ui-egui --lib command_help`, and settle the help list (section 0).
2. Decide the two missing clean steps in `edit.rs`.
3. Before committing the cylinder work: keep the first refusal, `struct Cut`, one test module.
4. Everything in the second pass's order, unchanged (the doubled threshold, the dead functions,
   the copies).
5. New copies: `solve6`, `solve_dense`, then `spread` (27 sites), the wheel, the job dance, the
   reply struct.
6. `ScanView` on `Session` and the small `dialogs.rs` helpers: do these before the next upstream
   tag is merged, since they make that merge smaller.
7. `pub` → `pub(crate)` across the scan crate, and delete what the compiler then reports.
8. The table for `dialogs_scan_run.rs`; `fit/cylinder.rs`; `progress` out of the scan crate.

---

# Fourth pass (2026-11-29, night)

Tree: `scan-gaps` at `43506c831c`, the same commit as the third pass, with nine uncommitted files
(Stack It along a direction, the cylinder fit from several starts, the bench report). Nothing was
deleted or changed by this pass.

**Nothing from the first three passes has been applied.** The dead functions, `ScanSmooth`,
`solve6` and the copies are all where they were.

What this pass did that the others did not:

- read, line by line, the fork's rewrites inside upstream files that the third pass only listed:
  `kernel/src/meshbody.rs`, `geom/src/simplify.rs`, `viewport-gpu/src/view.rs`,
  `ui-egui/src/viewport.rs`, and the changed lines of `io/src/design.rs` and `io/src/ply.rs`;
- ran the project's own rule checks: `cargo xtask lists`, `mesh-decisions`, `layers`,
  `app-geometry`, `ui-containers`, `skills`, `icons`;
- compared every scan command's schema with the keys its handler reads, both ways;
- compared constants across files (same name and value; same name, different value);
- listed every global and thread-local in the scan code;
- looked for doc comments cut off from their item by code put in between;
- read the uncommitted diff again (it changed since the third pass).

## 0. Found on the way

- **`cargo xtask mesh-decisions` fails on committed code**, so `cargo xtask ci` fails before any
  push:

  ```
  NEW: crates/engine/src/cmd/scan_reconstruct_shapes.rs:thread_it decides with a mesh (.triangles, .mesh(t))
  ```

  `thread_it` (`:787`) takes the scan's extent along the thread's axis from
  `shown_mesh(..).positions`. It is a scan's own mesh, which the rule allows, but it reaches it
  by the route the check refuses. The other commands in the file go through
  `with_shown(s, &scan, |pos, tri| ..)` and the scan crate, and pass. The same lines through
  `with_shown` give the same numbers.
- **Two overlays share one id.** `SHADE_CLOUD_ID` in `dialogs_scan_free_form.rs:124` and `CLOUD_ID`
  in `scan_regions.rs:22` are both `u64::MAX - 8`. The renderer keeps what it uploaded by that id
  (`viewport-gpu/src/view/clouds.rs:230-247`), so with Free Form's colouring and Find All's regions
  shown in one frame, each replaces the other's upload (or, at equal versions, one is drawn from
  the other's buffers). Not confirmed by a run. The ids are numbered by hand in 15 files, 20 of
  them (`u64::MAX - 1` to `- 31`); see section 2.
- **The bench report says one case left its lock**: `docs/parity/report.md` (uncommitted, made by
  `cargo xtask scan-bench --full`) lists `flange/s0.02-turned-25` as differing from
  `tests/scan-bench.lock.macos-aarch64.json`. Either the cylinder change moved it and the lock wants
  blessing, or it is a regression. Decide before committing.
- `cargo xtask app-geometry` passes with three stale lines about functions the fork removed:
  `TriMesh::to_mesh`, `finish_mesh`, `weld_mesh` (`xtask/app-geometry.txt:1022, 1024, 1027`).
- `cargo xtask ui-containers` fails on `apps/solidcraft-ios/src/ai.rs` and `files.rs` (raw
  `egui::Window`): not scan code, but on this branch.
- Passed: `lists`, `layers`, `skills`, `icons`. No scan command is left in
  `schema/unconverted.txt`. No literal colour in the scan UI. No per-bug test file. Every scan test
  asserts something.

## 1. Dead code and leftovers

### Safe to delete (new)

- **A loop that never runs**, `crates/io/src/design.rs:586-588`: `encode_mesh` returns early for a
  mesh with normals (`encode_shaded_mesh`), then still ends with
  `for value in mesh.corner_normals.iter() { .. }`, which is empty by then.
- **Seven doc comments on the wrong item.** Code was put between a doc comment and its item, so
  the comment now opens the new item's docs and the old item has none:

  | Where | The comment that was cut off | Now sits on |
  |---|---|---|
  | `geom/src/simplify.rs:69` | "[`levels`], in pieces of about `piece` triangles…" (for `levels_in_pieces`) | `clustered` |
  | `ui-egui/src/viewport.rs:4870` | "The model's extent: bodies … and sketches." (for `model_bounds`) | `body_box` |
  | `ui-egui/src/viewport.rs:18084` | "…See-through bodies keep the CPU feedback…" (for `whole_body_highlights_reuse…`) | the test `a_scans_one_face_is_lit_without_copying_it` |
  | `ui-egui/src/dialogs.rs:1849` | "Does this dialog make a feature that can be previewed live?" | `works_on_the_scan` |
  | `engine/src/thumbnail.rs:238` | "The isometric orthographic camera that centres `points`…" | `clustered_for_picture` |
  | `io/src/design/native_cache.rs:248` | "A model's bodies, each encoded once…" | `enum Slice` |
  | `doc/src/document.rs:3411` | "How a fillet's size is given." | `enum DeformMap` |

  Move each new item above the comment it split. Found by diff against upstream, so only in
  upstream files; the fork's own files were not checked for this.
- The three stale lines in `xtask/app-geometry.txt` (section 0).
- `levels_from_indexed_facets` (`geom/src/simplify.rs`): one line that calls `levels`. Kept as
  upstream's entry point; it goes if the simplifier goes back to solidcore (section 2).
- `weld_exact_with` (`kernel/src/meshbody.rs`): a public function whose body is `weld(point, count,
  triangles)`. Make `weld` the public one under that name.

### Check first (new)

- **Hover and selection disagree about which meshes are lit on the GPU.** In
  `build_highlight_with_projection` the selected face of a mesh body is lit whole only when
  `large_mesh(b)` (`viewport.rs`, `INSTANCE_ALONE` triangles or more); the hovered one has no such
  test. `large_mesh`'s doc says a smaller mesh "takes upstream's way", and a test upstream wrote
  was loosened to accept either. One of the two is not what was meant.
- **Two tests switched off on the desktop** in `io/src/design.rs` (`cfg_attr(not(wasm32), ignore =
  "the Scan workspace fork reads designs and scans whatever their size…")`). Deliberate, but they
  are upstream's size-limit tests: the upstream pieces cannot carry this.
- **A compact blob read under the shaded magic.** `decode_mesh` tries `SCMESH02` as a shaded blob
  and, when that fails, as a compact one ("as the Scan workspace once saved one"). It exists only
  for designs this fork saved for a while. Keep here; leave it out of upstream's piece.
- **The scan crate runs on rayon's global pool; the kernel on its own.** `scan/src/par.rs` calls
  `into_par_iter` and `par_sort_unstable` directly; `kernel/src/par.rs` installs into `pool()`
  and guards each item against a panic. A scan command that calls both (most do) runs on two
  pools. Whether that costs anything was not measured.
- **"1 slabs".** Stack It's note is `format!("{} slabs along the axis ({})…")`
  (`scan_reconstruct_shapes.rs:276`), and the new test asserts `starts_with("1 slabs")`. It also
  says "along the axis" when the part has none and a direction was chosen, which is the case the
  uncommitted work adds.

### Keep (checked, not dead)

- The keys a handler reads that no schema struct names (`like`, `of_triangles`, `profiles`, `id`,
  `commands`, `type`): each is inside a value the schema leaves open, or is written and read back
  by the handler itself.
- `ScanFurringParams`' 17 fields that no handler names as a string: `scan.furring` is one of the
  three handlers that deserialise the struct.
- `unify_winding_by_map` and `weld_in_one_table` in `meshbody.rs`'s tests: the old ways, kept to
  check the new ones against.

## 2. Simplification with no behaviour change

### `geom/src/simplify.rs` is a second copy of solidcore's simplifier

Upstream's file was one line: `pub use solidcore_tess::simplify::{Level, MAX_TRIANGLES, levels,
levels_from_indexed_facets}`. The fork's is 824 lines, and 216 of its 438 code lines are in
`solidcore/crates/solidcore-tess/src/simplify.rs` word for word: `Quadric`, `Candidate`,
`Scratch`, `Collapser`, `Surface`, and `sub`, `cross`, `dot`, `unit`. Upstream changed its copy
twice on 2026-11-20 (#19736, #20067, less memory for large scans); the fork's does not have those.
It is also kernel mathematics outside `solidcore/`, which the layers rule asks for though
`cargo xtask layers` does not catch it.

What the fork adds is small: `in_pieces`, `cut_into_pieces`, `each_on_threads`, `clustered`, and
one argument to `Collapser::new` (`hold_open`, with the `locked` list). So:

1. in solidcore-tess: `hold_open` on `Collapser::new`, and `in_pieces` beside it;
2. `geom/src/simplify.rs` back to a re-export, plus `clustered` (or that in solidcore too).

About 500 lines go, and the next change upstream makes to the simplifier merges without a
conflict. Check first that upstream's two memory changes and the pieces do not fight: both are
there for the same scans.

### `kernel/src/meshbody.rs`

- **A scan's sides are sorted again each time something asks whether it is closed.** Upstream
  kept `closed: bool` on the mesh, worked out once in `unify_winding`. The fork dropped the field,
  and `is_closed(&triangles)` now sorts every side (`sorted_sides`, 3 per triangle) on each call:
  - `mesh_ray` calls it for every ray (`:590`; from `body.rs:2561`, `:2562` and `:2780`, so a
    pick is one sort and the pair at `:2561` two);
  - `Body::is_closed_mesh()` on each call (`doc/src/eval.rs:377`, `cmd/inspect.rs:232`, the
    validity check);
  - building one body sorts them in `unify_winding`, again in `is_closed` when the volume is
    negative, and again in `outlines`.

  For a 28-million-triangle scan that is 84 million records a sort. One `closed: bool` beside
  `mesh_normals` on `Body`, set where the body is made, and `is_closed` called once. The answers
  do not change.
- **`display_mesh()` walks every triangle on each call** (`shown`: a `Vec<bool>` the size of the
  vertices, filled, then usually thrown away). It is called by `faces`, `classify_point`,
  `export_mesh` and the viewport. A `OnceLock<Arc<Mesh>>` on the body, or a flag set when a
  degenerate triangle was dropped, makes it free.
- **`from_packed_flat_mesh_indexed` welds twice** (its comment says so: "whose second weld finds
  nothing to merge"). Split `body_from` into the weld and the rest, and call the rest.
- `|i| positions.get(i).copied().unwrap_or(Vec3::ZERO)` is written four times as the `point`
  argument. `fn at(points: &[Vec3]) -> impl Fn(usize) -> Vec3 + Sync + '_`.
- "On the pool, and here if the pool refused" is written three times (`weld`, twice in
  `outlines_in`): `crate::par::map_or_here(what, items, f) -> Vec<R>`.
- The key of a point's bits, `[(p.x + 0.0).to_bits(), ..]`, is `bits()` here and written out
  again in 14 other files (twice in `simplify.rs`, `scan/src/lib.rs`, `scan_clean.rs`,
  `scan_triangles.rs`, …). One `Vec3::bits()` in solidcore-record, or leave it: half are upstream's.

### `viewport-gpu/src/view.rs`

- **Two arms that are one.** `InstancedDraw::draw`:

  ```rust
  let pipeline = match paint {
      Some((_, (smooth, flat))) => if level.flat { flat } else { smooth },
      None => if level.flat { flat } else { smooth },
  };
  ```

  The arms read the same and differ only in which `smooth` and `flat` are in scope:

  ```rust
  let (smooth, flat) = paint.map_or((smooth, flat), |(_, painted)| painted);
  pass.set_pipeline(if level.flat { flat } else { smooth });
  ```

- **`SharedTris` is two things behind an `Option`.** It holds either its own bytes (`vertices`,
  `indices`) or a borrowed mesh (`mesh: Option<Arc<Mesh>>`, the two vectors empty), and six
  methods open with `self.mesh.as_ref().map_or(..)`. An enum says it once:

  ```rust
  enum Held { Packed { vertices: Vec<u8>, indices: Vec<u32> }, Mesh(Arc<solidcore_tess::Mesh>) }
  ```

  `index_count()` is `indices().len()`, and `vertex_byte_len()` exists while `SharedGpu::new` and
  `Batches` write `vertex_count() * SHARED_SIZE` out by hand.
- The painted pipelines travel as `(smooth, flat)` pairs, rebuilt at each call:
  `Some((&res.tri_instanced_painted.0, &res.tri_instanced_painted.1))` twice,
  `.as_ref().map(|(s, f)| (s, f))` once. A `fn pair(p: &(P, P)) -> (&P, &P)` or passing `&(P, P)`.
- The new test builds the same `InstancedMesh { .. }` literal three times beside a `picture`
  closure that already builds it; give the closure the look and the clip plane.

### `ui-egui/src/viewport.rs`: the scan tools are wired in by hand, four times over

`show_view`, upstream's largest function, now has about 200 lines of the fork's inside it:

- 19 `.chain(crate::…::gpu_…(app))` for the overlays;
- ten "if this tool is picking and the view was clicked, tell it" blocks, each the same four
  lines, and three longer ones for the tools that drag (Symmetry's guide, Edit Surface, Select);
- 26 `crate::…::draw(app, &painter, &proj)` calls;
- four `tick` calls and three wheel calls;
- and `takes_scan_clicks` lists eleven of the same tools again.

A tool added means five edits in upstream's file. One file of the fork's holds them:

```rust
// scan_viewport.rs
pub(crate) fn clouds(app: &SolveApp) -> impl Iterator<Item = GpuCloud>;   // the 19, in their order
pub(crate) fn takes_clicks(app: &SolveApp) -> bool;                        // as now
pub(crate) fn pointer(app: &mut SolveApp, ui: &egui::Ui, proj: &Proj, resp: &egui::Response, p: Pointer);
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &Proj, hover: Option<Pos2>);
```

`show_view` keeps four calls. The ten click blocks can be a table of `(is_picking, click)` function
pairs. This shrinks the merge surface more than anything else in the UI.

Also there: the legend is four `match`es deep (`analysis_legend_data`); it is a chain of
`.or_else(..)` on `Option<(title, summary, rows)>`.

### The overlays: one id, one version counter and one cache each, written out per file

Besides the 20 ids numbered by hand, nine files each keep a `VERSION: Cell<u64>` and five a
`BUILT: RefCell<Option<(Key, u64, …)>>` and repeat "if the key is the one built, hand back the
version and the bytes; else build, add one to the version, keep" (`scan_shapes.rs:80`,
`scan_regions.rs:120`, `scan_selection.rs`, `scan_deviation.rs`, `scan_unseen.rs:69`). One file:

```rust
// scan_overlay.rs
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum Overlay { Deviation = 1, Marks, Mismatch, Clean, Fit, Shapes, Selection, Regions, /* … */ }
impl Overlay { pub(crate) fn id(self) -> u64 { u64::MAX - self as u64 } }

pub(crate) struct Built<K, V> { kept: RefCell<Option<(K, u64, V)>>, version: Cell<u64> }
impl<K: PartialEq, V: Clone> Built<K, V> {
    pub(crate) fn get(&self, key: K, build: impl FnOnce() -> V) -> (u64, V);
}
```

An enum cannot give two overlays one number, which is the bug in section 0. (This is the UI's
twin of the first pass's `OneSlot` for the engine.)

### Constants that are one value in several files

| Constant | Value | Files |
|---|---|---|
| `DOT_PIXELS` | 3.0 | `dialogs_scan.rs`, `dialogs_scan_clean.rs`, `dialogs_scan_split.rs`, `scan_deviation.rs`, `scan_regions.rs`, `scan_selection.rs`, `scan_shapes.rs` (and 2.5 in `dialogs_scan_flatten.rs`) |
| `SAME_DIRECTION` | 0.9994 | `hole_form.rs`, `loft.rs`, `pipe.rs`, `reconstruct.rs` (and 0.9986 in the uncommitted `stack.rs`) |
| `KINDS` | the five shape names | `dialogs_scan_split.rs`, `dialogs_scan_together.rs` |
| `MAD_TO_SIGMA` | 1.4826 | `denoise.rs`, `register.rs` |
| `MAX_JOBS` | 2 | `scan_paint.rs`, `scan_triangles.rs` |
| `MAX_NAME` / `MAX_SCANS` | 200 / 10 000 | `scan_selection.rs`, `scan_plan.rs`, `scan_tolerance.rs` |
| `POINT_LIMIT` / `SHADE_POINTS` | 40 000 | `patches.rs`, `surface.rs`; `scan_surface.rs`, `dialogs_scan_template.rs` |
| `PAINT_LIFT` | 0.05 | `network.rs`, `scan_dots.rs` |
| `MAX_TRIANGLES` | 250 000 000 | `kernel/src/meshbody.rs`, `geom/src/simplify.rs` |

`PAINT_MOST` (third pass) is the tenth. Same name with different values in different files is
common too (`ROUNDS` in seven, `MOST_POINTS` in six, `CREASE` in four as a cosine, two angles and
a fraction of π); those are different things and only want longer names.

## 3. Idioms and anti-patterns

- **A number tied to another by hand.** `weld` (`meshbody.rs`) picks a point's share with
  `hash >> 59` and loops over `WELD_SHARDS = 32` shares. The 59 is `64 - log2(32)`. Change the
  constant to 16 and the points of the other sixteen shares are never looked at: they are not
  welded and nothing says so. `>> (64 - WELD_SHARDS.trailing_zeros())`, and
  `const _: () = assert!(WELD_SHARDS.is_power_of_two());`.
- **A compile-time check became a comment.** Upstream had
  `const _: () = assert!(MAX_TRIANGLES < (u32::MAX / 3) as usize);`. The fork raised the limit to
  250 million and says in a comment that `3 * MAX_TRIANGLES < 2^31`, with a runtime
  `if at < FROM_LOWER` that drops sides without a word if it is ever false. Put the assert back:
  `const _: () = assert!(3 * MAX_TRIANGLES < FROM_LOWER as usize);`.
- **Tuples read by position, where the fork wrote the tuple**:
  `mesh_faces`' `(f64, Vec3, Vec3, bool)` read as `slot.0` to `slot.3`; `clustered`'s
  `(Vec<Vec3>, Vec<[u32; 3]>, Vec<u32>)` filled as `out.0`, `out.1`, `out.2`; thirteen scan
  functions return a tuple of four or five (`shape_fields` in `cmd/scan.rs` five `Option`s, of
  which one is ever `Some`, to fill five fields of the reply: a small struct of those five that
  the reply flattens). With the third pass's `hole_by_sections`, still
  unchanged.
- **Engine caches live outside the session.** `SHOWN`, `PIECES`, `SURVEY`, `PROJECTOR`,
  `TOPOLOGY`, `TREE` and two `LAST` are process-wide `static Mutex`es of one slot each, while a
  `Session` is one document. Two documents (the MCP server holds several; tests run side by side)
  take turns throwing each other's entry out. They belong on the session, in the third pass's
  `ScanView`, or at least in `OneSlot`.
- **The uncommitted Stack It work**, besides what the second and third passes said:
  - `direction` is read by hand though `ScanStackItParams` now declares it, and by a `match` that
    is `Option::map` and `transpose`:

    ```rust
    let asked = p.get("direction").filter(|v| !v.is_null())
        .map(|v| crate::params::vec3(v).and_then(|d| d.normalized()).ok_or_else(|| bad(cmd, "…")))
        .transpose()?;
    ```

  - the sum of products is written out twice more (`directions`' `least`, `hole_by_sections`):
    29 with the third pass's 27;
  - three constants for "about this angle", in three units: `CAP_ANGLE` in radians (its cosine
    taken inside the loop), `SAME_DIRECTION` a cosine, `SQUARE_NORMALS` a sine;
  - `least(&|_| true)` takes `&dyn Fn`; a generic `impl Fn(Vec3) -> bool` needs no `&`;
  - the planes among Find All's shapes are picked out in two files
    (`scan_reconstruct.rs:797`, `scan_reconstruct_shapes.rs:167`) with the full path
    `solidcraft_scan::fit::Shape::Plane` each time: a method on the reading;
  - `stack_it`'s doc (`:143`) still says "along its axis".
- **The uncommitted cylinder work** is as the third pass left it: the first refusal is still
  thrown away, the picked point is still looked up for every kind of shape whether the fit
  failed or not, the cut is still a four-part tuple, `* 0.05` is still bare, and the second test
  module is still there. New and good: `cylinder` now shares `settle` with the sphere, cone and
  torus, and its own copy of the Gauss–Newton loop is gone.

## 4. Structure and naming

- **Where the fork's weight sits in upstream's files**, now that they are read:
  - `meshbody.rs` is three things in one rewrite: the threaded weld, winding by sorted sides, and
    the outlines (`outlines`, `noise_creases`, `straight_runs`: 180 lines that are display, not
    kernel). The outlines in `meshbody_outline.rs` and the weld in `meshbody_weld.rs` leave
    upstream's file with a few changed lines.
  - `view.rs`: the painting (`InstancePaint`, `PaintGpu`, `paint_layout`, the eight painted
    pipelines) is one feature in fifteen hunks. `view/paint.rs` beside `view/clouds.rs` takes the
    types; the hunks in `Renderer::new` and the draw calls stay.
  - `viewport.rs`: `scan_viewport.rs` (section 2).
  - `simplify.rs`: back to solidcore (section 2).
- **Names.**
  - The painted pipelines: `tri_instanced_painted`, `trans_instanced_painted`, but
    `glass_far_painted` and `glass_near_painted` beside upstream's `glass_far_instanced`. All
    `…_instanced_painted`.
  - `SharedTris::new`, `::of`, `::from_level`, `::flat_of`: four ways to make one, and `of` (keeps
    the `Arc`) against `new` (copies) says nothing. `SharedTris::sharing(&arc)`.
  - `shown` is a function in `meshbody.rs` (the mesh without unused vertices), `shown_mesh` and
    `with_shown` in `cmd/scan.rs` (the scan as displayed), and `SHOWN` their cache: three
    meanings of one word two crates apart.
  - `weld`, `weld_exact`, `weld_exact_with`; `body_from`, `mesh_body`, `mesh_body_flat`,
    `mesh_body_with_normals`, `from_packed_mesh`, `from_packed_flat_mesh_indexed`: six doors into
    one builder. Upstream's are three of them.
  - `GAP` and `EMPTY` at the top of `ply.rs` (upstream's file): `RANGE_GRID_GAP`,
    `EMPTY_CELL`.
- **Not scan, but in the same hunks**: `stereo`, `tablet_touch`, the two-finger gestures and their
  six tests in `viewport.rs`; `second_view`, `ground_hidden` and three tests in `view.rs`;
  `mesh_units_note`. They share lines with the scan changes and will have to be cut apart by hand
  for the upstream pieces.

## Order of work, fourth revision

1. `thread_it` through `with_shown`, so `cargo xtask ci` passes; then the stale
   `app-geometry.txt` lines.
2. The overlay ids in one enum (fixes the shared id), with `Built` when the files are open.
3. Decide `flange/s0.02-turned-25` against the lock; then, before committing the uncommitted
   work, the third pass's cylinder items and this pass's Stack It items ("1 slabs", `transpose`).
4. The seven doc comments, the dead loop in `design.rs`, the two identical arms in `view.rs`.
5. `closed` kept on the body, and `display_mesh` kept: measurable on a large scan, no change in
   results.
6. The two asserts in `meshbody.rs` (`WELD_SHARDS`, `FROM_LOWER`).
7. Before the next upstream tag: `scan_viewport.rs`, the simplifier back to solidcore, the
   `meshbody` split. Then the third pass's `ScanView`.
8. Everything in the third pass's order from its step 4 on, unchanged.

# Progress (2026-12-01)

- Fourth pass step 1 done, pushed on scan-gaps: `mesh-decisions` already passed (Thread It went
  through `with_shown` on 11-30); `ui-containers` passes (26ca5fab08: the iPad's two windows and
  Area, and the part card's tooltips, through ui-kit); 21 stale `app-geometry.txt` lines removed;
  the 10 app-geometry sites added on 11-30 moved out of the app (2754909d7e). `app-geometry` and
  `ui-containers` pass; the full `cargo xtask ci` has not been run.
- Still open from step 1's list: the Free Form / Find All overlay ids (`CLOUD_ID` is
  `u64::MAX - 8` in `scan_regions.rs`; check Free Form's after the Air's overlay work); the
  `flange/s0.02-turned-25` lock question. Everything from step 2 on is untouched.

## Progress

- 2026-12-15: steps 2, 4, 6 done (overlay ids in one `Overlay` enum; doc comments moved, dead loop gone; weld shift and side-place limit as compile-time asserts). Step 7 in part: `meshbody/` (weld, sides, outline) and `scan_viewport.rs` (overlays, ticks, draws). Left: the per-tool click blocks in `show_view`, and the simplifier, which upstream has since rewritten in `cad_geom` (50 M triangle cap, less memory), so moving onto it needs real-scan checks first. Branch `scan-cleanup`.
- 2026-12-15: the simplifier is back on solidcore: upstream moved it to `cad-geom` (not `solidcore-tess`, as section 2 says); the fork's `geom/src/simplify.rs` keeps only `levels`, the piecewise driver, `clustered` and its 250 M limit, and `cad-geom` gained `piece` and `hold_open` (+55/−4). Same levels on the three real scans, 120–190 MB less peak memory, same scan-job scores. Left in step 7: the per-tool click blocks in `show_view`.
