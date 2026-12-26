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

/// 原始线条的可见范围独立于用于点击的放大区域。
fn rendered_rule_line(app: &App) -> Option<Rect> {
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref()?;
    let origin = md.area.y + laid.pad - md.scroll();
    for (entry, &top) in laid.blocks.iter().zip(&laid.tops) {
        for item in &entry.block.items {
            let winc_typeset::Item::Spot { rect, .. } = item else {
                continue;
            };
            if let Some(line) = entry.block.items.iter().find_map(|item| match item {
                winc_typeset::Item::Fill { rect: line, .. }
                    if line.w == rect.w && line.h < rect.h =>
                {
                    Some(line)
                }
                _ => None,
            }) {
                return Some(Rect::new(
                    laid.left + line.x,
                    origin + top + line.y,
                    line.w,
                    line.h,
                ));
            }
        }
    }
    None
}

fn layout_geometry(app: &App) -> (Vec<f32>, f32) {
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    (laid.tops.clone(), laid.height)
}

fn set_source_caret(app: &mut App, at: usize) {
    app.focus = Focus::Editor;
    let doc = app.editor.active_mut().unwrap();
    let rope = doc.text().rope().unwrap();
    doc.selection = winc_core::Selection::point(rope.byte_to_char(at));
    app.start_live_editing();
    settle(app);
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

/// 只读一次画面，验证轮廓贴着线条四边，点击区域的额外空白内没有轮廓。
fn rule_outline_pixels(app: &App, line: Rect, hit: Rect) -> (bool, bool, u32) {
    let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
    let color = ColorKey::MarkdownCaret.get(&app.palette);
    let colored = |x: f32, y: f32| {
        let x0 = ((x - 0.75).max(0.0) * SCALE).floor() as usize;
        let x1 = ((x + 0.75) * SCALE).ceil() as usize;
        let y0 = ((y - 0.75).max(0.0) * SCALE).floor() as usize;
        let y1 = ((y + 0.75) * SCALE).ceil() as usize;
        (y0..y1.min(image.height as usize)).any(|y| {
            (x0..x1.min(image.width as usize))
                .any(|x| near(image.pixels[y * image.width as usize + x], color))
        })
    };
    let center_x = line.x + line.w / 2.0;
    let center_y = line.y + line.h / 2.0;
    let border = [
        (center_x, line.y),
        (center_x, line.bottom()),
        (line.x, center_y),
        (line.right(), center_y),
    ]
    .into_iter()
    .all(|(x, y)| colored(x, y));
    let margin = colored(center_x, hit.y + 1.0);
    let x = (center_x * SCALE) as usize;
    let y = (center_y * SCALE) as usize;
    (border, margin, image.pixels[y * image.width as usize + x])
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
    let (mut reference, reference_dir) = live_doc("md-rule-delete-empty-reference", "");
    set_source_caret(&mut reference, 0);
    for (index, ending) in ["", "\n", "\r\n"].into_iter().enumerate() {
        let source = format!("---{ending}");
        let (mut app, dir) = live_doc(&format!("md-rule-click-only-{index}"), &source);
        let (hit, at) = rendered_rule(&app).unwrap();
        super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
        settle(&mut app);
        assert_eq!(rendered_rule(&app), Some((hit, at)));
        assert_rule_selected(&app, 0, "---");
        assert_rule_caret(&app, hit, 0);
        assert_rule_caret(&app, hit, 3);
        assert_eq!(doc_text(&app), source);
        let selected = app.editor.active().unwrap().selection;
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert_eq!(doc_text(&app), "");
        assert!(rendered_rule(&app).is_none());
        assert!(app.selected_markdown_rule().is_none());
        assert_eq!(app.live_caret_source(), Some(0));
        assert_eq!(
            layout_geometry(&app),
            layout_geometry(&reference),
            "空文档不能多排一个预览空行"
        );
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        assert!(rendered_rule(&app).is_some());
        assert_eq!(app.editor.active().unwrap().selection, selected);
        assert_rule_selected(&app, 0, "---");
        let _ = std::fs::remove_dir_all(&dir);
    }
    let _ = std::fs::remove_dir_all(&reference_dir);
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
        let expected = format!("前文{ending}{ending}后文{ending}");
        let caret = expected.find("后文").unwrap();
        let (mut reference, reference_dir) = live_doc(
            &format!("md-rule-delete-reference-{ending_index}"),
            &expected,
        );
        set_source_caret(&mut reference, caret);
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
            assert_eq!(doc_text(&app), expected);
            assert!(rendered_rule(&app).is_none());
            assert!(app.selected_markdown_rule().is_none());
            assert_eq!(app.live_caret_source(), Some(caret), "删除后进入后文行首");
            assert_eq!(
                layout_geometry(&app),
                layout_geometry(&reference),
                "删除不能额外生成预览空行"
            );
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            assert!(
                laid.caret_point(caret).unwrap().0.abs() < 0.5,
                "输入光标应在正文行首"
            );
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, selected);
            assert_rule_selected(&app, at, rule);
            let _ = std::fs::remove_dir_all(&dir);
        }
        let _ = std::fs::remove_dir_all(&reference_dir);
    }
}

