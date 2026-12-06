import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { deleteAccount, navigate } = vi.hoisted(() => ({
  deleteAccount: vi.fn(),
  navigate: vi.fn(),
}));

vi.mock("@solidjs/router", () => ({ useNavigate: () => navigate }));

vi.mock("../services/all_api", () => ({
  authApi: { deleteAccount },
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import AccountDeletionPanel from "../components/account/AccountDeletionPanel";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { currentSession, isAuthenticated, sessionReset, user } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";
import { signIn } from "./session_fixture";

const TEXT = EN_US_DEFAULT_TEXTS;
const RECEIPT = { success: true, meta: {}, data: { purge_after: "2026-10-03T08:00:00.000Z" } };

/** Lets queued microtasks run, then applies the queued writes. */
async function settle(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
  flush();
}

/** Fills both confirmations and submits the deletion form. */
function submitDeletion(container: HTMLElement): void {
  const password = container.querySelector('input[type="password"]');
  if (!(password instanceof HTMLInputElement)) throw new Error("expected the password field");
  fireEvent.input(password, { target: { value: "Current-password-1" } });
  const checkbox = screen.getByRole("checkbox") as HTMLInputElement;
  checkbox.checked = true;
  fireEvent.change(checkbox);
  flush();
  const form = container.querySelector("form");
  if (form === null) throw new Error("expected the deletion form");
  fireEvent.submit(form);
}

/** Submits the deletion; resolves once the receipt is shown. */
async function deleteThroughThePanel(container: HTMLElement): Promise<void> {
  submitDeletion(container);
  await screen.findByText(TEXT["profile.delete_account.success"]);
}

describe("account deletion receipt", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(TEXT);
    signIn();
    flush();
    deleteAccount.mockReset().mockResolvedValue(RECEIPT);
    navigate.mockReset();
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    sessionReset();
    flush();
  });

  it("keeps the guarded page for the receipt, with no account to act as", async () => {
    const { container } = render(() => <AccountDeletionPanel />);
    await deleteThroughThePanel(container);
    flush();
    expect(deleteAccount).toHaveBeenCalledWith({ current_password: "Current-password-1" });
    expect(currentSession().kind).toBe("leaving");
    expect(isAuthenticated()).toBe(true);
    expect(user()).toBeNull();
    expect(navigate).not.toHaveBeenCalled();
  });

  it("ends the session when the receipt is left before its redirect", async () => {
    const { container, unmount } = render(() => <AccountDeletionPanel />);
    await deleteThroughThePanel(container);
    // A header link, Back, or the command palette takes the page away early.
    unmount();
    await settle();
    expect(currentSession().kind).toBe("anonymous");
    expect(isAuthenticated()).toBe(false);
    // The visitor chose the destination; the panel does not pick another.
    expect(navigate).not.toHaveBeenCalled();
  });

  it("ends the session and goes home from the receipt's own button", async () => {
    const { container, unmount } = render(() => <AccountDeletionPanel />);
    await deleteThroughThePanel(container);
    fireEvent.click(screen.getByRole("button", { name: TEXT["common.go_home"] }));
    flush();
    expect(isAuthenticated()).toBe(false);
    expect(navigate).toHaveBeenCalledWith("/", { replace: true });
    unmount();
    await settle();
    expect(navigate).toHaveBeenCalledTimes(1);
    expect(currentSession().kind).toBe("anonymous");
  });

  it("goes home by itself after five seconds", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const { container } = render(() => <AccountDeletionPanel />);
    await deleteThroughThePanel(container);
    vi.advanceTimersByTime(4_999);
    flush();
    expect(isAuthenticated()).toBe(true);
    vi.advanceTimersByTime(1);
    flush();
    expect(isAuthenticated()).toBe(false);
    expect(navigate).toHaveBeenCalledWith("/", { replace: true });
  });

  it("ends the session without navigating when the panel is left before the deletion answers", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    let answer: (value: unknown) => void = () => {};
    deleteAccount.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
    const { container, unmount } = render(() => <AccountDeletionPanel />);
    submitDeletion(container);
    expect(deleteAccount).toHaveBeenCalledTimes(1);
    unmount();
    answer(RECEIPT);
    await settle();
    expect(currentSession().kind).toBe("anonymous");
    vi.advanceTimersByTime(10_000);
    await settle();
    expect(navigate).not.toHaveBeenCalled();
    expect(currentSession().kind).toBe("anonymous");
  });

  it("leaves the session alone when the page is left without deleting", async () => {
    const { unmount } = render(() => <AccountDeletionPanel />);
    unmount();
    await settle();
    expect(currentSession().kind).toBe("signed-in");
    expect(isAuthenticated()).toBe(true);
    expect(deleteAccount).not.toHaveBeenCalled();
  });

  it("stays signed in and shows the error when the server refuses", async () => {
    deleteAccount.mockRejectedValueOnce(new Error("The current password is incorrect"));
    const { container, unmount } = render(() => <AccountDeletionPanel />);
    const password = container.querySelector('input[type="password"]') as HTMLInputElement;
    fireEvent.input(password, { target: { value: "wrong" } });
    const checkbox = screen.getByRole("checkbox") as HTMLInputElement;
    checkbox.checked = true;
    fireEvent.change(checkbox);
    flush();
    fireEvent.submit(container.querySelector("form") as HTMLFormElement);
    expect((await screen.findByRole("alert")).textContent).toContain("incorrect");
    unmount();
    await settle();
    expect(currentSession().kind).toBe("signed-in");
  });
});
