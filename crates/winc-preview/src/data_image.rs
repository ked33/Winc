//! Markdown 内嵌图片的共享来源：解析时生成短键，请求时在后台解码。
//!
//! URI 只在解析时散列；排版、克隆和图片缓存只操作短键和 `Arc`。解码后的压缩图片字节按
//! LRU 保留，所有文档合计最多 64 MiB；查看器保留来源即可在淘汰后重新加载，不必写临时文件。

use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};

use sha2::{Digest, Sha256};

const IMAGE_MAX: usize = 32 << 20;
const CACHE_MAX: usize = 64 << 20;
const INTERN_MAX: usize = 2048;
type DigestKey = [u8; 32];

static SOURCES: LazyLock<Mutex<HashMap<DigestKey, Weak<DataImage>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static BYTES: LazyLock<Mutex<ByteCache>> = LazyLock::new(|| Mutex::new(ByteCache::default()));

/// 图片地址；内嵌图片用短键参与排版，原 URI 由共享来源持有。
#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub struct ImageUrl {
    key: String,
    data: Option<Arc<DataImage>>,
}

impl ImageUrl {
    pub(crate) fn capacity(&self) -> usize {
        self.key.capacity() + self.data.as_ref().map_or(0, |source| source.uri.len())
    }

    /// 文件路径、网络地址或内嵌图片的短资源键。
    pub fn as_str(&self) -> &str {
        &self.key
    }

    /// 内嵌图片的共享来源；普通路径和网络地址为 `None`。
    pub fn data(&self) -> Option<&Arc<DataImage>> {
        self.data.as_ref()
    }
}

impl From<String> for ImageUrl {
    fn from(url: String) -> Self {
        if !url
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
        {
            return Self {
                key: url,
                data: None,
            };
        }
        let digest: DigestKey = Sha256::digest(url.as_bytes()).into();
        let mut sources = SOURCES.lock().unwrap_or_else(|e| e.into_inner());
        let data = match sources.get(&digest).and_then(Weak::upgrade) {
            Some(data) => data,
            None => {
                let prefix = "winc-data-image:";
                let mut key = String::with_capacity(prefix.len() + digest.len() * 2);
                key.push_str(prefix);
                for byte in digest {
                    let _ = write!(key, "{byte:02x}");
                }
                let data = Arc::new(DataImage {
                    key,
                    digest,
                    uri: url.into(),
                    decode: Mutex::new(()),
                    failed: OnceLock::new(),
                });
                if sources.len() >= INTERN_MAX {
                    sources.retain(|_, value| value.strong_count() > 0);
                    // 弱引用索引也有上限；移出索引不会释放仍由文档持有的来源。
                    if sources.len() >= INTERN_MAX
                        && let Some(old) = sources.keys().next().copied()
                    {
                        sources.remove(&old);
                    }
                }
                sources.insert(digest, Arc::downgrade(&data));
                data
            }
        };
        Self {
            key: data.key.clone(),
            data: Some(data),
        }
    }
}

impl From<&str> for ImageUrl {
    fn from(url: &str) -> Self {
        url.to_owned().into()
    }
}

impl Deref for ImageUrl {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.as_str()
    }
}

impl fmt::Display for ImageUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl PartialEq<str> for ImageUrl {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for ImageUrl {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// 可跨预览和图片标签共享的内嵌图片来源。
///
/// 不持有解码后的像素；压缩字节由有界共享缓存持有。来源存活期间记住错误，避免每帧重试。
pub struct DataImage {
    key: String,
    digest: DigestKey,
    uri: Arc<str>,
    decode: Mutex<()>,
    failed: OnceLock<String>,
}

impl DataImage {
    /// 稳定的内容键，不含 base64 正文。
    pub fn key(&self) -> &str {
        &self.key
    }

    /// 原始 data URI，供插件页面按自身的格式和大小限制解析。
    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// 解码压缩图片字节；应在后台线程调用。缓存命中时只增加 `Arc` 引用。
    ///
    /// # Errors
    ///
    /// 不是 `image/*;base64`、编码非法或压缩字节超过 32 MiB 时返回原因。
    pub fn bytes(&self) -> Result<Arc<[u8]>, String> {
        let _decoding = self.decode.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(error) = self.failed.get() {
            return Err(error.clone());
        }
        if let Some(bytes) = BYTES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&self.digest)
        {
            return Ok(bytes);
        }
        match decode_uri(&self.uri, IMAGE_MAX) {
            Ok(bytes) => {
                let bytes: Arc<[u8]> = bytes.into();
                BYTES.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    self.digest,
                    bytes.clone(),
                    CACHE_MAX,
                );
                Ok(bytes)
            }
            Err(error) => {
                let _ = self.failed.set(error.clone());
                Err(error)
            }
        }
    }

