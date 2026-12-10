//! 预览中滚动、选择、查找以及与源代码相互定位的测试。

use super::*;

#[test]
fn keys_scroll_the_full_preview() {
    use winit::keyboard::{Key, NamedKey};

    let (mut app, dir) = readme("md-keys", false, PreviewMode::Preview);
    // 只读的文档：预览不能编辑，按键滚动预览。
    app.editor.active_mut().unwrap().readonly = true;
    assert!(!app.markdown_live());
    // 焦点在其他位置时点击预览，键盘焦点交给预览。
    app.focus = Focus::Tree;
    let area = app.preview.markdown.area;
    super::click(&mut app, (area.x + area.w / 2.0, area.y + area.h / 2.0));
    assert_eq!(app.focus, Focus::Editor);
    let max = app.preview.markdown.height - app.preview.markdown.area.h;
    assert!(max > 0.0);
    let key = |app: &mut App, key: Key, cmd: bool| {
        assert!(app.markdown_key(&key, cmd));
        app.preview.markdown.scroll()
    };
    let down = key(&mut app, Key::Named(NamedKey::ArrowDown), false);
    assert!(down > 0.0);
    assert_eq!(key(&mut app, Key::Named(NamedKey::ArrowUp), false), 0.0);
    // 翻页的距离大于一次 ↓ 的距离、小于预览高度，保留上一屏的部分内容。
    let page = key(&mut app, Key::Named(NamedKey::PageDown), false);
    assert!(page > down && page < app.preview.markdown.area.h);
    assert_eq!(key(&mut app, Key::Named(NamedKey::PageUp), false), 0.0);
    assert_eq!(key(&mut app, Key::Named(NamedKey::Space), false), page);
    assert_eq!(key(&mut app, Key::Named(NamedKey::End), false), max);
    assert_eq!(key(&mut app, Key::Named(NamedKey::Home), false), 0.0);
    assert_eq!(key(&mut app, Key::Named(NamedKey::ArrowDown), true), max);
    assert_eq!(key(&mut app, Key::Named(NamedKey::ArrowUp), true), 0.0);
    // 其他键交给编辑区。
    assert!(!app.markdown_key(&Key::Character("x".into()), false));

    // Esc 清除选区；没有选区时不处理。
    app.markdown_select_all();
    assert!(app.markdown_key(&Key::Named(NamedKey::Escape), false));
    assert!(app.preview.markdown.selection.is_none());
    assert!(!app.markdown_key(&Key::Named(NamedKey::Escape), false));

    // 分栏时焦点在左侧文字上：方向键仍然移动光标，不滚动预览。
    app.editor.active_mut().unwrap().readonly = false;
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    assert!(!app.markdown_key(&Key::Named(NamedKey::PageDown), false));
    // 点击右侧预览：键盘滚动预览（左侧同步滚动）；按键输入时焦点回到左侧。
    let area = app.preview.markdown.area;
    super::click(&mut app, (area.x + area.w / 2.0, area.y + area.h / 2.0));
    let before = app.preview.markdown.scroll();
    assert!(app.markdown_key(&Key::Named(NamedKey::PageDown), false));
    assert!(app.preview.markdown.scroll() > before);
    assert!(!app.markdown_key(&Key::Character("x".into()), false));
    assert!(!app.markdown_focused());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn document_edge_shortcuts_use_the_latest_markdown_height_and_keep_selection() {
    use crate::keymap::{KeyCode, Mods, Stroke};

    use_vscode_keys();
    let text = "A normal paragraph.\n\n".repeat(80);
    let (mut app, dir) = live_doc("markdown-edge-shortcuts", &text);
    app.select(2, 6);
    settle(&mut app);
    let selection = app.editor.active().unwrap().selection;
    for readonly in [false, true] {
        app.editor.active_mut().unwrap().readonly = readonly;
        settle(&mut app);
        let max = app.preview.markdown.max_scroll();
        let view = app.preview.markdown.area.h;
        assert!(max > view);
        // 命令先看到旧的估高，实际绘制应按重排后的滚动边界到达末尾。
        app.preview.markdown.height -= view;
        assert!(app.on_shortcut(Stroke {
            key: KeyCode::PageDown,
            mods: Mods::CTRL
        }));
        assert!(app.preview.markdown.scroll() < max);
        settle(&mut app);
        assert_eq!(
            app.preview.markdown.scroll(),
            app.preview.markdown.max_scroll()
        );
        assert!(app.on_shortcut(Stroke {
            key: KeyCode::PageUp,
            mods: Mods::CTRL
        }));
        settle(&mut app);
        assert_eq!(app.preview.markdown.scroll(), 0.0);
        assert_eq!(app.editor.active().unwrap().selection, selection);
        assert_eq!(doc_text(&app), text);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 预览的滚动条可以拖动：只看预览和分栏时均可，不会选中文字；分栏时左侧随之滚动。
#[test]
fn the_preview_scrollbar_can_be_dragged() {
    use crate::layout::{Scrollbar, scrollbar_thumb};

    for (mode, name) in [
        (PreviewMode::Preview, "md-drag-full"),
        (PreviewMode::Split, "md-drag-split"),
    ] {
        let (mut app, dir) = readme(name, false, mode);
        let area = app.preview.markdown.area;
        let height = app.preview.markdown.height;
        assert!(height > area.h, "{height} {}", area.h);
        let thumb = scrollbar_thumb(area, 0.0, height).unwrap();
        let (x, y) = (thumb.x + thumb.w / 2.0, thumb.y + thumb.h / 2.0);

        app.on_mouse_move(x, y);
        assert_eq!(app.pointer.hover, Hover::Scrollbar(Scrollbar::Markdown));
        app.on_mouse_down(MouseButton::Left);
        assert!(matches!(
            app.pointer.drag,
            crate::app::Drag::Scrollbar { .. }
        ));

        // 拖到底部：滚动到末尾，滑块位于底端。
        app.on_mouse_move(x, area.bottom() + 100.0);
        let end = height - area.h;
        assert!((app.preview.markdown.scroll() - end).abs() < 1.0, "{name}");
        paint(&mut app);
        assert!(app.preview.markdown.selection.is_none());
        if mode == PreviewMode::Split {
            assert!(app.editor.active().unwrap().scroll_line > 0.0);
        }

        // 拖回顶部。
        app.on_mouse_move(x, area.y - 100.0);
        assert!(app.preview.markdown.scroll() < 1.0, "{name}");
        app.on_mouse_up(MouseButton::Left);
        assert!(matches!(app.pointer.drag, crate::app::Drag::None));

        // 点击轨道：滑块移到点击处。
        app.on_mouse_move(x, area.bottom() - 2.0);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_up(MouseButton::Left);
        assert!(app.preview.markdown.scroll() > 0.0, "{name}");

        // 滚动条左侧仍然是选择文字。
        let left = app.preview.markdown.layout.as_ref().unwrap().left;
        app.on_mouse_move(left + 20.0, area.y + 50.0);
        app.on_mouse_down(MouseButton::Left);
        assert!(matches!(app.pointer.drag, crate::app::Drag::MarkdownText));
        app.on_mouse_up(MouseButton::Left);

        // 回到代码模式：同一个位置是编辑区的滚动条。
        app.set_preview_mode(PreviewMode::Source);
        settle(&mut app);
        let track = app.scroll_track();
        app.on_mouse_move(track.right() - 2.0, track.y + 4.0);
        assert_ne!(app.pointer.hover, Hover::Scrollbar(Scrollbar::Markdown));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn switching_modes_keeps_the_place() {
    let text: String = (0..60)
        .map(|i| format!("## 第 {i} 节\n\n第 {i} 节的正文。\n\n"))
        .collect();
    let (mut app, dir) = live_doc("md-switch", &text);
    // 预览滚动到第 30 节：切换为源代码后文字顶部是第 30 节的标题（第 120 行）。
    let y = crate::app::preview::markdown::laid::anchor_top(&app, "第-30-节").unwrap();
    app.scroll_markdown_to(y);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Source);
    paint(&mut app);
    let line = app.editor.active().unwrap().scroll_line;
    assert!((line - 120.0).abs() < 2.0, "{line}");
    // 文字滚动到第 10 节，切换回只看预览：预览顶部是第 10 节，光标所在的块不显示原文。
    app.editor.active_mut().unwrap().scroll_line = 40.0;
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let y = crate::app::preview::markdown::laid::anchor_top(&app, "第-10-节").unwrap();
    // 差值来自预览顶部的留白，分栏同步滚动的映射同样包含这段留白。
    let pad = app.preview.markdown.scroll() - y;
    assert!((0.0..=40.0).contains(&pad), "{pad}");
    assert!(
        !crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("## ")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn switching_editable_views_centers_the_active_end_and_keeps_the_selection() {
    use std::sync::Arc;
    use winc_core::Selection;

    use crate::app::preview::markdown::laid::LiveKey;

    let text: String = (0..620)
        .map(|i| format!("第 {i} 段 **加粗** 正文。\n\n"))
        .collect();
    let dir = sample_folder("md-switch-caret");
    let path = dir.join("notes.md");
    std::fs::write(&path, &text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    let source = text.find("第 450 段").unwrap() + "第 450 段 **".len();
    let head = text[..source].chars().count();
    let anchor = text[..text.find("第 463 段").unwrap()].chars().count();
    let mut cached_live: Option<(LiveKey, Arc<winc_typeset::LaidBlock>)> = None;
    for selection in [Selection::point(head), Selection::new(anchor, head)] {
        app.editor.active_mut().unwrap().selection = selection;
        app.focus = Focus::Tree;
        app.toggle_preview();
        assert!(app.preview.markdown.parsed.is_none());
        if let Some((live, block)) = &cached_live {
            // 绘制之前检查缓存本身，避免后续重排掩盖切离时误释放活动编辑块的问题。
            app.advance_markdown();
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            assert_eq!(laid.live.as_ref(), Some(live));
            assert!(Arc::ptr_eq(&laid.blocks[live.0].block, block));
            assert!(!laid.blocks[live.0].block.is_shed());
        }
        settle(&mut app);
        assert_eq!(app.focus, Focus::Editor);
        assert_eq!(app.editor.active().unwrap().selection, selection);
        assert_eq!(app.live_caret_source(), Some(source));
        assert!(app.live_caret_shown() && app.ime.cursor.is_some());
        let md = &app.preview.markdown;
        let laid = md.layout.as_ref().unwrap();
        let live = laid.live.as_ref().expect("活动端所在块应保留编辑布局");
        assert!(!laid.blocks[live.0].block.is_shed());
        cached_live = Some((live.clone(), Arc::clone(&laid.blocks[live.0].block)));
        let (_, y, h) = laid.caret_point(source).unwrap();
        assert!((y + h / 2.0 - md.scroll() - md.area.h / 2.0).abs() <= 1.0);

        // 后续滚动留在用户指定的位置；切回源码仍以选区活动端定位。
        app.scroll_markdown_to(100.0);
        paint(&mut app);
        assert_eq!(app.preview.markdown.scroll(), 100.0);
        app.choose_preview_mode(PreviewMode::Source);
        paint(&mut app);
        let doc = app.editor.active().unwrap();
        assert_eq!(doc.selection, selection);
        assert!(app.ime.cursor.is_some());
        let rows = doc.row_at(head) as f64 + 0.5 - doc.scroll_line;
        let y = rows * f64::from(app.fonts.line_height);
        assert!((y - f64::from(app.layout.text.h) / 2.0).abs() <= 1.0);
        app.advance_markdown();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_text_can_be_selected_and_copied() {
    use super::editor::navigation::press;
    use crate::keymap::KeyCode::Char;

    // 分栏时点击了预览：选择的是排版后的文字。可编辑的预览中选的是原文，见
    // `the_full_preview_edits_the_document`。
    let (mut app, dir) = readme("md-select", false, PreviewMode::Split);
    let area = app.preview.markdown.area;
    super::click(&mut app, (area.x + 5.0, area.bottom() - 5.0));
    assert!(app.markdown_focused());
    // ⌘A ⌘C：复制整份文字，段落之间换行，中文软换行处不插入空格，代码保持原样。
    assert!(press(&mut app, &["cmd"], Char('a')));
    assert!(press(&mut app, &["cmd"], Char('c')));
    let all = app.clipboard.copied.clone().unwrap();
    assert!(
        all.starts_with("winc 编辑器\n一个用 Rust 写的轻量编辑器，启动快"),
        "{all}"
    );
    assert!(all.contains("混排时按字换行，链接比如 GitHub 和 安装。"));
    assert!(all.contains("fn main() {\n    // 打印一行\n"));
    assert!(all.contains("下载发行版\n解压到 /Applications\n"));

    // 拖动选择一段（从「Rust」的 R 之后开始）；双击选中一个词。
    let at = all[..all.find("Rust").unwrap()].chars().count() + 1;
    let (x, y) = point_of(&app, at);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    // 拖到「混排」之后：按字的位置查找，不按行数计算（各系统的字体宽度不同，折行的位置也不同）。
    let end = all[..all.find("混排").unwrap()].chars().count() + 2;
    let (end_x, end_y) = point_of(&app, end);
    app.on_mouse_move(end_x, end_y);
    app.on_mouse_up(MouseButton::Left);
    let dragged = app.markdown_selected_text().unwrap();
    assert!(
        dragged.starts_with("ust 写的") && dragged.contains("混排"),
        "{dragged}"
    );
    // 拖动的按下在起点，再点一次即为双击：第二次按下紧接着第一次，与拖动用了多久无关。
    if let Some(last) = &mut app.pointer.last_click {
        last.at = std::time::Instant::now();
    }
    super::click(&mut app, (x, y));
    assert_eq!(app.markdown_selected_text().as_deref(), Some("Rust"));

    // 点击预览外部（文件树）：清除选区。
    let tree = app.layout.tree;
    super::click(&mut app, (tree.x + 10.0, tree.y + 10.0));
    assert!(app.preview.markdown.selection.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_and_source_point_at_each_other() {
    use super::editor::navigation::press;
    use crate::keymap::KeyCode::Char;

    let (mut app, dir) = readme("md-locate", false, PreviewMode::Split);
    assert!(press(&mut app, &["cmd"], Char('a')));
    // 全选把源代码光标移到文末；先完成这一帧的分栏滚动同步，再按预览的当前视口定位。
    paint(&mut app);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    // 样式标记、嵌套列表、代码块、表格、引用中的软换行和脚注都能对应到原文；点击链接会打开
    // 链接，不在此列。
    for target in [
        "启动快",
        "旧的写法",
        "第一次打开",
        "打印一行",
        "隔行铺底色",
        "可以有多行",
        "这是脚注",
    ] {
        let at = shown[..shown.find(target).unwrap()].chars().count();
        // 先滚动到可见位置。
        app.select_in_markdown(at, at + 1);
        paint(&mut app);
        let (x, y) = point_of(&app, at);
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_up(MouseButton::Left);
        paint(&mut app);
        let expected = SAMPLE[..SAMPLE.find(target).unwrap()].chars().count();
        let doc = app.editor.active().unwrap();
        assert_eq!(doc.selection, Selection::point(expected), "{target}");

        // 反向：光标所在的字在预览上落在点中的那一行。
        let source = app.markdown_caret_source().unwrap();
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let (_, top, _) =
            crate::app::preview::markdown::laid::point_of(laid, source).expect(target);
        let line = crate::app::preview::markdown::laid::offset_top(&app, at).expect(target);
        assert_eq!(top, line, "{target}");
    }

    // 只看预览时右键「在源代码中显示」：改为分栏，光标放到点中的字上。
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let at = shown[..shown.find("打印一行").unwrap()].chars().count();
    app.select_in_markdown(at, at + 1);
    paint(&mut app);
    let (x, y) = point_of(&app, at);
    assert!(app.markdown_context_target(x, y));
    app.reveal_markdown_source();
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.preview_mode(), PreviewMode::Split);
    let expected = SAMPLE[..SAMPLE.find("打印一行").unwrap()].chars().count();
    assert_eq!(doc.selection, Selection::point(expected));
    assert!(!app.preview.markdown.focused);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn command_f_searches_the_rendered_preview() {
    // 分栏时点击了预览：查找排版后的文字。
    let (mut app, dir) = readme("md-find", false, PreviewMode::Split);
    let area = app.preview.markdown.area;
    super::click(&mut app, (area.x + 5.0, area.bottom() - 5.0));
    assert!(app.markdown_focused());
    app.open_search(false);
    assert!(app.bars.find.open);
    app.bars.find.input.set_text("预览");
    app.bars.search.query = "预览".into();
    app.search_changed();
    paint(&mut app);
    // 「预览」在渲染后的文字里出现两次（表格一格、提示块一句），源码中的写法不计入。
    assert_eq!(app.bars.search.matches().len(), 2);
    assert_eq!(app.markdown_selected_text().as_deref(), Some("预览"));
    let first = app.preview.markdown.selection;
    app.find_next(false);
    assert_ne!(app.preview.markdown.selection, first);
    // 第二处在表格里，预览滚动到它的位置。
    assert!(app.preview.markdown.scroll() > 0.0);
    app.find_next(false);
    assert_eq!(app.preview.markdown.selection, first);
    // 预览没有「行」的概念：「只显示匹配的行」不生效。
    app.press_search_button(crate::layout::SearchButton::Filter);
    assert!(!app.bars.find.filter_lines);
    // 排版后的文字不可修改：不展开替换。
    app.close_search();
    app.open_search(true);
    assert!(!app.bars.find.replace_open);
    app.close_search();

    // 点击左侧文字后查找文字。
    let text = app.layout.text;
    super::click(&mut app, (text.x + 40.0, text.y + 5.0));
    assert!(!app.markdown_focused());
    app.open_search(false);
    app.search_changed();
    assert_eq!(
        app.bars.search.document(),
        app.editor.active().map(|d| d.id)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

fn draw_deferred_find(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

#[test]
fn find_diagnostics_link_a_preview_jump_to_the_painted_match() {
    let needle = "PrivateSearchNeedle";
    let text = format!("{needle} alpha\n\n{needle} beta\n\n{needle} gamma\n");
    let (mut app, dir) = live_doc("find-navigation-diagnostics", &text);
    app.store.config_path = Some(dir.join("config.json"));
    app.config.smooth_scrolling = Some(false);
    let log = dir.join("logs").join("find-navigation.log");

    app.open_search(false);
    app.bars.find.input.set_text(needle);
    app.bars.search.query = needle.into();
    app.search_changed();
    draw_deferred_find(&mut app);
    assert_eq!(app.bars.search.current, Some(0));
    app.find_next(false);
    draw_deferred_find(&mut app);
    assert_eq!(app.bars.search.current, Some(1));
    assert!(!log.exists());

    app.config.find_diagnostics = Some(true);
    app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
    app.begin_find_key_trace(false);
    app.find_next(true);
    app.end_find_key_trace();
    draw_deferred_find(&mut app);
    assert_eq!(app.bars.search.current, Some(0));
    let recorded = std::fs::read_to_string(&log).unwrap();
    assert_eq!(recorded.lines().count(), 1);
    for expected in [
        "trigger=enter backwards=true",
        "current=Some(2) total=3",
        "kind=Next(true)",
        "current=Some(1) total=3",
        "live_coordinates",
        "live_scroll",
        "preview_outlines",
        "visible=1",
        "end reason=settled",
    ] {
        assert!(recorded.contains(expected), "{expected}: {recorded}");
    }
    assert!(!recorded.contains(needle));
    let path = app.editor.active().unwrap().path.as_ref().unwrap();
    assert!(!recorded.contains(path.file_name().unwrap().to_str().unwrap()));

    app.begin_find_key_trace(false);
    app.end_find_key_trace();
    let recorded = std::fs::read_to_string(&log).unwrap();
    assert_eq!(recorded.lines().count(), 2);
    assert!(recorded.contains("end reason=key_not_dispatched_to_find"));

    // 模拟重排在动画帧内替换滚动位置，日志应保留原目标、帧起点和替换后的位置。
    app.find_next(false);
    app.preview.markdown.set_scroll(200.0);
    app.scroll.pane_glides.push(crate::app::scroll::PaneGlide {
        target: crate::app::ScrollTarget::Markdown,
        from: 0.0,
        clock: crate::app::Clock::frozen(
            std::time::Duration::ZERO,
            crate::app::animation::SCROLL_GLIDE,
        ),
    });
    let frame = app.begin_scroll_frame();
    app.preview.markdown.set_scroll(30.0);
    app.end_scroll_frame(frame);
    draw_deferred_find(&mut app);
    let recorded = std::fs::read_to_string(&log).unwrap();
    assert_eq!(recorded.lines().count(), 3);
    assert!(recorded.contains(
        "markdown_glide_discarded goal=200.00 shown_at_start=0.00 after_draw=Some(30.0)"
    ));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn live_find_lands_after_scroll_and_match_coordinates_are_corrected() {
    use crate::app::animation::{SCROLL_GLIDE, ease_out};
    use std::time::Duration;

    let gap = "An ordinary paragraph.\n\n".repeat(48);
    let text = format!("{gap}needle first\n\n{gap}needle second\n\n{gap}needle third\n\n{gap}");
    let (mut app, dir) = live_doc("md-find-corrected-glide", &text);
    app.config.ui_animations = Some(false);
    app.config.smooth_scrolling = Some(true);
    app.config.markdown_stop_offscreen_layout = Some(false);
    app.open_search(false);
    app.bars.find.input.set_text("needle");
    app.bars.search.query = "needle".into();
    app.search_changed();
    draw_deferred_find(&mut app);
    assert_eq!(app.bars.search.current, Some(0));
    let first = app.preview.markdown.scroll();
    app.find_next(false);
    draw_deferred_find(&mut app);
    assert_eq!(app.bars.search.current, Some(1));
    let second = app.preview.markdown.scroll();
    let view = app.preview.markdown.area.h;
    assert!(second - first > view);

    let tick = |app: &mut App, elapsed| {
        app.bars.find.live_find_clock = Some(crate::app::Clock::frozen(elapsed, SCROLL_GLIDE));
    };
    tick(&mut app, Duration::ZERO);
    app.find_next(true);
    draw_deferred_find(&mut app);
    assert_eq!(app.bars.search.current, Some(0));
    assert!(app.live_find_scrolling());

    // 模拟两处命中之间的估高校正：当前视口移位，第 1 处坐标不变。
    let middle = Duration::from_millis(32);
    tick(&mut app, middle);
    let frame = app.begin_scroll_frame();
    let corrected = app.preview.markdown.scroll() + view;
    app.preview.markdown.set_scroll(corrected);
    let laid = app.preview.markdown.layout.take().unwrap();
    app.finish_live_find_frame(&laid, true);
    app.preview.markdown.layout = Some(laid);
    app.end_scroll_frame(frame);
    assert!(app.live_find_scrolling());

    let later = Duration::from_millis(64);
    tick(&mut app, later);
    let frame = app.begin_scroll_frame();
    let remaining = (later - middle).as_secs_f32() / (SCROLL_GLIDE - middle).as_secs_f32();
    let expected = corrected + (first - corrected) * ease_out(remaining);
    let shown = app.preview.markdown.scroll();
    assert!((shown - expected).abs() < 1.0, "{shown} != {expected}");
    app.end_scroll_frame(frame);

    // 最后一帧中，匹配之前的块也可能变高，把匹配移出原来的落点。
    tick(&mut app, SCROLL_GLIDE);
    let frame = app.begin_scroll_frame();
    let md = &mut app.preview.markdown;
    let old_goal = md.scroll();
    let mut laid = md.layout.take().unwrap();
    let block = laid
        .ranges
        .iter()
        .rposition(|range| range.contains(&gap.len()))
        .unwrap();
    let growth = 2.0 * view;
    for top in &mut laid.tops[block..] {
        *top += growth;
    }
    laid.height += growth;
    md.height += growth;
    laid.caret.set(None);
    app.finish_live_find_frame(&laid, true);
    app.preview.markdown.layout = Some(laid);
    app.end_scroll_frame(frame);
    assert!(app.live_find_waiting());

    draw_deferred_find(&mut app);
    assert!(!app.live_find_waiting());
    let md = &app.preview.markdown;
    let (_, y, h) = md.layout.as_ref().unwrap().caret_point(gap.len()).unwrap();
    let screen_y = md.area.y + y - md.scroll();
    assert!((md.scroll() - old_goal - growth).abs() < 1.0);
    assert!(screen_y >= app.layout.search.bottom() && screen_y + h <= md.area.bottom());

    tick(&mut app, Duration::ZERO);
    app.find_next(false);
    draw_deferred_find(&mut app);
    assert!(app.live_find_scrolling());
    app.scroll_markdown_to(0.0);
    tick(&mut app, SCROLL_GLIDE);
    draw_deferred_find(&mut app);
    assert!(!app.live_find_waiting());
    assert!(app.preview.markdown.scroll() < 1.0);

    std::fs::remove_dir_all(dir).unwrap();
}

fn deferred_find_preview(name: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("WAITING.md");
    let text = format!(
        "First **needle**.

{}Last **needle**.
",
        "A paragraph with enough words to occupy several wrapped lines. ".repeat(20)
            + &"

Repeated paragraph content for offscreen layout.

"
            .repeat(300),
    );
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.smooth_scrolling = Some(false);
    app.config.markdown_stop_offscreen_layout = Some(true);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    app.wait_for_markdown();
    app.preview.markdown.catch_up.budget = None;
    for _ in 0..8 {
        draw_deferred_find(&mut app);
    }
    assert!(app.preview.markdown.layout.as_ref().unwrap().incomplete());
    app.preview.markdown.focused = true;
    assert!(app.markdown_focused());
    (app, dir)
}

fn finish_deferred_find(app: &mut App, expect_jump: bool) {
    for _ in 0..32 {
        draw_deferred_find(app);
        if !app.preview.markdown.layout.as_ref().unwrap().incomplete() {
            if expect_jump {
                assert!(
                    app.bars.search.current_match().is_some()
                        || app.bars.find.pending_jump.is_some(),
                    "补齐全文的同一帧应重放定位，或交给已有的分帧搜索继续"
                );
                if app.bars.search.current_match().is_none()
                    || (app.bars.find.open && !app.bars.search.is_complete())
                {
                    continue;
                }
            }
            return;
        }
    }
    panic!("查找请求应按分帧预算补齐完整预览文字并恢复导航");
}

#[test]
fn rendered_query_waits_for_complete_text_and_then_selects_its_first_match() {
    let (mut app, dir) = deferred_find_preview("md-find-deferred-query");
    app.open_search(false);
    draw_deferred_find(&mut app);
    assert!(
        app.preview.markdown.layout.as_ref().unwrap().incomplete(),
        "空查询不应精排全文"
    );
    app.bars.find.input.set_text("needle");
    app.bars.search.query = "needle".into();
    app.search_changed();
    assert!(app.preview.markdown.selection.is_none());
    assert!(app.preview.markdown.find_doc.is_none());
    finish_deferred_find(&mut app, true);
    assert_eq!(app.markdown_selected_text().as_deref(), Some("needle"));
    let text = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let start = text[..text.find("needle").unwrap()].chars().count();
    assert_eq!(app.preview.markdown.selection, Some((start, start + 6)));
    assert_eq!(app.bars.search.total_matches(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn closed_find_bar_replays_deferred_f3_in_the_requested_direction() {
    for backwards in [false, true] {
        let (mut app, dir) = deferred_find_preview(&format!("md-find-deferred-f3-{backwards}"));
        app.bars.search.query = "needle".into();
        assert!(!app.bars.find.open);
        app.find_again(backwards);
        assert!(app.preview.markdown.find_doc.is_none());
        finish_deferred_find(&mut app, true);
        assert!(!app.bars.find.open);
        let text = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let byte = if backwards {
            text.rfind("needle").unwrap()
        } else {
            text.find("needle").unwrap()
        };
        let start = text[..byte].chars().count();
        assert_eq!(app.preview.markdown.selection, Some((start, start + 6)));
        assert_eq!(app.markdown_selected_text().as_deref(), Some("needle"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn closing_find_or_switching_documents_cancels_deferred_preview_navigation() {
    for switch in [false, true] {
        let (mut app, dir) = deferred_find_preview(&format!("md-find-deferred-cancel-{switch}"));
        app.open_search(false);
        app.bars.search.query = "needle".into();
        app.search_changed();
        assert!(app.preview.markdown.find_doc.is_none());
        if switch {
            let other = dir.join("OTHER.md");
            std::fs::write(
                &other,
                "Unrelated document.
",
            )
            .unwrap();
            app.open_path(&other);
            app.advance_search();
            app.open_path(&dir.join("WAITING.md"));
            app.set_preview_mode(PreviewMode::Split);
            app.wait_for_markdown();
            app.preview.markdown.focused = true;
            draw_deferred_find(&mut app);
            // 仅补齐全文，不发出新的导航请求，确认旧请求已经取消。
            app.markdown_find_doc();
        } else {
            app.close_search();
        }
        finish_deferred_find(&mut app, false);
        assert!(app.preview.markdown.selection.is_none());
        assert!(app.bars.find.pending_jump.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 输入扩展后仍按打开查找时的预览位置定位，不跟随短查询临时选中的后继。
#[test]
fn rendered_find_keeps_its_original_anchor_while_the_query_grows() {
    for (mode, name) in [
        (PreviewMode::Preview, "md-find-anchor-readonly"),
        (PreviewMode::Split, "md-find-anchor-split"),
    ] {
        let (mut app, dir) = live_doc(name, "**apple** | **apple** | **apple**\n");
        if mode == PreviewMode::Split {
            app.set_preview_mode(mode);
            settle(&mut app);
            app.preview.markdown.focused = true;
        } else {
            app.editor.active_mut().unwrap().readonly = true;
            settle(&mut app);
        }
        assert!(app.markdown_focused());
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let starts: Vec<_> = shown
            .match_indices("apple")
            .map(|(byte, _)| shown[..byte].chars().count())
            .collect();
        assert_eq!(starts.len(), 3);
        let anchor = starts[1] + 2;
        app.preview.markdown.selection = Some((anchor, anchor));
        app.open_search(false);
        app.edit_field(|field| {
            field.select_all();
            field.insert("a")
        });
        assert_eq!(
            app.preview.markdown.selection,
            Some((starts[2], starts[2] + 1))
        );
        // "ap" 的结尾恰好位于原起点，扩展查询应回到第二个单词。
        app.edit_field(|field| field.insert("p"));
        assert_eq!(
            app.preview.markdown.selection,
            Some((starts[1], starts[1] + 2))
        );
        app.edit_field(|field| field.insert("ple"));
        paint(&mut app);
        assert_eq!(
            app.preview.markdown.selection,
            Some((starts[1], starts[1] + 5))
        );
        assert_eq!(app.markdown_selected_text().as_deref(), Some("apple"));
        assert_eq!(app.focus, Focus::Search);
        assert_eq!(doc_text(&app), "**apple** | **apple** | **apple**\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 唯一结果再次命中时也要跳转；平时手动滚动不能被未变化的选区拉回。
#[test]
fn finding_the_same_live_match_recentres_after_manual_scroll() {
    let text = format!(
        "{}唯一结果\n\n{}",
        "前面的段落\n\n".repeat(50),
        "后面的段落\n\n".repeat(50)
    );
    let (mut app, dir) = live_doc("md-find-same-result", &text);
    app.open_search(false);
    app.edit_field(|field| {
        field.select_all();
        field.insert("唯一结果")
    });
    settle(&mut app);
    assert_eq!(app.bars.search.matches().len(), 1);
    let selected = app.editor.active().unwrap().selection;
    let check_centre = |app: &App| {
        let md = &app.preview.markdown;
        let laid = md.layout.as_ref().unwrap();
        let doc = app.editor.active().unwrap();
        let source = doc.text().rope().unwrap().char_to_byte(selected.from());
        let (_, y, h) = laid.caret_point(source).unwrap();
        let top = app.layout.search.bottom() - md.area.y + 8.0;
        let at = (y + h / 2.0 - md.scroll() - top) / (md.area.h - top);
        assert!((0.45..0.55).contains(&at), "匹配在 {at} 高处");
    };
    check_centre(&app);
    for backwards in [false, true, false] {
        app.scroll_markdown_to(0.0);
        paint(&mut app);
        assert_eq!(app.preview.markdown.scroll(), 0.0);
        app.find_next(backwards);
        settle(&mut app);
        assert_eq!(app.editor.active().unwrap().selection, selected);
        assert_eq!(app.focus, Focus::Search);
        check_centre(&app);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 尚未画出第一帧时提交的查找不能被预览初始化清掉。
#[test]
fn live_find_before_the_first_frame_waits_for_layout() {
    let dir = sample_folder("md-find-before-layout");
    let path = dir.join("NEW.md");
    let text = [
        "开头",
        &"前文\n\n".repeat(40),
        "唯一结果",
        &"\n\n后文".repeat(40),
    ]
    .join("\n\n");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.set_preview_mode(PreviewMode::Preview);
    assert!(app.preview.markdown.layout.is_none());
    app.open_search(false);
    app.edit_field(|field| {
        field.select_all();
        field.insert("唯一结果")
    });
    settle(&mut app);
    let md = &app.preview.markdown;
    assert!(md.scroll() > 0.0);
    let laid = md.layout.as_ref().unwrap();
    let (_, y, h) = laid.caret_point(app.live_caret_source().unwrap()).unwrap();
    let top = app.layout.search.bottom() - md.area.y + 8.0;
    let at = (y + h / 2.0 - md.scroll() - top) / (md.area.h - top);
    assert!((0.45..0.55).contains(&at), "匹配在 {at} 高处");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 顶部匹配能出现在展开的替换条下面，关闭查找后恢复原来的纵向留白。
#[test]
fn first_live_match_clears_the_replace_bar_and_restores_padding() {
    let (mut app, dir) = live_doc(
        "md-find-first-row",
        &format!("首行匹配\n\n{}", "后面的段落\n\n".repeat(40)),
    );
    let (padding, width) = {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        (laid.pad, laid.width())
    };
    app.open_search(false);
    app.edit_field(|field| {
        field.select_all();
        field.insert("首行匹配")
    });
    app.press_search_button(crate::layout::SearchButton::Expand);
    app.find_next(false);
    settle(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let (_, y, _) = laid.caret_point(0).unwrap();
    let md = &app.preview.markdown;
    assert!(md.area.y + y - md.scroll() >= app.layout.search.bottom() + 4.0);
    assert_eq!(laid.width(), width);
    app.close_search();
    settle(&mut app);
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, padding);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 表格的横向位置被手动滚开后，同一结果仍重新进入可见范围。
#[test]
fn finding_the_same_live_match_reveals_a_scrolled_table() {
    let columns = 24;
    let head = (1..=columns)
        .map(|n| format!("列标题{n}"))
        .collect::<Vec<_>>();
    let mut cells = (1..columns).map(|n| format!("数值{n}")).collect::<Vec<_>>();
    cells.push("唯一结果".into());
    let text = format!(
        "前文\n\n| {} |\n|{}\n| {} |\n\n后文\n",
        head.join(" | "),
        "---|".repeat(columns),
        cells.join(" | "),
    );
    let (mut app, dir) = live_doc("md-find-table-again", &text);
    app.open_search(false);
    app.edit_field(|field| {
        field.select_all();
        field.insert("唯一结果")
    });
    settle(&mut app);
    let selected = app.editor.active().unwrap().selection;
    // 键盘查找不激活悬停控件；先移到实际可见的匹配上，让表格登记它的滚动条。
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let at = shown[..shown.find("唯一结果").unwrap()].chars().count();
    let cell = point_of(&app, at);
    app.on_mouse_move(cell.0, cell.1);
    paint(&mut app);
    let bar = app.hits.markdown_table_bar.expect("悬停的表格有滚动条");
    assert!(app.markdown_table_scroll(bar.key) > 0.0);
    let md = &app.preview.markdown;
    let source = app
        .editor
        .active()
        .unwrap()
        .text()
        .rope()
        .unwrap()
        .char_to_byte(selected.from());
    let (_, y, h) = md.layout.as_ref().unwrap().caret_point(source).unwrap();
    let point = (bar.track.x + 20.0, md.area.y + y + h / 2.0 - md.scroll());
    app.on_mouse_move(point.0, point.1);
    app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        10_000.0, 0.0,
    )));
    paint(&mut app);
    assert_eq!(app.markdown_table_scroll(bar.key), 0.0);
    app.find_next(false);
    settle(&mut app);
    assert_eq!(app.editor.active().unwrap().selection, selected);
    assert!(app.markdown_table_scroll(bar.key) > 0.0);
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref().unwrap();
    let (x, y, h) = laid.caret_point(source).unwrap();
    assert!(
        md.area
            .contains(laid.left + x, md.area.y + y + h / 2.0 - md.scroll())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Home、End 按预览中折行后的显示行移动：一段原文折成多行时，End 停在本行的右端，光标不换行；
/// 再按 ↓ 到下一行的右端，Home 回到该行的开头。
#[test]
fn home_and_end_follow_the_wrapped_rows() {
    use winit::keyboard::{Key, NamedKey};
    let para = "折行的段落".repeat(40);
    let (mut app, dir) = live_doc("md-row-edges", &format!("前文\n\n{para}\n\n后文\n"));
    let start = doc_text(&app).find(&para).unwrap();
    put_caret(&mut app, "折行的段落折", false);
    let caret = |app: &App| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let (x, y, _) = laid.caret_point(app.live_caret_source().unwrap()).unwrap();
        (x, y)
    };
    let first = caret(&app);
    assert!(app.markdown_key(&Key::Named(NamedKey::End), false));
    settle(&mut app);
    let end = caret(&app);
    let at = app.live_caret_source().unwrap();
    assert!(at > start && at < start + para.len(), "{at}");
    assert!(
        (end.1 - first.1).abs() < 0.5 && end.0 > first.0 + 100.0,
        "{end:?}"
    );
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowDown), false));
    settle(&mut app);
    let below = caret(&app);
    assert!(
        below.1 > end.1 + 10.0 && (below.0 - end.0).abs() < 20.0,
        "{below:?}"
    );
    assert!(app.markdown_key(&Key::Named(NamedKey::Home), false));
    settle(&mut app);
    let home = caret(&app);
    assert!((home.1 - below.1).abs() < 0.5 && home.0 < 1.0, "{home:?}");
    assert_eq!(app.live_caret_source().unwrap(), at);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：分栏时文字滚到底，预览中折行较多的内容还没有到底。
#[test]
fn the_split_preview_reaches_its_end_with_the_text() {
    let item = format!("- {}\n", "lorem ipsum dolor sit amet ".repeat(40));
    let (mut app, dir) = live_doc("md-split-end", &item.repeat(120));
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    let max = app.max_scroll_line();
    let scrolled = |app: &mut App, row: f64| {
        app.set_active_scroll(row);
        settle(app);
        let preview = &app.preview.markdown;
        (preview.scroll(), preview.max_scroll())
    };
    let (at, bottom) = scrolled(&mut app, max);
    assert!(max > 0.0 && bottom > 0.0);
    assert!((at - bottom).abs() < 1.0, "{at} {bottom}");
    // 最后一屏之前按行对应，位置随文字单调变化。
    let (half, _) = scrolled(&mut app, max / 2.0);
    assert!(half > 0.0 && half < at, "{half} {at}");
    assert_eq!(scrolled(&mut app, 0.0).0, 0.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `markdown.font` 只更换预览正文的字体，界面文字不变；清空后与界面字体相同。
#[cfg(target_os = "macos")]
#[test]
fn the_preview_font_setting_changes_only_the_preview_body() {
    use cpui_render::FontKind;
    let (mut app, dir) = readme("md-font", false, PreviewMode::Split);
    let widths = |app: &App| {
        let renderer = app.frame.renderer.as_ref().unwrap();
        let width = |kind| {
            renderer
                .font_system()
                .measure(Font::new(kind, 13.0), "winc 编辑器 Preview")
        };
        (width(PROSE_FONT), width(FontKind::Ui))
    };
    let (body, ui) = widths(&app);
    assert_eq!(body, ui);

    app.config.markdown_font = Some("Courier New".to_owned());
    app.apply_fonts().unwrap();
    paint(&mut app);
    let (changed, same) = widths(&app);
    assert_ne!(changed, body);
    assert_eq!(same, ui);

    app.config.markdown_font = None;
    app.apply_fonts().unwrap();
    assert_eq!(widths(&app), (body, ui));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 预览默认与编辑区字号一致，包含小数字号；显式设置后使用独立的预览字号。
#[test]
fn the_preview_size_setting_overrides_the_editor_size() {
    use crate::layout::Setting;
    let (mut app, dir) = readme("md-size", false, PreviewMode::Split);
    let body = |app: &mut App| {
        paint(app);
        app.preview.markdown.layout.as_ref().unwrap().key.base
    };
    assert_eq!(app.fonts.code, 15.0);
    assert_eq!(body(&mut app), app.fonts.code);
    app.config.editor_size = Some(15.5);
    app.apply_font_sizes();
    assert_eq!(body(&mut app), 15.5);
    app.config.markdown_size = Some(app.fonts.code);
    assert_eq!(body(&mut app), app.fonts.code);
    // 设置页的步进按钮从当前显示的字号起调整。
    app.settings_adjust(Setting::MarkdownSize, true);
    assert_eq!(app.config.markdown_size, Some(app.fonts.code + 0.5));
    assert_eq!(body(&mut app), app.fonts.code + 0.5);
    // 调回编辑区字号时清除设置，之后继续跟随编辑区。
    let editor_size = app.fonts.code;
    app.config.markdown_size = Some(editor_size - 0.5);
    app.settings_adjust(Setting::MarkdownSize, true);
    assert_eq!(app.config.markdown_size, None);
    assert_eq!(body(&mut app), editor_size);
    app.config.markdown_size = Some(20.0);
    app.config.editor_size = Some(17.0);
    app.apply_font_sizes();
    assert_eq!(body(&mut app), 20.0);
    app.config.markdown_size = None;
    assert_eq!(body(&mut app), 17.0);
    let _ = std::fs::remove_dir_all(&dir);
}
