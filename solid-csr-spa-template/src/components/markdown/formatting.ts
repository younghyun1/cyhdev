import {
  EditorSelection,
  type ChangeSpec,
  type EditorState,
  type Line,
  type StateCommand,
} from "@codemirror/state";

/**
 * Markdown formatting commands behind the post editor's toolbar and shortcuts.
 * They only change editor state, so they can be tested without a browser
 * layout, and each keeps the edited text selected or the cursor where typing
 * continues.
 */

/** An image the server has stored, ready to be referenced from Markdown. */
export interface UploadedImage {
  readonly url: string;
  readonly alt: string;
}

const FORMAT_EVENT = "input.format";

export const BOLD_MARKER = "**";
// An asterisk rather than an underscore: Markdown does not read underscores
// inside a word as emphasis, so italicizing part of a word needs asterisks.
export const ITALIC_MARKER = "*";
const CODE_MARKER = "`";
const FENCE = "```";
/** Placeholder target that a new link selects, so typing replaces it. */
export const LINK_PLACEHOLDER = "https://";
const TABLE_TEMPLATE = "|  |  |\n| --- | --- |\n|  |  |";

/** How many `character`s directly precede `position`. */
function runBefore(state: EditorState, position: number, character: string): number {
  let count = 0;
  while (position - count > 0 && state.sliceDoc(position - count - 1, position - count) === character) {
    count += 1;
  }
  return count;
}

/** How many `character`s directly follow `position`. */
function runAfter(state: EditorState, position: number, character: string): number {
  let count = 0;
  while (
    position + count < state.doc.length &&
    state.sliceDoc(position + count, position + count + 1) === character
  ) {
    count += 1;
  }
  return count;
}

/** How many `character`s `text` starts with. */
function leadingRun(text: string, character: string): number {
  let count = 0;
  while (count < text.length && text[count] === character) count += 1;
  return count;
}

/** How many `character`s `text` ends with. */
function trailingRun(text: string, character: string): number {
  let count = 0;
  while (count < text.length && text[text.length - 1 - count] === character) count += 1;
  return count;
}

/**
 * Whether marker runs of `run` characters on both sides of some text hold a
 * marker of `size` characters. Emphasis markers nest, so one asterisk is
 * italic, two bold, and three both: a one-character marker is in an odd run,
 * and a longer one in any run at least as long as itself.
 */
function holdsMarker(run: number, size: number): boolean {
  return run >= size && (size > 1 || run % 2 === 1);
}

/**
 * Wraps each selection in a marker pair, or removes the pair when the selection
 * already starts and ends with it or sits directly between two markers. An
 * empty selection gets an empty pair with the cursor inside. The marker is one
 * character repeated, such as `*`, `**`, or a backtick, and runs of that
 * character are read as nested markers, so italic and bold tell each other apart.
 */
export function toggleInlineMarker(marker: string): StateCommand {
  const size = marker.length;
  const character = marker.charAt(0);
  return ({ state, dispatch }) => {
    const transaction = state.changeByRange((range) => {
      const text = state.sliceDoc(range.from, range.to);
      const lead = leadingRun(text, character);
      const trail = trailingRun(text, character);
      if (lead < text.length && holdsMarker(Math.min(lead, trail), size)) {
        return {
          changes: [
            { from: range.from, to: range.from + size },
            { from: range.to - size, to: range.to },
          ],
          range: EditorSelection.range(range.from, range.to - size * 2),
        };
      }
      const around = Math.min(
        runBefore(state, range.from, character),
        runAfter(state, range.to, character),
      );
      if (holdsMarker(around, size)) {
        return {
          changes: [
            { from: range.from - size, to: range.from },
            { from: range.to, to: range.to + size },
          ],
          range: EditorSelection.range(range.from - size, range.to - size),
        };
      }
      return {
        changes: [
          { from: range.from, insert: marker },
          { from: range.to, insert: marker },
        ],
        range: EditorSelection.range(range.from + size, range.to + size),
      };
    });
    dispatch(state.update(transaction, { scrollIntoView: true, userEvent: FORMAT_EVENT }));
    return true;
  };
}

