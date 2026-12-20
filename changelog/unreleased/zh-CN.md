# Unreleased

## 变更

- 桌面端 UI 前端由 Slint 1.18.0（`ui/app.slint` / `ui/chrome.slint`）完整迁移至随仓 vendored 的 **CPUI 0.4.0**（`vendor/cpui`，`Apache-2.0`，CPU 软件渲染、`winit` 0.30、`softbuffer`、`AccessKit` 与自定义 Fluent 浅/深色主题），包含 4 项面向 Windows 的集成补丁（可选关闭原生拖放/窗口框钩子、单窗口阻尼缩放 `window_zoom`、`SW_SHOWNOACTIVATE` 无焦点显示与可靠隐藏、`AppControl::window_handle`）及 `&mut dyn` 去单态化瘦身；完整保留 v0.2.3 全部功能、贴边交互与 SQLite v2 / 旧 JSON v2（`user_version = 2` / `format_version = 2`）数据兼容。
- 图像编解码与内置系统图标管线全面去重：移除 `image` / `png` / `zune-jpeg` / `fdeflate` / `flate2`，改由 Windows 原生 **WIC**（`Win32_Graphics_Imaging`）完成 PNG/JPEG/ICO 解码与 PNG 编码并配合纯 Rust 预乘 Alpha 重采样器（`Lanczos3` / `CatmullRom`）；42 项 Lucide 系统动作 SVG 在编译期由 `crates/raptim-icons-vec` 降为静态矢量路径表（约 22.1 KiB `.rodata`，零 `resvg`）并经 `cpui-render` 光栅化。
- 支持通过 `RAPTIM_SCALE_FACTOR` 环境变量覆盖缩放系数（保留 `SLINT_SCALE_FACTOR` 回退以兼容旧环境）；「设置 → 数据与关于」改由 Rust 与 CPUI 0.4.0 归属卡片取代 `AboutSlint`；离屏预览工具 `examples/ui_preview` 同步迁移至 `raptim_cpui::offscreen` 与 WIC PNG 编码（仍支持全部 29 个双语场景）。
- 构建支持 GNU ABI（`x86_64-pc-windows-gnu`）与 Zig 工具链：`build.rs` 在 GNU 目标下用 `zig rc`（缺失时回退 MinGW `windres`）编译带 `RT_MANIFEST` 的资源并随链接嵌入图标与 manifest；`.cargo/config.toml` 的 SQLite 裁剪集改为按目标限定的 `CFLAGS_x86_64_pc_windows_msvc`（cl 语法）与 `CFLAGS_x86_64_pc_windows_gnu`（GCC/Clang 语法），裁剪内容不变，MSVC 构建路径保持原样。

## 性能与维护

- 仓库拆分为多 crate Cargo 工作区：薄根入口 `raptim` + 零 UI 依赖核心 `crates/raptim-core` + 编译期矢量图标 `crates/raptim-icons-vec` + 前端 `crates/raptim-cpui` + `vendor/cpui`，并新增 `tests/compat_v023.rs` 与夹具锁定 v0.2.3 磁盘与序列化契约；`scripts/verify.ps1` 工作区无头门禁扩展至 **261 项测试全部通过**、0 Clippy 告警。
- 发布体积与依赖显著收紧（`x86_64-pc-windows-gnu` / Zig CC 无头门禁实测）：`raptim.exe` 降至 **5,458,432 B（5.21 MiB）**（`.text` 3.81 MiB、`.rdata` 1.20 MiB、`.rsrc` 66.5 KiB；较 GNU Slint 基线 13.37 MiB ↓ **61.1%**，较 0.2.3 MSVC Slint 发布版 12.77 MiB ↓ **59.3%**），7z（`-mx=9`）降至 **1,957,236 B（1.87 MiB，↓ 60.4%）**，`Cargo.lock` 由 **562** 个包降至 **328** 个包（-234 包 / ↓ **41.6%**，零 `slint` / `parley` / `resvg` / `image`）。真实桌面运行期内存、浏览器 OLE 拖放、混合 DPI 热插拔、讲述人/高对比度与全屏游戏勿扰待人工真机验收。
- 更新 `scripts/perf-baseline.ps1`、`THIRD_PARTY_NOTICES.md`、`AGENTS.md` 与中英文专题文档以匹配 4-crate CPUI 工作区。
- 新增 `scripts/perf-baseline.ps1` 性能基线采集脚本：在独立目标目录中测量冷/增量构建耗时、多轮 `perf_bench` 热路径、产物体积，以及基于夹具库的静默/可见启动耗时、内存、句柄与空闲 CPU，并可输出 JSON 供重构前后对比。
- 新增重构基线记录 `docs/refactor-baseline.md`（及英文版与原始数据 `docs/refactor-baseline.json`）。
- 简化原生菜单保护判定闭包，消除 Rust 1.100 Clippy `needless_bool` 告警（行为不变）。
