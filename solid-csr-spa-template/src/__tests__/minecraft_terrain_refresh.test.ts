import type L from "leaflet";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createTerrainRefresh } from "../components/minecraft/terrainRefresh";
import { createRequestLimit, createTerrainPass, createTerrainTiles, terrainTileStale, terrainValidator, versionedTerrainUrl } from "../components/minecraft/terrainTiles";

type Done = (failed: boolean) => void;
/** The completion callback handed to the n-th pass. */
const done = (reload: ReturnType<typeof vi.fn>, call: number): Done => {
  const callback: unknown = reload.mock.calls[call]?.[1];
  if (typeof callback !== "function") throw new Error(`Pass ${call} was not started`);
  return callback as Done;
};

describe("Minecraft terrain refresh", () => {
  beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(1000); });
  afterEach(() => { vi.useRealTimers(); });

  it("keeps a manual refresh queued while initial tiles load", () => {
    const reload = vi.fn(), report = vi.fn();
    const refresh = createTerrainRefresh({ loading: () => true, reload, report });
    refresh.request(); refresh.request();
    expect(reload).not.toHaveBeenCalled();
    expect(report).toHaveBeenLastCalledWith("refreshing");
    refresh.loaded();
    expect(reload).toHaveBeenCalledExactlyOnceWith(1000, expect.any(Function));
    // Tile loads during the pass do not end it; only the pass does.
    refresh.loaded();
    expect(report).toHaveBeenLastCalledWith("refreshing");
    done(reload, 0)(false);
    expect(report).toHaveBeenLastCalledWith("complete");
    refresh.dispose();
  });

  it("completes a pass in which no tile changed", () => {
    const report = vi.fn();
    const refresh = createTerrainRefresh({ loading: () => false, reload: (_nonce, finished) => finished(false), report });
    refresh.request();
    expect(report.mock.calls.map(call => call[0] as string)).toEqual(["refreshing", "complete"]);
    refresh.dispose();
  });

  it("uses distinct versions at an identical or decreasing wall clock and coalesces pending work", () => {
    const reload = vi.fn(), report = vi.fn();
    const refresh = createTerrainRefresh({ loading: () => false, reload, report });
    refresh.request(); refresh.request(); refresh.request();
    expect(reload).toHaveBeenCalledTimes(1);
    // Requests made during a pass run once more after it, however many there were.
    done(reload, 0)(false);
    expect(report).toHaveBeenLastCalledWith("refreshing");
    done(reload, 1)(false);
    expect(report).toHaveBeenLastCalledWith("complete");
    expect(reload.mock.calls.map(call => call[0] as number)).toEqual([1000, 1001]);
    vi.setSystemTime(500); refresh.request();
    expect(reload.mock.calls.map(call => call[0] as number)).toEqual([1000, 1001, 1002]);
    refresh.dispose();
  });

  it("reports missing tiles as partial and resets the failure state on retry", () => {
    const reload = vi.fn(), report = vi.fn();
    const refresh = createTerrainRefresh({ loading: () => false, reload, report });
    refresh.request(); done(reload, 0)(true);
    expect(report).toHaveBeenLastCalledWith("partial");
    refresh.request(); done(reload, 1)(false);
    expect(report).toHaveBeenLastCalledWith("complete");
    refresh.dispose();
  });

  it("starts after stalled initial tiles and releases a stalled refresh control after bounded waits", () => {
    const reload = vi.fn(), report = vi.fn();
    const refresh = createTerrainRefresh({ loading: () => true, reload, report });
    refresh.request(); vi.advanceTimersByTime(30_000);
    expect(reload).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(30_000);
    expect(report).toHaveBeenLastCalledWith("partial");
    // The abandoned pass answering late changes nothing.
    done(reload, 0)(false);
    expect(report).toHaveBeenLastCalledWith("partial");
    refresh.dispose();
  });

  it("runs queued work when a stalled pass is abandoned", () => {
    const reload = vi.fn(), report = vi.fn();
    const refresh = createTerrainRefresh({ loading: () => false, reload, report });
    refresh.request(); refresh.request(); vi.advanceTimersByTime(30_000);
    expect(reload).toHaveBeenCalledTimes(2);
    done(reload, 0)(true);
    expect(report).toHaveBeenLastCalledWith("refreshing");
    done(reload, 1)(false);
    expect(report).toHaveBeenLastCalledWith("complete");
    refresh.dispose();
  });

  it("disposal cancels queued work and ignores late tile loads", () => {
    const reload = vi.fn(), report = vi.fn();
    const refresh = createTerrainRefresh({ loading: () => true, reload, report });
    refresh.request(); refresh.dispose(); refresh.loaded(); refresh.request(); vi.runAllTimers();
    expect(reload).not.toHaveBeenCalled();
    expect(report).toHaveBeenCalledExactlyOnceWith("refreshing");
  });
});

