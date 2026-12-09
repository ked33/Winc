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

// 用户报告中的 24 × 24 PNG；保持完整原字节，覆盖带图片元数据的实际样例。
const HTML_IMAGE_DATA: &str = concat!(
    "data:image/png;base64,",
    "iVBORw0KGgoAAAANSUhEUgAAABgAAAAYCAYAAADgdz34AAAABHNCSVQICAgIfAhkiAAAAAlwSFlzAAAApgAAAKYB3X3/OAAAABl0RVh0U29mdHdhcmUAd3d3Lmlua3NjYXBlLm9yZ5vuPBoAAANCSURBVEiJtZZPbBtFFMZ/M7ubXdtdb1xSFyeilBapySVU8h8OoFaooFSqiihIVIpQBKci6KEg9Q6H9kovIHoCIVQJJCKE1ENFjnAgcaSGC6rEnxBwA04Tx43t2FnvDAfjkNibxgHxnWb2e/u992bee7tCa00YFsffekFY+nUzFtjW0LrvjRXrCDIAaPLlW0nHL0SsZtVoaF98mLrx3pdhOqLtYPHChahZcYYO7KvPFxvRl5XPp1sN3adWiD1ZAqD6XYK1b/dvE5IWryTt2udLFedwc1+9kLp+vbbpoDh+6TklxBeAi9TL0taeWpdmZzQDry0AcO+jQ12RyohqqoYoo8RDwJrU+qXkjWtfi8Xxt58BdQuwQs9qC/afLwCw8tnQbqYAPsgxE1S6F3EAIXux2oQFKm0ihMsOF71dHYx+f3NND68ghCu1YIoePPQN1pGRABkJ6Bus96CutRZMydTl+TvuiRW1m3n0eDl0vRPcEysqdXn+jsQPsrHMquGeXEaY4Yk4wxWcY5V/9scqOMOVUFthatyTy8QyqwZ+kDURKoMWxNKr2EeqVKcTNOajqKoBgOE28U4tdQl5p5bwCw7BWquaZSzAPlwjlithJtp3pTImSqQRrb2Z8PHGigD4RZuNX6JYj6wj7O4TFLbCO/Mn/m8R+h6rYSUb3ekokRY6f/YukArN979jcW+V/S8g0eT/N3VN3kTqWbQ428m9/8k0P/1aIhF36PccEl6EhOcAUCrXKZXXWS3XKd2vc/TRBG9O5ELC17MmWubD2nKhUKZa26Ba2+D3P+4/MNCFwg59oWVeYhkzgN/JDR8deKBoD7Y+ljEjGZ0sosXVTvbc6RHirr2reNy1OXd6pJsQ+gqjk8VWFYmHrwBzW/n+uMPFiRwHB2I7ih8ciHFxIkd/3Omk5tCDV1t+2nNu5sxxpDFNx+huNhVT3/zMDz8usXC3ddaHBj1GHj/As08fwTS7Kt1HBTmyN29vdwAw+/wbwLVOJ3uAD1wi/dUH7Qei66PfyuRj4Ik9is+hglfbkbfR3cnZm7chlUWLdwmprtCohX4HUtlOcQjLYCu+fzGJH2QRKvP3UNz8bWk1qMxjGTOMThZ3kvgLI5AzFfo379UAAAAASUVORK5CYII=",
);

fn uri(index: usize) -> String {
    format!("data:image/png;base64,{}", PNGS[index])
}

