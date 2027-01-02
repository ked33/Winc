//! 图片预览的解码与缩放测试：各格式的解码结果、逐行缩小与整张缩小的等价性，以及异常文件
//! 头不会 panic。

use std::fs;

use super::*;

fn png(width: u32, height: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    writer.finish().unwrap();
    out
}

/// 把 `bytes` 写入临时目录并用 [`load`] 读取，读取后删除临时文件。
fn decoded(name: &str, bytes: &[u8]) -> Result<Picture, String> {
    let dir =
        std::env::temp_dir().join(format!("winc-preview-image-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    let result = load(&path);
    let _ = fs::remove_dir_all(&dir);
    result.map_err(Into::into)
}

fn raster(picture: &Picture) -> &[u8] {
    match &picture.source {
        Source::Raster(p) => &p.rgba,
        Source::Vector(_) => panic!("不是像素"),
    }
}

/// 构造最小的 BMP：文件头、40 字节的信息头、调色板和像素。
fn bmp(width: i32, height: i32, bits: u16, palette: &[[u8; 4]], pixels: &[u8]) -> Vec<u8> {
    let offset = 14 + 40 + palette.len() * 4;
    let mut out = b"BM".to_vec();
    out.extend_from_slice(&((offset + pixels.len()) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(offset as u32).to_le_bytes());
    out.extend_from_slice(&dib_header(width, height, bits, palette.len()));
    for c in palette {
        out.extend_from_slice(c);
    }
    out.extend_from_slice(pixels);
    out
}

fn dib_header(width: i32, height: i32, bits: u16, colors: usize) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    // 压缩方式、图像大小、横竖分辨率。
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&(colors as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out
}

#[test]
fn malformed_headers_do_not_panic() {
    // GIF 的第一帧整个在画布右侧之外：什么都不画，且不能越界切片。
    let mut gif = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut gif, 3, 2, &[0, 0, 0, 255, 255, 255]).unwrap();
        let mut frame = gif::Frame::default();
        (frame.left, frame.top, frame.width, frame.height) = (10, 0, 2, 1);
        frame.buffer = std::borrow::Cow::Owned(vec![1, 1]);
        encoder.write_frame(&frame).unwrap();
    }
    let picture = decoded("a.gif", &gif).unwrap();
    assert!(raster(&picture).iter().all(|&b| b == 0));

    // 文件头声明 10000×10000 的画布，只有一个像素的帧：
    // 按缩小后的大小生成，不先分配整张画布（约 400 MB）。
    let mut gif = Vec::new();
    {
        let palette = [0, 0, 0, 255, 255, 255];
        let mut encoder = gif::Encoder::new(&mut gif, 10_000, 10_000, &palette).unwrap();
        let mut frame = gif::Frame::default();
        (frame.left, frame.top, frame.width, frame.height) = (0, 0, 1, 1);
        frame.buffer = std::borrow::Cow::Owned(vec![1]);
        encoder.write_frame(&frame).unwrap();
    }
    assert!(gif.len() < 64);
    let picture = decoded("huge.gif", &gif).unwrap();
    assert_eq!((picture.width, picture.height), (10_000, 10_000));
    assert_eq!(raster(&picture).len(), 2560 * 2560 * 4);

    // 32 位、按掩码取色，掩码宽达 32 位：换算时不能溢出。
    let mut bmp = bmp(1, 1, 32, &[], &[0xFF; 4]);
    bmp[14 + 16..14 + 20].copy_from_slice(&3u32.to_le_bytes());
    let masks: Vec<u8> = [u32::MAX, 0, 0]
        .iter()
        .flat_map(|m| m.to_le_bytes())
        .collect();
    bmp.splice(14 + 40..14 + 40, masks);
    bmp[10..14].copy_from_slice(&(14u32 + 40 + 12).to_le_bytes());
    let picture = decoded("c.bmp", &bmp).unwrap();
    assert_eq!(raster(&picture), [255, 255, 255, 255]);

    // 32 位图标的第四个字节全为 0：未使用透明度，改用后面的遮罩（位为 1 表示透明）。
    let icon = {
        let mut d = dib_header(1, 2, 32, 0);
        d.extend_from_slice(&[10, 20, 30, 0]);
        d.extend_from_slice(&[0x80, 0, 0, 0]);
        d
    };
    let mut ico = vec![0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(icon.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&icon);
    let picture = decoded("c.ico", &ico).unwrap();
    assert_eq!(raster(&picture), [30, 20, 10, 0]);
}

/// 帧偏移和透明像素不能破坏保留区域，恢复前一帧和清除背景只影响后续画面。
#[test]
fn gif_composites_offsets_and_disposal() {
    use gif::DisposalMethod::{Background, Keep, Previous};
    let mut bytes = Vec::new();
    {
        let mut encoder =
            gif::Encoder::new(&mut bytes, 3, 2, &[0, 0, 0, 255, 0, 0, 0, 255, 0]).unwrap();
        encoder.set_repeat(gif::Repeat::Finite(1)).unwrap();
        for (left, top, dispose, delay, data) in [
            (0, 1, Keep, 0, vec![1, 1]),
            (1, 1, Previous, 1, vec![2, 2]),
            (0, 1, Background, 2, vec![2, 0]),
            (2, 0, Keep, 3, vec![1]),
        ] {
            let frame = gif::Frame {
                left,
                top,
                width: data.len() as u16,
                height: 1,
                dispose,
                delay,
                transparent: Some(0),
                buffer: data.into(),
                ..Default::default()
            };
            encoder.write_frame(&frame).unwrap();
        }
    }
    let path = std::env::temp_dir().join(format!("winc-animation-{}.gif", std::process::id()));
    fs::write(&path, &bytes).unwrap();
    let (first, gif) = load_tab(&path).unwrap();
    let mut gif = gif.unwrap();
    let blank = [0u8; 4];
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let frames = [
        (100, [blank, blank, blank, red, red, blank]),
        (100, [blank, blank, blank, red, green, green]),
        (20, [blank, blank, blank, green, red, blank]),
        (30, [blank, blank, red, blank, blank, blank]),
    ];
    assert_eq!(raster(&first), frames[0].1.as_flattened());
    for _ in 0..2 {
        for (ms, expected) in frames {
            let (picture, delay) = gif.next_frame().unwrap();
            assert_eq!(raster(&picture), expected.as_flattened());
            assert_eq!(delay.as_millis(), ms);
        }
    }
    assert!(gif.next_frame().is_none());

    // 暂停释放后再次播放，从首帧重新开始。
    assert!(gif.next_frame().is_some());
    gif.release();
    assert_eq!(
        raster(&gif.next_frame().unwrap().0),
        frames[0].1.as_flattened()
    );
    gif.release();

    // 再次播放时，画布尺寸改变或文件已删除都应停止播放。
    bytes[6..8].copy_from_slice(&4u16.to_le_bytes());
    fs::write(&path, bytes).unwrap();
    assert!(gif.next_frame().is_none());
    fs::remove_file(path).unwrap();
    assert!(gif.next_frame().is_none());
}

#[cfg(windows)]
#[test]
fn windows_jpeg_scaled_decode_preserves_size_orientation_and_full_copy() {
    let bytes = include_bytes!("../../testdata/quadrants-2800x1600.jpg");
    let original = jpeg_size(bytes).unwrap();
    assert_eq!(original, (2800, 1600));
    let scaled = wic::decode_scaled(bytes, original, KEEP_MAX).expect("WIC JPEG decode");
    let (preview, size) = decode_jpeg_fitted(bytes, KEEP_MAX).unwrap();
    assert_eq!(size, original);
    assert_eq!(
        (preview.width, preview.height),
        kept_size(2800, 1600, KEEP_MAX)
    );
    assert_eq!(preview, scaled);
    let whole = shrink(decode_jpeg(bytes).unwrap(), KEEP_MAX);
    let pixel = |image: &Pixels, x: u32, y: u32| {
        let at = ((y * image.width + x) * 4) as usize;
        [
            image.rgba[at],
            image.rgba[at + 1],
            image.rgba[at + 2],
            image.rgba[at + 3],
        ]
    };
    for (x, y) in [(640, 360), (1920, 360), (1280, 1080)] {
        assert!(
            pixel(&preview, x, y)
                .iter()
                .zip(pixel(&whole, x, y))
                .all(|(a, b)| a.abs_diff(b) <= 8)
        );
    }
    // EXIF rotation stays ignored, matching the existing zune path and raw dimensions.
    let exif: &[u8] = &[
        69, 120, 105, 102, 0, 0, 73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 18, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0,
        0, 0, 0, 0, 0,
    ];
    let mut oriented = bytes[..2].to_vec();
    oriented.extend_from_slice(&[0xff, 0xe1]);
    oriented.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    oriented.extend_from_slice(exif);
    oriented.extend_from_slice(&bytes[2..]);
    assert_eq!(
        wic::decode_scaled(&oriented, original, KEEP_MAX).unwrap(),
        scaled
    );
    let (full, size) = decode_jpeg_fitted(bytes, FULL).unwrap();
    assert_eq!(size, original);
    assert_eq!((full.width, full.height), original);
    assert_eq!(full.rgba.len(), 2800 * 1600 * 4);
    assert!(decode_jpeg_fitted(b"not a jpeg", KEEP_MAX).is_err());
}

#[test]
fn full_memory_decode_keeps_original_size_after_preview_shrinks() {
    let width = KEEP_MAX + 1;
    let data = [40, 80, 120, 255].repeat(width as usize);
    let bytes = png(width, 1, png::ColorType::Rgba, &data);
    let preview = load_bytes(&bytes).unwrap();
    let Source::Raster(shown) = &preview.source else {
        panic!("expected raster")
    };
    assert_eq!(shown.width, KEEP_MAX);
    assert_eq!(preview.width, width);
    let full = load_full_bytes(&bytes, None).unwrap();
    assert_eq!((full.width, full.height), (width, 1));
    assert_eq!(full.rgba, data);
    assert!(load_full_bytes(b"not an image", None).is_err());
}

#[cfg(windows)]
fn ftyp(major: [u8; 4], compatible: &[[u8; 4]]) -> Vec<u8> {
    let size = 16 + 4 * compatible.len() as u32;
    let mut bytes = size.to_be_bytes().to_vec();
    bytes.extend_from_slice(b"ftyp");
    bytes.extend_from_slice(&major);
    bytes.extend_from_slice(&[0; 4]);
    for brand in compatible {
        bytes.extend_from_slice(brand);
    }
    bytes
}

#[cfg(windows)]
#[test]
fn identifies_heif_family_by_extension_and_file_type_brands() {
    for (name, format) in [
        ("test.AvIf", "AVIF"),
        ("test.HeIc", "HEIC"),
        ("test.HeIf", "HEIF"),
    ] {
        assert_eq!(format_of(Path::new(name)), Some(format));
    }
    for (major, compatible, format) in [
        (*b"mif1", [*b"heic", *b"avif"], "AVIF"),
        (*b"mif1", [*b"heix", *b"mif1"], "HEIC"),
        (*b"msf1", [*b"isom", *b"msf1"], "HEIF"),
        (*b"avis", [*b"msf1", *b"isom"], "AVIF"),
    ] {
        assert_eq!(sniff(&ftyp(major, &compatible)), Some(format));
    }

    let extended_size = b"\0\0\0\x01ftyp\0\0\0\0\0\0\0\x18mif1\0\0\0\0";
    assert_eq!(sniff(extended_size), Some("HEIF"));
    // 256 和 512 字节的 box 会与 ICO/CUR 的短魔数重叠。
    for brands in [60, 124] {
        let bytes = ftyp(*b"mif1", &vec![*b"avif"; brands]);
        assert_eq!(sniff(&bytes), Some("AVIF"));
    }
}

#[cfg(windows)]
#[test]
fn rejects_broken_boxes_and_ignores_bytes_outside_the_brand_table() {
    assert_eq!(sniff(&ftyp(*b"isom", &[*b"mp42"])), None);
    assert_eq!(sniff(b"\0\0\0\x10ftypisomavifheic"), None);
    assert_eq!(sniff(b"\0\0\0\x01ftyp"), None);
    assert_eq!(sniff(b"\0\0\0\x11ftypavif\0\0\0\0\0"), None);
    assert_eq!(sniff(b"\0\0\0\x18ftypavif\0\0\0\0"), None);
}

#[cfg(windows)]
#[test]
fn recognized_avif_with_missing_image_data_reports_the_windows_decoder() {
    let broken = ftyp(*b"avif", &[]);
    assert!(matches!(
        load_bytes(&broken),
        Err(ImageLoadError::WindowsDecode)
    ));
    assert_eq!(
        decoded("broken-avif.png", &broken).unwrap_err(),
        winc_i18n::t!("preview-image-windows-decode-failed")
    );
}

#[test]
fn data_url_decodes_base64_png_svg_and_rejects_non_image_or_invalid() {
    // 1x1 PNG，逗号后含空白仍可正常解码。
    let png_url = "DATA:IMAGE/PNG;BASE64, \
        iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    assert!(is_data_url(png_url));
    let (is_svg, bytes) = decode_data_url(png_url).expect("valid png data url");
    assert!(!is_svg);
    let pic = load_bytes(&bytes).expect("decode 1x1 png");
    assert_eq!((pic.width, pic.height), (1, 1));

    // 非 base64 的百分号编码 SVG data URL。
    let svg_url = "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20width%3D%224%22%20height%3D%224%22%2F%3E";
    assert!(is_data_url(svg_url));
    let (is_svg, bytes) = decode_data_url(svg_url).expect("valid svg data url");
    assert!(is_svg);
    assert!(std::str::from_utf8(&bytes).unwrap().starts_with("<svg"));

    // 非图片类型、缺少逗号或非法 base64 均拒绝。
    assert!(!is_data_url("data:text/plain;base64,SGVsbG8="));
    assert!(!is_data_url("data:image/png;base64"));
    assert!(decode_data_url("data:image/png;base64,***invalid***").is_none());
    assert!(decode_data_url("data:image/png;base64,").is_none());
}

#[test]
fn webp_downsampling_preserves_opaque_and_transparent_pixels() {
    let bytes = include_bytes!("testdata/3000x1.webp");
    let picture = load_bytes(bytes).unwrap();
    assert_eq!((picture.width, picture.height), (3000, 1));
    let raster = raster(&picture);
    assert_eq!(raster.len(), 2560 * 4);
    for (actual, expected) in raster[..3].iter().zip([20_u8, 40, 60]) {
        assert!(actual.abs_diff(expected) <= 8);
    }
    assert_eq!(raster[3], 255);

    // 复制时保留全部像素，插件页面的像素上限仍然生效。
    let full = load_full_bytes(bytes, None).unwrap();
    assert_eq!((full.width, full.height), (3000, 1));
    assert!(load_full_bytes(bytes, Some(2999)).is_err());

    let width = 3000;
    let transparent: Vec<u8> = (0..width).flat_map(|_| [80, 100, 120, 128]).collect();
    let (transparent, _) = shrink_webp(transparent, width as u32, 1, true, KEEP_MAX).unwrap();
    assert_eq!((transparent.width, transparent.height), (2560, 1));
    assert_eq!(&transparent.rgba[..4], &[80, 100, 120, 128]);
}
