import { cleanup, render, screen } from "@solidjs/testing-library";
import { flush, Loading } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { api, route } = vi.hoisted(() => ({
  api: {
    readPost: vi.fn(),
    votePost: vi.fn(),
    rescindPostVote: vi.fn(),
    submitComment: vi.fn(),
  },
  route: { params: { post_id: "" } as { post_id: string } },
}));

vi.mock("@solidjs/router", () => ({
  useNavigate: () => vi.fn(),
  useParams: () => route.params,
}));

vi.mock("../services/all_api", () => ({
  blogApi: api,
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import PostViewPage from "../pages/posts/View";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { sessionAnonymous } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";

const POST_ID = "0198f4d0-aaaa-7000-8000-00000000000c";
const NOW = "2026-09-03T08:00:00.000Z";
// 1,100 four-letter words: five minutes at 220 words a minute, and nine at
// 500 characters a minute for the languages counted by character.
const BODY = `<p>${Array.from({ length: 1100 }, () => "word").join(" ")}</p>`;

const response = {
  success: true,
  meta: {},
  data: {
    comments: [],
    comments_next_cursor: null,
    post: {
      post_content: BODY,
      post_created_at: NOW,
      post_id: POST_ID,
      post_is_published: true,
      post_metadata: null,
      post_published_at: NOW,
      post_share_count: 0,
      post_slug: "long",
      post_summary: "",
      post_title: "Long",
      post_updated_at: NOW,
      post_view_count: 1,
      total_downvotes: 0,
      total_upvotes: 0,
      user_id: "33333333-3333-4333-8333-333333333333",
    },
    post_tags: [],
    user_badge_info: { user_country_flag: "", user_name: "author", user_profile_picture_url: "" },
    vote_state: 2,
  },
};

describe("blog post reading time", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
    sessionAnonymous();
    for (const mock of Object.values(api)) mock.mockReset();
    api.readPost.mockResolvedValue(response);
  });

  afterEach(() => {
    cleanup();
    setLocaleSignal("en-US");
  });

  it("follows the selected language's reading rule", async () => {
    route.params = { post_id: "long" };
    render(() => (
      <Loading fallback={null}>
        <PostViewPage />
      </Loading>
    ));

    expect(await screen.findByText("5 min read")).toBeTruthy();

    // Japanese counts characters rather than words.
    setLocaleSignal("ja-JP");
    flush();

    expect(await screen.findByText("9 min read")).toBeTruthy();
  });
});
