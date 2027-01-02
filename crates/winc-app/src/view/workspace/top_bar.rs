//! 顶栏绘制：标签栏和新建标签按钮，由应用绘制标题栏时两端还有窗口按钮。

use super::sidebar::git_color;
use super::*;
use crate::app::TabHit;
use crate::app::plugins::page_input::is_page;
use crate::app::plugins::sidebar_pages::PageTabIcon;
use winc_core::text::Lines;

impl App {
    /// 终端图标与文件图标占同一列，`icon` 为图标左缘和垂直中线。
    pub(in crate::view) fn draw_editor_terminal_icon(
        &self,
        frame: &mut Frame<'_>,
        document: winc_editor::DocumentId,
        icon: (f32, f32),
        clip: Rect,
    ) {
        terminal::draw_tab_icon(
            self,
            frame,
            self.editor_terminal_icon(document),
            (icon.0 + icons::FILE_WIDTH / 2.0, icon.1),
            self.editor.active().is_some_and(|doc| doc.id == document),
            clip,
        );
    }

    /// 以 `center` 为中心绘制插件页面的标签图标。
    pub(crate) fn draw_page_tab_icon(
        &self,
        frame: &mut Frame<'_>,
        doc: &winc_editor::Document,
        center: (f32, f32),
        color: Color,
        clip: Rect,
    ) {
        match self.page_tab_icon(doc) {
            PageTabIcon::Symbol(symbol) => {
                self.draw_page_tab_symbol(frame, &symbol, center, color, clip);
            }
            PageTabIcon::File(name) => {
                let pos = (center.0 - icons::FILE_WIDTH / 2.0, center.1);
                draw_file_icon(frame, self, pos, name, clip);
            }
        }
    }
}

/// 绘制顶栏：底色与编辑区相同，与下方的代码区之间不绘制分隔线。
///
/// 标签为胶囊形状，一直排到顶栏右端；右端不放按钮。
pub(in crate::view) fn draw_top_bar(app: &mut App, frame: &mut Frame<'_>) {
    draw_tabs(app, frame);
}

/// 绘制顶栏两端的窗口按钮（最小化、最大化或还原、关闭），由应用绘制标题栏时才有。
///
/// 按钮在哪一端、按什么顺序由桌面的设置决定（见 `crate::gnome`），默认都在右端。和顶栏上其他
/// 按钮一样，悬停时铺浅色；关闭按钮悬停时统一使用红底白色图标，不随主题的错误色变化。终端面板在
/// 右边时按钮落在它的标签栏上。
pub(in crate::view) fn draw_window_controls(app: &App, frame: &mut Frame<'_>) {
    use crate::app::WindowControl;
    if app.layout.controls.w <= 0.0 && app.layout.controls_left.w <= 0.0 {
        return;
    }
    let p = &*app.palette;
    let window = app.layout.window;
    for (button, control) in app.window_control_rects() {
        let hovered = app.pointer.hover == Hover::WindowControl(control);
        let close = control == WindowControl::Close;
        let color = if close && hovered {
            frame.rect_clipped(button, RADIUS_ROW, Color::hex(0xE81123), window);
            p.text_on_accent
        } else {
            draw_button(frame, p, button, window, hovered, false);
            if hovered { p.text } else { p.text_muted }
        };
        let at = center(button);
        match control {
            WindowControl::Minimize => icons::minimize(frame, at, 10.0, color, button),
            WindowControl::Maximize => {
                let restore = app.window_maximized();
                icons::maximize(frame, at, 10.0, restore, color, button);
            }
            WindowControl::Close => icons::close(frame, at, 9.0, color, button),
        }
    }
}

/// 标签的宽度和上面显示的文本：文件名；同名文件的标签在名称后加上级目录名以区分。
///
/// 文本放不下时按标签宽度截短。
struct TabLabel {
    /// 标签的宽度（逻辑像素）。
    width: f32,
    /// 截短后的文件名。
    name: String,
    /// 截短后的上级目录名；仅在存在同名标签、且标签里放得下时有值。
    folder: Option<String>,
    /// 名称是否被截短。
    elided: bool,
}

/// 标签文本右侧到标签右沿的宽度（逻辑像素）：文本后的间隔 6、关闭按钮 16、右内边距 6。
pub(in crate::view) const TAB_TAIL: f32 = 6.0 + 16.0 + 6.0;

/// 带图标的标签文字到左沿的距离（逻辑像素）：左内边距、图标和间隔。
pub(in crate::view) const TAB_ICON_INSET: f32 = 10.0 + icons::FILE_WIDTH + 7.0;

/// 标签中除文本以外的部分的宽度（逻辑像素）。
const TAB_CHROME: f32 = TAB_ICON_INSET + TAB_TAIL;

/// 文件名与上级目录名之间的间距（逻辑像素）。
const TAB_FOLDER_GAP: f32 = 6.0;

/// 上级目录名最多占文本区宽度的比例，文件名优先显示。
const TAB_FOLDER_SHARE: f32 = 0.4;

/// 上级目录名截短后的最小宽度（逻辑像素）；文件名之后剩下的不够该宽度时不显示目录名。
const TAB_FOLDER_MIN: f32 = 24.0;

/// 只保留放得下的完整字素，不添加省略号；文档中的原始标题仍完整保留。
fn clip_tab_text<'a>(frame: &mut Frame<'_>, text: &'a str, size: f32, max: f32) -> &'a str {
    let font = Font::ui(size);
    let max = max.max(0.0);
    if text.is_empty() || frame.measure(font, text) <= max {
        return text;
    }
    let ends: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    let fit = ends.partition_point(|&end| frame.measure(font, &text[..end]) <= max);
    &text[..ends[fit.saturating_sub(1)]]
}

/// 用户显式设置的最大宽度；零和未设置均表示不限制。
fn tab_max_width(app: &App) -> Option<f32> {
    app.config
        .tab_max_width
        .filter(|&width| width > 0)
        .map(|width| (width as f32).max(TAB_WIDTH_MIN))
}

/// 标签栏两端内容被裁掉时，渐隐区域的宽度（逻辑像素）。
pub(in crate::view) const TAB_FADE: f32 = 24.0;

