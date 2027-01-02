//! 文件内查找与替换的测试：大小写折叠、字符偏移、跨行匹配、整词、回退到 `fancy-regex`，
//! 以及文档改动与结果达到上限之后继续搜索。

use super::*;
use crate::Command;

fn query(text: &str) -> Search {
    Search {
        query: text.into(),
        ..Default::default()
    }
}

#[test]
fn case_insensitive_and_wraps() {
    let doc = Document::from_text(DocumentId(1), "Foo foo\nFOO");
    let mut search = query("foo");
    search.update(&doc);
    assert!(search.is_complete());
    assert_eq!(search.matches(), &[(0, 3), (4, 7), (8, 11)]);
    assert_eq!(search.lines(), &[0, 1]);
    assert_eq!(search.next_from(5, false), Some((8, 11)));
    assert_eq!(search.next_from(9, false), Some((0, 3)));
    assert_eq!(search.next_from(4, true), Some((0, 3)));
    assert_eq!(search.next_from(0, true), Some((8, 11)));

    search.case_sensitive = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(4, 7)]);
}

#[test]
fn char_offsets_with_multibyte_text() {
    let doc = Document::from_text(DocumentId(1), "中文 abc 中文\n文");
    let mut search = query("文");
    search.update(&doc);
    assert_eq!(search.matches(), &[(1, 2), (8, 9), (10, 11)]);
    assert_eq!(search.matches_in(2, 10), &[(8, 9)]);
    assert_eq!(search.matches_in(0, 100).len(), 3);
    assert!(search.matches_in(3, 8).is_empty());

    let doc = Document::from_text(DocumentId(1), "ÄRGER ärger");
    let mut search = query("Ärger");
    search.update(&doc);
    assert_eq!(search.matches(), &[(0, 5), (6, 11)]);
}

#[test]
fn zero_width_anchors_include_crlf_and_the_final_empty_line() {
    let mut doc = Document::from_text(DocumentId(1), "中a\r\n\r\nx\n");
    let mut search = query("^");
    search.regex = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(0, 0), (4, 4), (6, 6), (8, 8)]);
    assert_eq!(search.lines(), &[0, 1, 2, 3]);

    search.query = "$".into();
    search.update(&doc);
    assert_eq!(search.matches(), &[(2, 2), (4, 4), (7, 7), (8, 8)]);
    assert_eq!(search.matches_in(0, 2), &[(2, 2)]);
    assert_eq!(search.matches_in(4, 4), &[(4, 4)]);
    assert_eq!(search.matches_in(8, 8), &[(8, 8)]);

    search.query = "^$".into();
    search.update(&doc);
    assert_eq!(search.matches(), &[(4, 4), (8, 8)]);
    assert_eq!(search.lines(), &[1, 3]);
    assert!(doc.filter_lines(Some(search.lines()), search.searched_lines()));
    assert_eq!((doc.line_of_row(0), doc.line_of_row(1)), (1, 3));
}

#[test]
fn zero_width_navigation_cycles_in_both_directions() {
    let doc = Document::from_text(DocumentId(1), "test\n1231\nsafas");
    let mut search = query("^");
    search.regex = true;
    search.update(&doc);
    let mut selection = Selection::point(0);
    for (backwards, expected) in [
        (false, 0),
        (false, 5),
        (false, 10),
        (false, 0),
        (true, 10),
        (true, 5),
        (true, 0),
    ] {
        let pos = search.navigation_start(selection, backwards);
        assert_eq!(search.next_from(pos, backwards), Some((expected, expected)));
        selection = Selection::point(expected);
    }
}

#[test]
fn zero_width_mode_changes_recompile_the_search() {
    let doc = Document::from_text(DocumentId(1), "x");
    let mut search = query("(?=x)");
    search.regex = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(0, 0)]);
    search.set_include_empty_matches(false);
    search.update(&doc);
    assert!(search.matches().is_empty());
    search.set_include_empty_matches(true);
    search.update(&doc);
    assert_eq!(search.matches(), &[(0, 0)]);
    assert!(
        TextSearch::new("(?=x)", true, false, true)
            .unwrap()
            .find_all("x")
            .is_empty()
    );
}

#[test]
fn no_early_wrap_while_incomplete() {
    let mut search = query("x");
    search.matches = vec![(10, 11), (50, 51)];
    search.total = 2;
    search.resume = Some(Resume {
        line: 3,
        pos: 60,
        ..Resume::default()
    });

    assert_eq!(search.total_matches(), 2);
    assert!(!search.is_complete());
    assert_eq!(search.next_from(20, false), Some((50, 51)));
    assert_eq!(search.next_from(55, false), None);
    assert_eq!(search.next_from(55, true), Some((50, 51)));
    // 断点是 60，早于 100：100 之前可能还有更近的匹配，不能绕回开头。
    assert_eq!(search.next_from(100, true), None);

    search.resume = None;
    assert_eq!(search.next_from(55, false), Some((10, 11)));
    assert_eq!(search.next_from(5, true), Some((50, 51)));
}

