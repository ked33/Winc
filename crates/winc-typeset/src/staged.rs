//! 大列表、表格以及空闲容器的分帧排版。进度拥有已完成内容，整块完成前不发布文字或交互范围。

use std::collections::BTreeMap;
use std::time::Instant;

use super::*;
use crate::block::{DetailsLayout, QuoteLayout};
use crate::code::CodeWork;
use crate::table::{TableLayout, TableRow};

/// 叶段、表格行或单元格数量的分帧阈值；普通小块仍走同步路径。
const STAGED_MIN: usize = 64;
/// 短表格里的长单元格也应分帧；按解析后的 UTF-8 文字字节数计算。
const TABLE_BYTES: usize = 16 * 1024;
/// 草稿仅索引矮项，避免长公式或装饰跨越整块后使每次草稿扫描全部前缀。
const DRAFT_ITEM_HEIGHT: f32 = 120.0;
/// 没有叶段的深层容器也要有界让出；普通列表项不因追加标记而单独占用一步。
const LIST_STRUCTURE_STEPS: usize = 128;

/// 一个尚未完成的大块。调用方保持原解析块和排版条件不变；任何条件变化时丢弃此进度。
///
/// 每次 [`Self::advance`] 在叶段、单元格测量、单元格排版或有界的空项/容器遍历之间检查时限。
/// 单个叶段、单元格、首次依赖收集以及行/整块收尾仍不可中断，时限用于在这些单位之间让出
/// 界面线程，并非硬实时保证。半行与未完成表格不会发布为可交互结果。
pub struct StagedBlock {
    work: Work,
    out: Out,
    text: String,
    chars: usize,
    toggles: HashMap<u64, u32>,
    memo: Vec<u64>,
    images: Option<HashSet<PathBuf>>,
    draft: BTreeMap<(u32, usize), ()>,
    finished: bool,
}

enum Work {
    List(ListWork),
    Table(TableWork),
    Container(ListWork),
}

impl StagedBlock {
    /// 为足够大的普通列表或顶层表格建立进度；小块、含其他容器或任务项的列表返回 `None`。
    ///
    /// 列表允许段落、标题和嵌套列表。这里仅检查结构，不复制原文或生成绘制项。
    pub fn new(block: &Block) -> Option<Self> {
        Self::with_idle_tables(block, false)
    }

    /// 空闲预排按叶段、代码行或单元格让出；调用方先限制单个叶段与整体输出的成本。
    /// 收起的 details 只排标题，未完成容器不会发布文字、草稿或交互范围。
    pub fn for_idle(block: &Block) -> Option<Self> {
        let work = match block {
            Block::List(..) | Block::Quote(..) | Block::Footnote(..) | Block::Details { .. } => {
                Work::Container(ListWork::default())
            }
            Block::Code { lang, .. } if lang != "mermaid" => Work::Container(ListWork::default()),
            Block::Table(..) => return Self::with_idle_tables(block, true),
            _ => return None,
        };
        Some(Self::from_work(work))
    }

    fn with_idle_tables(block: &Block, idle_tables: bool) -> Option<Self> {
        let work = match block {
            Block::List(..) if list_size(block).is_some_and(|n| n > STAGED_MIN) => {
                Work::List(ListWork::default())
            }
            Block::Table(aligns, rows, _)
                if large_table(rows) || idle_tables && rows.iter().any(|row| !row.is_empty()) =>
            {
                let cols = rows
                    .iter()
                    .map(Vec::len)
                    .max()
                    .unwrap_or(0)
                    .max(aligns.len());
                if cols == 0 {
                    return None;
                }
                Work::Table(TableWork::new(cols))
            }
            _ => return None,
        };
        Some(Self::from_work(work))
    }

    fn from_work(work: Work) -> Self {
        Self {
            work,
            out: Out::default(),
            text: String::new(),
            chars: 0,
            toggles: HashMap::new(),
            memo: Vec::new(),
            images: None,
            draft: BTreeMap::new(),
            finished: false,
        }
    }

    /// 此进度使用过的缓存键。进度本身拥有完成的绘制项，缓存被回收也不会丢失完成的工作。
    pub fn memo_keys(&self) -> &[u64] {
        &self.memo
    }

    /// 是否依赖任一已变化的图片，包括尚未排到的列表项或表格单元格。
    ///
    /// 第一次有效续排时解析可见内容的图片地址，跳过收起的正文；此后不重扫。
    /// 尚未开始的进度返回 `false`。
    pub fn uses_any(&self, paths: &[PathBuf]) -> bool {
        self.images
            .as_ref()
            .is_some_and(|images| paths.iter().any(|path| images.contains(path)))
    }

    /// 返回已排好且与 `from..to` 相交的列表草稿，坐标仍相对顶层块，块高采用调用方的估算。
    ///
    /// 草稿只供绘制：没有文字偏移、原文映射、锚点或交互项，调用方必须继续标记该块未完成。
    /// 表格在列宽、表头和水平滚动范围全部确定之前不发布草稿。高于 120 逻辑像素的装饰或
    /// 公式等到完整排版后显示；索引只访问视口附近的矮项，不克隆已经完成的整段前缀。
    pub fn preview(&self, height: f32, from: f32, to: f32) -> LaidBlock {
        if self.finished
            || !matches!(&self.work, Work::List(_))
            || !from.is_finite()
            || !to.is_finite()
            || from >= to
        {
            return LaidBlock {
                height,
                ..LaidBlock::default()
            };
        }
        let start = (ordered_y(from - DRAFT_ITEM_HEIGHT), 0);
        let end = (ordered_y(to), usize::MAX);
        let mut indices: Vec<_> = self
            .draft
            .range(start..=end)
            .filter_map(|(&(_, index), _)| {
                let (top, bottom) = self.out.items[index].span_y();
                (top <= to && bottom >= from).then_some(index)
            })
            .collect();
        // y 索引用于查询；绘制顺序仍和最终结果相同，底色不能盖住文字。
        indices.sort_unstable();
        let items = indices
            .into_iter()
            .map(|index| {
                let mut item = self.out.items[index].clone();
                if let Item::Text { span, .. } = &mut item {
                    *span = None;
                }
                item
            })
            .collect();
        LaidBlock::new(height, items, Vec::new(), "".into(), 0, Box::default())
    }

