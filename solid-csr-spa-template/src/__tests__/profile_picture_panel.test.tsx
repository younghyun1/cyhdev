import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { me, profilePictures, selectProfilePicture, deleteProfilePicture, uploadWithProgress } =
  vi.hoisted(() => ({
    me: vi.fn(),
    profilePictures: vi.fn(),
    selectProfilePicture: vi.fn(),
    deleteProfilePicture: vi.fn(),
    uploadWithProgress: vi.fn(),
  }));

vi.mock("../services/all_api", () => ({
  authApi: { me },
  userApi: { profilePictures, selectProfilePicture, deleteProfilePicture },
  i18nApi: { getUiTextBundle: vi.fn() },
}));

vi.mock("../services/upload_with_progress", () => ({ uploadWithProgress }));

import ProfilePicturePanel from "../components/account/ProfilePicturePanel";
import type { ProfilePictureHistoryItem } from "../generated";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { sessionReset } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";
import { signIn, testAccount } from "./session_fixture";

const TEXT = EN_US_DEFAULT_TEXTS;

const picture = (id: string, active: boolean): ProfilePictureHistoryItem => ({
  profile_picture_id: id,
  object_url: `https://media.example.test/${id}.avif`,
  image_type: 1,
  is_active: active,
  created_at: "2026-09-03T08:00:00.000Z",
  updated_at: "2026-09-03T08:00:00.000Z",
});

const ok = <T,>(data: T) => ({ success: true, data, meta: {} });
const historyOf = (...items: ProfilePictureHistoryItem[]) =>
  ok({ profile_pictures: items, maximum_profile_pictures: 8 });

function chooseFile(container: HTMLElement, file: File): HTMLInputElement {
  const input = container.querySelector('input[type="file"]');
  if (!(input instanceof HTMLInputElement)) throw new Error("expected the file input");
  Object.defineProperty(input, "files", { configurable: true, value: [file] });
  fireEvent.change(input);
  flush();
  return input;
}

const uploadButton = () =>
  screen.getByRole("button", { name: TEXT["common.upload"] }) as HTMLButtonElement;