    /// MIME 声明是否为 SVG；调用方仍需校验实际内容。
    pub fn is_svg(&self) -> bool {
        self.media().eq_ignore_ascii_case("image/svg+xml")
    }

    /// MIME 对应的建议扩展名；真正解码时按图片内容识别。
    pub fn extension(&self) -> &'static str {
        let media = self.media();
        if media.eq_ignore_ascii_case("image/svg+xml") {
            "svg"
        } else if media.eq_ignore_ascii_case("image/jpeg") {
            "jpg"
        } else if media.eq_ignore_ascii_case("image/gif") {
            "gif"
        } else if media.eq_ignore_ascii_case("image/webp") {
            "webp"
        } else if media.eq_ignore_ascii_case("image/avif") {
            "avif"
        } else if media.eq_ignore_ascii_case("image/heic") {
            "heic"
        } else if media.eq_ignore_ascii_case("image/heif") {
            "heif"
        } else if media.eq_ignore_ascii_case("image/bmp") {
            "bmp"
        } else if media.eq_ignore_ascii_case("image/x-icon")
            || media.eq_ignore_ascii_case("image/vnd.microsoft.icon")
        {
            "ico"
        } else if media.eq_ignore_ascii_case("image/png") {
            "png"
        } else {
            "bin"
        }
    }

    /// 图片标签和另存对话框的建议名称。
    pub fn name(&self) -> &'static str {
        match self.extension() {
            "svg" => "image.svg",
            "jpg" => "image.jpg",
            "gif" => "image.gif",
            "webp" => "image.webp",
            "avif" => "image.avif",
            "heic" => "image.heic",
            "heif" => "image.heif",
            "bmp" => "image.bmp",
            "ico" => "image.ico",
            "png" => "image.png",
            _ => "image.bin",
        }
    }

    fn media(&self) -> &str {
        self.uri
            .get(5..)
            .unwrap_or("")
            .split([';', ','])
            .next()
            .unwrap_or("")
    }
}

impl fmt::Debug for DataImage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DataImage")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl PartialEq for DataImage {
    fn eq(&self, other: &Self) -> bool {
        self.digest == other.digest
    }
}
impl Eq for DataImage {}
impl Hash for DataImage {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.digest.hash(state);
    }
}

#[derive(Default)]
struct ByteCache {
    entries: HashMap<DigestKey, (Arc<[u8]>, u64)>,
    size: usize,
    clock: u64,
}

impl ByteCache {
    fn get(&mut self, key: &DigestKey) -> Option<Arc<[u8]>> {
        let (bytes, touched) = self.entries.get_mut(key)?;
        self.clock += 1;
        *touched = self.clock;
        Some(bytes.clone())
    }

    fn insert(&mut self, key: DigestKey, bytes: Arc<[u8]>, limit: usize) {
        if let Some((old, _)) = self.entries.remove(&key) {
            self.size -= old.len();
        }
        while self.size + bytes.len() > limit || self.entries.len() >= INTERN_MAX {
            let Some(old) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, touched))| touched)
                .map(|(key, _)| *key)
            else {
                break;
            };
            if let Some((bytes, _)) = self.entries.remove(&old) {
                self.size -= bytes.len();
            }
        }
        if bytes.len() <= limit {
            self.clock += 1;
            self.size += bytes.len();
            self.entries.insert(key, (bytes, self.clock));
        }
    }
}

fn invalid() -> String {
    "Invalid base64 image data URL".to_owned()
}

