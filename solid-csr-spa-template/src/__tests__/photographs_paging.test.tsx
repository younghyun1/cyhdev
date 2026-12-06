import { cleanup, render, waitFor } from "@solidjs/testing-library";
import type { RouteSectionProps } from "@solidjs/router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { api } = vi.hoisted(() => ({
  api: { getPhotographs: vi.fn(), getPhotographDetail: vi.fn() },
}));

vi.mock("@solidjs/router", () => ({
  useNavigate: () => vi.fn(),
  useLocation: () => ({ pathname: "/photographs" }),
}));

vi.mock("../services/all_api", () => ({
  photographyApi: api,
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import Photographs from "../pages/photographs";
import type { PhotographItem } from "../generated";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { sessionAnonymous } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";

const photo = (id: string): PhotographItem => ({
  photograph_comments: `Photograph ${id}`,
  photograph_created_at: "2026-09-03T08:00:00.000Z",
  photograph_id: id,
  photograph_image_type: 0,
  photograph_is_on_cloud: true,
  photograph_lat: 37.5,
  photograph_link: `https://example.test/${id}.jpg`,
  photograph_lon: 127,
  photograph_shot_at: "2026-09-01T10:00:00.000Z",
  photograph_thumbnail_link: `https://example.test/${id}-thumb.jpg`,
  photograph_total_downvotes: 0,
  photograph_total_upvotes: 0,
  photograph_updated_at: "2026-09-03T08:00:00.000Z",
  photograph_view_count: 0,
  user_id: "33333333-3333-4333-8333-333333333333",
});

const page = (number: number, hasNext: boolean) => ({
  data: {
    items: [photo(`p${number}`)],
    pagination: { has_next: hasNext, has_prev: number > 1, page: number, page_size: 24, total_items: 3, total_pages: 3 },
  },
});

/**
 * The browser's observer for a sentinel that stays in view. Like the real
 * one, it reports where its target is each time the target is observed.
 */
class InViewObserver {
  readonly callback: IntersectionObserverCallback;
  constructor(callback: IntersectionObserverCallback) {
    this.callback = callback;
  }
  observe(target: Element): void {
    setTimeout(() => {
      const entry = { isIntersecting: true, target } as unknown as IntersectionObserverEntry;
      this.callback([entry], this as unknown as IntersectionObserver);
    }, 0);
  }
  unobserve(): void {}
  disconnect(): void {}
  takeRecords(): IntersectionObserverEntry[] {
    return [];
  }
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 100));

describe("photograph gallery paging", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
    sessionAnonymous();
    for (const mock of Object.values(api)) mock.mockReset();
    vi.stubGlobal("IntersectionObserver", InViewObserver);
    // The sentinel sits inside the viewport.
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
      top: 100, bottom: 140, left: 0, right: 100, width: 100, height: 40, x: 0, y: 100, toJSON: () => ({}),
    } as DOMRect);
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("keeps loading while a short page leaves the sentinel in view", async () => {
    api.getPhotographs.mockImplementation(async (number: number) => page(number, number < 3));
    render(() => <Photographs {...({} as RouteSectionProps)} />);

    await waitFor(() => expect(api.getPhotographs).toHaveBeenCalledTimes(3));
    await settle();
    expect(api.getPhotographs.mock.calls.map(([number]) => number)).toEqual([1, 2, 3]);
  });

  it("asks for a failed page once while the sentinel stays in view", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    // The failure arrives after the observer's first report, as a request
    // over the network does.
    api.getPhotographs.mockImplementation(
      () => new Promise((_, reject) => setTimeout(() => reject(new Error("offline")), 20)),
    );
    const { findByText } = render(() => <Photographs {...({} as RouteSectionProps)} />);

    expect(await findByText(EN_US_DEFAULT_TEXTS["photos.load_failed"])).toBeTruthy();
    await settle();
    expect(api.getPhotographs).toHaveBeenCalledTimes(1);
  });
});
