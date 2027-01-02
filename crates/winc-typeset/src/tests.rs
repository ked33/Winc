//! 排版的测试：折行、标题、表格、任务列表、代码块和链接排出的项。

use super::*;
use cpui_render::Renderer;

mod code_background;
mod html_images;
mod live_inline;

/// 正文颜色。
const TEXT: Color = Color::hex(0x202020);
/// 语法标记的颜色：与正文不同，用于确认代码已着色。
const TOKEN: Color = Color::hex(0x0000ff);

/// 以宽 `width`（逻辑像素）、正文字号 16 排版 `markdown`，返回各顶层块排出的内容和高度。
fn lay(markdown: &str, width: f32) -> Vec<(Out, f32)> {
    lay_with(markdown, width, &HashMap::new())
}

/// 同 [`lay`]，图片按网址在 `images` 中查找。
fn lay_with(markdown: &str, width: f32, images: &HashMap<PathBuf, ImageSlot>) -> Vec<(Out, f32)> {
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    lay_in(&mut renderer, markdown, width, images, (0.0, 0.0))
}

/// 同 [`lay`]，给表格提供额外留白。
fn lay_bled(markdown: &str, width: f32, bleed: (f32, f32)) -> Vec<(Out, f32)> {
    lay_sized(markdown, width, &HashMap::new(), bleed, 16.0)
}

/// 同 [`lay_with`]，用 `renderer` 的字体排版。
fn lay_in(
    renderer: &mut Renderer,
    markdown: &str,
    width: f32,
    images: &HashMap<PathBuf, ImageSlot>,
    bleed: (f32, f32),
) -> Vec<(Out, f32)> {
    lay_sized_in(renderer, markdown, width, images, bleed, 16.0)
}

fn lay_sized(
    markdown: &str,
    width: f32,
    images: &HashMap<PathBuf, ImageSlot>,
    bleed: (f32, f32),
    base: f32,
) -> Vec<(Out, f32)> {
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    lay_sized_in(&mut renderer, markdown, width, images, bleed, base)
}

fn lay_sized_in(
    renderer: &mut Renderer,
    markdown: &str,
    width: f32,
    images: &HashMap<PathBuf, ImageSlot>,
    bleed: (f32, f32),
    base: f32,
) -> Vec<(Out, f32)> {
    lay_sized_raw_in(renderer, markdown, width, images, bleed, base, &mut |_| {
        None
    })
}

fn lay_sized_raw_in(
    renderer: &mut Renderer,
    markdown: &str,
    width: f32,
    images: &HashMap<PathBuf, ImageSlot>,
    bleed: (f32, f32),
    base: f32,
    raw: &mut dyn FnMut(std::ops::Range<usize>) -> Option<Raw>,
) -> Vec<(Out, f32)> {
    let parsed = winc_preview::markdown::parse(markdown);
    let toggled = HashSet::new();
    let mut memo = Memo::default();
    let mut laid = Vec::new();
    renderer.draw(|frame| {
        let accent = Color::hex(0x3574f0);
        let mut cx = Cx {
            frame,
            base,
            prose: FontKind::Ui,
            token: &|kind, _| if kind == TokenKind::Text { TEXT } else { TOKEN },
            surface: Color::hex(0xffffff),
            accent,
            colors: Colors::new(TEXT, Color::hex(0x808080), accent, false),
            dark: false,
            images,
            image_path: &|url| (!images.is_empty()).then(|| PathBuf::from(url)),
            wanted: Vec::new(),
            memo: &mut memo,
            toggled: &toggled,
            text: String::new(),
            chars: 0,
            raw: None,
            cell: None,
            preedit: false,
            line_numbers: false,
            code_wrap: true,
            tall: f32::INFINITY,
            repeat: 0,
            toggles: HashMap::new(),
            bleed,
            heading_number: None,
        };
        let env = Env {
            color: TEXT,
            depth: 0,
        };
        for (block, range) in parsed.blocks.iter().zip(&parsed.ranges) {
            cx.raw = raw(range.clone());
            let mut out = Out::default();
            let flow = cx.block(block, 0.0, 0.0, width, env, &mut out);
            laid.push((out, flow.height));
        }
    });
    laid
}

/// 返回 `out` 中文字项的（基线，字号，颜色，文字）。
fn texts(out: &Out) -> Vec<(f32, f32, Color, String)> {
    out.items
        .iter()
        .filter_map(|item| match item {
            Item::Text {
                baseline,
                font,
                color,
                text,
                ..
            } => Some((*baseline, font.size, *color, text.to_string())),
            _ => None,
        })
        .collect()
}

#[test]
fn punctuation_follows_the_whole_sentence_across_styles() {
    // （Markdown，标点所在的整句）：硬换行之后的文字自成一句。
    for (markdown, sentence) in [
        ("**中文**——English", "中文——English"),
        ("中文<b>——</b>English", "中文——English"),
        ("他说<b>“OK</b>”", "他说“OK”"),
        ("中文  \n——English", "——English"),
    ] {
        let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
        let laid = lay_in(&mut renderer, markdown, 600.0, &HashMap::new(), (0.0, 0.0));
        renderer.draw(|frame| {
            for item in &laid[0].0.items {
                let Item::Text {
                    text,
                    font,
                    span: Some(span),
                    ..
                } = item
                else {
                    continue;
                };
                if !text.contains(['—', '“', '”']) {
                    continue;
                }
                let at = sentence.find(&**text).unwrap();
                let expected = frame.advances_in(*font, sentence, at..at + text.len());
                let same = span.advances.len() == expected.len()
                    && span
                        .advances
                        .iter()
                        .zip(&expected)
                        .all(|(a, b)| (a - b).abs() < 0.01);
                assert!(
                    same,
                    "{markdown}：{text:?} {:?} != {expected:?}",
                    span.advances
                );
            }
        });
    }
}

