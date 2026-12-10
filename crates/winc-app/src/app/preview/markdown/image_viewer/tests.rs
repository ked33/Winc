//! 离屏测试按正常投递路径收下查看器的解码和光栅化结果。

use super::*;
use std::time::Duration;

impl App {
    pub(crate) fn wait_for_markdown_image_viewer(&mut self) {
        let wait = Duration::from_secs(10);
        self.wait_for_markdown();
        loop {
            self.advance_markdown_image_viewer();
            crate::app::snapshot::paint(self);
            let Some(job) = self.preview.markdown_image_viewer.job.take() else {
                break;
            };
            let (session, finished) = job.recv_timeout(wait).expect("图片查看器后台任务超时");
            self.accept_markdown_image_viewer_result(session, finished);
        }
    }
}