    /// 继续排版，到时让出；仅在整块完成时返回准确的排版结果，之后调用返回 `None`。
    ///
    /// `block` 必须是创建进度时的同一解析块；字号、配色、宽度、图片状态也必须保持不变。
    /// 仅供不含活动原文叶段的块使用，`cx.raw` 和 `cx.cell` 都必须为 `None`。
    pub fn advance(
        &mut self,
        cx: &mut Cx<'_, '_>,
        block: &Block,
        width: f32,
        env: Env,
        deadline: Instant,
    ) -> Option<LaidBlock> {
        if self.finished || cx.raw.is_some() || cx.cell.is_some() {
            return None;
        }
        self.images
            .get_or_insert_with(|| image_dependencies(block, cx));
        // Cx 由同一帧里的其他块共用；只交换缓冲，不复制已完成的文字或绘制项。
        std::mem::swap(&mut cx.text, &mut self.text);
        std::mem::swap(&mut cx.chars, &mut self.chars);
        std::mem::swap(&mut cx.toggles, &mut self.toggles);
        let previous = cx.memo.take_touched();
        let height = loop {
            let first = self.out.items.len();
            let done = match &mut self.work {
                Work::List(work) | Work::Container(work) => {
                    work.step(cx, block, width, env, &mut self.out)
                }
                Work::Table(work) => work
                    .step(cx, block, 0.0, 0.0, width, env, &mut self.out)
                    .map(|flow| flow.height),
            };
            if matches!(&self.work, Work::List(_)) {
                // 叶段内部的底色插入只移动本次新增项；已有前缀的序号始终稳定。
                for (offset, item) in self.out.items[first..].iter().enumerate() {
                    if !draft_item(item) {
                        continue;
                    }
                    let (top, bottom) = item.span_y();
                    if bottom - top <= DRAFT_ITEM_HEIGHT {
                        self.draft.insert((ordered_y(top), first + offset), ());
                    }
                }
            }
            if done.is_some() || Instant::now() >= deadline {
                break done;
            }
        };
        self.memo.extend(cx.memo.take_touched());
        for &key in &previous {
            cx.memo.touch(key);
        }
        std::mem::swap(&mut cx.text, &mut self.text);
        std::mem::swap(&mut cx.chars, &mut self.chars);
        std::mem::swap(&mut cx.toggles, &mut self.toggles);
        let height = height?;
        self.finished = true;
        self.draft.clear();
        self.memo.sort_unstable();
        self.memo.dedup();
        let out = std::mem::take(&mut self.out);
        let mut laid = LaidBlock::new(
            height,
            out.items,
            out.anchors,
            std::mem::take(&mut self.text).into_boxed_str(),
            self.chars,
            std::mem::take(&mut self.memo).into_boxed_slice(),
        );
        laid.scrolls = out.scrolls;
        laid.preview = out.preview;
        Some(laid)
    }
}

fn image_dependencies(root: &Block, cx: &Cx<'_, '_>) -> HashSet<PathBuf> {
    let mut paths = HashSet::new();
    let mut add = |inline: &Inline| {
        for image in &inline.images {
            let url = match &image.dark {
                Some(dark) if cx.dark => dark,
                _ => &image.url,
            };
            if let Some(path) = (cx.image_path)(url) {
                paths.insert(path);
            }
        }
    };
    let mut blocks = vec![root];
    let mut toggles = HashMap::<u64, u32>::new();
    while let Some(block) = blocks.pop() {
        match block {
            Block::Paragraph(inline) | Block::Heading(_, inline) => add(inline),
            Block::List(_, items) => {
                blocks.extend(items.iter().rev().flat_map(|item| item.blocks.iter().rev()));
            }
            Block::Table(_, rows, _) => {
                for cell in rows.iter().flatten() {
                    add(cell);
                }
            }
            Block::Quote(_, inner) | Block::Footnote(_, inner) => {
                blocks.extend(inner.iter().rev());
            }
            Block::Details {
                summary,
                blocks: inner,
                ..
            } => {
                add(summary);
                let occurrence = toggles.entry(details_id(block)).or_default();
                let open = details_open(block, cx.repeat, *occurrence, cx.toggled);
                *occurrence += 1;
                if open {
                    blocks.extend(inner.iter().rev());
                }
            }
            Block::Code { .. } | Block::Math(..) | Block::Rule(_) => {}
        }
    }
    paths
}

fn large_table(rows: &[Vec<Inline>]) -> bool {
    let mut cells = 0usize;
    let mut bytes = 0usize;
    for row in rows {
        cells = cells.saturating_add(row.len());
        for cell in row {
            bytes = bytes.saturating_add(cell.text.len());
        }
        if cells >= STAGED_MIN || bytes >= TABLE_BYTES {
            return true;
        }
    }
    rows.len() > STAGED_MIN
}

fn draft_item(item: &Item) -> bool {
    matches!(
        item,
        Item::Text { .. }
            | Item::Fill { .. }
            | Item::Corners { .. }
            | Item::Highlight { .. }
            | Item::Path { .. }
            | Item::Polygon { .. }
    )
}

/// 有限浮点坐标的整数排序键；负坐标也与数值顺序一致。
fn ordered_y(y: f32) -> u32 {
    let bits = y.to_bits();
    if bits & (1 << 31) == 0 {
        bits ^ (1 << 31)
    } else {
        !bits
    }
}

fn list_size(block: &Block) -> Option<usize> {
    match block {
        Block::Paragraph(_) | Block::Heading(..) => Some(1),
        Block::List(_, items) => {
            let mut size = 0usize;
            for item in items {
                if item.task.is_some() || item.bare {
                    return None;
                }
                size = size.saturating_add(usize::from(item.blocks.is_empty()));
                for block in &item.blocks {
                    size = size.saturating_add(list_size(block)?);
                }
            }
            Some(size)
        }
        _ => None,
    }
}

/// 子块路径只保存下标，不持有 AST 引用，也不复制尚未排版的原文。
#[derive(Clone)]
enum Edge {
    Item(usize, usize),
    Child(usize),
}

type Path = Vec<Edge>;

fn at_path<'a>(mut block: &'a Block, path: &[Edge]) -> &'a Block {
    for edge in path {
        block = match (edge, block) {
            (Edge::Item(item, child), Block::List(_, items)) => &items[*item].blocks[*child],
            (Edge::Child(child), Block::Quote(_, blocks) | Block::Footnote(_, blocks))
            | (Edge::Child(child), Block::Details { blocks, .. }) => &blocks[*child],
            _ => unreachable!("分帧容器的结构在续排期间不变"),
        };
    }
    block
}

#[derive(Default)]
struct ListWork {
    stack: Vec<Node>,
    last: Option<Flow>,
    started: bool,
}

enum Node {
    Block {
        path: Path,
        x: f32,
        y: f32,
        width: f32,
        env: Env,
    },
    List(ListCursor),
    Blocks(BlocksCursor),
    Finish(Finish),
    Table {
        path: Path,
        x: f32,
        y: f32,
        width: f32,
        env: Env,
        work: TableWork,
    },
    Code {
        path: Path,
        x: f32,
        y: f32,
        width: f32,
        work: CodeWork,
    },
}

enum Finish {
    Quote(QuoteLayout),
    Details(DetailsLayout),
    Footnote {
        label: String,
        x: f32,
        y: f32,
        env: Env,
    },
}

struct ListCursor {
    path: Path,
    x: f32,
    y: f32,
    width: f32,
    env: Env,
    top: f32,
    next: usize,
    waiting: bool,
    first_baseline: Option<f32>,
    bullet_left: Option<f32>,
}

struct BlocksCursor {
    path: Path,
    item: Option<usize>,
    x: f32,
    y: f32,
    width: f32,
    env: Env,
    top: f32,
    next: usize,
    below: Option<f32>,
    waiting: bool,
    first_baseline: Option<f32>,
}

impl BlocksCursor {
    fn container(path: Path, x: f32, y: f32, width: f32, env: Env) -> Self {
        Self {
            path,
            item: None,
            x,
            y,
            width,
            env,
            top: y,
            next: 0,
            below: None,
            waiting: false,
            first_baseline: None,
        }
    }
}

