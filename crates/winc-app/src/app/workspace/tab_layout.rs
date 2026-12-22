//! 标签换行在布局阶段完成，正文、命中区域和各窗格共用最终高度。

use super::*;

impl App {
    /// 在标签工具按钮放好后计算换行，并把正文和工具栏下移。
    pub(in crate::app) fn place_wrapped_tabs(&mut self, area: Rect) {
        // Renderer::draw 已借用字体缓存；绘制期间临时切换窗格只应用预先算好的矩形，
        // 不能再次通过 FontSystem 测量而重入 RefCell 的可变借用。
        let Some(renderer) = self.frame.renderer.as_ref() else {
            return;
        };
        let fonts = renderer.font_system();
        let width = area.w.max(0.0);
        let tools = (width - self.layout.tabs.w).max(0.0);
        let widths = crate::view::measure_tab_widths(self, fonts, width, tools);
        let height = self.layout.editor.bottom() - area.y - self.layout.plugin_toolbar.h;
        let layout = crate::layout::TabLayout::compute(
            &widths,
            width,
            tools,
            height,
            self.config.wrap_tabs != Some(false),
        );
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
        if self.layout.preview.w > 0.0 {
            self.layout.preview.y += delta;
        }
        // 标签栏的内置按钮和终端返回按钮固定在最后一行；窗口按钮仍留在系统标题栏那一行。
        for (rect, button) in self
            .layout
            .bar_buttons
            .iter_mut()
            .zip(&crate::app::bar_buttons::PLACED)
        {
            if button.bar == winc_config::plugin::ButtonLocation::TabBar && rect.w > 0.0 {
                rect.y += delta;
            }
        }
        if self.layout.terminal_return.w > 0.0 {
            self.layout.terminal_return.y += delta;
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