/// 相邻标签之间竖线的高度（逻辑像素），为标签高度的一半，在标签内垂直居中。
const TAB_DIVIDER: f32 = 14.0;

/// 返回标签宽度，以及是否可直接显示完整的文件名和目录名。
fn tab_label_width(
    name: f32,
    folder: Option<f32>,
    widest: f32,
    locked: Option<f32>,
) -> (f32, bool) {
    if let Some(width) = locked {
        return (width, false);
    }

    // 用双精度求和后再向上取整，避免总宽度先舍入到比实际所需更小的整数。
    let mut width = f64::from(TAB_CHROME) + f64::from(name);
    if let Some(folder) = folder {
        width += f64::from(TAB_FOLDER_GAP) + f64::from(folder);
    }
    let width = width.ceil();
    let fits = width <= f64::from(widest);
    (
        width.clamp(f64::from(TAB_WIDTH_MIN), f64::from(widest)) as f32,
        fits,
    )
}

/// 只为标签提取未命名文档首个有效行；避免 `Document::name` 的精简名称预先加入省略号。
fn automatic_tab_name(doc: &winc_editor::Document) -> Option<String> {
    for i in 0..doc.text().line_count().min(16) {
        let line = doc.text().line_prefix(i, 256);
        // Rope 的 line_prefix 可以返回整行，只复制有界前缀，不为压缩 JSON 等超长行分配整行字符串。
        let mut raw = String::new();
        let mut truncated = false;
        for ch in line.slice().chars() {
            if raw.len() + ch.len_utf8() > 256 {
                truncated = true;
                break;
            }
            raw.push(ch);
        }
        // 超长行的读取有界；保守舍去边界上的最后一个字素，避免前缀恰好切在 emoji 簇内。
        let raw = if truncated || raw.len() >= 256 {
            let end = raw.grapheme_indices(true).next_back().map_or(0, |(i, _)| i);
            &raw[..end]
        } else {
            &raw
        };
        let mut cleaned = String::new();
        let mut space = false;
        let mut has_alnum = false;
        for ch in raw.chars() {
            if ch.is_control() {
                continue;
            }
            if ch.is_whitespace() {
                space |= !cleaned.is_empty();
                continue;
            }
            if space {
                cleaned.push(' ');
                space = false;
            }
            has_alnum |= ch.is_alphanumeric();
            cleaned.push(ch);
        }
        if has_alnum {
            return Some(cleaned);
        }
    }
    None
}

/// 返回各标签页的显示名称；多个无有效内容的未命名标签依次编号为 `untitled-1`、`untitled-2`。
fn tab_display_names(docs: &[winc_editor::Document]) -> Vec<std::borrow::Cow<'_, str>> {
    let mut names: Vec<_> = docs.iter().map(tab_name).collect();
    let plain: Vec<usize> = docs
        .iter()
        .enumerate()
        .filter(|(i, doc)| {
            doc.title.is_none()
                && doc.path.is_none()
                && doc.untitled_name.is_none()
                && names[*i] == "untitled"
        })
        .map(|(i, _)| i)
        .collect();
    if plain.len() > 1 {
        for (seq, i) in plain.into_iter().enumerate() {
            names[i] = std::borrow::Cow::Owned(format!("untitled-{}", seq + 1));
        }
    }
    names
}

/// 标签和悬停提示共用的完整名称，不带自动生成的省略标记。
pub(super) fn tab_name(doc: &winc_editor::Document) -> std::borrow::Cow<'_, str> {
    if doc.title.is_none() && doc.path.is_none() && doc.untitled_name.is_none() {
        automatic_tab_name(doc)
            .map(std::borrow::Cow::Owned)
            .unwrap_or(std::borrow::Cow::Borrowed("untitled"))
    } else {
        doc.name()
    }
}

/// 计算每个标签的宽度和显示文本，顺序与文档列表一致。
///
/// 宽度贴合文本，不窄于 [`TAB_WIDTH_MIN`]，取整到整像素。开着「完整显示文件名」
/// （`editor.fullTabNames`，默认）时不设上限，只在一个标签比标签栏放得下的还宽时截短；关着时
/// 最宽 [`TAB_WIDTH_MAX`]，文本更长时截短。用鼠标关闭标签后，移到关掉的位置上的标签暂用锁定的
/// 宽度（见 `TabBar::width_lock`）。
fn tab_labels(app: &App, frame: &mut Frame<'_>) -> Vec<TabLabel> {
    let widest = tab_width_limit(app);
    let docs = app.editor.tabs();
    // 只有同名的标签需要标注上级目录：先数出各名字的标签数，名字唯一的标签不再与其余全部标签
    // 逐一比较（每帧都要计算，标签多时是标签数的平方）。
    let names = tab_display_names(docs);
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for name in &names {
        *counts.entry(name.as_ref()).or_default() += 1;
    }

    docs.iter()
        .enumerate()
        .map(|(index, doc)| {
            let name: &str = &names[index];
            let folder = (counts[name] > 1)
                .then(|| app.tab_hint(index))
                .flatten()
                .map(|folder| {
                    let width = frame.measure(Font::ui(app.fonts.ui_small), &folder);
                    (folder, width)
                });

            let mut name_width = frame.measure(Font::ui(app.fonts.ui), name);
            if let Some((_, field)) = app.tabs.rename.as_ref().filter(|(id, _)| *id == doc.id) {
                let edit_w = frame.measure(Font::ui(app.fonts.ui), field.text()) + 16.0;
                name_width = name_width.max(edit_w).max(96.0);
            }
            let locked = app
                .tabs
                .width_lock
                .filter(|&(locked, _)| locked == index)
                .map(|(_, width)| tab_max_width(app).map_or(width, |max| width.min(max)));
            let widest = app
                .tabs
                .layout
                .slots
                .get(index)
                .filter(|_| app.tabs.layout.wrapped)
                .map_or(widest, |slot| slot.w);
            let (width, fits) =
                tab_label_width(name_width, folder.as_ref().map(|&(_, w)| w), widest, locked);
            if fits {
                return TabLabel {
                    width,
                    name: name.to_owned(),
                    folder: folder.map(|(folder, _)| folder),
                    elided: false,
                };
            }
            let room = width - TAB_CHROME;

            let Some((folder, full)) = folder else {
                let shown = clip_tab_text(frame, name, app.fonts.ui, room).to_owned();
                return TabLabel {
                    width,
                    elided: shown != name,
                    name: shown,
                    folder: None,
                };
            };

            // 目录名最多占文本区的 `TAB_FOLDER_SHARE`，剩下的给文件名；文件名截短后若有余量，
            // 目录名用满余量。
            let folder_w = full.min(room * TAB_FOLDER_SHARE);
            let shown = clip_tab_text(frame, name, app.fonts.ui, room - TAB_FOLDER_GAP - folder_w)
                .to_owned();
            let left = room - TAB_FOLDER_GAP - frame.measure(Font::ui(app.fonts.ui), &shown);
            // 放得下完整目录名时直接显示（`src`、`api` 等短名比 `TAB_FOLDER_MIN` 还窄）；
            // 须截短时至少保留 `TAB_FOLDER_MIN`。
            let shown_folder = (left >= full.min(TAB_FOLDER_MIN))
                .then(|| clip_tab_text(frame, &folder, app.fonts.ui_small, left).to_owned());
            TabLabel {
                width,
                elided: shown != name || shown_folder.as_deref() != Some(folder.as_str()),
                name: shown,
                folder: shown_folder,
            }
        })
        .collect()
}

