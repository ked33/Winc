//! `markdown` 一节配置项的读写规则。

use super::*;

/// `markdown` 一节。
pub(super) const MARKDOWN: &[Field] = &[
    Field {
        key: "defaultView",
        hint: Hint::String,
        read: |config, value, name, problems| {
            config.markdown_default_view = MarkdownView::ALL
                .into_iter()
                .find(|view| Some(view.as_str()) == value.as_str());
            if config.markdown_default_view.is_none() {
                problems.push(t!("config-markdown-default-view-invalid", name = name));
            }
        },
        write: |config| Some(Json::String(config.markdown_default_view?.as_str().into())),
    },
    Field {
        key: "splitPreviewPosition",
        hint: Hint::String,
        read: |config, value, name, problems| {
            config.split_preview_position = match value.as_str() {
                Some("right") => Some(SplitPosition::Right),
                Some("left") => Some(SplitPosition::Left),
                Some("bottom") => Some(SplitPosition::Bottom),
                Some("top") => Some(SplitPosition::Top),
                _ => {
                    problems.push(t!("config-split-preview-position-invalid", name = name));
                    None
                }
            };
        },
        write: |config| {
            let value = match config.split_preview_position? {
                SplitPosition::Right => "right",
                SplitPosition::Left => "left",
                SplitPosition::Bottom => "bottom",
                SplitPosition::Top => "top",
            };
            Some(Json::String(value.into()))
        },
    },
    bool_field!("remoteImages", markdown_remote_images),
    Field {
        key: "imageBrightness",
        hint: Hint::Number,
        read: |config, value, name, problems| {
            let label = t!("config-label-image-brightness");
            let range = Config::MARKDOWN_IMAGE_BRIGHTNESS_RANGE;
            config.markdown_image_brightness =
                read_number(value, name, range, label, problems).map(|value| value.round() as u8);
        },
        write: |config| {
            config
                .markdown_image_brightness
                .map(|value| number(f32::from(value)))
        },
    },
    bool_field!("keepPreviewCache", markdown_keep_preview_cache),
    bool_field!("stopOffscreenLayout", markdown_stop_offscreen_layout),
    bool_field!("diagnostics", markdown_diagnostics),
    string_field!("font", markdown_font),
    Field {
        key: "size",
        hint: Hint::Number,
        read: |config, value, name, problems| {
            let label = t!("config-label-font-size");
            config.markdown_size =
                read_number(value, name, Config::EDITOR_SIZE_RANGE, label, problems)
        },
        write: |config| config.markdown_size.map(number),
    },
    weight_field!(markdown_font_weight),
    bool_field!("lineNumbers", markdown_line_numbers),
    bool_field!("sourceLineNumbers", markdown_source_line_numbers),
    bool_field!("minimap", markdown_minimap),
    Field {
        key: "outline",
        hint: Hint::Bool,
        read: |config, value, _, _| {
            if config.markdown_toc.is_none() {
                config.markdown_toc = value.as_bool();
            }
        },
        write: |_| None,
    },
    bool_field!("toc", markdown_toc),
    bool_field!("strictLineBreaks", markdown_strict_breaks),
    bool_field!("frontVertical", markdown_front_vertical),
    bool_field!("numberHeadings", markdown_number_headings),
    bool_field!("drag", markdown_drag),
    bool_field!("multiCursor", markdown_multi_cursor),
    bool_field!("shortcuts", markdown_shortcuts),
    bool_field!("focusMode", markdown_focus),
    bool_field!("typewriterMode", markdown_typewriter),
    string_field!("imageFolder", markdown_image_folder),
    string_field!("imageName", markdown_image_name),
    Field {
        key: "textWidth",
        hint: Hint::String,
        read: |config, value, name, problems| {
            config.markdown_text_width = match value.as_str() {
                Some("standard") => Some(TextWidth::Standard),
                Some("wide") => Some(TextWidth::Wide),
                Some("full") => Some(TextWidth::Full),
                _ => {
                    problems.push(t!("config-text-width-invalid", name = name));
                    None
                }
            };
        },
        write: |config| {
            let value = match config.markdown_text_width? {
                TextWidth::Standard => "standard",
                TextWidth::Wide => "wide",
                TextWidth::Full => "full",
            };
            Some(Json::String(value.into()))
        },
    },
    bool_field!("fitTablesToTextWidth", markdown_fit_tables),
    bool_field!("autoSpacing", markdown_auto_spacing),
];
