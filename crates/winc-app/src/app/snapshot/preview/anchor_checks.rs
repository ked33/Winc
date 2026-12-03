//! 链接有效性取自完整解析结果，不受分帧排版、折叠或解析暂时落后影响。

use super::*;
use crate::app::preview::markdown::{laid, links::Broken};

#[test]
fn custom_anchor_checks_do_not_need_layout_or_match_code_samples() {
    let source = "[分类](#category-2)\n\n\
        <a id=\"category-2\"></a>\n\n## 第二类\n\n\
        <a name=\"Legacy-ID\"></a>\n\n旧名称\n\n\
        > <a id=\"quoted\"></a>引用目标\n\n\
        - <a id=\"listed\"></a>列表目标\n\n\
        <a id=\"章节\"></a>\n\n中文目标\n\n\
        ```html\n<a id=\"code-only\"></a>\n```\n";
    let (mut app, dir) = live_doc("md-anchor-check-without-layout", source);
    // 首次排版的远处块没有锚点；完全移出布局可确定性验证检查不依赖已排出的内容。
    let layout = app.preview.markdown.layout.take();
    app.preview.markdown.links = Default::default();
    for url in [
        "#category-2",
        "#CATEGORY-2",
        "#legacy-id",
        "#quoted",
        "#listed",
        "#%E7%AB%A0%E8%8A%82",
        "#第二类",
        "#FN-1",
        "#%66n-1",
        "#FNREF-1",
        "#%66nref-1",
    ] {
        assert_eq!(app.check_markdown_link(url), None, "{url}");
    }
    for url in ["#missing", "#code-only"] {
        assert_eq!(app.check_markdown_link(url), Some(Broken::Heading), "{url}");
    }
    // 尚无解析结果时也不能沿用上一轮的失效提示；结果到达后仍识别真正缺失的目标。
    let parsed = app.preview.markdown.parsed.take();
    assert_eq!(app.check_markdown_link("#missing"), None);
    app.preview.markdown.parsed = parsed;
    assert_eq!(app.check_markdown_link("#missing"), Some(Broken::Heading));
    app.preview.markdown.layout = layout;
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn custom_anchors_in_folded_sections_remain_valid() {
    let source = "[目标](#inside)\n\n# Fold\n\n<a id=\"inside\"></a>\n\n\
        ## Target\n\n隐藏的正文\n\n# After\n\n末尾\n";
    let (mut app, dir) = live_doc("md-folded-anchor-check", source);
    app.toggle_heading_fold("fold");
    settle(&mut app);
    assert!(!laid::full_text(&app).unwrap().contains("隐藏的正文"));
    app.preview.markdown.links = Default::default();
    assert_eq!(app.check_markdown_link("#inside"), None);
    assert_eq!(app.check_markdown_link("#target"), None);
    assert_eq!(app.check_markdown_link("#missing"), Some(Broken::Heading));
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn anchor_checks_follow_edits_and_wait_for_the_current_parse() {
    let source = "[稍后添加](#later)\n\n# Start\n\n正文\n";
    let (mut app, dir) = live_doc("md-anchor-check-revisions", source);
    assert_eq!(app.check_markdown_link("#later"), Some(Broken::Heading));
    let doc = app.editor.active_mut().unwrap();
    doc.selection = winc_core::Selection::point(doc.text().rope().unwrap().len_chars());
    app.run(Command::Insert(
        "\n<a id=\"later\"></a>\n\n## 新目标\n".to_owned(),
    ));
    assert_ne!(
        app.preview.markdown.checked,
        Some(app.editor.active().unwrap().revision)
    );
    assert_eq!(app.check_markdown_link("#later"), None);
    assert_eq!(app.check_markdown_link("#missing"), None);
    settle(&mut app);
    assert_eq!(app.check_markdown_link("#later"), None);
    assert_eq!(app.check_markdown_link("#missing"), Some(Broken::Heading));

    app.run(Command::Undo);
    assert_eq!(app.check_markdown_link("#later"), None);
    settle(&mut app);
    assert_eq!(app.check_markdown_link("#later"), Some(Broken::Heading));
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_valid_custom_anchor_still_opens_with_command_click() {
    let before = "用于让目标处于视口之外的正文。\n\n".repeat(35);
    let after = "目标之后的正文保留滚动空间。\n\n".repeat(20);
    let source = format!(
        "[跳到第二类](#category-2)\n\n# Start\n\n{before}\
         <a id=\"category-2\"></a>\n\n## 第二类\n\n{after}"
    );
    let (mut app, dir) = live_doc("md-custom-anchor-command-click", &source);
    assert_eq!(app.check_markdown_link("#category-2"), None);
    let target = laid::anchor_box(&app, "category-2").unwrap().0;
    assert!(target > app.preview.markdown.area.h);
    let rect = app
        .hits
        .markdown_links
        .iter()
        .find(|(_, url)| url == "#category-2")
        .map(|(rect, _)| *rect)
        .expect("顶部链接可点击");
    command_click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    settle(&mut app);
    assert!((app.preview.markdown.scroll() - target).abs() < 1.0);
    assert_eq!(app.check_markdown_link("#category-2"), None);
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}