/// 标签放不下时，新建按钮和最右端「⌄」之间的间距（逻辑像素）。
const TAB_LIST_GAP: f32 = 2.0;

/// 标签栏左端「后退」「前进」按钮之间的间距，以及前进按钮到第一个标签的距离（逻辑像素）。
const TAB_NAV_GAP: f32 = 2.0;
const TAB_NAV_TAIL: f32 = 6.0;
/// 「后退」「前进」按钮组在标签栏左端占用的宽度（逻辑像素）。
const TAB_NAV_WIDTH: f32 = 2.0 * BUTTON + TAB_NAV_GAP + TAB_NAV_TAIL;

/// 单行标签栏仅在配置要求显示且能容纳一个标签和新建按钮时显示导航按钮。
fn shows_tab_nav(app: &App) -> bool {
    app.tab_bar_navigation_enabled() && app.layout.tabs.w >= TAB_NAV_WIDTH + TAB_WIDTH_MIN + BUTTON
}

/// 一个标签最宽多少（逻辑像素）。
///
/// 显示完整文件名时是标签栏在标签放不下时露出标签的宽度（右端让出新建按钮和「⌄」）：一个标签
/// 总能整个看见，文件名比这还长才截短；标签栏比 [`TAB_WIDTH_MAX`] 还窄时按它。不显示完整文件名
/// 时就是 [`TAB_WIDTH_MAX`]。
fn tab_width_limit(app: &App) -> f32 {
    let width = if app.tabs.layout.wrapped {
        app.tabs.layout.width
    } else {
        app.layout.tabs.w
    };
    tab_width_limit_for(app, width)
}

fn tab_width_limit_for(app: &App, width: f32) -> f32 {
    if let Some(max) = tab_max_width(app) {
        let view = width - TAB_INSET - 2.0 * BUTTON - TAB_LIST_GAP - 6.0;
        return max.min(view.floor().max(TAB_WIDTH_MIN));
    }
    if app.config.full_tab_names == Some(false) {
        return TAB_WIDTH_MAX;
    }
    let nav = if shows_tab_nav(app) {
        TAB_NAV_WIDTH
    } else {
        0.0
    };
    let view = width - nav - TAB_INSET - 2.0 * BUTTON - TAB_LIST_GAP - 6.0;
    view.floor().max(TAB_WIDTH_MAX)
}

/// 布局阶段按绘制使用的同一字体与标签规则测量，避免第一帧仍按单行放置正文。
pub(crate) fn measure_tab_widths(
    app: &App,
    fonts: &cpui_render::FontSystem,
    width: f32,
    tools: f32,
) -> Vec<f32> {
    let docs = app.editor.tabs();
    let names = tab_display_names(docs);
    let mut counts = std::collections::HashMap::new();
    for name in &names {
        *counts.entry(name.as_ref()).or_insert(0_usize) += 1;
    }
    let widest = if app.config.wrap_tabs != Some(false) {
        let available = width.floor().max(TAB_WIDTH_MIN);
        if let Some(max) = tab_max_width(app) {
            available.min(max)
        } else if app.config.full_tab_names == Some(false) {
            available.min(TAB_WIDTH_MAX)
        } else {
            available
        }
    } else {
        tab_width_limit_for(app, width)
    };
    docs.iter()
        .enumerate()
        .map(|(index, doc)| {
            let mut name = fonts.measure(Font::ui(app.fonts.ui), &names[index]);
            if let Some((_, field)) = app.tabs.rename.as_ref().filter(|(id, _)| *id == doc.id) {
                name = name
                    .max(fonts.measure(Font::ui(app.fonts.ui), field.text()) + 16.0)
                    .max(96.0);
            }
            let folder = (counts[names[index].as_ref()] > 1)
                .then(|| app.tab_hint(index))
                .flatten();
            let folder = folder.map(|text| fonts.measure(Font::ui(app.fonts.ui_small), &text));
            let locked = app
                .tabs
                .width_lock
                .filter(|&(locked, _)| locked == index)
                .map(|(_, w)| tab_max_width(app).map_or(w, |max| w.min(max)));
            // Modern UI 的最终标签预留 Add Tab、工具栏和间距；长名字先截短再尝试换行。
            let widest = if app.config.wrap_tabs != Some(false) && index + 1 == docs.len() {
                widest.min(
                    (width - tools - BUTTON - 2.0 * TAB_GAP)
                        .floor()
                        .max(TAB_WIDTH_MIN),
                )
            } else {
                widest
            };
            tab_label_width(name, folder, widest, locked).0
        })
        .collect()
}

