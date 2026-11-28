//! Windows 剪贴板图片的格式查询和传统位图回退。
//!
//! arboard 优先读取 PNG、DIBV5；读不到时由系统把 DIB/位图转换为自顶向下的 32 位像素。
//! 剪贴板中的句柄归系统所有，本模块只借用，不释放；读完立即关闭剪贴板。

#![allow(unsafe_code)] // Win32 剪贴板和 GDI；缓冲区尺寸先检查，所有借用在关闭剪贴板前结束。

use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::time::Duration;

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW,
    HBITMAP, HDC, ReleaseDC,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows_sys::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_DIBV5};

/// 与图片预览相同的最大像素数：最多分配约 400 MB，拒绝异常尺寸和乘法溢出。
const PIXELS_MAX: usize = 100_000_000;

/// 只查询剪贴板里的图片格式，不解码或申请像素缓冲区。
pub(crate) fn clipboard_has_image() -> bool {
    let png: Vec<u16> = "PNG".encode_utf16().chain([0]).collect();
    // SAFETY: 格式名以 NUL 结尾且在调用期间有效；查询不要求打开剪贴板，不取数据所有权。
    unsafe {
        let png = RegisterClipboardFormatW(png.as_ptr());
        [
            u32::from(CF_BITMAP),
            u32::from(CF_DIB),
            u32::from(CF_DIBV5),
            png,
        ]
        .into_iter()
        .any(|format| format != 0 && IsClipboardFormatAvailable(format) != 0)
    }
}

struct ClipboardGuard;

impl ClipboardGuard {
    fn open() -> Option<Self> {
        // 与 arboard 相同：系统只有一个剪贴板锁，短暂被其他程序占用时稍后重试。
        for attempt in 0..6 {
            // SAFETY: 只读时允许不指定窗口，成功后由本线程中的 guard 负责关闭。
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return Some(Self);
            }
            if attempt < 5 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        None
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: guard 只在本线程成功打开剪贴板后创建，且不复制。
        unsafe { CloseClipboard() };
    }
}

struct ScreenDc(HDC);

impl ScreenDc {
    fn get() -> Option<Self> {
        // SAFETY: 空窗口取得屏幕 DC；不选择任何位图，Drop 用相同空窗口释放。
        let dc = unsafe { GetDC(null_mut()) };
        (!dc.is_null()).then_some(Self(dc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: DC 来自同线程的 GetDC，ReleaseDC 不销毁剪贴板中的位图。
        unsafe { ReleaseDC(null_mut(), self.0) };
    }
}

/// 取传统位图并由系统转换为 RGBA；调用者优先尝试 arboard 的 PNG/DIBV5，正常图片保留透明度。
///
/// Windows 可从 `CF_DIB` 合成 `CF_BITMAP`；`BI_RGB` 的最高字节无透明度语义，回退图按不透明处理。
pub(crate) fn clipboard_bitmap() -> Option<(usize, usize, Vec<u8>)> {
    let _guard = ClipboardGuard::open()?;
    // SAFETY: 本线程持有剪贴板锁；句柄归系统所有，始终不 DeleteObject，也不选入 DC。
    let bitmap = unsafe { GetClipboardData(u32::from(CF_BITMAP)) };
    if bitmap.is_null() {
        return None;
    }
    // SAFETY: GetClipboardData(CF_BITMAP) 返回有效位图，且转换期间剪贴板保持打开。
    unsafe { bitmap_rgba(bitmap) }
}

fn bitmap_size(width: i32, height: i32) -> Option<(usize, usize, usize)> {
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    let pixels = width.checked_mul(height)?;
    if pixels == 0 || pixels > PIXELS_MAX {
        return None;
    }
    Some((width, height, pixels.checked_mul(4)?))
}

/// # Safety
/// `bitmap` 必须是有效位图，转换期间保持存活且没有被选入任何 DC。
unsafe fn bitmap_rgba(bitmap: HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    // SAFETY: BITMAP 是无引用的 Win32 数据结构，零值有效；GetObjectW 只写指定大小的缓冲区。
    let mut object: BITMAP = unsafe { zeroed() };
    // SAFETY: 调用方保证位图有效；object 是大小与参数相符、可写且对齐的栈变量。
    let read = unsafe { GetObjectW(bitmap, size_of::<BITMAP>() as i32, (&raw mut object).cast()) };
    if read != size_of::<BITMAP>() as i32 {
        return None;
    }
    let (width, height, length) = bitmap_size(object.bmWidth, object.bmHeight)?;
    let dc = ScreenDc::get()?;
    // SAFETY: BITMAPINFO 的零值有效，以下明确设置 GetDIBits 所需的字段。
    let mut info: BITMAPINFO = unsafe { zeroed() };
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: object.bmWidth,
        biHeight: -object.bmHeight,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..info.bmiHeader
    };
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).ok()?;
    bytes.resize(length, 0);
    // SAFETY: 宽高为正且已限制像素数；32 bpp 每行天然 4 字节对齐，缓冲区恰为 width*height*4。
    // 负 biHeight 要求自顶向下输出，不读取原始 DIB 的头部、调色板或未经校验的像素指针。
    let rows = unsafe {
        GetDIBits(
            dc.0,
            bitmap,
            0,
            height as u32,
            bytes.as_mut_ptr().cast(),
            &raw mut info,
            DIB_RGB_COLORS,
        )
    };
    if rows != height as i32 {
        return None;
    }
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    Some((width, height, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{CreateDIBSection, DeleteObject};

    #[test]
    fn bitmap_sizes_reject_empty_negative_and_excessive_dimensions() {
        assert_eq!(bitmap_size(2, 3), Some((2, 3, 24)));
        for (width, height) in [(0, 1), (1, 0), (-1, 2), (2, -1), (i32::MAX, i32::MAX)] {
            assert_eq!(bitmap_size(width, height), None);
        }
    }

    #[test]
    fn system_bitmap_conversion_preserves_rows_colors_and_opaque_alpha() {
        // 只创建本测试自己的位图，不读取、清空或写入真实剪贴板。
        let dc = ScreenDc::get().unwrap();
        // SAFETY: BITMAPINFO 零值有效，下面设为 2x2、自顶向下、32 bpp 的 BI_RGB。
        let mut info: BITMAPINFO = unsafe { zeroed() };
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = 2;
        info.bmiHeader.biHeight = -2;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = null_mut();
        // SAFETY: 输出参数有效，不使用外部文件映射；返回位图由测试独占且从不选入 DC。
        let bitmap = unsafe {
            CreateDIBSection(
                dc.0,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                null_mut(),
                0,
            )
        };
        assert!(!bitmap.is_null());
        assert!(!bits.is_null());
        let bgra = [
            0u8, 0, 255, 0, 0, 255, 0, 7, 255, 0, 0, 128, 255, 255, 255, 255,
        ];
        // SAFETY: CreateDIBSection 成功返回至少 2*2*4 字节；位图未被选入 DC，没有 GDI 写入待同步。
        unsafe { std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast::<u8>(), bgra.len()) };
        // SAFETY: 位图有效、仍归测试所有，转换完成后才释放。
        let converted = unsafe { bitmap_rgba(bitmap) };
        // SAFETY: 释放测试创建、未选入 DC 的位图；不涉及系统剪贴板句柄。
        unsafe { DeleteObject(bitmap) };
        let (width, height, rgba) = converted.unwrap();
        assert_eq!((width, height), (2, 2));
        assert_eq!(
            rgba,
            [
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255
            ]
        );
    }
}
