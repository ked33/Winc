//! Markdown 预览中的图片：后台读取与解码、按显示大小绘制，以及释放屏幕之外的图片数据。

use super::diagnostics::images::{Kind, Sample, Stage, Ticket};
use super::*;

/// 给用户看的图片失败类型；避免把地址、文件路径或下载器输出带进提示。
#[derive(Clone, Copy)]
pub(in crate::app) enum ImageFailure {
    /// 无法下载远程图片。
    Download,
    /// 无法读取或解码图片内容。
    ReadDecode,
    /// Windows 系统解码器无法打开图片或读取像素。
    WindowsDecode,
}

impl ImageFailure {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::Download => t!("preview-markdown-image-download-failed"),
            Self::ReadDecode => t!("preview-markdown-image-read-failed"),
            Self::WindowsDecode => t!("preview-image-windows-decode-failed"),
        }
    }
}

impl MarkdownPreview {
    /// 新解析结果接受后释放已删除/改写的 data 来源，避免连续编辑大图片累积旧的编码文本。
    pub(super) fn prune_data_images(&mut self) {
        if !self.urls.values().any(|url| url.data().is_some()) {
            return;
        }
        let mut used = HashSet::new();
        if let Some(parsed) = &self.parsed {
            parsed.visit_image_urls(|url| {
                if url.data().is_some() {
                    used.insert(url.as_str().to_owned());
                }
            });
        }
        let stale: Vec<_> = self
            .urls
            .iter()
            .filter(|(_, url)| url.data().is_some() && !used.contains(url.as_str()))
            .map(|(path, _)| path.clone())
            .collect();
        for path in stale {
            self.urls.remove(&path);
            self.images.remove(&path);
            self.image_failures.remove(&path);
        }
    }
}

impl App {
    /// 图片菜单是否针对失败的图片。
    pub(in crate::app) fn markdown_menu_image_failed(&self) -> bool {
        self.preview
            .markdown
            .menu_picture
            .as_ref()
            .is_some_and(|path| {
                matches!(
                    self.preview.markdown.images.get(path),
                    Some(ImageSlot::Failed)
                )
            })
    }

    /// 显示单张图片失败的简短原因，仅由显式操作触发。
    pub(in crate::app) fn show_markdown_image_failure(&mut self, path: &Path) {
        let reason = self
            .preview
            .markdown
            .image_failures
            .get(path)
            .copied()
            .unwrap_or(ImageFailure::ReadDecode);
        self.flash(reason.message());
    }

    /// 重试单张失败图片，保留解析、其它图片及阅读位置。
    pub(in crate::app) fn retry_markdown_image(&mut self, path: &Path) {
        let md = &mut self.preview.markdown;
        if !matches!(md.images.get(path), Some(ImageSlot::Failed)) {
            return;
        }
        let Some(url) = md.urls.get(path).cloned() else {
            return;
        };
        if is_remote(&url) && self.config.markdown_remote_images == Some(false) {
            return;
        }
        md.images.remove(path);
        md.image_failures.remove(path);
        md.loaded.push(path.to_path_buf());
        self.start_markdown_image(path, &url, true);
        self.request_redraw();
    }

    /// 亮度只影响缓存像素；保留图片尺寸与排版，不改变文档位置。
    pub(crate) fn sync_markdown_image_brightness(&mut self) {
        let brightness = self.config.markdown_image_brightness();
        let md = &mut self.preview.markdown;
        if md.image_brightness == brightness {
            return;
        }
        md.image_brightness = brightness;
        md.pixels_version = md.pixels_version.wrapping_add(1);
        for slot in md.images.values_mut() {
            if let ImageSlot::Ready {
                pixels, drawing, ..
            } = slot
            {
                pixels.clear();
                drawing.clear();
            }
        }
    }

    /// 复制 Markdown 图片；data 图片保留压缩来源并在后台取原尺寸像素。
    pub(in crate::app) fn copy_markdown_picture(&mut self, path: PathBuf) {
        if self.preview.markdown.embedded_image(&path).is_some() {
            self.copy_markdown_image(path);
            return;
        }
        if let Some(source) = self
            .preview
            .markdown
            .urls
            .get(&path)
            .and_then(ImageUrl::data)
            .cloned()
        {
            self.copy_memory_picture(source);
        } else if !targets::is_memory_path(&path) {
            self.copy_image_file(path);
        }
    }

    /// 请求图片 `path`（文件中写的地址为 `url`）：尚未读取时交给后台读取，网址的图片先下载。
    pub(crate) fn request_markdown_image(&mut self, path: &Path, url: &ImageUrl) {
        self.start_markdown_image(path, url, false);
    }