/// 绘制标签栏：当前标签是实心胶囊，相邻两个未选中标签之间绘制一条竖线；有未保存修改的标签
/// 显示圆点，悬停时变成关闭按钮。有 Git 状态的文件名用该状态的颜色。
///
/// 放不下时可以横向滚动，被裁掉的一端渐隐，新建按钮和列出全部标签的「⌄」固定在右端。
/// 同时更新 `app.tabs` 中的几何信息和各标签的命中区域。
fn draw_tabs(app: &mut App, frame: &mut Frame<'_>) {
    let wrapped = app.tabs.layout.wrapped;
    let mut area = app.layout.tabs;
    if wrapped {
        area.w = app.tabs.layout.width;
    }
    // 终端面板铺满编辑区一栏时标签栏没有宽度：不留下新建按钮和「⌄」的位置，否则它们落在面板的
    // 标签栏上，接走面板的点击。
    if area.w <= 0.0 {
        let tabs = &mut app.tabs;
        (tabs.nav, tabs.view, tabs.new_tab, tabs.list) =
            (None, Rect::default(), Rect::default(), None);
        return;
    }
    let top = area.y + TAB_ROW_PADDING;
    let button_y = area.bottom() - TOP_BAR + (TOP_BAR - BUTTON) / 2.0;
    let full = area;
    let nav = (!wrapped && shows_tab_nav(app)).then(|| {
        let back = Rect::new(full.x, button_y, BUTTON, BUTTON);
        let forward = Rect::new(back.right() + TAB_NAV_GAP, button_y, BUTTON, BUTTON);
        [back, forward]
    });
    let area = if nav.is_some() {
        Rect::new(
            full.x + TAB_NAV_WIDTH,
            full.y,
            full.w - TAB_NAV_WIDTH,
            full.h,
        )
    } else {
        full
    };

    app.note_opened_tabs();
    let p = &*app.palette;
    let mut labels = tab_labels(app, frame);
    if wrapped {
        for (label, slot) in labels.iter_mut().zip(&app.tabs.layout.slots) {
            label.width = slot.w;
        }
    }
    // 刚打开的标签按长出来的程度算宽度：右边的标签、新建按钮跟着逐步让开
    // （`App::note_opened_tabs`）。
    let grow: Vec<f32> = app
        .editor
        .tabs()
        .iter()
        .map(|d| if wrapped { 1.0 } else { app.tab_grow(d.id) })
        .collect();
    for (label, &g) in labels.iter_mut().zip(&grow) {
        if g < 1.0 {
            label.width *= g;
        }
    }
    // 第 `i` 个标签的左边缘相对第一个标签的偏移；最后一项是全部标签排开的总宽度。
    let offsets: Vec<f32> = std::iter::once(0.0)
        .chain(labels.iter().scan(0.0, |x, l| {
            *x += l.width + TAB_GAP;
            Some(*x)
        }))
        .collect();
    let content = offsets[labels.len()];
    let overflow = !wrapped && content + BUTTON > area.w;
    // 放不下时最右端显示「⌄」，点击后列出全部标签，使滚出可见范围的标签也能直接切换；
    // 新建按钮位于其左侧。
    let list = overflow.then(|| Rect::new(area.right() - BUTTON, button_y, BUTTON, BUTTON));
    let view = match list {
        Some(list) => Rect::new(
            area.x,
            area.y,
            (list.x - TAB_LIST_GAP - BUTTON - 6.0 - area.x).max(0.0),
            area.h,
        ),
        None => area,
    };
    // 新建按钮跟着最后一个标签走：关掉一个标签、右边的还在滑回来时，它和最后一个标签一起滑，
    // 不先跳到终点压在还没滑到的标签上；关掉的是最后一个时，跟着它收窄的右边往回走。
    let trailing = {
        let last = app
            .editor
            .tabs()
            .last()
            .map_or(0.0, |d| app.tab_slide(d.id));
        let ghosts = app.tabs.closing.iter().map(|g| {
            let shrink = g.width * (1.0 - g.clock.progress());
            g.left + shrink + TAB_GAP - content
        });
        ghosts.fold(last, f32::max).max(0.0)
    };
    let new_tab = if wrapped {
        let button = app.tabs.layout.new_tab;
        Rect::new(area.x + button.x, area.y + button.y, button.w, button.h)
    } else if overflow {
        Rect::new(view.right() + 6.0, button_y, BUTTON, BUTTON)
    } else {
        Rect::new(area.x + content + trailing, button_y, BUTTON, BUTTON)
    };

    let tabs = &mut app.tabs;
    tabs.nav = nav;
    tabs.view = view;
    tabs.new_tab = new_tab;
    tabs.list = list;
    tabs.content = if wrapped { view.w } else { content };

    // 当前标签或可见宽度改变后（右端按钮展开、收起，窗口缩放），将该标签滚动到可见范围内，
    // 并在两侧留出渐隐区域的宽度。刚打开的标签在展开期间逐帧跟随其右边缘，展开完成后才记为
    // 已滚入，否则只有展开之初的窄条位于可见范围内。
    if let Some(active) = app.editor.active.filter(|_| !wrapped) {
        let id = app.editor.documents[active].id;

        if tabs.revealed != Some((id, view.w)) {
            let start = offsets[active];
            let end = start + labels[active].width;
            let margin = if overflow { TAB_FADE } else { 0.0 };

            if start - margin < tabs.scroll {
                tabs.scroll = start - margin;
            } else if end + margin > tabs.scroll + view.w {
                tabs.scroll = end + margin - view.w;
            }

            if grow[active] >= 1.0 {
                tabs.revealed = Some((id, view.w));
            }
        }
    }

    tabs.scroll = tabs.scroll.clamp(0.0, tabs.max_scroll());
    tabs.widths.clear();
    tabs.widths.extend(labels.iter().map(|l| l.width));
    // 绘制时滚动位置取整到物理像素：触控板滚动产生小数位移，文字按不同的亚像素位置光栅化时
    // 会逐帧变化，表现为闪烁和模糊。
    let scroll = (tabs.scroll * frame.scale()).round() / frame.scale();
    let dragged = app.dragged_tab();
    // 每帧重新生成命中区域，并复用上一帧的 `hits` 内存。
    let mut hits = std::mem::take(&mut app.hits.tabs);
    hits.clear();
    let mut x = view.x - scroll;
    let mut lifted = None;
    // 当前、悬停和拖动中的标签有自己的底色，两侧不绘制竖线；拖动中的标签离开了原位，原位两侧的
    // 竖线也不绘制。
    let hovered = match app.pointer.hover {
        Hover::Tab(index, _) => Some(index),
        _ => None,
    };
    let plain = |index: usize| {
        Some(index) != app.editor.active
            && Some(index) != hovered
            && dragged.is_none_or(|(id, _)| id != app.editor.documents[index].id)
    };

    // 刚关闭的标签先绘制：内容在原宽度内淡出，宽度在淡出结束后才收起，收起途中不显示内容。
    for ghost in &app.tabs.closing {
        let opacity = ghost.fade.fade_out();
        if opacity <= 0.0 {
            continue;
        }
        let tab = Rect::new(view.x - scroll + ghost.left, top, ghost.width, TAB_HEIGHT);
        let clip = tab.intersect(view);
        frame.with_opacity(opacity, |frame| {
            if ghost.active {
                let full = Rect::new(tab.x, tab.y, ghost.width, tab.h);
                draw_tab_fill(frame, p, full, true, false, clip);
            }
            let icon = (tab.x + 10.0, icon_center_y(app, tab, app.fonts.ui));
            let text_x = if ghost.log {
                let c = (icon.0 + icons::FILE_WIDTH / 2.0, icon.1);
                icons::git(frame, c, 1.0, p.accent, clip);
                icon.0 + icons::FILE_WIDTH + 7.0
            } else if let Some(terminal) = &ghost.terminal {
                terminal::draw_tab_icon(
                    app,
                    frame,
                    terminal.clone(),
                    (icon.0 + icons::FILE_WIDTH / 2.0, icon.1),
                    ghost.active,
                    clip,
                );
                icon.0 + icons::FILE_WIDTH + 7.0
            } else if let Some(symbol) = &ghost.page {
                let c = (icon.0 + icons::FILE_WIDTH / 2.0, icon.1);
                app.draw_page_tab_symbol(frame, symbol, c, p.text_muted, clip);
                icon.0 + icons::FILE_WIDTH + 7.0
            } else {
                draw_file_icon(frame, app, icon, &ghost.icon, clip) + 7.0
            };
            let color = if ghost.active { p.text } else { p.text_muted };
            ui_text(frame, app, text_x, tab, &ghost.name, color, clip);
        });
    }

    let mut rename = app.tabs.rename.take();
    let mut rename_rect = None;
    let mut rename_caret = None;
    for (index, (doc, label)) in app.editor.tabs().iter().zip(&labels).enumerate() {
        let row = app.tabs.layout.slots.get(index).filter(|_| wrapped);
        let slot = row.map_or(x, |r| view.x + r.x);
        let top = top + row.map_or(0.0, |r| r.y);
        x += label.width + TAB_GAP;

        // 被拖动的标签跟随鼠标，最后绘制，压在其他标签之上；其他标签刚让位时仍在滑动动画中。
        let left = match dragged {
            Some((id, left)) if id == doc.id => {
                lifted = Some((index, view.x - scroll + left));
                continue;
            }
            _ => slot + app.tab_slide(doc.id),
        };
        let tab = Rect::new(left, top, label.width, TAB_HEIGHT);
        if tab.right() < view.x || tab.x > view.right() {
            continue;
        }

        // 竖线跟随右侧标签绘制在其左边的间距正中，让位动画中随标签一起滑动。
        if index > 0 && row.is_none_or(|r| r.x > 0.0) && plain(index) && plain(index - 1) {
            let line = Rect::new(
                left - TAB_GAP / 2.0 - 0.5,
                top + (TAB_HEIGHT - TAB_DIVIDER) / 2.0,
                1.0,
                TAB_DIVIDER,
            );
            frame.rect_clipped(line, 0.0, p.tab_divider, view);
        }

        // 展开途中按最终宽度排列图标、名字和关闭按钮，裁剪到当前宽度；内容在宽度展开大部分后才
        // 淡入（`reveal`），不显示被裁去大半的名字。
        let g = grow[index];
        if g < 1.0 {
            let clip = Rect::new(tab.x, view.y, tab.w, view.h).intersect(view);
            let full = Rect::new(tab.x, tab.y, tab.w / g.max(0.01), tab.h);
            frame.with_opacity(reveal(g), |frame| {
                let mut hit = draw_tab(
                    app,
                    frame,
                    index,
                    full,
                    label,
                    clip,
                    (&mut rename, &mut rename_rect, &mut rename_caret),
                );
                hit.tab = tab;
                hits.push(hit);
            });
            continue;
        }
        hits.push(draw_tab(
            app,
            frame,
            index,
            tab,
            label,
            view,
            (&mut rename, &mut rename_rect, &mut rename_caret),
        ));
    }

    if let Some((index, left)) = lifted {
        let top = app.dragged_tab_top().map_or(top, |y| view.y + y);
        let tab = Rect::new(left, top, labels[index].width, TAB_HEIGHT);
        hits.push(draw_tab(
            app,
            frame,
            index,
            tab,
            &labels[index],
            view,
            (&mut rename, &mut rename_rect, &mut rename_caret),
        ));
    }
    app.tabs.rename = rename;
    app.tabs.rename_rect = rename_rect;
    if rename_caret.is_some() {
        app.ime.cursor = rename_caret;
    }

    let fade_h = Rect::new(view.x, top, TAB_FADE, TAB_HEIGHT);

    // 渐隐的强度随离两端的距离在 `TAB_FADE` 内线性变化，滚到两端附近时不突然出现或消失。
    let left = (scroll / TAB_FADE).min(1.0);
    if left > 0.0 {
        frame.with_opacity(left, |frame| fade(app, frame, fade_h, p.editor_bg, true));
    }

    let rest = ((app.tabs.max_scroll() - scroll) / TAB_FADE).min(1.0);
    if rest > 0.0 {
        let right = Rect::new(view.right() - TAB_FADE, top, TAB_FADE, TAB_HEIGHT);
        frame.with_opacity(rest, |frame| fade(app, frame, right, p.editor_bg, false));
    }

    if let Some([back, forward]) = nav {
        for (is_forward, button) in [(false, back), (true, forward)] {
            let enabled = app.can_navigate_history(is_forward);
            let hovered = enabled && app.pointer.hover == Hover::TabNav(is_forward);
            draw_button(frame, p, button, full, hovered, false);
            let color = if !enabled {
                p.text_muted.alpha(0.35)
            } else if hovered {
                p.text
            } else {
                p.text_muted
            };
            icons::nav_arrow(frame, center(button), is_forward, color, full);
        }
    }

    draw_button(
        frame,
        p,
        new_tab,
        area,
        app.pointer.hover == Hover::NewTab,
        app.overlays.menu_button == Some(MenuButton::NewTab),
    );
    icons::plus(frame, center(new_tab), 9.0, p.text_muted, area);
    if let Some(list) = list {
        // 菜单打开时按钮显示为按下状态。
        let open = app.overlays.menu_button == Some(MenuButton::TabList);
        let hovered = app.pointer.hover == Hover::TabList;
        draw_button(frame, p, list, area, hovered, open);
        let color = if hovered || open {
            p.text
        } else {
            p.text_muted
        };
        icons::chevron(
            frame,
            center(list),
            8.0,
            icons::Direction::Down,
            color,
            area,
        );
    }
    app.hits.tabs = hits;
    crate::view::bar_buttons::draw_toolbar(app, frame);
    draw_preview_button(app, frame);
    crate::view::bar_buttons::draw_placed_buttons(
        app,
        frame,
        winc_config::plugin::ButtonLocation::TabBar,
        tab_toolbar_clip(app),
    );
    draw_terminal_return(app, frame);
}

