//! 可编辑的 Markdown 预览中，隐藏行内标记和标题前缀处的输入、复制。

use winit::event::Ime;
use winit::keyboard::{Key, NamedKey};

use super::*;
use crate::app::input::keyboard::EditorKey;
use crate::keymap::{KeyCode, Mods, Stroke};

fn press(app: &mut App, name: NamedKey, text: Option<&str>) {
    app.on_key_editor(
        &EditorKey {
            key: &Key::Named(name),
            text,
            repeat: false,
        },
        false,
    );
}

fn shortcut(app: &mut App, key: char) {
    assert!(app.on_shortcut(Stroke {
        key: KeyCode::Char(key),
        mods: Mods::from_winit(command_modifiers()),
    }));
}

#[test]
fn heading_shortcuts_insert_their_markers_on_an_empty_preview_line() {
    use_vscode_keys();
    let (mut app, dir) = live_doc("md-empty-heading-shortcut", "前文\r\n\r\n");
    put_caret(&mut app, "\r\n\r\n", true);
    let before = with_caret(&app);
    for level in 1_u8..=6 {
        shortcut(&mut app, char::from(b'0' + level));
        let marker = "#".repeat(usize::from(level));
        assert_eq!(with_caret(&app), format!("前文\r\n\r\n{marker} |"));
        settle(&mut app);
        let parsed = app.preview.markdown.parsed.as_ref().unwrap();
        assert!(parsed.blocks.iter().any(
            |block| matches!(block, winc_preview::markdown::Block::Heading(n, _) if *n == level)
        ));
        app.run(Command::Undo);
        assert_eq!(with_caret(&app), before);
        settle(&mut app);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn typing_list_markers_keeps_indent_visible_until_pressing_space() {
    use winc_preview::markdown::Block;

    for (indent, marker, start) in [
        ("   ", "-", None),
        (" ", "*", None),
        ("  ", "+", None),
        ("  ", "1.", Some(1)),
        ("   ", "23)", Some(23)),
    ] {
        let (mut app, dir) = live_doc("md-preview-list-indentation", indent);
        app.select(indent.len(), indent.len());
        for c in marker.chars() {
            let text = c.to_string();
            app.on_key_editor(
                &EditorKey {
                    key: &Key::Character(text.as_str().into()),
                    text: Some(&text),
                    repeat: false,
                },
                false,
            );
        }
        let before = format!("{indent}{marker}|");
        assert_eq!(with_caret(&app), before);
        settle(&mut app);
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        assert!(shown.starts_with(&format!("{indent}{marker}")), "{shown:?}");
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let left = laid.caret_point(0).unwrap().0;
        let marker_x = laid.caret_point(indent.len()).unwrap().0;
        let caret_x = laid.caret_point(indent.len() + marker.len()).unwrap().0;
        assert!(left < marker_x && marker_x < caret_x);

        press(&mut app, NamedKey::Space, Some(" "));
        assert_eq!(with_caret(&app), format!("{marker} |"));
        settle(&mut app);
        let parsed = app.preview.markdown.parsed.as_ref().unwrap();
        assert!(parsed.blocks.iter().any(
            |block| matches!(block, Block::List(first, items) if *first == start && !items[0].bare)
        ));
        app.run(Command::Undo);
        assert_eq!(with_caret(&app), before);
        app.run(Command::Redo);
        assert_eq!(with_caret(&app), format!("{marker} |"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn completing_an_indented_list_marker_checks_the_surrounding_markdown() {
    for (source, at, input, expected) in [
        ("  ", 2, "1. ", "1. |"),
        ("  - ", 3, " ", "- |"),
        ("  1。", 4, " ", "1. |"),
        (
            "前文\r\n\r\n  \r\n## 标题",
            8,
            "- ",
            "前文\r\n\r\n- |\r\n\r\n## 标题",
        ),
        ("- parent\n  -", 12, " ", "- parent\n  - |"),
        ("- parent\n\n  ", 12, "1. ", "- parent\n\n  1. |"),
        ("标题\n  -", 6, " ", "标题\n  - |"),
        ("    -", 5, " ", "    - |"),
        ("```\n  \n```", 6, "- ", "```\n  - |\n```"),
    ] {
        let (mut app, dir) = live_doc("md-preview-list-context", source);
        app.select(at, at);
        if input == " " {
            press(&mut app, NamedKey::Space, Some(input));
        } else {
            app.on_ime(Ime::Commit(input.to_owned()));
        }
        assert_eq!(with_caret(&app), expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn right_edge(app: &App, offset: usize) -> (f32, f32) {
    let (x, y) = point_of(app, offset - 1);
    (x + 4.0, y)
}

#[test]
fn clicking_the_end_of_inline_format_puts_enter_and_space_outside_it() {
    let word = "萨达是来看待";
    for (source, key, added) in [
        (format!("=={word}=="), NamedKey::Enter, "\n"),
        (format!("**{word}**"), NamedKey::Space, " "),
        (format!("***=={word}==***"), NamedKey::Enter, "\n"),
        (format!("开头\r\n\r\n=={word}=="), NamedKey::Enter, "\r\n"),
    ] {
        let (mut app, dir) = live_doc("md-type-at-format-end", &source);
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let end = shown.find(word).unwrap() + word.len();
        let point = right_edge(&app, shown[..end].chars().count());
        click(&mut app, point);
        let before = with_caret(&app);
        let original_y = caret_screen_y(&app);
        assert!(before.contains(&format!("{word}|")), "{before}");
        press(&mut app, key, (key == NamedKey::Space).then_some(" "));
        assert_eq!(with_caret(&app), format!("{source}{added}|"));
        if key == NamedKey::Enter {
            settle(&mut app);
            assert!(caret_screen_y(&app) > original_y);
        }
        app.run(Command::Undo);
        assert_eq!(with_caret(&app), before);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn enter_after_inline_format_continues_a_list_or_splits_a_paragraph() {
    for (source, expected) in [
        ("- **项目**\n- 下一项", "- **项目**\n- |\n- 下一项"),
        ("==项目==后续", "==项目==\n\n|后续"),
        ("==项目==\r\n后续", "==项目==\r\n\r\n|后续"),
    ] {
        let (mut app, dir) = live_doc("md-enter-after-format", source);
        put_caret(&mut app, "项目", true);
        press(&mut app, NamedKey::Enter, None);
        assert_eq!(with_caret(&app), expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn enter_at_the_visible_end_of_a_link_preserves_the_target_and_continues_the_list() {
    for (source, label, expected) in [
        (
            "- [https://baidu.com](https://baidu.com)",
            "https://baidu.com",
            "- [https://baidu.com](https://baidu.com)\n- |",
        ),
        (
            "1. [**文档**](<https://example.org/a(b)> \"参阅\")\r\n2. 下一项",
            "文档",
            "1. [**文档**](<https://example.org/a(b)> \"参阅\")\r\n2. |\r\n3. 下一项",
        ),
    ] {
        let (mut app, dir) = live_doc("md-enter-link-end", source);
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let end = shown.find(label).unwrap() + label.len();
        let point = right_edge(&app, shown[..end].chars().count());
        click(&mut app, point);
        let before = with_caret(&app);
        assert!(before.contains(&format!("{label}|")), "{before}");
        press(&mut app, NamedKey::Enter, None);
        assert_eq!(with_caret(&app), expected);
        app.run(Command::Undo);
        assert_eq!(with_caret(&app), before);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn enter_before_or_inside_a_heading_prefix_preserves_the_heading() {
    let source = "\n\n##  **测试标题**\n";
    let (mut app, dir) = live_doc("md-enter-heading-prefix", source);
    for at in [2, 3, 4, 5, 6, 7, 8] {
        app.select(at, at);
        press(&mut app, NamedKey::Enter, None);
        assert_eq!(doc_text(&app), format!("\n{source}"), "at {at}");
        assert_eq!(app.editor.active().unwrap().selection.head, at + 1);
        app.run(Command::Undo);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().selection.head, at);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn typing_before_a_heading_keeps_a_blank_line_and_undoes_it_with_the_text() {
    for (source, at, expected) in [
        ("\n## 测试标题", 0, "测试|\n\n## 测试标题"),
        ("\n测试标题\n====", 0, "测试|\n\n测试标题\n===="),
        (
            "前文\r\n\r\n  \r\n## 测试标题",
            7,
            "前文\r\n\r\n 测试| \r\n\r\n## 测试标题",
        ),
    ] {
        let (mut app, dir) = live_doc("md-type-before-heading", source);
        app.select(at, at);
        app.on_ime(Ime::Commit("测试".to_owned()));
        assert_eq!(with_caret(&app), expected);
        app.run(Command::Undo);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().selection.head, at);
        app.run(Command::Redo);
        assert_eq!(with_caret(&app), expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn typing_and_pasting_before_a_heading_adds_only_one_separator() {
    let (mut app, dir) = live_doc("md-paste-before-heading", "\n## 测试标题");
    let key = Key::Character("测".into());
    app.on_key_editor(
        &EditorKey {
            key: &key,
            text: Some("测"),
            repeat: false,
        },
        false,
    );
    assert_eq!(with_caret(&app), "测|\n\n## 测试标题");
    app.on_ime(Ime::Commit("试".to_owned()));
    assert_eq!(with_caret(&app), "测试|\n\n## 测试标题");
    app.run(Command::Undo);
    app.run(Command::Undo);
    app.clipboard.copied = Some("粘贴".to_owned());
    shortcut(&mut app, 'v');
    assert_eq!(with_caret(&app), "粘贴|\n\n## 测试标题");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn backspace_on_the_last_character_above_a_heading_keeps_its_position() {
    use crate::app::preview::markdown::laid::anchor_box;

    for (paragraph, ending) in [("测", "\n"), ("测", "\r\n"), ("==测==", "\n")] {
        let source = format!("{paragraph}{ending}{ending}## 标题");
        let (mut app, dir) = live_doc("md-clear-paragraph-before-heading", &source);
        put_caret(&mut app, "测", true);
        let old = with_caret(&app);
        let bounds = anchor_box(&app, "标题").unwrap();
        press(&mut app, NamedKey::Backspace, None);
        settle(&mut app);
        let expected = format!("|{ending}## 标题");
        assert_eq!(with_caret(&app), expected);
        assert_eq!(anchor_box(&app, "标题"), Some(bounds));
        app.run(Command::Undo);
        assert_eq!(with_caret(&app), old);
        app.run(Command::Redo);
        assert_eq!(with_caret(&app), expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn backspace_collapses_one_separator_only_for_an_emptied_standalone_paragraph() {
    for (source, expected) in [
        ("测\n\n\n## 标题", "|\n\n## 标题"),
        ("甲测\n\n## 标题", "甲|\n\n## 标题"),
        ("前文\n测\n\n## 标题", "前文\n|\n\n## 标题"),
        ("测\n\n正文", "|\n正文"),
    ] {
        let (mut app, dir) = live_doc("md-clear-with-existing-separators", source);
        put_caret(&mut app, "测", true);
        press(&mut app, NamedKey::Backspace, None);
        assert_eq!(with_caret(&app), expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn typing_keeps_existing_heading_separators_and_ignores_titles_inside_code() {
    for (source, at, expected) in [
        ("\n\n## 标题", 0, "正文|\n\n## 标题"),
        (
            "```md\n\n## 字面文字\n```",
            6,
            "```md\n正文|\n## 字面文字\n```",
        ),
    ] {
        let (mut app, dir) = live_doc("md-type-near-heading-marker", source);
        app.select(at, at);
        app.on_ime(Ime::Commit("正文".to_owned()));
        assert_eq!(with_caret(&app), expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn preview_shortcut_and_menu_copy_visible_text_and_restore_inline_formats() {
    use crate::app::input::context_menu::MenuCommand;

    let word = "萨达是来看待";
    for (format, start, end, reverse, menu, expected) in [
        ("==", 0, 6, false, false, "==萨达是来看待=="),
        ("==**", 0, 6, true, true, "==**萨达是来看待**=="),
        ("==", 1, 4, false, false, "==达是来=="),
    ] {
        let close = format.chars().rev().collect::<String>();
        let source = format!("{format}{word}{close}\n\n后文");
        let (mut app, dir) = live_doc("md-drag-copy-format", &source);
        let a = point_of(&app, start);
        let b = right_edge(&app, end);
        let (a, b) = if reverse { (b, a) } else { (a, b) };
        app.on_mouse_move(a.0, a.1);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_move(b.0, b.1);
        app.on_mouse_up(MouseButton::Left);
        if menu {
            right_click(&mut app, b);
            app.run_menu_command(MenuCommand::Copy);
        } else {
            shortcut(&mut app, 'c');
        }
        let visible: String = word.chars().skip(start).take(end - start).collect();
        assert_eq!(app.clipboard.copied.as_deref(), Some(visible.as_str()));
        assert!(
            app.clipboard
                .copied_html
                .as_deref()
                .unwrap()
                .contains("<mark>")
        );
        put_caret(&mut app, "后文", true);
        shortcut(&mut app, 'v');
        assert_eq!(doc_text(&app), format!("{source}{expected}"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
