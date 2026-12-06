import { EditorSelection, EditorState, type StateCommand, type Transaction } from "@codemirror/state";
import { describe, expect, it } from "vitest";

import {
  BOLD_MARKER,
  BULLET_LIST_PREFIX,
  HEADING_PREFIX,
  ITALIC_MARKER,
  LINK_PLACEHOLDER,
  ORDERED_LIST_PREFIX,
  QUOTE_PREFIX,
  imageMarkdown,
  insertLink,
  insertTable,
  toggleCode,
  toggleInlineMarker,
  toggleLinePrefix,
} from "../components/markdown/formatting";
import { renderMarkdownPreview } from "../utils/markdownPreview";

/** Runs a command on text where [ and ] mark the selection, returning the result marked the same way. */
function apply(command: StateCommand, marked: string): string {
  const anchor = marked.indexOf("[");
  const head = marked.indexOf("]") - 1;
  const doc = marked.replace("[", "").replace("]", "");
  let state = EditorState.create({ doc, selection: EditorSelection.range(anchor, head) });
  const handled = command({
    state,
    dispatch: (transaction: Transaction) => {
      state = transaction.state;
    },
  });
  expect(handled).toBe(true);
  const { from, to } = state.selection.main;
  const text = state.doc.toString();
  return `${text.slice(0, from)}[${text.slice(from, to)}]${text.slice(to)}`;
}

describe("Markdown formatting commands", () => {
  it("wraps a selection in bold markers and keeps the text selected", () => {
    expect(apply(toggleInlineMarker(BOLD_MARKER), "say [hello] now")).toBe("say **[hello]** now");
  });

  it("removes bold markers around or inside the selection", () => {
    expect(apply(toggleInlineMarker(BOLD_MARKER), "say **[hello]** now")).toBe("say [hello] now");
    expect(apply(toggleInlineMarker(BOLD_MARKER), "say [**hello**] now")).toBe("say [hello] now");
  });

  it("puts the cursor inside an empty pair when nothing is selected", () => {
    expect(apply(toggleInlineMarker(ITALIC_MARKER), "a []b")).toBe("a *[]*b");
  });

  it("italicizes part of a word so that it renders as emphasis", () => {
    const marked = apply(toggleInlineMarker(ITALIC_MARKER), "foo[bar]baz");
    expect(marked).toBe("foo*[bar]*baz");
    expect(renderMarkdownPreview(marked.replace("[", "").replace("]", ""))).toBe(
      "<p>foo<em>bar</em>baz</p>\n",
    );
  });

  it("tells italic and bold apart within a run of asterisks", () => {
    const italic = toggleInlineMarker(ITALIC_MARKER);
    const bold = toggleInlineMarker(BOLD_MARKER);
    // Bold text is not italic, so italic is added rather than half the bold removed.
    expect(apply(italic, "**[b]**")).toBe("***[b]***");
    expect(apply(italic, "[**b**]")).toBe("*[**b**]*");
    // Three asterisks are both; each toggle takes off only its own marker.
    expect(apply(italic, "***[b]***")).toBe("**[b]**");
    expect(apply(bold, "***[b]***")).toBe("*[b]*");
    expect(apply(italic, "*[b]*")).toBe("[b]");
    expect(apply(italic, "[*b*]")).toBe("[b]");
    expect(apply(bold, "*[b]*")).toBe("***[b]***");
  });

  it("adds and removes a heading marker on the current line", () => {
    expect(apply(toggleLinePrefix(HEADING_PREFIX), "Ti[]tle")).toBe("## Ti[]tle");
    expect(apply(toggleLinePrefix(HEADING_PREFIX), "## Ti[]tle")).toBe("Ti[]tle");
  });

  it("quotes every selected line and skips blank ones", () => {
    expect(apply(toggleLinePrefix(QUOTE_PREFIX), "[one\n\ntwo]")).toBe("> [one\n\n> two]");
  });

  it("numbers selected lines in order and turns bullets into numbers", () => {
    expect(apply(toggleLinePrefix(ORDERED_LIST_PREFIX), "[a\n- b\nc]")).toBe("1. [a\n2. b\n3. c]");
  });

  it("starts a bullet on an empty line with the cursor after the marker", () => {
    expect(apply(toggleLinePrefix(BULLET_LIST_PREFIX), "[]")).toBe("- []");
  });

  it("keeps a nested item's indentation when its bullet is removed", () => {
    expect(apply(toggleLinePrefix(BULLET_LIST_PREFIX), "  - it[]em")).toBe("  it[]em");
  });

  it("does not include the line where a selection ends at its start", () => {
    expect(apply(toggleLinePrefix(QUOTE_PREFIX), "[one\n]two")).toBe("> [one\n]two");
  });

  it("links selected text and selects the placeholder target", () => {
    expect(apply(insertLink, "see [docs] here")).toBe(`see [docs]([${LINK_PLACEHOLDER}]) here`);
  });

  it("turns a selected address into the target of an empty link", () => {
    expect(apply(insertLink, "[https://example.com]")).toBe("[[]](https://example.com)");
  });

  it("uses inline code within a line and a fenced block across lines", () => {
    expect(apply(toggleCode, "run [ls] now")).toBe("run `[ls]` now");
    expect(apply(toggleCode, "[a\nb]")).toBe("```\n[a\nb]\n```");
    expect(apply(toggleCode, "[```\na\n```]")).toBe("[a]");
  });

  it("inserts a table in its own block with the cursor in the first cell", () => {
    expect(apply(insertTable, "Intro[]")).toBe("Intro\n\n| [] |  |\n| --- | --- |\n|  |  |");
  });

  it("escapes image text and encodes characters that would end the target", () => {
    expect(imageMarkdown({ alt: "a [b].png", url: "https://cdn.example/a (1).png" })).toBe(
      "![a \\[b\\].png](https://cdn.example/a%20%281%29.png)",
    );
  });
});
