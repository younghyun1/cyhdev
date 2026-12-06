import { describe, expect, it } from "vitest";

import { PAGE_SIZE, RESULT_WINDOW } from "./constants";
import {
  createRequestGate,
  nextOffset,
  noLaterPages,
  pageAbandoned,
  pageFailed,
  pageReceived,
  pageRequested,
  pagesFor,
  type LaterPages,
} from "./sequence";

interface Row {
  readonly id: string;
}

const item = (id: string): Row => ({ id });

/** `count` rows with ids `prefix-0`, `prefix-1`, and so on. */
const rows = (prefix: string, count: number): Row[] =>
  Array.from({ length: count }, (_, index) => item(`${prefix}-${index}`));

const empty = (): LaterPages<Row> => noLaterPages<Row>();

describe("request gate", () => {
  it("lets only the newest ticket apply its result", () => {
    const gate = createRequestGate();
    const first = gate.begin();
    expect(gate.isCurrent(first)).toBe(true);
    const second = gate.begin();
    expect(gate.isCurrent(first)).toBe(false);
    expect(gate.isCurrent(second)).toBe(true);
  });

  it("makes every outstanding ticket stale when invalidated", () => {
    const gate = createRequestGate();
    const ticket = gate.begin();
    gate.invalidate();
    expect(gate.isCurrent(ticket)).toBe(false);
  });

  it("tells a stale ticket that was the last request from one a later request replaced", () => {
    const gate = createRequestGate();
    const first = gate.begin();
    gate.invalidate();
    gate.invalidate();
    expect(gate.isNewest(first)).toBe(true);
    const second = gate.begin();
    expect(gate.isNewest(first)).toBe(false);
    expect(gate.isNewest(second)).toBe(true);
  });
});

