//! Markdown 预览的测试：三段切换、后台解析、分栏联动滚动、点击链接、本地与远程图片、全屏查看
//! mermaid 图。

use winc_editor::PreviewMode;

use super::*;

mod anchor_checks;
mod appearance;
mod background;
mod backspace_boundaries;
mod backspace_marks;
mod block_menu;
mod cache;
mod code_fold;
mod code_language;
mod data_images;
mod drag;
mod drag_drop;
mod empty_list_backspace;
mod fence_toggle;
mod format_boundaries;
mod format_targets;
mod format_toggle;
mod idle_content;
mod image_delete;
mod images;
mod live;
mod localize_images;
mod markdown;
mod minimap;
mod motion;
mod navigation;
mod new_paragraphs;
mod offscreen;
mod offscreen_minimap;
mod options;
mod pdf;
#[cfg(any(target_os = "macos", windows))]
mod pixel_position;
mod places;
mod progressive;
mod reading;
mod rule_complete;
mod rule_enter;
mod scrollbar;
mod select_code;
mod select_table;
mod selection_layout;
mod table_boundaries;
mod table_insert;
mod tables;
mod toc;
mod toc_links;
mod underline;
mod virtual_toc;
mod writing;

fn settle(app: &mut App) {
    for _ in 0..4 {
        app.wait_for_markdown();
        paint(app);
    }
}

/// 按住 ⌘（其他平台为 Ctrl）在 `at` 处单击。
fn command_click(app: &mut App, at: (f32, f32)) {
    app.pointer.modifiers = if cfg!(target_os = "macos") {
        command_modifiers()
    } else {
        winit::keyboard::ModifiersState::CONTROL
    };
    super::click(app, at);
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
}

/// 返回文字光标在原文中的位置（字节偏移）之后的一段原文。
fn after_caret(app: &App, len: usize) -> String {
    let doc = app.editor.active().unwrap();
    let text = doc.text().rope().unwrap().to_string();
    let at = app.live_caret_source().unwrap();
    text[at..].chars().take(len).collect()
}

/// 返回光标在屏幕上的纵坐标（窗口坐标）。
fn caret_screen_y(app: &App) -> f32 {
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let (_, y, _) = laid.caret_point(app.live_caret_source().unwrap()).unwrap();
    app.preview.markdown.area.y + y - app.preview.markdown.scroll()
}

