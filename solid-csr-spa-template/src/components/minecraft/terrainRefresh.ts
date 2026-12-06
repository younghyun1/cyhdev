export type TerrainRefreshState = "idle" | "refreshing" | "complete" | "partial";

type RefreshOptions = {
  readonly loading: () => boolean;
  /** Begin one pass over the live tiles; `done` is called once when every checked tile has settled. */
  readonly reload: (nonce: number, done: (failed: boolean) => void) => void;
  readonly report: (state: TerrainRefreshState) => void;
};

/** Coalesce refreshes during loading; a stalled request cannot lock the refresh control. */
export function createTerrainRefresh(options: RefreshOptions) {
  let queued = false, running = false, disposed = false, nonce = 0, pass = 0;
  let timeout: ReturnType<typeof setTimeout> | undefined;
  const clearTimeoutHandle = () => { clearTimeout(timeout); timeout = undefined; };
  // An unchanged map reloads no tile and fires no load event, so the pass itself reports its end.
  const finish = (current: number, failed: boolean) => {
    if (disposed || current !== pass) return;
    clearTimeoutHandle(); running = false;
    if (queued) start(); else options.report(failed ? "partial" : "complete");
  };
  function start() {
    queued = false; running = true;
    const current = ++pass;
    clearTimeoutHandle();
    // A pass that outlives this bound is abandoned as partial; its late answer no longer counts.
    timeout = setTimeout(() => { ++pass; running = false; if (queued) start(); else options.report("partial"); }, 30_000);
    // The wall clock can repeat or move backwards; tiles without a validator still need a new URL each pass.
    nonce = Math.max(Date.now(), nonce + 1);
    options.reload(nonce, failed => finish(current, failed));
  }
  /** The layer finished loading its tiles; work queued behind the initial load may begin. */
  const loaded = () => { if (!disposed && queued && !running) start(); };
  const request = () => {
    if (disposed) return;
    options.report("refreshing");
    if (running) queued = true;
    else if (options.loading()) {
      queued = true;
      clearTimeoutHandle();
      // Tiles that never finish loading are checked, and so requested again, after this bounded wait.
      timeout = setTimeout(start, 30_000);
    } else start();
  };
  return { request, loaded, dispose: () => { disposed = true; clearTimeoutHandle(); } };
}
