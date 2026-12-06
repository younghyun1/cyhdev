import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { PhotographCommentResponse } from "../../generated";
import { locale, t } from "../../state/i18n";
import { pageStyles } from "../../styles/pageStyles";
import { UserBadge } from "../UserBadge";
import { type RowMode, rowBusy } from "./commentRowMode";
import type { OptimisticVote } from "./photographVotes";

export interface CommentNode extends PhotographCommentResponse {
  children: CommentNode[];
}

/** The server's comment limit, counted in Unicode characters. */
export const MAX_COMMENT_CHARS = 4_000;
/**
 * What a comment field accepts. `maxlength` counts UTF-16 units and a
 * character outside the Basic Multilingual Plane takes two, so the field
 * allows twice the limit and the exact count is checked on submit.
 */
export const MAX_COMMENT_UNITS = MAX_COMMENT_CHARS * 2;

/** What a row reads and does; the photograph's session owns all of it. */
export interface CommentThreadHost {
  readonly signedIn: () => boolean;
  readonly canModify: (authorId: string) => boolean;
  readonly vote: (comment: PhotographCommentResponse) => OptimisticVote;
  readonly voteBusy: (commentId: string) => boolean;
  readonly mode: (commentId: string) => RowMode;
  readonly error: (commentId: string) => string | null;
  readonly onVote: (comment: PhotographCommentResponse, isUpvote: boolean) => void;
  readonly onReply: (commentId: string) => void;
  readonly onEdit: (comment: PhotographCommentResponse) => void;
  readonly onDraft: (commentId: string, draft: string) => void;
  readonly onCancel: (commentId: string) => void;
  readonly onSubmit: (commentId: string) => void;
  readonly onDelete: (commentId: string) => void;
}

interface PhotographCommentThreadProps {
  readonly nodes: CommentNode[];
  readonly depth: number;
  readonly host: CommentThreadHost;
}

/**
 * Threaded comments under a photograph: each row with its votes, actions, and
 * the one form it may have open. Rows are keyed by comment id, so a changed
 * list updates the rows it kept in place and an open form survives a vote, a
 * new reply, or another page of comments.
 */
