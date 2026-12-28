//! 把单个远程或 data 图片引用保存到文档旁的 images；文件成功写入后才改写原文。

use std::ops::Range;

use winc_editor::{Command, Document, paste};
use winc_preview::markdown::localize::replace_image_url;

use super::*;
use crate::app::NoticeKind;

/// 右键时的图片位置与来源；后台期间不能重新取当前菜单或当前选区。
#[derive(Clone)]
pub(super) struct Target {
    id: DocumentId,
    path: PathBuf,
    revision: u64,
    at: usize,
    url: ImageUrl,
    cache: PathBuf,
    format: Option<&'static str>,
    dark: bool,
}

impl Target {
    fn matches(&self, doc: &Document) -> bool {
        doc.id == self.id
            && doc.path.as_ref() == Some(&self.path)
            && doc.revision == self.revision
            && doc.edits_text()
            && doc.edit_blocked(&Command::Paste(String::new())).is_none()
    }
}

struct Saved {
    path: PathBuf,
    edit: Option<(Range<usize>, String)>,
}

impl App {
    /// 只在右键时确认语法与原文位置；菜单绘制时不反复解析长 data URI。
    pub(super) fn prepare_localize_image(&mut self, x: f32, y: f32) {
        self.preview.markdown.menu_localize = None;
        let md = &self.preview.markdown;
        let Some(cache) = &md.menu_picture else {
            return;
        };
        let Some(url) = md.urls.get(cache) else {
            return;
        };
        if url.data().is_none() && !is_remote(url) {
            return;
        }
        let Some(ImageSlot::Ready { picture, .. }) = md.images.get(cache) else {
            return;
        };
        let Some(doc) = self.editor.active() else {
            return;
        };
        if doc.preview_kind() != Some(PreviewKind::Markdown)
            || !doc.edits_text()
            || doc.edit_blocked(&Command::Paste(String::new())).is_some()
            || md.checked != Some(doc.revision)
            || md
                .layout
                .as_ref()
                .is_none_or(|laid| laid.source != md.parse_serial)
        {
            return;
        }
        let Some(path) = doc.path.clone() else { return };
        let Some(at) = self
            .hits
            .markdown_picture_sources
            .iter()
            .rev()
            .find_map(|(rect, at)| rect.contains(x, y).then_some(*at))
        else {
            return;
        };
        let Some(rope) = doc.text().rope() else {
            return;
        };
        let dark = self.palette.dark;
        if replace_image_url(&rope.to_string(), at, url, "./images/image.png", dark).is_none() {
            return;
        }
        self.preview.markdown.menu_localize = Some(Target {
            id: doc.id,
            path,
            revision: doc.revision,
            at,
            url: url.clone(),
            cache: cache.clone(),
            format: picture.as_ref().map(|picture| picture.format),
            dark,
        });
    }

    /// 普通本地图片隐藏菜单；无法安全编辑或仍在后台处理时禁用。
    pub(in crate::app) fn markdown_localize_image_available(&self) -> Option<bool> {
        let md = &self.preview.markdown;
        let url = md.urls.get(md.menu_picture.as_ref()?)?;
        if url.data().is_none() && !is_remote(url) {
            return None;
        }
        Some(
            !self.file_work_pending()
                && md.menu_localize.as_ref().is_some_and(|target| {
                    self.editor.active().is_some_and(|doc| target.matches(doc))
                }),
        )
    }

    /// 使用粘贴图片的命名和防覆盖写入流程，保留原格式，下载和写入均在后台完成。
    pub(in crate::app) fn localize_markdown_image(&mut self) {
        if self.markdown_localize_image_available() != Some(true) {
            return;
        }
        let Some(target) = self.preview.markdown.menu_localize.take() else {
            return;
        };
        let Some(rope) = self
            .editor
            .active()
            .and_then(|doc| doc.text().rope())
            .cloned()
        else {
            return;
        };
        let name = paste::image_name(
            &target.path,
            self.config.markdown_image_name.as_deref(),
            crate::app::editor::paste::local_stamp,
        );
        let work = target.clone();
        self.file_work_in_background(
            Some(Vec::new()),
            move || {
                let (bytes, format) = original_image(&work)?;
                let (path, url) = paste::save_markdown_image(&work.path, &name, format, &bytes)
                    .map_err(|error| error.to_string())?;
                let edit =
                    replace_image_url(&rope.to_string(), work.at, &work.url, &url, work.dark);
                Ok::<_, String>(Saved { path, edit })
            },
            move |app, result| match result {
                Ok(saved) => app.finish_localize_image(target, saved),
                Err(error) => app.notify(
                    NoticeKind::Error,
                    t!("preview-markdown-image-localize-failed", error = error),
                ),
            },
        );
    }

    fn finish_localize_image(&mut self, target: Target, saved: Saved) {
        let mut created = vec![saved.path.clone()];
        if let Some(folder) = saved.path.parent() {
            created.push(folder.to_path_buf());
        }
        self.files_created(created);
        let Some((range, text)) = saved
            .edit
            .filter(|_| self.editor.active().is_some_and(|doc| target.matches(doc)))
        else {
            self.notify(
                NoticeKind::Warning,
                t!("preview-markdown-image-localize-stale"),
            );
            return;
        };
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let Some(rope) = doc.text().rope() else {
            return;
        };
        if range.end > rope.len_bytes() {
            return;
        }
        let (a, b) = (rope.byte_to_char(range.start), rope.byte_to_char(range.end));
        let (selections, primary) = doc.selections();
        let delta = text.chars().count() as isize - (b - a) as isize;
        let keep = |pos: usize| match pos {
            pos if pos <= a => pos,
            pos if pos >= b => pos.saturating_add_signed(delta),
            _ => a,
        };
        let editing = self.preview.markdown.editing == Some(doc.id);
        doc.collapse_selections();
        doc.selection = winc_core::Selection::new(a, b);
        self.preview.markdown.slide = true;
        self.run(Command::Paste(text));
        if let Some(doc) = self.editor.active_mut() {
            doc.set_selections(
                selections
                    .into_iter()
                    .map(|selection| {
                        winc_core::Selection::new(keep(selection.anchor), keep(selection.head))
                    })
                    .collect(),
                primary,
            );
        }
        if !editing
            && let (Some(source), Some(doc)) = (self.live_caret_source(), self.editor.active())
        {
            self.preview.markdown.followed = Some((doc.id, source, doc.revision));
        }
        self.flash(t!("preview-markdown-image-localized"));
    }
}

/// 读取原始压缩数据，避免从缩小或调暗后的预览像素重新编码。
fn original_image(target: &Target) -> Result<(Arc<[u8]>, &'static str), String> {
    if let Some(source) = target.url.data() {
        let bytes = source.bytes()?;
        let format = match target.format {
            Some(format) => format,
            None => super::super::images::load_memory_picture(source)?.format,
        };
        return Ok((bytes, format));
    }
    download(&target.url, &target.cache)?;
    let metadata = winc_backend::fs::metadata(&target.cache).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len > 20_000_000 {
        return Err(t!("preview-image-too-large").to_owned());
    }
    let format = match target.format {
        Some(format) => format,
        None => load_downloaded(&target.cache)?.format,
    };
    let bytes = winc_backend::fs::read(&target.cache).map_err(|error| error.to_string())?;
    Ok((bytes.into(), format))
}
