import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createStore, flush, Loading } from "solid-js";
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
import { sessionAnonymous } from "../state/auth";
import { signIn } from "./session_fixture";

const FIRST_ID = "0198f4d0-aaaa-7000-8000-00000000000a";
const SECOND_ID = "0198f4d0-aaaa-7000-8000-00000000000b";
const NOW = "2026-09-03T08:00:00.000Z";

const post = (id: string, title: string, upvotes: number) => ({
  success: true,
  meta: {},
  data: {
    comments: [],
    comments_next_cursor: null,
    post: {
      post_content: `<p>${title} body</p>`,
      post_created_at: NOW,
      post_id: id,
      post_is_published: true,
      post_metadata: null,
      post_published_at: NOW,
      post_share_count: 0,
      post_slug: title.toLowerCase(),
      post_summary: "",
      post_title: title,
      post_updated_at: NOW,
      post_view_count: 1,
      total_downvotes: 0,
      total_upvotes: upvotes,
      user_id: "33333333-3333-4333-8333-333333333333",
    },
    post_tags: [],
    user_badge_info: { user_country_flag: "", user_name: "author", user_profile_picture_url: "" },
    vote_state: 2,
  },
});

const POSTS: Readonly<Record<string, ReturnType<typeof post>>> = {
  first: post(FIRST_ID, "First", 5),
  second: post(SECOND_ID, "Second", 1),
};

const score = (container: HTMLElement): string =>
  container.querySelector(".blog-vote-rail span")?.textContent?.trim() ?? "";

describe("blog post view across posts", () => {
  beforeEach(() => {
    for (const mock of Object.values(api)) mock.mockReset();
    api.readPost.mockImplementation(async (key: string) => POSTS[key]);
    api.votePost.mockResolvedValue({ success: true, data: null, meta: {} });
    api.rescindPostVote.mockResolvedValue({ success: true, data: null, meta: {} });
    api.submitComment.mockImplementation(async (body: { comment_content: string }, postId: string) => ({
      success: true,
      meta: {},
      data: {
        comment_content: body.comment_content,
        comment_created_at: NOW,
        comment_id: "comment-on-first",
        parent_comment_id: null,
        post_id: postId,
        total_downvotes: 0,
        total_upvotes: 0,
        user_id: "33333333-3333-4333-8333-333333333333",
        user_name: "member",
        user_profile_picture_url: "",
        vote_state: 2,
      },
    }));
    signIn();
  });

  afterEach(() => {
    cleanup();
    sessionAnonymous();
  });

  it("starts the next post without the previous post's vote, draft, or comments", async () => {
    const [params, setParams] = createStore({ post_id: "first" });
    route.params = params;
    const { container } = render(() => (
      <Loading fallback={null}>
        <PostViewPage />
      </Loading>
    ));

    await screen.findByRole("heading", { name: "First" });
    expect(score(container)).toBe("5");
    fireEvent.click(screen.getByRole("button", { name: "Upvote" }));
    await waitFor(() => expect(score(container)).toBe("6"));
    expect(api.votePost).toHaveBeenCalledWith({ is_upvote: true }, FIRST_ID);

    const composer = container.querySelector("form textarea") as HTMLTextAreaElement;
    fireEvent.input(composer, { target: { value: "Written under the first post" } });
    flush();
    fireEvent.submit(container.querySelector("form") as HTMLFormElement);
    await waitFor(() =>
      expect(container.textContent).toContain("Written under the first post"),
    );
    fireEvent.input(container.querySelector("form textarea") as HTMLTextAreaElement, {
      target: { value: "Unsent draft" },
    });

    setParams((current) => {
      current.post_id = "second";
    });
    await screen.findByRole("heading", { name: "Second" });
    expect(score(container)).toBe("1");
    expect(container.textContent).not.toContain("Written under the first post");
    expect((container.querySelector("form textarea") as HTMLTextAreaElement).value).toBe("");
    // One read per post: the view being replaced does not fetch the next one.
    expect(api.readPost.mock.calls.map(([key]) => key)).toEqual(["first", "second"]);

    // An upvote here is a vote on this post, not the withdrawal of the first.
    fireEvent.click(screen.getByRole("button", { name: "Upvote" }));
    await waitFor(() => expect(score(container)).toBe("2"));
    expect(api.rescindPostVote).not.toHaveBeenCalled();
    expect(api.votePost).toHaveBeenLastCalledWith({ is_upvote: true }, SECOND_ID);
  });
});
