# SolidJS 2 migration

The frontend uses exact stable SolidJS 2 pins: `solid-js` and `@solidjs/web` 2.0.5, `@solidjs/router` 2.0.1, `@solidjs/vite-plugin` 3.0.1, and `@solid-primitives/utils` 7.0.1; `package.json` is authoritative for later versions. The official Vite plugin supplies the Solid 2 native compiler; the compatibility wrapper `vite-plugin-solid` is no longer a direct dependency.

The migration began on release candidates and was promoted to stable releases on November 21, 2026; see the [dependency upgrade plan](../../plans/2026-11-21-dependency-upgrade.md). No source changes were needed for the promotion. `@solidjs/testing-library` remains on 1.0.0-rc.2 until a stable Solid 2 release exists.

2.0.5 treats a write from a component's `onCleanup` as a write inside that component again, so a setter, store setter, `refresh` or action there throws `REACTIVE_WRITE_IN_OWNED_SCOPE` in development builds. Teardown releases resources without writing, and state that outlives the component is changed from a cleanup returned by `onSettled`; see the [December 6 upgrade](../../plans/2026-12-06-dependency-upgrade.md).
