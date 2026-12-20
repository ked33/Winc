//! 标签换行在布局阶段完成，正文、命中区域和各窗格共用最终高度。

use super::*;

impl App {
    /// 按当前工具按钮位置计算标签几何；绘制阶段只使用布局阶段留下的缓存。
    fn compute_tab_layout(&self, area: Rect) -> Option<crate::layout::TabLayout> {
        // Renderer::draw 已借用字体缓存；绘制期间临时切换窗格只应用预先算好的矩形，
        // 不能再次通过 FontSystem 测量而重入 RefCell 的可变借用。
        let renderer = self.frame.renderer.as_ref()?;
        let fonts = renderer.font_system();
        let width = (area.w - self.markdown_preview_column_width()).max(0.0);
        let tools = (width - self.layout.tabs.w).max(0.0);
        let widths = crate::view::measure_tab_widths(self, fonts, width, tools);
        let height = self.layout.editor.bottom() - area.y - self.layout.plugin_toolbar.h;
        let wrap = self.config.wrap_tabs != Some(false)
            && (!self.markdown_preview_document() || self.tabs.markdown_controls_docked);
        Some(crate::layout::TabLayout::compute(
            &widths, width, tools, height, wrap,
        ))
    }

    /// 在标签工具按钮放好后计算换行，并把正文和工具栏下移。
    pub(in crate::app) fn place_wrapped_tabs(&mut self, area: Rect, base: crate::layout::Layout) {
        let Some(mut layout) = self.compute_tab_layout(area) else {
            return;
        };
        if self.tabs.markdown_controls_docked && !layout.wrapped {
            // 按完整标签宽度确定真实行数，只有多行才移出控件。单行恢复原来的预留和横向滚动，
            // 保持临界宽度下的布局稳定，避免控件移入移出又反过来改变行数。
            self.layout = base;
            self.tabs.markdown_controls_docked = false;
            self.place_tab_buttons();
            let Some(single) = self.compute_tab_layout(area) else {
                return;
            };
            layout = single;
        }
        let delta = layout.height - area.h;
        self.tabs.layout = layout;
        if self.tabs.layout.wrapped {
            self.tabs.scroll = 0.0;
            self.tabs.width_lock = None;
            self.tabs.slides.clear();
            self.tabs.opening.clear();
            self.tabs.closing.clear();
        }
        self.layout.tabs.h = self.tabs.layout.height;
        for rect in [
            &mut self.layout.editor,
            &mut self.layout.gutter,
            &mut self.layout.text,
        ] {
            rect.y += delta;
            rect.h = (rect.h - delta).max(0.0);
        }
        if self.layout.search.h > 0.0 {
            self.layout.search.y += delta;
        }
        if self.layout.plugin_toolbar.h > 0.0 {
            self.layout.plugin_toolbar.y += delta;
        }
        // 多行 Markdown 的模式按钮固定在窗口按钮下方，不随标签行数移动。
        if !self.markdown_preview_controls() && self.layout.preview.w > 0.0 {
            self.layout.preview.y += delta;
        }
        // 其余文档工具栏固定在最后一行；窗口按钮仍留在系统标题栏那一行。
        for rect in [
            &mut self.layout.browser,
            &mut self.layout.run_file,
            &mut self.layout.terminal_return,
        ] {
            if rect.w > 0.0 {
                rect.y += delta;
            }
        }
        self.shift_tab_plugin_buttons(delta);
        if let Some(rects) = self
            .panes
            .rects
            .iter_mut()
            .find(|r| r.id == self.editor.panes.focused)
        {
            rects.tabs.h = self.layout.tabs.h;
            rects.editor.y += delta;
            rects.editor.h = (rects.editor.h - delta).max(0.0);
        }
    }
}
