//! 分隔线按结构块选中和删除，回车进入下方空段，不误认 Setext 标题或代码。

use super::*;
use crate::theme::colors::ColorKey;
use winit::keyboard::{Key, NamedKey};

fn enter(app: &mut App) {
    if !app.markdown_key(&Key::Named(NamedKey::Enter), false) {
        app.run(winc_editor::Command::Newline);
    }
    settle(app);
}

/// 分隔线显式命中区域的屏幕坐标及原文字节位置；源码文本不满足这个可视结构。
fn rendered_rule(app: &App) -> Option<(Rect, usize)> {
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref()?;
    let origin = md.area.y + laid.pad - md.scroll();
    for (i, (entry, &top)) in laid.blocks.iter().zip(&laid.tops).enumerate() {
        for item in &entry.block.items {
            let winc_typeset::Item::Spot {
                rect,
                at: (_, source),
            } = item
            else {
                continue;
            };
            if entry.block.items.iter().any(|item| {
                matches!(item,
                    winc_typeset::Item::Fill { rect: line, .. }
                        if line.w == rect.w && line.h < rect.h
                )
            }) {
                return Some((
                    Rect::new(laid.left + rect.x, origin + top + rect.y, rect.w, rect.h),
                    laid.ranges[i].start + *source as usize,
                ));
            }
        }
    }
    None
}

/// 无文字分隔线的隐藏标记起点、行尾都必须有同一行内的光标落点。
fn assert_rule_caret(app: &App, hit: Rect, source: usize) {
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref().unwrap();
    let (_, y, h) = laid
        .caret_point(source)
        .expect("分隔线隐藏标记必须有光标位置");
    let y = md.area.y + y - md.scroll();
    assert!(
        y >= hit.y - 0.5 && y + h <= hit.bottom() + 0.5,
        "光标应在分隔线命中区域内，不能退到相邻段落"
    );
}

fn assert_rule_selected(app: &App, start: usize, rule: &str) {
    let expected = start..start + rule.len();
    assert_eq!(app.selected_markdown_rule(), Some(expected.clone()));
    let doc = app.editor.active().unwrap();
    let rope = doc.text().rope().unwrap();
    assert_eq!(rope.char_to_byte(doc.selection.anchor), expected.start);
    assert_eq!(rope.char_to_byte(doc.selection.head), expected.end);
    assert_eq!(app.live_caret_source(), Some(expected.end));
    assert!(app.ime.cursor.is_none(), "结构选中时不显示输入光标");
    assert!(app.motion.caret_motion.is_none());
}

/// 只读一次画面，在边框顶部查光标色，同时取线条中心以确认没有填充整个选中块。
fn rule_outline_pixels(app: &App, hit: Rect) -> (bool, u32) {
    let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
    let color = ColorKey::MarkdownCaret.get(&app.palette);
    let center_x = hit.x + hit.w / 2.0;
    let x0 = ((center_x - 3.0).max(0.0) * SCALE).floor() as usize;
    let x1 = ((center_x + 3.0) * SCALE).ceil() as usize;
    let y0 = ((hit.y - 1.0).max(0.0) * SCALE).floor() as usize;
    let y1 = ((hit.y + 2.0) * SCALE).ceil() as usize;
    let mut border = false;
    for y in y0..y1.min(image.height as usize) {
        for x in x0..x1.min(image.width as usize) {
            border |= near(image.pixels[y * image.width as usize + x], color);
        }
    }
    let x = (center_x * SCALE) as usize;
    let y = ((hit.y + hit.h / 2.0) * SCALE) as usize;
    (border, image.pixels[y * image.width as usize + x])
}

