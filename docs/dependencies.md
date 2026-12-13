# Dependencies

Every external crate and system dependency is listed here before it is added,
and is added only after the lead approves it.

## Crates

| Crate | Used by | Why | License | Approved |
|---|---|---|---|---|
| `criterion` 0.8 (dev, `default-features = false`, `cargo_bench_support`) | `crates/core` benchmarks only | Benchmarks for push, eviction and keyframe lookup (#7); de facto standard (95 M downloads / 90 days). Maintenance checked 2026-12-13: last release 2026-02-04, PRs merged up to 2026-11-24, but one active maintainer. | Apache-2.0 OR MIT | 2026-12-13 |

## System packages

| Package | Used by | Why | Approved |
|---|---|---|---|
| _none yet_ | | | |