describe("Minecraft terrain validators", () => {
  it("prefers the entity tag, falls back to the modification time, and bounds what it keeps", () => {
    expect(terrainValidator(new Headers({ etag: 'W/"1-2"', "last-modified": "Mon, 05 Oct 2026 10:00:00 GMT" }))).toBe('W/"1-2"');
    expect(terrainValidator(new Headers({ "last-modified": "Mon, 05 Oct 2026 10:00:00 GMT" }))).toBe("Mon, 05 Oct 2026 10:00:00 GMT");
    expect(terrainValidator(new Headers())).toBeNull();
    expect(terrainValidator(new Headers({ etag: "a".repeat(129) }))).toBeNull();
    expect(versionedTerrainUrl("/minecraft/map/tiles/world/3/0_-1.png", 'W/"1-2"')).toBe("/minecraft/map/tiles/world/3/0_-1.png?v=W%2F%221-2%22");
  });

  it("reloads a tile only when its file changed or cannot be proven unchanged", () => {
    expect(terrainTileStale("a", "a")).toBe(false);
    expect(terrainTileStale("a", "b")).toBe(true);
    // A current image whose validator was never learned adopts the server's without a reload.
    expect(terrainTileStale(null, "a")).toBe(false);
    // Nothing usable on screen, or no validator from the server: fetch again.
    expect(terrainTileStale(undefined, "a")).toBe(true);
    for (const shown of ["a", null, undefined]) expect(terrainTileStale(shown, null)).toBe(true);
  });
});

describe("Minecraft terrain refresh pass", () => {
  const flush = async () => { for (let i = 0; i < 8; ++i) await Promise.resolve(); };
  /** A pass over `shown` tiles whose server validators are `current`; reloads follow the production rule. */
  function setup(shown: Record<string, string | null | undefined>, current: Record<string, string | null | Error>, concurrency = 2) {
    const reloads: string[] = [], finished = vi.fn(), pending = new Map<string, (validator: string | null) => void>();
    let active = 0, peak = 0;
    const check = vi.fn((url: string, _signal: AbortSignal) => {
      peak = Math.max(peak, ++active);
      return new Promise<string | null>((resolve, reject) => {
        pending.set(url, validator => { --active; const answer = current[url]; if (answer instanceof Error) reject(answer); else resolve(validator); });
      });
    });
    const pass = createTerrainPass({ tiles: Object.keys(shown), concurrency, check, done: finished,
      apply: (url, validator) => { if (!terrainTileStale(shown[url], validator)) return false; reloads.push(url); return true; } });
    const answer = (url: string) => { const resolve = pending.get(url); pending.delete(url); const value = current[url]; resolve?.(value instanceof Error || value === undefined ? null : value); };
    return { pass, reloads, finished, check, answer, peak: () => peak };
  }

  it("finishes without reloading anything when every validator is unchanged", async () => {
    const { reloads, finished, answer, check } = setup({ a: "1", b: "2", c: null }, { a: "1", b: "2", c: "3" });
    await flush(); answer("a"); answer("b"); await flush(); answer("c"); await flush();
    expect(check).toHaveBeenCalledTimes(3);
    expect(reloads).toEqual([]);
    expect(finished).toHaveBeenCalledExactlyOnceWith(false);
  });

  it("finishes an empty pass", async () => {
    const { finished } = setup({}, {});
    await flush();
    expect(finished).toHaveBeenCalledExactlyOnceWith(false);
  });

  it("reloads exactly the changed tiles and waits for them before finishing", async () => {
    const { pass, reloads, finished, answer, peak } = setup({ a: "1", b: "2", c: "3", d: undefined, e: "5" }, { a: "1", b: "9", c: null, d: "4", e: new Error("offline") });
    await flush();
    for (const url of ["a", "b", "c", "d", "e"]) { answer(url); await flush(); }
    expect(peak()).toBe(2);
    expect(reloads).toEqual(["b", "c", "d", "e"]);
    expect(finished).not.toHaveBeenCalled();
    pass.settled("a", true); pass.settled("b", false); pass.settled("c", false); pass.settled("d", false);
    expect(finished).not.toHaveBeenCalled();
    // The unreachable tile's reload fails, which is what marks the pass partial.
    pass.settled("e", true); pass.settled("e", false);
    expect(finished).toHaveBeenCalledExactlyOnceWith(true);
  });

  it("stops checking and never reports after it is cancelled", async () => {
    const { pass, finished, answer, check } = setup({ a: "1", b: "2", c: "3" }, { a: "9", b: "2", c: "3" }, 1);
    await flush();
    expect(check).toHaveBeenCalledTimes(1);
    expect(check.mock.calls[0]?.[1].aborted).toBe(false);
    pass.cancel();
    expect(check.mock.calls[0]?.[1].aborted).toBe(true);
    answer("a"); await flush();
    expect(check).toHaveBeenCalledTimes(1);
    expect(finished).not.toHaveBeenCalled();
  });
});

