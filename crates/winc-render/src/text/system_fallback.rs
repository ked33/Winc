//! Windows 的按需缺字回退：DirectWrite 选择系统字体，返回本地文件供现有 swash 渲染器使用。
//!
//! 不枚举或逐一加载整个字体库，不下载远程字体；系统查询或文件解析失败时保留原有缺字处理。

// DirectWrite 和它的 COM 文本源回调；原始指针仅在本模块使用。
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::null_mut;

use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_READING_DIRECTION, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT,
    DWriteCreateFactory, IDWriteFactory2, IDWriteFontCollection, IDWriteFontFallback,
    IDWriteLocalFontFileLoader, IDWriteNumberSubstitution, IDWriteTextAnalysisSource,
    IDWriteTextAnalysisSource_Impl,
};
use windows::core::{HSTRING, Interface, OutRef, Result, implement};

use super::font_path::FontFile;

/// 每个 `Fonts` 实例惰性创建的系统回退服务，随字体设置重置，不持有任何渲染器指针。
pub(crate) struct SystemFallback {
    fallback: IDWriteFontFallback,
    collection: IDWriteFontCollection,
    locale: Vec<u16>,
    /// 放在最后释放，保持共享工厂存活到其派生接口都已释放。
    _factory: IDWriteFactory2,
}

impl SystemFallback {
    /// 创建系统回退服务；DirectWrite 不可用时返回 `None`，调用方缓存失败结果。
    pub(crate) fn new() -> Option<Self> {
        // SAFETY: 工厂由 DirectWrite 创建并以 COM 引用计数管理，不需要初始化 COM apartment。
        let factory: IDWriteFactory2 =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
        // SAFETY: factory 是有效接口；返回的回退对象拥有自己的引用计数。
        let fallback = unsafe { factory.GetSystemFontFallback() }.ok()?;
        let mut collection = None;
        // SAFETY: collection 是调用期间可写的输出；这里只查询本地系统字体，不启用可下载字体。
        unsafe { factory.GetSystemFontCollection(&mut collection, true) }.ok()?;
        let mut locale = vec![0; 85];
        // SAFETY: locale 提供有效、可写的 UTF-16 缓冲区，长度满足 LOCALE_NAME_MAX_LENGTH。
        let len = unsafe { GetUserDefaultLocaleName(&mut locale) };
        if len > 0 {
            locale.truncate(len as usize);
        } else {
            locale = vec![0];
        }
        Some(Self {
            _factory: factory,
            fallback,
            collection: collection?,
            locale,
        })
    }

    /// 按主字族和语言为字符寻找本地字体。字重由调用方的 `Face::open_at` 调整，避免重复加重。
    ///
    /// 这里只解决字形覆盖，不对阿拉伯文等复杂文字进行整段塑形或双向排版。
    pub(crate) fn find(
        &self,
        c: char,
        family: Option<&str>,
        locale: Option<&str>,
    ) -> Option<FontFile> {
        let text: Vec<u16> = c.encode_utf16(&mut [0; 2]).to_vec();
        let len = text.len() as u32;
        let locale = locale.map_or_else(
            || self.locale.clone(),
            |name| name.encode_utf16().chain(std::iter::once(0)).collect(),
        );
        let source: IDWriteTextAnalysisSource = Source { text, locale }.into();
        let family = HSTRING::from(family.unwrap_or_default());
        let (mut mapped_len, mut font, mut scale) = (0, None, 1.0);
        // SAFETY: source 拥有 UTF-16 文字和语言，直到同步查询返回都有效；包括代理对的完整长度。
        // 所有接口和输出指针都在本次调用期间存活。使用常规字体映射，实际字重沿用现有渲染器。
        unsafe {
            self.fallback.MapCharacters(
                &source,
                0,
                len,
                &self.collection,
                &family,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                &mut mapped_len,
                &mut font,
                &mut scale,
            )
        }
        .ok()?;
        if mapped_len != len {
            return None;
        }
        let font = font?;
        // SAFETY: font 是 MapCharacters 返回的有效本地字体引用。
        let face = unsafe { font.CreateFontFace() }.ok()?;
        let mut count = 0;
        // SAFETY: count 是有效输出；None 只查询所需的文件数。
        unsafe { face.GetFiles(&mut count, None) }.ok()?;
        // swash 读取单个 SFNT/TTC 文件，不支持多文件的旧 Type 1 字体。
        if count != 1 {
            return None;
        }
        let mut files = [None];
        // SAFETY: 已确认文件数是 1，files 恰好有一个可写的 COM 输出槽位。
        unsafe { face.GetFiles(&mut count, Some(files.as_mut_ptr())) }.ok()?;
        let file = files[0].as_ref()?;
        // SAFETY: file 是 face 返回的有效接口；只接受系统本地文件加载器。
        let loader: IDWriteLocalFontFileLoader = unsafe { file.GetLoader() }.ok()?.cast().ok()?;
        let (mut key, mut key_len) = (null_mut(), 0);
        // SAFETY: 输出指针有效；key 的存储属于 file，file 在路径读取完成前保持存活。
        unsafe { file.GetReferenceKey(&mut key, &mut key_len) }.ok()?;
        if key.is_null() || key_len == 0 {
            return None;
        }
        // SAFETY: key 与长度由同一个仍存活的 file 返回，并交给该 file 的加载器读取。
        let path_len = unsafe { loader.GetFilePathLengthFromKey(key, key_len) }.ok()?;
        if path_len == 0 || path_len > 32_767 {
            return None;
        }
        let mut path = vec![0; path_len as usize + 1];
        // SAFETY: key 仍有效，path 容纳 API 请求的路径长度和末尾 NUL。
        unsafe { loader.GetFilePathFromKey(key, key_len, &mut path) }.ok()?;
        // SAFETY: face 是有效接口，GetIndex 不访问调用方内存。
        let index = unsafe { face.GetIndex() };
        Some(FontFile {
            path: PathBuf::from(OsString::from_wide(&path[..path_len as usize])),
            postscript: None,
            index: Some(index),
        })
    }
}

