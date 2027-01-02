//! 快速打开面板（⌘P）的测试：匹配与排序、最近打开、选区预填、`文件:行:列` 跳转、选中项的移动、
//! 滚动、滚动条与卡片高度动画。

use super::*;
use crate::app::workspace::picker::{PICKER_ROW, PickerMode, picker_span};

#[test]
fn typing_a_wildcard_only_opens_a_file_in_the_requested_scope() {
    let dir = tempfile::tempdir().unwrap();
    let root = winc_config::files::canonicalize(dir.path()).unwrap();
    let current = root.join("main.go.bak");
    let target = root.join("源码/main.GO");
    std::fs::create_dir(root.join("源码")).unwrap();
    std::fs::write(&current, "first\nsecond").unwrap();
    std::fs::write(&target, "").unwrap();

    let mut app = app_with(&current, false);
    app.open_picker();
    app.overlays.picker.input.set_text("a/*.go:2");
    app.picker_refresh();
    app.picker_accept();
    assert!(app.overlays.picker.open);
    assert_eq!(app.editor.active().unwrap().selection.head, 0);

    for query in [r".\*.go", &format!("{}/*.go", root.display()), "*.g"] {
        app.overlays.picker.input.set_text(query);
        app.picker_refresh();
        assert!(app.overlays.picker.hits.is_empty(), "{query}");
    }
    app.overlays.picker.input.set_text("*.go");
    app.picker_refresh();
    app.picker_accept();
    assert_eq!(app.editor.active().unwrap().path.as_ref(), Some(&target));
}

#[test]
fn an_absolute_path_in_an_extra_folder_opens_the_exact_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = winc_config::files::canonicalize(dir.path()).unwrap();
    let main = root.join("main");
    let other = root.join("other");
    std::fs::create_dir(&main).unwrap();
    std::fs::create_dir(&other).unwrap();
    let path = other.join("a b.rs");
    std::fs::write(&path, "first\nsecond").unwrap();
    std::fs::write(other.join("ab.rs"), "").unwrap();

    let mut app = app_with(&main, false);
    app.add_folder(&other);
    app.open_picker();
    assert_eq!(app.overlays.picker.index.indexed(&path), Some(true));
    app.overlays
        .picker
        .input
        .set_text(&format!("{}:2:3", path.display()));
    app.picker_refresh();
    app.picker_accept();
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.path.as_ref(), Some(&path));
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (1, 2));
}

