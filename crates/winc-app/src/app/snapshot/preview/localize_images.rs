//! 右键把远程或 data 图片转为文档旁的本地图片：只替换当前引用，后台失败不改原文。

use winc_preview::data_image::ImageUrl;

use super::*;

const DATA: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";

fn png() -> Arc<[u8]> {
    ImageUrl::from(DATA).data().unwrap().bytes().unwrap()
}

fn image_menu(app: &mut App, image: usize) {
    let rect = app.hits.markdown_pictures[image].0;
    right_click(app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
}

#[test]
fn localizing_a_data_image_changes_only_the_clicked_reference_and_undo_keeps_the_file() {
    let source =
        format!("![第一张|40]({DATA} \"第一标题\")\n\n![第二张|48]({DATA} \"第二标题\")\n\n正文\n");
    let (mut app, dir) = live_doc("md-localize-data-instance", &source);
    image_menu(&mut app, 1);
    assert!(menu_commands(&app).contains(&(MenuCommand::LocalizeImage, true)));
    app.run_menu_command(MenuCommand::LocalizeImage);
    app.wait_for_localized_image();
    settle(&mut app);
    let expected = format!(
        "![第一张|40]({DATA} \"第一标题\")\n\n![第二张|48](./images/image.png \"第二标题\")\n\n正文\n"
    );
    assert_eq!(doc_text(&app), expected);
    let path = dir.join("images/image.png");
    assert_eq!(std::fs::read(&path).unwrap().as_slice(), &*png());

    // 转成本地后，这张图片不再出现转换菜单；撤销只撤回引用，不删除用户的图片文件。
    image_menu(&mut app, 1);
    assert!(
        !menu_commands(&app)
            .iter()
            .any(|(command, _)| *command == MenuCommand::LocalizeImage)
    );
    app.overlays.context_menu = None;
    app.run(Command::Undo);
    assert_eq!(doc_text(&app), source);
    assert_eq!(std::fs::read(path).unwrap().as_slice(), &*png());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn localizing_a_cached_remote_image_preserves_its_original_bytes() {
    let url = format!(
        "https://winc.invalid/localize-cached-{}.png",
        std::process::id()
    );
    let cache = crate::app::preview::markdown::image_path(None, &url, true).unwrap();
    std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
    std::fs::write(&cache, png()).unwrap();
    // 图片预先放进下载缓存；整个回归不需要访问网络。
    let source = format!("![远程图片|48]({url} \"说明\")\n\n正文\n");
    let (mut app, dir) = live_doc("md-localize-remote-cache", &source);
    image_menu(&mut app, 0);
    assert!(menu_commands(&app).contains(&(MenuCommand::LocalizeImage, true)));
    app.run_menu_command(MenuCommand::LocalizeImage);
    app.wait_for_localized_image();
    assert_eq!(
        doc_text(&app),
        "![远程图片|48](./images/image.png \"说明\")\n\n正文\n"
    );
    assert_eq!(
        std::fs::read(dir.join("images/image.png"))
            .unwrap()
            .as_slice(),
        &*png()
    );
    assert_eq!(std::fs::read(&cache).unwrap().as_slice(), &*png());
    std::fs::remove_file(cache).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn localizing_from_split_preview_numbers_files_without_overwriting() {
    let source = format!("![第一张|40]({DATA})\n\n![第二张|48]({DATA})\n\n正文\n");
    let (mut app, dir) = live_doc("md-localize-split-collision", &source);
    let images = dir.join("images");
    std::fs::create_dir(&images).unwrap();
    std::fs::write(images.join("image.png"), "原有图片").unwrap();
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    assert!(!app.markdown_live());
    for i in 0..2 {
        image_menu(&mut app, i);
        assert!(menu_commands(&app).contains(&(MenuCommand::LocalizeImage, true)));
        app.run_menu_command(MenuCommand::LocalizeImage);
        app.wait_for_localized_image();
        settle(&mut app);
    }
    assert_eq!(
        doc_text(&app),
        "![第一张|40](./images/image-1.png)\n\n![第二张|48](./images/image-2.png)\n\n正文\n"
    );
    assert_eq!(
        std::fs::read_to_string(images.join("image.png")).unwrap(),
        "原有图片"
    );
    for filename in ["image-1.png", "image-2.png"] {
        assert_eq!(
            std::fs::read(images.join(filename)).unwrap().as_slice(),
            &*png()
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn localizing_images_is_disabled_for_unsaved_readonly_and_failed_images() {
    let source = format!("![图片|48]({DATA})\n\n正文\n");
    let mut app = blank_app(false);
    app.new_file();
    app.use_language(winc_syntax::find("markdown").unwrap());
    app.run(Command::Insert(source.clone()));
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    image_menu(&mut app, 0);
    assert!(menu_commands(&app).contains(&(MenuCommand::LocalizeImage, false)));
    app.localize_markdown_image();
    assert_eq!(doc_text(&app), source);

    let (mut app, dir) = live_doc("md-localize-readonly", &source);
    app.editor.active_mut().unwrap().readonly = true;
    settle(&mut app);
    image_menu(&mut app, 0);
    assert!(menu_commands(&app).contains(&(MenuCommand::LocalizeImage, false)));
    app.localize_markdown_image();
    assert_eq!(doc_text(&app), source);
    assert!(!dir.join("images").exists());
    std::fs::remove_dir_all(dir).unwrap();

    let failed = "![损坏](data:image/png;base64,AAAA=garbage)\n\n正文\n";
    let (mut app, dir) = live_doc("md-localize-failed", failed);
    image_menu(&mut app, 0);
    assert!(menu_commands(&app).contains(&(MenuCommand::LocalizeImage, false)));
    app.localize_markdown_image();
    assert_eq!(doc_text(&app), failed);
    assert!(!dir.join("images").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn localizing_an_image_does_not_modify_the_source_after_write_failure() {
    let source = format!("![图片|48]({DATA})\n\n正文\n");
    let (mut app, dir) = live_doc("md-localize-write-failure", &source);
    std::fs::write(dir.join("images"), "已有普通文件").unwrap();
    image_menu(&mut app, 0);
    assert!(menu_commands(&app).contains(&(MenuCommand::LocalizeImage, true)));
    app.run_menu_command(MenuCommand::LocalizeImage);
    app.wait_for_localized_image();
    assert_eq!(doc_text(&app), source);
    assert_eq!(
        std::fs::read_to_string(dir.join("images")).unwrap(),
        "已有普通文件"
    );
    assert!(!app.notices.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn editing_while_an_image_is_being_localized_does_not_apply_a_stale_replacement() {
    let source = format!("![图片|48]({DATA})\n\n正文\n");
    let (mut app, dir) = live_doc("md-localize-stale-source", &source);
    image_menu(&mut app, 0);
    app.run_menu_command(MenuCommand::LocalizeImage);
    // 后台即使已经完成，界面尚未接收结果；先修改文档版本，完成时必须保留这次编辑。
    app.editor.active_mut().unwrap().selection = winc_core::Selection::point(0);
    app.run(Command::Insert("新增文字\n\n".into()));
    let changed = doc_text(&app);
    app.wait_for_localized_image();
    assert_eq!(doc_text(&app), changed);
    assert!(changed.contains(DATA));
    std::fs::remove_dir_all(dir).unwrap();
}
