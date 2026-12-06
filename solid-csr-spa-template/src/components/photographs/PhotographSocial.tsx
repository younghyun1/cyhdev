// Social block for the photograph detail modal: view count, vote control,
// threaded comments, composer, and author/superuser edit/delete. Mirrors the
// blog `posts/View.tsx` visual + interaction patterns (emerald up / rose down,
// optimistic votes with rollback) against the separate photograph endpoints.
//
// The detail resource is read once per photograph (it records a view
// server-side), so comment mutations update a LOCAL comment list instead of
// refetching. A caller that already holds that response passes it in. The detail carries the first oldest-first comment page; "load
// more" appends later pages, and the whole accumulated list is threaded again
// so replies attach to parents from earlier pages. Deleted comments stay as
// tombstones so other users' replies keep their place.
//
// A failed detail read stays inside this block and offers a retry: the
// photograph, its map, and its metadata do not depend on it.

import {
  Errored,
  Loading,
  Show,
  createEffect,
  createMemo,
  createSignal,
  createStore,
  onCleanup,
  refresh,
  untrack,
} from "solid-js";
import { useNavigate } from "@solidjs/router";
import { photographyApi } from "../../services/all_api";
import { createKeyedStore } from "../../state/keyed_store";
import { isolateLtr } from "../../utils/bidi";
import { mergeCommentPages } from "../../utils/commentPages";
import { isSuperuser, user } from "../../state/auth";
import { pageStyles } from "../../styles/pageStyles";
import { t, tx } from "../../state/i18n";
import type { UiTextKey } from "../../i18n/keys";
import type {
  CommentCursorResponse,
  PhotographCommentResponse,
  ReadPhotographResponse,
} from "../../generated";
import {
  IDLE_ROW,
  type RowMode,
  deleteStarted,
  draftChanged,
  editStarted,
  replyToggled,
  rowCancelled,
  rowFailed,
  rowSubmitted,
  rowSucceeded,
} from "./commentRowMode";
import PhotographCommentThread, {
  type CommentNode,
  type CommentThreadHost,
  MAX_COMMENT_CHARS,
  MAX_COMMENT_UNITS,
} from "./PhotographCommentThread";
import { type OptimisticVote, applyVote, isRescinding } from "./photographVotes";

interface PhotographSocialProps {
  photographId: string;
  /**
   * The detail response when the caller has already fetched it, as a cold
   * deep link does to find its photograph. It is used only for the photograph
   * it describes and only when that photograph's block mounts.
   */
  detail?: ReadPhotographResponse;
}

export default function PhotographSocial(props: PhotographSocialProps) {
  // A photograph owns its drafts, optimistic votes, and pending responses.
  // Navigation disposes that state without remounting the gallery or dialog.
  return (
    <Show when={props.photographId} keyed>
      {(photographId) => (
        <PhotographSocialLoader
          photographId={photographId}
          detail={props.detail}
        />
      )}
    </Show>
  );
}

/** Reads the detail for one photograph and keeps a failed read inside this block. */
function PhotographSocialLoader(props: PhotographSocialProps) {
  // Read once per photographId (this GET increments the view count). A
  // response the caller already fetched is taken once, here, and only if it is
  // this photograph's: tracking the prop would fetch again when the caller
  // lets go of it, and another photograph's detail must never seed this one.
  const seeded = untrack(() => {
    const provided = props.detail;
    return provided?.photograph.photograph_id === props.photographId
      ? provided
      : undefined;
  });
  const detail = createMemo(async () => {
    const id = props.photographId;
    return seeded ?? (await photographyApi.getPhotographDetail(id)).data;
  });

  return (
    <Errored
      fallback={(_error, reset) => (
        <div class="flex flex-col items-start gap-2">
          <p class="text-sm text-danger" role="alert">
            {t("blog.comments.failed_load")}
          </p>
          <button
            type="button"
            class={`${pageStyles.buttonSecondary} text-sm`}
            onClick={() => {
              // Asks again, which the server counts as another view.
              void refresh(detail);
              reset();
            }}
          >
            {t("app.error.try_again")}
          </button>
        </div>
      )}
    >
      <PhotographSocialSession
        photographId={props.photographId}
        detail={detail()}
      />
    </Errored>
  );
}

