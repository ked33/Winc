//! Markdown 预览的测试：各类块的排版、目录、链接和滚动。

use super::*;

#[test]
fn markdown_files_get_the_three_way_switch() {
    use crate::app::input::context_menu::{MenuCommand, MenuEntry};

    let lock_button = |app: &App| {
        app.hits
            .status
            .iter()
            .find_map(|&(rect, item)| (item == StatusItem::ReadOnly).then_some(rect))
            .expect("源码、分栏和预览都应保留只读开关")
    };
    let (mut app, dir) = readme("md-modes", false, PreviewMode::Split);
    lock_button(&app);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.preview_mode(), PreviewMode::Split);
    assert!(doc.shows_text() && !doc.readonly);
    assert_eq!(app.layout.preview, Rect::default());
    // 右边是预览：绘制在分栏的右半边，已完成排版并记录链接。
    assert_eq!(app.preview.markdown.area, app.layout.split);
    assert!(app.preview.markdown.height > app.preview.markdown.area.h);
    assert!(app.hits.markdown_links.len() >= 2);
    // 图片已读取，并按显示大小绘制。
    assert!(matches!(
        app.preview.markdown.images.values().next(),
        Some(crate::app::preview::markdown::ImageSlot::Ready { pixels, .. }) if !pixels.is_empty()
    ));

    // 只看预览：整个编辑区，不显示源代码，但可以直接编辑；切回源代码后仍可正常编辑。
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let doc = app.editor.active().unwrap();
    assert!(!doc.readonly && !doc.shows_text() && doc.edits_text());
    assert!(app.markdown_live());
    assert_eq!(app.preview.markdown.area, app.layout.editor);
    // 只看预览时点击直接切换临时锁，不能改动文档本身的只读状态。
    for locked in [true, false] {
        let rect = lock_button(&app);
        super::click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
        settle(&mut app);
        let doc = app.editor.active().unwrap();
        assert_eq!(doc.is_preview_locked(), locked);
        assert!(!doc.is_locked());
        assert_eq!(app.markdown_live(), !locked);
        lock_button(&app);
    }
    app.set_preview_mode(PreviewMode::Source);
    paint(&mut app);
    assert!(!app.editor.active().unwrap().readonly);
    assert_eq!(app.preview.markdown.area, Rect::default());
    // 源码模式仍由菜单锁定整份文档。
    for locked in [true, false] {
        let rect = lock_button(&app);
        super::click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
        let menu = app.overlays.context_menu.as_ref().expect("只读菜单");
        let command = MenuCommand::ReadOnly(locked);
        assert!(menu.entries.contains(&MenuEntry::Item(command, true)));
        app.run_menu_command(command);
        paint(&mut app);
        assert_eq!(app.editor.active().unwrap().is_locked(), locked);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tab_nests_list_items_in_the_preview() {
    use winit::keyboard::{Key, NamedKey};
    let tab = Key::Named(NamedKey::Tab);

    let (mut app, dir) = live_doc("md-tab", "- 一\n- 二\n\n段落\n");
    put_caret(&mut app, "二", true);
    assert!(app.markdown_key(&tab, false));
    assert_eq!(with_caret(&app), "- 一\n  - 二|\n\n段落\n");
    settle(&mut app);
    app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
    assert!(app.markdown_key(&tab, false));
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
    assert_eq!(with_caret(&app), "- 一\n- 二|\n\n段落\n");
    settle(&mut app);
    // 第一项无法缩进，也不向文字中插入空格。
    put_caret(&mut app, "一", false);
    assert!(app.markdown_key(&tab, false));
    assert_eq!(with_caret(&app), "- |一\n- 二\n\n段落\n");
    // 不是列表项时交给编辑区处理。
    put_caret(&mut app, "段落", true);
    assert!(!app.markdown_key(&tab, false));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tab_creates_an_empty_child_in_one_undoable_edit() {
    use winc_preview::markdown::Block;
    use winit::keyboard::{Key, NamedKey};

    let (mut app, dir) = live_doc("md-tab-empty-child", "测试文本\n\n- 键");
    put_caret(&mut app, "键", true);
    assert!(app.markdown_key(&Key::Named(NamedKey::Enter), false));
    assert_eq!(with_caret(&app), "测试文本\n\n- 键\n- |");
    assert!(app.markdown_key(&Key::Named(NamedKey::Tab), false));
    assert_eq!(with_caret(&app), "测试文本\n\n- 键\n\n  - |");
    settle(&mut app);

    let parsed = app.preview.markdown.parsed.as_ref().unwrap();
    let Block::List(None, items) = &parsed.blocks[1] else {
        panic!("{:?}", parsed.blocks);
    };
    assert!(matches!(
        items[0].blocks.as_slice(),
        [Block::Paragraph(text), Block::List(None, children)]
            if text.text == "键" && children.len() == 1 && !children[0].bare
    ));
    assert!(
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .caret_point(app.live_caret_source().unwrap())
            .is_some()
    );

    app.run(Command::Undo);
    assert_eq!(with_caret(&app), "测试文本\n\n- 键\n- |");
    app.run(Command::Redo);
    assert_eq!(with_caret(&app), "测试文本\n\n- 键\n\n  - |");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tab_separates_empty_children_only_when_needed() {
    use winit::keyboard::{Key, NamedKey};
    let tab = Key::Named(NamedKey::Tab);
    for (source, expected) in [
        ("* 父\n* ", "* 父\n\n  * |"),
        ("+ 父\n+ ", "+ 父\n\n  + |"),
        ("1) 父\n2) ", "1) 父\n\n   1) |"),
        ("> > - 父\r\n> > - ", "> > - 父\r\n> >\r\n> >   - |"),
        ("- 外层\n  - 父\n  - ", "- 外层\n  - 父\n\n    - |"),
        ("- 父\n\n- ", "- 父\n\n  - |"),
        ("- 父\n  - 子\n- ", "- 父\n  - 子\n  - |"),
        ("- # 父\n- ", "- # 父\n  - |"),
    ] {
        let (mut app, dir) = live_doc("md-tab-empty-child-context", source);
        let end = source.chars().count();
        app.select(end, end);
        assert!(app.markdown_key(&tab, false), "{source:?}");
        assert_eq!(with_caret(&app), expected, "{source:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn arrows_skip_the_blank_lines_between_blocks() {
    use winit::keyboard::{Key, NamedKey};

    // 多出的空行显示为空段落，光标停在上面，见 `blank_lines`。
    let (mut app, dir) = live_doc("md-gap", "甲\n\n乙\n");
    put_caret(&mut app, "甲", true);
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowRight), false));
    assert_eq!(with_caret(&app), "甲\n\n|乙\n");
    settle(&mut app);
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowLeft), false));
    assert_eq!(with_caret(&app), "甲|\n\n乙\n");
    settle(&mut app);
    // 块内的逐字移动交给编辑区。
    assert!(!app.markdown_key(&Key::Named(NamedKey::ArrowLeft), false));
    // 文末之后没有块：停在空行上（交给编辑区）。
    put_caret(&mut app, "乙", true);
    assert!(!app.markdown_key(&Key::Named(NamedKey::ArrowRight), false));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pasting_urls_and_spreadsheet_cells_rewrites_them() {
    let (mut app, dir) = live_doc("md-paste-link", "见文档。\n\n`代码`\n\n```\n块\n```\n");
    let select = |app: &mut App, needle: &str| {
        let text = doc_text(app);
        let byte = text.find(needle).unwrap();
        let doc = app.editor.active_mut().unwrap();
        let rope = doc.text().rope().unwrap();
        let (a, b) = (
            rope.byte_to_char(byte),
            rope.byte_to_char(byte + needle.len()),
        );
        doc.selection = winc_core::Selection::new(a, b);
    };
    select(&mut app, "文档");
    assert_eq!(
        app.markdown_paste(" https://a.dev/x\n").as_deref(),
        Some("[文档](https://a.dev/x)")
    );
    assert_eq!(
        app.markdown_paste("https://a.dev/(1)").as_deref(),
        Some("[文档](<https://a.dev/(1)>)")
    );
    // 不是网址、没有选区、在行内代码或代码块中时按普通方式粘贴。
    assert!(app.markdown_paste("文字").is_none());
    assert!(app.markdown_paste("https://a.dev x").is_none());
    select(&mut app, "代码");
    assert!(app.markdown_paste("https://a.dev").is_none());
    select(&mut app, "块");
    assert!(app.markdown_paste("https://a.dev").is_none());
    put_caret(&mut app, "见", true);
    assert!(app.markdown_paste("https://a.dev").is_none());
    // 切换回源代码：预览已释放解析结果，按围栏判断代码块。
    app.set_preview_mode(PreviewMode::Source);
    settle(&mut app);
    assert!(app.preview.markdown.parsed.is_none() && app.preview.markdown.layout.is_none());
    select(&mut app, "块");
    assert!(app.markdown_paste("https://a.dev").is_none());
    select(&mut app, "文档");
    assert!(app.markdown_paste("https://a.dev").is_some());

    // 没有选区时图片网址写成图片，表格单元格写成单独成块的表格。
    put_caret(&mut app, "见文档。", true);
    let image = app.markdown_paste("https://a.dev/shot.PNG?raw=1");
    assert_eq!(image.as_deref(), Some("![](https://a.dev/shot.PNG?raw=1)"));
    assert!(app.markdown_paste("https://a.dev/page").is_none());
    let table = app.markdown_paste("名称\t数量\n苹果\t3\n");
    let expected = "\n\n| 名称 | 数量 |\n| --- | --- |\n| 苹果 | 3 |";
    assert_eq!(table.as_deref(), Some(expected));

    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归（#426）：从别的编辑器复制几百行粘贴到 Markdown 文档里，只粘贴进前面几十行。剪贴板里的
/// HTML 片段被写入的程序截短（片段范围按字符计算，内容含中文时结尾提前），转换后的代码块代替了
/// 完整的纯文本。HTML 只是纯文本的开头一段时改用纯文本；完整的照常写成代码块。
#[test]
fn a_cut_short_html_copy_pastes_the_whole_text() {
    let (mut app, dir) = live_doc("md-paste-cut", "前文\n");
    put_caret(&mut app, "前文", true);
    let lines: Vec<String> = (1..=300)
        .map(|i| format!("let x{i} = \"第{i}行\";"))
        .collect();
    let text = lines.join("\n");
    let html = |count: usize| format!("<pre>{}</pre>", lines[..count].join("\n"));
    app.clipboard.copied = Some(text.clone());
    // 截短的片段没有结束标签。
    app.clipboard.copied_html = Some(html(40).trim_end_matches("</pre>").to_owned());
    app.paste();
    assert!(doc_text(&app).ends_with(&format!("{text}\n")));
    assert!(!doc_text(&app).contains("```"));

    app.run(winc_editor::Command::Insert("\n\n".into()));
    app.clipboard.copied_html = Some(html(300));
    app.paste();
    assert!(doc_text(&app).ends_with(&format!("```\n{text}\n```\n")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 预览左侧有标题指示条，每个标题一条；鼠标停留满延时后标题列表在原处展开，点击一项滚动到该标题。
/// 分栏时正文同样为指示条留出位置。
#[test]
fn the_preview_shows_a_heading_indicator() {
    use crate::app::preview::markdown::TocTarget;

    let (mut app, dir) = readme("md-toc", false, PreviewMode::Preview);
    app.config.markdown_toc = Some(true);
    settle(&mut app);
    assert_eq!(app.hits.markdown_toc_tops.len(), 2);
    let find = |app: &App, target| {
        app.hits
            .markdown_toc
            .iter()
            .find(|(_, t)| *t == target)
            .map(|h| h.0)
    };
    let bars = find(&app, TocTarget::Bars).unwrap();
    assert!(bars.w > 0.0 && bars.h > 0.0);
    assert!(find(&app, TocTarget::Heading(0)).is_none());

    // 指示条会为标题折叠列裁窄，使用实际命中区内的点；刚移入不展开，停留满延时后展开。
    let at = (bars.x + bars.w / 2.0, bars.y + bars.h / 2.0);
    app.on_mouse_move(at.0, at.1);
    paint(&mut app);
    assert!(matches!(app.pointer.hover, Hover::MarkdownToc(_)));
    assert!(find(&app, TocTarget::Heading(0)).is_none());
    rest_on_toc(&mut app, at.0, at.1);
    paint(&mut app);
    assert!(matches!(app.pointer.hover, Hover::MarkdownToc(_)));
    // 展开时第一行的横线落在指示条第一条的位置上（尚未滚动到任何标题），横线不跳动。指示条的
    // 范围比第一条高出 8，第一条粗 1.5。
    let first = find(&app, TocTarget::Heading(0)).unwrap();
    assert_eq!(first.y + first.h / 2.0, bars.y + 8.0 + 0.75);
    // 列表覆盖指示条展开；鼠标停在列表里两行之间的空白处时列表不收起。
    let row = find(&app, TocTarget::Heading(1)).unwrap();
    let card = app.hits.markdown_toc.iter().rev().nth(1).unwrap().0;
    assert!(card.contains(at.0, at.1));
    app.on_mouse_move(card.x + 1.0, row.y);
    paint(&mut app);
    assert!(find(&app, TocTarget::Heading(1)).is_some());

    click(&mut app, (row.x + 20.0, row.y + row.h / 2.0));
    let max = (app.preview.markdown.height - app.preview.markdown.area.h).max(0.0);
    assert_eq!(
        app.preview.markdown.scroll(),
        app.hits.markdown_toc_tops[1].min(max)
    );
    paint(&mut app);
    assert_eq!(app.preview.markdown.toc_current, Some(1));

    // 指示条位于正文和原文行号的左侧，不与二者重叠，也不超出预览区域。
    let left = app.preview.markdown.layout.as_ref().unwrap().left;
    let area = app.preview.markdown.area;
    // 列表展开着时卡片也记作 `Bars`，指示条本身总是最后一项。
    let bars = app.hits.markdown_toc.last().unwrap().0;
    assert!(
        bars.right() <= left - 8.0 && bars.x >= area.x,
        "{bars:?} {left}"
    );

    // 点击开头的标题后滚动到底：文末的标题无法滚动到顶部，当前所在的一节取屏幕里最后一个标题。
    app.press_toc(TocTarget::Heading(0));
    paint(&mut app);
    assert_eq!(app.preview.markdown.toc_current, Some(0));
    app.scroll_markdown_to(max);
    paint(&mut app);
    assert_eq!(app.preview.markdown.toc_current, Some(1));

    // 分栏时预览较窄：正文同样为指示条留出位置，二者不重叠。
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    let left = app.preview.markdown.layout.as_ref().unwrap().left;
    let area = app.preview.markdown.area;
    let bars = app.hits.markdown_toc.last().expect("分栏时也有指示条").0;
    assert!(bars.right() <= left && bars.x >= area.x, "{bars:?} {left}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 正文为标题指示条右移时，指示条与正文之间仍留出 20 逻辑像素；当前所在一节以外的各条平时
/// 较淡，鼠标移入指示条后加深，移出后恢复。
#[test]
fn the_heading_indicator_keeps_clear_of_the_text_and_deepens_on_hover() {
    use crate::app::preview::markdown::TocTarget;

    let (mut app, dir) = readme("md-toc-quiet", false, PreviewMode::Preview);
    app.config.markdown_toc = Some(true);
    // 正文铺满预览宽度时，左侧留白窄于指示条所需的位置，正文右移。不显示原文行号，指示条
    // 紧邻正文。
    app.config.markdown_text_width = Some(winc_config::TextWidth::Full);
    app.config.markdown_line_numbers = Some(false);
    settle(&mut app);
    let find = |app: &App| {
        let hit = app
            .hits
            .markdown_toc
            .iter()
            .find(|(_, t)| *t == TocTarget::Bars);
        hit.map(|h| h.0).unwrap()
    };
    let bars = find(&app);
    let left = app.preview.markdown.layout.as_ref().unwrap().left;
    // 指示条的范围在各条左右各宽出 8。
    assert!(left - (bars.right() - 8.0) >= 20.0, "{bars:?} {left}");

    // 第二个标题的一条（尚未读到）：范围比第一条高出 8，相邻两条相距 8，粗 1.5。
    let at = (bars.x + 8.0 + 4.0, bars.y + 8.0 + 8.0 + 0.75);
    let ink = |pixel: u32| (0..3).map(|i| 255 - (pixel >> (i * 8) & 0xff)).sum::<u32>();
    let rest = ink(pixel(&app, at));
    app.on_mouse_move(bars.x + 4.0, bars.y + 4.0);
    paint(&mut app);
    assert!(matches!(app.pointer.hover, Hover::MarkdownToc(_)));
    let hovered = ink(pixel(&app, at));
    assert!(hovered > rest && rest > 0, "{rest} → {hovered}");
    app.on_mouse_move(left + 40.0, bars.bottom() + 40.0);
    paint(&mut app);
    assert_eq!(ink(pixel(&app, at)), rest);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 截图：本仓库的 README 只看预览，滚动到第三个标题，鼠标停在标题指示条上；点击最后一个
/// 标题后正文中的底色。深浅两套配色。
#[test]
#[ignore]
fn shoot_preview_heading_indicator() {
    use crate::app::preview::markdown::TocTarget;

    for dark in [false, true] {
        let dir = sample_folder(if dark { "md-toc-dark" } else { "md-toc-light" });
        let path = dir.join("README.md");
        std::fs::write(&path, include_str!("../../../../../../README.md")).unwrap();
        let mut app = app_with(&path, dark);
        app.config.markdown_toc = Some(true);
        paint(&mut app);
        app.set_preview_mode(PreviewMode::Preview);
        settle(&mut app);
        let top = app.hits.markdown_toc_tops[2];
        app.scroll_markdown_to(top);
        paint(&mut app);
        shoot(&mut app, if dark { "md-toc-dark" } else { "md-toc-light" });
        let bars = app
            .hits
            .markdown_toc
            .iter()
            .find(|(_, t)| *t == TocTarget::Bars)
            .unwrap()
            .0;
        rest_on_toc(&mut app, bars.x + bars.w / 2.0, bars.y + bars.h / 2.0);
        paint(&mut app);
        let open = if dark {
            "md-toc-open-dark"
        } else {
            "md-toc-open-light"
        };
        shoot(&mut app, open);
        // 展开到一半：横线正从指示条滑向各行，卡片和文字淡入到一半。
        let at = crate::app::animation::TOC_FADE;
        app.preview.markdown.toc_fade = Some(crate::app::animation::Clock::frozen(at / 2, at));
        let half = if dark {
            "md-toc-opening-dark"
        } else {
            "md-toc-opening-light"
        };
        shoot(&mut app, half);
        app.preview.markdown.toc_fade = None;
        // 点击最后一个标题：滚动到底，它成为当前所在的一节，正文里的底色淡出到三成。
        let last = app.hits.markdown_toc_tops.len() - 1;
        app.press_toc(TocTarget::Heading(last));
        let at = crate::app::animation::TOC_FLASH;
        let clock = crate::app::animation::Clock::frozen(at * 3 / 10, at);
        app.preview.markdown.toc_flash = Some((last, clock));
        app.on_mouse_move(900.0, 400.0);
        paint(&mut app);
        let picked = if dark {
            "md-toc-picked-dark"
        } else {
            "md-toc-picked-light"
        };
        shoot(&mut app, picked);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// ←→ 不停留在预览中不显示的列表记号、引用标记里：从项的开头向左到上一行的末尾，向右到
/// 下一块内容的开头。
#[test]
fn arrows_skip_the_hidden_block_markers() {
    use winit::keyboard::{Key, NamedKey};
    let left = Key::Named(NamedKey::ArrowLeft);
    let right = Key::Named(NamedKey::ArrowRight);
    let (mut app, dir) = live_doc("md-hidden-markers", "- 一\n- 二\n  - 三\n\n> 引\n");
    for (needle, before, after) in [
        ("二", "- 一|\n- 二\n", "- 一\n- |二\n"),
        ("三", "- 二|\n  - 三\n", "- 二\n  - |三\n"),
        ("引", "  - 三|\n\n> 引\n", "  - 三\n\n> |引\n"),
    ] {
        put_caret(&mut app, needle, false);
        assert!(app.markdown_key(&left, false), "{needle}");
        settle(&mut app);
        assert!(with_caret(&app).contains(before), "{}", with_caret(&app));
        assert!(app.markdown_key(&right, false), "{needle}");
        settle(&mut app);
        assert!(with_caret(&app).contains(after), "{}", with_caret(&app));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 滚动预览时，悬停展开的标题列表和钉住的列表位置不变。
#[test]
fn the_heading_list_stays_put_while_the_preview_scrolls() {
    use crate::app::preview::markdown::TocTarget;

    let dir = sample_folder("md-toc-still");
    let path = dir.join("LONG.md");
    let text: String = (1..=8)
        .map(|i| format!("## 第 {i} 节\n\n{}\n\n", "正文。\n\n".repeat(30)))
        .collect();
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.markdown_toc = Some(true);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    // 列表展开时，卡片是最宽的 `Bars` 区域。
    let card = |app: &App| {
        (app.hits.markdown_toc.iter())
            .filter(|(_, t)| *t == TocTarget::Bars)
            .map(|(rect, _)| *rect)
            .max_by(|a, b| a.w.total_cmp(&b.w))
            .unwrap()
    };
    let scroll_to = |app: &mut App, heading: usize| {
        let top = app.hits.markdown_toc_tops[heading];
        app.scroll_markdown_to(top);
        paint(app);
        assert_eq!(app.preview.markdown.toc_current, Some(heading));
    };

    let bars = card(&app);
    rest_on_toc(&mut app, bars.x + 10.0, bars.y + 10.0);
    paint(&mut app);
    let opened = card(&app);
    assert!(opened.w > bars.w);
    for heading in [3, 6, 1] {
        scroll_to(&mut app, heading);
        assert_eq!(card(&app), opened, "{heading}");
    }
    // 收起后再次展开：位置按当时所在的一节重新确定。
    let area = app.preview.markdown.area;
    app.on_mouse_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
    paint(&mut app);
    assert_eq!(app.preview.markdown.toc_top, None);

    app.state.markdown_toc_pinned = true;
    settle(&mut app);
    let docked = card(&app);
    for heading in [5, 0, 7] {
        scroll_to(&mut app, heading);
        assert_eq!(card(&app), docked, "{heading}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn select_all_in_code_block_selects_code_first_then_document() {
    let md = "Intro prose.\n\n```rust\nlet a = 1;\nlet b = 2;\n```\n\nMiddle prose.\n\n```rust\nlet c = 3;\n```\n";
    let (mut app, dir) = live_doc("md-select-all-code", md);
    let layout = app.preview.markdown.layout.as_ref().unwrap();
    let full = layout.text(0, layout.chars());
    let offset = full.find("let a").unwrap();
    let from = full[..offset].chars().count();
    let to = from + "let a".chars().count();

    // 选区位于第一个代码块内：第一次全选仅选中该代码块。
    app.preview.markdown.selection = Some((from, to));
    app.markdown_select_all();
    assert_eq!(
        app.markdown_selected_text().as_deref(),
        Some("let a = 1;\nlet b = 2;")
    );

    // 已全选该代码块后再次全选：扩大到整篇文档。
    app.markdown_select_all();
    let whole = app.markdown_selected_text().unwrap();
    assert!(whole.contains("Intro prose."));
    assert!(whole.contains("let c = 3;"));

    // 选区位于正文中：直接全选整篇文档。
    app.preview.markdown.selection = Some((0, 5));
    app.markdown_select_all();
    assert_eq!(app.markdown_selected_text().as_deref(), Some(full.as_str()));

    let _ = std::fs::remove_dir_all(&dir);
}

fn split_markdown(text: &str) -> (App, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("split.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.set_preview_mode(PreviewMode::Split);
    app.wait_for_markdown();
    app.paint_now();
    (app, dir)
}

fn top_padding_markdown(mode: PreviewMode, width: f32) -> (App, tempfile::TempDir) {
    top_padding_markdown_with_text(
        mode,
        width,
        &format!(
            "# Heading\n\n{}",
            "Paragraph for preview padding.\n\n".repeat(60)
        ),
    )
}

fn top_padding_markdown_with_text(
    mode: PreviewMode,
    width: f32,
    text: &str,
) -> (App, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("top-padding.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.smooth_scrolling = Some(false);
    app.config.markdown_text_width = Some(winc_config::TextWidth::Full);
    app.config.markdown_source_line_numbers = Some(false);
    app.config.markdown_drag = Some(false);
    app.config.markdown_toc = Some(false);
    app.config.markdown_minimap = Some(true);
    app.config.minimap = Some(true);
    app.panels.sidebar.visible = false;
    app.frame.renderer = Some(offscreen(&app, (width, 720.0), SCALE));
    app.set_preview_mode(mode);
    settle(&mut app);
    (app, dir)
}

fn set_padding_find_query(app: &mut App, text: &str) {
    app.focus = Focus::Search;
    app.edit_field(|field| {
        field.select_all();
        if text.is_empty() {
            field.delete(crate::field::Unit::Char, false)
        } else {
            field.insert(text)
        }
    });
    settle(app);
}

#[test]
fn preview_find_draws_one_outline_across_powershell_tokens() {
    let text = "```pwsh\nmagpie provider set pirten responses=http://127.0.0.1:18886/v1\n```\n";
    let query = "sponses=http://127.";
    let start = text.find(query).unwrap();
    for locked in [false, true] {
        let (mut app, _dir) = top_padding_markdown_with_text(PreviewMode::Preview, 1200.0, text);
        if locked {
            app.toggle_read_only();
            settle(&mut app);
        }
        app.open_find(false, false);
        set_padding_find_query(&mut app, query);
        assert_eq!(app.bars.search.total_matches(), 1);
        assert!(app.bars.search.current_match().is_some());

        // 用实际排版求两端坐标，横扫文字中线。外侧必须有描边，等号、冒号等两侧不能有竖线。
        let md = &app.preview.markdown;
        let laid = md.layout.as_ref().unwrap();
        let (x0, y, h) = laid.caret_point(start).unwrap();
        let (x1, end_y, _) = laid.caret_point(start + query.len()).unwrap();
        assert_eq!(y, end_y);
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let row = ((md.area.y + y + h * 0.5 - md.scroll()) * SCALE) as usize;
        let yellow = Color::hex(0xffff00);
        let has_border = |a: f32, b: f32| {
            let left = ((laid.left + a) * SCALE) as usize;
            let right = ((laid.left + b) * SCALE) as usize;
            (left..right).any(|x| near(image.pixels[row * image.width as usize + x], yellow))
        };
        assert!(has_border(x0 - 3.0, x0 + 1.0), "locked={locked}");
        assert!(has_border(x1 - 1.0, x1 + 3.0), "locked={locked}");
        assert!(!has_border(x0 + 2.0, x1 - 2.0), "locked={locked}");
    }
}

#[test]
fn preview_starts_at_the_minimap_top_and_preserves_side_and_bottom_padding() {
    for (mode, width, side) in [
        (PreviewMode::Preview, 1000.0, 32.0),
        (PreviewMode::Preview, 690.0, 20.0),
        (PreviewMode::Split, 1600.0, 32.0),
        (PreviewMode::Split, 1000.0, 20.0),
    ] {
        let (app, _dir) = top_padding_markdown(mode, width);
        let area = app.preview.markdown.area;
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert_eq!(area.w >= 600.0, side == 32.0);
        assert_eq!(laid.pad, 0.0);
        assert_eq!(laid.bottom_pad, side);
        assert_eq!(laid.tops[0], 0.0);
        assert_eq!(area.y, app.layout.tabs.bottom());
        assert_eq!(area.y, app.layout.editor.y);
        let minimap = if mode == PreviewMode::Preview {
            app.layout.markdown_minimap
        } else {
            app.layout.minimap
        };
        assert!(minimap.w > 0.0 && minimap.h > 0.0);
        assert_eq!(area.y + laid.pad, minimap.y);
        let expected_width = (area.w - 2.0 * side).floor();
        assert_eq!(laid.key.width, expected_width);
        assert_eq!(
            laid.left,
            (area.x + (area.w - expected_width) / 2.0).round()
        );

        // 首标题仍实际绘制在正文顶部，横向留白中的背景不能被当成标题像素。
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let width = image.width as usize;
        let top = (area.y * SCALE) as usize;
        let bottom = top + (laid.blocks[0].block.height * SCALE) as usize;
        let x = (laid.left * SCALE) as usize
            ..((laid.left + 150.0).min(area.right() - side) * SCALE) as usize;
        let background = image.pixels[top * width + ((area.x + 2.0) * SCALE) as usize];
        assert!(
            (top..bottom).any(|y| { x.clone().any(|x| image.pixels[y * width + x] != background) })
        );
    }
}

#[test]
fn find_only_insets_the_preview_top_and_closing_it_restores_zero_padding() {
    for (width, side) in [(1000.0, 32.0), (690.0, 20.0)] {
        let (mut app, _dir) = top_padding_markdown(PreviewMode::Preview, width);
        let area = app.preview.markdown.area;
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let (left, text_width) = (laid.left, laid.key.width);
        app.open_find(false, false);
        settle(&mut app);
        assert!(app.bars.search.query.is_empty());
        assert!(app.bars.search.current_match().is_none());
        assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
        for missing in ["not-present", ""] {
            set_padding_find_query(&mut app, missing);
            assert!(app.bars.search.current_match().is_none());
            assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
        }
        app.bars.search.regex = true;
        set_padding_find_query(&mut app, "[");
        assert!(app.bars.search.current_match().is_none());
        assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
        app.bars.search.regex = false;
        for _ in 0..3 {
            set_padding_find_query(&mut app, "Heading");
            assert!(app.bars.search.current_match().is_some());
            assert!(app.find_top_inset_active());
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            let inset = (app.layout.search.bottom() - area.y + 8.0).max(0.0);
            assert!(inset > 0.0);
            assert_eq!(app.preview.markdown.area, area);
            assert_eq!(laid.pad, inset);
            assert_eq!(laid.bottom_pad, side);
            assert_eq!((laid.left, laid.key.width), (left, text_width));
            set_padding_find_query(&mut app, "Paragraph");
            let (start, _) = app.bars.search.current_match().unwrap();
            assert!(app.editor.active().unwrap().row_at(start) > 0);
            assert!(!app.find_top_inset_active());
            assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
            app.close_search();
            settle(&mut app);
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            assert_eq!(laid.pad, 0.0);
            assert_eq!(laid.bottom_pad, side);
            assert_eq!((laid.left, laid.key.width), (left, text_width));
            app.open_find(false, false);
            settle(&mut app);
        }
        app.close_search();
    }
}

#[test]
fn preview_find_padding_follows_the_current_result_and_toolbar_height() {
    let text = format!(
        "# needle\n\n{}needle later\n",
        "Plain paragraph.\n\n".repeat(40)
    );
    let (mut app, _dir) = top_padding_markdown_with_text(PreviewMode::Preview, 1000.0, &text);
    app.open_find(false, false);
    set_padding_find_query(&mut app, "needle");
    let first = app.bars.search.current_match().unwrap();
    assert_eq!(first, (2, 8));
    let area = app.preview.markdown.area;
    let first_padding = app.preview.markdown.layout.as_ref().unwrap().pad;
    let first_bar_height = app.layout.search.h;
    assert!(first_padding > 0.0 && app.find_top_inset_active());

    app.open_search(true);
    settle(&mut app);
    assert!(app.bars.find.replace_open);
    assert!(app.layout.search.h > first_bar_height);
    assert_eq!(app.bars.search.current_match(), Some(first));
    assert_eq!(
        app.preview.markdown.layout.as_ref().unwrap().pad,
        app.layout.search.bottom() - area.y + 8.0
    );
    assert_eq!(
        app.preview.markdown.layout.as_ref().unwrap().bottom_pad,
        32.0
    );

    app.find_next(false);
    settle(&mut app);
    let later = app.bars.search.current_match().unwrap();
    assert!(later.0 > first.0);
    assert!(app.editor.active().unwrap().row_at(later.0) > 0);
    assert!(!app.find_top_inset_active());
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
    app.find_next(true);
    settle(&mut app);
    assert_eq!(app.bars.search.current_match(), Some(first));
    assert!(app.find_top_inset_active());
    assert!(app.preview.markdown.layout.as_ref().unwrap().pad > first_padding);
    app.close_search();
    settle(&mut app);
    assert!(!app.find_top_inset_active());
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
}

#[test]
fn preview_find_does_not_inset_a_wrapped_later_row_of_the_first_heading() {
    let text = format!("# needle {}lateword\n", "filler ".repeat(150));
    let late = text.find("lateword").unwrap();
    for locked in [false, true] {
        let (mut app, _dir) = top_padding_markdown_with_text(PreviewMode::Preview, 1000.0, &text);
        app.config.word_wrap = Some(true);
        if locked {
            app.toggle_read_only();
        }
        settle(&mut app);
        assert_eq!(app.editor.active().unwrap().is_preview_locked(), locked);
        app.open_find(false, false);
        set_padding_find_query(&mut app, "needle");
        let first_range = app.bars.search.current_match().unwrap();
        if locked {
            let doc = app.preview.markdown.find_doc.as_ref().unwrap();
            assert_eq!(app.bars.search.document(), Some(doc.id));
            assert_eq!(app.preview.markdown.selection, Some(first_range));
            assert_eq!(
                doc.text_range(first_range.0, first_range.1).as_deref(),
                Some("needle")
            );
        } else {
            assert_eq!(first_range, (2, 8));
        }
        assert!(app.find_top_inset_active());
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        // 两种查找坐标系都用真实原文偏移检查首行和后续行的排版位置。
        let (_, first_y, first_height) = laid.caret_point(2).unwrap();
        let first_top = first_y - laid.pad;

        set_padding_find_query(&mut app, "lateword");
        let later_range = app.bars.search.current_match().unwrap();
        if locked {
            let doc = app.preview.markdown.find_doc.as_ref().unwrap();
            assert_eq!(app.bars.search.document(), Some(doc.id));
            assert_eq!(app.preview.markdown.selection, Some(later_range));
            assert_eq!(
                doc.text_range(later_range.0, later_range.1).as_deref(),
                Some("lateword")
            );
            assert!(later_range.0 > first_range.0);
        } else {
            assert_eq!(later_range, (late, late + 8));
        }
        let doc = app.editor.active().unwrap();
        assert_eq!(doc.text().line_of(late), 0);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let (_, later_y, _) = laid.caret_point(late).unwrap();
        assert!(later_y - laid.pad >= first_top + first_height);
        assert!(!app.find_top_inset_active());
        assert_eq!(laid.pad, 0.0);
    }
}

#[test]
fn preview_find_padding_does_not_follow_the_owner_to_another_document_or_pane() {
    let (mut app, dir) = top_padding_markdown(PreviewMode::Preview, 1000.0);
    app.open_find(false, false);
    set_padding_find_query(&mut app, "Heading");
    assert!(app.find_top_inset_active());
    let owner = app.editor.panes.focused;
    let document = app.editor.active().unwrap().id;
    assert!(app.run_action(crate::keymap::Action::SplitRight));
    settle(&mut app);
    assert_ne!(app.editor.panes.focused, owner);
    assert!(!app.find_top_inset_active());
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);

    let other = dir.path().join("other.md");
    std::fs::write(&other, "# Another document\n\nUnrelated text.\n").unwrap();
    app.open_path(&other);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    assert_ne!(app.editor.active().unwrap().id, document);
    assert!(!app.find_top_inset_active());
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
    assert_eq!(
        app.preview.markdown.layout.as_ref().unwrap().bottom_pad,
        20.0
    );
}

fn assert_rendered_find_padding(app: &App, first_row: bool) -> (usize, usize) {
    let range = app.bars.search.current_match().unwrap();
    let doc = app.preview.markdown.find_doc.as_ref().unwrap();
    assert_eq!(app.bars.search.document(), Some(doc.id));
    assert_eq!(app.preview.markdown.selection, Some(range));
    assert_eq!(doc.text_range(range.0, range.1).as_deref(), Some("needle"));
    assert_eq!(app.find_top_inset_active(), first_row);
    let pad = app.preview.markdown.layout.as_ref().unwrap().pad;
    if first_row {
        assert!(pad > 0.0);
    } else {
        assert_eq!(pad, 0.0);
    }
    range
}

#[test]
fn locked_preview_find_padding_uses_the_rendered_document_and_current_selection() {
    let text = format!(
        "prefix `needle` suffix\n\n{}needle later\n",
        "Plain paragraph.\n\n".repeat(40)
    );
    let (mut app, _dir) = top_padding_markdown_with_text(PreviewMode::Preview, 1000.0, &text);
    app.toggle_read_only();
    settle(&mut app);
    assert!(app.editor.active().unwrap().is_preview_locked());
    assert!(!app.markdown_live() && app.markdown_focused());
    app.open_find(false, false);
    set_padding_find_query(&mut app, "needle");
    // 行内代码与前面的正文使用不同字体，仍属于同一个首显示行。
    let first = assert_rendered_find_padding(&app, true);
    assert!(app.bars.search.total_matches() > 0);
    app.find_next(false);
    settle(&mut app);
    let later = assert_rendered_find_padding(&app, false);
    assert!(later.0 > first.0);
    app.find_next(true);
    settle(&mut app);
    assert_eq!(assert_rendered_find_padding(&app, true), first);
    set_padding_find_query(&mut app, "");
    assert!(app.bars.search.current_match().is_none());
    assert!(!app.find_top_inset_active());
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
    app.close_search();
    settle(&mut app);
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
}

#[test]
fn clicking_the_split_preview_keeps_find_padding_in_rendered_coordinates() {
    let text = format!(
        "# needle\n\n{}needle later\n",
        "Plain paragraph.\n\n".repeat(40)
    );
    let (mut app, _dir) = top_padding_markdown_with_text(PreviewMode::Split, 1600.0, &text);
    let area = app.preview.markdown.area;
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let (x, y, h) = laid.caret_point(2).unwrap();
    let at = (laid.left + x + 2.0, area.y + y + h / 2.0);
    click(&mut app, at);
    settle(&mut app);
    assert!(app.markdown_focused() && !app.markdown_live());
    app.open_find(false, false);
    set_padding_find_query(&mut app, "needle");
    let first = assert_rendered_find_padding(&app, true);
    assert_eq!(
        app.layout.text.y, app.layout.editor.y,
        "预览结果不能移动源码正文"
    );
    app.find_next(false);
    settle(&mut app);
    assert!(assert_rendered_find_padding(&app, false).0 > first.0);
    app.find_next(true);
    settle(&mut app);
    assert_eq!(assert_rendered_find_padding(&app, true), first);
    app.close_search();
    settle(&mut app);
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
}

#[test]
fn preview_find_padding_stays_within_a_tiny_viewport_when_replacement_is_open() {
    let (mut app, _dir) = top_padding_markdown_with_text(
        PreviewMode::Preview,
        1000.0,
        "# needle\n\nShort paragraph.\n",
    );
    app.frame.renderer = Some(offscreen(&app, (1000.0, 110.0), SCALE));
    settle(&mut app);
    app.open_find(false, false);
    set_padding_find_query(&mut app, "needle");
    assert!(app.bars.search.current_match().is_some());
    for replace in [false, true] {
        if replace {
            app.open_search(true);
            settle(&mut app);
            assert!(app.bars.find.replace_open);
        }
        let area = app.preview.markdown.area;
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(area.w > 0.0 && area.h > 0.0 && laid.key.width > 0.0);
        assert!(laid.pad >= 0.0 && laid.pad <= area.h);
        assert_eq!(laid.bottom_pad, 32.0);
    }
    app.close_search();
    settle(&mut app);
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().pad, 0.0);
}

#[test]
fn preview_reference_uses_selected_code_lines_and_the_clicked_line() {
    use crate::app::input::context_menu::MenuCommand;

    let text = "# 示例\n\n```rust\nlet a = 1;\nlet b = 2;\nlet c = 3;\n```\n";
    let (mut app, _dir) = split_markdown(text);
    let md = &app.preview.markdown;
    let layout = md.layout.as_ref().unwrap();
    let shown = layout.text(0, layout.chars());
    let offset = |s: &str| shown[..shown.find(s).unwrap()].chars().count();
    let (x, y, h) = layout.caret_point(text.find("let c").unwrap()).unwrap();
    let point = (layout.left + x + 1.0, md.area.y + y + h / 2.0 - md.scroll());

    // 反向选择前两行代码，选区终点是第三行行首，源码光标仍在文首。
    app.select_in_markdown(offset("let c"), offset("let a"));
    app.preview.markdown.focused = true;
    app.run_action(winc_keymap::Action::CopyReference);
    assert_eq!(app.clipboard.copied.as_deref(), Some("split.md:4-5"));

    // 第三行首字的左半边紧邻选区末尾，点中的是选区外的字符。
    right_click(&mut app, point);
    app.run_menu_command(MenuCommand::CopyReference);
    assert_eq!(app.clipboard.copied.as_deref(), Some("split.md:6"));
}

#[test]
fn split_markdown_clips_the_heading_above_the_body() {
    let (mut app, _dir) = split_markdown(&"# Heading\n".repeat(80));
    app.config.ui_animations = Some(false);
    settle(&mut app);
    let area = app.preview.markdown.area;
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert_eq!(laid.pad, 0.0);
    let (left, height) = (laid.left, laid.blocks[0].block.height);
    let top = (area.y * SCALE) as usize;
    let x = (area.x * SCALE) as usize..(area.right() * SCALE) as usize;
    let above = top.saturating_sub((16.0 * SCALE) as usize)..top;
    let header_pixels = |app: &App| {
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let width = image.width as usize;
        above
            .clone()
            .flat_map(|y| {
                image.pixels[y * width + x.start..y * width + x.end]
                    .iter()
                    .copied()
            })
            .collect::<Vec<_>>()
    };
    let before = header_pixels(&app);
    // 将首标题的一部分滚到正文上方；此时必须裁剪，不能把文字绘制到标签栏中。
    app.scroll_markdown_to(height / 2.0);
    paint_once(&mut app);
    assert!(app.preview.markdown.scroll() > 0.0 && app.preview.markdown.scroll() < height);
    assert_eq!(header_pixels(&app), before);

    let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
    let x = (left * SCALE) as usize..((left + 150.0).min(area.right()) * SCALE) as usize;
    let width = image.width as usize;
    let background = image.pixels[top * width + ((area.x + 2.0) * SCALE) as usize];
    assert!(
        (top..top + (height * SCALE) as usize)
            .any(|y| { x.clone().any(|x| image.pixels[y * width + x] != background) })
    );
}

#[test]
fn split_markdown_wheel_up_from_bottom() {
    use winit::event::TouchPhase;

    let (mut app, _dir) = split_markdown(&"# Heading\n".repeat(80));
    let source = app.layout.text;
    app.on_mouse_move(source.x + 40.0, source.y + 80.0);
    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, -100.0), TouchPhase::Moved);
    app.paint_now();
    let max = app.max_scroll_line();
    let bottom = app.preview.markdown.scroll();
    assert_eq!(app.editor.active().unwrap().scroll_line, max);

    let area = app.preview.markdown.area;
    app.on_mouse_move(area.x + area.w / 2.0, area.y + 80.0);
    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, 1.0), TouchPhase::Moved);
    let target = app.preview.markdown.scroll();
    assert!(target < bottom);
    // 按窗口绘制的方式将源代码的滚动位置对齐到像素，预览仍须保留滚轮的位移。
    app.paint_now();
    assert_eq!(app.preview.markdown.scroll(), target);
    assert!(app.editor.active().unwrap().scroll_line < max);

    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, -1.0), TouchPhase::Moved);
    app.paint_now();
    assert_eq!(bottom, app.preview.markdown.max_scroll());
    assert_eq!(app.preview.markdown.scroll(), bottom);
    assert_eq!(app.editor.active().unwrap().scroll_line, max);
}

#[test]
fn markdown_loads_base64_and_svg_data_images_without_remote_images() {
    use std::time::{Duration, Instant};

    use crate::app::preview::markdown::{ImageSlot, image_path};

    // 1x1 PNG 与 4x4 SVG（后者使用 HTML <img> 且逗号后带空白）。
    let png_url = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let svg_url = "data:image/svg+xml;base64, PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI0IiBoZWlnaHQ9IjQiLz4=";
    let md = format!("![png]({png_url})\n\n<img src=\"{svg_url}\" alt=\"svg\">\n");

    let (mut app, dir) = live_doc("markdown-base64-images", &md);
    app.config.markdown_remote_images = Some(false);
    app.paint_now();

    // 未保存文档（doc = None）且禁用远程图片时也能解析 data:image/... 路径键。
    let png_key = image_path(
        None,
        &winc_preview::data_image::ImageUrl::from(png_url),
        false,
    )
    .expect("png data key");
    let svg_key = image_path(
        None,
        &winc_preview::data_image::ImageUrl::from(svg_url),
        false,
    )
    .expect("svg data key");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        app.poll_markdown();
        let ready = |key: &PathBuf| {
            matches!(
                app.preview.markdown.images.get(key),
                Some(ImageSlot::Ready { .. })
            )
        };
        if ready(&png_key) && ready(&svg_key) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let size_of = |key: &PathBuf| match app.preview.markdown.images.get(key) {
        Some(ImageSlot::Ready { width, height, .. }) => Some((*width, *height)),
        _ => None,
    };
    assert_eq!(size_of(&png_key), Some((1, 1)));
    assert_eq!(size_of(&svg_key), Some((4, 4)));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn code_block_wrap_toggle_persists_state_and_enables_horizontal_scroller() {
    let long_code = format!(
        "```rust\nfn build_pipeline(input: &str) -> Result<String, Error> {{\n    let long_value = \"{}\";\n    Ok(format!(\"{{input}}: {{long_value}}\"))\n}}\n```\n",
        "segment_".repeat(26)
    );
    let (mut app, dir) = live_doc("md-code-wrap-toggle", &long_code);
    app.set_preview_mode(PreviewMode::Preview);
    paint(&mut app);

    // 默认开启自动换行：长代码行折成多行，不创建横向滚动区域。
    let laid = app
        .preview
        .markdown
        .layout
        .as_ref()
        .expect("markdown layout");
    let wrapped_height = laid.blocks[0].block.height;
    assert!(laid.blocks[0].block.scrolls.is_empty());

    // 悬停代码块露出换行切换按钮，点击后切换到横向滚动并记住状态。
    let code_rect = app.hits.markdown_code_blocks[0];
    app.on_mouse_move(code_rect.x + 12.0, code_rect.y + 12.0);
    shoot_if_asked(&mut app, "md-code-wrap-on");
    let idx = app
        .hits
        .markdown_links
        .iter()
        .position(|(_, url, ..)| url == crate::app::preview::markdown::laid::CODE_WRAP)
        .expect("code block hover should expose wrap toggle button");
    app.open_markdown_link(idx);
    assert!(app.state.markdown_code_nowrap);

    // State 持久化往返保留 `markdown_code_nowrap`。
    let roundtrip = winc_config::State::parse(&app.state.to_json());
    assert!(roundtrip.markdown_code_nowrap);

    // 重排后代码块单行显示并注册横向 Scroller（高度小于折行态）。
    shoot_if_asked(&mut app, "md-code-wrap-off");
    let laid = app
        .preview
        .markdown
        .layout
        .as_ref()
        .expect("markdown layout");
    let block = &laid.blocks[0].block;
    assert!(block.height < wrapped_height);
    assert_eq!(block.scrolls.len(), 1);
    assert!(block.scrolls[0].max() > 0.0);
    assert!(block.scrolls[0].bg.is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn source_list_tab_rechecks_fences_after_an_earlier_edit() {
    use winit::keyboard::{ModifiersState, NamedKey};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("list.md");
    std::fs::write(&path, "1. first\n2. ").unwrap();
    let mut app = app_with(&path, false);
    app.focus = Focus::Editor;
    app.run(Command::DocEnd { extend: false });
    app.press_editor_key(NamedKey::Tab);
    assert_eq!(doc_text(&app), "1. first\n   1. ");
    app.pointer.modifiers = ModifiersState::SHIFT;
    app.press_editor_key(NamedKey::Tab);
    assert_eq!(doc_text(&app), "1. first\n2. ");

    app.pointer.modifiers = ModifiersState::empty();
    app.run(Command::DocStart { extend: false });
    app.run(Command::Insert("```\n".into()));
    app.run(Command::DocEnd { extend: false });
    app.press_editor_key(NamedKey::Tab);
    assert_eq!(doc_text(&app), "```\n1. first\n2.  ");
}

#[test]
fn copying_a_fold_to_eof_keeps_it_closed_through_list_renumbering() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fold.md");
    let original = format!("1. before\n# H\n{}1. end", "body\n".repeat(60));
    std::fs::write(&path, &original).unwrap();
    let mut app = app_with(&path, false);
    app.focus = Focus::Editor;
    let doc = app.editor.active_mut().unwrap();
    let last = doc.text().line_count() - 1;
    doc.fold_lines(1, last);
    // 拖到文末空白处，选区终点在折叠块的隐藏末行。
    doc.selection = Selection::new(0, doc.text().end_pos());

    app.run(Command::CopyLines { down: true });
    let copied = doc_text(&app);
    assert!(copied.contains("1. end\n2. before"));
    let folds = [(1, last), (last + 2, last * 2 + 1)];
    assert_eq!(app.editor.active().unwrap().folded(), folds);
    app.run(Command::Undo);
    assert_eq!(doc_text(&app), original);
    assert_eq!(app.editor.active().unwrap().folded(), [(1, last)]);
    app.run(Command::Redo);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc_text(&app), copied);
    assert_eq!(doc.folded(), folds);
    assert_eq!(doc.selection.head, doc.text().end_pos());
    assert_eq!(doc.scroll_line, 0.0);
}

#[test]
fn shifting_a_list_preserves_blank_lines_and_selection_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("list.md");
    let original = "1. A\r\n2. 中文\r\n \t\r\n   - child";
    std::fs::write(&path, original).unwrap();
    let mut app = app_with(&path, false);
    app.focus = Focus::Editor;
    let selection = Selection::new(11, 9);
    app.editor.active_mut().unwrap().selection = selection;
    app.press_editor_key(winit::keyboard::NamedKey::Tab);
    let shifted = "1. A\r\n   1. 中文\r\n \t\r\n      - child";
    assert_eq!(doc_text(&app), shifted);
    app.run(Command::Undo);
    assert_eq!(doc_text(&app), original);
    assert_eq!(app.editor.active().unwrap().selection, selection);
    app.run(Command::Redo);
    assert_eq!(doc_text(&app), shifted);
    assert_eq!(
        app.editor.active().unwrap().selection,
        Selection::new(14, 12)
    );
}

#[test]
fn pinned_toc_prevents_wide_table_left_bleed() {
    let md = "---\nname: agent\ndescription: A long YAML front matter value that renders as a wide metadata table at the top of the document.\n---\n\n# Heading 1\n\n## Heading 2\n\n| A | B | C | D | E | F |\n| --- | --- | --- | --- | --- | --- |\n| 1111111111 | 2222222222 | 3333333333 | 4444444444 | 5555555555 | 6666666666 |\n";
    let (mut app, dir) = live_doc("md-pinned-toc-bleed", md);
    app.panels.sidebar.visible = false;
    app.config.markdown_line_numbers = Some(false);
    // 本地默认保留表格两侧留白，这个回归用例显式关闭正文宽度限制以验证 bleed。
    app.config.markdown_fit_tables = Some(false);

    // 关闭大纲指示条且无行号、块手柄时，宽表格与 YAML 头信息表格可向两侧留白延伸。
    app.config.markdown_toc = Some(false);
    app.state.markdown_toc_pinned = false;
    paint(&mut app);
    let bleed = app.preview.markdown.layout.as_ref().unwrap().key.bleed;
    assert!(bleed.0 > 0.0 && bleed.1 > 0.0);

    // 显示大纲指示条（无论是否钉住目录）时，指示条紧贴正文左侧，表格不再向左延伸以免重叠，右侧仍可延伸。
    app.config.markdown_toc = Some(true);
    paint(&mut app);
    let bleed = app.preview.markdown.layout.as_ref().unwrap().key.bleed;
    assert_eq!(bleed.0, 0.0);
    assert!(bleed.1 > 0.0);

    app.state.markdown_toc_pinned = true;
    paint(&mut app);
    let bleed = app.preview.markdown.layout.as_ref().unwrap().key.bleed;
    assert_eq!(bleed.0, 0.0);
    assert!(bleed.1 > 0.0);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 宽于预览区域的图：全屏按钮在露出的部分内。全屏查看时按住主修饰键滚动缩放图，不改变字号。
#[test]
fn a_wide_diagram_opens_and_zooms_in_the_full_view() {
    use crate::app::preview::markdown::laid::EXPAND;
    use winit::event::TouchPhase;

    let row: String = (0..24)
        .map(|i| format!("  A{i}[Node number {i}] --> A{}\n", i + 1))
        .collect();
    let md = format!("# T\n\n```mermaid\nflowchart LR\n{row}```\n");
    let (mut app, dir) = live_doc("md-wide-diagram", &md);
    let area = app.preview.markdown.area;
    let diagram = app.hits.markdown_codes[0];
    assert!(diagram.right() > area.right());
    app.pointer.mouse = (area.x + area.w / 2.0, diagram.y + 10.0);
    paint(&mut app);
    let button = (app.hits.markdown_links.iter())
        .find(|(_, url, ..)| url.as_str() == EXPAND)
        .unwrap()
        .0;
    assert!(button.x >= area.x && button.right() <= area.right());

    click(&mut app, (button.x + 14.0, button.y + 14.0));
    paint(&mut app);
    let zoom = |app: &App| app.preview.markdown.diagram.as_ref().unwrap().zoom;
    let (before, size) = (zoom(&app), app.config.markdown_size);
    app.pointer.mouse = (area.x + area.w / 2.0, area.y + area.h / 2.0);
    app.pointer.modifiers = if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    };
    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, 1.0), TouchPhase::Moved);
    assert_ne!(zoom(&app), before);
    assert_eq!(app.config.markdown_size, size);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_copy_writes_styled_html_for_readonly_and_live_preview() {
    let md = "# Heading\n\nIntro **bold** end.\n\n- item\n";
    let (mut app, _dir) = split_markdown(md);
    let layout = app.preview.markdown.layout.as_ref().unwrap();
    let shown = layout.text(0, layout.chars());
    let char_pos = |s: &str| shown[..shown.find(s).unwrap()].chars().count();

    // 只读预览跨块选择：写入带样式 HTML，且不标记为编辑区源码 HTML。
    app.select_in_markdown(char_pos("Heading"), char_pos("item") + 4);
    app.preview.markdown.focused = true;
    app.copy(false);
    let copied = app.clipboard.copied.clone().expect("plain text copied");
    let html = app.clipboard.copied_html.clone().expect("styled html");
    assert!(copied.contains("Heading") && copied.contains("bold") && copied.contains("item"));
    assert!(
        html.contains("<h1>Heading</h1>")
            && html.contains("<strong>bold</strong>")
            && html.contains("<ul>")
    );
    assert!(!app.clipboard.holds_editor_html(&copied));

    // 只读预览段内部分选区：仅输出选中的加粗片段。
    app.select_in_markdown(char_pos("bold"), char_pos("bold") + 4);
    app.preview.markdown.focused = true;
    app.copy(false);
    let partial_html = app.clipboard.copied_html.clone().expect("partial html");
    assert!(partial_html.contains("<strong>bold</strong>"));
    assert!(!partial_html.contains("Intro") && !partial_html.contains("end"));

    // 可编辑预览：复制带格式 Markdown 源码时同时写入富文本 HTML，并单独保留可回贴的 Markdown 源码。
    let (mut live, live_dir) = live_doc("md-live-rich-copy", md);
    live.editor.active_mut().unwrap().selection = winc_core::Selection::new(0, md.len());
    live.copy(false);
    let live_copied = live.clipboard.copied.clone().expect("live text copied");
    let live_html = live.clipboard.copied_html.clone().expect("live rich html");
    assert!(live_html.contains("<h1>Heading</h1>") && live_html.contains("<strong>bold</strong>"));
    assert!(live_copied.contains("Heading") && live_copied.contains("bold"));
    assert_eq!(
        live.clipboard.copied_markdown,
        Some((md.trim_end().to_owned(), true))
    );
    assert!(!live.clipboard.holds_editor_html(&live_copied));
    let _ = std::fs::remove_dir_all(&live_dir);
}

#[test]
fn math_array_renders_vertical_and_horizontal_rules() {
    let md = "$$\nM=\n\\frac1{\\sqrt{20}}\n\\begin{array}{c|cc}\n & |0\\rangle_B & |1\\rangle_B\\\\ \\hline\n|0\\rangle_A&3&1\\\\\n|1\\rangle_A&1&3\n\\end{array}.\n$$\n";
    let (app, _dir) = split_markdown(md);
    let layout = app.preview.markdown.layout.as_ref().unwrap();
    let items = &layout.blocks[0].block.items;
    assert!(
        !items.iter().any(
            |item| matches!(item, winc_typeset::Item::Text { text, .. } if text.contains("\\hline"))
        ),
        "\\hline should be rendered as a rule instead of an error node"
    );
    assert!(
        items.iter().any(
            |item| matches!(item, winc_typeset::Item::Fill { rect, .. } if rect.h > rect.w * 4.0)
        ),
        "expected vertical column rule fill"
    );
    assert!(
        items.iter().any(
            |item| matches!(item, winc_typeset::Item::Fill { rect, .. } if rect.w > rect.h * 4.0)
        ),
        "expected horizontal hline fill"
    );
}
