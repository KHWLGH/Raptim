<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img src="docs/assets/banner-light.svg" width="100%" alt="Raptim — 停靠屏边 · 一键呼出 · 轻量原生本地启动器" />
</picture>

<p>
  <strong>简体中文</strong> · <a href="README.en.md">English</a>
</p>

<p>
  <a href="#界面预览">界面预览</a> ·
  <a href="#核心功能">核心功能</a> ·
  <a href="#性能与轻量化实测">性能实测</a> ·
  <a href="#技术栈与架构概览">架构概览</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="#文档导航">文档导航</a> ·
  <a href="#社区交流">社区交流</a>
</p>

<p>
  <a href="https://github.com/KHWLGH/Raptim/releases"><img src="https://img.shields.io/github/v/release/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=006EC8" alt="Release" /></a>
  <a href="#快速开始"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20x64-0078D4?style=flat-square&labelColor=1E293B&logo=windows11&logoColor=white" alt="Platform" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-334155?style=flat-square&labelColor=1E293B" alt="License" /></a>
  <a href="https://github.com/KHWLGH/Raptim/stargazers"><img src="https://img.shields.io/github/stars/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7" alt="Stars" /></a>
  <a href="https://github.com/KHWLGH/Raptim/releases"><img src="https://img.shields.io/github/downloads/KHWLGH/Raptim/total?style=flat-square&labelColor=1E293B&color=006EC8" alt="Downloads" /></a>
  <a href="https://github.com/KHWLGH/Raptim/issues"><img src="https://img.shields.io/github/issues/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7" alt="Issues" /></a>
  <a href="https://linux.do/"><img src="https://img.shields.io/badge/LINUX%20DO-%E7%90%86%E6%83%B3%E5%9E%8B%E7%A4%BE%E5%8C%BA-0F172A?style=flat-square&labelColor=1E293B&logo=linux&logoColor=white" alt="LINUX DO 社区" /></a>
</p>

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/previews/overview-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/previews/overview-light.png" />
  <img src="docs/previews/overview-light.png" alt="Raptim 界面总览" width="100%" />
</picture>

<sub>主窗口网格、快速搜索、项目编辑与设置界面总览（随 GitHub 浅色 / 深色主题自动切换）</sub>

</div>

## 项目简介

Raptim 可以集中管理常用的程序、文件、文件夹、网页、Steam 等应用链接和系统应用，也能把 42 项 Windows 系统功能和自定义按键组合添加为项目。窗口可停靠在屏幕边缘或四角自动隐藏，按快捷键或悬停停靠处即可呼出，输入名称或拼音就能打开目标。

每项系统功能都有独立的内置图标，可以为单个项目自定义图标或恢复默认。设置快捷键项目时，可点击键帽录制框一键捕获，或通过「选择按键」与 `Win/Ctrl/Alt/Shift` 开关自由组合（只选单个修饰键可不选主键，如单独 `Win`），无需实际触发系统热键。

程序使用 **Rust**、随仓 vendored 的 **CPUI 0.4.0（纯 CPU 软件渲染）** 和内置 **SQLite** 原生构建，不依赖 WebView 或外部运行库，也不做后台全盘扫描。配置、分组和图标都保存在本地。添加或刷新网页图标以及手动检查或一键原地更新时会联网。

> [!NOTE]
> 支持 **简体中文** 与 **English** 双语界面及文档（首次启动自动匹配系统语言，可在「设置 → 常规」中实时切换），并提供 `80%–150%` 精细**界面大小缩放**（`5%` 步进，主窗口与设置窗口均支持 `Ctrl+=` / `Ctrl+-` / `Ctrl+0` 快捷调节）。

