import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal, flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { loads } = vi.hoisted(() => ({
  loads: [] as { url: string; resolve: () => void; reject: () => void }[],
}));

// Each load waits for the test to settle it.
vi.mock("../components/photographs/imagePreloader", () => ({
  createImagePreloader: () => ({
    load: (url: string) =>
      new Promise<void>((resolve, reject) => {
        loads.push({ url, resolve, reject: () => reject(new Error(`failed ${url}`)) });
      }),
    warm: () => {},
    retain: () => {},
    clear: () => {},
    size: 0,
  }),
}));

import PhotoStageImage from "../components/photographs/PhotoStageImage";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { setLocaleSignal, setTexts } from "../state/i18n";

const TEXT = EN_US_DEFAULT_TEXTS;
const lastLoad = (url: string) => {
  const load = loads.filter((entry) => entry.url === url).at(-1);
  if (!load) throw new Error(`no load for ${url}`);
  return load;
};

describe("photograph stage image", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(TEXT);
    loads.length = 0;
  });

  afterEach(() => cleanup());

  it("shows a failure only for the load that failed", async () => {
    const [src, setSrc] = createSignal("a.jpg");
    const { container } = render(() => <PhotoStageImage src={src()} alt="" neighbors={[]} />);

    lastLoad("a.jpg").reject();
    expect(await screen.findByText(TEXT["photos.image_load_failed"])).toBeTruthy();

    // A retry is a new load: loading, not the stale error.
    fireEvent.click(screen.getByRole("button", { name: TEXT["photos.image_retry"] }));
    flush();
    expect(screen.queryByText(TEXT["photos.image_load_failed"])).toBeNull();
    expect(loads.filter((entry) => entry.url === "a.jpg")).toHaveLength(2);
    lastLoad("a.jpg").reject();
    expect(await screen.findByText(TEXT["photos.image_load_failed"])).toBeTruthy();

    // Another photo, then back: the failed photo is asked for again.
    setSrc("b.jpg");
    flush();
    expect(screen.queryByText(TEXT["photos.image_load_failed"])).toBeNull();
    setSrc("a.jpg");
    flush();
    expect(screen.queryByText(TEXT["photos.image_load_failed"])).toBeNull();
    expect(loads.filter((entry) => entry.url === "a.jpg")).toHaveLength(3);
    lastLoad("a.jpg").resolve();
    await waitFor(() => expect(container.querySelector("img")?.getAttribute("src")).toBe("a.jpg"));
  });
});
