# cyhdev Documentation

This folder holds workspace-level implementation notes, plans, and engineering constraints for the `cyhdev` project family.

## Contents

- [Repository entry points and commands](../AGENTS.md)
- [Documentation and handoff conventions](AGENTS.md)
- [Complete page flowcharts and route inventory](design/fe/site-map.md)
- [Page render review and visual suggestions](design/fe/2026-09-21-visual-review.md)
- [Page layout and status metadata fixes](plans/2026-09-21-page-polish.md)
- [Performance and security findings](plans/2026-09-21-performance-security-findings.md)
- [September 23 performance and security fixes and verification](plans/2026-09-23-performance-security-review.md)
- [Signup retry allowances](plans/2026-09-23-signup-retry-limits.md)
- [AVIF encoding preference](plans/2026-09-23-avif-encoding.md)
- [September 23 crate upgrade compatibility](plans/2026-09-23-crate-upgrade-compatibility.md)
- [October 21 frontend dependency upgrade](plans/2026-10-21-frontend-dependency-upgrade.md)
- [September 26 correctness fixes and verification](plans/2026-09-26-review-correctness-fixes.md)
- [RTC, security, statistics, and localization verification](plans/2026-09-21-parallel-followups.md)
- [About page localization](plans/2026-09-22-about-localization.md)
- [November 2 site refresh: About subpages, motion, palette, dependencies](plans/2026-11-02-site-refresh.md)
- [November 3 PGO and BOLT rotated benchmarks and re-measurement](plans/2026-11-03-pgo-bolt-rotated-benchmarks.md)
- [Deployment capacity estimates and compression notes for future optimization](plans/2026-11-03-deployment-capacity-notes.md)
- [November 4 language expansion: sixteen languages, right-to-left, stable control sizes](plans/2026-11-04-language-expansion.md)
- [November 4 interface pass: home board, forum, animation switch, page styling](plans/2026-11-04-interface-pass.md)
- [November 21 dependency upgrade: stable Solid 2 and current Rust crates](plans/2026-11-21-dependency-upgrade.md)
- [November 21 KCNA archive integration and three more languages](plans/2026-11-21-kcna-archive-integration.md)
- [November 21 AVIF photographs stored as uploaded](plans/2026-11-21-avif-photograph-passthrough.md)
- [December 6 improvement pass: reviewed fixes across every area, packed Geo-IP tables](plans/2026-12-06-improvement-pass.md)
- [December 6 dependency upgrade](plans/2026-12-06-dependency-upgrade.md)
- [December 6 PGO and BOLT instrumented build fix and campaign resume](plans/2026-12-06-pgo-bolt-instrumented-build-and-resume.md)
- [Sillok TLS routing](plans/2026-12-20-sillok-tls.md)
- `architecture/be/` - backend architecture and boundary conventions.
- `design/fe/` - frontend interaction and visual design.
- `plans/` - implementation plans before code changes begin.

## Architecture

- [Backend feature boundaries](architecture/be/feature-boundaries.md)
- [Geo-IP lookup: data licence, bundle format, tools](architecture/be/geo-ip.md)
- [PGO and BOLT build and training runbook](../tools/optimization/README.md)
- [Browser session security](architecture/be/browser-session-security.md)
- [Browser security headers and embedded applications](architecture/be/browser-security-headers.md)
- [HTTP and database runtime bounds](architecture/be/http-runtime-bounds.md)
- [Account identity and sessions](architecture/be/account-identity-and-sessions.md)
- [Authentication abuse boundaries](architecture/be/authentication-abuse-boundaries.md)
- [Account lifecycle and retained tombstones](architecture/be/account-lifecycle-retention.md)
- [Authorization administration](architecture/be/authorization-administration.md)
- [Authorization administration UI](design/fe/authorization-administration.md)
- [Media persistence](architecture/be/media-persistence.md)
- [OpenID Connect account linking](architecture/be/oidc-account-linking.md)
- [OpenID Connect account controls](design/fe/oidc-account-controls.md)
- [UI localization and translation coverage](design/fe/localization.md)
- [Blog post editor: CodeMirror source, sanitized preview, image uploads](design/fe/blog-editor.md)
- [Forum architecture](architecture/be/forum.md)
- [WebAssembly service](architecture/be/wasm-service.md)
- [Live-chat moderation](architecture/be/live-chat-moderation.md)
- [Live-chat realtime limits](architecture/be/live-chat-realtime-limits.md)
- [KCNA archive serving: snapshot format, memory, search](architecture/be/kcna-archive-serving.md)
- [KCNA archive backend feature: routes, states, reload, bounds](architecture/be/kcna-archive-feature.md)
- [KCNA archive collection](architecture/be/kcna-archive-collection.md)
- [KCNA corpus storage](architecture/be/kcna-archive-corpus.md)
- [Minecraft terrain explorer](architecture/be/minecraft-explorer.md)
- [Binary biome tile protocol](architecture/be/minecraft-tile-protocol.md)
- [Minecraft atlas interface](design/fe/minecraft.md)
- [Embedded EU5 Locations DB application](design/fe/eu5-embedding.md)
- [KCNA archive section: routes, states, shortcuts, visual rules](design/fe/kcna-archive-browser.md)

## Active Plans

- [Live chat](plans/live-chat.md)
