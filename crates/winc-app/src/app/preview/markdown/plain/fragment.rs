//! 从当前解析树裁剪预览选区。所有格式共用同一个范围；只有完整的块才能直接使用原文。

use std::fmt::Write;
use std::ops::Range;

use winc_preview::markdown::{Block, IMAGE_MARK, Inline, Markdown, Style};

use super::super::writing::is_url;

pub(super) struct Fragment {
    pub plain: String,
    pub html: String,
    pub source: Option<(String, bool)>,
}

/// 限制富文本的额外分配；大选区仍可按普通文本复制。
const RICH_LIMIT: usize = 8 << 20;

pub(super) fn fragment(
    parsed: &Markdown,
    rope: &ropey::Rope,
    selected: Range<usize>,
) -> Option<Fragment> {
    if selected.is_empty() || selected.len() > RICH_LIMIT || parsed.len != rope.len_bytes() {
        return None;
    }
    let mut out = Render::default();
    let mut source = None::<Range<usize>>;
    let mut blocks = 0;
    let mut standalone = false;
    let mut exact = true;
    for (block, range) in parsed.blocks.iter().zip(&parsed.ranges) {
        if range.end <= selected.start || selected.end <= range.start || range.is_empty() {
            continue;
        }
        if range.len() > RICH_LIMIT {
            return None;
        }
        let local = selected.start.saturating_sub(range.start)..selected.end - range.start;
        let before = out.html.len();
        out.block(block, &local);
        if out.html.len() > RICH_LIMIT || out.plain.len() > RICH_LIMIT {
            return None;
        }
        if before == out.html.len() {
            continue;
        }
        blocks += 1;
        standalone |= !matches!(block, Block::Paragraph(_));
        // 脚注可能被重排；不把跨过的未选中文字、注释或引用定义混进原文。
        if let Some(span) = &mut source {
            exact &= span.end <= range.start
                && rope
                    .get_byte_slice(span.end..range.start)
                    .is_some_and(|gap| gap.chars().all(char::is_whitespace));
            span.end = range.end;
        } else {
            source = Some(range.clone());
        }
    }
    if out.html.is_empty() || out.plain.is_empty() {
        return None;
    }
    let block = standalone || blocks > 1;
    let source = source
        .filter(|span| exact && !out.clipped && span.len() <= RICH_LIMIT)
        .and_then(|span| {
            let mut raw = rope.get_byte_slice(span.clone())?.to_string();
            raw.truncate(raw.trim_end_matches(['\r', '\n']).len());
            // 不能仅凭可见文字的范围，推断隐藏的 HTML 也被选中了。
            if raw.is_empty()
                || raw.contains("<!--")
                || raw.contains('\0')
                || (raw.contains('<')
                    && (selected.start > span.start || selected.end < span.start + raw.len()))
            {
                return None;
            }
            (block || raw != out.plain).then_some((raw, block))
        });
    Some(Fragment {
        plain: out.plain,
        html: out.html,
        source,
    })
}

#[derive(Default)]
struct Render {
    plain: String,
    html: String,
    clipped: bool,
}

impl Render {
    fn newline(&mut self) {
        if !self.plain.is_empty() && !self.plain.ends_with('\n') {
            self.plain.push('\n');
        }
    }

    fn children(&mut self, blocks: &[Block], selected: &Range<usize>) {
        for block in blocks {
            self.block(block, selected);
        }
    }