describe("Minecraft terrain tiles", () => {
  const flush = async () => { for (let i = 0; i < 16; ++i) await Promise.resolve(); };
  /** A layer whose HEAD requests wait until `answer` is called; every tile reports validator "1". */
  function setup() {
    const pending: Array<() => void> = [], urls: string[] = [];
    let active = 0, peak = 0;
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      urls.push(url); peak = Math.max(peak, ++active);
      return new Promise(resolve => { pending.push(() => { --active; resolve({ ok: true, headers: new Headers({ etag: '"1"' }) }); }); });
    }));
    const terrain = createTerrainTiles("/tiles/{x}_{y}.png", { errorTileUrl: "/error.png" });
    const map = document.createElement("div");
    document.body.append(map);
    /** A tile as Leaflet adds it: created, then attached to the map. */
    const tile = (x: number) => {
      const coords = { x, y: 0, z: 3 } as L.Coords;
      const element = terrain.layer.createTile(coords, () => {});
      map.append(element);
      return { element, coords };
    };
    const answer = async () => { while (pending.length > 0) { pending.splice(0).forEach(done => { done(); }); await flush(); } };
    return { terrain, map, tile, answer, urls, pending, peak: () => peak };
  }
  afterEach(() => { vi.unstubAllGlobals(); document.body.replaceChildren(); });

  it("forgets a tile Leaflet abandoned during a zoom, so the next refresh neither fetches it nor waits for it", async () => {
    const { terrain, tile, answer, urls } = setup();
    const loaded = tile(0), abandoned = tile(1);
    terrain.layer.fire("tileload", { tile: loaded.element, coords: loaded.coords });
    await answer();
    // What Leaflet does to a tile still loading at the old zoom.
    abandoned.element.remove();
    terrain.layer.fire("tileabort", { tile: abandoned.element, coords: abandoned.coords });
    const done = vi.fn();
    terrain.refresh("token", done);
    await flush(); await answer();
    expect(urls.filter(url => url.includes("1_0"))).toEqual([]);
    expect(urls.filter(url => url.includes("0_0"))).toHaveLength(2);
    expect(done).toHaveBeenCalledExactlyOnceWith(false);
    terrain.dispose();
  });

  it("does not reload a tile that is no longer on the map", async () => {
    const { terrain, tile, answer } = setup();
    const detached = tile(0);
    detached.element.remove();
    const done = vi.fn();
    terrain.refresh("token", done);
    await flush(); await answer();
    expect(detached.element.getAttribute("src")).toBe("/tiles/0_0.png");
    expect(done).toHaveBeenCalledExactlyOnceWith(false);
    terrain.dispose();
  });

  it("keeps learning and refresh checks within one shared limit of four", async () => {
    const { terrain, tile, answer, pending, peak } = setup();
    const tiles = Array.from({ length: 6 }, (_, x) => tile(x));
    for (const { element, coords } of tiles) terrain.layer.fire("tileload", { tile: element, coords });
    const done = vi.fn();
    terrain.refresh("token", done);
    await flush();
    expect(pending).toHaveLength(4);
    await answer();
    expect(peak()).toBe(4);
    expect(done).toHaveBeenCalledExactlyOnceWith(false);
    terrain.dispose();
  });

  it("starts waiting work in order as slots free up", async () => {
    const limit = createRequestLimit(1), order: string[] = [];
    let release: () => void = () => {};
    const first = limit.run(() => new Promise<void>(resolve => { order.push("first"); release = resolve; }));
    const second = limit.run(async () => { order.push("second"); });
    await flush();
    expect(order).toEqual(["first"]);
    release();
    await Promise.all([first, second]);
    expect(order).toEqual(["first", "second"]);
  });
});
