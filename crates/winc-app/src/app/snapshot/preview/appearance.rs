//! 可编辑预览保持排版外观，点击、组字和撤销通过原文映射定位。

use super::*;
use crate::app::snapshot::editor::navigation::press;
use crate::keymap::KeyCode;

#[test]
fn clicking_and_editing_formatted_content_keeps_markup_hidden() {
    for (source, needle, marker) in [
        ("## 标题尾文\n\n后文\n", "标题", "##"),
        ("前文 **粗体** 后文\n", "粗体", "**"),
        ("前文 `code` 后文\n", "code", "`"),
        ("前文 [链接](https://a.dev) 后文\n", "链接", "](https"),
        (
            "| 项目 | 值 |\n|---|---|\n| **粗体** | `code` |\n\n后文\n",
            "粗体",
            "**",
        ),
    ] {
        use_vscode_keys();
        let (mut app, dir) = live_doc("md-steady-format-click", source);
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let from = source.find(needle).unwrap();
        let positions = |app: &App| {
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            (
                laid.caret_point(from),
                laid.caret_point(from + needle.len()),
                laid.height,
            )
        };
        let before = positions(&app);
        let at = shown[..shown.find(needle).unwrap()].chars().count() + 1;
        let point = point_of(&app, at);
        click(&mut app, point);
        settle(&mut app);
        assert_eq!(positions(&app), before, "点击不应改变文字位置：{source}");
        assert_eq!(
            crate::app::preview::markdown::laid::full_text(&app).unwrap(),
            shown
        );
        assert!(app.live_caret_shown());
        let selection = app.editor.active().unwrap().selection;
        let byte = app.live_caret_source().unwrap();
        assert_eq!(byte, from + needle.chars().next().unwrap().len_utf8());
        assert!(selection.is_empty());

        // 输入法只显示组字，既不改原文，也不把标记排出来；候选框仍定位到正文。
        app.ime.preedit = "中文".into();
        paint(&mut app);
        let composed = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        assert!(
            composed.contains("中文") && !composed.contains(marker),
            "{composed}"
        );
        assert!(app.ime.cursor.is_some());
        assert_eq!(doc_text(&app), source);
        app.ime.preedit.clear();
        app.run(winc_editor::Command::Insert("新".into()));
        settle(&mut app);
        let mut changed = source.to_string();
        changed.insert(byte, '新');
        assert_eq!(doc_text(&app), changed);
        let rendered = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        assert!(
            rendered.contains('新') && !rendered.contains(marker),
            "{rendered}"
        );
        assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().selection, selection);
        assert_eq!(positions(&app), before);
        assert_eq!(
            crate::app::preview::markdown::laid::full_text(&app).unwrap(),
            shown
        );
        assert!(press(&mut app, &["cmd", "shift"], KeyCode::Char('z')));
        settle(&mut app);
        assert_eq!(doc_text(&app), changed);
        app.set_preview_mode(PreviewMode::Source);
        settle(&mut app);
        assert!(app.editor.active().unwrap().shows_text());
        assert_eq!(doc_text(&app), changed, "源码模式保留全部 Markdown 标记");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn hidden_prefixes_keep_a_caret_and_arrow_keys_skip_inline_markers() {
    use winit::keyboard::NamedKey;
    let (mut app, dir) = live_doc(
        "md-hidden-inline-arrows",
        "## 标题\n\n前 **粗体** 后 `code` 尾\n",
    );
    app.select(0, 0);
    app.start_live_editing();
    settle(&mut app);
    assert!(
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .caret_point(0)
            .is_some()
    );
    assert!(app.ime.cursor.is_some());
    for (needle, prefix) in [("粗体", "**"), ("code", "`")] {
        put_caret(&mut app, needle, false);
        let start = app.editor.active().unwrap().selection.head;
        app.press_editor_key(NamedKey::ArrowLeft);
        settle(&mut app);
        assert!(app.editor.active().unwrap().selection.head <= start - prefix.len());
        assert!(app.ime.cursor.is_some());
        app.press_editor_key(NamedKey::ArrowRight);
        settle(&mut app);
        assert_eq!(app.editor.active().unwrap().selection.head, start);
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        assert!(!shown.contains(prefix), "{shown}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn home_end_and_arrows_cross_hidden_edges_without_extra_stops() {
    use winit::keyboard::NamedKey;
    for source in [
        "**首尾**\n\n下一段\n",
        "*首尾*\n\n下一段\n",
        "`首尾`\n\n下一段\n",
        "[首尾](https://a.dev)\n\n下一段\n",
        "`首尾`\r\n\r\n下一段\r\n",
        "**首尾**\n\n# 下一段\n",
        "`首尾`\n\n> 下一段\n",
        "**首尾**\n\n**下一段**\n",
        "**首尾**\n\n# **下一段**\n",
    ] {
        let (mut app, dir) = live_doc("md-hidden-edge-roundtrip", source);
        put_caret(&mut app, "首尾", false);
        let start = app.editor.active().unwrap().selection.head;
        let end = start + 2;
        // 文首前面的开标记不需要逐个经过，光标留在第一个可见字之前。
        app.press_editor_key(NamedKey::ArrowLeft);
        settle(&mut app);
        assert_eq!(
            app.editor.active().unwrap().selection.head,
            start,
            "文首左移：{source:?}"
        );
        for pass in 0..2 {
            app.press_editor_key(NamedKey::End);
            settle(&mut app);
            assert_eq!(
                app.editor.active().unwrap().selection.head,
                end,
                "End pass={pass}: {source:?}"
            );
            app.press_editor_key(NamedKey::ArrowRight);
            settle(&mut app);
            assert_eq!(
                app.editor.active().unwrap().selection.head,
                source[..source.find("下一段").unwrap()].chars().count(),
                "ArrowRight pass={pass}: {source:?}"
            );
            assert!(app.ime.cursor.is_some());
            app.press_editor_key(NamedKey::ArrowLeft);
            settle(&mut app);
            assert_eq!(
                app.editor.active().unwrap().selection.head,
                end,
                "ArrowLeft pass={pass}: {source:?}"
            );
            app.press_editor_key(NamedKey::Home);
            settle(&mut app);
            assert_eq!(
                app.editor.active().unwrap().selection.head,
                start,
                "Home pass={pass}: {source:?}"
            );
            assert!(app.ime.cursor.is_some());
        }
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn generated_inline_text_keeps_a_caret_after_entering_live_preview() {
    for (source, rendered) in [(":tada:\n", "🎉"), ("&amp;\n", "&")] {
        let (mut app, dir) = live_doc("md-generated-inline-map", source);
        app.select(0, 0);
        app.start_live_editing();
        settle(&mut app);
        assert_eq!(
            crate::app::preview::markdown::laid::full_text(&app)
                .unwrap()
                .trim(),
            rendered
        );
        assert!(
            app.preview
                .markdown
                .layout
                .as_ref()
                .unwrap()
                .caret_point(0)
                .is_some()
        );
        assert!(app.ime.cursor.is_some());
        app.ime.preedit = "中".into();
        paint(&mut app);
        assert_eq!(
            crate::app::preview::markdown::laid::full_text(&app)
                .unwrap()
                .trim(),
            format!("中{rendered}")
        );
        assert!(app.ime.cursor.is_some());
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
