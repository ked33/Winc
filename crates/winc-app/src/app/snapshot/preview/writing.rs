//! Markdown 写作命令的测试：源代码和可编辑的预览中设标题、切换列表和引用、插入块和链接，以及
//! `markdown.shortcuts` 关掉后源代码不再使用这些键。

use super::*;
use crate::keymap::Action;

mod heading_labels;

/// 打开内容为 `text` 的 Markdown 文件，只看源代码。
fn source_doc(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("NOTES.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    (app, dir)
}

/// 返回在光标处插入 `|`（有选区时在两端插入 `[`、`]`）后的文档文字。
fn marked(app: &App) -> String {
    let doc = app.editor.active().unwrap();
    let rope = doc.text().rope().unwrap();
    let (a, b) = (
        rope.char_to_byte(doc.selection.from()),
        rope.char_to_byte(doc.selection.to()),
    );
    let mut text = rope.to_string();
    if a == b {
        text.insert(a, '|');
    } else {
        text.insert(b, ']');
        text.insert(a, '[');
    }
    text
}

/// 选中第一处 `needle`。
fn select(app: &mut App, needle: &str) {
    let at = doc_text(app).find(needle).unwrap();
    let doc = app.editor.active_mut().unwrap();
    let rope = doc.text().rope().unwrap();
    let (a, b) = (rope.byte_to_char(at), rope.byte_to_char(at + needle.len()));
    doc.selection = winc_core::Selection::new(a, b);
}

/// 选中文字并等待当前模式的布局稳定。
fn select_for_format(app: &mut App, needle: &str) {
    select(app, needle);
    if app.markdown_live() {
        app.start_live_editing();
    }
    settle(app);
}

/// 在实际选区内右键并悬停「格式」，验证选区不因打开菜单而丢失。
pub(super) fn open_format_menu(app: &mut App, preview: bool) {
    use crate::app::PopupRow;

    let selection = app.editor.active().unwrap().selection;
    let desired = (selection.from() + 1).min(selection.to());
    let area = if preview {
        app.preview.markdown.area
    } else {
        app.layout.text
    };
    let mut found = None;
    let mut y = area.y + 2.0;
    'rows: while y < area.bottom() {
        let mut x = area.x + 2.0;
        while x < area.right() {
            let pos = if preview {
                crate::app::preview::markdown::laid::source_at(app, x, y).map(|byte| {
                    let rope = app.editor.active().unwrap().text().rope().unwrap();
                    rope.byte_to_char(byte.min(rope.len_bytes()))
                })
            } else {
                app.pos_at(x, y)
            };
            if pos == Some(desired) {
                found = Some((x, y));
                break 'rows;
            }
            x += 2.0;
        }
        y += 4.0;
    }
    right_click(app, found.expect("选区内的可见文字"));
    assert_eq!(app.editor.active().unwrap().selection, selection);
    paint(app);
    let top = &app.popup().expect("右键菜单").levels[0];
    let index = top.rows.iter().position(|row| {
        matches!(row, PopupRow::Submenu { label, .. } if label.title == winc_i18n::t!("menu-markdown-format"))
    }).expect("格式父菜单");
    let rect = top.row_rects[index];
    app.on_mouse_move(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    paint(app);
    let popup = app.popup().unwrap();
    assert_eq!(popup.levels.len(), 2, "悬停展开格式子菜单");
    assert_eq!(
        popup.levels[1]
            .rows
            .iter()
            .filter(|row| matches!(row, PopupRow::Item { .. }))
            .count(),
        11
    );
    assert_eq!(app.editor.active().unwrap().selection, selection);
}

/// 点击已展开的格式子菜单项，走真实鼠标命中和菜单分发路径。
pub(super) fn click_format(app: &mut App, action: Action) {
    use crate::app::PopupRow;

    let command = MenuCommand::MarkdownFormat(action);
    let sub = &app.popup().unwrap().levels[1];
    let index = sub.rows.iter().position(|row| {
        matches!(row, PopupRow::Item { label, enabled: true, .. } if label.title == command.label())
    }).expect("可用的格式命令");
    let rect = sub.row_rects[index];
    super::click(app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    assert!(app.overlays.context_menu.is_none());
    settle(app);
}

/// 粘贴的图片按设置的目录和名字保存，链接写成相对文档的路径。
#[test]
fn pasted_images_follow_the_folder_and_name_settings() {
    use crate::layout::Setting;

    let (mut app, dir) = source_doc("md-paste-image", "");
    app.paste_image(b"one".to_vec());
    assert_eq!(marked(&app), "![[image]](images/image.png)");
    assert!(dir.join("images/image.png").is_file());

    // 在设置的「粘贴图片」一组中填写目录和名字。
    for (setting, text) in [
        (Setting::MarkdownImageFolder, "${filename}.assets"),
        (Setting::MarkdownImageName, "${filename}-shot"),
    ] {
        app.settings_start_editing(setting);
        app.edit_field(|f| {
            f.set_text(text);
            true
        });
        app.settings_commit_field();
    }
    put_caret(&mut app, "png)", true);
    app.run(winc_editor::Command::Insert("\n".into()));
    app.paste_image(b"two".to_vec());
    let pasted = "![image](images/image.png)\n![[NOTES-shot]](NOTES.assets/NOTES-shot.png)";
    assert_eq!(marked(&app), pasted);
    let saved = dir.join("NOTES.assets/NOTES-shot.png");
    assert_eq!(std::fs::read(saved).unwrap(), b"two");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 普通粘贴命令在源码、分栏和可编辑预览中都能保存剪贴板图片，空文本格式不截断图片。
#[test]
fn clipboard_images_paste_in_every_markdown_mode() {
    let png = winc_editor::paste::encode_png(1, 1, &[255, 0, 0, 255]).unwrap();
    for (name, mode) in [
        ("source", PreviewMode::Source),
        ("split", PreviewMode::Split),
        ("preview", PreviewMode::Preview),
    ] {
        let (mut app, dir) = source_doc(&format!("md-clipboard-image-{name}"), "");
        app.set_preview_mode(mode);
        settle(&mut app);
        app.clipboard.copied = Some(String::new());
        app.clipboard.copied_image = Some(png.clone());
        app.paste();
        assert_eq!(doc_text(&app), "![image](images/image.png)");
        assert_eq!(std::fs::read(dir.join("images/image.png")).unwrap(), png);
        settle(&mut app);
        assert_eq!(doc_text(&app), "![image](images/image.png)");

        // 撤销只移除链接，已保存的图片保留，避免破坏其他引用。
        app.run(winc_editor::Command::Undo);
        assert_eq!(doc_text(&app), "");
        assert!(dir.join("images/image.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 没有位图、纯文本为空的 HTML 仍在预览中转换，不因图片回退而丢失网页内容。
#[test]
fn empty_clipboard_text_keeps_html_paste_when_there_is_no_bitmap() {
    let (mut app, dir) = live_doc("md-paste-html-empty-text", "");
    app.clipboard.copied = Some(String::new());
    app.clipboard.copied_html = Some("<h2>标题</h2>".into());
    app.paste();
    assert!(doc_text(&app).contains("## 标题"));
    assert!(!dir.join("images").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// SSH 工作区中，界面线程不能等待远端文件操作，仍能粘贴图片并插入相对链接。
#[test]
fn pasting_images_into_remote_markdown_saves_files_and_inserts_links() {
    use winc_backend::{host_path, remote, virtual_path};

    #[cfg(unix)]
    let _connections = super::super::remote::remote_test();

    let dir = sample_folder("md-paste-remote");
    let source = sample_folder("md-paste-remote-source");
    let doc = dir.join("NOTES.md");
    let image = source.join("copy.png");
    std::fs::write(&doc, "").unwrap();
    std::fs::write(&image, b"copied").unwrap();
    let (requests, to_server) = std::io::pipe().unwrap();
    let (replies, from_server) = std::io::pipe().unwrap();
    let server = std::thread::spawn(move || {
        let _ = remote::serve(requests, from_server);
    });
    let target = winc_backend::Target::new("md-paste-remote").unwrap();
    remote::register(
        target.clone(),
        remote::Connection::over(replies, to_server).unwrap(),
    );
    #[cfg(not(unix))]
    remote::forbid_blocking();

    let mut app = blank_app(false);
    app.open_folder(&virtual_path(&target, &host_path::wire(&dir)));
    app.open_path(&virtual_path(&target, &host_path::wire(&doc)));
    let png = winc_editor::paste::encode_png(1, 1, &[4, 124, 255, 255]).unwrap();
    app.paste_image(png.clone());
    app.wait_for_file_work();
    assert_eq!(marked(&app), "![[image]](images/image.png)");
    assert_eq!(std::fs::read(dir.join("images/image.png")).unwrap(), png);

    app.config.markdown_image_folder = Some("${filename}.assets".into());
    put_caret(&mut app, "png)", true);
    app.run(winc_editor::Command::Insert("\n".into()));
    app.copy_entry(&virtual_path(&target, &host_path::wire(&image)));
    assert!(app.run_action(Action::Paste));
    app.wait_for_file_work();
    assert_eq!(
        marked(&app),
        "![image](images/image.png)\n![[copy]](NOTES.assets/copy.png)"
    );
    assert_eq!(
        std::fs::read(dir.join("NOTES.assets/copy.png")).unwrap(),
        b"copied"
    );

    row_of(&app, "NOTES.assets");

    remote::disconnect(&target);
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&source);
}

/// 回归：地址含 `/` 时列出所指目录中的各项，目录在前；选中目录后继续列出其中的各项。相对地址
/// 从文档所在的目录起算，名字中的空格写成 `%20`。
#[test]
fn link_paths_complete_folder_by_folder() {
    use crate::app::preview::markdown::suggest::Hit;
    use winit::keyboard::{Key, NamedKey};
    let (mut app, dir) = source_doc("md-suggest-folder", "");
    std::fs::create_dir_all(dir.join("docs/img")).unwrap();
    std::fs::create_dir_all(dir.join("my notes")).unwrap();
    std::fs::write(dir.join("docs/guide.md"), "# 指南\n").unwrap();
    std::fs::write(dir.join("docs/img/shot.png"), b"png").unwrap();
    std::fs::write(dir.join("my notes/a b.md"), "").unwrap();
    // 目录在后台读好后才有结果：测试中读取在当前线程完成，再看一次即按其中的各项筛选。
    let track = |app: &mut App| {
        app.track_suggest();
        app.track_suggest();
    };
    let typed = |app: &mut App, text: &str| {
        app.run(winc_editor::Command::Insert(text.into()));
        track(app);
    };
    let listed = |app: &App| -> Vec<String> {
        (app.preview.markdown.suggest.hits.iter())
            .map(|hit| match hit {
                Hit::Entry(name, _, true) => format!("{name}/"),
                Hit::Entry(name, _, false) => name.clone(),
                other => format!("{other:?}"),
            })
            .collect()
    };
    let enter = |app: &mut App| {
        paint(app);
        assert!(app.suggest_key(&Key::Named(NamedKey::Enter)));
        track(app);
    };

    app.track_suggest();
    typed(&mut app, "见 [指南](./");
    let root = listed(&app);
    assert_eq!(root[..3], ["docs/", "my notes/", "src/"], "{root:?}");
    assert!(root.contains(&"Cargo.toml".to_owned()), "{root:?}");
    assert!(!root.contains(&"NOTES.md".to_owned()), "{root:?}");
    paint(&mut app);
    shoot_if_asked(&mut app, "md-suggest-folder");
    enter(&mut app);
    assert_eq!(marked(&app), "见 [指南](./docs/|");
    assert_eq!(listed(&app), ["img/", "guide.md"]);
    typed(&mut app, "G");
    assert_eq!(listed(&app), ["guide.md"]);
    enter(&mut app);
    assert_eq!(marked(&app), "见 [指南](./docs/guide.md)|");
    assert!(app.preview.markdown.suggest.at.is_none());

    // 图片只列出目录和图片。
    typed(&mut app, "\n![](docs/");
    assert_eq!(listed(&app), ["img/"]);
    // 名字中的空格写成 `%20`，之后的地址仍按目录补全。
    typed(&mut app, ")\n[](./my");
    assert_eq!(listed(&app), ["my notes/"]);
    enter(&mut app);
    assert!(
        marked(&app).ends_with("[](./my%20notes/|"),
        "{}",
        marked(&app)
    );
    assert_eq!(listed(&app), ["a b.md"]);
    enter(&mut app);
    assert!(marked(&app).ends_with("[](./my%20notes/a%20b.md)|"));

    // 子目录中的文档：`./` 列出文档所在的目录（不含文档自己），`../` 列出上一级。
    app.open_path(&dir.join("docs/guide.md"));
    app.editor.load_active();
    put_caret(&mut app, "指南", true);
    track(&mut app);
    typed(&mut app, "\n\n[](./");
    assert_eq!(listed(&app), ["img/"]);
    typed(&mut app, ")\n[](../do");
    assert_eq!(listed(&app), ["docs/", "Dockerfile"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 点标题左边的箭头收起下面的一节，再点一次展开；收起时光标在这一节里的移到标题末尾。
#[test]
fn headings_fold_their_sections_in_the_preview() {
    let (mut app, dir) = live_doc(
        "md-fold",
        "# 甲\n\n第一段\n\n## 子\n\n第二段\n\n# 乙\n\n第三段\n",
    );
    let shown = |app: &App| crate::app::preview::markdown::laid::full_text(app).unwrap();
    let full = app.preview.markdown.height;
    assert!(shown(&app).contains("第一段"));
    // 光标放进要收起的一节里，再收起：光标回到标题末尾，这一节不再显示。
    put_caret(&mut app, "第二段", true);
    app.start_live_editing();
    app.toggle_heading_fold("甲");
    settle(&mut app);
    assert_eq!(app.live_caret_source(), doc_text(&app).find("\n"));
    let text = shown(&app);
    assert!(!text.contains("第一段") && !text.contains("第二段") && text.contains("第三段"));
    assert!(app.preview.markdown.height < full);

    // 正文铺满时左侧留白最窄，仍有独立的折叠列；钉住目录也不占用折叠按钮的命中区。
    app.config.markdown_toc = Some(true);
    let source = doc_text(&app);
    let id = app.editor.active().unwrap().id;
    let is_folded = |app: &App| {
        app.preview
            .markdown
            .folds
            .get(&id)
            .is_some_and(|folds| folds.contains("甲"))
    };
    for width in [
        winc_config::TextWidth::Standard,
        winc_config::TextWidth::Full,
    ] {
        app.config.markdown_text_width = Some(width);
        for pinned in [false, true] {
            app.state.markdown_toc_pinned = pinned;
            settle(&mut app);
            // 每组从收起开始，鼠标悬停标题后通过实际按钮展开、再次收起。
            for folded in [true, false] {
                assert_eq!(is_folded(&app), folded);
                let laid = app.preview.markdown.layout.as_ref().unwrap();
                let area = app.preview.markdown.area;
                let top = area.y - app.preview.markdown.scroll() + laid.pad + laid.tops[0];
                app.on_mouse_move(area.x + area.w / 2.0, top + 4.0);
                paint(&mut app);
                let (index, (arrow, ..)) = (app.hits.markdown_links.iter().enumerate())
                    .find(|(_, (_, url, ..))| url.ends_with("fold:甲"))
                    .unwrap();
                let arrow = *arrow;
                for (toc, _) in &app.hits.markdown_toc {
                    let overlap = arrow.intersect(*toc);
                    assert!(
                        overlap.w == 0.0 || overlap.h == 0.0,
                        "{width:?} pinned={pinned}: {arrow:?} {toc:?}"
                    );
                }
                let center = (arrow.x + arrow.w / 2.0, arrow.y + arrow.h / 2.0);
                app.on_mouse_move(center.0, center.1);
                assert_eq!(app.pointer.hover, Hover::MarkdownLink(index));
                super::click(&mut app, center);
                settle(&mut app);
                assert_eq!(is_folded(&app), !folded);
                assert_eq!(shown(&app).contains("第一段"), folded);
                assert_eq!(shown(&app).contains("第二段"), folded);
                assert_eq!(doc_text(&app), source);
            }
        }
    }
    shoot(&mut app, "md-fold");
    app.toggle_heading_fold("甲");
    app.state.markdown_toc_pinned = false;
    app.config.markdown_text_width = None;

    // 分栏时左边的光标在标题「乙」上：箭头与标出光标所在行的竖条同一列，竖条不再另画。
    app.set_preview_mode(PreviewMode::Split);
    app.focus = crate::app::Focus::Editor;
    put_caret(&mut app, "# 乙", true);
    settle(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let area = app.preview.markdown.area;
    let heading = laid.sections.iter().rposition(|s| s.is_some()).unwrap();
    let top = area.y - app.preview.markdown.scroll() + laid.pad + laid.tops[heading];
    app.on_mouse_move(area.x + area.w / 2.0, top + 4.0);
    paint(&mut app);
    shoot(&mut app, "md-fold-split");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 可编辑的预览中在两处之间来回单击时内容不漂移。
#[test]
fn clicking_back_and_forth_does_not_drift() {
    // 和常见的 README 开头一样：几个居中的 HTML 块，下面是正文。
    let centered = |inner: &str| format!("<p align=\"center\">\n  {inner}\n</p>\n\n");
    let text = [
        centered("<img src=\"icon.svg\" alt=\"icon\" width=\"128\" />"),
        "<h1 align=\"center\">Winc</h1>\n\n".to_owned(),
        centered("A lighter, faster, more comfortable desktop editor."),
        centered("English | <a href=\"./README.zh-CN.md\">简体中文</a>"),
        centered("<img alt=\"a\" src=\"a.svg\" />\n  <img alt=\"b\" src=\"b.svg\" />"),
        centered("<a href=\"https://winc.si\"><img alt=\"Download\" src=\"d.svg\" /></a>"),
        format!("## Overview\n\n{}\n", "Some text here. ".repeat(300)),
    ]
    .concat();
    let (mut app, dir) = live_doc("md-drift", &text);
    let area = app.preview.markdown.area;
    let mut seen = Vec::new();
    for k in 0..8 {
        // 每次都点那一块现在所在的位置，和来回点击时一样。
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let block = if k % 2 == 0 { 1 } else { 5 };
        let h = laid.blocks[block].block.height;
        let y = area.y - app.preview.markdown.scroll() + laid.pad + laid.tops[block] + h - 10.0;
        super::click(&mut app, (area.x + area.w / 2.0, y));
        settle(&mut app);
        seen.push((app.preview.markdown.scroll(), y));
    }
    assert_eq!(seen[0..2], seen[2..4], "{seen:?}");
    assert_eq!(seen[0..2], seen[6..8], "{seen:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 高于上限的 mermaid 图收起显示，可以展开和收起。
#[test]
fn tall_diagrams_shrink_then_fold_until_expanded() {
    let nodes: String = (0..60)
        .map(|i| format!("    n{i}[第 {i} 步] --> n{}\n", i + 1))
        .collect();
    let text = format!("# 流程\n\n```mermaid\nflowchart TD\n{nodes}```\n\n尾\n");
    let (mut app, dir) = live_doc("md-tall", &text);
    let height = |app: &App| {
        app.preview.markdown.layout.as_ref().unwrap().blocks[1]
            .block
            .height
    };
    let cap = (app.preview.markdown.area.h * 0.66).round().max(320.0);
    let folded = height(&app);
    assert!(folded <= cap + 40.0, "{folded} > {cap}");
    shoot(&mut app, "md-tall");
    let link = |app: &App| {
        (app.hits.markdown_links.iter())
            .find(|(_, url, ..)| url.starts_with(winc_typeset::DETAILS))
            .map(|(rect, ..)| *rect)
            .unwrap()
    };
    let rect = link(&app);
    super::click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    settle(&mut app);
    let open = height(&app);
    assert!(open > folded * 2.0, "{open} <= {folded}");
    // 展开后点击「收起」恢复收起时的高度。
    app.preview.markdown.scroll_to(open);
    settle(&mut app);
    shoot(&mut app, "md-tall-open");
    let rect = link(&app);
    super::click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    settle(&mut app);
    assert_eq!(height(&app), folded);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 视口上方的图片加载完成后，视口顶边的内容位置不变。
#[test]
fn an_image_loading_above_keeps_the_view_still() {
    let dir = sample_folder("md-image-load");
    let png = winc_editor::paste::encode_png(40, 300, &[200; 40 * 300 * 4]).unwrap();
    std::fs::write(dir.join("tall.png"), png).unwrap();
    let paragraphs: String = (0..80).map(|i| format!("第 {i} 段\n\n")).collect();
    let path = dir.join("LIVE.md");
    std::fs::write(&path, format!("![图](tall.png)\n\n{paragraphs}")).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let image = app.preview.markdown.images.keys().next().cloned().unwrap();
    // 先把图片高度设为 1 像素，之后恢复实际高度。
    let set_height = |app: &mut App, h: u32| {
        if let Some(winc_typeset::ImageSlot::Ready { height, .. }) =
            app.preview.markdown.images.get_mut(&image)
        {
            *height = h;
        }
        app.preview.markdown.loaded.push(image.clone());
        app.preview.markdown.images_version += 1;
    };
    set_height(&mut app, 1);
    settle(&mut app);
    let top_of = |app: &App, i: usize| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        laid.tops[i] - app.preview.markdown.scroll()
    };
    app.preview
        .markdown
        .scroll_to(top_of(&app, 40) + app.preview.markdown.scroll());
    settle(&mut app);
    let before = top_of(&app, 40);
    // 上方的图片高度增加 300 后，第 40 块的位置不变。
    set_height(&mut app, 300);
    settle(&mut app);
    assert!(
        (top_of(&app, 40) - before).abs() < 1.0,
        "{} != {before}",
        top_of(&app, 40)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 收起、展开视口中的标题时，视口顶边的内容位置不变。
#[test]
fn folding_a_heading_keeps_the_view_still() {
    let sections: String = (0..12)
        .map(|i| format!("## 第 {i} 节\n\n{}\n\n", "正文。".repeat(80)))
        .collect();
    let (mut app, dir) = live_doc("md-fold-still", &sections);
    let top_of = |app: &App, i: usize| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        laid.tops[i] - app.preview.markdown.scroll()
    };
    // 第 3 节的正文位于视口顶边，第 4 节的标题位于视口中。
    app.preview
        .markdown
        .scroll_to(top_of(&app, 7) + app.preview.markdown.scroll() + 20.0);
    settle(&mut app);
    let before = top_of(&app, 7);
    app.toggle_heading_fold("第-4-节");
    settle(&mut app);
    assert!((top_of(&app, 7) - before).abs() < 1.0);
    app.toggle_heading_fold("第-4-节");
    settle(&mut app);
    assert!((top_of(&app, 7) - before).abs() < 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 指向不存在的文件或标题的链接标为失效，网址不检查。
#[test]
fn broken_links_are_marked() {
    use crate::app::preview::markdown::links::Broken;
    let text = "# 标题\n\n[好](short.rs) [坏](missing.md) [锚](#标题) [无](#没有) \
        [网](https://winc.si/x)\n";
    let (mut app, dir) = live_doc("md-broken-links", text);
    paint(&mut app);
    shoot(&mut app, "md-broken-links");
    let check = |app: &mut App, url: &str| app.check_markdown_link(url);
    assert_eq!(check(&mut app, "short.rs"), None);
    assert_eq!(check(&mut app, "missing.md"), Some(Broken::File));
    assert_eq!(check(&mut app, "#标题"), None);
    assert_eq!(check(&mut app, "#没有"), Some(Broken::Heading));
    assert_eq!(check(&mut app, "https://winc.si/x"), None);
    // 文件创建并处理磁盘变化后，链接不再标为失效。
    std::fs::write(dir.join("missing.md"), "").unwrap();
    app.preview.markdown.links.clear();
    assert_eq!(check(&mut app, "missing.md"), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 右键菜单「在新标签中打开图片」打开本地图片，包括包在链接中的图片。
#[test]
fn images_open_in_a_tab_from_the_menu() {
    use crate::app::input::context_menu::MenuCommand;
    let dir = sample_folder("md-image-open");
    let png = winc_editor::paste::encode_png(200, 120, &[90; 200 * 120 * 4]).unwrap();
    std::fs::write(dir.join("shot.png"), png).unwrap();
    let path = dir.join("LIVE.md");
    std::fs::write(&path, "[![图](shot.png)](https://winc.si)\n\n后文\n").unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    let markdown = app.editor.active().unwrap().id;
    app.new_file();
    app.activate_tab(app.editor.index_of(markdown).unwrap());
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let [(image, _)] = app.hits.markdown_pictures.clone()[..] else {
        panic!("画出了一张本地图片");
    };
    right_click(&mut app, (image.x + 20.0, image.y + 20.0));
    assert!(menu_commands(&app).contains(&(MenuCommand::OpenImage, true)));
    app.run_menu_command(MenuCommand::OpenImage);
    settle(&mut app);
    let opened = app.editor.active().and_then(|d| d.path.clone()).unwrap();
    assert!(
        opened.ends_with("md-image-open/shot.png"),
        "{}",
        opened.display()
    );
    assert_eq!(app.editor.tab_count(), 3);
    app.close_tab(app.editor.active.unwrap());
    let active = app.editor.active().unwrap();
    assert_eq!(active.id, markdown);
    assert_eq!(active.preview_mode(), PreviewMode::Preview);
    let _ = std::fs::remove_dir_all(&dir);
}

/// HTML 标签、文字和表格都保持排版；光标可通过渲染文字或原文选区进入同一区域。
#[test]
fn html_remains_rendered_with_a_mouse_or_source_caret() {
    use crate::app::preview::markdown::laid;
    for (html, tag) in [
        (
            "<div><p>Visible text</p><p>Second paragraph</p></div>",
            "<p>",
        ),
        ("> <div>Visible text</div>", "<div>"),
        ("<table><tr><td>Visible text</td></tr></table>", "<td>"),
        ("An <u>Visible text</u> example.", "<u>"),
    ] {
        let text = format!("Before\n\n{html}\n\nAfter\n");
        let (mut app, dir) = live_doc("md-rendered-html", &text);
        let shown = laid::full_text(&app).unwrap();
        let visible = shown[..shown.find("Visible text").unwrap()].chars().count();
        let target = point_of(&app, visible + 1);
        super::click(&mut app, target);
        settle(&mut app);
        assert_eq!(
            laid::full_text(&app).as_deref(),
            Some(shown.as_str()),
            "{html}"
        );
        assert!(app.live_caret_shown());

        let pos = text.find(tag).unwrap() + 1;
        app.select(pos, pos);
        app.start_live_editing();
        settle(&mut app);
        assert_eq!(
            laid::full_text(&app).as_deref(),
            Some(shown.as_str()),
            "{html}"
        );
        assert_eq!(doc_text(&app), text);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// HTML 图片块在光标进入和离开时持续显示图片，不展开源码或改变布局。
#[test]
fn html_image_blocks_keep_their_rendering_without_a_jump() {
    let dir = sample_folder("md-swap-slide");
    let png = winc_editor::paste::encode_png(200, 80, &[90; 200 * 80 * 4]).unwrap();
    std::fs::write(dir.join("logo.png"), png).unwrap();
    let path = dir.join("LIVE.md");
    let text =
        "前文\n\n<p align=\"center\">\n  <img src=\"logo.png\" alt=\"logo\" />\n</p>\n\n后文\n";
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let image_y = |app: &App| app.hits.markdown_pictures[0].0.y;
    let rendered = image_y(&app);

    let height = app.preview.markdown.height;
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(!shown.contains("<img"));
    // 图片点击和属性内部光标均沿用渲染排版，不再附加 HTML 代码框。
    let image = app.hits.markdown_pictures[0].0;
    app.click_markdown(image.x + 10.0, image.y + 10.0);
    app.on_mouse_up(MouseButton::Left);
    app.start_live_editing();
    settle(&mut app);
    assert_eq!(image_y(&app), rendered);
    assert_eq!(app.preview.markdown.height, height);
    for needle in ["logo.png", "align=", "后文"] {
        put_caret(&mut app, needle, true);
        app.start_live_editing();
        settle(&mut app);
        assert_eq!(image_y(&app), rendered);
        assert_eq!(app.preview.markdown.height, height);
        assert_eq!(
            crate::app::preview::markdown::laid::full_text(&app).unwrap(),
            shown
        );
    }
    assert_eq!(doc_text(&app), text);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 指向收起的一节中标题的链接不标为失效，跳转时展开该节。
#[test]
fn links_into_folded_sections_unfold_them() {
    let text = "# 总\n\n见[子](#子)\n\n## 节\n\n### 子\n\n内容\n\n## 后\n\n尾\n";
    let (mut app, dir) = live_doc("md-fold-anchor", text);
    app.toggle_heading_fold("节");
    settle(&mut app);
    assert!(crate::app::preview::markdown::laid::anchor_box(&app, "子").is_none());
    assert_eq!(app.check_markdown_link("#子"), None);
    app.jump_to_anchor("子");
    settle(&mut app);
    let id = app.editor.active().unwrap().id;
    assert!(!app.preview.markdown.folds.contains_key(&id));
    assert!(crate::app::preview::markdown::laid::anchor_box(&app, "子").is_some());
    // 在标题列表中点收起的一节里的标题同样展开。
    app.config.markdown_toc = Some(true);
    app.toggle_heading_fold("节");
    settle(&mut app);
    assert_eq!(app.hits.markdown_toc_blocks.len(), 4);
    app.press_toc(crate::app::preview::markdown::TocTarget::Heading(2));
    settle(&mut app);
    assert!(!app.preview.markdown.folds.contains_key(&id));
    assert!(crate::app::preview::markdown::laid::anchor_box(&app, "子").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 源代码与预览保留右键选区，六种格式都从悬停子菜单执行；已有格式勾选，修改可撤销。
#[test]
fn markdown_format_submenus_edit_the_selected_text() {
    let text = "前文\n\n这是一段要强调的文字。\n";
    for preview in [false, true] {
        let (mut app, dir) = if preview {
            live_doc("md-format-menu-live", text)
        } else {
            source_doc("md-format-menu-source", text)
        };
        for (action, formatted) in [
            (Action::MarkdownBold, "**强调**"),
            (Action::MarkdownItalic, "*强调*"),
            (Action::MarkdownStrikethrough, "~~强调~~"),
            (Action::MarkdownHighlight, "==强调=="),
            (Action::MarkdownCode, "`强调`"),
            (Action::MarkdownLink, "[强调](https://winc.si)"),
        ] {
            app.clipboard.copied = Some("https://winc.si".into());
            select_for_format(&mut app, "强调");
            open_format_menu(&mut app, preview);
            assert_eq!(
                menu_commands(&app)
                    .iter()
                    .filter(|(c, enabled)| {
                        matches!(c, MenuCommand::MarkdownFormat(_)) && *enabled
                    })
                    .count(),
                11
            );
            click_format(&mut app, action);
            assert_eq!(
                doc_text(&app),
                text.replace("强调", formatted),
                "{action:?}"
            );
            select_for_format(&mut app, "强调");
            open_format_menu(&mut app, preview);
            assert!(
                app.menu_checked(MenuCommand::MarkdownFormat(action)),
                "{action:?}"
            );
            app.overlays.context_menu = None;
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), text, "一次撤销 {action:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 块格式从真实子菜单执行，跨行内容保持完整，一次撤销恢复。
#[test]
fn markdown_format_submenus_apply_block_formats_to_selected_lines() {
    let text = "前文\n\n第一行\n第二行\n";
    for (action, formatted) in [
        (Action::MarkdownCodeBlock, "```\n第一行\n第二行\n```"),
        (Action::MarkdownQuote, "> 第一行\n> 第二行"),
        (Action::MarkdownOrderedList, "1. 第一行\n2. 第二行"),
        (Action::MarkdownBulletList, "- 第一行\n- 第二行"),
        (Action::MarkdownTaskList, "- [ ] 第一行\n- [ ] 第二行"),
    ] {
        let (mut app, dir) = live_doc("md-format-block-menu", text);
        select_for_format(&mut app, "第一行\n第二行");
        open_format_menu(&mut app, true);
        click_format(&mut app, action);
        assert_eq!(
            doc_text(&app),
            text.replace("第一行\n第二行", formatted),
            "{action:?}"
        );
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), text, "一次撤销 {action:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 插入命令支持源码和预览空行，目录与分隔线隔开段落，并保留一次撤销。
#[test]
fn markdown_insert_commands_keep_standalone_blocks_and_task_prefixes() {
    for preview in [false, true] {
        for (action, text, expected) in [
            (Action::MarkdownTaskList, "", "- [ ] "),
            (Action::MarkdownTaskList, "    ", "    - [ ] "),
            (Action::MarkdownTaskList, "测试文本", "- [ ] 测试文本"),
            (Action::MarkdownContents, "", "[toc]\n\n"),
            (Action::MarkdownDivider, "正文\n", "正文\n\n---\n\n"),
            (Action::MarkdownDivider, "正文", "正文\n\n---\n\n"),
        ] {
            let (mut app, dir) = if preview {
                live_doc("md-insert-commands-live", text)
            } else {
                source_doc("md-insert-commands-source", text)
            };
            let end = text.chars().count();
            app.select(end, end);
            if preview {
                app.start_live_editing();
            }
            settle(&mut app);
            assert!(app.run_action(action), "{action:?}");
            settle(&mut app);
            assert_eq!(doc_text(&app), expected, "{action:?}, preview={preview}");
            if action == Action::MarkdownDivider {
                let parsed = winc_preview::markdown::parse(&doc_text(&app));
                assert!(
                    parsed
                        .blocks
                        .iter()
                        .any(|block| matches!(block, winc_preview::markdown::Block::Rule(_)))
                );
            }
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), text, "一次撤销 {action:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// 关闭写作快捷键只影响键盘，不影响右键菜单；重复选择粗体可取消标记。
#[test]
fn markdown_format_menu_works_with_writing_shortcuts_disabled() {
    let (mut app, dir) = source_doc("md-format-menu-no-keys", "要强调的文字\n");
    app.config.markdown_shortcuts = Some(false);
    assert!(!app.action_available(Action::MarkdownBold));
    select_for_format(&mut app, "强调");
    open_format_menu(&mut app, false);
    click_format(&mut app, Action::MarkdownBold);
    assert_eq!(doc_text(&app), "要**强调**的文字\n");
    select_for_format(&mut app, "强调");
    open_format_menu(&mut app, false);
    click_format(&mut app, Action::MarkdownBold);
    assert_eq!(doc_text(&app), "要强调的文字\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 源代码和分栏左侧都可显式修改围栏块内的原文，不受右侧预览解析状态影响。
#[test]
fn markdown_format_menu_edits_fenced_source_in_both_source_views() {
    for mode in [PreviewMode::Source, PreviewMode::Split] {
        let (mut app, dir) = source_doc("md-format-menu-fenced-source", "```rust\ncode\n```\n");
        app.set_preview_mode(mode);
        select_for_format(&mut app, "code");
        open_format_menu(&mut app, false);
        click_format(&mut app, Action::MarkdownBold);
        assert_eq!(doc_text(&app), "```rust\n**code**\n```\n");
        app.run(winc_editor::Command::Undo);
        assert_eq!(doc_text(&app), "```rust\ncode\n```\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 只读、分栏阅读侧和原始代码块不能通过菜单误改文档；跨行选区仅启用块格式。
#[test]
fn markdown_format_menu_disables_unsupported_editing_contexts() {
    let text = "前文\n\n要强调的文字\n下一行\n";
    let assert_disabled = |app: &mut App| {
        let formats: Vec<_> = menu_commands(app)
            .into_iter()
            .filter(|(c, _)| matches!(c, MenuCommand::MarkdownFormat(_)))
            .collect();
        assert_eq!(formats.len(), 11);
        assert!(formats.iter().all(|(_, enabled)| !enabled));
        let before = doc_text(app);
        app.run_menu_command(MenuCommand::MarkdownFormat(Action::MarkdownBold));
        assert_eq!(doc_text(app), before);
    };
    for preview in [false, true] {
        let (mut app, dir) = if preview {
            live_doc("md-format-menu-readonly-live", text)
        } else {
            source_doc("md-format-menu-readonly-source", text)
        };
        select_for_format(&mut app, "强调");
        app.editor.active_mut().unwrap().set_locked(true);
        settle(&mut app);
        open_format_menu(&mut app, preview);
        assert_disabled(&mut app);
        app.editor.active_mut().unwrap().set_locked(false);
        select_for_format(&mut app, "强调的文字\n下一行");
        open_format_menu(&mut app, preview);
        for (command, enabled) in menu_commands(&app) {
            if let MenuCommand::MarkdownFormat(action) = command {
                let block = matches!(
                    action,
                    Action::MarkdownCodeBlock
                        | Action::MarkdownQuote
                        | Action::MarkdownOrderedList
                        | Action::MarkdownBulletList
                        | Action::MarkdownTaskList
                );
                assert_eq!(enabled, block, "{action:?}");
            }
        }
        let before = doc_text(&app);
        app.run_menu_command(MenuCommand::MarkdownFormat(Action::MarkdownBold));
        assert_eq!(doc_text(&app), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
    let (mut app, dir) = source_doc("md-format-menu-split", text);
    app.set_preview_mode(PreviewMode::Split);
    select_for_format(&mut app, "强调");
    open_format_menu(&mut app, true);
    assert_disabled(&mut app);
    let _ = std::fs::remove_dir_all(&dir);

    let (mut app, dir) = live_doc("md-format-menu-code", "```rust\ncode\n```\n");
    select_for_format(&mut app, "code");
    open_format_menu(&mut app, true);
    assert_disabled(&mut app);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 预览中的链接已被选中时右键仍可格式化；非 Markdown 文档不出现格式子菜单。
#[test]
fn selected_markdown_links_use_the_format_context_menu() {
    let text = "前文\n\n[强调](https://winc.si)\n";
    let (mut app, dir) = live_doc("md-format-menu-selected-link", text);
    // 不进入实时编辑，保留排版后的链接命中区域。
    select(&mut app, "强调");
    paint(&mut app);
    assert!(!app.hits.markdown_links.is_empty());
    open_format_menu(&mut app, true);
    click_format(&mut app, Action::MarkdownBold);
    assert_eq!(doc_text(&app), "前文\n\n[**强调**](https://winc.si)\n");
    app.run(winc_editor::Command::Undo);
    assert_eq!(doc_text(&app), text);
    app.open_path(&dir.join("short.rs"));
    paint(&mut app);
    let at = (app.layout.text.x + 20.0, app.layout.text.y + 10.0);
    right_click(&mut app, at);
    assert!(
        menu_commands(&app)
            .iter()
            .all(|(c, _)| !matches!(c, MenuCommand::MarkdownFormat(_)))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 在上方、下方插入行：源码和可编辑预览的正文都开出新行，光标移过去。
/// 表格、任务项和围栏中的快捷键分派由对应的按键测试覆盖。
#[test]
fn inserting_lines_works_in_the_source_and_preview_text() {
    let (mut app, dir) = source_doc("md-open-line", "甲乙\n丙\n");
    put_caret(&mut app, "甲", true);
    assert!(app.run_action(Action::InsertLineBelow));
    assert!(app.run_action(Action::InsertLineAbove));
    assert_eq!(marked(&app), "甲乙\n|\n\n丙\n");
    let _ = std::fs::remove_dir_all(&dir);

    let (mut app, dir) = live_doc("md-open-line-live", "甲乙\n");
    put_caret(&mut app, "甲", true);
    app.start_live_editing();
    assert!(app.run_action(Action::InsertLineBelow));
    assert!(app.run_action(Action::InsertLineAbove));
    assert_eq!(marked(&app), "甲乙\n|\n\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn slash_menu_numbers_select_every_heading_level() {
    use crate::app::preview::markdown::slash::{QUICK_COUNT, Slash};
    use crate::app::preview::markdown::suggest::Hit;
    use winit::keyboard::{Key, NamedKey};

    let (mut app, dir) = source_doc("md-slash-heading", "");
    app.track_suggest();
    app.run(winc_editor::Command::Insert("/".into()));
    app.track_suggest();
    let hits = &app.preview.markdown.suggest.hits;
    assert!(hits[..QUICK_COUNT].iter().all(|hit| match hit {
        Hit::Command(command) => command.is_quick(),
        _ => false,
    }));
    assert!(hits[..QUICK_COUNT].contains(&Hit::Command(Slash::Heading(6))));

    app.run(winc_editor::Command::Insert("6".into()));
    app.track_suggest();
    paint(&mut app);
    assert_eq!(
        app.preview.markdown.suggest.hits.first(),
        Some(&Hit::Command(Slash::Heading(6)))
    );
    assert!(app.suggest_key(&Key::Named(NamedKey::Enter)));
    assert_eq!(marked(&app), "###### |");
    let _ = std::fs::remove_dir_all(&dir);
}