#[test]
fn clearing_an_unfinished_document_preserves_the_query_and_restarts_the_same_document() {
    let doc = Document::from_text(DocumentId(1), "Foo foo\nfoo Foo");
    let mut search = query("foo");
    search.replacement = "replacement".into();
    search.case_sensitive = true;
    search.whole_word = true;
    search.regex = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(4, 7), (8, 11)]);
    // 固定扫描断点，覆盖尚未完成时离开文档的路径，不依赖机器快慢触发时间片暂停。
    search.matches.truncate(1);
    search.lines.truncate(1);
    search.current = Some(0);
    search.resume = Some(Resume {
        line: 1,
        pos: 8,
        ..Default::default()
    });
    search.gave_up = Some(0);
    assert!(!search.is_complete());

    search.clear_document();
    assert!(search.is_complete());
    assert_eq!(search.document(), None);
    assert_eq!(search.current, None);
    assert!(search.matches().is_empty() && search.lines().is_empty());
    assert!(!search.gave_up());
    assert_eq!(search.query, "foo");
    assert_eq!(search.replacement, "replacement");
    assert!(search.case_sensitive && search.whole_word && search.regex);
    assert!(search.compiled.is_some() && search.matcher.is_some());

    search.update(&doc);
    assert!(search.is_complete());
    assert_eq!(search.document(), Some(doc.id));
    assert_eq!(search.matches(), &[(4, 7), (8, 11)]);
    assert_eq!(search.lines(), &[0, 1]);
}

#[test]
fn anchor_selects_containing_match_including_its_end_then_successor_or_wrap() {
    let doc = Document::from_text(DocumentId(1), "甲 foo gap foo 尾");
    let mut search = query("foo");
    search.update(&doc);
    assert_eq!(search.matches(), &[(2, 5), (10, 13)]);
    for (anchor, expected) in [
        (0, (2, 5)),
        (2, (2, 5)),
        (3, (2, 5)),
        (5, (2, 5)),
        (6, (10, 13)),
        (10, (10, 13)),
        (12, (10, 13)),
        (13, (10, 13)),
        (14, (2, 5)),
        (usize::MAX, (2, 5)),
    ] {
        assert_eq!(
            search.select_from_anchor(anchor),
            Some(expected),
            "{anchor}"
        );
        assert_eq!(search.current_match(), Some(expected));
    }
    // 再次按同一固定起点选择，不受之前导航到哪一项影响；旧的前进语义保持不变。
    assert_eq!(search.next_from(3, false), Some((10, 13)));
    assert_eq!(search.select_from_anchor(3), Some((2, 5)));
}

#[test]
fn anchor_prefers_the_match_starting_at_a_shared_boundary() {
    let doc = Document::from_text(DocumentId(1), "foofoo foo");
    let mut search = query("foo");
    search.update(&doc);
    assert_eq!(search.select_from_anchor(3), Some((3, 6)));
    assert_eq!(search.current, Some(1));
    assert_eq!(search.select_from_anchor(6), Some((3, 6)));
    assert_eq!(search.select_from_anchor(7), Some((7, 10)));
}

#[test]
fn anchor_waits_for_unscanned_matches_before_wrapping() {
    let mut search = query("x");
    search.matches = vec![(10, 13), (50, 53)];
    search.total = search.matches.len();
    search.resume = Some(Resume {
        line: 3,
        pos: 60,
        ..Default::default()
    });
    assert_eq!(search.select_from_anchor(11), Some((10, 13)));
    assert_eq!(search.select_from_anchor(13), Some((10, 13)));
    assert_eq!(search.select_from_anchor(20), Some((50, 53)));
    assert_eq!(search.select_from_anchor(55), None);
    assert_eq!(search.select_from_anchor(100), None);
    assert_eq!(search.current_match(), Some((50, 53)));
    search.resume = None;
    assert_eq!(search.select_from_anchor(100), Some((10, 13)));
}

#[test]
fn anchor_at_scan_boundary_waits_to_resolve_adjacent_match_priority() {
    let mut search = query("x");
    search.matches = vec![(10, 20)];
    search.resume = Some(Resume {
        line: 1,
        pos: 20,
        ..Default::default()
    });
    assert_eq!(search.select_from_anchor(19), Some((10, 20)));
    assert_eq!(search.select_from_anchor(20), None);
    // 下一片找到从起点开始的结果，必须选后者，不能提前停留在前一项结尾。
    search.matches.push((20, 23));
    search.resume = Some(Resume {
        line: 2,
        pos: 30,
        ..Default::default()
    });
    assert_eq!(search.select_from_anchor(20), Some((20, 23)));
    // 下一片没有相邻结果时，前一项的精确结尾仍可作为确定的当前匹配。
    search.matches.pop();
    assert_eq!(search.select_from_anchor(20), Some((10, 20)));
}