/// 同步 `MapCharacters` 调用的文本源；返回的指针始终指向这个 COM 对象自己拥有的缓冲区。
#[implement(IDWriteTextAnalysisSource)]
struct Source {
    text: Vec<u16>,
    locale: Vec<u16>,
}

#[allow(non_snake_case)]
impl IDWriteTextAnalysisSource_Impl for Source_Impl {
    fn GetTextAtPosition(
        &self,
        position: u32,
        text: *mut *mut u16,
        length: *mut u32,
    ) -> Result<()> {
        if text.is_null() || length.is_null() {
            return Err(E_POINTER.into());
        }
        let position = position as usize;
        if position > self.text.len() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: DirectWrite 提供非空可写输出；本对象拥有返回切片，在查询期间不会修改或释放。
        unsafe {
            *length = (self.text.len() - position) as u32;
            *text = if position == self.text.len() {
                null_mut()
            } else {
                self.text[position..].as_ptr().cast_mut()
            };
        }
        Ok(())
    }

    fn GetTextBeforePosition(
        &self,
        position: u32,
        text: *mut *mut u16,
        length: *mut u32,
    ) -> Result<()> {
        if text.is_null() || length.is_null() {
            return Err(E_POINTER.into());
        }
        if position as usize > self.text.len() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: 输出有效，position 已检查；返回 [0, position) 范围，缓冲区由本对象持有。
        unsafe {
            *length = position;
            *text = if position == 0 {
                null_mut()
            } else {
                self.text.as_ptr().cast_mut()
            };
        }
        Ok(())
    }

    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        // 查询单个字符的字体覆盖，方向不参与布局；不改变渲染器的段落方向。
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    }

    fn GetLocaleName(&self, position: u32, length: *mut u32, locale: *mut *mut u16) -> Result<()> {
        if length.is_null() || locale.is_null() {
            return Err(E_POINTER.into());
        }
        let remaining = self
            .text
            .len()
            .checked_sub(position as usize)
            .ok_or_else(|| windows::core::Error::from(E_INVALIDARG))?;
        // SAFETY: 输出有效；locale 是本对象拥有、以 NUL 结尾的 UTF-16 名称，整个查询期间有效。
        unsafe {
            *length = remaining as u32;
            *locale = self.locale.as_ptr().cast_mut();
        }
        Ok(())
    }

    fn GetNumberSubstitution(
        &self,
        position: u32,
        length: *mut u32,
        substitution: OutRef<IDWriteNumberSubstitution>,
    ) -> Result<()> {
        if length.is_null() {
            return Err(E_POINTER.into());
        }
        let remaining = self
            .text
            .len()
            .checked_sub(position as usize)
            .ok_or_else(|| windows::core::Error::from(E_INVALIDARG))?;
        substitution.write(None)?;
        // SAFETY: DirectWrite 提供的 length 非空且可写，不做数字替换，适用范围为其余文本。
        unsafe { *length = remaining as u32 };
        Ok(())
    }
}
