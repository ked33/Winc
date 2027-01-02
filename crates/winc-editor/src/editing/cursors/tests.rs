//! 多光标与列选择的测试：各命令在每个选区上执行、选区随修改移动、光标撤销与重做。

use super::*;
use crate::DocumentId;

/// 创建内容为 `text` 的 Python 文档（4 空格缩进、`#` 注释），光标放在 `cursors` 各处，
/// 最后一个为主光标。
fn doc(text: &str, cursors: &[usize]) -> Document {
    let mut doc = Document::from_text(DocumentId(1), text);
    doc.set_language("a.py");
    let all = cursors.iter().map(|&p| Selection::point(p)).collect();
    doc.set_selections(all, cursors.len() - 1);
    doc
}

fn text(doc: &Document) -> String {
    doc.text_range(0, usize::MAX).unwrap()
}

fn run(doc: &mut Document, command: Command) {
    doc.execute(command, 10, 4);
}

fn heads(doc: &Document) -> Vec<usize> {
    doc.selections().0.iter().map(|s| s.head).collect()
}

#[test]
fn typing_and_deleting_at_every_cursor_is_one_undo_step() {
    let mut d = doc("ab\nab\nab", &[1, 4, 7]);
    for c in ["x", "y"] {
        run(&mut d, Command::Insert(c.into()));
    }
    assert_eq!(text(&d), "axyb\naxyb\naxyb");
    assert_eq!(heads(&d), [3, 8, 13]);
    // 主光标仍是最后添加的那个。
    assert_eq!(d.selection, Selection::point(13));

    run(&mut d, Command::Backspace { word: false });
    run(&mut d, Command::Delete { word: false });
    assert_eq!(text(&d), "ax\nax\nax");

    // 连续键入合成一个撤销单元；退格、删除各是一个。撤销后光标也回到各自的位置。
    run(&mut d, Command::Undo);
    run(&mut d, Command::Undo);
    assert_eq!(text(&d), "axyb\naxyb\naxyb");
    run(&mut d, Command::Undo);
    assert_eq!(text(&d), "ab\nab\nab");
    assert_eq!(heads(&d), [1, 4, 7]);
    assert!(!d.is_dirty());
    run(&mut d, Command::Redo);
    assert_eq!(text(&d), "axyb\naxyb\naxyb");
    assert_eq!(heads(&d), [3, 8, 13]);
}

#[test]
fn newline_and_tab_keep_each_cursors_indentation() {
    let mut d = doc("if a:\n    b = 1\n", &[5, 15]);
    run(&mut d, Command::Newline);
    assert_eq!(text(&d), "if a:\n    \n    b = 1\n    \n");
    run(&mut d, Command::Indent);
    assert_eq!(text(&d), "if a:\n        \n    b = 1\n        \n");

    // 退格先删掉同一位置附近的光标之间的内容，碰到一起的光标合并成一个。
    let mut d = doc("abc", &[1, 2]);
    run(&mut d, Command::Backspace { word: false });
    assert_eq!(text(&d), "c");
    assert_eq!(heads(&d), [0]);
    assert!(!d.has_cursors());
}

#[test]
fn opening_lines_deduplicates_each_head_line_but_keeps_adjacent_lines() {
    for (below, expected, after) in [
        (true, "    ab\n    \n\tcd\n\t\nlast", [11, 17]),
        (false, "    \n    ab\n\t\n\tcd\nlast", [4, 13]),
    ] {
        let original = "    ab\n\tcd\nlast";
        let mut d = doc(original, &[4, 5, 9]);
        let before = d.selections();
        run(&mut d, Command::OpenLine { below });
        assert_eq!(text(&d), expected);
        assert_eq!(heads(&d), after);
        assert_eq!(d.selection, Selection::point(after[1]));
        run(&mut d, Command::Undo);
        assert_eq!(text(&d), original);
        assert_eq!(d.selections(), before);
        assert!(!d.is_dirty());
        run(&mut d, Command::Redo);
        assert_eq!(text(&d), expected);
        assert_eq!(heads(&d), after);
    }
}

