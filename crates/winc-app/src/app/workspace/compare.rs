//! 比较两个文件：文件树中选中的两个文件，或命令行上 `--diff` 给出的文件。
//!
//! 在并排差异标签中打开：左栏是先选中的文件（显示顺序靠前者）或命令行上的第一个文件，右栏是
//! 另一个文件。两侧均按磁盘上的内容比较且只读，不依赖 Git。文件在后台读取和比较，结果由
//! [`App::poll_file_compares`] 打开。

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use winc_editor::diff_view::{DiffSide, DiffView};
use winc_editor::encoding::decode_unknown;
use winc_editor::{LARGE_FILE, display_name, looks_binary};
use winc_i18n::t;

use super::*;
use crate::app::NoticeKind;
use crate::cli::Diff;

/// 比较的来源，决定如何处理结果（见 [`App::poll_file_compares`]）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// 文件树中选中的两个文件：内容相同或读取失败时只显示提示。
    Tree,
    /// 命令行上的 `--diff`：明确要求比较，内容相同时同样打开标签；结果计入 `--wait` 的等待。
    CommandLine,
}

/// 后台比较完成的结果。
struct Compared {
    origin: Origin,
    left: PathBuf,
    right: PathBuf,
    /// 两个文件的差异，或无法比较的原因。
    view: Result<DiffView, String>,
}

/// 两个文件的比较的后台结果通道：发送端交给工作线程，接收端由界面线程轮询。
pub(crate) struct FileCompares {
    results: (mpsc::Sender<Compared>, mpsc::Receiver<Compared>),
}

impl Default for FileCompares {
    fn default() -> Self {
        Self {
            results: mpsc::channel(),
        }
    }
}

/// 返回 `path` 的文本内容用于比较；文件过大、是二进制文件或读取失败时返回提示文字。
///
/// 耗时与文件大小成正比；`path` 是虚拟路径时等待远端的应答，应在后台线程调用。
fn read_for_compare(path: &Path) -> Result<String, String> {
    let name = display_name(path);
    // 先看大小：过大的文件不读进内存。
    if winc_backend::fs::metadata(path).is_ok_and(|m| m.len > LARGE_FILE) {
        return Err(t!("workspace-compare-too-large", name = name));
    }
    let bytes = winc_backend::fs::read(path).map_err(|e| {
        t!(
            "workspace-compare-read-failed",
            name = &*name,
            error = e.to_string()
        )
    })?;
    if bytes.len() as u64 > LARGE_FILE {
        return Err(t!("workspace-compare-too-large", name = name));
    }
    if looks_binary(&bytes) {
        return Err(t!("workspace-compare-binary", name = name));
    }
    Ok(decode_unknown(&bytes).0)
}

/// 返回按磁盘上的内容比较 `left` 与 `right` 的差异，两栏的标题为 `titles`；读取失败时返回
/// 提示文字。
///
/// 读取两个文件，调用条件同 [`read_for_compare`]。
fn compare_view(left: &Path, right: &Path, titles: [String; 2]) -> Result<DiffView, String> {
    let (old, new) = (read_for_compare(left)?, read_for_compare(right)?);
    let language = winc_syntax::detect(&display_name(right));
    let [left_title, right_title] = titles;
    Ok(DiffView::new(
        DiffSide::new(left_title, &old, None, language),
        DiffSide::new(right_title, &new, None, language),
    ))
}

/// 返回比较两个文件时标签的标题，形式为「左 ↔ 右」。
pub(crate) fn compare_title(left: &Path, right: &Path) -> String {
    format!("{} ↔ {}", display_name(left), display_name(right))
}

impl App {
    /// 在后台按磁盘上的内容比较文件 `left` 与 `right`，结果由 [`App::poll_file_compares`] 打开。
    ///
    /// 两个文件可以在远端主机上：读取经连接进行，界面线程不等待。
    pub(in crate::app) fn compare_files(&mut self, left: &Path, right: &Path) {
        let pair = (left.to_path_buf(), right.to_path_buf());
        self.compare_in_background(Origin::Tree, vec![pair]);
    }

    /// 在后台比较命令行上要比较的各对文件 `diffs`，每对一个并排差异标签（见
    /// [`App::poll_file_compares`]）。
    ///
    /// 命令行上明确要求比较：内容相同时同样打开标签，另作提示；读取失败时说明原因，不打开该对的
    /// 标签。`--wait` 等待各对的结果（见 [`App::start_one_off`]）。
    pub(crate) fn open_diffs(&mut self, diffs: &[Diff]) {
        let pairs = diffs.iter().map(|d| (d.left.clone(), d.right.clone()));
        self.compare_in_background(Origin::CommandLine, pairs.collect());
    }

    /// 在一个后台任务中依次比较 `pairs` 中的各对文件，结果按 `pairs` 的顺序送回。
    fn compare_in_background(&mut self, origin: Origin, pairs: Vec<(PathBuf, PathBuf)>) {
        if pairs.is_empty() {
            return;
        }
        let titled: Vec<_> = (pairs.into_iter())
            .map(|(left, right)| {
                let titles = self.compare_titles(&left, &right);
                (left, right, titles)
            })
            .collect();
        let sender = self.disk.compares.results.0.clone();
        self.spawn_then(UserEvent::FilesCompared, move || {
            for (left, right, titles) in titled {
                let view = compare_view(&left, &right, titles);
                let compared = Compared {
                    origin,
                    left,
                    right,
                    view,
                };
                if sender.send(compared).is_err() {
                    return;
                }
            }
        });
    }

    /// 收下后台比较好的两个文件，在并排差异标签中打开。
    ///
    /// 文件树中的两个文件内容相同或读取失败时只显示提示，不打开标签；命令行上的 `--diff` 内容
    /// 相同时同样打开标签，另作提示，读取失败时说明原因。
    pub(in crate::app) fn poll_file_compares(&mut self) {
        while let Ok(compared) = self.disk.compares.results.1.try_recv() {
            let Compared {
                origin,
                left,
                right,
                view,
            } = compared;
            let tree = origin == Origin::Tree;
            let opened = match view {
                Ok(view) if tree && view.is_identical() => {
                    self.flash(identical(&left, &right));
                    None
                }
                Ok(view) => {
                    let same = view.is_identical();
                    let index = self.show_compare(&compare_title(&left, &right), view);
                    if same {
                        self.flash(identical(&left, &right));
                    }
                    Some(self.editor.documents[index].id)
                }
                Err(e) if tree => {
                    self.flash(e);
                    None
                }
                Err(e) => {
                    self.notify(NoticeKind::Warning, e);
                    None
                }
            };
            if !tree {
                self.diff_resolved(opened);
            }
        }
    }

    /// 返回比较 `left` 与 `right` 时两栏的标题：相对于打开的目录的路径，目录外的文件为完整路径。
    fn compare_titles(&self, left: &Path, right: &Path) -> [String; 2] {
        [left, right].map(|path| {
            self.relative_path(path)
                .unwrap_or_else(|| path.to_string_lossy().into_owned())
        })
    }
}

/// 返回 `left` 与 `right` 内容相同的提示。
fn identical(left: &Path, right: &Path) -> String {
    t!(
        "workspace-compare-identical",
        left = display_name(left),
        right = display_name(right)
    )
    .to_owned()
}
