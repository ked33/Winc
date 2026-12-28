//! 在差异视图中编辑与移动光标的测试。

use super::*;

#[test]
fn diff_text_clicks_and_cursors_work_like_the_editor() {
    use crate::app::diff::DIFF_TEXT_PAD;
    use crate::app::input::context_menu::{MenuCommand, MenuTarget};
    use winc_editor::diff_view::LEFT;
    use winit::keyboard::ModifiersState;

    let dir = search_folder("git-diff-clicks");
    if !long_repo(&dir) {
        return;
    }
    let file = winc_editor::canonical_path(&dir.join("src/main.rs"));
    let mut app = app_with(&dir, false);
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return;
    }
    app.fetch_changes(&file, Target::Open);
    paint(&mut app);
    // 第 `side` 侧第 `line` 行（从 0 起）第 `col` 列的窗口坐标；`gutter` 为真时取该行行号处的坐标。
    let at = |app: &App, side: usize, line: usize, col: usize, gutter: bool| {
        let view = app.editor.active().unwrap().diff.as_deref().unwrap();
        let parts = app.diff_parts(view);
        let row = view.rows[side]
            .iter()
            .position(|r| matches!(r, SideRow::Line { line: l, .. } if *l == line))
            .unwrap();
        let lh = app.fonts.line_height;
        let pane = parts.panes[side];
        let x = if gutter {
            pane.gutter.x + pane.gutter.w / 2.0
        } else {
            pane.text.x + DIFF_TEXT_PAD + (col as f32 + 0.3) * app.metrics.cell
        };
        (x, parts.body.y + (row as f32 + 0.5) * lh)
    };
    let source = |app: &App| {
        app.editor
            .documents
            .iter()
            .position(|d| d.diff.is_none() && d.path.as_deref() == Some(file.as_path()))
            .unwrap()
    };
    let selected = |app: &App| {
        if let Some(selected) = app
            .editor
            .active()
            .and_then(|doc| doc.diff.as_deref())
            .and_then(|view| view.read_selected())
        {
            return selected;
        }
        let doc = &app.editor.documents[source(app)];
        doc.text_range(doc.selection.from(), doc.selection.to())
            .unwrap_or_default()
    };
    // 按下、松开，按住期间鼠标轻微抖动（横向移动一个像素）。
    let press = |app: &mut App, (x, y): (f32, f32)| {
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_move(x + 1.0, y);
        app.on_mouse_up(MouseButton::Left);
    };

    // 右侧：双击选词、三击选行，按住期间轻微抖动也不会缩小选区。
    let word = at(&app, RIGHT, 5, 6, false);
    press(&mut app, word);
    press(&mut app, word);
    assert_eq!(selected(&app), "value_5");
    assert!(
        !app.editor
            .documents
            .iter()
            .any(|doc| { doc.diff.is_none() && doc.path.as_deref() == Some(file.as_path()) })
    );
    press(&mut app, word);
    assert_eq!(selected(&app), "let value_5 = 500;\n");

    // 点击行号选中整行，拖到下一行的行号选中两行。
    app.pointer.last_click = None;
    let (x, y) = at(&app, RIGHT, 6, 0, true);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    let (x, y) = at(&app, RIGHT, 7, 0, true);
    app.on_mouse_move(x, y);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(selected(&app), "let value_6 = 6;\nlet value_7 = 7;\n");

    // Ctrl（macOS 为 ⌥）单击再添加一个光标，键入的字符出现在两处。
    app.pointer.last_click = None;
    let point = at(&app, RIGHT, 6, 0, false);
    click(&mut app, point);
    app.pointer.modifiers = if cfg!(target_os = "macos") {
        ModifiersState::ALT
    } else {
        ModifiersState::CONTROL
    };
    let point = at(&app, RIGHT, 7, 0, false);
    click(&mut app, point);
    app.pointer.modifiers = ModifiersState::empty();
    assert_eq!(app.editor.documents[source(&app)].selections().0.len(), 2);
    assert!(app.diff_edit_text("X"));
    let text = app.editor.documents[source(&app)]
        .text()
        .rope()
        .unwrap()
        .to_string();
    assert!(text.contains("Xlet value_6 = 6;\nXlet value_7"), "{text}");
    assert!(app.run_action(Action::RemoveSecondaryCursors));
    assert_eq!(app.editor.documents[source(&app)].selections().0.len(), 1);
    assert!(app.run_action(Action::Undo));
    assert!(
        app.editor
            .active()
            .unwrap()
            .diff
            .as_deref()
            .unwrap()
            .editing
    );

    // ⌘D：再选中下一处同样的词。
    app.pointer.last_click = None;
    let word = at(&app, RIGHT, 8, 1, false);
    press(&mut app, word);
    press(&mut app, word);
    assert_eq!(selected(&app), "let");
    assert!(app.run_action(Action::AddNextOccurrence));
    assert_eq!(app.editor.documents[source(&app)].selections().0.len(), 2);
    assert!(app.run_action(Action::RemoveSecondaryCursors));

    // 右键：右侧有剪切、复制、粘贴，光标在改动上时可以回滚该处。
    let point = at(&app, RIGHT, 5, 2, false);
    right_click(&mut app, point);
    assert!(matches!(
        app.overlays.context_menu.as_ref().unwrap().target,
        MenuTarget::Diff(_, true)
    ));
    let commands = menu_commands(&app);
    assert!(commands.contains(&(MenuCommand::Paste, true)));
    assert!(commands.contains(&(MenuCommand::GitRevertHunk, true)));
    let point = at(&app, RIGHT, 8, 2, false);
    right_click(&mut app, point);
    assert!(menu_commands(&app).contains(&(MenuCommand::GitRevertHunk, false)));

    // 左侧：双击选词，点击行号选中整行，右键菜单只有复制。先关闭已打开的菜单：菜单打开时，
    // 点击菜单外只关闭菜单。
    app.dismiss_popup();
    app.pointer.last_click = None;
    let word = at(&app, LEFT, 5, 6, false);
    press(&mut app, word);
    press(&mut app, word);
    let view = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert!(!view.editing);
    assert_eq!(view.read_selected().unwrap(), "value_5");
    app.pointer.last_click = None;
    let point = at(&app, LEFT, 9, 0, true);
    click(&mut app, point);
    let view = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert_eq!(view.read_selected().unwrap(), "let value_9 = 9;\n");
    let point = at(&app, LEFT, 9, 3, false);
    right_click(&mut app, point);
    // 左侧只读：复制，以及开关这一侧的逐行追溯。
    let menu = [(MenuCommand::Copy, true), (MenuCommand::ToggleBlame, true)];
    assert_eq!(menu_commands(&app), menu);
    let view = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert_eq!(view.read_selected().unwrap(), "let value_9 = 9;\n");
}