/// 选中的是只在最近打开中的文件（被忽略）时后台换了文件表：换表以后仍选中它，回车打开的
/// 还是它。
#[test]
fn rewalking_keeps_a_selected_history_only_file() {
    let dir = sample_folder("picker-rewalk-history");
    let project = dir.join("workspace");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join(".gitignore"), ".env*\n").unwrap();
    std::fs::write(project.join(".env"), "").unwrap();
    for name in ["env.txt", "envoy.txt", "venv.txt"] {
        std::fs::write(project.join(name), "").unwrap();
    }
    let mut app = app_with(&project, false);
    let root = app.editor.root().unwrap().to_path_buf();
    app.open_path(&root.join(".env"));
    app.close_tab(app.editor.active.unwrap());
    app.open_picker();
    app.overlays.picker.input.set_text("env");
    app.picker_refresh();
    let picker = &app.overlays.picker;
    let selected = (picker.hits.iter())
        .position(|&i| picker.index.absolute(i).as_deref() == Some(root.join(".env").as_path()))
        .unwrap();
    app.overlays.picker.selected = selected;

    app.overlays.picker.index.refresh();
    for _ in 0..500 {
        app.picker_indexed();
        if app.overlays.picker.index.is_ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.overlays.picker.index.is_ready());
    let picker = &app.overlays.picker;
    let chosen = picker.hits.get(picker.selected).copied();
    let path = chosen.and_then(|i| picker.index.absolute(i));
    assert_eq!(path.as_deref(), Some(root.join(".env").as_path()));
    app.picker_accept();
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.path.as_deref(), Some(root.join(".env").as_path()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 输入工作区以外文件的完整路径（#1223）：只列出这个文件，回车打开并跳到写的位置；没有打开
/// 目录时也可以这样打开文件。
#[test]
fn quick_open_opens_a_typed_path_outside_the_folder() {
    let dir = sample_folder("picker-outside");
    let outside = sample_folder("picker-outside-file").join("notes.txt");
    std::fs::write(&outside, "one\ntwo\n").unwrap();
    let typed = format!("{}:2", outside.display());
    for folder in [true, false] {
        let mut app = match folder {
            true => app_with(&dir, false),
            false => blank_app(false),
        };
        app.open_picker();
        assert!(app.overlays.picker.open);
        app.overlays.picker.input.set_text(&typed);
        app.picker_refresh();
        assert_eq!(app.overlays.picker.hits.len(), 1);
        app.picker_accept();
        let doc = app.editor.active().unwrap();
        assert_eq!(doc.path.as_deref(), Some(outside.as_path()));
        assert_eq!(doc.text().line_of(doc.selection.head), 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(outside.parent().unwrap());
}

#[test]
fn picker_lists_recent_files_first_and_jumps_to_a_line() {
    let dir = search_folder("picker-recent");
    let mut app = app_with(&dir, false);
    let root = app.editor.workspace.as_ref().unwrap().root.clone();
    // 显式项目固定搜索范围，以验证跨目录的最近文件排序和跳转。
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_project(Some(root.join("project.winc")));
    app.open_path(&root.join("src/config.rs"));
    app.open_path(&root.join("Cargo.toml"));
    app.open_path(&root.join("src/main.rs"));

    // 查询为空时：最近打开的文件排在最前（当前文件除外），第一条是上一个文件，回车即可切回。
    app.open_picker();
    assert_eq!(app.overlays.picker.recent, 2);
    let path = |app: &App, i: usize| {
        app.overlays
            .picker
            .index
            .file(app.overlays.picker.hits[i])
            .unwrap()
            .path
            .to_owned()
    };
    assert_eq!(path(&app, 0), "Cargo.toml");
    assert_eq!(path(&app, 1), "src/config.rs");
    // 其后是其余文件，按路径排序，且不与最近列表重复。
    let rest: Vec<String> = (2..app.overlays.picker.hits.len())
        .map(|i| path(&app, i))
        .collect();
    assert!(!rest.contains(&"Cargo.toml".to_owned()));
    // 排序不区分大小写：`a.txt` 与 `Cargo.toml` 按字母顺序排列，大写开头的文件不会全部排在前面。
    assert!(
        rest.windows(2)
            .all(|w| w[0].to_lowercase() <= w[1].to_lowercase()),
        "{rest:?}"
    );
    app.picker_accept();
    assert_eq!(app.editor.active().unwrap().name(), "Cargo.toml");

    // 查询非空时按文件名模糊匹配和匹配度排序，不显示「最近打开」分组：`cfg` 排在第一的是
    // `config.rs`。打开时焦点在输入框，回车后回到编辑区。
    app.open_picker();
    assert_eq!(app.focus, Focus::Picker);
    app.overlays.picker.input.set_text("cfg");
    app.picker_refresh();
    assert!(path(&app, 0).ends_with("config.rs"), "{}", path(&app, 0));
    app.overlays.picker.input.set_text("main");
    app.picker_refresh();
    assert_eq!(app.overlays.picker.recent, 0);

    // `文件:行:列`：打开文件并跳转到该位置（输入的行号、列号从 1 起）。
    app.overlays.picker.input.set_text("main.rs:2:5");
    app.picker_refresh();
    let goto = winc_editor::goto::TargetPos::point(2, Some(5));
    assert_eq!(app.overlays.picker.goto, Some(goto));
    assert_eq!(path(&app, 0), "src/main.rs");
    app.picker_accept();
    assert_eq!(app.focus, Focus::Editor);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.name(), "main.rs");
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (1, 4));

    // 只写 `:行`：在当前文件中跳转。
    app.open_picker();
    app.overlays.picker.input.set_text(":3");
    app.picker_refresh();
    assert!(app.overlays.picker.hits.is_empty());
    app.picker_accept();
    assert!(!app.overlays.picker.open);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (2, 0));

    // 窗口失去焦点期间在外部新增了文件，回到窗口后按 ⌘P 即可搜到。
    std::fs::write(root.join("added.rs"), "").unwrap();
    app.check_disk();
    app.open_picker();
    app.overlays.picker.input.set_text("added");
    app.picker_refresh();
    assert_eq!(path(&app, 0), "added.rs");

    let _ = std::fs::remove_dir_all(&dir);
}

