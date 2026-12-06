import DOMPurify from "dompurify";
import { Marked } from "marked";

/**
 * Parser for the post editor's preview, set up to match how the server renders
 * a saved post with comrak: GitHub Flavored Markdown (tables, strikethrough,
 * task lists, and bare links), no hard line breaks for single newlines, and
 * raw HTML left out, since the server omits it from published posts too.
 */
const previewParser = new Marked({
  async: false,
  gfm: true,
  breaks: false,
  renderer: {
    html: () => "",
  },
});

/**
 * Renders post Markdown to HTML that is safe to insert into the page. The
 * result is sanitized with the same DOMPurify profile the post page applies to
 * published posts, so a script, an event attribute, or a `javascript:` link in
 * the source never reaches the document.
 */
export function renderMarkdownPreview(source: string): string {
  const html = previewParser.parse(source, { async: false });
  return DOMPurify.sanitize(html, { USE_PROFILES: { html: true } });
}