#[test]
fn opening_lines_groups_heads_without_expanding_spanning_selections() {
    for (below, expected, caret) in [
        (true, "zero\none two\n\nthree\nfour", 13),
        (false, "zero\n\none two\nthree\nfour", 5),
    ] {
        let original = "zero\none two\nthree\nfour";
        let mut d = doc(original, &[0]);
        // 两个选区向相反方向跨行，head 均在第二行；不可改为整个覆盖范围的行首/行末。
        d.set_selections(vec![Selection::new(1, 6), Selection::new(15, 10)], 0);
        let before = d.selections();
        run(&mut d, Command::OpenLine { below });
        assert_eq!(text(&d), expected);
        assert_eq!(heads(&d), [caret]);
        assert!(!d.has_cursors());
        run(&mut d, Command::Undo);
        assert_eq!(text(&d), original);
        assert_eq!(d.selections(), before);
    }
}

#[test]
fn backspace_removes_the_empty_pair_at_every_caret() {
    let mut d = doc("() []", &[1, 4]);
    run(&mut d, Command::Backspace { word: false });
    assert_eq!(text(&d), " ");
}

#[test]
fn auto_pairs_wrap_every_selection() {
    let mut d = doc("a b", &[0]);
    d.set_selections(vec![Selection::new(0, 1), Selection::new(2, 3)], 1);
    run(&mut d, Command::Insert("(".into()));
    assert_eq!(text(&d), "(a) (b)");
    // 每个选区都还选着原来的文字。
    assert_eq!(
        d.selections().0,
        vec![Selection::new(1, 2), Selection::new(5, 6)]
    );
}

#[test]
fn paste_spreads_lines_when_the_counts_match() {
    let mut d = doc("a\nb\nc", &[1, 3, 5]);
    run(&mut d, Command::Paste("1\n2\n3".into()));
    assert_eq!(text(&d), "a1\nb2\nc3");

    // 行数不同时，每个光标都粘贴整段。
    let mut d = doc("a\nb", &[1, 3]);
    run(&mut d, Command::Paste("xy".into()));
    assert_eq!(text(&d), "axy\nbxy");
    run(&mut d, Command::Undo);
    assert_eq!(text(&d), "a\nb");

    // 整行粘贴：每个光标所在行的上方各插入一行。
    let mut d = doc("a\nb", &[0, 2]);
    run(&mut d, Command::InsertLinesAbove("1\n2\n".into()));
    assert_eq!(text(&d), "1\na\n2\nb");
}

#[test]
fn column_selection_skips_short_lines_and_types_on_each_line() {
    let mut d = doc("abcd\na\n\nabcd", &[0]);
    d.select_columns((0, 1), (3, 3), 4);
    // 「a」正好够到框的左边，放一个光标；空行比框的左边短，跳过。
    assert_eq!(
        d.selections().0,
        vec![
            Selection::new(1, 3),
            Selection::point(6),
            Selection::new(9, 11)
        ]
    );
    assert_eq!(d.selection, Selection::new(9, 11));
    run(&mut d, Command::Insert("-".into()));
    assert_eq!(text(&d), "a-d\na-\n\na-d");

    // 框整个在行尾右侧：每行在自己的行尾放一个光标。
    let mut d = doc("1\n22\n\n333", &[0]);
    d.select_columns((0, 8), (3, 8), 4);
    assert_eq!(heads(&d), [1, 4, 5, 9]);

    // 宽度为 0 的框：每行一个光标，向上框选时主光标在上面一行。
    let mut d = doc("ab\nab\nab", &[0]);
    d.select_columns((2, 1), (0, 1), 4);
    assert_eq!(heads(&d), [1, 4, 7]);
    assert_eq!(d.selection, Selection::point(1));
}

