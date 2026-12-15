//! 大型正文目录按条目排版，全文字符索引与导航不依赖屏外绘制项。

use super::*;
use crate::app::preview::markdown::laid;
use winc_preview::markdown::syntax::CONTENTS;
use winc_typeset::Item;

fn document(count: usize, suffix: &str) -> String {
    let headings: String = (0..count)
        .map(|i| format!("## Entry {i:04}{suffix}\n\n"))
        .collect();
    format!("[TOC]\n\n{headings}")
}

fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn finish(app: &mut App) {
    app.wait_for_markdown();
    app.preview.markdown.catch_up.budget = None;
    for _ in 0..8 {
        draw_once(app);
        if app
            .preview
            .markdown
            .layout
            .as_ref()
            .is_some_and(|layout| !layout.pending() && !layout.incomplete())
        {
            return;
        }
    }
    panic!("目录视口完成后不应持续排版远处条目");
}

fn open(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("CONTENTS.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    paint(&mut app);
    // 分栏预览不把文件开头的目录标记作为活动源码叶段。
    app.set_preview_mode(PreviewMode::Split);
    finish(&mut app);
    (app, dir)
}

fn layout(app: &App) -> &laid::Laid {
    app.preview.markdown.layout.as_ref().unwrap()
}

fn contents_links(app: &App) -> Vec<String> {
    let mut links: Vec<_> = layout(app).blocks[0]
        .block
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Link { url, .. } if url.starts_with(CONTENTS) => Some(url.to_string()),
            _ => None,
        })
        .collect();
    links.sort_unstable();
    links.dedup();
    links
}

