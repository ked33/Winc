<p align="center">
  <img src="./crates/winc-app/assets/icon.svg" alt="winc" width="128" />
</p>

<h1 align="center">Winc</h1>

<p align="center">
  更轻、更快、更顺手的桌面编辑器。
</p>

<p align="center">
  <a href="./README.md">English</a> | 简体中文
</p>

<p align="center">
  <a href="https://winc.si"><img alt="Website" src="https://img.shields.io/badge/Website-winc.si-black" /></a>
  <a href="https://discord.gg/6jd567tUkH"><img alt="Discord" src="https://img.shields.io/badge/Discord-Join-5865f2?logo=discord&logoColor=white" /></a>
  <a href="https://winc.si/zh-cn/sponsor"><img alt="Sponsor" src="https://img.shields.io/badge/Sponsor-%E2%9D%A4-ea4aaa" /></a>
  <a href="https://github.com/DEEIX-AI/cpui"><img alt="Built with CPUI" src="https://img.shields.io/badge/Built%20with-CPUI-6e40c9" /></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-b7410e" />
  <img alt="Platforms" src="https://img.shields.io/badge/Platform-Windows%20x64-555" />
</p>

<p align="center">
  <a href="https://github.com/ked33/Winc/actions/workflows/windows-x64-portable.yml"><img alt="下载 Winc" src="./.github/assets/download-zh.svg" /></a>
</p>