#[test]
fn line_commands_run_once_per_group_of_lines() {
    // 同一行上的两个光标只注释一次，相邻的行一起处理。
    let mut d = doc("a = 1\nb = 2\nc = 3", &[0, 2, 8]);
    run(&mut d, Command::ToggleComment);
    assert_eq!(text(&d), "# a = 1\n# b = 2\nc = 3");
    assert_eq!(heads(&d), [2, 4, 12]);
    run(&mut d, Command::Undo);
    assert_eq!(text(&d), "a = 1\nb = 2\nc = 3");

    // 隔开的行各移各的，同一组里的光标跟着整块移动。
    let mut d = doc("1\n2\n3\n4\n5", &[0, 4]);
    run(&mut d, Command::MoveLines { down: true });
    assert_eq!(text(&d), "2\n1\n4\n3\n5");
    assert_eq!(heads(&d), [2, 6]);
    run(&mut d, Command::MoveLines { down: false });
    assert_eq!(text(&d), "1\n2\n3\n4\n5");
    assert_eq!(heads(&d), [0, 4]);

    let mut d = doc("1\n2\n3", &[0, 2]);
    run(&mut d, Command::MoveLines { down: true });
    assert_eq!(text(&d), "3\n1\n2");
    assert_eq!(heads(&d), [2, 4]);
    run(&mut d, Command::DeleteLine);
    assert_eq!(text(&d), "3");
    assert!(!d.has_cursors());

    // 最后一个光标在空行上时，空行也随整块移动。
    let mut d = doc("x\r\n\r\ny", &[0, 3]);
    run(&mut d, Command::MoveLines { down: true });
    assert_eq!(text(&d), "y\r\nx\r\n");
    assert_eq!(heads(&d), [3, 6]);
    // 末尾空行上的独立光标也属于这一组，不能再向下移；向上移动应恢复原状。
    run(&mut d, Command::MoveLines { down: true });
    assert_eq!(text(&d), "y\r\nx\r\n");
    run(&mut d, Command::MoveLines { down: false });
    assert_eq!(text(&d), "x\r\n\r\ny");
    assert_eq!(heads(&d), [0, 3]);

    let mut d = doc("x\n", &[0, 2]);
    run(&mut d, Command::CopyLines { down: true });
    assert_eq!(text(&d), "x\n\nx\n");
    assert_eq!(heads(&d), [3, 5]);
}

#[test]
fn copying_folded_lines_keeps_each_block_through_undo_and_redo() {
    for down in [false, true] {
        let mut d = doc("a:\n    x\nend\n\nb:\n    y\nend", &[0]);
        d.fold_lines(0, 1);
        d.fold_lines(4, 5);
        // 第一组选到块后的可见行行尾，第二组选到可见行行首，复制的最后一行仍被折叠。
        let a = Selection::new(0, d.text.line_end(2));
        let b = Selection::new(d.text.line_start(4), d.text.line_start(6));
        d.set_selections(vec![a, b], 0);

        run(&mut d, Command::CopyLines { down });
        let folded = [(0, 1), (3, 4), (7, 8), (9, 10)];
        assert_eq!(d.folded(), folded);
        assert_eq!(
            d.row_of(d.text.line_of(d.selection.head)),
            if down { 3 } else { 1 }
        );
        run(&mut d, Command::Undo);
        assert_eq!(d.folded(), [(0, 1), (4, 5)]);
        run(&mut d, Command::Redo);
        assert_eq!(d.folded(), folded);
    }
}

#[test]
fn cursors_are_capped_at_the_limit() {
    // 两万行全选后 `⇧⌥I`：只保留 [`MAX_CURSORS`] 个，记下舍弃过，取出后清除。
    let content = "x\n".repeat(20_000);
    let mut d = doc(&content, &[0]);
    d.selection = Selection::new(0, content.chars().count());
    assert!(d.add_cursors_to_line_ends());
    assert_eq!(d.selections().0.len(), MAX_CURSORS);
    assert!(d.take_cursors_capped() && !d.take_cursors_capped());

    // 列选择拖过两万行：同样只保留上限个，主选区（`head` 所在的行）仍在其中。
    d.select_columns((0, 0), (19_999, 1), 4);
    assert_eq!(d.selections().0.len(), MAX_CURSORS);
    assert_eq!(d.text().pos_to_line_col(d.selection.head).0, 19_999);
    assert!(d.take_cursors_capped());
}