#[test]
fn clicking_formatted_text_keeps_markers_hidden_and_does_not_select() {
    let (mut app, dir) = live_doc(
        "md-reveal-click",
        "# winc 模块设计\n\n正文 **粗** 字\n\n| 名 |\n|---|\n| **甲** |\n\n```rust\nfn main() {}\n```\n",
    );
    // 点击标题开头、粗体、表格、代码块：按下和松开都不显示标记，文字位置和宽度不变。
    for (needle, marker) in [
        ("winc", "# winc"),
        ("粗", "**粗**"),
        ("甲", "**甲**"),
        ("main", "```rust"),
    ] {
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let at = shown[..shown.find(needle).unwrap()].chars().count();
        let (x, y) = point_of(&app, at);
        app.on_mouse_move(x - 1.0, y);
        app.on_mouse_down(MouseButton::Left);
        paint(&mut app);
        app.on_mouse_move(x, y);
        app.on_mouse_up(MouseButton::Left);
        settle(&mut app);
        assert!(app.editor.active().unwrap().selection.is_empty());
        assert!(after_caret(&app, 1) == needle[..needle.chars().next().unwrap().len_utf8()]);
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        assert!(!shown.contains(marker), "{shown}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开内容为 `text` 的 Markdown 文件，只看预览，等待解析、排版完成。
fn live_doc(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("LIVE.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    (app, dir)
}

#[test]
fn deeply_nested_documents_lay_out_and_paint() {
    // 嵌套超过上限的引用、列表、公式：排版和绘制同样按层递归，测试线程与后台线程的栈都是 2 MB。
    let lists: String = (0..300)
        .map(|i| format!("{}- x{i}\n", "  ".repeat(i)))
        .collect();
    let text = format!(
        "{} deep\n\n{lists}\n$${}x$$\n\n${}x$\n",
        ">".repeat(20_000),
        "{".repeat(50_000),
        "\\hat".repeat(50_000),
    );
    let (app, dir) = live_doc("md-deep", &text);
    assert!(app.preview.markdown.height > app.preview.markdown.area.h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 返回文档当前的文字。
fn doc_text(app: &App) -> String {
    app.editor
        .active()
        .unwrap()
        .text()
        .rope()
        .unwrap()
        .to_string()
}

/// 将光标放到第一处 `needle` 之后（`after` 为假时之前），等待排版完成。
fn put_caret(app: &mut App, needle: &str, after: bool) {
    let text = doc_text(app);
    let byte = text.find(needle).unwrap() + if after { needle.len() } else { 0 };
    let doc = app.editor.active_mut().unwrap();
    let pos = doc.text().rope().unwrap().byte_to_char(byte);
    doc.selection = winc_core::Selection::point(pos);
    settle(app);
}

/// 返回在光标处插入 `|` 后的文档文字。
fn with_caret(app: &App) -> String {
    let mut text = doc_text(app);
    text.insert(app.live_caret_source().unwrap(), '|');
    text
}

#[test]
fn each_kind_of_file_keeps_its_own_preview_mode() {
    use winc_editor::PreviewMode;

    let dir = sample_folder("preview-mode-per-kind");
    let (a, b, table) = (dir.join("a.md"), dir.join("b.md"), dir.join("t.csv"));
    let c = dir.join("c.md");
    for path in [&a, &b, &c] {
        std::fs::write(path, "# 标题\n").unwrap();
    }
    std::fs::write(&table, "a,b\n1,2\n").unwrap();
    let mut app = app_with(&a, false);
    paint(&mut app);
    let mode = |app: &App| app.editor.active().unwrap().preview_mode();

    // Markdown 选了只看预览（记入状态），表格选回源代码：各记各的。
    app.choose_preview_mode(PreviewMode::Preview);
    let saved = |app: &App| app.state.preview_modes.get("markdown").cloned();
    assert_eq!(saved(&app).as_deref(), Some("preview"));
    app.open_path(&table);
    paint(&mut app);
    assert_eq!(mode(&app), PreviewMode::Source);
    app.choose_preview_mode(PreviewMode::Split);
    app.choose_preview_mode(PreviewMode::Source);
    app.open_path(&b);
    paint(&mut app);
    assert_eq!(mode(&app), PreviewMode::Preview);

    // 新窗口按状态恢复各类的方式。
    app.editor.preview_defaults = [PreviewMode::Source; winc_editor::PreviewKind::ALL.len()];
    app.apply_preview_state();
    assert_eq!(
        app.editor.preview_defaults,
        [
            PreviewMode::Source,
            PreviewMode::Preview,
            PreviewMode::Source,
            PreviewMode::Source,
            PreviewMode::Source
        ]
    );

    // Markdown 改回源代码：状态清空，之后打开的文件显示源代码。
    app.choose_preview_mode(PreviewMode::Source);
    assert_eq!(saved(&app), None);
    app.open_path(&c);
    paint(&mut app);
    assert_eq!(mode(&app), PreviewMode::Source);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 写一份 `count` 页的 PDF（每页 US Letter 大小，612 × 792 点）：每页顶部用 Helvetica 写页号，
/// 下方绘制一条长度随页号变化的红色横条。交叉引用表按各对象的实际偏移写出。
#[cfg(any(target_os = "macos", windows))]
fn sample_pdf(count: usize) -> Vec<u8> {
    outlined_pdf(count, &[])
}

/// 与 [`sample_pdf`] 相同，另带目录：`outline` 的各项为标题、层级（顶层为 0）、指向的页
/// （从 0 起）和页内的高度（页面坐标，792 为上沿）。
#[cfg(any(target_os = "macos", windows))]
pub(super) fn outlined_pdf(count: usize, outline: &[(&str, usize, usize, u32)]) -> Vec<u8> {
    let mut objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {count} >>",
            (0..count)
                .map(|k| format!("{} 0 R", 3 + k * 2))
                .collect::<Vec<_>>()
                .join(" ")
        ),
    ];
    for k in 0..count {
        let content = format!(
            "BT /F1 36 Tf 72 700 Td (Page {}) Tj ET 1 0 0 rg 72 620 {} 40 re f",
            k + 1,
            100 + k * 40
        );
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R \
             /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 \
             /BaseFont /Helvetica >> >> >> >>",
            4 + k * 2
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    if !outline.is_empty() {
        let root = objects.len() + 1;
        objects[0] = format!("<< /Type /Catalog /Pages 2 0 R /Outlines {root} 0 R >>");
        let id = |k: usize| root + 1 + k;
        let parent = |k: usize| (0..k).rev().find(|&j| outline[j].1 < outline[k].1);
        let next = |k: usize| {
            let level = outline[k].1;
            let after = outline[k + 1..].iter().position(|item| item.1 <= level);
            after.map(|j| k + 1 + j).filter(|&j| outline[j].1 == level)
        };
        let first = |k: usize| (outline.get(k + 1)).filter(|item| item.1 > outline[k].1);
        objects.push(format!("<< /Type /Outlines /First {} 0 R >>", id(0)));
        for (k, &(title, _, page, y)) in outline.iter().enumerate() {
            let mut body = format!(
                "<< /Title ({title}) /Parent {} 0 R /Dest [{} 0 R /XYZ 0 {y} 0]",
                parent(k).map_or(root, id),
                3 + page * 2
            );
            if let Some(n) = next(k) {
                body.push_str(&format!(" /Next {} 0 R", id(n)));
            }
            if first(k).is_some() {
                body.push_str(&format!(" /First {} 0 R", id(k + 1)));
            }
            objects.push(body + " >>");
        }
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (k, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", k + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// 打开 `path`，等待渲染线程完成打开和视口附近各页的渲染。
#[cfg(any(target_os = "macos", windows))]
fn open_pdf(path: &Path, dark: bool) -> App {
    let mut app = app_with(path, dark);
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    paint(&mut app);
    app
}

/// 覆盖常用 Markdown 写法的 README 样本。
const SAMPLE: &str = r#"<p align="center"><img src="logo.svg" width="64" alt="logo"></p>

# winc 编辑器

一个用 **Rust** 写的轻量编辑器，*启动快*、占内存少。支持 `cargo xtask test`、~~旧的写法~~，
中文和 English 混排时按字换行，链接比如 [GitHub](https://github.com) 和 [安装](#安装)。

> [!NOTE]
> 预览跟着左边的文字实时更新。

## 安装

1. 下载发行版
2. 解压到 `/Applications`
   - 第一次打开要在设置里允许
   - 也可以自己编译

- [x] 三段切换
- [ ] Typora 式编辑

```rust
fn main() {
    // 打印一行
    println!("hello, {}", 42);
}
```

| 功能 | 状态 | 说明 |
|:-----|:----:|-----:|
| 分栏 | ✅ | 左边改，右边看 |
| 预览 | ✅ | 只读 |
| 表格 | ✅ | 隔行铺底色 |

> 引用的文字是灰色的，
> 可以有多行。

---

脚注写在最后[^1]。

[^1]: 这是脚注的内容。
"#;

const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
  <rect x="5" y="5" width="90" height="90" rx="22" fill="#3296FC"/>
  <path d="M28 34 L40 68 L50 44 L60 68 L72 34" fill="none" stroke="#fff" stroke-width="8"
        stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

/// 打开 README，等预览完成解析与图片加载，返回应用和临时目录。
///
/// 读取与绘制图片的请求在绘制一帧时发出，因此用 `settle` 绘制多轮。
fn readme(name: &str, dark: bool, mode: PreviewMode) -> (App, PathBuf) {
    let dir = sample_folder(name);
    std::fs::write(dir.join("logo.svg"), LOGO).unwrap();
    let path = dir.join("README.md");
    std::fs::write(&path, SAMPLE).unwrap();
    let mut app = app_with(&path, dark);
    paint(&mut app);
    app.set_preview_mode(mode);
    settle(&mut app);
    (app, dir)
}

/// 把鼠标移到标题指示条上的 `(x, y)`，并把停留时间记为已满 `TOC_HOVER_DELAY`：
/// 标题列表在下一次绘制时展开。
fn rest_on_toc(app: &mut App, x: f32, y: f32) {
    app.on_mouse_move(x, y);
    let delay = crate::theme::TOC_HOVER_DELAY;
    app.preview.markdown.toc_rest = Some(std::time::Instant::now() - delay);
}

/// 返回预览上按下位置落在字符偏移 `offset` 之前的一点（逻辑像素）。
///
/// # Panics
///
/// 预览上找不到落在该字符上的一点时 panic。
fn point_of(app: &App, offset: usize) -> (f32, f32) {
    let area = app.preview.markdown.area;
    // 在预览上逐行扫描，寻找落在该字符上的位置。
    let mut y = area.y;
    while y < area.bottom() {
        let mut x = area.x;
        while x < area.right() {
            if crate::app::preview::markdown::laid::offset_at(app, x, y) == Some(offset)
                && crate::app::preview::markdown::laid::offset_at(app, x + 4.0, y)
                    == Some(offset + 1)
            {
                return (x, y);
            }
            x += 2.0;
        }
        y += 4.0;
    }
    panic!("预览上未找到第 {offset} 个字符");
}

/// 把 `files`（包中路径、内容）原样存放（不压缩）写成 zip，按 ZIP 文件格式（APPNOTE.TXT）
/// 逐字段写出；读取时不核对 CRC，校验字段固定写 0。
fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let sizes = [
            (data.len() as u32).to_le_bytes(),
            (data.len() as u32).to_le_bytes(),
        ];
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend([20, 0, 0, 0, 0, 0]);
        out.extend([0; 8]);
        out.extend(sizes.concat());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend([0, 0]);
        out.extend(name.as_bytes());
        out.extend(*data);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend([20, 0, 20, 0, 0, 0, 0, 0]);
        central.extend([0; 8]);
        central.extend(sizes.concat());
        central.extend((name.len() as u16).to_le_bytes());
        central.extend([0; 12]);
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0, 0]);
    out
}

/// 一份 docx：两个标题、一段正文和包中的一张图（[`LOGO`]）。
fn sample_docx() -> Vec<u8> {
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let root = format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"{rel}/officeDocument\" Target=\"word/document.xml\"/>\
         </Relationships>"
    );
    let rels = format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rI\" Type=\"{rel}/image\" Target=\"media/logo.svg\"/>\
         </Relationships>"
    );
    let heading = |level: u8, text: &str| {
        format!(
            "<w:p><w:pPr><w:outlineLvl w:val=\"{level}\"/></w:pPr>\
             <w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let document = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"{rel}\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">\
         <w:body>{}{}<w:p><w:r><w:t>正文，</w:t></w:r><w:r><w:rPr><w:b/></w:rPr>\
         <w:t>加粗</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:inline>\
         <wp:extent cx=\"914400\" cy=\"914400\"/><wp:docPr id=\"1\" name=\"标志\"/>\
         <a:graphic><a:graphicData><a:blip r:embed=\"rI\"/></a:graphicData></a:graphic>\
         </wp:inline></w:drawing></w:r></w:p></w:body></w:document>",
        heading(0, "季度报告"),
        heading(1, "概况"),
    );
    stored_zip(&[
        ("_rels/.rels", root.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
        ("word/media/logo.svg", LOGO.as_bytes()),
    ])
}