本仓库 [ked33/Winc](https://github.com/ked33/Winc) 是基于
[DEEIX-AI/Winc](https://github.com/DEEIX-AI/Winc) 的 Windows x64 便携分支。Markdown 预览中的表格
限制在正文栏宽度内，自适应分配列宽并优先换行；列数过多时保留表格内部横向滚动，不占用正文两侧留白。
标签页的「固定标签页／取消固定标签页」可通过「设置 → 快捷键」中的「固定/取消固定标签页」命令自定义快捷键，切换当前标签的固定状态。
Windows 下所选字体缺字时，会通过 DirectWrite 自动寻找已安装的系统后备字体。
这补齐了字形回退；复杂文字的连写、组合及双向排版仍受现有排版引擎限制。

侧栏显隐、大纲面板的展开状态和拖动后的分隔线位置会在重启后恢复。Markdown 大纲标题
单击标题后对齐文档可视区顶部，双击展开或折叠子标题，仅显示标题文字。预览中的 h1～h6 标记位于标题左侧折叠控件内，
与折叠图标同色，不移动原标题文字。
切换本机文本标签时自动加载对应文件的父目录，同目录不重复加载；显式项目和目录组保留根目录。
Markdown 格式操作集中在右键菜单的「格式」子菜单，选中文字后不再弹出浮动工具条。
可编辑预览始终隐藏行内格式标记，并移除左侧原文行号栏；代码块内部行号仍可配置。
Markdown 预览中 Ctrl+C（macOS 为 ⌘C）优先复制渲染后的纯文本，不包含 Markdown 标记；普通「复制」
仍与它绑定在同一按键上，在源码模式及纯文本复制不适用时照常生效。
「设置 → 常规」可关闭默认启用的「关闭最后标签后退出」；「设置 → 外观」可分别控制
布局与列表、弹窗与提示、文档预览动画，同时保留动态效果总开关。
「设置 → 编辑器 → 光标」的「平滑光标」独立控制普通文本、Markdown 源码和预览编辑的光标动画，
不受「动态效果」影响；关闭平滑光标会保留已选的迅捷或滑行样式。
「设置 → 编辑器 → 显示」的「中键自动滚动」默认开启，适用于普通文本、Markdown 源码和预览。
按住中键，移到起点上方或下方后持续滚动，松开停止；关闭后文本中键拖动恢复列选。
Shift+Alt+左键拖动始终可用于列选。相邻的「中键滚动灵敏度」可按 10% 的步长调节速度，
范围为 10%–300%，默认 100%；只改变速度，起点附近的静止范围保持不变。
「滚轮滚动距离」独立调整普通文本、Markdown 源码和预览中滚轮每格的距离，
范围为 10%–300%，步长 10%，默认 100% 保持原距离；不改变动画时长或中键自动滚动速度。
「设置 → Markdown → 预览缩略图」默认关闭，开启后复用正文、代码和表格的排版轮廓，
采用固定行高比例，长文概览随滚动移动；竖滚动条位于缩略图右侧，与源码模式一致。
点击或拖动缩略图可定位，窄窗口自动收起但保留偏好。摘要缓存设有上限，滚动时仅处理概览可见范围，
不额外解码图片或重复排版。各区域内容可滚动时滚动条持续显示，保留悬停、拖动高亮，不再空闲后隐藏。
普通文本、Markdown 源代码和预览正文的默认字号均为 15；预览未单独设置字号时跟随编辑器。
预览表格文字与正文使用相同字号，通过列宽分配和换行适应正文宽度，行列之间均显示分隔线。
表格浮动工具栏对齐可见表格右侧；「设置 → Markdown → 浮动大纲」默认关闭，与左侧栏大纲独立。
表头滚动到预览顶部后保持可见，到达表格底部时随表格移出。
撤销或重做表格编辑时恢复对应单元格的选区，保持表格排版显示。
在「设置 → 快捷键」中搜索「Markdown 表格」，可自定义插入行、插入列、删除行、删除列和删除表格的快捷键。
粘贴剪贴板图片会默认保存到当前 Markdown 文件旁的 `images/`，并插入相对路径；重名图片自动编号。

「保留标签预览缓存」默认开启；切走时即使整篇尚未排完，也会保留已完成块，切回后继续处理
剩余内容。超过 128 项的正文 `[TOC]` 目录按视口附近的条目排版，保留完整文字和链接，
避免首屏等待整个目录完成；屏外条目补排时可能校正目录高度与滚动条长度。

「设置 → Markdown → 预览 → 交互时低速预排，空闲时正常预排」默认关闭。开启后，滚动或输入时
优先显示视口附近内容，间隔至少 100 毫秒预排一批屏外文字，每批预算为 0.5 毫秒，最多 8 块。
停止交互约 1 秒后，每批恢复到 4 毫秒、最多 64 块。两档都随慢帧降频。拖动、输入法组字或窗口
失焦时暂停预排。单次测量可能超过预算，实际帧耗时取决于文档内容和设备。
普通文字、表格、引用、任务列表与展开的详情块先处理，代码与小公式留到空闲时处理。容器逐段、
表格逐格、代码逐行续排，未完成时保留进度。缩略图随完成的内容更新，表格整张出现。
折叠内容、图片、复杂公式、Mermaid 与超出工作量限制的内容仍按需处理。跳到远处可能需要
等待补排，滚动条长度也会随估高校正。查找、全选和选字会按需补齐全文。关闭后恢复全文分帧排版。

「设置 → Markdown → 预览 → 预览性能诊断日志」默认关闭。启用后，可用日志区分排版、界面绘制、
提交等待、主线程与后台线程 CPU，以及图片获取和处理耗时；复现后可关闭。便携版日志位于
`data/logs/markdown-preview.log`，具体字段与复现方法见[诊断说明](MARKDOWN-DIAGNOSTICS.md)。

## 概述

winc 是以 Rust 和自研界面库 [CPUI](https://github.com/DEEIX-AI/cpui) 构建的桌面编辑器：约 0.1 秒启动，打开大文件也保持轻量，每一次输入和滚动都即时响应。

Winc 读作 /wɪŋk/，同 wink（眨眼）。

一次眨眼约 100–400 毫秒，Winc 从冷启动到首帧显示只需 95 毫秒：眨眼之间，工作区已经就绪。

| 指标 | 结果 |
| --- | --- |
| 冷启动到第一帧 | 95 ms |
| 打开 100 MB 文件时的内存占用 | 35 MB |
| 打开 3.9 GB、4100 万行的文件 | 154 ms |
| 按键到画面更新 | 1.0 ms |
| 滚动时每帧耗时 | 0.6 ms |

以上为上游在 macOS 上测得的数据，不代表本 Windows 分支的实测结果；随硬件和系统负载略有不同。

## 功能

| 方面 | 能力 |
| --- | --- |
| 编辑 | 多光标、查找替换、拆分窗格、系统输入法、GB 级文件中流畅滚动、交互式颜色选择器，以及可用于预览、文件树和 Git 日志的 Vim 模式 |
| 语法 | 常见编程语言、标记语言、数据和配置格式的高亮，以及不依赖语言服务器的跳转定义和查找用法 |
| LSP | 语言服务器协议支持：补全、悬停提示、诊断、内联提示、跳转定义、查找引用、调用层级、重命名和代码操作，支持内置及项目级自定义服务器 |
| 格式化 | 调用 rustfmt、Prettier、Black、Ruff、gofmt 等外部工具格式化整个文件 |
| 预览 | 支持实时编辑、大纲、公式和 Mermaid 图的 Markdown 预览，以及图片、SVG、PDF 和 LaTeX（macOS 和 Windows；Linux 上预览 PDF 需安装 poppler-utils）、Word 文档、表格，随时切回源代码 |
| Git | 多仓库与工作树支持、并排差异（词级高亮）、在一个标签页中查看全部未提交的更改、暂存区或勾选提交、按块暂存、推送、含分支树与工作区对比的提交图、逐行追溯 |
| 项目 | 文件树、快速打开、遵循 `.gitignore` 与 `files.exclude` 的项目搜索，可在侧栏或对话框中使用，结果以列表或树形显示 |
| 终端 | 内置终端，支持拆分窗格、标签页组、独立浅/深色主题，自动加载项目内的 Python 虚拟环境；在 `.winc/run.json` 中保存运行配置，或在终端中直接运行当前的 Python、shell 脚本 |
| 远程 | SSH 远程：在 Linux、macOS 和 Windows 主机的目录中编辑、搜索、格式化、使用 Git 和终端；Windows 上可打开 WSL 发行版中的目录 |
| 界面 | 十六套内置的浅色和深色主题，按分类自定义主题颜色，导入 JSON 和 VS Code 主题，完整的英文和简体中文界面 |
| 模块 | Git、终端和 SSH 远程均可单独关闭；首次启动时在开始页设置外观、主题、语言和模块 |
| 更新 | 从本仓库 Actions 手动下载新版便携包；本分支未配置签名的应用内更新源 |

触摸屏上可点按按钮和定位光标、双击选词、滑动滚动、拖动滚动条和分隔条，长按 500 毫秒打开右键菜单。Windows 上的标题栏和窗口边缘也支持触摸操作，吸附效果与鼠标一致。

在源码编辑区，Ctrl 单击添加光标，Alt 单击打开链接或转到定义。macOS 上分别使用 Option 和 Command。
在 Markdown 预览中，Ctrl 单击（macOS 为 Command 单击）打开链接，单击图片可在标签页中查看。

在独立图片或 SVG 标签页中，直接滚动鼠标滚轮即可围绕指针缩放，触控板滚动和鼠标拖动用于平移。
PDF 预览按住 Ctrl（macOS 为 ⌘）滚动鼠标滚轮可缩放。图片、SVG 和 PDF 预览也支持双指捏合和
Ctrl/⌘ 加 `+`、`-`、`0`，双击可恢复适应窗口。

要让某个项目的 Python 文件使用 Pyright，可在该目录的 `.winc/config.json` 中写入 `{"lsp":{"select":{"python":"pyright-langserver"}}}`。程序名从该语言已配置的命令中选，未配置命令时可选内置服务器。要使用项目自己环境中安装的服务器（`.venv`、`node_modules/.bin` 等），可将值写为 `"environment"`。首次启动选中的服务器时，Winc 会请你确认。名称无法识别时，Winc 自动改用默认服务器并显示警告。

有些语言服务器在保存时返回命令来修复问题或整理导入。要允许手动保存时执行特定命令，在用户设置中按服务器填写完整命令名，例如 `{"lsp":{"servers":{"dart":{"commandsOnSave":["dart.edit.fixAll","dart.edit.organizeImports"]}}}}`。请只允许可信的命令。Winc 将服务器通过协议请求的编辑限制在当前保存的文档中，但命令本身可能有其他副作用。项目设置不能授权，自动保存不执行这些命令。

在「设置 › 插件 › 浏览」中从 Winc 官方获取插件列表。安装时，Winc 从 GitHub 下载列表指定的提交，校验所选插件的文件，仅安装这个插件。通过列表安装的插件按收录版本检查更新。

手动安装时，在「添加插件」中选择 Git 地址、文件夹或 ZIP 压缩包。仓库中的插件位于 `plugins/<目录>/plugin.json`，可以选择仓库根目录、其中的 `plugins/` 目录或单个插件目录，也支持 GitHub 源码 ZIP。来源包含多个插件时，可选择需要安装的插件。从 Git 地址安装的插件按仓库默认分支检查更新，文件夹和 ZIP 安装通过重新安装新副本更新。

在 `.winc/run.json` 的运行命令中设置 `"cwd": "backend"` 和 `"envFile": "../.env"`，即可加载项目根目录的环境文件。每条命令可指定一个项目内的 UTF-8 文件，相对路径以工作目录为准。每行写一个 `KEY=VALUE`，支持引号、`export` 和 `#` 注释。Winc 不展开变量，也不执行文件中的命令。显式 `env` 优先于文件，文件优先于继承的环境变量。文件改动后需重新确认。SSH 项目暂不支持 `envFile`。

## 平台

在「设置 → 外观」中按分类编辑主题颜色，包括光标、选区、查找、语法高亮、终端、差异和徽章。
颜色使用 `#RRGGBB`；需要透明度时使用 `#RRGGBBAA`，最后两位 `00` 为透明、`FF` 为不透明。
每套主题分别保存自定义值，未修改的颜色沿用内置配色。每个 HEX 输入框右侧的「恢复默认」
仅恢复所选主题的这一项颜色；也可以一次恢复当前主题的全部默认颜色。
切换主题后，颜色列表和预览同步更新。配置导入、导出也包含这些颜色。

「设置 → 编辑器 → 显示」提供「Alt + 滚轮加速」开关，默认关闭。Markdown 表格操作工具条随表格滚动，表头仍保留吸顶。

## 下载

| 平台 | 要求 | 产物 |
| --- | --- | --- |
| Windows | Windows 10 1809 及以上，x86_64 | 便携 ZIP |

1. 打开 [Windows x64 portable](https://github.com/ked33/Winc/actions/workflows/windows-x64-portable.yml)，选择 `dev` 分支中 **Build Windows x64 portable** 任务成功的运行。
2. 下载 `Winc-<版本>-windows-x64-portable` artifact。
3. 将下载的 ZIP 解压到一个目录，直接运行 `winc.exe`，无需再次解压。

设置和状态保存在 `winc.exe` 旁边的 `data` 目录中，手动更新时请保留该目录；没有该目录时保存在用户目录中。
本分支不发布安装程序或签名的自动更新。其他平台和安装包见[上游发行版](https://github.com/DEEIX-AI/Winc/releases)。

### 上游发行版

| 平台 | 要求 | 包 |
| --- | --- | --- |
| macOS | macOS 11 及以上，Apple 芯片或 Intel | 磁盘映像、Homebrew |
| Linux | x86_64 或 ARM64，glibc 2.28 及以上，X11 或 Wayland | AppImage、deb、rpm、Arch 软件源 |
| Windows | Windows 10 1809 及以上，x86_64 或 ARM64 | NSIS、MSI、便携 ZIP、winget、Scoop |

可从 [winc.si](https://winc.si/zh-cn/downloads) 下载，所有版本见 [GitHub Releases](https://github.com/DEEIX-AI/Winc/releases)。winc 主要在 macOS 上开发和测试。

macOS 上也可以通过 Homebrew 安装，安装的版本在应用内更新。

```sh
brew install --cask winc
```

Windows 上也可以通过 winget 或 Scoop 安装。winget 安装的版本在应用内更新，Scoop 安装的版本用 `scoop update winc` 更新。

```powershell
winget install DEEIX-AI.Winc
scoop bucket add extras; scoop install extras/winc
```

在 Arch Linux 及 CachyOS、Omarchy 等基于 Arch 的发行版（x86_64）上，可从官方软件源安装 winc，之后随 `sudo pacman -Syu` 更新。

```bash
sudo pacman -S winc
```

也可以改用 winc 的签名软件源，它同时提供 Arch Linux ARM（aarch64）的包。以下命令添加该软件源并排在其他软件源之前，使 pacman 从中安装和更新 winc；已添加过的再运行一次即可调整顺序。

```bash
curl --proto '=https' --tlsv1.2 -fLO https://winc.si/releases/arch/install-arch.sh && sudo bash install-arch.sh
```

便携 ZIP 把设置和状态保存在 `winc.exe` 旁边的 `data` 目录中，没有该目录时保存在用户目录中。

## 命令行

```bash
winc .                  # 打开当前目录
winc -a .               # 将当前目录添加到当前窗口
winc file.rs:12:5       # 打开文件并跳到指定的行和列
winc file.rs 12 5       # 行列号也可分开写，与已有文件或目录同名时优先按路径打开
winc --wait file        # 等标签页关闭后再退出，例如作为 Git 的编辑器
cargo build 2>&1 | winc -   # 读取标准输入
```

便携 ZIP 不修改 `PATH`。需要在终端运行 `winc` 时，可手动将解压目录中的 `bin` 加入用户 `PATH`。

## 云构建与开发

本分支统一通过 GitHub Actions 编译、测试和打包，本地只做源码审查与静态检查。
[构建工作流](https://github.com/ked33/Winc/actions/workflows/windows-x64-portable.yml) 在推送到 `dev` 或 `main`、向这两个分支提交 PR，以及手动点击
**Run workflow** 时运行。工作流使用 `rust-toolchain.toml` 指定的 Rust 版本，在 Windows x64 runner 上
并行执行质量检查和 Release 构建，两项任务各自缓存依赖。质量检查保留格式、Clippy、workspace 测试、
文档检查及内置控制台宿主测试。便携版编译和打包成功后立即上传，质量检查独立报告结果，不阻塞上传。

ZIP 内保留 Windows 应用需要的 WSL 文件监视器；SSH 服务端改为按需下载同版本的上游发行文件，
下载时校验大小与 SHA-256 并复用本地缓存。启用 SSH 模块后会预取常用的 Linux x86_64 服务端。
这不会启用官方应用更新，也不生成 Linux 或 macOS 发行包。原有[发布说明](release/README.md) 保留上游签名和发布流程，
本分支采用上述仅产出 artifact 的工作流。

云构建使用 `rust-toolchain.toml` 固定的 Rust 1.99.1；更多开发命令见[上游开发指南](https://github.com/DEEIX-AI/Winc#development)。

Windows 云端质量检查使用 `cargo test --workspace --locked --no-fail-fast` 测试整个 workspace。

便携产物名称附带提交号，包内的 `build-info.json`、复制的版本信息和崩溃日志都能追溯到提交及
Actions 构建。手动运行 **Windows performance baseline** 工作流并填写便携构建的运行编号，
即可直接测量该可执行文件，无需重新编译；可选填写旧构建编号，在同一机器上对比。JSON 报告记录
固定文本、Markdown 和 2400 万像素 JPEG 样本的首帧启动、滚动、私有提交内存、工作集与采样峰值。
共享云端机器的数据用于多次对比，不设固定性能门槛；启动轮次共享系统缓存，不代表严格冷启动。
首帧出现不等于后台图片解码完成；内存在前五秒采样，末值不保证是稳定空闲状态。

界面由 Rust 编写，窗口用 winit，渲染由 [CPUI](https://github.com/DEEIX-AI/cpui) 的渲染层 `cpui-render` 在 CPU 上完成。

代码按 crate 分层：

| crate | 职责 |
| --- | --- |
| `winc-core` | 文本、编辑、撤销、差异等与界面无关的基础 |
| `winc-syntax` | 语法高亮：使用 limn 分析文档，支持运行时语言定义 |
| `winc-editor` | 文档、文件树、查找、Git、格式化等编辑器逻辑 |
| `winc-vim` | Vim 模式的无界面部分：按键记法、命令表、命令的解析与求值 |
| `winc-backend` | 文件系统的访问入口，区分本机路径与远端主机上的路径 |
| `winc-server` | 运行在远端主机上的服务进程，经 SSH 为本机执行文件操作 |
| `winc-watch` | 在文件所在的机器上监视目录（WSL 发行版内、远端主机上） |
| `winc-preview` | 图片、SVG、Markdown、PDF、Word 文档、表格预览 |
| `winc-typeset` | Markdown 预览的排版 |
| `winc-pty` | 终端仿真和伪终端的辅助进程 |
| `winc-config` | 配置和状态文件 |
| `winc-i18n` | 界面文案（Fluent 语言包） |
| `winc-version` | 产品版本号，取自 `VERSION` 文件 |
| `winc-app` | 应用本体：窗口、事件、各个界面 |
| `winc` | 可执行文件的入口，只调用 `winc-app` |
| `xtask` | 开发自动化：测试、基准、打包 |

## 参与贡献

问题与合并请求请提交到 [ked33/Winc](https://github.com/ked33/Winc)，合并请求目标为 `dev` 分支。
仓库保留的[贡献指南](.github/CONTRIBUTING.md) 和[安全策略](.github/SECURITY.md) 描述上游约定，向上游贡献时请遵守其规则。

## 赞助上游

Winc 免费开源，感谢每一位赞助者。您的支持将持续投入 Winc 的开发与维护。

- **个人**：爱发电按月支持，或微信扫码赞赏
- **企业**：接受赞助与合作，来信请注明来意
- **基础设施**：提供 CI 运行器、服务器等资源

个人赞助请前往官方页面 [winc.si/sponsor](https://winc.si/sponsor)，或：

<details>
<summary>爱发电与微信赞赏码</summary>
<br>

爱发电：[afdian.com/a/chenyme](https://afdian.com/a/chenyme)

<img src="https://winc.si/sponsor/wechat.jpg" alt="微信赞赏码" width="220">

</details>

企业与基础设施赞助请联系 [support@deeix.com](mailto:support@deeix.com) 或 [chenyme03@gmail.com](mailto:chenyme03@gmail.com)。

Windows 版本的签名由 [SignPath.io](https://signpath.io) 提供，证书由 [SignPath Foundation](https://signpath.org) 签发，详见[代码签名政策](.github/SECURITY.md#code-signing-policy)。

希望列入赞助者名单？请发邮件至 [support@deeix.com](mailto:support@deeix.com)，注明昵称，可附想说的话。

## 上游联系方式

本分支的问题请通过[本仓库 Issues](https://github.com/ked33/Winc/issues) 反馈。以下为原项目的联系方式：

- 网站：[winc.si](https://winc.si)
- 邮箱：[support@deeix.com](mailto:support@deeix.com)
- Telegram：[t.me/deeix_chat](https://t.me/deeix_chat)
- Discord：[discord.gg/6jd567tUkH](https://discord.gg/6jd567tUkH)
- QQ 群：260867503
- X：[@DEEIX_AI](https://x.com/DEEIX_AI)

<img src="./.github/assets/qq-group.jpg" alt="QQ 群 260867503 的二维码" width="200" />

## 友情链接

- [CPUI](https://github.com/DEEIX-AI/cpui)
- [Rust](https://www.rust-lang.org)
- [DEEIX AI](https://deeix.com)
- [LINUX DO](https://linux.do)

