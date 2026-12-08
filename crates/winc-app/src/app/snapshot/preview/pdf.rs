//! PDF 预览的测试：翻页、缩放、查找和位置的记录。

use super::*;

#[test]
fn clicking_table_cells_once_keeps_the_page_still() {
    let filler = "前文\n\n".repeat(40);
    let (mut app, dir) = live_doc(
        "md-table-click",
        &format!("{filler}| a | b |\n|---|---|\n| c |  |\n|  |  |\n\n{filler}"),
    );
    // 将表格滚动到屏幕中部。
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let a = shown.chars().position(|s| s == 'a').unwrap();
    let top = crate::app::preview::markdown::laid::offset_top(&app, a).unwrap();
    app.preview
        .markdown
        .scroll_to(top - app.preview.markdown.area.h / 2.0);
    settle(&mut app);
    let at = |c: char| shown.chars().position(|s| s == c).unwrap();
    let (a, b, c) = (
        point_of(&app, at('a')),
        point_of(&app, at('b')),
        point_of(&app, at('c')),
    );
    let row = c.1 - a.1;
    app.preview.markdown.frozen = Some(crate::app::animation::MARKDOWN_MOTION / 2);
    let table = |caret: &str| format!("{filler}{caret}\n\n{filler}");
    // 模拟实际点击：按住鼠标期间绘制数帧并小幅移动指针，松开后再绘制。
    // 单击一次即进入该单元格，页面不滚动。
    let scroll = app.preview.markdown.scroll();
    let mut click = |(x, y): (f32, f32), want: &str| {
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        paint(&mut app);
        app.on_mouse_move(x + 1.0, y + 1.0);
        paint(&mut app);
        app.on_mouse_up(MouseButton::Left);
        settle(&mut app);
        assert_eq!(with_caret(&app), table(want));
        assert_eq!(app.preview.markdown.scroll(), scroll, "{want}");
    };
    click(
        (b.0 + 8.0, c.1 + 4.0),
        "| a | b |\n|---|---|\n| c | | |\n|  |  |",
    );
    click(
        (c.0 + 8.0, c.1 + row + 4.0),
        "| a | b |\n|---|---|\n| c |  |\n| | |  |",
    );
    click(
        (c.0 + 1.0, c.1 + 4.0),
        "| a | b |\n|---|---|\n| |c |  |\n|  |  |",
    );
    click(
        (b.0 + 8.0, c.1 + row + 4.0),
        "| a | b |\n|---|---|\n| c |  |\n|  | | |",
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn table_edits_do_not_scroll_the_page() {
    use crate::app::snapshot::editor::navigation::press;
    use crate::keymap::KeyCode;

    use_vscode_keys();
    let filler = "前文\n\n".repeat(60);
    let (mut app, dir) = live_doc(
        "md-table-still",
        &format!("{filler}| a | b |\n|---|---|\n| c | d |\n\n{filler}"),
    );
    put_caret(&mut app, "c", true);
    // 将表格滚动到屏幕中部：光标不会移出可见区域，页面无需随之滚动。
    let view = app.preview.markdown.area.h;
    app.preview
        .markdown
        .scroll_to(app.preview.markdown.scroll() + view / 2.0);
    settle(&mut app);
    let scroll = app.preview.markdown.scroll();
    assert!(scroll > view, "表格在第一屏以下");
    // 插入行、删除行、删除表格都是文字修改：上方内容不移动，页面不滚动。
    let key = |app: &mut App, mods: &[&str], key: KeyCode| {
        assert!(press(app, mods, key));
        // 先绘制一帧（解析结果尚未返回），再等待解析完成。
        paint(app);
        settle(app);
    };
    key(&mut app, &["cmd"], KeyCode::Enter);
    assert!(doc_text(&app).contains("|  |  |"));
    assert_eq!(app.preview.markdown.scroll(), scroll, "加行");
    key(&mut app, &["cmd", "shift"], KeyCode::Backspace);
    assert_eq!(app.preview.markdown.scroll(), scroll, "删行");
    assert!(app.live_table_tool("delete"));
    paint(&mut app);
    settle(&mut app);
    assert!(!doc_text(&app).contains("| c |"));
    assert_eq!(app.preview.markdown.scroll(), scroll, "删表格");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 宽度超过一行的流程图：多个子图并排，节点文字较长，结构来自实际的架构图。
const WIDE_DIAGRAM: &str = "```mermaid
flowchart TD
  subgraph FE[前端构建]
    Next[Next.js 16 / React 19<br/>Chat UI / Admin Console]
  end
  User[用户 / 管理员浏览器]
  subgraph Go[Go 单运行时]
    Static[静态资源托管]
    Gin[Gin HTTP API]
    App[Application<br/>权限 / 路由 / 文件 / 计费 / 审计]
    Infra[Infra Adapters<br/>协议 / 数据 / 缓存 / 存储]
  end
  subgraph Ext[外部能力]
    Models[模型服务商<br/>OpenAI / Anthropic / Google / xAI / OpenRouter]
    Tools[工具服务<br/>MCP / 官方原生工具]
    Extractors[可选文件处理<br/>Tika / Docling / OCR]
  end
  subgraph Data[数据与存储]
    DB[PostgreSQL + pgvector<br/>或 SQLite + sqlite-vec]
    Cache[Redis 或进程内缓存]
    Storage[本地文件 / S3 兼容存储]
  end
  Next --> Static
  User --> Static
  User --> Gin
  Gin --> App
  App --> Infra
  Infra --> Models
  Infra --> Tools
  Infra --> Extractors
  Infra --> DB
  Infra --> Cache
  Infra --> Storage
```
";

#[test]
fn wide_diagrams_fit_without_shrinking_below_readable_type() {
    let (mut app, dir) = live_doc(
        "md-mermaid-wide",
        &format!("前文\n\n{WIDE_DIAGRAM}\n后文\n"),
    );
    // 宽视口完整放下，窄分栏遵守上游字号下限；不能为了强行塞下固定边距把文字继续缩小。
    for mode in [PreviewMode::Preview, PreviewMode::Split] {
        app.set_preview_mode(mode);
        settle(&mut app);
        let over = crate::view::preview::markdown::tests::overflow(&app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let label_size = laid
            .blocks
            .iter()
            .flat_map(|block| block.block.items.iter())
            .find_map(|item| match item {
                winc_typeset::Item::Text { text, font, .. } if text.contains("Next.js") => {
                    Some(font.size)
                }
                _ => None,
            })
            .expect("流程图中保留节点文字");
        let minimum = laid.key.base * 0.875 * 0.5;
        assert!(
            label_size >= minimum - 0.01,
            "{mode:?}: {label_size} < {minimum}"
        );
        if mode == PreviewMode::Preview {
            assert!(over <= 0.5, "宽视口超出 {over}");
        } else if over > 0.5 {
            assert!(
                (label_size - minimum).abs() < 0.01,
                "仅到达字号下限时允许溢出"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// PDF 打开后逐页显示：只渲染视口附近的页，缓存中只保留这几页；滚动到结尾后，前面的页从缓存中
/// 移除。文件损坏时显示原因，以及「重试」「用默认应用打开」两个按钮。
#[cfg(any(target_os = "macos", windows))]
#[test]
fn pdf_files_render_only_the_pages_in_view() {
    use winit::keyboard::{Key, NamedKey};

    let dir = sample_folder("pdf-pages");
    let path = dir.join("手册.pdf");
    std::fs::write(&path, sample_pdf(30)).unwrap();
    let mut app = open_pdf(&path, false);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.unsupported, Some(winc_editor::Unsupported::Pdf));
    assert!(doc.readonly);
    assert_eq!(app.preview.pdf.area, app.layout.editor);
    assert_eq!(
        app.preview
            .pdf
            .pages
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .len(),
        30
    );
    let first: Vec<usize> = app.preview.pdf.rendered.keys().copied().collect();
    assert!(first.contains(&0), "{first:?}");
    assert!(first.len() <= 4, "{first:?}");

    assert!(app.pdf_key(&Key::Named(NamedKey::End)));
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    assert_eq!(app.preview.pdf.scroll, app.preview.pdf.max_scroll());
    let last: Vec<usize> = app.preview.pdf.rendered.keys().copied().collect();
    assert!(last.contains(&29) && !last.contains(&0), "{last:?}");
    assert!(last.len() <= 4, "{last:?}");

    // 回归：页面滚出预览顶部时，超出预览区域的部分（包括边框）不绘制到标签栏上。
    let above = |app: &mut App| {
        paint(app);
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let scale = app.frame.renderer.as_ref().unwrap().scale();
        let rows = (app.preview.pdf.area.y * scale).floor() as usize;
        image.pixels[..rows * image.width as usize].to_vec()
    };
    app.preview.pdf.scroll = 0.0;
    let before = above(&mut app);
    app.preview.pdf.scroll = 300.0;
    assert_eq!(above(&mut app), before);

    let broken = dir.join("损坏.pdf");
    std::fs::write(&broken, b"not a pdf").unwrap();
    app.open_path(&broken);
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    assert_eq!(
        app.preview
            .pdf
            .pages
            .as_ref()
            .unwrap()
            .as_ref()
            .err()
            .map(String::as_str),
        Some(winc_i18n::t!("preview-pdf-invalid"))
    );
    assert_eq!(app.hits.placeholder.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 停下滚动时先渲染跨过视口中线的页，视口外预取的页排在它之后。正文的页还没渲染好时，缩略图栏
/// 已有的缩略图先放大显示；没有缩略图时显示白色底。
#[cfg(any(target_os = "macos", windows))]
#[test]
fn pdf_pages_in_view_render_first_and_thumbnails_stand_in() {
    let dir = sample_folder("pdf-order");
    let path = dir.join("长文档.pdf");
    std::fs::write(&path, sample_pdf(30)).unwrap();
    let mut app = open_pdf(&path, false);

    app.preview.pdf.scroll = app.preview.pdf.place_y(15, 0.0).unwrap();
    paint(&mut app);
    let order = app.pdf_render_order();
    let current = app.preview.pdf.page.unwrap().0;
    assert_eq!(
        order.first().map(|&(page, _)| page),
        Some(current),
        "{order:?}"
    );
    let above = order.iter().position(|&(page, _)| page == current - 1);
    assert!(above.is_some_and(|at| at > 0), "{order:?}");

    // 样本的每页有一个红色方块：正文中（缩略图栏右侧）出现红色，说明这一页画出了内容。
    app.preview.pdf.scroll = 0.0;
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    assert!(app.preview.pdf.thumbs.contains_key(&0));
    let red_in_body = |app: &App| {
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let (area, strip) = (app.preview.pdf.area, app.preview.pdf.strip);
        let px = |v: f32| (v * SCALE) as usize;
        let width = image.width as usize;
        (px(area.y)..px(area.bottom())).any(|y| {
            (px(strip.right()) + 1..px(area.right())).any(|x| {
                let c = image.pixels[y * width + x];
                let (r, g, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
                r > 200 && g < 80 && b < 80
            })
        })
    };
    assert!(red_in_body(&app));
    // 测试中绘制不收取渲染线程的结果：清空正文的位图后，这一帧只能用缩略图占位。
    app.preview.pdf.rendered.clear();
    paint(&mut app);
    assert!(red_in_body(&app));
    app.preview.pdf.rendered.clear();
    app.preview.pdf.thumbs.clear();
    paint(&mut app);
    assert!(!red_in_body(&app));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 预览中的 PDF 可以被其他程序改写，例如 LaTeX、Typst 重新编译：预览不占用文件，改写后按新的
/// 内容重新打开。回归：Windows 上按路径打开时系统映射着整个文件，改写失败（#609）。
#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_previewed_pdf_can_be_rewritten_by_other_programs() {
    let dir = sample_folder("pdf-rewrite");
    let path = dir.join("论文.pdf");
    std::fs::write(&path, sample_pdf(3)).unwrap();
    let mut app = open_pdf(&path, false);
    let count = |app: &App| {
        let pages = app.preview.pdf.pages.as_ref().unwrap();
        pages.as_ref().unwrap().len()
    };
    assert_eq!(count(&app), 3);

    // 渲染线程仍持有文档时改写文件。
    std::fs::write(&path, sample_pdf(5)).unwrap();
    app.check_disk();
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    assert_eq!(count(&app), 5);
    let _ = std::fs::remove_dir_all(&dir);
}

/// PDF 预览有常驻的滚动条：按住滑块拖到底即滚到结尾，途中不选中任何内容。
#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_pdf_preview_scrolls_by_its_scrollbar() {
    use crate::layout::{Scrollbar, scrollbar_thumb};

    let dir = sample_folder("pdf-scrollbar");
    let path = dir.join("长文档.pdf");
    std::fs::write(&path, sample_pdf(30)).unwrap();
    let mut app = open_pdf(&path, false);
    let area = app.preview.pdf.area;
    assert!(app.preview.pdf.max_scroll() > area.h);

    // 内容溢出时滚动条即显示，滚动后仍保持。
    app.on_mouse_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
    assert_eq!(app.scrollbar_shown(ScrollArea::Pdf), 1.0);
    app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        0.0, -200.0,
    )));
    paint(&mut app);
    assert_eq!(app.scrollbar_shown(ScrollArea::Pdf), 1.0);

    // 按住滑块拖到底：滚到结尾；拖回顶部：回到开头。
    let thumb = scrollbar_thumb(area, app.preview.pdf.scroll, app.preview.pdf.height).unwrap();
    app.on_mouse_move(area.right() - 3.0, thumb.y + thumb.h / 2.0);
    assert!(matches!(
        app.pointer.hover,
        Hover::Scrollbar(Scrollbar::Pdf)
    ));
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(area.right() - 3.0, area.bottom() + 50.0);
    assert_eq!(app.preview.pdf.scroll, app.preview.pdf.max_scroll());
    app.on_mouse_move(area.right() - 3.0, area.y - 50.0);
    assert_eq!(app.preview.pdf.scroll, 0.0);
    app.on_mouse_up(MouseButton::Left);

    let _ = std::fs::remove_dir_all(&dir);
}

/// PDF 预览左侧有缩略图栏：只渲染栏内附近的页，点击缩略图跳到该页，栏随当前页滚动，有自己的
/// 滚动条；右下角工具栏上的开关显示或隐藏它，并记入状态。
#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_pdf_preview_lists_page_thumbnails() {
    use crate::app::preview::pdf::PdfTool;

    let dir = sample_folder("pdf-thumbnails");
    let path = dir.join("长文档.pdf");
    std::fs::write(&path, sample_pdf(30)).unwrap();
    let mut app = open_pdf(&path, false);
    let (area, strip) = (app.preview.pdf.area, app.preview.pdf.strip);
    assert!(strip.w > 0.0 && strip.h == area.h && strip.x == area.x);
    // 只渲染栏内及其上下各一项的缩略图，不是全部 30 页；正文的页不受影响。
    let listed = app.preview.pdf.thumbs.len();
    assert!((3..30).contains(&listed), "{listed}");
    assert!(app.preview.pdf.thumbs.contains_key(&0) && app.preview.pdf.rendered.contains_key(&0));

    // 点击第 3 页的缩略图：正文滚动到该页，栏内该页成为当前页。
    let (third, to) = app.hits.pdf_thumbs[2];
    assert!(to > 0.0);
    click(&mut app, (third.x + third.w / 2.0, third.y + third.h / 2.0));
    assert_eq!(app.preview.pdf.scroll, to);
    paint(&mut app);
    assert_eq!(app.preview.pdf.current, 2);

    // 在栏上滚动只滚动栏，正文不动；在正文上滚动到结尾后，栏跟到最后一页。
    app.on_mouse_move(strip.x + strip.w / 2.0, strip.y + strip.h / 2.0);
    app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        0.0, -400.0,
    )));
    assert!(app.preview.pdf.strip_scroll > 0.0);
    assert_eq!(app.preview.pdf.scroll, to);
    app.scroll_pdf(-f32::MAX);
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    assert_eq!(app.preview.pdf.current, 29);
    assert!(app.preview.pdf.thumbs.contains_key(&29) && !app.preview.pdf.thumbs.contains_key(&0));
    assert!(
        app.hits
            .pdf_thumbs
            .iter()
            .any(|(rect, _)| rect.bottom() >= strip.bottom() - 40.0)
    );

    // 栏内有滚动条：按住滑块拖到底，栏滚到最后；正文不动。
    let scroll = app.preview.pdf.scroll;
    let strip = app.preview.pdf.strip;
    let (at, content) = (app.preview.pdf.strip_scroll, app.preview.pdf.strip_height);
    let thumb = crate::layout::scrollbar_thumb(strip, at, content).unwrap();
    app.on_mouse_move(strip.right() - 3.0, thumb.y + thumb.h / 2.0);
    assert!(matches!(
        app.pointer.hover,
        Hover::Scrollbar(crate::layout::Scrollbar::PdfStrip)
    ));
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(strip.right() - 3.0, strip.y - 50.0);
    assert_eq!(app.preview.pdf.strip_scroll, 0.0);
    app.on_mouse_move(strip.right() - 3.0, strip.bottom() + 50.0);
    assert_eq!(app.preview.pdf.strip_scroll, content - strip.h);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.preview.pdf.scroll, scroll);

    // 点击工具栏上的开关：隐藏缩略图栏，正文占满预览区域，缩略图释放；再点一次恢复。
    let tool = |app: &App, tool: PdfTool| {
        let (rect, _) = *app.hits.pdf_tools.iter().find(|(_, t)| *t == tool).unwrap();
        (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
    };
    let press = |app: &mut App, which: PdfTool| {
        let at = tool(app, which);
        click(app, at);
    };
    let toggle = tool(&app, PdfTool::Thumbnails);
    app.on_mouse_move(toggle.0, toggle.1);
    assert_eq!(app.pointer.hover, Hover::PdfTool(PdfTool::Thumbnails));
    click(&mut app, toggle);
    assert!(app.state.pdf_thumbnails_hidden);
    paint(&mut app);
    assert_eq!(app.preview.pdf.strip.w, 0.0);
    assert!(app.preview.pdf.thumbs.is_empty() && app.hits.pdf_thumbs.is_empty());
    press(&mut app, PdfTool::Thumbnails);
    paint(&mut app);
    assert!(!app.state.pdf_thumbnails_hidden && app.preview.pdf.strip.w > 0.0);

    // 工具栏上的缩放按钮：放大、缩小各一档，点击倍数还原。
    press(&mut app, PdfTool::ZoomIn);
    assert_eq!(app.preview.pdf.zoom, 1.25);
    paint(&mut app);
    press(&mut app, PdfTool::ZoomOut);
    press(&mut app, PdfTool::ZoomOut);
    assert_eq!(app.preview.pdf.zoom, 0.8);
    paint(&mut app);
    press(&mut app, PdfTool::ZoomReset);
    assert_eq!(app.preview.pdf.zoom, 1.0);

    // 只有一页的文档没有缩略图栏，工具栏上也没有它的开关。
    let single = dir.join("单页.pdf");
    std::fs::write(&single, sample_pdf(1)).unwrap();
    app.open_path(&single);
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    assert_eq!(app.preview.pdf.strip.w, 0.0);
    assert!(
        app.hits
            .pdf_tools
            .iter()
            .all(|(_, t)| *t != PdfTool::Thumbnails)
    );
    assert_eq!(app.hits.pdf_tools.len(), 3);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归（#105）：某一页渲染失败时在页面中央显示原因，不再空白；失败的页不在每一帧重新请求。
#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_page_that_fails_to_render_shows_why_instead_of_staying_blank() {
    let dir = sample_folder("pdf-failure");
    let path = dir.join("sample.pdf");
    std::fs::write(&path, sample_pdf(2)).unwrap();
    let mut app = open_pdf(&path, false);
    let width = app.preview.pdf.rendered[&0].width;
    let height = app.preview.pdf.rendered[&0].height;

    // 第一页渲染失败：记下原因，不再请求。
    app.preview.pdf.rendered.remove(&0);
    app.fail_pdf_page(0, width, "无法渲染此页（错误代码 0x80004005）");
    assert!(app.preview.pdf.failed.contains_key(&(0, width)));
    paint(&mut app);
    assert!(!app.preview.pdf.is_busy(), "失败的页被重新请求");
    assert!(!app.preview.pdf.rendered.contains_key(&0));

    // 页面可见部分不再全是白色：在中央画出了失败的原因（页面比视口高时画在可见部分的中央）。
    let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
    let scale = app.frame.renderer.as_ref().unwrap().scale();
    let area = app.preview.pdf.area;
    let top = ((area.y + 32.0) * scale) as usize + 2;
    let bottom = ((area.bottom() * scale) as usize).min(top + height as usize) - 2;
    let left = ((area.x + area.w / 2.0) * scale) as usize - width as usize / 2 + 2;
    let row = image.width as usize;
    let white = image.pixels[top * row + left];
    let drawn = (top..bottom)
        .any(|y| (left..left + width as usize - 4).any(|x| image.pixels[y * row + x] != white));
    assert!(drawn, "失败的页仍然是空白");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 第 1 页上有三条书签（一章和它的两节，各在页内不同高度），第 9 页一条（页从 0 起）。
#[cfg(any(target_os = "macos", windows))]
const BOOKMARKS: [(&str, usize, usize, u32); 4] = [
    ("Introduction", 0, 1, 792),
    ("Background", 1, 1, 500),
    ("Method", 1, 1, 200),
    ("Results", 0, 9, 792),
];

/// 大纲列出 PDF 的书签：层级与目录相同；点击一条滚到它指向的位置（同一页上的几条各到各处），
/// 读到的书签高亮；行尾写出页码。没有书签的 PDF 给出说明。
#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_outline_lists_pdf_bookmarks_and_turns_to_their_pages() {
    use crate::app::{OutlineEmpty, OutlineTarget};
    use crate::keymap::Action;

    let dir = sample_folder("pdf-outline");
    let path = dir.join("论文.pdf");
    std::fs::write(&path, outlined_pdf(12, &BOOKMARKS)).unwrap();
    let mut app = open_pdf(&path, false);
    app.run_action(Action::ShowOutline);
    paint(&mut app);
    let outline = &app.panels.outline;
    assert!(matches!(outline.kind, crate::app::OutlineKind::Pages(_)));
    assert_eq!(outline.empty, None);
    let tree: Vec<(&str, usize, usize)> = (outline.items.iter())
        .map(|s| (s.name.as_str(), s.depth, s.line))
        .collect();
    let want: Vec<(&str, usize, usize)> = BOOKMARKS.iter().map(|b| (b.0, b.1, b.2)).collect();
    assert_eq!(tree, want);
    // 第 0 页在第一条书签之前：没有高亮。
    assert_eq!(app.outline_current(&app.outline_rows()), None);

    let row = |app: &App, i| {
        let (rect, _) = *(app.hits.outline.iter())
            .find(|(_, t)| *t == OutlineTarget::Row(i))
            .unwrap();
        (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
    };
    let mut last = -1.0;
    for i in 0..3 {
        let at = row(&app, i);
        click(&mut app, at);
        paint(&mut app);
        let scroll = app.preview.pdf.scroll;
        assert!(scroll > last, "第 {i} 条：{scroll} 应在 {last} 之下");
        last = scroll;
        assert_eq!(app.outline_current(&app.outline_rows()), Some(i));
    }
    assert_eq!(app.focus, crate::app::Focus::Editor);
    // 往回点同一页上靠前的一条，也滚回去。
    let at = row(&app, 0);
    click(&mut app, at);
    paint(&mut app);
    assert!(app.preview.pdf.scroll < last);
    assert_eq!(app.outline_current(&app.outline_rows()), Some(0));
    let at = row(&app, 3);
    click(&mut app, at);
    paint(&mut app);
    assert_eq!(app.preview.pdf.current, 9);
    assert_eq!(app.outline_current(&app.outline_rows()), Some(3));

    let plain = dir.join("plain.pdf");
    std::fs::write(&plain, sample_pdf(2)).unwrap();
    app.open_path(&plain);
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    paint(&mut app);
    assert_eq!(app.panels.outline.empty, Some(OutlineEmpty::NoBookmarks));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(any(target_os = "macos", windows))]
#[test]
#[ignore = "截图，手动运行"]
fn shoot_pdf() {
    for dark in [false, true] {
        let dir = sample_folder("pdf-shot");
        let path = dir.join("手册.pdf");
        std::fs::write(&path, sample_pdf(5)).unwrap();
        let mut app = open_pdf(&path, dark);
        let theme = if dark { "dark" } else { "light" };
        shoot(&mut app, &format!("pdf-{theme}"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
