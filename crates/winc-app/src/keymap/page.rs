//! 设置里「快捷键」一页的行：同一个命令的几个键合成一行，按名字和按键搜索。

use std::sync::Arc;

use super::*;

/// 「快捷键」页中一行所属的对象。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowId {
    /// 内置命令。
    Action(Action),
    /// 当前窗口插件快捷键行列表中的第几行。
    Plugin(usize),
}

/// 「快捷键」页的一行：一个命令在一个生效范围内的全部键。
///
/// 同一命令在不同范围内的键不同时，分成多行（例如复制路径在编辑区与非编辑区的键不同）；键
/// 相同时合并为一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// 这一行所属的对象。
    pub id: RowId,
    /// 这一行的生效范围。
    pub when: When,
    /// 该命令在此范围内的键的显示文字；没有键时为空。
    pub keys: Vec<String>,
    /// 插件行的标题，内置命令的行为 `None`，标题随界面语言取自命令。
    pub title: Option<Arc<str>>,
}

impl Row {
    /// 返回这一行的标题。
    pub fn title(&self) -> &str {
        match (self.id, &self.title) {
            (_, Some(title)) => title,
            (RowId::Action(action), None) => action.title(),
            (RowId::Plugin(_), None) => "",
        }
    }

    /// 返回内置命令的行所属的命令。
    pub fn action(&self) -> Option<Action> {
        match self.id {
            RowId::Action(action) => Some(action),
            RowId::Plugin(_) => None,
        }
    }
}

/// 返回按键 `keys` 在 `os` 上的显示文字，两段组合键的两段之间用空格连接。
pub fn keys_label((first, second): Keys, os: Os) -> String {
    let binding = Binding {
        action: Action::Settings,
        first,
        second,
        when: When::Global,
    };
    binding.label(os)
}

/// 把 `os` 上的绑定表 `table` 按分组列出全部命令的快捷键，没有键的命令也列出。
pub(super) fn rows(table: &[Binding], os: Os) -> Vec<(Group, Vec<Row>)> {
    Group::ALL
        .into_iter()
        .map(|group| {
            let mut rows: Vec<Row> = Vec::new();
            for &action in ACTIONS.iter().filter(|a| a.group() == group) {
                let mut mine: Vec<Row> = Vec::new();
                for b in table.iter().filter(|b| b.action == action) {
                    let label = b.label(os);
                    match mine.iter_mut().find(|r| r.when == b.when) {
                        Some(row) => {
                            if !row.keys.contains(&label) {
                                row.keys.push(label);
                            }
                        }
                        None => mine.push(Row {
                            id: RowId::Action(action),
                            when: b.when,
                            keys: vec![label],
                            title: None,
                        }),
                    }
                }
                // 多个范围内的键相同（查找条和搜索面板的开关）时，只列一行。
                if mine.len() > 1 && mine.iter().all(|r| r.keys == mine[0].keys) {
                    let keys = mine[0].keys.clone();
                    mine = vec![Row {
                        id: RowId::Action(action),
                        when: When::Global,
                        keys,
                        title: None,
                    }];
                }
                if mine.is_empty() {
                    mine.push(Row {
                        id: RowId::Action(action),
                        when: action.unbound_scope(),
                        keys: Vec::new(),
                        title: None,
                    });
                }
                if mine.len() == 1
                    && group.implies_scope()
                    && action.markdown_table_op().is_none()
                    && !matches!(mine[0].when, When::EditorText | When::Markdown)
                {
                    mine[0].when = When::Global;
                }
                rows.extend(mine);
            }
            (group, rows)
        })
        .collect()
}

/// 一次快捷键列表筛选的查询：规范化和完整按键解析在遍历各行之前完成。
///
/// 普通搜索匹配命令的中英文名、别名或键，不区分大小写，按键忽略空格和加号；完整按键查询
/// 还会规范化修饰键的顺序。录制模式只按所录各段的前缀匹配，不匹配命令名称。
pub struct RowQuery<'a> {
    query: &'a str,
    lower: String,
    keys: String,
    strokes: Option<(String, Option<String>)>,
    recorded: bool,
    os: Os,
}

impl<'a> RowQuery<'a> {
    /// 准备查询；录制模式只按所录各段的前缀匹配。
    pub fn new(query: &'a str, os: Os, recorded: bool) -> Self {
        let query = query.trim();
        let ordinary = !recorded && !query.is_empty();
        let strokes = if ordinary {
            parse_spec(query)
                .filter(|(first, _)| first.key != KeyCode::Tap)
                .map(|(first, second)| (first.label(os), second.map(|stroke| stroke.label(os))))
        } else {
            None
        };
        Self {
            query,
            lower: if ordinary {
                query.to_lowercase()
            } else {
                String::new()
            },
            keys: if ordinary {
                normalize_keys(query, os)
            } else {
                String::new()
            },
            strokes,
            recorded,
            os,
        }
    }

    /// 当前行是否匹配查询；完整按键查询忽略修饰键顺序，其余输入保留文字匹配。
    pub fn matches(&self, row: &Row) -> bool {
        if self.query.is_empty() {
            return true;
        }
        if self.recorded {
            return row.keys.iter().any(|key| {
                let mut strokes = key.split(' ');
                self.query
                    .split(' ')
                    .all(|wanted| strokes.next() == Some(wanted))
            });
        }
        let action = row.action();
        if [row.title(), action.map_or("", Action::english)]
            .into_iter()
            .chain(action.map_or(&[][..], Action::aliases).iter().copied())
            .any(|name| name.to_lowercase().contains(&self.lower))
        {
            return true;
        }
        if let Some((first, second)) = &self.strokes
            && row.keys.iter().any(|key| {
                let mut strokes = key.split(' ');
                strokes.next() == Some(first.as_str())
                    && second
                        .as_deref()
                        .is_none_or(|second| strokes.next() == Some(second))
            })
        {
            return true;
        }
        !self.keys.is_empty()
            && row
                .keys
                .iter()
                .any(|key| normalize_keys(key, self.os).contains(&self.keys))
    }
}

/// 返回当前键位表中名称或键与 `query` 相符的命令个数（见 [`RowQuery::matches`]）；`query` 为空时为 0。
pub fn count_matches(query: &str) -> usize {
    if query.trim().is_empty() {
        return 0;
    }
    let rows = super::current_rows();
    let all = rows.iter().flat_map(|(_, rows)| rows);
    let query = RowQuery::new(query, Os::CURRENT, false);
    all.filter(|row| query.matches(row)).count()
}

/// 把键规范化后再比较：转小写，去掉空格和加号，macOS 上把 cmd、shift 等词换成对应符号。
fn normalize_keys(text: &str, os: Os) -> String {
    let mut out = String::new();
    for word in text
        .to_lowercase()
        .split(|c: char| c.is_whitespace() || c == '+')
    {
        let word = match (os, word) {
            (Os::Mac, "cmd" | "command" | "meta") => "⌘",
            (Os::Mac, "ctrl" | "control") => "⌃",
            (Os::Mac, "alt" | "option" | "opt") => "⌥",
            (Os::Mac, "shift") => "⇧",
            (_, "control") => "ctrl",
            (_, w) => w,
        };
        out.push_str(word);
    }
    out
}
