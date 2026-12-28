use super::*;
use winc_preview::markdown::{Align, Inline, Item};

fn pixels() -> Pixels {
    Pixels {
        width: 1,
        height: 1,
        rgba: vec![0, 0, 0, 255],
    }
}

#[test]
fn reset_releases_queued_decoded_and_rendered_pixels() {
    let mut md = MarkdownPreview::default();
    let worker = md.sender.clone();
    let picture = Arc::new(Picture {
        width: 1,
        height: 1,
        format: "PNG",
        file_size: 4,
        source: image::Source::Raster(pixels()),
        transparent: false,
        density: 1,
    });
    let drawn = Arc::new(pixels());
    let picture_weak = Arc::downgrade(&picture);
    let drawn_weak = Arc::downgrade(&drawn);
    assert!(
        worker
            .send(Done::Loaded(
                md.images_version,
                "queued.png".into(),
                Ok(picture),
                None
            ))
            .is_ok()
    );
    assert!(
        worker
            .send(Done::Drawn(
                md.images_version,
                "queued.png".into(),
                0,
                drawn,
                None
            ))
            .is_ok()
    );
    assert!(picture_weak.upgrade().is_some());
    assert!(drawn_weak.upgrade().is_some());

    md.reset(Some(DocumentId(2)));

    assert!(picture_weak.upgrade().is_none());
    assert!(drawn_weak.upgrade().is_none());
    assert!(matches!(
        md.receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
}

#[test]
fn reset_isolates_new_preview_from_previous_workers() {
    let mut md = MarkdownPreview::default();
    let old_version = md.images_version;
    let old_worker = md.sender.clone();
    let path = PathBuf::from("same-path.png");

    md.reset(Some(DocumentId(2)));

    assert!(
        old_worker
            .send(Done::Undrawn(
                old_version,
                path.clone(),
                0,
                (10, 20),
                super::super::images::ImageFailure::ReadDecode,
                None
            ))
            .is_err()
    );
    assert!(matches!(
        md.receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    assert!(
        md.sender
            .send(Done::Undrawn(
                md.images_version,
                path.clone(),
                0,
                (30, 40),
                super::super::images::ImageFailure::ReadDecode,
                None
            ))
            .is_ok()
    );
    assert!(matches!(
        md.receiver.try_recv(),
        Ok(Done::Undrawn(version, received, 0, (30, 40), _, None)) if version == md.images_version && received == path
    ));
}

#[test]
fn reset_clears_interactions_from_the_previous_document() {
    let mut md = MarkdownPreview {
        doc: Some(DocumentId(1)),
        selection: Some((2, 8)),
        live_drag: Some(LiveDrag {
            origin: (2, 8),
            mode: LiveDragMode::Word,
            table: None,
            before: Some(2),
            layout_before: Some(2),
        }),
        goal: Some((20.0, 8)),
        line_end: Some((8, 1)),
        synced: Some((DocumentId(1), 3.0, 100.0)),
        menu_source: Some(8),
        menu_picture: Some("old.png".into()),
        code_hover: Some(1),
        clicked: Some(8),
        slide: true,
        last_table: Some((1, 2)),
        refold: true,
        toggled_now: Some("details:old".into()),
        pending_select_all: true,
        ..Default::default()
    };

    md.reset(Some(DocumentId(2)));

    assert_eq!(md.doc, Some(DocumentId(2)));
    assert!(md.selection.is_none());
    assert!(md.live_drag.is_none());
    assert!(md.goal.is_none());
    assert!(md.line_end.is_none());
    assert!(md.synced.is_none());
    assert!(md.menu_source.is_none());
    assert!(md.menu_picture.is_none());
    assert!(md.code_hover.is_none());
    assert!(md.clicked.is_none());
    assert!(!md.slide);
    assert!(md.last_table.is_none());
    assert!(!md.refold);
    assert!(md.toggled_now.is_none());
    assert!(!md.pending_select_all);
}

fn image_inline() -> Inline {
    let parsed = markdown::parse("![image](image.png)");
    let Block::Paragraph(inline) = parsed.blocks.into_iter().next().unwrap() else {
        panic!("expected an image paragraph");
    };
    inline
}

fn nested_table(cell: Inline) -> Block {
    Block::Details {
        open: false,
        summary: Inline::default(),
        blocks: vec![Block::Footnote(
            "1".into(),
            vec![Block::Quote(
                None,
                vec![Block::List(
                    None,
                    vec![Item {
                        task: None,
                        task_source: 0,
                        blocks: vec![Block::Table(
                            vec![Align::None, Align::None],
                            vec![
                                vec![Inline::default(), Inline::default()],
                                vec![Inline::default(), cell],
                            ],
                            true,
                        )],
                        bare: false,
                    }],
                )],
            )],
        )],
    }
}

#[test]
fn image_dependencies_include_nested_tables_and_closed_details() {
    assert!(has_images(&nested_table(image_inline())));
    assert!(!has_images(&nested_table(Inline::default())));
    assert!(has_images(&Block::Details {
        open: false,
        summary: image_inline(),
        blocks: vec![Block::Paragraph(Inline::default())],
    }));
}

#[test]
fn failed_images_remain_dependencies_after_pixel_state_is_released() {
    let parsed = Arc::new(markdown::parse("![image](image.png)"));
    let mut md = MarkdownPreview {
        parsed: Some(Arc::clone(&parsed)),
        ..Default::default()
    };
    md.images.insert("image.png".into(), ImageSlot::Failed);
    assert!(matches!(
        md.images.get(Path::new("image.png")),
        Some(ImageSlot::Failed)
    ));
    assert!(parsed.blocks.iter().any(has_images));

    md.reset(None);

    assert!(md.images.is_empty());
    assert!(parsed.blocks.iter().any(has_images));
}

#[test]
fn a_cached_tab_is_reparsed_when_strict_breaks_changed_while_it_was_hidden() {
    let text = "第一行\n第二行\n";
    let mut doc = winc_editor::Document::from_text(DocumentId(1), text);
    doc.path = Some("cached-breaks.md".into());
    doc.set_language("cached-breaks.md");
    let (id, revision) = (doc.id, doc.revision);
    let mut editor = winc_editor::Editor::default();
    editor.insert_document(doc);
    let mut app = App::for_test(editor, winc_config::Config::default());
    let before = Arc::new(markdown::parse(text));
    let md = &mut app.preview.markdown;
    md.reset(Some(id));
    md.parsed = Some(Arc::clone(&before));
    md.checked = Some(revision);

    app.switch_markdown_document(None);
    assert!(app.preview.markdown_cache.contains(id));
    app.config.markdown_strict_breaks = Some(true);
    assert_eq!(
        app.markdown_options().soft_breaks,
        markdown::SoftBreaks::Joined
    );
    app.switch_markdown_document(Some(id));
    let md = &app.preview.markdown;
    assert!(Arc::ptr_eq(md.parsed.as_ref().unwrap(), &before));
    assert_eq!(md.options.soft_breaks, markdown::SoftBreaks::Lines);
    assert_eq!(md.checked, Some(revision));
    assert_eq!(
        app.markdown_options().soft_breaks,
        markdown::SoftBreaks::Joined
    );
    assert_eq!(app.preview.markdown.checked, None);
    assert_eq!(app.preview.markdown.pending, None);
}