impl ListWork {
    /// 走到下一个叶段为止；空项或深层容器有界让出，不重扫已完成的列表项。
    fn step(
        &mut self,
        cx: &mut Cx<'_, '_>,
        root: &Block,
        width: f32,
        env: Env,
        out: &mut Out,
    ) -> Option<f32> {
        if !self.started {
            self.started = true;
            self.stack.push(Node::Block {
                path: Vec::new(),
                x: 0.0,
                y: 0.0,
                width,
                env,
            });
        }
        for _ in 0..LIST_STRUCTURE_STEPS {
            let Some(node) = self.stack.pop() else {
                return self.last.take().map(|flow| flow.height);
            };
            match node {
                Node::Block {
                    path,
                    x,
                    y,
                    width,
                    env,
                } => {
                    let block = at_path(root, &path);
                    match block {
                        Block::List(..) => {
                            self.stack.push(Node::List(ListCursor {
                                path,
                                x,
                                y,
                                width,
                                env,
                                top: y,
                                next: 0,
                                waiting: false,
                                first_baseline: None,
                                bullet_left: None,
                            }));
                        }
                        Block::Quote(alert, _) => {
                            let layout = cx.quote_start(*alert, x, y, width, env, out);
                            let children = BlocksCursor::container(
                                path,
                                layout.x,
                                layout.top,
                                layout.width,
                                layout.env,
                            );
                            self.stack.push(Node::Finish(Finish::Quote(layout)));
                            self.stack.push(Node::Blocks(children));
                            // 提示标题本身也是一个叶段，之后再继续正文。
                            if alert.is_some() {
                                return None;
                            }
                        }
                        Block::Footnote(label, _) => {
                            let env = Env {
                                color: cx.colors.footnote,
                                ..env
                            };
                            let indent = cx.base * 2.0;
                            self.stack.push(Node::Finish(Finish::Footnote {
                                label: label.clone(),
                                x,
                                y,
                                env,
                            }));
                            self.stack.push(Node::Blocks(BlocksCursor::container(
                                path,
                                x + indent,
                                y,
                                (width - indent).max(1.0),
                                env,
                            )));
                        }
                        Block::Details { open, summary, .. } => {
                            let id = cx.toggle_id(details_id(block));
                            let layout =
                                cx.details_start(id, *open, summary, x, y, width, env, out);
                            if layout.open {
                                let children =
                                    BlocksCursor::container(path, x, layout.top, width, env);
                                self.stack.push(Node::Finish(Finish::Details(layout)));
                                self.stack.push(Node::Blocks(children));
                            } else {
                                self.last = Some(layout.heading);
                            }
                            return None;
                        }
                        Block::Table(aligns, rows, _) => {
                            let cols = rows
                                .iter()
                                .map(Vec::len)
                                .max()
                                .unwrap_or(0)
                                .max(aligns.len());
                            if cols == 0 {
                                self.last = Some(Flow {
                                    height: 0.0,
                                    first_baseline: None,
                                });
                            } else {
                                self.stack.push(Node::Table {
                                    path,
                                    x,
                                    y,
                                    width,
                                    env,
                                    work: TableWork::new(cols),
                                });
                            }
                        }
                        Block::Code { lang, .. } if lang != "mermaid" => {
                            self.stack.push(Node::Code {
                                path,
                                x,
                                y,
                                width,
                                work: CodeWork::new(),
                            });
                        }
                        _ => {
                            self.last = Some(cx.block(block, x, y, width, env, out));
                            return None;
                        }
                    }
                }
                Node::Finish(finish) => {
                    let flow = self.last.take().expect("容器正文已排好");
                    self.last = Some(match finish {
                        Finish::Quote(layout) => layout.finish(flow, out),
                        Finish::Details(layout) => layout.finish(flow),
                        Finish::Footnote { label, x, y, env } => {
                            out.anchors.push((format!("fn-{label}"), y, flow.height));
                            cx.marker(
                                &format!("{label}."),
                                x + cx.base * 2.0 - cx.base * 0.40,
                                y,
                                flow.first_baseline,
                                env.color,
                                &mut out.items,
                            );
                            flow
                        }
                    });
                }
                Node::Table {
                    path,
                    x,
                    y,
                    width,
                    env,
                    mut work,
                } => {
                    let done = work.step(cx, at_path(root, &path), x, y, width, env, out);
                    if let Some(flow) = done {
                        self.last = Some(flow);
                    } else {
                        self.stack.push(Node::Table {
                            path,
                            x,
                            y,
                            width,
                            env,
                            work,
                        });
                    }
                    return None;
                }
                Node::Code {
                    path,
                    x,
                    y,
                    width,
                    mut work,
                } => {
                    let done = work.step(cx, at_path(root, &path), x, y, width, out);
                    if let Some(flow) = done {
                        self.last = Some(flow);
                    } else {
                        self.stack.push(Node::Code {
                            path,
                            x,
                            y,
                            width,
                            work,
                        });
                    }
                    return None;
                }
                Node::List(mut state) => {
                    let Block::List(start, items) = at_path(root, &state.path) else {
                        unreachable!("分帧列表只包含已检查过的列表");
                    };
                    let indent = cx.base * LIST_INDENT;
                    let content_x = state.x + indent;
                    let marker_right = content_x - cx.base * LIST_MARKER_GAP;
                    if state.waiting {
                        let flow = self.last.take().expect("列表项已排好");
                        state.first_baseline = state.first_baseline.or(flow.first_baseline);
                        cx.list_marker(
                            &items[state.next],
                            *start,
                            state.next,
                            content_x,
                            marker_right,
                            state.top,
                            flow.first_baseline,
                            state.env,
                            &mut state.bullet_left,
                            out,
                        );
                        let empty = items[state.next].blocks.is_empty();
                        state.top += flow.height.max(if empty { cx.base * 1.5 } else { 0.0 });
                        state.next += 1;
                        state.waiting = false;
                        // 空项没有叶段可作为让出点；普通项继续排下一叶段，避免预算耗尽时
                        // 正文和标记各占一次续排调用。很深的容器由外层循环上限保证让出。
                        if empty {
                            self.stack.push(Node::List(state));
                            return None;
                        }
                    }
                    if state.next == items.len() {
                        self.last = Some(Flow {
                            height: state.top - state.y,
                            first_baseline: state.first_baseline,
                        });
                        continue;
                    }
                    if state.next > 0 {
                        state.top += cx.base * LIST_GAP;
                    }
                    let child = BlocksCursor {
                        path: state.path.clone(),
                        item: Some(state.next),
                        x: if items[state.next].bare {
                            state.x
                        } else {
                            content_x
                        },
                        y: state.top,
                        top: state.top,
                        width: if items[state.next].bare {
                            state.width
                        } else {
                            (state.width - indent).max(1.0)
                        },
                        env: Env {
                            depth: state.env.depth + 1,
                            ..state.env
                        },
                        next: 0,
                        below: None,
                        waiting: false,
                        first_baseline: None,
                    };
                    state.waiting = true;
                    self.stack.push(Node::List(state));
                    self.stack.push(Node::Blocks(child));
                }
                Node::Blocks(mut state) => {
                    let blocks = match (at_path(root, &state.path), state.item) {
                        (Block::List(_, items), Some(item)) => &items[item].blocks,
                        (Block::Quote(_, blocks) | Block::Footnote(_, blocks), None)
                        | (Block::Details { blocks, .. }, None) => blocks,
                        _ => unreachable!("子块始终属于原容器"),
                    };
                    if state.waiting {
                        let flow = self.last.take().expect("列表内的块已排好");
                        state.first_baseline = state.first_baseline.or(flow.first_baseline);
                        state.top += flow.height;
                        state.below =
                            Some(margins(&blocks[state.next], cx.base, state.env.depth > 0).1);
                        state.next += 1;
                        state.waiting = false;
                    }
                    if state.next == blocks.len() {
                        self.last = Some(Flow {
                            height: state.top - state.y,
                            first_baseline: state.first_baseline,
                        });
                        continue;
                    }
                    let margin = margins(&blocks[state.next], cx.base, state.env.depth > 0).0;
                    if let Some(below) = state.below {
                        state.top += below.max(margin);
                    }
                    let mut path = state.path.clone();
                    path.push(match state.item {
                        Some(item) => Edge::Item(item, state.next),
                        None => Edge::Child(state.next),
                    });
                    let child = Node::Block {
                        path,
                        x: state.x,
                        y: state.top,
                        width: state.width,
                        env: state.env,
                    };
                    state.waiting = true;
                    self.stack.push(Node::Blocks(state));
                    self.stack.push(child);
                }
            }
        }
        None
    }
}

