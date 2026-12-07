//! 文件树只显示 Winc 识别的文本文件：复用语言元数据，补充没有高亮规则的纯文本格式。

use std::sync::LazyLock;

/// 没有语法高亮、但明确属于纯文本的扩展名。
const PLAIN_EXTENSIONS: &[&str] = &["ipr", "text", "txt"];

/// 无扩展名的常见纯文本文档，按 ASCII 字典序排列，匹配时忽略大小写。
const PLAIN_NAMES: &[&str] = &[
    "authors",
    "changelog",
    "changes",
    "copying",
    "copyright",
    "install",
    "license",
    "notice",
    "readme",
    "todo",
];

/// 只初始化一次；语言表新增类型后，文件树自动识别。每次列目录不再逐语言扫描。
static TEXT_FILES: LazyLock<TextFiles> = LazyLock::new(TextFiles::new);

struct TextFiles {
    extensions: Vec<&'static str>,
    names: Vec<&'static str>,
    prefixes: Vec<&'static str>,
}

impl TextFiles {
    fn new() -> Self {
        let mut files = Self {
            extensions: PLAIN_EXTENSIONS.to_vec(),
            names: Vec::new(),
            prefixes: Vec::new(),
        };
        for language in winc_syntax::languages() {
            files.extensions.extend_from_slice(language.extensions);
            files.names.extend_from_slice(language.file_names);
            files.prefixes.extend_from_slice(language.name_prefixes);
        }
        for list in [&mut files.extensions, &mut files.names, &mut files.prefixes] {
            list.sort_unstable();
            list.dedup();
        }
        files
    }
}

/// 列表为小写 ASCII 并已排序；二分查找时折叠大小写，不分配临时字符串。
fn contains_ignore_case(sorted: &[&str], value: &str) -> bool {
    sorted
        .binary_search_by(|candidate| {
            candidate
                .bytes()
                .cmp(value.bytes().map(|b| b.to_ascii_lowercase()))
        })
        .is_ok()
}

/// 只检查文件名，不打开文件。未知类型不因语言识别回退到纯文本而被放行。
pub(super) fn supported_text_file(name: &str) -> bool {
    let files = &*TEXT_FILES;
    if files.names.binary_search(&name).is_ok()
        || contains_ignore_case(PLAIN_NAMES, name)
        || files.prefixes.iter().any(|prefix| name.starts_with(prefix))
    {
        return true;
    }
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    contains_ignore_case(&files.extensions, extension)
        || winc_syntax::has_extension_language(name)
        // 与语法识别一致：轮转日志的末段可以是序号或日期。
        || !extension.is_empty()
            && extension.bytes().all(|b| b.is_ascii_digit() || b == b'-')
            && stem
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("log"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_known_text_names_and_rejects_unknown_or_packaged_formats() {
        assert!(PLAIN_NAMES.windows(2).all(|pair| pair[0] < pair[1]));
        for name in [
            "notes.TXT",
            "notes.text",
            "project.ipr",
            "README",
            "License",
            "archive.rar.txt",
            "main.RS",
            "script.PS1",
            "image.svg",
            "Cargo.lock",
            "Makefile",
            ".gitignore",
            ".env",
            ".env.local",
            "Dockerfile.dev",
            "server.LOG.1",
            "server.log.2026-12-02",
        ] {
            assert!(supported_text_file(name), "{name}");
        }
        for name in [
            "map.emmx",
            "map.XMIND",
            "a.rar",
            "包.ZiP",
            ".setup.eXe",
            "backup.tar.GZ",
            "logo.PNG",
            "document.pdf",
            "custom.未知",
            "custom.unknown",
            "unknown",
            ".zip",
            "README.xmind",
            "server.log.zip",
            "server.log.",
            "",
        ] {
            assert!(!supported_text_file(name), "{name}");
        }
    }

    #[test]
    fn includes_all_file_patterns_from_the_language_registry() {
        for language in winc_syntax::languages() {
            for extension in language.extensions {
                assert!(supported_text_file(&format!("file.{extension}")));
                assert!(supported_text_file(&format!(
                    "file.{}",
                    extension.to_ascii_uppercase()
                )));
            }
            for name in language.file_names {
                assert!(supported_text_file(name), "{name}");
            }
            for prefix in language.name_prefixes {
                assert!(supported_text_file(&format!("{prefix}custom")));
            }
        }
    }
}
