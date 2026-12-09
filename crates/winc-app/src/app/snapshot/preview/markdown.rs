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
    assert!(app.layout.preview.w > 0.0);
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
    // 预览复用同一个可点击的锁菜单；锁定后仍能从这里解锁，不因编辑被禁用而消失。
    for locked in [true, false] {
        let rect = lock_button(&app);
        super::click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
        let menu = app.overlays.context_menu.as_ref().expect("只读菜单");
        assert!(
            menu.entries
                .contains(&MenuEntry::Item(MenuCommand::ReadOnly(locked), true))
        );
        app.run_menu_command(MenuCommand::ReadOnly(locked));
        settle(&mut app);
        assert_eq!(app.editor.active().unwrap().is_locked(), locked);
        assert_eq!(app.markdown_live(), !locked);
        lock_button(&app);
    }
    app.set_preview_mode(PreviewMode::Source);
    paint(&mut app);
    assert!(!app.editor.active().unwrap().readonly);
    assert_eq!(app.preview.markdown.area, Rect::default());
    lock_button(&app);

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

/// 剪贴板中带结构的 HTML 粘贴为 Markdown；没有结构的 HTML 和「粘贴为纯文本」粘贴文字。
#[test]
fn pasting_web_content_writes_markdown() {
    let (mut app, dir) = live_doc("md-paste-html", "前文\n");
    put_caret(&mut app, "前文", true);
    app.clipboard.copied = Some("标题\n要点".into());
    app.clipboard.copied_html = Some("<h2>标题</h2><ul><li><b>要点</b></li></ul>".into());
    app.paste();
    assert_eq!(doc_text(&app), "前文\n\n## 标题\n\n- **要点**\n");
    // 一段带链接的文字就地插入。
    app.run(winc_editor::Command::Insert("\n\n".into()));
    app.clipboard.copied = Some("看文档".into());
    app.clipboard.copied_html = Some("看<a href=\"https://winc.si\">文档</a>".into());
    app.paste();
    assert!(doc_text(&app).ends_with("\n\n看[文档](https://winc.si)\n"));
    app.clipboard.copied = Some("fn main() {}".into());
    app.clipboard.copied_html =
        Some("<div><span style=\"color:#00f\">fn</span> main() {}</div>".into());
    app.paste();
    assert!(doc_text(&app).ends_with("winc.si)fn main() {}\n"));
    // 选中文字后粘贴 HTML 链接时，以选中的文字作为链接文字。
    app.run(winc_editor::Command::Insert("\n\n说明".into()));
    let doc = app.editor.active_mut().unwrap();
    let end = doc.text().rope().unwrap().len_chars() - 1;
    doc.selection = winc_core::Selection::new(end - 2, end);
    app.clipboard.copied = Some("https://winc.si".into());
    app.clipboard.copied_html = Some("<a href=\"https://winc.si\">https://winc.si</a>".into());
    app.paste();
    assert!(
        doc_text(&app).ends_with("\n\n[说明](https://winc.si)\n"),
        "{}",
        doc_text(&app)
    );
    app.clipboard.copied = Some("纯".into());
    app.clipboard.copied_html = Some("<b>纯</b>".into());
    assert!(app.run_action(crate::keymap::Action::MarkdownPastePlain));
    assert!(doc_text(&app).ends_with("(https://winc.si)纯\n"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归（#508）：编辑区中粘贴从网页代码块里复制的一段代码，写成了围栏代码块，写在 `<style>`
/// 中也是如此。编辑区按原文编辑，网页内容粘贴为纯文本；只看预览时仍写成 Markdown。
#[test]
fn the_editor_pastes_web_content_as_plain_text() {
    let (mut app, dir) = live_doc("md-paste-source", "<style>\n\n</style>\n\n前文\n");
    let code = "a { color: red; }";
    let copy = |app: &mut App| {
        app.clipboard.copied = Some(code.into());
        app.clipboard.copied_html = Some(format!(
            "<pre><code class=\"language-css\">{code}</code></pre>"
        ));
    };
    for mode in [PreviewMode::Source, PreviewMode::Split] {
        app.set_preview_mode(mode);
        settle(&mut app);
        put_caret(&mut app, "<style>\n", true);
        copy(&mut app);
        app.paste();
        put_caret(&mut app, "前文", true);
        app.run(winc_editor::Command::Insert("\n\n".into()));
        app.paste();
    }
    let text = doc_text(&app);
    assert_eq!(text.matches(code).count(), 4, "{text}");
    assert!(!text.contains("```"), "{text}");
    // 表格单元格不是网页内容，编辑区中照常写成表格。
    assert!(app.markdown_paste("名称\t数量\n苹果\t3\n").is_some());

    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    put_caret(&mut app, "前文", true);
    copy(&mut app);
    app.paste();
    assert!(doc_text(&app).contains(&format!("```css\n{code}\n```")));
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

#[test]
fn clicking_a_task_box_toggles_it() {
    let (mut app, dir) = live_doc("md-task", "开头\n\n- [ ] 甲\n- [x] 乙\n");
    let task = crate::app::preview::markdown::laid::TASK;
    let boxes = |app: &App| -> Vec<cpui_render::Rect> {
        app.hits
            .markdown_links
            .iter()
            .filter(|(_, url, _)| url.starts_with(task))
            .map(|(r, ..)| *r)
            .collect()
    };
    let caret = app.editor.active().unwrap().selection;
    let first = boxes(&app)[0];
    super::click(&mut app, (first.x + first.w / 2.0, first.y + first.h / 2.0));
    settle(&mut app);
    assert_eq!(doc_text(&app), "开头\n\n- [x] 甲\n- [x] 乙\n");
    // 光标不移动，也不因此进入编辑状态：列表仍按排版显示，勾选框保留。
    assert_eq!(app.editor.active().unwrap().selection, caret);
    let second = boxes(&app)[1];
    super::click(&mut app, (second.x + 2.0, second.y + 2.0));
    settle(&mut app);
    assert_eq!(doc_text(&app), "开头\n\n- [x] 甲\n- [ ] 乙\n");
    app.run(winc_editor::Command::Undo);
    assert_eq!(doc_text(&app), "开头\n\n- [x] 甲\n- [x] 乙\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clicking_an_anchor_link_scrolls_to_the_heading() {
    let (mut app, dir) = readme("md-anchor", false, PreviewMode::Preview);
    let index = app
        .hits
        .markdown_links
        .iter()
        .position(|(_, url, _)| url == "#安装")
        .expect("有转到「安装」的链接");
    let (rect, ..) = app.hits.markdown_links[index].clone();
    // 可编辑的预览中单击链接只放光标。
    super::click(&mut app, (rect.x + 2.0, rect.y + 2.0));
    assert_eq!(app.preview.markdown.scroll(), 0.0);
    command_click(&mut app, (rect.x + 2.0, rect.y + 2.0));
    let top = crate::app::preview::markdown::laid::anchor_top(&app, "安装").unwrap();
    assert!(top > 0.0);
    // 标题滚动到顶部；其后的内容不足一屏时滚动到底为止。
    let max = app.preview.markdown.height - app.preview.markdown.area.h;
    assert_eq!(app.preview.markdown.scroll(), top.min(max));
    // 脚注的编号和末尾的 ↩ 能找到彼此。
    let note = crate::app::preview::markdown::laid::anchor_top(&app, "fn-1").expect("脚注有锚点");
    let back =
        crate::app::preview::markdown::laid::anchor_top(&app, "fnref-1").expect("能跳回引用处");
    assert!(back > top && note > back);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn links_to_headings_in_other_files_open_there() {
    let dir = sample_folder("md-other-file");
    let path = dir.join("README.md");
    std::fs::write(&path, "见 [用法](docs/guide.md#用法)。\n").unwrap();
    let mut guide = String::from("# 指南\n\n");
    for i in 0..80 {
        guide.push_str(&format!("第 {i} 段。\n\n"));
    }
    guide.push_str("## 用法\n\n照着做。\n");
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("docs/guide.md"), guide).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let (rect, ..) = app.hits.markdown_links[0].clone();
    command_click(&mut app, (rect.x + 2.0, rect.y + 2.0));
    settle(&mut app);
    let doc = app.editor.active().unwrap();
    assert!(doc.path.as_ref().unwrap().ends_with("docs/guide.md"));
    assert_eq!(doc.preview_mode(), PreviewMode::Preview);
    let top = crate::app::preview::markdown::laid::anchor_top(&app, "用法").unwrap();
    assert!(top > 0.0);
    assert!(app.preview.markdown.pending_anchor.is_none());
    let max = app.preview.markdown.height - app.preview.markdown.area.h;
    assert_eq!(app.preview.markdown.scroll(), top.min(max));

    let _ = std::fs::remove_dir_all(&dir);
}

/// 截图：分栏（左侧源代码、右侧预览）和只看预览，浅色、深色各一张。
#[test]
#[ignore = "截图，手动运行"]
fn shoot_markdown_preview() {
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        for (mode, name) in [
            (PreviewMode::Split, "split"),
            (PreviewMode::Preview, "preview"),
        ] {
            let name = format!("md-{name}-{theme}");
            let (mut app, dir) = readme(&name, dark, mode);
            shoot(&mut app, &name);
            if mode == PreviewMode::Preview {
                let area = app.preview.markdown.area;
                app.pointer.mouse = (area.x + 50.0, area.y + 50.0);
                app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                    0.0, -700.0,
                )));
                settle(&mut app);
                shoot(&mut app, &format!("{name}-scrolled"));
                // 选中一段、查找「预览」。
                app.markdown_select_all();
                app.preview.markdown.selection = Some((10, 40));
                app.open_search(false);
                app.bars.find.input.set_text("预览");
                app.bars.search.query = "预览".into();
                app.search_changed();
                settle(&mut app);
                shoot(&mut app, &format!("{name}-find"));
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
#[ignore = "截图，手动运行"]
fn shoot_rich_markdown() {
    for dark in [false, true] {
        let dir = sample_folder("md-rich");
        let path = dir.join("RICH.md");
        std::fs::write(&path, RICH).unwrap();
        let mut app = app_with(&path, dark);
        paint(&mut app);
        app.set_preview_mode(PreviewMode::Preview);
        settle(&mut app);
        shoot(
            &mut app,
            &format!("md-rich-{}", if dark { "dark" } else { "light" }),
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 可绘制的 mermaid 图在悬停时显示全屏按钮；不支持的图按代码块显示，只有复制按钮。
#[test]
fn mermaid_blocks_draw_diagrams_and_fall_back_to_code() {
    let dir = sample_folder("md-mermaid-fallback");
    let path = dir.join("M.md");
    let drawn = "```mermaid\ngraph TD\n  A --> B\n```\n";
    let unknown = "```mermaid\njourney\n  title 步骤\n```\n";
    let expand = crate::app::preview::markdown::laid::EXPAND;
    for (source, diagram) in [(drawn, true), (unknown, false)] {
        std::fs::write(&path, source).unwrap();
        let mut app = app_with(&path, false);
        paint(&mut app);
        app.set_preview_mode(PreviewMode::Preview);
        settle(&mut app);
        let [block] = app.hits.markdown_codes[..] else {
            panic!("只有一个代码块或图：{source}");
        };
        app.on_mouse_move(block.x + block.w / 2.0, block.y + block.h / 2.0);
        paint(&mut app);
        let has_expand = app
            .hits
            .markdown_links
            .iter()
            .any(|(_, url, _)| url == expand);
        assert_eq!(has_expand, diagram, "{source}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// shell 代码块悬停时复制按钮左侧有运行按钮，点击后把代码送到终端；其他语言的代码块没有。
#[test]
fn shell_code_blocks_run_in_the_terminal() {
    let text = "```sh\necho 你好\n```\n\n```rust\nfn main() {}\n```\n";
    let (mut app, dir) = live_doc("md-run-code", text);
    app.config.terminal_enabled = Some(true);
    let blocks = app.hits.markdown_codes.clone();
    assert_eq!(blocks.len(), 2);
    let run_button = |app: &mut App, block: cpui_render::Rect| {
        app.on_mouse_move(block.x + block.w / 2.0, block.y + block.h / 2.0);
        paint(app);
        let run = crate::app::preview::markdown::laid::RUN;
        let mut links = app.hits.markdown_links.iter();
        links.find(|(_, url, _)| url == run).map(|(rect, ..)| *rect)
    };
    assert!(run_button(&mut app, blocks[1]).is_none());
    let button = run_button(&mut app, blocks[0]).unwrap();
    click(
        &mut app,
        (button.x + button.w / 2.0, button.y + button.h / 2.0),
    );
    assert!(app.terminal.primary.open);
    let sent = app.terminal.pending_input.as_deref();
    assert_eq!(sent, Some("echo 你好\r".as_bytes()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "截图，手动运行"]
fn shoot_mermaid_diagrams() {
    for dark in [false, true] {
        for (k, source) in DIAGRAMS.iter().enumerate() {
            let dir = sample_folder("md-mermaid");
            let path = dir.join("MERMAID.md");
            std::fs::write(&path, source).unwrap();
            let mut app = app_with(&path, dark);
            paint(&mut app);
            app.set_preview_mode(PreviewMode::Preview);
            settle(&mut app);
            let theme = if dark { "dark" } else { "light" };
            shoot(&mut app, &format!("md-mermaid-{k}-{theme}"));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// 测量约 1 MB 的文档在预览中执行各步骤后增加的堆内存（MB）和排版缓存的条目数。
#[test]
#[ignore = "测量，手动运行"]
// 按全局分配器（`large_alloc`，仅 macOS）记录的大块内存计算。
#[cfg(target_os = "macos")]
fn measure_markdown_memory() {
    let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
    let section = SAMPLE.replace("logo.svg", "missing.svg");
    let text: String = (0..900)
        .map(|i| format!("## 第 {i} 节\n\n{section}\n"))
        .collect();
    let dir = sample_folder("md-memory");
    let path = dir.join("BIG.md");
    std::fs::write(&path, &text).unwrap();
    std::fs::write(dir.join("other.rs"), "fn main() {}\n").unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    let report = |app: &App, step: &str, base: isize| {
        let memo = &app.preview.markdown.memo;
        eprintln!(
            "{step:<16} {:>7.1} MB  缓存 {} 条",
            mb(
                (crate::large_alloc::LIVE.load(std::sync::atomic::Ordering::Relaxed) - base).max(0)
                    as u64
            ),
            memo.len()
        );
    };
    let base = crate::large_alloc::LIVE.load(std::sync::atomic::Ordering::Relaxed);
    report(&app, "打开源代码", base);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    report(&app, "只看预览", base);
    if std::env::var_os("WINC_MD_BREAKDOWN").is_some() {
        let laid = app.preview.markdown.layout.take();
        drop(laid);
        report(&app, "去掉排版结果", base);
        app.preview.markdown.memo = Default::default();
        report(&app, "去掉排版缓存", base);
        heap_breakdown(app.preview.markdown.parsed.as_ref().unwrap());
        app.preview.markdown.parsed = None;
        report(&app, "去掉解析结果", base);
        return;
    }
    // 从开头滚动到末尾。
    let height = app.preview.markdown.height;
    let mut y = 0.0;
    while y < height {
        app.preview.markdown.scroll_to(y);
        paint(&mut app);
        y += app.preview.markdown.area.h;
    }
    report(&app, "滚到底", base);
    // 在中间的段落中输入 300 个字符，每个字符绘制一帧并等待一次解析。
    let at = text.len() / 2;
    let at = text[at..].find("轻量").map_or(at, |i| at + i);
    let doc = app.editor.active_mut().unwrap();
    let pos = doc.text().rope().unwrap().byte_to_char(at);
    doc.selection = winc_core::Selection::point(pos);
    for _ in 0..300 {
        app.run(winc_editor::Command::Insert("字".into()));
        app.wait_for_markdown();
        paint(&mut app);
    }
    report(&app, "打 300 个字", base);
    app.set_preview_mode(PreviewMode::Source);
    settle(&mut app);
    report(&app, "换回源代码", base);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    app.open_path(&dir.join("other.rs"));
    settle(&mut app);
    report(&app, "换到别的标签", base);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn markdown_images_render_one_size_at_a_time() {
    use crate::app::preview::markdown::ImageSlot;

    let mut app = blank_app(false);
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#;
    let picture = winc_preview::svg::load(svg, None, None).unwrap();
    let path = PathBuf::from("/tmp/winc-shot.svg");
    let slot = ImageSlot::Ready {
        width: picture.width,
        height: picture.height,
        density: 1,
        picture: Some(std::sync::Arc::new(picture)),
        pixels: Vec::new(),
        drawing: Vec::new(),
    };
    app.preview.markdown.images.insert(path.clone(), slot);
    // 拖动改变窗口大小：每帧需要一个新尺寸，正在绘制时不再提交，只有第一个在后台绘制。
    for width in 100..110 {
        app.request_markdown_pixels(&path, (width, 50));
    }
    let Some(ImageSlot::Ready { drawing, .. }) = app.preview.markdown.images.get(&path) else {
        panic!("图片不在");
    };
    assert_eq!(drawing, &[(100, 50)]);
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

/// 块的开头按删除键、块的末尾按向前删除键：隔着空行的两段正文合并为一段；上一块是代码块时
/// 不合并，光标移到代码的末尾。
#[test]
fn deleting_at_a_block_edge_joins_the_neighbouring_block() {
    use winit::keyboard::{Key, NamedKey};
    let text = "甲\n\n乙\n\n```\nc\n```\n\n丙\n";
    let (mut app, dir) = live_doc("md-join-blocks", text);
    put_caret(&mut app, "乙", false);
    assert!(app.markdown_key(&Key::Named(NamedKey::Backspace), false));
    settle(&mut app);
    assert!(
        with_caret(&app).starts_with("甲|乙\n\n```"),
        "{}",
        with_caret(&app)
    );
    app.run(winc_editor::Command::Undo);
    assert_eq!(doc_text(&app), text);
    put_caret(&mut app, "甲", true);
    assert!(app.markdown_key(&Key::Named(NamedKey::Delete), false));
    settle(&mut app);
    assert!(
        with_caret(&app).starts_with("甲|乙\n\n```"),
        "{}",
        with_caret(&app)
    );
    app.run(winc_editor::Command::Undo);
    put_caret(&mut app, "丙", false);
    assert!(app.markdown_key(&Key::Named(NamedKey::Backspace), false));
    settle(&mut app);
    assert_eq!(with_caret(&app), "甲\n\n乙\n\n```\nc|\n```\n\n丙\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 列表记号、标题和引用的标记之后输入空格才生效：只输入 `-`、`#`、`>` 时按文字显示。
#[test]
fn block_markers_take_effect_after_a_space() {
    let (mut app, dir) = live_doc("md-bare-markers", "前文\n\n\n\n后文\n");
    let doc = app.editor.active_mut().unwrap();
    doc.selection = winc_core::Selection::point(4);
    settle(&mut app);
    let shown = |app: &App| crate::app::preview::markdown::laid::full_text(app).unwrap();
    for marker in ["-", "1.", "#", ">"] {
        app.run(winc_editor::Command::Insert(marker.into()));
        settle(&mut app);
        assert!(
            shown(&app).contains(&format!("前文\n{marker}\n")),
            "{}",
            shown(&app)
        );
        let y = caret_screen_y(&app);
        app.run(winc_editor::Command::Insert(" ".into()));
        settle(&mut app);
        // 成为列表项、引用之后记号不再按文字显示，光标仍在同一行上；标题在光标位于开头时
        // 显示 `#`，字号随之变大。
        if marker != "#" {
            assert!(!shown(&app).contains(marker), "{marker}：{}", shown(&app));
            assert!((caret_screen_y(&app) - y).abs() < 4.0, "{marker}");
        } else {
            let parsed = app.preview.markdown.parsed.clone().unwrap();
            let heading = |b: &winc_preview::markdown::Block| {
                matches!(b, winc_preview::markdown::Block::Heading(1, _))
            };
            assert!(parsed.blocks.iter().any(heading));
        }
        app.run(winc_editor::Command::Undo);
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Tab、⇧Tab 调整列表项的层级时，子项和续行随该项移动。
#[test]
fn tab_moves_a_list_item_with_its_children() {
    use winit::keyboard::{Key, NamedKey};
    let tab = Key::Named(NamedKey::Tab);
    let text = "- 一\n- 二\n  - 子\n\n    续行\n- 三\n\n段落\n";
    let (mut app, dir) = live_doc("md-tab-subtree", text);
    put_caret(&mut app, "二", true);
    assert!(app.markdown_key(&tab, false));
    settle(&mut app);
    assert_eq!(
        with_caret(&app),
        "- 一\n  - 二|\n    - 子\n\n      续行\n- 三\n\n段落\n"
    );
    app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
    assert!(app.markdown_key(&tab, false));
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
    settle(&mut app);
    assert_eq!(with_caret(&app), text.replace("二", "二|"));
    // 第一项无法缩进，也不向文字中插入空格。
    put_caret(&mut app, "一", false);
    assert!(app.markdown_key(&tab, false));
    assert_eq!(with_caret(&app), text.replace("一", "|一"));
    // 不是列表项时交给编辑区处理。
    put_caret(&mut app, "段落", true);
    assert!(!app.markdown_key(&tab, false));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 代码块的新建与删除：输入第三个反引号即补上闭围栏；回车进入代码块；空的代码块按一次删除键
/// 整块删除；有内容时在开围栏上删除只移除两行围栏；⌘↩ 在代码块之后另起一段。
#[test]
fn code_blocks_are_created_and_removed_as_a_whole() {
    use winit::keyboard::{Key, NamedKey};
    let tick = Key::Character("`".into());
    let back = Key::Named(NamedKey::Backspace);
    let (mut app, dir) = live_doc("md-code-whole", "前文\n\n\n\n后文\n");
    let doc = app.editor.active_mut().unwrap();
    doc.selection = winc_core::Selection::point(4);
    settle(&mut app);
    for _ in 0..2 {
        assert!(!app.markdown_key(&tick, false));
        app.run(winc_editor::Command::Insert("`".into()));
        paint(&mut app);
    }
    assert!(app.markdown_key(&tick, false));
    paint(&mut app);
    assert_eq!(with_caret(&app), "前文\n\n```|\n```\n\n后文\n");
    // 后文没有成为代码。
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(
        shown.ends_with("后文\n") || shown.ends_with("后文"),
        "{shown}"
    );
    assert!(!app.markdown_key(&Key::Named(NamedKey::Enter), false));
    app.run(winc_editor::Command::Newline);
    settle(&mut app);
    assert_eq!(with_caret(&app), "前文\n\n```\n|\n```\n\n后文\n");
    // 有内容：在内容开头按删除键不删除；⌘↩ 到代码块之后。
    app.run(winc_editor::Command::Insert("x".into()));
    app.run(winc_editor::Command::MoveLeft {
        word: false,
        extend: false,
    });
    settle(&mut app);
    assert!(app.markdown_key(&back, false));
    assert_eq!(with_caret(&app), "前文\n\n```\n|x\n```\n\n后文\n");
    app.pointer.modifiers = command_modifiers();
    assert!(app.markdown_key(&Key::Named(NamedKey::Enter), true));
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
    settle(&mut app);
    assert_eq!(with_caret(&app), "前文\n\n```\nx\n```\n\n|\n\n后文\n");
    app.run(winc_editor::Command::Undo);
    // 在开围栏上删除：移除两行围栏，保留内容。
    put_caret(&mut app, "```", true);
    assert!(app.markdown_key(&back, false));
    settle(&mut app);
    assert_eq!(with_caret(&app), "前文\n\n|x\n\n后文\n");
    app.run(winc_editor::Command::Undo);
    // 空的代码块：按一次删除键整块删除。
    put_caret(&mut app, "x\n", false);
    app.run(winc_editor::Command::Delete { word: false });
    settle(&mut app);
    assert!(app.markdown_key(&back, false));
    settle(&mut app);
    assert_eq!(with_caret(&app), "前文\n\n|\n\n后文\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 文档以代码块结束时再按 ↓：在其后另起一段，光标移到该段。
#[test]
fn down_after_a_trailing_code_block_adds_a_paragraph() {
    use winit::keyboard::{Key, NamedKey};
    let (mut app, dir) = live_doc("md-trailing-code", "前文\n\n```\nx\n```");
    put_caret(&mut app, "x", true);
    assert!(app.markdown_key(&Key::Named(NamedKey::ArrowDown), false));
    settle(&mut app);
    assert_eq!(with_caret(&app), "前文\n\n```\nx\n```\n\n|");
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

/// `.mmd` 文件整个按一张图预览，预览只读；源码中的反引号不会提前结束图。
#[test]
fn mermaid_files_preview_as_one_diagram() {
    let dir = sample_folder("mermaid-file");
    let path = dir.join("flow.mmd");
    let source = "flowchart LR\n```\n    A[开始] --> B[结束]\n";
    std::fs::write(&path, source).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.preview_kind(), Some(winc_editor::PreviewKind::Mermaid));
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    shoot_if_asked(&mut app, "mermaid-file");
    let parsed = app.preview.markdown.parsed.clone().unwrap();
    assert_eq!(parsed.blocks.len(), 1);
    let winc_preview::markdown::Block::Code { lang, text, .. } = &parsed.blocks[0] else {
        panic!("应是代码块");
    };
    assert_eq!(
        (lang.as_str(), text.as_str()),
        ("mermaid", source.trim_end())
    );
    assert!(!app.markdown_live());
    let _ = std::fs::remove_dir_all(&dir);
}
