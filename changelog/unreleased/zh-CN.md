# Unreleased

## 变更

- 桌面端 UI 前端由 Slint 1.18.0（`ui/app.slint` / `ui/chrome.slint`）完整迁移至随仓 vendored 的 **CPUI 0.4.0** 与 **cpui-render 0.4.0**（`vendor/cpui`、`vendor/cpui-render`，`Apache-2.0`，保留上游 `LICENSE` / `NOTICE`，CPU 软件渲染、`winit` 0.30、`softbuffer`、`AccessKit` 与自定义 Fluent 浅/深色主题），包含面向 Windows 的原生集成补丁（可选关闭原生拖放/窗口框钩子、单窗口阻尼缩放 `window_zoom`、`SW_SHOWNOACTIVATE` 无焦点显示与可靠隐藏、`AppControl::window_handle`、`AppControl::wake_at` 原生定时唤醒、`FontSpec::PathIndex` 集合索引直读）及 `&mut dyn` 去单态化瘦身；完整保留 v0.2.3 全部功能、贴边交互与 SQLite v2 / 旧 JSON v2（`user_version = 2` / `format_version = 2`）数据兼容。
- 图像编解码、拼音索引、URL 解析与图标管线全面去重瘦身：移除 `image` / `png` / `zune-jpeg` / `fdeflate` / `flate2` / `url` / `idna` / `pinyin` / `cpui-icons` / `icu_segmenter*` / `miniz_oxide` / `adler2`，改由 Windows 原生 **WIC**（`Win32_Graphics_Imaging`）与纯 Rust 预乘 Alpha 重采样器处理图像、内嵌约 56 KiB 静态无声调拼音查表（源自 `mozillazg/pinyin-data` v0.13.0，MIT）与零外部依赖 URL 规范化器；42 项 Lucide 系统动作 SVG 在编译期由 `crates/raptim-icons-vec` 降为静态矢量路径表（约 22.1 KiB `.rodata`，零 `resvg`）并经 `cpui-render` 光栅化。
- 支持通过 `RAPTIM_SCALE_FACTOR` 环境变量覆盖缩放系数（保留 `SLINT_SCALE_FACTOR` 回退以兼容旧环境）；「设置 → 数据与关于」改由 Rust 与 CPUI 0.4.0 归属卡片取代 `AboutSlint`；离屏预览工具 `examples/ui_preview` 同步迁移至 `raptim_cpui::offscreen` 与 WIC PNG 编码（仍支持全部 29 个双语场景）。
- 构建支持 GNU ABI（`x86_64-pc-windows-gnu`）与 Zig 工具链：`build.rs` 在 GNU 目标下用 `zig rc`（缺失时回退 MinGW `windres`）编译带 `RT_MANIFEST` 的资源并随链接嵌入图标与 manifest；`.cargo/config.toml` 的 SQLite 裁剪集改为按目标限定的 `CFLAGS_x86_64_pc_windows_msvc`（cl 语法）与 `CFLAGS_x86_64_pc_windows_gnu`（GCC/Clang 语法），裁剪内容不变，MSVC 构建路径保持原样。

## 修复

