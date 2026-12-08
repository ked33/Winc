//! Windows 的 JPEG 缩放解码：复用 PDF 渲染已使用的 WIC/`WinRT` 接口。
//!
//! 在后台线程上请求目标大小的 RGBA，不在 Rust 堆中生成整张原图的像素缓冲。
//! 保持原有解码器的原始像素方向与颜色语义；系统接口失败时调用方回退到 zune-jpeg。

use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

use super::{Pixels, kept_size};

/// 按已校验的原图大小 `size` 缩放；只由后台解码路径调用。
pub(super) fn decode_scaled(bytes: &[u8], size: (u32, u32), max: u32) -> Option<Pixels> {
    let (width, height) = kept_size(size.0, size.1, max);
    let writer = DataWriter::new().ok()?;
    writer.WriteBytes(bytes).ok()?;
    let buffer = writer.DetachBuffer().ok()?;
    let stream = InMemoryRandomAccessStream::new().ok()?;
    stream.WriteAsync(&buffer).ok()?.join().ok()?;
    stream.Seek(0).ok()?;
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.join().ok()?;
    if (decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?) != size {
        return None;
    }
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(width).ok()?;
    transform.SetScaledHeight(height).ok()?;
    transform
        .SetInterpolationMode(BitmapInterpolationMode::Fant)
        .ok()?;
    let provider = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .ok()?
        .join()
        .ok()?;
    let data = provider.DetachPixelData().ok()?;
    if data.len() != width as usize * height as usize * 4 {
        return None;
    }
    Some(Pixels {
        width,
        height,
        rgba: data.to_vec(),
    })
}
