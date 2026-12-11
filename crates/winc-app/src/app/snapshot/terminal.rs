//! 终端面板的测试：与编辑区分配空间、焦点、拖动改高度、终端里生效的快捷键、多个标签、翻回滚、
//! 选字和复制、查找、绘制结果，以及（手动运行的）连上真实的辅助进程执行命令。

mod blocks;
mod docks;
mod editor;
mod find;
mod groups;
mod input;
mod outputs;
mod resize;
mod run;
mod shortcuts;
mod tabs;

use super::editor::navigation::press;
use super::*;
use crate::app::terminal::{self, TermTab};
use crate::keymap::KeyCode::Char;
use winc_pty::protocol::FromHelper;

/// 本地仿真按开启 shell 集成处理时，集成脚本在 OSC 133 标记中带回的随机数。
///
/// 取 16 位十六进制字符：协议要求命令行带回集成脚本启动时收到的值，长度不影响解析，用固定值即可。
const NONCE: &str = "0123456789abcdef";

/// 打开终端面板，屏幕内容是本地终端仿真读入 `bytes` 之后的结果（不启动辅助进程）。
pub(super) fn show_terminal(app: &mut App, bytes: &str) -> winc_pty::Terminal {
    app.config.terminal_enabled = Some(true);
    app.terminal.primary.open = true;
    app.terminal.height = terminal::DEFAULT_HEIGHT;
    app.relayout();
    let term = add_tab(app, "zsh", bytes);
    app.focus = Focus::Terminal;
    term
}

/// 新开一个本地仿真的标签并切换到它，返回该仿真。
///
/// 测试用返回的仿真响应取历史行的请求，见 [`serve`]。
pub(super) fn add_tab(app: &mut App, process: &str, bytes: &str) -> winc_pty::Terminal {
    let size = app.terminal_size();
    let mut term = winc_pty::Terminal::new(usize::from(size.cols), usize::from(size.rows), 1000);
    term.set_nonce(NONCE.into());
    term.feed(bytes.as_bytes());
    let id = app.terminal.tabs.len() as u16 + 1;
    let mut tab = TermTab::new(id, size);
    tab.apply(term.take_frame().unwrap());
    tab.process = process.into();
    app.terminal.tabs.push(tab);
    app.terminal.active = app.terminal.tabs.len() - 1;
    term
}

/// 测试里没有辅助进程：正在看的标签缺少历史行时，从本地仿真中取出补上，等同于收到辅助进程的
/// 回答。
pub(super) fn serve(app: &mut App, term: &winc_pty::Terminal) {
    let tab = app.terminal.tab_mut().unwrap();
    if let Some((start, end)) = tab.missing() {
        let (start, lines) = term.history(start, end);
        tab.store_history(start, lines);
    }
}

/// 网格上第 `row` 行第 `col` 格的中心。
pub(super) fn cell_center(app: &App, row: usize, col: usize) -> (f32, f32) {
    let grid = app.terminal_grid();
    (
        grid.x + (col as f32 + 0.5) * app.metrics.terminal_cell,
        grid.y + (row as f32 + 0.5) * app.fonts.terminal_line_height,
    )
}

pub(super) use super::click;

#[test]
fn only_messages_for_what_is_shown_need_a_repaint() {
    let dir = sample_folder("terminal-shown");
    let mut app = app_with(&dir.join("short.rs"), false);
    show_terminal(&mut app, "");
    add_tab(&mut app, "bash", "");
    let tabs: Vec<u16> = app.terminal.tabs.iter().map(|tab| tab.id).collect();
    let (hidden, active) = (tabs[0], tabs[1]);
    let blocks = |tab| FromHelper::Blocks {
        tab,
        blocks: Vec::new(),
        early: false,
    };
    let t = &app.terminal;
    assert!(t.message_is_shown(&blocks(active)));
    assert!(!t.message_is_shown(&blocks(hidden)));
    let bell = FromHelper::Event {
        tab: active,
        event: Event::Bell,
    };
    assert!(!t.message_is_shown(&bell));

    // 面板收起后，正在看的标签也不显示。
    app.terminal.primary.open = false;
    assert!(!app.terminal.message_is_shown(&blocks(active)));
}

