/** Letters of Arabic, Hebrew, Syriac, Thaana, N'Ko, and their presentation forms. */
const RTL_LETTER = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc]/;
const ANY_LETTER = /\p{L}/u;

/**
 * Direction of a block's own text by its first letter, as `dir="auto"` would
 * decide it. Containers cannot use `auto` once their children carry their own
 * direction, because the browser then skips those children and finds no text.
 */
export function firstLetterDirection(text: string): "rtl" | "ltr" | null {
  for (const ch of text) {
    if (!ANY_LETTER.test(ch)) continue;
    return RTL_LETTER.test(ch) ? "rtl" : "ltr";
  }
  return null;
}

/**
 * Gives every block of rendered Markdown the direction of its own text, so an
 * English paragraph in an Arabic post and the reverse both read correctly.
 * Blocks that hold only inline text use `auto`; those that hold other blocks,
 * such as lists, items with paragraphs, tables, and quotes, take an explicit
 * direction from their first letter. Code is left to prose.css, which keeps it
 * left to right.
 */
export function applyBlockDirections(root: HTMLElement): void {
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
