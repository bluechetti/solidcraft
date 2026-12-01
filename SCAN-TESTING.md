# Testing scan-to-CAD work quickly

A test run should take seconds to a minute while working. Measured on the MacBook Air (M4, 10
cores, 16 GB) on 2026-12-01:

| Edit in | Tests run | Rebuild |
|---|---|---|
| `crates/scan` | `cargo test -p solidcraft-scan --lib <name>` | 1–3 s |
| `crates/scan` | one engine test | about 60 s (the engine alone 48 s) |
| `crates/engine` | one engine test | about 50 s |
| `crates/ui-egui` | one UI test | 22–54 s, plus the engine's when it changed |

The `dev` profile is already optimised, so timings from `cargo test` mean something.

## The loop
1. Put the geometry and its test in `crates/scan` and iterate there (seconds).
2. Then run the one engine or UI test that proves the change, by its exact name.
3. Batch scan-crate edits: each one costs a minute of engine rebuild before an engine test.
4. Before pushing: `cargo xtask fast` (needs `cargo-nextest`: `brew install cargo-nextest`).

## Don't
- Run a broad filter while iterating. `cargo test -p solidcraft-engine --lib cmd::scan::` ran
  273 tests in 14.5 minutes. With nextest's `ci` profile the 15 slowest (each over a minute, 65 %
  of the time) are left to CI's merge queue: `cargo nextest run -p solidcraft-engine --lib
  --profile ci -E 'test(/cmd::scan::/)'`.
- Build `--release`, or a second worktree, to time something. Write a small `#[ignore]` timing
  test (see `edit_surface_drag_frame_times`) and reuse earlier numbers for "before".

## A red test
- Check `tests/KNOWN_FAILING_TESTS` first: tests listed there fail on purpose today (for example
  `an_stl_section_is_fitted_with_the_parts_lines_arcs_and_circles`, this fork's mesh sections).
- `every_scan_command_survives_meshes_no_scanner_makes` has a 20 s limit per command; under plain
  `cargo test` beside other tests it can fail on time alone. nextest's `ci` profile runs it with
  the machine to itself.

## Where the work is
`SCAN-PLAN.md`: the ranked scan audit items, who does each, and each one's **Test:** command.