#[test]
fn the_visible_state_follows_what_the_tab_strip_and_status_bar_show() {
    let dir = sample_folder("terminal-visible");
    let mut app = app_with(&dir.join("short.rs"), false);
    show_terminal(&mut app, "");
    add_tab(&mut app, "bash", "");
    let hidden = app.terminal.tabs[0].id;
    let title = |title: &str| FromHelper::Event {
        tab: hidden,
        event: Event::Title(title.to_owned()),
    };

    app.terminal_message(title("build"));
    let before = app.terminal.visible_state();
    // 标题没有变化：不需要重绘。
    app.terminal_message(title("build"));
    assert_eq!(app.terminal.visible_state(), before);
    // 后台标签的名字显示在标签栏上。
    app.terminal_message(title("test"));
    assert_ne!(app.terminal.visible_state(), before);

    // 面板收起后，标签名不可见，未读标记仍然显示在状态栏上。
    app.terminal.primary.open = false;
    let closed = app.terminal.visible_state();
    app.terminal_message(title("spinner"));
    assert_eq!(app.terminal.visible_state(), closed);
    app.terminal.tabs[0].unseen = Some(false);
    assert_ne!(app.terminal.visible_state(), closed);
}

#[test]
fn the_panel_takes_its_room_from_the_editor_card() {
    let dir = sample_folder("terminal-layout");
    let mut app = app_with(&dir.join("short.rs"), false);
    let before = app.layout.editor;

    show_terminal(&mut app, "");
    let l = app.layout;
    assert_eq!(l.terminal.h, terminal::DEFAULT_HEIGHT);
    assert_eq!(l.terminal.bottom(), before.bottom());
    assert_eq!(l.terminal.x, before.x);
    assert_eq!(l.terminal.w, before.w);
    assert_eq!(l.editor.bottom() + ISLAND_GAP, l.terminal.y);
    assert_eq!(l.text.h, l.editor.h);
    assert_eq!(l.terminal_divider.y, l.editor.bottom());

    // 网格放得下的列数行数和面板一致。
    let size = app.terminal_size();
    let grid = terminal::grid_rect(l.terminal, app.fonts.terminal_line_height);
    assert_eq!(
        f32::from(size.cols),
        (grid.w / app.metrics.terminal_cell).floor()
    );
    assert_eq!(
        f32::from(size.rows),
        (grid.h / app.fonts.terminal_line_height).floor()
    );

    // 窗口矮到放不下时面板不出现，编辑区保持原样。
    app.terminal.height = 10_000.0;
    app.relayout();
    assert!(app.layout.terminal.h <= l.editor.h + l.terminal.h);
    assert!(app.layout.editor.h >= terminal::EDITOR_MIN);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_terminal_has_its_own_font_size_and_zoom() {
    let dir = sample_folder("terminal-font-size");
    let mut app = app_with(&dir.join("short.rs"), false);
    show_terminal(&mut app, "");
    let code = app.fonts.code;
    // 终端沿用自己的默认字号，不随编辑区默认字号改变。
    assert_eq!((app.fonts.terminal, code), (TERMINAL_FONT_SIZE, CODE_FONT));
    assert!(app.metrics.terminal_cell < app.metrics.cell);
    let cols = app.terminal_size().cols;

    // 终端字号变大：网格的列数变少，编辑区不变。
    app.config.terminal_size = Some(code + 6.0);
    app.apply_font_sizes();
    assert!(app.metrics.terminal_cell > app.metrics.cell);
    assert!(app.fonts.terminal_line_height > app.fonts.line_height);
    assert!(app.terminal_size().cols < cols);
    assert_eq!(app.fonts.code, code);

    // 焦点在终端时改终端字号；⌘0 还原为默认字号。
    app.focus = Focus::Terminal;
    app.step_font_size(Some(true));
    assert_eq!(app.config.terminal_size, Some(code + 7.0));
    assert_eq!(app.config.editor_size, None);
    assert!(
        app.status
            .message
            .as_deref()
            .is_some_and(|m| m.contains("终端字号"))
    );
    app.step_font_size(None);
    assert_eq!(app.config.terminal_size, None);
    assert_eq!(app.fonts.terminal, TERMINAL_FONT_SIZE);

    // 焦点在编辑区时只改编辑区字号，终端字号不变。
    app.focus = Focus::Editor;
    app.step_font_size(Some(true));
    assert_eq!(app.config.editor_size, Some(code + 1.0));
    assert_eq!(app.fonts.terminal, TERMINAL_FONT_SIZE);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clicking_the_empty_welcome_area_returns_focus_to_the_editor() {
    use_vscode_keys();
    let mut app = blank_app(false);
    show_terminal(&mut app, "$ ");
    paint(&mut app);

    assert!(app.editor.active.is_none());
    assert_eq!(app.focus, Focus::Terminal);

    let editor = app.layout.editor;
    click(&mut app, (editor.x + 40.0, editor.y + editor.h / 2.0));
    assert_eq!(app.focus, Focus::Editor);
    assert!(press(&mut app, &["cmd"], Char(',')));
    assert!(app.settings.open);
}

#[test]
fn clicks_move_the_focus_and_the_gap_resizes_the_panel() {
    let dir = sample_folder("terminal-mouse");
    let mut app = app_with(&dir.join("short.rs"), false);
    show_terminal(&mut app, "$ ");
    app.focus = Focus::Editor;
    paint(&mut app);

    let card = app.layout.terminal;
    app.on_mouse_move(card.x + 100.0, card.y + 60.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.focus, Focus::Terminal);

    let text = app.layout.text;
    app.on_mouse_move(text.x + 40.0, text.y + 10.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.focus, Focus::Editor);

    // 在两张卡片之间的间距上向上拖 50 逻辑像素：面板高度增加 50。
    let gap = app.layout.terminal_divider;
    let (x, y) = (gap.x + 200.0, gap.y + gap.h / 2.0);
    app.on_mouse_move(x, y);
    assert_eq!(
        app.pointer.hover,
        Hover::TerminalDivider(terminal::Dock::Primary)
    );
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x, y - 50.0);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.layout.terminal.h, card.h + 50.0);
    assert_eq!(app.terminal.height, card.h + 50.0);

    // 拖过头不到编辑区最小高度的一半：停在最小高度上，记下的也是这个高度。
    let column_bottom = app.layout.terminal.bottom();
    let top = app.layout.editor.y;
    let near = top + terminal::EDITOR_MIN - terminal::EDITOR_MIN / 4.0;
    app.on_mouse_move(x, y - 50.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x, near);
    app.on_mouse_up(MouseButton::Left);
    assert!(!app.terminal.primary.maximized);
    assert_eq!(app.layout.editor.h, terminal::EDITOR_MIN);
    assert_eq!(app.terminal.height, app.layout.terminal.h);

    // 再拖过一半：吸附为最大化，面板铺满编辑区一栏；记下的仍是最大的平常高度。
    let gap = app.layout.terminal_divider;
    let (x, y) = (gap.x + 200.0, gap.y + gap.h / 2.0);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x, 0.0);
    assert!(app.terminal.primary.maximized);
    assert_eq!(app.layout.editor.w, 0.0);
    assert_eq!(
        app.layout.terminal.y,
        app.layout.window.y + crate::theme::ISLAND_MARGIN
    );
    assert_eq!(app.layout.terminal.bottom(), column_bottom);
    // 同一次拖动中往回拖：松开吸附，从最小高度继续拖。
    app.on_mouse_move(x, y + 100.0);
    app.on_mouse_up(MouseButton::Left);
    assert!(!app.terminal.primary.maximized);
    assert_eq!(app.layout.editor.h, terminal::EDITOR_MIN + 100.0);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn only_command_shortcuts_reach_past_the_terminal() {
    crate::app::snapshot::use_vscode_keys();
    let dir = sample_folder("terminal-keys");
    let mut app = app_with(&dir.join("short.rs"), false);
    show_terminal(&mut app, "$ ");

    // 编辑类的命令改的是看不见的文档，交给终端：⌘Z（其他系统 Ctrl+Z）不撤销编辑区。
    assert!(!press(&mut app, &["cmd"], Char('z')));
    if cfg!(target_os = "macos") {
        // ⌃ 组合交给 shell：⌃⇧G（显示提交）在终端里不是快捷键。
        assert!(!press(&mut app, &["ctrl", "shift"], Char('g')));
        // 其余带 ⌘ 的全局快捷键仍然生效：⌘B 收起侧栏。
        let shown = app.panels.sidebar.visible;
        assert!(press(&mut app, &["cmd"], Char('b')));
        assert_ne!(app.panels.sidebar.visible, shown);
        assert_eq!(app.focus, Focus::Terminal, "收起侧栏不动终端的焦点");
    } else {
        // 单按 Ctrl 的组合交给 shell：Ctrl+B（收起侧栏）在终端里不是快捷键。
        assert!(!press(&mut app, &["ctrl"], Char('b')));
        // 带 Ctrl+Shift 的全局快捷键仍然生效：Ctrl+Shift+E 显示文件树（焦点随之到文件树）。
        app.panels.sidebar.view = SidebarView::Search;
        assert!(press(&mut app, &["ctrl", "shift"], Char('e')));
        assert_eq!(app.panels.sidebar.view, SidebarView::Files);
        app.focus = Focus::Terminal;
    }
    // ⌘K（其他系统 Ctrl+Shift+K）在终端里是清屏，不是组合键的第一段。
    assert!(press(&mut app, &["term"], Char('k')));
    assert!(app.pending_chord.is_none());

    // ⌃` 在终端里也认：焦点在终端时收起面板，焦点回编辑区；再按一次又打开。
    assert!(press(&mut app, &["ctrl"], Char('`')));
    assert!(!app.terminal.primary.open);
    assert_eq!(app.focus, Focus::Editor);
    assert!(press(&mut app, &["ctrl"], Char('`')));
    assert!(app.terminal.primary.open);
    assert_eq!(app.focus, Focus::Terminal);

    // 模块关着时 ⌃` 不是快捷键，什么也不发生。
    app.stop_terminal();
    app.config.terminal_enabled = Some(false);
    assert!(!press(&mut app, &["ctrl"], Char('`')));
    assert!(!app.terminal.primary.open);
    assert_eq!(app.layout.terminal.h, 0.0);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 把各终端按面板算出的最新尺寸记为已稳定满 `RESIZE_SETTLE`，并重新同步：代替等待。
pub(super) fn settle_terminal_size(app: &mut App) {
    // 先同步一次，记下按面板算出的最新尺寸。
    app.sync_terminal();
    let settle = crate::app::terminal::RESIZE_SETTLE;
    let mut backdate = |tab: &mut terminal::TermTab| {
        if let Some((_, at)) = &mut tab.settling {
            *at = at.checked_sub(settle).unwrap_or(*at);
        }
    };
    let groups = app.terminal.groups.iter_mut().map(|group| &mut group.tabs);
    for tabs in std::iter::once(&mut app.terminal.tabs).chain(groups) {
        for tab in tabs {
            backdate(tab);
            if let Some(split) = &mut tab.split {
                split.others.iter_mut().for_each(&mut backdate);
            }
        }
    }
    app.sync_terminal();
}

#[test]
fn only_the_tab_in_view_reflows_when_the_width_changes() {
    let dir = sample_folder("terminal-resize-hidden");
    let mut app = app_with(&dir.join("short.rs"), false);
    show_terminal(&mut app, "$ ");
    add_tab(&mut app, "zsh", "$ ");
    let log = app.attach_recording_helper(&dir);
    let resized = |app: &App| {
        (app.sent_to_helper(&log).iter())
            .filter_map(|m| match m {
                winc_pty::protocol::ToHelper::Resize { tab, size } => Some((*tab, size.cols)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (first, second) = (app.terminal.tabs[0].id, app.terminal.tabs[1].id);
    let before = app.terminal_size().cols;

    // 改宽度要重排整个回滚缓冲：只改正在看的第二个标签，第一个在后台不重排。
    app.toggle_sidebar();
    app.relayout();
    let cols = app.terminal_size().cols;
    assert_ne!(cols, before);
    assert_eq!(resized(&app), [(second, cols)]);
    assert_eq!(app.terminal.tabs[0].size.cols, before);

    // 切过去时再改。
    app.activate_terminal_tab(0);
    app.relayout();
    assert_eq!(resized(&app), [(second, cols), (first, cols)]);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 回归：远端主机的集成脚本和 shell 列表尚未准备完时恢复终端标签。
#[cfg(unix)]
#[test]
fn restored_remote_tabs_wait_for_the_shell_setup() {
    use crate::app::remote;
    use crate::app::terminal::shells::ShellChoice;
    use std::os::unix::ffi::OsStrExt;
    use winc_pty::protocol::ToHelper;
    let dir = sample_folder("terminal-remote-setup");
    let mut app = app_with(&dir.join("short.rs"), true);
    app.config.terminal_enabled = Some(true);
    app.terminal.primary.open = true;
    app.terminal.height = terminal::DEFAULT_HEIGHT;
    let log = app.attach_recording_helper(&dir);
    let started = |app: &App| -> Vec<String> {
        let sent = app.sent_to_helper(&log);
        let commands = sent.iter().filter_map(|m| match m {
            ToHelper::Spawn { args, .. } => args.last(),
            _ => None,
        });
        commands
            .map(|command| String::from_utf8_lossy(command).into_owned())
            .collect()
    };
    let restore = |app: &mut App, host: &str| {
        let target = winc_backend::Target::new(host).unwrap();
        let folder = winc_backend::virtual_path(&target, b"/srv");
        app.terminal
            .want
            .push(folder.as_os_str().as_bytes().to_vec());
        app.terminal.want_shells = vec![Some("/usr/bin/fish".to_owned())];
        let setup = remote::Setup::begin(&target, None);
        app.relayout();
        (target, setup)
    };

    let (host, setup) = restore(&mut app, "me@setup-host");
    assert_eq!(started(&app), [""; 0]);
    assert_eq!(app.terminal.want.len(), 1);
    // 等待期间面板中有一行说明。
    let shot = |app: &mut App| {
        paint(app);
        let renderer = app.frame.renderer.as_ref().unwrap();
        renderer.snapshot().unwrap().pixels.clone()
    };
    let waiting = shot(&mut app);
    let want = std::mem::take(&mut app.terminal.want);
    assert_ne!(shot(&mut app), waiting);
    app.terminal.want = want;
    remote::set_shell_ready(&host, true);
    let fish = ShellChoice {
        name: "fish".into(),
        command: "/usr/bin/fish".into(),
    };
    remote::set_shells(&host, vec![fish]);
    drop(setup);
    app.relayout();
    let commands = started(&app);
    assert_eq!(commands.len(), 1);
    assert!(
        commands[0].contains(winc_pty::scripts::REMOTE_DIR),
        "{commands:?}"
    );
    assert!(commands[0].contains("/usr/bin/fish"), "{commands:?}");
    let shell = app.terminal.tab().unwrap().shell.as_deref();
    assert_eq!(shell, Some("/usr/bin/fish"));

    let (_, setup) = restore(&mut app, "me@setup-failed");
    assert_eq!(started(&app).len(), 1);
    drop(setup);
    app.relayout();
    assert_eq!(started(&app)[1], "cd '/srv' && exec $SHELL -l");
}
