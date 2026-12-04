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
</p>

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/previews/overview-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/previews/overview-light.png" />
  <img src="docs/previews/overview-light.png" alt="Raptim 界面总览" width="100%" />
</picture>

<sub>主窗口网格、快速搜索、项目编辑与设置界面总览（随 GitHub 浅色 / 深色主题自动切换）</sub>

</div>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## 项目简介

Raptim 可以把常用的程序、文件、文件夹、网址和系统应用集中收在一起。平时停靠在屏幕边缘自动隐藏，需要时按快捷键或把鼠标移到屏边就能呼出，敲名字或拼音就能打开目标。

程序使用 **Rust**、**Slint** 和内置 **SQLite** 原生构建，不依赖 WebView 或外部运行库，也不做后台全盘扫描。所有配置、分组和图标都离线保存在本地目录里，只在添加或刷新网址时联网获取网站图标。

> [!NOTE]
> 支持 **简体中文** 与 **English** 双语界面及文档（首次启动自动匹配系统语言，可在「设置 → 常规」中实时切换），并提供 `90%–150%` 全局**界面大小缩放**（主窗口支持 `Ctrl+=` / `Ctrl+-` / `Ctrl+0` 快捷调节）。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## 核心功能

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>🗂️ 分组组织与多视图浏览</strong><br />
      <sub><code>GRID · LIST · COMPACT</code></sub><br /><br />
      支持一级分组与二级分类、拖拽排序和跨组移动；提供小/中/大图标网格、双行常规列表与单行紧凑列表。
    </td>
    <td width="50%" valign="top">
      <strong>🔍 即时检索与全键盘流</strong><br />
      <sub><code>PINYIN · KEYBOARD</code></sub><br /><br />
      按名称、别名和备注过滤，支持中文全拼、首字母与多关键词匹配，获焦即可直接打字搜索并全程键盘操作启动。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>📥 批量导入与维护整理</strong><br />
      <sub><code>DRAG-DROP · BATCH</code></sub><br /><br />
      支持拖入本地文件与浏览器网址，可扫描开始菜单与系统应用批量导入；内置多选整理、失效巡检重定位与相对/绝对路径转换。
    </td>
    <td width="50%" valign="top">
      <strong>📌 贴边自动收纳与随时呼出</strong><br />
      <sub><code>EDGE DOCK · HOTKEY</code></sub><br /><br />
      可吸附屏幕左/右/上边缘自动收起，支持自定义露边宽度、临界阻尼滑动动画、全局热键（默认 <code>Ctrl+Alt+Space</code>）与托盘呼出。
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
      数据保存在同级目录 <code>raptim.db</code>（或由 <code>--data-dir</code> 指定），支持校验型 JSON 导出恢复、浅深色主题、中英文热切换与 <code>90%–150%</code> 全局界面缩放。
    </td>
  </tr>
</table>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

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
      <strong>项目编辑表单</strong><br />
      <sub>支持程序、文件、文件夹、网址、快捷方式与 UWP 应用</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/editor-program.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/editor-program.png" />
        <img src="docs/previews/light/editor-program.png" alt="项目编辑窗口" width="360" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>设置 · 呼出与贴边收纳</strong><br />
      <sub>全局热键录制、贴边自动隐藏、露边宽度与始终置顶</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-summon.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-summon.png" />
        <img src="docs/previews/light/settings-summon.png" alt="设置呼出与隐藏页" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>设置 · 游戏勿扰保护</strong><br />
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
<summary>查看更多界面截图（双行/单行列表、批量整理、失效检查与设置页）</summary>

<table>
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
      <strong>设置 · 关于</strong><br />
      <sub>版本号、环境信息一键复制、GPLv3 许可与第三方组件归属</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/dark/settings-about.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/light/settings-about.png" />
        <img src="docs/previews/light/settings-about.png" alt="设置关于页" width="420" />
      </picture>
    </td>
  </tr>
</table>

</details>

