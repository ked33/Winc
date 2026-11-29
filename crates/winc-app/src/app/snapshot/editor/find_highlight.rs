//! 当前查找匹配的边框必须位于选区之上，按下一处移动，并在关闭查找后消失。

use super::*;
use crate::layout::drawn_scroll_line;

/// 单行 ASCII 样本中一个词顶边的中点；沿用绘制时吸附到像素的滚动位置。
fn match_top(app: &App, column: usize) -> (f32, f32) {
    let doc = app.editor.active().unwrap();
    let scroll = drawn_scroll_line(doc.scroll_line, app.fonts.line_height);
    (
        app.layout.text.x + TEXT_PAD - doc.scroll_x + (column as f32 + 3.0) * app.metrics.cell,
        app.layout.text.y - (scroll * f64::from(app.fonts.line_height)) as f32,
    )
}

#[test]
fn current_find_match_has_a_two_pixel_yellow_outline_above_selection() {
    for dark in [false, true] {
        let dir = sample_folder(if dark {
            "find-outline-dark"
        } else {
            "find-outline-light"
        });
        let path = dir.join("outline.txt");
        std::fs::write(&path, "    needle and needle\n").unwrap();
        let mut app = app_with(&path, dark);
        app.config.ui_animations = Some(false);
        app.open_search(false);
        app.edit_field(|field| field.insert("needle"));
        paint(&mut app);
        assert_eq!(app.bars.search.current_match(), Some((4, 10)));

        let yellow = Color::hex(0xffff00);
        let check = |app: &App, column: usize, active: bool| {
            let (x, top) = match_top(app, column);
            for down in [0.5, 1.5] {
                assert_eq!(near(pixel(app, (x, top + down)), yellow), active);
            }
            assert!(!near(pixel(app, (x, top + 2.5)), yellow));
        };
        check(&app, 4, true);
        check(&app, 15, false);
        // 只有当前结果带边框；选中第二处后，第一处仍保留普通匹配底色。
        app.find_next(false);
        paint(&mut app);
        assert_eq!(app.bars.search.current_match(), Some((15, 21)));
        assert_eq!(app.editor.active().unwrap().selection.range(), 15..21);
        check(&app, 4, false);
        check(&app, 15, true);

        app.close_search();
        paint(&mut app);
        check(&app, 15, false);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
