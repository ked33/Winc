//! 文档标签的换行几何，与绘制、点击和拖动共用。

use super::*;

/// 与 VS Code 文本编辑器一致，换行后正文至少保留的高度（逻辑像素）。
const EDITOR_MIN_HEIGHT: f32 = 70.0;

/// 标签栏的最终排布；位置相对于标签栏左上角。
#[derive(Debug, Clone, Default)]
pub(crate) struct TabLayout {
    /// 各标签的位置，顺序与文档一致。
    pub slots: Vec<Rect>,
    /// 整个标签栏的高度。
    pub height: f32,
    /// 是否实际换成多行；空间不足时仍使用单行滚动。
    pub wrapped: bool,
    /// 前面各行可用的完整宽度，末行另让出工具栏。
    pub width: f32,
    /// 新建按钮的位置。
    pub new_tab: Rect,
}

impl TabLayout {
    /// 参考 VS Code 的 flex 排布：仅末行让出工具栏，过窄或过高时整体回退单行。
    pub(crate) fn compute(widths: &[f32], width: f32, tools: f32, height: f32, wrap: bool) -> Self {
        let width = width.max(0.0);
        let tools = tools.max(0.0);
        let mut single = Self {
            height: TOP_BAR,
            width,
            ..Self::default()
        };
        let mut x = 0.0;
        for &w in widths {
            single.slots.push(Rect::new(x, 0.0, w, TOP_BAR));
            x += w + TAB_GAP;
        }
        single.new_tab = Rect::new(x, (TOP_BAR - BUTTON) / 2.0, BUTTON, BUTTON);
        // 1px 容差避免缩放时的舍入误差使换行状态反复切换。
        if !wrap || x + BUTTON + tools <= width + 1.0 {
            return single;
        }
        if widths.iter().any(|&w| w > width + 1.0) || BUTTON + tools > width + 1.0 {
            return single;
        }
        let mut slots = Vec::with_capacity(widths.len());
        let (mut x, mut row) = (0.0, 0_usize);
        for &w in widths {
            if x > 0.0 && x + w > width + 1.0 {
                x = 0.0;
                row += 1;
            }
            slots.push(Rect::new(x, row as f32 * TOP_BAR, w, TOP_BAR));
            x += w + TAB_GAP;
        }
        if x + BUTTON + tools > width + 1.0 {
            // Add Tab 单独换行时，能放下就把最后一个标签移来与它同行。
            if let Some(last) = slots
                .last_mut()
                .filter(|r| r.w + TAB_GAP + BUTTON + tools <= width + 1.0)
            {
                if last.x > 0.0 {
                    row += 1;
                    last.x = 0.0;
                    last.y = row as f32 * TOP_BAR;
                    x = last.w + TAB_GAP;
                } else {
                    row += 1;
                    x = 0.0;
                }
            } else {
                row += 1;
                x = 0.0;
            }
        }
        let total_height = (row + 1) as f32 * TOP_BAR;
        if row == 0 || total_height > height - EDITOR_MIN_HEIGHT {
            return single;
        }
        // 与 VS Code Modern UI 的 fit 标签一致，各行保留贴合文件名的自然宽度。
        Self {
            slots,
            height: total_height,
            wrapped: true,
            width,
            new_tab: Rect::new(
                x,
                row as f32 * TOP_BAR + (TOP_BAR - BUTTON) / 2.0,
                BUTTON,
                BUTTON,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_in_order_and_reserves_tools_only_on_last_row() {
        let l = TabLayout::compute(&[150.0; 4], 320.0, 60.0, 500.0, true);
        assert!(l.wrapped);
        assert_eq!(
            l.slots.iter().map(|r| r.y).collect::<Vec<_>>(),
            vec![0.0, 0.0, TOP_BAR, 2.0 * TOP_BAR]
        );
        assert_eq!(l.slots[1].w, 150.0);
        assert_eq!(l.slots[3].w, 150.0);
        assert!(l.new_tab.right() + 60.0 <= l.width + 1.0);
    }

    #[test]
    fn excessive_height_or_width_falls_back_and_recovers() {
        for (width, height) in [(320.0, 140.0), (120.0, 500.0)] {
            assert!(!TabLayout::compute(&[150.0; 5], width, 60.0, height, true).wrapped);
        }
        assert!(TabLayout::compute(&[150.0; 5], 320.0, 60.0, 500.0, true).wrapped);
        assert!(!TabLayout::compute(&[150.0; 5], 320.0, 60.0, 500.0, false).wrapped);
    }

    #[test]
    fn permits_new_button_on_its_own_row() {
        let l = TabLayout::compute(&[300.0], 320.0, 60.0, 500.0, true);
        assert!(l.wrapped);
        assert_eq!(l.slots[0].y, 0.0);
        assert_eq!(l.new_tab.y, TOP_BAR + (TOP_BAR - BUTTON) / 2.0);
    }

    #[test]
    fn empty_and_fitting_tabs_stay_on_one_row() {
        assert!(!TabLayout::compute(&[], 320.0, 60.0, 500.0, true).wrapped);
        assert!(!TabLayout::compute(&[100.0], 320.0, 60.0, 500.0, true).wrapped);
        let exact = 100.0 + TAB_GAP + BUTTON + 60.0;
        assert!(!TabLayout::compute(&[100.0], exact - 0.5, 60.0, 500.0, true).wrapped);
    }

    #[test]
    fn row_count_is_limited_by_editor_space_rather_than_an_arbitrary_cap() {
        let l = TabLayout::compute(&[80.0; 20], 200.0, 0.0, 1200.0, true);
        assert!(l.wrapped);
        assert!(l.height > 3.0 * TOP_BAR);
        assert!(l.height <= 1200.0 - EDITOR_MIN_HEIGHT);
        assert_eq!(l.slots.len(), 20);
    }
}