## 核心功能

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>🗂️ 分组组织、关联目录与多视图浏览</strong><br />
      <sub><code>GRID · LIST · LINKED FOLDER</code></sub><br /><br />
      支持一级分组与二级分类、拖拽排序、跨组移动和自定义小图标（24 项内置预设或本地图片），并可将子分类关联到本地文件夹作为只读镜像（事件驱动差异同步，自动加载子文件夹与文件）。提供各分类独立视图记忆（三档图标网格、可选单行标题、多列平铺卡片、常规/紧凑列表与可折叠瀑布流），以及框选多选与整批拖拽归类。
    </td>
    <td width="50%" valign="top">
      <strong>🔍 即时检索与全键盘流</strong><br />
      <sub><code>PINYIN · KEYBOARD</code></sub><br /><br />
      按名称、别名和备注搜索，支持中文全拼、首字母和多关键词匹配。结果高亮匹配的名称，并提示命中的别名和备注。输入关键词后按 Enter 打开首项，留空时用方向键选择最近打开的项目。按 Alt+1 至 Alt+9 直接打开对应结果，Ctrl+K 查看更多操作。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>📥 批量导入与维护整理</strong><br />
      <sub><code>DRAG-DROP · BATCH</code></sub><br /><br />
      把文件拖到程序图标上打开，拖到分类或空白处添加。绿框标出打开文件的程序，蓝框标出接收项目的分类，红框提示分类只读。可直接拖入 Steam 游戏快捷方式，或按 Ctrl+N 后拖入单个快捷方式、粘贴 <code>steam://run/730</code> 等链接，编辑后按 Ctrl+Enter 保存。支持扫描应用和从其他启动器（<strong>Rolan 1.x</strong> / <strong>Maye / Maye Lite</strong>）一键导入分组与项目。用 Ctrl 或 Shift 配合单击跨分类多选，查看隐藏的已选项目，移除后 8 秒内可撤销（可选跳过删除确认提示）。支持失效检查、重定位和路径转换。
    </td>
    <td width="50%" valign="top">
      <strong>📌 贴边自动收纳与随时呼出</strong><br />
      <sub><code>EDGE DOCK · HOTKEY</code></sub><br /><br />
      把窗口拖到工作区左边、右边、上边或四角即可停靠，指针离开后自动收起。四角停靠可选「仅角落」或「角落及相邻侧边」悬停呼出，也可开启「保持贴边/四角收纳位置」。支持全局热键（默认 <code>Ctrl+Alt+Space</code>）、鼠标中键、双击桌面/任务栏空白处、悬停停靠边缘或托盘呼出。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>🎮 全屏游戏勿扰保护</strong><br />
      <sub><code>FULLSCREEN DND</code></sub><br /><br />
      自动检测全屏应用并支持手动配置严格保护程序列表，游戏期间拦截热键与鼠标贴边弹出，需要时可在托盘中临时暂停。
    </td>
    <td width="50%" valign="top">
      <strong>💾 离线便携、外观定制与原地更新</strong><br />
      <sub><code>SQLITE WAL · UI SCALE · I18N · UPDATER</code></sub><br /><br />
      数据保存在同级目录 <code>raptim.db</code>（或由 <code>--data-dir</code> 指定），支持 SQLite 在线备份与恢复、浅深色主题、中英文热切换与 GitHub Release 原地更新。在「设置 → 常规 → 外观」可选择本机字体，分别调节界面和文字大小（<code>80%–150%</code>），也可将左侧分类名称居中。
    </td>
  </tr>
</table>

## 界面预览

