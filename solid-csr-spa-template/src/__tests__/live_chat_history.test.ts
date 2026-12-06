import { describe, expect, it } from "vitest";
import {
  NO_SCROLL,
  SCROLL_TO_BOTTOM,
  type ScrollIntent,
  type WindowMode,
  abandonPreserve,
  appendLive,
  beginResync,
  bufferDetached,
  bufferWhileAway,
  detachWindow,
  failResync,
  mergeLatest,
  prependOlder,
  preserveScroll,
  scrollTopAfterRender,
  trimOldest,
} from "../services/live_chat_history";

const LIMIT = 5;
const range = (from: number, to: number) =>
  Array.from({ length: to - from + 1 }, (_, index) => from + index);

describe("live chat history window", () => {
  it("trims the oldest entries at the live edge", () => {
    const update = appendLive(range(1, 5), 6, true, LIMIT);
    expect(update.list).toEqual(range(2, 6));
    expect(update).toMatchObject({ detached: false, trimmedOldest: true });
  });

  it("appends while there is room even when the reader is in history", () => {
    const update = appendLive(range(1, 3), 4, false, LIMIT);
    expect(update.list).toEqual(range(1, 4));
    expect(update.detached).toBe(false);
  });

  it("never trims under a reader scrolled into a full window", () => {
    const loaded = range(1, 5);
    const update = appendLive(loaded, 6, false, LIMIT);
    expect(update.list).toEqual(loaded);
    expect(update).toMatchObject({ detached: true, trimmedOldest: false });
  });

  it("keeps the older page just loaded and drops the newest instead", () => {
    const update = prependOlder(range(4, 7), range(1, 3), LIMIT);
    expect(update.list).toEqual(range(1, 5));
    expect(update.detached).toBe(true);
    const fits = prependOlder(range(3, 4), range(1, 2), LIMIT);
    expect(fits).toMatchObject({ list: range(1, 4), detached: false });
  });

  it("bounds live growth after an acknowledgement", () => {
    expect(trimOldest(range(1, 7), LIMIT).list).toEqual(range(3, 7));
    expect(trimOldest(range(1, 3), LIMIT).trimmedOldest).toBe(false);
  });

  it("buffers detached messages boundedly and merges them with the latest page", () => {
    let buffer: number[] = [];
    for (const value of range(1, 8)) buffer = bufferDetached(buffer, value, 3);
    expect(buffer).toEqual([6, 7, 8]);

    const message = (id: string, second: number) => ({
      id,
      createdAt: new Date(Date.UTC(2026, 8, 23, 12, 0, second)).toISOString(),
    });
    const latest = [message("a", 1), message("c", 3), message("b", 3)];
    const buffered = [message("c", 3), message("d", 4)];
    const merged = mergeLatest(latest, buffered, (item) => item, LIMIT);
    expect(merged.map((item) => item.id)).toEqual(["a", "b", "c", "d"]);
    expect(mergeLatest(latest, buffered, (item) => item, 2).map((item) => item.id)).toEqual([
      "c",
      "d",
    ]);
  });
});

describe("live chat window mode", () => {
  const live: WindowMode<number> = { kind: "live" };

  it("buffers only while the window is away from the live tail", () => {
    expect(bufferWhileAway(live, 1)).toBe(live);
    const detached = detachWindow(live);
    expect(detached).toEqual({ kind: "detached", buffer: [] });
    // Detaching again keeps what is already buffered.
    const holding = bufferWhileAway(detached, 1);
    expect(detachWindow(holding)).toBe(holding);
    let mode = holding;
    for (const value of range(2, 5)) mode = bufferWhileAway(mode, value, 3);
    expect(mode).toEqual({ kind: "detached", buffer: [3, 4, 5] });
  });

  it("reloads once at a time and keeps the buffer when a reload fails", () => {
    expect(beginResync(live)).toBeNull();
    const detached: WindowMode<number> = { kind: "detached", buffer: [1] };
    const resyncing = beginResync(detached);
    expect(resyncing).toEqual({ kind: "resyncing", buffer: [1] });
    if (!resyncing) return;
    // A second reload does not start while the first is in flight.
    expect(beginResync(resyncing)).toBeNull();
    // Messages that arrive during the reload are still held.
    const during = bufferWhileAway(resyncing, 2);
    expect(during).toEqual({ kind: "resyncing", buffer: [1, 2] });
    expect(failResync(during)).toEqual({ kind: "detached", buffer: [1, 2] });
    expect(failResync(live)).toBe(live);
  });
});

describe("live chat scroll intent", () => {
  /** One render: the list applies the intent it is given and consumes it. */
  const render = (intent: ScrollIntent, scrollHeight: number, scrollTop: number) => ({
    scrollTop: scrollTopAfterRender(intent, scrollHeight) ?? scrollTop,
    intent: NO_SCROLL,
  });

  it("scrolls to the bottom once and otherwise leaves the list alone", () => {
    const first = render(SCROLL_TO_BOTTOM, 1200, 300);
    expect(first.scrollTop).toBe(1200);
    expect(render(first.intent, 1500, first.scrollTop).scrollTop).toBe(1200);
  });

  it("keeps the reader on the same message when measured as the older page is applied", () => {
    // The reader is at the top of a 1000px list. A 50px live message renders
    // while the older page is loading, then the 500px page is prepended.
    const live = render(NO_SCROLL, 1050, 0);
    expect(live.scrollTop).toBe(0);
    const page = render(preserveScroll(1050, live.scrollTop), 1550, live.scrollTop);
    // The message that was first is now 500px down, and still at the top.
    expect(page.scrollTop).toBe(500);
  });

  it("loses the reader's place when measured before the request", () => {
    // The same sequence with the measurement taken before the request: the
    // live message's render consumes it, and nothing is left for the page.
    const live = render(preserveScroll(1000, 0), 1050, 0);
    expect(live.scrollTop).toBe(50);
    expect(render(live.intent, 1550, live.scrollTop).scrollTop).toBe(50);
  });

  it("drops a measurement whose page never arrived", () => {
    expect(abandonPreserve(preserveScroll(1000, 0))).toBe(NO_SCROLL);
    expect(abandonPreserve(SCROLL_TO_BOTTOM)).toBe(SCROLL_TO_BOTTOM);
    expect(abandonPreserve(NO_SCROLL)).toBe(NO_SCROLL);
  });
});
