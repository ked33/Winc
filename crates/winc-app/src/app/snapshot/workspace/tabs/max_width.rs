//! 标签最大宽度对单双行布局、提示和文档标题的影响。

use super::*;

#[test]
fn explicit_tab_max_width_caps_single_and_wrapped_tabs_and_preserves_full_titles() {
    for wrap in [false, true] {
        let mut app = blank_app(false);
        app.config.ui_animations = Some(false);
        app.config.wrap_tabs = Some(wrap);
        app.config.tab_max_width = Some(120);
        let title = "标题👍🏽e\u{301}-long-filename-without-an-ellipsis.txt";
        for i in 0..12 {
            let index = app.editor.new_untitled();
            app.editor.documents[index].title = Some(format!("{i}-{title}"));
        }
        app.frame.renderer = Some(offscreen(&app, (620.0, 640.0), SCALE));
        paint(&mut app);
        assert!(app.tabs.widths.iter().all(|&width| width <= 120.0));
        assert_eq!(app.tabs.layout.wrapped, wrap);
        assert!(app.hits.tabs.iter().all(|hit| hit.elided));
        let hit = app.hits.tabs.last().unwrap();
        let id = app.editor.documents[hit.index].id;
        let full = app.editor.documents[hit.index].name().into_owned();
        let point = (hit.tab.x + 20.0, hit.tab.y + hit.tab.h / 2.0);
        app.on_mouse_move(point.0, point.1);
        let (_, tip) = crate::view::tests::tooltip(&app).unwrap();
        assert_eq!(tip, full);
        assert_eq!(
            app.editor.document(id).unwrap().name().as_ref(),
            full.as_str()
        );
    }
}

#[test]
fn unset_or_zero_tab_max_width_retains_the_current_unlimited_width_policy() {
    for max in [None, Some(0)] {
        let mut app = blank_app(false);
        app.config.tab_max_width = max;
        for _ in 0..3 {
            let index = app.editor.new_untitled();
            app.editor.documents[index].title = Some("W".repeat(120));
        }
        app.frame.renderer = Some(offscreen(&app, (620.0, 640.0), SCALE));
        paint(&mut app);
        assert!(app.tabs.widths[0] > TAB_WIDTH_MAX);
    }
}

#[test]
fn automatically_named_tabs_and_their_tooltips_do_not_inherit_a_generated_ellipsis() {
    let mut app = blank_app(false);
    app.config.ui_animations = Some(false);
    app.config.tab_max_width = Some(100);
    app.new_file();
    let text = "abcdefghijklmnopqrstuvwxyz👍🏽e\u{301}-full-draft-title";
    app.run(winc_editor::Command::Insert(text.into()));
    // 通用文档名称的既有语义保持原样，标签与提示使用未加入标记的原文名称。
    assert!(app.editor.active().unwrap().name().ends_with('…'));
    paint(&mut app);
    let hit = app.hits.tabs[0];
    assert!(hit.elided);
    app.on_mouse_move(hit.tab.x + 20.0, hit.tab.y + hit.tab.h / 2.0);
    let (_, tip) = crate::view::tests::tooltip(&app).unwrap();
    assert_eq!(tip, text);
    assert!(!tip.contains('…'));
}