#[test]
fn anchor_handles_empty_results_and_zero_length_boundaries() {
    let doc = Document::from_text(DocumentId(1), "abc");
    for term in ["", "missing"] {
        let mut search = query(term);
        search.regex = true;
        search.update(&doc);
        assert!(search.matches().is_empty());
        assert_eq!(search.select_from_anchor(1), None);
        assert_eq!(search.current, None);
    }
    let mut search = query("x");
    search.resume = Some(Resume {
        line: 0,
        pos: 0,
        ..Default::default()
    });
    assert_eq!(search.select_from_anchor(0), None);
    // 手工构造窗口以覆盖零长度匹配与相邻匹配的边界。
    search.matches = vec![(1, 3), (3, 3), (5, 6)];
    search.resume = None;
    assert_eq!(search.select_from_anchor(3), Some((3, 3)));
    assert_eq!(search.select_from_anchor(4), Some((5, 6)));
}

#[test]
fn the_frame_after_a_key_leaves_the_search_where_the_key_paused_it() {
    let doc = Document::from_text(DocumentId(1), &"x\n".repeat(1_000_000));
    let mut search = query("x");
    let frame = |search: &mut Search| {
        search.begin_frame();
        search.update(&doc);
        search.end_frame();
        search.searched_lines()
    };
    search.update(&doc);
    let paused = search.searched_lines();
    assert_eq!(frame(&mut search), paused);
    assert!(frame(&mut search) > paused);

    // 按键之后条件又变了：这一帧照常查找新的条件。
    search.update(&doc);
    search.query = "X".into();
    assert!(frame(&mut search) > 0);
}

#[test]
fn plain_text_folds_case_like_regex() {
    // 不区分大小写时，纯文本与正则按相同的 Unicode 简单大小写折叠：Σ、σ、ς 视为同一字母，
    // 开尔文符号视为 k，长 s（ſ）视为 s；İ、ß 没有一对一的折叠，因此不视为 i、ss。
    let text = "Σσς Kk K ſsS İi ß ss 中文 FOO";
    let doc = Document::from_text(DocumentId(1), text);
    for q in ["σ", "k", "s", "i", "ß", "中文 foo", "FOO", "a.b"] {
        let mut plain = query(q);
        plain.update(&doc);
        let mut regex = query(&regex::escape(q));
        regex.regex = true;
        regex.update(&doc);
        assert_eq!(plain.matches(), regex.matches(), "{q}");
    }

    let count = |q: &str| {
        let mut search = query(q);
        search.update(&doc);
        search.matches().len()
    };
    assert_eq!(count("σ"), 3);
    assert_eq!(count("k"), 3);
    assert_eq!(count("s"), 5);
    assert_eq!(count("i"), 1);
    assert_eq!(count("中文 foo"), 1);
    // 区分大小写的纯文本按字节直接查找，`FOO` 只与原文的大写形式匹配。
    let mut exact = query("FOO");
    exact.case_sensitive = true;
    exact.update(&doc);
    assert_eq!(exact.matches().len(), 1);
}

#[test]
fn newlines_in_a_regex_match_across_lines() {
    // 正则里含 `\n`、`\r`、`\W` 时跨行查找，`\n` 能匹配任意一种换行符。
    let doc = Document::from_text(DocumentId(1), "a\r\nb\nc\rd\nx");
    let mut search = query("a\\nb|b\\nc|c\\nd");
    search.regex = true;
    search.update(&doc);
    assert!(search.is_complete());
    assert_eq!(search.matches(), &[(0, 4), (5, 8)]);
    assert_eq!(search.lines(), &[0, 1, 2, 3]);

    // `^`、`$` 仍按行首、行尾匹配；`\W` 也能跨过换行；终点落在换行之后的匹配不计入下一行。
    let mut search = query("^d$|c\\Wd|x\\n?");
    search.regex = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(5, 8), (9, 10)]);
    let mut search = query("b\\n");
    search.regex = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(3, 5)]);
    assert_eq!(search.lines(), &[1]);

    // 替换时 `\n` 换成文档的换行符，分组引用同样展开。
    let mut doc = Document::from_text(DocumentId(1), "key\r\nvalue\r\nkey\r\nother");
    doc.line_ending = winc_core::LineEnding::CrLf;
    let mut search = query("(key)\\n(value)");
    search.regex = true;
    search.replacement = "$2\\n$1".into();
    assert_eq!(search.replace_all(&mut doc), Ok(1));
    assert_eq!(
        doc.text().rope().unwrap().to_string(),
        "value\r\nkey\r\nkey\r\nother"
    );
}

#[test]
fn whole_word() {
    let doc = Document::from_text(DocumentId(1), "foofoo foo foo_bar 中foo a->b");
    let mut search = query("foo");
    search.whole_word = true;
    search.update(&doc);
    // 「foofoo」中第二个 foo 的前一个字符是 o，不满足全字匹配的条件。
    assert_eq!(search.matches(), &[(7, 10)]);

    // 查询文字的两端不是单词字符时，该端不检查。
    search.query = "->".into();
    search.update(&doc);
    assert_eq!(search.matches(), &[(25, 27)]);

    search.query = "FOO".into();
    search.regex = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(7, 10)]);
}

