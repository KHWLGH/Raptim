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
  <a href="#文档导航">文档导航</a>
</p>

<p>
  <a href="https://github.com/KHWLGH/Raptim/releases"><img src="https://img.shields.io/github/v/release/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=006EC8" alt="Release" /></a>
  <a href="#快速开始"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20x64-0078D4?style=flat-square&labelColor=1E293B&logo=windows11&logoColor=white" alt="Platform" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-334155?style=flat-square&labelColor=1E293B" alt="License" /></a>
  <a href="https://github.com/KHWLGH/Raptim/stargazers"><img src="https://img.shields.io/github/stars/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7" alt="Stars" /></a>
  <a href="https://github.com/KHWLGH/Raptim/releases"><img src="https://img.shields.io/github/downloads/KHWLGH/Raptim/total?style=flat-square&labelColor=1E293B&color=006EC8" alt="Downloads" /></a>
  <a href="https://github.com/KHWLGH/Raptim/issues"><img src="https://img.shields.io/github/issues/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7" alt="Issues" /></a>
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

Raptim 可以集中管理常用的程序、文件、文件夹、网址和系统应用，也能把 42 项 Windows 系统功能和自定义按键组合添加为项目。窗口可停靠在屏幕边缘或四角自动隐藏，按快捷键或悬停停靠处即可呼出，输入名称或拼音就能打开目标。

每项系统功能都有独立的内置图标，可以为单个项目自定义图标或恢复默认。设置快捷键项目时，点选 `Win` 再输入 `D` 即可设置 `Win+D`，无需实际按下系统组合键。只选 `Win` 并留空主键即可打开开始菜单。

程序使用 **Rust**、**Slint** 和内置 **SQLite** 原生构建，不依赖 WebView 或外部运行库，也不做后台全盘扫描。配置、分组和图标都保存在本地。添加或刷新网址图标以及手动检查更新时会联网。

> [!NOTE]
> 支持 **简体中文** 与 **English** 双语界面及文档（首次启动自动匹配系统语言，可在「设置 → 常规」中实时切换），并提供 `80%–150%` 精细**界面大小缩放**（`5%` 步进，主窗口与设置窗口均支持 `Ctrl+=` / `Ctrl+-` / `Ctrl+0` 快捷调节）。

## 核心功能

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>🗂️ 分组组织与多视图浏览</strong><br />
      <sub><code>GRID · LIST · COMPACT</code></sub><br /><br />
      支持一级分组与二级分类、拖拽排序和跨组移动。提供三档图标网格、常规列表与紧凑列表。滚动瀑布流时，当前分类的标题和项目数保留在项目区顶部。
    </td>
    <td width="50%" valign="top">
      <strong>🔍 即时检索与全键盘流</strong><br />
      <sub><code>PINYIN · KEYBOARD</code></sub><br /><br />
      按名称、别名和备注搜索，支持中文全拼、首字母和多关键词匹配。结果高亮匹配的名称，并提示命中的别名和备注。空搜索可查看本次运行最近打开的项目。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>📥 批量导入与维护整理</strong><br />
      <sub><code>DRAG-DROP · BATCH</code></sub><br /><br />
      拖入文件和网址或扫描导入应用。用 Ctrl 或 Shift 配合单击跨分类多选，查看隐藏的已选项目，移除后 8 秒内可撤销。支持失效检查、重定位和路径转换。
    </td>
    <td width="50%" valign="top">
      <strong>📌 贴边自动收纳与随时呼出</strong><br />
      <sub><code>EDGE DOCK · HOTKEY</code></sub><br /><br />
      把窗口拖到工作区左边、右边、上边或四角即可停靠。指针离开后窗口沿原方向收起，悬停停靠处即可展开。也可用全局热键（默认 <code>Ctrl+Alt+Space</code>）、鼠标中键或托盘呼出。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>🎮 全屏游戏勿扰保护</strong><br />
      <sub><code>FULLSCREEN DND</code></sub><br /><br />
      自动检测全屏应用并支持手动配置严格保护程序列表，游戏期间拦截热键与鼠标贴边弹出，需要时可在托盘中临时暂停。
    </td>
    <td width="50%" valign="top">
      <strong>💾 单库离线便携与外观定制</strong><br />
      <sub><code>SQLITE WAL · UI SCALE · I18N</code></sub><br /><br />
      数据保存在同级目录 <code>raptim.db</code>（或由 <code>--data-dir</code> 指定），支持 SQLite 在线备份与恢复、浅深色主题、中英文热切换与 <code>80%–150%</code> 精细界面缩放。
    </td>
  </tr>