describe("later result pages", () => {
  it("starts empty for a query it has not seen", () => {
    const state = pageReceived(empty(), "q=a", [item("1")]);
    expect(pagesFor(state, "q=a").items).toEqual([item("1")]);
    expect(pagesFor(state, "q=b").items).toEqual([]);
    expect(pagesFor(state, "q=b").phase).toEqual({ kind: "idle" });
  });

  it("appends pages without repeating an article", () => {
    let state = pageReceived(empty(), "k", [item("1"), item("2")]);
    state = pageReceived(state, "k", [item("2"), item("3")]);
    expect(state.items.map((entry) => entry.id)).toEqual(["1", "2", "3"]);
  });

  it("goes from idle to loading to failed, and loads again from failed", () => {
    let state = pageRequested(empty(), "k");
    expect(state.phase).toEqual({ kind: "loading" });
    // A second request while one is in flight changes nothing.
    expect(pageRequested(state, "k")).toBe(state);
    state = pageFailed(state, "k", "network");
    expect(state.phase).toEqual({ kind: "failed", failure: "network" });
    state = pageRequested(state, "k");
    expect(state.phase).toEqual({ kind: "loading" });
  });

  it("drops what belongs to another query when a new one is requested", () => {
    const state = pageReceived(empty(), "old", rows("old", PAGE_SIZE));
    const next = pageRequested(state, "new");
    expect(next).toEqual({ key: "new", items: [], received: 0, phase: { kind: "loading" } });
  });

  it("keeps paging after a full page of new rows", () => {
    const state = pageReceived(pageRequested(empty(), "k"), "k", rows("a", PAGE_SIZE));
    expect(state.phase).toEqual({ kind: "idle" });
    expect(nextOffset(state)).toBe(2 * PAGE_SIZE);
  });

  it("ends paging on an empty page", () => {
    const loaded = pageReceived(empty(), "k", rows("a", PAGE_SIZE));
    const state = pageReceived(pageRequested(loaded, "k"), "k", []);
    expect(state.items).toHaveLength(PAGE_SIZE);
    expect(state.phase).toEqual({ kind: "exhausted" });
    expect(nextOffset(state)).toBeUndefined();
    // Exhausted is final for the query: another request does not start a load.
    expect(pageRequested(state, "k")).toBe(state);
  });

  it("ends paging on a short page and keeps its rows", () => {
    const state = pageReceived(empty(), "k", rows("a", PAGE_SIZE - 1));
    expect(state.items).toHaveLength(PAGE_SIZE - 1);
    expect(state.phase).toEqual({ kind: "exhausted" });
    expect(nextOffset(state)).toBeUndefined();
  });

  it("ends paging on a page that only repeats rows already shown", () => {
    const loaded = pageReceived(empty(), "k", rows("a", PAGE_SIZE));
    // The result set moved under the list, so the next page is the last one again.
    const state = pageReceived(pageRequested(loaded, "k"), "k", rows("a", PAGE_SIZE));
    expect(state.items).toHaveLength(PAGE_SIZE);
    expect(state.phase).toEqual({ kind: "exhausted" });
    expect(nextOffset(state)).toBeUndefined();
  });

  it("counts the first page among the rows already shown", () => {
    const first = rows("a", PAGE_SIZE);
    // The second page is the first page again: nothing is added and paging ends.
    const repeated = pageReceived(pageRequested(empty(), "k"), "k", rows("a", PAGE_SIZE), first);
    expect(repeated.items).toEqual([]);
    expect(repeated.phase).toEqual({ kind: "exhausted" });
    // A page that overlaps the first page keeps only its new rows and goes on.
    const overlapping = [...rows("a", 10), ...rows("b", PAGE_SIZE - 10)];
    const shifted = pageReceived(pageRequested(empty(), "k"), "k", overlapping, first);
    expect(shifted.items).toEqual(rows("b", PAGE_SIZE - 10));
    expect(shifted.phase).toEqual({ kind: "idle" });
    expect(nextOffset(shifted)).toBe(2 * PAGE_SIZE);
  });

  it("advances the offset by the rows received, not the rows kept", () => {
    const loaded = pageReceived(empty(), "k", rows("a", PAGE_SIZE));
    const overlapping = [...rows("a", 20), ...rows("b", PAGE_SIZE - 20)];
    const state = pageReceived(loaded, "k", overlapping);
    expect(state.items).toHaveLength(2 * PAGE_SIZE - 20);
    expect(state.received).toBe(2 * PAGE_SIZE);
    expect(state.phase).toEqual({ kind: "idle" });
    expect(nextOffset(state)).toBe(3 * PAGE_SIZE);
  });

  it("ends a load whose answer was dropped, so a reader back on the query can page again", () => {
    // Query A asks for its second page; the reader moves to B and back to A
    // before the answer comes, so the gate drops it.
    const gate = createRequestGate();
    let state = pageRequested(empty(), "a");
    const ticket = gate.begin();
    gate.invalidate();
    gate.invalidate();
    expect(gate.isCurrent(ticket)).toBe(false);
    expect(gate.isNewest(ticket)).toBe(true);
    state = pageAbandoned(state, "a");
    expect(pagesFor(state, "a").phase).toEqual({ kind: "idle" });
    expect(nextOffset(pagesFor(state, "a"))).toBe(PAGE_SIZE);
  });

  it("leaves another query's pages, and states that are not loading, alone when an answer is dropped", () => {
    const other = pageRequested(empty(), "b");
    expect(pageAbandoned(other, "a")).toBe(other);
    const failed = pageFailed(empty(), "a", "network");
    expect(pageAbandoned(failed, "a")).toBe(failed);
    const exhausted = pageReceived(empty(), "a", []);
    expect(pageAbandoned(exhausted, "a")).toBe(exhausted);
  });

  it("starts over for a new query after the old one was exhausted", () => {
    const done = pageReceived(empty(), "old", []);
    expect(nextOffset(pagesFor(done, "new"))).toBe(PAGE_SIZE);
    expect(pageRequested(done, "new").phase).toEqual({ kind: "loading" });
  });

  it("stops at the server's result window", () => {
    expect(nextOffset(empty())).toBe(PAGE_SIZE);
    const full: LaterPages<Row> = { ...empty(), received: RESULT_WINDOW - PAGE_SIZE };
    expect(nextOffset(full)).toBeUndefined();
    const held = rows("held", RESULT_WINDOW - PAGE_SIZE - 10);
    const nearly = pageReceived({ ...empty(), key: "k", items: held, received: held.length }, "k", rows("new", 30));
    expect(nearly.items.length).toBe(RESULT_WINDOW - PAGE_SIZE);
  });
});