#[test]
fn headings_are_larger_than_body_text_and_record_anchors() {
    let laid = lay("# Getting Started\n\nbody\n", 600.0);
    let (heading, body) = (&laid[0].0, &laid[1].0);
    assert!(texts(heading)[0].1 > texts(body)[0].1);
    assert_eq!(heading.anchors.len(), 1);
    assert_eq!(heading.anchors[0].0, "getting-started");
    assert!(body.anchors.is_empty());
}

#[test]
fn tables_report_their_columns_and_rows() {
    let laid = lay(
        "| a | b | c |\n|---|---|---|\n| 1 | 2 | 3 |\n| 4 | 5 | 6 |\n",
        600.0,
    );
    let table = laid[0].0.items.iter().find_map(|item| match item {
        Item::Table {
            rect, cols, rows, ..
        } => Some((*rect, cols.clone(), rows.clone())),
        _ => None,
    });
    let (rect, cols, rows) = table.expect("表格排出一个 `Item::Table`");
    assert_eq!((cols.len(), rows.len()), (3, 3));
    // 各列都有宽度，合计不超过表格的宽度；表格不超过可用宽度。
    assert!(cols.iter().all(|&w| w > 0.0));
    assert!(cols.iter().sum::<f32>() <= rect.w + 1.0);
    assert!(rect.w <= 600.0);
    assert!(laid[0].0.scrolls.is_empty());
    assert_table_grid(&laid[0].0);
}

/// 表头复制范围包含列线；无表头和单列的表格同样保持完整且不重复叠色的网格。
#[test]
fn table_grid_handles_headerless_and_single_column_tables() {
    for markdown in [
        "<table><tr><td>a</td><td>b</td></tr><tr><td>1</td><td>2</td></tr></table>",
        "| a |\n|---|\n| 1 |\n",
    ] {
        let laid = lay(markdown, 600.0);
        assert_table_grid(&laid[0].0);
    }
}

/// 检查实际网格项的列边界、完整长度、吸顶范围和滚动范围，且交点没有重复绘制。
fn assert_table_grid(out: &Out) {
    let (rect, cols, rows, head) = out
        .items
        .iter()
        .find_map(|item| match item {
            Item::Table {
                rect,
                cols,
                rows,
                head,
                ..
            } => Some((rect, cols, rows, head)),
            _ => None,
        })
        .expect("表格排出一个 `Item::Table`");
    let line = Colors::new(TEXT, Color::hex(0x808080), Color::hex(0x3574f0), false).table_line;
    let grid: Vec<_> = out
        .items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Fill {
                rect,
                color,
                radius: 0.0,
            } if *color == line => Some((i as u32, *rect)),
            _ => None,
        })
        .collect();
    let horizontal = grid.iter().filter(|(_, r)| r.w > 1.0).count();
    assert_eq!(horizontal, rows.len() - 1);
    let mut boundaries = Vec::new();
    let mut x = rect.x;
    for width in cols.iter().take(cols.len() - 1) {
        x += width;
        boundaries.push(x);
        let segments: Vec<_> = grid
            .iter()
            .filter(|(_, r)| r.w == 1.0 && (r.x - x).abs() < 0.01)
            .collect();
        let length: f32 = segments.iter().map(|(_, r)| r.h).sum();
        assert!((length - (rect.h - 2.0 - horizontal as f32)).abs() < 0.01);
        if let Some(head) = head {
            let pinned: Vec<_> = segments.iter().filter(|(i, _)| head.contains(i)).collect();
            let length: f32 = pinned.iter().map(|(_, r)| r.h).sum();
            assert!((length - (rows[0] - 2.0)).abs() < 0.01);
            assert!(
                pinned
                    .iter()
                    .all(|(_, r)| r.bottom() <= rect.y + rows[0] - 1.0)
            );
        }
    }
    for (n, (i, line)) in grid.iter().enumerate() {
        assert!(line.y >= rect.y + 1.0 && line.bottom() <= rect.bottom() - 1.0);
        assert!(
            (line.w == 1.0 && boundaries.iter().any(|x| (line.x - x).abs() < 0.01))
                || (line.h == 1.0 && line.x == rect.x + 1.0 && line.w == rect.w - 2.0)
        );
        for (_, other) in &grid[n + 1..] {
            let overlap = line.intersect(*other);
            assert!(overlap.w == 0.0 || overlap.h == 0.0, "网格交点重复叠色");
        }
        if let Some(scroll) = out.scrolls.first() {
            assert!(scroll.items.contains(i), "列线应随单元格一起横向滚动");
        }
    }
}

/// 窄表格按内容收缩并换行，不能只隐藏滚动条或裁掉单元格尾部。
#[test]
fn tables_wrap_long_content_to_the_available_width() {
    for cell in [
        "中文说明在较窄的窗口中应当自动换行并完整显示。".repeat(6),
        "Long descriptions should wrap inside the available table width. ".repeat(6),
    ] {
        let markdown = format!("| A | B | C |\n|---|---|---|\n| {cell} | {cell} | {cell} |\n");
        let wide = lay(&markdown, 12_000.0);
        let narrow = lay(&markdown, 600.0);
        let out = &narrow[0].0;
        assert!(out.scrolls.is_empty());
        assert!(tables(&narrow)[0].w <= 600.01);
        assert!(narrow[0].1 > wide[0].1);
        assert!(lines(out) > lines(&wide[0].0));
        let shown: String = texts(out).into_iter().map(|t| t.3).collect();
        let expected = format!("ABC{cell}{cell}{cell}");
        let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(compact(&shown), compact(&expected));
        assert_table_text_fits_cells(out);
    }
}

#[test]
fn table_urls_and_inline_code_wrap_without_losing_characters() {
    let url = format!(
        "https://example.com/{}",
        "very-long-path-segment/".repeat(8)
    );
    let code = "module::component::".repeat(10);
    let path = "C:\\workspace\\project\\generated\\".repeat(6);
    let markdown =
        format!("| URL | Code | Path |\n|---|---|---|\n| [{url}]({url}) | `{code}` | `{path}` |\n");
    let laid = lay(&markdown, 480.25);
    let out = &laid[0].0;
    assert!(out.scrolls.is_empty());
    assert!(tables(&laid)[0].w <= 480.26);
    assert!(lines(out) > 2);
    let shown: String = texts(out).into_iter().map(|t| t.3).collect();
    assert_eq!(shown, format!("URLCodePath{url}{code}{path}"));
    assert_table_text_fits_cells(out);
    assert!(
        out.items.iter().any(|item| {
            matches!(item, Item::Link { url: target, .. } if target.as_ref() == url)
        })
    );
}

