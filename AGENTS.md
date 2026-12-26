# AGENTS.md

本文件为在 Raptim 仓库工作的编码助手提供项目约定与硬性约束，适用于整个仓库；用户的明确指令优先。

## 项目概览与文档入口

Raptim 是面向 Windows 的本地快速启动器，基于 **Rust（Edition 2024 · MSRV 1.92+）**、随仓 vendored 的 **CPUI 0.4.0（Apache-2.0 · CPU 软件渲染 · winit 0.30 · softbuffer · AccessKit · 自定义 Fluent 浅/深色主题）**、内置 **SQLite（WAL 模式）**、Windows 原生 **WIC** 图像编解码与编译期矢量路径表（`raptim-icons-vec`，零 `resvg`）构建。

开始修改前，请先阅读对应模块的现有实现，并按任务查阅专题文档：

- [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)：环境要求、构建配置、验证门禁、测试边界与版本/更新日志维护流程。
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)：多 crate 工作区架构、事件模型、SQLite 存储、在线备份与旧 JSON 恢复契约、策略状态机、CPUI 窗口桥接与渲染管线。
- [docs/PERFORMANCE.md](docs/PERFORMANCE.md)：发布体积与依赖实测数据、存储与图标基线、缓存策略、贴边改框边界与已否决的优化方向。
- [docs/USAGE.md](docs/USAGE.md)：启动参数、功能交互、快捷键、全部设置项及故障排查规则。
- [CHANGELOG.md](CHANGELOG.md) 与 [changelog/unreleased/zh-CN.md](changelog/unreleased/zh-CN.md)：版本索引与日常未发布改动草稿。

| 路径 | 职责 |
| --- | --- |
| `src/main.rs` · `src/lib.rs` | 根包薄入口（`raptim_cpui::run()`）与重导出库入口（`pub use raptim_core::*; pub use raptim_cpui;`） |
| `crates/raptim-core/` | 零 UI 依赖的核心业务与 Windows 原生平台层（23 个模块：模型、SQLite 存储、去重、搜索、`pinyin_table`、`url_norm`、`data_import`、WIC/重采样图标、策略、`summon`、停靠、窗口缩放几何、菜单树、诊断脱敏、纯 Rust `zip_read` 与 `platform/` 全部 Win32 实现含 `updater.rs`） |
| `crates/raptim-icons-vec/` | 编译期纯 `std` 将 42 项 `ui/icons/system/*.svg` 转为静态定点矢量命令流（约 6.15 KiB `.rodata`，零 `resvg`）并经无字体 `cpui-render` `VectorRasterizer` 光栅化 |
| `crates/raptim-cpui/` | CPUI 桌面前端与离屏渲染（`shell` Win32 桥接与 `0xD1A6` 子类、`dock_loop` 主状态机、`state`、`theme` Fluent 令牌、`icons` 位图缓存、`ui_helpers` 非泛型 UI 构件、`views/{main,editor,settings,tools}_view` 与 `offscreen` 模块） |
| `vendor/cpui/` · `vendor/cpui-render/` | 随仓 vendored 的 CPUI 0.4.0 与 `cpui-render 0.4.0`（Apache-2.0，保留各自 `LICENSE` 与 `NOTICE`），经根 `Cargo.toml` `[patch.crates-io]` 接管，包含 Windows 集成补丁、零扫描字体直连、空闲 DIB 释放与 `&mut dyn` 去单态化优化 |
| `ui/icons/` | 应用图标 `raptim.ico`、42 项 `ui/icons/system/*.svg` 矢量源及辅助图标资源 |
| `tests/compat_v023.rs` · `tests/fixtures/` | v0.2.3 磁盘格式（SQLite v2 / 旧 JSON v2 / 严格 `deny_unknown_fields` / 路径与单实例契约）向后兼容回归测试套件 |
| `scripts/verify.ps1` · `scripts/preview.ps1` · `scripts/perf-baseline.ps1` · `examples/{ui_preview,perf_bench}` | 无头工作区门禁脚本（`fmt` + `clippy` + `test` + `release build`）、离屏双语界面预览生成器与性能基线采集脚本 |
| `.cargo/config.toml` · `build.rs` | SQLite 编译裁剪 `CFLAGS`、manifest/图标嵌入与编译期 `RAPTIM_RUST_VERSION` 注入 |
| `docs/` · `docs/en/` · `changelog/` | 中英文专题文档、界面预览截图、版本索引与分版本双语更新日志 |
| `LICENSE` · `THIRD_PARTY_NOTICES.md` | Apache-2.0 许可证原文与第三方依赖、CPUI/Winc `NOTICE` 及图标资产归属清单 |

