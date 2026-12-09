//! 内嵌图片从未保存的 Markdown 到独立查看器的回归：共享、释放、复制和原始字节导出。

use crate::app::preview::markdown::ImageSlot;
use winc_preview::data_image::ImageUrl;

use super::*;

// 分别为 1 × 1 红色、2 × 1 绿色、3 × 1 蓝色 PNG，包含需要与不需要 base64 填充的情况。
const PNGS: [&str; 3] = [
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC",
    "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGNg+M8ARAAHAAH/YKtA0QAAAABJRU5ErkJggg==",
    "iVBORw0KGgoAAAANSUhEUgAAAAMAAAABCAIAAACUgoPjAAAADUlEQVR4nGNgYPgPQQAL/gL+kc2Z/gAAAABJRU5ErkJggg==",
];

fn uri(index: usize) -> String {
    format!("data:image/png;base64,{}", PNGS[index])
}

fn unsaved_preview(source: &str) -> App {
    let mut app = blank_app(false);
    app.config.markdown_remote_images = Some(false);
    app.new_file();
    app.use_language(winc_syntax::find("markdown").unwrap());
    app.run(Command::Insert(source.into()));
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    app.preview.markdown.scroll_to(0.0);
    settle(&mut app);
    assert!(app.editor.active().unwrap().path.is_none());
    app
}

fn image_point(app: &App) -> (f32, f32) {
    let rect = app.hits.markdown_pictures[0].0;
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

fn copied_size(app: &App) -> (u32, u32) {
    let bytes = app.clipboard.copied_image.as_deref().unwrap();
    let picture = winc_preview::image::load_bytes(bytes).unwrap();
    (picture.width, picture.height)
}

#[test]
fn data_images_share_a_resource_and_reload_without_a_file_or_network() {
    let url = uri(0);
    // 闭合右括号前的换行与用户原例相同；HTML 图片与 Markdown 图片共享同一来源。
    let mut source = format!("![红色|24]({url}\n)\n\n<img src=\"{url}\" width=\"48\">\n\n");
    for i in 0..80 {
        source.push_str(&format!("第 {i} 段正文。\n\n"));
    }
    let mut app = unsaved_preview(&source);
    assert_eq!(app.preview.markdown.images.len(), 1);
    let path = app.preview.markdown.images.keys().next().unwrap().clone();
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Ready { width: 1, height: 1, pixels, .. }) if !pixels.is_empty()
    ));
    let mut widths: Vec<_> = app
        .hits
        .markdown_pictures
        .iter()
        .map(|(rect, key)| {
            assert_eq!(key, &path);
            rect.w.round() as u32
        })
        .collect();
    widths.sort_unstable();
    assert_eq!(widths, [24, 48]);

    let end = app.preview.markdown.height;
    app.preview.markdown.scroll_to(end);
    settle(&mut app);
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Ready { picture: None, pixels, .. }) if pixels.is_empty()
    ));
    app.preview.markdown.scroll_to(0.0);
    settle(&mut app);
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Ready { pixels, .. }) if !pixels.is_empty()
    ));
    assert_eq!(doc_text(&app), source);
}

