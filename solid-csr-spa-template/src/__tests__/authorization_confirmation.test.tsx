import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal, flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import AuthorizationConfirmation from "../components/admin/AuthorizationConfirmation";
import type { PendingAuthorizationChange } from "../components/admin/authorizationTypes";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { setLocaleSignal, setTexts } from "../state/i18n";

const CHANGE: PendingAuthorizationChange = {
  kind: "role",
  user: {
    user_id: "019d7f00-0000-7000-8000-000000000021",
    user_name: "member",
    user_email: "member@example.test",
    role_id: "019d7f00-0000-7000-8000-000000000031",
    role_name: "member",
  },
  role: {
    role_id: "019d7f00-0000-7000-8000-000000000032",
    role_name: "moderator",
  },
};

const REASON = "Covering the forum this week";

/** Lets every pending promise continuation run, then applies the queued writes. */
async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  flush();
}

function fillAndAcknowledge(): { reason: HTMLTextAreaElement; checkbox: HTMLInputElement } {
  const reason = screen.getByLabelText("Reason for this change") as HTMLTextAreaElement;
  fireEvent.input(reason, { target: { value: REASON } });
  const checkbox = screen.getByRole("checkbox") as HTMLInputElement;
  checkbox.checked = true;
  fireEvent.change(checkbox);
  flush();
  return { reason, checkbox };
}

describe("authorization change confirmation", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
  });

  afterEach(() => cleanup());

  it("keeps the reason and the acknowledgement after a failed apply", async () => {
    const [error, setError] = createSignal<string | null>(null);
    // The page reports a failure through `error` and resolves, as it does for a conflict or a rate limit.
    const onConfirm = vi.fn(async () => {
      setError("Conflict: the role changed");
    });
    render(() => (
      <AuthorizationConfirmation
        change={CHANGE}
        busy={false}
        error={error()}
        onCancel={() => {}}
        onConfirm={onConfirm}
      />
    ));
    await screen.findByRole("dialog");
    const { reason, checkbox } = fillAndAcknowledge();
    const form = reason.closest("form");
    if (form === null) throw new Error("expected the confirmation form");
    fireEvent.submit(form);

    expect((await screen.findByRole("alert")).textContent).toContain("Conflict");
    // Whatever the dialog does after the page's handler resolves has happened by now.
    await settle();
    expect(onConfirm).toHaveBeenCalledWith(REASON);
    expect(reason.value).toBe(REASON);
    expect(checkbox.checked).toBe(true);
    const apply = screen.getByRole("button", { name: "Apply change" }) as HTMLButtonElement;
    expect(apply.disabled).toBe(false);

    fireEvent.submit(form);
    await waitFor(() => expect(onConfirm).toHaveBeenCalledTimes(2));
    expect(onConfirm).toHaveBeenLastCalledWith(REASON);
  });

  it("starts with empty fields each time a change is opened", async () => {
    const [change, setChange] = createSignal<PendingAuthorizationChange | null>(CHANGE);
    render(() => (
      <AuthorizationConfirmation
        change={change()}
        busy={false}
        error={null}
        onCancel={() => setChange(null)}
        onConfirm={() => Promise.resolve()}
      />
    ));
    await screen.findByRole("dialog");
    fillAndAcknowledge();

    setChange(null);
    flush();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    setChange({ ...CHANGE });
    flush();
    await screen.findByRole("dialog");

    const reason = screen.getByLabelText("Reason for this change") as HTMLTextAreaElement;
    expect(reason.value).toBe("");
    expect((screen.getByRole("checkbox") as HTMLInputElement).checked).toBe(false);
  });
});