/// 文档工具按钮的裁剪范围，覆盖当前窗格的全部标签行。
fn tab_toolbar_clip(app: &App) -> Rect {
    let tabs = app.layout.tabs;
    Rect::new(tabs.x, tabs.y, app.tabs.layout.width.max(tabs.w), tabs.h)
}

/// 当前标签是终端或日志时，绘制标签栏右端的「移至面板」按钮（`Layout::terminal_return`）。
fn draw_terminal_return(app: &App, frame: &mut Frame<'_>) {
    let button = app.layout.terminal_return;
    if button.w <= 0.0 || button.h <= 0.0 {
        return;
    }
    let p = &*app.palette;
    if app.editor.active().is_some_and(|doc| doc.log.is_some()) {
        let hit = crate::app::git::panel::PanelHit::ToPanel;
        let hover = app.pointer.hover == Hover::GitPanel(hit);
        draw_button(frame, p, button, tab_toolbar_clip(app), hover, false);
        let color = if hover { p.text } else { p.text_muted };
        icons::panel(frame, center(button), false, color, tab_toolbar_clip(app));
        return;
    }
    if !app.editor.active().is_some_and(|doc| doc.terminal) {
        return;
    }
    let hover = app.pointer.hover == Hover::TerminalHeader(crate::app::terminal::HeaderHit::Panel);
    draw_button(frame, p, button, tab_toolbar_clip(app), hover, false);
    icons::panel(
        frame,
        center(button),
        app.terminal_right(),
        p.text_muted,
        tab_toolbar_clip(app),
    );
}

