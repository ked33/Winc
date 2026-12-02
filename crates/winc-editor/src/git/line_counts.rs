//! 有变化的文件的文本增删行数（`git diff --numstat`），供提交视图显示。
//!
//! 统计要读取并比较每个改动文件的内容，比读状态慢得多，因此与 [`Git::status`] 分开：调用方
//! 先显示状态，再在后台统计。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::*;

/// 有变化的文件多于该数目时不统计增删行数：统计要读取并比较每个文件的内容，耗时与改动的总量
/// 成正比，而这么多文件逐个看行数已没有意义。
const LINE_COUNT_FILES: usize = 1_000;

/// 统计增删行数时，大于该大小的文件按二进制处理、不计行数（`core.bigFileThreshold`）。
const LINE_COUNT_BIG_FILE: &str = "core.bigFileThreshold=1m";

/// 工作区与暂存区各文件的文本增删行数（`git diff --numstat`），由 [`Git::line_counts`] 统计。
///
/// 按文件绝对路径索引；二进制文件、冲突文件、未跟踪文件与无文本行变更（`+0 −0`）不记入。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineCounts {
    /// 已暂存的变更行数：暂存区相对 `HEAD`（尚无提交时相对空树）。
    pub staged: HashMap<PathBuf, (usize, usize)>,
    /// 未暂存的变更行数：工作区相对暂存区。
    pub unstaged: HashMap<PathBuf, (usize, usize)>,
    /// 部分暂存文件相对 `HEAD`（尚无提交时相对空树）的净变更行数；仅暂存或仅未暂存的
    /// 文件在勾选式视图下直接取 `staged` 或 `unstaged`。
    pub combined: HashMap<PathBuf, (usize, usize)>,
}

impl LineCounts {
    /// 返回文件 `entry` 在暂存区中的变更行数（`HEAD → 暂存区`）；无文本行变更时为 `None`。
    pub fn staged_of(&self, entry: &Entry) -> Option<(usize, usize)> {
        if entry.conflicted() || entry.staged.is_none() {
            return None;
        }
        self.staged.get(&entry.path).copied()
    }

    /// 返回文件 `entry` 在工作区中未暂存的变更行数（`暂存区 → 工作区`）；未跟踪、冲突或无
    /// 文本行变更时为 `None`。
    pub fn unstaged_of(&self, entry: &Entry) -> Option<(usize, usize)> {
        if entry.conflicted() || entry.untracked() || entry.unstaged.is_none() {
            return None;
        }
        self.unstaged.get(&entry.path).copied()
    }

    /// 返回文件 `entry` 相对 `HEAD` 的净变更行数（勾选式视图）；未跟踪、冲突或无文本行
    /// 变更时为 `None`。
    pub fn whole_of(&self, entry: &Entry) -> Option<(usize, usize)> {
        if entry.conflicted() || entry.untracked() {
            return None;
        }
        match (entry.staged.is_some(), entry.unstaged.is_some()) {
            (true, true) => self.combined.get(&entry.path).copied(),
            (true, false) => self.staged.get(&entry.path).copied(),
            (false, true) => self.unstaged.get(&entry.path).copied(),
            (false, false) => None,
        }
    }
}

