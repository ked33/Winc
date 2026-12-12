//! 分隔线按一次回车即进入下方可见的空段落，不拆分标记或误认 Setext 标题。

use super::*;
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
            assert_eq!(app.live_caret_source(), Some(at));
            assert!(app.editor.active().unwrap().selection.is_empty());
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
fn a_clicked_standalone_rule_stays_rendered_and_can_be_deleted_and_undone() {
    let (mut app, dir) = live_doc("md-rule-click-only", "---");
    let (hit, at) = rendered_rule(&app).unwrap();
    super::click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
    settle(&mut app);
    assert_eq!(rendered_rule(&app), Some((hit, at)));
    assert_eq!(app.live_caret_source(), Some(0));
    assert_rule_caret(&app, hit, 0);
    assert_rule_caret(&app, hit, 3);
    assert_eq!(doc_text(&app), "---");
    app.run(winc_editor::Command::Delete { word: false });
    settle(&mut app);
    assert_eq!(doc_text(&app), "--");
    assert!(rendered_rule(&app).is_none());
    assert_eq!(
        crate::app::preview::markdown::laid::full_text(&app).as_deref(),
        Some("--\n")
    );
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), "---");
    assert!(rendered_rule(&app).is_some());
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
            assert_eq!(app.live_caret_source(), Some(at));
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
