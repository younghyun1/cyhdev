import L from "leaflet";

const VALIDATORS = 1024, CHECKS = 4, VALIDATOR_LENGTH = 128;

/** The server's validator for a tile: its entity tag, else its modification time, else none. */
export function terrainValidator(headers: Headers): string | null {
  const value = headers.get("etag") ?? headers.get("last-modified");
  return value !== null && value.length > 0 && value.length <= VALIDATOR_LENGTH ? value : null;
}
/** The tile URL for one version of its file; the server ignores the query, the browser cache does not. */
export const versionedTerrainUrl = (url: string, version: string) => `${url}?v=${encodeURIComponent(version)}`;
/**
 * Whether a tile must be fetched again. `shown` is the validator of the image on screen: null when
 * the image is current but its validator was never learned, undefined when nothing usable is shown.
 * A tile whose server sends no validator cannot be proven unchanged, so it always reloads.
 */
export const terrainTileStale = (shown: string | null | undefined, current: string | null) => current === null || shown === undefined || shown !== null && shown !== current;

type PassOptions = {
  readonly tiles: readonly string[];
  readonly concurrency: number;
  /** The validator the server reports now; null when it sends none or the tile is unavailable. */
  readonly check: (url: string, signal: AbortSignal) => Promise<string | null>;
  /** Act on the answer; true means a reload began and will be reported through `settled`. */
  readonly apply: (url: string, validator: string | null) => boolean;
  readonly done: (failed: boolean) => void;
};

/**
 * A bound on requests in flight, shared by every caller of `run`. A task that finds the bound
 * reached waits in line and starts when an earlier one ends; the line is as long as the callers'
 * own outstanding work, which each of them bounds.
 */
export function createRequestLimit(limit: number) {
  let active = 0;
  const waiting: Array<() => void> = [];
  const release = () => {
    const next = waiting.shift();
    if (next === undefined) --active; else next();
  };
  return {
    run<T>(task: () => Promise<T>): Promise<T> {
      return new Promise<T>((resolve, reject) => {
        const start = () => { void task().then(resolve, reject).finally(release); };
        if (active < limit) { ++active; start(); } else waiting.push(start);
      });
    },
  };
}

/** One refresh pass: check every live tile with bounded concurrency, then wait for the reloads it started. */
export function createTerrainPass(options: PassOptions) {
  const controller = new AbortController(), reloading = new Set<string>();
  let next = 0, checking = 0, failed = false, finished = false;
  const finish = () => {
    if (finished || controller.signal.aborted || next < options.tiles.length || checking > 0 || reloading.size > 0) return;
    finished = true; options.done(failed);
  };
  const pump = () => {
    while (!controller.signal.aborted && checking < options.concurrency && next < options.tiles.length) {
      const url = options.tiles[next++];
      if (url === undefined) continue;
      ++checking;
      // An unreachable tile is treated like one without a validator: the reload reports the real failure.
      void options.check(url, controller.signal).catch(() => null).then(validator => {
        --checking;
        if (controller.signal.aborted) return;
        if (options.apply(url, validator)) reloading.add(url);
        pump(); finish();
      });
    }
  };
  // Completing through a microtask keeps an empty pass asynchronous like every other one.
  queueMicrotask(() => { pump(); finish(); });
  return {
    /** A reload this pass started has loaded, failed, or lost its tile. */
    settled(url: string, error: boolean) { if (reloading.delete(url)) { failed ||= error; finish(); } },
    cancel() { controller.abort(); },
  };
}

/**
 * Squaremap tiles that refresh in place. Each live tile is revalidated with a bodiless request and
 * only tiles whose file changed are fetched again, by pointing the existing image at a URL carrying
 * the new validator. Leaflet keeps its load and error listeners on the image, so the layer's tile
 * events still fire for exactly those tiles and unchanged terrain is neither blanked nor re-read.
 */