/// 绘制标签栏右端的「源代码 / 分栏 / 预览」三段切换，当前模式的按钮显示按下底色和正文色图标。
///
/// 在可预览与不可预览的文件之间切换时（`App::track_modules`），按钮按比例收窄或展开
/// （`Layout::preview`），图标随之淡入淡出并缩放，只绘制在按钮内；收窄途中按下状态沿用
/// 最后一帧的模式，且不响应点击。
fn draw_preview_button(app: &mut App, frame: &mut Frame<'_>) {
    use winc_editor::PreviewMode::*;
    let clip = tab_toolbar_clip(app);
    let mut group = app.layout.preview;
    let present = app.can_show_preview();
    if present {
        app.motion.module_fx.preview_mode = app.display_mode();
    }
    let Some(current) = app.motion.module_fx.preview_mode.filter(|_| group.w > 0.0) else {
        return;
    };
    let p = &*app.palette;
    let share = app.motion.module_fx.preview.share(present);
    let opacity = app.motion.module_fx.preview.opacity(present);
    let width = app.provider_width().min(group.w);
    group.w -= width;
    if width > 0. {
        let button = Rect::new(group.right(), group.y, width, group.h);
        icons::up_down(frame, center(button), p.text_muted, button);
    }
    let segments = winc_layout::preview_segments(group);
    // 分栏按钮的图标随分栏的方向画成左右或上下两半。
    let rows = app.split_position().vertical();
    let hover = app.pointer.hover;
    // 按下底色与图标一同淡入淡出，宽度变化途中不显示随按钮移动的底色。
    frame.with_opacity(opacity, |frame| {
        for (mode, button) in [Source, Split, Preview].into_iter().zip(segments) {
            let hovered = present && hover == Hover::Preview(mode);
            let on = current == mode;
            draw_button(frame, p, button, clip, hovered, on);
            let color = if on || hovered { p.text } else { p.text_muted };
            let k = 0.6 + 0.4 * share;
            let clip = button.intersect(clip);
            match mode {
                Source => icons::code_scaled(frame, center(button), k, color, clip),
                Split => icons::split_scaled(frame, center(button), k, rows, color, clip),
                Preview => icons::eye(frame, center(button), k, color, clip),
            }
        }
    });
}

