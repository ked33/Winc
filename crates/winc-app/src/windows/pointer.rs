//! 查询鼠标此刻在窗口中的位置（从资源管理器拖文件进来时，系统不发鼠标移动事件），以及鼠标下
//! 最上层的是不是某个窗口，以及当前滚轮消息的设备类型。

// 只读 Win32 查询，不保存句柄。
#![allow(unsafe_code)]

use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::{
    GetCurrentInputMessageSource, IMDT_TOUCHPAD, IMDT_UNAVAILABLE, IMO_UNAVAILABLE,
    INPUT_MESSAGE_SOURCE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCursorPos, WindowFromPoint,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// 中键仍按下且窗口仍拥有捕获；只在中键滚动活动帧查询，捕获丢失时停止滚动。
pub fn middle_mouse_held(window: &Window) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetCapture, VK_MBUTTON,
    };
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    // SAFETY: 两个函数仅查询当前输入状态，无输出指针；句柄属于仍存活的窗口。
    unsafe { GetAsyncKeyState(i32::from(VK_MBUTTON)) < 0 && GetCapture() == handle.hwnd.get() as _ }
}

/// 在处理滚轮消息时查询设备来源。winit 会将 Windows 的鼠标和触控板滚轮消息都转换为行位移。
pub fn wheel_from_touchpad() -> bool {
    let mut source = INPUT_MESSAGE_SOURCE {
        deviceType: IMDT_UNAVAILABLE,
        originId: IMO_UNAVAILABLE,
    };
    // SAFETY: source 是可写的栈变量，API 不保留指针。
    (unsafe { GetCurrentInputMessageSource(&mut source) } != 0)
        && source.deviceType == IMDT_TOUCHPAD
}

/// 返回鼠标此刻在窗口客户区中的位置（系统逻辑像素，原点在左上角）；取不到时返回 `None`。
///
/// 拖文件进来的过程中和松手后的 `DroppedFile` 都不带位置；该事件在松手后立即处理，此时鼠标的
/// 位置就是落点。物理像素按窗口当前的 DPI 换算（96 DPI 对应缩放系数 1）。
pub fn mouse_location(window: &Window) -> Option<(f32, f32)> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let hwnd = handle.hwnd.get() as _;
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` 是可写的栈变量；`hwnd` 属于仍然存活的 `window`。
    if unsafe { GetCursorPos(&mut point) == 0 || ScreenToClient(hwnd, &mut point) == 0 } {
        return None;
    }
    // SAFETY: `hwnd` 属于仍然存活的 `window`，`GetDpiForWindow` 没有指针参数。
    let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    Some((point.x as f32 / scale, point.y as f32 / scale))
}

/// 是否为光标所在位置最上层的窗口；按顶层窗口判断，嵌在窗口中的其他进程的子窗口也算。取不到
/// 窗口时为否。
pub fn topmost_at_cursor(window: &Window) -> bool {
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` 是可写的栈变量；`WindowFromPoint` 找不到窗口时返回空句柄，`GetAncestor`
    // 对空句柄返回空句柄，与窗口句柄不相等。
    unsafe {
        if GetCursorPos(&mut point) == 0 {
            return false;
        }
        GetAncestor(WindowFromPoint(point), GA_ROOT) == handle.hwnd.get() as _
    }
}