/// 文件名后面的范围打开后选中，光标停在起点；粘贴的绝对路径和 `git diff` 的 `a/` 路径同样
/// 找到文件。只写位置时预览目标行，关闭面板后回到原来的位置，光标不动。
#[test]
fn quick_open_positions_select_ranges_and_preview_lines() {
    let dir = sample_folder("picker-positions");
    let long: String = (1..=300).map(|i| format!("line {i}\n")).collect();
    std::fs::write(dir.join("long.txt"), long).unwrap();
    let mut app = app_with(&dir, false);
    let pasted = format!("{}/src/main.rs:2", app.editor.root().unwrap().display());
    for query in ["main.rs:2-3", "a/src/main.rs#L2-L3", &pasted] {
        app.open_picker();
        app.overlays.picker.input.set_text(query);
        app.picker_refresh();
        app.picker_accept();
        let doc = app.editor.active().unwrap();
        assert_eq!(doc.name(), "main.rs", "{query}");
        assert_eq!(doc.text().line_of(doc.selection.head), 1, "{query}");
    }
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.text().line_of(doc.selection.anchor), 1);

    app.open_path(&dir.join("long.txt"));
    let scroll = |app: &App| app.editor.active().unwrap().scroll_line;
    let before = scroll(&app);
    app.open_picker();
    app.overlays.picker.input.set_text(":200");
    app.picker_refresh();
    assert!(app.overlays.picker.hits.is_empty());
    assert!(scroll(&app) > 150.0, "{}", scroll(&app));
    app.close_picker();
    assert_eq!(scroll(&app), before);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.text().line_of(doc.selection.head), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rewalking_the_folder_keeps_listing_the_old_table() {
    let dir = sample_folder("picker-rewalk");
    for i in 0..30 {
        std::fs::write(dir.join(format!("f{i:02}.txt")), "").unwrap();
    }
    let mut app = app_with(&dir, false);
    app.open_picker();
    app.picker_refresh();
    assert!(!app.picker_indexing());

    // 回到窗口后再按 ⌘P：后台重新遍历目录，结果尚未取回（测试中没有事件循环，不会取回）。
    app.overlays.picker.index.refresh();
    app.picker_refresh();
    app.relayout();
    assert!(!app.overlays.picker.index.is_ready());
    assert!(!app.picker_indexing());
    assert!(app.overlays.picker.hits.len() > PICKER_MAX_ROWS);

    // 最后一个可见行的文件图标仍然绘制，而不是只显示一行「正在索引文件…」、下方留空。
    paint(&mut app);
    let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
    let parts = PickerParts::new(app.layout.picker);
    let last = parts.row(PICKER_MAX_ROWS - 1, 0.0);
    let mut colors = std::collections::HashSet::<u32>::new();
    for y in (last.y * SCALE) as u32..(last.bottom() * SCALE) as u32 {
        let row = (y * image.width) as usize;
        let x0 = ((last.x + PICKER_ICON_X) * SCALE) as usize;
        colors.extend(
            &image.pixels[row + x0..row + x0 + (crate::icons::FILE_WIDTH * SCALE) as usize],
        );
    }
    assert!(colors.len() > 3, "最后一行是空的");

    // 只有首次建立文件表、尚无内容可列时，才显示那一行提示文字。
    app.overlays.picker.index = winc_editor::FileIndex::spawn(&dir, || {});
    assert!(app.picker_indexing());

    let _ = std::fs::remove_dir_all(&dir);
}

/// 编辑区有选区时，快速打开用选中的文字预填查询并全选，键入即替换；只有光标时、以及「打开
/// 最近的文件」都不预填。
#[test]
fn quick_open_prefills_the_selected_text() {
    let dir = search_folder("picker-selection");
    let mut app = app_with(&dir.join("src/main.rs"), false);
    let text = app
        .editor
        .active()
        .unwrap()
        .text_range(0, usize::MAX)
        .unwrap();
    let from = text[..text.find("config").unwrap()].chars().count();
    app.select(from, from + "config".len());
    app.open_picker();
    let picker = &app.overlays.picker;
    assert_eq!(picker.input.text(), "config");
    assert_eq!(picker.input.selected_text(), "config");
    assert!(!picker.hits.is_empty());
    app.close_picker();

    app.open_recent_files();
    assert!(app.overlays.picker.input.text().is_empty());
    app.close_picker();

    app.select(from, from);
    app.open_picker();
    assert!(app.overlays.picker.input.text().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 结果超出列表时：拖动滚动条的滑块、点在轨道上都滚动列表，选中项不变，面板不关闭。
#[test]
fn the_picker_scrollbar_scrolls_without_choosing() {
    let mut app = blank_app(false);
    paint(&mut app);
    app.open_palette();
    paint(&mut app);
    let (list, _, content) = app.picker_list_extent().unwrap();
    let thumb = scrollbar_thumb(list, 0.0, content).expect("命令多于一屏");
    let x = thumb.x + thumb.w / 2.0;
    app.on_mouse_move(x, thumb.y + 2.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x, thumb.y + 2.0 + list.h / 4.0);
    app.on_mouse_up(MouseButton::Left);
    assert!(app.overlays.picker.open);
    assert!(app.overlays.picker.scroll > 0.0);
    assert_eq!(app.overlays.picker.selected, 0);

    // 点在轨道底端：滑块跳到那里，列表滚到底。
    app.on_mouse_move(x, list.bottom() - 2.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_up(MouseButton::Left);
    assert!((app.overlays.picker.scroll - (content - list.h)).abs() < 1.0);
}

#[test]
fn picker_wraps_on_step_and_clamps_on_page() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    app.overlays.picker.open = true;
    app.overlays.picker.mode = PickerMode::Text;
    app.layout.picker = cpui_render::Rect::new(0.0, 0.0, 560.0, 320.0);
    app.overlays.picker.hits = (0..25).collect();
    app.overlays.picker.selected = 0;

    app.picker_move(false);
    assert_eq!(app.overlays.picker.selected, 24);
    app.picker_move(true);
    assert_eq!(app.overlays.picker.selected, 0);

    let page = ((picker_span(&app) / PICKER_ROW).floor() as usize).max(1);
    app.picker_page(true);
    assert_eq!(app.overlays.picker.selected, page.min(24));
    app.overlays.picker.selected = 23;
    app.picker_page(true);
    assert_eq!(app.overlays.picker.selected, 24);
    app.overlays.picker.selected = 1;
    app.picker_page(false);
    assert_eq!(app.overlays.picker.selected, 0);

    app.overlays.picker.hits = vec![0];
    app.picker_move(true);
    assert_eq!(app.overlays.picker.selected, 0);
}
