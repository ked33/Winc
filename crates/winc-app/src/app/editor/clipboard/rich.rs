//! Windows 的多格式剪贴板。一次打开，只有写入纯文本时清空旧数据。

use clipboard_win::{Clipboard, raw};

const MARKDOWN: &str = "Winc.Markdown.v1";

pub(super) fn write(text: &str, html: &str, markdown: Option<(String, bool)>) -> bool {
    let Ok(_guard) = Clipboard::new_attempts(10) else {
        return false;
    };
    if raw::set_string(text).is_err() {
        return false;
    }
    // 附加格式失败时仍有纯文本。set_html 自动按 UTF-8 字节数写片段头，保留已有格式。
    if let Some(id) = raw::register_format("HTML Format") {
        let _ = raw::set_html(id.get(), html);
    }
    if let Some((source, block)) = markdown
        && let Some(id) = raw::register_format(MARKDOWN)
    {
        let mut data = Vec::with_capacity(source.len() + 2);
        data.push(if block { b'B' } else { b'I' });
        data.extend_from_slice(source.as_bytes());
        data.push(0);
        let _ = raw::set_without_clear(id.get(), &data);
    }
    true
}

pub(super) fn read(text: &str) -> Option<(String, bool)> {
    let id = raw::register_format(MARKDOWN)?.get();
    if !raw::is_format_avail(id) {
        return None;
    }
    let _guard = Clipboard::new_attempts(10).ok()?;
    // 任意程序都能写入注册格式。限制读取长度，检查两次读取之间剪贴板有没有换过。
    if raw::size(id)?.get() as u64 > winc_editor::COPY_LIMIT + 64 {
        return None;
    }
    let mut plain = Vec::new();
    raw::get_string(&mut plain).ok()?;
    if plain != text.as_bytes() {
        return None;
    }
    let mut bytes = Vec::new();
    raw::get_vec(id, &mut bytes).ok()?;
    let (kind, body) = bytes.split_first()?;
    let block = match kind {
        b'B' => true,
        b'I' => false,
        _ => return None,
    };
    let end = body.iter().position(|&b| b == 0)?;
    if end == 0 || end as u64 > winc_editor::COPY_LIMIT {
        return None;
    }
    Some((std::str::from_utf8(&body[..end]).ok()?.to_owned(), block))
}
