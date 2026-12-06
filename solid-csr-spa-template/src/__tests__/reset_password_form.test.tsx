import { cleanup, fireEvent, render, waitFor } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { resetPassword, navigate } = vi.hoisted(() => ({
  resetPassword: vi.fn(),
  navigate: vi.fn(),
}));

vi.mock("@solidjs/router", () => ({ useNavigate: () => navigate }));

vi.mock("../services/all_api", () => ({
  authApi: { resetPassword },
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import ResetPasswordPage from "../pages/reset_password";
import { setLocaleSignal, setTexts } from "../state/i18n";

const TOKEN = "A".repeat(43);

describe("password reset form", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
    resetPassword.mockReset().mockResolvedValue({ success: true, data: null, meta: {} });
    navigate.mockReset();
    window.history.replaceState(null, "", `/reset-password#token=${TOKEN}`);
  });

  afterEach(() => cleanup());

  it("leaves the minimum length to the byte rule the server applies", async () => {
    const { container } = render(() => <ResetPasswordPage />);
    const [password, confirm] = [...container.querySelectorAll<HTMLInputElement>('input[type="password"]')];
    const form = container.querySelector("form");
    if (password === undefined || confirm === undefined || form === null) throw new Error("expected the reset form");
    // A character count would refuse this password, which is seven characters
    // but thirteen UTF-8 bytes, before the form's own check could accept it.
    expect(password.minLength).toBe(-1);

    fireEvent.input(password, { target: { value: "Пароль1" } });
    fireEvent.input(confirm, { target: { value: "Пароль1" } });
    flush();
    expect(form.checkValidity()).toBe(true);
    fireEvent.submit(form);
    await waitFor(() =>
      expect(resetPassword).toHaveBeenCalledWith({ password_reset_token: TOKEN, new_password: "Пароль1" }),
    );
  });
});
