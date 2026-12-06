import { describe, expect, it } from "vitest";

import { renderMarkdownPreview } from "../utils/markdownPreview";

describe("Markdown preview rendering", () => {
  it("renders GitHub Flavored Markdown the way published posts are rendered", () => {
    const html = renderMarkdownPreview(
      "| a | b |\n| --- | --- |\n| 1 | 2 |\n\n~~gone~~\n\n- [x] done\n\nsee https://example.com\n",
    );
    expect(html).toContain("<table>");
    expect(html).toContain("<del>gone</del>");
    expect(html).toMatch(/<input[^>]*type="checkbox"/);
    expect(html).toContain('<a href="https://example.com">');
  });

  it("removes scripts, event attributes, and javascript: links", () => {
    const html = renderMarkdownPreview(
      '<script>alert(1)</script>\n\n[click](javascript:alert(1)) <img src="x" onerror="alert(1)">\n',
    );
    expect(html).not.toContain("<script");
    expect(html).not.toContain("javascript:");
    expect(html).not.toContain("onerror");
    expect(html).toContain(">click</a>");
  });

  it("leaves raw HTML out, as the server does", () => {
    expect(renderMarkdownPreview("<b>bold</b> text")).toBe("<p>bold text</p>\n");
  });
});