export function createTerrainTiles(template: string, options: L.TileLayerOptions) {
  const validators = new Map<string, string>(), live = new Map<string, HTMLImageElement>(), urls = new WeakMap<HTMLElement, string>();
  const usable = new WeakSet<HTMLElement>(), learning = new Set<string>(), lifetime = new AbortController();
  let pass: ReturnType<typeof createTerrainPass> | undefined, learners = 0;
  // Learning and refresh passes each keep at most four checks outstanding, and they share these
  // four slots, so the tile server never sees more than four HEAD requests from one page.
  const requests = createRequestLimit(CHECKS);
  const remember = (url: string, validator: string) => {
    validators.delete(url);
    if (validators.size >= VALIDATORS) { const oldest = validators.keys().next(); if (!oldest.done) validators.delete(oldest.value); }
    validators.set(url, validator);
  };
  const check = (url: string, signal: AbortSignal) => requests.run(async () => {
    // A check that waited for a slot may belong to a pass or a layer that has ended since.
    if (signal.aborted) return null;
    const response = await fetch(url, { method: "HEAD", cache: "no-store", credentials: "omit", signal });
    return response.ok ? terrainValidator(response.headers) : null;
  });
  class TerrainLayer extends L.TileLayer {
    override getTileUrl(coords: L.Coords): string {
      const url = super.getTileUrl(coords), validator = validators.get(url);
      return validator === undefined ? url : versionedTerrainUrl(url, validator);
    }
    override createTile(coords: L.Coords, done: L.DoneCallback): HTMLElement {
      const tile = super.createTile(coords, done), url = super.getTileUrl(coords);
      if (tile instanceof HTMLImageElement) { urls.set(tile, url); live.set(url, tile); }
      return tile;
    }
  }
  const layer = new TerrainLayer(template, options);
  // A tile loaded through its plain URL has no validator yet. Learning it now lets the next pass
  // prove the tile unchanged; the image itself is left alone.
  const learn = () => {
    while (learners < CHECKS && learning.size > 0 && !lifetime.signal.aborted) {
      const [url] = learning;
      if (url === undefined) break;
      learning.delete(url); ++learners;
      void check(url, lifetime.signal).catch(() => null).then(validator => {
        --learners;
        if (validator !== null && live.has(url) && !validators.has(url)) remember(url, validator);
        learn();
      });
    }
  };
  const onLoad = (event: L.TileEvent) => {
    const url = urls.get(event.tile);
    if (url === undefined || live.get(url) !== event.tile) return;
    // Leaflet swaps in its error image after a failure; that image is not terrain.
    if (event.tile.getAttribute("src") === options.errorTileUrl) usable.delete(event.tile); else usable.add(event.tile);
    pass?.settled(url, false);
    if (usable.has(event.tile) && !validators.has(url)) { learning.add(url); learn(); }
  };
  const onError = (event: L.TileEvent) => {
    const url = urls.get(event.tile);
    if (url === undefined) return;
    // Nothing valid is on screen any more, so the next pass must fetch this tile whatever its validator.
    usable.delete(event.tile); validators.delete(url); pass?.settled(url, true);
  };
  const onUnload = (event: L.TileEvent) => {
    const url = urls.get(event.tile);
    if (url === undefined || live.get(url) !== event.tile) return;
    live.delete(url); learning.delete(url); pass?.settled(url, false);
  };
  // Leaflet abandons tiles still loading at the old zoom when the zoom changes: it detaches them and
  // fires tileabort, not tileunload. Such a tile is gone just the same, and an abandoned image fires
  // no tileload when reloaded, so a pass waiting for it would never end.
  layer.on("tileload", onLoad).on("tileerror", onError).on("tileunload", onUnload).on("tileabort", onUnload);
  return {
    layer,
    /** Revalidate every live tile; `token` versions tiles whose server sends no validator. */
    refresh(token: string, done: (failed: boolean) => void) {
      pass?.cancel();
      const current = createTerrainPass({
        tiles: [...live.keys()], concurrency: CHECKS, check,
        apply: (url, validator) => {
          const tile = live.get(url);
          // Only a tile on the map can report its reload; anything else is not worth fetching.
          if (!tile?.isConnected) return false;
          const shown = validators.get(url) ?? (usable.has(tile) ? null : undefined);
          if (validator !== null) remember(url, validator); else validators.delete(url);
          if (!terrainTileStale(shown, validator)) return false;
          tile.src = versionedTerrainUrl(url, validator ?? token);
          return true;
        },
        done: failed => { if (pass === current) pass = undefined; done(failed); },
      });
      pass = current;
    },
    dispose() { pass?.cancel(); pass = undefined; lifetime.abort(); layer.off("tileload", onLoad).off("tileerror", onError).off("tileunload", onUnload).off("tileabort", onUnload); live.clear(); learning.clear(); },
  };
}