#[test]
fn table_descriptions_get_more_room_than_short_identifiers() {
    let description = "A detailed description with several words. ".repeat(10);
    let markdown =
        format!("| ID | State | Description |\n|---|---|---|\n| 1 | OK | {description} |\n");
    let laid = lay(&markdown, 600.0);
    let out = &laid[0].0;
    let cols = out.items.iter().find_map(|item| match item {
        Item::Table { cols, .. } => Some(cols),
        _ => None,
    });
    let cols = cols.unwrap();
    assert!(out.scrolls.is_empty());
    assert!(
        cols[2] > cols[0] * 2.0 && cols[2] > cols[1] * 2.0,
        "{cols:?}"
    );
    assert_table_text_fits_cells(out);
}

#[test]
fn table_images_shrink_to_their_cells() {
    let images = HashMap::from([(
        PathBuf::from("wide.png"),
        ImageSlot::Ready {
            width: 2000,
            height: 400,
            density: 1,
            picture: None,
            pixels: Vec::new(),
            drawing: Vec::new(),
        },
    )]);
    let laid = lay_with(
        "| Image | Description |\n|---|---|\n| ![wide](wide.png) | Some words to describe the picture |\n",
        320.0,
        &images,
    );
    let out = &laid[0].0;
    assert!(out.scrolls.is_empty());
    let first_right = out
        .items
        .iter()
        .find_map(|item| match item {
            Item::Table { rect, cols, .. } => Some(rect.x + cols[0]),
            _ => None,
        })
        .unwrap();
    let image = out
        .items
        .iter()
        .find_map(|item| match item {
            Item::Image { rect, .. } => Some(rect),
            _ => None,
        })
        .unwrap();
    assert!(image.right() <= first_right && image.w < 320.0);
    // 图像宽、高分别向下取整，各自允许不到一个逻辑像素的误差。
    assert!((image.w - image.h * 5.0).abs() < 5.0);
    assert_table_text_fits_cells(out);
}

/// 行内公式不能拆开：保留其所需列宽，以横向滚动兜底，不能覆盖相邻单元格。
#[test]
fn table_math_keeps_enough_room_for_unbreakable_content() {
    let formula = "a+b+c+d+e+f+g+h+i+j+k+l+m+n+o+p+q+r+s+t+u+v+w+x+y+z";
    let markdown = format!("| Formula | Value |\n|---|---|\n| ${formula}$ | 1 |\n");
    let laid = lay(&markdown, 200.0);
    let out = &laid[0].0;
    assert_eq!(out.scrolls.len(), 1);
    let first_right = out
        .items
        .iter()
        .find_map(|item| match item {
            Item::Table { rect, cols, .. } => Some(rect.x + cols[0]),
            _ => None,
        })
        .unwrap();
    let formula = out
        .items
        .iter()
        .find_map(|item| match item {
            Item::Spot { rect, .. } => Some(rect),
            _ => None,
        })
        .unwrap();
    assert!(formula.w > 200.0 && formula.right() <= first_right);
}

/// 检查每一段文字都在某一列内，避免表框适应了窗口、文字却越过列边界。
fn assert_table_text_fits_cells(out: &Out) {
    let (rect, cols) = out
        .items
        .iter()
        .find_map(|item| match item {
            Item::Table { rect, cols, .. } => Some((rect, cols)),
            _ => None,
        })
        .unwrap();
    for item in &out.items {
        let Item::Text {
            x,
            text,
            span: Some(span),
            ..
        } = item
        else {
            continue;
        };
        let right = x + span
            .advances
            .iter()
            .take(text.trim_end().chars().count())
            .sum::<f32>();
        let mut left = rect.x;
        assert!(
            cols.iter().any(|width| {
                let fits = *x >= left - 0.5 && right <= left + width + 0.5;
                left += width;
                fits
            }),
            "文字越过单元格边界：{text:?}, {x}..{right}"
        );
    }
}

#[test]
fn tables_wider_than_the_text_scroll_sideways() {
    let cell = "a-long-unbreakable-cell-value";
    let row = format!("| {} |\n", [cell; 8].join(" | "));
    let rule = format!("|{}\n", "---|".repeat(8));
    let laid = lay(&format!("{row}{rule}{row}"), 300.0);
    assert_eq!(laid[0].0.scrolls.len(), 1);
    assert!(laid[0].0.scrolls[0].max() > 0.0);
    assert_table_grid(&laid[0].0);
}

