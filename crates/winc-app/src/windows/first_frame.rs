//! 用 DWM 的窗口遮蔽等待首帧：窗口可参与 GDI 绘制，但完成首帧前不显示到桌面。
//!
//! 隐藏 HWND 的客户区会被 GDI 裁剪；遮蔽窗口可以先显示、恢复最大化并绘制，再一次性解除
//! 遮蔽。不等待刷新、不增加像素缓冲，也不改变系统全局的动画或主题设置。

#![allow(unsafe_code)] // 只设置本应用窗口的 DWM 遮蔽属性。

use std::sync::Arc;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

#[cfg(test)]
mod tests;

/// 首帧呈现之前持有的窗口遮蔽；释放时自动取消尚未解除的遮蔽。
///
/// 仅在创建窗口的事件循环线程使用。内部持有窗口，保证清理遮蔽时 HWND 仍然存活。
pub struct FirstFrame {
    window: Option<Arc<Window>>,
    failures: u8,
}

impl FirstFrame {
    /// 在新窗口首次显示之前遮蔽它；DWM 不支持或调用失败时返回 `None`。
    ///
    /// 每个新窗口只调用一次；调用方随后正常显示窗口并绘制首帧。
    pub fn arm(window: &Arc<Window>) -> Option<Self> {
        let hwnd = hwnd(window)?;
        set_cloaked(hwnd, true).then(|| Self {
            window: Some(window.clone()),
            failures: 0,
        })
    }

    /// 成功呈现首帧后解除遮蔽；失败时保留状态，返回 `false` 以便调用方安排下一帧重试。
    ///
    /// 成功后再次调用不访问 DWM；本方法不等待合成器刷新。
    pub fn presented(&mut self) -> bool {
        let Some(window) = &self.window else {
            return true;
        };
        if !hwnd(window).is_some_and(|hwnd| set_cloaked(hwnd, false)) {
            self.failures = self.failures.saturating_add(1);
            return false;
        }
        self.window = None;
        true
    }

    /// 连续三帧仍无法解除遮蔽时终止该窗口启动，避免永久不可见或持续空转重试。
    pub fn failed(&self) -> bool {
        self.failures >= 3
    }
}

impl Drop for FirstFrame {
    fn drop(&mut self) {
        // 渲染初始化失败、窗口关闭等提前退出路径也应解除本应用设置的遮蔽。
        // 此时 self.window 仍持有 Arc，取消遮蔽发生在 HWND 可能销毁之前。
        if let Some(window) = &self.window
            && let Some(hwnd) = hwnd(window)
        {
            set_cloaked(hwnd, false);
        }
    }
}

/// 读取存活的 winit 窗口的原生句柄。
fn hwnd(window: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get() as _)
}

/// 设置当前线程上存活窗口的应用遮蔽属性，保留其他来源的 DWM 遮蔽状态。
fn set_cloaked(hwnd: HWND, cloaked: bool) -> bool {
    let value = i32::from(cloaked);
    // SAFETY: HWND 属于仍存活的窗口；属性要求 BOOL，value 恰为 4 字节且在调用期间有效。
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK as u32,
            (&raw const value).cast(),
            size_of::<i32>() as u32,
        ) >= 0
    }
}