#[test]
fn deleting_a_rule_between_adjacent_text_keeps_a_paragraph_separator_without_a_preview_gap() {
    let source = "前文\n***\n后文";
    let expected = "前文\n\n后文";
    let caret = expected.find("后文").unwrap();
    let (mut app, dir) = live_doc("md-rule-delete-adjacent-text", source);
    let (mut reference, reference_dir) = live_doc("md-rule-delete-adjacent-reference", expected);
    set_source_caret(&mut reference, caret);
    let (hit, at) = rendered_rule(&app).unwrap();
    super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
    settle(&mut app);
    assert_rule_selected(&app, at, "***");
    let selected = app.editor.active().unwrap().selection;
    app.press_editor_key(NamedKey::Backspace);
    settle(&mut app);
    assert_eq!(doc_text(&app), expected, "移除分隔线也不能把两段并成一段");
    assert_eq!(app.live_caret_source(), Some(caret));
    assert!(app.editor.active().unwrap().selection.is_empty());
    assert_eq!(layout_geometry(&app), layout_geometry(&reference));
    assert!(
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .caret_point(caret)
            .unwrap()
            .0
            .abs()
            < 0.5,
        "删除后输入光标应在后文行首"
    );
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().selection, selected);
    assert_rule_selected(&app, at, "***");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&reference_dir);
}

#[test]
fn deleting_a_rule_preserves_user_blank_paragraphs_without_adding_a_virtual_row() {
    let source = "前文\n\n\n---\n\n\n后文\n";
    let expected = "前文\n\n\n\n后文\n";
    let (mut app, dir) = live_doc("md-rule-delete-user-blanks", source);
    let (mut reference, reference_dir) = live_doc("md-rule-delete-user-blanks-reference", expected);
    let reading_geometry = layout_geometry(&reference);
    let (hit, at) = rendered_rule(&app).unwrap();
    super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
    settle(&mut app);
    assert_rule_selected(&app, at, "---");
    let selected = app.editor.active().unwrap().selection;
    app.press_editor_key(NamedKey::Backspace);
    settle(&mut app);
    assert_eq!(doc_text(&app), expected, "只收回分隔线拥有的一条分隔空行");
    let caret = app.live_caret_source().unwrap();
    let rope = app.editor.active().unwrap().text().rope().unwrap();
    assert_eq!(
        caret,
        rope.line_to_byte(rope.byte_to_line(caret)),
        "输入光标应在已有行首"
    );
    assert!(app.editor.active().unwrap().selection.is_empty());
    set_source_caret(&mut reference, caret);
    assert_eq!(
        layout_geometry(&reference),
        reading_geometry,
        "已有空段的输入光标不应另排虚拟行"
    );
    assert_eq!(layout_geometry(&app), layout_geometry(&reference));
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().selection, selected);
    assert_rule_selected(&app, at, "---");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&reference_dir);
}

#[test]
fn rule_deletion_preserves_containers_and_does_not_remove_a_following_rule() {
    for (index, (source, expected, caret)) in [
        ("前文\n\n---", "前文\n", 0),
        ("> ---\r\n>\r\n> 后文\r\n", "> 后文\r\n", 2),
        ("---\n\n***\n\n后文\n", "***\n\n后文\n", 0),
    ]
    .into_iter()
    .enumerate()
    {
        let (mut app, dir) = live_doc(&format!("md-rule-delete-boundary-{index}"), source);
        let (mut reference, reference_dir) = live_doc(
            &format!("md-rule-delete-boundary-reference-{index}"),
            expected,
        );
        set_source_caret(&mut reference, caret);
        let (hit, at) = rendered_rule(&app).unwrap();
        super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
        settle(&mut app);
        assert_rule_selected(&app, at, "---");
        let selected = app.editor.active().unwrap().selection;
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert_eq!(doc_text(&app), expected);
        assert_eq!(app.live_caret_source(), Some(caret));
        assert!(app.editor.active().unwrap().selection.is_empty());
        assert_eq!(layout_geometry(&app), layout_geometry(&reference));
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().selection, selected);
        assert_rule_selected(&app, at, "---");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&reference_dir);
    }
}