## 环境与验证命令

在仓库根目录执行 PowerShell 命令；工程依赖 Rust 1.92+ 与以下任一 C 工具链：GNU ABI（`x86_64-pc-windows-gnu`，Zig 0.17+ 的 `zig cc` / `zig rc`）或 MSVC ABI（`x86_64-pc-windows-msvc`，MSVC Build Tools 与 Windows SDK，含 `rc.exe`），使用 `--locked` 尊重 `Cargo.lock`：

```powershell
# 运行无头完整工作区验证（默认 debug 测试 + release 构建）
powershell -File scripts/verify.ps1

# release profile 门禁
powershell -File scripts/verify.ps1 -Release

# 若实时防护拦截构建脚本（os error 32），使用排除目录与单并发
powershell -File scripts/verify.ps1 -TargetDir C:\Temp\raptim-target -Jobs 1
```

## 实现约定与硬性不变量

1. **Vendored CPUI 0.4.0、去单态化与 `raptim-core` 零 UI 边界**：
   - `vendor/cpui` 与 `vendor/cpui-render` 通过根 `Cargo.toml` 的 `[patch.crates-io]` 锁定并接管 `cpui = "0.4.0"` 与 `cpui-render = "0.4.0"`，承载面向 Windows 的补丁（可关闭内置 `native_drop_target` / `native_frame_hooks` 以让 Raptim 独占 `RegisterDragDrop` 与 `frame_proc`/`shell_proc`、单窗口 `window_zoom` 阻尼覆盖、`show_unfocused` 无焦点 `SW_SHOWNOACTIVATE` 显示与可靠隐藏、`AppControl::window_handle` 原始句柄查询、`AppControl::wake_at` 事件循环定时唤醒、`enable_passive_ime` 被动 IME 锚点与 `clear_text`、零分配动效原语 `animate_length_with` / `snap_length` / `animate_enter`、`topmost_widget_at` 命中查询、`FontSpec::PathIndex` 集合索引直读与空闲 DIB 释放）以及 `&mut dyn` 去单态化瘦身（保持 0 稳态帧分配），并剔除了未使用的 `i18n`、`cpui-icons`、`icu_segmenter*` 与 `png` 等依赖。未经实测验证不要直接升级或替换回上游未打补丁版本，且须完整保留 `vendor/cpui/` 与 `vendor/cpui-render/` 各自的 `LICENSE` 与 `NOTICE`。
   - `crates/raptim-core` 保持严格零 UI 框架依赖（禁止引入 `cpui`、`winit`、`softbuffer`、`image`、`resvg` 等前端或重型图像库，同时已移除 `pinyin`、`url`、`idna`、`miniz_oxide`）；图像编解码统一经 Windows 原生 WIC（`crates/raptim-core/src/icons/wic.rs`）与纯 Rust SSE2 预乘 Alpha 重采样器（`resample.rs`）实现，系统动作图标与关于页官方徽标经 `crates/raptim-icons-vec` 在编译期/离线光栅化生成。
   - `crates/raptim-cpui/src/shell.rs` 支持通过 `RAPTIM_SCALE_FACTOR`（优先）或向后兼容的 `SLINT_SCALE_FACTOR` 环境变量覆盖缩放系数；新增视图公共结构优先复用 `crates/raptim-cpui/src/ui_helpers.rs` 的非泛型构建块以避免 `.text` 单态化膨胀。
