import { expect, test, type Page } from "@playwright/test";
import { EN_US_DEFAULT_TEXTS as TEXT } from "../src/i18n/defaults/en-us";
import { installApiMocks } from "./fixtures";

const PIXEL = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==";

const source = (page: Page) => page.getByRole("textbox", { name: TEXT["blog.post.content_markdown"] });
const preview = (page: Page) => page.locator(".markdown-editor-preview .prose");

async function pasteImage(page: Page): Promise<void> {
  await source(page).evaluate((element) => {
    const data = new DataTransfer();
    data.items.add(new File([new Uint8Array([71, 73, 70])], "pasted.gif", { type: "image/gif" }));
    element.dispatchEvent(
      new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }),
    );
  });
}

test("the post editor previews Markdown beside the source while it is written", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "superuser");
  await page.goto("/blog/new");

  await source(page).click();
  await page.keyboard.type("# Hello\n\nSome text");
  await expect(preview(page).locator("h1")).toHaveText("Hello");
  await expect(preview(page).locator("p")).toHaveText("Some text");
  await expect(page.getByRole("tab")).toHaveCount(0);

  await page.keyboard.press("Shift+Home");
  await page.keyboard.press("ControlOrMeta+b");
  await expect(preview(page).locator("strong")).toHaveText("Some text");
  await page.getByRole("button", { name: TEXT["markdown.bullet_list"] }).click();
  await expect(preview(page).locator("li strong")).toHaveText("Some text");
  await expect(source(page)).toBeFocused();

  // Tab indents inside the editor; Escape and then Tab moves on.
  await page.keyboard.press("Tab");
  await expect(source(page)).toBeFocused();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Tab");
  await expect(page.locator(".markdown-editor-preview")).toBeFocused();
});

test("the toolbar is one tab stop whose buttons follow the arrow keys", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "superuser");
  await page.goto("/blog/new");

  const heading = page.getByRole("button", { name: TEXT["markdown.heading"] });
  const bold = page.getByRole("button", { name: TEXT["markdown.bold"] });
  const table = page.getByRole("button", { name: TEXT["markdown.table"] });
  await heading.focus();
  await page.keyboard.press("ArrowRight");
  await expect(bold).toBeFocused();
  await page.keyboard.press("End");
  await expect(table).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(preview(page).locator("table")).toBeVisible();
  await expect(page.getByRole("toolbar").locator("button[tabindex='0']")).toHaveCount(1);
});

test("narrow screens switch the post editor between writing and its preview", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await installApiMocks(page, "superuser");
  await page.goto("/blog/new");

  const write = page.getByRole("tab", { name: TEXT["markdown.write"] });
  const show = page.getByRole("tab", { name: TEXT["markdown.preview"] });
  await expect(write).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".markdown-editor-preview")).toBeHidden();

  await source(page).click();
  await page.keyboard.type("**Bold** words");
  await show.click();
  await expect(show).toHaveAttribute("aria-selected", "true");
  await expect(preview(page).locator("strong")).toHaveText("Bold");
  await expect(page.locator(".markdown-editor-write")).toBeHidden();

  await page.keyboard.press("ArrowLeft");
  await expect(write).toBeFocused();
  await expect(write).toHaveAttribute("aria-selected", "true");
  await expect(source(page)).toBeVisible();

  // Formatting applies to the source, so the toolbar returns to it.
  await show.click();
  await page.getByRole("button", { name: TEXT["markdown.italic"] }).click();
  await expect(write).toHaveAttribute("aria-selected", "true");
  await expect(source(page)).toBeFocused();
});

test("a pasted image is uploaded and referenced at the cursor", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "superuser");
  await page.route("**/api/photographs/upload", (route) =>
    route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        success: true,
        data: { photograph_link: PIXEL },
        meta: { time_to_process: "1ms" },
      }),
    }),
  );
  await page.goto("/blog/new");

  await source(page).click();
  await page.keyboard.type("Before ");
  await pasteImage(page);
  await expect(source(page)).toContainText(`Before ![pasted.gif](${PIXEL})`);
  await expect(preview(page).locator("img")).toHaveAttribute("src", PIXEL);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a failed image upload is reported and leaves the text unchanged", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "superuser");
  await page.route("**/api/photographs/upload", (route) =>
    route.fulfill({ status: 500, contentType: "application/json", body: "{}" }),
  );
  await page.goto("/blog/new");

  await source(page).click();
  await page.keyboard.type("Text");
  await pasteImage(page);
  await expect(page.getByRole("alert")).toHaveText(TEXT["markdown.image_upload_failed"]);
  await expect(source(page)).toHaveText("Text");
});
