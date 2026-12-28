//! Markdown 中粘贴时改写为对应的写法：网址、图片网址、表格单元格，以及可编辑的预览中的 HTML
//! 内容。

use super::*;

/// 粘贴处：选区起点所在行中起点之前的文字、终点所在行中终点之后的文字，以及起点的上一行是否
/// 为空（或不存在）。
pub(super) struct Spot {
    before: String,
    after: String,
    blank_above: bool,
}

impl Spot {
    /// 返回放在粘贴处的多块内容 `text`，前后与其他文字各隔一个空行。
    fn block(&self, text: &str) -> String {
        let lead = if !self.before.trim().is_empty() {
            "\n\n"
        } else if !self.blank_above {
            "\n"
        } else {
            ""
        };
        let text = text.trim_end_matches('\n');
        let tail = if self.after.trim().is_empty() {
            ""
        } else {
            "\n\n"
        };
        format!("{lead}{text}{tail}")
    }
}

impl App {
    /// 完整表格粘贴完成后按预览显示，保留源码和真实光标；下一次输入或移动再进入编辑。
    /// 只检查粘贴内容的表头和分隔行，不为粘贴强制解析全文。
    pub(in crate::app) fn paste_with_markdown_preview(
        &mut self,
        text: String,
        paste: impl FnOnce(&mut Self, String),
    ) {
        let before = (self.markdown_live() && starts_table(&text) && self.table_paste_spot())
            .then(|| self.editor.active().map(|doc| (doc.id, doc.revision)))
            .flatten();
        paste(self, text);
        let Some((id, revision)) = before else {
            return;
        };
        let Some(doc) = self
            .editor
            .active()
            .filter(|doc| doc.id == id && doc.revision != revision)
        else {
            return;
        };
        let Some(source) = self.live_caret_source() else {
            return;
        };
        let md = &mut self.preview.markdown;
        md.editing = None;
        md.goal = None;
        md.line_end = None;
        if md.align == Some((id, ModeAlignment::Caret)) {
            md.align = None;
        }
        // 同步版本和位置，避免下一帧把粘贴命令的变化误认为用户正在键入。
        md.followed = Some((id, source, doc.revision));
    }

