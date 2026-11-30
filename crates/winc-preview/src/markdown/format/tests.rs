//! `format` 的测试：添加与移除标记、选区两端的空格、没有选区时的三种情形。

use super::*;

/// 对 `text` 中 `[` 与 `]` 之间的选区（只有 `|` 时为光标）切换 `mark`，返回同样标注的结果。
fn run(text: &str, mark: &str) -> String {
    let (line, selection) = match text.find('|') {
        Some(at) => (text.replace('|', ""), at..at),
        None => {
            let (a, b) = (text.find('[').unwrap(), text.find(']').unwrap() - 1);
            (text.replace(['[', ']'], ""), a..b)
        }
    };
    let t = toggle(&line, selection, mark);
    let mut out = format!(
        "{}{}{}",
        &line[..t.range.start],
        t.text,
        &line[t.range.end..]
    );
    if t.select.is_empty() {
        out.insert(t.select.start, '|');
    } else {
        out.insert(t.select.end, ']');
        out.insert(t.select.start, '[');
    }
    out
}

#[test]
fn selections_gain_and_lose_marks() {
    assert_eq!(run("甲[乙]丙", "**"), "甲**[乙]**丙");
    assert_eq!(run("甲**[乙]**丙", "**"), "甲[乙]丙");
    assert_eq!(run("甲[**乙**]丙", "**"), "甲[乙]丙");
    assert_eq!(run("a [code] b", "`"), "a `[code]` b");
    assert_eq!(run("a `[code]` b", "`"), "a [code] b");
    assert_eq!(run("[旧]", "~~"), "~~[旧]~~");
    // 选区两端的空格留在标记之外：`** 乙 **` 不构成粗体。
    assert_eq!(run("甲[ 乙 ]丙", "**"), "甲 **[乙]** 丙");
}

#[test]
fn italic_and_bold_marks_are_told_apart() {
    // 粗体中的文字切换斜体：再加一层 `*`，不拆掉粗体。
    assert_eq!(run("**[乙]**", "*"), "***[乙]***");
    assert_eq!(run("***[乙]***", "*"), "**[乙]**");
    assert_eq!(run("***[乙]***", "**"), "*[乙]*");
    assert_eq!(run("*[乙]*", "**"), "***[乙]***");
}

#[test]
fn a_caret_inserts_leaves_or_removes_a_pair() {
    assert_eq!(run("甲|乙", "**"), "甲**|**乙");
    assert_eq!(run("甲**|**乙", "**"), "甲|乙");
    assert_eq!(run("**粗|**后", "**"), "**粗**|后");
    assert_eq!(run("|", "`"), "`|`");
}

#[test]
fn highlight_marks_toggle() {
    assert_eq!(run("甲[乙]丙", "=="), "甲==[乙]==丙");
    assert_eq!(run("甲==[乙]==丙", "=="), "甲[乙]丙");
    assert_eq!(run("甲[==乙==]丙", "=="), "甲[乙]丙");
    assert_eq!(run("甲|乙", "=="), "甲==|==乙");
    assert_eq!(run("甲==|==乙", "=="), "甲|乙");
}

#[test]
fn active_marks_are_the_ones_toggle_would_remove() {
    let line = "a **b** *c* ***d*** e";
    let at = |s: &str| line.find(s).unwrap()..line.find(s).unwrap() + s.len();
    assert!(active(line, at("b"), "**"));
    assert!(!active(line, at("b"), "*"));
    assert!(active(line, at("c"), "*"));
    assert!(active(line, at("d"), "**") && active(line, at("d"), "*"));
    assert!(active(line, at("**b**"), "**"));
    assert!(!active(line, at("e"), "**"));
}

#[test]
fn only_closing_marks_are_crossed_at_the_visible_end() {
    for (marked, before) in [
        ("==测试|==", Some("==测试==")),
        ("***==多层|==***", Some("***==多层==***")),
        ("**甲|**==乙==", Some("**甲**")),
        ("==前行\r\n> 后行|==", Some("==前行\r\n> 后行==")),
        ("`` code| ``", Some("`` code ``")),
        ("**|未闭合", None),
        ("==|测试==", None),
        ("`==字面|==`", None),
        (r"\==字面|==", None),
    ] {
        let caret = marked.find('|').unwrap();
        let text = marked.replace('|', "");
        assert_eq!(
            InlineFormats::new(&text).closing(caret),
            before.map(str::len),
            "{marked}"
        );
    }
}