#[test]
fn backspace_from_a_rule_adjacent_blank_or_paragraph_selects_before_deleting() {
    for (ending_index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        let mut cases = Vec::new();
        let source = format!("---{ending}");
        cases.push((source.clone(), source.len(), String::new(), 0));
        let source = format!("---{ending}{ending}");
        cases.push((source.clone(), source.len(), String::new(), 0));
        let source = format!("---{ending}{ending}后文{ending}");
        cases.push((source, 3 + ending.len(), format!("后文{ending}"), 0));
        let source = format!("前文{ending}{ending}---{ending}{ending}后文{ending}");
        let point = source.find("后文").unwrap();
        let expected = format!("前文{ending}{ending}后文{ending}");
        let caret = expected.find("后文").unwrap();
        cases.push((source, point, expected, caret));
        let source = format!("> ---{ending}> {ending}> 后文{ending}");
        cases.push((source, 5 + ending.len() + 2, format!("> 后文{ending}"), 2));

        for (case_index, (source, point, expected, caret)) in cases.into_iter().enumerate() {
            let name = format!("md-rule-adjacent-backspace-{ending_index}-{case_index}");
            let (mut app, dir) = live_doc(&name, &source);
            set_source_caret(&mut app, point);
            assert!(app.selected_markdown_rule().is_none());
            let revision = app.editor.active().unwrap().revision;
            app.press_editor_key(NamedKey::Backspace);
            settle(&mut app);
            let at = source.find("---").unwrap();
            assert_rule_selected(&app, at, "---");
            assert_eq!(doc_text(&app), source, "第一下退格只能选择分隔线");
            assert_eq!(app.editor.active().unwrap().revision, revision);
            let selected = app.editor.active().unwrap().selection;
            app.press_editor_key(NamedKey::Backspace);
            settle(&mut app);
            assert_eq!(doc_text(&app), expected);
            assert_eq!(app.live_caret_source(), Some(caret));
            assert!(app.selected_markdown_rule().is_none());
            let (mut reference, reference_dir) = live_doc(&format!("{name}-reference"), &expected);
            set_source_caret(&mut reference, caret);
            assert_eq!(layout_geometry(&app), layout_geometry(&reference));
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, selected);
            assert_rule_selected(&app, at, "---");
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_dir_all(&reference_dir);
        }
    }
}

#[test]
fn rule_deletion_keeps_mixed_quote_gaps_and_tight_containers_stable() {
    for (ending_index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        for (case_index, (source, expected, marker, target)) in [
            ("> ---\n>\n\n后文", "后文", "---", "后文"),
            ("> ---\n>\n\n\n后文", "\n后文", "---", ""),
            ("前文\n\n>\n> ---", "前文\n", "---", "前文"),
            (
                "> 上文\n> ***\n> 下文\n",
                "> 上文\n> \n> 下文\n",
                "***",
                "下文",
            ),
            (
                "1. 上文\n2. ***\n3. 下文\n",
                "1. 上文\n2. 下文\n",
                "***",
                "下文",
            ),
            ("1. ---\n\n   后文", "1. \n\n   后文", "---", "后文"),
        ]
        .into_iter()
        .enumerate()
        {
            let source = source.replace('\n', ending);
            let expected = expected.replace('\n', ending);
            let name = format!("md-rule-mixed-containers-{ending_index}-{case_index}");
            let (mut app, dir) = live_doc(&name, &source);
            let (hit, at) = rendered_rule(&app).unwrap();
            super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
            settle(&mut app);
            assert_rule_selected(&app, at, marker);
            let selected = app.editor.active().unwrap().selection;
            app.press_editor_key(NamedKey::Backspace);
            settle(&mut app);
            assert_eq!(doc_text(&app), expected, "删除只收回不显示的分隔空行");
            let caret = expected.find(target).unwrap();
            assert_eq!(app.live_caret_source(), Some(caret));
            let (mut reference, reference_dir) = live_doc(&format!("{name}-reference"), &expected);
            set_source_caret(&mut reference, caret);
            assert_eq!(layout_geometry(&app), layout_geometry(&reference));
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, selected);
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_dir_all(&reference_dir);
        }
    }
}