/// 只读差异快照中的查找规则：替换快捷键只打开查找；预填规则与编辑器相同；长匹配横向
/// 滚动到末端可见；单栏布局下未改动的行同样标出左侧的匹配；其他文档等待中的跳转作废。
#[test]
fn find_in_a_commit_diff_follows_the_editor_rules() {
    use winc_editor::diff_view::{DiffSide, DiffView, LEFT, ReadSelection};

    let dir = sample_folder("diff-commit-find-rules");
    let mut app = app_with(&dir.join("short.rs"), false);
    let other = app.editor.active().unwrap().id;
    let language = winc_syntax::detect("main.rs");
    let side = |text: &str| DiffSide::new("abc1234", text, None, language);
    let wide = format!(
        "{} long_identifier_at_the_far_right_end_of_the_line\n",
        "x".repeat(400)
    );
    let old = format!("a -> b\nleft only\n{wide}");
    let new = format!("a -> b\nright only\n{wide}");
    app.editor
        .show_diff_in(None, "main.rs", DiffView::new(side(&old), side(&new)), None);
    paint(&mut app);
    let set_read = |app: &mut App, side: usize, range: (usize, usize)| {
        let view = app
            .editor
            .active_mut()
            .unwrap()
            .diff
            .as_deref_mut()
            .unwrap();
        view.read_selection = Some(ReadSelection { side, range });
    };

    // 替换快捷键只打开查找；光标在符号 `->` 上时不预填。
    set_read(&mut app, LEFT, (3, 3));
    app.bars.search.query.clear();
    app.open_search(true);
    assert!(app.bars.find.open && !app.bars.find.replace_open);
    assert_eq!(app.bars.search.query, "");

    // 长匹配横向滚动到能显示其末端，且不越过起点。
    app.bars
        .find
        .input
        .set_text("long_identifier_at_the_far_right_end_of_the_line");
    app.bars.search.query = "long_identifier_at_the_far_right_end_of_the_line".into();
    app.search_changed();
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    let view = doc.diff.as_deref().unwrap();
    let parts = app.diff_parts(view);
    let width = parts.panes[LEFT].text.w - 2.0 * crate::app::diff::DIFF_TEXT_PAD;
    let (x, x_end) = (401.0 * app.metrics.cell, 449.0 * app.metrics.cell);
    assert!(
        doc.scroll_x <= x && x_end <= doc.scroll_x + width,
        "{}",
        doc.scroll_x
    );

    // 查找快照时，其他文档等待中的跳转作废。
    let mut context = app.find_context().unwrap();
    context.document = other;
    app.bars.find.pending_jump =
        Some((context, 0, crate::app::editor::find::FindJump::Next(false)));
    app.advance_search();
    assert_eq!(app.bars.find.pending_jump, None);

    // 单栏布局：未改动的行按右侧绘制，查找左侧时同样标出匹配。
    app.close_search();
    let doc = app.editor.active_mut().unwrap();
    doc.scroll_x = 0.0;
    doc.scroll_line = 0.0;
    doc.diff.as_deref_mut().unwrap().set_unified(true);
    set_read(&mut app, LEFT, (0, 0));
    paint(&mut app);
    let row = |app: &App| {
        let renderer = app.frame.renderer.as_ref().unwrap();
        let (scale, image) = (renderer.scale(), renderer.snapshot().unwrap());
        let doc = app.editor.active().unwrap();
        let view = doc.diff.as_deref().unwrap();
        let parts = app.diff_parts(view);
        // 单栏的第 0 行是未改动的 `a -> b`。
        let y = ((parts.body.y + app.fonts.line_height * 0.5) * scale) as usize;
        let w = image.width as usize;
        image.pixels[y * w..(y + 1) * w].to_vec()
    };
    let plain = row(&app);
    app.open_search(false);
    app.bars.find.input.set_text("->");
    app.bars.search.query = "->".into();
    app.search_changed();
    paint(&mut app);
    let view = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert_eq!(view.read_selection.map(|s| s.side), Some(LEFT));
    assert_ne!(row(&app), plain, "左侧的匹配在单栏的未改动行上标出");

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_inline_layout_can_be_toggled_and_edits_only_new_lines() {
    use winc_editor::diff_view::{LEFT, RIGHT};

    let dir = search_folder("git-diff-inline");
    if !long_repo(&dir) {
        return;
    }
    std::fs::remove_file(dir.join("src/new.rs")).unwrap();
    let main = winc_editor::canonical_path(&dir.join("src/main.rs"));
    let mut app = app_with(&main, false);
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return;
    }
    app.git_refresh();
    app.fetch_changes(&main, Target::Open);
    paint(&mut app);
    let view = |app: &App| {
        let doc = app.editor.active().unwrap();
        (doc.scroll_line, doc.diff.as_deref().unwrap().is_unified())
    };
    assert!(!view(&app).1);
    assert!(!app.switch_on(Setting::DiffInline));
    let layout = app.hits.diff.iter().any(|(_, t)| *t == DiffTarget::Layout);
    assert!(layout);

    // 切换：修改的是设置，文字区占满整个宽度，两侧共用一个文字区。
    assert!(app.run_action(Action::ToggleDiffLayout));
    assert!(view(&app).1);
    assert_eq!(app.config.diff_inline, Some(true));
    assert!(app.editor.diff_unified);
    let parts = |app: &App| {
        let doc = app.editor.active().unwrap();
        app.diff_parts(doc.diff.as_deref().unwrap())
    };
    let inline = parts(&app);
    assert_eq!(inline.panes[LEFT].text, inline.panes[RIGHT].text);
    assert!(inline.panes[RIGHT].text.w > app.layout.editor.w * 0.7);
    paint(&mut app);

    // 跳转仍然正常：第一处改动先显示旧行，其后是新行。
    assert!(app.run_action(Action::NextDifference));
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    let diff = doc.diff.as_deref().unwrap();
    assert_eq!(diff.focus.map(|f| f.0), Some(0));
    let start = diff.hunk_pos(0) as usize;
    assert_eq!(diff.unified_row(start).map(|r| r.0), Some(LEFT));
    assert_eq!(diff.unified_row(start + 1).map(|r| r.0), Some(RIGHT));

    // 第 `index` 个显示行的窗口坐标。
    let at = |app: &App, index: usize, col: usize| {
        let doc = app.editor.active().unwrap();
        let parts = parts(app);
        let y =
            parts.body.y + ((index as f64 - doc.scroll_line) as f32 + 0.5) * app.fonts.line_height;
        let view = doc.diff.as_deref().unwrap();
        let (side, row) = view.unified_row(index).unwrap();
        let line = view.line_at(side, row).unwrap();
        let axis = app
            .metrics
            .text_x(parts.panes[RIGHT].text.x + crate::app::diff::DIFF_TEXT_PAD - doc.scroll_x);
        let x = axis.x(view.row_x_units(side, line, col, app.editor.active_tab_width()));
        (x, y)
    };
    // 点击旧行：只读，光标位于左侧。
    let old = at(&app, start, 4);
    assert!(!app.over_diff_editable(old.0, old.1));
    assert!(app.over_diff_text(old.0, old.1));
    click(&mut app, old);
    let diff = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert!(diff.editing.is_none());
    assert_eq!(diff.read_caret().map(|c| c.0), Some(LEFT));
    // 选中、复制的是旧行的内容。
    app.pointer.last_click = None;
    double_click(&mut app, old);
    let diff = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert_eq!(diff.read_selected().as_deref(), Some("value_5"));

    // 点击新行：光标进入右侧的文档，键入的字符写入文件。
    app.pointer.last_click = None;
    let new = at(&app, start + 1, 0);
    assert!(app.over_diff_editable(new.0, new.1));
    click(&mut app, new);
    let diff = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert!(diff.editing.is_some());
    assert!(app.diff_edit_text("X"));
    let source = app
        .editor
        .documents
        .iter()
        .find(|d| d.path.as_deref() == Some(&main));
    let text = source.unwrap().text().rope().unwrap().to_string();
    assert!(text.contains("Xlet value_5 = 500;"), "{text}");
    paint(&mut app);
    // 重新比较后仍然是单栏。
    assert!(view(&app).1);

    // 新打开的差异沿用选择；切回并排也沿用。
    app.fetch_changes(&main, Target::Open);
    paint(&mut app);
    assert!(view(&app).1);
    assert!(app.run_action(Action::ToggleDiffLayout));
    assert!(!view(&app).1);
    assert_eq!(app.config.diff_inline, Some(false));
    paint(&mut app);
    assert_eq!(view(&app).0.fract(), 0.0);

    // 设置页的开关、标题栏的按钮改的是同一项，已打开的差异随之更新。
    app.settings_toggle(Setting::DiffInline);
    assert!(view(&app).1);
    app.press_diff(DiffTarget::Layout);
    assert!(!view(&app).1);
    assert!(!app.switch_on(Setting::DiffInline));

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 对齐未更改的行：长段删除使右侧留空后，右侧与左侧同行同高的点击准确写入对应行，留空下方的块头
/// 不会提前吸顶，且保存、Git 刷新及视图模式往返切换后对齐状态不丢失。
#[test]
fn aligned_side_by_side_diff_routes_edits_and_survives_refreshes() {
    use winc_editor::diff_view::{LEFT, RIGHT};

    let dir = search_folder("git-diff-align");
    let build = |body: &mut dyn Iterator<Item = usize>| -> String {
        let mut out = String::from("fn outer() {\n");
        for i in body {
            out.push_str(&format!("    if v_{i} == {i} {{ call_{i}(); }}\n"));
        }
        out.push_str("}\n");
        out
    };
    let path = dir.join("src/main.rs");
    std::fs::write(&path, build(&mut (0..80))).unwrap();
    if !make_repo(&dir) {
        return;
    }
    // 删去中间 45 行，使右侧产生整屏以上的留空区。
    std::fs::write(&path, build(&mut (0..5).chain(50..80))).unwrap();
    let path = winc_editor::canonical_path(&path);
    let mut app = app_with(&path, false);
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return;
    }
    app.git_refresh();
    app.fetch_changes(&path, Target::Open);
    paint(&mut app);

    let state = |app: &App| {
        let doc = app.editor.active().unwrap();
        let view = doc.diff.as_deref().unwrap();
        let visible = f64::from(app.diff_parts(view).body.h / app.fonts.line_height);
        let top = |side| view.side_scroll(side, doc.scroll_line, visible) as usize;
        (
            view.is_aligned(),
            [LEFT, RIGHT].map(|side| view.line_at(side, top(side))),
        )
    };
    app.settings_toggle(Setting::DiffCollapse);
    app.set_active_scroll(2.5);
    let top = [Some(2); 2];
    assert_eq!(state(&app), (false, top));
    app.settings_toggle(Setting::DiffAlign);
    assert_eq!(state(&app), (true, top));
    paint(&mut app);

    // 留空区下方的 `if v_50` 仍在 40 多行之外，不得提前吸顶；外层 `fn outer()` 正常吸顶。
    let pinned = |app: &App, side: usize| -> Vec<usize> {
        app.hits
            .diff
            .iter()
            .filter_map(|(_, target)| match *target {
                DiffTarget::Sticky(at, line) if at == side => Some(line),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        (pinned(&app, LEFT), pinned(&app, RIGHT)),
        (vec![0], vec![0])
    );

    // 滚到未更改段后，点击右侧与左侧 `v_52`（左侧第 53 行）同一纵坐标处并输入，应准确写入 `v_52`。
    app.set_active_scroll(48.0);
    paint(&mut app);
    let type_beside_left_line = |app: &mut App, left_line: usize, marker: &str| {
        let doc = app.editor.active().unwrap();
        let view = doc.diff.as_deref().unwrap();
        let parts = app.diff_parts(view);
        let row = view.pos_of(LEFT, view.row_of(LEFT, left_line) as f64) - doc.scroll_line;
        let y = parts.body.y + (row as f32 + 0.5) * app.fonts.line_height;
        let x = parts.panes[RIGHT].text.x + crate::app::diff::DIFF_TEXT_PAD;
        app.pointer.last_click = None;
        click(app, (x, y));
        assert!(app.diff_edit_text(marker));
        paint(app);
        app.editor
            .documents
            .iter()
            .find(|d| d.path.as_deref() == Some(&path))
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string()
            .lines()
            .find(|l| l.contains(marker))
            .map(str::to_owned)
    };
    assert_eq!(
        type_beside_left_line(&mut app, 53, "/*hit52*/").as_deref(),
        Some("/*hit52*/    if v_52 == 52 { call_52(); }")
    );
    // 点击右侧留空处靠近 `v_4` 的位置，写入上面的 `v_4`，不写入留空之下的 `v_50`。
    app.set_active_scroll(0.0);
    paint(&mut app);
    assert_eq!(
        type_beside_left_line(&mut app, 8, "/*hit4*/").as_deref(),
        Some("/*hit4*/    if v_4 == 4 { call_4(); }")
    );

    // 保存、Git 暂存刷新及切换合并差异/单栏再切回后，对齐设置与同行定位依然保持。
    assert!(app.run_action(Action::SaveWithoutFormatting));
    git_in(&dir, &["add", "src/main.rs"]);
    app.git_refresh();
    paint(&mut app);
    assert!(state(&app).0);
    for setting in [Setting::GitCombinedDiff, Setting::DiffInline] {
        app.settings_toggle(setting);
        paint(&mut app);
        app.settings_toggle(setting);
        paint(&mut app);
        assert!(state(&app).0, "{setting:?}");
    }

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn typing_at_the_read_caret_opens_the_file_and_edits_there() {
    use winit::keyboard::{Key, NamedKey};

    let dir = search_folder("git-diff-type");
    if !long_repo(&dir) {
        return;
    }
    let main = winc_editor::canonical_path(&dir.join("src/main.rs"));
    let mut app = app_with(&dir, false);
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return;
    }
    app.git_refresh();
    app.fetch_changes(&main, Target::Open);
    paint(&mut app);
    assert!(app.run_action(Action::NextDifference));
    let tabs = app.editor.documents.len();
    let id = app.editor.active().unwrap().id;
    let view = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert!(!view.editing);
    assert!(view.read_caret().is_some());

    // 方向键只移动只读光标，不打开文件。
    for key in [NamedKey::ArrowDown, NamedKey::ArrowUp] {
        let key = Key::Named(key);
        let event = crate::app::input::keyboard::EditorKey {
            key: &key,
            text: None,
            repeat: false,
        };
        app.on_key_editor(&event, false);
    }
    assert_eq!(app.editor.documents.len(), tabs);

    // 输入文字：打开文件但不切换标签，文字写入右侧文档中光标所在的行。
    assert!(app.diff_edit_text("X"));
    assert_eq!(app.editor.documents.len(), tabs + 1);
    assert_eq!(app.editor.active().unwrap().id, id);
    let view = app.editor.active().unwrap().diff.as_deref().unwrap();
    assert!(view.editing);
    assert_eq!(view.read_selection, None);
    let source = app
        .editor
        .documents
        .iter()
        .find(|d| d.path.as_deref() == Some(&main));
    let text = source.unwrap().text().rope().unwrap().to_string();
    assert!(text.contains("Xlet value_5 = 500;"), "{text}");

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diffs_render_whitespace_like_the_editor() {
    use winc_config::RenderWhitespace;

    use super::super::editor::whitespace::{changed, pixels_with};

    let dir = search_folder("whitespace-diff");
    if !long_repo(&dir) {
        return;
    }
    let mut app = app_with(&dir.join("src/main.rs"), false);
    app.settings_toggle(Setting::GitModule);
    app.run(winc_editor::Command::Insert("use std::fs;\n".into()));
    app.run_action(Action::GitShowChanges);
    paint(&mut app);
    assert!(app.editor.active().unwrap().diff.is_some());

    let none = pixels_with(&mut app, RenderWhitespace::None);
    // 没有选区时，「选中时」的效果等同于「不显示」。
    assert_eq!(none, pixels_with(&mut app, RenderWhitespace::Selection));
    assert!(changed(&none, &pixels_with(&mut app, RenderWhitespace::All)) > 0);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 只读快照沿用打开时所选一侧的固定位置，短查询临时跳转不会移动后续输入的起点。
#[test]
fn readonly_diff_find_keeps_the_original_anchor_on_each_side() {
    use winc_editor::diff_view::{DiffSide, DiffView, LEFT, ReadSelection};

    let dir = sample_folder("diff-find-fixed-anchor");
    let mut app = app_with(&dir.join("short.rs"), false);
    let language = winc_syntax::detect("sample.txt");
    let old = "apple | apple | apple\n";
    let new = "prefix apple | apple | apple\n";
    app.editor.show_diff(
        "sample.txt",
        DiffView::new(
            DiffSide::new("old", old, None, language),
            DiffSide::new("new", new, None, language),
        ),
    );
    paint(&mut app);
    for (side, text) in [(LEFT, old), (RIGHT, new)] {
        let starts: Vec<_> = text.match_indices("apple").map(|(at, _)| at).collect();
        let anchor = starts[1] + 2;
        app.editor
            .active_mut()
            .unwrap()
            .diff
            .as_deref_mut()
            .unwrap()
            .read_selection = Some(ReadSelection {
            side,
            range: (anchor, anchor),
        });
        app.open_search(false);
        app.edit_field(|field| {
            field.select_all();
            field.insert("a")
        });
        let selected = |app: &App| {
            app.editor
                .active()
                .unwrap()
                .diff
                .as_deref()
                .unwrap()
                .read_selection
                .map(|selection| (selection.side, selection.range))
        };
        assert_eq!(selected(&app), Some((side, (starts[2], starts[2] + 1))));
        app.edit_field(|field| field.insert("pple"));
        assert_eq!(selected(&app), Some((side, (starts[1], starts[1] + 5))));
        assert_eq!(
            app.bars.search.current_match(),
            Some((starts[1], starts[1] + 5))
        );
        assert!(!app.bars.find.replace_open);
        app.close_search();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 替换文字本身仍含查询时应前进到后继；随后改查询从新匹配起点继续，不能回到旧锚点。
#[test]
fn editable_diff_replacement_advances_and_resets_the_anchor_for_query_edits() {
    use winc_editor::diff_view::{DiffSide, DiffView};

    let dir = sample_folder("diff-replace-find-anchor");
    let file = dir.join("sample.txt");
    let text = "apple | apple | apple\n";
    std::fs::write(&file, text).unwrap();
    let mut app = app_with(&file, false);
    let source = app.editor.active().unwrap().id;
    let path = app.editor.active().unwrap().path.clone();
    let language = winc_syntax::detect("sample.txt");
    let mut view = DiffView::new(
        DiffSide::new("old", "before\n", None, language),
        DiffSide::new("worktree", text, path, language),
    );
    view.editing = true;
    app.editor.show_diff("sample.txt (worktree)", view);
    app.focus = Focus::Editor;
    paint(&mut app);
    app.editor.document_mut(source).unwrap().selection = Selection::point(0);
    app.open_search(false);
    app.edit_field(|field| {
        field.select_all();
        field.insert("a")
    });
    assert_eq!(
        app.editor.document_mut(source).unwrap().selection,
        Selection::new(0, 1)
    );
    app.bars.search.replacement = "aa".into();
    app.bars.find.replace_input.set_text("aa");
    app.replace_current();
    assert_eq!(
        app.editor
            .document_mut(source)
            .unwrap()
            .text()
            .substring(0, 100),
        "aapple | apple | apple\n"
    );
    assert_eq!(
        app.editor.document_mut(source).unwrap().selection,
        Selection::new(9, 10)
    );
    assert_eq!(app.bars.search.current_match(), Some((9, 10)));
    // 新起点是下一处匹配的 start；查询变长后留在这一词，不回到刚替换出的 apple。
    app.focus = Focus::Search;
    app.edit_field(|field| field.insert("pple"));
    assert_eq!(
        app.editor.document_mut(source).unwrap().selection,
        Selection::new(9, 14)
    );
    assert_eq!(app.bars.search.current_match(), Some((9, 14)));
    std::fs::remove_dir_all(&dir).unwrap();
}
