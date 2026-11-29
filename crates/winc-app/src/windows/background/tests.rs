//! 通过隐藏 HWND 与内存位图验证真实的子类链、填充颜色和销毁顺序，不显示窗口。

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HINSTANCE;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDCBrushColor, GetPixel, HBITMAP, HGDIOBJ, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SendMessageW, UnregisterClassW,
    WNDCLASSW, WS_POPUP,
};

use super::*;

/// 仅供本测试使用的窗口类；所有窗口销毁后注销。
struct WindowClass {
    name: Vec<u16>,
    instance: HINSTANCE,
}

impl WindowClass {
    fn new() -> Self {
        let name: Vec<_> = "WincBackgroundTest\0".encode_utf16().collect();
        // SAFETY: 空模块名只读取当前进程映像的模块句柄，无需释放。
        let instance = unsafe { GetModuleHandleW(null()) };
        assert!(!instance.is_null());
        // SAFETY: WNDCLASSW 全零有效，下面填写窗口过程、实例和以 NUL 结尾的类名。
        let mut class: WNDCLASSW = unsafe { std::mem::zeroed() };
        class.lpfnWndProc = Some(DefWindowProcW);
        class.hInstance = instance;
        class.lpszClassName = name.as_ptr();
        // SAFETY: 字段和字符串在注册期间有效，系统复制类名；本类无背景画刷。
        assert_ne!(unsafe { RegisterClassW(&raw const class) }, 0);
        Self { name, instance }
    }

    fn window(&self) -> HiddenWindow {
        // SAFETY: 类已注册，无 WS_VISIBLE、父窗口、菜单或自定义创建参数。
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                self.name.as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                8,
                8,
                null_mut(),
                null_mut(),
                self.instance,
                null(),
            )
        };
        assert!(!hwnd.is_null());
        HiddenWindow(hwnd)
    }
}

impl Drop for WindowClass {
    fn drop(&mut self) {
        // SAFETY: 测试窗口在类之前销毁，类名缓冲仍存活，注销本测试独占的类。
        unsafe { UnregisterClassW(self.name.as_ptr(), self.instance) };
    }
}

struct HiddenWindow(HWND);

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        // SAFETY: 在创建线程销毁本测试拥有的窗口；同步完成子类的 WM_NCDESTROY 清理。
        unsafe { DestroyWindow(self.0) };
    }
}

/// 8×8 的离屏 DC，退出测试时恢复原位图再释放资源。
struct MemoryDc {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl MemoryDc {
    fn new() -> Self {
        // SAFETY: 空参数创建与当前屏幕兼容的内存 DC，不获取屏幕本身的 DC。
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        assert!(!dc.is_null());
        // 先建立清理守卫，后续断言失败时也释放已创建的资源。
        let mut memory = Self {
            dc,
            bitmap: null_mut(),
            previous: null_mut(),
        };
        // SAFETY: BITMAPINFO 全零有效，下面指定 8×8、自顶向下的 32 bpp 不压缩位图。
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = 8;
        info.bmiHeader.biHeight = -8;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut pixels = null_mut();
        // SAFETY: DC 有效，位图参数与输出指针有效，不使用外部文件映射。
        memory.bitmap = unsafe {
            CreateDIBSection(
                dc,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut pixels,
                null_mut(),
                0,
            )
        };
        assert!(!memory.bitmap.is_null());
        assert!(!pixels.is_null());
        // SAFETY: 位图由测试独占，仅选入这个内存 DC，原位图由守卫保存并在释放前恢复。
        memory.previous = unsafe { SelectObject(dc, memory.bitmap) };
        assert!(!memory.previous.is_null());
        memory
    }

    fn erase(&self, window: &HiddenWindow, expected: u32) {
        // 使用不同于背景的颜色，验证回调没有污染调用者的 DC 状态。
        let original = 0x00ab_cdef;
        // SAFETY: DC 及窗口均由当前测试线程持有；消息同步完成，期间不会销毁资源。
        unsafe {
            SetDCBrushColor(self.dc, original);
            assert_eq!(
                SendMessageW(window.0, WM_ERASEBKGND, self.dc as usize, 0),
                1
            );
            assert_eq!(GetDCBrushColor(self.dc), original);
            // GetPixel 同步读取真实内存位图，四角和中心都应覆盖。
            for (x, y) in [(0, 0), (7, 0), (0, 7), (7, 7), (3, 4)] {
                assert_eq!(GetPixel(self.dc, x, y), expected);
            }
        }
    }
}

impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: 恢复由 SelectObject 返回的原位图后释放自有位图和 DC；不删除系统对象。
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
fn native_background_is_per_window_updates_and_releases_callback_state() {
    let class = WindowClass::new();
    let first = class.window();
    let second = class.window();
    let dark = WindowBackground::install(first.0, Color::hex(0x123456)).unwrap();
    let light = WindowBackground::install(second.0, Color::hex(0xfedcba)).unwrap();
    let dark_weak = Arc::downgrade(&dark.0);
    let light_weak = Arc::downgrade(&light.0);
    let memory = MemoryDc::new();

    memory.erase(&first, 0x0056_3412);
    memory.erase(&second, 0x00ba_dcfe);
    dark.set_color(Color::hex(0x89abcd));
    memory.erase(&first, 0x00cd_ab89);
    memory.erase(&second, 0x00ba_dcfe);

    // 重复安装不能替换或泄漏原引用，也不能改变颜色。
    assert!(WindowBackground::install(first.0, Color::hex(0)).is_none());
    memory.erase(&first, 0x00cd_ab89);

    // 先销毁窗口：回调引用应立即释放，应用句柄仍可安全更新。
    drop(first);
    assert_eq!(Arc::strong_count(&dark.0), 1);
    dark.set_color(Color::hex(0));
    drop(dark);
    assert!(dark_weak.upgrade().is_none());

    // 先销毁应用句柄：回调仍可填充，窗口销毁后才释放最后一个引用。
    drop(light);
    assert!(light_weak.upgrade().is_some());
    memory.erase(&second, 0x00ba_dcfe);
    drop(second);
    assert!(light_weak.upgrade().is_none());
}