/** A block marker at the start of a line, such as a heading or list marker. */
interface LinePrefix {
  /** Indentation in group 1 and the marker itself in group 2. */
  readonly present: RegExp;
  /** A different marker this one replaces, such as a bullet for a number. */
  readonly replaces?: RegExp;
  /** Marker for the given line, counted from zero within the selection. */
  readonly marker: (index: number) => string;
}

export const HEADING_PREFIX: LinePrefix = {
  present: /^()(#{1,6}[ \t]+)/,
  marker: () => "## ",
};
export const QUOTE_PREFIX: LinePrefix = {
  present: /^()(>[ \t]?)/,
  marker: () => "> ",
};
const BULLET = /^([ \t]*)([-*+][ \t]+)/;
const NUMBER = /^([ \t]*)(\d{1,9}[.)][ \t]+)/;
export const BULLET_LIST_PREFIX: LinePrefix = {
  present: BULLET,
  replaces: NUMBER,
  marker: () => "- ",
};
export const ORDERED_LIST_PREFIX: LinePrefix = {
  present: NUMBER,
  replaces: BULLET,
  marker: (index) => `${index + 1}. `,
};

/**
 * Lines the selection covers. A selection that ends at the very start of a line
 * does not include that line, as in most editors.
 */
function selectedLines(state: EditorState): Line[] {
  const numbers = new Set<number>();
  for (const range of state.selection.ranges) {
    const first = state.doc.lineAt(range.from).number;
    let last = state.doc.lineAt(range.to).number;
    if (!range.empty && last > first && state.doc.line(last).from === range.to) last -= 1;
    for (let number = first; number <= last; number += 1) numbers.add(number);
  }
  return [...numbers].sort((a, b) => a - b).map((number) => state.doc.line(number));
}

/**
 * Adds a block marker to every selected line, or removes it when every line
 * with text already has it. Blank lines are left alone unless the selection is
 * only blank lines, so a marker can start an empty line.
 */
export function toggleLinePrefix(prefix: LinePrefix): StateCommand {
  return ({ state, dispatch }) => {
    const lines = selectedLines(state);
    const withText = lines.filter((line) => line.text.trim() !== "");
    const targets = withText.length > 0 ? withText : lines;
    const remove = withText.length > 0 && withText.every((line) => prefix.present.test(line.text));
    const specs: ChangeSpec[] = targets.flatMap((line, index): ChangeSpec[] => {
      if (remove) {
        const match = prefix.present.exec(line.text);
        if (!match) return [];
        const from = line.from + (match[1]?.length ?? 0);
        return [{ from, to: from + (match[2]?.length ?? 0) }];
      }
      const marker = prefix.marker(index);
      const existing = prefix.present.exec(line.text) ?? prefix.replaces?.exec(line.text);
      if (existing) {
        const from = line.from + (existing[1]?.length ?? 0);
        return [{ from, to: from + (existing[2]?.length ?? 0), insert: marker }];
      }
      return [{ from: line.from, insert: marker }];
    });
    const changes = state.changes(specs);
    // Positions at a line start move past the new marker, so a cursor on an
    // empty line ends up where the item's text goes.
    const selection = EditorSelection.create(
      state.selection.ranges.map((range) =>
        EditorSelection.range(changes.mapPos(range.anchor, 1), changes.mapPos(range.head, 1)),
      ),
      state.selection.mainIndex,
    );
    dispatch(state.update({ changes, selection, scrollIntoView: true, userEvent: FORMAT_EVENT }));
    return true;
  };
}

/**
 * Turns each selection into a link. Selected text becomes the label and the
 * placeholder target is selected for typing over; a selected address becomes
 * the target with the cursor in the empty label.
 */
