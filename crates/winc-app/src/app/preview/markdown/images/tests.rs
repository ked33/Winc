use super::*;

#[cfg(windows)]
#[test]
fn markdown_reader_reports_the_windows_codec_for_broken_heif() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let path = PathBuf::from("broken.heif");
    // 只有合法的文件类型头，没有图像数据。
    let bytes = Arc::<[u8]>::from(&b"\0\0\0\x10ftypmif1\0\0\0\0"[..]);
    app.preview.markdown.embedded.insert(path.clone(), bytes);

    let read = app.markdown_image_reader(&path, "broken.heif", false);
    assert!(matches!(read(None), Err(ImageFailure::WindowsDecode)));
}

fn sample_pixels() -> Pixels {
    Pixels {
        width: 2,
        height: 2,
        rgba: vec![
            200, 100, 50, 255, 255, 1, 199, 128, 100, 50, 0, 0, 10, 20, 30, 1,
        ],
    }
}

#[test]
fn brightness_changes_rgb_and_preserves_every_alpha_value() {
    let original = sample_pixels();
    for (percent, expected) in [
        (0, vec![0, 0, 0, 255, 0, 0, 0, 128, 0, 0, 0, 0, 0, 0, 0, 1]),
        (
            70,
            vec![
                140, 70, 35, 255, 179, 1, 139, 128, 70, 35, 0, 0, 7, 14, 21, 1,
            ],
        ),
        (100, original.rgba.clone()),
    ] {
        let mut adjusted = original.clone();
        adjust_brightness(&mut adjusted, percent);
        assert_eq!(adjusted.rgba, expected, "{percent}%");
        assert_eq!((adjusted.width, adjusted.height), (2, 2));
    }
}

#[test]
fn rendered_markdown_pixels_apply_brightness_once_and_reuse_the_cache() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let path = PathBuf::from("cached-brightness.png");
    let original = sample_pixels();
    let picture = Arc::new(Picture {
        width: original.width,
        height: original.height,
        format: "PNG",
        file_size: original.rgba.len() as u64,
        source: image::Source::Raster(original.clone()),
        transparent: true,
        density: 1,
    });
    app.preview.markdown.images.insert(
        path.clone(),
        ImageSlot::Ready {
            width: 2,
            height: 2,
            density: 1,
            picture: Some(Arc::clone(&picture)),
            pixels: Vec::new(),
            drawing: Vec::new(),
        },
    );
    assert_eq!(app.preview.markdown.image_brightness, 70);
    app.request_markdown_pixels(&path, (2, 2));
    // 等真实后台栅格化结果，不依赖绘制帧数或定时 sleep。
    let done = app
        .preview
        .markdown
        .receiver
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("图片亮度后台绘制超时");
    assert!(app.preview.markdown.sender.send(done).is_ok());
    app.poll_markdown();
    let Some(ImageSlot::Ready {
        pixels, drawing, ..
    }) = app.preview.markdown.images.get(&path)
    else {
        panic!("图片缓存缺失");
    };
    assert!(drawing.is_empty());
    assert_eq!(pixels.len(), 1);
    assert_eq!(
        pixels[0].rgba,
        [
            140, 70, 35, 255, 179, 1, 139, 128, 70, 35, 0, 0, 7, 14, 21, 1
        ]
    );
    let cached = Arc::clone(&pixels[0]);
    // 同尺寸重复绘制不再次处理已调暗的像素，也不重新提交后台任务。
    app.request_markdown_pixels(&path, (2, 2));
    let Some(ImageSlot::Ready {
        pixels, drawing, ..
    }) = app.preview.markdown.images.get(&path)
    else {
        panic!("图片缓存缺失");
    };
    assert!(drawing.is_empty());
    assert_eq!(pixels.len(), 1);
    assert!(Arc::ptr_eq(&pixels[0], &cached));
    assert!(matches!(
        app.preview.markdown.receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    // 原始解码数据保持原样，独立图片标签使用的原图不受预览亮度影响。
    let image::Source::Raster(unchanged) = &picture.source else {
        unreachable!();
    };
    assert_eq!(unchanged, &original);
}

#[test]
fn stale_render_results_cannot_replace_pixels_or_clear_new_requests() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let path = PathBuf::from("changed-brightness.png");
    let current = Arc::new(sample_pixels());
    let md = &mut app.preview.markdown;
    md.pixels_version = 7;
    md.images.insert(
        path.clone(),
        ImageSlot::Ready {
            width: 2,
            height: 2,
            density: 1,
            picture: None,
            pixels: vec![Arc::clone(&current)],
            drawing: vec![(2, 2)],
        },
    );
    let old = Arc::new(Pixels {
        width: 2,
        height: 2,
        rgba: vec![0; 16],
    });
    assert!(
        md.sender
            .send(Done::Drawn(md.images_version, path.clone(), 6, old, None))
            .is_ok()
    );
    assert!(
        md.sender
            .send(Done::Undrawn(
                md.images_version,
                path.clone(),
                6,
                (2, 2),
                ImageFailure::ReadDecode,
                None
            ))
            .is_ok()
    );
    app.poll_markdown();
    let Some(ImageSlot::Ready {
        pixels, drawing, ..
    }) = app.preview.markdown.images.get(&path)
    else {
        panic!("图片缓存缺失");
    };
    assert_eq!(pixels.len(), 1);
    assert!(Arc::ptr_eq(&pixels[0], &current));
    assert_eq!(drawing, &[(2, 2)]);

    let replacement = Arc::new(Pixels {
        width: 2,
        height: 2,
        rgba: vec![255; 16],
    });
    assert!(
        app.preview
            .markdown
            .sender
            .send(Done::Drawn(
                app.preview.markdown.images_version,
                path.clone(),
                7,
                Arc::clone(&replacement),
                None
            ))
            .is_ok()
    );
    app.poll_markdown();
    let Some(ImageSlot::Ready {
        pixels, drawing, ..
    }) = app.preview.markdown.images.get(&path)
    else {
        panic!("图片缓存缺失");
    };
    assert!(drawing.is_empty());
    assert_eq!(pixels.len(), 1);
    assert!(Arc::ptr_eq(&pixels[0], &replacement));
}