/// 返回各块中表格的外框（块里的坐标）。
fn tables(laid: &[(Out, f32)]) -> Vec<Rect> {
    (laid.iter().flat_map(|(out, _)| &out.items))
        .filter_map(|item| match item {
            Item::Table { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect()
}

/// 比一栏宽的表格占用两侧留白：放得下时以一栏为中心展开，一侧不够时移到另一侧；放不下时
/// 占满留白横向滚动；缩进的表格只向右展开。
#[test]
fn wide_tables_spread_into_the_margins() {
    let cell = "a-long-unbreakable-cell-value";
    let table = |cols: usize| {
        let row = format!("| {} |\n", vec![cell; cols].join(" | "));
        format!("{row}|{}\n{row}", "---|".repeat(cols))
    };
    let width = tables(&lay(&table(3), 10_000.0))[0].w;
    let column = (width - 200.0).round();

    let laid = lay_bled(&table(3), column, (300.0, 300.0));
    let rect = tables(&laid)[0];
    assert!(laid[0].0.scrolls.is_empty());
    assert!(
        (rect.x + ((rect.w - column) / 2.0).round()).abs() <= 1.0,
        "{rect:?}"
    );
    let laid = lay_bled(&table(3), column, (300.0, 40.0));
    let rect = tables(&laid)[0];
    assert!(laid[0].0.scrolls.is_empty());
    assert!((rect.right() - (column + 40.0)).abs() <= 1.0, "{rect:?}");
    // 没有额外留白时收缩列宽；留白仅差不到半个像素时也不产生伪溢出。
    let compact = lay(&table(3), column);
    assert!(compact[0].0.scrolls.is_empty());
    assert!(tables(&compact)[0].w <= column + 0.01);
    let laid = lay_bled(&table(3), column, (100.0, width - column - 100.3));
    assert!(laid[0].0.scrolls.is_empty());

    // 列数确实过多时保留横向滚动，显示区域仍包括可用的两侧留白。
    let laid = lay_bled(&table(24), column, (100.0, 50.0));
    let strip = laid[0].0.scrolls[0].rect;
    assert_eq!((strip.x, strip.w), (-100.0, column + 150.0));

    let nested = format!("- item\n\n  {}", table(3).replace('\n', "\n  "));
    let rect = tables(&lay_bled(&nested, column, (300.0, 300.0)))[0];
    assert!(rect.x > 0.0, "{rect:?}");
    let narrow = lay_bled(&nested, 280.0, (300.0, 80.0));
    let rect = tables(&narrow)[0];
    assert!(narrow.iter().all(|(out, _)| out.scrolls.is_empty()));
    assert!(rect.x > 0.0 && rect.right() <= 360.5, "{rect:?}");
}

#[test]
fn task_list_items_have_checkboxes() {
    let laid = lay("- [x] done\n- [ ] todo\n", 600.0);
    let checks: Vec<bool> = laid[0]
        .0
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Check { checked, .. } => Some(*checked),
            _ => None,
        })
        .collect();
    assert_eq!(checks, [true, false]);
}

#[test]
fn a_wrapped_highlight_uses_one_layer_of_color_across_pixel_boundaries() {
    let text = "==**作用：** 控制是否向受保护媒体的密钥系统查询提供硬件安全 CDM（内容解密模块）能力。当前 Windows 关闭时，硬件安全能力查询直接返回禁用状态；开启仍需注册并支持相应 CDM、硬件视频解码和 GPU 合成等条件，GPU 驱动规避规则、软件模拟 GPU 或其他 CDM 状态仍可能排除该能力。Windows 的能力探测还受受保护内容及受保护媒体标识符权限约束。它不等同于普通视频硬解码总开关，不强制所有视频使用硬件 DRM，也不保证网站获得更高分辨率；软件安全 CDM 能力是独立分支。==";
    let laid = lay(text, 560.0);
    let out = &laid[0].0;
    let mark = Color::hex(0xbb8009).alpha(0.3);
    let background = Color::hex(0x1b1e24);
    // 流片段会先移入块，再随块一起放进窗口。两次平移后接边仍应使用同一坐标。
    let highlights: Vec<_> = out
        .items
        .iter()
        .filter_map(|item| {
            let mut moved = item.moved(7.37, 5.25, 0);
            let Item::Highlight { color: fill, .. } = &mut moved else {
                return None;
            };
            *fill = mark;
            Some(moved)
        })
        .collect();
    let seams: Vec<_> = highlights
        .windows(2)
        .filter_map(|pair| {
            let (x0, x1) = pair[0].span_x();
            let (next_x0, next_x1) = pair[1].span_x();
            let (start, seam) = pair[0].span_y();
            let next_start = pair[1].span_y().0;
            if next_start <= start {
                return None;
            }
            assert_eq!(seam, next_start, "相邻显示行应共用边界");
            let left = x0.max(next_x0);
            let right = x1.min(next_x1);
            assert!(right - left >= 12.0);
            Some(((left + right) / 2.0, (start + seam) / 2.0, seam))
        })
        .collect();
    assert!(seams.len() >= 2);
    assert_eq!(seams.len() + 1, lines(out));

    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut renderer = Renderer::offscreen(620.0, 360.0, scale, background).unwrap();
        for offset in [8.0, 8.25, 9.37] {
            renderer.draw(|frame| {
                let clip = frame.bounds();
                frame.rect(clip, background);
                for item in &highlights {
                    item.draw_background(frame, (0.0, offset), clip);
                }
            });
            let image = renderer.snapshot().unwrap();
            for &(x, middle, seam) in &seams {
                let column = (x * scale).round() as usize;
                let pixel = |y: usize| image.pixels[y * image.width as usize + column];
                let expected = pixel(((offset + middle) * scale).round() as usize);
                let edge = ((offset + seam) * scale).round() as usize;
                assert_ne!(expected & 0xffffff, 0x1b1e24);
                // 接缝处既不能露底，也不能把半透明高亮叠两次。
                for row in (edge - 2)..=(edge + 1) {
                    assert_eq!(
                        pixel(row),
                        expected,
                        "scale {scale}, offset {offset}, row {row}"
                    );
                }
            }
        }
    }
}

#[test]
fn separate_highlights_do_not_join_and_real_underlines_keep_their_style() {
    let single = lay("==word==", 500.0);
    let width = single[0]
        .0
        .items
        .iter()
        .find_map(|item| match item {
            Item::Fill { rect, radius, .. } if *radius == 2.0 => Some(rect.w),
            _ => None,
        })
        .unwrap();
    let separate = lay("==word== ==word==", width + 1.0);
    assert_eq!(lines(&separate[0].0), 2);
    assert_eq!(
        separate[0]
            .0
            .items
            .iter()
            .filter(|item| matches!(item, Item::Fill { radius, .. } if *radius == 2.0))
            .count(),
        2,
    );
    assert!(
        !separate[0]
            .0
            .items
            .iter()
            .any(|item| matches!(item, Item::Highlight { .. }))
    );
    let underline = lay("==**粗体**和<u>下划线</u>==", 500.0);
    assert_eq!(lines(&underline[0].0), 1);
    assert!(underline[0].0.items.iter().any(
        |item| matches!(item, Item::Fill { color, radius, .. }
            if *color == TEXT && *radius == 0.0
        )
    ));
}