<table>
  <tr>
    <td width="50%" align="center">
      <strong>分类名称居中</strong><br />
      <sub>列表视图使用 115% 文字大小，左侧分类名称居中</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-typography.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-typography.png" />
        <img src="docs/previews/light/main-typography.png" alt="分类名称居中的列表视图" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>界面字体与文字大小</strong><br />
      <sub>在「常规 → 外观」选择字体，界面大小保持 100%，单独放大文字</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-typography.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-typography.png" />
        <img src="docs/previews/light/settings-typography.png" alt="界面字体、文字大小与分类名称对齐设置" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>单行标题与分类图标</strong><br />
      <sub>紧凑统一行高并自动省略长名，分组与分类可配 24 项内置预设或自定义图标</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-single-line-icons.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-single-line-icons.png" />
        <img src="docs/previews/light/main-single-line-icons.png" alt="单行名称与分类图标预览" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>分类图标选择器</strong><br />
      <sub>右键分组或分类打开，支持内置矢量预设、本地图片及清除图标</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-collection-icon-picker.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-collection-icon-picker.png" />
        <img src="docs/previews/light/main-collection-icon-picker.png" alt="分类图标选择器浮层" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>拖到程序上打开</strong><br />
      <sub>绿框和提示条会标出松手后打开文件的程序</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-file-drop.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-file-drop.png" />
        <img src="docs/previews/light/main-file-drop.png" alt="拖入文件时，绿框标出 VS Code" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>添加 Steam 游戏</strong><br />
      <sub>拖入桌面快捷方式或粘贴游戏链接，可设置搜索别名</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/editor-app-link.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/editor-app-link.png" />
        <img src="docs/previews/light/editor-app-link.png" alt="在添加项目窗口中填写 Steam 链接和 CS2 别名" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>分类瀑布流</strong><br />
      <sub>隐藏侧栏，在同一页浏览、折叠与整理多个分类</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-waterfall.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-waterfall.png" />
        <img src="docs/previews/light/main-waterfall.png" alt="分类瀑布流" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>子分类关联本地文件夹</strong><br />
      <sub>只读镜像自动加载目录中的子文件夹、文件与快捷方式</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-linked-folder.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-linked-folder.png" />
        <img src="docs/previews/light/main-linked-folder.png" alt="子分类关联本地文件夹" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>EXE / DLL 图标库</strong><br />
      <sub>直接从目标程序、shell32.dll、imageres.dll 或自定义文件挑选图标</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/editor-icon-picker.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/editor-icon-picker.png" />
        <img src="docs/previews/light/editor-icon-picker.png" alt="EXE / DLL 图标库选择浮层" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>全屏游戏勿扰</strong><br />
      <sub>自动检测全屏与严格保护程序列表，游戏期间拦截误触呼出</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-protection.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-protection.png" />
        <img src="docs/previews/light/settings-protection.png" alt="游戏勿扰设置页" width="420" />
      </picture>
    </td>
  </tr>
</table>

<details>
<summary>查看更多界面截图（系统功能、快捷键、批量整理、呼出与贴边延迟滑块及外部数据导入）</summary>

<table>
  <tr>
    <td width="50%" align="center">
      <strong>系统功能 · 内置图标</strong><br />
      <sub>42 项常用 Windows 系统功能，内置矢量图标并支持自定义</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/editor-system-action.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/editor-system-action.png" />
        <img src="docs/previews/light/editor-system-action.png" alt="系统功能编辑器" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>快捷键 · 录制、按键选择与修饰键</strong><br />
      <sub>键帽一键录制、可搜索的 107 键面板与双向同步修饰键开关</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/editor-keystroke.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/editor-keystroke.png" />
        <img src="docs/previews/light/editor-keystroke.png" alt="快捷键编辑器" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>批量多选整理</strong><br />
      <sub>Ctrl / Shift 跨分类多选，通过底部悬浮栏一键移动、复制或移除</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-batch.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-batch.png" />
        <img src="docs/previews/light/main-batch.png" alt="批量多选整理" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>设置 · 呼出与贴边收纳</strong><br />
      <sub>全局热键、鼠标中键/双击桌面与任务栏呼出、呼出位置与贴边/四角收纳</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-summon.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-summon.png" />
        <img src="docs/previews/light/settings-summon.png" alt="呼出与窗口设置页" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>平铺卡片 · 多列视图</strong><br />
      <sub>左图右文自适应多列卡片，宽窗下展示更多名称与更大点击热区</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-tiles.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-tiles.png" />
        <img src="docs/previews/light/main-tiles.png" alt="平铺卡片视图" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>宽窗居中搜索</strong><br />
      <sub>按 Alt+1 至 Alt+9 直接打开对应结果，按 Ctrl+K 查看更多操作</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-search-wide.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-search-wide.png" />
        <img src="docs/previews/light/main-search-wide.png" alt="宽窗居中搜索" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>导入外部数据 · Rolan / Maye</strong><br />
      <sub>纯文字卡片浮层，支持 Rolan 1.x 与 Maye / Maye Lite 单事务导入及离线回填图标</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-import.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-import.png" />
        <img src="docs/previews/light/main-import.png" alt="导入外部数据浮层" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>设置 · 贴边收纳与延迟滑块</strong><br />
      <sub>设置四角停靠呼出范围、露边宽度和悬停呼出与收起延迟</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-edge.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-edge.png" />
        <img src="docs/previews/light/settings-edge.png" alt="贴边收纳与延迟滑块设置页" width="420" />
      </picture>
    </td>
  </tr>
</table>

</details>

