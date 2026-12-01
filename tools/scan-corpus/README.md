# Open scans for the Scan workspace

`fetch-artec-corpus.sh <dir>` downloads four real scans, pinned by version and SHA-256, into `<dir>`:

| File | Triangles | What it is |
|---|---|---|
| `car-rim.stl` | 2.5 million | a cast wheel: turned barrel, freeform spokes |
| `four-cylinder-engine.ply` | 10 million | a whole engine, many parts in one scan |
| `industrial-part.obj` | 2.5 million | a cast bracket |
| `water-pump.ply` | 8.1 million | a thin-walled casting |

They are 105 to 190 MB each, so they are never committed; only the script and the checksums are.
The script saves each archive's licence text beside the model.

The scans are by Artec Group inc. (<https://www.artec3d.com/3d-models>), under a Creative Commons
Attribution licence: CC BY 3.0 Unported by the licence file in each archive (the pages state CC BY
4.0). They are used unmodified. Anything made from them that is committed or published (a crop, a
reduced copy, a picture) carries the same credit and says that it was changed. SolidCraft is not
connected with, sponsored or endorsed by Artec Group.

Use:

```sh
tools/scan-corpus/fetch-artec-corpus.sh ~/scan-corpus
cargo run --example wrap_bench -p solidcraft-scan --profile fast -- ~/scan-corpus/car-rim.stl
```

The jobs people bring such scans for, and whether each is done, are in `tests/scan-jobs.toml`:

```sh
cargo xtask scan-jobs --scans ~/scan-corpus
```

A job whose scan is not in the folder is not run (some are a person's own scans, on their disk
only).

The script is from [d0pawlus/SurfaceCraft](https://github.com/d0pawlus/SurfaceCraft)
(`xtask/fetch-artec-corpus.sh` at `73392cb`, MIT OR Apache-2.0); only its header comment changed.
