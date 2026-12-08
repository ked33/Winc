//! 产品版本号。
//!
//! 版本号写在仓库根目录的 `VERSION` 文件里，编译时嵌入；发布脚本读的是同一个文件
//! （`release/common/version.mjs`）。各 crate 的包版本（`CARGO_PKG_VERSION`）不随发布变化：
//! 包版本参与编译产物的散列，一变所有 crate 都要从头重新编译，旧产物留在 `target` 里。

#[cfg(test)]
mod tests;

/// 产品版本号，例如 `0.1.592`。
pub const VERSION: &str = include_str!("../../../VERSION").trim_ascii();

/// 云构建的提交号与运行编号，用于版本反馈和崩溃日志；普通源码构建返回 `None`。
///
/// 只读取编译时嵌入的元数据，不访问 Git、网络或运行时环境。
pub fn build_label() -> Option<String> {
    label(
        option_env!("WINC_BUILD_COMMIT"),
        option_env!("WINC_BUILD_RUN_NUMBER"),
        option_env!("WINC_BUILD_RUN_ATTEMPT"),
    )
}

fn label(commit: Option<&str>, run: Option<&str>, attempt: Option<&str>) -> Option<String> {
    let commit = commit.filter(|value| {
        (7..=64).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
    })?;
    let mut text = format!("commit {}", &commit[..commit.len().min(12)]);
    let number = |value: &&str| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    if let Some(run) = run.filter(number) {
        text.push_str(&format!(", Actions #{run}"));
        if let Some(attempt) = attempt.filter(number) {
            text.push('.');
            text.push_str(attempt);
        }
    }
    Some(text)
}