#[test]
fn code_blocks_keep_their_text_and_are_highlighted() {
    let laid = lay("```rust\nfn main() {}\n```\n", 600.0);
    let out = &laid[0].0;
    let code = out.items.iter().find_map(|item| match item {
        Item::Code { text, diagram, .. } => Some((text.to_string(), *diagram)),
        _ => None,
    });
    let (text, diagram) = code.expect("代码块排出一个 `Item::Code`");
    assert!(text.contains("fn main() {}"), "{text:?}");
    assert!(!diagram);
    // 关键字按语法标记的颜色绘制。
    assert!(texts(out).iter().any(|t| t.2 == TOKEN));
}

#[test]
fn fenced_aliases_highlight_code_and_preserve_multiline_lexer_state() {
    let markdown = "```{.js #sample}\nconst a = 1; /* first\nsecond */\n```\n\n~~~bash\ncat <<-'END'\n\tEND\n# outside\n~~~\n\n```unknown\nconst a = 1;\n```\n";
    let laid = lay(markdown, 600.0);
    let has = |block: usize, word: &str, color: Color, italic: bool| {
        laid[block].0.items.iter().any(|item| {
            matches!(item, Item::Text { text, color: actual, font: face, span: Some(_), .. }
                if text.as_ref() == word && *actual == color && face.kind == FontKind::Mono && face.italic == italic)
        })
    };
    assert!(has(0, "const", TOKEN, false));
    assert!(has(0, "second */", TOKEN, true));
    // Shell 的 <<- 只接受以制表符缩进的结束行；下一行已经恢复为普通注释。
    assert!(has(1, "# outside", TOKEN, true));
    assert!(has(2, "const a = 1;", TEXT, false));
}

#[test]
fn the_code_of_a_fenced_block_is_the_text_between_its_fences() {
    assert_eq!(
        fenced_code_in("```rust\nfn a() {}\n\nfn b() {}\n```", 0).as_ref(),
        "fn a() {}\n\nfn b() {}"
    );
    // 还没有结尾围栏：到末尾为止。
    assert_eq!(fenced_code_in("```\nlet x = 1;", 0).as_ref(), "let x = 1;");
    for empty in ["```", "```\n```", "```\n"] {
        assert_eq!(fenced_code_in(empty, 0).as_ref(), "", "{empty:?}");
    }
}

#[test]
fn code_headers_reserve_control_space_without_adding_language_text_to_the_code() {
    let renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let fonts = renderer.font_system();
    let long = "测试语言".repeat(100);
    for (name, width) in [
        ("py", 400.0),
        ("", 400.0),
        ("my-dialect", 400.0),
        (long.as_str(), 72.0),
        ("py", 1.0),
    ] {
        for code in ["", "123456789", "first\nsecond"] {
            let markdown = format!("~~~{name}\n{code}\n~~~\n");
            let laid = lay(&markdown, width);
            let items = &laid[0].0.items;
            let rect = items
                .iter()
                .find_map(|item| match item {
                    Item::Code {
                        rect,
                        text,
                        diagram: false,
                        ..
                    } if text.as_ref() == code => Some(*rect),
                    _ => None,
                })
                .unwrap();
            assert!(
                !items.iter().any(|item| matches!(item,
                    Item::Text { font, span: None, .. } if font.kind == FontKind::Ui
                )),
                "语言显示由预览控件负责，不再生成静态页脚文字"
            );
            let toolbar = code_copy_button(rect);
            assert!(rect.bottom() >= toolbar.bottom() + 6.0);
            for item in items {
                if let Item::Text {
                    font,
                    baseline,
                    span: Some(_),
                    ..
                } = item
                {
                    assert!(
                        *baseline - fonts.metrics(*font).ascent >= toolbar.bottom() + 6.0,
                        "顶部控件不能遮住第一行代码"
                    );
                    assert!(*baseline + fonts.metrics(*font).descent <= rect.bottom());
                }
            }
        }
    }
}

