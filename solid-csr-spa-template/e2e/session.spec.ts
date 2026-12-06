import { expect, test } from "@playwright/test";
import { installApiMocks } from "./fixtures";

const NOW = "2026-09-03T08:00:00.000Z";

test("the deletion receipt stays although the deleted account's requests are refused", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "authenticated");
  let deleted = false;
  const accessRequests: boolean[] = [];
  // Once the account is gone its cookie is too, and guarded endpoints refuse.
  await page.route("**/api/kcna-archive/access", async (route) => {
    accessRequests.push(deleted);
    if (deleted) await route.fulfill({ status: 401, json: { success: false } });
    else await route.fallback();
  });
  await page.route("**/api/auth/account", async (route) => {
    deleted = true;
    await route.fulfill({
      json: {
        success: true,
        data: { deleted_at: NOW, purge_after: "2026-10-03T08:00:00.000Z", user_id: "11111111-1111-4111-8111-111111111111" },
        meta: { time_to_process: "redacted" },
      },
    });
  });

  await page.goto("/edit-profile");
  const panel = page.locator(".account-deletion-panel");
  await panel.locator('input[type="password"]').fill("CurrentPass123");
  await panel.locator('input[type="checkbox"]').check();
  await panel.getByRole("button", { name: "Delete my account" }).click();

  const receipt = panel.getByText("Your account has been deleted and anonymized.");
  await expect(receipt).toBeVisible();
  // Long enough for any request the change of session might have started.
  await page.waitForTimeout(1_500);
  await expect(receipt).toBeVisible();
  await expect(page).toHaveURL(/\/edit-profile$/);
  expect(accessRequests).toEqual([false]);

  await panel.getByRole("button", { name: "Go to homepage" }).click();
  await expect(page).toHaveURL(/\/$/);
  await expect(page.locator(".account-deletion-panel")).toHaveCount(0);
});

test("the footer shows the backend build without a request of its own", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installApiMocks(page, "logged-out");
  const requested: string[] = [];
  page.on("request", (request) => requested.push(new URL(request.url()).pathname));
  await page.goto("/", { waitUntil: "networkidle" });
  await expect(page.locator(".site-status-builds")).toContainText(/Axum test · Rust 1\.test/);
  expect(requested).not.toContain("/api/healthcheck/server");
});
