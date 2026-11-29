//! 表格尺寸对话框：确认前零修改、有效尺寸、取消与一次撤销、异步文档变化。

use super::*;
use crate::app::git::form::FormKind;
use crate::app::preview::markdown::slash::Slash;
use crate::app::preview::markdown::suggest::Hit;
use crate::keymap::Action;
use crate::layout::DialogPart;
use winc_core::Selection;
use winc_preview::markdown::Block;
use winit::event::Ime;
use winit::keyboard::{Key, NamedKey};

fn dimensions(app: &mut App, rows: &str, columns: &str) {
    let dialog = app.overlays.form_dialog.as_mut().unwrap();
    dialog.name.set_text(rows);
    dialog.second.set_text(columns);
}

fn cancel(app: &mut App) {
    let rect = app.dialog_layout().cancel;
    app.click_form_dialog(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
}

fn table_shape(app: &App) -> (usize, usize) {
    let parsed = winc_preview::markdown::parse(&doc_text(app));
    let (columns, rows) = parsed
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Table(columns, rows, _) => Some((columns.len(), rows.len())),
            _ => None,
        })
        .expect("插入了可解析的 Markdown 表格");
    (rows, columns)
}

#[test]
fn table_dimensions_are_confirmed_before_one_undoable_insertion() {
    for (rows, columns) in [(1, 1), (3, 4)] {
        let original = "前文\n\n";
        let (mut app, dir) = live_doc("md-table-insert", original);
        app.select(original.chars().count(), original.chars().count());
        let selection = app.editor.active().unwrap().selection;
        let revision = app.editor.active().unwrap().revision;
        assert!(app.run_action(Action::MarkdownTable));
        let dialog = app.overlays.form_dialog.as_ref().unwrap();
        assert!(matches!(dialog.kind, FormKind::MarkdownTable(_)));
        assert_eq!(dialog.name.text(), "2");
        assert_eq!(dialog.second.text(), "2");
        assert_eq!(app.focus, Focus::Dialog);
        assert_eq!(doc_text(&app), original);
        assert_eq!(app.editor.active().unwrap().selection, selection);
        assert_eq!(app.editor.active().unwrap().revision, revision);
        paint(&mut app);
        let layout = app.dialog_layout();
        assert!(layout.branch.w > 0.0 && layout.second.w > 0.0);
        app.form_focus_move(false);
        assert_eq!(
            app.overlays.form_dialog.as_ref().unwrap().focus,
            DialogPart::Second
        );
        dimensions(&mut app, &rows.to_string(), &columns.to_string());
        app.submit_form_dialog();
        assert!(app.overlays.form_dialog.is_none());
        assert_eq!(app.focus, Focus::Editor);
        assert_eq!(table_shape(&app), (rows, columns));
        settle(&mut app);
        app.run(Command::Undo);
        assert_eq!(doc_text(&app), original);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn invalid_table_dimensions_and_cancellation_leave_the_document_untouched() {
    let original = "正文";
    let (mut app, dir) = live_doc("md-table-invalid", original);
    assert!(app.run_action(Action::MarkdownTable));
    for (rows, columns) in [
        ("", "2"),
        ("0", "2"),
        ("101", "2"),
        ("1", "33"),
        ("100", "32"),
        ("-1", "2"),
        ("1.5", "2"),
        ("999999999999999999999999999999", "2"),
    ] {
        dimensions(&mut app, rows, columns);
        let plan = app.form_plan(app.overlays.form_dialog.as_ref().unwrap());
        assert!(!plan.enabled, "{rows} × {columns}");
        assert!(plan.problem.is_some());
        app.submit_form_dialog();
        assert!(app.overlays.form_dialog.is_some());
        assert_eq!(doc_text(&app), original);
    }
    cancel(&mut app);
    assert!(app.overlays.form_dialog.is_none());
    assert_eq!(doc_text(&app), original);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_table_dialog_never_inserts_into_a_changed_document_or_selection() {
    let (mut app, dir) = live_doc("md-table-stale", "原文");
    assert!(app.run_action(Action::MarkdownTable));
    app.editor.active_mut().unwrap().selection = Selection::point(1);
    assert!(
        !app.form_plan(app.overlays.form_dialog.as_ref().unwrap())
            .enabled
    );
    app.submit_form_dialog();
    assert_eq!(doc_text(&app), "原文");
    app.close_form_dialog();

    assert!(app.run_action(Action::MarkdownTable));
    app.editor
        .active_mut()
        .unwrap()
        .execute(Command::Insert("变".into()), 10, 4);
    let changed = doc_text(&app);
    app.submit_form_dialog();
    assert!(app.overlays.form_dialog.is_some());
    assert_eq!(doc_text(&app), changed);
    app.close_form_dialog();
    settle(&mut app);

    assert!(app.run_action(Action::MarkdownTable));
    let other = dir.join("OTHER.md");
    std::fs::write(&other, "另一文档").unwrap();
    app.open_path(&other);
    app.submit_form_dialog();
    assert_eq!(doc_text(&app), "另一文档");
    app.close_form_dialog();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_slash_table_command_keeps_its_trigger_until_confirmation() {
    for confirm in [false, true] {
        let (mut app, dir) = live_doc("md-table-slash", "前文 ");
        app.select(3, 3);
        app.start_live_editing();
        app.track_suggest();
        app.run(Command::Insert("/table".into()));
        app.track_suggest();
        let index = app
            .preview
            .markdown
            .suggest
            .hits
            .iter()
            .position(|hit| *hit == Hit::Command(Slash::Table))
            .unwrap();
        let original = doc_text(&app);
        let revision = app.editor.active().unwrap().revision;
        app.accept_suggest(index);
        assert_eq!(app.focus, Focus::Dialog);
        assert_eq!(doc_text(&app), original);
        assert_eq!(app.editor.active().unwrap().revision, revision);
        if confirm {
            dimensions(&mut app, "4", "3");
            app.submit_form_dialog();
            assert!(!doc_text(&app).contains("/table"));
            assert!(doc_text(&app).starts_with("前文 \n\n"));
            assert_eq!(table_shape(&app), (4, 3));
            app.run(Command::Undo);
            assert_eq!(doc_text(&app), original);
        } else {
            cancel(&mut app);
            assert_eq!(doc_text(&app), original);
            assert_eq!(app.editor.active().unwrap().revision, revision);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn composing_table_dimensions_does_not_submit_or_close_the_dialog() {
    let (mut app, dir) = live_doc("md-table-ime", "原文");
    assert!(app.run_action(Action::MarkdownTable));
    app.on_ime(Ime::Preedit("3".into(), Some((1, 1))));
    assert!(app.dialog_key(&Key::Named(NamedKey::Enter), "", false));
    assert!(app.overlays.form_dialog.is_some());
    assert_eq!(app.focus, Focus::Dialog);
    app.on_ime(Ime::Commit("3".into()));
    assert_eq!(app.overlays.form_dialog.as_ref().unwrap().name.text(), "3");
    assert_eq!(doc_text(&app), "原文");

    app.on_ime(Ime::Preedit("4".into(), Some((1, 1))));
    assert!(app.dialog_key(&Key::Named(NamedKey::Escape), "", false));
    assert!(app.overlays.form_dialog.is_some());
    app.on_ime(Ime::Preedit(String::new(), None));
    assert!(app.dialog_key(&Key::Named(NamedKey::Escape), "", false));
    assert!(app.overlays.form_dialog.is_none());
    assert_eq!(doc_text(&app), "原文");
    let _ = std::fs::remove_dir_all(&dir);
}