#[test]
fn positions_match_mapping_every_selection_through_every_change() {
    // 伪随机：每个选区上各一两处修改，可能删到、插到相邻选区的边上；覆盖从前往后与
    // 从后往前两种处理顺序，结果与逐个映射全部选区的结果比较。
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound.max(1) as u64) as usize
    };
    for round in 0..200 {
        let forward = round % 4 == 0;
        let mut all = Vec::new();
        let mut pos = 0;
        for _ in 0..1 + next(12) {
            pos += 1 + next(4);
            let len = next(3);
            all.push(if next(2) == 0 {
                Selection::new(pos, pos + len)
            } else {
                Selection::new(pos + len, pos)
            });
            pos += len;
        }
        let mut expected = all.clone();
        let mut positions = Positions::new(all.clone(), forward);
        let order: Vec<usize> = if forward {
            (0..expected.len()).collect()
        } else {
            (0..expected.len()).rev().collect()
        };
        for i in order {
            let lo = if i > 0 { expected[i - 1].to() } else { 0 };
            let hi = match expected.get(i + 1) {
                Some(s) => s.from().max(lo),
                None => expected[i].to() + 3,
            };
            let mut changes = Vec::new();
            for _ in 0..1 + next(2) {
                let start = lo + next(hi - lo + 1);
                let removed = next(hi.saturating_sub(start) + 1);
                changes.push(Change {
                    start,
                    removed: "r".repeat(removed),
                    inserted: "i".repeat(next(4)),
                });
            }
            for s in &mut expected {
                *s = shift_selection(*s, &changes);
            }
            let transaction = Transaction::new(changes, all[i], expected[i], EditKind::Other);
            positions.apply(i..i + 1, &Command::Newline, &transaction);
        }
        assert_eq!(positions.finish(), expected, "round {round}");
    }
}

#[test]
fn assigning_the_selection_drops_the_other_cursors() {
    let mut d = doc("abc\nabc", &[0, 4]);
    assert!(d.has_cursors());
    // 跳转、查找等代码直接给主选区赋值：其余光标随之作废。
    d.selection = Selection::point(2);
    assert!(!d.has_cursors());

    // 不带其余选区的事务改动文本后，其余光标同样作废。
    let mut d = doc("abc\nabc", &[0, 4]);
    let t = winc_core::edit::replace_selection(&d.text, Selection::point(4), "x", EditKind::Other);
    d.apply(t);
    assert!(!d.has_cursors());
}

#[test]
fn vertical_motion_and_rectangles_follow_wide_character_boundaries() {
    let mut d = doc("中文\nabcd", &[2]);
    d.set_advance(winc_core::text::Advance::measured(77., 64., 1.));
    d.move_vertically(1, false, 4);
    assert_eq!(d.selection.head, 5);
    d.move_vertically(-1, false, 4);
    assert_eq!(d.selection.head, 2);
    d.select_columns_units((0, 77), (1, 154), 4);
    assert_eq!(
        d.selections().0,
        [Selection::new(1, 2), Selection::new(4, 5)]
    );
}

#[test]
fn visual_columns_select_each_wrapped_row_and_undo_every_edit() {
    let original = "abcdefghijklmnopqrstuvwxyzABCD";
    let mut d = doc(original, &[0]);
    d.ensure_wrap(Some(10), 4);
    assert_eq!(d.row_count(), 3);
    d.select_visual_columns((0, 2), (2, 4), 4);
    let before = d.selections();
    assert_eq!(
        before.0,
        vec![
            Selection::new(2, 4),
            Selection::new(12, 14),
            Selection::new(22, 24)
        ]
    );
    assert_eq!(d.selection, Selection::new(22, 24));
    assert_eq!(d.visual_column_anchor(4), (0, 2));
    // 旧 API 仍返回逻辑行坐标，不能把显示行编号误认为逻辑行编号。
    assert_eq!(d.column_anchor_units(4), (0, 22 * winc_core::text::SUB));
    run(&mut d, Command::Insert("!".into()));
    assert_eq!(text(&d), "ab!efghijkl!opqrstuv!yzABCD");
    run(&mut d, Command::Undo);
    assert_eq!(text(&d), original);
    assert_eq!(d.selections(), before);
}