    /// 正文粘贴或完整替换已有表格；格内输入、代码和多光标继续使用编辑态。
    fn table_paste_spot(&self) -> bool {
        if self.prose_spot().is_some() {
            return true;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if doc.selection.is_empty()
            || !doc.extra_selections().is_empty()
            || self.preview.markdown.checked != Some(doc.revision)
        {
            return false;
        }
        let (Some(rope), Some(parsed)) = (doc.text().rope(), self.preview.markdown.parsed.as_ref())
        else {
            return false;
        };
        let from = rope.char_to_byte(doc.selection.from().min(rope.len_chars()));
        let to = rope.char_to_byte(doc.selection.to().min(rope.len_chars()));
        let i = parsed.leaves.partition_point(|leaf| leaf.range.end <= from);
        parsed
            .leaves
            .get(i)
            .is_some_and(|leaf| leaf.table && from <= leaf.range.start && leaf.range.end <= to)
    }

    /// 返回 Markdown 中粘贴 `content` 时改写成的文字；按普通方式粘贴时为 `None`。
    ///
    /// - 选中一行之内的文字后粘贴网址：`[文字](网址)`；选中的文字本身是网址时不改写。
    /// - 没有选区时粘贴图片网址：`![](网址)`。
    /// - 粘贴表格单元格（见 `cells::from_tsv`）：单独成块的 GFM 表格。
    pub(in crate::app) fn markdown_paste(&self, content: &str) -> Option<String> {
        let doc = self.editor.active()?;
        let is_url = super::writing::is_url;
        let url = content.trim();
        let rope = doc.text().rope()?;
        let chars = rope.len_chars();
        let (from, to) = (
            doc.selection.from().min(chars),
            doc.selection.to().min(chars),
        );
        let selected = rope.slice(from..to).to_string();
        let table = winc_preview::markdown::cells::from_tsv(content).filter(|_| from == to);
        let link = is_url(url)
            && !selected.is_empty()
            && !selected.contains(['\n', '`'])
            && !is_url(selected.trim());
        let image = is_url(url) && selected.is_empty() && super::writing::is_image_url(url);
        if table.is_none() && !link && !image {
            return None;
        }
        let spot = self.prose_spot()?;
        if let Some(table) = table {
            return Some(spot.block(&table));
        }
        let text = if image { "" } else { selected.as_str() };
        Some(winc_preview::markdown::paragraph::link(text, Some(url), image).0)
    }

    /// 只在可插入 Markdown 的正文位置恢复复制时记录的结构，行内片段不另起段落。
    pub(in crate::app) fn markdown_source_paste(&self, text: &str) -> Option<String> {
        if self.editor.active()?.preview_kind() != Some(PreviewKind::Markdown) {
            return None;
        }
        let (source, block) = self.clipboard.markdown(text)?;
        let spot = self.prose_spot()?;
        Some(if block { spot.block(&source) } else { source })
    }

    /// 返回 Markdown 中粘贴剪贴板 HTML 时写成的 Markdown；不在 Markdown 正文位置、HTML 没有结构，
    /// 或不如同时放在剪贴板里的纯文本 `text` 完整时为 `None`。
    ///
    /// 只有一段文字时就地插入，有多块时单独成块；需要原样粘贴纯文本时可使用「粘贴为纯文本」。
    pub(in crate::app) fn markdown_html_paste(&mut self, text: &str) -> Option<String> {
        if self.clipboard.holds_editor_html(text) {
            return None;
        }
        let spot = self.prose_spot()?;
        let html = self.clipboard.html()?;
        let converted = winc_preview::markdown::from_html::from_html(&html);
        if !converted.rich || cut_short(&converted.plain, text) {
            return None;
        }
        let body = converted.text.trim_end();
        let starts_block = ["#", "- ", "> ", "|", "```", "$$", "---", "!["]
            .iter()
            .any(|p| body.starts_with(p))
            || body
                .split_once(". ")
                .is_some_and(|(n, _)| n.chars().all(|c| c.is_ascii_digit()));
        match !body.contains('\n') && !starts_block {
            true => Some(body.to_owned()),
            false => Some(spot.block(&converted.text)),
        }
    }

    /// 粘贴为纯文本：原样插入剪贴板中的文字，不把网址、表格和网页内容改写为 Markdown 的写法，
    /// 也不把文件、图片写成链接；其余同普通的粘贴（见 `App::paste_text_as`）。
    pub(in crate::app) fn paste_plain(&mut self) {
        if let Some(text) = self.clipboard_text() {
            self.paste_text_as(text, false);
        }
    }

    /// 返回光标处的粘贴处；不是 Markdown 文档、有多个选区，或光标在代码块、公式、HTML 块、
    /// 行内代码中时为 `None`。
    pub(super) fn prose_spot(&self) -> Option<Spot> {
        let doc = self.editor.active()?;
        if doc.preview_kind() != Some(PreviewKind::Markdown) || !doc.extra_selections().is_empty() {
            return None;
        }
        let rope = doc.text().rope()?;
        let from = doc.selection.from().min(rope.len_chars());
        let (from, line) = (rope.char_to_byte(from), rope.char_to_line(from));
        let start = rope.line_to_byte(line);
        let before = rope.byte_slice(start..from).to_string();
        if winc_preview::markdown::paragraph::in_code(&before) {
            return None;
        }
        // 有当前版本的解析结果时按其判断所在的块，否则只按之前的围栏行判断代码块。
        if self.preview.markdown.doc == Some(doc.id)
            && self.preview.markdown.checked == Some(doc.revision)
            && let Some(parsed) = self.preview.markdown.parsed.as_ref()
        {
            let i = parsed.leaves.partition_point(|l| l.range.start <= from);
            if let Some(leaf) = i.checked_sub(1).map(|i| &parsed.leaves[i])
                && leaf.range.contains(&from)
                && !leaf.prose
            {
                return None;
            }
        } else if self.preview.markdown.inside_fence(doc, rope, line) {
            return None;
        }
        let to = doc.selection.to().min(rope.len_chars());
        let end = rope.line_to_byte((rope.char_to_line(to) + 1).min(rope.len_lines()));
        let to = rope.char_to_byte(to);
        let after = rope.byte_slice(to.max(start).min(end)..end).to_string();
        let blank_above = line == 0 || rope.line(line - 1).to_string().trim().is_empty();
        Some(Spot {
            before,
            after,
            blank_above,
        })
    }
}

/// GFM 表格至少有匹配列数的表头与分隔行；单列也必须有管道才能区别于 Setext 标题。
fn starts_table(text: &str) -> bool {
    use winc_preview::markdown::cells;

    let mut lines = text.lines().skip_while(|line| line.trim().is_empty());
    let (Some(header), Some(delimiter)) = (lines.next(), lines.next()) else {
        return false;
    };
    let (Some(header), Some(delimiter)) = (table_paste_row(header), table_paste_row(delimiter))
    else {
        return false;
    };
    let headers = cells::cells(header);
    let piped = headers.len() > 1
        || header.starts_with('|')
        || headers
            .last()
            .is_some_and(|cell| cell.segment.end < header.trim_end().len());
    piped && cells::is_delimiter(delimiter) && headers.len() == cells::cells(delimiter).len()
}

/// 引用可包含表格，但每层的四空格或制表符缩进仍是代码，不能先 trim 掉。
fn table_paste_row(line: &str) -> Option<&str> {
    let (quote, indent) = winc_preview::markdown::enter::margins(line);
    (indent < 4 && !line[quote..quote + indent].contains('\t')).then_some(&line[quote + indent..])
}

/// HTML 中的文字 `html`（已去掉空白）是否只是纯文本 `text` 的开头一段。
///
/// 写入剪贴板的程序可能把 HTML 片段的范围按字符而不是按字节计算，内容含非 ASCII 字符时片段的
/// 结尾提前，后面的内容被截掉；这时只能用完整的纯文本。
fn cut_short(html: &str, text: &str) -> bool {
    let mut text = text.chars().filter(|c| !c.is_whitespace());
    let mut html = html.chars();
    loop {
        match (html.next(), text.next()) {
            (Some(a), Some(b)) if a == b => {}
            // HTML 先结束，纯文本还有内容：截短了。
            (None, Some(_)) => return true,
            _ => return false,
        }
    }
}
