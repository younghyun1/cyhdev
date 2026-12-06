# Workspace improvement pass, December 6

- Status: active, 2026-12-06. Intended outcome: a reviewed, verified set of optimization, security, design, cleanup, explicit-state-machine and experiment changes across the backend, browser application, archive, Minecraft integration, tooling and WebAssembly demos.
- Checkout: branch `improvement-pass-2026-12-06` from `main` at `de846d09`; nothing is pushed. Four more branches hold parallel work until they are merged back: `ip/live-chat`, `ip/minecraft`, `ip/kcna` and `ip/tooling`, each in a worktree under `~/.cache/cyhdev-wt/`.
- Completed: see [Completed](#completed).
- Verification: see [Verification](#verification).
- Remaining: see [Remaining](#remaining).

## Method

Nine read-only reviewers surveyed one area each (accounts, live chat, content and media, Minecraft, the archive, backend infrastructure, the browser shell and pages, shared components and styles, tooling and demos) and returned 126 findings with cited evidence, a concrete change, the behavior it alters and a way to verify it. Each finding was then accepted, narrowed or declined before implementation. Implementers re-verify a finding against the code before changing anything and report the ones that do not hold.

Work that shares one crate runs in sequence in the main checkout (accounts, backend infrastructure, content and media; then the browser shell and components beside it). Areas that are a vertical slice of their own run in separate worktrees with their own build directory and browser-test port, so no build ever sees another area's unfinished edit. Builds and tests run once per batch of about a dozen changes, not per change.

## Environment

- The ignored PostgreSQL suites run against a disposable PostgreSQL 18 container on loopback only (`docker run --network host --tmpfs /var/lib/postgresql ... -c listen_addresses=127.0.0.1 -c port=54329`, trust authentication, no persistent data). `TEST_DATABASE_URL` selects `cyhdev_test_maintenance` there, which the harness guard accepts because the server address is loopback. At the base commit `cargo xtask db-integration` passed 56 cases in about 7 seconds. Remove the container with `docker rm -f cyhdev-test-pg` when the pass ends.
- The Paper plugin compiles against the jars of a local server backup used read-only as a classpath; the server is never started.
- No release builds. Experiments that need an optimized profile are recorded with what was and was not measured.

## Declined or narrowed before implementation

- Dropping the Markdown source from the public post detail: it is an HTTP contract change, and rows without rendered HTML would show nothing; it needs a check of production data first.
- Removing the Minecraft namespace exemption from the global request limiter: that exemption is a documented and tested decision. Only a bound inside the public waypoint read was left open to the implementer.
- A packed Geo-IP bundle format: adopting it changes the on-disk format of deployment artifacts. Only the measurement was accepted.
- Tightening the shared active-account lock for photography and live chat to refuse unverified accounts: accepted only as a deduplication that keeps each caller's current predicate.
- Removing the guest fields from the comment request and the photograph PATCH route: HTTP contract removals, left for a scoped change.
- The speed-1 AVIF encode timing: it needs optimized encoder builds to mean anything.

## Completed

- `6f5dd876`: the home page no longer carries the engineering notes panel. The board is chat beside posts with photographs beneath; the photo grid follows its panel's width. Twenty `home.showcase.*` keys left every catalog and both registries.

## Verification

- Home page: 20 Chromium cases of the home board group, the locale parity Vitest file (30 cases), typecheck and lint.

## Remaining

- Implementation wave in progress; this section and the two above are rewritten when it lands.
