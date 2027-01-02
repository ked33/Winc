//! 标签栏的测试：按序号与最近使用切换、拖动调整顺序、把未命名文档拖到文件树上另存、多选与关闭、
//! 双击关闭、窗口变窄时留住当前标签，以及图片和 SVG 的预览标签。

use super::*;

mod close_last_tab;
mod compact_rows;
mod markdown_controls;
mod max_width;
mod wrap;
mod wrap_interactions;

fn names(app: &App) -> Vec<String> {
    app.editor
        .documents
        .iter()
        .map(|d| d.name().into_owned())
        .collect()
}

#[test]
fn pin_tab_command_toggles_the_active_tab_and_keeps_it_active() {
    use crate::app::input::context_menu::MenuCommand;
    use crate::keymap::Action;

    // 标签菜单的「固定」和「取消固定」都对应同一个切换命令。
    assert_eq!(
        MenuCommand::PinTab(true).action(),
        Some(Action::TogglePinTab)
    );
    assert_eq!(
        MenuCommand::PinTab(false).action(),
        Some(Action::TogglePinTab)
    );
    let dir = sample_folder("tabs-toggle-pin");
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(dir.join(name), name).unwrap();
    }
    let mut app = app_with(&dir.join("a.txt"), false);
    app.open_path(&dir.join("b.txt"));
    app.open_path(&dir.join("c.txt"));
    let active = app.editor.active().unwrap().id;
    assert_eq!(names(&app), ["a.txt", "b.txt", "c.txt"]);
    assert!(!app.editor.active().unwrap().is_pinned());
    assert!(app.action_available(Action::TogglePinTab));

    // 固定后移到固定标签的末尾，当前标签跟随同一个文档。
    assert!(app.run_action(Action::TogglePinTab));
    assert_eq!(names(&app), ["c.txt", "a.txt", "b.txt"]);
    assert_eq!(app.editor.active().unwrap().id, active);
    assert!(app.editor.active().unwrap().is_pinned());

    // 再次执行会取消固定，文档仍然保持活动。
    assert!(app.run_action(Action::TogglePinTab));
    assert!(!app.editor.active().unwrap().is_pinned());
    assert_eq!(app.editor.active().unwrap().id, active);
    assert_eq!(names(&app), ["c.txt", "a.txt", "b.txt"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 返回第 `index` 个标签（从 0 起）内的一点：距标签左边缘 20 逻辑像素，垂直居中。
fn tab_point(app: &App, index: usize) -> (f32, f32) {
    let rect = app.hits.tabs.iter().find(|h| h.index == index).unwrap().tab;
    (rect.x + 20.0, rect.y + rect.h / 2.0)
}

#[test]
fn recent_tabs_show_unsaved_dots_after_names_until_saved_or_undone() {
    let dir = sample_folder("tabs-switch-modified");
    let long = dir.join("src").join(format!("{}.txt", "W".repeat(80)));
    std::fs::write(&long, "text").unwrap();
    let mut app = app_with(&dir.join("a.txt"), true);
    // 用独立的主题色区分标记、文件名和目录文字。
    let dot = Color::hex(0xef17ac);
    Arc::make_mut(&mut app.palette).modified_dot = dot;
    let short = app.editor.active().unwrap().id;
    app.run(Command::Insert("draft".into()));
    app.open_path(&long);
    app.run(Command::Insert("edit".into()));
    app.switch_tab(true);
    let layout = app.tab_switch_layout().unwrap();
    let (selected, _) = layout.rows().next().unwrap();
    let (hovered, _) = layout.rows().nth(1).unwrap();
    app.on_mouse_move(hovered.x + 24.0, hovered.y + hovered.h / 2.0);
    paint(&mut app);

    let width = app.fonts().measure(Font::ui(app.fonts.ui), "a.txt");
    let short_dot = (
        selected.x + PICKER_TEXT_X + width + 9.0,
        selected.y + selected.h / 2.0,
    );
    // 截短后的名字仍给圆点留出位置，不越过右侧内边距。
    let long_dot = |app: &App| {
        (13..40).any(|offset| {
            let point = (hovered.right() - offset as f32, hovered.y + hovered.h / 2.0);
            near(pixel(app, point), dot)
        })
    };
    assert!(near(pixel(&app, short_dot), dot));
    assert!(long_dot(&app));

    app.close_tab_switch();
    app.run(Command::Undo);
    app.save_tab(short, true);
    app.switch_tab(true);
    paint(&mut app);
    assert!(!near(pixel(&app, short_dot), dot));
    assert!(!long_dot(&app));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recent_tab_hover_and_middle_close_preserve_keyboard_selection() {
    let dir = sample_folder("tabs-switch-hover");
    let mut app = app_with(&dir.join("a.txt"), false);
    app.open_path(&dir.join("short.rs"));
    app.open_path(&dir.join("Cargo.toml"));
    app.pointer.modifiers = ModifiersState::CONTROL;
    app.switch_tab(true);
    // 标签栏从左到右是 a、short、Cargo，快捷键仍按最近使用顺序从 Cargo 切到 short、a。
    let rows: Vec<_> = app.editor.tabs().iter().map(|doc| doc.id).collect();
    let list = app.tab_switch.list.as_ref().unwrap();
    assert_eq!(list.rows, rows);
    assert_eq!(list.selected, 1);
    app.switch_tab(true);
    assert_eq!(app.tab_switch.list.as_ref().unwrap().selected, 0);
    app.switch_tab(false);
    paint(&mut app);
    let list = app.tab_switch.list.as_ref().unwrap();
    let selected = list.rows[list.selected];
    let first = list.rows[0];
    let layout = app.tab_switch_layout().unwrap();
    let (row, _) = layout.rows().next().unwrap();
    let (x, y) = (row.right() - 24.0, row.y + row.h / 2.0);
    let plain = pixel(&app, (x, y));
    app.on_mouse_move(x, layout.card.y + 1.0);
    assert_eq!(app.pointer.cursor_icon, CursorIcon::Default);
    assert_eq!(app.pointer.hover, Hover::TabSwitch(None));
    app.on_mouse_move(x, y);
    assert_eq!(app.pointer.cursor_icon, CursorIcon::Default);
    assert_eq!(app.pointer.hover, Hover::TabSwitch(Some(0)));
    paint(&mut app);
    assert_ne!(pixel(&app, (x, y)), plain);
    assert_eq!(app.tab_switch.list.as_ref().unwrap().selected, 1);

    app.on_mouse_down(MouseButton::Middle);
    assert!(app.editor.document(first).is_none());
    app.on_mouse_up(MouseButton::Middle);
    let list = app.tab_switch.list.as_ref().unwrap();
    assert_eq!(list.rows.len(), 2);
    assert_eq!(list.rows[list.selected], selected);
    // 关闭的行也应退出快捷键循环。
    app.switch_tab(true);
    assert_eq!(app.tab_switch.list.as_ref().unwrap().selected, 1);
    app.switch_tab(false);
    assert!(app.scroll.middle.is_none());
    app.pointer.modifiers = ModifiersState::empty();
    app.tab_switch_modifiers();
    assert!(app.tab_switch.list.is_none());
    assert_eq!(app.editor.active().unwrap().id, selected);
}

#[test]
fn recent_tab_middle_closes_the_pointed_document_and_respects_cancel() {
    let dir = sample_folder("tabs-switch-close");
    let mut app = app_with(&dir.join("a.txt"), false);
    app.run(winc_editor::Command::Insert("draft".into()));
    let dirty = app.editor.active().unwrap().id;
    app.open_path(&dir.join("short.rs"));
    app.switch_tab(true);
    let layout = app.tab_switch_layout().unwrap();
    let (row, _) = layout.rows().next().unwrap();
    app.on_mouse_move(row.x + 24.0, row.y + row.h / 2.0);
    app.on_mouse_down(MouseButton::Middle);
    app.on_mouse_up(MouseButton::Middle);
    assert!(app.tab_switch.list.is_none());
    assert!(app.closing.prompt.is_some());
    app.answer_save_prompt(SaveChoice::Cancel);
    assert_eq!(app.editor.tab_count(), 2);
    assert!(app.editor.document(dirty).unwrap().is_dirty());
}

#[test]
fn recent_tab_middle_close_keeps_a_shared_document_in_the_other_pane() {
    let dir = sample_folder("tabs-switch-split");
    let mut app = app_with(&dir.join("a.txt"), false);
    let shared = app.editor.active().unwrap().id;
    app.run_action(crate::keymap::Action::SplitRight);
    app.open_path(&dir.join("short.rs"));
    app.switch_tab(true);
    let layout = app.tab_switch_layout().unwrap();
    let (row, _) = layout.rows().next().unwrap();
    app.on_mouse_move(row.x + 24.0, row.y + row.h / 2.0);
    app.on_mouse_down(MouseButton::Middle);
    app.on_mouse_up(MouseButton::Middle);
    assert!(app.editor.document(shared).is_some());
    assert_eq!(app.editor.tab_count(), 1);
    let list = app.tab_switch.list.as_ref().unwrap();
    assert_eq!(list.rows, [app.editor.active().unwrap().id]);
    assert_eq!(list.selected, 0);
}

#[test]
fn recent_tab_middle_close_tracks_scrolled_rows_until_empty() {
    let mut app = blank_app(false);
    app.config.quit_on_last_tab_close = Some(false);
    for _ in 0..PICKER_MAX_ROWS + 2 {
        app.new_file();
    }
    // 从首个标签切回末尾，让列表滚动到最后一行。
    app.activate_tab(0);
    app.switch_tab(true);
    let layout = app.tab_switch_layout().unwrap();
    let (row, at) = layout.rows().next().unwrap();
    assert_eq!(at, 2);
    let top = layout.card.y;
    let target = app.tab_switch.list.as_ref().unwrap().rows[at];
    app.on_mouse_move(row.x + 20.0, row.y + row.h / 2.0);
    // 两次按下之间不重绘，仍按滚动后的行命中。
    for left in (0..PICKER_MAX_ROWS + 2).rev() {
        app.on_mouse_down(MouseButton::Middle);
        app.on_mouse_up(MouseButton::Middle);
        assert!(app.editor.document(target).is_none());
        assert_eq!(app.editor.tab_count(), left);
        assert_eq!(app.tab_switch.list.is_some(), left > 0);
        if let Some(layout) = app.tab_switch_layout() {
            assert_eq!(layout.card.y, top, "连续关闭时列表保持在鼠标下面");
        }
    }
}

/// 未命名文档的标签拖到文件树中的目录上松开：在该目录中插入填好名字的输入行，确认后文档保存为
/// 该目录中的新文件，仍是原来的标签。
#[test]
fn dropping_an_untitled_tab_on_a_folder_saves_it_there() {
    let dir = search_folder("tabs-save-drop");
    let mut app = app_with(&dir, false);
    app.new_file();
    app.run(winc_editor::Command::Insert("draft".into()));
    let id = app.editor.active().unwrap().id;
    paint(&mut app);
    assert!(!app.sidebar_has_folder());
    let (x, y) = tab_point(&app, 0);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x + 10.0, y);
    paint(&mut app);
    assert!(app.sidebar_has_folder(), "拖动期间露出保存目标");
    app.cancel_tab_drag();
    app.on_mouse_up(MouseButton::Left);
    assert!(
        !app.sidebar_has_folder(),
        "取消拖动后恢复未命名文件的空侧栏"
    );

    paint(&mut app);
    let (x, y) = tab_point(&app, 0);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x + 10.0, y);
    paint(&mut app);
    let (x, y) = tree_row_center(&app, row_of(&app, "src"));
    app.on_mouse_move(x, y);
    app.on_mouse_up(MouseButton::Left);
    assert!(app.sidebar_has_folder(), "输入另存名字期间保持目标目录可见");
    let src = dir.join("src");
    let input = app.panels.name_input.as_ref().unwrap();
    assert_eq!((&input.dir, input.field.text()), (&src, "untitled.txt"));

    app.close_name_input();
    assert!(!app.sidebar_has_folder());
    assert_eq!(app.focus, Focus::Editor);
    assert!(app.editor.document(id).unwrap().is_dirty());
    assert!(!src.join("untitled.txt").exists());
    app.start_save_entry(id, src.clone());
    assert!(app.sidebar_has_folder());
    app.submit_name_input();
    app.wait_for_saves();
    let path = src.join("untitled.txt");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "draft");
    let doc = app.editor.document(id).unwrap();
    assert_eq!(doc.path.as_deref(), Some(path.as_path()));
    assert!(!doc.is_dirty());
    assert_eq!(app.editor.tab_count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn images_open_as_previews_decoded_in_the_background() {
    let dir = sample_folder("image-preview");
    let path = dir.join("red.jpg");
    std::fs::write(
        &path,
        include_bytes!("../../../../../winc-preview/testdata/red-8x8.jpg"),
    )
    .unwrap();
    let mut app = app_with(&path, false);
    // 标签先打开，图片在后台解码。
    assert!(matches!(
        app.editor.active().unwrap().picture,
        Some(winc_editor::PictureState::Loading)
    ));
    app.wait_for_images();
    paint(&mut app);

    let doc = app.editor.active().unwrap();
    let picture = doc.picture().expect("打开成图片预览");
    assert_eq!((picture.width, picture.height), (8, 8));
    // 图片没有文本，不能编辑，也不能查找。
    assert!(doc.readonly);
    app.run_action(crate::keymap::Action::Find);
    assert!(!app.bars.find.open);
    // 小图按原大小显示，占 8 个逻辑像素；屏幕按 2 倍缩放，放大后按双线性插值缓存。
    let (picture, area) = app.shown_picture().unwrap();
    let rect = app.preview.picture_view.rect(picture, area).unwrap();
    assert_eq!((rect.w, rect.h), (8.0, 8.0));
    assert_eq!(
        app.preview.picture_cache.as_ref().unwrap().width(),
        (8.0 * SCALE) as u32
    );

    // 其他程序替换了图片文件：重新解码。
    std::fs::write(&path, image_bytes_16()).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let root = app.editor.root().unwrap().to_path_buf();
    app.apply_changes(winc_editor::Changes {
        paths: vec![root.join("red.jpg")],
        rescan: false,
        git: false,
        git_config: false,
        git_dirs: Vec::new(),
        git_index_only: false,
        repository: false,
    });
    app.wait_for_images();
    let picture = app.editor.active().unwrap().picture().unwrap();
    assert_eq!((picture.width, picture.height), (16, 4));

    // 损坏的图片：显示原因，可以重试。
    std::fs::write(dir.join("broken.png"), b"\x89PNG\r\n\x1a\nbroken").unwrap();
    app.open_path(&dir.join("broken.png"));
    app.wait_for_images();
    let doc = app.editor.active().unwrap();
    assert!(doc.picture.is_none());
    assert!(matches!(
        &doc.unsupported,
        Some(winc_editor::Unsupported::Unreadable(r)) if r.contains("无法解码")
    ));

    // 切换到其他标签：缩放后的缓存图不保留。
    app.new_file();
    paint(&mut app);
    assert!(app.preview.picture_cache.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn explicit_previews_reuse_one_tab_with_preview_on_click_disabled() {
    let dir = sample_folder("explicit-preview");
    let mut app = app_with(&dir, false);
    app.config.preview_on_click = Some(false);

    app.preview_path(&dir.join("a.txt"));
    let index = app.preview_index().unwrap();
    let tabs = app.editor.documents.len();
    app.preview_path(&dir.join("short.rs"));
    assert_eq!(app.preview_index(), Some(index));
    assert_eq!(app.editor.active, Some(index));
    assert_eq!(app.editor.documents.len(), tabs);
    assert_eq!(app.editor.documents[index].name(), "short.rs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn svg_opens_as_source_and_toggles_to_a_preview() {
    use crate::keymap::Action;

    let dir = sample_folder("svg-preview");
    let path = dir.join("dot.svg");
    std::fs::write(
        &path,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10" fill="red"/><path d="M0 0L9 9" stroke="red" marker-end="url(#m)"/></svg>"#,
    )
    .unwrap();
    let mut app = app_with(&path, false);
    let doc = app.editor.active().unwrap();
    assert!(doc.shows_text() && doc.can_preview() && !doc.readonly);
    // 「源代码 / 分栏 / 预览」三段切换在标签栏右端，标签栏给它让出位置。
    paint(&mut app);
    let button = app.layout.preview;
    assert!(button.w > 0.0);
    assert!(app.layout.tabs.right() < button.x);
    assert_eq!(button.right(), app.layout.top_bar.right() - 8.0);

    // 点三段切换的「预览」：文档只读，状态栏显示图片大小、未能绘制的特性（箭头标记）。
    let [_, _, eye] = crate::layout::preview_segments(button);
    crate::app::snapshot::click(&mut app, (eye.x + 4.0, eye.y + 4.0));
    app.wait_for_images();
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    let picture = doc.picture().expect("SVG 预览");
    assert_eq!(
        (picture.width, picture.height, picture.format),
        (24, 24, "SVG")
    );
    assert_eq!(picture.missing(), ["箭头标记"]);
    assert!(doc.readonly && !doc.shows_text());
    assert_eq!(
        app.layout.preview, button,
        "预览时三段切换还在，点「源代码」回去"
    );
    // 小图标按长边 256 逻辑像素放大显示。
    let cache = app.preview.picture_cache.as_ref().unwrap();
    assert_eq!(cache.width(), (256.0 * SCALE) as u32);
    app.run(winc_editor::Command::Insert("x".into()));
    assert!(!app.editor.active().unwrap().is_dirty());

    // 切回源代码：仍然可以编辑；编辑后再预览，绘制的是修改后的内容。
    app.run_action(Action::TogglePreview);
    let doc = app.editor.active().unwrap();
    assert!(doc.shows_text() && !doc.readonly);
    app.run_action(Action::SelectAll);
    app.run(winc_editor::Command::Insert(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="5"/>"#.into(),
    ));
    app.run_action(Action::TogglePreview);
    app.wait_for_images();
    let picture = app.editor.active().unwrap().picture().unwrap();
    assert_eq!((picture.width, picture.height), (10, 5));

    // 无法绘制时显示原因，并提供「显示源代码」。
    app.run_action(Action::TogglePreview);
    app.run_action(Action::SelectAll);
    app.run(winc_editor::Command::Insert("<svg".into()));
    app.run_action(Action::TogglePreview);
    app.wait_for_images();
    paint(&mut app);
    assert!(matches!(
        &app.editor.active().unwrap().picture,
        Some(winc_editor::PictureState::Failed(r)) if r.contains("XML")
    ));
    assert!(
        app.hits
            .placeholder
            .iter()
            .any(|(_, a)| *a == crate::app::PlaceholderAction::ShowSource)
    );

    // 其他类型的文件不能预览。
    app.new_file();
    paint(&mut app);
    assert_eq!(app.layout.preview.w, 0.0, "不能预览的文件没有这个按钮");
    app.run_action(Action::TogglePreview);
    assert_eq!(
        app.status.message.as_deref(),
        Some(winc_i18n::t!("preview-mode-unsupported"))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 返回一张 16×4 像素的全白 PNG 的字节。
fn image_bytes_16() -> Vec<u8> {
    // 手写最小的 PNG：IHDR、一个 IDAT 块（deflate 存储块，不压缩）、IEND。
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    let (w, h) = (16u32, 4u32);
    let mut raw = Vec::new();
    for _ in 0..h {
        raw.push(0);
        raw.extend(std::iter::repeat_n(255u8, (w * 3) as usize));
    }
    let mut z = vec![0x78, 0x01, 0x01];
    z.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    z.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
    z.extend_from_slice(&raw);
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    // IHDR 的后五个字节：位深 8、颜色类型 2（RGB）、压缩方法 0、滤波方法 0、不隔行扫描（0）。
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn close_tab_key_closes_a_macos_window_and_preserves_other_platforms_start_page() {
    use crate::app::snapshot::editor::navigation::press;
    use crate::keymap::KeyCode::Char;

    let dir = search_folder("close-tab-key");
    let mut app = app_with(&dir.join("Cargo.toml"), false);
    app.config.quit_on_last_tab_close = Some(false);
    assert_eq!(app.editor.documents.len(), 1);
    // macOS 上关闭标签页是 ⌘W，其他系统上是 Ctrl+F4。
    let close = |app: &mut App| match cfg!(target_os = "macos") {
        true => press(app, &["cmd"], Char('w')),
        false => press(app, &["ctrl"], crate::keymap::KeyCode::F(4)),
    };

    // 有标签时关闭标签，窗口不关。
    assert!(close(&mut app));
    assert!(app.editor.documents.is_empty());
    assert!(!app.window.hidden && !app.closing.quit_requested);

    // 命令面板里的「关闭标签页」在没有标签时什么也不做。
    app.run_action(crate::keymap::Action::CloseTab);
    assert!(!app.window.hidden && !app.closing.quit_requested);

    // 没有标签时再按一次：macOS 关闭窗口并保留应用；其他平台保留开始页，避免重复按键退出。
    close(&mut app);
    assert_eq!(app.window.hidden, cfg!(target_os = "macos"));
    assert!(!app.closing.quit_requested);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开「自动关闭空窗口」后，没有打开目录的窗口关掉最后一个标签即关闭；打开了目录的窗口仍回到
/// 开始页。
#[test]
fn closing_the_last_tab_closes_a_window_without_a_folder_once_enabled() {
    let dir = search_folder("close-when-empty");
    let mut app = app_with(&dir.join("Cargo.toml"), false);
    app.config.quit_on_last_tab_close = Some(false);
    app.config.close_when_empty = Some(true);
    app.run_action(crate::keymap::Action::CloseTab);
    assert!(app.editor.documents.is_empty());
    assert!(!app.window.hidden && !app.closing.quit_requested);

    let mut app = blank_app(false);
    app.config.quit_on_last_tab_close = Some(false);
    app.settings_toggle(Setting::CloseWhenEmpty);
    app.new_file();
    app.run_action(crate::keymap::Action::CloseTab);
    let macos = cfg!(target_os = "macos");
    assert_eq!(app.window.hidden, macos);
    assert_eq!(app.closing.quit_requested, !macos);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开「双击关闭标签页」后，双击标签将其关闭；两次按下之间该位置换成了另一个标签、按着修饰键
/// 双击时都不关闭。
#[test]
fn double_clicking_a_tab_closes_it_once_enabled() {
    let dir = sample_folder("tabs-double-click-close");
    let mut app = app_with(&dir, false);
    for name in ["src/main.rs", "short.rs", "a.txt"] {
        app.open_path(&dir.join(name));
    }
    app.settings_toggle(Setting::CloseTabOnDoubleClick);
    paint(&mut app);
    let at = tab_point(&app, 1);

    click(&mut app, at);
    app.editor.move_document(1, 2);
    paint(&mut app);
    click(&mut app, at);
    assert_eq!(names(&app), ["main.rs", "a.txt", "short.rs"]);

    app.pointer.last_click = None;
    app.pointer.modifiers = command_modifiers();
    click(&mut app, at);
    click(&mut app, at);
    assert_eq!(names(&app).len(), 3);

    app.pointer.last_click = None;
    app.pointer.modifiers = Default::default();
    click(&mut app, at);
    click(&mut app, at);
    assert_eq!(names(&app), ["main.rs", "short.rs"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 三段切换的界面测试：分栏时左侧仍可编辑、右侧随文字重画；文本解析失败时仍显示上一张图
/// 并在下方写出原因；只看预览时只读；⇧⌘V 从分栏直接切到只看预览。
#[test]
fn svg_split_preview_follows_the_text() {
    use winc_editor::PreviewMode;

    let dir = sample_folder("svg-split");
    let path = dir.join("box.svg");
    let svg =
        |w: u32| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="10"/>"#);
    std::fs::write(&path, svg(20)).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    let [_, split, preview] = crate::layout::preview_segments(app.layout.preview);

    crate::app::snapshot::click(&mut app, (split.x + 4.0, split.y + 4.0));
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.preview_mode(), PreviewMode::Split);
    assert!(doc.shows_text() && !doc.readonly);
    let pane = app.layout.split;
    assert!(pane.w > 0.0 && app.layout.text.right() <= pane.x);
    app.wait_for_split();
    assert_eq!(app.preview.split.picture.as_ref().unwrap().width, 20);

    // 改文字：右边跟着重画。
    app.run_action(crate::keymap::Action::SelectAll);
    app.run(winc_editor::Command::Insert(svg(30)));
    app.wait_for_split();
    assert_eq!(app.preview.split.picture.as_ref().unwrap().width, 30);
    // 写到一半：还是上一张，另外记下原因。
    app.run(winc_editor::Command::Insert("<".into()));
    app.wait_for_split();
    assert_eq!(app.preview.split.picture.as_ref().unwrap().width, 30);
    assert!(app.preview.split.error.is_some());
    paint(&mut app);

    crate::app::snapshot::click(&mut app, (preview.x + 4.0, preview.y + 4.0));
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.preview_mode(), PreviewMode::Preview);
    assert!(doc.readonly);
    assert_eq!(app.layout.split.w, 0.0);

    app.set_preview_mode(PreviewMode::Split);
    app.run_action(crate::keymap::Action::TogglePreview);
    assert_eq!(
        app.editor.active().unwrap().preview_mode(),
        PreviewMode::Preview
    );
    app.run_action(crate::keymap::Action::TogglePreview);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.preview_mode(), PreviewMode::Source);
    assert!(!doc.readonly);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 分栏和预览之间来回切，文字没改时直接用对方已经解析好的图，不再解析一遍。
#[test]
fn switching_between_split_and_preview_reuses_the_parsed_svg() {
    use std::sync::Arc;
    use winc_editor::{PictureState, PreviewMode};

    let dir = sample_folder("svg-split-reuse");
    let path = dir.join("box.svg");
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"/>"#;
    std::fs::write(&path, svg).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);

    app.set_preview_mode(PreviewMode::Split);
    app.wait_for_split();
    let parsed = Arc::clone(app.preview.split.picture.as_ref().unwrap());

    // 分栏 → 预览：马上就有图，是同一张。
    app.set_preview_mode(PreviewMode::Preview);
    let doc = app.editor.active().unwrap();
    assert!(matches!(&doc.picture, Some(PictureState::Ready(p)) if Arc::ptr_eq(p, &parsed)));

    // 换一张已解析好的预览图再切回分栏：右侧直接复用它，不在后台重新解析。
    let fresh = Arc::new(winc_preview::svg::load(svg, None, None).unwrap());
    app.editor.active_mut().unwrap().picture = Some(PictureState::Ready(Arc::clone(&fresh)));
    app.preview.split = crate::app::preview::images::SplitPreview::default();
    app.set_preview_mode(PreviewMode::Split);
    app.advance_images();
    assert!(Arc::ptr_eq(
        app.preview.split.picture.as_ref().unwrap(),
        &fresh
    ));
    assert!(!app.preview.split.is_pending());

    // 文字改动后切到预览：按新文字重新解析。
    app.run(winc_editor::Command::Insert(" ".into()));
    app.set_preview_mode(PreviewMode::Preview);
    let doc = app.editor.active().unwrap();
    assert!(matches!(doc.picture, Some(PictureState::Loading)));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn command_and_shift_clicks_select_tabs_to_close_together() {
    use winit::keyboard::ModifiersState;

    use crate::app::input::context_menu::MenuCommand;

    let dir = search_folder("tabs-multi-select");
    let mut app = app_with(&dir, false);
    for name in [
        "src/main.rs",
        "src/config.rs",
        "Cargo.toml",
        "a.txt",
        "short.rs",
    ] {
        app.open_path(&dir.join(name));
    }
    paint(&mut app);
    let click_tab = |app: &mut App, index: usize, modifiers: ModifiersState| {
        app.pointer.modifiers = modifiers;
        let at = tab_point(app, index);
        click(app, at);
        app.pointer.modifiers = ModifiersState::empty();
        paint(app);
    };
    let selected = |app: &App| -> Vec<String> {
        let ids = app.tab_selection();
        app.editor
            .documents
            .iter()
            .filter(|d| ids.contains(&d.id))
            .map(|d| d.name().into_owned())
            .collect()
    };

    // ⌘ 单击加选并切到它；再 ⌘ 单击当前的那个把它移出，切到选区里剩下的。
    click_tab(&mut app, 0, ModifiersState::empty());
    click_tab(&mut app, 2, command_modifiers());
    assert_eq!(selected(&app), ["main.rs", "Cargo.toml"]);
    assert_eq!(app.editor.active().unwrap().name(), "Cargo.toml");
    click_tab(&mut app, 3, command_modifiers());
    click_tab(&mut app, 3, command_modifiers());
    assert_eq!(selected(&app), ["main.rs", "Cargo.toml"]);
    assert_eq!(app.editor.active().unwrap().name(), "Cargo.toml");

    // ⇧ 单击从上一次单击的标签选到这一个。
    click_tab(&mut app, 1, ModifiersState::SHIFT);
    assert_eq!(selected(&app), ["config.rs", "Cargo.toml", "a.txt"]);
    assert_eq!(app.editor.active().unwrap().name(), "config.rs");

    // 右键点在选区里的标签上，「关闭」一起关掉。
    let at = tab_point(&app, 2);
    right_click(&mut app, at);
    app.run_menu_command(MenuCommand::Close);
    assert_eq!(names(&app), ["main.rs", "short.rs"]);
    assert!(!app.tabs_multi_selected());

    // 普通单击回到只选一个；通过其他方式切换标签后也不再算多选。
    click_tab(&mut app, 0, ModifiersState::empty());
    click_tab(&mut app, 1, command_modifiers());
    assert!(app.tabs_multi_selected());
    click_tab(&mut app, 0, ModifiersState::empty());
    assert_eq!(selected(&app), ["main.rs"]);
    click_tab(&mut app, 1, command_modifiers());
    app.open_path(&dir.join("Dockerfile"));
    assert_eq!(selected(&app), ["Dockerfile"]);

    // 「关闭其他」留下选中的各个标签。
    click_tab(&mut app, 0, ModifiersState::empty());
    click_tab(&mut app, 2, command_modifiers());
    let at = tab_point(&app, 2);
    right_click(&mut app, at);
    app.run_menu_command(MenuCommand::CloseOthers);
    assert_eq!(names(&app), ["main.rs", "Dockerfile"]);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn emptied_drafts_close_without_a_save_prompt() {
    use crate::keymap::Action;

    for action in [
        Action::CloseTab,
        Action::CloseAllTabs,
        Action::CloseWindow,
        Action::Quit,
    ] {
        let mut app = blank_app(false);
        app.config.hot_exit = Some(false);
        app.new_file();
        app.run(Command::Insert("草稿".into()));
        assert!(app.editor.active().unwrap().is_dirty());
        app.run(Command::SelectAll);
        app.run(Command::Backspace { word: false });
        assert!(!app.editor.active().unwrap().is_dirty());
        assert!(app.run_action(action));
        assert!(app.closing.prompt.is_none(), "{action:?}");
        assert!(app.editor.documents.is_empty() || app.closing.quit_requested);
    }
}

/// 开启「关闭标签页时放弃修改」后关闭标签不询问、不写盘，退出仍然询问。
#[test]
fn closing_a_tab_discards_edits_only_when_enabled() {
    let dir = sample_folder("close-discard");
    let file = dir.join("a.txt");
    std::fs::write(&file, "a\n").unwrap();
    let mut app = app_with(&file, false);
    app.config.close_without_saving = Some(true);
    app.config.hot_exit = Some(false);
    // 本例验证标签关闭与退出的保存策略，单独关闭最后标签自动退出策略。
    app.config.quit_on_last_tab_close = Some(false);
    app.run(winc_editor::Command::Insert("x".into()));
    app.close_tab(app.editor.active.unwrap());
    assert!(app.closing.prompt.is_none() && app.editor.documents.is_empty());
    assert!(!app.closing.quit_requested);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "a\n");

    app.open_path(&file);
    app.run(winc_editor::Command::Insert("x".into()));
    assert!(app.editor.active().unwrap().is_dirty());
    app.request_close(crate::app::lifecycle::closing::CloseRequest::Quit);
    assert!(app.closing.prompt.is_some() && !app.closing.quit_requested);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_custom_close_tab_key_preserves_the_empty_window_policy() {
    use crate::app::snapshot::editor::navigation::press;
    use crate::keymap::{Action, KeyCode, Mods, Os, Stroke};

    let dir = search_folder("close-tab-key-custom");
    let mut app = app_with(&dir.join("Cargo.toml"), false);
    app.config.quit_on_last_tab_close = Some(false);
    let stroke = Stroke {
        key: KeyCode::F(12),
        mods: Mods::CTRL | Mods::ALT,
    };
    app.config.shortcuts.insert(
        Action::CloseTab.id(),
        vec![crate::keymap::binding_spec(stroke, None, Os::CURRENT)],
    );
    assert!(crate::keymap::install_from(&app.config).is_empty());
    assert_eq!(app.editor.documents.len(), 1);
    // 自定义按键也走相同的空窗口策略，而不是只处理内置的 ⌘W / Ctrl+F4。
    let close = |app: &mut App| press(app, &["ctrl", "alt"], KeyCode::F(12));

    // 有标签时关闭标签，窗口不关。
    assert!(close(&mut app));
    assert!(app.editor.documents.is_empty());
    assert!(!app.window.hidden && !app.closing.quit_requested);

    // 命令面板里的「关闭标签页」在没有标签时什么也不做。
    app.run_action(crate::keymap::Action::CloseTab);
    assert!(!app.window.hidden && !app.closing.quit_requested);

    // 没有标签时再按一次：macOS 上关闭窗口，应用不退出（留在程序坞中）；其他系统上什么也不做。
    close(&mut app);
    assert_eq!(app.window.hidden, cfg!(target_os = "macos"));
    assert!(!app.closing.quit_requested);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 有 Git 状态的文件，标签和标签页切换列表中的文件名用该状态的颜色；没有状态的文件和没有
/// 文件的标签不变。
#[test]
fn tab_names_take_the_git_status_color() {
    use crate::view::tests::file_name_color;
    use winc_editor::git::Change;
    let dir = search_folder("tabs-git-status");
    let names = ["changed.rs", "new.rs", "clean.rs"];
    for name in names {
        std::fs::write(dir.join(name), "x\n").unwrap();
    }
    let mut app = app_with(&dir.join(names[0]), false);
    app.open_path(&dir.join(names[1]));
    app.open_path(&dir.join(names[2]));
    let untitled = app.editor.new_untitled();
    let path = |index: usize| app.editor.documents[index].path.clone().unwrap();
    let (changed, new) = (path(0), path(1));
    app.git.decorations.insert(changed, Change::Modified);
    app.git.decorations.insert(new, Change::Untracked);

    let p = &app.palette;
    assert_eq!(file_name_color(&app, 0, p.text_muted), p.git_modified);
    assert_eq!(file_name_color(&app, 1, p.text), p.git_untracked);
    assert_eq!(file_name_color(&app, 2, p.text_muted), p.text_muted);
    assert_eq!(file_name_color(&app, untitled, p.text), p.text);
    paint(&mut app);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 启用预览标签时，文件树中按空格依次打开的文件共用预览标签，焦点留在文件树。
#[test]
fn preview_selected_reuses_the_preview_tab() {
    let dir = sample_folder("tree-space-preview");
    let mut app = app_with(&dir, true);
    app.config.preview_on_click = Some(true);
    app.focus = Focus::Tree;
    for name in ["a.txt", "Cargo.toml"] {
        let row = row_of(&app, name);
        app.editor.workspace.as_mut().unwrap().select(Some(row));
        assert!(app.run_action(winc_keymap::Action::PreviewSelected));
    }
    assert_eq!(app.editor.tab_count(), 1);
    assert_eq!(app.preview_index(), app.editor.active);
    assert_eq!(app.focus, Focus::Tree);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tab_number_hints_follow_bound_modifier_delay_and_cancel_on_other_keys() {
    use crate::app::workspace::files::tab_number_hints_in;
    use winc_keymap::{Mods, Os, Preset};
    use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};

    let win_vscode = Preset::VsCode.bindings(Os::Windows);
    let mac_vscode = Preset::VsCode.bindings(Os::Mac);
    let win_idea = Preset::Idea.bindings(Os::Windows);

    let expected: [Option<char>; 9] = ['1', '2', '3', '4', '5', '6', '7', '8', '9'].map(Some);
    assert_eq!(tab_number_hints_in(&win_vscode, Mods::ALT), Some(expected));
    assert_eq!(tab_number_hints_in(&win_vscode, Mods::CTRL), None);
    assert_eq!(
        tab_number_hints_in(&win_vscode, Mods::ALT | Mods::SHIFT),
        None
    );
    assert_eq!(tab_number_hints_in(&mac_vscode, Mods::CTRL), Some(expected));
    assert_eq!(tab_number_hints_in(&mac_vscode, Mods::ALT), None);
    assert_eq!(tab_number_hints_in(&win_idea, Mods::ALT), None);

    let dir = sample_folder("tab-number-hints");
    let mut app = app_with(&dir.join("a.txt"), false);
    app.open_path(&dir.join("short.rs"));
    app.open_path(&dir.join("Cargo.toml"));
    app.window.focused = true;

    let t0 = Instant::now();
    app.pointer.modifiers = ModifiersState::ALT;
    app.update_tab_number_hints_with(&win_vscode, t0);
    assert_eq!(app.tab_number_hints_tick(t0), None);
    assert_eq!(app.tab_number_hint(0), None);

    app.config.tab_number_hints = Some(true);
    app.update_tab_number_hints_with(&win_vscode, t0);
    assert_eq!(app.tab_number_hint(0), None);
    let due = app.tab_number_hints_tick(t0).unwrap();
    assert_eq!(app.tab_number_hint(0), None);

    // 到期后显示 1..=3；Option/输入法改写逻辑键时仍按物理键保留显示。
    assert_eq!(app.tab_number_hints_tick(due), None);
    assert_eq!(app.tab_number_hint(0), Some('1'));
    assert_eq!(app.tab_number_hint(1), Some('2'));
    assert_eq!(app.tab_number_hint(2), Some('3'));
    app.tab_number_hints_key(
        &Key::Character("™".into()),
        PhysicalKey::Code(KeyCode::Digit2),
    );
    assert_eq!(app.tab_number_hint(1), Some('2'));

    // 按下无关按键立即隐藏。
    app.tab_number_hints_key(
        &Key::Character("c".into()),
        PhysicalKey::Code(KeyCode::KeyC),
    );
    assert_eq!(app.tab_number_hint(0), None);

    // 延迟期间按下非修饰键会取消本次显示。
    let t1 = due + Duration::from_millis(20);
    app.update_tab_number_hints_with(&win_vscode, t1);
    app.tab_number_hints_key(
        &Key::Character("r".into()),
        PhysicalKey::Code(KeyCode::KeyR),
    );
    assert_eq!(
        app.tab_number_hints_tick(t1 + Duration::from_millis(200)),
        None
    );
    assert_eq!(app.tab_number_hint(0), None);

    // 显示后松开修饰键立即清除。
    let t2 = t1 + Duration::from_millis(250);
    app.update_tab_number_hints_with(&win_vscode, t2);
    let due2 = app.tab_number_hints_tick(t2).unwrap();
    app.tab_number_hints_tick(due2);
    assert_eq!(app.tab_number_hint(0), Some('1'));
    app.pointer.modifiers = ModifiersState::empty();
    app.update_tab_number_hints_with(&win_vscode, due2);
    assert_eq!(app.tab_number_hint(0), None);

    // 设置窗口关掉提示时，已显示的编号和尚未到期的计时都应立即清除。
    app.pointer.modifiers = ModifiersState::ALT;
    for shown in [false, true] {
        app.config.tab_number_hints = Some(true);
        app.update_tab_number_hints_with(&win_vscode, due2);
        let due = app.tab_number_hints_tick(due2).unwrap();
        if shown {
            app.tab_number_hints_tick(due);
            assert_eq!(app.tab_number_hint(0), Some('1'));
        }
        let mut config = app.config.clone();
        config.tab_number_hints = Some(false);
        app.adopt_config(config);
        assert_eq!(app.tab_number_hints_tick(due2), None);
        assert_eq!(app.tab_number_hint(0), None);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// 多选跨过固定分界时，标签栏内只调整同一组，固定的预览文件不再被下一个预览替换。
#[test]
fn pinned_previews_survive_mixed_tab_drags() {
    use winc_keymap::Action;
    let dir = sample_folder("pin-preview");
    let mut app = app_with(&dir, false);
    app.config.preview_on_click = Some(true);
    app.preview_path(&dir.join("a.txt"));
    let pin = app.editor.active().unwrap().id;
    assert!(app.run_action(Action::TogglePinTab));
    app.preview_path(&dir.join("short.rs"));
    app.open_path(&dir.join("Cargo.toml"));
    app.open_path(&dir.join("Dockerfile"));
    let ids = |app: &App| app.editor.tabs().iter().map(|d| d.id).collect::<Vec<_>>();
    let before = ids(&app);
    assert_eq!(before[0], pin);
    app.activate_tab(0);
    app.select_tab_range(2);
    paint(&mut app);
    let (x, y) = tab_point(&app, 1);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(app.layout.tabs.right() - 1.0, y);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(ids(&app), [pin, before[3], before[1], before[2]]);
    app.run_action(Action::CloseAllTabs);
    assert_eq!(ids(&app), [pin]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn history_reuses_the_preview_tab_and_preserves_edits() {
    let dir = sample_folder("history-preview");
    let mut app = app_with(&dir, false);
    app.config.preview_on_click = Some(true);
    app.preview_path(&dir.join("a.txt"));
    app.select(6, 6);
    app.track_navigation();
    app.preview_path(&dir.join("short.rs"));
    app.select(9, 9);

    app.navigate(false);
    assert_eq!(app.editor.tab_count(), 1);
    let first = app.editor.active().unwrap();
    assert_eq!(first.name(), "a.txt");
    assert_eq!(first.selection.head, 6);
    let id = first.id;

    // 没有撤销记录的未保存内容也不能被下一次导航替换。
    app.editor.active_mut().unwrap().history.mark_unsaved();
    app.navigate(true);
    assert!(app.editor.document(id).unwrap().is_dirty());
    assert_eq!(app.preview_index(), app.editor.active);
    let second = app.editor.active().unwrap();
    assert_eq!(second.name(), "short.rs");
    assert_eq!(second.selection.head, 9);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn each_pane_reuses_its_own_preview_tab() {
    use winc_editor::panes::Axis;
    let dir = sample_folder("preview-per-pane");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.config.preview_on_click = Some(true);
    let left = app.editor.panes.focused;
    app.split_editor(Axis::Row);
    let right = app.editor.panes.focused;
    app.focus_pane(left);
    app.preview_path(&dir.join("a.txt"));
    app.focus_pane(right);
    app.preview_path(&dir.join("Dockerfile"));
    assert_eq!(app.editor.active().unwrap().name(), "Dockerfile");
    assert_eq!(app.preview_index(), app.editor.active);
    app.focus_pane(left);
    assert_eq!(app.editor.active().unwrap().name(), "a.txt");
    assert_eq!(app.preview_index(), app.editor.active);
    app.preview_path(&dir.join("Cargo.toml"));
    let names: Vec<_> = app
        .editor
        .tabs()
        .iter()
        .map(|d| d.name().into_owned())
        .collect();
    assert_eq!(names, ["short.rs", "Cargo.toml"]);
    app.settings_toggle(Setting::PreviewOnClick);
    app.settings_toggle(Setting::PreviewOnClick);
    assert!(app.preview_index().is_none());
    app.focus_pane(right);
    assert_eq!(app.editor.active().unwrap().name(), "Dockerfile");
    assert!(app.preview_index().is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn related_file_results_require_the_original_pane_and_document() {
    use crate::app::workspace::related::RelatedSearch;
    use std::sync::mpsc;
    use winc_editor::panes::Axis;
    let dir = sample_folder("related-file-source");
    let path = dir.join("short.css");
    std::fs::write(&path, "").unwrap();
    let source = dir.join("short.rs");
    let mut app = app_with(&source, false);
    let pane = app.editor.panes.focused;
    let doc = app.editor.active().unwrap().id;
    let pending = |app: &mut App| {
        let (sender, result) = mpsc::channel();
        app.disk.related = Some(RelatedSearch {
            pane,
            doc,
            path: source.clone(),
            result,
        });
        sender
    };
    let sender = pending(&mut app);
    app.poll_related_file();
    app.split_editor(Axis::Row);
    // 右窗格也显示同一文档，来源仍须匹配窗格。
    sender.send(Some(path.clone())).unwrap();
    app.poll_related_file();
    assert_eq!(app.editor.active().unwrap().id, doc);

    app.focus_pane(pane);
    let sender = pending(&mut app);
    app.open_path(&dir.join("Dockerfile"));
    sender.send(Some(path.clone())).unwrap();
    app.poll_related_file();
    assert_eq!(app.editor.active().unwrap().name(), "Dockerfile");

    app.open_path(&source);
    let superseded = pending(&mut app);
    app.go_to_related_file();
    assert_eq!(app.editor.active().unwrap().name(), "short.css");
    assert!(superseded.send(Some(path)).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