export const insertLink: StateCommand = ({ state, dispatch }) => {
  const transaction = state.changeByRange((range) => {
    const text = state.sliceDoc(range.from, range.to);
    if (/^https?:\/\/\S+$/.test(text)) {
      return {
        changes: { from: range.from, to: range.to, insert: `[](${text})` },
        range: EditorSelection.cursor(range.from + 1),
      };
    }
    const insert = `[${text}](${LINK_PLACEHOLDER})`;
    if (text === "") {
      return {
        changes: { from: range.from, to: range.to, insert },
        range: EditorSelection.cursor(range.from + 1),
      };
    }
    const target = range.from + text.length + 3;
    return {
      changes: { from: range.from, to: range.to, insert },
      range: EditorSelection.range(target, target + LINK_PLACEHOLDER.length),
    };
  });
  dispatch(state.update(transaction, { scrollIntoView: true, userEvent: FORMAT_EVENT }));
  return true;
};

/**
 * Wraps the lines of the main selection in a fenced code block, or removes the
 * fence when they already are one. An empty line gets an empty block with the
 * cursor inside.
 */
export const toggleCodeBlock: StateCommand = ({ state, dispatch }) => {
  const main = state.selection.main;
  const from = state.doc.lineAt(main.from).from;
  const to = state.doc.lineAt(main.to).to;
  const text = state.sliceDoc(from, to);
  const fenced = /^```[^\n]*\n([\s\S]*)\n```$/.exec(text);
  if (fenced) {
    const inner = fenced[1] ?? "";
    dispatch(
      state.update({
        changes: { from, to, insert: inner },
        selection: EditorSelection.range(from, from + inner.length),
        scrollIntoView: true,
        userEvent: FORMAT_EVENT,
      }),
    );
    return true;
  }
  const open = `${FENCE}\n`;
  dispatch(
    state.update({
      changes: { from, to, insert: `${open}${text}\n${FENCE}` },
      selection: EditorSelection.range(from + open.length, from + open.length + text.length),
      scrollIntoView: true,
      userEvent: FORMAT_EVENT,
    }),
  );
  return true;
};

/**
 * Code formatting: inline code inside a line, a fenced block when the selection
 * spans lines or the cursor is on an empty line.
 */
export const toggleCode: StateCommand = (target) => {
  const main = target.state.selection.main;
  const first = target.state.doc.lineAt(main.from);
  const spansLines = first.number !== target.state.doc.lineAt(main.to).number;
  const emptyLine = main.empty && first.text.trim() === "";
  return spansLines || emptyLine
    ? toggleCodeBlock(target)
    : toggleInlineMarker(CODE_MARKER)(target);
};

/**
 * Replaces the main selection with a two-column table and puts the cursor in
 * its first header cell. A table has to start its own block, so blank lines
 * separate it from text around it.
 */
export const insertTable: StateCommand = ({ state, dispatch }) => {
  const main = state.selection.main;
  const startLine = state.doc.lineAt(main.from);
  const endLine = state.doc.lineAt(main.to);
  const textBefore = state.sliceDoc(startLine.from, main.from).trim() !== "";
  const lineAbove = startLine.number > 1 ? state.doc.line(startLine.number - 1) : null;
  const textAfter = state.sliceDoc(main.to, endLine.to).trim() !== "";
  const lineBelow = endLine.number < state.doc.lines ? state.doc.line(endLine.number + 1) : null;
  const lead = textBefore ? "\n\n" : lineAbove && lineAbove.text.trim() !== "" ? "\n" : "";
  const trail = textAfter ? "\n\n" : lineBelow && lineBelow.text.trim() !== "" ? "\n" : "";
  const cell = main.from + lead.length + 2;
  dispatch(
    state.update({
      changes: { from: main.from, to: main.to, insert: `${lead}${TABLE_TEMPLATE}${trail}` },
      selection: EditorSelection.cursor(cell),
      scrollIntoView: true,
      userEvent: FORMAT_EVENT,
    }),
  );
  return true;
};

/** Characters that would end or break a Markdown link target. */
const UNSAFE_TARGET = /[ \t\r\n()<>]/g;

/**
 * Markdown for an uploaded image. Brackets and backslashes in the alternative
 * text are escaped, and characters that would end the target are
 * percent-encoded, so any file name and address produce a working image.
 */
export function imageMarkdown(image: UploadedImage): string {
  const alt = image.alt.replace(/[[\]\\]/g, "\\$&");
  const url = image.url.replace(
    UNSAFE_TARGET,
    (character) => `%${character.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0")}`,
  );
  return `![${alt}](${url})`;
}
