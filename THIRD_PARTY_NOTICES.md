# 第三方组件说明

本项目自有贡献自 **0.3.0** 起采用 **Apache License 2.0（`Apache-2.0`）** 发布（`v0.2.3` 及更早历史版本仍保留为 `GPL-3.0-only`），`Copyright (C) 2026 KHWLGH`，完整许可正文见 [LICENSE](LICENSE)。本文件记录 Raptim 所使用的第三方依赖、许可兼容情况、CPUI / Winc 上游归属声明以及内置图形资源的版权信息。

## 直接依赖与核心传递依赖清单

以下版本与许可证信息基于当前锁定配置 `Cargo.lock`（全锁共 **299** 个包，经离线 `cargo metadata --locked --offline --filter-platform x86_64-pc-windows-gnu` 与 `x86_64-pc-windows-msvc` 核对，Windows x64 目标实际解析 **93** 个包，含 4 个工作区 crate 与 **89** 个第三方依赖；`slint`、`i-slint-*`、`parley`、`resvg`、`usvg`、`roxmltree`、`image`、`png`、`zune-jpeg`、`fdeflate`、`flate2`、`cpui-icons`、`pinyin`、`url`、`idna`、`icu_segmenter*`、`unicode-properties`、`miniz_oxide`、`adler2` 均已移除）：

### 直接与随仓 vendored 依赖

| 组件 | 锁定版本 | 上游许可证 | 用途说明 |
| --- | --- | --- | --- |
| `cpui` / `cpui-render` | `0.4.0` | `Apache-2.0` | 纯 CPU 软件渲染即时模式界面框架（`vendor/cpui` 与 `vendor/cpui-render` 随仓 vendored，保留上游 `LICENSE` / `NOTICE`，内置精简 UI 图标路径子集、Windows 兼容与零扫描字体/按需缓冲释放优化及 `&mut dyn` 去单态化瘦身）；「设置 → 数据与关于」展示技术归属 |
| `rusqlite`（含 `libsqlite3-sys`） | `0.37.0`（`0.35.0`） | `MIT` | 本地数据持久化与 SQLite 在线备份（`backup`）；`bundled` 特性内嵌 SQLite 源码（上游公共领域声明） |
| `windows` / `windows-core` | `0.62.2` | `MIT OR Apache-2.0` | Win32 窗口、Shell、DWM、WIC 图像编解码（PNG / JPEG / ICO）、WinHTTP、OLE 拖放、系统托盘、原生对话框、剪贴板、无障碍与热键接口 |
| `base64` | `0.23.1` | `MIT OR Apache-2.0` | 旧 JSON v2 图标兼容 |
| `serde` / `serde_json` | `1.0.229` / `1.0.151` | `MIT OR Apache-2.0` | 设置、本机状态与旧 JSON v2 数据序列化 |
| `thiserror` | `2.0.20` | `MIT OR Apache-2.0` | 统一错误类型派生 |
| `tempfile` | `3.27.0` | `MIT OR Apache-2.0` | 仅 `dev-dependencies`，用于单元测试隔离临时目录，不进入发行二进制 |

### 核心运行期传递依赖（CPUI 渲染与窗口栈）

| 组件 | 锁定版本 | 上游许可证 | 用途说明 |
| --- | --- | --- | --- |
| `winit` | `0.30.13` | `Apache-2.0` | 窗口创建与事件循环后端（`cpui` 传递依赖） |
| `softbuffer` | `0.4.8` | `MIT OR Apache-2.0` | CPU 软件帧缓冲呈现表面（`cpui-render` 传递依赖） |
| `accesskit` / `accesskit_winit` / `accesskit_windows` | `0.25.2` / `0.34.3` / `0.35.3` | `MIT OR Apache-2.0` / `Apache-2.0` | Windows UI Automation 无障碍树桥接（`cpui` 传递依赖） |
| `harfrust` | `0.16.2` | `MIT` | OpenType 文本塑形引擎（`cpui-render` 传递依赖） |
| `skrifa` / `read-fonts` | `0.50.0` / `0.47.0` | `MIT OR Apache-2.0` | 字体表解析与字形轮廓提取（`cpui-render` 传递依赖） |
| `zeno` | `0.3.3` | `Apache-2.0 OR MIT` | CPU 2D 矢量路径抗锯齿光栅化（`cpui-render` 传递依赖） |
| `raw-window-handle` | `0.6.2` | `MIT OR Apache-2.0 OR Zlib` | 跨层读取 Win32 原生 `HWND` 句柄（经 `cpui` 重导出） |

