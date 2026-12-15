//! 按主题保存的颜色覆盖：HEX 校验、序列化，以及只合并用户改过的颜色项。

use std::collections::{BTreeMap, BTreeSet};

use winc_i18n::t;

use crate::json::Json;

#[cfg(test)]
mod tests;

type ThemeColors = BTreeMap<String, BTreeMap<String, u32>>;

/// 解析 `#RRGGBB` 或 `#RRGGBBAA`，返回按 `RRGGBBAA` 排列的颜色；六位颜色补上不透明度 FF。
///
/// 只接受 ASCII 十六进制数字，不忽略空白，不接受省略 `#` 或缩写形式。
pub fn parse_theme_color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let color = u32::from_str_radix(digits, 16).ok()?;
    Some(if digits.len() == 6 {
        (color << 8) | 0xff
    } else {
        color
    })
}

/// 把按 `RRGGBBAA` 排列的颜色写为大写 HEX；完全不透明时省略末尾的 FF。
pub fn format_theme_color(color: u32) -> String {
    if color & 0xff == 0xff {
        format!("#{:06X}", color >> 8)
    } else {
        format!("#{color:08X}")
    }
}

/// 读取主题与颜色键的两层对象；不限制主题名或变量名，以保留新版或外部提供的颜色。
pub(super) fn read(
    value: &Json,
    name: &str,
    problems: &mut crate::problem::Problems<'_>,
) -> ThemeColors {
    let mut result = ThemeColors::new();
    let Some(themes) = value.as_object() else {
        problems.push(t!("config-not-object", name = name));
        return result;
    };
    for (theme, colors) in themes {
        let theme_name = format!("{name}.{theme}");
        if theme.trim().is_empty() {
            problems.push(t!("config-empty", name = name));
            continue;
        }
        let Some(colors) = colors.as_object() else {
            problems.push(t!("config-not-object", name = theme_name));
            continue;
        };
        let mut parsed = BTreeMap::new();
        for (key, value) in colors {
            if key.trim().is_empty() {
                problems.push(t!("config-empty", name = theme_name.as_str()));
                continue;
            }
            let key_name = format!("{theme_name}.{key}");
            let Some(text) = value.as_str() else {
                problems.push(t!("config-not-string", name = key_name));
                continue;
            };
            if let Some(color) = parse_theme_color(text) {
                parsed.insert(key.clone(), color);
            } else {
                problems.push(t!("config-theme-color-invalid", name = key_name));
            }
        }
        if !parsed.is_empty() {
            result.insert(theme.clone(), parsed);
        }
    }
    result
}

/// 写出非空的主题；没有覆盖时不写这一项。
pub(super) fn write(colors: &ThemeColors) -> Option<Json> {
    let themes: BTreeMap<_, _> = colors
        .iter()
        .filter(|(_, values)| !values.is_empty())
        .map(|(theme, values)| {
            let values = values
                .iter()
                .map(|(key, color)| (key.clone(), Json::String(format_theme_color(*color))));
            (theme.clone(), Json::object(values))
        })
        .collect();
    (!themes.is_empty()).then_some(Json::Object(themes))
}

/// 相对上次读入的 `base`，把本次改过的颜色合并到磁盘上的 `original`。
///
/// 没改的主题与变量（包括无法解析的未知内容）原样保留。删除只影响那个变量；最后一个变量
/// 被删除时才移除空主题。不能作为对象读取的外部内容，只在必须写入新颜色时替换。
pub(super) fn merge(
    colors: &ThemeColors,
    base: &ThemeColors,
    original: Option<&Json>,
) -> Option<Json> {
    let themes: BTreeSet<_> = colors.keys().chain(base.keys()).collect();
    let mut result = original.cloned();
    for theme in themes {
        let current = colors.get(theme);
        let before = base.get(theme);
        let keys: BTreeSet<_> = current
            .into_iter()
            .flat_map(|values| values.keys())
            .chain(before.into_iter().flat_map(|values| values.keys()))
            .collect();
        for key in keys {
            let current = current.and_then(|values| values.get(key));
            let before = before.and_then(|values| values.get(key));
            if current == before {
                continue;
            }
            if let Some(color) = current {
                let root = object(result.get_or_insert_with(|| Json::Object(BTreeMap::new())));
                let values = object(
                    root.entry(theme.clone())
                        .or_insert_with(|| Json::Object(BTreeMap::new())),
                );
                values.insert(key.clone(), Json::String(format_theme_color(*color)));
            } else if let Some(Json::Object(root)) = &mut result {
                if let Some(Json::Object(values)) = root.get_mut(theme) {
                    values.remove(key);
                    if values.is_empty() {
                        root.remove(theme);
                    }
                }
                if root.is_empty() {
                    result = None;
                }
            }
        }
    }
    result
}

/// 返回可写的对象；写入新颜色时，原值不是对象则从空对象开始。
fn object(value: &mut Json) -> &mut BTreeMap<String, Json> {
    if !matches!(value, Json::Object(_)) {
        *value = Json::Object(BTreeMap::new());
    }
    match value {
        Json::Object(values) => values,
        _ => unreachable!("已将值设为对象"),
    }
}