/// 绘制第 `index` 个标签（占据 `tab` 矩形，裁剪到 `view`），返回其命中区域。
fn draw_tab(
    app: &App,
    frame: &mut Frame<'_>,
    index: usize,
    tab: Rect,
    label: &TabLabel,
    view: Rect,
    (rename, rename_rect, rename_caret): (
        &mut Option<(winc_editor::DocumentId, TextField)>,
        &mut Option<Rect>,
        &mut Option<Rect>,
    ),
) -> TabHit {
    let p = &*app.palette;
    let doc = &app.editor.documents[index];
    let active = app.editor.active == Some(index);
    let hovered = matches!(app.pointer.hover, Hover::Tab(i, _) if i == index);
    // 多选里不是当前的标签：底色是当前标签的一半深，文字用当前标签的颜色。
    let marked = !active && app.marked_tabs().contains(&doc.id);
    // 不在前台的窗格的当前标签：底色同样一半深，文字淡一些，看得出哪个窗格在前台。
    let behind = active && app.panes.drawing_background;

    // 当前的是一块带细边的底（颜色由主题定：带一点强调色，其余是凸起的一块灰），悬停只铺浅色。
    if marked || behind {
        frame.rect_clipped(tab, RADIUS_TAB, p.tab_fill.alpha(p.tab_fill.a * 0.5), view);
    } else {
        draw_tab_fill(frame, p, tab, active, hovered, view);
    }

    // 图标按 `tab_icon_name` 取；日志标签绘制 Git 的图标。
    let icon = (tab.x + 10.0, icon_center_y(app, tab, app.fonts.ui));
    let cx = if doc.log.is_some() {
        let c = (icon.0 + icons::FILE_WIDTH / 2.0, icon.1);
        // 实色的强调色，与文件标签的彩色图标同样醒目。
        icons::git(frame, c, 1.0, p.accent, view);
        icon.0 + icons::FILE_WIDTH + 7.0
    } else if doc.terminal {
        app.draw_editor_terminal_icon(frame, doc.id, icon, view);
        icon.0 + icons::FILE_WIDTH + 7.0
    } else if is_page(doc) {
        let c = (icon.0 + icons::FILE_WIDTH / 2.0, icon.1);
        app.draw_page_tab_icon(frame, doc, c, p.text_muted, view);
        icon.0 + icons::FILE_WIDTH + 7.0
    } else {
        draw_file_icon(frame, app, icon, &tab_icon_name(doc), view) + 7.0
    };
    let plain = if (active && !behind) || marked {
        p.text
    } else {
        p.text_muted
    };
    let show_close = app.tab_close_button_visible();
    let close = tab_close(tab);
    let renaming = if let Some((_, field)) = rename.as_mut().filter(|(id, _)| *id == doc.id) {
        let field_rect = Rect::new(cx, tab.y + 2.0, (close.x - 4.0 - cx).max(0.0), tab.h - 4.0);
        *rename_rect = Some(field_rect.intersect(view));
        let focused = app.focus == crate::app::Focus::TabRename;
        *rename_caret = frame.within(view, |frame| {
            draw_bar_field(app, frame, field_rect, field, "", focused)
        });
        true
    } else {
        let start_x = cx;
        let color = file_name_color(app, doc, plain);
        // 预览标签（见 `App::preview_index`）的名称倾斜，与普通标签区分。
        let cx = if app.preview_index() == Some(index) {
            ui_text_italic(frame, app, cx, tab, &label.name, color, view)
        } else {
            ui_text(frame, app, cx, tab, &label.name, color, view)
        };
        if doc.is_deleted_on_disk() && cx > start_x {
            let strike = Rect::new(start_x, tab.y + tab.h / 2.0, cx - start_x, 1.0);
            frame.rect_clipped(strike, 0.0, color, view);
        }

        if let Some(folder) = &label.folder {
            ui_text_small(
                frame,
                app,
                cx + TAB_FOLDER_GAP,
                tab,
                folder,
                p.text_dim,
                view,
            );
        }
        false
    };
    if !renaming
        && !hovered
        && !app.panes.drawing_background
        && let Some(digit) = app.tab_number_hint(index)
    {
        draw_tab_number(app, frame, tab, close, digit, active, view);
    } else if doc.is_dirty() && (!hovered || (!show_close && !doc.is_pinned())) {
        draw_modified_dot(frame, p, center(close), view);
    } else if doc.is_pinned() {
        // 固定的标签在关闭按钮的位置显示图钉，点击取消固定。
        let on = app.pointer.hover == Hover::Tab(index, true);
        if on {
            frame.rect_clipped(close, close.h / 2.0, p.hover, view);
        }
        let color = if on { p.text_muted } else { p.text_dim };
        icons::pin(frame, center(close), color, view);
    } else if show_close && (hovered || active) {
        draw_tab_close(
            frame,
            p,
            close,
            app.pointer.hover == Hover::Tab(index, true),
            view,
        );
    }

    TabHit {
        index,
        tab,
        close,
        elided: label.elided,
    }
}

/// 标签栏和标签页切换列表中未保存标记的直径（逻辑像素）。
pub(super) const MODIFIED_DOT_SIZE: f32 = 6.0;

pub(super) fn draw_modified_dot(
    frame: &mut Frame<'_>,
    p: &Palette,
    (x, y): (f32, f32),
    clip: Rect,
) {
    let radius = MODIFIED_DOT_SIZE / 2.0;
    let dot = Rect::new(x - radius, y - radius, MODIFIED_DOT_SIZE, MODIFIED_DOT_SIZE);
    frame.rect_clipped(dot, radius, p.modified_dot, clip);
}

/// 标签和标签页切换列表中文件名的颜色：文件有 Git 状态时用该状态的颜色（与文件树相同），否则
/// 用 `plain`。被 Git 忽略的文件不变淡；终端、日志和差异标签没有文件，用 `plain`。
pub(in crate::view) fn file_name_color(
    app: &App,
    doc: &winc_editor::Document,
    plain: Color,
) -> Color {
    let change = doc.path.as_deref().and_then(|path| app.file_change(path));
    change.map_or(plain, |change| git_color(&app.palette, change))
}

/// 标签的底（编辑区和终端面板的标签共用），都不带边：当前的是一块实底，颜色由主题定，带一点
/// 强调色；悬停只铺浅色。
///
/// 选中与悬停的区分依靠实底与浅色，而非两种相近的灰色。
pub(in crate::view) fn draw_tab_fill(
    frame: &mut Frame<'_>,
    p: &Palette,
    tab: Rect,
    active: bool,
    hovered: bool,
    clip: Rect,
) {
    if active {
        frame.rect_clipped(tab, RADIUS_TAB, p.tab_fill, clip);
    } else if hovered {
        frame.rect_clipped(tab, RADIUS_TAB, p.hover, clip);
    }
}

/// 标签的关闭按钮：固定在标签右端，所有标签的关闭按钮位置一致。
pub(in crate::view) fn tab_close(tab: Rect) -> Rect {
    let y = tab.y + (tab.h - 16.0) / 2.0;
    Rect::new(tab.right() - 6.0 - 16.0, y, 16.0, 16.0)
}

