// Processing popup: live per-batch / per-item status for the current user.
//
// Controlled by the parent (photographs page) via `show`/`onClose`. Reads the
// module-scoped batch store directly. Reuses the page's `.modal-overlay` /
// `.modal-content` shell plus a `.processing-modal` rule in styles/photographs.css.

import { For, Show, createMemo } from "solid-js";
import {
  batches,
  clearFinishedBatches,
  type BatchEntry,
} from "../../state/photo_batches";
import { pageStyles, chipClass } from "../../styles/pageStyles";
import { t, tx } from "../../state/i18n";
import type { UiTextKey } from "../../i18n/keys";
import type { BatchItemStatus, ProcessingStatus } from "../../generated";
import { MobileDialog } from "../MobileDialog";

interface ProcessingModalProps {
  show: boolean;
  onClose: () => void;
}

const STATUS_LABEL: Record<ProcessingStatus["status"], UiTextKey> = {
  queued: "photos.status_queued",
  encoding: "photos.status_encoding",
  uploading: "photos.status_uploading",
  persisting: "photos.status_persisting",
  completed: "photos.status_completed",
  failed: "photos.status_failed",
};

function processingItemTitle(item: BatchItemStatus): string | undefined {
  const status = item.status;
  return status.status === "failed"
    ? status.reason
    : (item.file_name ?? undefined);
}

export default function ProcessingModal(props: ProcessingModalProps) {
  const visibleBatches = createMemo<BatchEntry[]>(() =>
    Object.keys(batches)
      .map((id) => batches[id])
      .filter((entry): entry is BatchEntry => entry !== undefined && !entry._missing)
      .sort((a, b) => {
        // Compare instants, not text: RFC 3339 strings with different
        // fractional-second widths do not sort lexicographically.
        const at = Date.parse(a.status?.created_at ?? "");
        const bt = Date.parse(b.status?.created_at ?? "");
        return (Number.isNaN(bt) ? 0 : bt) - (Number.isNaN(at) ? 0 : at);
      }),
  );

  const progressPercent = (entry: BatchEntry): number => {
    const status = entry.status;
    if (!status || status.total === 0) return 0;
    const finished = status.completed + status.failed;
    return Math.min(100, Math.max(0, Math.round((finished / status.total) * 100)));
  };

  return (
    <Show when={props.show}>
      <MobileDialog
        onClose={() => props.onClose()}
        overlayClass="modal-overlay"
        panelClass="modal-content processing-modal p-6"
        ariaLabel={t("photos.processing")}
        initialFocusSelector="[data-processing-close]"
      >
          <div class="flex items-center justify-between mb-4">
            <h2 class={pageStyles.sectionTitle}>{t("photos.processing")}</h2>
            <div class="flex items-center gap-2">
              <button
                data-processing-close
                type="button"
                class={pageStyles.buttonSecondary}
                onClick={() => clearFinishedBatches()}
              >
                {t("photos.batch_clear_finished")}
              </button>
              <button
                type="button"
                class={pageStyles.buttonGhost}
                onClick={() => props.onClose()}
                aria-label={t("common.close")}
              >
                ✕
              </button>
            </div>
          </div>

          <Show
            when={visibleBatches().length > 0}
            fallback={<p class={pageStyles.muted}>{t("photos.batch_no_active")}</p>}
          >
            <div class="flex flex-col gap-5">
              {/* Keyed by identifier: each poll replaces a batch's status object, and a row
                  that stays must show the new one without being rebuilt. */}
              <For each={visibleBatches()} keyed={(entry) => entry.batch_id}>
                {(entry) => (
                  <div class={`${pageStyles.card} p-4`}>
                    <p class="text-sm font-semibold mb-2" aria-live="polite">
                      {tx("photos.batch_summary", {
                        completed: entry().status?.completed ?? 0,
                        total: entry().status?.total ?? 0,
                        failed: entry().status?.failed ?? 0,
                      })}
                    </p>
                    <div class="w-full bg-surface-2 rounded-sm h-2 overflow-hidden mb-3">
                      <div
                        class="bg-ink h-2 transition-all duration-200"
                        style={{ width: `${progressPercent(entry())}%` }}
                      />
                    </div>
                    <div class="flex flex-wrap gap-2">
                      <For
                        each={entry().status?.items ?? []}
                        keyed={(item) => item.item_id}
                      >
                        {(item) => (
                          <span
                            class={chipClass(item().status.status)}
                            title={processingItemTitle(item())}
                          >
                            {/* The file name has its own direction; isolating it keeps the separator and status in order. */}
                            <bdi>{item().file_name ?? item().item_id.slice(0, 8)}</bdi>
                            {" · " + t(STATUS_LABEL[item().status.status])}
                          </span>
                        )}
                      </For>
                    </div>
                  </div>
                )}
              </For>
            </div>
          </Show>
      </MobileDialog>
    </Show>
  );
}