describe("profile picture panel", () => {
  // As in a browser, every object URL is distinct.
  let previews = 0;
  const createObjectURL = vi.fn(() => `blob:preview-${++previews}`);
  const revokeObjectURL = vi.fn();

  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(TEXT);
    signIn();
    me.mockReset().mockResolvedValue(ok(testAccount()));
    profilePictures.mockReset();
    selectProfilePicture.mockReset();
    deleteProfilePicture.mockReset();
    uploadWithProgress.mockReset();
    previews = 0;
    createObjectURL.mockClear();
    revokeObjectURL.mockClear();
    Object.assign(URL, { createObjectURL, revokeObjectURL });
  });

  afterEach(() => {
    cleanup();
    sessionReset();
    Reflect.deleteProperty(URL, "createObjectURL");
    Reflect.deleteProperty(URL, "revokeObjectURL");
    vi.restoreAllMocks();
  });

  it("reports a stored upload as a success when only the reload fails", async () => {
    profilePictures
      .mockResolvedValueOnce(historyOf())
      .mockRejectedValueOnce(new Error("History is unavailable"));
    uploadWithProgress.mockResolvedValue(ok(null));
    const { container } = render(() => <ProfilePicturePanel />);
    await screen.findByText(TEXT["profile.picture_history.empty"]);
    expect(uploadButton().disabled).toBe(true);

    const file = new File(["pixels"], "portrait.png", { type: "image/png" });
    chooseFile(container, file);
    await waitFor(() => expect(uploadButton().disabled).toBe(false));
    fireEvent.click(uploadButton());

    expect(await screen.findByText(TEXT["profile.upload_success"])).toBeTruthy();
    expect(uploadWithProgress).toHaveBeenCalledTimes(1);
    // The reload failure belongs to the history area, not to the upload.
    const alerts = screen.getAllByRole("alert");
    expect(alerts).toHaveLength(1);
    expect(alerts[0]?.textContent).toContain("History is unavailable");
    expect(alerts[0]?.closest(".profile-picture-history")).not.toBeNull();
    expect(screen.queryByText(TEXT["profile.upload_failed"])).toBeNull();
    // Nothing is selected any more, so a second click cannot store a duplicate.
    expect(uploadButton().disabled).toBe(true);
    expect(revokeObjectURL).toHaveBeenCalledWith("blob:preview-1");
  });

  it("keeps the file selected after a failed upload and lets it be sent again", async () => {
    profilePictures.mockResolvedValue(historyOf());
    uploadWithProgress
      .mockRejectedValueOnce(new Error("Upload failed: network error"))
      .mockResolvedValueOnce(ok(null));
    const { container } = render(() => <ProfilePicturePanel />);
    await screen.findByText(TEXT["profile.picture_history.empty"]);
    chooseFile(container, new File(["pixels"], "portrait.png", { type: "image/png" }));
    await waitFor(() => expect(uploadButton().disabled).toBe(false));
    fireEvent.click(uploadButton());

    expect((await screen.findByRole("alert")).textContent).toContain("network error");
    expect(uploadButton().disabled).toBe(false);
    expect(revokeObjectURL).not.toHaveBeenCalled();
    expect(profilePictures).toHaveBeenCalledTimes(1);

    fireEvent.click(uploadButton());
    expect(await screen.findByText(TEXT["profile.upload_success"])).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(uploadWithProgress).toHaveBeenCalledTimes(2);
  });

  it("offers only supported types and accepts the same file twice in a row", async () => {
    profilePictures.mockResolvedValue(historyOf());
    const { container } = render(() => <ProfilePicturePanel />);
    await screen.findByText(TEXT["profile.picture_history.empty"]);
    const input = container.querySelector('input[type="file"]') as HTMLInputElement;
    expect(input.accept).toBe("image/png,image/jpeg,image/gif,image/webp,image/tiff,image/bmp");

    chooseFile(container, new File(["vector"], "drawing.svg", { type: "image/svg+xml" }));
    expect((await screen.findByRole("alert")).textContent).toBe(TEXT["profile.unsupported_image"]);
    expect(uploadButton().disabled).toBe(true);
    expect(createObjectURL).not.toHaveBeenCalled();
    // The picker is cleared after every choice, so the same file fires a change again.
    expect(input.value).toBe("");

    const file = new File(["pixels"], "portrait.png", { type: "image/png" });
    chooseFile(container, file);
    await waitFor(() => expect(uploadButton().disabled).toBe(false));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(input.value).toBe("");
    chooseFile(container, file);
    await waitFor(() => expect(createObjectURL).toHaveBeenCalledTimes(2));
    // The first preview is released when the second replaces it.
    expect(revokeObjectURL).toHaveBeenCalledTimes(1);
    expect(revokeObjectURL).toHaveBeenCalledWith("blob:preview-1");
    expect(uploadButton().disabled).toBe(false);
  });

  it("reports a selection as done when only the reload fails", async () => {
    profilePictures
      .mockResolvedValueOnce(historyOf(picture("a", true), picture("b", false)))
      .mockRejectedValueOnce(new Error("History is unavailable"));
    selectProfilePicture.mockResolvedValue(ok(null));
    render(() => <ProfilePicturePanel />);
    const history = (await screen.findByText(TEXT["profile.picture_history.title"])).closest(
      ".profile-picture-history",
    ) as HTMLElement;
    const select = await waitFor(() => {
      const buttons = within(history).getAllByRole("button", {
        name: TEXT["profile.picture_history.select"],
      }) as HTMLButtonElement[];
      const enabled = buttons.find((button) => !button.disabled);
      if (enabled === undefined) throw new Error("no selectable picture yet");
      return enabled;
    });
    fireEvent.click(select);

    expect(await within(history).findByText(TEXT["profile.picture_history.selected"])).toBeTruthy();
    expect(selectProfilePicture).toHaveBeenCalledWith("b");
    expect(within(history).queryByText(TEXT["profile.picture_history.action_failed"])).toBeNull();
    expect((await within(history).findByRole("alert")).textContent).toContain(
      "History is unavailable",
    );
    // The pictures read before the failed reload are still listed.
    expect(within(history).getAllByRole("img")).toHaveLength(2);
  });
});
