# PGO and BOLT instrumented build fix and campaign resume

Status: active, December 6, 2026. The fix and the resume mode are committed and checked; the live campaign run that proves them is the operator's.

Checkout: `main`, commits `8805a585` (instrumented build) and `8ce13a9c` (resume) on top of `1aa30135`, which built the failed run's baseline. Not pushed.

## Problem

The managed campaign `cyhdev-pgo-bolt-18eecc3ea065663d_2577d8` built and trained the baseline, then failed compiling `core` for the instrumented stage with E0152, duplicate lang item `sized`. rustc injects the prebuilt `profiler_builtins` crate into every crate compiled with `-Cprofile-generate`. Under `-Z build-std` that includes `core` itself, and the injected crate depends on the toolchain's own prebuilt `core`, so two copies meet. A retry also started over from the baseline build.

## Completed

- **Instrumented build:** `container::compile` finds the single `libprofiler_builtins-*.rlib` in the builder image's sysroot, and the instrumented flags add `-Zno-profiler-runtime` and `-Clink-arg=<archive>`. rustc still passes `-u __llvm_profile_runtime` to the linker when generating profiles, so the archive's compiler-rt objects are linked and register the exit-time profile write. The toolchain's `rust-src` has no compiler-rt sources, so building the runtime from source is not an option.
- **Resume:** `./build_pgo_and_bolt.sh --resume RUN_DIR` prepares fresh fixtures and runs `optimize resume CONFIG.json RUN_DIR` (`tools/xtask/src/optimization/resume.rs`). It copies each compiled stage the failed run finished, in build order, after checking the binary digest and the coverage report against the earlier campaign, plus the raw PGO profiles when the instrumented stage finished. Later stages compile in the earlier builder image with the earlier `SOURCE_DATE_EPOCH`. It refuses runs that did not fail, re-benchmarks, another CPU, a missing image, changed toolchain receipts, and source changes outside `tools/xtask/`, `docs/` and Markdown notes. [The runbook](../../tools/optimization/README.md) documents the contract.
- **Dry check:** `cargo xtask optimize plan CONFIG.json RUN_DIR` performs the resume checks and prints the reused stages without compiling.

## Verification

- A scratch crate built in the failed run's builder image (nightly-2026-12-06) with `build-std` and the new flags linked, wrote `default_*.profraw`, merged with `llvm-profdata`, and rebuilt with `-Cprofile-use`. That probe used the release profile.
- `cargo test --locked --package xtask`: 114 passed, 1 ignored. This includes the resume tests and the native profile test, which now builds a host crate with the new flags and checks that an environment-cleared child writes its default profile.
- `cargo xtask clippy` and `cargo xtask fmt` passed.
- At `8ce13a9c`, `cargo xtask optimize plan target/optimization-inputs/cyhdev-pgo-bolt-18eecc3ea065663d_2577d8/config.json target/optimization/cyhdev-pgo-bolt-18eecc3ea065663d_2577d8` reported that resuming reuses `[Baseline]` with builder image `sha256:ff3187072f0c…` and epoch `1796597629`.
- Not run: the campaign itself, which compiles optimized builds.

## Remaining

Run `./build_pgo_and_bolt.sh --resume target/optimization/cyhdev-pgo-bolt-18eecc3ea065663d_2577d8`. Keep that run directory and its builder image, tagged `cyhdev-optimization:cyhdev-pgo-bolt-18eecc3ea065663d_2577d8`, until a resumed run is accepted; then record its measurements here and mark this plan complete.
