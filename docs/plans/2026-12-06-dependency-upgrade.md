# December 6 dependency upgrade

Status: complete, December 6, 2026. Every Rust, browser and Docker build dependency is on its newest release that resolves, except the holds listed below.

Checkout: branch `ip/deps`, based on `improvement-pass-2026-12-06` at `35ce84ed`. Commits: `2d06156c` Rust upgrade and the wgpu 31 port, `c709999b` Pumpkin revision, `1a83822d` component teardown for Solid 2.0.5, `7401c8f5` frontend upgrade, `67c81ff3` Docker images, then this record.

## Completed

Rust: `cargo upgrade --incompatible` and `cargo update`. diesel 2.4.1 and diesel-async 0.10.1 in the backend, the archive collector and core, and the optimization fixtures; patch releases of brotli, cc, memchr, rcgen, rustc-hash, signal-hook-registry and sync_wrapper in the lockfile. The ray tracer moves from wgpu 30.0.2 to 31.0.1: `TextureFormat::is_srgb` is now `has_srgb_suffix`, and `TextureDescriptor` gained `texture_binding_view_dimension`, which the accumulation textures set to `D2` because WebGL2 binds only the dimension fixed at creation and both shaders sample `texture_2d`. Its features stay `default-features = false` with `std`, `wgsl` and `webgl`; wgpu 31 removed only a `parking_lot` feature that was never named. The backend's direct `rand` dependency had no user and is removed; `rand` stays transitive through the DNS resolver.