#[test]
fn visual_columns_keep_short_logical_lines_between_wrapped_lines() {
    let mut d = doc("abcdefghijklmnopqrst\nabcdef\nABCDEFGHIJKLMNOPQRST", &[0]);
    d.ensure_wrap(Some(10), 4);
    assert_eq!(d.row_count(), 5);
    d.select_visual_columns((1, 2), (4, 4), 4);
    assert_eq!(
        d.selections().0,
        vec![
            Selection::new(12, 14),
            Selection::new(23, 25),
            Selection::new(30, 32),
            Selection::new(40, 42),
        ]
    );
    // 反向拖动保留相同的四段文字，主选区在上方，所有方向反转。
    d.select_visual_columns((4, 4), (1, 2), 4);
    assert_eq!(
        d.selections().0,
        vec![
            Selection::new(14, 12),
            Selection::new(25, 23),
            Selection::new(32, 30),
            Selection::new(42, 40),
        ]
    );
    assert_eq!(d.selection, Selection::new(14, 12));
}

#[test]
fn visual_columns_reach_wrap_boundaries_without_merging_adjacent_ranges() {
    let mut d = doc("abcdefghijklmnopqrst", &[0]);
    d.ensure_wrap(Some(10), 4);
    d.select_visual_columns((0, 0), (0, 10), 4);
    assert_eq!(d.selection, Selection::new(0, 10));
    // 普通光标命中仍停在本段最后一个字符之前。
    assert_eq!(d.pos_in_row(0, 10, 4), 9);
    // 从段末继续向下扩展，沿用存下的显示行，不把起点跳到下一段。
    d.extend_columns(0, 1, 4);
    assert_eq!(
        d.selections().0,
        vec![Selection::new(0, 10), Selection::new(10, 20)]
    );
    d.select_visual_columns((1, 10), (0, 0), 4);
    assert_eq!(
        d.selections().0,
        vec![Selection::new(10, 0), Selection::new(20, 10)]
    );
    assert_eq!(d.selection, Selection::new(10, 0));
}

#[test]
fn visual_columns_respect_tabs_wide_characters_and_continuation_indents() {
    let mut d = doc("\tabcdefghijklmnop", &[0]);
    d.ensure_wrap(Some(10), 4);
    d.select_visual_columns((0, 4), (2, 6), 4);
    assert_eq!(
        d.selections().0,
        vec![
            Selection::new(1, 3),
            Selection::new(7, 9),
            Selection::new(13, 15)
        ]
    );
    // 框完全位于续行的虚拟缩进左侧时，不选到上一段的文字；终点行仍保留光标。
    d.select_visual_columns((0, 0), (2, 2), 4);
    assert_eq!(
        d.selections().0,
        vec![Selection::point(0), Selection::point(13)]
    );

    let mut d = doc("\t中文甲乙丙丁戊己", &[0]);
    d.ensure_wrap(Some(10), 4);
    d.select_visual_columns((0, 4), (2, 6), 4);
    assert_eq!(
        d.selections().0,
        vec![
            Selection::new(1, 2),
            Selection::new(4, 5),
            Selection::new(7, 8)
        ]
    );
}

#[test]
fn visual_columns_keep_virtual_columns_and_short_line_carets() {
    for width in [None, Some(10)] {
        let mut d = doc("abcdef\na\nabcdef", &[0]);
        d.ensure_wrap(width, 4);
        d.select_visual_columns((0, 3), (2, 3), 4);
        assert_eq!(heads(&d), [3, 12]);
        // 整个框都越过文字时，各显示行保留行尾光标，主光标仍在终点行。
        d.select_visual_columns((0, 8), (2, 9), 4);
        assert_eq!(heads(&d), [6, 8, 15]);
        assert_eq!(d.selection, Selection::point(15));
        assert_eq!(d.visual_column_anchor(4), (0, 8));
    }
}

#[test]
fn visual_columns_skip_hidden_rows_and_invalidate_stale_layout_coordinates() {
    let mut d = doc("abc\nhidden\nabcdef", &[0]);
    d.filter_lines(Some(&[0, 2]), usize::MAX);
    d.select_visual_columns((0, 1), (1, 2), 4);
    assert_eq!(
        d.selections().0,
        vec![Selection::new(1, 2), Selection::new(12, 13)]
    );
    assert_eq!(d.visual_column_anchor(4), (0, 1));

    let mut d = doc("abcdefghijklmnopqrstuvwxyzABCD", &[0]);
    d.ensure_wrap(Some(10), 4);
    d.select_visual_columns((0, 2), (2, 4), 4);
    d.extend_columns(1, -1, 4);
    assert_eq!(
        d.selections().0,
        vec![Selection::new(2, 5), Selection::new(12, 15)]
    );
    d.ensure_wrap(Some(15), 4);
    assert_eq!(d.visual_column_anchor(4), (0, 12));
    d.extend_columns(0, 1, 4);
    assert_eq!(d.visual_column_anchor(4), (0, 12));
}

