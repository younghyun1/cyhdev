import { createSignal, createUniqueId, onSettled, Show } from "solid-js";
import { useNavigate, useParams } from "@solidjs/router";
import { blogApi } from "../../services/all_api";
import type { UpdatePostRequest } from "../../generated";
import MarkdownEditor from "../../components/MarkdownEditor";
import { pageStyles } from "../../styles/pageStyles";
import "../../styles/blog.css";
import TurndownService from "turndown";
import { gfm } from "turndown-plugin-gfm";
import { t } from "../../state/i18n";

const htmlTagPattern = /<\/?[a-z][\s\S]*>/i;
const turndownService = new TurndownService({
  codeBlockStyle: "fenced",
});
turndownService.use(gfm);

const normalizeMarkdown = (content: string) => {
  if (!content) return "";
  if (!htmlTagPattern.test(content)) return content;
  try {
    return turndownService.turndown(content);
  } catch {
    return content;
  }
};

const markdownContentFromMetadata = (metadata: unknown): string | null => {
  if (
    typeof metadata !== "object" ||
    metadata === null ||
    !("markdown_content" in metadata)
  ) {
    return null;
  }
  const markdownContent = metadata.markdown_content;
  return typeof markdownContent === "string" ? markdownContent : null;
};

/**
 * Whether the post being edited has arrived. The form exists only in `ready`,
 * which also carries the post's canonical UUID: the route parameter may be a
 * slug, which the read endpoint accepts and the update endpoint does not.
 */
type EditorLoad =
  | { readonly kind: "loading" }
  | { readonly kind: "failed"; readonly message: string }
  | {
      readonly kind: "ready";
      readonly postId: string;
      readonly initialPublished: boolean;
    };