#[test]
fn changing_brightness_invalidates_only_rendered_pixels_and_is_idempotent() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let path = PathBuf::from("brightness-sync.png");
    let original = sample_pixels();
    let picture = Arc::new(Picture {
        width: 2,
        height: 2,
        format: "PNG",
        file_size: 16,
        source: image::Source::Raster(original.clone()),
        transparent: true,
        density: 1,
    });
    let pixels = Arc::new(original);
    app.preview.markdown.images.insert(
        path.clone(),
        ImageSlot::Ready {
            width: 2,
            height: 2,
            density: 1,
            picture: Some(Arc::clone(&picture)),
            pixels: vec![Arc::clone(&pixels)],
            drawing: vec![(4, 4)],
        },
    );
    let version = app.preview.markdown.pixels_version;
    let images_version = app.preview.markdown.images_version;
    app.config.markdown_image_brightness = Some(100);
    app.sync_markdown_image_brightness();
    let md = &mut app.preview.markdown;
    assert_eq!(md.image_brightness, 100);
    assert_eq!(md.pixels_version, version + 1);
    assert_eq!(md.images_version, images_version, "亮度不触发布局换代");
    let Some(ImageSlot::Ready {
        width,
        height,
        density,
        picture: kept,
        pixels: rendered,
        drawing,
    }) = md.images.get_mut(&path)
    else {
        panic!("图片缓存缺失");
    };
    assert_eq!((*width, *height, *density), (2, 2, 1));
    assert!(Arc::ptr_eq(kept.as_ref().unwrap(), &picture));
    assert!(rendered.is_empty());
    assert!(drawing.is_empty());
    rendered.push(Arc::clone(&pixels));
    drawing.push((4, 4));
    // 每帧同步同一亮度是 O(1) 的空操作，保留缓存和正在运行的任务。
    app.sync_markdown_image_brightness();
    let md = &app.preview.markdown;
    assert_eq!(md.pixels_version, version + 1);
    let Some(ImageSlot::Ready {
        pixels: rendered,
        drawing,
        ..
    }) = md.images.get(&path)
    else {
        panic!("图片缓存缺失");
    };
    assert!(Arc::ptr_eq(&rendered[0], &pixels));
    assert_eq!(drawing, &[(4, 4)]);
}