fn unsaved_preview(source: &str) -> App {
    let mut app = blank_app(false);
    app.config.markdown_remote_images = Some(false);
    app.new_file();
    app.use_language(winc_syntax::find("markdown").unwrap());
    if source.contains("\r\n") {
        app.editor.active_mut().unwrap().line_ending = winc_core::LineEnding::CrLf;
    }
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

fn image_layout(app: &App) -> (Rect, Vec<f32>, f32, f32) {
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert_eq!(app.hits.markdown_pictures.len(), 1);
    (
        app.hits.markdown_pictures[0].0,
        laid.tops.clone(),
        app.preview.markdown.height,
        app.preview.markdown.scroll(),
    )
}

#[test]
fn html_data_images_keep_their_layout_when_the_caret_enters_attributes_or_the_closing_tag() {
    for tag in [
        format!("<img src=\"{HTML_IMAGE_DATA}\" alt=\"图标\" width=\"24\" height=\"24\">"),
        format!(
            "<img\n  src=\"{HTML_IMAGE_DATA}\"\n  alt=\"图标\"\n  width=\"24\"\n  height=\"24\"\n>"
        ),
        format!(
            "<picture>\n<img\n  src=\"{HTML_IMAGE_DATA}\"\n  alt=\"图标\"\n  style=\"width: 24px; height: 24px\"\n>\n</picture>"
        ),
        format!(
            "<picture>\n<source media=\"(prefers-color-scheme: dark)\" srcset=\"{HTML_IMAGE_DATA}\">\n<img src=\"{HTML_IMAGE_DATA}\" width=\"24\" height=\"24\">\n</picture>"
        ),
        format!(
            "<div><p>前置说明</p><img src=\"{HTML_IMAGE_DATA}\" width=\"24\" height=\"24\"><p>后置说明</p></div>"
        ),
        format!("> <img src=\"{HTML_IMAGE_DATA}\" alt=\"图标\" width=\"24\" height=\"24\">"),
    ] {
        for newline in ["\n", "\r\n"] {
            let source = format!("前文\n\n{tag}\n\n后文\n").replace('\n', newline);
            let mut app = unsaved_preview(&source);
            put_caret(&mut app, "后文", true);
            let baseline = image_layout(&app);
            assert_eq!((baseline.0.w, baseline.0.h), (24.0, 24.0));
            let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
            assert!(!shown.contains("<img") && !shown.contains("base64"));
            let revision = app.editor.active().unwrap().revision;
            let start = source.find("<img").unwrap();
            let close = start + source[start..].find('>').unwrap();
            let payload = start + source[start..].find("iVBORw0KGgo").unwrap() + 48;
            for byte in [start, payload, close, close + 1] {
                let doc = app.editor.active_mut().unwrap();
                let pos = doc.text().rope().unwrap().byte_to_char(byte);
                doc.selection = winc_core::Selection::point(pos);
                app.start_live_editing();
                settle(&mut app);
                assert_eq!(image_layout(&app), baseline, "caret at {byte}");
                assert_eq!(
                    crate::app::preview::markdown::laid::full_text(&app).unwrap(),
                    shown,
                    "caret at {byte}"
                );
                assert_eq!(doc_text(&app), source);
                assert_eq!(app.editor.active().unwrap().revision, revision);
            }
        }
    }
}

#[test]
fn a_multiline_html_data_image_can_open_and_localize_from_its_preview() {
    let source = format!(
        "前文\n\n<img\n  src=\"{HTML_IMAGE_DATA}\"\n  alt=\"图标\"\n  width=\"24\" height=\"24\"\n>\n\n后文\n"
    );
    let (mut app, dir) = live_doc("html-data-image-menu", &source);
    put_caret(&mut app, "iVBORw0KGgo", true);
    app.start_live_editing();
    settle(&mut app);
    let markdown = app.editor.active().unwrap().id;
    let point = image_point(&app);
    right_click(&mut app, point);
    assert!(menu_commands(&app).contains(&(MenuCommand::OpenImage, true)));
    assert!(menu_commands(&app).contains(&(MenuCommand::LocalizeImage, true)));
    app.run_menu_command(MenuCommand::OpenImage);
    app.wait_for_images();
    let picture = app.shown_picture().unwrap().0;
    assert_eq!((picture.width, picture.height), (24, 24));
    assert!(app.editor.active().unwrap().picture_memory.is_some());

    app.activate_tab(app.editor.index_of(markdown).unwrap());
    settle(&mut app);
    let point = image_point(&app);
    right_click(&mut app, point);
    app.run_menu_command(MenuCommand::LocalizeImage);
    app.wait_for_localized_image();
    let expected = source.replace(HTML_IMAGE_DATA, "./images/image.png");
    assert_eq!(doc_text(&app), expected);
    let bytes = ImageUrl::from(HTML_IMAGE_DATA)
        .data()
        .unwrap()
        .bytes()
        .unwrap();
    assert_eq!(
        std::fs::read(dir.join("images/image.png"))
            .unwrap()
            .as_slice(),
        &*bytes
    );
    std::fs::remove_dir_all(dir).unwrap();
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