export default function EditPostPage() {
  const params = useParams();
  const navigate = useNavigate();
  const contentLabelId = createUniqueId();

  const [title, setTitle] = createSignal("");
  const [tags, setTags] = createSignal("");
  const [body, setBody] = createSignal("");
  const [isPublished, setIsPublished] = createSignal(true);
  const [isSubmitting, setIsSubmitting] = createSignal(false);
  // A post saved while an image uploads would lose that image, so saving waits.
  const [uploadingImages, setUploadingImages] = createSignal(false);
  const [load, setLoad] = createSignal<EditorLoad>({ kind: "loading" });
  const [submitError, setSubmitError] = createSignal<string | null>(null);
  const ready = () => {
    const current = load();
    return current.kind === "ready" ? current : null;
  };
  // The failed state itself, not its message, decides what is shown: an empty
  // message must not hide the error and the retry along with the form.
  const failure = () => {
    const current = load();
    return current.kind === "failed" ? current : null;
  };

  const loadPost = async (): Promise<void> => {
    const postId = params.post_id;
    if (!postId) {
      setLoad({ kind: "failed", message: t("blog.post.no_id") });
      return;
    }
    setLoad({ kind: "loading" });
    try {
      const res = await blogApi.readPost(postId);
      if (!res.success || !res.data) {
        setLoad({ kind: "failed", message: t("blog.post.failed_load") });
        return;
      }
      const post = res.data.post;
      setTitle(post.post_title);
      setIsPublished(post.post_is_published);
      const markdownFromMetadata = markdownContentFromMetadata(
        post.post_metadata,
      );
      setBody(
        typeof markdownFromMetadata === "string" &&
          markdownFromMetadata.trim().length > 0
          ? markdownFromMetadata
          : normalizeMarkdown(post.post_content),
      );
      setTags((res.data.post_tags ?? []).join(", "));
      setLoad({
        kind: "ready",
        postId: post.post_id,
        initialPublished: post.post_is_published,
      });
    } catch (e: unknown) {
      setLoad({
        kind: "failed",
        message:
          e instanceof Error && e.message !== ""
            ? e.message
            : t("blog.post.failed_load"),
      });
    }
  };

  onSettled(() => {
    void loadPost();
  });

  const handleSubmit = async (e: Event) => {
    e.preventDefault();
    if (uploadingImages()) return;
    // Only a loaded post can be saved: an empty form must never replace it.
    const loaded = ready();
    if (!loaded) return;
    setIsSubmitting(true);
    setSubmitError(null);

    const postTags = tags()
      .split(",")
      .map((t) => t.trim())
      .filter((t) => t.length > 0);
    const request = {
      post_title: title(),
      post_content: body(),
      post_tags: postTags,
      post_is_published: isPublished(),
    } satisfies UpdatePostRequest;

    try {
      const res = await blogApi.updatePost(request, loaded.postId);
      if (res.success) {
        navigate(
          `/blog/${encodeURIComponent(res.data.post_slug || res.data.post_id)}`,
          {
            replace: true,
          },
        );
      } else {
        setSubmitError(t("blog.post.failed_update"));
      }
    } catch (e: unknown) {
      setSubmitError(
        e instanceof Error ? e.message : t("blog.post.failed_update"),
      );
    } finally {
      setIsSubmitting(false);
    }
  };

  return (
    <main class={pageStyles.page}>
      <div class={`${pageStyles.pageInner} flex flex-row gap-8`}>
        <div class="flex-1">
          <h2 class={`${pageStyles.titleSm} mb-4`}>
            {t("page.blog.edit_title")}
          </h2>

          <Show when={load().kind === "loading"}>
            <div class={pageStyles.muted}>{t("blog.loading_posts")}</div>
          </Show>

          <Show when={failure()}>
            {(failed) => (
              <div class="flex flex-col gap-4">
                <div class={pageStyles.alertError} role="alert" dir="auto">
                  {failed().message}
                </div>
                <div class="blog-form-actions flex gap-4">
                  <button
                    type="button"
                    class={pageStyles.buttonPrimary}
                    onClick={() => void loadPost()}
                  >
                    {t("app.error.try_again")}
                  </button>
                  <a
                    class={pageStyles.buttonSecondary}
                    href={`/blog/${encodeURIComponent(params.post_id ?? "")}`}
                  >
                    {t("common.go_back")}
                  </a>
                </div>
              </div>
            )}
          </Show>

          <Show when={ready()}>
            <form onSubmit={handleSubmit} class="flex flex-col gap-4">
              <input
                type="text"
                placeholder={t("blog.post.title_placeholder")}
                value={title()}
                onInput={(e) => setTitle(e.currentTarget.value)}
                required
                class={pageStyles.input}
              dir="auto"
              />
              <input
                type="text"
                placeholder={t("blog.post.tags_placeholder")}
                value={tags()}
                onInput={(e) => setTags(e.currentTarget.value)}
                class={pageStyles.input}
              dir="auto"
              />
              <label class="flex items-center gap-2 text-sm text-ink-muted">
                <input
                  type="checkbox"
                  checked={isPublished()}
                  onChange={(e) => setIsPublished(e.currentTarget.checked)}
                  class="h-4 w-4 rounded-sm border-line text-ink"
                />
                {t("blog.post.published")}
              </label>
              {!isPublished() && (
                <div class={pageStyles.muted}>
                  {t("blog.post.draft_visibility_edit")}
                </div>
              )}
              <div class="blog-editor w-full min-w-0 mb-8 relative z-0">
                <label id={contentLabelId} class="font-medium text-ink mb-2 block">
                  {t("blog.post.content_markdown")}
                </label>
                <MarkdownEditor
                  value={body()}
                  onChange={setBody}
                  labelledBy={contentLabelId}
                  options={{ height: "28rem", onUploadingChange: setUploadingImages }}
                />
              </div>
              {submitError() && (
                <div class={pageStyles.alertError}>{submitError()}</div>
              )}
              <div class="blog-form-actions flex gap-4 relative z-10">
                <button
                  type="submit"
                  disabled={isSubmitting() || uploadingImages()}
                  class={pageStyles.buttonPrimary}
                >
                  {isSubmitting()
                    ? isPublished()
                      ? t("blog.post.updating")
                      : t("common.saving")
                    : isPublished() && ready()?.initialPublished === false
                      ? t("blog.post.publish")
                      : isPublished()
                        ? t("blog.post.update")
                        : t("blog.post.save_draft")}
                </button>
                <button
                  type="button"
                  onClick={() => navigate(`/blog/${params.post_id}`)}
                  class={pageStyles.buttonSecondary}
                >
                  {t("common.cancel")}
                </button>
              </div>
            </form>
          </Show>
        </div>
      </div>
    </main>
  );
}
