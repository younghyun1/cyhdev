import type { ProfilePictureHistoryItem } from "../../generated";

export const MAX_PROFILE_PICTURE_BYTES = 10 * 1024 * 1024;
export const MAX_PROFILE_PICTURE_HISTORY = 8;

/** Mirrors the server's image upload allowlist; each type selects one decoder. */
export const ALLOWED_PROFILE_PICTURE_TYPES: ReadonlyArray<string> = [
  "image/png",
  "image/jpeg",
  "image/gif",
  "image/webp",
  "image/tiff",
  "image/bmp",
];

export type ProfilePictureProblem = "too_big" | "unsupported";

/** Why a chosen file cannot be uploaded, or null when it can. */
export function profilePictureProblem(file: {
  readonly size: number;
  readonly type: string;
}): ProfilePictureProblem | null {
  if (file.size > MAX_PROFILE_PICTURE_BYTES) return "too_big";
  if (!ALLOWED_PROFILE_PICTURE_TYPES.includes(file.type)) return "unsupported";
  return null;
}

/**
 * The upload control's lifecycle.
 *
 * - `idle`: nothing chosen.
 * - `selected`: a valid file is chosen and previewed; `error` is what the last
 *   upload of it reported, so it can be sent again.
 * - `uploading`: the request for that file is in flight.
 * - `uploaded`: the picture is stored; the choice is cleared.
 * - `rejected`: the chosen file cannot be uploaded; nothing is selected.
 */
export type UploadState =
  | { readonly kind: "idle" }
  | {
      readonly kind: "selected";
      readonly file: File;
      readonly previewUrl: string;
      readonly error: string | null;
    }
  | {
      readonly kind: "uploading";
      readonly file: File;
      readonly previewUrl: string;
      readonly progress: number;
    }
  | { readonly kind: "uploaded" }
  | { readonly kind: "rejected"; readonly message: string };

export const IDLE_UPLOAD: UploadState = { kind: "idle" };

/** The object URL the state holds for its preview, or null. */
export function uploadPreviewUrl(state: UploadState): string | null {
  return state.kind === "selected" || state.kind === "uploading"
    ? state.previewUrl
    : null;
}

/** A valid file was chosen. Ignored while an upload is in flight. */
export function fileChosen(
  state: UploadState,
  file: File,
  previewUrl: string,
): UploadState {
  if (state.kind === "uploading") return state;
  return { kind: "selected", file, previewUrl, error: null };
}

/** An unusable file was chosen. Ignored while an upload is in flight. */
export function fileRejected(state: UploadState, message: string): UploadState {
  if (state.kind === "uploading") return state;
  return { kind: "rejected", message };
}

/** The upload request starts, only for a selected file. */
export function uploadStarted(state: UploadState): UploadState {
  if (state.kind !== "selected") return state;
  return {
    kind: "uploading",
    file: state.file,
    previewUrl: state.previewUrl,
    progress: 0,
  };
}

export function uploadProgressed(state: UploadState, progress: number): UploadState {
  return state.kind === "uploading" ? { ...state, progress } : state;
}

/** The picture was stored. */
export function uploadSucceeded(state: UploadState): UploadState {
  return state.kind === "uploading" ? { kind: "uploaded" } : state;
}

/** The upload request failed: the file stays selected with the message shown. */
export function uploadFailed(state: UploadState, message: string): UploadState {
  if (state.kind !== "uploading") return state;
  return {
    kind: "selected",
    file: state.file,
    previewUrl: state.previewUrl,
    error: message,
  };
}

/**
 * The stored pictures as last read from the server. `items` stays through a
 * reload and a failed reload, so the active picture keeps showing.
 */
export type HistoryState =
  | {
      readonly kind: "loading";
      readonly items: ReadonlyArray<ProfilePictureHistoryItem>;
      readonly maximum: number;
    }
  | {
      readonly kind: "ready";
      readonly items: ReadonlyArray<ProfilePictureHistoryItem>;
      readonly maximum: number;
    }
  | {
      readonly kind: "failed";
      readonly message: string;
      readonly items: ReadonlyArray<ProfilePictureHistoryItem>;
      readonly maximum: number;
    };

export const INITIAL_HISTORY: HistoryState = {
  kind: "loading",
  items: [],
  maximum: MAX_PROFILE_PICTURE_HISTORY,
};

export function historyReloading(state: HistoryState): HistoryState {
  return { kind: "loading", items: state.items, maximum: state.maximum };
}

/** The server's list; its limit is capped by what the panel can show. */
export function historyLoaded(
  items: ReadonlyArray<ProfilePictureHistoryItem>,
  serverMaximum: number,
): HistoryState {
  return {
    kind: "ready",
    items,
    maximum: Math.min(MAX_PROFILE_PICTURE_HISTORY, serverMaximum),
  };
}

export function historyFailed(state: HistoryState, message: string): HistoryState {
  return {
    kind: "failed",
    message,
    items: state.items,
    maximum: state.maximum,
  };
}