Pumpkin moves from `a49be4b` to [`06735bf`](https://github.com/Pumpkin-MC/Pumpkin/commit/06735bf2f41951f1f486be892787dbcd6d24289a), the head of master on December 6. It still carries Java 26.3 data (`CURRENT_MC_VERSION` 26.3, data version 5023), the version the server runs, and `GENERATOR_REVISION` names it. Of 122 upstream commits, the ones near biome sampling are an early exit in the biome distance search and the switch from ruzstd to zrip for chunk compression; the seed tests and the Paper climate fixtures pass unchanged.

Browser: `solid-js` and `@solidjs/web` 2.0.4 to 2.0.5, with `@solidjs/signals` 2.0.5 and `@solidjs/compiler` 2.0.4; `@solidjs/router` 2.0.1, `@solidjs/vite-plugin` 3.0.1 and `@solid-primitives/utils` 7.0.1 are already the newest releases. Caret ranges now start at the versions the lockfile resolves: Vite 8.4.1, Vitest 5.1.2, ESLint 10.16.0, typescript-eslint 8.74.0, Playwright 1.65.2 (its Chromium build 1255 was already installed), oxlint 1.96.0, marked 18.4.0, chart.js 4.6.2, DOMPurify 3.5.1, leaflet-geosearch 5.4.0, `@types/node` 26.6.11, PostCSS 8.5.34, Autoprefixer 10.7.1 and `@axe-core/playwright` 4.14.1. The IBM Plex font packages take 5.3.1 and 5.3.2, the `minimatch` override floor moves to 11.0.10, and `npm update` refreshes 22 transitive packages. The TypeScript aliases are already on the newest stable releases, 6.0.2 and 7.0.2; 7.1 is a release candidate.

Solid 2.0.5 treats a write from a component's `onCleanup` as an owned write again: a setter, store setter, `refresh` or action there throws `REACTIVE_WRITE_IN_OWNED_SCOPE` in development builds and skips the rest of that cleanup. 22 Vitest cases failed at three sites (the RTC provider, the call panel, the Minecraft explorer), Two more sites wrote without a failing test: the live chat socket provider on every teardown, and the live chat panel when typing outlasted the connection. Teardown now releases resources without writing, and the two components that change state outliving them do it from a cleanup returned by `onSettled`; see `1a83822d`. 2.0.5 also adds the `RUN_WITH_ANCESTOR_OWNER` development warning, which `@solidjs/router` 2.0.1 triggers from `<Router>` because it creates memos lazily under the router's owner. It has no production effect, and no newer router release exists.

Docker: `rustlang/rust` `nightly` and `nightly-alpine` move from the 2026-09-02 nightly to the 2026-12-05 nightly (`RUST_VERSION` nightly-2026-12-06; Debian 13.8 and Alpine 3.24.4), `node:26-alpine` from Node 26.13.0 to 26.14.0 (Alpine 3.25.0), the smoke and runtime-layout stages from Alpine 3.23 to 3.25, and wasm-pack from 0.15.0 to 0.15.1, all pinned by digest. The release command's default builder follows the Dockerfile. `WASM_BINDGEN_VERSION` is 0.2.130: the EU5 Location Filter's own upgrade moved its `Cargo.lock` from 0.2.127 to 0.2.130, and the parent gitlink now pins that branch (`279743c`); the demos' own wasm-bindgen is 0.2.130 as well.

## Held back

- `@testing-library/jest-dom` stays on 7.0.1. 8.0.0 is out, but `@solidjs/vite-plugin` 3.0.1, its newest release, ends its optional peer range at 7, and a clean resolution with `^8.0.0` fails with `ERESOLVE`.
- `@solidjs/testing-library` stays on 1.0.0-rc.2: its `latest` tag is still the Solid 1 line (0.8.10) and no newer release candidate exists.
- Leaflet stays on 1.9.4 while 2.0 is at 2.0.0-beta.6; `@types/leaflet` 1.9.23 is current.
- `generic-array` 0.14.7 and `matchit` 0.8.4 stay exactly pinned by `crypto-common` and Axum (0.14.9 and 0.8.6 exist).
- Node stays on the 26 line; no Node 27 image exists.

Replaced afterwards on branch `deps/replace-openidconnect`: `openidconnect` 4.1.0, still its newest release, gave way to an OpenID Connect client written in the backend on crates the workspace already had (`63d0fc2a`; [OIDC account linking](../architecture/be/oidc-account-linking.md) records how discovery and ID-token validation work and how they differ from the previous client). The new client is stricter in places: it accepts only RS256 and advertised ES256 ID tokens where the previous client accepted every advertised algorithm, including HS256 keyed with the client secret, so the deployed provider must be checked before release. A provider listing neither secret authentication method gets HTTP Basic with a startup warning, as the previous client always sent, rather than stopping startup. That removes `rsa` 0.9.10 (RUSTSEC-2023-0071), `chrono` 0.4.45 and `oauth2` 5.0.0 (RUSTSEC-2026-0543), `rand` 0.8 and 39 other packages from `Cargo.lock`; `thiserror` 1 stays through the RTC stack's `asn1-rs`. `paste` 1.0.15 (RUSTSEC-2024-0436), which only `rav1e` 0.8.1 needs through `ravif` and `image` 0.25.10, is replaced by `vendor/paste`, a stand-in that re-exports the same macros from the maintained fork `pastey`, because no `rav1e` release drops it yet; AVIF output of five test images is byte-identical (`7edfb53f`). The About Blog integration chip names OpenID Connect instead of the crate (`4aa94bc5`). `cargo audit` went from one vulnerability and two warnings over 800 crates to no findings over 757. `npm audit` reports no vulnerabilities.

## Verification

All on the final tree in the worktree, against a disposable PostgreSQL 18 container on loopback for the database suites.

- `cargo xtask clippy` (native and WebAssembly) and `cargo xtask fmt` pass.
- `cargo xtask unit` passes: backend library 556 (7 ignored), integration binary 8 (76 ignored, the PostgreSQL cases), xtask 107 (1 ignored), minecraft-seed 28 (3 ignored), archive collector 69, archive core 45, optimization fixtures 16, throughput harness 11.
- `cargo xtask db-integration` passes 66; `cargo xtask migration-rollback` passes 10; `cargo xtask openapi` reports no drift.
- `cargo test --locked --package minecraft-seed` passes 28 with 3 ignored, including the Paper climate fixtures; `--package xtask` passes 107.
- `RUSTFLAGS=--cfg=web_sys_unstable_apis cargo test --locked --package block_breaker --package ray_tracer --lib` passes 10 and 18.
- A development `wasm-pack build` of the ray tracer served on port 3105 in headless Chromium: the HUD reports `backend: wgpu(webgl2)` at 800x600, the iteration count rose from 40 to 46 over three seconds, the scene renders, and the console holds no errors. `pkg/` was removed afterwards.
- The archive suites with `KCNA_TEST_DATABASE_URL` pass 69 and 45.
- Frontend: `typecheck`, `typecheck:tooling` and `lint --max-warnings 0` pass; Vitest passes 741 tests in 98 files (739 before, plus the two teardown tests); `optimization:check` passes 17; `build` passes with a 133.3 KiB gzip initial module graph.
- Chromium suite through the worktree's port-3105 config: 373 passed, 17 skipped, 4 failed in the full run at a load average of 26 to 28 on 8 cores. Of the four, the two narrow portrait en-US reflow cases in `mobile.spec.ts` and the 390 px Minecraft page case passed on rerun. `browser zoom viewport preserves original detail and coverage at 10800px` failed again in two reruns; its 1,056 mocked tiles must all become ready within 45 seconds. A diagnostic copy of the test, run back to back at load averages of 29 to 38, took 107 and 78 seconds on 2.0.5 and 103 seconds on 2.0.4, so the failure follows machine load rather than the upgrade; it also failed under load on 2.0.4 earlier on December 6 and passed when run alone. The development server logged no `REACTIVE_WRITE_IN_OWNED_SCOPE` diagnostic during the run.
- `cargo xtask secret-scan` passes.
- OpenID Connect and `paste` replacement, on its branch: `cargo xtask clippy`, `fmt` and `unit` pass (backend library 652 with 7 ignored, including 59 cases in the OpenID Connect client module with end-to-end flows, faults and key refreshes against a local mock provider; xtask 110; optimization fixtures 17); `db-integration` passes 69, including both OIDC account suites; `migration-rollback` passes 3 and 8; `openapi` reports no drift; `secret-scan` and `frontend-check` pass (Vitest 779 in 105 files); `cargo audit` reports nothing.
- Docker: the `frontend-source` stage builds and `npm run build` succeeds in it with `--network none`; `cargo xtask image-smoke` builds the smoke image and passes its layout checks. The smoke stage needs the ignored Geo-IP bundles, which this worktree lacked; they were copied from the main checkout for the build and removed afterwards. The Debian builder serves only optimized stages, so its package step was checked with `apt-get install -s` in the new image.

## Not run

Release builds and the optimized Docker stages (`eu5-wasm`, `host-release`, `optimization-builder`, `build`), WebKit, `test:e2e:layout`, `test:e2e:performance`, `test:e2e:security`, and the live two-browser RTC smoke, which needs `RTC_SMOKE_URL`. The live chat panel's typing-stop teardown has no unit test of its own; mounting the full panel needs the chat API and socket mocks that only the browser suite provides.

## Remaining

- Rerun the 10800 px browser-zoom test when the machine is idle; it passed on the merged tree under lower load.
- Move `@testing-library/jest-dom` to 8 once `@solidjs/vite-plugin` widens its peer range, `@solidjs/testing-library` to its first stable Solid 2 release, and Leaflet to 2.0 once it is stable.
- Before deploying the OpenID Connect replacement, confirm that the configured provider signs ID tokens with RS256 or ES256: its discovery document's `id_token_signing_alg_values_supported` and the `alg` of a decoded ID token header.
- Delete `vendor/paste` and the root `[patch.crates-io]` entry once a `rav1e` release without `paste` is in `Cargo.lock`; its main branch already depends on `pastey`.
- Watch for an `@solidjs/router` release that stops tripping `RUN_WITH_ANCESTOR_OWNER`.
