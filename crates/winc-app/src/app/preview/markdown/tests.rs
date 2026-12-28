//! `markdown` 的测试：等待后台解析、读图和绘制完成的辅助方法，下载的 SVG 徽章绘制文字，以及
//! 专注模式的分段。

use super::*;

impl MarkdownPreview {
    /// 测试用：后台还有没做完的解析、读图或画图。
    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
            || self.images.values().any(|slot| match slot {
                ImageSlot::Loading => true,
                ImageSlot::Ready { drawing, .. } => !drawing.is_empty(),
                ImageSlot::Failed => false,
            })
    }

    /// 测试用：等一个后台结果，最多等 10 秒。
    fn wait(&self) -> Option<Done> {
        self.receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .ok()
    }
}

impl App {
    /// 测试用：等后台正在做的解析、读图和绘制全部完成并收下结果（绘制一帧可能又提出新的
    /// 任务，调用方再次调用）。
    pub(crate) fn wait_for_markdown(&mut self) {
        self.advance_markdown();
        while self.preview.markdown.is_busy() {
            let done = self.preview.markdown.wait().expect("Markdown 预览超时");
            // 放回通道，按正常路径收下。
            let _ = self.preview.markdown.sender.send(done);
            self.poll_markdown();
        }
    }
}

#[test]
fn file_links_stay_local() {
    let doc = Path::new("/repo/docs/README.md");
    assert_eq!(
        local_target(doc, "file:///Applications/Calculator.app"),
        Some(PathBuf::from("/Applications/Calculator.app"))
    );
    assert_eq!(
        local_target(doc, "file://host/a%20b.md#top"),
        Some(PathBuf::from("/a b.md"))
    );
    assert_eq!(
        local_target(doc, "guide.md"),
        Some(PathBuf::from("/repo/docs/guide.md"))
    );
    for url in ["https://a.dev", "smb://host/share", "mailto:a@b.c", ""] {
        assert_eq!(local_target(doc, url), None, "{url}");
    }
}