struct TableWork {
    cols: usize,
    row: usize,
    cell: usize,
    min: Vec<f32>,
    max: Vec<f32>,
    layout: Option<TableLayout>,
    row_work: Option<TableRow>,
}

impl TableWork {
    fn new(cols: usize) -> Self {
        Self {
            cols,
            row: 0,
            cell: 0,
            min: Vec::new(),
            max: Vec::new(),
            layout: None,
            row_work: None,
        }
    }

    /// 先逐格测量并冻结列宽，再逐格排版、整行提交；行高和表头范围与同步路径共用。
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        cx: &mut Cx<'_, '_>,
        block: &Block,
        x: f32,
        y: f32,
        width: f32,
        env: Env,
        out: &mut Out,
    ) -> Option<Flow> {
        let Block::Table(aligns, rows, head) = block else {
            unreachable!("分帧表格的结构在续排期间不变");
        };
        if self.min.is_empty() {
            let pad = (cx.base * 0.8125).round();
            let floor = cx.base * 2.0 + pad * 2.0;
            self.min = vec![floor; self.cols];
            self.max = vec![floor; self.cols];
        }
        if self.layout.is_none() {
            while self.row < rows.len() {
                if let Some(cell) = rows[self.row].get(self.cell) {
                    let header = *head && self.row == 0;
                    let para = Para {
                        size: cx.base,
                        bold: header,
                        color: if header {
                            cx.colors.table_head_text.unwrap_or(env.color)
                        } else {
                            env.color
                        },
                        line: 1.5,
                        align: aligns.get(self.cell).copied().unwrap_or_default(),
                    };
                    let pad = (cx.base * 0.8125).round();
                    let (lo, hi) = cx.table_cell_bounds(Some(cell), para, pad);
                    self.min[self.cell] = self.min[self.cell].max(lo);
                    self.max[self.cell] = self.max[self.cell].max(hi).max(self.min[self.cell]);
                    self.cell += 1;
                    return None;
                }
                self.row += 1;
                self.cell = 0;
            }
            self.layout = Some(cx.table_layout(&self.min, &self.max, x, y, width, out.items.len()));
            self.row = 0;
        }
        let layout = self.layout.as_mut().expect("测量结束后列宽已冻结");
        if let Some(row) = rows.get(self.row) {
            let state = self
                .row_work
                .get_or_insert_with(|| cx.table_row_start(layout, out.items.len()));
            if !cx.table_row_step(
                layout,
                state,
                aligns,
                row,
                *head,
                self.row,
                &None,
                env,
                &mut out.items,
            ) {
                return None;
            }
            self.row_work = None;
            self.row += 1;
            if self.row < rows.len() {
                return None;
            }
        }
        let layout = self.layout.take().expect("所有行属于同一个表格");
        Some(cx.table_finish(layout, aligns, &None, &mut out.items, &mut out.scrolls))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_cx(
        bleed: (f32, f32),
        dark: bool,
        image_path: &dyn Fn(&str) -> Option<PathBuf>,
        check: impl FnMut(&mut Cx<'_, '_>),
    ) {
        with_toggled_cx(bleed, dark, image_path, &HashSet::new(), check);
    }

    fn with_toggled_cx(
        bleed: (f32, f32),
        dark: bool,
        image_path: &dyn Fn(&str) -> Option<PathBuf>,
        toggled: &HashSet<u64>,
        mut check: impl FnMut(&mut Cx<'_, '_>),
    ) {
        let mut renderer =
            cpui_render::Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
        let images = HashMap::new();
        let mut memo = Memo::default();
        renderer.draw(|frame| {
            let color = Color::hex(0x202020);
            let accent = Color::hex(0x3574f0);
            let mut cx = Cx {
                frame,
                base: 16.0,
                prose: FontKind::Ui,
                token: &|_, _| color,
                surface: Color::hex(0xffffff),
                accent,
                colors: Colors::new(color, Color::hex(0x808080), accent, dark),
                dark,
                images: &images,
                image_path,
                wanted: Vec::new(),
                memo: &mut memo,
                toggled,
                text: String::new(),
                chars: 0,
                raw: None,
                cell: None,
                preedit: false,
                line_numbers: false,
                code_wrap: true,
                heading_number: None,
                tall: f32::INFINITY,
                repeat: 0,
                toggles: HashMap::new(),
                bleed,
            };
            check(&mut cx);
        });
    }

    fn compare(markdown: &str, width: f32, bleed: (f32, f32)) {
        let parsed = winc_preview::markdown::parse(markdown);
        let block = parsed.blocks.first().expect("测试文档含首块");
        compare_block(block, width, bleed);
    }

    fn compare_block(block: &Block, width: f32, bleed: (f32, f32)) {
        let work = StagedBlock::new(block).expect("测试块应分帧");
        compare_work(block, width, bleed, work);
    }

    fn compare_work(block: &Block, width: f32, bleed: (f32, f32), work: StagedBlock) {
        compare_configured(block, width, bleed, work, false, 0, &HashSet::new(), 3);
    }

    #[allow(clippy::too_many_arguments)]
    fn compare_configured(
        block: &Block,
        width: f32,
        bleed: (f32, f32),
        mut work: StagedBlock,
        line_numbers: bool,
        repeat: u32,
        toggled: &HashSet<u64>,
        minimum_steps: usize,
    ) {
        with_toggled_cx(bleed, false, &|_| None, toggled, |cx| {
            cx.repeat = repeat;
            cx.line_numbers = line_numbers;
            let color = Color::hex(0x202020);
            let env = Env { color, depth: 0 };
            let mut out = Out::default();
            let flow = cx.block(block, 0.0, 0.0, width, env, &mut out);
            let expected_text = std::mem::take(&mut cx.text);
            let expected_chars = std::mem::take(&mut cx.chars);
            cx.memo.take_touched();
            // 模拟同一帧中的其他块留下的上下文；续排不得覆盖它。
            cx.text = "其他块".into();
            cx.chars = 3;
            cx.toggles = HashMap::from([(u64::MAX, 17)]);
            let mut finished = None;
            for step in 0..20_000 {
                // 已过期的时限强制每次只做一步；即使缓存完全被回收，进度也不重走前缀。
                cx.memo.keep_only(std::iter::empty());
                cx.memo.touch(u64::MAX);
                let next = work.advance(cx, block, width, env, Instant::now());
                assert_eq!((&*cx.text, cx.chars), ("其他块", 3));
                assert_eq!(cx.toggles, HashMap::from([(u64::MAX, 17)]));
                assert_eq!(&*cx.memo.take_touched(), &[u64::MAX]);
                if let Some(laid) = next {
                    assert!(step >= minimum_steps, "必须在叶段或单元格之间让出");
                    finished = Some(laid);
                    break;
                }
                if step < 3 || step % 31 == 0 {
                    assert_draft(&work, 0.0, 120.0);
                    // 已经排出很长的前缀后，还应只提取视口附近的项。
                    let top = work.out.items.last().map_or(0.0, |item| item.span_y().0);
                    assert_draft(&work, top.max(0.0), top.max(0.0) + 120.0);
                }
            }
            let actual = finished.expect("极小预算也必须有进展并最终完成");
            assert_eq!(
                (&*actual.text, actual.chars),
                (&*expected_text, expected_chars)
            );
            assert_eq!(actual.height, flow.height);
            assert_eq!(actual.anchors, out.anchors);
            assert_eq!(actual.items.len(), out.items.len());
            for (actual, expected) in actual.items.iter().zip(&out.items) {
                assert_item(actual, expected);
            }
            assert_eq!(actual.scrolls.len(), out.scrolls.len());
            for (a, b) in actual.scrolls.iter().zip(&out.scrolls) {
                assert_eq!((&a.items, a.rect, a.content), (&b.items, b.rect, b.content));
            }
            assert!(
                work.advance(cx, block, width, env, Instant::now())
                    .is_none()
            );
            assert!(work.preview(actual.height, 0.0, 120.0).items.is_empty());
        });
    }

    fn assert_draft(work: &StagedBlock, from: f32, to: f32) {
        let height = 100_000.0;
        let preview = work.preview(height, from, to);
        assert_eq!(preview.height, height);
        assert!(preview.text.is_empty());
        assert_eq!(preview.chars, 0);
        assert!(preview.anchors.is_empty());
        assert!(preview.tables.is_empty());
        assert!(preview.image_items.is_empty());
        assert!(preview.scrolls.is_empty());
        assert!(preview.memo.is_empty());
        assert!(preview.preview.is_none());
        let mut expected = Vec::new();
        if matches!(&work.work, Work::List(_)) {
            for item in &work.out.items {
                let allowed = matches!(
                    item,
                    Item::Text { .. }
                        | Item::Fill { .. }
                        | Item::Corners { .. }
                        | Item::Highlight { .. }
                        | Item::Path { .. }
                        | Item::Polygon { .. }
                );
                let (top, bottom) = item.span_y();
                if allowed && bottom - top <= 120.0 && top <= to && bottom >= from {
                    let mut item = item.clone();
                    if let Item::Text { span, .. } = &mut item {
                        *span = None;
                    }
                    expected.push(item);
                }
            }
        }
        assert_eq!(preview.items.len(), expected.len());
        for (a, b) in preview.items.iter().zip(&expected) {
            assert_item(a, b);
        }
        let outside = work.preview(height, height, height + 120.0);
        assert!(outside.items.is_empty(), "草稿不能复制视口外的已完成前缀");
        assert!(work.preview(height, f32::NAN, to).items.is_empty());
        assert!(work.preview(height, from, f32::INFINITY).items.is_empty());
    }

    fn assert_item(a: &Item, b: &Item) {
        match (a, b) {
            (
                Item::Text {
                    x: ax,
                    baseline: ay,
                    text: at,
                    font: af,
                    color: ac,
                    span: asp,
                },
                Item::Text {
                    x: bx,
                    baseline: by,
                    text: bt,
                    font: bf,
                    color: bc,
                    span: bsp,
                },
            ) => {
                assert_eq!((ax, ay, at.as_ref(), af, ac), (bx, by, bt.as_ref(), bf, bc));
                match (asp, bsp) {
                    (Some(a), Some(b)) => assert_eq!(
                        (a.start, &a.advances, a.source, &a.jumps),
                        (b.start, &b.advances, b.source, &b.jumps),
                    ),
                    (None, None) => {}
                    _ => panic!("分帧不得改变文字的原文映射"),
                }
            }
            (
                Item::Fill {
                    rect: ar,
                    color: ac,
                    radius: az,
                },
                Item::Fill {
                    rect: br,
                    color: bc,
                    radius: bz,
                },
            ) => {
                assert_eq!((ar, ac, az), (br, bc, bz));
            }
            (
                Item::Corners {
                    rect: ar,
                    color: ac,
                    radii: az,
                },
                Item::Corners {
                    rect: br,
                    color: bc,
                    radii: bz,
                },
            ) => {
                assert_eq!((ar, ac, az), (br, bc, bz));
            }
            (
                Item::Link {
                    rect: ar,
                    url: au,
                    title: atitle,
                    occurrence: aocc,
                    text: at,
                },
                Item::Link {
                    rect: br,
                    url: bu,
                    title: btitle,
                    occurrence: bocc,
                    text: bt,
                },
            ) => {
                assert_eq!((ar, au, at, atitle, aocc), (br, bu, bt, btitle, bocc));
            }
            (
                Item::Check {
                    rect: ar,
                    checked: ac,
                    source: ast,
                },
                Item::Check {
                    rect: br,
                    checked: bc,
                    source: bst,
                },
            ) => assert_eq!((ar, ac, ast), (br, bc, bst)),
            (
                Item::Code {
                    rect: ar,
                    text: at,
                    diagram: ad,
                    command: ac,
                    source: ast,
                    fold: af,
                    chars: achars,
                },
                Item::Code {
                    rect: br,
                    text: bt,
                    diagram: bd,
                    command: bc,
                    source: bst,
                    fold: bf,
                    chars: bchars,
                },
            ) => assert_eq!(
                (ar, at, ad, ac, ast, af, achars),
                (br, bt, bd, bc, bst, bf, bchars)
            ),
            (Item::Spot { rect: ar, at: aa }, Item::Spot { rect: br, at: ba }) => {
                assert_eq!((ar, aa), (br, ba));
            }
            (
                Item::Table {
                    rect: ar,
                    align: aa,
                    caret_prefix: ap,
                    cols: ac,
                    rows: aw,
                    head: ah,
                },
                Item::Table {
                    rect: br,
                    align: ba,
                    caret_prefix: bp,
                    cols: bc,
                    rows: bw,
                    head: bh,
                },
            ) => {
                assert_eq!((ar, aa, ap, ac, aw, ah), (br, ba, bp, bc, bw, bh));
            }
            (
                Item::Path {
                    rect: ar,
                    strokes: ast,
                    width: aw,
                    color: ac,
                },
                Item::Path {
                    rect: br,
                    strokes: bst,
                    width: bw,
                    color: bc,
                },
            ) => {
                assert_eq!((ar, ast, aw, ac), (br, bst, bw, bc));
            }
            (
                Item::Highlight {
                    x: ax,
                    y: ay,
                    color: ac,
                    radii: ar,
                },
                Item::Highlight {
                    x: bx,
                    y: by,
                    color: bc,
                    radii: br,
                },
            ) => {
                assert_eq!((ax, ay, ac, ar), (bx, by, bc, br));
            }
            (
                Item::Polygon {
                    rect: ar,
                    points: ap,
                    color: ac,
                },
                Item::Polygon {
                    rect: br,
                    points: bp,
                    color: bc,
                },
            ) => {
                assert_eq!((ar, ap, ac), (br, bp, bc));
            }
            _ => panic!("分帧改变了绘制项的种类或顺序"),
        }
    }

    fn list_item(blocks: Vec<Block>) -> ListItem {
        ListItem {
            task: None,
            task_source: 0,
            blocks,
            bare: false,
        }
    }

    #[test]
    fn expired_budget_keeps_advancing_list_text_without_marker_only_steps() {
        for (source, leaves) in [
            ("- 正文\n".repeat(80), 80),
            ("1. 正文\n".repeat(80), 80),
            ("- 正文\n  - 内层正文\n".repeat(80), 160),
        ] {
            let parsed = winc_preview::markdown::parse(&source);
            let block = &parsed.blocks[0];
            let mut work = StagedBlock::new(block).unwrap();
            with_cx((0.0, 0.0), false, &|_| None, |cx| {
                let env = Env {
                    color: Color::hex(0x202020),
                    depth: 0,
                };
                for _ in 0..leaves {
                    let chars = work.chars;
                    assert!(
                        work.advance(cx, block, 300.0, env, Instant::now())
                            .is_none()
                    );
                    assert!(work.chars > chars, "普通列表的标记不能单独消耗一次续排");
                }
                assert!(
                    work.advance(cx, block, 300.0, env, Instant::now())
                        .is_some(),
                    "最后一段之后只需收尾，不应继续为每个标记单独让出"
                );
            });
        }
    }

    #[test]
    fn empty_items_and_deep_containers_yield_and_keep_final_geometry() {
        let empty = Block::List(None, vec![list_item(Vec::new()); 80]);
        let mut deep = empty.clone();
        for _ in 0..LIST_STRUCTURE_STEPS / 3 + 2 {
            deep = Block::List(None, vec![list_item(vec![deep])]);
        }
        with_cx((0.0, 0.0), false, &|_| None, |cx| {
            let env = Env {
                color: Color::hex(0x202020),
                depth: 0,
            };
            let mut work = StagedBlock::new(&empty).unwrap();
            for items in 1..=80 {
                assert!(
                    work.advance(cx, &empty, 300.0, env, Instant::now())
                        .is_none()
                );
                assert_eq!(work.out.items.len(), items, "每步最多完成一个空项");
            }
            assert!(
                work.advance(cx, &empty, 300.0, env, Instant::now())
                    .is_some()
            );

            let mut work = StagedBlock::new(&deep).unwrap();
            assert!(
                work.advance(cx, &deep, 300.0, env, Instant::now())
                    .is_none()
            );
            assert!(work.out.items.is_empty(), "不能在一步内穿过所有深层容器");
            let Work::List(list) = &work.work else {
                unreachable!();
            };
            assert!(!list.stack.is_empty(), "让出时必须保留尚未处理的调用栈");
        });
        compare_block(&empty, 300.0, (0.0, 0.0));
        compare_block(&deep, 300.0, (0.0, 0.0));
    }

    #[test]
    fn image_dependencies_include_unreached_content_once_and_follow_theme() {
        let parsed = winc_preview::markdown::parse("![图片](light.png)");
        let Block::Paragraph(mut picture) = parsed.blocks[0].clone() else {
            panic!("测试图片应为行内段落");
        };
        picture.images[0].dark = Some("dark.png".into());
        let plain = winc_preview::markdown::parse("普通正文").blocks.remove(0);
        let mut items = vec![list_item(vec![plain]); 80];
        items.push(list_item(vec![Block::List(
            None,
            vec![list_item(vec![Block::Heading(2, picture.clone())])],
        )]));
        let list = Block::List(None, items);
        let mut cells = vec![Inline::default(); 80];
        cells.push(picture);
        let table = Block::Table(Vec::new(), vec![cells], false);
        for block in [&list, &table] {
            for dark in [false, true] {
                let calls = std::cell::Cell::new(0);
                let resolve = |url: &str| {
                    calls.set(calls.get() + 1);
                    Some(PathBuf::from(url))
                };
                let selected = PathBuf::from(if dark { "dark.png" } else { "light.png" });
                let other = PathBuf::from(if dark { "light.png" } else { "dark.png" });
                let mut work = StagedBlock::new(block).unwrap();
                assert!(!work.uses_any(std::slice::from_ref(&selected)));
                with_cx((0.0, 0.0), dark, &resolve, |cx| {
                    let env = Env {
                        color: Color::hex(0x202020),
                        depth: 0,
                    };
                    for _ in 0..2 {
                        assert!(
                            work.advance(cx, block, 300.0, env, Instant::now())
                                .is_none()
                        );
                        assert!(work.uses_any(std::slice::from_ref(&selected)));
                        assert!(!work.uses_any(std::slice::from_ref(&other)));
                        assert!(!work.uses_any(&[PathBuf::from("unrelated.png")]));
                        assert!(!work.uses_any(&[]));
                        assert_eq!(calls.get(), 1, "续排不得再次扫描原 AST 的图片");
                        assert!(cx.wanted.is_empty(), "依赖收集不应提前请求尚未排到的图片");
                        assert!(
                            work.out
                                .items
                                .iter()
                                .all(|item| !matches!(item, Item::Image { .. }))
                        );
                    }
                });
            }
        }
    }

    #[test]
    fn large_toc_and_nested_lists_match_synchronous_layout() {
        let mut toc = String::from("[TOC]\n\n# 开始\n\n");
        for i in 0..100 {
            toc.push_str(&format!("## 标题 {i}\n\n正文\n\n### 子标题 {i}\n\n"));
        }
        compare(&toc, 180.0, (0.0, 0.0));
        let mut list = String::new();
        for i in 0..80 {
            list.push_str(&format!(
                "- 第一段 {i} 内容折行  abc def ghi\n\n  ## 子标题 {i}\n\n  第二段\n\n  3. 有序内层 {i}\n  4. 下一项\n\n"
            ));
        }
        compare(&list, 130.0, (0.0, 0.0));
    }

    #[test]
    fn large_tables_keep_geometry_header_scroll_and_source_maps() {
        let mut table = String::from("| 左列 | 居中 | 右列 |\n| :--- | :---: | ---: |\n");
        for i in 0..80 {
            table.push_str(&format!(
                "| {i} 中文与 **粗体** 自动折行 | | 内容<br>第二行 {i} |\n"
            ));
        }
        compare(&table, 170.0, (10.0, 20.0));
        let mut html = String::from("<table>");
        for i in 0..80 {
            html.push_str(&format!("<tr><td>{i}</td><td>正文和折行的内容</td></tr>"));
        }
        html.push_str("</table>");
        compare(&html, 600.0, (0.0, 0.0));
    }

    #[test]
    fn idle_tables_below_foreground_thresholds_match_synchronous_layout() {
        let mut sources = Vec::new();
        for (cols, rows) in [(2, 8), (3, 21)] {
            let mut table = format!("|{}\n|{}\n", " 标题 |".repeat(cols), " --- |".repeat(cols));
            for row in 1..rows {
                table.push_str(&format!(
                    "|{}\n",
                    format!(" {row} 中文 **粗体**<br>折行 |").repeat(cols)
                ));
            }
            sources.push((table, cols * rows));
        }
        sources.push((
            format!(
                "<table><tr><td>{}</td><td>{}</td></tr></table>",
                "word 中文 ".repeat(128),
                "下一格 text ".repeat(96)
            ),
            2,
        ));
        for (source, expected_cells) in sources {
            let parsed = winc_preview::markdown::parse(&source);
            let block = &parsed.blocks[0];
            let Block::Table(_, rows, _) = block else {
                panic!("空闲预排测试必须解析为表格");
            };
            assert_eq!(rows.iter().map(Vec::len).sum::<usize>(), expected_cells);
            if expected_cells == 2 {
                assert!(
                    rows.iter()
                        .flatten()
                        .all(|cell| (1024..2048).contains(&cell.text.len())),
                    "短 HTML 表格的每个单元格应包含 1–2 KB 文字"
                );
            }
            assert!(StagedBlock::new(block).is_none(), "前台分帧阈值应保持不变");
            let work = StagedBlock::for_idle(block).expect("空闲预排应允许逐格处理短表格");
            // compare_work 每次传入已过期的时限，验证持续推进及最终几何、文字和源映射。
            compare_work(block, 170.0, (10.0, 20.0), work);
        }
    }

    #[test]
    fn idle_containers_keep_nested_geometry_markers_and_source_maps() {
        for source in [
            "- first\n- second\n  - nested\n- last\n",
            "- [ ] first\n\n  > [!TIP]\n  > quoted\n  >\n  > | left | right |\n  > |---|---|\n  > | A | B |\n\n- [x] final\n",
            "> [!NOTE]\n> heading\n>\n> - [ ] task\n> - ordinary\n>\n> | left | right |\n> |---|---|\n> | long value | second |\n",
            "<details open><summary>Summary</summary>\n\n- [x] checked\n- second\n\n| left | right |\n|---|---|\n| value | next |\n\n</details>",
        ] {
            let parsed = winc_preview::markdown::parse(source);
            let block = &parsed.blocks[0];
            assert!(StagedBlock::new(block).is_none());
            compare_configured(
                block,
                150.0,
                (10.0, 20.0),
                StagedBlock::for_idle(block).unwrap(),
                false,
                0,
                &HashSet::new(),
                3,
            );
        }
        let parsed = winc_preview::markdown::parse(
            "Reference[^1].\n\n[^1]: First\n\n    > Quote\n    >\n    > - [x] nested\n    > - last\n",
        );
        let block = parsed
            .blocks
            .iter()
            .find(|block| matches!(block, Block::Footnote(..)))
            .unwrap();
        compare_work(
            block,
            130.0,
            (10.0, 20.0),
            StagedBlock::for_idle(block).unwrap(),
        );
        // bare 项没有缩进和圆点；它与后续普通项的几何也必须保持。
        let bare = winc_preview::markdown::parse("-").blocks.remove(0);
        let Block::List(_, mut items) = bare else {
            panic!("bare fixture");
        };
        assert!(items[0].bare);
        items.extend((0..3).map(|_| {
            list_item(vec![Block::Paragraph(Inline {
                text: "ordinary".into(),
                ..Inline::default()
            })])
        }));
        let block = Block::List(None, items);
        compare_work(
            &block,
            140.0,
            (0.0, 0.0),
            StagedBlock::for_idle(&block).unwrap(),
        );
    }

    #[test]
    fn idle_details_keep_occurrences_and_skip_closed_image_dependencies() {
        let detail = winc_preview::markdown::parse(
            "<details open><summary>same</summary>\n\nvisible body\n\n</details>",
        )
        .blocks
        .remove(0);
        let root = Block::Quote(None, vec![detail.clone(), detail.clone(), detail.clone()]);
        let repeat = 2;
        let toggled = HashSet::from([toggle_key(details_id(&detail), repeat, 1)]);
        assert!(details_open(&detail, repeat, 0, &toggled));
        assert!(!details_open(&detail, repeat, 1, &toggled));
        compare_configured(
            &root,
            200.0,
            (0.0, 0.0),
            StagedBlock::for_idle(&root).unwrap(),
            false,
            repeat,
            &toggled,
            3,
        );
        let closed = winc_preview::markdown::parse(
            "<details><summary>closed</summary>\n\n![hidden](hidden.png)\n\n</details>",
        )
        .blocks
        .remove(0);
        let opened = winc_preview::markdown::parse(
            "<details open><summary>open</summary>\n\n![shown](shown.png)\n\n</details>",
        )
        .blocks
        .remove(0);
        let root = Block::Quote(None, vec![closed, opened.clone()]);
        let calls = std::cell::RefCell::new(Vec::new());
        let image_path = |url: &str| {
            calls.borrow_mut().push(url.to_owned());
            Some(PathBuf::from(url))
        };
        // 打开的后代才收集依赖，但收集本身不请求图片。
        with_cx((0.0, 0.0), false, &image_path, |cx| {
            let dependencies = image_dependencies(&root, cx);
            assert_eq!(dependencies, HashSet::from([PathBuf::from("shown.png")]));
            assert_eq!(&*calls.borrow(), &["shown.png"]);
            assert!(cx.wanted.is_empty());
        });
        calls.borrow_mut().clear();
        let toggled = HashSet::from([toggle_key(details_id(&opened), 0, 0)]);
        with_toggled_cx((0.0, 0.0), false, &image_path, &toggled, |cx| {
            assert!(image_dependencies(&root, cx).is_empty());
            assert!(calls.borrow().is_empty());
            let mut work = StagedBlock::for_idle(&root).unwrap();
            let env = Env {
                color: Color::hex(0x202020),
                depth: 0,
            };
            let mut completed = None;
            for _ in 0..10 {
                if let Some(laid) = work.advance(cx, &root, 200.0, env, Instant::now()) {
                    completed = Some(laid);
                    break;
                }
            }
            let laid = completed.expect("收起的正文不应阻塞标题预排");
            assert_eq!(&*laid.text, "closed\nopen\n");
            assert!(cx.wanted.is_empty());
            assert!(calls.borrow().is_empty());
        });
    }

    #[test]
    fn idle_code_resumes_lines_and_preserves_nested_frames() {
        for source in [
            "```rust\n/* first\nsecond */\n\tlet s = \"中文😀\";\n\n```",
            "```bash\ncat <<-'END'\n\tEND\n# outside\n```",
            "```unknown\nlast without newline",
            "```\n```",
            "> before\n>\n> ```rust\n> /* first\n> second */\n> let x = 1;\n> ```\n>\n> - [x] after\n",
            "- [ ] before\n\n  ```rust\n  let x = 1;\n  let y = 2;\n  ```\n\n- [x] after\n",
        ] {
            let parsed = winc_preview::markdown::parse(source);
            let block = &parsed.blocks[0];
            for numbers in [false, true] {
                compare_configured(
                    block,
                    140.0,
                    (10.0, 20.0),
                    StagedBlock::for_idle(block).unwrap(),
                    numbers,
                    0,
                    &HashSet::new(),
                    1,
                );
            }
        }
        // 不只对比共享核心：过期预算一次只新增一行，末尾空行和复制原文有固定预期。
        let block = winc_preview::markdown::parse("```rust\na\n\n```")
            .blocks
            .remove(0);
        let Block::Code { text, .. } = &block else {
            panic!("代码 fixture");
        };
        assert_eq!(text, "a\n");
        with_cx((0.0, 0.0), false, &|_| None, |cx| {
            let mut work = StagedBlock::for_idle(&block).unwrap();
            let env = Env {
                color: Color::hex(0x202020),
                depth: 0,
            };
            for (expected, source) in [("a\n", 8), ("a\n\n", 10)] {
                assert!(
                    work.advance(cx, &block, 200.0, env, Instant::now())
                        .is_none()
                );
                assert_eq!(work.text, expected);
                assert_eq!(work.chars, expected.chars().count());
                let span = work
                    .out
                    .items
                    .iter()
                    .rev()
                    .find_map(|item| match item {
                        Item::Text {
                            span: Some(span), ..
                        } => Some(span),
                        _ => None,
                    })
                    .expect("空代码行也保留原文位置");
                assert_eq!(span.source, Some(source));
                assert!(
                    !work
                        .out
                        .items
                        .iter()
                        .any(|item| matches!(item, Item::Code { .. }))
                );
            }
            assert!(
                work.advance(cx, &block, 200.0, env, Instant::now())
                    .is_none()
            );
            let laid = work
                .advance(cx, &block, 200.0, env, Instant::now())
                .unwrap();
            assert_eq!(&*laid.text, "a\n\n");
            assert!(laid.items.iter().any(
                |item| matches!(item, Item::Code { text, diagram: false, .. } if &**text == "a\n")
            ));
        });
    }

    #[test]
    fn idle_folded_code_preserves_wrapped_and_blank_first_lines() {
        for first in ["", "// 自动换行 long first line"] {
            let code = format!("{first}{}", "\nhidden".repeat(9));
            let parsed = winc_preview::markdown::parse(&format!("~~~rust\n{code}\n~~~\n"));
            let block = &parsed.blocks[0];
            let toggled = HashSet::from([toggle_key(crate::code::code_id(&code), 0, 0)]);
            with_toggled_cx((0.0, 0.0), false, &|_| None, &toggled, |cx| {
                cx.line_numbers = true;
                let mut work = StagedBlock::for_idle(block).unwrap();
                let env = Env {
                    color: Color::hex(0x202020),
                    depth: 0,
                };
                // 即使整块有十行，排完首行就应收尾，空行也须占据一行。
                let laid = (0..3)
                    .find_map(|_| work.advance(cx, block, 110.0, env, Instant::now()))
                    .expect("折叠后不再续排隐藏行");
                assert_eq!(&*laid.text, format!("{first}\n"));
                assert_eq!(laid.chars, first.chars().count() + 1);
                let mut baselines = laid.items.iter().filter_map(|item| match item {
                    Item::Text {
                        baseline,
                        span: Some(_),
                        ..
                    } => Some(*baseline),
                    _ => None,
                });
                let top = baselines.next().expect("空行也应有基线");
                assert_eq!(baselines.any(|y| y > top), !first.is_empty());
            });
        }
    }

    #[test]
    fn wide_row_yields_between_cells_and_matches_the_complete_table() {
        let cells: Vec<_> = (0..STAGED_MIN)
            .map(|i| match i {
                0 => "FIRST".to_owned(),
                i if i + 1 == STAGED_MIN => "LAST".to_owned(),
                _ => format!("格{i} **粗体**"),
            })
            .collect();
        let source = format!(
            "| {} |\n| {} |\n",
            cells.join(" | "),
            (0..STAGED_MIN)
                .map(|i| [":---", ":---:", "---:"][i % 3])
                .collect::<Vec<_>>()
                .join(" | "),
        );
        let parsed = winc_preview::markdown::parse(&source);
        let block = &parsed.blocks[0];
        let mut work = StagedBlock::new(block).unwrap();
        with_cx((10.0, 20.0), false, &|_| None, |cx| {
            let env = Env {
                color: Color::hex(0x202020),
                depth: 0,
            };
            // 测宽不发布文字；第一次排出单元格时，宽单行仍必须能让出，而非直接完成整表。
            for _ in 0..STAGED_MIN * 3 {
                assert!(
                    work.advance(cx, block, 170.0, env, Instant::now())
                        .is_none()
                );
                if !work.text.is_empty() {
                    break;
                }
            }
            assert!(work.text.contains("FIRST"), "小预算必须推进到首格正文");
            assert!(!work.text.contains("LAST"), "不能在一步内排完宽单行");
            assert!(
                work.out
                    .items
                    .iter()
                    .all(|item| !matches!(item, Item::Table { .. } | Item::Corners { .. })),
                "半行不能提前提交表头底色和完整表格描述"
            );
            assert_draft(&work, 0.0, 120.0);
            let chars = work.chars;
            assert!(
                work.advance(cx, block, 170.0, env, Instant::now())
                    .is_none()
            );
            assert!(work.chars > chars, "下一次续排必须继续下一格");
            assert!(!work.text.contains("LAST"));
        });
        compare_block(block, 170.0, (10.0, 20.0));
        // 缺失单元格、显式空格和全空行也必须保留原列宽、行高与源位置处理。
        let Block::Table(aligns, mut rows, _) = block.clone() else {
            panic!("宽表测试必须解析为表格");
        };
        rows.push(vec![Inline::default(), rows[0][1].clone()]);
        rows.push(Vec::new());
        compare_block(&Block::Table(aligns, rows, false), 170.0, (0.0, 0.0));
    }

    #[test]
    fn small_or_unsupported_blocks_stay_on_the_existing_path() {
        for text in ["- 普通小项\n", "| a |\n|---|\n| b |\n", "> 引用\n"] {
            let parsed = winc_preview::markdown::parse(text);
            assert!(StagedBlock::new(&parsed.blocks[0]).is_none());
        }
        let tasks = "- [ ] task\n".repeat(100);
        let parsed = winc_preview::markdown::parse(&tasks);
        assert!(StagedBlock::new(&parsed.blocks[0]).is_none());
    }

    #[test]
    fn wide_and_text_heavy_short_tables_also_use_staged_layout() {
        let wide = Block::Table(vec![], vec![vec![Inline::default(); 64]], false);
        assert!(StagedBlock::new(&wide).is_some());
        let narrow = Block::Table(vec![], vec![vec![Inline::default(); 63]], false);
        assert!(StagedBlock::new(&narrow).is_none());
        let long = Inline {
            text: "字".repeat(6000),
            ..Inline::default()
        };
        let long = Block::Table(vec![], vec![vec![long]], false);
        assert!(StagedBlock::new(&long).is_some());
    }
}