#[test]
fn visual_columns_cap_selections_in_a_fully_wrapped_long_line() {
    let mut d = doc(&"abcdefghij".repeat(MAX_CURSORS + 3), &[0]);
    d.show_whole_lines(true);
    d.ensure_wrap(Some(10), 4);
    assert_eq!(d.row_count(), MAX_CURSORS + 3);
    d.select_visual_columns((0, 0), (MAX_CURSORS + 2, 1), 4);
    assert_eq!(d.selections().0.len(), MAX_CURSORS);
    assert_eq!(
        d.selection,
        Selection::new((MAX_CURSORS + 2) * 10, (MAX_CURSORS + 2) * 10 + 1)
    );
    assert!(d.take_cursors_capped());
}

#[test]
fn visual_column_carets_keep_wrapped_row_affinity_in_both_directions() {
    let mut d = doc("abcdefghijklmnopqrstuvwxyzABCD", &[0]);
    d.ensure_wrap(Some(10), 4);
    d.select_visual_columns((0, 3), (1, 10), 4);
    assert_eq!(d.row_at(10), 1);
    assert_eq!(d.row_at(20), 2);
    assert_eq!(d.visual_column_caret_row(10, 4), Some(0));
    assert_eq!(d.visual_column_caret_row(20, 4), Some(1));
    assert_eq!(d.visual_column_caret_row(3, 4), None);
    assert_eq!(d.visual_column_caret_row(15, 4), None);
    assert_eq!(d.visual_column_caret_row(20, 8), None);

    // 左向选区的 head 在本段开头，不应被归入上一段末尾。
    d.select_visual_columns((1, 10), (0, 0), 4);
    assert_eq!(d.visual_column_caret_row(0, 4), Some(0));
    assert_eq!(d.visual_column_caret_row(10, 4), Some(1));
    assert_eq!(d.visual_column_caret_row(20, 4), None);

    // 零宽框的次光标也要保留上一段末尾的归属。
    for (anchor, head) in [((0, 10), (1, 10)), ((1, 10), (0, 10))] {
        d.select_visual_columns(anchor, head, 4);
        assert_eq!(d.visual_column_caret_row(10, 4), Some(0));
        assert_eq!(d.visual_column_caret_row(20, 4), Some(1));
    }
    d.ensure_wrap(Some(15), 4);
    assert_eq!(d.visual_column_caret_row(d.selection.head, 4), None);
    d.select_columns((0, 0), (0, 3), 4);
    assert_eq!(d.visual_column_caret_row(3, 4), None);
    d.ensure_wrap(None, 4);
    d.select_visual_columns((0, 0), (0, 3), 4);
    assert_eq!(d.visual_column_caret_row(3, 4), None);
}

#[test]
fn visual_column_carets_at_continuation_indents_stay_on_their_own_rows() {
    let mut d = doc("\tabcdefghijklmnop", &[0]);
    d.ensure_wrap(Some(10), 4);
    d.select_visual_columns((0, 4), (2, 4), 4);
    assert_eq!(heads(&d), [1, 7, 13]);
    assert_eq!(d.visual_column_caret_row(1, 4), Some(0));
    assert_eq!(d.visual_column_caret_row(7, 4), Some(1));
    assert_eq!(d.visual_column_caret_row(13, 4), Some(2));
    d.select_visual_columns((2, 4), (0, 4), 4);
    assert_eq!(d.visual_column_caret_row(1, 4), Some(0));
    assert_eq!(d.visual_column_caret_row(7, 4), Some(1));
    assert_eq!(d.visual_column_caret_row(13, 4), Some(2));
}