#[test]
fn backspace_at_a_new_empty_quote_at_eof_does_not_select_an_earlier_quote_rule() {
    for (index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        let source = format!("> ---{ending}{ending}> ");
        let (mut app, dir) = live_doc(&format!("md-rule-new-quote-eof-{index}"), &source);
        set_source_caret(&mut app, source.len());
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert!(app.selected_markdown_rule().is_none());
        assert!(doc_text(&app).contains("> ---"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn rule_selection_keeps_the_original_large_click_area() {
    let source = "前文\n\n---\n\n后文\n";
    for (index, lower) in [false, true].into_iter().enumerate() {
        let (mut app, dir) = live_doc(&format!("md-rule-click-margin-{index}"), source);
        let (hit, at) = rendered_rule(&app).unwrap();
        let line = rendered_rule_line(&app).unwrap();
        let y = if lower {
            hit.bottom() - 1.0
        } else {
            hit.y + 1.0
        };
        assert!(y < line.y || y > line.bottom(), "点击位置应在实际线条之外");
        let before = layout_geometry(&app);
        super::click(&mut app, (hit.x + hit.w / 2.0, y));
        settle(&mut app);
        assert_rule_selected(&app, at, "---");
        assert_eq!(rendered_rule(&app), Some((hit, at)));
        assert_eq!(layout_geometry(&app), before);
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn extra_visible_blank_paragraphs_are_removed_before_selecting_a_previous_rule() {
    for (index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        let source = format!("---{ending}{ending}{ending}");
        let expected = format!("---{ending}{ending}");
        let (mut app, dir) = live_doc(&format!("md-rule-extra-blank-{index}"), &source);
        set_source_caret(&mut app, source.len());
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert!(
            app.selected_markdown_rule().is_none(),
            "不能跨过用户额外的可见空段"
        );
        assert_eq!(doc_text(&app), expected);
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert_rule_selected(&app, 0, "---");
        assert_eq!(doc_text(&app), expected);
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert_eq!(doc_text(&app), "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn backspace_at_a_collapsed_rule_marker_selects_the_whole_structure() {
    for (index, point) in [0, 3].into_iter().enumerate() {
        let source = "---\n\n后文";
        let (mut app, dir) = live_doc(&format!("md-rule-marker-backspace-{index}"), source);
        set_source_caret(&mut app, point);
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert_rule_selected(&app, 0, "---");
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn backspace_in_same_container_continuations_can_select_the_previous_rule() {
    for (index, source) in ["> > ---\n> > \n> > 后文\n", "1. ---\n   \n   后文\n"]
        .into_iter()
        .enumerate()
    {
        let (mut app, dir) = live_doc(&format!("md-rule-container-backspace-{index}"), source);
        let newline = source.find('\n').unwrap();
        let next = source[newline + 1..].find('\n').unwrap() + newline + 1;
        set_source_caret(&mut app, next);
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert_rule_selected(&app, source.find("---").unwrap(), "---");
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn adjacent_backspace_does_not_select_non_rules_or_cross_container_boundaries() {
    for (index, (source, point)) in [
        ("标题\n---\n\n后文", 11),
        ("```\n---\n\n```\n", 8),
        ("    ---\n\n后文", 8),
        ("> ---\n\n后文", 6),
        ("> ---\n> > \n> > 后文", 10),
        ("- ---\n- 后文", 8),
        ("---\n  \n后文", 6),
    ]
    .into_iter()
    .enumerate()
    {
        let (mut app, dir) = live_doc(&format!("md-rule-backspace-negative-{index}"), source);
        set_source_caret(&mut app, point);
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert!(
            app.selected_markdown_rule().is_none(),
            "只对相同容器中的真实分隔线作结构选择"
        );
        assert_eq!(doc_text(&app).matches("---").count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn backspace_inside_text_or_with_a_partial_selection_does_not_select_the_rule() {
    let source = "前文\n\n---\n\n后文";
    let (mut app, dir) = live_doc("md-rule-backspace-inside-text", source);
    set_source_caret(&mut app, source.find("后文").unwrap() + "后".len());
    app.press_editor_key(NamedKey::Backspace);
    settle(&mut app);
    assert!(app.selected_markdown_rule().is_none());
    assert_eq!(doc_text(&app), source.replacen("后文", "文", 1));
    let _ = std::fs::remove_dir_all(&dir);

    let source = "---\n\n后文";
    let (mut app, dir) = live_doc("md-rule-backspace-partial", source);
    set_source_caret(&mut app, 0);
    app.editor.active_mut().unwrap().selection = winc_core::Selection::new(0, 1);
    app.press_editor_key(NamedKey::Backspace);
    settle(&mut app);
    assert!(app.selected_markdown_rule().is_none());
    assert_eq!(doc_text(&app), "--\n\n后文");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn modified_or_multi_cursor_backspace_keeps_its_existing_editing_scope() {
    let source = "---\n\n后文";
    let (mut app, dir) = live_doc("md-rule-backspace-shift", source);
    set_source_caret(&mut app, 4);
    app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
    app.press_editor_key(NamedKey::Backspace);
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
    settle(&mut app);
    assert!(app.selected_markdown_rule().is_none());
    assert!(doc_text(&app).contains("---"));
    let _ = std::fs::remove_dir_all(&dir);

    let (mut app, dir) = live_doc("md-rule-backspace-word", source);
    set_source_caret(&mut app, 5);
    app.run(winc_editor::Command::Backspace { word: true });
    settle(&mut app);
    assert!(app.selected_markdown_rule().is_none());
    assert_ne!(doc_text(&app), source, "按词退格不能变成只选择分隔线");
    let _ = std::fs::remove_dir_all(&dir);

    let source = "前文\n\n---\n\n后文";
    let (mut app, dir) = live_doc("md-rule-backspace-multiple", source);
    set_source_caret(&mut app, "前文".len());
    let point = source.find("---").unwrap() + 4;
    let doc = app.editor.active().unwrap();
    let pos = doc.text().rope().unwrap().byte_to_char(point);
    app.toggle_cursor(pos);
    settle(&mut app);
    assert!(!app.editor.active().unwrap().extra_selections().is_empty());
    app.press_editor_key(NamedKey::Backspace);
    settle(&mut app);
    assert!(app.selected_markdown_rule().is_none());
    assert!(!app.editor.active().unwrap().extra_selections().is_empty());
    assert!(doc_text(&app).contains("---"));
    let _ = std::fs::remove_dir_all(&dir);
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
fn a_selected_rule_outline_hugs_the_rendered_line_and_hides_the_input_caret() {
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
    let line = rendered_rule_line(&app).unwrap();
    let before = rule_outline_pixels(&app, line, hit);
    assert!(!before.0);
    assert!(!before.1);
    super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
    settle(&mut app);
    assert_rule_selected(&app, at, "---");
    let after = rule_outline_pixels(&app, line, hit);
    assert!(after.0, "轮廓采用预览输入光标的主题颜色，贴合线条四边");
    assert!(!after.1, "不能在放大的点击区域边界留下空白轮廓");
    assert_eq!(after.2, before.2, "选中结构块只绘轮廓，不填满分隔线");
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

fn distinct_rule_outline(app: &mut App) {
    let mut config = app.config.clone();
    config.theme = Some(winc_config::ThemeChoice::Light);
    config.light_theme = Some("winc-day".into());
    config
        .theme_colors
        .entry("winc-day".into())
        .or_default()
        .insert("markdown_caret".into(), 0xe31fb3ff);
    app.adopt_config(config);
    settle(app);
}

fn rule_drag_point(app: &App, needle: &str) -> (f32, f32) {
    let shown = crate::app::preview::markdown::laid::full_text(app).unwrap();
    point_of(app, shown[..shown.find(needle).unwrap()].chars().count())
}

#[test]
fn dragging_across_a_rule_marks_it_without_changing_the_source_or_layout() {
    for (ending_index, ending) in ["\n", "\r\n"].into_iter().enumerate() {
        for (direction, reverse) in [false, true].into_iter().enumerate() {
            let source = format!("前文 中文🙂{ending}{ending}---{ending}{ending}后文 中文🙂");
            let name = format!("md-rule-cross-drag-{ending_index}-{direction}");
            let (mut app, dir) = live_doc(&name, &source);
            distinct_rule_outline(&mut app);
            let before = layout_geometry(&app);
            let revision = app.editor.active().unwrap().revision;
            let (hit, at) = rendered_rule(&app).unwrap();
            let line = rendered_rule_line(&app).unwrap();
            assert!(!rule_outline_pixels(&app, line, hit).0);
            let from = rule_drag_point(&app, if reverse { "后文" } else { "前文" });
            let to = rule_drag_point(&app, if reverse { "前文" } else { "后文" });
            app.on_mouse_move(from.0, from.1);
            app.on_mouse_down(MouseButton::Left);
            app.on_mouse_move(to.0, to.1);
            paint(&mut app);
            assert!(
                rule_outline_pixels(&app, line, hit).0,
                "跨行选区必须标出分隔线"
            );
            assert!(!rule_outline_pixels(&app, line, hit).1);
            assert!(app.selected_markdown_rule().is_none(), "仍保留跨行文字选区");
            assert_eq!(layout_geometry(&app), before);
            app.on_mouse_up(MouseButton::Left);
            settle(&mut app);
            assert_eq!(rendered_rule(&app), Some((hit, at)));
            assert!(rule_outline_pixels(&app, line, hit).0);
            let selected = app.editor.active().unwrap().selection;
            assert_eq!(selected.anchor > selected.head, reverse);
            assert!(app.run_action(crate::keymap::Action::Copy));
            assert!(
                app.clipboard
                    .copied_html
                    .as_deref()
                    .unwrap()
                    .contains("<hr>")
            );
            assert!(!app.clipboard.copied.as_deref().unwrap().contains("---"));
            app.copy_source(false);
            assert_eq!(
                app.clipboard.copied.as_deref(),
                Some(&source[..source.find("后文").unwrap()])
            );
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().revision, revision);
            assert_eq!(layout_geometry(&app), before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn dragging_to_a_rules_exclusive_start_does_not_mark_the_rule() {
    let source = "前文\n\n---\n\n后文";
    let (mut app, dir) = live_doc("md-rule-drag-exclusive-start", source);
    distinct_rule_outline(&mut app);
    let before = layout_geometry(&app);
    let from = rule_drag_point(&app, "前文");
    let (hit, at) = rendered_rule(&app).unwrap();
    let line = rendered_rule_line(&app).unwrap();
    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(hit.x + hit.w / 2.0, hit.y + hit.h / 2.0);
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    assert_eq!(
        doc.text().rope().unwrap().char_to_byte(doc.selection.to()),
        at
    );
    assert!(
        !rule_outline_pixels(&app, line, hit).0,
        "排他终点不包含分隔线"
    );
    let to = rule_drag_point(&app, "后文");
    app.on_mouse_move(to.0, to.1);
    paint(&mut app);
    assert!(rule_outline_pixels(&app, line, hit).0);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    assert_eq!(layout_geometry(&app), before);
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dragging_from_a_rule_keeps_the_whole_rule_and_can_return_to_its_selection() {
    for (direction, reverse) in [false, true].into_iter().enumerate() {
        let source = "前文\n\n---\n\n后文";
        let (mut app, dir) = live_doc(&format!("md-rule-start-drag-{direction}"), source);
        distinct_rule_outline(&mut app);
        let before = layout_geometry(&app);
        let revision = app.editor.active().unwrap().revision;
        let (hit, at) = rendered_rule(&app).unwrap();
        let line = rendered_rule_line(&app).unwrap();
        let from = (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0);
        let to = rule_drag_point(&app, if reverse { "前文" } else { "后文" });
        app.on_mouse_move(from.0, from.1);
        app.on_mouse_down(MouseButton::Left);
        paint(&mut app);
        assert_rule_selected(&app, at, "---");
        app.on_mouse_move(to.0, to.1);
        paint(&mut app);
        assert!(app.selected_markdown_rule().is_none());
        let selected = app.editor.active().unwrap().selection;
        assert_eq!(selected.anchor > selected.head, reverse);
        let doc = app.editor.active().unwrap();
        assert!(
            doc.text_range(selected.from(), selected.to())
                .unwrap()
                .contains("---")
        );
        assert!(rule_outline_pixels(&app, line, hit).0);
        assert_eq!(layout_geometry(&app), before);
        app.on_mouse_move(from.0, from.1);
        paint(&mut app);
        assert_rule_selected(&app, at, "---");
        app.on_mouse_move(to.0, to.1);
        app.on_mouse_up(MouseButton::Left);
        settle(&mut app);
        assert_eq!(app.editor.active().unwrap().selection, selected);
        assert!(rule_outline_pixels(&app, line, hit).0);
        assert_eq!(layout_geometry(&app), before);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().revision, revision);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