#[test]
fn folded_code_blocks_keep_the_toolbar_and_first_line() {
    let markdown = "```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n";
    let expanded = lay(markdown, 400.0);
    let (expanded_out, expanded_h) = &expanded[0];
    let (expanded_rect, id) = expanded_out
        .items
        .iter()
        .find_map(|item| match item {
            Item::Code {
                rect,
                diagram: false,
                fold: Some((id, false)),
                ..
            } => Some((*rect, *id)),
            _ => None,
        })
        .expect("普通代码块应带未折叠标识");
    let fold_btn = code_fold_button(expanded_rect);
    let copy_btn = code_copy_button(expanded_rect);
    assert_eq!(fold_btn.y, copy_btn.y);
    assert_eq!(fold_btn.h, copy_btn.h);
    assert_eq!(fold_btn.w, copy_btn.w);
    assert!(fold_btn.right() < copy_btn.x);
    assert!(*expanded_h > fold_btn.h + 12.0);
    assert_eq!(lines(expanded_out), 3);

    let parsed = winc_preview::markdown::parse(markdown);
    let toggled = HashSet::from([id]);
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let mut memo = Memo::default();
    let mut folded_out = Out::default();
    let mut folded_h = 0.0;
    let mut visible = String::new();
    let mut chars = 0;
    renderer.draw(|frame| {
        let accent = Color::hex(0x3574f0);
        let mut cx = Cx {
            frame,
            base: 16.0,
            prose: FontKind::Ui,
            token: &|kind, _| if kind == TokenKind::Text { TEXT } else { TOKEN },
            surface: Color::hex(0xffffff),
            accent,
            colors: Colors::new(TEXT, Color::hex(0x808080), accent, false),
            dark: false,
            images: &HashMap::new(),
            image_path: &|_| None,
            wanted: Vec::new(),
            memo: &mut memo,
            toggled: &toggled,
            text: String::new(),
            chars: 0,
            raw: None,
            cell: None,
            preedit: false,
            line_numbers: true,
            code_wrap: true,
            tall: f32::INFINITY,
            repeat: 0,
            toggles: HashMap::new(),
            bleed: (0.0, 0.0),
            heading_number: None,
        };
        let env = Env {
            color: TEXT,
            depth: 0,
        };
        let flow = cx.block(&parsed.blocks[0], 0.0, 0.0, 400.0, env, &mut folded_out);
        folded_h = flow.height;
        assert!(flow.first_baseline.is_some());
        visible = cx.text;
        chars = cx.chars;
    });

    let (folded_rect, folded_text) = folded_out
        .items
        .iter()
        .find_map(|item| match item {
            Item::Code {
                rect,
                text,
                diagram: false,
                fold: Some((code_id, true)),
                ..
            } if *code_id == id => Some((*rect, text.to_string())),
            _ => None,
        })
        .expect("折叠后代码块应保留 Item::Code 且标为已折叠");
    assert_eq!(code_fold_button(folded_rect), fold_btn);
    assert_eq!(code_copy_button(folded_rect), copy_btn);
    assert!(folded_h < *expanded_h);
    assert_eq!(folded_h, folded_rect.h);
    assert_eq!(folded_text, fenced_code_in(markdown.trim_end(), 0).as_ref());
    assert_eq!(visible, "fn main() {\n");
    assert_eq!(lines(&folded_out), 1);
    assert!(folded_out.items.iter().any(|item| matches!(item,
        Item::Text { span: None, text, .. } if text.as_ref() == "1"
    )));
    assert!(folded_out.items.iter().any(|item| matches!(item,
        Item::Text { span: Some(span), text, color, baseline, .. }
            if span.source == Some(8) && text.as_ref() == "fn"
                && *color == TOKEN && *baseline > fold_btn.bottom()
    )));

    let url = format!("{CODE_FOLD}{id:x}");
    let block = LaidBlock::new(
        folded_h,
        folded_out.items,
        folded_out.anchors,
        visible.into_boxed_str(),
        chars,
        Box::default(),
    );
    assert!(block.links_to(&url));
    assert!(block.shed().links_to(&url));
}

#[test]
fn links_cover_their_text() {
    let laid = lay("see [the site](https://example.com) for more\n", 600.0);
    let link = laid[0].0.items.iter().find_map(|item| match item {
        Item::Link { rect, url, .. } => Some((*rect, url.to_string())),
        _ => None,
    });
    let (rect, url) = link.expect("链接排出一个 `Item::Link`");
    assert_eq!(url, "https://example.com");
    assert!(rect.w > 0.0 && rect.h > 0.0);
}

#[test]
fn emoji_sequences_are_laid_out_as_one_piece() {
    let spans = |out: &Out| -> Vec<(String, Vec<f32>)> {
        out.items
            .iter()
            .filter_map(|item| match item {
                Item::Text { text, span, .. } => {
                    Some((text.to_string(), span.as_ref()?.advances.to_vec()))
                }
                _ => None,
            })
            .collect()
    };
    let family = "👨\u{200d}👩\u{200d}👧";
    for (markdown, unit) in [
        (format!("a {family} b"), family),
        ("a 👍\u{1f3fd} b".to_owned(), "👍\u{1f3fd}"),
        ("a ⚠\u{fe0f} b".to_owned(), "⚠\u{fe0f}"),
        (format!("```\na {family} b\n```"), family),
    ] {
        let laid = lay(&markdown, 600.0);
        let found = spans(&laid[0].0);
        let (text, advances) = found.iter().find(|(text, _)| text.contains(unit)).unwrap();
        assert_eq!(advances.len(), text.chars().count(), "{markdown:?}");
        // 序列的宽度记在第一个字符上，其余字符为 0；没有 emoji 字体时各字符仍有自己的宽度，
        // 不做比较。
        let at = text[..text.find(unit).unwrap()].chars().count();
        let members = &advances[at + 1..at + unit.chars().count()];
        if members.iter().all(|&w| w == 0.0) {
            assert!(advances[at] > 0.0, "{markdown:?}");
        }
    }
    // 很窄时在序列前后折行，序列中间不折：每一行的文字要么含整个序列，要么不含其中的字符。
    let laid = lay(&format!("word {family} word {family} word"), 40.0);
    for (_, _, _, text) in texts(&laid[0].0) {
        let inside = text.chars().filter(|c| family.contains(*c)).count();
        assert!(inside % family.chars().count() == 0, "{text:?}");
    }
}

/// 预览很窄时图的字号停在下限，不再随宽度缩小：虚线的线段长度随字号缩小，线段数随之暴增。
#[test]
fn narrow_previews_keep_diagram_strokes_bounded() {
    let source = "```mermaid\nsequenceDiagram\n\
        autonumber\n\
        participant 前端\n\
        participant Frontend\n\
        participant API\n\
        前端->>Frontend: json入参\n\
        Frontend->>API: 原始入参\n\
        API-->>Frontend: 返回，结果（新版）\n\
        Frontend-->>前端: json数据\n\
        ```\n";
    let laid = lay(source, 1.0);
    let strokes: usize = (laid[0].0.items.iter())
        .map(|item| match item {
            Item::Path { strokes, .. } => strokes.len(),
            _ => 0,
        })
        .sum();
    assert!((1..1_000).contains(&strokes), "{strokes} strokes");
}

