//! Markdown 预览中实时编辑的测试：光标、按键和围栏代码块。

use super::*;

#[test]
fn the_full_preview_edits_the_document() {
    use winit::keyboard::{Key, NamedKey};

    let (mut app, dir) = readme("md-live", false, PreviewMode::Preview);
    // 刚打开时整篇按排版显示。
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(!shown.contains("**Rust**"));
    // 点击「启动快」：光标移到原文中对应的位置，被点击的文字位置不变。该段落仍按排版显示，
    // 所有语法标记保持隐藏，光标进入格式文字也不改变宽度。
    let at = shown[..shown.find("启动快").unwrap()].chars().count();
    let (x, y) = point_of(&app, at);
    super::click(&mut app, (x, y));
    assert_eq!(after_caret(&app, 3), "启动快");
    let before = caret_screen_y(&app);
    paint(&mut app);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(
        shown.contains("一个用 Rust 写的")
            && shown.contains("启动快")
            && !shown.contains("*启动快*"),
        "{shown}"
    );
    assert!(!shown.contains("# winc"));
    assert!((caret_screen_y(&app) - before).abs() < 1.0);

    // 输入修改的是文档；重新解析之前，预览已显示刚输入的文字。
    app.run(winc_editor::Command::Insert("很".into()));
    paint(&mut app);
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("很启动快")
    );
    settle(&mut app);
    assert!(
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string()
            .contains("*很启动快*")
    );

    // ↓ 按显示行向下移动，移出该段后到达下一段；↑ 返回。
    let start = app.live_caret_source().unwrap();
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowDown), false));
    paint(&mut app);
    let down = app.live_caret_source().unwrap();
    assert!(down > start);
    // 继续向下：经过提示块的标题，到达其正文的最后一行。标记隐藏后保留的是可见文字的横坐标，
    // 不要求碰巧落在原文行尾；按显示行和原文段落验证，每一步都向前。
    let text = doc_text(&app);
    let note = "预览跟着左边的文字实时更新。";
    let note_start = text.find(note).unwrap();
    let note_end = note_start + note.len();
    let row_y = |app: &App, source| {
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .caret_point(source)
            .unwrap()
            .1
    };
    let last_row = row_y(&app, note_end);
    let mut last = down;
    for _ in 0..8 {
        if (note_start..=note_end).contains(&last) && (row_y(&app, last) - last_row).abs() < 0.5 {
            break;
        }
        let previous_y = row_y(&app, last);
        assert!(app.markdown_key(&Key::Named(NamedKey::ArrowDown), false));
        paint(&mut app);
        let now = app.live_caret_source().unwrap();
        assert!(now > last, "{last} -> {now}");
        assert!(row_y(&app, now) > previous_y);
        last = now;
    }
    assert!(
        (note_start..=note_end).contains(&last),
        "{last}: {}",
        after_caret(&app, 12)
    );
    assert!((row_y(&app, last) - last_row).abs() < 0.5);
    // 继续向下：越过块间留白到达下一个标题，不停在原处或跳到后面的列表。
    let heading_start = text.find("## 安装").unwrap() + "## ".len();
    let heading_end = heading_start + "安装".len();
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowDown), false));
    paint(&mut app);
    let heading = app.live_caret_source().unwrap();
    assert!(heading > last);
    assert!(
        (heading_start..=heading_end).contains(&heading),
        "{heading}: {}",
        after_caret(&app, 8)
    );
    assert!((row_y(&app, heading) - row_y(&app, heading_end)).abs() < 0.5);
    // ⇧↑ 返回提示块的最后一行，并从标题处扩展选区。
    let anchor = app.editor.active().unwrap().selection.head;
    app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowUp), false));
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
    paint(&mut app);
    let back = app.live_caret_source().unwrap();
    assert!(back < heading && (note_start..=note_end).contains(&back));
    assert!((row_y(&app, back) - last_row).abs() < 0.5);
    let selection = app.editor.active().unwrap().selection;
    assert!(!selection.is_empty());
    assert_eq!(selection.anchor, anchor);
    // 其他键交给编辑区。
    assert!(!app.markdown_key(&Key::Character("x".into()), false));
    assert!(!app.markdown_key(&Key::Named(NamedKey::ArrowLeft), false));

    // 光标到达文末：预览滚动到光标可见。
    app.run(winc_editor::Command::DocEnd { extend: false });
    paint(&mut app);
    paint(&mut app);
    let y = caret_screen_y(&app);
    let area = app.preview.markdown.area;
    assert!(y >= area.y && y < area.bottom(), "{y} {area:?}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// 键盘经过自动生成的提示块标题时，进入正文的可编辑位置，不停在隐藏的提示块标记上。
#[test]
fn arrow_keys_enter_alert_body_without_editing_generated_title_markers() {
    use winit::keyboard::{Key, NamedKey};

    let source = "前文\n\n> [!NOTE]\n> 正文\n\n后文\n";
    let (mut app, dir) = live_doc("md-alert-keyboard-source", source);
    // 鼠标命中生成标题仍定位到顶层块首，保留原来的点击语义。
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let title = shown[..shown.find("Note").unwrap()].chars().count();
    let (x, y) = point_of(&app, title);
    assert_eq!(
        crate::app::preview::markdown::laid::source_at(&app, x, y),
        source.find("> [!NOTE]")
    );

    put_caret(&mut app, "前文", true);
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowDown), false));
    paint(&mut app);
    assert_eq!(app.live_caret_source(), source.find("正文"));
    assert_eq!(doc_text(&app), source);
    assert!(app.ime.cursor.is_some());

    // ↑ 能回到前文，重新 ↓ 后输入只修改正文，不会破坏 [!NOTE]。
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowUp), false));
    paint(&mut app);
    let before = app.live_caret_source().unwrap();
    assert!(
        before <= "前文".len(),
        "{before}: {}",
        after_caret(&app, 12)
    );
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowDown), false));
    paint(&mut app);
    assert_eq!(app.live_caret_source(), source.find("正文"));
    app.run(winc_editor::Command::Insert("新".into()));
    settle(&mut app);
    assert_eq!(doc_text(&app), source.replace("> 正文", "> 新正文"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：只看预览时文件被其他程序改写，整个重新读入之后预览仍可直接编辑。
/// 回归：只看预览时文件被其他程序改写，整个重新读入之后预览仍可直接编辑，左侧仍写原文行号。
#[test]
fn the_full_preview_stays_editable_after_the_file_changes_on_disk() {
    let (mut app, dir) = live_doc("md-live-reload", "# 标题\n\n第一段\n");
    assert!(app.markdown_live());

    // 改的不只是末尾，整个重新读入；文件变长了，修改时间相同也能检测到变化。
    let changed = "# 标题\n\n改过的第一段\n\n第二段\n";
    std::fs::write(dir.join("LIVE.md"), changed).unwrap();
    app.sync_documents(|_| true);
    settle(&mut app);
    assert_eq!(doc_text(&app), changed);
    assert!(app.markdown_live());

    let _ = std::fs::remove_dir_all(&dir);
}

/// 只看预览的 Markdown 关掉后再打开：光标回到原来的那一段，预览滚到那里。
#[test]
fn the_full_preview_reopens_at_the_caret() {
    let text: String = (0..80).map(|i| format!("第 {i} 段\n\n")).collect();
    let (mut app, dir) = live_doc("md-live-place", &text);
    app.go_to(120, 2, 0);
    settle(&mut app);
    let scroll = app.preview.markdown.scroll();
    assert!(scroll > 0.0);
    app.remember_session();

    let mut next = blank_app(false);
    next.state = app.state.clone();
    next.open_path(&dir.join("LIVE.md"));
    paint(&mut next);
    next.set_preview_mode(PreviewMode::Preview);
    settle(&mut next);
    assert!(next.markdown_live());
    let doc = next.editor.active().unwrap();
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (120, 2));
    let reopened = next.preview.markdown.scroll();
    assert!(reopened > 0.0, "预览停在开头");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_caret_paragraph_keeps_its_look() {
    use crate::app::preview::markdown::laid::full_text;
    use winit::keyboard::{Key, NamedKey};

    let (mut app, dir) = live_doc(
        "md-reveal",
        "第一段 **粗** 和 [链接](https://a.dev)。\n\n第二段\n",
    );
    let laid = full_text(&app).unwrap();
    // 光标未接触标记时保持排版后的外观，不显示原文。
    put_caret(&mut app, "第一段", true);
    assert_eq!(full_text(&app).unwrap(), laid);
    // 光标接触粗体、链接时仍保持完全相同的排版文字。
    put_caret(&mut app, "粗", false);
    let shown = full_text(&app).unwrap();
    assert_eq!(shown, laid);
    put_caret(&mut app, "链接", true);
    let shown = full_text(&app).unwrap();
    assert_eq!(shown, laid);
    // 段落末尾回车：光标落在下方单独的一行上。
    put_caret(&mut app, "第二段", true);
    let line = caret_screen_y(&app);
    assert!(app.markdown_key(&Key::Named(NamedKey::Enter), false));
    settle(&mut app);
    assert!(caret_screen_y(&app) > line + 10.0);
    // 输入法组字排入光标所在的行，其后的文字向后移动，不被组字覆盖。
    put_caret(&mut app, "粗", true);
    app.ime.preedit = "中文".into();
    paint(&mut app);
    let shown = full_text(&app).unwrap();
    assert!(shown.contains("粗中文 和"), "{shown}");
    // 焦点移到终端后组字文字属于终端：预览不再显示，也不绘制光标、不占用候选窗的位置。
    app.focus = Focus::Terminal;
    app.ime.cursor = None;
    paint(&mut app);
    let shown = full_text(&app).unwrap();
    assert!(!shown.contains("中文"), "{shown}");
    assert!(app.ime.cursor.is_none());
    app.focus = Focus::Editor;
    paint(&mut app);
    assert!(full_text(&app).unwrap().contains("粗中文 和"));
    assert!(app.ime.cursor.is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：输入之后、重新解析之前，光标所在块的范围来自上一版文档。文档变短或范围落在多字节
/// 字符中间时，绘制或按回车不应 panic（发布版中 panic 即进程中止）。
#[test]
fn edits_before_the_next_parse_keep_the_live_block_inside_the_text() {
    use winit::keyboard::{Key, NamedKey};

    let text =
        "第一段中文\n\n第二段中文内容\n\n| 表头 | 中 |\n| - | - |\n| 一 | 二 |\n\n最后一段\n";
    for keep in ["", "中", "中文\n\n表", "第一段中文\n\n第"] {
        let (mut app, dir) = live_doc("md-stale", text);
        // 按后台解析处理：输入之后的排版与按键仍依据上一版的解析结果。
        app.preview.markdown.cost = Some(std::time::Duration::MAX);
        let doc = app.editor.active_mut().unwrap();
        let count = doc.text().rope().unwrap().len_chars();
        doc.selection = winc_core::Selection::new(0, count);
        // 整篇替换为更短的文字，不等待重新解析：后台的解析结果仍属于上一版。
        app.run(winc_editor::Command::Insert(keep.into()));
        let count = app
            .editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .len_chars();
        for at in 0..=count {
            app.editor.active_mut().unwrap().selection = winc_core::Selection::point(at);
            let rope = app.editor.active().unwrap().text().rope().unwrap().clone();
            if let Some(live) = app.live_leaf() {
                let _ = rope.byte_slice(live.range.clone());
                let _ = rope.byte_slice(live.leaf.clone());
            }
            app.markdown_key(&Key::Named(NamedKey::Enter), false);
            paint(&mut app);
            app.run(winc_editor::Command::Undo);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn code_fences_show_only_with_the_caret_on_them() {
    let (mut app, dir) = live_doc("md-fences", "前\n\n```rust\nfn x() {}\n```\n");
    put_caret(&mut app, "fn x", false);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(shown.contains("fn x") && !shown.contains("```"), "{shown}");
    // 按 ← 移到围栏行：显示围栏，可以修改语言标识。
    app.run(winc_editor::Command::MoveLeft {
        extend: false,
        word: false,
    });
    settle(&mut app);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(shown.contains("```rust\nfn x"), "{shown}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn edits_slide_blocks_but_caret_moves_do_not_reveal_markers() {
    let half = crate::app::animation::MARKDOWN_MOTION / 2;
    let (mut app, dir) = live_doc(
        "md-motion",
        "正文 **粗** 字\n\n| a |\n|---|\n| b |\n| c |\n\n后文\n",
    );
    app.preview.markdown.frozen = Some(half);
    // 光标移入粗体（未修改文字）：不显示标记，不产生淡入或位移。
    put_caret(&mut app, "字", false);
    put_caret(&mut app, "粗", false);
    assert!(
        app.preview
            .markdown
            .motion
            .as_ref()
            .is_none_or(|motion| !motion.moving() && motion.fading.is_empty())
    );
    // 输入文字时不淡入。
    app.run(winc_editor::Command::Insert("很".into()));
    settle(&mut app);
    assert!(
        app.preview
            .markdown
            .motion
            .as_ref()
            .is_none_or(|m| m.fading.is_empty())
    );
    // 删除表格的一行：表格变矮，后文从原位置向上滑动，停在过渡的中点。
    put_caret(&mut app, "c", false);
    assert!(app.live_table_tool("delete-row"));
    settle(&mut app);
    let motion = app.preview.markdown.motion.as_ref().expect("后文往上滑");
    let last = motion.from.len() - 1;
    assert!(motion.from[last] > 10.0, "{:?}", motion.from);
    let offset = motion.offset(last);
    assert!(offset > 0.0 && offset < motion.from[last], "{offset}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_live_preview_hides_its_caret_until_clicked_and_ignores_the_margins() {
    let (mut app, dir) = readme("md-live-caret", false, PreviewMode::Preview);
    paint(&mut app);
    // 刚打开、仅阅读时：不显示光标。
    assert!(!app.live_caret_shown());
    let before = app.editor.active().unwrap().selection;

    // 点在内容一栏左侧的空白：不放置光标、不开始选择。
    let area = app.preview.markdown.area;
    super::click(&mut app, (area.x + 2.0, area.y + area.h / 2.0));
    paint(&mut app);
    assert!(!app.live_caret_shown());
    assert_eq!(app.editor.active().unwrap().selection, before);

    // 点在文字上：显示光标。
    let at = point_of(&app, 2);
    super::click(&mut app, at);
    paint(&mut app);
    assert!(app.live_caret_shown());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 删除键：空项上先移除记号，再删除留下的缩进并回到上一行末尾。
#[test]
fn backspace_on_an_empty_item_removes_it_in_two_steps() {
    use winit::keyboard::{Key, NamedKey};
    let back = Key::Named(NamedKey::Backspace);
    let (mut app, dir) = live_doc("md-back-item", "- 甲\n  - 乙\n  - \n\n后文\n");
    put_caret(&mut app, "  - \n", true);
    let doc = app.editor.active_mut().unwrap();
    doc.selection = winc_core::Selection::point(doc.selection.head - 1);
    settle(&mut app);
    assert!(app.markdown_key(&back, false));
    settle(&mut app);
    assert_eq!(with_caret(&app), "- 甲\n  - 乙\n  |\n\n后文\n");
    assert!(app.markdown_key(&back, false));
    settle(&mut app);
    assert_eq!(with_caret(&app), "- 甲\n  - 乙|\n\n后文\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 行内格式的命令只在可编辑的预览中可用：选中的文字加上、去掉标记，没有选区时作用于当前词；
/// 代码块中不修改。
#[test]
fn format_commands_toggle_inline_marks_in_the_live_preview() {
    use crate::keymap::Action;
    let (mut app, dir) = live_doc("md-format", "正文 粗体 字\n\n```\ncode\n```\n");
    let select = |app: &mut App, needle: &str| {
        let at = doc_text(app).find(needle).unwrap();
        let doc = app.editor.active_mut().unwrap();
        let rope = doc.text().rope().unwrap();
        let (a, b) = (rope.byte_to_char(at), rope.byte_to_char(at + needle.len()));
        doc.selection = winc_core::Selection::new(a, b);
        settle(app);
    };
    select(&mut app, "粗体");
    assert!(app.run_action(Action::MarkdownBold));
    settle(&mut app);
    assert!(doc_text(&app).starts_with("正文 **粗体** 字\n"));
    let sel = app.editor.active().unwrap().selection;
    assert_eq!(sel.to() - sel.from(), 2);
    assert!(app.run_action(Action::MarkdownBold));
    settle(&mut app);
    assert!(doc_text(&app).starts_with("正文 粗体 字\n"));
    // 高亮同样是行内格式：选中的文字加上 `==`，再来一次去掉。
    select(&mut app, "字");
    assert!(app.run_action(Action::MarkdownHighlight));
    settle(&mut app);
    assert!(doc_text(&app).starts_with("正文 粗体 ==字==\n"));
    assert!(app.run_action(Action::MarkdownHighlight));
    settle(&mut app);
    assert!(doc_text(&app).starts_with("正文 粗体 字\n"));
    // VS Code 方案中加粗与侧栏开关同键：有选区时加粗，没有时切换侧栏；IDEA 方案照常加粗。
    use crate::keymap::{KeyCode, Lookup, Mods, Preset, Stroke};
    let mods = if cfg!(target_os = "macos") {
        Mods::META
    } else {
        Mods::CTRL
    };
    let b = Stroke {
        key: KeyCode::Char('b'),
        mods,
    };
    let first = |app: &App| match app.lookup_shortcut(b, None) {
        Lookup::Run(actions) => actions.first().copied(),
        _ => None,
    };
    crate::keymap::install(Preset::VsCode, &Default::default());
    assert_eq!(first(&app), Some(Action::MarkdownBold));
    put_caret(&mut app, "字", true);
    assert_eq!(first(&app), Some(Action::ToggleSidebar));
    crate::keymap::install(Preset::Idea, &Default::default());
    assert_eq!(first(&app), Some(Action::MarkdownBold));
    assert!(app.run_action(Action::MarkdownCode));
    assert_eq!(doc_text(&app), "正文 粗体 `字`\n\n```\ncode\n```\n");
    app.run(winc_editor::Command::Undo);
    put_caret(&mut app, "code", false);
    let before = doc_text(&app);
    assert!(app.run_action(Action::MarkdownItalic));
    assert_eq!(doc_text(&app), before);
    // 源代码中同样可用（`markdown.shortcuts` 默认开着），关闭后同一个键执行其他命令。
    app.set_preview_mode(PreviewMode::Source);
    paint(&mut app);
    assert!(app.action_available(Action::MarkdownBold));
    app.config.markdown_shortcuts = Some(false);
    assert!(!app.action_available(Action::MarkdownBold));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 返回预览现在的排版结果。
fn laid(app: &App) -> &crate::app::preview::markdown::laid::Laid {
    app.preview.markdown.layout.as_ref().unwrap()
}

/// 回归：解析超过预算、在后台进行时连续输入汉字，光标越过下一块、下一项或下一格在解析结果
/// 中的起点，跳到其中。
#[test]
fn async_multibyte_typing_stays_in_current_block_and_table_cell() {
    let text = "甲\n\n乙\n\n- 项一\n- 项二\n\n| 左 | 右 |\n| --- | --- |\n| 一 | 二 |\n";
    let (mut app, dir) = live_doc("md-async-cjk", text);
    let caret = |app: &App| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        laid.caret_point(app.live_caret_source().unwrap()).unwrap()
    };

    // 段落：落后于后台解析时输入多个汉字，光标仍停在第一段同一行并向右推进。
    put_caret(&mut app, "甲", true);
    app.preview.markdown.cost = Some(std::time::Duration::from_secs(1));
    let p0 = caret(&app);
    for ch in ["一", "二", "三", "四"] {
        app.run(winc_editor::Command::Insert(ch.into()));
        paint(&mut app);
        let p = caret(&app);
        assert!((p.1 - p0.1).abs() < 1.0, "段落光标跳行: {p0:?} -> {p:?}");
        assert!(p.0 > p0.0, "段落光标未前进: {p0:?} -> {p:?}");
    }
    settle(&mut app);

    // 列表项：同一容器内的兄弟项同步平移，光标不跳到下一项。
    put_caret(&mut app, "项一", true);
    app.preview.markdown.cost = Some(std::time::Duration::from_secs(1));
    let l0 = caret(&app);
    for ch in ["丙", "丁", "戊"] {
        app.run(winc_editor::Command::Insert(ch.into()));
        paint(&mut app);
        let l = caret(&app);
        assert!((l.1 - l0.1).abs() < 1.0, "列表光标跳项: {l0:?} -> {l:?}");
        assert!(l.0 > l0.0, "列表光标未前进: {l0:?} -> {l:?}");
    }
    settle(&mut app);

    // 表格单元格：后续列同步平移，输入多字节中文不跳列。
    put_caret(&mut app, "| 一", true);
    app.preview.markdown.cost = Some(std::time::Duration::from_secs(1));
    let t0 = caret(&app);
    let mut prev_x = t0.0;
    for ch in ["天", "地", "玄", "黄"] {
        app.run(winc_editor::Command::Insert(ch.into()));
        paint(&mut app);
        let t = caret(&app);
        assert!(
            (t.1 - t0.1).abs() < 1.0,
            "表格光标换行/跳行: {t0:?} -> {t:?}"
        );
        assert!(t.0 > prev_x, "表格光标未前进: {prev_x} -> {t:?}");
        prev_x = t.0;
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 将光标放到第一处 `needle` 之后（`after` 为假时之前）并重绘，不等待后台解析。
fn move_caret(app: &mut App, needle: &str, after: bool) {
    let text = doc_text(app);
    let byte = text.find(needle).unwrap() + if after { needle.len() } else { 0 };
    let doc = app.editor.active_mut().unwrap();
    let pos = doc.text().rope().unwrap().byte_to_char(byte);
    doc.selection = winc_core::Selection::point(pos);
    paint(app);
}

/// 回归：解析在后台进行时输入，之后把光标移回前面（行首、上一块），光标所在的块被识别为上一块。
#[test]
fn moving_back_before_the_parse_keeps_the_caret_block() {
    let (mut app, dir) = live_doc("md-async-back", "甲\n\n乙\n\n丙\n");
    put_caret(&mut app, "丙", true);
    app.preview.markdown.cost = Some(std::time::Duration::from_secs(1));
    app.run(winc_editor::Command::Insert("一".into()));
    paint(&mut app);
    app.run(winc_editor::Command::LineStart { extend: false });
    paint(&mut app);
    let text = doc_text(&app);
    let live = app.live_leaf().unwrap();
    assert_eq!(live.leaf.start, text.find("丙").unwrap());
    // 移到改动之前的块：该块与其后未改动的块位置不变，改动之后的块按新增的字节后移。
    move_caret(&mut app, "甲", true);
    let live = app.live_leaf().unwrap();
    assert_eq!((live.block, live.leaf.start), (0, 0));
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let starts: Vec<usize> = laid.ranges.iter().map(|r| r.start).collect();
    assert!(starts.contains(&text.find("乙").unwrap()), "{starts:?}");
    assert!(starts.contains(&text.find("丙").unwrap()), "{starts:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 在可编辑的预览中按一次 `key`（回车、退格），预览不处理时交给编辑区，再等排版完成。
fn press_live(app: &mut App, key: winit::keyboard::NamedKey) {
    use winit::keyboard::{Key, NamedKey};
    if !app.markdown_key(&Key::Named(key), false) && key == NamedKey::Backspace {
        app.run(Command::Backspace { word: false });
    }
    settle(app);
}

/// 列表中新增的空项上退格：一次移除空白与记号，光标留在原有空行；再退格才删除空行。
#[test]
fn backspace_on_a_new_empty_item_removes_the_marker_then_the_line() {
    use winit::keyboard::NamedKey::{Backspace, Enter};

    let (mut app, dir) = live_doc("md-list-backspace", "1. aa\n2. bb\n3. cc\n");
    put_caret(&mut app, "bb", true);
    press_live(&mut app, Enter);
    app.insert_typed_text("  ".into());
    settle(&mut app);
    assert_eq!(with_caret(&app), "1. aa\n2. bb\n3.   |\n4. cc\n");
    press_live(&mut app, Backspace);
    assert_eq!(with_caret(&app), "1. aa\n2. bb\n|\n3. cc\n");
    let doc = app.editor.active().unwrap();
    let rope = doc.text().rope().unwrap();
    assert_eq!(
        doc.selection,
        winc_core::Selection::point(rope.line_to_char(2))
    );
    let source = doc_text(&app);
    let caret = app.live_caret_source().unwrap();
    let blank = laid(&app).caret_point(caret).unwrap();
    let above = laid(&app).caret_point(source.find("bb").unwrap()).unwrap();
    let below = laid(&app).caret_point(source.find("cc").unwrap()).unwrap();
    // 单个空行仍在同一个列表中，沿用正文缩进；只有额外的空行才会成为靠左的顶层空段落。
    assert!((blank.0 - above.0).abs() < 0.5, "{blank:?} {above:?}");
    assert!(
        above.1 < blank.1 && blank.1 < below.1,
        "{above:?} {blank:?} {below:?}"
    );
    settle(&mut app);
    let settled = laid(&app).caret_point(caret).unwrap();
    assert!(
        (settled.0 - blank.0).abs() < 0.5 && (settled.1 - blank.1).abs() < 0.5,
        "空行光标在重绘后应保持位置：{blank:?} {settled:?}"
    );
    press_live(&mut app, Backspace);
    assert_eq!(with_caret(&app), "1. aa\n2. bb|\n3. cc\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 松散的任务列表、删到只剩记号的任务项：每项只画一个任务框，不重复显示 `[ ]`。
#[test]
fn task_items_draw_one_box_each() {
    use winit::keyboard::NamedKey::Backspace;

    let (mut app, dir) = live_doc("md-loose-task", "- [ ] dd\n\n- [ ] hh\n");
    put_caret(&mut app, "dd", true);
    let laid_text = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert_eq!(laid_text, "dd\nhh\n");
    let _ = std::fs::remove_dir_all(&dir);

    let (mut app, dir) = live_doc("md-task-delete", "- [ ] dd\n- [ ] gg\n- [ ] hh\n");
    put_caret(&mut app, "gg", true);
    // 两次删去正文，第三次整体移除空任务项的标记。
    for _ in 0..3 {
        press_live(&mut app, Backspace);
    }
    assert_eq!(with_caret(&app), "- [ ] dd\n|\n- [ ] hh\n");
    let laid_text = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(!laid_text.contains("[ ]"), "{laid_text:?}");
    press_live(&mut app, Backspace);
    assert_eq!(with_caret(&app), "- [ ] dd|\n- [ ] hh\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn deleting_selected_link_label_in_live_preview_removes_whole_link() {
    use winit::keyboard::{Key, NamedKey};
    let dir = sample_folder("md-delete-link");
    let path = dir.join("doc.md");
    std::fs::write(
        &path,
        "# [标题](https://example.com)\n\n看 [文档](https://winc.dev) 与 [参考][ref]\n\n[ref]: https://example.org\n",
    )
    .unwrap();
    let mut app = app_with(&path, false);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);

    let content = |app: &App| {
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string()
    };

    // 1. 全选标题中链接的全部可见文字「标题」后退格，不残留 `[](https://example.com)`。
    let text = content(&app);
    let start = text.find("标题").unwrap();
    let (a, b) = (
        text[..start].chars().count(),
        text[..start + "标题".len()].chars().count(),
    );
    app.editor.active_mut().unwrap().selection = winc_core::Selection::new(a, b);
    assert!(app.markdown_key(&Key::Named(NamedKey::Backspace), false));
    assert_eq!(
        content(&app),
        "# \n\n看 [文档](https://winc.dev) 与 [参考][ref]\n\n[ref]: https://example.org\n"
    );

    // 2. 全选引用式链接的可见文字「参考」后删除，连同 `[` 与 `][ref]` 一并删除。
    let text = content(&app);
    let start = text.find("参考").unwrap();
    let (a, b) = (
        text[..start].chars().count(),
        text[..start + "参考".len()].chars().count(),
    );
    app.editor.active_mut().unwrap().selection = winc_core::Selection::new(a, b);
    assert!(app.markdown_key(&Key::Named(NamedKey::Delete), false));
    assert_eq!(
        content(&app),
        "# \n\n看 [文档](https://winc.dev) 与 \n\n[ref]: https://example.org\n"
    );

    // 3. 只选「文档」中的「文」后删除，仍保留链接结构。
    let text = content(&app);
    let start = text.find("文档").unwrap();
    let (a, b) = (
        text[..start].chars().count(),
        text[..start + "文".len()].chars().count(),
    );
    app.editor.active_mut().unwrap().selection = winc_core::Selection::new(a, b);
    assert!(!app.markdown_key(&Key::Named(NamedKey::Delete), false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn live_find_marks_follow_source_bytes_and_query_changes() {
    let text = "开头的中文段落\n\n第一处\n\n第二处\n";
    let (mut app, dir) = live_doc("md-find-marks", text);
    assert!(app.run_action(winc_keymap::Action::Find));
    for query in ["第一处", "第二处"] {
        app.bars.find.input.set_text(query);
        app.bars.search.query = query.into();
        app.search_changed();
        settle(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let (_, y, _) = laid.caret_point(text.find(query).unwrap()).unwrap();
        let row = y.round() as usize;
        assert_eq!(app.markdown_find_marks(), Some(&[row][..]));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// 回车续出有序列表项后撤销：选区回到回车之前的光标，重做回到新的一项，之后的输入不替换原文。
#[test]
fn undoing_a_live_rewrite_restores_the_caret() {
    use winit::keyboard::{Key, NamedKey};
    let (mut app, dir) = live_doc("md-undo-caret", "1. One\n2. Two\n3. Three\n");
    app.editor.active_mut().unwrap().selection = winc_core::Selection::point(6);
    assert!(app.markdown_key(&Key::Named(NamedKey::Enter), false));
    let after = app.editor.active().unwrap().selection;
    app.run(winc_editor::Command::Undo);
    assert_eq!(
        app.editor.active().unwrap().selection,
        winc_core::Selection::point(6)
    );
    app.run(winc_editor::Command::Redo);
    assert_eq!(app.editor.active().unwrap().selection, after);

    // 词内切换加粗、块间空行上带补行切换加粗：撤销回到原来的光标，重做回到标记内的选区。
    app.editor.active_mut().unwrap().selection = winc_core::Selection::point(4);
    app.live_format("**");
    let bold_after = app.editor.active().unwrap().selection;
    app.run(winc_editor::Command::Undo);
    assert_eq!(
        app.editor.active().unwrap().selection,
        winc_core::Selection::point(4)
    );
    app.run(winc_editor::Command::Redo);
    assert_eq!(app.editor.active().unwrap().selection, bold_after);

    let (mut gap_app, gap_dir) = live_doc("md-undo-gap-format", "Above\n\nBelow\n");
    gap_app.editor.active_mut().unwrap().selection = winc_core::Selection::point(6);
    gap_app.live_format("**");
    let gap_after = gap_app.editor.active().unwrap().selection;
    gap_app.run(winc_editor::Command::Undo);
    assert_eq!(
        gap_app.editor.active().unwrap().selection,
        winc_core::Selection::point(6)
    );
    gap_app.run(winc_editor::Command::Redo);
    assert_eq!(gap_app.editor.active().unwrap().selection, gap_after);

    let _ = std::fs::remove_dir_all(gap_dir);
    let _ = std::fs::remove_dir_all(dir);
}

/// 在可编辑预览中单击块级公式时，按下期间不得把光标回退到文档开头；松开后直接进入公式块（#2841）。
#[test]
fn clicking_math_block_does_not_jump_caret_to_document_start() {
    let text = "前文\n\n$$\na^2 + b^2 = c^2\n$$\n\n后文\n";
    let (mut app, dir) = live_doc("md-click-math", text);
    let after = text.find("后文").unwrap();
    let after_char = text[..after].chars().count();
    app.editor.active_mut().unwrap().selection = winc_core::Selection::point(after_char);
    app.start_live_editing();
    paint(&mut app);

    let (x, y, first_y) = {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let area = app.preview.markdown.area;
        let scroll = app.preview.markdown.scroll();
        let first_y = area.y + laid.pad - scroll + laid.tops[0];
        let math_y = area.y + laid.pad - scroll + laid.tops[1] + laid.blocks[1].block.height / 2.0;
        (laid.left + laid.key.width / 2.0, math_y, first_y)
    };
    app.click_markdown(x, y);
    app.ime.cursor = None;
    paint(&mut app);
    // 公式现在有独立的排版锚点，按下期间可以显示光标，但不能跳回首段。
    if let Some(caret) = app.ime.cursor {
        assert!(caret.y > first_y);
    }

    app.pointer.drag = crate::app::Drag::None;
    paint(&mut app);
    let caret = app.ime.cursor.expect("松开鼠标后公式块内应显示光标");
    assert!(caret.y > first_y);

    let _ = std::fs::remove_dir_all(dir);
}
