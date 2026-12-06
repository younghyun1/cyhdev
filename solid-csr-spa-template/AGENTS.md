# Frontend

The application uses stable Solid 2, not Solid 1 or React semantics. `package.json` and `package-lock.json` are authoritative for versions. Preserve the coordinated exact Solid, web, router, Vite plugin, and primitives pins unless dependency work is explicitly scoped. Use normal npm peer resolution; do not force peers. `@solidjs/testing-library` has no stable Solid 2 release yet and stays on its release candidate, and `@testing-library/jest-dom` stays on 7.x because `@solidjs/vite-plugin` 3.0.1 declares a peer range ending at 7.

## Entry points and conventions

- Start page and navigation work with the [complete page flowcharts and route inventory](../docs/design/fe/site-map.md). Keep its diagrams and inventory synchronized with route, guard, menu, and embedded-surface changes.
- `src/index.tsx` mounts the router; `src/routes.ts` owns routes; `src/app.tsx` owns the shell. Extend `src/pages/`, `src/components/`, and existing `src/state/` owners. Read nearby Solid 2 examples before changing effects, async reads, or synchronous read-after-write behavior. A component's `onCleanup` must not write signals or stores or call `refresh` or actions (development builds throw); release resources there and make writes that must outlive the component from a cleanup returned by `onSettled`. Key a list by identifier with Solid's `<For keyed={(item) => item.id}>`, whose children receive accessors.
- Use strict TypeScript, the Solid router, and context for new shared state where appropriate. Preserve existing state ownership instead of introducing competing stores. JSX types come from `@solidjs/web` in this stack.
- Centralize styles in `src/index.css` and `src/styles/`; follow [design system](../docs/design/fe/design-system.md) and [mobile design](../docs/design/fe/mobile.md). Preserve route-level lazy loading; `build/initialAssetReport.ts` reports the initial asset size in each build, with no enforced limit.
- Controls never take their size from their label, and layout uses logical CSS so right-to-left languages mirror on their own; see [control sizing](../docs/design/fe/design-system.md) and [localization](../docs/design/fe/localization.md). `npm --prefix solid-csr-spa-template run test:e2e:layout` enforces sizing in every language.
- Read the corresponding document under `docs/design/fe/` for account, admin, forum, and call UI changes. Check keyboard interaction, narrow layouts, loading/error states, and authorization-dependent controls.

## API ownership

`src/services/api.ts` owns `apiFetch`, cookie credentials, build headers, and unauthorized-session handling. `src/state/auth.ts` owns the session as one value that changes only through its named transitions, and `src/services/session.ts` asks the server who is signed in; see [browser authentication](../docs/design/fe/browser-authentication.md). Feature wrappers in `src/services/contracts/` adapt generated clients. Preserve progress-aware upload behavior in `src/services/upload_with_progress.ts`. `VITE_API_URL` defaults to same-origin; Vite does not configure a backend proxy.

Read [API contracts](../docs/design/fe/api-contracts.md) before adding HTTP calls. `src/generated/` is generated from Rust OpenAPI and must not be edited manually or shadowed with handwritten HTTP DTOs. Update the backend source and run the root generation command in backend instructions. Persistent/binary protocols such as chat and RTC retain their explicitly typed protocol modules.

## Commands

From the root: `npm --prefix solid-csr-spa-template ci`, then `cargo xtask frontend`. The dev server listens on port 3000. Final verification is `cargo xtask frontend-check`; it includes both typechecks, zero-warning lint, Vitest, and the Vite build, but not Playwright. For focused tests, use `npm --prefix solid-csr-spa-template run test -- <test-file>`. `npm --prefix solid-csr-spa-template run typecheck:tooling` type-checks what `typecheck` does not: the browser specs and fixtures, the build plugin, and the Vite and Playwright configuration. Lint covers the same files.

For browser behavior, run `npm --prefix solid-csr-spa-template run test:e2e:chromium`, or `test:e2e` for Chromium and WebKit, with installed Playwright browsers. The config starts a local dev server; inspect each test's fixtures before assuming a backend is required. Performance tests use the separate `test:e2e:performance` script, and `test:e2e:security` checks the built frontend under the backend's Content-Security-Policy. Record browser checks actually run.

Keep `dist/`, `node_modules/`, and staged `public/eu5-locations-db/app/` untracked. EU5 staging uses root `cargo xtask eu5-web-stage`; consult [vendor instructions](../vendor/AGENTS.md).
