//! 编辑区的测试：编辑、多光标、折叠、格式化、导航、粘贴、滚动与缩略图、十六进制视图、
//! 需要整形的文字。

use super::*;

fn text(app: &App) -> String {
    let doc = app.editor.active().unwrap();
    doc.text_range(0, usize::MAX).unwrap()
}

mod autoscroll;
mod compare;
pub(super) mod cursors;
pub(super) mod editing;
mod find_anchor;
mod find_highlight;
mod hex;
mod line_insertion;
mod links;
mod loading;
mod menu;
mod minimap_modes;
mod snippet;
mod text_drag;
// 格式化的测试用 sh 脚本冒充格式化工具。
#[cfg(unix)]
pub(super) mod format;
pub(super) mod navigation;
pub(super) mod paste;
pub(super) mod scrollbar;
pub(super) mod scrolling;
mod vim;
mod wheel_distance;
pub(super) mod whitespace;