> [!TIP]
> 如需本地无头生成全部 22 个界面（含紧凑列表、批量整理、路径转换、失效检查及图库页），可运行 `powershell -File scripts/preview.ps1 -Preset all`。详见[界面预览生成工具](docs/DEVELOPMENT.md#界面预览生成工具)。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## 性能与轻量化实测

基于独立 `icon BLOB`、视口按需解码（24 MiB LRU 缓存）、懒初始化搜索索引与 LTO 裁剪构建，在 **300 条项目** 实测数据集下保持轻量级响应与低内存常驻：

<table width="100%">
  <tr>
    <td width="25%" align="center">
      <h3>12.07 MiB</h3>
      <sub>单文件发布体积 · 无 WebView</sub>
    </td>
    <td width="25%" align="center">
      <h3>138.8 ms</h3>
      <sub>冷启动到首帧呈现</sub>
    </td>
    <td width="25%" align="center">
      <h3>17.2 MB</h3>
      <sub>空闲 Private 内存 · 无显存常驻</sub>
    </td>
    <td width="25%" align="center">
      <h3>0.052 ms</h3>
      <sub>300 条拼音多词检索</sub>
    </td>
  </tr>
</table>

| 指标 | 实测基线 | 关键机制 |
| --- | ---: | --- |
| Release 单文件体积 | **12.07 MiB** | `opt-level = "z"` + `lto = "fat"` + `strip = true` + SQLite 模块裁剪 |
| 冷启动到首帧呈现 | **138.8 ms** | 元数据懒加载，仅读取视口可见图标（300 条 / 2.98 MB 真实图标样本） |
| 空闲状态 Private 内存 | **17.2 MB** | CPU 软件渲染器（无 GPU 显存/着色器常驻）+ 隐藏态缓存收缩 |
| 刷新全部 300 条元数据 | **0.57 ms** | 不加载图标 BLOB，比对差异后再更新 Slint 模型 |
| 300 条拼音多词检索 | **0.052 ms** | 首次非空搜索懒建无声调索引，`u64` 指纹增量复用 |
| 隐藏态轮询 / 置顶滑帧改框 | **0 次 / 0 笔** | 隐藏态零轮询等待系统唤醒；「始终置顶」贴边滑动全程无改框写入 |

```mermaid
xychart-beta
    title "核心路径耗时优化降幅（300 条 / 7.34 MiB 图标，%）"
    x-axis ["启动首帧", "全表读取", "启动读库", "列表刷新", "300条铺库"]
    y-axis "耗时降低 (%)" 0 --> 100
    bar [45.2, 85.2, 87.9, 97.3, 99.0]
```

> 完整对比基线（含 7.34 MiB 合成数据集）、图标管线细节及已验证并否决的优化方向，见[性能基准与边界](docs/PERFORMANCE.md)。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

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

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## 快速开始

### 下载使用

前往 [GitHub Releases](https://github.com/KHWLGH/Raptim/releases) 下载最新版本，解压或直接运行单文件 `raptim.exe` 即可使用，所有数据默认存储在同级目录的 `raptim.db` 中。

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
> **备份提示**：软件不提供内置自动备份。如需备份或迁移数据，请先退出 Raptim，再将整个数据目录（包含 `raptim.db`、`raptim.db-wal` 与 `raptim.db-shm`）一并复制。详见[使用指南](docs/USAGE.md#数据备份导出恢复与故障排查)。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## 文档导航

| 文档 | 内容 |
| --- | --- |
| [使用指南](docs/USAGE.md) | 启动参数、日常操作、快捷键、全部设置项与数据恢复说明 |
| [技术架构](docs/ARCHITECTURE.md) | 模块划分、事件模型、SQLite 存储结构、防打扰状态机与窗口边界 |
| [开发与构建](docs/DEVELOPMENT.md) | 环境要求、编译配置、无头验证脚本、测试边界与更新日志流程 |
| [性能基准与边界](docs/PERFORMANCE.md) | 存储与启动实测数据、图标缓存策略及 DWM 合成器已知边界 |
| [更新日志](CHANGELOG.md) | 版本发布索引与各版本变更记录（最新 [0.1.2](changelog/0.1.2/zh-CN.md) · [English](changelog/0.1.2/en-US.md)） |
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

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## 许可证与仓库信息

Copyright (C) 2026 KHWLGH

本软件基于 **GNU General Public License v3.0（`GPL-3.0-only`）** 开源发布，完整协议见 [LICENSE](LICENSE)，按现状提供且不附带任何担保。

Slint 1.18.0 同步采用 `GPL-3.0-only` 许可路径（「设置 → 关于」界面保留官方 `AboutSlint` 组件作为归属展示），其余依赖均使用与 GPL-3.0-only 兼容的宽松开源许可。内置 `ui/icons/rust.svg` 遵循 CC BY 4.0 协议，完整依赖与资产清单见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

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

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

<div align="center">

[![Downloads](https://img.shields.io/github/downloads/KHWLGH/Raptim/total?style=flat-square&labelColor=1E293B&color=006EC8)](https://github.com/KHWLGH/Raptim/releases)
[![Issues](https://img.shields.io/github/issues/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7)](https://github.com/KHWLGH/Raptim/issues)
[![Last commit](https://img.shields.io/github/last-commit/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0D9488)](https://github.com/KHWLGH/Raptim/commits/main)
[![Repo size](https://img.shields.io/github/repo-size/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=475569)](https://github.com/KHWLGH/Raptim)
[![Top language](https://img.shields.io/github/languages/top/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=CE422B)](https://github.com/KHWLGH/Raptim)

<p>
  <a href="https://github.com/KHWLGH/Raptim/issues">提交 Issue 或建议</a> ·
  <a href="https://github.com/KHWLGH/Raptim/releases">Releases</a> ·
  <a href="https://slint.dev/">Slint</a> ·
  <a href="https://www.rust-lang.org/">Rust</a> ·
  <a href="#">返回顶部 ↑</a>
</p>

</div>
