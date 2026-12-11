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

/// 第 1 页上有三条书签（一章和它的两节，各在页内不同高度），第 9 页一条（页从 0 起）。
#[cfg(any(target_os = "macos", windows))]
const BOOKMARKS: [(&str, usize, usize, u32); 4] = [
    ("Introduction", 0, 1, 792),
    ("Background", 1, 1, 500),
    ("Method", 1, 1, 200),
    ("Results", 0, 9, 792),
];