- 完善 CPUI 主窗口、编辑窗口、设置窗口与工具浮层的交互细节与边界处理：贯通编辑窗口原生 Win32 OLE 图标与 PE 图标容器拖入管线、修复「发现已安装软件」目标分类回退与保留、补齐 `App::close_requested` 的文件对话框/未保存变更保护与状态清理、修复多模态键盘焦点与 Toast 计时细节，并修正核心平台层的并发竞态。
- 修复设置窗口与编辑窗口首次点击无法显示（需二次点击才弹出）的问题：在 `CpuiApp` 中追踪 `settings_open_pending` / `editor_open_pending` 待创建状态，避免 `on_update` 末尾 `ensure_child_windows_decorated` 在 `Runner::apply` 创建隐藏 HWND 前清空 `*_state.open`，在 `mark_flushed` 后主动唤醒下一轮完成装饰、居中、置顶与聚焦显示，同时防止 `PostShowSync` 将焦点抢回主窗口，并对建窗失败做防空转复位。
- 修复「设置 → 数据与关于」页脚技术归属图标：在 `crates/raptim-icons-vec` 中以 `cpui-render` 离线光栅化 Rust 官方标志（`ui/icons/rust.svg`，CC BY 4.0，含 32 齿轮齿、5 内扣与 5 个抗锯齿透明镂空孔）与 CPUI 官方等轴 3D「C」标志（浅/深色独立配色），替代占位通用图标并同步更新 `THIRD_PARTY_NOTICES.md` 与窗内第三方声明。
- 修复 Windows 壳层与生命周期边界问题：修正 `PostShowSync` 首显后的焦点/拖放/状态同步顺序与隐藏窗口聚焦保护、修正混合 DPI 贴边折叠时的 `WM_DPICHANGED` 锚定显示器校验与重定位抑制、确保退出及关闭窗口前先注销主窗口与编辑窗口 OLE 拖放目标（并加装 `WM_DESTROY` 兜底 `RevokeDragDrop`）、补齐 `WM_ENDSESSION` 同步落盘与确认及 `file_dialog_open` 异常复位保护。
- 修复三项高频桌面交互体验问题：将悬停提示等待时间由 100 ms 提高至 600 ms 并取消 0 ms 连续弹出的预热旁路，在指针位于滚动条区域、拖拽滚动条或滚动静默期（300 ms）内抑制悬停提示；为 `cpui::Response` 暴露 `focus_visible()` 并将设置页标签、步进/重置与工具按钮视觉焦点框迁离 `focused()`，点击标签页不再残留蓝色焦点框而键盘 `Tab` 仍显示单层焦点环；将窗口左右缩放热区收紧至 `5 DIP`、升级 CPUI 滚动条为 `14 DIP` 全轨交互热区（`BAR_MIN = 32 DIP`，轨道点击直跳并支持连续拖拽）并为各主滚动区域留出距右边缘的独立滚动条槽位，消除滚动条与悬停提示及窗口缩放边框的冲突。

## 性能与维护

- 仓库拆分为多 crate Cargo 工作区：薄根入口 `raptim` + 零 UI 依赖核心 `crates/raptim-core` + 编译期矢量图标 `crates/raptim-icons-vec` + 前端 `crates/raptim-cpui` + `vendor/cpui` + `vendor/cpui-render`，并新增 `tests/compat_v023.rs` 与夹具锁定 v0.2.3 磁盘与序列化契约。
- 启动、内存与热路径系统性优化：直连 `%SystemRoot%\Fonts` 与 `msyh.ttc` 集合索引、`weight::sibling` 常见 Windows 字体粗细直达快速路径、延迟等宽斜体发现（启动零 `C:\Windows\Fonts` 目录扫描）、`--silent` 按需延迟创建 `WINDOW_MAIN`、基于 `AppControl::wake_at` 的零线程调度器、按需延迟初始化的 `FrameClock` / `DirectManipulation` 触控板 / 系统外观监听、通过 `WS_EX_TOOLWINDOW` 避免 `winit` 建窗期同步 `CLSID_TaskbarList` COM IPC、可见启动首帧后再初始化托盘/钩子与 OLE 拖放、应用唤醒改走 `app_frame` 路径避免无脏区重绘从而让 `softbuffer` 按期释放空闲 DIB 缓冲，以及 `raptim-core` 图标视口解码、元数据读取与列表投影热路径加速。
- 发布体积、依赖与本地实测表现显著提升（`x86_64-pc-windows-gnu` / Zig CC）：`raptim.exe` 降至 **4,925,952 B（4.70 MiB）**（较 0.2.3 MSVC Slint 发布版 12.77 MiB ↓ **63.2%**），`Cargo.lock` 由 **562** 个包降至 **300** 个包（Windows x64 第三方依赖降至 **90** 个）；本地夹具探针实测 `--silent` 约 **3.0 MiB** 私有内存 / 8 线程 / 0 ms 空闲 CPU，可见启动稳定后约 **6.6 MiB** 私有内存 / 13 GDI / ~39 ms `input_idle_ms`（较 Slint 基线 11.4 MiB / 50 ms 明显更低）。真实浏览器 OLE 拖放、混合 DPI 热插拔、讲述人/高对比度与全屏游戏勿扰仍待人工真机验收。
- 更新 `scripts/perf-baseline.ps1`、`THIRD_PARTY_NOTICES.md`、`AGENTS.md` 与中英文专题文档，新增重构基线记录 `docs/refactor-baseline.md`（及英文版与原始数据 `docs/refactor-baseline.json`）。
- 简化原生菜单保护判定闭包，消除 Rust 1.100 Clippy `needless_bool` 告警（行为不变）。
