use super::*;

fn texts(lines: &[&str], kind: Kind) -> Vec<String> {
    change(lines, kind).into_iter().map(|l| l.text).collect()
}

#[test]
fn headings_are_set_replaced_and_toggled_back() {
    assert_eq!(texts(&["标题"], Kind::Heading(2)), ["## 标题"]);
    assert_eq!(texts(&["### 标题"], Kind::Heading(1)), ["# 标题"]);
    // 已经是这一级时改回正文；⌘0 总是改回正文。
    assert_eq!(texts(&["## 标题"], Kind::Heading(2)), ["标题"]);
    assert_eq!(texts(&["## 标题"], Kind::Heading(0)), ["标题"]);
    // 引用和列表里的标题写在标记之后；`#tag` 不是标题。
    assert_eq!(texts(&["> - 一项"], Kind::Heading(3)), ["> - ### 一项"]);
    assert_eq!(texts(&["#tag"], Kind::Heading(1)), ["# #tag"]);
    // 光标随内容移动。
    let line = &change(&["## 标题"], Kind::Heading(4))[0];
    assert_eq!((line.old_start, line.new_start), (3, 5));
}

#[test]
fn quotes_and_lists_toggle_on_every_selected_line() {
    assert_eq!(texts(&["一", "", "二"], Kind::Quote), ["> 一", "", "> 二"]);
    assert_eq!(texts(&["> 一", ">> 二"], Kind::Quote), ["一", "> 二"]);
    assert_eq!(texts(&["一", "二"], Kind::Ordered), ["1. 一", "2. 二"]);
    assert_eq!(texts(&["- 一", "* 二"], Kind::Ordered), ["1. 一", "2. 二"]);
    assert_eq!(texts(&["1. 一", "2. 二"], Kind::Ordered), ["一", "二"]);
    // 任务框跟着换记号，去掉列表时一起去掉。
    assert_eq!(texts(&["1. [x] 做完"], Kind::Bullet), ["- [x] 做完"]);
    assert_eq!(texts(&["- [ ] 待办"], Kind::Bullet), ["待办"]);
    // 引用里的列表保留引用和缩进。
    assert_eq!(texts(&[">   二"], Kind::Bullet), [">   - 二"]);
}

#[test]
fn a_word_becomes_a_fenced_block_without_consuming_its_neighbours() {
    for (line, expected) in [
        ("测试文本", "```\n测试文本\n```"),
        ("前文 测试文本 后文", "前文 \n\n```\n测试文本\n```\n\n 后文"),
        ("**测试文本**", "```\n测试文本\n```"),
        ("***测试文本***", "```\n测试文本\n```"),
        ("==**测试文本**==", "```\n测试文本\n```"),
        ("**==测试文本==**", "```\n测试文本\n```"),
        ("~~测试文本~~", "```\n测试文本\n```"),
        ("`测试文本`", "```\n测试文本\n```"),
        ("> 测试文本", "> ```\n> 测试文本\n> ```"),
        ("- 测试文本", "- ```\n  测试文本\n  ```"),
        ("> 12. 测试文本", "> 12. ```\n>     测试文本\n>     ```"),
        (
            "- [x] 测试文本",
            "- [x] \n      \n      ```\n      测试文本\n      ```",
        ),
        ("## 测试文本", "```\n测试文本\n```"),
    ] {
        let start = line.find("测试文本").unwrap();
        let (actual, caret) = fenced_word(line, start..start + "测试文本".len()).unwrap();
        assert_eq!(actual, expected, "{line}");
        assert!(actual[..caret].ends_with("```"));
    }
}

#[test]
fn extracting_a_word_does_not_split_partial_or_unsupported_inline_syntax() {
    for line in [
        "**前文 测试文本 后文**",
        "==前文 测试文本 后文==",
        "`前文 测试文本 后文`",
        "[测试文本](https://example.com)",
        "$测试文本$",
        "**测试文本",
        "测试文本**",
    ] {
        let start = line.find("测试文本").unwrap();
        assert_eq!(
            fenced_word(line, start..start + "测试文本".len()),
            None,
            "{line}"
        );
    }
}

#[test]
fn link_targets_are_found_while_typing_a_path() {
    assert_eq!(link_target("见 [文档]("), Some((13, Target::File)));
    assert_eq!(link_target("![图](img/a"), Some((7, Target::Image)));
    assert_eq!(link_target("[x](#概"), Some((4, Target::Anchor)));
    // 网址、锚点、已经结束的地址和行内代码里不补全。
    assert_eq!(link_target("[x](https://a"), None);
    assert_eq!(link_target("[x](http:"), None);
    // 只写了网址的开头时仍然补全：`ma`、`ht` 也是文件名的开头。
    assert_eq!(link_target("[x](ma"), Some((4, Target::File)));
    assert_eq!(link_target("[x](a.md) 后面"), None);
    assert_eq!(link_target("`[x](a"), None);
    assert_eq!(link_target("没有链接"), None);
}

#[test]
fn slash_opens_the_command_list_at_a_word_start() {
    assert_eq!(slash("/"), Some(0));
    assert_eq!(slash("- /标题"), Some(2));
    assert_eq!(slash("文字 /h"), Some(7));
    // 中文输入法的全角斜杠和顿号同样呼出。
    assert_eq!(slash("／"), Some(0));
    assert_eq!(slash("、"), Some(0));
    assert_eq!(slash("文字 、h"), Some(7));
    // 词中、路径、网址、链接地址和行内代码中的 `/` 不呼出。
    assert_eq!(slash("a/b"), None);
    assert_eq!(slash("a／b"), None);
    assert_eq!(slash("甲、乙"), None);
    assert_eq!(slash("见 /usr/bin"), None);
    assert_eq!(slash("https://"), None);
    assert_eq!(slash("[a](/"), None);
    assert_eq!(slash("`a /"), None);
    assert_eq!(slash("/h 1"), None);
}