2. **构建配置保护**：不要删除或修改 `.cargo/config.toml` 中的 SQLite 裁剪集（关闭了 FTS/RTree/JSON1 等未使用模块），它们按目标写在 `CFLAGS_x86_64_pc_windows_msvc`（cl 语法）与 `CFLAGS_x86_64_pc_windows_gnu`（GCC/Clang 语法）中，两者必须保持同一裁剪集，且不要合并回无后缀 `CFLAGS`（cc-rs 会把它与目标变量叠加）；`scripts/verify.ps1`、`scripts/preview.ps1` 与 `scripts/perf-baseline.ps1` 必须保持纯 ASCII，确保 Windows PowerShell 5.1 读取时不乱码。
3. **存储与去重统一口径（`dup_key`）**：
   - 数据库与旧 JSON 备份格式当前固定校验内部 schema 标记（`user_version = 2` / `format_version = 2`）；所有改写目标的写入路径（含 `update_targets_checked`、编辑保存、拖入、批量移动/复制与恢复预检）必须共用 `storage_key` / `slots_of` / `first_clash` 判定。
   - 保持 `entries_collection(collection_id, dup_key)` 为**普通索引而非 `UNIQUE`**，以确保批处理事务中间态与已有重复行的数据库仍可正常打开；不要暗中迁移、覆盖或静默修复不兼容数据库。
4. **Windows Shell 与窗口边界**：
   - 禁止对 `SHBindToParent` 返回的 `ppidlLast`（内部子 PIDL）调用 `CoTaskMemFree`；父级 `Pidl` 必须持续存活至 `GetUIObjectOf` 完成。
   - 贴边与置顶操作禁止经由 `winit::set_window_level`（或 CPUI 窗口置顶标志）改写窗口层级（会抹除 `WS_EX_TOOLWINDOW`），必须经 `raptim_core::platform::topmost` 与直接 Win32 HWND API 执行，且所有改框写入须先检查当前 HWND 状态。
5. **策略与网络边界**：
   - 一切显示或唤出入口必须经过 `DisplayPolicy::allows(source, ticket)` 闸门；不要绕过保护状态或伪造确认。
   - 保持本地离线优先：启动图标回填禁止联网抓取 `Target::Url` 图标；外部日志（`error-log.txt` / `protection-log.csv`）必须经 `diagnostics::redact` 对用户目录与数据目录脱敏。
6. **开源许可与依赖合规**：
   - 项目自有代码与整体分发采用 `Apache-2.0`（`v0.2.3` 及更早历史版本仍为 `GPL-3.0-only`）；随仓 vendored 的 `CPUI 0.4.0`（`cpui` / `cpui-render`）同样采用 `Apache-2.0`，必须保留 `vendor/cpui/` 与 `vendor/cpui-render/` 的 `LICENSE`、`NOTICE` 及 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 中的归属声明，并在关于页展示 Rust 与 CPUI 技术归属。
   - 新增或升级依赖时必须离线核查其与 `Apache-2.0` 的兼容性并同步更新 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 测试与回归边界

- 保持单元测试与兼容性集成测试聚焦于核心纯逻辑与关键不变量（数据存储、v0.2.3 磁盘兼容、去重、搜索、路径转换、WIC 图像与矢量图标表、纯 Rust ZIP/SHA-256 与原地更新暂存/回滚/清理、停靠几何、保护策略、菜单树路由、日志脱敏/截断、手势/输入规则与离屏预览渲染）。
- 不新增绑定具体 UI 坐标、像素色值、截图或界面文案的脆弱回归测试，不在文档整理或常规改动中编造未运行的验证结论。
- 涉及真实桌面运行期内存/启动实测、真实浏览器 OLE 拖放、混合 DPI 热插拔、讲述人/高对比度及全屏游戏的表现，交付时需明确区分哪些仅通过了本地逻辑单测、哪些尚需人工真机验收。

## 文档与更新日志维护

- 仓库文档与更新日志以简体中文与英文双语同步维护；开发期间同步追加维护 `changelog/unreleased/zh-CN.md` 与 `changelog/unreleased/en-US.md`（按 `新增` / `Added`、`变更` / `Changed`、`修复` / `Fixed`、`性能与维护` / `Performance & Maintenance` 分组）。
- 行为、设置项、快捷键、存储契约或构建流程发生变化时，同步更新 `docs/` 与 `docs/en/` 对应文档及 `README.md` / `README.en.md`；修改版本号需同步 `Cargo.toml`、`Cargo.lock`、`raptim.manifest` 与 `docs/USAGE.md`（关于页已自动读取 `CARGO_PKG_VERSION`）。
- 普通功能改动或文档整理**不自动升版、不归档历史日志、不自动提交或打 Git Tag**，仅在用户明确要求发布时执行发版归档流程。
