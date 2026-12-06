import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { createStore, flush, Loading } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { api, router } = vi.hoisted(() => ({
  api: { getPosts: vi.fn(), searchPosts: vi.fn(), deletePost: vi.fn() },
  router: {
    params: {} as Record<string, string | undefined>,
    setParams: vi.fn(),
  },
}));

vi.mock("@solidjs/router", () => ({
  useNavigate: () => vi.fn(),
  useSearchParams: () => [router.params, router.setParams],
}));

vi.mock("../services/all_api", () => ({
  blogApi: api,
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import PostsList from "../pages/posts/List";
import type { PostInfoWithVote } from "../generated";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { sessionAnonymous } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";

const NOW = "2026-09-03T08:00:00.000Z";
const post = (title: string): PostInfoWithVote => ({
  post_created_at: NOW,
  post_id: `id-${title}`,
  post_is_published: true,
  post_share_count: 0,
  post_slug: title.toLowerCase(),
  post_tags: [],
  post_title: title,
  post_updated_at: NOW,
  post_view_count: 0,
  total_downvotes: 0,
  total_upvotes: 0,
  user_id: "33333333-3333-4333-8333-333333333333",
  user_name: "author",
  user_profile_picture_url: "",
  vote_state: 2,
});
const listPage = (titles: string[], pages: number) => ({
  success: true,
  meta: {},
  data: { posts: titles.map(post), available_pages: pages },
});

describe("blog list results", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
    sessionAnonymous();
    for (const mock of Object.values(api)) mock.mockReset();
    router.setParams.mockReset();
  });

  afterEach(() => cleanup());

  const renderList = () => {
    const [params, setParams] = createStore<Record<string, string | undefined>>({});
    router.params = params;
    render(() => (
      <Loading fallback={null}>
        <PostsList />
      </Loading>
    ));
    return (page: string) => {
      setParams((current) => {
        current.page = page;
      });
      flush();
    };
  };

  it("keeps the shown posts and page count beside a failed request", async () => {
    api.getPosts.mockImplementation(async ({ page }: { page: number }) => {
      if (page === 1) return listPage(["Alpha", "Beta"], 3);
      throw new Error("offline");
    });
    const goTo = renderList();
    expect(await screen.findByText("Alpha")).toBeTruthy();
    expect(screen.getByText("Page 1 of 3")).toBeTruthy();

    goTo("2");

    expect(await screen.findByText("Error loading posts: Error: offline")).toBeTruthy();
    expect(screen.getByText("Alpha")).toBeTruthy();
    expect(screen.getByText("Beta")).toBeTruthy();
    expect(screen.getByText("Page 2 of 3")).toBeTruthy();
  });

  it("keeps each listed post's row when a request answers with the same posts", async () => {
    api.getPosts.mockImplementation(async ({ page }: { page: number }) => {
      const answer = listPage(["Alpha", "Beta"], 3);
      // Every answer is new objects; the second also carries a changed count.
      if (page !== 2) return answer;
      const posts = answer.data.posts.map((item) =>
        item.post_title === "Alpha" ? { ...item, post_view_count: 7 } : item,
      );
      return { ...answer, data: { ...answer.data, posts } };
    });
    const goTo = renderList();
    const alpha = (await screen.findByText("Alpha")).closest("li");
    const beta = screen.getByText("Beta").closest("li");
    expect(alpha).not.toBeNull();

    goTo("2");

    expect(await screen.findByText("Page 2 of 3")).toBeTruthy();
    await waitFor(() => expect(alpha?.textContent).toContain("7 views"));
    expect(screen.getByText("Alpha").closest("li")).toBe(alpha);
    expect(screen.getByText("Beta").closest("li")).toBe(beta);
  });

  it("replaces an address past the last page with the last page", async () => {
    api.getPosts.mockImplementation(async ({ page }: { page: number }) =>
      page === 9 ? listPage([], 3) : listPage(["Gamma"], 3),
    );
    const goTo = renderList();
    expect(await screen.findByText("Gamma")).toBeTruthy();

    goTo("9");

    await waitFor(() =>
      expect(router.setParams).toHaveBeenCalledWith({ page: "3" }, { replace: true }),
    );
  });
});
