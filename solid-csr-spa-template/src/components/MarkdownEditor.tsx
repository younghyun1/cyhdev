import { Annotation, EditorState, Transaction } from "@codemirror/state";
import { EditorView, type ViewUpdate } from "@codemirror/view";
import type { JSX } from "@solidjs/web";
import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  createUniqueId,
  flush,
  onSettled,
} from "solid-js";
import { markdownEditorExtensions, imageFiles } from "./markdown/editorExtensions";
import { imageMarkdown, type UploadedImage } from "./markdown/formatting";
import { TOOLS, type Tool } from "./markdown/tools";
import { uploadPostImage, type ImageUploader } from "./markdown/uploadPostImage";
import { localeDirection } from "../i18n/locales";
import { locale, t } from "../state/i18n";
import { pageStyles } from "../styles/pageStyles";
import { applyBlockDirections } from "../utils/blockDirections";
import { renderMarkdownPreview } from "../utils/markdownPreview";
import { createMediaQuery } from "../utils/mediaQuery";
import "../styles/markdown-editor.css";

export type { ImageUploader } from "./markdown/uploadPostImage";

export interface MarkdownEditorOptions {
  /** Block size of the writing and preview area, as a CSS length. */
  readonly height?: string;
  /** Smallest block size of the writing and preview area, as a CSS length. */
  readonly minHeight?: string;
  /** Stores a pasted, dropped, or chosen image; defaults to a post photograph upload. */
  readonly uploadImage?: ImageUploader;
  /**
   * Called with true when an image upload starts while none is running and
   * with false when the last one ends, so a form can wait for its images. It
   * is not called after the editor unmounts.
   */
  readonly onUploadingChange?: (uploading: boolean) => void;
}

interface MarkdownEditorProps {
  value: string;
  onChange: (value: string) => void;
  /** Id of the visible label that names the editor for assistive technology. */
  labelledBy: string;
  options?: MarkdownEditorOptions;
  class?: string;
}

type Pane = "write" | "preview";
const PANES: readonly Pane[] = ["write", "preview"];
const PANE_LABEL = { write: "markdown.write", preview: "markdown.preview" } as const;

const DEFAULT_HEIGHT = "28rem";
/** Pause in typing after which the preview catches up. */
const PREVIEW_DELAY_MS = 150;
const NARROW_SCREEN = "(max-width: 767px)";

/** Marks a document replacement that came from the value prop, so it is not echoed back. */
const fromValueProp = Annotation.define<boolean>();

const appleKeyboard =
  typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.userAgent);

/**
 * The letter of a Ctrl shortcut, or Command on Apple keyboards, read the way
 * CodeMirror reads its Mod- bindings. A layout for another script reports its
 * own character as the key, so the physical key names the letter then.
 */
function shortcutLetter(event: KeyboardEvent): string | undefined {
  const modifier = appleKeyboard
    ? event.metaKey && !event.ctrlKey
    : event.ctrlKey && !event.metaKey;
  if (!modifier || event.altKey || event.shiftKey) return undefined;
  if (/^[a-z]$/i.test(event.key)) return event.key.toLowerCase();
  return /^Key[A-Z]$/.test(event.code) ? event.code.slice(3).toLowerCase() : undefined;
}

/**
 * Following a link in the preview would leave the page and lose the unsaved
 * post, so preview links open in a new tab, which the router leaves alone.
 */
function openLinksInNewTab(container: HTMLElement): void {
  for (const link of container.querySelectorAll("a[href]")) {
    link.setAttribute("target", "_blank");
    link.setAttribute("rel", "noopener noreferrer");
  }
}

/** Visible and announced forms of a tool's shortcut, such as Ctrl+B and Control+B. */
function shortcutText(letter: string): { readonly label: string; readonly aria: string } {
  const key = letter.toUpperCase();
  return appleKeyboard
    ? { label: `⌘${key}`, aria: `Meta+${key}` }
    : { label: `Ctrl+${key}`, aria: `Control+${key}` };
}

/**
 * Markdown editor for blog posts: a CodeMirror source pane beside a live
 * preview on wide screens, Write and Preview tabs on narrow ones. The preview
 * is rendered the way the server renders a saved post and sanitized before it
 * reaches the page. Images pasted, dropped, or chosen from the toolbar are
 * uploaded and referenced at the cursor.
 */