    /// 首次加载或由用户重试；重试时只刷新此网络图片的磁盘缓存。
    fn start_markdown_image(&mut self, path: &Path, url: &ImageUrl, retry: bool) {
        if self.preview.markdown.images.contains_key(path) {
            return;
        }
        let md = &mut self.preview.markdown;
        md.images.insert(path.to_path_buf(), ImageSlot::Loading);
        md.urls.insert(path.to_path_buf(), url.clone());
        let ticket = md
            .image_diagnostics
            .as_mut()
            .map(|diagnostics| diagnostics.request(Kind::Load, md.images_version));
        let version = md.images_version;
        let (sender, proxy, path) = (
            md.sender.clone(),
            self.link.proxy.clone(),
            path.to_path_buf(),
        );
        let read = self.markdown_image_reader(&path, url, retry);
        let load = move || {
            let mut sample = ticket.and_then(Ticket::start);
            let result = read(sample.as_deref_mut()).map(Arc::new);
            if let Some(sample) = &mut sample {
                sample.finish_worker();
            }
            if sender
                .send(Done::Loaded(version, path, result, sample))
                .is_ok()
                && let Some(proxy) = proxy
            {
                let _ = proxy.send_event(UserEvent::ImageReady);
            }
        };
        // 网络图片由 `curl` 下载，最长等待 `REMOTE_TIMEOUT`；
        // 在单独的线程上等待，不占用共用的线程池。
        if is_remote(url) {
            winc_editor::background::spawn_blocking(load);
        } else {
            winc_editor::background::spawn(load);
        }
    }

    /// 返回在后台线程上读取并解码图片 `path`（文件中写的地址为 `url`）的函数：文档内嵌的图片
    /// 取内嵌的数据，网址的图片先下载，其余从磁盘读取。
    pub(in crate::app) fn markdown_image_reader(
        &self,
        path: &Path,
        url: &str,
        retry: bool,
    ) -> impl FnOnce(Option<&mut Sample>) -> Result<Picture, ImageFailure> + Send + 'static + use<>
    {
        let path = path.to_path_buf();
        let remote = is_remote(url).then(|| url.to_owned());
        let embedded = self.preview.markdown.embedded_image(&path).cloned();
        let memory = self
            .preview
            .markdown
            .urls
            .get(&path)
            .and_then(ImageUrl::data)
            .cloned();
        let root = self
            .plugin_doc_root()
            .filter(|_| remote.is_none() && memory.is_none());
        move |mut sample: Option<&mut Sample>| {
            if let Some(root) = &root {
                return crate::app::plugins::read_doc_image(root, &path)
                    .map_err(|_| ImageFailure::ReadDecode);
            }
            if let Some(url) = remote.as_ref().filter(|_| embedded.is_none()) {
                if retry && image_path(None, url, true).as_ref() == Some(&path) {
                    // 只删除按当前网址算出的专用缓存，磁盘操作始终在后台进行。
                    let _ = winc_backend::fs::remove_file(&path);
                }
                let started = sample.as_deref().and_then(Sample::clock);
                let result = match sample.as_deref_mut() {
                    Some(sample) => targets::download_profiled(url, &path, Some(sample)),
                    None => download(url, &path),
                };
                if let Some(sample) = sample.as_deref_mut() {
                    sample.finish_stage(Stage::Download, started);
                }
                result.map_err(|_| ImageFailure::Download)?;
            }
            let started = sample.as_deref().and_then(Sample::clock);
            let result = if let Some(source) = memory {
                super::super::images::load_memory_picture(&source)
            } else if targets::is_memory_path(&path) {
                // 资源标识不是文件路径：缺少内存来源时绝不回退磁盘访问。
                return Err(ImageFailure::ReadDecode);
            } else {
                match (&remote, embedded) {
                    (_, Some(bytes)) if image::is_svg(&path) => std::str::from_utf8(&bytes)
                        .map_err(|e| e.to_string())
                        .and_then(|text| svg::load(text, None, Some(system_glyphs())))
                        .map_err(Into::into),
                    (_, Some(bytes)) => image::load_bytes(&bytes),
                    (Some(_), None) => load_downloaded(&path),
                    (None, None) if image::is_svg(&path) => winc_backend::fs::read_to_string(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|text| svg::load(&text, path.parent(), Some(system_glyphs())))
                        .map_err(Into::into),
                    (None, None) => image::load(&path),
                }
            };
            if let Some(sample) = sample {
                sample.finish_stage(Stage::ReadDecode, started);
            }
            result.map_err(|error| match error {
                image::ImageLoadError::WindowsDecode => ImageFailure::WindowsDecode,
                image::ImageLoadError::Other(_) => ImageFailure::ReadDecode,
            })
        }
    }

