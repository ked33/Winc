//! 可编辑与只读 Markdown 预览中复制渲染后的纯文本。

use super::*;
use crate::keymap::{Action, KeyCode, Mods, Stroke};

fn right_edge(app: &App, end: usize) -> (f32, f32) {
    let (x, y) = point_of(app, end - 1);
    (x + 4.0, y)
}

/// 在可编辑预览上从排版结果的第 `from` 个字符拖选到第 `to` 个字符之前。
fn drag_text(app: &mut App, from: usize, to: usize) {
    let start = point_of(app, from);
    let end = right_edge(app, to);
    app.on_mouse_move(start.0, start.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(end.0, end.1);
    app.on_mouse_up(MouseButton::Left);
}

#[test]
fn copy_plain_ignores_inline_markup_around_and_inside_the_selection() {
    let word = "萨达是来看待";
    let (mut app, dir) = live_doc("md-copy-plain-inline", &format!("==**{word}**==\n\n后文"));
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let start = shown[..shown.find(word).unwrap()].chars().count();
    drag_text(&mut app, start, start + word.chars().count());
    assert!(app.run_action(Action::MarkdownCopyPlain));
    assert_eq!(app.clipboard.copied.as_deref(), Some(word));
    let _ = std::fs::remove_dir_all(dir);

    // 选区只覆盖嵌套高亮中的一个字：内外两层标记都不进入剪贴板。
    let source = "**甲==乙==丙**\n\n后文";
    let (mut app, dir) = live_doc("md-copy-plain-partial", source);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let start = shown[..shown.find('乙').unwrap()].chars().count();
    drag_text(&mut app, start, start + 1);
    assert!(app.run_action(Action::MarkdownCopyPlain));
    assert_eq!(app.clipboard.copied.as_deref(), Some("乙"));
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn copy_plain_takes_only_visible_text_from_a_whole_document_selection() {
    let source = "# 标题 **粗体**\n\n正文 ==高亮== 和 `code` 与 [链接](https://winc.si)。\n\n- 项目一\n- 项目二\n\n| 列一 | 列二 |\n|---|---|\n| **甲** | 乙 |\n\n```rust\nlet x = 1;\n```\n";
    let (mut app, dir) = live_doc("md-copy-plain-document", source);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    app.select(0, doc_text(&app).chars().count());
    assert!(app.action_available(Action::MarkdownCopyPlain));
    assert!(app.run_action(Action::MarkdownCopyPlain));
    let copied = app.clipboard.copied.clone().unwrap();
    assert_eq!(copied, shown.trim_end_matches('\n'));
    for markup in ["**", "==", "](", "```", "| ---", "- 项目"] {
        assert!(!copied.contains(markup), "{markup:?} in {copied:?}");
    }
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn copy_plain_needs_a_selection_and_leaves_the_clipboard_alone_otherwise() {
    let (mut app, dir) = live_doc("md-copy-plain-empty", "**粗体** 后文\n");
    put_caret(&mut app, "粗", true);
    app.clipboard.copied = Some("保留".to_owned());
    assert!(!app.run_action(Action::MarkdownCopyPlain));
    assert_eq!(app.clipboard.copied.as_deref(), Some("保留"));

    app.select(0, doc_text(&app).chars().count());
    assert!(app.action_available(Action::MarkdownCopyPlain));
    app.set_preview_mode(PreviewMode::Source);
    settle(&mut app);
    assert!(!app.action_available(Action::MarkdownCopyPlain));
    app.clipboard.copied = Some("保留".to_owned());
    assert!(!app.run_action(Action::MarkdownCopyPlain));
    assert_eq!(app.clipboard.copied.as_deref(), Some("保留"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn copy_plain_copies_the_rendered_selection_from_a_split_preview() {
    let (mut app, dir) = live_doc("md-copy-plain-split", "==**强调**== 后文\n");
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    app.preview.markdown.focused = true;
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let start = shown[..shown.find("强调").unwrap()].chars().count();
    app.preview.markdown.selection = Some((start, start + 2));
    assert!(app.action_available(Action::MarkdownCopyPlain));
    assert!(app.run_action(Action::MarkdownCopyPlain));
    assert_eq!(app.clipboard.copied.as_deref(), Some("强调"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn copying_a_table_cell_stops_at_the_selection_in_both_previews() {
    let source = "| 项目 | 内容 |\n|---|---|\n| **版本号** | 说明 |\n| 末行 | 结束 |";
    let (mut app, dir) = live_doc("md-copy-table-cell", source);
    for split in [false, true] {
        let text = if split {
            app.set_preview_mode(PreviewMode::Split);
            settle(&mut app);
            app.preview.markdown.focused = true;
            crate::app::preview::markdown::laid::full_text(&app).unwrap()
        } else {
            source.to_owned()
        };
        for word in ["项目", "版本", "结束"] {
            let start = text[..text.find(word).unwrap()].chars().count();
            let end = start + word.chars().count();
            if split {
                app.preview.markdown.selection = Some((end, start));
            } else {
                app.select(end, start);
            }
            assert!(app.on_shortcut(Stroke {
                key: KeyCode::Char('c'),
                mods: Mods::from_winit(command_modifiers()),
            }));
            assert_eq!(app.clipboard.copied.as_deref(), Some(word));
            assert!(app.clipboard.copied_markdown.is_none());
            if word == "版本" {
                assert_eq!(
                    app.clipboard.copied_html.as_deref(),
                    Some("<strong>版本</strong>")
                );
            }
            assert!(app.run_action(Action::MarkdownCopyPlain));
            assert_eq!(app.clipboard.copied.as_deref(), Some(word));
        }
    }
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn default_copy_shortcut_falls_back_to_the_editor_copy_in_markdown_source() {
    let source = "**粗体** `code`\n";
    let (mut app, dir) = live_doc("md-copy-plain-source", source);
    app.set_preview_mode(PreviewMode::Source);
    settle(&mut app);
    app.select(0, doc_text(&app).chars().count());
    let stroke = Stroke {
        key: KeyCode::Char('c'),
        mods: Mods::from_winit(command_modifiers()),
    };
    assert!(app.on_shortcut(stroke));
    assert_eq!(app.clipboard.copied.as_deref(), Some(source));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn preview_copy_restores_a_heading_from_source_or_html_and_can_paste_plain() {
    let title = "项目计划🙂";
    let source = format!("### {title}\n\n结尾");
    for (case, html_only, plain) in [
        ("source", false, false),
        ("html", true, false),
        ("plain", false, true),
    ] {
        let (mut app, dir) = live_doc(&format!("md-heading-{case}"), &source);
        // 只选择可见标题，不包括前缀；反向选择和正向选择应一致。
        app.select(4 + title.chars().count(), 4);
        assert!(app.on_shortcut(Stroke {
            key: KeyCode::Char('c'),
            mods: Mods::from_winit(command_modifiers()),
        }));
        assert_eq!(app.clipboard.copied.as_deref(), Some(title));
        assert_eq!(
            app.clipboard.copied_html.as_deref(),
            Some("<h3>项目计划🙂</h3>")
        );
        assert_eq!(
            app.clipboard.copied_markdown,
            Some((format!("### {title}"), true))
        );
        if html_only {
            app.clipboard.copied_markdown = None;
        }
        put_caret(&mut app, "结尾", true);
        if plain {
            app.paste_plain();
            assert_eq!(doc_text(&app), format!("{source}{title}"));
        } else {
            app.paste();
            assert_eq!(doc_text(&app), format!("{source}\n\n### {title}"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn partial_heading_in_both_previews_does_not_copy_the_rest_of_the_line() {
    let (mut app, dir) = live_doc("md-copy-heading-part", "### 项目**计划**与进度\n\n后文");
    for split in [false, true] {
        if split {
            app.set_preview_mode(PreviewMode::Split);
            settle(&mut app);
            app.preview.markdown.focused = true;
            let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
            let start = shown[..shown.find("计划").unwrap()].chars().count();
            app.preview.markdown.selection = Some((start, start + 2));
        } else {
            app.select(8, 10);
        }
        assert!(app.run_action(Action::Copy));
        assert_eq!(app.clipboard.copied.as_deref(), Some("计划"));
        let html = app.clipboard.copied_html.as_deref().unwrap();
        assert!(html.contains("<strong>计划</strong>"));
        assert!(!html.contains("<h3>") && !html.contains("进度"));
        assert!(app.clipboard.copied_markdown.is_none());
        assert!(app.run_action(Action::MarkdownCopyPlain));
        assert_eq!(app.clipboard.copied.as_deref(), Some("计划"));
        assert!(app.clipboard.copied_html.is_none());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn preview_copy_does_not_inject_markdown_into_code_or_leave_stale_formats() {
    let source = "### 标题\n\n```txt\n原文\n```";
    let (mut app, dir) = live_doc("md-copy-into-code", source);
    app.select(0, 6);
    assert!(app.run_action(Action::Copy));
    assert!(app.clipboard.copied_markdown.is_some());
    put_caret(&mut app, "原文", true);
    app.paste();
    assert_eq!(doc_text(&app), source.replace("原文", "原文标题"));
    app.set_clipboard("标题".to_owned(), false);
    assert!(app.clipboard.copied_markdown.is_none());
    assert!(app.clipboard.copied_html.is_none());
    let _ = std::fs::remove_dir_all(dir);
}