fn decode_uri(uri: &str, limit: usize) -> Result<Vec<u8>, String> {
    let (meta, payload) = uri
        .get(5..)
        .and_then(|s| s.split_once(','))
        .ok_or_else(invalid)?;
    let mut fields = meta.split(';');
    let media = fields.next().unwrap_or("");
    if !media
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case("image/"))
        || !fields
            .next_back()
            .is_some_and(|s| s.eq_ignore_ascii_case("base64"))
    {
        return Err(invalid());
    }
    if !payload.contains('%') {
        return decode_base64(payload, limit);
    }
    // URL 中的 +、/、= 可以百分号转义；普通 base64 不走此分配路径。
    let encoded_max = encoded_limit(limit);
    if payload.len() > encoded_max.saturating_mul(3) {
        return Err(winc_i18n::t!("preview-image-too-large").to_owned());
    }
    let mut unescaped = Vec::with_capacity(payload.len().min(encoded_max));
    let mut input = payload.bytes();
    while let Some(byte) = input.next() {
        let byte = if byte == b'%' {
            let hex = |byte: u8| match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            };
            let high = input.next().and_then(hex).ok_or_else(invalid)?;
            let low = input.next().and_then(hex).ok_or_else(invalid)?;
            high * 16 + low
        } else {
            byte
        };
        if unescaped.len() >= encoded_max {
            return Err(winc_i18n::t!("preview-image-too-large").to_owned());
        }
        unescaped.push(byte);
    }
    let payload = std::str::from_utf8(&unescaped).map_err(|_| invalid())?;
    decode_base64(payload, limit)
}

fn encoded_limit(limit: usize) -> usize {
    let encoded_max = limit.div_ceil(3).saturating_mul(4);
    encoded_max
        .saturating_add(encoded_max / 8)
        .saturating_add(16)
}