#[test]
fn input_crosses_only_the_hidden_tail_of_parsed_links() {
    for (marked, expected) in [
        (
            "[https://baidu.com|](https://baidu.com)",
            Some("[https://baidu.com](https://baidu.com)"),
        ),
        (
            "[**文档|**](<a(b)> \"标题\") 后文",
            Some("[**文档**](<a(b)> \"标题\")"),
        ),
        ("<https://baidu.com|>", Some("<https://baidu.com>")),
        ("[文|档](url)", None),
        ("[文档|](未闭合", None),
        (r"\[文档|](url)", None),
    ] {
        let caret = marked.find('|').unwrap();
        let text = marked.replace('|', "");
        assert_eq!(
            InlineFormats::for_input(&text).closing(caret),
            expected.map(str::len),
            "{marked}"
        );
    }
}

#[test]
fn copying_complete_formats_uses_both_marks_and_respects_selection_edges() {
    for (marked, expected) in [
        ("==[测试]==", "==测试=="),
        ("==[测]试==", "测"),
        ("***==[多层]==***", "***==多层==***"),
        ("**甲==[乙]==丙**", "==乙=="),
        ("**甲[**==乙]==", "==乙=="),
        ("[**甲**==]乙==", "**甲**"),
        ("==[前行\n后行]==", "==前行\n后行=="),
        ("`` [a b] ``", "`` a b ``"),
        (r"\==[字面]==", "字面"),
    ] {
        let start = marked.find('[').unwrap();
        let end = marked.find(']').unwrap() - 1;
        let text = marked.replace(['[', ']'], "");
        assert_eq!(
            &text[InlineFormats::new(&text).copy_range(start..end)],
            expected,
            "{marked}"
        );
    }
}

#[test]
fn backspace_skips_only_markers_hidden_by_the_preview() {
    for (text, expected) in [
        ("**|测试**", Some(0)),
        ("*|测试*", Some(0)),
        ("__|测试__", Some(0)),
        ("~~|测试~~", Some(0)),
        ("==|测试==", Some(0)),
        ("`|测试`", Some(0)),
        ("***==|测试==***", Some(0)),
        ("前**|测试**", Some("前".len())),
        ("**前文**==|测试==", Some("**前文".len())),
        ("- **|测试**", Some(2)),
        ("> **|测试**", Some(2)),
        ("## **|测试**", Some(3)),
        ("**|未闭合", None),
        ("`==|字面==`", None),
        ("`**|字面**`", None),
        (r"\*|字面", None),
        ("==测试|==", None),
        ("|==测试==", None),
        ("****|", None),
    ] {
        let caret = text.find('|').unwrap();
        let line = text.replace('|', "");
        assert_eq!(before_hidden_marks(&line, caret), expected, "{text}");
    }
}

#[test]
fn deleting_all_visible_content_removes_only_its_emptied_formatting() {
    for (line, removed, expected) in [
        ("**加粗**", "加粗", ""),
        ("**加粗**", "粗", "**加**"),
        ("*文*", "文", ""),
        ("__text__", "text", ""),
        ("~~文~~", "文", ""),
        ("==文==", "文", ""),
        ("`code`", "code", ""),
        ("***==文==***", "文", ""),
        ("**前*文*后**", "文", "**前后**"),
        ("**甲**==乙==", "甲", "==乙=="),
        ("前 **文** 后", "文", "前  后"),
        ("- **文**", "文", "- "),
        ("> ==文==", "文", "> "),
        ("[**文**](url)", "文", "[](url)"),
        ("`==文==`", "文", "`====`"),
        ("**未闭合", "未闭合", "**"),
        (r"\*文\*", "文", r"\*\*"),
        (
            "https://example.com/==文==",
            "文",
            "https://example.com/====",
        ),
    ] {
        let start = line.find(removed).unwrap();
        let (range, _) = HiddenMarks::new(line).deletion(line, start..start + removed.len());
        let actual = format!("{}{}", &line[..range.start], &line[range.end..]);
        assert_eq!(actual, expected, "{line}");
    }
}

#[test]
fn deleting_a_final_word_can_keep_remaining_whitespace_outside_the_format() {
    for (line, expected) in [
        ("**foo bar**", Some("**foo** ")),
        ("*foo bar*", Some("*foo* ")),
        ("~~foo bar~~", Some("~~foo~~ ")),
        ("==foo bar==", Some("==foo== ")),
        ("**foo *bar***", Some("**foo** ")),
        ("**foo bar**==next==", Some("**foo** ==next==")),
        ("**foo bar baz**", None),
        ("`foo bar`", None),
        ("`**foo bar**`", None),
        ("https://example.com/==foo bar==", None),
    ] {
        let at = line.find("bar").unwrap();
        let (range, closing) = HiddenMarks::new(line).deletion(line, at..at + 3);
        let actual = closing.map(|end| {
            let before = line[..range.start].trim_end().len();
            format!(
                "{}{}{}{}",
                &line[..before],
                &line[range.end..end],
                &line[before..range.start],
                &line[end..]
            )
        });
        assert_eq!(actual.as_deref(), expected, "{line}");
    }
}
