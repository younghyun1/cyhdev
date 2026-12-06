import { Show, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { DeleteProfilePictureResponse } from "../../generated";
import { authApi, userApi } from "../../services/all_api";
import { uploadWithProgress } from "../../services/upload_with_progress";
import { sessionUserUpdated, user } from "../../state/auth";
import { t } from "../../state/i18n";
import { pageStyles } from "../../styles/pageStyles";
import ProfilePictureHistory from "./ProfilePictureHistory";
import {
  ALLOWED_PROFILE_PICTURE_TYPES,
  type HistoryState,
  IDLE_UPLOAD,
  INITIAL_HISTORY,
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

/** The file picker offers only what the server decodes. */
const ACCEPTED_TYPES = ALLOWED_PROFILE_PICTURE_TYPES.join(",");

export default function ProfilePicturePanel() {
  // Each state is also kept in a plain variable: a signal write becomes
  // readable only after the next flush, and a transition must start from the
  // latest state.
  let currentUpload: UploadState = IDLE_UPLOAD;
  const [upload, setUploadSignal] = createSignal<UploadState>(currentUpload);
  let currentHistory: HistoryState = INITIAL_HISTORY;
  const [history, setHistorySignal] = createSignal<HistoryState>(currentHistory);
  let refreshGeneration = 0;
  let fileInput: HTMLInputElement | undefined;

  // The only place the preview's object URL is released: whenever the upload
  // state stops holding it, and when the panel goes away.
  const setUpload = (next: UploadState) => {
    if (next === currentUpload) return;
    const previous = uploadPreviewUrl(currentUpload);
    if (previous !== null && previous !== uploadPreviewUrl(next)) {
      URL.revokeObjectURL(previous);
    }
    currentUpload = next;
    setUploadSignal(() => next);
  };
  const setHistory = (next: HistoryState) => {
    currentHistory = next;
    setHistorySignal(() => next);
  };

  onCleanup(() => {
    const preview = uploadPreviewUrl(currentUpload);
    if (preview !== null) URL.revokeObjectURL(preview);
  });

  const previewUrl = () => uploadPreviewUrl(upload());
  const uploading = () => upload().kind === "uploading";
  const progress = () => {
    const state = upload();
    return state.kind === "uploading" ? state.progress : 0;
  };
  const uploadError = () => {
    const state = upload();
    if (state.kind === "rejected") return state.message;
    return state.kind === "selected" ? state.error : null;
  };
  const historyError = () => {
    const state = history();
    return state.kind === "failed" ? state.message : null;
  };
  const activeHistoryUrl = createMemo(
    () => history().items.find((item) => item.is_active)?.object_url ?? null,
  );

  /**
   * Reloads the stored pictures and the account. A failure is recorded in the
   * history state and never thrown: the callers have already changed something
   * on the server, and a failed reload must not be reported as a failed upload,
   * selection, or deletion.
   */
  const refreshProfileState = async (): Promise<void> => {
    const generation = ++refreshGeneration;
    setHistory(historyReloading(currentHistory));
    try {
      const [historyResponse, meResponse] = await Promise.all([
        userApi.profilePictures(),
        authApi.me(),
      ]);
      if (!historyResponse.success || !meResponse.success || !meResponse.data) {
        throw new Error(t("profile.picture_history.load_failed"));
      }
      // A later reload has started; its answer is the one to show.
      if (generation !== refreshGeneration) return;
      setHistory(
        historyLoaded(
          historyResponse.data.profile_pictures,
          historyResponse.data.maximum_profile_pictures,
        ),
      );
      sessionUserUpdated(meResponse.data);
    } catch (caught: unknown) {
      if (generation !== refreshGeneration) return;
      setHistory(
        historyFailed(
          currentHistory,
          caught instanceof Error
            ? caught.message
            : t("profile.picture_history.load_failed"),
        ),
      );
    }
  };

  onSettled(() => {
    void refreshProfileState();
  });

  const handleFileChange = (event: Event) => {
    const target = event.currentTarget as HTMLInputElement;
    const file = target.files?.[0];
    // Cleared so that choosing the same file again still fires a change event.
    target.value = "";
    if (file === undefined || currentUpload.kind === "uploading") return;
    const problem = profilePictureProblem(file);
    if (problem !== null) {
      setUpload(
        fileRejected(
          currentUpload,
          t(
            problem === "too_big"
              ? "profile.file_too_big"
              : "profile.unsupported_image",
          ),
        ),
      );
      return;
    }
    setUpload(fileChosen(currentUpload, file, URL.createObjectURL(file)));
  };

  const handleUpload = async () => {
    const started = uploadStarted(currentUpload);
    if (started === currentUpload || started.kind !== "uploading") return;
    setUpload(started);
    const formData = new FormData();
    formData.append("profile_picture", started.file);
    try {
      const response = await uploadWithProgress<null>({
        url: "/api/user/upload-profile-picture",
        formData,
        onProgress: (percentage) =>
          setUpload(uploadProgressed(currentUpload, percentage)),
      });
      if (!response.success) {
        setUpload(uploadFailed(currentUpload, t("profile.upload_failed")));
        return;
      }
    } catch (caught: unknown) {
      setUpload(
        uploadFailed(
          currentUpload,
          caught instanceof Error
            ? caught.message
            : t("profile.upload_unknown_error"),
        ),
      );
      return;
    }
    // The picture is stored. The preview stays until the reload has had its
    // chance to supply the new active picture, so the old one does not flash.
    await refreshProfileState();
    setUpload(uploadSucceeded(currentUpload));
  };

  const selectProfilePicture = async (profilePictureId: string) => {
    const response = await userApi.selectProfilePicture(profilePictureId);
    if (!response.success) {
      throw new Error(t("profile.picture_history.action_failed"));
    }
    await refreshProfileState();
  };

  const deleteProfilePicture = async (
    profilePictureId: string,
  ): Promise<DeleteProfilePictureResponse> => {
    const response = await userApi.deleteProfilePicture(profilePictureId);
    if (!response.success) {
      throw new Error(t("profile.picture_history.action_failed"));
    }
    await refreshProfileState();
    return response.data;
  };

  return (
    <section class={`${pageStyles.cardPadded} profile-picture-panel`}>
      <h2 class="text-lg font-semibold">{t("profile.change_picture")}</h2>
      <hr class={`my-3 ${pageStyles.divider}`} />
      <div class="profile-picture-layout flex items-start gap-6">
        <div class="h-32 w-32 shrink-0 overflow-hidden rounded-full ring-2 ring-line shadow">
          <img
            src={
              previewUrl() ??
              activeHistoryUrl() ??
              user()?.user_profile_picture?.user_profile_picture_link ??
              "/default-profile.png"
            }
            alt={t("profile.picture_alt")}
            class="h-full w-full object-cover"
          />
        </div>
        <div class="min-w-0 flex-1">
          <input
            ref={fileInput}
            type="file"
            accept={ACCEPTED_TYPES}
            onChange={handleFileChange}
            class="hidden"
          />
          <div class="profile-picture-actions mt-1 flex flex-wrap gap-2">
            <button
              type="button"
              onClick={() => fileInput?.click()}
              disabled={uploading()}
              class={pageStyles.buttonSecondary}
            >
              {t("profile.choose_image")}
            </button>
            <button
              type="button"
              onClick={() => void handleUpload()}
              disabled={upload().kind !== "selected"}
              class={pageStyles.buttonPrimary}
            >
              {uploading() ? t("common.uploading") : t("common.upload")}
            </button>
          </div>
          <p class={`${pageStyles.muted} mt-3`}>{t("profile.image_help")}</p>
          <Show when={uploading()}>
            <div class="mt-4 w-full">
              <div class="h-2 overflow-hidden rounded-full bg-surface-2">
                <div
                  class="h-full bg-ink transition-all"
                  style={{ width: `${progress()}%` }}
                />
              </div>
              <div dir="ltr" class="mt-1 text-xs text-ink-muted rtl:text-right">{progress()}%</div>
            </div>
          </Show>
          <Show when={uploadError()}>
            {(message) => (
              <div class={`${pageStyles.alertError} mt-3`} role="alert">
                {message()}
              </div>
            )}
          </Show>
          <Show when={upload().kind === "uploaded"}>
            <div class={`${pageStyles.alertSuccess} mt-3`} aria-live="polite">
              {t("profile.upload_success")}
            </div>
          </Show>
        </div>
      </div>
      <ProfilePictureHistory
        items={history().items}
        maximum={history().maximum}
        loading={history().kind === "loading"}
        loadError={historyError()}
        onSelect={selectProfilePicture}
        onDelete={deleteProfilePicture}
      />
    </section>
  );
}
