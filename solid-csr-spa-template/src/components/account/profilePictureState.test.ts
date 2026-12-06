import { describe, expect, it } from "vitest";

import type { ProfilePictureHistoryItem } from "../../generated";
import {
  IDLE_UPLOAD,
  INITIAL_HISTORY,
  MAX_PROFILE_PICTURE_BYTES,
  MAX_PROFILE_PICTURE_HISTORY,
  type UploadState,
  fileChosen,
  fileRejected,
  historyFailed,
  historyLoaded,
  historyReloading,
  profilePictureProblem,
  uploadFailed,
  uploadPreviewUrl,
  uploadProgressed,
  uploadStarted,
  uploadSucceeded,
} from "./profilePictureState";

const file = new File(["pixels"], "portrait.png", { type: "image/png" });
const selected: UploadState = fileChosen(IDLE_UPLOAD, file, "blob:preview-1");
const uploading: UploadState = uploadStarted(selected);

const item = (id: string, active: boolean): ProfilePictureHistoryItem => ({
  profile_picture_id: id,
  object_url: `https://media.example.test/${id}.avif`,
  image_type: 1,
  is_active: active,
  created_at: "2026-09-03T08:00:00.000Z",
  updated_at: "2026-09-03T08:00:00.000Z",
});

describe("profile picture file check", () => {
  it("accepts the six server types and nothing else", () => {
    for (const type of ["image/png", "image/jpeg", "image/gif", "image/webp", "image/tiff", "image/bmp"]) {
      expect(profilePictureProblem({ size: 1, type })).toBeNull();
    }
    for (const type of ["image/avif", "image/heic", "image/svg+xml", "", "text/plain"]) {
      expect(profilePictureProblem({ size: 1, type })).toBe("unsupported");
    }
  });

  it("checks the size before the type", () => {
    expect(profilePictureProblem({ size: MAX_PROFILE_PICTURE_BYTES, type: "image/png" })).toBeNull();
    expect(profilePictureProblem({ size: MAX_PROFILE_PICTURE_BYTES + 1, type: "image/png" })).toBe("too_big");
    expect(profilePictureProblem({ size: MAX_PROFILE_PICTURE_BYTES + 1, type: "image/heic" })).toBe("too_big");
  });
});

describe("upload state transitions", () => {
  it("a chosen file is selected with its preview and no error", () => {
    expect(selected).toEqual({ kind: "selected", file, previewUrl: "blob:preview-1", error: null });
    expect(uploadPreviewUrl(selected)).toBe("blob:preview-1");
    expect(uploadPreviewUrl(IDLE_UPLOAD)).toBeNull();
  });

  it("a new choice or a rejection replaces whatever was there, except during an upload", () => {
    const other = new File(["more"], "other.png", { type: "image/png" });
    expect(fileChosen(selected, other, "blob:preview-2")).toEqual({
      kind: "selected",
      file: other,
      previewUrl: "blob:preview-2",
      error: null,
    });
    expect(fileRejected(selected, "Too big")).toEqual({ kind: "rejected", message: "Too big" });
    expect(uploadPreviewUrl(fileRejected(selected, "Too big"))).toBeNull();
    expect(fileChosen(uploading, other, "blob:preview-2")).toBe(uploading);
    expect(fileRejected(uploading, "Too big")).toBe(uploading);
  });

  it("starts only from a selected file", () => {
    expect(uploading).toEqual({ kind: "uploading", file, previewUrl: "blob:preview-1", progress: 0 });
    expect(uploadStarted(IDLE_UPLOAD)).toBe(IDLE_UPLOAD);
    expect(uploadStarted(uploading)).toBe(uploading);
    const rejected = fileRejected(IDLE_UPLOAD, "Unsupported");
    expect(uploadStarted(rejected)).toBe(rejected);
  });

  it("reports progress only while uploading", () => {
    expect(uploadProgressed(uploading, 40)).toEqual({ ...uploading, progress: 40 });
    expect(uploadProgressed(selected, 40)).toBe(selected);
  });

  it("a success clears the choice", () => {
    expect(uploadSucceeded(uploading)).toEqual({ kind: "uploaded" });
    expect(uploadPreviewUrl(uploadSucceeded(uploading))).toBeNull();
    expect(uploadSucceeded(selected)).toBe(selected);
  });

  it("a failure keeps the file selected so it can be sent again", () => {
    const failed = uploadFailed(uploading, "Network error");
    expect(failed).toEqual({ kind: "selected", file, previewUrl: "blob:preview-1", error: "Network error" });
    expect(uploadStarted(failed).kind).toBe("uploading");
    expect(uploadFailed(selected, "Network error")).toBe(selected);
  });
});

describe("history state transitions", () => {
  it("caps the server's limit and keeps the items through a reload and a failure", () => {
    const loaded = historyLoaded([item("a", true), item("b", false)], 20);
    expect(loaded.kind).toBe("ready");
    expect(loaded.maximum).toBe(MAX_PROFILE_PICTURE_HISTORY);
    expect(historyLoaded([], 3).maximum).toBe(3);

    const reloading = historyReloading(loaded);
    expect(reloading).toEqual({ kind: "loading", items: loaded.items, maximum: loaded.maximum });
    const failed = historyFailed(reloading, "Could not load");
    expect(failed).toEqual({
      kind: "failed",
      message: "Could not load",
      items: loaded.items,
      maximum: loaded.maximum,
    });
    expect(historyFailed(INITIAL_HISTORY, "Could not load").items).toEqual([]);
  });
});