#[test]
fn downloaded_svg_badges_draw_their_text() {
    // 与 shields.io 徽章相同的结构：深色底上写白字。
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="20"><rect width="90" height="20" fill="#555"/><text x="45" y="14" fill="#fff" font-family="Verdana,DejaVu Sans,sans-serif" font-size="11" text-anchor="middle">Website</text></svg>"##;
    let dir = std::env::temp_dir().join(format!("winc-badge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("badge");
    std::fs::write(&path, svg).unwrap();
    let picture = load_downloaded(&path).unwrap();
    let pixels = picture.render(90, 20);
    // 底色是 #555，有字的地方是接近白色的像素。
    let light = pixels
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 200 && p[3] > 0)
        .count();
    assert!(light > 20, "{light}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn backspace_keeps_the_content_of_fenced_blocks() {
    for (text, at) in [("~~~\n>\n~~~", 4), ("~~~~\n~~~", 5), ("$$x\n$$", 6)] {
        let mut editor = winc_editor::Editor::default();
        editor.new_untitled();
        let mut app = App::for_test(editor, winc_config::Config::default());
        app.run(winc_editor::Command::Insert(text.to_owned()));
        let doc = app.editor.active_mut().unwrap();
        doc.set_language("sample.md");
        assert!(doc.set_preview_mode(PreviewMode::Preview));
        doc.selection = winc_core::Selection::point(at);
        let md = &mut app.preview.markdown;
        md.doc = Some(doc.id);
        md.checked = Some(doc.revision);
        md.parsed = Some(Arc::new(markdown::parse(text)));
        assert!(app.markdown_key(&Key::Named(NamedKey::Backspace), false));
        let rope = app.editor.active().unwrap().text().rope().unwrap();
        assert_eq!(rope, text);
    }
}

#[test]
fn live_leaf_clamps_stale_drag_caret_when_document_shrinks() {
    let mut editor = winc_editor::Editor::default();
    editor.new_untitled();
    let mut app = App::for_test(editor, winc_config::Config::default());
    let initial = "第一段文字\n\n第二段很长的中文内容用于触发越界\n";
    app.run(winc_editor::Command::Insert(initial.to_owned()));
    app.preview.markdown.parsed = Some(std::sync::Arc::new(winc_preview::markdown::parse(initial)));
    app.preview.markdown.checked = Some(app.editor.active().unwrap().revision);
    let before = initial.len();
    app.pointer.drag = crate::app::Drag::MarkdownText;
    app.preview.markdown.live_drag = Some(LiveDrag {
        origin: (0, 0),
        mode: LiveDragMode::Character,
        table: None,
        before: Some(before),
        layout_before: Some(before),
    });

    // 拖动期间文档被大幅缩短，缓存的 `before` 超出当前字节长度。
    app.run(winc_editor::Command::SelectAll);
    app.run(winc_editor::Command::Insert("短".to_owned()));
    let leaf = app.live_leaf().expect("缩短后仍应安全返回叶子块");
    let len = app
        .editor
        .active()
        .unwrap()
        .text()
        .rope()
        .unwrap()
        .len_bytes();
    assert!(leaf.at <= len);
}

fn app_for_parse_delivery(text: &str) -> App {
    let mut editor = winc_editor::Editor::default();
    editor.insert_document(winc_editor::Document::from_text(DocumentId(1), text));
    let mut app = App::for_test(editor, winc_config::Config::default());
    let doc = app.editor.active().unwrap();
    let (id, revision) = (doc.id, doc.revision);
    let md = &mut app.preview.markdown;
    md.reset(Some(id));
    md.parsed = Some(Arc::new(markdown::parse(text).with_blank_lines(text)));
    md.checked = Some(revision);
    md.cost = Some(std::time::Duration::from_secs(1));
    app
}

fn append_blank_for_parse(app: &mut App) {
    let doc = app.editor.active_mut().unwrap();
    doc.selection = winc_core::Selection::point(doc.text().end_pos());
    doc.execute(winc_editor::Command::Insert("\n".into()), 20, 4);
    // 两帧之间的连续输入也观察改动，与 live_key 的累计方式一致。
    app.markdown_drift();
}

#[test]
fn obsolete_parse_delivery_preserves_the_accumulated_drift_and_requests_retry() {
    let text = "| 韩语 | 中文 |\n| --- | --- |\n| 다시보기 | 回放 |\n\n";
    let mut app = app_for_parse_delivery(text);
    app.markdown_drift();
    let before = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    let checked = app.preview.markdown.checked;
    let serial = app.preview.markdown.parse_serial;
    let cost = app.preview.markdown.cost;
    append_blank_for_parse(&mut app);
    let doc = app.editor.active().unwrap();
    let (id, pending) = (doc.id, doc.revision);
    let submitted = doc.text().rope().unwrap().to_string();
    // 用日志的公开能力确认过期，不依赖其内部保存条数。
    let mut changes = 0;
    while app
        .editor
        .active()
        .unwrap()
        .byte_edit_since(pending)
        .is_some()
        || changes == 0
    {
        append_blank_for_parse(&mut app);
        changes += 1;
        assert!(changes < 1024, "改动日志应有固定上限");
    }
    let progress = app.preview.markdown.drift_progress.get();
    let drift = app.markdown_drift();
    assert_eq!(drift.from, text.len(), "Unicode 前缀按字节正确换算");
    app.preview.markdown.pending = Some(pending);
    app.preview
        .markdown
        .sender
        .send(Done::Parsed(
            id,
            pending,
            markdown::parse(&submitted).with_blank_lines(&submitted),
            std::time::Duration::from_millis(1),
            None,
        ))
        .unwrap();
    app.frame.dirty = false;
    app.poll_markdown();
    let md = &app.preview.markdown;
    assert!(md.pending.is_none());
    assert_eq!(md.checked, checked);
    assert!(Arc::ptr_eq(md.parsed.as_ref().unwrap(), &before));
    assert_eq!(md.parse_serial, serial);
    assert_eq!(md.cost, cost);
    assert_eq!(md.drift_progress.get(), progress);
    assert_eq!(app.markdown_drift(), drift);
    assert!(app.frame.dirty, "清除等待后须请求下一帧重试最新解析");
}

#[test]
fn parse_delivery_accepts_current_and_still_mappable_results() {
    for newer in [false, true] {
        let mut app = app_for_parse_delivery("before\n\n");
        append_blank_for_parse(&mut app);
        let doc = app.editor.active().unwrap();
        let (id, pending) = (doc.id, doc.revision);
        let submitted = doc.text().rope().unwrap().to_string();
        if newer {
            append_blank_for_parse(&mut app);
            assert!(
                app.editor
                    .active()
                    .unwrap()
                    .byte_edit_since(pending)
                    .is_some()
            );
        }
        let before = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
        let serial = app.preview.markdown.parse_serial;
        app.preview.markdown.pending = Some(pending);
        app.preview
            .markdown
            .sender
            .send(Done::Parsed(
                id,
                pending,
                markdown::parse(&submitted).with_blank_lines(&submitted),
                std::time::Duration::from_millis(1),
                None,
            ))
            .unwrap();
        app.poll_markdown();
        let md = &app.preview.markdown;
        assert!(md.pending.is_none());
        assert_eq!(md.checked, Some(pending));
        assert!(!Arc::ptr_eq(md.parsed.as_ref().unwrap(), &before));
        assert_eq!(md.parsed.as_ref().unwrap().len, submitted.len());
        assert_eq!(md.parse_serial, serial + 1);
        let drift = app.markdown_drift();
        assert_eq!(drift.delta, if newer { 1 } else { 0 });
        assert_eq!(
            md.drift_progress.get().unwrap().0,
            pending,
            "接受新解析版本后自动切换前缀基准"
        );
    }
}

#[test]
fn strict_break_switch_rejects_the_previous_modes_background_result() {
    let text = "第一行\n第二行\n";
    let mut app = app_for_parse_delivery(text);
    app.editor.active_mut().unwrap().set_language("breaks.md");
    let doc = app.editor.active().unwrap();
    let (id, revision) = (doc.id, doc.revision);
    let before = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    app.config.markdown_strict_breaks = Some(true);
    assert_eq!(
        app.markdown_options().soft_breaks,
        markdown::SoftBreaks::Joined
    );
    // 新旧任务可以对应同一文档版本，换行模式仍必须匹配。
    app.preview.markdown.pending = Some(revision);
    app.preview
        .markdown
        .sender
        .send(Done::Parsed(
            id,
            revision,
            markdown::parse(text),
            std::time::Duration::ZERO,
            None,
        ))
        .unwrap();
    app.poll_markdown();
    let md = &app.preview.markdown;
    assert_eq!(md.pending, Some(revision));
    assert_eq!(md.checked, None);
    assert!(Arc::ptr_eq(md.parsed.as_ref().unwrap(), &before));

    app.preview
        .markdown
        .sender
        .send(Done::Parsed(
            id,
            revision,
            markdown::parse_with(text, markdown::SoftBreaks::Joined),
            std::time::Duration::ZERO,
            None,
        ))
        .unwrap();
    app.poll_markdown();
    let md = &app.preview.markdown;
    assert_eq!(md.pending, None);
    assert_eq!(md.checked, Some(revision));
    assert_eq!(
        md.parsed.as_ref().unwrap().soft_breaks(),
        markdown::SoftBreaks::Joined
    );
}
