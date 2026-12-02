//! 列表中的 HTML 行内下划线在点击、移动光标和输入时保持排版。

use super::*;
use winc_typeset::Item;
use winit::keyboard::NamedKey;

/// 验证目标原文字符的下方确实有下划线绘制项，不能仅检查解析后的样式位。
fn assert_underlined(app: &App, needle: &str) {
    let source = doc_text(app).find(needle).unwrap();
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    for (entry, range) in laid.blocks.iter().zip(&laid.ranges) {
        let block = &entry.block;
        for item in &block.items {
            let Item::Text {
                x,
                baseline,
                text,
                font,
                color,
                span: Some(span),
                ..
            } = item
            else {
                continue;
            };
            for (index, _) in text.chars().enumerate() {
                if span.source_of(text, index).map(|at| range.start + at) != Some(source) {
                    continue;
                }
                let mid =
                    x + span.advances[..index].iter().sum::<f32>() + span.advances[index] / 2.0;
                let y = baseline + font.size * 0.12;
                assert!(
                    block.items.iter().any(|item| matches!(item,
                        Item::Fill { rect, color: line_color, radius }
                            if *radius == 0.0 && line_color == color
                                && rect.x <= mid && mid <= rect.right()
                                && (rect.y - y).abs() < 0.1
                                && (rect.h - (font.size / 16.0).max(1.0)).abs() < 0.1
                    )),
                    "字符 {needle} 的下划线应保留"
                );
                return;
            }
        }
    }
    panic!("未找到原文字符 {needle} 的绘制项");
}

#[test]
fn list_underlines_survive_clicks_caret_moves_input_and_undo() {
    for source in [
        "<u>中文 English</u>\n\n后文\n",
        "- <u>中文 English</u>\n- 后文\n",
        "+ <u>中文 English</u>\n+ 后文\n",
        "* <u>中文 English</u>\n* 后文\n",
        "- <u>中文 English</u>\n\n- 后文\n",
        "- 父项\n  - <u>中文 English</u>\n",
        "> - <u>中文 English</u>\n",
        "- <u><b>中文 English</b></u>\n",
    ] {
        let (mut app, dir) = live_doc("md-list-underline", source);
        for needle in ["中文", "English"] {
            assert_underlined(&app, needle);
        }
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let at = shown[..shown.find("中文").unwrap()].chars().count() + 1;
        let point = point_of(&app, at);
        click(&mut app, point);
        settle(&mut app);
        assert!(app.live_caret_shown());
        assert_underlined(&app, "中文");
        assert_underlined(&app, "English");
        assert_eq!(
            crate::app::preview::markdown::laid::full_text(&app).unwrap(),
            shown
        );

        app.press_editor_key(NamedKey::ArrowRight);
        settle(&mut app);
        assert_underlined(&app, "中文");
        assert_underlined(&app, "English");
        let byte = app.live_caret_source().unwrap();
        app.run(winc_editor::Command::Insert("新x".into()));
        settle(&mut app);
        let mut changed = source.to_owned();
        changed.insert_str(byte, "新x");
        assert_eq!(doc_text(&app), changed);
        for needle in ["中文", "English", "新x"] {
            assert_underlined(&app, needle);
        }
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        assert_underlined(&app, "中文");
        assert_underlined(&app, "English");
        let _ = std::fs::remove_dir_all(dir);
    }
}
