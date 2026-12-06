import { expect, test } from "@playwright/test";
import { installApiMocks, setUiPreferences } from "./fixtures";

for (const query of ["page=4", "q=rust&type=title&page=4"]) {
  test(`blog pagination preserves a direct link with ${query}`, async ({ page }) => {
    await installApiMocks(page, "logged-out");
    const requests: string[] = [];
    await page.route(/\/api\/blog\/(posts|search)\?/, async (route) => {
      const search = new URL(route.request().url()).searchParams;
      requests.push(search.get("page") ?? "1");
      await route.fulfill({ json: {
        success: true,
        data: { available_pages: 10, posts: [] },
        meta: { time_to_process: "1ms" },
      } });
    });
    await page.goto(`/blog?${query}`, { waitUntil: "networkidle" });
    await expect(page.locator(".blog-pagination")).toContainText("4");
    expect(new URL(page.url()).searchParams.get("page")).toBe("4");
    expect(requests).toEqual(["4"]);
    await page.reload({ waitUntil: "networkidle" });
    expect(new URL(page.url()).searchParams.get("page")).toBe("4");
    expect(requests).toEqual(["4", "4"]);
  });
}

test("blog pagination clamps to the server total after loading", async ({ page }) => {
  await installApiMocks(page, "logged-out");
  const requests: string[] = [];
  await page.route("**/api/blog/posts**", async (route) => {
    requests.push(new URL(route.request().url()).searchParams.get("page") ?? "1");
    await route.fulfill({ json: {
      success: true,
      data: { available_pages: 10, posts: [] },
      meta: { time_to_process: "1ms" },
    } });
  });
  await page.goto("/blog?page=14", { waitUntil: "networkidle" });
  expect(new URL(page.url()).searchParams.get("page")).toBe("10");
  expect(requests).toEqual(["14", "10"]);
});

