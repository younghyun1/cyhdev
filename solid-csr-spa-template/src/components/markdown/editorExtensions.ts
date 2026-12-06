import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
  simplifySelection,
} from "@codemirror/commands";
import { markdownKeymap, markdownLanguage } from "@codemirror/lang-markdown";
import { syntaxHighlighting } from "@codemirror/language";
import { RangeSetBuilder, type Extension } from "@codemirror/state";
import {
  Decoration,
  EditorView,
  ViewPlugin,
  keymap,
  type DecorationSet,
  type KeyBinding,
  type ViewUpdate,
} from "@codemirror/view";
import { tagHighlighter, tags } from "@lezer/highlight";
import {
  BOLD_MARKER,
  ITALIC_MARKER,
  insertLink,
  toggleInlineMarker,
} from "./formatting";

/** Keyboard shortcuts for the formatting most people reach for by key. */
export const FORMATTING_SHORTCUTS = {
  bold: "b",
  italic: "i",
  link: "k",
} as const;

/** How long after Escape a Tab leaves the editor instead of indenting. */
const TAB_LEAVES_FOR_MS = 2000;

const formattingKeymap: readonly KeyBinding[] = [
  // CodeMirror lets Tab leave after Escape only when no binding takes the
  // Escape, and collapsing a selection does; this binding keeps both.
  {
    key: "Escape",
    run: (view) => {
      view.setTabFocusMode(TAB_LEAVES_FOR_MS);
      return simplifySelection(view);
    },
  },
  { key: `Mod-${FORMATTING_SHORTCUTS.bold}`, run: toggleInlineMarker(BOLD_MARKER) },
  { key: `Mod-${FORMATTING_SHORTCUTS.italic}`, run: toggleInlineMarker(ITALIC_MARKER) },
  { key: `Mod-${FORMATTING_SHORTCUTS.link}`, run: insertLink },
];

/**
 * Markdown syntax as classes, styled in markdown-editor.css from the site's
 * tokens, so highlighting follows light and dark mode and the chosen accent.
 */
const markdownHighlighter = tagHighlighter([
  { tag: tags.heading, class: "md-heading" },
  { tag: tags.strong, class: "md-strong" },
  { tag: tags.emphasis, class: "md-emphasis" },
  { tag: tags.strikethrough, class: "md-strike" },
  { tag: [tags.link, tags.url], class: "md-link" },
  { tag: tags.monospace, class: "md-code" },
  { tag: tags.quote, class: "md-quote" },
  { tag: [tags.processingInstruction, tags.contentSeparator, tags.labelName], class: "md-mark" },
  { tag: tags.comment, class: "md-comment" },
]);

const autoDirection = Decoration.line({ attributes: { dir: "auto" } });

/** Marks each visible line `dir="auto"` so it takes the direction of its own text. */
function visibleLineDirections(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  let previous = -1;
  for (const { from, to } of view.visibleRanges) {
    for (let position = from; position <= to; ) {
      const line = view.state.doc.lineAt(position);
      if (line.from !== previous) builder.add(line.from, line.from, autoDirection);
      previous = line.from;
      position = line.to + 1;
    }
  }
  return builder.finish();
}

/**
 * A post can mix scripts line by line, such as an Arabic paragraph followed by
 * an English one. Each line resolves its own direction, and
 * `perLineTextDirection` makes cursor motion and selection follow it.
 */
const lineDirections = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = visibleLineDirections(view);
    }

    update(update: ViewUpdate): void {
      if (update.docChanged || update.viewportChanged) {
        this.decorations = visibleLineDirections(update.view);
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

/** Image files among chosen, pasted, or dropped files, in their original order. */
export function imageFiles(
  files: ArrayLike<File> | null | undefined,
  items?: DataTransferItemList | null,
): File[] {
  const images = Array.from(files ?? []).filter((file) => file.type.startsWith("image/"));
  if (images.length > 0 || !items) return images;
  // Some browsers expose a pasted screenshot only as an item, not in files.
  return Array.from(items)
    .filter((item) => item.kind === "file" && item.type.startsWith("image/"))
    .flatMap((item) => {
      const file = item.getAsFile();
      return file ? [file] : [];
    });
}

export interface MarkdownEditorHooks {
  /** Id of the element whose text names the editor. */
  readonly labelledBy: string;
  /** Id of the element that explains how to leave the editor by keyboard. */
  readonly describedBy: string;
  /** Called after every transaction that changes the document. */
  readonly onDocumentChange: (update: ViewUpdate) => void;
  /** Called with pasted or dropped images and the position they belong at. */
  readonly onImages: (images: File[], position: number) => void;
}

/**
 * Editing behaviour for blog post Markdown. Tab indents, as list items need;
 * following CodeMirror's accessibility guidance, Escape and then Tab moves
 * focus out of the editor instead, which the editor's description says.
 */
export function markdownEditorExtensions(hooks: MarkdownEditorHooks): Extension[] {
  return [
    history(),
    keymap.of([
      ...formattingKeymap,
      ...markdownKeymap,
      ...defaultKeymap,
      ...historyKeymap,
      indentWithTab,
    ]),
    markdownLanguage,
    syntaxHighlighting(markdownHighlighter),
    EditorView.lineWrapping,
    EditorView.perLineTextDirection.of(true),
    lineDirections,
    // Prose, unlike code, benefits from the platform's spelling help.
    EditorView.contentAttributes.of({
      "aria-labelledby": hooks.labelledBy,
      "aria-describedby": hooks.describedBy,
      spellcheck: "true",
      autocorrect: "on",
      autocapitalize: "sentences",
    }),
    EditorView.updateListener.of((update) => {
      if (update.docChanged) hooks.onDocumentChange(update);
    }),
    EditorView.domEventHandlers({
      paste(event, view) {
        // Word, Excel and LibreOffice put a picture of the copied text or cells
        // beside the text, with an RTF copy that browsers expose as text/rtf.
        // The writer meant the text, so CodeMirror pastes that instead.
        if (Array.from(event.clipboardData?.types ?? []).includes("text/rtf")) return false;
        const images = imageFiles(event.clipboardData?.files, event.clipboardData?.items);
        if (images.length === 0) return false;
        event.preventDefault();
        hooks.onImages(images, view.state.selection.main.head);
        return true;
      },
      drop(event, view) {
        const images = imageFiles(event.dataTransfer?.files, event.dataTransfer?.items);
        if (images.length === 0) return false;
        event.preventDefault();
        const position =
          view.posAtCoords({ x: event.clientX, y: event.clientY }) ?? view.state.selection.main.head;
        hooks.onImages(images, position);
        return true;
      },
    }),
  ];
}
