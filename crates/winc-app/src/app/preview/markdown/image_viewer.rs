//! Markdown 图片的整窗查看：沿用正文的资源和解码路径，在后台准备可见区域的像素。

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use cpui_render::{Capture, Rect, Renderer};
use winc_editor::{DocumentId, panes::PaneId};
use winc_preview::image::{self, Picture, Pixels, Source};
use winc_preview::svg;
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::keyboard::{Key, NamedKey, PhysicalKey};
use winit::window::CursorIcon;

use super::{ImageSlot, images::ImageFailure, is_remote, shown_area};
use crate::app::preview::images::{PictureView, Raster};
use crate::app::{App, Hover, UserEvent};

enum Finished {
    Loaded(Result<Arc<Picture>, ImageFailure>),
    Rendered(Raster),
}

#[derive(Clone, Copy)]
enum Press {
    Backdrop(Option<(f32, f32)>),
    Picture((f32, f32)),
}

#[derive(Default)]
pub(crate) struct ImageViewer {
    pub(crate) view: Option<ViewedImage>,
    /// 已经退出的后台任务也占用这一格，快速开关时不会堆积任务。
    job: Option<mpsc::Receiver<(u64, Finished)>>,
    session: u64,
    /// 退出后仍接收这一轮按下对应的松开。
    press: Option<Press>,
    /// 返回侧键关闭后，它的松开仍由查看器处理。
    back_pressed: bool,
    /// 退出查看后消费同一物理键的连发和松开。
    dismiss_key: Option<PhysicalKey>,
}

pub(crate) struct ViewedImage {
    doc: DocumentId,
    pane: PaneId,
    images_version: u64,
    path: PathBuf,
    size: Option<(u32, u32)>,
    pub(crate) picture: Option<Arc<Picture>>,
    pub(crate) thumbnail: Option<Arc<Pixels>>,
    pub(crate) sharp: Option<Raster>,
    pub(crate) backdrop: Capture,
    viewport: PictureView,
    presented: Option<Rect>,
}

impl ViewedImage {
    fn vector(&self) -> bool {
        self.picture.as_ref().map_or_else(
            || image::is_svg(&self.path),
            |picture| matches!(picture.source, Source::Vector(_)),
        )
    }

    fn fit(&self, area: Rect) -> Option<(f32, f32)> {
        let size = self
            .picture
            .as_ref()
            .map(|p| (p.width, p.height))
            .or(self.size)?;
        PictureView::fit(size, self.vector(), area)
    }

    /// 图片的显示位置，可能超出窗口。
    pub(crate) fn rect(&self, area: Rect) -> Option<Rect> {
        Some(self.viewport.place(self.fit(area)?, area))
    }

    fn contains(&self, area: Rect, (x, y): (f32, f32)) -> bool {
        self.rect(area).is_some_and(|rect| rect.contains(x, y))
    }

    fn pannable(&self, area: Rect) -> bool {
        self.fit(area)
            .is_some_and(|fit| self.viewport.pannable(fit, area))
    }

    fn damage(&self, area: Rect) -> Rect {
        // 绘制时位置和大小分别对齐到物理像素。
        self.rect(area)
            .map_or(Rect::default(), |r| r.inset(-1.0, -1.0).intersect(area))
    }
}

impl App {
    pub(crate) fn markdown_image_viewer_open(&self) -> bool {
        self.preview.markdown_image_viewer.view.is_some()
    }

    pub(in crate::app) fn show_markdown_image_viewer(&mut self, path: &Path) {
        let Some(doc) = self.editor.active().filter(|_| shown_area(self).is_some()) else {
            return;
        };
        let md = &self.preview.markdown;
        if self.config.markdown_remote_images == Some(false)
            && md.urls.get(path).is_some_and(|url| is_remote(url))
        {
            return;
        }
        let (size, picture, thumbnail) = match md.images.get(path) {
            Some(ImageSlot::Ready {
                width,
                height,
                picture,
                pixels,
                ..
            }) => (
                Some((*width, *height)),
                picture.clone(),
                pixels
                    .iter()
                    .max_by_key(|p| u64::from(p.width) * u64::from(p.height))
                    .cloned(),
            ),
            Some(ImageSlot::Loading) => (None, None, None),
            _ => return,
        };

        let viewer = &mut self.preview.markdown_image_viewer;
        viewer.session = viewer.session.wrapping_add(1);
        viewer.view = Some(ViewedImage {
            doc: doc.id,
            pane: self.editor.panes.focused,
            images_version: md.images_version,
            path: path.to_path_buf(),
            size,
            picture,
            thumbnail,
            sharp: None,
            backdrop: Capture::default(),
            viewport: PictureView::default(),
            presented: None,
        });
        self.pointer.last_click = None;
        self.cancel_chord();
        self.input.taps = Default::default();
        self.update_ime_area();
        self.set_hover(Hover::None);
        self.advance_markdown_image_viewer();
        self.request_redraw();
        #[cfg(windows)]
        self.sync_window_input();
    }

