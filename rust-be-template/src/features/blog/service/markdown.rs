//! Markdown rendering for blog posts.

/// Renders post Markdown to the HTML stored with the post.
///
/// GitHub Flavored Markdown tables, strikethrough, task lists and bare links
/// are enabled because the browser editor offers and previews them; without
/// them a table written in the editor would publish as a paragraph of pipes.
/// Raw HTML stays omitted and unsafe link schemes stay scrubbed, which are
/// comrak's defaults, so author Markdown cannot inject markup or script.
pub fn render_post_markdown(source: &str) -> String {
    let mut options = comrak::Options::default();
    options.extension.table = true;
    options.extension.strikethrough = true;
    options.extension.tasklist = true;
    options.extension.autolink = true;
    comrak::markdown_to_html(source, &options)
}

#[cfg(test)]
mod tests {
    use super::render_post_markdown;

    #[test]
    fn renders_tables() {
        let html = render_post_markdown("| a | b |\n| --- | --- |\n| 1 | 2 |\n");
        assert!(html.contains("<table>"), "{html}");
        assert!(html.contains("<td>2</td>"), "{html}");
    }

    #[test]
    fn renders_strikethrough_task_lists_and_bare_links() {
        let html = render_post_markdown("~~gone~~\n\n- [x] done\n\nsee https://example.com\n");
        assert!(html.contains("<del>gone</del>"), "{html}");
        assert!(html.contains("type=\"checkbox\""), "{html}");
        assert!(html.contains("<a href=\"https://example.com\">"), "{html}");
    }

    #[test]
    fn omits_raw_html_and_unsafe_links() {
        let html = render_post_markdown(
            "<script>alert(1)</script>\n\n[x](javascript:alert(1)) <img src=x onerror=alert(1)>\n",
        );
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(!html.contains("onerror"), "{html}");
    }
}
