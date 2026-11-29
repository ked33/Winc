//! 自绘窗口的主题底色：原生窗口显示、调整尺寸时，先用当前主题填补尚未绘制的客户区。
//!
//! 只响应系统的背景擦除消息，不拦截重绘，也不分配额外像素缓冲。每个窗口独立保存颜色，
//! 使用系统的 `DC_BRUSH`，避免修改共享窗口类的背景或管理额外的 GDI 画刷。

#![allow(unsafe_code)] // 窗口子类回调与 GDI 填充；所有原生操作均在窗口线程执行。

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use winc_render::Color;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CLR_INVALID, DC_BRUSH, FillRect, GetStockObject, HDC, SetDCBrushColor,
};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, WM_ERASEBKGND, WM_NCDESTROY};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

#[cfg(test)]
mod tests;

/// 窗口原生背景色的更新句柄。
///
/// 回调独立持有一个 `Arc`，在 `WM_NCDESTROY` 中释放；窗口与本句柄的销毁顺序不受限制。
pub struct WindowBackground(Arc<AtomicU32>);

impl WindowBackground {
    /// 在首次显示之前，为当前事件循环线程创建的窗口安装主题背景；安装失败时返回 `None`。
    ///
    /// 同一窗口只安装一次；不会修改窗口类或其他窗口的背景。
    pub fn new(window: &Window, color: Color) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        Self::install(handle.hwnd.get() as _, color)
    }

    /// 为当前线程上存活的 `hwnd` 安装回调；已经安装时不替换原有数据。
    fn install(hwnd: HWND, color: Color) -> Option<Self> {
        let mut existing = 0;
        // SAFETY: `hwnd` 是当前线程上存活的窗口，输出参数指向可写的栈变量。
        if unsafe { GetWindowSubclass(hwnd, Some(window_proc), 1, &raw mut existing) } != 0 {
            return None;
        }
        let state = Arc::new(AtomicU32::new(colorref(color)));
        let data = Arc::into_raw(state.clone());
        // SAFETY: 句柄属于当前线程且仍存活；`data` 转交给回调，在 `WM_NCDESTROY` 释放。
        if unsafe { SetWindowSubclass(hwnd, Some(window_proc), 1, data as usize) } == 0 {
            // SAFETY: 安装失败，回调未接收此引用，收回 `Arc::into_raw` 转出的引用。
            drop(unsafe { Arc::from_raw(data) });
            return None;
        }
        Some(Self(state))
    }

    /// 主题变化时更新底色；不主动擦除现有画面，下一帧仍由渲染器完整绘制。
    pub fn set_color(&self, color: Color) {
        self.0.store(colorref(color), Ordering::Relaxed);
    }
}

/// 把 sRGB 分量换算成 Win32 的 `0x00BBGGRR`；背景擦除始终是不透明的。
fn colorref(color: Color) -> u32 {
    let component = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    component(color.r) | (component(color.g) << 8) | (component(color.b) << 16)
}

/// 用当前主题填充客户区，保留调用方 DC 的画刷颜色和裁剪区域。
fn erase_background(hwnd: HWND, dc: HDC, color: u32) -> bool {
    if dc.is_null() {
        return false;
    }
    let mut bounds = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: 句柄来自当前窗口的擦除消息，`bounds` 是可写的栈变量。
    if unsafe { GetClientRect(hwnd, &raw mut bounds) } == 0 {
        return false;
    }
    // SAFETY: 获取系统所有的画刷，不负责释放；返回空句柄时停止填充。
    let brush = unsafe { GetStockObject(DC_BRUSH) };
    if brush.is_null() {
        return false;
    }
    // SAFETY: `dc` 来自当前擦除消息，仅修改其画刷颜色；失败时保留默认处理。
    let previous = unsafe { SetDCBrushColor(dc, color) };
    if previous == CLR_INVALID {
        return false;
    }
    // SAFETY: DC、系统画刷、矩形都有效；FillRect 遵守 DC 裁剪，不改选入的对象。
    let filled = unsafe { FillRect(dc, &raw const bounds, brush) } != 0;
    // SAFETY: 恢复同一 DC 原有的有效画刷颜色，不释放任何系统对象。
    unsafe { SetDCBrushColor(dc, previous) };
    filled
}

/// 只处理原生背景擦除和回调状态清理，其余消息沿子类链传递。
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if message == WM_ERASEBKGND {
        // SAFETY: 安装时转交的 Arc 引用在 `WM_NCDESTROY` 之前始终有效。
        let color = unsafe { &*(data as *const AtomicU32) }.load(Ordering::Relaxed);
        if erase_background(hwnd, wparam as HDC, color) {
            return 1;
        }
    } else if message == WM_NCDESTROY {
        // SAFETY: 移除当前回调后收回它唯一持有的 Arc 引用；后续消息不再读取 `data`。
        unsafe {
            RemoveWindowSubclass(hwnd, Some(window_proc), id);
            drop(Arc::from_raw(data as *const AtomicU32));
        }
    }
    // SAFETY: 参数原样来自当前回调，状态清理不影响下游子类或系统的窗口销毁处理。
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