#[test]
fn lookaround_and_backreferences_fall_back_to_fancy_regex() {
    let doc = Document::from_text(
        DocumentId(1),
        "price: $100, cost: $200\nfoo foo bar baz baz\n中文中文",
    );
    let found = |q: &str| {
        let mut search = query(q);
        search.regex = true;
        search.update(&doc);
        assert!(search.error().is_none(), "{q}: {:?}", search.error());
        search.matches().to_vec()
    };
    // 覆盖后顾、前瞻（含否定形式）、反向引用和长度不定的后顾；仍然不区分大小写。
    assert_eq!(found(r"(?<=\$)\d+"), [(8, 11), (20, 23)]);
    assert_eq!(found(r"(?<=PRICE: \$|cost: \$)\d+"), [(8, 11), (20, 23)]);
    assert_eq!(found(r"(?<=\w+: \$)2"), [(20, 21)]);
    assert_eq!(found(r"foo(?! bar)"), [(24, 27)]);
    assert_eq!(found(r"\b(\w+) \1\b"), [(24, 31), (36, 43)]);
    assert_eq!(found(r"(中文)\1"), [(44, 48)]);
    // 语法有误时，错误不能只是 `regex` 给出的「not supported」，应当带上 `fancy-regex` 的具体原因。
    let mut search = query(r"(?<=a");
    search.regex = true;
    search.update(&doc);
    assert!(search.error().is_some_and(|e| !e.contains("not supported")));

    // 含反向引用的查询在替换时同样展开分组引用，两个重复的词都换成第一个分组。
    let mut doc = Document::from_text(DocumentId(1), "foo foo bar baz baz");
    let mut search = query(r"(\w+) \1");
    search.regex = true;
    search.replacement = "$1".into();
    assert_eq!(search.replace_all(&mut doc), Ok(2));
    assert_eq!(doc.text().rope().unwrap().to_string(), "foo bar baz");
}

#[test]
fn regex_search() {
    let doc = Document::from_text(DocumentId(1), "fn main() {}\nFN Helper()\nlet x = 中文12;");
    let mut search = query(r"fn (\w+)\(");
    search.regex = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(0, 8), (13, 23)]);

    search.case_sensitive = true;
    search.update(&doc);
    assert_eq!(search.matches(), &[(0, 8)]);

    // 位置按字符偏移计，不按字节。
    search.query = r"\d+".into();
    search.update(&doc);
    assert_eq!(search.matches(), &[(35, 37)]);

    // 每个字符边界有一处空匹配，搜索也能正常结束。
    search.query = "z*".into();
    search.update(&doc);
    assert_eq!(search.matches().len(), doc.text().end_pos() + 1);
    assert!(search.matches().iter().all(|&(a, b)| a == b));
    assert!(search.is_complete());

    search.query = "(".into();
    search.update(&doc);
    assert!(search.error().is_some());
    assert!(search.matches().is_empty() && search.is_complete());

    search.query = "^let".into();
    search.update(&doc);
    assert!(search.error().is_none());
    assert_eq!(search.matches(), &[(25, 28)]);
}

#[test]
fn replace_current_then_all() {
    let mut doc = Document::from_text(DocumentId(1), "a = 1\nb = 2\nc = 3");
    let mut search = query("=");
    search.replacement = ":".into();

    // 选区不是匹配时不替换。
    assert_eq!(search.replace_current(&mut doc), Ok(false));

    doc.selection = Selection::new(2, 3);
    assert_eq!(search.replace_current(&mut doc), Ok(true));
    assert_eq!(doc.text().substring(0, 17), "a : 1\nb = 2\nc = 3");
    assert_eq!(doc.selection, Selection::point(3));

    assert_eq!(search.replace_all(&mut doc), Ok(2));
    assert_eq!(doc.text().substring(0, 17), "a : 1\nb : 2\nc : 3");

    // 全部替换是一次修改，撤销一次即可恢复。
    doc.execute(Command::Undo, 10, 4);
    assert_eq!(doc.text().substring(0, 17), "a : 1\nb = 2\nc = 3");
}

#[test]
fn replacing_zero_width_anchors_inserts_and_can_be_undone() {
    let original = "甲\r\n\r\ny\n";
    for (pattern, pos, one, all) in [
        ("^", 0, ">甲\r\n\r\ny\n", ">甲\r\n>\r\n>y\n>"),
        ("$", 1, "甲>\r\n\r\ny\n", "甲>\r\n>\r\ny>\n>"),
    ] {
        let mut doc = Document::from_text(DocumentId(1), original);
        let mut search = query(pattern);
        search.regex = true;
        search.replacement = ">".into();
        search.update(&doc);
        let (start, end) = search.next_from(pos, false).unwrap();
        doc.selection = Selection::new(start, end);
        assert_eq!(search.replace_current(&mut doc), Ok(true));
        assert_eq!(doc.text().substring(0, 100), one);
        assert_eq!(doc.selection, Selection::point(pos + 1));
        doc.execute(Command::Undo, 10, 4);
        assert_eq!(doc.text().substring(0, 100), original);

        assert_eq!(search.replace_all(&mut doc), Ok(4));
        assert_eq!(doc.text().substring(0, 100), all);
        doc.execute(Command::Undo, 10, 4);
        assert_eq!(doc.text().substring(0, 100), original);
    }
}