    pub(in crate::app) fn close_markdown_image_viewer(&mut self) {
        if self.preview.markdown_image_viewer.view.take().is_some() {
            self.cancel_chord();
            self.input.taps = Default::default();
            self.request_redraw();
            self.update_cursor_icon();
            #[cfg(windows)]
            self.sync_window_input();
        }
    }

    pub(in crate::app) fn validate_markdown_image_viewer(&mut self) {
        if let Some(view) = &self.preview.markdown_image_viewer.view
            && (view.pane != self.editor.panes.focused
                || self.editor.active().is_none_or(|doc| doc.id != view.doc)
                || shown_area(self).is_none()
                || view.images_version != self.preview.markdown.images_version
                || !self.preview.markdown.images.contains_key(&view.path)
                || self.settings.open
                || self.modal_open()
                || self.overlays.picker.open
                || self.overlays.form_dialog.is_some())
        {
            self.close_markdown_image_viewer();
        }
    }

    /// 复用正文已完成的解码，或等它正在读取、绘制的图片。只剩缩略图时按同一路径补齐原图。
    pub(in crate::app) fn advance_markdown_image_viewer(&mut self) {
        self.validate_markdown_image_viewer();
        self.poll_markdown_image_viewer();
        let viewer = &mut self.preview.markdown_image_viewer;
        let Some(view) = viewer.view.as_mut().filter(|view| view.picture.is_none()) else {
            return;
        };
        match self.preview.markdown.images.get(&view.path) {
            Some(ImageSlot::Ready {
                picture: Some(picture),
                ..
            }) => {
                view.picture = Some(Arc::clone(picture));
                self.request_redraw();
            }
            Some(ImageSlot::Ready { drawing, .. })
                if drawing.is_empty() && viewer.job.is_none() =>
            {
                let path = view.path.clone();
                let url = self
                    .preview
                    .markdown
                    .urls
                    .get(&path)
                    .map_or("", |url| url.as_str());
                let remote = is_remote(url);
                let read = self.markdown_image_reader(&path, url, false);
                self.submit_markdown_image_viewer(remote, move || {
                    Finished::Loaded(read(None).map(Arc::new))
                });
            }
            Some(ImageSlot::Failed) => {
                let path = view.path.clone();
                self.close_markdown_image_viewer();
                self.show_markdown_image_failure(&path);
            }
            _ => {}
        }
    }