#[test]
fn visual_columns_match_mixed_table_rows_at_several_wrap_widths() {
    let original = include_str!("fixtures/wrapped-mixed-table.txt").trim_end_matches('\n');
    assert_eq!(original.lines().count(), 7);
    for width in [40, 80, 120] {
        let mut d = doc(original, &[0]);
        d.ensure_wrap(Some(width), 4);
        // 独立的显示行参照：断点只取排版结果，横向映射不调用列选择的命中函数。
        // 样本没有 Tab、组合字符或 emoji；ASCII 占 1 格，汉字及这四种全角标点占 2 格。
        let mut rows = Vec::new();
        for line in 0..d.text().line_count() {
            let content = d.text().line_content(line);
            let chars: Vec<char> = content.slice().chars().collect();
            let breaks = d.line_breaks(line);
            assert_eq!(breaks.indent, 0);
            let start = d.text().line_start(line);
            for part in 0..breaks.rows() {
                let range = breaks.range(part, chars.len());
                let mut positions = vec![0usize];
                for &ch in &chars[range.clone()] {
                    let cells = if ch.is_ascii() {
                        assert!((' '..='~').contains(&ch));
                        1
                    } else {
                        assert!(('\u{4e00}'..='\u{9fff}').contains(&ch) || "；，。、".contains(ch));
                        2
                    };
                    positions.push(positions.last().copied().unwrap() + cells);
                }
                rows.push((start + range.start, start + range.end, positions));
            }
        }
        assert_eq!(rows.len(), d.row_count());
        assert!(rows.len() > 7, "每个宽度均应覆盖实际发生的软换行");
        let last = rows.len() - 1;
        for (left, right) in [(2, 8), (9, 15), (26, 34), (38, 45)] {
            let mut forward = None;
            for reverse in [false, true] {
                let (anchor, head) = if reverse {
                    ((last, right), (0, left))
                } else {
                    ((0, left), (last, right))
                };
                d.select_visual_columns(anchor, head, 4);
                let mut expected = Vec::new();
                let mut primary = 0;
                for (row, (start, end, positions)) in rows.iter().enumerate() {
                    let row_width = *positions.last().unwrap();
                    if row != head.0 && row_width < left {
                        continue;
                    }
                    // 取距离横向列最近的字符边界，等距时取左侧；与实现中的逐字扫描独立。
                    let column = |cell: usize| {
                        positions
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, at)| at.abs_diff(cell))
                            .map(|(col, _)| col)
                            .unwrap()
                    };
                    let (a, b) = (column(left), column(right));
                    let selection = if reverse {
                        Selection::new(start + b, start + a)
                    } else {
                        Selection::new(start + a, start + b)
                    };
                    assert!(selection.from() >= *start && selection.to() <= *end);
                    assert!(
                        !d.text_range(selection.from(), selection.to())
                            .unwrap()
                            .contains('\n')
                    );
                    if row_width >= left {
                        assert!(positions[a].abs_diff(left) <= 1);
                        assert!(positions[b].abs_diff(right.min(row_width)) <= 1);
                    }
                    if row == head.0 {
                        primary = expected.len();
                    }
                    expected.push(selection);
                }
                assert_eq!(
                    d.selections(),
                    (expected, primary),
                    "width={width}, columns={left}..{right}, reverse={reverse}"
                );
                let nonempty: Vec<_> = d
                    .selections()
                    .0
                    .iter()
                    .filter(|s| !s.is_empty())
                    .map(Selection::range)
                    .collect();
                if reverse {
                    assert_eq!(Some(nonempty), forward);
                } else {
                    forward = Some(nonempty);
                }
            }
        }
    }
}

#[test]
fn grouped_line_move_preserves_the_trailing_line_boundary() {
    let mut d = doc("a\nb\r\nc\nd", &[0]);
    let before = vec![Selection::point(0), Selection::new(5, 2)];
    d.set_selections(before.clone(), 1);
    run(&mut d, Command::MoveLines { down: true });
    // 覆盖反向整行选区时应保留下一行首字符 d。
    run(&mut d, Command::Insert("X".into()));
    assert_eq!(text(&d), "c\r\nXa\nXd");
    run(&mut d, Command::Undo);
    run(&mut d, Command::Undo);
    assert_eq!(d.selections().0, before);
}