</table>

## 界面预览

<table>
  <tr>
    <td width="50%" align="center">
      <strong>主窗口 · 网格视图</strong><br />
      <sub>一级分组栏、二级分类导航与多列项目网格</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-grid.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-grid.png" />
        <img src="docs/previews/light/main-grid.png" alt="主窗口网格视图" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>主窗口 · 快速搜索</strong><br />
      <sub>支持全部 / 分组 / 分类范围与中文全拼、首字母检索</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-search.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-search.png" />
        <img src="docs/previews/light/main-search.png" alt="主窗口搜索浮层" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>扫描导入已安装软件</strong><br />
      <sub>自动识别开始菜单与系统应用，支持关键字筛选批量导入</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-discover.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-discover.png" />
        <img src="docs/previews/light/main-discover.png" alt="扫描导入已安装软件" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>添加与编辑项目</strong><br />
      <sub>按类型显示目标与启动选项，别名和备注无需展开</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/editor-program.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/editor-program.png" />
        <img src="docs/previews/light/editor-program.png" alt="项目编辑窗口" width="360" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>设置 · 呼出与窗口</strong><br />
      <sub>全局热键、鼠标中键触发方式与呼出位置</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-summon.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-summon.png" />
        <img src="docs/previews/light/settings-summon.png" alt="呼出方式设置页" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>设置 · 勿扰</strong><br />
      <sub>全屏自动免打扰、临时旁路开关与严格保护程序列表</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-protection.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-protection.png" />
        <img src="docs/previews/light/settings-protection.png" alt="设置游戏勿扰页" width="420" />
      </picture>
    </td>
  </tr>
</table>

<details>
<summary>查看更多界面截图（系统功能、快捷键、列表、瀑布流、批量整理与设置页）</summary>

<table>
  <tr>
    <td width="50%" align="center">
      <strong>系统功能 · 内置图标</strong><br />
      <sub>图标随所选功能变化，也可单独指定</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/editor-system-action.png" />
        <img src="docs/previews/light/editor-system-action.png" alt="系统功能编辑器" width="360" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>快捷键 · 修饰键与主键</strong><br />
      <sub>点选 Win，主键留空表示单键，输入 D 表示 Win+D</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/editor-keystroke.png" />
        <img src="docs/previews/light/editor-keystroke.png" alt="选中 Win 并输入主键 D" width="360" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>主窗口 · 常规列表</strong><br />
      <sub>双行列表优先展示备注，无备注时回退显示目标路径</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-list.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-list.png" />
        <img src="docs/previews/light/main-list.png" alt="主窗口常规列表视图" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>主窗口 · 紧凑列表</strong><br />
      <sub>小间距单行列表，同屏容纳更多项目</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-list-compact.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-list-compact.png" />
        <img src="docs/previews/light/main-list-compact.png" alt="主窗口紧凑列表视图" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>批量多选整理</strong><br />
      <sub>勾选多个条目并通过底部悬浮栏一键移动、复制或删除</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-batch.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-batch.png" />
        <img src="docs/previews/light/main-batch.png" alt="批量多选整理" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>失效项目检查</strong><br />
      <sub>离线检测缺失文件、文件夹与已卸载应用，支持快速重定位或移除</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-broken.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-broken.png" />
        <img src="docs/previews/light/main-broken.png" alt="失效项目检查" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>设置 · 常规</strong><br />
      <sub>外观主题、双语界面、界面大小缩放、开机启动、单双击与悬停切换</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-general.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-general.png" />
        <img src="docs/previews/light/settings-general.png" alt="设置常规页" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>设置 · 数据与关于</strong><br />
      <sub>数据目录、SQLite 备份与恢复、版本号、更新检查和许可声明</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-about.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-about.png" />
        <img src="docs/previews/light/settings-about.png" alt="数据与关于设置页" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>设置 · 贴边收纳</strong><br />
      <sub>露边宽度、悬停呼出与收起延迟、窗口行为</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-edge.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-edge.png" />
        <img src="docs/previews/light/settings-edge.png" alt="贴边收纳设置" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>主窗口 · 分类瀑布流</strong><br />
      <sub>隐藏侧栏，在同一页浏览、折叠和整理多个分类</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/main-waterfall.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/main-waterfall.png" />
        <img src="docs/previews/light/main-waterfall.png" alt="分类瀑布流" width="320" />
      </picture>
    </td>
  </tr>
