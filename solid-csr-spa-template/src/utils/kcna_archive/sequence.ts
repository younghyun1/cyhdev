// Request sequencing: which responses may still be shown.

import { PAGE_SIZE, RESULT_WINDOW } from "./constants";
import type { FailureKind } from "./failure";

/**
 * Numbers requests so only the newest one's response is applied. A response
 * for a query the reader has already left must not replace what is on screen.
 */
export interface RequestGate {
  /** Starts a request and returns its ticket; older tickets stop being current. */
  readonly begin: () => number;
  /** Whether no newer request, and no invalidation, happened since `ticket`. */
  readonly isCurrent: (ticket: number) => boolean;
  /**
   * Whether no request began after `ticket`; an invalidation alone does not
   * count. A stale ticket for which this holds was the last request made, so
   * nothing else will end the loading it started.
   */
  readonly isNewest: (ticket: number) => boolean;
  /** Makes every outstanding ticket stale without starting a request. */
  readonly invalidate: () => void;
}

export const createRequestGate = (): RequestGate => {
  let latest = 0;
  let begun = 0;
  return {
    begin: () => {
      latest += 1;
      begun = latest;
      return latest;
    },
    isCurrent: (ticket) => ticket === latest,
    isNewest: (ticket) => ticket === begun,
    invalidate: () => {
      latest += 1;
    },
  };
};

/**
 * Where loading the pages after the first stands. One value instead of a
 * loading flag and an optional failure, so "loading and failed" cannot be
 * expressed and "the server has no more" is a state of its own.
 */
export type PagePhase =
  | { readonly kind: "idle" }
  | { readonly kind: "loading" }
  | { readonly kind: "failed"; readonly failure: FailureKind }
  /** The server has nothing further for this query; no request is made again. */
  | { readonly kind: "exhausted" };

const IDLE: PagePhase = { kind: "idle" };
const LOADING: PagePhase = { kind: "loading" };
const EXHAUSTED: PagePhase = { kind: "exhausted" };

/** The result pages after the first, which the list loads as the reader scrolls. */
export interface LaterPages<T> {
  /** The query these pages belong to. */
  readonly key: string;
  readonly items: ReadonlyArray<T>;
  /** Rows the server returned for these pages, counted before repeats were dropped. */
  readonly received: number;
  readonly phase: PagePhase;
}

export const noLaterPages = <T>(): LaterPages<T> => ({
  key: "",
  items: [],
  received: 0,
  phase: IDLE,
});

/** The pages that belong to `key`; a state left over from another query is empty. */
export const pagesFor = <T>(state: LaterPages<T>, key: string): LaterPages<T> =>
  state.key === key ? state : { ...noLaterPages<T>(), key };

/**
 * Where the next page starts, or `undefined` when there is none to ask for:
 * the server ran out, or its result window is used up. The offset follows the
 * rows the server sent, not the rows kept, so a page that repeated some rows
 * is not asked for again.
 */
export const nextOffset = (state: LaterPages<unknown>): number | undefined => {
  if (state.phase.kind === "exhausted") return undefined;
  const offset = PAGE_SIZE + state.received;
  return offset >= RESULT_WINDOW ? undefined : offset;
};

/** Idle or failed becomes loading; a load in flight and an exhausted list stay as they are. */
export const pageRequested = <T>(state: LaterPages<T>, key: string): LaterPages<T> => {
  const current = pagesFor(state, key);
  return current.phase.kind === "idle" || current.phase.kind === "failed"
    ? { ...current, phase: LOADING }
    : current;
};

/**
 * Appends a page, skipping articles already shown, within the result window.
 * `first` is the first page, which the list shows but this state does not hold.
 *
 * A page shorter than the page size is the last one. A page that brings no
 * new row means the result set moved under the list, as when a snapshot was
 * reloaded: the same request would return the same rows, so paging ends there
 * instead of asking again without end.
 */
export const pageReceived = <T extends { readonly id: string }>(
  state: LaterPages<T>,
  key: string,
  page: ReadonlyArray<T>,
  first: ReadonlyArray<T> = [],
): LaterPages<T> => {
  const current = pagesFor(state, key);
  const known = new Set([...first, ...current.items].map((item) => item.id));
  const room = Math.max(0, RESULT_WINDOW - PAGE_SIZE - current.items.length);
  const fresh = page.filter((item) => !known.has(item.id)).slice(0, room);
  const last = page.length < PAGE_SIZE || fresh.length === 0;
  return {
    key,
    items: [...current.items, ...fresh],
    received: current.received + page.length,
    phase: last ? EXHAUSTED : IDLE,
  };
};

/**
 * The answer for the next page of `key` arrived after the reader left that
 * query and was dropped. The load it started ends here, so a reader who comes
 * back to the same query is not left with a spinner and no request in flight.
 */
export const pageAbandoned = <T>(state: LaterPages<T>, key: string): LaterPages<T> =>
  state.key === key && state.phase.kind === "loading" ? { ...state, phase: IDLE } : state;

export const pageFailed = <T>(
  state: LaterPages<T>,
  key: string,
  failure: FailureKind,
): LaterPages<T> => ({ ...pagesFor(state, key), phase: { kind: "failed", failure } });
