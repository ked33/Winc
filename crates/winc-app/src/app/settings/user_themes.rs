//! 用户主题文件的入口：在设置中新建主题、打开主题文件编辑。主题目录在配置文件旁边，保存后由
//! 主题目录的监视重新读取，各窗口随之更新。

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use super::*;
use crate::theme::ThemeEntry;

/// 新建主题的文件名（不含扩展名）；已有同名文件时依次加上序号 2、3……
const NEW_THEME_ID: &str = "my-theme";

impl App {
    /// 以 `dark` 外观当前的主题为起点新建一套用户主题，选用它，并在编辑区打开文件。
    ///
    /// 文件写出全部基本颜色，改哪种颜色就改哪一行，保存后即生效。
    pub(in crate::app) fn new_theme(&mut self, dark: bool) {
        let Some(dir) = self.themes_dir() else {
            return;
        };
        let source = &self.themes.list(dark)[self.theme_slot(dark)];
        match create_theme_file(&dir, source) {
            Ok((id, path)) => {
                // 先在本窗口读入新主题再选用；其他窗口由主题目录的监视更新。
                let (themes, _) = crate::theme::Themes::load(Some(&dir));
                self.reload_themes(Arc::new(themes));
                if let Some(index) = self.themes.index_of(dark, &id) {
                    self.set_named_theme(dark, index);
                }
                self.close_settings();
                self.open_path(&path);
            }
            Err(error) => self.notify(
                NoticeKind::Error,
                t!("settings-theme-create-failed", error = error.to_string()),
            ),
        }
    }

    /// 在编辑区打开 `dark` 外观第 `index` 个主题的文件；内置主题没有文件，不做任何事。
    pub(in crate::app) fn edit_theme(&mut self, dark: bool, index: usize) {
        if let Some(path) = self.theme_file(dark, index) {
            self.close_settings();
            self.open_path(&path);
        }
    }

    /// 返回 `dark` 外观第 `index` 个主题的文件；内置主题返回 `None`。
    pub(in crate::app) fn theme_file(&self, dark: bool, index: usize) -> Option<PathBuf> {
        let entry = self.themes.list(dark).get(index)?;
        entry.path().map(Path::to_path_buf)
    }

    /// 返回用户主题目录：配置文件所在目录下的 `themes`；没有配置文件时为 `None`。
    fn themes_dir(&self) -> Option<PathBuf> {
        let config = self.store.config_path.as_deref()?;
        Some(config.parent()?.join("themes"))
    }
}

/// 在 `dir` 中新建以 `source` 为起点的主题文件，返回主题 id 和文件路径。
///
/// 不覆盖已有的文件：从 [`NEW_THEME_ID`] 起依次加序号，直到文件名未被占用。
///
/// # Errors
///
/// 无法创建目录或写入文件时返回错误。
#[allow(
    clippy::disallowed_methods,
    reason = "只访问本机：用户主题存放在本机的配置目录"
)]
fn create_theme_file(dir: &Path, source: &ThemeEntry) -> io::Result<(String, PathBuf)> {
    fs::create_dir_all(dir)?;
    let base = t!("settings-theme-new-name");
    for n in 1.. {
        let (id, name) = match n {
            1 => (NEW_THEME_ID.to_owned(), base.to_owned()),
            n => (format!("{NEW_THEME_ID}-{n}"), format!("{base} {n}")),
        };
        let path = dir.join(format!("{id}.json"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(source.template(&name).as_bytes())?;
                return Ok((id, path));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!("序号用尽之前总能找到未被占用的文件名")
}
