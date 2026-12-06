import { expect, test, type Page } from "@playwright/test";
import { installApiMocks } from "./fixtures";

const NOW = "2026-09-03T08:00:00.000Z";
const AUTHOR = "33333333-3333-4333-8333-333333333333";

const envelope = (data: unknown) => ({ success: true, data, meta: { time_to_process: "1ms" } });

/** Answers the list and the search with one row that names the filters it was asked for. */
async function mockBlogList(page: Page): Promise<void> {
  await page.route(/\/api\/blog\/(posts|search)\?/, async (route) => {
    const query = new URL(route.request().url()).searchParams;
    const label = [
      query.get("q") || "everything",
      query.get("tags") || "no tags",
      `page ${query.get("page") ?? "1"}`,
    ].join(" / ");
    await route.fulfill({
      json: envelope({
        available_pages: 3,
        posts: [
          {
            post_created_at: NOW,
            post_id: "0198f4d0-aaaa-7000-8000-000000000001",
            post_is_published: true,
            post_published_at: NOW,
            post_share_count: 0,
            post_slug: "listed-post",
            post_summary: "",
            post_tags: [],
            post_title: label,
            post_updated_at: NOW,
            post_view_count: 0,
            total_downvotes: 0,
            total_upvotes: 0,
            user_id: AUTHOR,
            user_name: "author",
            user_profile_picture_url: "",
            vote_state: 2,
          },
        ],
      }),
    });
  });
}

test("blog filters live in the address and follow Back and Forward", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "logged-out");
  await mockBlogList(page);
  await page.goto("/");
  await page.goto("/blog");

  const row = page.locator(".blog-row-title");
  const search = page.getByPlaceholder("Search posts...");
  const tagField = page.getByPlaceholder("Add a tag and press Enter...");
  const pagination = page.locator(".blog-pagination");
  const chips = page.locator("button", { hasText: /^#/ });
  const entries = () => page.evaluate(() => window.history.length);

  await expect(row).toHaveText("everything / no tags / page 1");
  const atStart = await entries();

  // Typing replaces the entry: a search is one step, however many letters.
  await search.pressSequentially("rust", { delay: 30 });
  await expect(page).toHaveURL(/\/blog\?q=rust&type=title$/);
  await expect(row).toHaveText("rust / no tags / page 1");
  expect(await entries()).toBe(atStart);

  // A tag is a step of its own.
  await tagField.fill("Solid");
  await tagField.press("Enter");
  await expect(page).toHaveURL(/tags=solid/);
  await expect(row).toHaveText("rust / solid / page 1");
  expect(await entries()).toBe(atStart + 1);

  // Retyping the search on that step replaces it too.
  await search.fill("axum");
  await expect(page).toHaveURL(/q=axum/);
  await expect(row).toHaveText("axum / solid / page 1");
  expect(await entries()).toBe(atStart + 1);

  // So is a page, and it is reset by the next filter change.
  await pagination.getByRole("button", { name: "Next" }).click();
  await expect(page).toHaveURL(/page=2/);
  await expect(row).toHaveText("axum / solid / page 2");
  await expect(pagination).toContainText("Page 2 of 3");
  expect(await entries()).toBe(atStart + 2);

  await page.goBack();
  await expect(page).not.toHaveURL(/page=/);
  await expect(row).toHaveText("axum / solid / page 1");
  await expect(pagination).toContainText("Page 1 of 3");
  await expect(search).toHaveValue("axum");

  await page.goBack();
  await expect(page).toHaveURL(/\/blog\?q=rust&type=title$/);
  await expect(row).toHaveText("rust / no tags / page 1");
  await expect(search).toHaveValue("rust");
  await expect(chips).toHaveCount(0);

  await page.goBack();
  await expect(page).toHaveURL(/\/$/);

  await page.goForward();
  await expect(row).toHaveText("rust / no tags / page 1");
  await expect(search).toHaveValue("rust");
  await page.goForward();
  await expect(row).toHaveText("axum / solid / page 1");
  await expect(search).toHaveValue("axum");
  await expect(chips).toHaveCount(1);

  // Removing the tag from page two returns to page one in the same step.
  await page.goForward();
  await expect(row).toHaveText("axum / solid / page 2");
  await chips.first().click();
  await expect(row).toHaveText("axum / no tags / page 1");
  await expect(page).not.toHaveURL(/page=|tags=/);
});

test("the tag search type stays in the address without a search", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "logged-out");
  await mockBlogList(page);
  await page.goto("/blog");
  const tagType = page.locator(".blog-search-type-button", { hasText: "Tag" });
  await tagType.click();
  await expect(page).toHaveURL(/\/blog\?type=tag$/);
  await page.reload();
  await expect(tagType).toHaveClass(/bg-accent/);
  await page.locator(".blog-search-type-button", { hasText: "Title" }).click();
  await expect(page).toHaveURL(/\/blog$/);
});
