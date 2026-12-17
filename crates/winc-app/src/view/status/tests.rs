use super::*;
use winc_editor::{Document, DocumentId, PreviewKind, PreviewMode};

fn markdown_document() -> Document {
    let mut doc = Document::from_text(DocumentId(1), "one two three\n");
    doc.set_language("README.md");
    assert_eq!(doc.preview_kind(), Some(PreviewKind::Markdown));
    doc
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