interface PhotographSocialSessionProps {
  photographId: string;
  /** The loaded detail. Reading it waits for, or fails with, the request above. */
  detail: ReadPhotographResponse;
}

function PhotographSocialSession(props: PhotographSocialSessionProps) {
  const navigate = useNavigate();
  let active = true;
  onCleanup(() => {
    active = false;
  });

  // Local, mutable comment list seeded from the detail load. Comment mutations
  // edit this list directly so we never refetch (which would re-count a view).
  const [comments, setComments] = createSignal<
    ReadonlyArray<PhotographCommentResponse>
  >([]);
  const [cursor, setCursor] = createSignal<CommentCursorResponse | null>(null);
  const [loadingMore, setLoadingMore] = createSignal(false);
  const [loadMoreFailed, setLoadMoreFailed] = createSignal(false);
  createEffect(
    () => props.detail,
    (d) => {
      setComments(d.comments);
      setCursor(d.comments_next_cursor ?? null);
    },
  );

  const loadMore = async () => {
    const after = cursor();
    if (!after || loadingMore()) return;
    setLoadingMore(true);
    setLoadMoreFailed(false);
    try {
      const page = await photographyApi.listPhotographComments(
        props.photographId,
        after,
      );
      if (!active) return;
      setComments((prev) =>
        mergeCommentPages(
          [prev, page.data.comments],
          (c) => c.photograph_comment_id,
          () => undefined,
        ),
      );
      setCursor(page.data.next_cursor ?? null);
    } catch (err) {
      if (!active) return;
      console.error("Loading more comments failed:", err);
      setLoadMoreFailed(true);
    } finally {
      if (active) setLoadingMore(false);
    }
  };

  const [optimistic, setOptimistic] = createStore<{
    photo?: OptimisticVote;
    comments: Record<string, OptimisticVote>;
  }>({ comments: {} });
  const [photoVoting, setPhotoVoting] = createSignal(false);
  let photoVoteInFlight = false;
  // One vote request per comment at a time. The set is what the handler
  // checks, because a store write is readable only after the next flush; the
  // store disables the arrows. Both hold at most the loaded comments.
  const commentVotesInFlight = new Set<string>();
  const [voteBusy, setVoteBusy] = createKeyedStore<boolean>();

  const [commentValue, setCommentValue] = createSignal("");
  const [commentBusy, setCommentBusy] = createSignal(false);
  const [commentError, setCommentError] = createSignal<string | null>(null);

  // What each comment row is doing. The map is what transitions start from,
  // for the same flush reason as above; the store renders. Idle rows are not
  // kept, so both hold at most the rows with an open form or a request.
  const rowModes = new Map<string, RowMode>();
  const [shownRowModes, setShownRowMode] = createKeyedStore<RowMode>();
  const [rowErrors, setRowError] = createKeyedStore<string | null>();
  const rowMode = (id: string): RowMode => rowModes.get(id) ?? IDLE_ROW;
  /** Applies a transition's result; false when the transition did not apply. */
  const moveRow = (id: string, next: RowMode): boolean => {
    if (next === rowMode(id)) return false;
    if (next.kind === "idle") rowModes.delete(id);
    else rowModes.set(id, next);
    setShownRowMode(id, next);
    return true;
  };

  const meId = () => user()?.user_info?.user_id;
  const canModify = (authorId: string) =>
    !!meId() && (authorId === meId() || isSuperuser() === true);

  /** The message for a comment that is over the server's limit, or null. */
  const lengthProblem = (content: string, failed: UiTextKey): string | null => {
    const length = Array.from(content).length;
    return length > MAX_COMMENT_CHARS
      ? `${t(failed)} ${isolateLtr(`(${length}/${MAX_COMMENT_CHARS})`)}`
      : null;
  };

  const commentTree = createMemo<CommentNode[]>(() => {
    const list = comments();
    const map = new Map<string, CommentNode>();
    for (const c of list)
      map.set(c.photograph_comment_id, { ...c, children: [] });
    const roots: CommentNode[] = [];
    for (const c of list) {
      const node = map.get(c.photograph_comment_id)!;
      const parentId = c.parent_photograph_comment_id;
      if (parentId && map.has(parentId)) {
        map.get(parentId)!.children.push(node);
      } else {
        roots.push(node);
      }
    }
    const netScore = (n: CommentNode) =>
      n.photograph_comment_total_upvotes - n.photograph_comment_total_downvotes;
    const sortNodes = (nodes: CommentNode[]) => {
      nodes.sort((a, b) => netScore(b) - netScore(a));
      for (const n of nodes) sortNodes(n.children);
    };
    sortNodes(roots);
    return roots;
  });

  // --- Voting (optimistic, with rollback) ---
  const photoVote = createMemo<OptimisticVote>(() => {
    if (optimistic.photo) return optimistic.photo;
    const d = props.detail;
    return {
      up: d.photograph.photograph_total_upvotes,
      down: d.photograph.photograph_total_downvotes,
      vs: d.vote_state,
    };
  });

  const commentVote = (c: PhotographCommentResponse): OptimisticVote =>
    optimistic.comments[c.photograph_comment_id] ?? {
      up: c.photograph_comment_total_upvotes,
      down: c.photograph_comment_total_downvotes,
      vs: c.vote_state,
    };

  const votePhoto = async (isUpvote: boolean) => {
    if (photoVoteInFlight) return;
    if (!meId()) {
      navigate("/login");
      return;
    }
    const current = photoVote();
    const rescinding = isRescinding(current, isUpvote);
    const next = applyVote(current, isUpvote);
    photoVoteInFlight = true;
    setPhotoVoting(true);
    setOptimistic((s) => {
      s.photo = next;
    });
    try {
      if (rescinding) {
        await photographyApi.rescindPhotographVote(props.photographId);
      } else {
        await photographyApi.votePhotograph(
          { is_upvote: isUpvote },
          props.photographId,
        );
      }
    } catch (err) {
      if (!active) return;
      console.error("Photo vote failed:", err);
      setOptimistic((s) => {
        s.photo = current;
      });
    } finally {
      photoVoteInFlight = false;
      if (active) setPhotoVoting(false);
    }
  };

  // A second press waits for the first: two requests computed from the same
  // optimistic value could land out of order, and a failed first one would
  // roll back over the second.
  const voteComment = async (
    comment: PhotographCommentResponse,
    isUpvote: boolean,
  ) => {
    const id = comment.photograph_comment_id;
    if (commentVotesInFlight.has(id)) return;
    if (!meId()) {
      navigate("/login");
      return;
    }
    const current = commentVote(comment);
    const rescinding = isRescinding(current, isUpvote);
    const next = applyVote(current, isUpvote);
    commentVotesInFlight.add(id);
    setVoteBusy(id, true);
    setOptimistic((s) => {
      s.comments[id] = next;
    });
    try {
      if (rescinding) {
        await photographyApi.rescindPhotographCommentVote(
          props.photographId,
          id,
        );
      } else {
        await photographyApi.votePhotographComment(
          { is_upvote: isUpvote },
          props.photographId,
          id,
        );
      }
    } catch (err) {
      if (!active) return;
      console.error("Comment vote failed:", err);
      setOptimistic((s) => {
        s.comments[id] = current;
      });
    } finally {
      commentVotesInFlight.delete(id);
      if (active) setVoteBusy(id, false);
    }
  };

  // --- Comment mutations (local list updates, no refetch) ---
  const submitTopComment = async (e: Event) => {
    e.preventDefault();
    const content = commentValue().trim();
    if (!content || commentBusy()) return;
    const problem = lengthProblem(content, "blog.comments.failed_submit");
    setCommentError(problem);
    if (problem !== null) return;
    setCommentBusy(true);
    try {
      const created = await photographyApi.submitPhotographComment(
        { parent_comment_id: null, comment_content: content },
        props.photographId,
      );
      if (!active) return;
      setComments((prev) => [...prev, created.data]);
      setCommentValue("");
    } catch (err) {
      if (!active) return;
      console.error("Comment failed:", err);
      setCommentError(t("blog.comments.failed_submit"));
    } finally {
      if (active) setCommentBusy(false);
    }
  };

  /** Submits the row's open form: a reply under the comment, or its edited text. */
  const submitRow = async (commentId: string) => {
    const open = rowMode(commentId);
    if (open.kind !== "replying" && open.kind !== "editing") return;
    const replying = open.kind === "replying";
    const failed: UiTextKey = replying
      ? "blog.comments.failed_reply"
      : "blog.comments.failed_update";
    const content = open.draft.trim();
    const problem = lengthProblem(content, failed);
    if (problem !== null) {
      setRowError(commentId, problem);
      return;
    }
    if (!moveRow(commentId, rowSubmitted(open))) return;
    setRowError(commentId, null);
    try {
      if (replying) {
        const created = await photographyApi.submitPhotographComment(
          { parent_comment_id: commentId, comment_content: content },
          props.photographId,
        );
        if (!active) return;
        setComments((prev) => [...prev, created.data]);
      } else {
        const updated = await photographyApi.updatePhotographComment(
          { comment_content: content },
          props.photographId,
          commentId,
        );
        if (!active) return;
        setComments((prev) =>
          prev.map((c) =>
            c.photograph_comment_id === commentId ? updated.data : c,
          ),
        );
      }
      moveRow(commentId, rowSucceeded(rowMode(commentId)));
    } catch (err) {
      if (!active) return;
      console.error(replying ? "Reply failed:" : "Edit failed:", err);
      moveRow(commentId, rowFailed(rowMode(commentId)));
      setRowError(commentId, t(failed));
    }
  };

  // The server replaces a deleted comment with a tombstone; mirror it locally
  // so replies stay attached without refetching.
  const markDeleted = (
    list: ReadonlyArray<PhotographCommentResponse>,
    commentId: string,
  ): ReadonlyArray<PhotographCommentResponse> =>
    list.map((c) =>
      c.photograph_comment_id === commentId
        ? {
            ...c,
            photograph_comment_content: "",
            photograph_comment_deleted_at: new Date().toISOString(),
          }
        : c,
    );

  const removeComment = async (commentId: string) => {
    if (rowMode(commentId).kind !== "idle") return;
    if (!confirm(t("blog.comments.delete_confirm"))) return;
    if (!moveRow(commentId, deleteStarted(rowMode(commentId)))) return;
    setRowError(commentId, null);
    try {
      await photographyApi.deletePhotographComment(
        props.photographId,
        commentId,
      );
      if (!active) return;
      setComments((prev) => markDeleted(prev, commentId));
      moveRow(commentId, rowSucceeded(rowMode(commentId)));
    } catch (err) {
      if (!active) return;
      console.error("Delete comment failed:", err);
      moveRow(commentId, rowFailed(rowMode(commentId)));
      setRowError(
        commentId,
        tx("blog.comments.delete_failed", {
          error: err instanceof Error ? err.message : String(err),
        }),
      );
    }
  };

  const threadHost: CommentThreadHost = {
    signedIn: () => !!meId(),
    canModify,
    vote: commentVote,
    voteBusy: (id) => voteBusy[id] === true,
    mode: (id) => shownRowModes[id] ?? IDLE_ROW,
    error: (id) => rowErrors[id] ?? null,
    onVote: (comment, isUpvote) => void voteComment(comment, isUpvote),
    onReply: (id) => {
      if (moveRow(id, replyToggled(rowMode(id)))) setRowError(id, null);
    },
    onEdit: (comment) => {
      const id = comment.photograph_comment_id;
      if (
        moveRow(id, editStarted(rowMode(id), comment.photograph_comment_content))
      ) {
        setRowError(id, null);
      }
    },
    onDraft: (id, draft) => {
      moveRow(id, draftChanged(rowMode(id), draft));
    },
    onCancel: (id) => {
      if (moveRow(id, rowCancelled(rowMode(id)))) setRowError(id, null);
    },
    onSubmit: (id) => void submitRow(id),
    onDelete: (id) => void removeComment(id),
  };

  return (
    <div class="flex flex-col gap-4">
      <Loading>
        {/* Views + photograph vote */}
        <div class="flex items-center gap-4">
          <div class="flex items-center gap-2">
            <button
              class={[
                "text-2xl transition",
                photoVote().vs === 0
                  ? "text-ok font-bold"
                  : "text-ink-muted hover:text-ok",
              ]}
              onClick={() => votePhoto(true)}
              disabled={photoVoting()}
              aria-label={t("blog.vote.upvote")}
              aria-pressed={photoVote().vs === 0 ? "true" : "false"}
            >
              ▲
            </button>
            <span class="text-sm font-semibold text-ink">
              {photoVote().up - photoVote().down}
            </span>
            <button
              class={[
                "text-2xl transition",
                photoVote().vs === 1
                  ? "text-danger font-bold"
                  : "text-ink-muted hover:text-danger",
              ]}
              onClick={() => votePhoto(false)}
              disabled={photoVoting()}
              aria-label={t("blog.vote.downvote")}
              aria-pressed={photoVote().vs === 1 ? "true" : "false"}
            >
              ▼
            </button>
          </div>
          <span class="text-sm text-ink-muted">
            {props.detail.photograph.photograph_view_count} {t("common.views")}
          </span>
        </div>

        {/* Comment composer */}
        <Show when={meId()}>
          <form onSubmit={submitTopComment} class="flex flex-col gap-2">
            <h3 class="text-sm font-bold text-ink-muted uppercase tracking-wide">
              {t("blog.comments.add")}
            </h3>
            <textarea
              dir="auto"
              class={pageStyles.textarea}
              value={commentValue()}
              maxlength={MAX_COMMENT_UNITS}
              // Read-only while posting, as the row forms are: the draft is
              // cleared when the post lands, which would take text typed meanwhile.
              readonly={commentBusy()}
              onInput={(e) => setCommentValue(e.currentTarget.value)}
              placeholder={t("blog.comments.placeholder")}
            />
            <Show when={commentError()}>
              {(message) => (
                <p class="text-sm text-danger" role="alert" dir="auto">
                  {message()}
                </p>
              )}
            </Show>
            <button
              class={`${pageStyles.buttonPrimary} self-end`}
              type="submit"
              disabled={commentBusy() || !commentValue().trim()}
            >
              {commentBusy()
                ? t("blog.comments.posting")
                : t("blog.comments.post")}
            </button>
          </form>
        </Show>

        {/* Comment list */}
        <div>
          <Show
            when={commentTree().length > 0}
            fallback={
              <p class="text-sm text-ink-muted">
                {t("photos.no_comments")}
              </p>
            }
          >
            <PhotographCommentThread
              nodes={commentTree()}
              depth={0}
              host={threadHost}
            />
          </Show>
          <Show when={cursor()}>
            <button
              type="button"
              class={`${pageStyles.buttonSecondary} mt-3 text-sm`}
              disabled={loadingMore()}
              onClick={loadMore}
            >
              {loadingMore() ? t("common.loading") : t("blog.comments.load_more")}
            </button>
          </Show>
          <Show when={loadMoreFailed()}>
            <p class="mt-2 text-sm text-danger">
              {t("blog.comments.failed_load")}
            </p>
          </Show>
        </div>
      </Loading>
    </div>
  );
}