impl Git {
    /// 统计 `status` 中已跟踪文件的文本增删行数（`git diff --numstat -z`），应在后台线程调用。
    ///
    /// 只比较 `status` 列出的文件，大于 1 MB 的文件不计；有变化的已跟踪文件多于 1000 个时不统计，
    /// 返回空结果。失败或取消时返回已统计的部分。
    pub fn line_counts(&self, root: &Path, status: &Status, cancel: &Cancel) -> LineCounts {
        let mut staged_paths = Vec::new();
        let mut unstaged_paths = Vec::new();
        let mut partial = Vec::new();
        let tracked = |e: &&Entry| !e.conflicted() && !e.untracked();
        if status.entries.iter().filter(tracked).count() > LINE_COUNT_FILES {
            return LineCounts::default();
        }
        for entry in status.entries.iter().filter(tracked) {
            // 改名的两个路径都要列出，`git` 才能把两者配成一对。
            let paths = std::iter::once(&entry.path).chain(&entry.from);
            if entry.staged.is_some() {
                staged_paths.extend(paths.clone().cloned());
            }
            if entry.unstaged.is_some() {
                unstaged_paths.push(entry.path.clone());
            }
            if entry.staged.is_some() && entry.unstaged.is_some() {
                partial.extend(paths.cloned());
            }
        }
        let head = status.oid.is_some();
        let (staged, unstaged, mut combined) = std::thread::scope(|scope| {
            let staged = (!staged_paths.is_empty()).then(|| {
                let paths = &staged_paths;
                scope.spawn(move || self.numstat(root, &["--cached", "-M"], paths, cancel))
            });
            let unstaged = (!unstaged_paths.is_empty()).then(|| {
                let paths = &unstaged_paths;
                scope.spawn(move || self.numstat(root, &[], paths, cancel))
            });
            let combined = (!partial.is_empty()).then(|| {
                let paths = &partial;
                scope.spawn(move || self.numstat_against_head(root, head, paths, cancel))
            });
            let take = |h: Option<
                std::thread::ScopedJoinHandle<'_, HashMap<PathBuf, (usize, usize)>>,
            >| { h.and_then(|h| h.join().ok()).unwrap_or_default() };
            (take(staged), take(unstaged), take(combined))
        });
        // 暂存区改名并在工作区删除（RD）时，`git diff HEAD` 报旧路径的删除行数；映射到条目路径。
        for entry in &status.entries {
            if entry.staged == Some(Change::Renamed)
                && entry.unstaged == Some(Change::Deleted)
                && !combined.contains_key(&entry.path)
                && let Some(from) = &entry.from
                && !status.entries.iter().any(|e| &e.path == from)
                && let Some(&counts) = combined.get(from)
            {
                combined.insert(entry.path.clone(), counts);
            }
        }
        LineCounts {
            staged,
            unstaged,
            combined,
        }
    }

    /// 运行 `git diff <extra> --numstat -z -- <paths>`（分批）并解析各文件的增删行数。
    fn numstat(
        &self,
        root: &Path,
        extra: &[&str],
        paths: &[PathBuf],
        cancel: &Cancel,
    ) -> HashMap<PathBuf, (usize, usize)> {
        let mut stats = HashMap::new();
        for batch in path_batches(root, paths) {
            if cancel.is_cancelled() {
                break;
            }
            let mut command = self.command(root);
            command.args([
                "-c",
                LINE_COUNT_BIG_FILE,
                "diff",
                "--numstat",
                "-z",
                "--no-textconv",
                "--no-ext-diff",
                "--ignore-submodules=dirty",
            ]);
            command.args(extra).arg("--").args(batch);
            if let Ok(stdout) = self.run(&mut command, STATUS_TIMEOUT, cancel) {
                stats.extend(parse_numstat(&stdout, root));
            }
        }
        stats
    }

    /// 读取 `paths` 相对 `HEAD`（尚无提交时相对空树）的文本增删行数。
    fn numstat_against_head(
        &self,
        root: &Path,
        has_head: bool,
        paths: &[PathBuf],
        cancel: &Cancel,
    ) -> HashMap<PathBuf, (usize, usize)> {
        if has_head {
            return self.numstat(root, &["-M", "HEAD"], paths, cancel);
        }
        let mut command = self.command(root);
        command.args(["hash-object", "-t", "tree", "--stdin"]);
        let Ok(stdout) = self.run(&mut command, SHOW_TIMEOUT, cancel) else {
            return HashMap::new();
        };
        let empty = String::from_utf8_lossy(&stdout).trim().to_owned();
        if empty.is_empty() {
            return HashMap::new();
        }
        self.numstat(root, &["-M", empty.as_str()], paths, cancel)
    }
}

#[cfg(test)]
mod tests;