> [!TIP]
> 运行 `powershell -File scripts/preview.ps1 -Preset all` 可在本地离屏生成全部 38 个场景。追加 `-Scenes "main-typography,settings-typography"` 可单独生成字体与分类居中示例。详见[界面预览生成工具](docs/DEVELOPMENT.md#界面预览生成工具)。

## 性能与轻量化实测

**Raptim 0.3.14 Windows x64** 的本地验证发布 ZIP 为 **2.65 MiB**，内含 **5.00 MiB** 的 `raptim.exe`、许可证和第三方声明。

下表沿用 0.3.10 的独立 Release 测试构建与合成数据结果，采集于 2026-12-27，处理器为 Intel Core Ultra 9 285H。静默启动取 6 次启动的中位数，核心操作取 5 轮测试的中位数。

| 指标 | 实测 | 测量条件 |
| --- | ---: | --- |
| 静默启动到首次输入空闲 | **41.4 ms** | `--silent`，300 项、20 个分类 |
| 私有内存 | **2.94 MiB** | 同一临时库，首次输入空闲后静置 3 秒 |
| 全库搜索 | 每次均摊 **5.75 µs** | 300 项，索引已建好，每组 6 次查询 |
| 全库搜索 | 每次均摊 **21.08 µs** | 1,000 项，相同的 6 次查询 |
| 解析 500 条 HTTPS 链接 | 每批 **0.630 ms** | 在内存中解析文本并构造项目 |

构建参数、样本范围和复测方法见[性能基准与边界](docs/PERFORMANCE.md)与[原始数据](docs/perf-0.3.10.json)。

## 技术栈与架构概览

<div align="center">

[![Rust](https://img.shields.io/badge/Rust-1.92%2B%20%7C%20Ed.%202024-CE422B?style=for-the-badge&labelColor=1E293B&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![CPUI](https://img.shields.io/badge/UI-CPUI%200.4%20Fluent-2379F4?style=for-the-badge&labelColor=1E293B)](https://cpui.io/)
[![SQLite](https://img.shields.io/badge/Storage-SQLite%20WAL-005EB0?style=for-the-badge&labelColor=1E293B&logo=sqlite&logoColor=white)](docs/ARCHITECTURE.md#数据存储与兼容边界)
[![Native](https://img.shields.io/badge/Native-Win32%20No%20WebView-334155?style=for-the-badge&labelColor=1E293B)](docs/ARCHITECTURE.md)
[![Portable](https://img.shields.io/badge/Mode-Offline--First-0D9488?style=for-the-badge&labelColor=1E293B)](docs/USAGE.md#开始使用与启动参数)

</div>

```mermaid
flowchart LR
  TRIG["全局热键 · 鼠标贴边 · 托盘点击"] -->|"NativeSignal + ticket"| GATE{"DisplayPolicy<br/>游戏勿扰闸门"}
  GATE -->|"非保护态 / 临时旁路"| UI["CPUI 0.4.0 软件渲染界面<br/>Fluent 主题 · 分组网格 · 拼音检索"]
  GATE -.->|"全屏 / 严格保护拦截"| LOG["protection-log.csv<br/>（路径脱敏记录）"]
  UI -->|"目标执行 / OLE 拖入"| WIN["Win32 Shell 启动与提取<br/>（后台工作线程）"]
  UI <-->|"元数据懒加载 / 视口图标"| DB[("raptim.db<br/>SQLite WAL 本地单库")]
```

| 技术层 | 选型 | 选型原因 |
| --- | --- | --- |
| 核心语言与工作区 | Rust 1.92+（Edition 2024）多 crate 工作区 | 拆分为薄根二进制 `raptim`、零 UI 核心 `raptim-core`、编译期矢量图标 `raptim-icons-vec` 与前端 `raptim-cpui`；发布构建启用 `opt-level = "z"`、`lto = true`、`strip = true` 与 `--remap-path-prefix`，生成 5.00 MiB 单文件 `.exe` |
| 界面与渲染 | Vendored CPUI 0.4.0 & `cpui-render 0.4.0`（Apache-2.0、CPU 软件渲染、`winit` 0.30、`softbuffer`、`AccessKit`、自定义 Fluent 主题） | 纯 Rust 即时模式 CPU 软件渲染，避开 WebView / Electron 的浏览器进程开销与 GPU 显存常驻；`vendor/cpui` 与 `vendor/cpui-render` 包含 Windows 集成补丁、显式 SSE2 混合、滚动像素搬移、零扫描字体直连、空闲 DIB 与共享缓存释放及 `&mut dyn` 去单态化优化 |
| 图像与矢量图标 | Windows 原生 WIC + 纯 Rust 重采样器 + `raptim-icons-vec` | 直接调用系统 WIC 编解码 PNG/JPEG/ICO 并配合 SSE2 预乘 Alpha 重采样器，无需 `image` 依赖；42 项 Lucide 系统动作 SVG 在编译期降为静态定点矢量命令流（**6.15 KiB** `.rodata`，经无字体轻量 `VectorRasterizer` 光栅化，零 `resvg`） |
| 本地存储 | `rusqlite`（内嵌 SQLite，WAL 模式） | 内置单文件数据库即可存下全部配置、分组和图标，不依赖外部服务；通过 `.cargo/config.toml` 裁掉 FTS、RTree、JSON1 等未用模块控制体积 |
| Windows 系统集成 | `windows` 0.62 | 直接调用 Win32 Shell、DWM、WIC、OLE 拖放、全局热键、系统托盘、原生对话框、剪贴板与 WinHTTP |
| 精简依赖策略 | `serde` / `serde_json`、`base64`、`thiserror` + 内嵌拼音表与 Win32 IDN URL 规范化 | 内嵌约 56 KiB `mozillazg/pinyin-data` 静态查表并以 Win32 IDN 替代 `url`/`idna`/`pinyin`，移除 `unicode-properties`，`Cargo.lock` 收敛至 299 个包（Windows x64 第三方依赖 89 个），耗时任务全部在后台线程处理 |

更多模块分工、线程模型与 Win32 窗口边界见[技术架构](docs/ARCHITECTURE.md)。

## 快速开始

### 下载使用

前往 [GitHub Releases](https://github.com/KHWLGH/Raptim/releases) 下载 `Raptim-0.3.14-windows-x64.zip` 和同版本的 `SHA256SUMS.txt`。在下载目录运行 `Get-FileHash .\Raptim-0.3.14-windows-x64.zip -Algorithm SHA256`，将结果与清单中同名文件的哈希对照（忽略大小写）。一致后解压并运行 `raptim.exe`。数据默认保存在同级目录的 `raptim.db` 中。

**升级**　0.3.14 可直接打开 0.3.13 的数据库。升级前先备份数据库。0.3.5 至 0.3.13 可在「设置 → 数据与关于」检查更新并选择「立即更新」。手动升级时，先从托盘退出，再替换 `raptim.exe`。

**回退**　0.3.14 未修改数据库格式或设置字段，可直接回到 0.3.13（建议先备份）。回到 0.3.12 或更早版本时，请使用升级前的备份或按指南在副本上清除不兼容设置。详见[回退到旧版](docs/USAGE.md#回退到旧版)。

### 从源码构建

**环境要求：** Windows 10 / 11 (x64) · Rust 1.92+（Edition 2024）· C 工具链二选一：Zig 0.17+（`x86_64-pc-windows-gnu`，`zig cc` 链接 + `zig rc`）或 Visual Studio C++ Build Tools 与 Windows SDK（`x86_64-pc-windows-msvc`，含 `rc.exe`）

```powershell
cargo run --release --locked
```

编译后的可执行文件位于 `target/release/raptim.exe`。常用启动参数：

```powershell
# 便携模式（与默认行为一致，直接读写 EXE 同级目录）
.\target\release\raptim.exe --portable

# 独立数据目录（适合开发、测试与多库隔离）
.\target\release\raptim.exe --data-dir C:\Temp\RaptimTrial

# 静默启动（已贴边时收起并支持鼠标贴边唤出，否则驻留托盘）
.\target\release\raptim.exe --silent
```

> [!IMPORTANT]
> 在「设置 → 数据与关于」点击「备份数据库」可在运行中保存独立的 `.db` 快照，支持超过 32 MiB 的数据库。「恢复备份」也接受旧 JSON v2 文件。详见[使用指南](docs/USAGE.md#数据备份导出恢复与故障排查)。

## 文档导航

| 文档 | 内容 |
| --- | --- |
| [使用指南](docs/USAGE.md) | 启动参数、日常操作、快捷键、全部设置项与数据恢复说明 |
| [技术架构](docs/ARCHITECTURE.md) | 模块划分、事件模型、SQLite 存储结构、防打扰状态机与窗口边界 |
| [开发与构建](docs/DEVELOPMENT.md) | 环境要求、编译配置、无头验证脚本、测试边界与更新日志流程 |
| [性能基准与边界](docs/PERFORMANCE.md) | 存储与启动实测数据、图标缓存策略及 DWM 合成器已知边界 |
| [更新日志](CHANGELOG.md) | 版本发布索引与各版本变更记录（最新 [0.3.14](changelog/0.3.14/zh-CN.md) · [English](changelog/0.3.14/en-US.md)） |
| [许可证 (Apache-2.0)](LICENSE) · [第三方组件](THIRD_PARTY_NOTICES.md) | Apache License 2.0 协议全文、直接依赖许可核查与内置资产归属 |

<details>
<summary>开发与本地无头验证命令</summary>

日常可单独运行 `ui_flow`，用离屏界面和隐藏窗口检查常用操作。完整验证脚本和 CI 也会自动运行这组测试。

```powershell
cargo test --workspace --locked --lib ui_flow # 快速检查搜索、快捷键、拖入、贴边和勿扰
powershell -File scripts/verify.ps1           # 运行 fmt、clippy(-D warnings)、单元测试与 release 构建
powershell -File scripts/verify.ps1 -Release  # 在 release 模式下执行完整验证
```

如需自定义构建目录（如规避杀软文件锁）、限制并发数或了解完整参数，见[开发与构建指南](docs/DEVELOPMENT.md#质量检查与验证门禁)。

在 GitHub Actions 手动运行 **Release** 可下载测试包。准备好版本与双语更新日志后，推送 `vX.Y.Z` 标签会触发[自动发布](docs/DEVELOPMENT.md#自动发布)。

</details>

## 社区交流

- **LINUX DO 社区**：感谢 [**LINUX DO**](https://linux.do/)（新的理想型社区），欢迎各位佬友在社区交流使用体验与建议。
- **GitHub Issues**：欢迎前往 [GitHub Issues](https://github.com/KHWLGH/Raptim/issues) 反馈 Bug 或提出功能建议。

## 许可证与仓库信息

Copyright (C) 2026 KHWLGH

本软件自 **0.3.0** 起基于 **Apache License 2.0（`Apache-2.0`）** 开源发布（`v0.2.3` 及更早历史版本仍保持 `GPL-3.0-only`），完整协议见 [LICENSE](LICENSE)，按现状提供且不附带任何担保。

随仓 vendored 的 **CPUI 0.4.0**（`cpui` / `cpui-render`）同样采用 `Apache-2.0` 协议（保留 `vendor/cpui/NOTICE` 与 `vendor/cpui-render/NOTICE` 归属），其余依赖均使用与 `Apache-2.0` 兼容的宽松开源许可。内嵌静态拼音表源自 `mozillazg/pinyin-data` v0.13.0（`MIT`），系统功能图标改编自 Lucide 0.468.0（`ISC`），「设置 → 数据与关于」展示的 Rust 官方标志（`ui/icons/rust.svg`）遵循 CC BY 4.0 协议，CPUI 官方标志仅作「Built with CPUI」指称性技术归属（受上游 `TRADEMARKS.md` 保护）。完整依赖与资产清单见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

### Star History

<div align="center">
  <a href="https://www.star-history.com/#KHWLGH/Raptim&Date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=KHWLGH/Raptim&type=Date&theme=dark" />
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=KHWLGH/Raptim&type=Date" />
      <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=KHWLGH/Raptim&type=Date" width="100%" />
    </picture>
  </a>
</div>

<br />

<div align="center">

[![Last commit](https://img.shields.io/github/last-commit/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0D9488)](https://github.com/KHWLGH/Raptim/commits/main)
[![Repo size](https://img.shields.io/github/repo-size/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=475569)](https://github.com/KHWLGH/Raptim)
[![Top language](https://img.shields.io/github/languages/top/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=CE422B)](https://github.com/KHWLGH/Raptim)

</div>