    fn block(&mut self, block: &Block, selected: &Range<usize>) {
        if self.html.len() > RICH_LIMIT {
            return;
        }
        let start = self.html.len();
        let plain = self.plain.len();
        self.newline();
        match block {
            Block::Paragraph(line) | Block::Heading(_, line) => {
                let full = self.inline(line, selected);
                if start != self.html.len() {
                    if let Block::Heading(level, _) = block
                        && full
                    {
                        self.html.insert_str(start, &format!("<h{level}>"));
                        let _ = write!(self.html, "</h{level}>");
                    } else {
                        self.html.insert_str(start, "<p>");
                        self.html.push_str("</p>");
                    }
                }
            }
            Block::Code { lang, text, map } => {
                let part = clip(text, selected, |at| map.char_source(at));
                self.clipped |= part != text.as_str();
                if !part.is_empty() {
                    self.html.push_str("<pre><code");
                    if !lang.is_empty() {
                        self.html.push_str(" class=\"language-");
                        escape(&mut self.html, lang);
                        self.html.push('"');
                    }
                    self.html.push('>');
                    escape(&mut self.html, &part);
                    self.html.push_str("</code></pre>");
                    self.plain.push_str(&part);
                }
            }
            Block::Quote(_, children) => {
                self.children(children, selected);
                if start != self.html.len() {
                    self.html.insert_str(start, "<blockquote>");
                    self.html.push_str("</blockquote>");
                }
            }
            Block::List(number, items) => {
                for item in items {
                    let at = self.html.len();
                    self.children(&item.blocks, selected);
                    if at != self.html.len() {
                        let tag = match item.task {
                            Some(true) => "<li><input type=\"checkbox\" checked disabled>",
                            Some(false) => "<li><input type=\"checkbox\" disabled>",
                            None => "<li>",
                        };
                        self.html.insert_str(at, tag);
                        self.html.push_str("</li>");
                    }
                }
                if start != self.html.len() {
                    if let Some(n) = number {
                        self.html.insert_str(start, &format!("<ol start=\"{n}\">"));
                        self.html.push_str("</ol>");
                    } else {
                        self.html.insert_str(start, "<ul>");
                        self.html.push_str("</ul>");
                    }
                }
            }
            Block::Table(_, rows, header) => {
                let mut cells = 0;
                let mut single = String::new();
                for (i, row) in rows.iter().enumerate() {
                    let tag = if i == 0 && *header { "th" } else { "td" };
                    let row_start = self.html.len();
                    let before = cells;
                    self.newline();
                    for cell in row {
                        let at = self.html.len();
                        let text = self.plain.len();
                        self.inline(cell, selected);
                        if at != self.html.len() {
                            if cells == 0 {
                                single.push_str(&self.html[at..]);
                            }
                            if cells > before {
                                self.plain.insert(text, '\t');
                            }
                            cells += 1;
                        }
                        self.html.insert_str(at, &format!("<{tag}>"));
                        let _ = write!(self.html, "</{tag}>");
                    }
                    if cells == before {
                        self.html.truncate(row_start);
                    } else {
                        self.html.insert_str(row_start, "<tr>");
                        self.html.push_str("</tr>");
                    }
                }
                if cells == 1 && self.clipped {
                    self.html.truncate(start);
                    self.html.push_str(&single);
                } else if cells > 0 {
                    self.html.insert_str(start, "<table>");
                    self.html.push_str("</table>");
                }
            }
            Block::Math(tex, at) if selected.contains(at) => {
                self.plain.push_str(tex);
                self.html
                    .push_str("<math display=\"block\"><semantics><mtext>");
                escape(&mut self.html, tex);
                self.html
                    .push_str("</mtext><annotation encoding=\"application/x-tex\">");
                escape(&mut self.html, tex);
                self.html.push_str("</annotation></semantics></math>");
            }
            Block::Rule(Some(at)) if selected.contains(at) => self.html.push_str("<hr>"),
            Block::Footnote(_, children) => self.children(children, selected),
            Block::Details {
                summary,
                blocks,
                open,
            } => {
                self.clipped = true;
                self.inline(summary, selected);
                if *open {
                    self.children(blocks, selected);
                }
            }
            Block::Math(..) | Block::Rule(_) => self.clipped = true,
        }
        if self.html.len() == start {
            self.plain.truncate(plain);
        }
    }

