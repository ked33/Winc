//! Markdown 预览的显示选项：正文宽度、钉住标题列表、可编辑预览的原文行号和代码块的行号。

use winc_editor::PreviewMode;

use crate::app::input::context_menu::MenuCommand;
use crate::app::preview::markdown::TocTarget;
use crate::app::preview::markdown::laid::{MAX_WIDTH, WIDE_WIDTH, full_text};
use crate::layout::Setting;

use super::*;

/// 三个标题、一段两行的段落和一个三行的代码块；原文第 0、2、4、5、7、11、13 行有文字。
const DOC: &str = "# 第一节\n\n正文第一行\n\n第二段第一行\n第二段第二行\n\n```rust\nfn a() {}\nlet b = 1;\nlet c = 2;\n```\n\n## 第二节\n\n## 第三节\n";

/// 打开写有 [`DOC`] 的 `NOTES.md`，以 `mode` 显示预览。
fn notes(name: &str, mode: PreviewMode) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("NOTES.md");
    std::fs::write(&path, DOC).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(mode);
    settle(&mut app);
    (app, dir)
}

/// 正文排版使用的宽度。
fn text_width(app: &App) -> f32 {
    app.preview.markdown.layout.as_ref().unwrap().key.width
}

/// 正文宽度默认为「标准」，不超过 [`MAX_WIDTH`]；在预览右键菜单的「正文宽度」中改为「较宽」
/// 时不超过 [`WIDE_WIDTH`]，「铺满」时铺满预览，选中的一项打勾，并写回配置。
#[test]
fn the_text_width_has_three_levels() {
    use winc_config::TextWidth;
    let (mut app, dir) = notes("md-width", PreviewMode::Preview);
    app.config.markdown_toc = Some(true);
    app.toggle_sidebar();
    settle(&mut app);
    assert_eq!(text_width(&app), MAX_WIDTH);
    assert!(app.menu_checked(MenuCommand::TextWidth(0)));

    let area = app.preview.markdown.area;
    let choose = |app: &mut App, i: usize| {
        right_click(app, (area.x + area.w / 2.0, area.y + 40.0));
        app.run_menu_command(MenuCommand::TextWidth(i));
        settle(app);
    };
    choose(&mut app, 1);
    assert_eq!(app.config.markdown_text_width, Some(TextWidth::Wide));
    // 文档有标题列表：正文左侧为标题指示条留出位置，右侧留白仍为 32 逻辑像素。
    let room = |app: &App| {
        let left = app.preview.markdown.layout.as_ref().unwrap().left;
        (area.right() - 32.0 - left).floor()
    };
    assert_eq!(text_width(&app), WIDE_WIDTH.min(room(&app)));
    assert!(app.menu_checked(MenuCommand::TextWidth(1)));
    choose(&mut app, 2);
    assert_eq!(text_width(&app), room(&app));
    assert!(room(&app) < (area.w - 64.0).floor());
    choose(&mut app, 0);
    assert_eq!(text_width(&app), MAX_WIDTH);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 点标题列表右上角的图钉后，鼠标离开列表也一直展开，状态随窗口状态保存；再点一次取消。
/// 左侧留白不足以容纳钉住的列表时，正文右移并变窄，让出一列；
/// 预览宽度不足以让出时（分栏），列表显示为指示条。
#[test]
fn the_heading_list_can_be_pinned_open() {
    let (mut app, dir) = notes("md-pin", PreviewMode::Preview);
    app.config.markdown_toc = Some(true);
    app.toggle_sidebar();
    settle(&mut app);
    let find = |app: &App, target| {
        (app.hits.markdown_toc.iter())
            .find(|(_, t)| *t == target)
            .map(|h| h.0)
    };
    let bars = find(&app, TocTarget::Bars).unwrap();
    rest_on_toc(&mut app, bars.x + 10.0, bars.y + 10.0);
    paint(&mut app);
    let pin = find(&app, TocTarget::Pin).unwrap();
    click(&mut app, (pin.x + pin.w / 2.0, pin.y + pin.h / 2.0));
    assert!(app.state.markdown_toc_pinned);

    // 鼠标移到正文上：列表仍然展开。
    let area = app.preview.markdown.area;
    app.on_mouse_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
    paint(&mut app);
    assert!(find(&app, TocTarget::Heading(0)).is_some());

    // 正文较宽或铺满时左侧留白不足：正文让出一列，列表保持展开，二者不重叠，正文右边缘不变。
    for width in [winc_config::TextWidth::Wide, winc_config::TextWidth::Full] {
        app.set_text_width(width);
        settle(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let (left, body) = (laid.left, laid.key.width);
        let row = find(&app, TocTarget::Heading(0)).expect("钉住的列表仍然展开");
        assert!(row.right() <= left, "{width:?}: {row:?} {left}");
        assert!(left - area.x >= 180.0 + 12.0, "{width:?}: {left}");
        assert!(left + body <= area.right() - 32.0 + 0.5, "{width:?}");
        // 取消钉住后正文恢复居中，宽于让出一列时。
        app.state.markdown_toc_pinned = false;
        settle(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(laid.left < left && laid.key.width > body, "{width:?}");
        app.state.markdown_toc_pinned = true;
        settle(&mut app);
    }
    // 分栏时让出一列后正文宽度不足：不让出，列表显示为指示条。
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    assert!(find(&app, TocTarget::Heading(0)).is_none());
    app.set_preview_mode(PreviewMode::Preview);
    app.set_text_width(winc_config::TextWidth::Standard);
    settle(&mut app);

    let pin = find(&app, TocTarget::Pin).unwrap();
    click(&mut app, (pin.x + pin.w / 2.0, pin.y + pin.h / 2.0));
    assert!(!app.state.markdown_toc_pinned);
    app.on_mouse_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
    paint(&mut app);
    assert!(find(&app, TocTarget::Heading(0)).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 第一个代码块内部的屏幕坐标，避开角上的复制按钮。
fn code_point(app: &App) -> (f32, f32) {
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let origin = app.preview.markdown.area.y + laid.pad - app.preview.markdown.scroll();
    for (entry, &top) in laid.blocks.iter().zip(&laid.tops) {
        for item in &entry.block.items {
            if let winc_typeset::Item::Code { rect, .. } = item {
                return (
                    laid.left + rect.x + rect.w / 2.0,
                    origin + top + rect.y + rect.h / 2.0,
                );
            }
        }
    }
    panic!("测试文档应包含代码块");
}

/// 从代码块内部的实际右键菜单切换行号，重新打开菜单以使用当前文档目标。
fn toggle_code_line_numbers(app: &mut App) {
    let point = code_point(app);
    right_click(app, point);
    assert!(menu_commands(app).contains(&(MenuCommand::MarkdownLineNumbers, true)));
    app.run_menu_command(MenuCommand::MarkdownLineNumbers);
    settle(app);
}

/// 代码块行号只出现在代码块内部的右键菜单；光标留在代码中不影响正文菜单。
#[test]
fn code_line_number_option_follows_the_clicked_code_block_instead_of_the_caret() {
    for (name, mode) in [
        ("md-number-menu-live", PreviewMode::Preview),
        ("md-number-menu-split", PreviewMode::Split),
    ] {
        let (mut app, dir) = notes(name, mode);
        put_caret(&mut app, "let b", true);
        let text = doc_text(&app);
        let caret = text[..text.find("let b").unwrap() + "let b".len()]
            .chars()
            .count();
        assert_eq!(app.editor.active().unwrap().selection.head, caret);
        let body_point = point_of(&app, 0);
        right_click(&mut app, body_point);
        let body_commands = menu_commands(&app);
        assert!(
            !body_commands
                .iter()
                .any(|(command, _)| { *command == MenuCommand::MarkdownLineNumbers })
        );
        let inside = code_point(&app);
        right_click(&mut app, inside);
        let code_commands = menu_commands(&app);
        assert!(code_commands.contains(&(MenuCommand::MarkdownLineNumbers, true)));
        for commands in [&body_commands, &code_commands] {
            assert!(commands.iter().all(|(command, _)| {
                !matches!(command.label(), "显示行号" | "Show Line Numbers")
            }));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 预览左侧行号默认隐藏；设置开关同时控制行号留白，且不修改代码块内部行号。
#[test]
fn source_line_numbers_default_to_hidden_and_toggle_from_settings() {
    let (mut app, dir) = notes("md-source-number-settings", PreviewMode::Preview);
    assert_eq!(app.config.markdown_source_line_numbers, None);
    app.config.markdown_toc = Some(true);
    app.toggle_sidebar();
    app.set_text_width(winc_config::TextWidth::Full);
    settle(&mut app);

    let geometry = |app: &App| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        (laid.left, laid.key.width, laid.key.bleed)
    };
    let code_numbers = |app: &App| app.preview.markdown.layout.as_ref().unwrap().key.numbers;
    let without_source = geometry(&app);
    assert_eq!(app.hits.markdown_numbers, 0.0);
    assert!(!app.switch_on(Setting::MarkdownSourceLineNumbers));
    assert!(code_numbers(&app) && app.menu_checked(MenuCommand::MarkdownLineNumbers));

    app.settings_toggle(Setting::MarkdownSourceLineNumbers);
    settle(&mut app);
    assert_eq!(app.config.markdown_source_line_numbers, Some(true));
    assert!(app.switch_on(Setting::MarkdownSourceLineNumbers));
    let source_room = app.hits.markdown_numbers;
    assert!(source_room > 0.0);
    let with_source = geometry(&app);
    assert!(with_source.0 > without_source.0 && with_source.1 < without_source.1);
    assert!(code_numbers(&app));
    assert_eq!(app.config.markdown_line_numbers, None);

    toggle_code_line_numbers(&mut app);
    assert_eq!(app.config.markdown_line_numbers, Some(false));
    assert!(!code_numbers(&app));
    assert!(app.switch_on(Setting::MarkdownSourceLineNumbers));
    assert_eq!(app.hits.markdown_numbers, source_room);
    assert_eq!(geometry(&app), with_source);

    app.settings_toggle(Setting::MarkdownSourceLineNumbers);
    settle(&mut app);
    assert_eq!(app.config.markdown_source_line_numbers, Some(false));
    assert!(!app.switch_on(Setting::MarkdownSourceLineNumbers));
    assert_eq!(app.hits.markdown_numbers, 0.0);
    assert_eq!(geometry(&app), without_source);
    assert!(!code_numbers(&app));

    toggle_code_line_numbers(&mut app);
    assert!(code_numbers(&app));
    assert_eq!(app.config.markdown_source_line_numbers, Some(false));
    assert_eq!(app.hits.markdown_numbers, 0.0);
    assert_eq!(geometry(&app), without_source);

    app.settings_toggle(Setting::MarkdownSourceLineNumbers);
    settle(&mut app);
    let mut reset = app.config.clone();
    reset.markdown_source_line_numbers = None;
    app.adopt_config(reset);
    settle(&mut app);
    assert_eq!(app.config.markdown_source_line_numbers, None);
    assert!(!app.switch_on(Setting::MarkdownSourceLineNumbers));
    assert_eq!(app.hits.markdown_numbers, 0.0);
    assert_eq!(geometry(&app), without_source);
    assert!(code_numbers(&app));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 预览行号占用正文左侧的一列；取消后该区域恢复到默认隐藏时的画面。
#[test]
fn disabling_source_line_numbers_restores_the_preview_gutter_pixels() {
    let (mut app, dir) = live_doc("md-source-number-pixels", "第一段\n\n第二段\n\n第三段\n");
    assert_eq!(app.config.markdown_source_line_numbers, None);
    assert_eq!(app.hits.markdown_numbers, 0.0);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let area = app.preview.markdown.area;
    // 开启行号后正文右移，行号绘制在原正文左边缘，而不是默认正文左侧的空白中。
    let x0 = ((laid.left + 4.0).max(area.x + 4.0) * SCALE).ceil() as usize;
    let x1 = ((laid.left + 36.0).min(area.right()) * SCALE).floor() as usize;
    let y0 = ((area.y + laid.pad).max(area.y) * SCALE).ceil() as usize;
    let y1 = ((area.y + laid.pad + laid.height).min(area.bottom()) * SCALE).floor() as usize;
    assert!(x0 < x1 && y0 < y1);
    let samples = |app: &App| {
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let mut pixels = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                pixels.push(image.pixels[y * image.width as usize + x]);
            }
        }
        pixels
    };
    let hidden = samples(&app);

    app.settings_toggle(Setting::MarkdownSourceLineNumbers);
    settle(&mut app);
    assert!(app.hits.markdown_numbers > 0.0);
    assert!(app.switch_on(Setting::MarkdownSourceLineNumbers));
    assert_ne!(samples(&app), hidden, "开启预览行号后应绘制左侧行号");

    app.settings_toggle(Setting::MarkdownSourceLineNumbers);
    settle(&mut app);
    assert_eq!(app.config.markdown_source_line_numbers, Some(false));
    assert_eq!(app.hits.markdown_numbers, 0.0);
    assert!(!app.switch_on(Setting::MarkdownSourceLineNumbers));
    assert_eq!(samples(&app), hidden, "取消后应清除原文行号墨迹");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 默认标准正文在关闭预览行号时使用完整宽度；开启后只扣除一列，取消后完全恢复。
#[test]
fn the_default_body_width_recovers_the_source_number_column() {
    let (mut app, dir) = live_doc("md-source-number-standard", "第一段\n\n第二段\n");
    assert_eq!(app.config.markdown_text_width, None);
    assert_eq!(app.config.markdown_source_line_numbers, None);
    app.config.markdown_toc = Some(false);
    app.config.markdown_drag = Some(false);
    app.toggle_sidebar();
    settle(&mut app);

    let geometry = |app: &App| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        (laid.left, laid.key.width, laid.key.bleed)
    };
    let hidden = geometry(&app);
    assert_eq!(hidden.1, MAX_WIDTH);
    assert_eq!(app.hits.markdown_numbers, 0.0);

    app.settings_toggle(Setting::MarkdownSourceLineNumbers);
    settle(&mut app);
    let room = app.hits.markdown_numbers;
    let shown = geometry(&app);
    assert!(room > 0.0);
    assert_eq!(shown.0, hidden.0 + room);
    assert_eq!(shown.1, (MAX_WIDTH - room).floor());
    assert!(shown.1 < hidden.1);
    assert_eq!(app.config.markdown_text_width, None);

    app.settings_toggle(Setting::MarkdownSourceLineNumbers);
    settle(&mut app);
    assert_eq!(app.config.markdown_source_line_numbers, Some(false));
    assert_eq!(app.hits.markdown_numbers, 0.0);
    assert_eq!(geometry(&app), hidden);
    assert_eq!(app.config.markdown_text_width, None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 关闭原文行号后正文不为其让宽；代码块行号不影响布局，原文行号独立控制留白。
#[test]
fn preview_body_width_does_not_reserve_a_source_number_gutter() {
    let (mut app, dir) = notes("md-no-source-gutter", PreviewMode::Preview);
    app.config.markdown_toc = Some(true);
    app.config.markdown_source_line_numbers = Some(false);
    app.toggle_sidebar();
    app.set_text_width(winc_config::TextWidth::Full);
    settle(&mut app);
    let area = app.preview.markdown.area;
    let geometry = |app: &App| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        (laid.left, laid.key.width, laid.key.bleed)
    };
    let with_code_numbers = geometry(&app);
    // 只有标题指示条需要 44 像素，右侧仍保留正文的 32 像素留白。
    assert_eq!(with_code_numbers.0, area.x + 44.0);
    assert_eq!(with_code_numbers.1, (area.w - 44.0 - 32.0).floor());
    app.config.markdown_line_numbers = Some(false);
    settle(&mut app);
    assert_eq!(geometry(&app), with_code_numbers);

    app.config.markdown_source_line_numbers = Some(true);
    settle(&mut app);
    let source_room = app.hits.markdown_numbers;
    assert!(source_room > 0.0);
    let with_source_numbers = geometry(&app);
    assert_eq!(with_source_numbers.0, area.x + 44.0 + source_room);
    assert_eq!(
        with_source_numbers.1,
        (area.w - 44.0 - source_room - 32.0).floor()
    );
    app.config.markdown_line_numbers = Some(true);
    settle(&mut app);
    assert_eq!(geometry(&app), with_source_numbers);
    let _ = std::fs::remove_dir_all(&dir);

    let (mut app, dir) = live_doc("md-no-source-number-ink", "第一段\n\n第二段\n\n第三段\n");
    app.config.markdown_source_line_numbers = Some(false);
    put_caret(&mut app, "第二段", true);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let area = app.preview.markdown.area;
    let background = pixel(&app, (area.x + 2.0, area.y + laid.pad));
    for y in
        (area.y as i32 + laid.pad as i32)..(area.y as i32 + laid.pad as i32 + laid.height as i32)
    {
        for x in (laid.left as i32 - 40)..(laid.left as i32 - 4) {
            assert_eq!(
                pixel(&app, (x as f32, y as f32)),
                background,
                "左侧不应绘制整文行号"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 代码块内的行号在点击编辑前后都保持位置；不属于正文，关闭设置后完全移除。
#[test]
fn editable_code_blocks_keep_their_own_line_numbers_when_clicked() {
    let (mut app, dir) = live_doc(
        "md-live-code-numbers",
        "前文\n\n```rust\nfn a() {}\nlet b = 1;\nlet c = 2;\n```\n\n后文\n",
    );
    let numbers = |app: &App| {
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .blocks
            .iter()
            .flat_map(|entry| entry.block.items.iter())
            .filter_map(|item| match item {
                winc_typeset::Item::Text {
                    text, span: None, ..
                } if text.parse::<usize>().is_ok() => Some(text.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let source = doc_text(&app).find("let b").unwrap();
    let point = |app: &App| {
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .caret_point(source)
            .unwrap()
    };
    let before = point(&app);
    assert_eq!(numbers(&app), ["1", "2", "3"]);
    let shown = full_text(&app).unwrap();
    let at = shown[..shown.find("let b").unwrap()].chars().count();
    let click_at = point_of(&app, at);
    click(&mut app, click_at);
    settle(&mut app);
    assert_eq!(numbers(&app), ["1", "2", "3"]);
    assert_eq!(point(&app), before);
    assert_eq!(full_text(&app).unwrap(), shown);
    app.config.markdown_line_numbers = Some(false);
    settle(&mut app);
    assert!(numbers(&app).is_empty());
    assert!(point(&app).0 < before.0);
    assert_eq!(full_text(&app).unwrap(), shown);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn code_blocks_keep_language_labels_out_of_the_layout_after_fence_and_content_edits() {
    let source = "前文\n\n~~~js\nconst first = 1;\n~~~\n\n    second\n\n后文\n";
    let (mut app, dir) = live_doc("md-code-language-labels", source);
    let labels = |app: &App| {
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .blocks
            .iter()
            .flat_map(|entry| entry.block.items.iter())
            .filter_map(|item| match item {
                winc_typeset::Item::Text {
                    text,
                    font:
                        cpui_render::Font {
                            kind: cpui_render::FontKind::Ui,
                            ..
                        },
                    span: None,
                    ..
                } => Some(text.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for needle in ["first", "js", "second", "后文"] {
        put_caret(&mut app, needle, true);
        assert!(
            labels(&app).is_empty(),
            "语言由代码框控件显示，不再重复排版"
        );
        let shown = full_text(&app).unwrap();
        assert!(!shown.contains("JavaScript") && !shown.contains("Plain Text"));
    }
    // 改写围栏语言也不会把原有底部装饰文字重新排入代码框。
    let from = source[..source.find("js").unwrap()].chars().count();
    app.select(from, from + 2);
    app.run(winc_editor::Command::Paste("py".into()));
    settle(&mut app);
    assert!(labels(&app).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// 只读的预览（分栏的右侧）中代码块从 1 起编行号；行号不是正文的一部分，全选复制时不带出。
/// 行号由单独的设置控制：编辑区的行号设置不影响预览；在预览的右键菜单中关闭后不再编号，菜单项
/// 随之取消打勾。
#[test]
fn code_blocks_are_numbered_in_the_read_only_preview() {
    let (mut app, dir) = notes("md-code-numbers", PreviewMode::Split);
    assert!(!app.markdown_live());
    let key = |app: &App| app.preview.markdown.layout.as_ref().unwrap().key.numbers;
    assert!(key(&app));
    let text = full_text(&app).unwrap();
    assert!(text.contains("fn a() {}\nlet b = 1;\nlet c = 2;"), "{text}");
    assert!(!text.contains("1fn") && !text.contains("2let"));

    app.settings_toggle(Setting::LineNumbers);
    settle(&mut app);
    assert!(key(&app));
    assert!(app.menu_checked(MenuCommand::MarkdownLineNumbers));
    let point = code_point(&app);
    right_click(&mut app, point);
    assert!(menu_commands(&app).contains(&(MenuCommand::MarkdownLineNumbers, true)));
    app.run_menu_command(MenuCommand::MarkdownLineNumbers);
    settle(&mut app);
    assert_eq!(app.config.markdown_line_numbers, Some(false));
    assert!(!key(&app) && !app.menu_checked(MenuCommand::MarkdownLineNumbers));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 截图：钉住的标题列表、代码块的行号与正文铺满。
#[test]
#[ignore = "截图，手动运行"]
fn shoot_preview_options() {
    let (mut app, dir) = notes("md-options-shot", PreviewMode::Preview);
    app.config.markdown_toc = Some(true);
    app.toggle_sidebar();
    app.state.markdown_toc_pinned = true;
    settle(&mut app);
    shoot(&mut app, "md-options-live");
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    shoot(&mut app, "md-options-split");
    app.set_preview_mode(PreviewMode::Preview);
    app.set_text_width(winc_config::TextWidth::Full);
    settle(&mut app);
    shoot(&mut app, "md-options-full");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 能否预览取决于文档当前的语言：未保存的新文件和扩展名不符的文件在状态栏中选择语言后可以预览；
/// 预览中换成不可预览的语言时回到源代码。
/// 只看 Markdown 预览时，状态栏的只读开关锁定预览里的编辑；换到源代码就解除。
#[test]
fn the_status_lock_freezes_the_markdown_preview() {
    use crate::app::input::context_menu::{MenuCommand, MenuEntry};

    let dir = sample_folder("preview-lock");
    let mut app = app_with(&dir.join("a.txt"), false);
    app.use_language(winc_syntax::find("markdown").unwrap());
    app.run(Command::Insert("# 标题\n\n正文\n".into()));
    let lock_button = |app: &mut App| {
        paint(app);
        let found = app
            .hits
            .status
            .iter()
            .find(|(_, i)| *i == StatusItem::ReadOnly);
        found.map(|(rect, _)| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0))
    };
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    assert!(app.markdown_live());

    // 点击锁图标弹出完整菜单，包含当前文档/预览只读和全部只读两项。
    let at = lock_button(&mut app).expect("只看预览时也有开关");
    click(&mut app, at);
    let menu = app
        .overlays
        .context_menu
        .as_ref()
        .expect("Markdown 预览下点击只读按钮应弹出菜单");
    assert!(
        menu.entries
            .contains(&MenuEntry::Item(MenuCommand::ReadOnly(true), true))
    );
    assert!(
        menu.entries
            .contains(&MenuEntry::Item(MenuCommand::ReadOnlyAll(true), true))
    );
    app.run_menu_command(MenuCommand::ReadOnly(true));
    assert!(!app.markdown_live());
    let text = app.editor.active().unwrap().text_range(0, usize::MAX);
    app.run(Command::Insert("x".into()));
    assert_eq!(app.editor.active().unwrap().text_range(0, usize::MAX), text);

    // 取消预览锁定恢复编辑。
    click(&mut app, at);
    app.run_menu_command(MenuCommand::ReadOnly(false));
    assert!(app.markdown_live());

    // 开启「全部只读」后，Markdown 预览下锁按钮仍然显示，可继续点开取消。
    click(&mut app, at);
    app.run_menu_command(MenuCommand::ReadOnlyAll(true));
    assert!(!app.markdown_live());
    let at = lock_button(&mut app).expect("全部只读时 Markdown 预览仍应显示锁按钮");
    click(&mut app, at);
    let menu = app.overlays.context_menu.as_ref().expect("应弹出只读菜单");
    assert!(
        menu.entries
            .contains(&MenuEntry::Item(MenuCommand::ReadOnlyAll(false), true))
    );
    app.run_menu_command(MenuCommand::ReadOnlyAll(false));
    assert!(app.markdown_live());

    // 单独锁定预览后切回源代码自动解除。
    click(&mut app, at);
    app.run_menu_command(MenuCommand::ReadOnly(true));
    app.set_preview_mode(PreviewMode::Source);
    assert!(app.editor.active().unwrap().readonly_reason().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 标题多到列表放不下时只列出一段：滚轮在列表上时逐行移动列表，不滚动正文；正文滚到另一节后
/// 列表回到当前所在的一节。
#[test]
fn a_heading_list_too_long_for_the_view_scrolls_by_the_wheel() {
    let dir = sample_folder("md-toc-scroll");
    let path = dir.join("book.md");
    let text: String = (0..120)
        .map(|i| format!("## Chapter {i}\n\nText of chapter {i}.\n\n"))
        .collect();
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.markdown_toc = Some(true);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let find = |app: &App, target| {
        (app.hits.markdown_toc.iter())
            .find(|(_, t)| *t == target)
            .map(|h| h.0)
    };
    let listed = |app: &App| {
        let rows = app.hits.markdown_toc.iter().filter_map(|(_, t)| match t {
            TocTarget::Heading(i) => Some(*i),
            _ => None,
        });
        rows.collect::<Vec<_>>()
    };
    let bars = find(&app, TocTarget::Bars).unwrap();
    rest_on_toc(&mut app, bars.x + 10.0, bars.y + 10.0);
    paint(&mut app);
    let first = listed(&app);
    assert!(first.len() < 120 && first[0] == 0, "{first:?}");

    // 滚轮在列表上：列表下移三行，正文不动。
    let row = find(&app, TocTarget::Heading(2)).unwrap();
    app.on_mouse_move(row.x + 30.0, row.y + row.h / 2.0);
    // 滚轮位移是物理像素。
    let scale = app.frame.renderer.as_ref().unwrap().scale();
    let wheel = |app: &mut App, dy: f64| {
        let dy = dy * f64::from(scale);
        app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, dy)));
        paint(app);
    };
    wheel(&mut app, -3.0 * f64::from(row.h));
    assert_eq!(listed(&app)[0], 3);
    assert_eq!(app.preview.markdown.scroll(), 0.0);
    shoot(&mut app, "md-toc-scroll");

    // 滚到尽头为止：最后一行是最后一个标题。
    wheel(&mut app, -1.0e5);
    assert_eq!(listed(&app).last(), Some(&119));
    wheel(&mut app, 1.0e5);
    assert_eq!(listed(&app), first);

    // 滚动条和其他区域的一样：鼠标在列表右边缘时显示，按住滑块拖到底列到最后一个标题，
    // 拖动期间列表不收起。
    let track = app.preview.markdown.toc_list.track;
    let x = track.right() - 4.0;
    app.on_mouse_move(x, track.y + track.h / 2.0);
    paint(&mut app);
    assert_eq!(
        app.scrollbar_shown(crate::app::ScrollArea::MarkdownToc),
        1.0
    );
    app.on_mouse_move(x, track.y + track.h * 0.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x, track.bottom() + 40.0);
    paint(&mut app);
    assert_eq!(listed(&app).last(), Some(&119));
    app.on_mouse_move(x, track.bottom() - 4.0);
    app.on_mouse_up(MouseButton::Left);
    app.on_mouse_move(row.x + 30.0, row.y + row.h / 2.0);
    paint(&mut app);
    assert_eq!(listed(&app).last(), Some(&119));
    wheel(&mut app, 1.0e5);

    // 点列表里的标题跳到那一节，列表回到以它为中心的位置。
    wheel(&mut app, -40.0 * f64::from(row.h));
    let far = listed(&app)[5];
    let at = find(&app, TocTarget::Heading(far)).unwrap();
    click(&mut app, (at.x + 30.0, at.y + at.h / 2.0));
    settle(&mut app);
    assert!(app.preview.markdown.scroll() > 0.0);
    assert_eq!(app.preview.markdown.toc_list.shift, 0);

    let _ = std::fs::remove_dir_all(&dir);
}