#[test]
fn retry_keeps_remote_images_disabled_and_coalesces_pending_requests() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let url = "https://example.invalid/never-requested.png";
    let path = image_path(None, url, true).unwrap();
    app.preview
        .markdown
        .images
        .insert(path.clone(), ImageSlot::Failed);
    app.preview.markdown.urls.insert(path.clone(), url.into());
    app.config.markdown_remote_images = Some(false);
    app.retry_markdown_image(&path);
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Failed)
    ));
    assert!(app.preview.markdown.loaded.is_empty());
    assert!(matches!(
        app.preview.markdown.receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    // A pending load is never replaced by another retry.
    app.config.markdown_remote_images = Some(true);
    app.preview
        .markdown
        .images
        .insert(path.clone(), ImageSlot::Loading);
    app.retry_markdown_image(&path);
    assert!(app.preview.markdown.loaded.is_empty());
    assert!(matches!(
        app.preview.markdown.receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
}

#[test]
fn released_image_read_failure_stops_repeated_background_requests() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let path = std::env::temp_dir().join(format!("winc-missing-reread-{}.png", std::process::id()));
    app.preview.markdown.images.insert(
        path.clone(),
        ImageSlot::Ready {
            width: 2,
            height: 2,
            density: 1,
            picture: None,
            pixels: Vec::new(),
            drawing: Vec::new(),
        },
    );
    app.request_markdown_pixels(&path, (2, 2));
    let done = app
        .preview
        .markdown
        .receiver
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    assert!(app.preview.markdown.sender.send(done).is_ok());
    app.poll_markdown();
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Failed)
    ));
    assert_eq!(app.preview.markdown.loaded, vec![path.clone()]);
    app.request_markdown_pixels(&path, (2, 2));
    assert!(matches!(
        app.preview.markdown.receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
}

#[test]
fn changed_data_sources_are_pruned_and_stale_loads_are_ignored() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let old: ImageUrl = "data:image/png;base64,YQ==".into();
    let current: ImageUrl = "data:image/png;base64,Yg==".into();
    let old_path = image_path(None, &old, false).unwrap();
    let current_path = image_path(None, &current, false).unwrap();
    let file_path = PathBuf::from("unchanged.png");
    let md = &mut app.preview.markdown;
    md.urls.insert(old_path.clone(), old);
    md.urls.insert(current_path.clone(), current);
    md.urls.insert(file_path.clone(), "unchanged.png".into());
    for path in [&old_path, &current_path, &file_path] {
        md.images.insert(path.clone(), ImageSlot::Loading);
    }
    md.image_failures
        .insert(old_path.clone(), ImageFailure::ReadDecode);
    md.parsed = Some(Arc::new(markdown::parse(
        "![current](data:image/png;base64,Yg==)
",
    )));
    md.prune_data_images();
    assert!(!md.urls.contains_key(&old_path));
    assert!(!md.images.contains_key(&old_path));
    assert!(!md.image_failures.contains_key(&old_path));
    assert!(md.urls.contains_key(&current_path));
    assert!(md.urls.contains_key(&file_path));
    assert!(
        md.sender
            .send(Done::Loaded(
                md.images_version,
                old_path.clone(),
                Err(ImageFailure::ReadDecode),
                None,
            ))
            .is_ok()
    );
    app.poll_markdown();
    assert!(!app.preview.markdown.images.contains_key(&old_path));
}

#[test]
fn memory_image_keys_never_fall_back_to_files_or_links() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let url: ImageUrl = "winc-data-image:unregistered".into();
    let path = image_path(None, &url, false).unwrap();
    assert!(app.markdown_image_reader(&path, &url, false)(None).is_err());
    assert!(local_target(Path::new("document.md"), &url).is_none());
    let count = app.editor.documents.len();
    app.open_markdown_picture(&path);
    assert_eq!(app.editor.documents.len(), count);
}