/// 一直搜索到底（每次 `update` 只搜一个时间片）。
fn search_all(search: &mut Search, doc: &Document) {
    search.update(doc);
    while !search.is_complete() {
        search.update(doc);
    }
}

#[test]
fn joined_matches_count_and_replace_beyond_the_cap() {
    let text = "中\r\nx\n".repeat(MAX_MATCHES * 2);
    let mut doc = Document::from_text(DocumentId(1), &text);
    let mut search = query("中\nx");
    search_all(&mut search, &doc);
    assert_eq!(search.total_matches(), MAX_MATCHES * 2);
    assert_eq!(search.matches().len(), MAX_MATCHES);
    assert_eq!(search.matches()[MAX_MATCHES - 1], (49_995, 49_999));
    assert_eq!(search.searched_lines(), MAX_MATCHES * 2);
    search.replacement = "-".into();
    assert_eq!(search.replace_all(&mut doc), Ok(MAX_MATCHES * 2));
    assert_eq!(
        doc.text().substring(0, usize::MAX),
        "-\n".repeat(MAX_MATCHES * 2)
    );
    doc.execute(Command::Undo, 10, 4);
    assert_eq!(doc.text().substring(0, usize::MAX), text);
}

#[test]
fn replace_all_stops_beyond_the_replace_limit() {
    let text = "a\n".repeat(MAX_REPLACE_ALL + 1);
    let mut doc = Document::from_text(DocumentId(1), &text);
    let mut search = query("a");
    search_all(&mut search, &doc);
    assert_eq!(
        search.replace_all(&mut doc),
        Err(t!("editor-replace-all-too-many"))
    );
    assert_eq!(doc.text().substring(0, usize::MAX), text);
}

/// 回归：正则回溯超过上限时，那一行按没有匹配处理，计数和「全部替换」都当作结果完整。
#[test]
fn regex_backtracking_limits_are_reported() {
    let mut doc = Document::from_text(DocumentId(1), &format!("{}bc\naac", "a".repeat(40)));
    // 反向引用把它交给 `fancy-regex`；第一行有 `c`，整块预查放行，`(a|aa)+` 在那一行上的
    // 回溯次数随长度指数增长。
    let mut search = query(r"(a|aa)+\1c");
    search.regex = true;
    search.update(&doc);
    assert!(search.is_complete());
    assert_eq!(search.matches(), &[(43, 46)]);
    assert!(search.gave_up() && !search.exceeds_match_limit());
    search.replacement = "x".into();
    assert_eq!(
        search.replace_all(&mut doc),
        Err(t!("editor-replace-all-gave-up"))
    );
    // 查询变了，从头查找，标记随之清除。
    search.query = "aac".into();
    search.regex = false;
    search.update(&doc);
    assert!(!search.gave_up());
    assert_eq!(search.matches(), &[(43, 46)]);
}

/// 等待窗口填充并重试同一跳转，直到找到匹配或确认没有结果。
fn navigate(
    search: &mut Search,
    doc: &Document,
    pos: usize,
    backwards: bool,
) -> Option<(usize, usize)> {
    loop {
        let found = search.next_from(pos, backwards);
        if found.is_some() || search.is_complete() {
            return found;
        }
        while !search.is_complete() {
            search.update(doc);
        }
    }
}

#[test]
fn navigation_moves_the_window_and_wraps() {
    let mut doc = Document::from_text(DocumentId(1), &"中x\n".repeat(30_001));
    let mut search = query("^");
    search.regex = true;
    search_all(&mut search, &doc);
    for (pos, backwards, index) in [
        (29_998, false, 10_000),
        (30_000, true, 9_999),
        (90_003, false, 30_001),
        (90_004, false, 0),
        (0, true, 30_001),
        (90_003, true, 30_000),
        (0, false, 0),
        (0, true, 30_001),
    ] {
        let point = index * 3;
        assert_eq!(
            navigate(&mut search, &doc, pos, backwards),
            Some((point, point))
        );
        assert_eq!(search.current, Some(index));
        assert_eq!(search.current_match(), Some((point, point)));
        assert!(search.matches().len() <= MAX_MATCHES);
        assert_eq!(search.lines().len(), MAX_MATCHES);
        assert_eq!(search.lines().last(), Some(&(MAX_MATCHES - 1)));
        assert_eq!(search.searched_lines(), MAX_MATCHES);
        assert_eq!(search.total_matches(), 30_002);
    }
    doc.set_primary(Selection::point(0));
    doc.execute(Command::Insert("x\n".into()), 10, 4);
    search_all(&mut search, &doc);
    assert_eq!(search.base, 0);
    assert_eq!(search.current, None);
    assert_eq!(search.total_matches(), 30_003);
    assert_eq!(&search.matches()[..3], &[(0, 0), (2, 2), (5, 5)]);
}