for (const width of [320, 390, 768, 1024, 1280, 1440, 1920]) {
  test(`search alignment and status metadata at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await installApiMocks(page, "superuser");
    await setUiPreferences(page, "en-US", "light");
    await page.goto("/forum");
    const input = page.locator(".forum-search input");
    const button = page.locator(".forum-search button[type=submit]");
    await expect(input).toBeVisible();
    const inputBox = await input.boundingBox();
    const buttonBox = await button.boundingBox();
    expect(inputBox).not.toBeNull();
    expect(buttonBox).not.toBeNull();
    expect(inputBox!.height).toBe(buttonBox!.height);
    if (width >= 768) expect(inputBox!.y).toBe(buttonBox!.y);
    const copyright = page.locator("[data-site-bar=bottom] .site-copyright");
    await expect(copyright).toBeVisible();
    await expect(copyright.locator("span")).toHaveText([
      `© 2025-${new Date().getUTCFullYear()} Young Hyun Chi.`,
      "Code licensed under the MIT License.",
    ]);
    const copyrightBox = await copyright.boundingBox();
    expect(copyrightBox!.x).toBeGreaterThanOrEqual(0);
    expect(copyrightBox!.x + copyrightBox!.width).toBeLessThanOrEqual(width);
    if (width >= 768) {
      const timing = await page.locator(".site-status-timing").boundingBox();
      expect(Math.abs(copyrightBox!.y - timing!.y)).toBeLessThan(2);
      expect(copyrightBox!.x + copyrightBox!.width).toBeLessThanOrEqual(timing!.x);
      if (width >= 1280) {
        expect(Math.abs(copyrightBox!.x + copyrightBox!.width / 2 - width / 2)).toBeLessThan(2);
      }
    }
    await page.screenshot({ path: `../target/page-polish/copyright-${width}.png`, fullPage: true });
    await expect(copyright.getByRole("link", { name: "Code", exact: true })).toHaveAttribute("href", "https://github.com/younghyun1/cyhdev");
    if (width < 768) await page.locator(".site-status-mobile").click();
    const status = width < 768 ? page.getByRole("dialog") : page.locator("[data-site-bar=bottom]");
    await expect(status).toContainText(/FE · built .* UTC · SolidJS .* · TypeScript .* · Vite/);
    await expect(status).toContainText(/BE · built .* UTC · Axum test · Rust 1.test/);
    await expect(status).toContainText("PostgreSQL test");
    await expect(status).not.toContainText("PostgreSQL PostgreSQL");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await page.screenshot({ path: `../target/page-polish/forum-${width}.png`, fullPage: true });
  });
}

test("mobile repository link does not open status details", async ({ page, context }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await installApiMocks(page, "logged-out");
  await setUiPreferences(page, "en-US", "light");
  await context.route("https://github.com/younghyun1/cyhdev", (route) => route.fulfill({ body: "Repository" }));
  await page.goto("/");
  const link = page.locator(".site-copyright").getByRole("link", { name: "Code", exact: true });
  await link.focus();
  const popupPromise = page.waitForEvent("popup");
  await link.press("Enter");
  const popup = await popupPromise;
  await expect(popup).toHaveURL("https://github.com/younghyun1/cyhdev");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await popup.close();
  await page.locator(".site-status-mobile").focus();
  await page.locator(".site-status-mobile").press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("visitor counts render as plain text", async ({ page }) => {
  await installApiMocks(page, "logged-out");
  await setUiPreferences(page, "en-US", "light");
  await page.route("**/api/visitor-board", (route) => route.fulfill({ json: { data: [[[37.5, 127], 6]] } }));
  await page.goto("/visitor-board");
  const popup = page.locator(".leaflet-popup-content");
  await expect(popup).toBeVisible();
  await expect(popup).not.toContainText("<b>");
  await expect(popup).toContainText(/Visitations from here: \d+/);
});

test("Korean About background page translates volunteer work and interests", async ({ page }) => {
  await installApiMocks(page, "logged-out");
  await setUiPreferences(page, "ko-KR", "light");
  await page.goto("/about/background");
  await expect(page.locator("html")).toHaveAttribute("lang", "ko-KR");
  await expect(page.locator(".about-page")).toHaveAttribute("lang", "ko-KR");
  await expect(page.getByRole("heading", { name: "소프트웨어 밖의 활동" })).toBeVisible();
  await expect(page.getByText(/지역 커뮤니티 센터에서 영어를 가르쳤고/)).toBeVisible();
  await expect(page.locator(".about-page")).not.toContainText(/West Papua|human rights|Sakartvelo/);
});

test("About subpages share section tabs and pager links", async ({ page }) => {
  await installApiMocks(page, "logged-out");
  await setUiPreferences(page, "en-US", "light");
  await page.goto("/about");
  const tabs = page.getByRole("navigation", { name: "About pages" }).first();
  await expect(tabs.getByRole("link", { name: "Overview" })).toHaveAttribute("aria-current", "page");
  await tabs.getByRole("link", { name: "Experience" }).click();
  await expect(page).toHaveURL(/\/about\/experience$/);
  await expect(page.getByRole("heading", { level: 1, name: "Experience" })).toBeVisible();
  await expect(page.getByRole("heading", { level: 3, name: "Soundpatrol" })).toBeVisible();
  await page.getByRole("link", { name: /Next.*Projects/ }).click();
  await expect(page).toHaveURL(/\/about\/projects$/);
  for (const forbidden of [/finance/i, /salary/i, /family/i, /immigration/i, /\+1 719/]) {
    await expect(page.locator(".about-page")).not.toContainText(forbidden);
  }
});

test("command palette navigates by keyboard and switches the accent", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await installApiMocks(page, "logged-out");
  await setUiPreferences(page, "en-US", "light");
  await page.goto("/");
  await page.keyboard.press("Control+k");
  const dialog = page.getByRole("dialog", { name: "Command palette" });
  await expect(dialog).toBeVisible();
  const input = dialog.getByRole("combobox");
  await expect(input).toBeFocused();
  await input.fill("perf");
  await expect(dialog.getByRole("option").first()).toContainText("Performance");
  await input.press("Enter");
  await expect(page).toHaveURL(/\/about-blog\/performance$/);
  await expect(dialog).toHaveCount(0);

  await page.getByRole("button", { name: "Search pages and actions" }).click();
  await dialog.getByRole("combobox").fill("cobalt");
  await dialog.getByRole("combobox").press("Enter");
  await expect(page.locator("html")).toHaveAttribute("data-accent", "cobalt");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-accent", "cobalt");
});

test("the palette shortcut waits while another dialog is open, and still works beside a popover", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "superuser");
  await setUiPreferences(page, "en-US", "light");
  const palette = page.getByRole("dialog", { name: "Command palette" });

  await page.goto("/projects");
  await page.locator(".project-card").click();
  const project = page.locator('[role="dialog"][aria-modal="true"]');
  await expect(project).toBeVisible();
  await page.keyboard.press("Control+k");
  // Give a wrongly opened palette time to load its chunk and mount.
  await page.waitForTimeout(400);
  await expect(palette).toHaveCount(0);
  await expect(project).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(project).toBeHidden();

  // The appearance panel is a popover, not a modal: the shortcut works from it.
  await page.getByRole("button", { name: "Appearance" }).click();
  const appearance = page.getByRole("dialog", { name: "Appearance" });
  await appearance.getByRole("switch", { name: "Animations" }).focus();
  await page.keyboard.press("Control+k");
  await expect(palette).toBeVisible();
  await expect(palette.getByRole("combobox")).toBeFocused();
  await expect(appearance).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(palette).toHaveCount(0);
});

for (const width of [320, 1440]) {
  test(`comment sort label stays on one line at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await installApiMocks(page, "superuser");
    await setUiPreferences(page, "en-US", "light");
    await page.goto("/blog/11111111-1111-4111-8111-111111111111");
    const label = page.locator(".blog-comments-heading label span");
    await expect(label).toBeVisible();
    const lines = await label.evaluate((element) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      return range.getClientRects().length;
    });
    expect(lines).toBe(1);
    await label.scrollIntoViewIfNeeded();
    await page.screenshot({ path: `../target/page-polish/blog-${width}.png` });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  });
}
