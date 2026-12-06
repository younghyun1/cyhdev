import { cleanup, render, screen } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BatchStatusResponse, ProcessingStatus } from "../generated";

vi.mock("../services/all_api", () => ({
  // The dialog only reads the store; a poll that never settles keeps it still.
  photographyApi: { getBatchStatus: vi.fn(() => new Promise<never>(() => {})) },
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import ProcessingModal from "../components/photographs/ProcessingModal";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { setLocaleSignal, setTexts } from "../state/i18n";
import { resetBatchPollingForTests, trackBatch } from "../state/photo_batches";

const TEXT = EN_US_DEFAULT_TEXTS;
const NOW = "2026-09-23T00:00:00Z";

const batch = (
  batchId: string,
  createdAt: string,
  items: readonly (readonly [string, ProcessingStatus])[],
): BatchStatusResponse => {
  const completed = items.filter(([, state]) => state.status === "completed").length;
  return {
    batch_id: batchId,
    created_at: createdAt,
    total: items.length,
    completed,
    failed: 0,
    pending: items.length - completed,
    done: completed === items.length,
    items: items.map(([name, state]) => ({
      item_id: `${batchId}-${name}`,
      file_name: name,
      original_size_bytes: 1,
      status: state,
      created_at: NOW,
      updated_at: NOW,
    })),
  };
};

const QUEUED: ProcessingStatus = { status: "queued" };
const ENCODING: ProcessingStatus = { status: "encoding" };
const COMPLETED: ProcessingStatus = {
  status: "completed",
  photograph_id: "0198f4d0-aaaa-7000-8000-000000000001",
  photograph_link: "/media/a.avif",
  thumbnail_link: "/media/a-thumb.avif",
};

const chip = (name: string) => {
  const element = screen.getByText(name).closest("span");
  if (!(element instanceof HTMLElement)) throw new Error(`no chip for ${name}`);
  return element;
};

describe("photograph batch progress dialog", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    setLocaleSignal("en-US");
    setTexts(TEXT);
    resetBatchPollingForTests();
  });

  afterEach(() => {
    cleanup();
    resetBatchPollingForTests();
    vi.useRealTimers();
  });

  it("updates the rows of a batch that stays in the list", () => {
    trackBatch(batch("b1", "2026-09-23T00:00:01Z", [["a.jpg", QUEUED], ["b.jpg", QUEUED]]));
    trackBatch(batch("b2", "2026-09-23T00:00:02Z", [["c.jpg", QUEUED]]));
    render(() => <ProcessingModal show onClose={() => {}} />);
    flush();
    expect(chip("a.jpg").textContent).toContain(TEXT["photos.status_queued"]);
    expect(screen.getAllByText("0/2 encoded, 0 failed")).toHaveLength(1);

    // The same batch and item identifiers arrive again with new states, as each poll delivers them.
    trackBatch(batch("b1", "2026-09-23T00:00:01Z", [["a.jpg", COMPLETED], ["b.jpg", ENCODING]]));
    flush();
    expect(chip("a.jpg").textContent).toContain(TEXT["photos.status_completed"]);
    expect(chip("b.jpg").textContent).toContain(TEXT["photos.status_encoding"]);
    expect(screen.getAllByText("1/2 encoded, 0 failed")).toHaveLength(1);
    // The other batch is untouched and still listed once.
    expect(chip("c.jpg").textContent).toContain(TEXT["photos.status_queued"]);
  });
});
