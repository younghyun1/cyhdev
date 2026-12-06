import {
  Show,
  createSignal,
  For,
  createMemo,
  createEffect,
  createStore,
  isPending,
} from "solid-js";
import { createKeyedStore } from "../../state/keyed_store";
import { mergeCommentPages } from "../../utils/commentPages";
import { useParams, useNavigate } from "@solidjs/router";
import { blogApi } from "../../services/all_api";
import type {
  CommentCursorResponse,
  CommentResponse,
  VoteState,
} from "../../generated";
import { isAuthenticated, user } from "../../state/auth";
import { pageStyles } from "../../styles/pageStyles";
import "../../styles/blog.css";
import { UserBadge } from "../../components/UserBadge";
import { locale, t, tx } from "../../state/i18n";
import {
  estimateReadingMinutes,
  outlineHeadings,
  type OutlineEntry,
} from "../../utils/readingTime";
import DOMPurify from "dompurify";
import hljs from "highlight.js/lib/core";
import rust from "highlight.js/lib/languages/rust";
import sql from "highlight.js/lib/languages/sql";
import typescript from "highlight.js/lib/languages/typescript";
import toml from "highlight.js/lib/languages/ini";
import html from "highlight.js/lib/languages/xml";
import css from "highlight.js/lib/languages/css";
import dockerfile from "highlight.js/lib/languages/dockerfile";
// Code-block colors come from the site theme (src/styles/code.css),
// imported globally via index.css.

hljs.registerLanguage("rust", rust);
hljs.registerLanguage("sql", sql);
hljs.registerLanguage("typescript", typescript);
hljs.registerLanguage("ts", typescript);
hljs.registerLanguage("toml", toml);
hljs.registerLanguage("html", html);
hljs.registerLanguage("css", css);
hljs.registerLanguage("dockerfile", dockerfile);

const markdownContentFromMetadata = (metadata: unknown): string => {
  if (
    typeof metadata !== "object" ||
    metadata === null ||
    !("markdown_content" in metadata)
  ) {
    return "";
  }
  const markdownContent = metadata.markdown_content;
  return typeof markdownContent === "string" ? markdownContent.trim() : "";
};

/** Letters of Arabic, Hebrew, Syriac, Thaana, N'Ko, and their presentation forms. */
const RTL_LETTER = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc]/;
const ANY_LETTER = /\p{L}/u;

/**
 * Direction of a block's own text by its first letter, as `dir="auto"` would
 * decide it. Containers cannot use `auto` once their children carry their own
 * direction, because the browser then skips those children and finds no text.
 */
function firstLetterDirection(text: string): "rtl" | "ltr" | null {
  for (const ch of text) {
    if (!ANY_LETTER.test(ch)) continue;
    return RTL_LETTER.test(ch) ? "rtl" : "ltr";
  }
  return null;
}

/**
 * Gives every block of a rendered post the direction of its own text, so an
 * English paragraph in an Arabic post and the reverse both read correctly.
 * Blocks that hold only inline text use `auto`; those that hold other blocks,
 * such as lists, items with paragraphs, tables, and quotes, take an explicit
 * direction from their first letter. Code is left to prose.css, which keeps it
 * left to right.
 */
function applyBlockDirections(root: HTMLElement): void {
  root
    .querySelectorAll("p, h1, h2, h3, h4, h5, h6, dt, dd, figcaption")
    .forEach((block) => block.setAttribute("dir", "auto"));
  root
    .querySelectorAll("ul, ol, li, table, th, td, blockquote, dl")
    .forEach((container) => {
      const direction = firstLetterDirection(container.textContent ?? "");
      if (direction) container.setAttribute("dir", direction);
    });
}

/**
 * One mount per post. The router keeps this route's component when only the
 * post parameter changes (a link from one post to another, Back and Forward),
 * so the view is keyed on the parameter: votes, drafts, and comments written
 * on one post are disposed with it and can neither show under the next post
 * nor be sent to it.
 */
export default function PostViewPage() {
  const params = useParams();
  return (
    <Show when={params.post_id} keyed>
      {(postKey) => <PostView postKey={postKey} />}
    </Show>
  );
}

