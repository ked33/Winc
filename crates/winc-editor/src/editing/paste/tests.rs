//! 粘贴文件与图片的测试：重名规则、复制目录与符号链接、Markdown 链接、扩展名猜测与 PNG 编码。

use std::fs;

use super::*;
use crate::test_util::scratch;

#[test]
fn saved_images_never_overwrite() {
    let dir = scratch("image");
    let first = save_image(&dir, IMAGE_NAME, b"one").unwrap();
    let second = save_image(&dir, IMAGE_NAME, b"two").unwrap();
    assert_eq!(first, dir.join("image.png"));
    assert_eq!(second, dir.join("image-1.png"));
    assert_eq!(fs::read(&first).unwrap(), b"one");
    assert_eq!(fs::read(&second).unwrap(), b"two");
    // 图片目录不存在时先创建。
    let third = save_image(&dir.join("assets/notes"), "shot.png", b"three").unwrap();
    assert_eq!(third, dir.join("assets/notes/shot.png"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn markdown_image_localization_preserves_format_and_uses_relative_numbered_paths() {
    let dir = scratch("localize-image");
    let doc = dir.join("notes.md");
    let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1"/>"#;
    let first = save_markdown_image(&doc, "my image#1.png", "SVG", bytes).unwrap();
    let second = save_markdown_image(&doc, "my image#1.png", "SVG", bytes).unwrap();
    assert_eq!(first.0, dir.join("images/my image#1.svg"));
    assert_eq!(first.1, "./images/my%20image%231.svg");
    assert_eq!(second.0, dir.join("images/my image#1-1.svg"));
    assert_eq!(second.1, "./images/my%20image%231-1.svg");
    assert_eq!(fs::read(&first.0).unwrap(), bytes);
    assert_eq!(fs::read(&second.0).unwrap(), bytes);

    let png = encode_png(1, 1, &[10, 20, 30, 255]).unwrap();
    let saved = save_markdown_image(&doc, "remote.jpg", "PNG", &png).unwrap();
    assert_eq!(saved.0, dir.join("images/remote.png"));
    assert_eq!(saved.1, "./images/remote.png");
    assert_eq!(fs::read(saved.0).unwrap(), png);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn image_saving_rejects_paths_and_unknown_formats_before_creating_files() {
    let dir = scratch("invalid-image-name");
    let images = dir.join("images");
    let doc = dir.join("notes.md");
    for name in [
        "",
        ".",
        "..",
        "../image.png",
        "/image.png",
        "a/b.png",
        r"a\b.png",
        "C:image.png",
        "image:stream",
        "bad\0.png",
    ] {
        assert_eq!(
            save_image(&images, name, b"image").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            save_markdown_image(&doc, name, "PNG", b"image")
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
    assert_eq!(
        save_markdown_image(&doc, "image.png", "unknown", b"image")
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    assert!(
        !images.exists(),
        "invalid input must not create the images directory"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn image_folder_and_name_follow_the_settings() {
    let doc = Path::new("/p/docs/notes.md");
    assert_eq!(
        image_folder(doc, None, None).unwrap(),
        Path::new("/p/docs/images")
    );
    assert_eq!(
        image_folder(doc, None, Some(" ")).unwrap(),
        Path::new("/p/docs/images")
    );
    assert_eq!(
        image_folder(doc, None, Some("assets")).unwrap(),
        Path::new("/p/docs/assets")
    );
    assert_eq!(
        image_folder(doc, None, Some(".")).unwrap(),
        Path::new("/p/docs/.")
    );
    let typora = image_folder(doc, None, Some("${filename}.assets")).unwrap();
    assert_eq!(typora, Path::new("/p/docs/notes.assets"));
    assert_eq!(
        image_folder(doc, None, Some("../img")).unwrap(),
        Path::new("/p/docs/../img")
    );
    assert_eq!(
        image_folder(doc, None, Some("/srv/img")).unwrap(),
        Path::new("/srv/img")
    );

    let date = || "20261119-153012".to_owned();
    assert_eq!(image_name(doc, None, date), "image.png");
    assert_eq!(
        image_name(doc, Some("${filename}-${date}"), date),
        "notes-20261119-153012.png"
    );
    // 没有 `${date}` 时不读取时间；名字中的路径分隔符被替换。
    let name = image_name(doc, Some("a/b"), || unreachable!());
    assert_eq!(name, "a-b.png");
}

#[test]
fn image_folder_resolves_project_root_and_rejects_missing_workspace() {
    let root = Path::new("/repo");
    let readme = Path::new("/repo/README.md");
    let guide = Path::new("/repo/docs/guide.md");

    assert_eq!(
        image_folder(readme, Some(root), Some("${ProjectRoot}/.asset")),
        Some(PathBuf::from("/repo/.asset"))
    );
    assert_eq!(
        image_folder(guide, Some(root), Some("${ProjectRoot}/.asset/${filename}")),
        Some(PathBuf::from("/repo/.asset/guide"))
    );
    assert_eq!(
        image_folder(guide, Some(root), Some("${projectRoot}/.asset")),
        Some(PathBuf::from("/repo/.asset"))
    );
    // 未打开项目目录或占位符写法无效时不能误落到其他路径。
    assert_eq!(
        image_folder(guide, None, Some("${ProjectRoot}/.asset")),
        None
    );
    assert_eq!(
        image_folder(guide, Some(root), Some("${ProjectRoot}extra")),
        None
    );
    assert_eq!(
        image_folder(guide, Some(root), Some("foo/${ProjectRoot}")),
        None
    );
    // 未含项目根变量的相对目录仍相对文档目录解析。
    assert_eq!(
        image_folder(guide, None, Some("assets/${filename}")),
        Some(PathBuf::from("/repo/docs/assets/guide"))
    );

    let saved = PathBuf::from("/repo/.asset/image.png");
    assert_eq!(
        markdown_links(
            Some(Path::new("/repo")),
            Some(root),
            std::slice::from_ref(&saved)
        )
        .text,
        "![image](.asset/image.png)"
    );
    assert_eq!(
        markdown_links(
            Some(Path::new("/repo/docs")),
            Some(root),
            std::slice::from_ref(&saved)
        )
        .text,
        "![image](../.asset/image.png)"
    );
}

#[test]
fn copies_files_and_folders_without_overwriting() {
    let dir = scratch("copy");
    let src = dir.join("src");
    fs::create_dir_all(src.join("folder/inner")).unwrap();
    fs::write(src.join("a.txt"), "a").unwrap();
    fs::write(src.join("folder/inner/b.txt"), "b").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("a.txt", src.join("link")).unwrap();
    let dest = dir.join("dest");
    fs::create_dir(&dest).unwrap();

    let sources = [src.join("a.txt"), src.join("folder")];
    let copied = copy_into(&sources, &dest, &Copying::default()).unwrap();
    assert_eq!(copied, [dest.join("a.txt"), dest.join("folder")]);
    assert_eq!(
        fs::read_to_string(dest.join("folder/inner/b.txt")).unwrap(),
        "b"
    );

    // 再粘贴一次：同名项已存在，按重名规则取名，原有内容不变。
    fs::write(dest.join("a.txt"), "changed").unwrap();
    let again = copy_into(&sources, &dest, &Copying::default()).unwrap();
    assert_eq!(again, [dest.join("a 副本.txt"), dest.join("folder 副本")]);
    assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "changed");
    let third = copy_into(&sources[..1], &dest, &Copying::default()).unwrap();
    assert_eq!(third, [dest.join("a 副本 2.txt")]);

    // 某一项失败时停止，错误中带上之前复制好的各项。
    let missing = src.join("gone.txt");
    let error = copy_into(
        &[sources[0].clone(), missing.clone()],
        &dest,
        &Copying::default(),
    )
    .unwrap_err();
    assert_eq!(error.path, missing);
    assert_eq!(error.done, [dest.join("a 副本 3.txt")]);

    // 粘贴到源文件所在的目录：得到一个副本。
    let beside = copy_into(&sources[..1], &src, &Copying::default()).unwrap();
    assert_eq!(beside, [src.join("a 副本.txt")]);

    // 符号链接复制为链接本身。
    #[cfg(unix)]
    {
        let link = copy_into(&[src.join("link")], &dest, &Copying::default()).unwrap();
        assert_eq!(fs::read_link(&link[0]).unwrap(), Path::new("a.txt"));
    }

    // 目录粘贴到自身：在旁边得到副本；粘贴到自身之内更深的位置则被拒绝。
    let folder = src.join("folder");
    let duplicate = copy_into(std::slice::from_ref(&folder), &folder, &Copying::default()).unwrap();
    assert_eq!(duplicate, [src.join("folder 副本")]);
    assert!(src.join("folder 副本/inner/b.txt").is_file());
    let err = copy_into(
        std::slice::from_ref(&src),
        &src.join("folder"),
        &Copying::default(),
    )
    .unwrap_err();
    assert_eq!(err.error.kind(), io::ErrorKind::InvalidInput);
    // 不存在的源报告是哪一项。
    let missing = src.join("missing.txt");
    let err = copy_into(std::slice::from_ref(&missing), &dest, &Copying::default()).unwrap_err();
    assert_eq!(err.path, missing);

    let _ = fs::remove_dir_all(&dir);
}
