# Browser application

The SolidJS single-page application for the site: pages, shell, shared state, and the generated API client. [AGENTS.md](AGENTS.md) holds the conventions, API ownership, and test commands; [docs/design/fe](../docs/design/fe) holds the design documents, starting with the [route inventory](../docs/design/fe/site-map.md).

## Stack

`package.json` and `package-lock.json` are authoritative for versions. The Solid 2 family is pinned to exact stable versions and moves together: `solid-js`, `@solidjs/web`, `@solidjs/router`, `@solidjs/vite-plugin`, and `@solid-primitives/utils`. Lists keyed by identifier use Solid's own `<For keyed>`; the keyed helper of `@solid-primitives` left kept rows stale under Solid 2 and was removed. Solid 2 is not Solid 1: writes flush on a microtask, effects are (compute, apply) pairs, and async reads suspend to the nearest `<Loading>`.

- `@solidjs/testing-library` has no stable Solid 2 release yet and stays on its release candidate.
- TypeScript 7 supplies `tsc` through the `@typescript/native` npm alias. The `typescript` alias resolves to TypeScript 6 for tools such as `typescript-eslint` that need programmatic compiler access.
- Tailwind 4 is configured in CSS (`src/index.css`), not in a JavaScript config file.
- `src/components/LineChart.tsx` draws charts on Chart.js directly; `solid-chartjs` requires Solid 1.

## Commands

Run these from the repository root so local and image builds use the same paths and inputs.

| Need | Command |
| --- | --- |
| Install locked dependencies | `npm --prefix solid-csr-spa-template ci` |
| Development server on port 3000 | `cargo xtask frontend` |
| Type check, lint, unit tests, and bundle | `cargo xtask frontend-check` |
| One unit test file | `npm --prefix solid-csr-spa-template run test -- <test-file>` |
| Browser tests in Chromium | `npm --prefix solid-csr-spa-template run test:e2e:chromium` |
| Install and build the assets | `cargo xtask frontend-build` |

The bundle is written to `dist/` and served by the backend; `VITE_API_URL` defaults to the same origin.
