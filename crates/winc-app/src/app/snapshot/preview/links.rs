//! 预览链接右键菜单的测试：复制显示文字和地址，以及控件和空白处的命中。

use super::*;

fn preview_source(dir: &Path, source: &str) -> App {
    let path = dir.join("links.md");
    std::fs::write(&path, source).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    app
}

fn centre(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

fn link_position(app: &App, url: &str) -> (f32, f32) {
    centre(
        app.hits
            .markdown_links
            .iter()
            .find(|(_, target, ..)| target == url)
            .unwrap()
            .0,
    )
}

fn copy_at(app: &mut App, at: (f32, f32), command: MenuCommand, expected: &str) {
    right_click(app, at);
    assert!(menu_commands(app).contains(&(command, true)));
    app.run_menu_command(command);
    assert_eq!(app.clipboard.copied.as_deref(), Some(expected));
}

#[test]
fn preview_offers_to_reveal_only_documents_with_a_path() {
    let dir = sample_folder("md-preview-reveal");
    let source = "# Heading\n\nText.\n";
    let mut app = preview_source(&dir, source);
    let reveal_entries = |app: &mut App| {
        let at = centre(app.preview.markdown.area);
        right_click(app, at);
        let id = app.editor.active().unwrap().id;
        assert!(
            matches!(app.overlays.context_menu.as_ref().unwrap().target, MenuTarget::Markdown { stamp, .. } if stamp.is_current(&app) && app.editor.active().unwrap().id == id)
        );
        menu_commands(app)
            .into_iter()
            .filter(|&(c, _)| c == MenuCommand::Reveal)
            .collect::<Vec<_>>()
    };
    for mode in [PreviewMode::Split, PreviewMode::Preview] {
        app.set_preview_mode(mode);
        settle(&mut app);
        assert_eq!(reveal_entries(&mut app), [(MenuCommand::Reveal, true)]);
        app.overlays.context_menu = None;
    }

    app.new_file();
    app.use_language(winc_syntax::find("markdown").unwrap());
    app.run(Command::Insert(source.into()));
    app.set_preview_mode(PreviewMode::Source);
    paint(&mut app);
    let text = app.layout.text;
    let at = (text.x + 20.0, text.y + app.fonts.line_height / 2.0);
    right_click(&mut app, at);
    assert!(matches!(
        app.overlays.context_menu.as_ref().unwrap().target,
        MenuTarget::Editor(_)
    ));
    assert!(
        !menu_commands(&app)
            .iter()
            .any(|&(c, _)| c == MenuCommand::Reveal)
    );
    app.overlays.context_menu = None;
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    assert!(reveal_entries(&mut app).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preview_link_menu_copies_the_label_and_relative_url_in_both_modes() {
    use crate::app::input::context_menu::MenuEntry;
    use MenuCommand::{CopyLinkText, CopyLinkUrl};

    let url = "../docs/./guide%20page.md#setup";
    let source = format!("[Read **the** `guide`]({url}) and [other label]({url})\n");
    let dir = sample_folder("md-link-copy");
    let mut app = preview_source(&dir, &source);
    for mode in [PreviewMode::Split, PreviewMode::Preview] {
        app.set_preview_mode(mode);
        settle(&mut app);
        let first = link_position(&app, url);
        let last = centre(
            app.hits
                .markdown_links
                .iter()
                .rfind(|(_, target, ..)| target == url)
                .unwrap()
                .0,
        );
        right_click(&mut app, first);
        let entries = &app.overlays.context_menu.as_ref().unwrap().entries;
        // 本地的格式子菜单与上游链接操作共存，复制组仍连续排列，不依赖整个菜单的首项。
        assert!(entries.iter().any(|entry| matches!(
            entry,
            MenuEntry::Submenu(_, items)
                if items.iter().any(|item| matches!(
                    item,
                    MenuEntry::Item(MenuCommand::MarkdownFormat(_), _)
                ))
        )));
        assert!(entries.windows(3).any(|group| group
            == [
                MenuEntry::Item(CopyLinkText, true),
                MenuEntry::Item(CopyLinkUrl, true),
                MenuEntry::Separator,
            ]));
        app.run_menu_command(CopyLinkText);
        assert_eq!(app.clipboard.copied.as_deref(), Some("Read the guide"));
        copy_at(&mut app, first, CopyLinkUrl, url);
        copy_at(&mut app, last, CopyLinkText, "other label");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