经离线 `cargo metadata --locked --offline --filter-platform x86_64-pc-windows-gnu` 与 `x86_64-pc-windows-msvc` 逐包核对，Windows x64 构建图中的全部 89 个第三方依赖均采用与 `Apache-2.0` 兼容的宽松开源许可（`MIT`、`Apache-2.0`、`Unicode-3.0`、`Zlib`、`Unlicense` 及其多选或组合表达）。公开分发二进制产物时，应按 Apache-2.0 第 4(a) 与 4(d) 条随附 [LICENSE](LICENSE) 与本文件（含下方 CPUI / Winc `NOTICE` 与内嵌数据许可声明）；分发源码时应保留 `vendor/cpui/` 与 `vendor/cpui-render/` 各自的 `LICENSE` 与 `NOTICE`。

## CPUI 与 Winc 上游 NOTICE 声明（Apache-2.0）

本项目在 `vendor/cpui/` 与 `vendor/cpui-render/` 中随仓包含并修改了 **CPUI 0.4.0** 与 **cpui-render 0.4.0**（均采用 Apache License 2.0，完整许可文本见 [vendor/cpui/LICENSE](vendor/cpui/LICENSE) 与 [vendor/cpui-render/LICENSE](vendor/cpui-render/LICENSE)），在原版基础上裁剪了未使用的可选特性与依赖（`i18n`、`cpui-icons` 全量表、ICU 分词、PNG 解码器、`unicode-properties` 等），并增加了面向 Windows 的原生钩子/拖放开关、单窗口阻尼缩放、无焦点显示、事件循环 `wake_at` 定时唤醒、按需初始化的 `DirectManipulation` 触控板支持、`enable_passive_ime` 被动 IME 锚点、`clear_text` 单帧文本消费、`focus_visible()` 焦点环区分、`14 DIP` 全轨滚动条、零稳态分配动效原语（`animate_length_with` / `snap_length` / `animate_enter`）、`topmost_widget_at` 命中查询、`FontSpec::PathIndex` 集合索引直读、常见 Windows 字体粗细直达快速路径、延迟等宽斜体查找、显式 x86_64 SSE2 跨度混合、无 `FontSystem` 轻量矢量离屏光栅器（`VectorRasterizer`）、`App::update_needs_redraw` / `AppControl::set_window_occluded` / `Renderer::purge_idle_caches` 隐藏态缓存与 DIB 缓冲释放、滚动画布像素搬移与裁剪子树脏区剪枝、内置精简 Unicode 18.0.0 区间查表以及 `&mut dyn` / `Container` 去单态化与栈帧瘦身优化。依据 Apache-2.0 第 4(d) 条，完整保留上游 [vendor/cpui/NOTICE](vendor/cpui/NOTICE) 与 [vendor/cpui-render/NOTICE](vendor/cpui-render/NOTICE) 内容如下：

```text
CPUI
Copyright 2026 Chenyme (https://github.com/chenyme) and DEEIX AI (https://deeix.com)

This product is licensed under the Apache License, Version 2.0.
See the LICENSE file for the full license text.

The rendering layer (crates/cpui-render) is derived from
Winc (https://github.com/DEEIX-AI/Winc), Copyright 2026 Chenyme and DEEIX AI,
licensed under the Apache License, Version 2.0.

The license does not grant permission to use the CPUI name or logo; see
https://github.com/DEEIX-AI/cpui/blob/main/TRADEMARKS.md.
```

