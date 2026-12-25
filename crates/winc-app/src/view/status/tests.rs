use super::*;
use winc_editor::{Document, DocumentId, PreviewKind, PreviewMode};

fn markdown_document() -> Document {
    let mut doc = Document::from_text(DocumentId(1), "one two three\n");
    doc.set_language("README.md");
    assert_eq!(doc.preview_kind(), Some(PreviewKind::Markdown));
    doc
}

#[test]
fn status_buttons_keep_legacy_defaults_and_distinct_active_colors() {
    for p in [&WINC_DAY, &WINC_NIGHT] {
        let locked = StatusButton::Locked.colors(p, true, false);
        assert_eq!(locked.base, None);
        assert_eq!(locked.overlay, Some(p.hover));
        assert_eq!(locked.icon, p.text);
        assert_eq!(StatusButton::Panel.colors(p, false, false).base, None);
        assert_eq!(
            StatusButton::Mode.colors(p, false, false).base,
            Some(p.selected_inactive)
        );
    }

    let mut p = WINC_NIGHT.clone();
    let icon = Color::hex(0xff2200);
    let active = Color::hex(0x0055aa);
    let pressed = Color::hex(0x102030);
    let hover = Color::hex(0x4477cc);
    ColorKey::StatusLockIcon.set(&mut p, icon);
    ColorKey::StatusSelectedIcon.set(&mut p, active);
    ColorKey::StatusPressedBg.set(&mut p, pressed);
    ColorKey::StatusHoverIcon.set(&mut p, hover);
    assert_eq!(StatusButton::Locked.colors(&p, true, true).icon, icon);
    assert_eq!(
        StatusButton::Normal.colors(&p, true, true).base,
        Some(pressed)
    );
    assert_eq!(StatusButton::Normal.colors(&p, true, false).icon, hover);
    assert_eq!(StatusButton::Mode.colors(&p, true, false).icon, active);
    assert_eq!(StatusButton::Panel.colors(&p, false, false).icon, active);
}

#[test]
fn markdown_preview_shows_its_type_and_word_count() {
    let mut doc = markdown_document();
    assert!(doc.set_preview_mode(PreviewMode::Preview));

    let items = markdown_preview_items(&doc, false, Some((3, 1))).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].0, StatusKey::Words);
    assert_eq!(items[0].1, word_label(3, 1));
    assert_eq!(items[1].0, StatusKey::Language);
    assert_eq!(items[1].1, doc.highlighter.language().name);
    assert_eq!(items[1].2, Some(StatusItem::Language));
}

#[test]
fn markdown_preview_keeps_type_while_word_count_is_pending() {
    let mut doc = markdown_document();
    assert!(doc.set_preview_mode(PreviewMode::Preview));

    let items = markdown_preview_items(&doc, false, None).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].0, StatusKey::Language);
}

#[test]
fn document_status_keeps_other_preview_modes_unchanged() {
    let mut doc = markdown_document();
    assert!(markdown_preview_items(&doc, false, Some((3, 0))).is_none());
    assert!(doc.set_preview_mode(PreviewMode::Split));
    assert!(markdown_preview_items(&doc, false, Some((3, 0))).is_none());
    doc.set_preview_mode(PreviewMode::Source);
    assert!(markdown_preview_items(&doc, false, Some((3, 0))).is_none());
    assert!(doc.set_preview_mode(PreviewMode::Preview));
    assert!(markdown_preview_items(&doc, true, Some((3, 0))).is_none());
}