#[test]
fn a_large_contents_keeps_full_text_and_only_materializes_the_current_window() {
    let text = document(1724, "");
    let (mut app, dir) = open("md-virtual-toc-window", &text);
    assert!(layout(&app).virtual_tocs.contains_key(&0));
    assert!(!layout(&app).work.contains_key(&0));
    let initial = contents_links(&app);
    assert!(!initial.is_empty());
    assert!(initial.len() < 1724 / 4, "首屏不应精排整份目录");
    let target = "Entry 1500";
    let url = format!("{CONTENTS}entry-1500");
    assert!(!initial.contains(&url));

    let all = laid::full_text(&app).unwrap();
    assert_eq!(all.matches(target).count(), 2, "目录和正文各保留一次");
    let chars = layout(&app).chars();
    app.markdown_select_all();
    assert_eq!(app.markdown_selected_text().as_deref(), Some(all.as_str()));
    assert_eq!(
        app.markdown_find_doc()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string(),
        all
    );

    // 额外静止帧不应逐渐物化屏外目录，全文选择也不能迫使整份目录精排。
    for _ in 0..4 {
        draw_once(&mut app);
        assert!(!layout(&app).pending());
        assert_eq!(contents_links(&app), initial);
    }

    let from = all[..all.find(target).unwrap()].chars().count();
    let to = from + target.chars().count();
    app.select_in_markdown(from, to);
    finish(&mut app);
    assert_eq!(app.preview.markdown.selection, Some((from, to)));
    assert_eq!(app.markdown_selected_text().as_deref(), Some(target));
    assert_eq!(laid::full_text(&app).as_deref(), Some(all.as_str()));
    assert_eq!(layout(&app).chars(), chars);
    let distant = contents_links(&app);
    assert!(distant.contains(&url), "查找远处目录项后应补齐它的链接");
    assert!(distant.len() < 1724 / 4);
    assert!(!distant.contains(&format!("{CONTENTS}entry-0000")));
    let link = app
        .hits
        .markdown_links
        .iter()
        .position(|(_, link, ..)| link == &url)
        .expect("查找目标的目录链接应位于视口内");
    assert!(app.markdown_link_is_control(link));

    app.open_markdown_link(link);
    finish(&mut app);
    let heading = laid::anchor_box(&app, "entry-1500").unwrap().0;
    assert!((app.preview.markdown.scroll() - heading).abs() < 1.0);
    assert_eq!(laid::full_text(&app).as_deref(), Some(all.as_str()));
    assert_eq!(doc_text(&app), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn contents_virtualization_rebuilds_for_width_changes_and_leaves_small_lists_alone() {
    let small = document(4, "");
    let (app, dir) = open("md-virtual-toc-small", &small);
    assert!(layout(&app).virtual_tocs.is_empty());
    assert_eq!(contents_links(&app).len(), 4);
    let _ = std::fs::remove_dir_all(&dir);

    let suffix = "：用于检验标题折行与完整文字索引。".repeat(4);
    let text = document(200, &suffix);
    let (mut app, dir) = open("md-virtual-toc-resize", &text);
    app.frame.renderer = Some(offscreen(&app, (1800.0, SIZE.1), SCALE));
    app.relayout();
    finish(&mut app);
    let all = laid::full_text(&app).unwrap();
    let width = layout(&app).key.width;
    let height = layout(&app).blocks[0].block.height;
    assert!(layout(&app).virtual_tocs.contains_key(&0));

    app.frame.renderer = Some(offscreen(&app, (800.0, SIZE.1), SCALE));
    app.relayout();
    app.clamp_scroll();
    finish(&mut app);
    assert!(layout(&app).key.width < width);
    assert!(layout(&app).blocks[0].block.height > height);
    assert!(layout(&app).virtual_tocs.contains_key(&0));
    assert!(!layout(&app).work.contains_key(&0));
    assert_eq!(laid::full_text(&app).as_deref(), Some(all.as_str()));
    assert!(!contents_links(&app).is_empty());
    assert_eq!(doc_text(&app), text);

    // 标题改动必须重建生成目录的逻辑文字和链接，不能沿用同一槽位中的旧索引。
    let old = "Entry 0000";
    let first = text[..text.find(old).unwrap()].chars().count();
    app.select(first, first + old.chars().count());
    app.run(winc_editor::Command::Insert("ChangedFirstHeading".into()));
    finish(&mut app);
    app.scroll_markdown_to(0.0);
    finish(&mut app);
    let changed = laid::full_text(&app).unwrap();
    assert_eq!(changed.matches("ChangedFirstHeading").count(), 2);
    assert!(!changed.contains(old));
    let updated = format!(
        "{CONTENTS}{}",
        winc_preview::markdown::slug(&format!("ChangedFirstHeading{suffix}"))
    );
    assert!(contents_links(&app).contains(&updated));
    assert_eq!(doc_text(&app), text.replacen(old, "ChangedFirstHeading", 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn measuring_distant_contents_rows_preserves_split_preview_position() {
    // 窄拉丁字母的真实宽度与廉价估计不同，补排远处条目时会校正目录总高。
    let text = document(300, &"i".repeat(160));
    let (mut app, dir) = open("md-virtual-toc-split-anchor", &text);
    let offset = {
        let block = &layout(&app).blocks[0].block;
        block.text[..block.text.find("Entry 0200").unwrap()]
            .chars()
            .count()
    };
    let top = layout(&app).virtual_tocs[&0].offset_top(offset) + layout(&app).pad;
    app.scroll_markdown_to(top + 3.0);
    let source_line = app.editor.active().unwrap().scroll_line;
    let before = layout(&app).blocks[0].block.height;
    finish(&mut app);
    assert_ne!(layout(&app).blocks[0].block.height, before);
    assert_eq!(app.editor.active().unwrap().scroll_line, source_line);
    let corrected = layout(&app).virtual_tocs[&0].offset_top(offset) + layout(&app).pad;
    assert!(
        (app.preview.markdown.scroll() - corrected - 3.0).abs() < 1.0,
        "条目补排后应保持项内偏移：scroll={} corrected={corrected} source_line={source_line} synced={:?}",
        app.preview.markdown.scroll(),
        app.preview.markdown.synced,
    );
    let synced = app.preview.markdown.synced.unwrap();
    assert_eq!(synced.1, source_line);
    assert_eq!(
        synced.2,
        layout(&app).height() - app.preview.markdown.area.h
    );

    // 真正滚动源码仍须带动右侧预览，不能把目录补偿当成永久锁定同步。
    let scroll = app.preview.markdown.scroll();
    app.scroll_text_to(200.0);
    let moved_line = app.editor.active().unwrap().scroll_line;
    assert_ne!(moved_line, source_line);
    finish(&mut app);
    assert_eq!(app.preview.markdown.synced.unwrap().1, moved_line);
    assert!((app.preview.markdown.scroll() - scroll).abs() > 100.0);
    assert_eq!(doc_text(&app), text);
    let _ = std::fs::remove_dir_all(&dir);
}
