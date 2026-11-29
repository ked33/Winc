//! 上下插行通过真实快捷键执行：保留当前整行，并把光标放到新行的缩进末尾。

use super::*;
use crate::app::snapshot::editor::navigation::press;
use crate::keymap::{KeyCode, Preset};

#[test]
fn insert_line_shortcuts_preserve_the_line_at_every_caret_position_and_undo_once() {
    const SOURCE: &str = "before\n    alpha beta\nafter\n";
    let dir = sample_folder("insert-line-shortcuts");
    let path = dir.join("lines.txt");
    std::fs::write(&path, SOURCE).unwrap();
    for preset in [Preset::Idea, Preset::VsCode] {
        crate::keymap::install(preset, &Default::default());
        let mut app = app_with(&path, false);
        // 当前行的第 0 列、单词内部和行尾都应插入完整的新行，不拆开原文。
        for at in [7, 13, 21] {
            for below in [false, true] {
                app.select(at, at);
                let before = app.editor.active().unwrap().selection;
                let mods = if below { "cmd" } else { "alt" };
                assert!(press(&mut app, &[mods], KeyCode::Enter));
                let doc = app.editor.active().unwrap();
                let expected = if below {
                    "before\n    alpha beta\n    \nafter\n"
                } else {
                    "before\n    \n    alpha beta\nafter\n"
                };
                assert_eq!(doc.text_range(0, usize::MAX).unwrap(), expected);
                assert!(doc.selection.is_empty());
                assert_eq!(
                    doc.text().pos_to_line_col(doc.selection.head),
                    (if below { 2 } else { 1 }, 4)
                );

                assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
                let doc = app.editor.active().unwrap();
                assert_eq!(doc.text_range(0, usize::MAX).unwrap(), SOURCE);
                assert_eq!(doc.selection, before);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
