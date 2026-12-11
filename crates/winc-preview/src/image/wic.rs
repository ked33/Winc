//! Windows 的位图解码：通过 WIC/`WinRT` 读取 AVIF、HEIC、HEIF，并缩放大尺寸 JPEG。

use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

use super::{FILE_MAX, ImageLoadError, Pixels, check_size, kept_size};

impl From<windows::core::Error> for ImageLoadError {
    fn from(_: windows::core::Error) -> Self {
        Self::WindowsDecode
    }
}

/// 后台缩放 JPEG，使用原始方向和颜色；失败时由调用方回退到 zune-jpeg。
pub(super) fn decode_scaled(bytes: &[u8], size: (u32, u32), max: u32) -> Option<Pixels> {
    let decoder = bitmap_decoder(bytes).ok()?;
    if (decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?) != size {
        return None;
    }
    let scaled = kept_size(size.0, size.1, max);
    read_pixels(
        &decoder,
        Some(scaled),
        scaled,
        ExifOrientationMode::IgnoreExifOrientation,
        ColorManagementMode::DoNotColorManage,
    )
    .ok()
}

/// 在后台读取 HEIF 系列图片的首帧与校正方向后的原图大小。
pub(super) fn decode_heif(bytes: &[u8], max: u32) -> Result<(Pixels, (u32, u32)), ImageLoadError> {
    let decoder = bitmap_decoder(bytes)?;
    let raw = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    check_size(raw.0, raw.1)?;
    let size = (
        decoder.OrientedPixelWidth()?,
        decoder.OrientedPixelHeight()?,
    );
    check_size(size.0, size.1)?;
    // WinRT 先按原始坐标缩放，再应用 EXIF 方向。
    let scaled = kept_size(raw.0, raw.1, max);
    let pixels = read_pixels(
        &decoder,
        (scaled != raw).then_some(scaled),
        kept_size(size.0, size.1, max),
        ExifOrientationMode::RespectExifOrientation,
        ColorManagementMode::ColorManageToSRgb,
    )?;
    Ok((pixels, size))
}

fn bitmap_decoder(bytes: &[u8]) -> Result<BitmapDecoder, ImageLoadError> {
    if bytes.len() as u64 > FILE_MAX {
        return Err(winc_i18n::t!("preview-image-too-large").to_owned().into());
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    let buffer = writer.DetachBuffer()?;
    let stream = InMemoryRandomAccessStream::new()?;
    if stream.WriteAsync(&buffer)?.join()? as usize != bytes.len() {
        return Err(ImageLoadError::WindowsDecode);
    }
    stream.Seek(0)?;
    BitmapDecoder::CreateAsync(&stream)?
        .join()
        .map_err(Into::into)
}

fn read_pixels(
    decoder: &BitmapDecoder,
    scaled: Option<(u32, u32)>,
    (width, height): (u32, u32),
    orientation: ExifOrientationMode,
    color: ColorManagementMode,
) -> Result<Pixels, ImageLoadError> {
    let transform = BitmapTransform::new()?;
    if let Some((width, height)) = scaled {
        transform.SetScaledWidth(width)?;
        transform.SetScaledHeight(height)?;
        transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    }
    let data = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &transform,
            orientation,
            color,
        )?
        .join()?
        .DetachPixelData()?;
    if data.len() != width as usize * height as usize * 4 {
        return Err(winc_i18n::t!("preview-image-size-mismatch")
            .to_owned()
            .into());
    }
    Ok(Pixels {
        width,
        height,
        rgba: data.to_vec(),
    })
}