#[test]
fn anchors_find_matches_across_window_boundaries() {
    let doc = Document::from_text(DocumentId(1), &"中xx".repeat(30_001));
    let mut search = query("xx");
    search_all(&mut search, &doc);
    for (anchor, index) in [
        (60_002, 20_000),
        (30_001, 10_000),
        (90_003, 30_000),
        (usize::MAX, 0),
    ] {
        let start = index * 3 + 1;
        let mut found = None;
        for _ in 0..8 {
            found = search.select_from_anchor(anchor);
            if found.is_some() {
                break;
            }
            while !search.is_complete() {
                search.update(&doc);
            }
        }
        assert_eq!(found, Some((start, start + 2)));
        assert_eq!(search.current, Some(index));
    }
}

#[test]
fn joined_navigation_refills_at_document_char_offsets() {
    let doc = Document::from_text(DocumentId(1), &"中\r\nx\n".repeat(20_001));
    let mut search = query("中\nx");
    search_all(&mut search, &doc);
    assert_eq!(
        navigate(&mut search, &doc, 0, true),
        Some((100_000, 100_004))
    );
    assert_eq!(search.current, Some(20_000));
    assert_eq!(navigate(&mut search, &doc, 100_004, false), Some((0, 4)));
    assert_eq!(search.current, Some(0));
}

#[test]
fn visible_range_refills_without_changing_the_current_match_or_filter() {
    let doc = Document::from_text(DocumentId(1), &"x\n".repeat(30_000));
    let mut search = query("x");
    search_all(&mut search, &doc);
    assert_eq!(search.next_from(0, false), Some((0, 1)));

    search.follow_visible_range(49_998, 50_004);
    assert!(search.is_counted());
    assert!(!search.is_complete());
    search_all(&mut search, &doc);
    assert_eq!(
        search.matches_in(49_998, 50_004),
        &[(49_998, 49_999), (50_000, 50_001), (50_002, 50_003)]
    );
    assert_eq!(search.current, Some(0));
    assert_eq!(search.current_match(), Some((0, 1)));
    assert_eq!(search.lines().last(), Some(&(MAX_MATCHES - 1)));
    assert_eq!(search.searched_lines(), MAX_MATCHES);

    search.follow_visible_range(49_998, 50_004);
    assert!(search.is_complete());
    search.follow_visible_range(0, 10);
    search_all(&mut search, &doc);
    assert_eq!(search.base, 0);
    assert_eq!(search.matches_in(0, 10).len(), 5);
}

/// 含换行符的纯文本查询：`\r\n` 和 `\n` 的行都能匹配，一处匹配跨过换行；替换文字中的换行符按
/// 文档的换行符写入。
#[test]
fn a_query_with_line_breaks_matches_any_line_ending() {
    let mut doc = Document::from_text(DocumentId(1), "x\r\nfoo\r\nBar\r\ny\nfoo\nbar\nz");
    doc.line_ending = winc_core::LineEnding::CrLf;
    let mut search = query("foo\nbar");
    search.update(&doc);
    assert!(search.is_complete());
    assert_eq!(search.matches(), &[(3, 11), (15, 22)]);
    assert_eq!(search.lines(), &[1, 2, 4, 5]);

    search.replacement = "1\n2".into();
    assert_eq!(search.replace_all(&mut doc), Ok(2));
    assert_eq!(
        doc.text().rope().unwrap().to_string(),
        "x\r\n1\r\n2\r\ny\n1\r\n2\nz"
    );
}

