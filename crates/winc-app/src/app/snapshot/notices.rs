//! 右上角提示栈的测试：多条提示上下排列、关闭按钮、指针停留时推迟到期、正在进行的事情的提示。

use super::*;
use crate::app::{NoticeAction, NoticeKey, NoticeKind, StatusItem};
use crate::keymap::Action;

/// 两条提示上下排列，较新的在上；点击关闭按钮只收起那一条；指针停在提示上时不到期。
#[test]
fn notices_stack_close_and_hold_under_the_pointer() {
    let dir = sample_folder("notice-stack");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.notify(NoticeKind::Error, "无法保存「short.rs」：磁盘已满");
    app.notify_with(NoticeKind::Warning, "推送被拒绝", NoticeAction::GitOutput);
    paint(&mut app);

    let hits = app.hits.notices.clone();
    assert_eq!(hits.len(), 2);
    assert_eq!(app.notices.text(), Some("推送被拒绝"));
    assert_eq!(hits[0].id, app.notices.top().unwrap().id);
    assert!(hits[0].card.bottom() < hits[1].card.y);
    assert!(hits.iter().all(|hit| hit.close.is_some()));

    // 指针停在提示上：到期的时刻过后仍然显示；移开之后到期收起。
    let card = hits[1].card;
    app.on_mouse_move(card.x + 12.0, card.y + card.h / 2.0);
    assert_eq!(app.pointer.hover, Hover::Notice(hits[1].id));
    let now = Instant::now();
    app.notice_tick(now + Duration::from_secs(30));
    assert_eq!(app.notices.cards().len(), 2);
    app.on_mouse_move(4.0, 4.0);
    app.notice_tick(now + Duration::from_secs(60));
    assert!(app.notices.is_empty());

    // 关闭按钮收起所在的一条，另一条留下。
    app.notify(NoticeKind::Info, "已复制路径");
    app.notify(NoticeKind::Done, "已下载「short.rs」");
    paint(&mut app);
    let close = app.hits.notices[0].close.unwrap();
    app.on_mouse_move(close.x + 4.0, close.y + 4.0);
    assert!(matches!(app.pointer.hover, Hover::NoticeClose(_)));
    super::click(&mut app, (close.x + 4.0, close.y + 4.0));
    assert_eq!(app.notices.text(), Some("已复制路径"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 正在进行的事情的提示只有「取消」，没有关闭按钮；不随其他提示到期，由来源撤下。
#[test]
fn busy_notices_stay_until_their_source_ends() {
    let dir = sample_folder("notice-busy");
    let mut app = app_with(&dir.join("short.rs"), false);
    let key = NoticeKey::Connect;
    app.pin_notice(key, "正在连接 devbox…", NoticeAction::CancelConnect);
    app.notify(NoticeKind::Info, "已复制路径");
    paint(&mut app);
    let busy = app.hits.notices.iter().find(|hit| hit.close.is_none());
    assert!(busy.is_some_and(|hit| hit.button.is_some()));

    app.notice_tick(Instant::now() + Duration::from_secs(60));
    assert_eq!(app.notices.text(), Some("正在连接 devbox…"));
    app.dismiss_notice(key);
    assert!(app.notices.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 截取提示栈：正在进行的连接、带按钮的警告和出错，浅色与深色各一张。
#[test]
#[ignore = "截图，手动运行"]
fn shoot_notice_stack() {
    for dark in [false, true] {
        let dir = sample_folder("notice-stack-shot");
        let mut app = app_with(&dir.join("short.rs"), dark);
        let tag = if dark { "dark" } else { "light" };
        app.pin_notice(
            NoticeKey::Connect,
            "正在连接 devbox…",
            NoticeAction::CancelConnect,
        );
        app.notify_with(NoticeKind::Warning, "推送被拒绝", NoticeAction::GitOutput);
        app.notify(NoticeKind::Error, "无法保存「short.rs」：磁盘已满");
        shoot(&mut app, &format!("notice-stack-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 错过的出错在状态栏留下提醒；点击提醒在面板中列出最近的提示并清除提醒；选中带按钮的提示
/// 执行按钮，没有按钮的复制消息。
#[test]
fn missed_notices_lead_to_the_recent_list() {
    let dir = sample_folder("notice-history");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.notify(NoticeKind::Info, "已复制路径");
    let output = NoticeAction::ShowOutput("error: expected `;`".into());
    app.notify_with(NoticeKind::Error, "无法格式化「short.rs」", output);
    app.notice_tick(Instant::now() + Duration::from_secs(60));
    assert_eq!(app.notices.missed(), Some(NoticeKind::Error));
    paint(&mut app);
    let hit = app
        .hits
        .status
        .iter()
        .find(|(_, i)| *i == StatusItem::Notices);
    let pill = hit.map(|(rect, _)| *rect).expect("状态栏上有提醒");
    super::click(&mut app, (pill.x + pill.w / 2.0, pill.y + pill.h / 2.0));
    assert!(app.overlays.picker.open && app.overlays.picker.notices);
    assert_eq!(app.notices.missed(), None);
    assert_eq!(app.overlays.picker.hits, [0, 1]);
    paint(&mut app);

    // 按消息筛选；没有按钮的一条复制消息。
    app.overlays.picker.input.set_text("复制");
    app.picker_refresh();
    assert_eq!(app.overlays.picker.hits, [1]);
    app.picker_accept();
    assert!(!app.overlays.picker.open);
    assert_eq!(app.clipboard.copied.as_deref(), Some("已复制路径"));

    // 命令打开同一个列表；带按钮的一条执行按钮。
    app.run_action(Action::RecentNotices);
    assert!(app.overlays.picker.notices);
    app.picker_accept();
    assert!(app.editor.active().is_some_and(|doc| doc.title.is_some()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 截取错过提示的提醒和最近的提示列表，浅色与深色各一组。
#[test]
#[ignore = "截图，手动运行"]
fn shoot_notice_history() {
    for dark in [false, true] {
        let dir = sample_folder("notice-history-shot");
        let mut app = app_with(&dir.join("short.rs"), dark);
        let tag = if dark { "dark" } else { "light" };
        app.notify(NoticeKind::Done, "已下载「short.rs」");
        app.notify(NoticeKind::Info, "不同主机之间不能移动，已改为复制");
        app.notify_with(NoticeKind::Warning, "推送被拒绝", NoticeAction::GitOutput);
        app.notify(NoticeKind::Error, "无法保存「short.rs」：磁盘已满");
        app.notice_tick(Instant::now() + Duration::from_secs(60));
        shoot(&mut app, &format!("notice-missed-{tag}"));
        app.open_notice_history();
        shoot(&mut app, &format!("notice-history-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
