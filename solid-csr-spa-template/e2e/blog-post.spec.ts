import { expect, test } from "@playwright/test";
import { installApiMocks } from "./fixtures";

const NOW = "2026-09-03T08:00:00.000Z";
const AUTHOR = "33333333-3333-4333-8333-333333333333";

const envelope = (data: unknown) => ({ success: true, data, meta: { time_to_process: "1ms" } });

const post = (id: string, slug: string, title: string, upvotes: number, body: string) =>
  envelope({
    comments: [],
    comments_next_cursor: null,
    post: {
      post_content: body,
      post_created_at: NOW,
      post_id: id,
      post_is_published: true,
      post_metadata: null,
      post_published_at: NOW,
      post_share_count: 0,
      post_slug: slug,
      post_summary: "",
      post_title: title,
      post_updated_at: NOW,
      post_view_count: 1,
      total_downvotes: 0,
      total_upvotes: upvotes,
      user_id: AUTHOR,
    },
    post_tags: [],
    user_badge_info: { user_country_flag: "", user_name: "author", user_profile_picture_url: "" },
    vote_state: 2,
  });

test("a link from one post to another starts with that post's own state", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "authenticated");
  const FIRST = "0198f4d0-aaaa-7000-8000-00000000000a";
  const SECOND = "0198f4d0-aaaa-7000-8000-00000000000b";
  const reads: string[] = [];
  const votes: { method: string; path: string }[] = [];
  await page.route(/\/api\/blog\/posts\/(first-post|second-post)$/, async (route) => {
    const slug = new URL(route.request().url()).pathname.split("/").pop() ?? "";
    reads.push(slug);
    await route.fulfill({
      json:
        slug === "first-post"
          ? post(FIRST, slug, "First post", 5, '<p>Read the <a href="/blog/second-post">second post</a> next.</p>')
          : post(SECOND, slug, "Second post", 1, "<p>The second body.</p>"),
    });
  });
  await page.route("**/api/blog/*/vote", async (route) => {
    votes.push({ method: route.request().method(), path: new URL(route.request().url()).pathname });
    await route.fulfill({ json: envelope(null) });
  });
  await page.route("**/api/blog/*/comment", async (route) => {
    const body = route.request().postDataJSON() as { comment_content: string };
    await route.fulfill({
      json: envelope({
        comment_content: body.comment_content,
        comment_created_at: NOW,
        comment_id: "written-on-first",
        parent_comment_id: null,
        post_id: FIRST,
        total_downvotes: 0,
        total_upvotes: 0,
        user_id: AUTHOR,
        user_name: "member",
        user_profile_picture_url: "",
        vote_state: 2,
      }),
    });
  });

  await page.goto("/blog/first-post");
  const score = page.locator(".blog-vote-rail span");
  const upvote = page.locator(".blog-vote-rail").getByRole("button", { name: "Upvote" });
  const composer = page.locator("form textarea");
  const article = page.locator("main.app-page");
  await expect(page.getByRole("heading", { name: "First post" })).toBeVisible();
  await upvote.click();
  await expect(score).toHaveText("6");
  await composer.fill("Written under the first post");
  await page.getByRole("button", { name: "Post Comment" }).click();
  await expect(article).toContainText("Written under the first post");
  await composer.fill("Unsent draft");

  // The link is followed inside the application, so the page is not reloaded
  // and only a remount can separate the two posts.
  await page.evaluate(() => {
    (window as unknown as { sameDocument: boolean }).sameDocument = true;
  });
  await page.getByRole("link", { name: "second post" }).click();
  await expect(page).toHaveURL(/\/blog\/second-post$/);
  expect(
    await page.evaluate(() => (window as unknown as { sameDocument?: boolean }).sameDocument),
  ).toBe(true);
  await expect(page.getByRole("heading", { name: "Second post" })).toBeVisible();
  await expect(score).toHaveText("1");
  await expect(upvote).not.toHaveClass(/font-bold/);
  await expect(article).not.toContainText("Written under the first post");
  await expect(composer).toHaveValue("");

  // An upvote here votes on the second post; it does not withdraw the first vote.
  await upvote.click();
  await expect(score).toHaveText("2");
  expect(votes).toEqual([
    { method: "POST", path: `/api/blog/${FIRST}/vote` },
    { method: "POST", path: `/api/blog/${SECOND}/vote` },
  ]);

  await page.goBack();
  await expect(page.getByRole("heading", { name: "First post" })).toBeVisible();
  await expect(score).toHaveText("5");
  expect(reads).toEqual(["first-post", "second-post", "first-post"]);
});