#[test]
fn pressing_and_releasing_a_rule_keeps_the_line_visible_and_enter_still_works() {
    for (ending_index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        for (rule_index, rule) in ["---", "***", "___", "- - -"].into_iter().enumerate() {
            let source = format!("前文{ending}{ending}{rule}{ending}{ending}后文{ending}");
            let name = format!("md-rule-click-{ending_index}-{rule_index}");
            let (mut app, dir) = live_doc(&name, &source);
            let (hit, at) = rendered_rule(&app).expect("初始预览应显示分隔线");
            assert_eq!(at, source.find(rule).unwrap());
            let geometry = |app: &App| {
                let laid = app.preview.markdown.layout.as_ref().unwrap();
                (laid.tops.clone(), laid.height)
            };
            let before = geometry(&app);
            app.on_mouse_move(hit.x + hit.w / 2.0, hit.y + hit.h / 2.0);
            app.on_mouse_down(MouseButton::Left);
            paint(&mut app);
            assert_eq!(
                rendered_rule(&app),
                Some((hit, at)),
                "按下时不能展开分隔线源码"
            );
            assert_eq!(geometry(&app), before);
            app.on_mouse_up(MouseButton::Left);
            settle(&mut app);
            assert_eq!(rendered_rule(&app), Some((hit, at)), "松开时仍应保留分隔线");
            assert_eq!(geometry(&app), before);
            assert_eq!(doc_text(&app), source);
            assert_rule_selected(&app, at, rule);
            assert_rule_caret(&app, hit, at);
            assert_rule_caret(&app, hit, at + rule.len());
            assert!(
                !crate::app::preview::markdown::laid::full_text(&app)
                    .unwrap()
                    .contains(rule)
            );

            put_caret(&mut app, rule, true);
            assert_rule_caret(&app, hit, at + rule.len());
            enter(&mut app);
            let expected = source.replacen(
                &format!("{rule}{ending}{ending}"),
                &format!("{rule}{ending}{ending}{ending}"),
                1,
            );
            assert_eq!(doc_text(&app), expected);
            assert!(app.live_leaf().unwrap().prose);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn a_clicked_standalone_rule_is_deleted_by_one_backspace_and_undo_restores_selection() {
    let (mut app, dir) = live_doc("md-rule-click-only", "---");
    let (hit, at) = rendered_rule(&app).unwrap();
    super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
    settle(&mut app);
    assert_eq!(rendered_rule(&app), Some((hit, at)));
    assert_rule_selected(&app, 0, "---");
    assert_rule_caret(&app, hit, 0);
    assert_rule_caret(&app, hit, 3);
    assert_eq!(doc_text(&app), "---");
    let selected = app.editor.active().unwrap().selection;
    app.press_editor_key(NamedKey::Backspace);
    settle(&mut app);
    assert_eq!(doc_text(&app), "");
    assert!(rendered_rule(&app).is_none());
    assert!(app.selected_markdown_rule().is_none());
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), "---");
    assert!(rendered_rule(&app).is_some());
    assert_eq!(app.editor.active().unwrap().selection, selected);
    assert_rule_selected(&app, 0, "---");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arrow_keys_select_the_rule_from_each_adjacent_paragraph_and_can_leave_it() {
    for (index, down) in [true, false].into_iter().enumerate() {
        let source = "上文\n\n---\n\n下文\n";
        let (mut app, dir) = live_doc(&format!("md-rule-arrow-{index}"), source);
        app.focus = Focus::Editor;
        app.start_live_editing();
        put_caret(&mut app, if down { "上文" } else { "下文" }, down);
        assert!(app.selected_markdown_rule().is_none());
        let key = if down {
            NamedKey::ArrowDown
        } else {
            NamedKey::ArrowUp
        };
        app.press_editor_key(key);
        settle(&mut app);
        assert_rule_selected(&app, source.find("---").unwrap(), "---");
        assert_eq!(doc_text(&app), source);
        app.press_editor_key(key);
        settle(&mut app);
        assert!(app.selected_markdown_rule().is_none());
        assert!(app.editor.active().unwrap().selection.is_empty());
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn shift_arrows_and_shift_click_keep_text_selection_instead_of_selecting_a_rule() {
    for (index, click_rule) in [false, true].into_iter().enumerate() {
        let source = "上文\n\n---\n\n下文\n";
        let (mut app, dir) = live_doc(&format!("md-rule-shift-{index}"), source);
        app.focus = Focus::Editor;
        app.start_live_editing();
        put_caret(&mut app, "上文", true);
        let anchor = app.editor.active().unwrap().selection.head;
        app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
        if click_rule {
            let (hit, _) = rendered_rule(&app).unwrap();
            super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
        } else {
            app.press_editor_key(NamedKey::ArrowDown);
        }
        app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
        settle(&mut app);
        assert!(app.selected_markdown_rule().is_none());
        let selection = app.editor.active().unwrap().selection;
        assert_eq!(selection.anchor, anchor);
        assert!(!selection.is_empty());
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn backspace_removes_only_the_selected_rule_and_undo_restores_it() {
    for (ending_index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        for (rule_index, rule) in ["---", "***", "___", "- - -"].into_iter().enumerate() {
            let source = format!("前文{ending}{ending}{rule}{ending}{ending}后文{ending}");
            let (mut app, dir) = live_doc(
                &format!("md-rule-backspace-{ending_index}-{rule_index}"),
                &source,
            );
            let (hit, at) = rendered_rule(&app).unwrap();
            super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
            settle(&mut app);
            assert_rule_selected(&app, at, rule);
            let selected = app.editor.active().unwrap().selection;
            app.press_editor_key(NamedKey::Backspace);
            settle(&mut app);
            assert_eq!(doc_text(&app), source.replacen(rule, "", 1));
            assert!(rendered_rule(&app).is_none());
            assert!(app.selected_markdown_rule().is_none());
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, selected);
            assert_rule_selected(&app, at, rule);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn rule_deletion_preserves_containers_and_does_not_remove_a_following_rule() {
    for (index, source) in [
        "前文\n\n---",
        "> ---\r\n>\r\n> 后文\r\n",
        "---\n\n***\n\n后文\n",
    ]
    .into_iter()
    .enumerate()
    {
        let (mut app, dir) = live_doc(&format!("md-rule-delete-boundary-{index}"), source);
        let (hit, at) = rendered_rule(&app).unwrap();
        super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
        settle(&mut app);
        assert_rule_selected(&app, at, "---");
        let selected = app.editor.active().unwrap().selection;
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert_eq!(doc_text(&app), source.replacen("---", "", 1));
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().selection, selected);
        assert_rule_selected(&app, at, "---");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn enter_after_a_selected_rule_preserves_it_and_undo_restores_selection() {
    for (index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        for (orientation, reverse) in [false, true].into_iter().enumerate() {
            let source = format!("---{ending}");
            let (mut app, dir) = live_doc(
                &format!("md-rule-selected-enter-{index}-{orientation}"),
                &source,
            );
            let (hit, at) = rendered_rule(&app).unwrap();
            super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
            settle(&mut app);
            assert_rule_selected(&app, at, "---");
            if reverse {
                let doc = app.editor.active_mut().unwrap();
                doc.selection = winc_core::Selection::new(doc.selection.head, doc.selection.anchor);
                settle(&mut app);
            }
            let selected = app.editor.active().unwrap().selection;
            assert_eq!(app.selected_markdown_rule(), Some(at..at + 3));
            assert!(app.ime.cursor.is_none());
            enter(&mut app);
            assert_eq!(doc_text(&app), format!("---{ending}{ending}"));
            assert!(app.selected_markdown_rule().is_none());
            assert!(app.live_leaf().unwrap().prose);
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, selected);
            assert_eq!(app.selected_markdown_rule(), Some(at..at + 3));
            assert!(app.ime.cursor.is_none());
            assert!(app.motion.caret_motion.is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn a_selected_rule_uses_the_preview_caret_color_and_hides_the_input_caret() {
    let source = "前文\n\n---\n\n后文\n";
    let (mut app, dir) = live_doc("md-rule-outline-caret-color", source);
    let mut config = app.config.clone();
    config.theme = Some(winc_config::ThemeChoice::Light);
    config.light_theme = Some("winc-day".into());
    config
        .theme_colors
        .entry("winc-day".into())
        .or_default()
        .insert("markdown_caret".into(), 0xe31fb3ff);
    config.smooth_caret_enabled = Some(true);
    config.smooth_caret_movement = Some(winc_config::SmoothCaret::Gliding);
    app.adopt_config(config);
    app.focus = Focus::Editor;
    app.window.focused = true;
    app.start_live_editing();
    put_caret(&mut app, "前文", true);
    app.blink.visible = true;
    app.preview.markdown.motion = None;
    paint(&mut app);
    assert!(app.ime.cursor.is_some(), "先确认普通正文确实绘制输入光标");
    assert!(app.motion.caret_motion.is_some());
    assert_eq!(
        ColorKey::MarkdownCaret.get(&app.palette),
        Color::hex(0xe31fb3)
    );
    let (hit, at) = rendered_rule(&app).unwrap();
    let before = rule_outline_pixels(&app, hit);
    assert!(!before.0);
    super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
    settle(&mut app);
    assert_rule_selected(&app, at, "---");
    let after = rule_outline_pixels(&app, hit);
    assert!(after.0, "轮廓采用预览输入光标的主题颜色");
    assert_eq!(after.1, before.1, "选中结构块只绘轮廓，不填满分隔线");
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nested_rule_markers_keep_the_caret_on_the_line_between_quoted_paragraphs() {
    for (ending_index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        for (before_index, before) in [false, true].into_iter().enumerate() {
            let prefix = if before {
                format!("> 前文{ending}>{ending}")
            } else {
                String::new()
            };
            let source = format!("{prefix}> ---{ending}>{ending}> 后文{ending}");
            let name = format!("md-rule-caret-quote-{ending_index}-{before_index}");
            let (mut app, dir) = live_doc(&name, &source);
            let (hit, at) = rendered_rule(&app).expect("引用中的分隔线应有可见命中区域");
            assert_eq!(at, source.find("---").unwrap());
            super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
            settle(&mut app);
            assert_eq!(rendered_rule(&app), Some((hit, at)));
            assert_rule_selected(&app, at, "---");
            assert_rule_caret(&app, hit, at);
            assert_rule_caret(&app, hit, at + 3);
            put_caret(&mut app, "---", true);
            assert_rule_caret(&app, hit, at);
            assert_rule_caret(&app, hit, at + 3);
            assert!(
                !crate::app::preview::markdown::laid::full_text(&app)
                    .unwrap()
                    .contains("---")
            );
            assert_eq!(doc_text(&app), source);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn clicking_setext_titles_and_code_hyphens_keeps_their_own_preview() {
    for (name, source, needle) in [
        ("md-rule-click-setext", "标题\n---\n", "标题"),
        ("md-rule-click-code", "```\n---\n```\n", "---"),
    ] {
        let (mut app, dir) = live_doc(name, source);
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let offset = shown[..shown.find(needle).unwrap()].chars().count() + 1;
        let point = point_of(&app, offset);
        super::click(&mut app, point);
        settle(&mut app);
        assert!(rendered_rule(&app).is_none());
        assert!(app.selected_markdown_rule().is_none());
        assert_eq!(doc_text(&app), source);
        assert_eq!(
            crate::app::preview::markdown::laid::full_text(&app).as_deref(),
            Some(shown.as_str())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn typing_a_rule_then_enter_without_a_frame_reaches_the_next_paragraph() {
    let (mut app, dir) = live_doc("md-rule-enter-immediate", "");
    app.start_live_editing();
    app.run(winc_editor::Command::Insert("---".into()));
    // live_key 必须使用刚输入的结构，不能依赖此前的空文档排版。
    assert!(app.markdown_key(&Key::Named(NamedKey::Enter), false));
    settle(&mut app);
    assert_eq!(doc_text(&app), "---\n\n");
    assert_eq!(app.live_caret_source(), Some(5));
    assert!(app.live_leaf().unwrap().prose);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_enter_after_a_rule_reaches_a_visible_empty_paragraph() {
    for ending in ["\n", "\r\n"] {
        for rule in ["---", "***", "___", "- - -"] {
            let (mut app, dir) = live_doc("md-rule-one-enter", rule);
            app.start_live_editing();
            app.editor.active_mut().unwrap().line_ending = if ending == "\r\n" {
                winc_core::LineEnding::CrLf
            } else {
                winc_core::LineEnding::Lf
            };
            put_caret(&mut app, rule, true);
            let before = app.editor.active().unwrap().selection;
            enter(&mut app);
            assert_eq!(doc_text(&app), format!("{rule}{ending}{ending}"));
            assert_eq!(app.live_caret_source(), Some(doc_text(&app).len()));
            assert!(app.live_leaf().unwrap().prose);
            let caret = app.live_caret_source().unwrap();
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            assert!(laid.caret_point(caret).is_some(), "空行必须有可见光标落点");
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), rule);
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn rule_enter_keeps_existing_content_and_places_the_caret_in_an_empty_line() {
    for (source, expected) in [
        ("---\n", "---\n\n"),
        ("---\n\n后文", "---\n\n\n后文"),
        ("---\n后文", "---\n\n\n后文"),
        ("---\r\n后文", "---\r\n\r\n\r\n后文"),
    ] {
        let (mut app, dir) = live_doc("md-rule-enter-following", source);
        put_caret(&mut app, "---", true);
        enter(&mut app);
        assert_eq!(doc_text(&app), expected);
        let caret = app.live_caret_source().unwrap();
        assert!(expected[caret..].is_empty() || expected[caret..].starts_with(['\r', '\n']));
        assert!(app.live_leaf().unwrap().prose);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn setext_underlines_and_nested_or_fenced_rules_keep_their_existing_enter_behavior() {
    for source in [
        "标题\n---\n",
        "```\n---\n```\n",
        "> ---\n",
        "1. 内容\n2. ---\n",
    ] {
        let (mut app, dir) = live_doc("md-rule-enter-context", source);
        put_caret(&mut app, "---", true);
        let before = app.live_caret_source().unwrap();
        enter(&mut app);
        assert!(doc_text(&app).starts_with(&source[..before]));
        assert_eq!(doc_text(&app).matches("---").count(), 1);
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