/// 状态图中往返和并排的连线上的文字不重叠。
#[test]
fn edge_labels_do_not_overlap() {
    let source = "```mermaid\nstateDiagram-v2\n\
        [*] --> queued: 提交通过校验\n\
        [*] --> succeeded: 输入与通过验收的旧任务完全相同（复用结果）\n\
        queued --> running: worker 领取（没有租约）\n\
        running --> queued: 租约过期（worker 失联），重试次数未用完\n\
        queued --> canceled: 取消\n\
        running --> canceled: 心跳发现取消，终止 pi 容器\n\
        queued --> failed: 排队超过截止时间（expired）\n\
        running --> succeeded: 有结果（passed 或 degraded）\n\
        running --> failed: 拿不出结果（input_error / refused / system_error）\n\
        canceled --> [*]\nsucceeded --> [*]\nfailed --> [*]\n```\n";
    let laid = lay(source, 900.0);
    // 按字号估算文字宽度：汉字为一个字号，其余字符为半个字号。
    let boxes: Vec<(String, Rect)> = laid[0]
        .0
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text {
                x,
                baseline,
                text,
                font,
                ..
            } => {
                let size = font.size;
                let w: f32 = text
                    .chars()
                    .map(|c| if c.is_ascii() { size * 0.5 } else { size })
                    .sum();
                Some((
                    text.to_string(),
                    Rect::new(*x, baseline - size * 0.8, w, size),
                ))
            }
            _ => None,
        })
        .collect();
    assert!(boxes.iter().any(|(t, _)| t.contains("领取")), "{boxes:?}");
    for (i, (a, ra)) in boxes.iter().enumerate() {
        for (b, rb) in &boxes[i + 1..] {
            let r = ra.inset(1.0, 1.0).intersect(rb.inset(1.0, 1.0));
            assert!(r.w <= 0.0 || r.h <= 0.0, "「{a}」和「{b}」重叠");
        }
    }
}

#[test]
fn bullet_left_edges_align_with_numbered_markers_at_each_depth() {
    let markdown = "1. Alpha\n   1. Beta\n      1. Gamma\n\n- Alpha\n  - Beta\n    - Gamma\n";
    let laid = lay(markdown, 600.0);
    let [(ordered, _), (unordered, _)] = laid.as_slice() else {
        panic!("应有两个顶层列表");
    };
    let numbers: Vec<_> = ordered
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text { text, x, .. } if text.as_ref() == "1." => Some(*x),
            _ => None,
        })
        .collect();
    let bullets: Vec<_> = unordered
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Fill { rect, .. } | Item::Path { rect, .. } => Some(rect.x),
            _ => None,
        })
        .collect();
    assert_eq!(numbers.len(), 3);
    assert_eq!(bullets.len(), numbers.len());
    let mut renderer = Renderer::offscreen(200.0, 100.0, 1.0, Color::hex(0xffffff)).unwrap();
    renderer.draw(|_frame| {
        for (&bullet, &number) in bullets.iter().zip(&numbers) {
            assert!((bullet - number).abs() < 0.001);
        }
    });
}

#[test]
fn list_markers_align_with_the_top_of_an_image_line() {
    let slot = |width| ImageSlot::Ready {
        width,
        height: 400,
        density: 1,
        picture: None,
        pixels: Vec::new(),
        drawing: Vec::new(),
    };
    let images = HashMap::from([
        (PathBuf::from("wide.png"), slot(2000)),
        (PathBuf::from("dot.png"), slot(400)),
    ]);
    let marker_and_image = |markdown: &str| {
        let laid = lay_with(markdown, 600.0, &images);
        let out = &laid[0].0;
        let image = out
            .items
            .iter()
            .find_map(|item| match item {
                Item::Image { rect, .. } => Some(*rect),
                _ => None,
            })
            .unwrap();
        let texts = texts(out);
        let marker = texts.iter().find(|t| t.3 == "1.").unwrap().0;
        let text = texts.iter().find(|t| t.3.contains("文字")).unwrap().0;
        (marker, image, text)
    };
    // 图片独占首行：记号的顶端与图片的顶端对齐。
    let (marker, image, text) = marker_and_image("1. ![a](wide.png) 文字\n");
    assert!(
        marker > image.y && marker < image.y + 16.0,
        "{marker} {image:?}"
    );
    assert!(text > image.y + image.h);
    // 图片与文字同行：记号与文字同一基线。
    let (marker, _, text) = marker_and_image("1. ![a](dot.png) 文字\n");
    assert_eq!(marker, text);
}

/// 回归：行内代码排在行尾、整段换到下一行时，开头的留白留在上一行，画成一块空的底色。
#[test]
fn inline_code_moves_to_the_next_line_with_its_padding() {
    let markdown =
        "修复分支：`fix/review-findings`（自 `perf/large-file-loading` 拉出，十个提交，未推送）";
    for width in (160..520).step_by(4) {
        let laid = lay(markdown, width as f32);
        let fills = laid[0].0.items.iter().filter_map(|item| match item {
            Item::Fill { rect, .. } => Some(*rect),
            _ => None,
        });
        for rect in fills {
            assert!(rect.w > 8.0, "宽 {width} 时有一块空的代码底色：{rect:?}");
        }
    }
}

#[test]
fn drift_moves_positions_after_the_first_edit() {
    // 在第 10 个字节处插入 3 个字节。
    let drift = Drift { from: 10, delta: 3 };
    assert_eq!(drift.moved(9), 9);
    assert_eq!(drift.moved(10), 13);
    assert_eq!(drift.moved_start(10), 10);
    assert_eq!(drift.moved_start(11), 14);
    // 删去第 10 至 15 个字节：其中的位置落在改动处。
    let drift = Drift {
        from: 10,
        delta: -5,
    };
    assert_eq!(drift.moved(12), 10);
    assert_eq!(drift.moved(20), 15);
    // 顶层块的起点在改动之后时整块移动，块内的相对位置不变。
    assert_eq!(drift.within(4), Drift { from: 6, delta: -5 });
    assert_eq!(drift.within(11), Drift::NONE);
    assert_eq!(Drift::NONE.moved(usize::MAX - 1), usize::MAX - 1);
}

