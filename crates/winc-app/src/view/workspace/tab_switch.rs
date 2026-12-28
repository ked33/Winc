//! 标签页切换列表（`⌃Tab`）的绘制：在窗口中居中的卡片，每行是图标、名字和淡色的所在目录。

use std::path::Path;

use super::top_bar::{MODIFIED_DOT_SIZE, draw_modified_dot, file_name_color};
use super::*;
use crate::app::plugins::page_input::is_page;
use crate::app::{PICKER_ICON_X, PICKER_MAX_ROWS, PICKER_PAD, PICKER_ROW, PICKER_TEXT_X};

/// 绘制标签页切换列表；列表未打开时不绘制。
///
/// 位置和宽度与快速打开卡片相同；行数超过一屏时，列表滚动到选中行可见。
pub(in crate::view) fn draw(app: &mut App, frame: &mut Frame<'_>) {
    let (Some(list), Some(layout)) = (&app.tab_switch.list, app.tab_switch_layout()) else {
        return;
    };
    let card = layout.card;
    let p = &*app.palette;
    draw_card(frame, p, card, RADIUS_BAR, p.popup_bg);

    let root = app.editor.root().map(Path::to_path_buf);
    for (row, row_index) in layout.rows() {
        let Some(doc) = (list.rows.get(row_index)).and_then(|&id| app.editor.document(id)) else {
            continue;
        };
        if row_index == list.selected {
            frame.rect_clipped(row.inset(6.0, 1.0), RADIUS_ROW, p.selected_inactive, card);
        } else if app.pointer.hover == Hover::TabSwitch(Some(row_index)) {
            frame.rect_clipped(row.inset(6.0, 1.0), RADIUS_ROW, p.hover, card);
        }
        let cy = icon_center_y(app, row, app.fonts.ui);
        if doc.terminal {
            icons::terminal(
                frame,
                (row.x + PICKER_ICON_X + icons::FILE_WIDTH / 2.0, cy),
                p.text_muted,
                card,
            );
        } else if is_page(doc) {
            let center = (row.x + PICKER_ICON_X + icons::FILE_WIDTH / 2.0, cy);
            app.draw_page_tab_icon(frame, doc, center, p.text_muted, card);
        } else {
            let icon = tab_icon_name(doc);
            draw_file_icon(frame, app, (row.x + PICKER_ICON_X, cy), &icon, card);
        }
        let name = doc.name();
        let right = row.right() - 12.0;
        let name_x = row.x + PICKER_TEXT_X;
        // 先给未保存标记留出间距和直径，长文件名截短后也能看见标记。
        let dirty = doc.is_dirty();
        let dot_room = if dirty { 6.0 + MODIFIED_DOT_SIZE } else { 0.0 };
        let name_room = (right - name_x - dot_room).max(0.0);
        let shown_name = ellipsize(frame, &name, app.fonts.ui, name_room);
        let color = file_name_color(app, doc, p.text);
        let name_end = ui_text(frame, app, name_x, row, &shown_name, color, card);
        let label_end = name_end + dot_room;
        if dirty && label_end <= right {
            let x = label_end - MODIFIED_DOT_SIZE / 2.0;
            draw_modified_dot(frame, p, (x, cy), card);
        }

        // 所在目录：工作区内的写相对路径，工作区外的写完整路径。
        let parent = doc.path.as_deref().and_then(Path::parent);
        let folder = parent.map(|dir| match &root {
            Some(root) => dir.strip_prefix(root).unwrap_or(dir).display().to_string(),
            None => dir.display().to_string(),
        });
        let dir_x = label_end + 8.0;
        if let Some(folder) = folder.filter(|f: &String| !f.is_empty())
            && right - dir_x > 20.0
        {
            let dim = ellipsize(frame, folder.as_str(), app.fonts.ui_small, right - dir_x);
            ui_text_small(frame, app, dir_x, row, &dim, p.text_dim, card);
        }
    }
}