    fn poll_markdown_image_viewer(&mut self) {
        let viewer = &mut self.preview.markdown_image_viewer;
        let Some(job) = &viewer.job else {
            return;
        };
        let (session, finished) = match job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                viewer.job = None;
                return;
            }
        };
        viewer.job = None;
        self.accept_markdown_image_viewer_result(session, finished);
    }

    fn accept_markdown_image_viewer_result(&mut self, session: u64, finished: Finished) {
        let viewer = &mut self.preview.markdown_image_viewer;
        let Some(view) = viewer.view.as_mut() else {
            return;
        };
        if session == viewer.session {
            match finished {
                Finished::Loaded(Ok(picture)) => view.picture = Some(picture),
                Finished::Loaded(Err(reason)) => {
                    self.close_markdown_image_viewer();
                    self.flash(reason.message());
                }
                Finished::Rendered(raster) => view.sharp = Some(raster),
            }
        }
        // 上一会话的任务完成后，也让现有查看器提交最新尺寸。
        self.request_redraw();
    }

    fn submit_markdown_image_viewer(
        &mut self,
        waits_for_network: bool,
        work: impl FnOnce() -> Finished + Send + 'static,
    ) {
        let viewer = &mut self.preview.markdown_image_viewer;
        debug_assert!(viewer.job.is_none());
        let (sender, receiver) = mpsc::channel();
        viewer.job = Some(receiver);
        let session = viewer.session;
        let proxy = self.link.proxy.clone();
        let run = move || {
            if sender.send((session, work())).is_ok()
                && let Some(proxy) = proxy
            {
                let _ = proxy.send_event(UserEvent::ImageReady);
            }
        };
        if waits_for_network {
            winc_editor::background::spawn_blocking(run);
        } else {
            winc_editor::background::spawn(run);
        }
    }

    /// 帧上只取现有像素。后台有空时再按最新的可见区域生成清晰像素。
    pub(crate) fn render_markdown_image_viewer(&mut self, size: (u32, u32), region: [u32; 4]) {
        let viewer = &self.preview.markdown_image_viewer;
        if viewer.job.is_some() {
            return;
        }
        if let Some(picture) = viewer.view.as_ref().and_then(|view| view.picture.clone()) {
            self.submit_markdown_image_viewer(false, move || {
                Finished::Rendered(Raster::render(&picture, size, region))
            });
        }
    }

    /// 有已经呈现的底图时只恢复前后两次显示范围，渲染器负责合并这两个区域。
    pub(in crate::app) fn declare_markdown_image_viewer_frame(
        &self,
        renderer: &mut Renderer,
    ) -> bool {
        let Some(view) = &self.preview.markdown_image_viewer.view else {
            return false;
        };
        let (w, h) = renderer.logical_size();
        let area = Rect::new(0.0, 0.0, w, h);
        if !view.backdrop.covers(area, renderer.scale()) {
            return false;
        }
        renderer.cover_next_frame(area);
        if let Some(previous) = view.presented {
            renderer.damage_next_frame(previous);
            let current = view.damage(area);
            if current != previous {
                renderer.damage_next_frame(current);
            }
        }
        true
    }

    pub(in crate::app) fn finish_markdown_image_viewer_frame(
        &mut self,
        renderer: &Renderer,
        drawn: bool,
    ) {
        if let Some(view) = self.preview.markdown_image_viewer.view.as_mut() {
            let (w, h) = renderer.logical_size();
            view.presented = drawn.then(|| view.damage(Rect::new(0.0, 0.0, w, h)));
        }
    }

    pub(in crate::app) fn press_markdown_image_viewer(&mut self, button: MouseButton) -> bool {
        let viewer = &mut self.preview.markdown_image_viewer;
        let open = viewer.view.is_some();
        if button == MouseButton::Back {
            viewer.back_pressed = open;
            if open {
                self.close_markdown_image_viewer();
            }
            return open;
        }
        if button == MouseButton::Left {
            let (area, at) = (self.layout.window, self.pointer.mouse);
            viewer.press = viewer.view.as_ref().map(|view| {
                if view.contains(area, at) {
                    Press::Picture(at)
                } else {
                    Press::Backdrop(Some(at))
                }
            });
        }
        if open {
            self.update_cursor_icon();
        }
        open
    }

    pub(in crate::app) fn release_markdown_image_viewer(&mut self, button: MouseButton) -> bool {
        let viewer = &mut self.preview.markdown_image_viewer;
        let open = viewer.view.is_some();
        if button == MouseButton::Back {
            return std::mem::take(&mut viewer.back_pressed) || open;
        }
        if button != MouseButton::Left {
            return open;
        }
        let press = viewer.press.take();
        let (x, y) = self.pointer.mouse;
        let area = self.layout.window;
        if let Some(Press::Backdrop(Some((ox, oy)))) = press
            && area.contains(x, y)
            && viewer
                .view
                .as_ref()
                .is_some_and(|view| !view.contains(area, (x, y)))
            && (x - ox).abs().max((y - oy).abs()) < self.repeat_slop()
        {
            self.close_markdown_image_viewer();
        } else if open {
            self.update_cursor_icon();
        }
        open || press.is_some()
    }

    pub(in crate::app) fn move_markdown_image_viewer(&mut self, x: f32, y: f32) {
        let slop = self.repeat_slop();
        let viewer = &mut self.preview.markdown_image_viewer;
        let area = self.layout.window;
        if let (Some(view), Some(press)) = (&mut viewer.view, &mut viewer.press) {
            match press {
                Press::Backdrop(at) => {
                    if at.is_some_and(|(ox, oy)| (x - ox).abs().max((y - oy).abs()) >= slop) {
                        *at = None;
                    }
                }
                Press::Picture(at) => {
                    let delta = (x - at.0, y - at.1);
                    *at = (x, y);
                    if let Some(fit) = view.fit(area)
                        && view.viewport.pannable(fit, area)
                    {
                        let before = view.viewport.place(fit, area);
                        view.viewport.scroll_by(delta, fit, area);
                        if view.viewport.place(fit, area) != before {
                            self.request_redraw();
                        }
                    }
                }
            }
        }
        self.update_cursor_icon();
    }

    pub(in crate::app) fn cancel_markdown_image_viewer_press(&mut self) {
        let viewer = &mut self.preview.markdown_image_viewer;
        viewer.press = None;
        viewer.back_pressed = false;
    }

    pub(in crate::app) fn markdown_image_viewer_cursor(&self) -> Option<CursorIcon> {
        let viewer = &self.preview.markdown_image_viewer;
        let view = viewer.view.as_ref()?;
        let area = self.layout.window;
        Some(if !view.pannable(area) {
            CursorIcon::Default
        } else if matches!(viewer.press, Some(Press::Picture(_))) {
            CursorIcon::Grabbing
        } else if view.contains(area, self.pointer.mouse) {
            CursorIcon::Grab
        } else {
            CursorIcon::Default
        })
    }

    pub(in crate::app) fn markdown_image_viewer_key(
        &mut self,
        key: &Key,
        physical: PhysicalKey,
        state: ElementState,
        repeat: bool,
        shortcut: impl FnOnce(&mut Self),
    ) -> bool {
        let viewer = &mut self.preview.markdown_image_viewer;
        if viewer.dismiss_key == Some(physical) {
            match state {
                ElementState::Released => {
                    viewer.dismiss_key = None;
                    return true;
                }
                ElementState::Pressed if repeat => return true,
                ElementState::Pressed => viewer.dismiss_key = None,
            }
        }
        if viewer.view.is_none() {
            return false;
        }
        let pressed = state == ElementState::Pressed;
        if pressed && *key == Key::Named(NamedKey::Escape) {
            self.close_markdown_image_viewer();
        } else {
            shortcut(self);
        }
        if pressed && !self.markdown_image_viewer_open() {
            self.preview.markdown_image_viewer.dismiss_key = Some(physical);
        }
        true
    }

    pub(in crate::app) fn markdown_image_viewer_wheel(&mut self, delta: MouseScrollDelta) -> bool {
        if !self.markdown_image_viewer_open() {
            return false;
        }
        let factor = match delta {
            MouseScrollDelta::LineDelta(x, y) if y.abs() > x.abs() => {
                1.25_f32.powf(y.clamp(-8.0, 8.0))
            }
            MouseScrollDelta::PixelDelta(p) if p.y.abs() > p.x.abs() => {
                let scale = self.frame.renderer.as_ref().map_or(1.0, |r| r.scale());
                (0.005 * (p.y as f32 / scale)).clamp(-2.0, 2.0).exp()
            }
            _ => return true,
        };
        self.zoom_markdown_image_viewer(factor)
    }

    pub(in crate::app) fn zoom_markdown_image_viewer(&mut self, factor: f32) -> bool {
        let Some(view) = &mut self.preview.markdown_image_viewer.view else {
            return false;
        };
        let area = self.layout.window;
        if factor.is_finite()
            && factor > 0.0
            && let Some(fit) = view.fit(area)
        {
            let (x, y) = self.pointer.mouse;
            let anchor = if view.contains(area, (x, y)) {
                (x, y)
            } else {
                (area.x + area.w / 2.0, area.y + area.h / 2.0)
            };
            let scale = self.frame.renderer.as_ref().map_or(1.0, |r| r.scale());
            let limit = if view.vector() {
                svg::MAX_EDGE as f32 / scale
            } else {
                f32::INFINITY
            };
            if view.viewport.scale_by(factor, anchor, (fit, area), limit) {
                self.request_redraw();
                self.update_cursor_icon();
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