#[test]
fn clicking_a_data_image_opens_a_reloadable_copyable_and_exportable_viewer() {
    let mut app = unsaved_preview(&format!("![红色|48]({}\n)\n\n正文\n", uri(0)));
    let markdown = app.editor.active().unwrap().id;
    let point = image_point(&app);
    right_click(&mut app, point);
    assert!(menu_commands(&app).contains(&(MenuCommand::CopyImage, true)));
    app.run_menu_command(MenuCommand::CopyImage);
    app.wait_for_copied_image();
    assert_eq!(copied_size(&app), (1, 1));
    settle(&mut app);

    let point = image_point(&app);
    click(&mut app, point);
    app.wait_for_images();
    let first = app.editor.active().unwrap().id;
    assert_ne!(first, markdown);
    assert_eq!(app.editor.tab_count(), 2);
    let memory = app.editor.active().unwrap().picture_memory.clone().unwrap();
    assert!(app.editor.active().unwrap().path.is_none());
    assert_eq!(app.shown_picture().unwrap().0.width, 1);

    // 连续打开三张不同的内存图片，使第一张超出查看器保留的两个最近标签。
    for i in 1..3 {
        let url = ImageUrl::from(uri(i));
        app.open_memory_picture(url.data().unwrap().clone(), None);
        app.wait_for_images();
        assert_eq!(app.shown_picture().unwrap().0.width, i as u32 + 1);
    }
    assert!(matches!(
        app.editor.document(first).unwrap().picture,
        Some(winc_editor::PictureState::Loading)
    ));
    app.activate_tab(app.editor.index_of(first).unwrap());
    app.wait_for_images();
    assert_eq!(app.shown_picture().unwrap().0.width, 1);
    app.copy_shown_picture();
    app.wait_for_copied_image();
    assert_eq!(copied_size(&app), (1, 1));

    let dir = sample_folder("data-image-export");
    let path = dir.join("red.png");
    assert!(app.save_picked(first, path.clone()));
    app.wait_for_saved_memory_picture();
    assert_eq!(
        std::fs::read(path).unwrap().as_slice(),
        &*memory.bytes().unwrap()
    );
    assert!(app.editor.document(first).unwrap().path.is_none());
    assert!(!app.editor.document(first).unwrap().is_dirty());

    // 回到源文档后，重新打开同一图片应激活已有标签，不能再建一份。
    app.activate_tab(app.editor.index_of(markdown).unwrap());
    settle(&mut app);
    let count = app.editor.tab_count();
    let point = image_point(&app);
    click(&mut app, point);
    app.wait_for_images();
    assert_eq!(app.editor.active().unwrap().id, first);
    assert_eq!(app.editor.tab_count(), count);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn malformed_data_images_keep_a_failed_placeholder_without_resubmitting() {
    let source = "![损坏的图片](data:image/png;base64,AAAA=garbage)\n\n正文\n";
    let mut app = unsaved_preview(source);
    assert_eq!(app.preview.markdown.images.len(), 1);
    let path = app.preview.markdown.images.keys().next().unwrap().clone();
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Failed)
    ));
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("损坏的图片")
    );
    settle(&mut app);
    assert!(!app.preview.markdown.is_busy());
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Failed)
    ));
    let point = image_point(&app);
    right_click(&mut app, point);
    assert!(menu_commands(&app).contains(&(MenuCommand::RetryImage, true)));
    assert!(!menu_commands(&app).contains(&(MenuCommand::OpenImage, true)));
    assert_eq!(doc_text(&app), source);
}

#[test]
fn exporting_a_memory_picture_preserves_dirty_files_and_survives_write_failure() {
    let mut app = blank_app(false);
    let url = ImageUrl::from(uri(0));
    app.open_memory_picture(url.data().unwrap().clone(), None);
    app.wait_for_images();
    let picture = app.editor.active().unwrap().id;
    let dir = sample_folder("data-image-export-failure");
    let path = dir.join("edited.txt");
    std::fs::write(&path, "original").unwrap();
    let index = app.editor.open(&path);
    app.activate_tab(index);
    app.run(Command::Insert("changed".into()));
    assert!(app.editor.active().unwrap().is_dirty());
    assert!(!app.save_picked(picture, path.clone()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");

    // 父路径是普通文件，后台导出必须报错而不丢掉查看器的内存来源。
    assert!(app.save_picked(picture, path.join("failed.png")));
    app.wait_for_saved_memory_picture();
    assert!(!app.notices.is_empty());
    app.activate_tab(app.editor.index_of(picture).unwrap());
    app.wait_for_images();
    assert!(app.editor.active().unwrap().path.is_none());
    assert_eq!(app.shown_picture().unwrap().0.width, 1);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
    std::fs::remove_dir_all(dir).unwrap();
}