#[test]
fn a_live_cell_hides_its_padding_and_shows_typed_spaces() {
    fn shown(segment: &str, caret: usize) -> Option<&str> {
        table::cell_content(segment, caret).map(|range| &segment[range])
    }
    // 光标在边距中或文字中：只显示文字。
    assert_eq!(shown(" 甲 ", 0), Some("甲"));
    assert_eq!(shown(" 甲 ", 1), Some("甲"));
    assert_eq!(shown(" 甲 ", 5), Some("甲"));
    // 在末尾输入的空格显示到光标为止。
    assert_eq!(shown(" 甲   ", 5), Some("甲 "));
    assert_eq!(shown(" 甲   ", 4), Some("甲"));
    // 在开头输入的空格在光标位于开头的空白中时显示。
    assert_eq!(shown("   甲 ", 3), Some("  甲"));
    assert_eq!(shown("   甲 ", 6), Some("甲"));
    // 没有边距、全为空白。
    assert_eq!(shown("甲", 0), Some("甲"));
    assert_eq!(shown("   ", 1), None);
}

#[test]
fn image_dependencies_include_loading_and_generated_images_after_shedding() {
    let mut items = vec![Item::Fill {
        rect: Rect::new(0.0, 0.0, 100.0, 20.0),
        color: TEXT,
        radius: 0.0,
    }];
    let mut paths = Vec::new();
    for (name, source, size) in [
        ("source-ready.png", true, 40.0),
        ("generated-ready.png", false, 40.0),
        ("source-loading.png", true, 0.0),
        ("generated-loading.png", false, 0.0),
    ] {
        let path = PathBuf::from(name);
        paths.push(path.clone());
        items.push(Item::Image {
            rect: Rect::new(0.0, 0.0, size, size),
            path,
            at: source.then_some((0, 0)),
            source_end: source.then_some(1),
            caret: (0.0, 16.0),
            title: None,
        });
    }
    let block = LaidBlock::new(40.0, items, Vec::new(), "".into(), 0, Box::default());
    assert_eq!(
        block.image_items,
        [1, 3],
        "光标索引仍只包含有原文位置的图片"
    );
    let shed = block.shed();
    assert!(shed.items.is_empty() && shed.image_items.is_empty());
    for block in [&block, &shed] {
        assert!(block.has_images());
        for path in &paths {
            assert!(block.uses_any(std::slice::from_ref(path)), "{path:?}");
        }
        assert!(!block.uses_any(&[PathBuf::from("unrelated.png")]));
        assert!(!block.uses_any(&[]));
    }
}

#[test]
fn default_and_non_image_blocks_have_no_image_dependencies() {
    let plain = LaidBlock::new(
        20.0,
        vec![Item::Fill {
            rect: Rect::new(0.0, 0.0, 100.0, 20.0),
            color: TEXT,
            radius: 0.0,
        }],
        Vec::new(),
        "".into(),
        0,
        Box::default(),
    );
    for block in [LaidBlock::default(), plain] {
        assert!(!block.has_images());
        assert!(!block.uses_any(&[PathBuf::from("missing.png")]));
        let shed = block.shed();
        assert!(!shed.has_images());
        assert!(!shed.uses_any(&[PathBuf::from("missing.png")]));
    }
}

/// 返回 `out` 中文字项的（左端，文字）。
fn placed(out: &Out) -> Vec<(f32, String)> {
    out.items
        .iter()
        .filter_map(|item| match item {
            Item::Text { x, text, .. } => Some((*x, text.to_string())),
            _ => None,
        })
        .collect()
}

#[test]
fn text_after_shaped_scripts_starts_where_the_shaped_text_ends() {
    let mut renderer = Renderer::offscreen(10.0, 10.0, 1.0, Color::hex(0xffffff)).unwrap();
    for lead in ["किताब पढ़ो ", "สวัสดีครับ ", "e\u{301}te\u{301} "]
    {
        let laid = lay(&format!("{lead}**x**"), 800.0);
        let items = placed(&laid[0].0);
        let bold = items
            .iter()
            .find(|(_, text)| text == "x")
            .expect("粗体的 x");
        let mut width = 0.0;
        renderer.draw(|frame| width = frame.measure(Font::ui(16.0), lead));
        assert!(
            (bold.0 - width).abs() < 0.01,
            "{lead}：{} ≠ {width}",
            bold.0
        );
    }
}

#[test]
fn wrapped_thai_lines_start_on_a_consonant() {
    // 泰文的词之间不写空格，只能强制断行；元音符号和声调符号不放在行首。
    let laid = lay(&"กี่ที่นี่".repeat(30), 120.0);
    let lines: Vec<String> = placed(&laid[0].0)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert!(lines.len() > 3, "{lines:?}");
    for line in &lines {
        let first = line.chars().next().unwrap();
        assert!(matches!(first, 'ก' | 'ท' | 'น'), "{line}");
    }
    assert_eq!(lines.concat(), "กี่ที่นี่".repeat(30));
}

/// 回归（#927）：连续的全角标点、emoji 之后的间距随上下文变化。段落和代码块折行切开的各段从
/// 整段中截取，画出的终点与量出的宽度一致，光标能到达行尾。
#[test]
fn split_text_ends_where_it_was_measured() {
    let text = "追踪（（tracing））：记录每次调用 🔍 追踪（（tracing））：记录";
    for markdown in [text.to_owned(), format!("```\n{text}\n```")] {
        let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
        let laid = lay_in(&mut renderer, &markdown, 150.0, &HashMap::new(), (0.0, 0.0));
        let mut pieces = 0;
        renderer.draw(|frame| {
            for item in &laid[0].0.items {
                if let Item::Text {
                    x,
                    baseline,
                    text,
                    font,
                    span: Some(span),
                    ..
                } = item
                {
                    let end = text.draw(frame, *font, (*x, *baseline), TEXT, frame.bounds());
                    let measured = x + span.advances.iter().sum::<f32>();
                    assert!((end - measured).abs() < 0.01, "{markdown}: {:?}", &**text);
                    pieces += 1;
                }
            }
        });
        assert!(pieces > 2, "{markdown}");
    }
}

/// 返回不同基线的个数，即文字的行数。
fn lines(out: &Out) -> usize {
    let mut baselines: Vec<i32> = texts(out).iter().map(|t| t.0.round() as i32).collect();
    baselines.sort_unstable();
    baselines.dedup();
    baselines.len()
}