fn decode_base64(payload: &str, limit: usize) -> Result<Vec<u8>, String> {
    // 分配前同时限制输入长度和最大输出；空白也计入输入上限，避免畸形文本放大扫描工作。
    if payload.len() > encoded_limit(limit) {
        return Err(winc_i18n::t!("preview-image-too-large").to_owned());
    }
    let count = payload.bytes().filter(|b| !b.is_ascii_whitespace()).count();
    let groups = count / 4;
    let remainder = count % 4;
    if remainder == 1 || count == 0 {
        return Err(invalid());
    }
    let padding = payload
        .bytes()
        .rev()
        .filter(|b| !b.is_ascii_whitespace())
        .take_while(|b| *b == b'=')
        .count();
    if padding > 2 || (padding > 0 && remainder != 0) {
        return Err(invalid());
    }
    let size = groups
        .saturating_mul(3)
        .saturating_add(remainder.saturating_sub(1))
        .saturating_sub(padding);
    if size > limit {
        return Err(winc_i18n::t!("preview-image-too-large").to_owned());
    }
    let mut out = Vec::with_capacity(size);
    let (mut acc, mut bits, mut ended) = (0u32, 0u32, false);
    for byte in payload.bytes().filter(|b| !b.is_ascii_whitespace()) {
        if byte == b'=' {
            ended = true;
            continue;
        }
        if ended {
            return Err(invalid());
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(invalid()),
        };
        acc = (acc << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            if out.len() >= size {
                return Err(invalid());
            }
            out.push((acc >> bits) as u8);
        }
    }
    if out.len() != size || (bits > 0 && acc & ((1 << bits) - 1) != 0) {
        return Err(invalid());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_image_mime_types_provide_names_for_original_bytes() {
        for (media, extension, name) in [
            ("image/AVIF", "avif", "image.avif"),
            ("image/Heic", "heic", "image.heic"),
            ("image/Heif", "heif", "image.heif"),
        ] {
            let url = ImageUrl::from(format!("data:{media};base64,AA=="));
            let source = url.data().unwrap();
            assert_eq!(source.extension(), extension);
            assert_eq!(source.name(), name);
        }
    }

    #[test]
    fn strict_base64_accepts_padding_and_rejects_trailing_data() {
        for (encoded, bytes) in [
            ("Zg==", b"f".as_slice()),
            ("Zm8=", b"fo"),
            ("Zm9v", b"foo"),
            ("Zg", b"f"),
            ("Zm8", b"fo"),
            (" Zm\r\n9v\t", b"foo"),
        ] {
            assert_eq!(decode_base64(encoded, 3).unwrap(), bytes);
        }
        for encoded in [
            "Z", "Zg=", "Zg===", "Zg==AAAA", "Z=g=", "Zh==", "Zm9=", "====", "Zm-v", "",
        ] {
            assert!(decode_base64(encoded, 64).is_err(), "{encoded}");
        }
        assert!(decode_base64("Zm9v", 2).is_err());
        assert!(decode_uri("data:text/plain;base64,Zg==", 1).is_err());
        assert!(decode_uri("data:image/png,Zg==", 1).is_err());
        assert_eq!(
            decode_uri("data:image/png;charset=utf-8;base64,Zg==", 1).unwrap(),
            b"f"
        );
        assert_eq!(
            decode_uri("data:image/png;base64,%2B%2F8%3D", 2).unwrap(),
            [251, 255]
        );
        for escaped in ["Zg%3", "Zg%xx", "Zg%3D%3DAAAA", "Zg%FF"] {
            assert!(decode_uri(&format!("data:image/png;base64,{escaped}"), 8).is_err());
        }
    }

    #[test]
    fn identical_sources_share_short_keys_and_decoded_bytes() {
        let a = ImageUrl::from("data:image/png;base64,Zm9v");
        let b = ImageUrl::from("data:image/png;base64,Zm9v");
        assert_eq!(
            a.as_str(),
            "winc-data-image:0e8e81cdd22bfb5c6f75b7baa9603806c0b24d555ab16d47386292a920db4709"
        );
        assert!(Arc::ptr_eq(a.data().unwrap(), b.data().unwrap()));
        let first = a.data().unwrap().bytes().unwrap();
        let second = b.data().unwrap().bytes().unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_ne!(a, ImageUrl::from("data:image/png;base64,YmFy"));
    }

    #[test]
    fn cache_evicts_least_recently_used_and_keeps_external_owners() {
        let mut cache = ByteCache::default();
        let a: Arc<[u8]> = Arc::from(b"a".as_slice());
        cache.insert([1; 32], a.clone(), 2);
        cache.insert([2; 32], Arc::from(b"b".as_slice()), 2);
        assert!(cache.get(&[1; 32]).is_some());
        cache.insert([3; 32], Arc::from(b"c".as_slice()), 2);
        assert!(cache.get(&[2; 32]).is_none());
        assert_eq!(&*a, b"a");
        assert_eq!(cache.size, 2);
    }

    #[test]
    fn source_reloads_after_compressed_bytes_are_evicted() {
        let url = ImageUrl::from("data:image/png;name=reloading;base64,cmVsb2Fk");
        let source = url.data().unwrap();
        let before = source.bytes().unwrap();
        {
            let mut cache = BYTES.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((old, _)) = cache.entries.remove(&source.digest) {
                cache.size -= old.len();
            }
        }
        let after = source.bytes().unwrap();
        assert_eq!(&*after, b"reload");
        assert!(!Arc::ptr_eq(&before, &after));
    }

    #[test]
    fn markdown_html_reveal_and_local_reparse_preserve_sources() {
        use crate::markdown::{self, Block};

        let uri = "data:image/png;base64,Zm9v";
        // 与用户的 Markdown 写法相同：闭括号单独占一行。
        let source = format!("before\n\n![x]({uri}\n)\n\nafter\n");
        let mut parsed = markdown::parse(&source);
        let mut urls = Vec::new();
        parsed.visit_image_urls(|url| urls.push(url.clone()));
        assert_eq!(urls.len(), 1);
        let original = urls.pop().unwrap();
        assert_eq!(&*original.data().unwrap().bytes().unwrap(), b"foo");

        let revealed = markdown::reveal::reveal(&format!("![x]({uri}\n)"), None, None);
        let Block::Paragraph(inline) = revealed else {
            panic!("expected image paragraph")
        };
        assert!(Arc::ptr_eq(
            inline.images[0].url.data().unwrap(),
            original.data().unwrap()
        ));

        let at = source.find("Zm9v").unwrap();
        let next = source.replacen("Zm9v", "YmFy", 1);
        assert!(
            parsed
                .reparse_local(
                    (at..at + 4, at..at + 4),
                    (next.len(), usize::MAX),
                    |at| next[..at].bytes().filter(|b| *b == b'\n').count(),
                    |range| next[range].to_owned(),
                )
                .is_some()
        );
        assert_eq!(parsed, markdown::parse(&next));
        parsed.visit_image_urls(|url| {
            assert_ne!(url, &original);
            assert_eq!(&*url.data().unwrap().bytes().unwrap(), b"bar");
        });

        let html = markdown::parse(&format!(
            "<picture>\n<source media=\"(prefers-color-scheme: dark)\" srcset=\"data:image/png;base64,YmFy 1x\">\n<img src=\"{uri}\">\n</picture>\n"
        ));
        let mut bytes = Vec::new();
        html.visit_image_urls(|url| bytes.push(url.data().unwrap().bytes().unwrap()));
        assert_eq!(bytes.len(), 2);
        assert_eq!(&*bytes[0], b"foo");
        assert_eq!(&*bytes[1], b"bar");
    }
}