</table>

</details>

> [!TIP]
> 运行 `powershell -File scripts/preview.ps1 -Preset all` 可在本地生成全部 26 个场景，包含分类瀑布流、系统功能、快捷键添加与编辑及精简设置页。详见[界面预览生成工具](docs/DEVELOPMENT.md#界面预览生成工具)。

## 性能与轻量化实测

单文件体积来自 `0.2.0` Windows x64 发布构建。启动、内存与搜索数据沿用此前 **300 条项目** 的实测基准，本次发版未重新测量。

<table width="100%">
  <tr>
    <td width="25%" align="center">
      <h3>12.46 MiB</h3>
      <sub>单文件发布体积 · 无 WebView</sub>
    </td>
    <td width="25%" align="center">
      <h3>138.8 ms</h3>
      <sub>冷启动到首帧呈现</sub>
    </td>
    <td width="25%" align="center">
      <h3>17.2 MB</h3>
      <sub>空闲 Private 内存 · 静默约 5.8 MiB</sub>
    </td>
    <td width="25%" align="center">
      <h3>0.015 ms</h3>
      <sub>300 条拼音多词检索</sub>
    </td>
  </tr>
</table>

| 指标 | 实测基线 | 关键机制 |
| --- | ---: | --- |
| Release 单文件体积 | **12.46 MiB** | `opt-level = "z"` + `lto = "fat"` + `strip = true` + Slint 组件去重与 SQLite 模块裁剪 |
| 冷启动到首帧呈现 | **138.8 ms** | 元数据懒加载，仅读取视口可见图标（300 条 / 2.98 MB 真实图标样本） |
| 空闲状态 Private 内存 | **17.2 MB** | CPU 软件渲染器（无 GPU 显存常驻）+ 隐藏态缓存收缩（300 项 `--silent` 约 5.8 MiB） |
| 刷新全部 300 条元数据 | **0.27 ms** | `PRAGMA data_version` 覆盖索引快路径，不加载图标 BLOB，比对差异后再更新 Slint 模型 |
| 300 条拼音多词检索 | **0.015 ms** | 单次分配 NUL 字符区懒建无声调索引，`u64` 指纹增量复用（6 组查询均值 15.3 µs） |
| 隐藏态轮询 / 置顶滑帧改框 | **0 次 / 0 笔** | 隐藏态零轮询等待系统唤醒；「始终置顶」贴边滑动全程无改框写入 |

```mermaid
xychart-beta
    title "核心路径耗时优化降幅（300 条 / 7.34 MiB 图标，%）"
    x-axis ["启动首帧", "全表读取", "启动读库", "列表刷新", "300条铺库"]
    y-axis "耗时降低 (%)" 0 --> 100
    bar [45.2, 85.2, 87.9, 97.3, 99.0]
```

> 完整对比基线（含 7.34 MiB 合成数据集）、图标管线细节及已验证并否决的优化方向，见[性能基准与边界](docs/PERFORMANCE.md)。

## 技术栈与架构概览

<div align="center">

[![Rust](https://img.shields.io/badge/Rust-1.92%2B%20%7C%20Ed.%202024-CE422B?style=for-the-badge&labelColor=1E293B&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Slint](https://img.shields.io/badge/UI-Slint%201.18%20Fluent-2379F4?style=for-the-badge&labelColor=1E293B)](https://slint.dev/)
[![SQLite](https://img.shields.io/badge/Storage-SQLite%20WAL-005EB0?style=for-the-badge&labelColor=1E293B&logo=sqlite&logoColor=white)](docs/ARCHITECTURE.md#数据存储与兼容边界)
[![Native](https://img.shields.io/badge/Native-Win32%20No%20WebView-334155?style=for-the-badge&labelColor=1E293B)](docs/ARCHITECTURE.md)
[![Portable](https://img.shields.io/badge/Mode-Offline--First-0D9488?style=for-the-badge&labelColor=1E293B)](docs/USAGE.md#开始使用与启动参数)

</div>

```mermaid
flowchart LR
  TRIG["全局热键 · 鼠标贴边 · 托盘点击"] -->|"NativeSignal + ticket"| GATE{"DisplayPolicy<br/>游戏勿扰闸门"}
  GATE -->|"非保护态 / 临时旁路"| UI["Slint 1.18 软件渲染界面<br/>分组网格 · 拼音检索"]
  GATE -.->|"全屏 / 严格保护拦截"| LOG["protection-log.csv<br/>（路径脱敏记录）"]
  UI -->|"目标执行 / OLE 拖入"| WIN["Win32 Shell 启动与提取<br/>（后台工作线程）"]
  UI <-->|"元数据懒加载 / 视口图标"| DB[("raptim.db<br/>SQLite WAL 本地单库")]
```

| 技术层 | 选型 | 选型原因 |
| --- | --- | --- |
| 核心语言与构建 | Rust 1.92+（Edition 2024） | 原生编译，发布构建启用 `opt-level = "z"`、`lto = "fat"` 与 `strip = true`，生成体积紧凑的单文件 `.exe` |
| 界面与渲染 | Slint 1.18.0（Fluent 样式、winit 后端与软件渲染器） | `.slint` 界面在编译期直接转为原生代码，避开 WebView / Electron 的浏览器进程开销；CPU 软件渲染不会常驻显存和着色器缓存，更适合长期挂在后台 |
| 本地存储 | `rusqlite`（内嵌 SQLite，WAL 模式） | 内置单文件数据库即可存下全部配置、分组和图标，不依赖外部服务；通过 `.cargo/config.toml` 裁掉 FTS、RTree、JSON1 等未用模块控制体积 |
| Windows 系统集成 | `windows` 0.62 | 直接调用 Win32 Shell、DWM、OLE 拖放、全局热键、系统托盘、原生对话框、剪贴板与 WinHTTP |
| 精简依赖策略 | `image`、`pinyin` 等 | 第三方库只开启实际用到的特性（例如 `image` 仅保留 PNG/JPEG/ICO，`pinyin` 仅保留无声调词表），耗时任务放入后台线程处理 |

更多模块分工、线程模型与 Win32 窗口边界见[技术架构](docs/ARCHITECTURE.md)。

## 快速开始

### 下载使用

前往 [GitHub Releases](https://github.com/KHWLGH/Raptim/releases) 下载 `Raptim-0.2.0-windows-x64.zip` 和同版本的 `SHA256SUMS.txt`。在下载目录运行 `Get-FileHash .\Raptim-0.2.0-windows-x64.zip -Algorithm SHA256`，将结果与清单中同名文件的哈希对照（忽略大小写）。一致后解压并运行 `raptim.exe`。数据默认保存在同级目录的 `raptim.db` 中。

从 0.1.6 升级前，请先备份数据库，退出程序后再替换 `raptim.exe`。旧版不识别新增的项目类型和设置字段，回退时请使用升级前的备份。

### 从源码构建

**环境要求：** Windows 10 / 11 (x64) · Rust 1.92+（Edition 2024）· Visual Studio C++ Build Tools 与 Windows SDK（含 `rc.exe`）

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
| [更新日志](CHANGELOG.md) | 版本发布索引与各版本变更记录（最新 [0.2.0](changelog/0.2.0/zh-CN.md) · [English](changelog/0.2.0/en-US.md)） |
| [许可证 (GPL-3.0-only)](LICENSE) · [第三方组件](THIRD_PARTY_NOTICES.md) | GNU GPLv3 协议全文、直接依赖许可核查与内置资产归属 |

<details>
<summary>开发与本地无头验证命令</summary>

仓库提供无需弹出窗口的本地验证脚本，可一键执行格式化检查、Clippy、单元测试与 Release 构建：

```powershell
powershell -File scripts/verify.ps1           # 运行 fmt、clippy(-D warnings)、单元测试与 release 构建
powershell -File scripts/verify.ps1 -Release  # 在 release 模式下执行完整验证
```

如需自定义构建目录（如规避杀软文件锁）、限制并发数或了解完整参数，见[开发与构建指南](docs/DEVELOPMENT.md#质量检查与验证门禁)。

</details>

## 许可证与仓库信息

Copyright (C) 2026 KHWLGH

本软件基于 **GNU General Public License v3.0（`GPL-3.0-only`）** 开源发布，完整协议见 [LICENSE](LICENSE)，按现状提供且不附带任何担保。

Slint 1.18.0 同步采用 `GPL-3.0-only` 许可路径（「设置 → 数据与关于」界面保留官方 `AboutSlint` 组件作为归属展示），其余依赖均使用与 GPL-3.0-only 兼容的宽松开源许可。内置 `ui/icons/rust.svg` 遵循 CC BY 4.0 协议，完整依赖与资产清单见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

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
