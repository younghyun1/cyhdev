import type { StateCommand } from "@codemirror/state";
import type { UiTextKey } from "../../i18n/keys";
import { FORMATTING_SHORTCUTS } from "./editorExtensions";
import {
  BOLD_MARKER,
  BULLET_LIST_PREFIX,
  HEADING_PREFIX,
  ITALIC_MARKER,
  ORDERED_LIST_PREFIX,
  QUOTE_PREFIX,
  insertLink,
  insertTable,
  toggleCode,
  toggleInlineMarker,
  toggleLinePrefix,
} from "./formatting";

/** What a toolbar button does: a formatting command, or asking for an image file. */
export type ToolAction =
  | { readonly kind: "command"; readonly run: StateCommand }
  | { readonly kind: "image" };

export interface Tool {
  readonly id: string;
  readonly label: UiTextKey;
  readonly action: ToolAction;
  /** Letter of the Ctrl or Command shortcut, when the action has one. */
  readonly shortcut?: string;
  /** Icons that point along the line, such as list markers, mirror in right-to-left pages. */
  readonly directional?: boolean;
  /** Stroked paths on a 24 by 24 grid; a zero-length path draws a dot. */
  readonly icon: readonly string[];
  /**
   * The icon drawn for right-to-left pages, for one that holds characters,
   * which would read backwards if the left-to-right icon were mirrored.
   */
  readonly rtlIcon?: readonly string[];
}

const command = (run: StateCommand): ToolAction => ({ kind: "command", run });

/** The post editor's toolbar, in display order. */
export const TOOLS: readonly Tool[] = [
  {
    id: "heading",
    label: "markdown.heading",
    action: command(toggleLinePrefix(HEADING_PREFIX)),
    icon: ["M6 4v16", "M18 4v16", "M6 12h12"],
  },
  {
    id: "bold",
    label: "markdown.bold",
    action: command(toggleInlineMarker(BOLD_MARKER)),
    shortcut: FORMATTING_SHORTCUTS.bold,
    icon: ["M7 4h6.5a4 4 0 0 1 0 8H7z", "M7 12h7.5a4 4 0 0 1 0 8H7z"],
  },
  {
    id: "italic",
    label: "markdown.italic",
    action: command(toggleInlineMarker(ITALIC_MARKER)),
    shortcut: FORMATTING_SHORTCUTS.italic,
    icon: ["M10 4h8", "M6 20h8", "M14 4l-4 16"],
  },
  {
    id: "link",
    label: "markdown.link",
    action: command(insertLink),
    shortcut: FORMATTING_SHORTCUTS.link,
    icon: [
      "M10 14a4 4 0 0 0 5.66 0l3-3a4 4 0 0 0-5.66-5.66l-1 1",
      "M14 10a4 4 0 0 0-5.66 0l-3 3a4 4 0 0 0 5.66 5.66l1-1",
    ],
  },
  {
    id: "image",
    label: "markdown.image",
    action: { kind: "image" },
    icon: ["M4 5h16v14H4z", "M9 10h.01", "M4 17l5-5 4 4 3-3 4 4"],
  },
  {
    id: "code",
    label: "markdown.code",
    action: command(toggleCode),
    icon: ["M8 7l-5 5 5 5", "M16 7l5 5-5 5"],
  },
  {
    id: "quote",
    label: "markdown.quote",
    action: command(toggleLinePrefix(QUOTE_PREFIX)),
    directional: true,
    icon: ["M5 5v14", "M9 8h10", "M9 12h10", "M9 16h6"],
  },
  {
    id: "bullet_list",
    label: "markdown.bullet_list",
    action: command(toggleLinePrefix(BULLET_LIST_PREFIX)),
    directional: true,
    icon: ["M5 7h.01", "M5 12h.01", "M5 17h.01", "M9 7h11", "M9 12h11", "M9 17h11"],
  },
  {
    id: "ordered_list",
    label: "markdown.ordered_list",
    action: command(toggleLinePrefix(ORDERED_LIST_PREFIX)),
    icon: ["M4 5l1.5-1v5", "M4 14.5a1.5 1.5 0 0 1 3 0c0 1.5-3 2-3 3.5h3", "M10 7h10", "M10 12h10", "M10 17h10"],
    rtlIcon: ["M17 5l1.5-1v5", "M17 14.5a1.5 1.5 0 0 1 3 0c0 1.5-3 2-3 3.5h3", "M4 7h10", "M4 12h10", "M4 17h10"],
  },
  {
    id: "table",
    label: "markdown.table",
    action: command(insertTable),
    icon: ["M4 5h16v14H4z", "M4 10h16", "M4 15h16", "M12 5v14"],
  },
];
