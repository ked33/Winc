//! 图片按一个可见对象删除：完整源码范围、鼠标选区、退格和单步撤销。

use super::*;
use winit::keyboard::NamedKey;

const HTML_IMAGE: &str =
    r#"<img src="./assets/image77.png" alt="image-20250428135113677" style="zoom:25%;"/>"#;
const MULTILINE_IMAGE: &str = "<img\n src='logo.svg'\n alt='左 > 右'\n style='zoom:75%;' />";

fn open_images(name: &str, source: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    std::fs::write(dir.join("logo.svg"), LOGO).unwrap();
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    let png = winc_editor::paste::encode_png(160, 160, &vec![200; 160 * 160 * 4]).unwrap();
    std::fs::write(dir.join("assets/image77.png"), png).unwrap();
    let path = dir.join("LIVE.md");
    std::fs::write(&path, source).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    (app, dir)
}

fn image_rect(app: &App, index: usize) -> Rect {
    app.hits.markdown_images[index].rect
}

fn selection_bytes(app: &App) -> (usize, usize) {
    let doc = app.editor.active().unwrap();
    let rope = doc.text().rope().unwrap();
    (
        rope.char_to_byte(doc.selection.anchor),
        rope.char_to_byte(doc.selection.head),
    )
}

fn drag_image(app: &mut App, index: usize, reverse: bool) {
    let rect = image_rect(app, index);
    let left = rect.x + rect.w * 0.25;
    let right = rect.x + rect.w * 0.75;
    let (from, to) = if reverse {
        (right, left)
    } else {
        (left, right)
    };
    let y = rect.y + rect.h * 0.5;
    app.on_mouse_move(from, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(to, y);
    app.on_mouse_up(MouseButton::Left);
    settle(app);
    assert_eq!(app.editor.tab_count(), 1, "拖选不能打开独立图片标签");
}

fn delete_and_undo(app: &mut App, original: &str, expected: &str) {
    let selection = app.editor.active().unwrap().selection;
    app.press_editor_key(NamedKey::Backspace);
    settle(app);
    assert_eq!(doc_text(app), expected, "source={original:?}");
    assert!(app.editor.active().unwrap().selection.is_empty());
    app.run(Command::Undo);
    settle(app);
    assert_eq!(doc_text(app), original, "一次撤销恢复完整图片写法");
    assert_eq!(app.editor.active().unwrap().selection, selection);
}

#[test]
fn backspace_at_the_clicked_right_edge_deletes_the_whole_image_in_one_undo_step() {
    for image in [
        "![标志](logo.svg)",
        HTML_IMAGE,
        MULTILINE_IMAGE,
        "<img src='logo.svg' alt='普通标签'>",
    ] {
        let source = format!("前文\n\n{image}\n\n后文\n");
        let (mut app, dir) = open_images("md-image-backspace-right", &source);
        let rect = image_rect(&app, 0);
        // 空白离缩放把手足够远，仍在图片这一行内。
        click(&mut app, (rect.right() + 20.0, rect.y + rect.h * 0.5));
        settle(&mut app);
        let end = source.find(image).unwrap() + image.len();
        assert_eq!(selection_bytes(&app), (end, end), "{image}");
        delete_and_undo(&mut app, &source, "前文\n\n\n后文\n");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn dragging_either_direction_deletes_complete_markdown_and_html_image_syntax() {
    for image in ["![标志](logo.svg)", HTML_IMAGE, MULTILINE_IMAGE] {
        for reverse in [false, true] {
            let source = format!("前文\n\n{image}\n\n后文\n");
            let (mut app, dir) = open_images("md-image-backspace-selection", &source);
            drag_image(&mut app, 0, reverse);
            let start = source.find(image).unwrap();
            let end = start + image.len();
            let expected = if reverse { (end, start) } else { (start, end) };
            assert_eq!(selection_bytes(&app), expected, "{image}");
            delete_and_undo(&mut app, &source, "前文\n\n\n后文\n");
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Markdown 和 HTML 图片都只收回自身的分隔行；CRLF 行尾与相邻正文必须保持完整。
#[test]
fn image_deletion_collapses_only_its_own_standalone_separator() {
    for source_image in ["![标志](logo.svg)", HTML_IMAGE, MULTILINE_IMAGE] {
        for ending in ["\n", "\r\n"] {
            let image = source_image.replace('\n', ending);
            for (before, after, expected) in [
                ("前文\n\n", "\n\n后文\n", "前文\n\n\n后文\n"),
                ("前文", "后文\n", "前文后文\n"),
            ] {
                let source = format!(
                    "{}{image}{}",
                    before.replace('\n', ending),
                    after.replace('\n', ending)
                );
                let (mut app, dir) = open_images("md-image-own-separator", &source);
                put_caret(&mut app, &image, true);
                delete_and_undo(&mut app, &source, &expected.replace('\n', ending));
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

#[test]
fn deleting_inline_images_preserves_adjacent_text_and_the_other_image() {
    let first = "![甲](logo.svg)";
    let second = "<img src='logo.svg' alt='乙'/>";
    let source = format!("前文{first}{second}后文\n");
    let (mut app, dir) = open_images("md-image-backspace-neighbors", &source);
    put_caret(&mut app, second, true);
    delete_and_undo(&mut app, &source, &format!("前文{first}后文\n"));
    // 第一图末尾与第二图开头是同一个字节；退格只删前一张。
    put_caret(&mut app, first, true);
    delete_and_undo(&mut app, &source, &format!("前文{second}后文\n"));
    drag_image(&mut app, 0, false);
    delete_and_undo(&mut app, &source, &format!("前文{second}后文\n"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn image_backspace_keeps_table_cells_and_neighboring_text() {
    let image = "<img src='logo.svg' alt='表格图'/>";
    let source = format!("| 图片 | 文字 |\n| --- | --- |\n| 前{image}后 | 邻格 |\n");
    let expected = "| 图片 | 文字 |\n| --- | --- |\n| 前后 | 邻格 |\n";
    let (mut app, dir) = open_images("md-image-backspace-table", &source);
    put_caret(&mut app, image, true);
    delete_and_undo(&mut app, &source, expected);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn source_mode_backspace_still_deletes_one_character_of_the_image_markup() {
    for image in ["![标志](logo.svg)", HTML_IMAGE] {
        let source = format!("前文\n\n{image}\n\n后文\n");
        let (mut app, dir) = open_images("md-image-backspace-source", &source);
        app.set_preview_mode(PreviewMode::Source);
        settle(&mut app);
        put_caret(&mut app, image, true);
        let end = source.find(image).unwrap() + image.len();
        let mut expected = source.clone();
        expected.remove(end - 1);
        delete_and_undo(&mut app, &source, &expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn reference_images_delete_the_use_and_preserve_the_definition() {
    for (image, label, tail) in [
        ("![标志][logo]", "logo", "后文"),
        ("![标志][]", "标志", "后文"),
        ("![标志]", "标志", "后文"),
        // 转义的空方括号属于后文，即使解析器未显示它们，也不能随图片一起删除。
        ("![标志]", "标志", r"\[] 后"),
    ] {
        let definition = format!("[{label}]: logo.svg \"标题\"\n");
        let source = format!("前文{image}{tail}\n\n{definition}");
        let (mut app, dir) = open_images("md-image-backspace-reference", &source);
        put_caret(&mut app, image, true);
        let end = source.find(image).unwrap() + image.len();
        assert_eq!(selection_bytes(&app), (end, end));
        delete_and_undo(&mut app, &source, &format!("前文{tail}\n\n{definition}"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn consecutive_backspaces_before_repainting_delete_one_neighboring_image_each() {
    let first = "![甲](logo.svg)";
    let second = "<img src='logo.svg' alt='乙'/>";
    let source = format!("前文{first}{second}后文\n");
    let (mut app, dir) = open_images("md-image-backspace-continuous", &source);
    put_caret(&mut app, second, true);
    let original_selection = app.editor.active().unwrap().selection;
    app.press_editor_key(NamedKey::Backspace);
    assert_eq!(doc_text(&app), format!("前文{first}后文\n"));
    let middle_selection = app.editor.active().unwrap().selection;
    // 不绘制、不等待重排，下一次按键必须使用当前文档范围。
    app.press_editor_key(NamedKey::Backspace);
    assert_eq!(doc_text(&app), "前文后文\n");
    app.run(Command::Undo);
    assert_eq!(doc_text(&app), format!("前文{first}后文\n"));
    assert_eq!(app.editor.active().unwrap().selection, middle_selection);
    app.run(Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().selection, original_selection);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn images_without_loaded_pixels_or_layout_still_delete_as_one_source_object() {
    use crate::app::preview::markdown::ImageSlot;

    let image = "![标志](logo.svg)";
    let source = "前文![标志](logo.svg)后文\n";
    let (mut app, dir) = open_images("md-image-backspace-loading", source);
    put_caret(&mut app, image, true);
    let selected = app.editor.active().unwrap().selection;
    let path = dir.join("logo.svg");
    // 模拟解码尚未完成且排版已作废；仍有当前 AST 和真实源码光标。
    app.preview
        .markdown
        .images
        .insert(path.clone(), ImageSlot::Loading);
    app.preview.markdown.layout = None;
    app.press_editor_key(NamedKey::Backspace);
    assert_eq!(doc_text(&app), "前文后文\n");
    // 本测试手动建立的 Loading 没有后台任务；移除后沿真实路径重新加载撤销恢复的图片。
    app.preview.markdown.images.remove(&path);
    app.run(Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().selection, selected);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn image_markup_inside_code_keeps_normal_character_backspace() {
    let image = "![标志](logo.svg)";
    for source in [
        format!("`{image}`\n"),
        format!("```markdown\n{image}\n```\n"),
    ] {
        let (mut app, dir) = open_images("md-image-backspace-code", &source);
        put_caret(&mut app, image, true);
        let end = source.find(image).unwrap() + image.len();
        let mut expected = source.clone();
        expected.remove(end - 1);
        delete_and_undo(&mut app, &source, &expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}
