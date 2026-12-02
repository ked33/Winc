//! 验证遮蔽后的 HWND 仍接受 GDI 位图呈现；取消遮蔽之前重新隐藏，测试全程不露出窗口。

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWM_CLOAKED_APP, DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DC_BRUSH,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, FillRect, GdiFlush, GetClipBox, GetDC, GetPixel,
    GetStockObject, HBITMAP, HDC, HGDIOBJ, NULLREGION, ReleaseDC, SRCCOPY, SelectObject,
    SetDCBrushColor,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::windows::cloak::set_hwnd_cloaked;

const SIZE: i32 = 16;
const DARK: u32 = 0x0033_2211;

/// 测试专用窗口，任何断言失败时都直接销毁，绝不把未完成的画面解除遮蔽。
struct TestWindow(HWND);

impl TestWindow {
    fn new() -> Self {
        let class: Vec<_> = "STATIC\0".encode_utf16().collect();
        // SAFETY: 使用系统内置窗口类，无 WS_VISIBLE；不激活、不进入任务栏、不使用创建数据。
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                null(),
                WS_POPUP,
                16,
                16,
                SIZE,
                SIZE,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!hwnd.is_null());
        Self(hwnd)
    }

    fn cloaked(&self) -> u32 {
        let mut state = 0u32;
        // SAFETY: 窗口存活；DWMWA_CLOAKED 输出 DWORD，缓冲与大小匹配。
        let result = unsafe {
            DwmGetWindowAttribute(
                self.0,
                DWMWA_CLOAKED as u32,
                (&raw mut state).cast(),
                size_of::<u32>() as u32,
            )
        };
        assert!(result >= 0, "DWM cloak query failed: {result:#x}");
        state
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: 在创建线程销毁本测试的窗口；遮蔽状态不影响销毁，不需先显示。
        unsafe { DestroyWindow(self.0) };
    }
}

/// 客户区 DC 的清理守卫；窗口在 DC 释放后才允许销毁。
struct WindowDc<'a> {
    window: &'a TestWindow,
    dc: HDC,
}

impl<'a> WindowDc<'a> {
    fn new(window: &'a TestWindow) -> Self {
        // SAFETY: 窗口由当前测试线程持有，DC 在此线程使用并释放。
        let dc = unsafe { GetDC(window.0) };
        assert!(!dc.is_null());
        Self { window, dc }
    }
}

impl Drop for WindowDc<'_> {
    fn drop(&mut self) {
        // SAFETY: DC 由 GetDC 从这个仍存活的窗口取得，恰好释放一次。
        unsafe { ReleaseDC(self.window.0, self.dc) };
    }
}

/// 模拟 softbuffer 的 32 bpp DIB：写入内存位图，再 `BitBlt` 到真实 HWND 的 DC。
struct Frame {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl Frame {
    fn new() -> Self {
        // SAFETY: 空参数创建屏幕兼容的内存 DC，不绘制到屏幕。
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        assert!(!dc.is_null());
        let mut frame = Self {
            dc,
            bitmap: null_mut(),
            previous: null_mut(),
        };
        // SAFETY: BITMAPINFO 全零有效，下面完整指定自顶向下的 32 bpp 不压缩位图。
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = SIZE;
        info.bmiHeader.biHeight = -SIZE;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut pixels = null_mut();
        // SAFETY: DC 有效，参数与输出缓冲有效，不使用外部文件映射。
        frame.bitmap = unsafe {
            CreateDIBSection(
                dc,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut pixels,
                null_mut(),
                0,
            )
        };
        assert!(!frame.bitmap.is_null());
        assert!(!pixels.is_null());
        // SAFETY: 自有位图只选入本 DC，守卫释放前恢复原位图。
        frame.previous = unsafe { SelectObject(dc, frame.bitmap) };
        assert!(!frame.previous.is_null());
        let bounds = RECT {
            left: 0,
            top: 0,
            right: SIZE,
            bottom: SIZE,
        };
        // SAFETY: 在自有 DC 中使用系统画刷填满位图，不修改共享画刷或窗口类。
        unsafe {
            SetDCBrushColor(dc, DARK);
            assert_ne!(FillRect(dc, &raw const bounds, GetStockObject(DC_BRUSH)), 0);
        }
        frame
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: 恢复原位图后释放测试独占资源，系统原有位图不释放。
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.dc, self.previous);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            DeleteDC(self.dc);
        }
    }
}

#[test]
fn cloaked_visible_window_accepts_first_frame_before_uncloaking() {
    let window = TestWindow::new();
    assert!(
        set_hwnd_cloaked(window.0, true),
        "DWM cloak must be supported"
    );
    assert_ne!(window.cloaked() & DWM_CLOAKED_APP, 0);
    // SAFETY: 此时已遮蔽，不会显示到桌面；不激活窗口，只开启 GDI 可见区域。
    unsafe { ShowWindow(window.0, SW_SHOWNOACTIVATE) };
    // SAFETY: 查询当前测试线程创建且存活的窗口，不改变状态。
    assert_ne!(unsafe { IsWindowVisible(window.0) }, 0);
    assert_ne!(window.cloaked() & DWM_CLOAKED_APP, 0);

    let frame = Frame::new();
    {
        let destination = WindowDc::new(&window);
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: 两个 DC 有效，矩形输出可写；复制范围完全位于已分配的位图内。
        unsafe {
            assert!(GetClipBox(destination.dc, &raw mut bounds) > NULLREGION);
            assert!(bounds.right > bounds.left && bounds.bottom > bounds.top);
            assert_ne!(
                BitBlt(destination.dc, 0, 0, SIZE, SIZE, frame.dc, 0, 0, SRCCOPY),
                0
            );
            assert_ne!(GdiFlush(), 0);
            assert_eq!(GetPixel(destination.dc, 0, 0), DARK);
            assert_eq!(GetPixel(destination.dc, SIZE - 1, SIZE - 1), DARK);
        }
    }

    // 查询解除遮蔽的结果时仍不露出窗口：先隐藏，再清除本应用设置的 cloak 位。
    // SAFETY: 窗口存活，在创建线程操作；隐藏后取消遮蔽不会出现在桌面。
    unsafe { ShowWindow(window.0, SW_HIDE) };
    assert!(set_hwnd_cloaked(window.0, false));
    assert_eq!(window.cloaked() & DWM_CLOAKED_APP, 0);
    // SAFETY: 仅读取这个仍存活窗口的可见位。
    assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
}
