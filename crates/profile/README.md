# solidcraft-profile

Where SolidCraft spends its time: nested, timed spans on every thread, for kernel calls, kernel
operations, feature evaluation, commands, imports and the viewport's frames. It has no workspace
dependencies, so any crate may time its work with it.

Compiled in with the `enabled` feature (every app turns it on by default); without it every call
is an empty inline function. Recording is off at run time until `set_enabled(true)`; off, a span
costs one relaxed atomic load.

## API

| Item | What it is |
|---|---|
| `span(category, name)` | A timed span that ends when the returned `Span` is dropped |
| `scope(category, name, f)` | Runs `f` inside a span and returns its result |
| `record(category, name, took)` | Adds a span already timed elsewhere |
| `intern(name)` | A `&'static str` for a name made at run time (up to `MAX_NAMES`, then `OTHER`) |
| `enabled()`, `set_enabled(on)` | Whether spans are recorded, and turning it on or off |
| `reset()` | Forgets everything recorded so far |
| `report()` | The aggregate per span name (`Report`, `Row`: count, total, self time, longest) |
| `mark()` | A `Mark` of the report now, to see what a stretch of work added |
| `write_chrome_trace(w)` | The individual spans as a Chrome trace-event file, up to `MAX_EVENTS` |
| `COMPILED` | Whether the profiler is compiled into this build |