function PostView(props: { readonly postKey: string }) {
  const navigate = useNavigate();
  // Route param: either a slug or a UUID. Used only to fetch the post; the
  // read endpoint resolves both. Do not use this for mutations. It is fixed
  // for this mount; reading the live route parameter here would fetch the
  // next post from the view that is about to be disposed.
  const routeKey = () => props.postKey;
  // Canonical post UUID, resolved from the loaded post. All mutations (votes,
  // comments, delete) must use this: the comment/vote/delete endpoints parse
  // post_id strictly as a UUID and reject slugs. Falls back to the route key
  // before the post loads, but mutation UI is only reachable after load.
  const postId = () => postResource()?.post.post_id ?? props.postKey;
  const [postLoadError, setPostLoadError] = createSignal<string | null>(null);
  const [commentValue, setCommentValue] = createSignal("");
  const [commentLoading, setCommentLoading] = createSignal(false);
  const [commentError, setCommentError] = createSignal<string | null>(null);
  const [commentSort, setCommentSort] = createSignal<
    "best" | "top" | "new" | "old"
  >("best");

  type PostViewData = NonNullable<
    Awaited<ReturnType<typeof blogApi.readPost>>["data"]
  >;

  // Async fetch resolves to a discriminated result; side effects (error signal,
  // 404 redirect) live in the seeding effect below, not in the computation.
  const postLoad = createMemo(async () => {
    const pid = routeKey();
    if (!pid) return { ok: true as const, data: null };
    try {
      const res = await blogApi.readPost(pid);
      return {
        ok: true as const,
        data: (res?.data ?? null) as PostViewData | null,
      };
    } catch (err: unknown) {
      const status =
        typeof err === "object" &&
        err !== null &&
        "status" in err &&
        typeof (err as { status?: unknown }).status === "number"
          ? (err as { status: number }).status
          : undefined;
      const message =
        err instanceof Error ? err.message : t("blog.post.failed_load");
      return { ok: false as const, status, message };
    }
  });
  const postLoading = () => isPending(() => postLoad());

  const [postResource, setPostResource] = createSignal<PostViewData | null>(
    null,
  );
  // Comments after the first page, appended oldest first, and the cursor for
  // the next page. The detail response carries the first page and cursor.
  const [laterComments, setLaterComments] = createSignal<
    ReadonlyArray<CommentResponse>
  >([]);
  const [commentsCursor, setCommentsCursor] =
    createSignal<CommentCursorResponse | null>(null);
  const [loadingMoreComments, setLoadingMoreComments] = createSignal(false);
  const [loadMoreError, setLoadMoreError] = createSignal<string | null>(null);
  createEffect(
    () => postLoad(),
    (result) => {
      if (result.ok) {
        setPostLoadError(null);
        setPostResource(result.data);
        setLaterComments([]);
        setCommentsCursor(result.data?.comments_next_cursor ?? null);
        return;
      }
      if (result.status === 400 || result.status === 404) {
        navigate("/under-construction", { replace: true });
        setPostResource(null);
        return;
      }
      setPostLoadError(result.message || t("blog.post.failed_load"));
      setPostResource(null);
    },
  );

  // Store for optimistic vote states (Post + Comments)
  const [optimisticVotes, setOptimisticVotes] = createStore<{
    post?: {
      total_upvotes: number;
      total_downvotes: number;
      vote_state: VoteState;
    };
    comments: Record<
      string,
      {
        total_upvotes: number;
        total_downvotes: number;
        vote_state: VoteState;
      }
    >;
  }>({ comments: {} });

  // Comments created in this view, and server responses for comments edited
  // or deleted here. Local updates avoid refetching the post, which would
  // count another view and drop the comment pages already loaded.
  const [localComments, setLocalComments] =
    createKeyedStore<CommentResponse>();
  const [commentOverrides, setCommentOverrides] =
    createKeyedStore<CommentResponse>();

  const loadedComments = createMemo<ReadonlyArray<CommentResponse>>(() =>
    mergeCommentPages(
      [postResource()?.comments ?? [], laterComments()],
      (comment) => comment.comment_id,
      (id) => commentOverrides[id],
    ),
  );

  // A comment created here can also arrive in a later page, so an edit or
  // deletion updates both the local copy and the fetched one.
  const replaceComment = (comment: CommentResponse) => {
    setCommentOverrides(comment.comment_id, comment);
    if (localComments[comment.comment_id]) {
      setLocalComments(comment.comment_id, comment);
    }
  };

  const loadMoreComments = async () => {
    const cursor = commentsCursor();
    const id = postResource()?.post.post_id;
    if (!cursor || !id || loadingMoreComments()) return;
    setLoadingMoreComments(true);
    setLoadMoreError(null);
    try {
      const res = await blogApi.listPostComments(id, cursor);
      setLaterComments((previous) => [...previous, ...res.data.comments]);
      setCommentsCursor(res.data.next_cursor ?? null);
    } catch {
      setLoadMoreError(t("blog.comments.failed_load"));
    } finally {
      setLoadingMoreComments(false);
    }
  };

  // Per-comment reply state
  const [replyOpen, setReplyOpen] = createKeyedStore<boolean>();
  const [replyText, setReplyText] = createKeyedStore<string>();
  const [replyLoading, setReplyLoading] = createKeyedStore<boolean>();
  const [replyError, setReplyError] = createKeyedStore<string | null>();

  const [editOpen, setEditOpen] = createKeyedStore<boolean>();
  const [editText, setEditText] = createKeyedStore<string>();
  const [editLoading, setEditLoading] = createKeyedStore<boolean>();
  const [editError, setEditError] = createKeyedStore<string | null>();

  const handleDeletePost = async () => {
    if (!confirm(t("blog.delete_post_confirm"))) return;
    try {
      await blogApi.deletePost(postId()!);
      navigate("/blog");
    } catch (e) {
      alert(tx("blog.delete_post_failed", { error: String(e) }));
    }
  };

  const handleDeleteComment = async (comment: CommentResponse) => {
    if (!confirm(t("blog.comments.delete_confirm"))) return;
    try {
      await blogApi.deleteComment(postId()!, comment.comment_id);
      // The server keeps a tombstone so replies stay attached; mirror it.
      const tombstone: CommentResponse = {
        ...comment,
        comment_content: "",
        comment_deleted_at: new Date().toISOString(),
      };
      replaceComment(tombstone);
    } catch (e) {
      alert(tx("blog.comments.delete_failed", { error: String(e) }));
    }
  };

  const handleVote = async (
    type: "post" | "comment",
    isUpvote: boolean,
    ids: { postId: string | undefined; commentId?: string },
  ) => {
    if (!ids.postId) return;
    const originalPostState = postResource()?.post;
    const originalCommentState =
      type === "comment" && ids.commentId
        ? (loadedComments().find((c) => c.comment_id === ids.commentId) ??
          localComments[ids.commentId])
        : undefined;

    if (type === "post" && !originalPostState) return;
    if (type === "comment" && !originalCommentState) return;

    // Determine current state from optimistic store or initial data
    const currentState =
      type === "post"
        ? (optimisticVotes.post?.vote_state ?? postResource()?.vote_state)
        : (optimisticVotes.comments[ids.commentId!]?.vote_state ??
          originalCommentState?.vote_state);

    const currentUpvotes =
      (type === "post"
        ? (optimisticVotes.post?.total_upvotes ??
          originalPostState?.total_upvotes)
        : (optimisticVotes.comments[ids.commentId!]?.total_upvotes ??
          originalCommentState?.total_upvotes)) || 0;
    const currentDownvotes =
      (type === "post"
        ? (optimisticVotes.post?.total_downvotes ??
          originalPostState?.total_downvotes)
        : (optimisticVotes.comments[ids.commentId!]?.total_downvotes ??
          originalCommentState?.total_downvotes)) || 0;

    const isRescinding =
      (isUpvote && currentState === 0) || (!isUpvote && currentState === 1);

    // --- Optimistic Update ---
    let newVoteState: VoteState = isUpvote ? 0 : 1;
    let newUpvotes = currentUpvotes;
    let newDownvotes = currentDownvotes;

    if (isRescinding) {
      newVoteState = 2; // DidNotVote
      if (isUpvote) newUpvotes--;
      else newDownvotes--;
    } else {
      if (currentState === 0) newUpvotes--; // changing from upvote
      if (currentState === 1) newDownvotes--; // changing from downvote
      if (isUpvote) newUpvotes++;
      else newDownvotes++;
    }

    const optimisticUpdate = {
      total_upvotes: newUpvotes,
      total_downvotes: newDownvotes,
      vote_state: newVoteState,
    };
    if (type === "post") {
      setOptimisticVotes((s) => {
        s.post = optimisticUpdate;
      });
    } else {
      const commentId = ids.commentId!;
      setOptimisticVotes((s) => {
        s.comments[commentId] = optimisticUpdate;
      });
    }

    // --- API Call ---
    try {
      if (isRescinding) {
        if (type === "post") await blogApi.rescindPostVote(ids.postId);
        else await blogApi.rescindCommentVote(ids.postId, ids.commentId!);
      } else {
        if (type === "post")
          await blogApi.votePost({ is_upvote: isUpvote }, ids.postId);
        else
          await blogApi.voteComment(
            { is_upvote: isUpvote },
            ids.postId,
            ids.commentId!,
          );
      }
      // Success! The optimistic update is already showing.
      // refetch(); // <-- REMOVED for smoother UX
    } catch (error) {
      console.error("Vote failed:", error);
      // Roll back optimistic update instead of refetching entire post
      const rollback = {
        total_upvotes: currentUpvotes,
        total_downvotes: currentDownvotes,
        vote_state: currentState as VoteState,
      };
      if (type === "post") {
        setOptimisticVotes((s) => {
          s.post = rollback;
        });
      } else if (ids.commentId) {
        const commentId = ids.commentId;
        setOptimisticVotes((s) => {
          s.comments[commentId] = rollback;
        });
      }
    }
  };

  const handleSubmitComment = async (e: Event) => {
    e.preventDefault();
    setCommentLoading(true);
    setCommentError(null);
    try {
      const res = await blogApi.submitComment(
        {
          is_guest: !isAuthenticated(),
          guest_id: null,
          guest_password: null,
          parent_comment_id: null,
          comment_content: commentValue(),
        },
        postId()!,
      );
      if (res?.data) {
        setLocalComments(res.data.comment_id, res.data);
      }
      setCommentValue("");
    } catch (err: unknown) {
      setCommentError(
        err instanceof Error ? err.message : t("blog.comments.failed_submit"),
      );
    } finally {
      setCommentLoading(false);
    }
  };

  // Reply handlers
  const toggleReply = (commentId: string) => {
    const current = !!replyOpen[commentId];
    setReplyOpen(commentId, !current);
    if (!current) {
      setReplyText(commentId, "");
      setReplyError(commentId, null);
    }
  };
  const handleSubmitReply = async (parentCommentId: string) => {
    const content = (replyText[parentCommentId] ?? "").trim();
    if (!content) return;
    setReplyLoading(parentCommentId, true);
    setReplyError(parentCommentId, null);
    try {
      const res = await blogApi.submitComment(
        {
          is_guest: !isAuthenticated(),
          guest_id: null,
          guest_password: null,
          parent_comment_id: parentCommentId,
          comment_content: content,
        },
        postId()!,
      );
      // Optimistically add the new reply locally so it appears immediately
      if (res?.data) {
        const newComment = res.data;
        setLocalComments(newComment.comment_id, newComment);
      }
      setReplyText(parentCommentId, "");
      setReplyOpen(parentCommentId, false);
      // No immediate refetch; the local comment will reconcile on future refetch
    } catch (err: unknown) {
      setReplyError(
        parentCommentId,
        err instanceof Error ? err.message : t("blog.comments.failed_reply"),
      );
    } finally {
      setReplyLoading(parentCommentId, false);
    }
  };

  const toggleEdit = (comment: {
    comment_id: string;
    comment_content: string;
  }) => {
    const current = !!editOpen[comment.comment_id];
    if (current) {
      setEditOpen(comment.comment_id, false);
      setEditText(comment.comment_id, "");
      setEditError(comment.comment_id, null);
    } else {
      setEditOpen(comment.comment_id, true);
      setEditText(comment.comment_id, comment.comment_content);
      setReplyOpen(comment.comment_id, false);
    }
  };

  const handleUpdateComment = async (commentId: string) => {
    const content = (editText[commentId] ?? "").trim();
    if (!content) return;
    setEditLoading(commentId, true);
    setEditError(commentId, null);
    try {
      const res = await blogApi.updateComment(
        { comment_content: content },
        postId()!,
        commentId,
      );
      if (res?.data) {
        replaceComment(res.data);
      }
      setEditOpen(commentId, false);
    } catch (err: unknown) {
      setEditError(
        commentId,
        err instanceof Error ? err.message : t("blog.comments.failed_update"),
      );
    } finally {
      setEditLoading(commentId, false);
    }
  };

  type CommentTreeNode = CommentResponse & { children: CommentTreeNode[] };

  function buildCommentTree(
    flatComments: ReadonlyArray<CommentResponse>,
  ): CommentTreeNode[] {
    const commentsById: Record<string, CommentTreeNode> = {};
    const roots: CommentTreeNode[] = [];

    // Merge locally added comments (optimistic replies) without changing existing order
    const flat = [...flatComments];
    for (const id in localComments) {
      const local = localComments[id];
      if (local && !flat.find((c) => c.comment_id === id)) {
        flat.push(local);
      }
    }

    for (const c of flat) {
      commentsById[c.comment_id] = { ...c, children: [] };
    }
    for (const c of flat) {
      const parent = c.parent_comment_id
        ? commentsById[c.parent_comment_id]
        : undefined;
      const self = commentsById[c.comment_id]!;
      if (parent) {
        parent.children.push(self);
      } else {
        roots.push(self);
      }
    }
    return roots;
  }

  function getBaseCommentState(c: CommentTreeNode) {
    return {
      up: c.total_upvotes,
      down: c.total_downvotes,
      createdAt: new Date(c.comment_created_at).getTime(),
    };
  }
  function compareComments(a: CommentTreeNode, b: CommentTreeNode) {
    const sort = commentSort();
    const A = getBaseCommentState(a);
    const B = getBaseCommentState(b);
    switch (sort) {
      case "best": {
        const sa = A.up - A.down;
        const sb = B.up - B.down;
        if (sb !== sa) return sb - sa;
        return B.createdAt - A.createdAt;
      }
      case "top": {
        if (B.up !== A.up) return B.up - A.up;
        return B.createdAt - A.createdAt;
      }
      case "new":
        return B.createdAt - A.createdAt;
      case "old":
        return A.createdAt - B.createdAt;
      default:
        return 0;
    }
  }
  function sortCommentsTree(nodes: CommentTreeNode[]): CommentTreeNode[] {
    const copy = nodes.map((n) => ({
      ...n,
      children:
        n.children && n.children.length > 0 ? sortCommentsTree(n.children) : [],
    }));
    copy.sort(compareComments);
    return copy;
  }
  function renderComments(comments: CommentTreeNode[], depth = 0) {
    // Keyed by comment_id so a sort change reorders existing DOM nodes instead of
    // tearing the whole tree down and rebuilding it.
    return (
      <For each={comments} keyed={(c) => c.comment_id}>
        {(comment) => {
          const voteState = () =>
            optimisticVotes.comments[comment().comment_id]?.vote_state ??
            comment().vote_state;
          const upvotes = () =>
            optimisticVotes.comments[comment().comment_id]?.total_upvotes ??
            comment().total_upvotes;
          const downvotes = () =>
            optimisticVotes.comments[comment().comment_id]?.total_downvotes ??
            comment().total_downvotes;
          // Tombstones keep their place and replies but take no interaction.
          const deleted = () => Boolean(comment().comment_deleted_at);

          return (
            <div
              class="threaded-comment mt-2 ps-3 md:ps-4 border-s border-line"
              style={{
                "--comment-depth": depth,
                "--mobile-comment-indent":
                  depth > 0 && depth <= 3 ? "0.75rem" : "0px",
              }}
            >
              <div class="mb-1.5 flex flex-wrap items-center gap-2 text-xs text-ink-muted">
                <UserBadge
                  userName={comment().user_name ?? t("common.unknown")}
                  profilePictureUrl={comment().user_profile_picture_url}
                  countryFlag={comment().user_country_flag}
                  size="sm"
                />
                <span class="ms-3 text-xs">
                  {new Date(comment().comment_created_at).toLocaleString(locale())}
                </span>
              </div>
              <Show when={deleted()}>
                <div class="text-ink-muted italic">
                  {t("blog.comments.deleted")}
                </div>
              </Show>
              <Show
                when={!deleted() && editOpen[comment().comment_id]}
                fallback={
                  <Show when={!deleted()}>
                    <div class="text-ink whitespace-pre-wrap" dir="auto">
                      {comment().comment_content}
                    </div>
                  </Show>
                }
              >
                <div class="mt-2">
                  <textarea
                    class={`${pageStyles.textarea} min-h-20`}
                    dir="auto"
                    value={editText[comment().comment_id] ?? ""}
                    onInput={(e) =>
                      setEditText(comment().comment_id, e.currentTarget.value)
                    }
                  />
                  <Show when={editError[comment().comment_id]}>
                    <div class="text-sm text-danger">
                      {editError[comment().comment_id]}
                    </div>
                  </Show>
                  <div class="mt-2 flex items-center gap-2">
                    <button
                      class={`${pageStyles.buttonPrimary} px-3 py-1 text-sm`}
                      disabled={
                        editLoading[comment().comment_id] ||
                        !(editText[comment().comment_id] ?? "").trim()
                      }
                      onClick={() => handleUpdateComment(comment().comment_id)}
                    >
                      {editLoading[comment().comment_id]
                        ? t("common.saving")
                        : t("common.save")}
                    </button>
                    <button
                      type="button"
                      class={`${pageStyles.buttonSecondary} px-3 py-1 text-sm`}
                      onClick={() => toggleEdit(comment())}
                    >
                      {t("common.cancel")}
                    </button>
                  </div>
                </div>
              </Show>
              <Show when={!deleted()}>
                <div class="flex items-center gap-2 mt-2 mb-1">
                  <button
                    class={[
                      "text-lg px-1",
                      voteState() === 0
                        ? "text-ok font-bold"
                        : "text-ink-muted hover:text-ok",
                    ]}
                    onClick={() =>
                      handleVote("comment", true, {
                        postId: postId(),
                        commentId: comment().comment_id,
                      })
                    }
                    title={t("blog.vote.upvote")}
                  >
                    ▲
                  </button>

                  <span class="text-xs font-semibold tabular-nums text-ink">
                    {upvotes() - downvotes()}
                  </span>

                  <button
                    class={[
                      "text-lg px-1",
                      voteState() === 1
                        ? "text-danger font-bold"
                        : "text-ink-muted hover:text-danger",
                    ]}
                    onClick={() =>
                      handleVote("comment", false, {
                        postId: postId(),
                        commentId: comment().comment_id,
                      })
                    }
                    title={t("blog.vote.downvote")}
                  >
                    ▼
                  </button>
                </div>
                <div class="mt-1 flex gap-3">
                  <button
                    class={`${pageStyles.link} blog-comment-action text-xs`}
                    onClick={() => toggleReply(comment().comment_id)}
                  >
                    {t("blog.comments.reply")}
                  </button>
                  <Show
                    when={
                      user()?.user_info?.user_id &&
                      (comment().user_id === user()?.user_info?.user_id ||
                        postResource()?.post?.user_id ===
                          user()?.user_info?.user_id)
                    }
                  >
                    <button
                      class={`${pageStyles.link} blog-comment-action text-xs`}
                      onClick={() => toggleEdit(comment())}
                    >
                      {t("common.edit")}
                    </button>
                    <button
                      class="blog-comment-action text-xs text-danger hover:underline"
                      onClick={() => handleDeleteComment(comment())}
                    >
                      {t("common.delete")}
                    </button>
                  </Show>
                </div>
              </Show>
              <Show when={replyOpen[comment().comment_id]}>
                <div class="mt-2">
                  <textarea
                    class={`${pageStyles.textarea} min-h-20`}
                    dir="auto"
                    value={replyText[comment().comment_id] ?? ""}
                    onInput={(e) =>
                      setReplyText(comment().comment_id, e.currentTarget.value)
                    }
                    placeholder={t("blog.comments.reply_placeholder")}
                  />
                  <Show when={replyError[comment().comment_id]}>
                    <div class="text-sm text-danger">
                      {replyError[comment().comment_id]}
                    </div>
                  </Show>
                  <div class="mt-2 flex items-center gap-2">
                    <button
                      class={`${pageStyles.buttonPrimary} px-3 py-1 text-sm`}
                      disabled={
                        replyLoading[comment().comment_id] ||
                        !(replyText[comment().comment_id] ?? "").trim()
                      }
                      onClick={() => handleSubmitReply(comment().comment_id)}
                    >
                      {replyLoading[comment().comment_id]
                        ? t("blog.comments.posting")
                        : t("blog.comments.submit_reply")}
                    </button>
                    <button
                      type="button"
                      class={`${pageStyles.buttonSecondary} px-3 py-1 text-sm`}
                      onClick={() => {
                        setReplyOpen(comment().comment_id, false);
                        setReplyText(comment().comment_id, "");
                        setReplyError(comment().comment_id, null);
                      }}
                    >
                      {t("common.cancel")}
                    </button>
                  </div>
                </div>
              </Show>
              {comment().children.length > 0 &&
                renderComments(comment().children, depth + 1)}
            </div>
          );
        }}
      </For>
    );
  }

  return (
    <main class={pageStyles.page}>
      <div class="reading-progress" aria-hidden="true" />
      <div class={`${pageStyles.pageInner} blog-post-layout max-w-5xl flex flex-row gap-8`}>
        <div class="flex-1">
          <Show when={postLoading()}>
            <div class={pageStyles.muted}>{t("blog.loading_posts")}</div>
          </Show>
          <Show when={postLoadError()}>
            <div class={pageStyles.alertError}>
              {t("blog.post.failed_load")}
              <div class="mt-2 text-sm opacity-90">{postLoadError()}</div>
              <div class="mt-3">
                <button
                  class={pageStyles.buttonSecondary}
                  onClick={() => navigate("/blog", { replace: true })}
                >
                  {t("user.back_to_blog")}
                </button>
              </div>
            </div>
          </Show>
          <Show when={postResource()}>
            {(data) => {
              const postVoteState = () =>
                optimisticVotes.post?.vote_state ?? data().vote_state;
              const postUpvotes = () =>
                optimisticVotes.post?.total_upvotes ??
                data().post.total_upvotes;
              const postDownvotes = () =>
                optimisticVotes.post?.total_downvotes ??
                data().post.total_downvotes;
              // Build the tree only when comments/local replies change; re-sort
              // separately when the sort order changes, so toggling sort does not
              // rebuild the whole tree.
              const commentTree = createMemo(() =>
                buildCommentTree(loadedComments()),
              );
              const sortedComments = createMemo(() =>
                sortCommentsTree(commentTree()),
              );
              const renderedPostHtml = createMemo(() => {
                const content = (data().post.post_content ?? "").trim();
                return content
                  ? DOMPurify.sanitize(content, {
                      USE_PROFILES: { html: true },
                    })
                  : "";
              });
              // Without rendered HTML, the Markdown source is shown as plain
              // text: parsing it as HTML would drop line breaks and markup.
              const fallbackPostText = createMemo(() =>
                renderedPostHtml()
                  ? ""
                  : markdownContentFromMetadata(data().post.post_metadata),
              );
              let renderedPostElement: HTMLDivElement | undefined;
              const [outline, setOutline] = createSignal<OutlineEntry[]>([]);
              // The post's text as rendered, measured from the DOM; null until
              // the first measurement.
              const [renderedText, setRenderedText] = createSignal<string | null>(null);
              createEffect(
                () => renderedPostHtml(),
                () => {
                  renderedPostElement
                    ?.querySelectorAll("pre code")
                    .forEach((block) => {
                      hljs.highlightElement(block as HTMLElement);
                    });
                  // A post may mix languages, so each block takes the direction
                  // of its own text. Code keeps its left-to-right handling in
                  // prose.css.
                  if (renderedPostElement) applyBlockDirections(renderedPostElement);
                  // Derive the contents list and the text from the sanitized
                  // DOM once it is in place.
                  setOutline(renderedPostElement ? outlineHeadings(renderedPostElement) : []);
                  setRenderedText(renderedPostElement?.textContent ?? null);
                },
              );
              // Counted by the selected language's reading rule, so it follows
              // a language change as well as the text.
              const readingMinutes = createMemo(() => {
                const text = renderedText() ?? fallbackPostText();
                return text.trim() ? estimateReadingMinutes(text, locale()) : 0;
              });

              return (
                <>
                  <div class="blog-post-shell mb-4 flex flex-row items-start gap-4">
                    <div class="blog-vote-rail flex flex-col items-center pe-4 select-none border-e border-line me-2">
                      <button
                        class={[
                          "text-2xl transition",
                          postVoteState() === 0
                            ? "text-ok font-bold"
                            : "text-ink-muted hover:text-ok",
                        ]}
                        onClick={() =>
                          handleVote("post", true, {
                            postId: data().post.post_id,
                          })
                        }
                        aria-label={t("blog.vote.upvote")}
                      >
                        ▲
                      </button>

                      <span class="text-sm font-semibold text-center my-1 tabular-nums text-ink">
                        {postUpvotes() - postDownvotes()}
                      </span>

                      <button
                        class={[
                          "text-2xl transition",
                          postVoteState() === 1
                            ? "text-danger font-bold"
                            : "text-ink-muted hover:text-danger",
                        ]}
                        onClick={() =>
                          handleVote("post", false, {
                            postId: data().post.post_id,
                          })
                        }
                        aria-label={t("blog.vote.downvote")}
                      >
                        ▼
                      </button>
                    </div>
                    <div class="flex-1">
                      <div class="blog-post-heading-row flex justify-between items-start mb-2">
                        <div class="blog-post-title-group flex items-center gap-3">
                          <h1 class="text-3xl font-bold" dir="auto">
                            {data().post.post_title}
                          </h1>
                          <Show when={!data().post.post_is_published}>
                            <span class="rounded-full bg-accent-soft px-2 py-0.5 text-xs font-semibold uppercase tracking-wide text-accent">
                              {t("common.draft")}
                            </span>
                          </Show>
                        </div>
                        <Show
                          when={
                            user()?.user_info?.user_id &&
                            data().post.user_id === user()?.user_info?.user_id
                          }
                        >
                          <div class="blog-post-actions flex gap-2 ms-4">
                            <button
                              class={`${pageStyles.buttonSecondary}`}
                              onClick={() =>
                                navigate(`/blog/${data().post.post_id}/edit`)
                              }
                            >
                              {t("blog.post.edit_post")}
                            </button>
                            <button
                              class={`${pageStyles.buttonDanger}`}
                              onClick={handleDeletePost}
                            >
                              {t("blog.post.delete_post")}
                            </button>
                          </div>
                        </Show>
                      </div>
                      <div class="flex items-center text-sm text-ink-muted mb-2 flex-wrap gap-y-1">
                        <UserBadge
                          userName={
                            data().user_badge_info?.user_name ??
                            t("common.unknown")
                          }
                          profilePictureUrl={
                            data().user_badge_info?.user_profile_picture_url
                          }
                          countryFlag={
                            data().user_badge_info?.user_country_flag
                          }
                          size="md"
                        />
                        <span class="ms-3">
                          {new Date(
                            data().post.post_created_at,
                          ).toLocaleString(locale())}
                        </span>
                        <span class="ms-3 text-ink-faint">•</span>
                        <span>
                          {data().post.post_view_count ?? 0}{" "}
                          {t("common.views")}
                        </span>
                        <span class="ms-3 text-ink-faint">•</span>
                        <span>
                          {data().post.post_share_count ?? 0}{" "}
                          {t("common.shares")}
                        </span>
                        <Show when={readingMinutes() > 0}>
                          <span class="ms-3 text-ink-faint">•</span>
                          <span class="font-mono tabular-nums">
                            {tx("blog.post.reading_time", { minutes: readingMinutes() })}
                          </span>
                        </Show>
                      </div>
                      {/* Tag badges */}
                      <Show
                        when={data().post_tags && data().post_tags.length > 0}
                      >
                        <div class="flex flex-wrap gap-1.5 mb-3">
                          <For each={data().post_tags}>
                            {(tag) => (
                              <a
                                href={`/blog?q=${encodeURIComponent(tag)}&type=tag`}
                                class="inline-flex items-center px-2.5 py-1 rounded-full font-mono text-xs font-medium bg-accent-soft text-accent hover:opacity-80 transition-opacity"
                                dir="auto"
                              >
                                #{tag}
                              </a>
                            )}
                          </For>
                        </div>
                      </Show>
                      <Show when={outline().length >= 3}>
                        <details class="post-outline">
                          <summary>{t("blog.post.contents")}</summary>
                          <ol>
                            <For each={outline()}>
                              {(entry) => (
                                <li data-level={entry.level}>
                                  <a href={`#${entry.id}`} dir="auto">
                                    {entry.text}
                                  </a>
                                </li>
                              )}
                            </For>
                          </ol>
                        </details>
                      </Show>
                      <Show
                        when={renderedPostHtml()}
                        fallback={
                          <div class="prose mb-3 whitespace-pre-wrap" dir="auto">
                            {fallbackPostText()}
                          </div>
                        }
                      >
                        <div
                          class="prose mb-3"
                          dir="auto"
                          // eslint-disable-next-line solid/no-innerhtml
                          innerHTML={renderedPostHtml()}
                          ref={(element) => (renderedPostElement = element)}
                        />
                      </Show>
                    </div>
                  </div>
                  <hr class={`my-5 ${pageStyles.divider}`} />
                  <section>
                    <div class="blog-comments-heading mb-3 flex items-center justify-between">
                      <h2 class="text-xl font-semibold">
                        {t("blog.comments.title")}
                      </h2>
                      <label class="text-sm text-ink-muted flex items-center gap-2">
                        <span>{t("blog.comments.sort_by")}</span>
                        <select
                          class={`${pageStyles.select} blog-sort-select`}
                          value={commentSort()}
                          onChange={(e) =>
                            setCommentSort(
                              e.currentTarget.value as
                                | "best"
                                | "top"
                                | "new"
                                | "old",
                            )
                          }
                        >
                          <option value="best">{t("blog.comments.best")}</option>
                          <option value="top">{t("blog.comments.top")}</option>
                          <option value="new">{t("blog.comments.new")}</option>
                          <option value="old">{t("blog.comments.old")}</option>
                        </select>
                      </label>
                    </div>
                    {renderComments(sortedComments())}
                    <Show when={commentsCursor()}>
                      <button
                        type="button"
                        class={`${pageStyles.buttonSecondary} mt-3`}
                        disabled={loadingMoreComments()}
                        onClick={loadMoreComments}
                      >
                        {loadingMoreComments()
                          ? t("common.loading")
                          : t("blog.comments.load_more")}
                      </button>
                    </Show>
                    <Show when={loadMoreError()}>
                      <div class="mt-2 text-sm text-danger">
                        {loadMoreError()}
                      </div>
                    </Show>
                  </section>
                  <hr class={`my-5 ${pageStyles.divider}`} />
                  <section>
                    <h3 class="text-lg font-semibold mb-2">
                      {t("blog.comments.add")}
                    </h3>
                    <form
                      onSubmit={handleSubmitComment}
                      class="flex flex-col gap-2"
                    >
                      <textarea
                        class={pageStyles.textarea}
                        dir="auto"
                        value={commentValue()}
                        onInput={(e) => setCommentValue(e.currentTarget.value)}
                        placeholder={t("blog.comments.placeholder")}
                      />
                      <Show when={commentError()}>
                        <span class="text-danger">{commentError()}</span>
                      </Show>
                      <button
                        class={`${pageStyles.buttonPrimary} self-end`}
                        type="submit"
                        disabled={commentLoading() || !commentValue().trim()}
                      >
                        {commentLoading()
                          ? t("blog.comments.posting")
                          : t("blog.comments.post")}
                      </button>
                    </form>
                  </section>
                </>
              );
            }}
          </Show>
        </div>
      </div>
    </main>
  );
}