    /// 请求把图片 `path` 按 `size`（物理像素）绘制：已有该尺寸的像素时不提交。
    ///
    /// 每张图同一时刻只在后台绘制一个尺寸：拖动改变窗口大小时每帧尺寸都不同，正在绘制时不提交，
    /// 当前尺寸完成后界面重绘，届时仍缺的尺寸再提交。解码后的图片已经释放时
    /// （见 [`Self::release_markdown_images`]）先重新读取。
    pub(crate) fn request_markdown_pixels(&mut self, path: &Path, size: (u32, u32)) {
        let Some(ImageSlot::Ready {
            picture,
            pixels,
            drawing,
            ..
        }) = self.preview.markdown.images.get_mut(path)
        else {
            return;
        };
        if pixels.iter().any(|p| (p.width, p.height) == size) || !drawing.is_empty() {
            return;
        }
        drawing.push(size);
        let picture = picture.clone();
        let md = &mut self.preview.markdown;
        let ticket = md
            .image_diagnostics
            .as_mut()
            .map(|diagnostics| diagnostics.request(Kind::Draw, md.images_version));
        let image_version = md.images_version;
        let url = self.preview.markdown.urls.get(path).cloned();
        let reread = picture.is_none().then(|| {
            let url = url.as_deref().unwrap_or_default();
            (is_remote(url), self.markdown_image_reader(path, url, false))
        });
        let (sender, proxy, path) = (
            self.preview.markdown.sender.clone(),
            self.link.proxy.clone(),
            path.to_path_buf(),
        );
        let remote = reread.as_ref().is_some_and(|(remote, _)| *remote);
        let brightness = self.preview.markdown.image_brightness;
        let version = self.preview.markdown.pixels_version;
        let draw = move || {
            let mut sample = ticket.and_then(Ticket::start);
            let picture = match (picture, reread) {
                (Some(picture), _) => Ok(picture),
                (None, Some((_, read))) => read(sample.as_deref_mut()).map(Arc::new),
                (None, None) => Err(ImageFailure::ReadDecode),
            };
            let done = match picture {
                Ok(picture) => {
                    let started = sample.as_deref().and_then(Sample::clock);
                    let mut pixels = picture.render(size.0, size.1);
                    adjust_brightness(&mut pixels, brightness);
                    let pixels = Arc::new(pixels);
                    if let Some(sample) = &mut sample {
                        sample.finish_stage(Stage::Render, started);
                        sample.finish_worker();
                    }
                    Done::Drawn(image_version, path, version, pixels, sample)
                }
                Err(reason) => {
                    if let Some(sample) = &mut sample {
                        sample.finish_worker();
                    }
                    Done::Undrawn(image_version, path, version, size, reason, sample)
                }
            };
            // 拆分窗格时图片就绪事件总会重绘。读取失败时不发出，结果留到下一次重绘时处理。
            let drawn = matches!(done, Done::Drawn(..));
            if sender.send(done).is_ok()
                && drawn
                && let Some(proxy) = proxy
            {
                let _ = proxy.send_event(UserEvent::ImageReady);
            }
        };
        // 重新读取网址的图片可能要再次下载，与首次读取相同，在单独的线程上等待。
        if remote {
            winc_editor::background::spawn_blocking(draw);
        } else {
            winc_editor::background::spawn(draw);
        }
    }

    /// 释放这一帧没有用到的图片数据：`shown` 是这一帧绘制范围内的图片，`wanted` 是其中还缺
    /// 显示大小的像素、已请求绘制的图片。
    pub(crate) fn release_markdown_images(&mut self, shown: &[PathBuf], wanted: &[PathBuf]) {
        self.preview.markdown.release_images(shown, wanted);
    }
}

/// 后台原地调整显示像素的 RGB，保留透明度；每个尺寸只处理一次，不增加像素副本。
fn adjust_brightness(pixels: &mut Pixels, percent: u8) {
    let percent = percent.min(100);
    if percent == 100 {
        return;
    }
    let levels: [u8; 256] =
        std::array::from_fn(|value| ((value as u16 * u16::from(percent) + 50) / 100) as u8);
    for pixel in pixels.rgba.as_chunks_mut::<4>().0 {
        pixel[0] = levels[pixel[0] as usize];
        pixel[1] = levels[pixel[1] as usize];
        pixel[2] = levels[pixel[2] as usize];
    }
}

#[cfg(test)]
mod tests;