/// 绘制标签的快捷键数字角标，复用关闭按钮槽位并与标签图标、文字的视觉中心对齐。
fn draw_tab_number(
    app: &App,
    frame: &mut Frame<'_>,
    tab: Rect,
    close: Rect,
    digit: char,
    active: bool,
    clip: Rect,
) {
    const SIZE: f32 = 14.0;
    let p = &*app.palette;
    let badge = Rect::new(
        close.x + (close.w - SIZE) / 2.0,
        (icon_center_y(app, tab, app.fonts.ui) - SIZE / 2.0).round(),
        SIZE,
        SIZE,
    );
    let fill = p.text.alpha(if p.dark { 0.12 } else { 0.08 });
    frame.rect_clipped(badge, 3.5, fill, clip);
    let mut buf = [0u8; 4];
    let text = digit.encode_utf8(&mut buf);
    let size = app.fonts.ui_small;
    let cap = app.metrics.ui.cap_height * (size / app.fonts.ui);
    let baseline = (badge.y + (badge.h + cap) / 2.0).round();
    let w = frame.measure(Font::ui(size), text);
    let x = ((badge.x + (badge.w - w) / 2.0) * 2.0).round() / 2.0;
    let color = if active { p.text } else { p.text_muted };
    frame.text(Font::ui(size), (x, baseline), text, color, clip);
}

/// 绘制关闭按钮；`on` 为真（鼠标在按钮上）时垫一个圆底。
///
/// 按钮的圆形直径为 16 逻辑像素，比其他按钮小，与标签的胶囊形状协调。
pub(in crate::view) fn draw_tab_close(
    frame: &mut Frame<'_>,
    p: &Palette,
    close: Rect,
    on: bool,
    clip: Rect,
) {
    if on {
        frame.rect_clipped(close, close.h / 2.0, p.hover, clip);
    }
    let color = if on { p.text_muted } else { p.text_dim };
    icons::close(frame, center(close), 6.5, color, clip);
}

#[cfg(test)]
mod tests {
    use super::*;
    use winc_editor::{Command, Document, DocumentId};

    #[test]
    fn clipped_tab_text_keeps_complete_graphemes_and_adds_no_marker() {
        let mut renderer =
            cpui_render::Renderer::offscreen(10.0, 10.0, 2.0, Color::hex(0)).unwrap();
        renderer.draw(|frame| {
            let text = "A👍🏽e\u{301}🇨🇳文件-long-name.txt";
            let ends: Vec<_> = text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect();
            let full = frame.measure(Font::ui(13.0), text);
            for step in 0..=20 {
                let max = full * step as f32 / 20.0;
                let shown = clip_tab_text(frame, text, 13.0, max);
                assert!(text.starts_with(shown));
                assert!(ends.contains(&shown.len()));
                assert!(!shown.contains('…'));
                assert!(frame.measure(Font::ui(13.0), shown) <= max);
            }
            assert_eq!(clip_tab_text(frame, text, 13.0, full), text);
        });
    }

    #[test]
    fn configured_tab_max_width_overrides_the_legacy_limit_and_zero_is_unlimited() {
        let mut app = App::for_test(winc_editor::Editor::default(), Default::default());
        assert!(tab_width_limit_for(&app, 1000.0) > TAB_WIDTH_MAX);
        app.config.tab_max_width = Some(0);
        assert!(tab_width_limit_for(&app, 1000.0) > TAB_WIDTH_MAX);
        app.config.full_tab_names = Some(false);
        assert_eq!(tab_width_limit_for(&app, 1000.0), TAB_WIDTH_MAX);
        app.config.tab_max_width = Some(120);
        assert_eq!(tab_width_limit_for(&app, 1000.0), 120.0);
        app.config.tab_max_width = Some(320);
        assert_eq!(tab_width_limit_for(&app, 1000.0), 320.0);
        assert_eq!(tab_width_limit_for(&app, 50.0), TAB_WIDTH_MIN);
    }

    #[test]
    fn automatic_tab_names_remain_bounded_without_cutting_the_last_emoji_cluster() {
        let mut long = Document::empty(DocumentId(20));
        long.execute(Command::Insert("W".repeat(10_000)), 10, 4);
        let name = tab_name(&long);
        assert!(name.len() <= 256);
        assert!(!name.contains('…'));
        assert_eq!(long.text().end_pos(), 10_000);
        let mut emoji = Document::empty(DocumentId(21));
        let prefix = "A".repeat(252);
        emoji.execute(Command::Insert(format!("{prefix}👍🏽")), 10, 4);
        assert_eq!(tab_name(&emoji).as_ref(), prefix.as_str());
        let mut literal = Document::empty(DocumentId(22));
        literal.title = Some("合法标题…".to_owned());
        assert_eq!(tab_name(&literal), "合法标题…");
    }

    #[test]
    fn untitled_tabs_extract_first_valid_line_and_number_empty_tabs() {
        let mut d_content = Document::empty(DocumentId(1));
        d_content.execute(
            Command::Insert("\n---\n   hello   world  \nsecond".into()),
            10,
            4,
        );
        assert_eq!(d_content.name(), "hello world");

        let mut d_long = Document::empty(DocumentId(2));
        d_long.execute(
            Command::Insert("abcdefghijklmnopqrstuvwxyz123456".into()),
            10,
            4,
        );
        assert_eq!(d_long.name(), "abcdefghijklmnopqrstuvw…");
        assert_eq!(
            tab_display_names(&[d_long]),
            ["abcdefghijklmnopqrstuvwxyz123456"]
        );

        let mut d_symbols = Document::empty(DocumentId(3));
        d_symbols.execute(Command::Insert("   --- *** ===\n".into()), 10, 4);
        assert_eq!(d_symbols.name(), "untitled");

        // 单个空未命名标签仍显示 `untitled`；多个空未命名标签依次编号区分。
        let one = [Document::empty(DocumentId(4))];
        assert_eq!(tab_display_names(&one), ["untitled"]);
        let many = [Document::empty(DocumentId(5)), d_content, d_symbols];
        assert_eq!(
            tab_display_names(&many),
            ["untitled-1", "hello world", "untitled-2"]
        );
    }
}