export default function PhotographCommentThread(
  props: PhotographCommentThreadProps,
): JSX.Element {
  return (
    <For each={props.nodes} keyed={(comment) => comment.photograph_comment_id}>
      {(comment) => {
        const id = () => comment().photograph_comment_id;
        const cv = () => props.host.vote(comment());
        const deleted = () => Boolean(comment().photograph_comment_deleted_at);
        const mode = () => props.host.mode(id());
        const editing = () => {
          const current = mode();
          return current.kind === "editing" ? current : null;
        };
        const replying = () => {
          const current = mode();
          return current.kind === "replying" ? current : null;
        };
        return (
          <div
            class="threaded-comment mt-2 ps-3 border-s border-line"
            style={{
              "--comment-depth": props.depth,
              "--mobile-comment-indent":
                props.depth > 0 && props.depth <= 3 ? "0.75rem" : "0px",
            }}
          >
            <div class="mb-1 flex flex-wrap items-center gap-2 text-xs text-ink-muted">
              <UserBadge
                userName={comment().user_name || t("common.unknown")}
                profilePictureUrl={comment().user_profile_picture_url}
                countryFlag={comment().user_country_flag}
                size="sm"
              />
              {/* Browser-formatted dates are left-to-right; isolate the run so its comma and time keep order. */}
              <span dir="ltr" class="ms-2">
                {new Date(
                  comment().photograph_comment_created_at,
                ).toLocaleString(locale())}
              </span>
            </div>

            <Show when={deleted()}>
              <div class="text-ink-muted italic text-sm">
                {t("blog.comments.deleted")}
              </div>
            </Show>
            <Show
              when={!deleted() && editing()}
              fallback={
                <Show when={!deleted()}>
                  <div dir="auto" class="text-ink whitespace-pre-wrap text-sm">
                    {comment().photograph_comment_content}
                  </div>
                </Show>
              }
            >
              {(form) => (
                <div class="mt-1">
                  <textarea
                    dir="auto"
                    class={`${pageStyles.textarea} min-h-20`}
                    value={form().draft}
                    maxlength={MAX_COMMENT_UNITS}
                    // Read-only, not disabled, while saving: the field keeps
                    // focus and cannot drift from the text being sent.
                    readonly={form().busy}
                    onInput={(e) => props.host.onDraft(id(), e.currentTarget.value)}
                  />
                  <div class="mt-1 flex gap-2">
                    <button
                      type="button"
                      class={`${pageStyles.buttonPrimary} px-3 py-1 text-sm`}
                      disabled={form().busy || !form().draft.trim()}
                      onClick={() => props.host.onSubmit(id())}
                    >
                      {form().busy ? t("common.saving") : t("common.save")}
                    </button>
                    <button
                      type="button"
                      class={`${pageStyles.buttonSecondary} px-3 py-1 text-sm`}
                      disabled={form().busy}
                      onClick={() => props.host.onCancel(id())}
                    >
                      {t("common.cancel")}
                    </button>
                  </div>
                </div>
              )}
            </Show>

            <Show when={!deleted()}>
              <div class="flex items-center gap-2 mt-1">
                <button
                  type="button"
                  class={[
                    "text-lg px-1",
                    cv().vs === 0
                      ? "text-ok font-bold"
                      : "text-ink-muted hover:text-ok",
                  ]}
                  disabled={props.host.voteBusy(id())}
                  onClick={() => props.host.onVote(comment(), true)}
                  title={t("blog.vote.upvote")}
                  aria-label={t("blog.vote.upvote")}
                  aria-pressed={cv().vs === 0 ? "true" : "false"}
                >
                  ▲
                </button>
                <span class="text-xs font-semibold text-ink">
                  {cv().up - cv().down}
                </span>
                <button
                  type="button"
                  class={[
                    "text-lg px-1",
                    cv().vs === 1
                      ? "text-danger font-bold"
                      : "text-ink-muted hover:text-danger",
                  ]}
                  disabled={props.host.voteBusy(id())}
                  onClick={() => props.host.onVote(comment(), false)}
                  title={t("blog.vote.downvote")}
                  aria-label={t("blog.vote.downvote")}
                  aria-pressed={cv().vs === 1 ? "true" : "false"}
                >
                  ▼
                </button>
              </div>

              {/* A row has one form at a time: Reply toggles its own form, and
                  the other actions wait until the open form is closed. */}
              <div class="mt-1 flex flex-wrap gap-x-3">
                <Show when={props.host.signedIn()}>
                  <button
                    type="button"
                    class={`${pageStyles.link} photo-comment-action text-xs`}
                    disabled={
                      rowBusy(mode()) ||
                      (mode().kind !== "idle" && mode().kind !== "replying")
                    }
                    onClick={() => props.host.onReply(id())}
                  >
                    {t("blog.comments.reply")}
                  </button>
                </Show>
                <Show when={props.host.canModify(comment().user_id)}>
                  <button
                    type="button"
                    class={`${pageStyles.link} photo-comment-action text-xs`}
                    disabled={mode().kind !== "idle"}
                    onClick={() => props.host.onEdit(comment())}
                  >
                    {t("common.edit")}
                  </button>
                  <button
                    type="button"
                    class="photo-comment-action text-xs text-danger hover:underline"
                    disabled={mode().kind !== "idle"}
                    onClick={() => props.host.onDelete(id())}
                  >
                    {t("common.delete")}
                  </button>
                </Show>
              </div>
            </Show>

            <Show when={replying()}>
              {(form) => (
                <div class="mt-2">
                  <textarea
                    dir="auto"
                    class={`${pageStyles.textarea} min-h-20`}
                    value={form().draft}
                    maxlength={MAX_COMMENT_UNITS}
                    readonly={form().busy}
                    onInput={(e) => props.host.onDraft(id(), e.currentTarget.value)}
                    placeholder={t("blog.comments.reply_placeholder")}
                  />
                  <div class="mt-1 flex gap-2">
                    <button
                      type="button"
                      class={`${pageStyles.buttonPrimary} px-3 py-1 text-sm`}
                      disabled={form().busy || !form().draft.trim()}
                      onClick={() => props.host.onSubmit(id())}
                    >
                      {form().busy
                        ? t("blog.comments.posting")
                        : t("blog.comments.submit_reply")}
                    </button>
                    <button
                      type="button"
                      class={`${pageStyles.buttonSecondary} px-3 py-1 text-sm`}
                      disabled={form().busy}
                      onClick={() => props.host.onCancel(id())}
                    >
                      {t("common.cancel")}
                    </button>
                  </div>
                </div>
              )}
            </Show>

            <Show when={props.host.error(id())}>
              {(message) => (
                <p class="mt-1 text-sm text-danger" role="alert" dir="auto">
                  {message()}
                </p>
              )}
            </Show>

            <Show when={comment().children.length > 0}>
              <PhotographCommentThread
                nodes={comment().children}
                depth={props.depth + 1}
                host={props.host}
              />
            </Show>
          </div>
        );
      }}
    </For>
  );
}