    /// 只有选区覆盖全部可见文字时才带上标题级别。行内样式可以从任意字符处截取。
    fn inline(&mut self, line: &Inline, selected: &Range<usize>) -> bool {
        let mut full = true;
        let mut image_index = 0;
        for (range, style) in line.runs() {
            if self.html.len() > RICH_LIMIT {
                return false;
            }
            let original = &line.text[range.clone()];
            let part = clip(original, selected, |at| {
                line.char_source_of(range.start + at)
            });
            full &= part == original;
            // 一个样式段可以包含多张相邻图片。按原文位置取替代文字，不能错用选区外的图片。
            let mut selected_images =
                original
                    .match_indices(IMAGE_MARK)
                    .enumerate()
                    .filter_map(|(i, (at, _))| {
                        let pos = line.char_source_of(range.start + at)?;
                        if selected.contains(&pos) {
                            line.images.get(image_index + i)
                        } else {
                            None
                        }
                    });
            if part.is_empty() {
                image_index += original.matches(IMAGE_MARK).count();
                continue;
            }
            let url = style
                .link
                .checked_sub(1)
                .and_then(|i| line.links.get(usize::from(i)))
                .filter(|url| is_url(url));
            if let Some(url) = url {
                self.html.push_str("<a href=\"");
                escape(&mut self.html, url);
                self.html.push_str("\">");
            }
            let tags = [
                (Style::MARK, "mark"),
                (Style::STRONG, "strong"),
                (Style::EMPHASIS, "em"),
                (Style::STRIKE, "del"),
                (Style::UNDERLINE, "u"),
                (Style::SUP, "sup"),
                (Style::SUB, "sub"),
                (Style::CODE, "code"),
            ];
            for (flag, tag) in tags {
                if style.has(flag) {
                    let _ = write!(self.html, "<{tag}>");
                }
            }
            for c in part.chars() {
                match c {
                    IMAGE_MARK => {
                        if let Some(image) = selected_images.next() {
                            self.plain.push_str(&image.alt);
                            let url = image.url.as_str();
                            if is_url(url) {
                                self.html.push_str("<img src=\"");
                                escape(&mut self.html, url);
                                self.html.push_str("\" alt=\"");
                                escape(&mut self.html, &image.alt);
                                self.html.push_str("\">");
                            } else {
                                escape(&mut self.html, &image.alt);
                            }
                        }
                    }
                    '\n' => {
                        self.plain.push(c);
                        self.html.push_str("<br>");
                    }
                    _ => {
                        self.plain.push(c);
                        escaped(&mut self.html, c);
                    }
                }
            }
            image_index += original.matches(IMAGE_MARK).count();
            for (flag, tag) in tags.into_iter().rev() {
                if style.has(flag) {
                    let _ = write!(self.html, "</{tag}>");
                }
            }
            if url.is_some() {
                self.html.push_str("</a>");
            }
        }
        self.clipped |= !full;
        full
    }
}

fn clip(text: &str, selected: &Range<usize>, source: impl Fn(usize) -> Option<usize>) -> String {
    text.char_indices()
        .filter_map(|(at, c)| source(at).filter(|s| selected.contains(s)).map(|_| c))
        .collect()
}

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        escaped(out, c);
    }
}

fn escaped(out: &mut String, c: char) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        _ => out.push(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(source: &str, selected: &str) -> Fragment {
        let from = source.find(selected).unwrap();
        let parsed = winc_preview::markdown::parse(source);
        let rope = ropey::Rope::from_str(source);
        fragment(&parsed, &rope, from..from + selected.len()).unwrap()
    }

    #[test]
    fn plain_text_keeps_literal_hashes_and_html_is_escaped() {
        let source = "### 标题\n\n`### <a>&`";
        let part = copy(source, source);
        assert_eq!(part.plain, "标题\n### <a>&");
        assert!(part.html.contains("<code>### &lt;a&gt;&amp;</code>"));
        assert_eq!(part.source, Some((source.to_owned(), true)));
    }

    #[test]
    fn heading_fragment_and_list_have_only_the_selected_content() {
        let part = copy("### 项目计划\n\n正文", "计划");
        assert_eq!(part.plain, "计划");
        assert_eq!(part.html, "<p>计划</p>");
        assert!(part.source.is_none());
        let list = "- 第一项\n- **第二项**";
        let part = copy(list, list);
        assert_eq!(part.plain, "第一项\n第二项");
        assert!(part.html.starts_with("<ul><li>"));
        assert!(part.html.contains("<strong>第二项</strong>"));
        assert_eq!(part.source, Some((list.to_owned(), true)));
    }
}