/// 回归：大文件按 128 KiB 整块预筛跳过无候选块后，跨块半行、多字节字符偏移和含独立 `\r` 的正则
/// 匹配结果仍与逐行 `Rope` 完全一致。
#[test]
fn large_text_filtered_scan_matches_rope_across_chunks_and_lone_cr() {
    use crate::document::large::LargeText;

    let filler = "中文填充文本_0123456789_abcdefghijklmnopqrstuvwxyz\n";
    let mut raw = String::new();
    // 先铺满超过一整块（> 128 KiB），让块跳过路径与跨块 carry 同时命中。
    while raw.len() < 131_050 {
        raw.push_str(filler);
    }
    // 故意让 `NEEDLE` 横跨 128 KiB 块边界（131_072）。
    raw.push_str("prefix_NEEDLE_suffix\n");
    // 再跳过一整块无命中区，核对跳过后的行号与字符偏移。
    let mark = raw.len();
    while raw.len() - mark < 150_000 {
        raw.push_str(filler);
    }
    raw.push_str("tail_needle_end\n");
    raw.push_str("lone_cr_a\rb_end\n");

    let path = std::env::temp_dir().join(format!(
        "winc-search-large-filtered-{}.txt",
        std::process::id()
    ));
    std::fs::write(&path, raw.as_bytes()).unwrap();
    let large = LargeText::open(std::fs::File::open(&path).unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let rope = ropey::Rope::from_str(&raw);

    let make = |q: &str, regex: bool| {
        let mut search = query(q);
        search.regex = regex;
        search.ensure_matcher();
        search
    };

    let mut large_lit = make("needle", false);
    large_lit.scan_lines(&large, Resume::default(), Duration::MAX);
    let mut rope_lit = make("needle", false);
    rope_lit.scan_lines(&rope, Resume::default(), Duration::MAX);
    assert_eq!(large_lit.total_matches(), 2);
    assert_eq!(large_lit.matches(), rope_lit.matches());
    assert_eq!(large_lit.lines(), rope_lit.lines());

    // 独立 `\r` 行：大文件按 `\n` 分行（不像 `Rope` 把 `\r` 也当换行），整块预筛必须退回逐行匹配，
    // `.` 仍能匹配独立 `\r` 且字符偏移准确。
    let mut large_cr = make(r"a.b", true);
    large_cr.scan_lines(&large, Resume::default(), Duration::MAX);
    let cr_byte = raw.find("a\rb").unwrap();
    let cr_char = raw[..cr_byte].chars().count();
    let cr_line = raw[..cr_byte].bytes().filter(|&b| b == b'\n').count();
    assert_eq!(large_cr.total_matches(), 1);
    assert_eq!(large_cr.matches(), &[(cr_char, cr_char + 3)]);
    assert_eq!(large_cr.lines(), &[cr_line]);
}

fn background_job(search: &mut Search, doc: &mut Document) -> Box<ReplaceAllJob> {
    let ReplaceAll::Background(job) = search.start_replace_all(doc).unwrap() else {
        panic!("应在后台构造候选文本");
    };
    job
}

#[test]
fn replace_windows_keep_newlines_and_undo_all_cursors_together() {
    let n = MAX_MATCHES * 2 + 1;
    let original = "前甲\r\n乙后\r\n".repeat(n);
    let mut doc = Document::from_text(DocumentId(1), &original);
    doc.line_ending = winc_core::LineEnding::CrLf;
    let cursors = vec![Selection::point(1), Selection::point(9)];
    doc.set_selections(cursors.clone(), 0);
    let mut search = query("甲\n乙");
    search.replacement = "🙂\n达".into();
    search_all(&mut search, &doc);
    search.follow_visible_range(n * 8 - 8, n * 8);
    let job = background_job(&mut search, &mut doc);
    let ready = job.prepare(&false.into()).unwrap();
    assert!(!doc.is_dirty());
    assert_eq!(ready.apply(&search, &mut doc), Ok(n));
    assert_eq!(doc.selection, Selection::point(1));
    assert_eq!(doc.all_selections().count(), 1);
    let expected = "前🙂\r\n达后\r\n".repeat(n);
    assert_eq!(doc.text().substring(0, usize::MAX), expected);
    // 重开后事务还要能找到整体替换前的快照。只保留普通的撤销栈会丢失这份正文。
    let dir = crate::test_util::scratch("reopen-replaced");
    let path = dir.join("file.txt");
    doc.save_as(path.clone()).unwrap();
    let mut editor = crate::Editor::default();
    editor.keep_history(&mut doc);
    editor.open(&path);
    let doc = &mut editor.documents[0];
    doc.execute(Command::Undo, 10, 4);
    assert_eq!(doc.text().substring(0, usize::MAX), original);
    assert_eq!(doc.all_selections().collect::<Vec<_>>(), cursors);
    assert!(doc.is_dirty());
    doc.execute(Command::Redo, 10, 4);
    assert_eq!(doc.text().substring(0, usize::MAX), expected);
    assert!(!doc.is_dirty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn replacement_checks_the_original_and_current_editing_state() {
    let text = "a ab ".repeat(256);
    let mut doc = Document::from_text(DocumentId(1), &text);
    let mut search = query("a");
    search.whole_word = true;
    search.replacement = "b".repeat(1024);
    search_all(&mut search, &doc);
    let prepare = |search: &mut Search, doc: &mut Document| {
        background_job(search, doc).prepare(&false.into()).unwrap()
    };
    let stale = Err(t!("editor-replace-all-changed"));
    let ready = prepare(&mut search, &mut doc);
    let mut other = Document::from_text(doc.id, &text);
    assert_eq!(ready.apply(&search, &mut other), stale);
    assert!(!other.is_dirty());
    let ready = prepare(&mut search, &mut doc);
    search.whole_word = false;
    assert_eq!(ready.apply(&search, &mut doc), stale);
    search.whole_word = true;
    let ready = prepare(&mut search, &mut doc);
    search.replacement.push('c');
    assert_eq!(ready.apply(&search, &mut doc), stale);
    let ready = prepare(&mut search, &mut doc);
    doc.toggle_bookmark();
    assert_eq!(ready.apply(&search, &mut doc), stale);
    doc.toggle_bookmark();
    assert!(!doc.is_dirty());
    let ready = prepare(&mut search, &mut doc);
    doc.execute(Command::Insert("x".into()), 10, 4);
    assert_eq!(ready.apply(&search, &mut doc), stale);
    assert_eq!(doc.text().substring(0, usize::MAX), format!("x{text}"));
    doc.execute(Command::Undo, 10, 4);
    assert!(!doc.is_dirty());
}

#[test]
fn cancelled_or_incomplete_windows_never_modify_the_document() {
    let text = "a".repeat(MAX_MATCHES + 1);
    let mut doc = Document::from_text(DocumentId(1), &text);
    let mut search = query("a");
    search_all(&mut search, &doc);
    let job = background_job(&mut search, &mut doc);
    assert_eq!(
        job.prepare(&true.into()).err(),
        Some(t!("editor-replace-all-cancelled"))
    );
    search.checkpoints.pop();
    let job = background_job(&mut search, &mut doc);
    assert_eq!(
        job.prepare(&false.into()).err(),
        Some(t!("editor-replace-all-incomplete"))
    );
    assert!(doc.history.last().is_none());
    assert_eq!(doc.text().substring(0, usize::MAX), text);
}

#[test]
fn tracked_positions_and_regex_captures_keep_per_match_edits() {
    let text = "ab\n".repeat(2048);
    for regex in [false, true] {
        let mut doc = Document::from_text(DocumentId(1), &text);
        if !regex {
            doc.toggle_bookmark();
        }
        let mut search = query(if regex { "(a)b" } else { "ab" });
        search.regex = regex;
        search.replacement = if regex { "$1-" } else { "a-" }.into();
        search_all(&mut search, &doc);
        assert!(matches!(
            search.start_replace_all(&mut doc),
            Ok(ReplaceAll::Done(2048))
        ));
        assert_eq!(doc.text().substring(0, usize::MAX), "a-\n".repeat(2048));
        doc.execute(Command::Undo, 10, 4);
        assert_eq!(doc.text().substring(0, usize::MAX), text);
    }
}

#[test]
fn large_insertions_ask_once_for_the_normalized_size_and_recheck_before_allocating() {
    let mut doc = Document::from_text(DocumentId(1), &"a".repeat(4096));
    doc.line_ending = winc_core::LineEnding::CrLf;
    let mut search = query("a");
    search_all(&mut search, &doc);
    search.replacement = "\n".repeat(32_768);
    // 恰好 256 MiB 无需额外确认。仅取得快照，不在单元测试中生成大文本。
    drop(background_job(&mut search, &mut doc));
    search.replacement.push('a');
    let ReplaceAll::Confirm(prior) = search.start_replace_all(&mut doc).unwrap() else {
        panic!("换行转换后超过 256 MiB 应先确认");
    };
    assert_eq!(prior.bytes(), (256 << 20) + 4096);
    assert!(matches!(
        search.confirm_replace_all(&mut doc, &prior),
        Ok(ReplaceAll::Background(_))
    ));
    search.replacement.clear();
    assert_eq!(
        search.confirm_replace_all(&mut doc, &prior).err(),
        Some(t!("editor-replace-all-changed"))
    );
    // 需要逐处跟踪或使用正则查询时同样先确认，不分配 4096 份固定替换文字。
    doc.toggle_bookmark();
    search.replacement = "x".repeat(65_537);
    for regex in [false, true] {
        search.regex = regex;
        search_all(&mut search, &doc);
        assert!(matches!(
            search.start_replace_all(&mut doc),
            Ok(ReplaceAll::Confirm(_))
        ));
    }
    assert!(!doc.is_dirty());
}

#[test]
fn regex_replacement_keeps_original_match_context_and_undo() {
    let check = |original: &str, pattern: &str, replacement: &str, count, expected: &str| {
        let mut doc = Document::from_text(DocumentId(1), original);
        doc.line_ending = winc_core::LineEnding::CrLf;
        let mut search = query(pattern);
        search.regex = true;
        search.replacement = replacement.into();
        assert_eq!(search.replace_all(&mut doc), Ok(count), "{pattern}");
        assert_eq!(doc.text().substring(0, 100), expected, "{pattern}");
        doc.execute(Command::Undo, 10, 4);
        assert_eq!(doc.text().substring(0, 100), original);
    };
    for pattern in [r"BEGIN(?!(?s:.*END))", r"BEGIN(?!\REND)", r"BEGIN(?!\OEND)"] {
        check(
            "BEGIN\r\nEND\r\nBEGIN",
            pattern,
            r"missing\n",
            1,
            "BEGIN\r\nEND\r\nmissing\r\n",
        );
    }
    for pattern in [r"名=\K(\d+)|(\d+)", r"名=\K(\d+)"] {
        check("名=12 名=34", pattern, "[$1]", 2, "名=[12] 名=[34]");
    }
}