export default function MarkdownEditor(props: MarkdownEditorProps): JSX.Element {
  const ids = {
    hint: createUniqueId(),
    write: { tab: createUniqueId(), panel: createUniqueId() },
    preview: { tab: createUniqueId(), panel: createUniqueId() },
  };
  const narrow = createMediaQuery(NARROW_SCREEN);
  const [pane, setPane] = createSignal<Pane>("write");
  const [previewSource, setPreviewSource] = createSignal("");
  const [uploads, setUploads] = createSignal(0);
  const [uploadFailed, setUploadFailed] = createSignal(false);
  const [activeTool, setActiveTool] = createSignal(0);

  let host: HTMLDivElement | undefined;
  let previewElement: HTMLDivElement | undefined;
  let fileInput: HTMLInputElement | undefined;
  let view: EditorView | undefined;
  let disposed = false;
  // The latest value from the prop and the editor's own text, kept as plain
  // strings so neither the editor nor the prop is read to compare them.
  let valueProp = "";
  let documentText = "";
  let previewTimer: ReturnType<typeof setTimeout> | undefined;
  // Where each running upload inserts its Markdown, mapped through every edit
  // made while the upload is in flight.
  const insertionPoints = new Map<number, number>();
  let nextInsertion = 0;
  // Running uploads as a plain count, which is current within one event
  // handler, where signal writes are not applied yet.
  let running = 0;

  const changeRunning = (delta: 1 | -1) => {
    running += delta;
    setUploads(running);
    // Only the edges are reported: the first upload starting and the last ending.
    const edge = delta > 0 ? running === 1 : running === 0;
    if (edge) props.options?.onUploadingChange?.(running > 0);
  };

  const rightToLeft = () => localeDirection(locale()) === "rtl";

  const showsPreview = () => !narrow() || pane() === "preview";
  const previewHtml = createMemo(() =>
    showsPreview() ? renderMarkdownPreview(previewSource()) : "",
  );

  const schedulePreview = () => {
    if (previewTimer !== undefined) clearTimeout(previewTimer);
    previewTimer = setTimeout(() => {
      previewTimer = undefined;
      if (!disposed) setPreviewSource(documentText);
    }, PREVIEW_DELAY_MS);
  };

  const onDocumentChange = (update: ViewUpdate) => {
    for (const [id, position] of insertionPoints) {
      insertionPoints.set(id, update.changes.mapPos(position, -1));
    }
    documentText = update.state.doc.toString();
    schedulePreview();
    if (update.transactions.some((transaction) => transaction.annotation(fromValueProp))) return;
    props.onChange(documentText);
  };

  const insertImages = async (images: readonly File[], position: number): Promise<void> => {
    const id = nextInsertion;
    nextInsertion += 1;
    insertionPoints.set(id, position);
    setUploadFailed(false);
    changeRunning(1);
    const upload = props.options?.uploadImage ?? uploadPostImage;
    let separator = "";
    try {
      // One at a time, so several files arrive in the order they were given.
      for (const image of images) {
        // Once the editor is gone nothing can take the rest of the batch.
        if (disposed) return;
        let uploaded: UploadedImage;
        try {
          uploaded = await upload(image);
        } catch (error: unknown) {
          console.error("Image upload failed:", error);
          if (!disposed) setUploadFailed(true);
          continue;
        }
        const current = view;
        const at = insertionPoints.get(id);
        if (!current || at === undefined) return;
        const text = separator + imageMarkdown(uploaded);
        current.dispatch({ changes: { from: at, insert: text }, userEvent: "input.paste" });
        const end = at + text.length;
        insertionPoints.set(id, end);
        // Edits keep other uploads' points in front of text inserted at them,
        // but a later paste at this same spot belongs after this image.
        for (const [other, point] of insertionPoints) {
          if (other > id && point === at) insertionPoints.set(other, end);
        }
        separator = "\n";
      }
    } finally {
      insertionPoints.delete(id);
      if (!disposed) changeRunning(-1);
    }
  };

  createEffect(
    () => props.value ?? "",
    (next) => {
      valueProp = next;
      const current = view;
      if (!current || next === documentText) return;
      // Loading a post replaces the text; undo should not bring back the empty form.
      current.dispatch({
        changes: { from: 0, to: current.state.doc.length, insert: next },
        annotations: [fromValueProp.of(true), Transaction.addToHistory.of(false)],
      });
    },
  );

  createEffect(
    () => previewHtml(),
    () => {
      if (!previewElement) return;
      applyBlockDirections(previewElement);
      openLinksInNewTab(previewElement);
    },
  );

  onSettled(() => {
    if (!host) return;
    documentText = valueProp;
    const created = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: valueProp,
        extensions: markdownEditorExtensions({
          labelledBy: props.labelledBy,
          describedBy: ids.hint,
          onDocumentChange,
          onImages: (images, position) => void insertImages(images, position),
        }),
      }),
    });
    view = created;
    setPreviewSource(valueProp);
    return () => {
      disposed = true;
      if (previewTimer !== undefined) clearTimeout(previewTimer);
      insertionPoints.clear();
      view = undefined;
      created.destroy();
    };
  });

  const showPane = (next: Pane) => {
    if (next === "preview") {
      if (previewTimer !== undefined) clearTimeout(previewTimer);
      previewTimer = undefined;
      setPreviewSource(documentText);
    }
    setPane(next);
  };

  const runTool = (tool: Tool) => {
    const current = view;
    if (!current) return;
    if (tool.action.kind === "image") {
      fileInput?.click();
      return;
    }
    // Formatting applies to the source, so a narrow screen returns to it first.
    if (pane() !== "write") {
      setPane("write");
      flush();
    }
    tool.action.run(current);
    current.focus();
  };

  /**
   * Arrow keys move between toolbar buttons, mirrored when the page reads right
   * to left. The formatting shortcuts the buttons advertise work here as they
   * do in the text, and are kept from the page, such as Ctrl+K from the
   * command palette.
   */
  const onToolbarKeyDown = (event: KeyboardEvent & { currentTarget: HTMLDivElement }) => {
    const letter = shortcutLetter(event);
    const shortcutTool = letter ? TOOLS.find((tool) => tool.shortcut === letter) : undefined;
    if (shortcutTool) {
      event.preventDefault();
      runTool(shortcutTool);
      return;
    }
    const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button"));
    const index = buttons.findIndex((button) => button === document.activeElement);
    if (index < 0 || buttons.length === 0) return;
    const forward = getComputedStyle(event.currentTarget).direction === "rtl" ? -1 : 1;
    let next: number;
    switch (event.key) {
      case "ArrowRight":
        next = index + forward;
        break;
      case "ArrowLeft":
        next = index - forward;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = buttons.length - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    const target = (next + buttons.length) % buttons.length;
    setActiveTool(target);
    buttons[target]?.focus();
  };

  const onTabKeyDown = (event: KeyboardEvent & { currentTarget: HTMLDivElement }) => {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    const next: Pane = pane() === "write" ? "preview" : "write";
    showPane(next);
    flush();
    document.getElementById(ids[next].tab)?.focus();
  };

  return (
    <div
      class={props.class ? `markdown-editor ${props.class}` : "markdown-editor"}
      style={{
        "--markdown-editor-height": props.options?.height ?? DEFAULT_HEIGHT,
        "--markdown-editor-min-height": props.options?.minHeight ?? "0px",
      }}
    >
      <Show when={narrow()}>
        <div
          class="markdown-editor-tabs"
          role="tablist"
          aria-labelledby={props.labelledBy}
          onKeyDown={onTabKeyDown}
        >
          <For each={PANES}>
            {(name) => (
              <button
                type="button"
                role="tab"
                id={ids[name].tab}
                class="markdown-editor-tab ui-clip"
                title={t(PANE_LABEL[name])}
                aria-selected={pane() === name ? "true" : "false"}
                aria-controls={ids[name].panel}
                tabindex={pane() === name ? 0 : -1}
                onClick={() => showPane(name)}
              >
                {t(PANE_LABEL[name])}
              </button>
            )}
          </For>
        </div>
      </Show>
      <div
        class="markdown-editor-toolbar"
        role="toolbar"
        aria-label={t("markdown.formatting")}
        onKeyDown={onToolbarKeyDown}
      >
        <For each={TOOLS}>
          {(tool, index) => {
            const shortcut = tool.shortcut ? shortcutText(tool.shortcut) : undefined;
            return (
              <button
                type="button"
                class={
                  tool.directional
                    ? "markdown-editor-tool markdown-editor-tool--directional"
                    : "markdown-editor-tool"
                }
                aria-label={t(tool.label)}
                aria-keyshortcuts={shortcut?.aria}
                title={shortcut ? `${t(tool.label)} (${shortcut.label})` : t(tool.label)}
                tabindex={activeTool() === index() ? 0 : -1}
                onFocus={() => setActiveTool(index())}
                onClick={() => runTool(tool)}
              >
                <svg
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  aria-hidden="true"
                >
                  <For each={rightToLeft() && tool.rtlIcon ? tool.rtlIcon : tool.icon}>
                    {(path) => <path d={path} />}
                  </For>
                </svg>
              </button>
            );
          }}
        </For>
      </div>
      <input
        ref={fileInput}
        type="file"
        accept="image/*"
        multiple
        hidden
        tabindex="-1"
        onChange={(event) => {
          const input = event.currentTarget;
          const images = imageFiles(input.files);
          input.value = "";
          const current = view;
          if (!current || images.length === 0) return;
          void insertImages(images, current.state.selection.main.head);
        }}
      />
      <div class="markdown-editor-panes">
        <div
          ref={host}
          id={ids.write.panel}
          class="markdown-editor-write"
          role={narrow() ? "tabpanel" : undefined}
          aria-labelledby={narrow() ? ids.write.tab : undefined}
          hidden={narrow() && pane() !== "write"}
        />
        <div
          id={ids.preview.panel}
          class="markdown-editor-preview"
          role={narrow() ? "tabpanel" : "region"}
          aria-labelledby={narrow() ? ids.preview.tab : undefined}
          aria-label={narrow() ? undefined : t("markdown.preview")}
          hidden={narrow() && pane() !== "preview"}
          tabindex="0"
        >
          <div
            ref={previewElement}
            class="prose"
            dir="auto"
            // eslint-disable-next-line solid/no-innerhtml -- sanitized by DOMPurify in renderMarkdownPreview().
            innerHTML={previewHtml()}
          />
        </div>
      </div>
      <p id={ids.hint} class="markdown-editor-hint">
        {t("markdown.tab_hint")}
      </p>
      <p class="markdown-editor-status" role="status">
        {uploads() > 0 ? t("common.uploading") : ""}
      </p>
      <Show when={uploadFailed()}>
        <p class={pageStyles.alertError} role="alert">
          {t("markdown.image_upload_failed")}
        </p>
      </Show>
    </div>
  );
}
