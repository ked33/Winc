//! Markdown 大纲只显示标题名字，级别元数据不额外占用文字宽度。

use super::*;

#[test]
fn markdown_heading_levels_do_not_draw_prefixes_or_reserve_prefix_space() {
    let dir = sample_folder("outline-heading-labels");
    let file = dir.join("headings.md");
    let text: String = (1..=6)
        .map(|level| format!("{} Title {level}\n\n", "#".repeat(level)))
        .collect();
    std::fs::write(&file, text).unwrap();
    let mut app = app_with(&file, false);
    app.config.ui_animations = Some(false);
    app.run_action(Action::ShowOutline);
    paint(&mut app);
    assert_eq!(
        app.panels
            .outline
            .items
            .iter()
            .map(|item| item.heading)
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6]
    );
    assert_eq!(row_names(&app).len(), 6);

    // 比较真实列表像素，既能发现残留的 h1~h6，也能发现为已隐藏标记保留的空白。
    let pixels = |app: &App| {
        let list = app.outline_list();
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let x0 = (list.x * SCALE).ceil() as usize;
        let x1 = (list.right() * SCALE).floor() as usize;
        let y0 = (list.y * SCALE).ceil() as usize;
        let y1 = (list.bottom() * SCALE).floor() as usize;
        (y0..y1)
            .flat_map(|y| {
                let start = y * image.width as usize;
                image.pixels[start + x0..start + x1].iter().copied()
            })
            .collect::<Vec<_>>()
    };
    let expected = pixels(&app);
    for item in &mut app.panels.outline.items {
        item.heading = 0;
    }
    paint(&mut app);
    assert_eq!(row_names(&app).len(), 6);
    assert_eq!(pixels(&app), expected, "标题级别不改变大纲文字或占位");
    let _ = std::fs::remove_dir_all(&dir);
}
