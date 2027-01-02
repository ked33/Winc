//! 编辑区窗格的测试：拆分、点击换前台、拖动分隔线、关掉窗格最后一个标签时合并、展开前台窗格，
//! 以及随现场保存和恢复。

use super::*;
use crate::app::workspace::panes::TabDrop;
use crate::keymap::Action;
use winc_editor::panes::{Axis, PaneId};

/// 真实点击、快捷键切换窗格时目录跟随前台文件；后台绘制和悬停用的临时切换不改变目录。
#[test]
fn the_browser_follows_focused_panes_but_not_temporary_switches() {
    let dir = sample_folder("panes-parent-follow");
    let first = dir.join("a.txt");
    let second = dir.join("src/main.rs");
    let mut app = app_with(&first, false);
    app.run_action(Action::SplitRight);
    app.open_path(&second);
    paint(&mut app);
    let [left, right] = app.panes.rects[..] else {
        panic!("{:?}", app.panes.rects);
    };
    assert_eq!(app.editor.panes.focused, right.id);
    assert_eq!(app.editor.root(), second.parent());
    // 同一窗格内真正点击标签也经激活入口同步，随后切回第二个文本标签。
    let first_index = app
        .editor
        .documents
        .iter()
        .position(|doc| doc.path.as_deref() == Some(first.as_path()))
        .unwrap();
    let hit = app
        .hits
        .tabs
        .iter()
        .find(|hit| hit.index == first_index)
        .unwrap()
        .tab;
    click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
    assert_eq!(app.editor.root(), first.parent());
    let second_index = app
        .editor
        .documents
        .iter()
        .position(|doc| doc.path.as_deref() == Some(second.as_path()))
        .unwrap();
    app.activate_tab(second_index);
    assert_eq!(app.editor.root(), second.parent());
    app.with_pane(left.id, |app| {
        assert_eq!(
            app.editor.active().unwrap().path.as_deref(),
            Some(first.as_path())
        );
        assert_eq!(app.editor.root(), second.parent());
    });
    paint(&mut app);
    assert_eq!(app.editor.root(), second.parent());

    click(&mut app, (left.editor.x + 120.0, left.editor.y + 60.0));
    assert_eq!(app.editor.panes.focused, left.id);
    assert_eq!(app.editor.root(), first.parent());
    app.cycle_pane(true);
    assert_eq!(app.editor.panes.focused, right.id);
    assert_eq!(app.editor.root(), second.parent());
    let ids: Vec<_> = app.editor.tabs().iter().map(|doc| doc.id).collect();
    app.remove_tabs(&ids);
    assert!(!app.editor.panes.is_split());
    assert_eq!(app.editor.root(), first.parent());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn splits_are_saved_with_the_session_and_restored() {
    let dir = sample_folder("panes-session");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.open_path(&dir.join("src/main.rs"));
    app.run_action(Action::SplitDown);
    app.save_session();
    let root = app.editor.root().unwrap().to_path_buf();
    let session = app.state.session_for(&root).cloned().unwrap();
    let panes = session.panes.clone().unwrap();
    assert_eq!(panes.panes.len(), 2);
    assert_eq!(panes.focused, 1);
    assert_eq!(panes.panes[1].tabs.len(), 1);

    let mut editor = winc_editor::Editor::default();
    editor.open_folder(&root).unwrap();
    let prepared =
        crate::app::lifecycle::backup::prepare_restore(editor.root(), Some(&session), None);
    crate::app::lifecycle::backup::restore_prepared(
        &mut editor,
        Some(&session),
        prepared,
        &Config::default(),
    );
    assert!(editor.panes.is_split());
    assert_eq!(editor.panes.focused, PaneId(1));
    assert_eq!(editor.tab_count(), 1);
    assert!(
        editor
            .active()
            .unwrap()
            .path
            .as_ref()
            .unwrap()
            .ends_with("src/main.rs")
    );
    editor.focus_pane(PaneId(0));
    assert_eq!(editor.tab_count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 按住前台窗格的当前标签，拖到 `to` 松开；`alt` 为真时松开前按着 `⌥`。
fn drag_active_tab(app: &mut App, to: (f32, f32), alt: bool) -> Option<TabDrop> {
    paint(app);
    let index = app.editor.active.unwrap();
    let tab = app.hits.tabs.iter().find(|h| h.index == index).unwrap().tab;
    let (x, y) = (tab.x + tab.w / 2.0, tab.y + tab.h / 2.0);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x, y + 30.0);
    // 拖出了标签栏：标签回到原位，卡片跟着鼠标。
    assert!(app.dragged_tab().is_none());
    assert_eq!(app.tabs_dragged_out().len(), 1);
    if alt {
        app.pointer.modifiers = winit::keyboard::ModifiersState::ALT;
    }
    app.on_mouse_move(to.0, to.1);
    let drop = app.panes.drop.map(|(d, _)| d);
    app.on_mouse_up(MouseButton::Left);
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
    drop
}

#[test]
fn dragging_a_tab_to_an_edge_splits_and_onto_another_pane_moves_it() {
    let dir = sample_folder("panes-drag");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.open_path(&dir.join("src/main.rs"));
    let first = app.editor.panes.focused;
    let name = |app: &App| app.editor.active().unwrap().name().into_owned();

    // 拖到编辑区右边：拆出右边的窗格，标签从原窗格移过去。
    let editor = app.layout.editor;
    let to = (editor.right() - 20.0, editor.y + editor.h / 2.0);
    let drop = drag_active_tab(&mut app, to, false);
    let split = TabDrop::Split {
        pane: first,
        axis: Axis::Row,
        before: false,
    };
    assert_eq!(drop, Some(split));
    let right = app.editor.panes.focused;
    assert_ne!(right, first);
    assert_eq!(app.editor.panes.tree.panes(), [first, right]);
    assert_eq!(name(&app), "main.rs");
    assert_eq!(app.editor.tab_count(), 1);
    assert_eq!(app.editor.pane_tabs(first).0.len(), 1);

    // 只有这一个标签的窗格，拖到它自己的边上什么也不变。
    let rects = app.panes.rects[1];
    let to = (rects.editor.x + 10.0, rects.editor.y + rects.editor.h / 2.0);
    assert_eq!(drag_active_tab(&mut app, to, false), None);
    assert_eq!(app.editor.panes.tree.panes(), [first, right]);

    // 按着 ⌥ 拖到左边窗格的下半部：左边上下拆开，右边仍留着这个标签。
    let left = app.panes.rects[0];
    let to = (
        left.editor.x + left.editor.w / 2.0,
        left.editor.bottom() - 10.0,
    );
    let drop = drag_active_tab(&mut app, to, true);
    assert!(matches!(
        drop,
        Some(TabDrop::Split {
            axis: Axis::Column,
            before: false,
            ..
        })
    ));
    let below = app.editor.panes.focused;
    assert_eq!(app.editor.panes.tree.panes(), [first, below, right]);
    assert_eq!(app.editor.pane_tabs(right).0.len(), 1);

    // 拖到右边窗格的标签栏上：放进那个窗格，下面的窗格空了就合并掉。
    let tabs = app.panes.rects.iter().find(|r| r.id == right).unwrap().tabs;
    let drop = drag_active_tab(
        &mut app,
        (tabs.x + tabs.w / 2.0, tabs.y + tabs.h / 2.0),
        false,
    );
    assert!(matches!(drop, Some(TabDrop::Into { pane, at: Some(_) }) if pane == right));
    assert_eq!(app.editor.panes.focused, right);
    assert_eq!(app.editor.panes.tree.panes(), [first, right]);
    assert_eq!(app.editor.tab_count(), 1);
    assert_eq!(name(&app), "main.rs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn each_pane_keeps_its_own_markdown_preview() {
    use winc_editor::PreviewMode;
    let dir = sample_folder("panes-preview");
    std::fs::write(dir.join("a.md"), "# Alpha\n").unwrap();
    std::fs::write(dir.join("b.md"), "# Beta\n").unwrap();
    let mut app = app_with(&dir.join("a.md"), false);
    app.editor
        .active_mut()
        .unwrap()
        .set_preview_mode(PreviewMode::Preview);
    let a = app.editor.active().unwrap().id;
    app.run_action(Action::SplitRight);
    app.open_path(&dir.join("b.md"));
    app.editor
        .active_mut()
        .unwrap()
        .set_preview_mode(PreviewMode::Preview);
    let b = app.editor.active().unwrap().id;
    let left = app.panes.rects[0].id;
    for _ in 0..2 {
        paint(&mut app);
        app.wait_for_markdown();
        app.with_pane(left, |app| app.wait_for_markdown());
    }
    paint(&mut app);
    // 左边画的是 a.md 的预览，右边（前台）是 b.md 的，各自解析好了。
    let shown = |app: &App| {
        let md = &app.preview.markdown;
        (md.doc, md.parsed.is_some(), md.area.w > 0.0)
    };
    assert_eq!(shown(&app), (Some(b), true, true));
    assert_eq!(app.with_pane(left, |app| shown(app)), (Some(a), true, true));
    assert!(app.preview.markdown.layout.is_some());
    assert!(app.with_pane(left, |app| app.preview.markdown.layout.is_some()));

    // 只改语法色，原排版的正文色/底色键保持不变；前台和停放的窗格都必须失效。
    let mut config = app.config.clone();
    config.theme = Some(winc_config::ThemeChoice::Light);
    config
        .theme_colors
        .entry("winc-day".into())
        .or_default()
        .insert("syntax_keyword".into(), 0x123456ff);
    app.adopt_config(config);
    assert!(app.preview.markdown.layout.is_none());
    assert!(app.preview.markdown.memo.is_empty());
    app.with_pane(left, |app| {
        assert!(app.preview.markdown.layout.is_none());
        assert!(app.preview.markdown.memo.is_empty());
    });
    paint(&mut app);
    assert_eq!(shown(&app), (Some(b), true, true));
    assert_eq!(app.with_pane(left, |app| shown(app)), (Some(a), true, true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn replacing_after_switching_panes_uses_the_documents_own_search() {
    let dir = sample_folder("panes-replace");
    let left = dir.join("left.txt");
    let right = dir.join("right.txt");
    for path in [&left, &right] {
        std::fs::write(path, "red blue").unwrap();
    }
    let mut app = app_with(&left, false);
    let pane = app.editor.panes.focused;
    let find = |app: &mut App, query: &str, replacement: &str| {
        app.open_find(true, false);
        app.edit_field(|field| field.insert(query));
        app.set_focus(Focus::Replace);
        app.edit_field(|field| field.insert(replacement));
    };
    find(&mut app, "red", "green");
    app.run_action(Action::SplitRight);
    app.open_path(&right);
    let other = app.editor.active().unwrap().id;
    find(&mut app, "blue", "orange");
    app.focus_pane(pane);
    app.run_action(Action::ReplaceAll);
    assert_eq!(
        app.editor.active().unwrap().text().substring(0, 20),
        "green blue"
    );
    assert_eq!(
        app.editor.document(other).unwrap().text().substring(0, 20),
        "red blue"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn closing_a_document_removes_it_from_every_pane() {
    let dir = sample_folder("panes-close");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.open_path(&dir.join("src/main.rs"));
    let main = app.editor.active().unwrap().id;
    // 左边留着 short.rs 和 main.rs，右边只开 short.rs。
    app.editor.active = app.editor.index_of(app.editor.tabs()[0].id);
    app.run_action(Action::SplitRight);
    let right = app.editor.panes.focused;
    // 文件删掉了：只在左边开着的 main.rs 也关掉。
    app.close_documents(&[main]);
    assert!(app.editor.document(main).is_none());
    assert!(app.editor.panes.is_split());
    assert_eq!(app.editor.panes.focused, right);
    // 左边唯一剩下的 short.rs 也关掉：两边都去掉，只剩一个空的窗格。
    let short = app.editor.active().unwrap().id;
    app.close_documents(&[short]);
    assert!(app.editor.documents.is_empty());
    assert!(!app.editor.panes.is_split());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 前台窗格中第 `index` 个标签的中点。
fn tab_point(app: &App, index: usize) -> (f32, f32) {
    let rect = app.hits.tabs.iter().find(|h| h.index == index).unwrap().tab;
    (rect.x + 20.0, rect.y + rect.h / 2.0)
}

#[test]
fn a_stale_selection_stays_within_its_pane() {
    let dir = sample_folder("panes-tab-selection");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.open_path(&dir.join("src/main.rs"));
    let short = app.editor.tabs()[0].id;
    let main = app.editor.tabs()[1].id;
    // 右侧窗格同样打开 short.rs；在左侧窗格选中两个标签后，关闭其中的 short.rs。
    app.activate_tab(0);
    app.run_action(Action::SplitRight);
    paint(&mut app);
    let left = app.panes.rects[0];
    click(&mut app, (left.editor.x + 120.0, left.editor.y + 60.0));
    app.activate_tab(0);
    app.select_tab_range(1);
    app.close_tab(0);
    paint(&mut app);
    assert_eq!(app.tabs.marked, [short, main]);
    assert_eq!(app.tab_selection(), [main]);

    let at = tab_point(&app, 0);
    right_click(&mut app, at);
    assert!(menu_commands(&app).contains(&(MenuCommand::CloseRight, false)));
    app.run_menu_command(MenuCommand::CloseRight);
    assert_eq!(app.editor.tabs()[0].id, main);
    assert!(app.editor.document(short).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
