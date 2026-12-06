import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test, type Page, type Route } from "@playwright/test";
import { EN_US_DEFAULT_TEXTS as TEXT } from "../src/i18n/defaults/en-us";
import { installApiMocks, setUiPreferences } from "./fixtures";

const ARABIC: Record<string, string> = JSON.parse(
  readFileSync(resolve("../rust-be-template/i18n/ui/ar.json"), "utf8"),
);

const PIXEL = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==";

const source = (page: Page) => page.getByRole("textbox", { name: TEXT["blog.post.content_markdown"] });
const preview = (page: Page) => page.locator(".markdown-editor-preview .prose");

const uploaded = (route: Route) =>
  route.fulfill({
    status: 200,
    contentType: "application/json",
    body: JSON.stringify({
      success: true,
      data: { photograph_link: PIXEL },
      meta: { time_to_process: "1ms" },
    }),
  });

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

  // The shortcut a button advertises works on the button too, not only in the text.
  await page.getByRole("button", { name: TEXT["markdown.link"] }).focus();
  await page.keyboard.press("ControlOrMeta+k");
  await expect(source(page)).toBeFocused();
  await expect(source(page)).toContainText("[](https://)");
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("the editor follows a right-to-left page and the direction of each line", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUiPreferences(page, "ar", "light");
  await installApiMocks(page, "superuser");
  await page.route("**/api/i18n/ui-text*", (route) => route.abort());
  await page.goto("/blog/new");
  await expect(page.locator("html")).toHaveAttribute("dir", "rtl");

  // Left is forward in a right-to-left toolbar.
  const tool = (key: string) => page.getByRole("button", { name: ARABIC[key], exact: true });
  await tool("markdown.heading").focus();
  await page.keyboard.press("ArrowLeft");
  await expect(tool("markdown.bold")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(tool("markdown.heading")).toBeFocused();

  // Icons without glyphs mirror; the numbered list keeps its numerals readable.
  const transform = (key: string) =>
    tool(key).locator("svg").evaluate((icon) => getComputedStyle(icon).transform);
  expect(await transform("markdown.quote")).toBe("matrix(-1, 0, 0, 1, 0, 0)");
  expect(await transform("markdown.ordered_list")).toBe("none");

  await page.locator(".markdown-editor .cm-content").click();
  await page.keyboard.insertText("مرحبا بالعالم");
  await page.keyboard.press("Enter");
  await page.keyboard.insertText("Hello world");
  const lines = page.locator(".markdown-editor .cm-line");
  await expect(lines).toHaveCount(2);
  expect(await lines.nth(0).evaluate((line) => getComputedStyle(line).direction)).toBe("rtl");
  expect(await lines.nth(1).evaluate((line) => getComputedStyle(line).direction)).toBe("ltr");
});

for (const theme of ["light", "dark"] as const) {
  test(`Markdown syntax marks keep text contrast in ${theme} mode`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await setUiPreferences(page, "en-US", theme);
    await installApiMocks(page, "superuser");
    await page.goto("/blog/new");

    await source(page).click();
    await page.keyboard.type("**bold** and `code`");
    const mark = page.locator(".markdown-editor .md-mark").first();
    await expect(mark).toHaveText("**");
    const ratio = await mark.evaluate((element) => {
      const luminance = (color: string) => {
        const [red = 0, green = 0, blue = 0] = (color.match(/[\d.]+/g) ?? [])
          .slice(0, 3)
          .map((value) => {
            const channel = Number(value) / 255;
            return channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
          });
        return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
      };
      const panes = element.closest(".markdown-editor-panes");
      if (!panes) return 0;
      const text = luminance(getComputedStyle(element).color);
      const background = luminance(getComputedStyle(panes).backgroundColor);
      return (Math.max(text, background) + 0.05) / (Math.min(text, background) + 0.05);
    });
    expect(ratio).toBeGreaterThanOrEqual(4.5);
  });
}

test("the editor leaves part of a landscape phone screen for scrolling the page", async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  await installApiMocks(page, "superuser");
  await page.goto("/blog/new");

  const box = await page.locator(".markdown-editor-panes").boundingBox();
  expect(box?.height ?? Number.POSITIVE_INFINITY).toBeLessThanOrEqual(390 * 0.7 + 1);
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
  await page.route("**/api/photographs/upload", uploaded);
  await page.goto("/blog/new");

  await source(page).click();
  await page.keyboard.type("Before ");
  await pasteImage(page);
  await expect(source(page)).toContainText(`Before ![pasted.gif](${PIXEL})`);
  await expect(preview(page).locator("img")).toHaveAttribute("src", PIXEL);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("publishing waits for a running image upload, whose progress is announced", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "superuser");
  let release: () => void = () => undefined;
  const held = new Promise<void>((done) => {
    release = done;
  });
  await page.route("**/api/photographs/upload", async (route) => {
    await held;
    await uploaded(route);
  });
  await page.goto("/blog/new");

  // The live region exists while idle, so its first message is announced as a change.
  const status = page.locator(".markdown-editor").getByRole("status");
  await expect(status).toHaveCount(1);
  await expect(status).toHaveText("");
  expect((await status.boundingBox())?.height ?? 0).toBeLessThanOrEqual(1);

  const publish = page.getByRole("button", { name: TEXT["blog.post.publish"] });
  await source(page).click();
  await pasteImage(page);
  await expect(status).toHaveText(TEXT["common.uploading"]);
  await expect(publish).toBeDisabled();
  release();
  await expect(source(page)).toContainText(`![pasted.gif](${PIXEL})`);
  await expect(status).toHaveText("");
  await expect(publish).toBeEnabled();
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