## 内嵌 Unicode 字符属性区间表（Unicode Character Database 18.0.0，`Unicode-3.0`）

`vendor/cpui-render/src/text/unicode.rs`（`Mn | Me | Mc | Cf` 附着标记区间）与 `vendor/cpui-render/src/text/emoji.rs`（`Emoji`、`Emoji_Presentation`、`Emoji_Modifier_Base` 区间）内嵌的约 2.4 KiB 静态压缩区间查表（替代原 `unicode-properties` crate）源自 Unicode Character Database 18.0.0，遵循 **Unicode License v3（`Unicode-3.0`）**（`https://www.unicode.org/license.txt`）。

## 内嵌拼音数据表（`mozillazg/pinyin-data` v0.13.0，MIT）

`crates/raptim-core/src/pinyin_plain.bin` 与 `crates/raptim-core/src/pinyin_table.rs` 内嵌的约 56 KiB 静态无声调拼音与首字母查表（替代原 `pinyin` crate）源自 [mozillazg/pinyin-data](https://github.com/mozillazg/pinyin-data) v0.13.0，保留全部 41,497 个 Unicode 字符的首读音无声调映射，采用 **MIT License**：

```text
The MIT License (MIT)

Copyright (c) 2016 mozillazg

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, and/or sell copies of the Software, and to permit persons
to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## 图形资产与本机提取图标

- `ui/icons/system/`：42 项系统功能图标改编自 [Lucide 0.468.0](https://www.npmjs.com/package/lucide-static/v/0.468.0)，调整了画布、描边和背景色；由 `crates/raptim-icons-vec` 在编译期解析为静态矢量路径表（不依赖 `resvg`）并由 `cpui-render` 光栅化。许可全文如下。 / System Action icons are adapted from Lucide 0.468.0 with adjusted canvas, strokes and backgrounds, lowered at build time into static vector paths by `crates/raptim-icons-vec`.
- `ui/icons/rust.svg` 与 `crates/raptim-icons-vec` Rust 官方标志渲染：Rust 项目官方标志，来源 `https://github.com/rust-lang/rust-artwork/blob/main/logo/rust-logo.svg`，采用 **CC BY 4.0**（`https://creativecommons.org/licenses/by/4.0/`），原文件未修改并保留于源码仓库，并在「设置 → 数据与关于」中作为 Rust 技术归属标志展示。Rust 名称与标志属于 Rust Foundation。
- CPUI 官方标志（`crates/raptim-icons-vec`）：源自 `DEEIX-AI/cpui` 仓库 `docs/images/logo.svg` 与 `docs/images/logo-dark.svg`，在「设置 → 数据与关于」中仅作指称性「Built with CPUI」技术归属展示，不代表官方背书；CPUI 名称与标志受上游 `TRADEMARKS.md`（`https://github.com/DEEIX-AI/cpui/blob/main/TRADEMARKS.md`）保护，版权归 Chenyme 与 DEEIX AI 所有。
- 其余 `ui/icons/` 通用 SVG 与应用图标 `raptim.ico` / `raptim.svg` 均为本项目自建资产；托盘与可执行文件资源使用 `raptim.ico`，界面徽标由 `crates/raptim-cpui/build.rs` 在编译期提取 `raptim.ico` 中的 64×64 PNG 帧。界面运行期使用本机系统字体（`Segoe UI` / `Microsoft YaHei UI`）。
- Windows Shell 图标、已安装应用图标及网页站点图标均于运行期从用户本机或用户指定网址提取，经 Windows 原生 WIC 编码后仅保存在用户本地 `raptim.db` 中，不会随本项目源码或安装包分发。

### Lucide 0.468.0

```text
ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT). All other copyright (c) for Lucide are held by Lucide Contributors 2022.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```
