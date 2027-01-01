← 返回 [README](../README.md) · **简体中文** | [English](en/ARCHITECTURE.md)

# 技术架构

本文说明 Raptim 的多 crate 工作区架构、并发与事件模型、SQLite 存储设计、Windows 平台集成、CPUI 渲染与窗口桥接以及安全与兼容边界。操作说明见 [使用指南](USAGE.md)，构建与验证见 [开发与构建](DEVELOPMENT.md)。

- [仓库布局与模块职责](#仓库布局与模块职责)
- [线程与事件模型](#线程与事件模型)
- [核心启动与唤出时序](#核心启动与唤出时序)
- [数据存储与兼容边界](#数据存储与兼容边界)
- [菜单树与命令路由](#菜单树与命令路由)
- [显示策略与保护状态机](#显示策略与保护状态机)
- [窗口管理与 CPUI 渲染桥接](#窗口管理与-cpui-渲染桥接)
- [单元测试与兼容测试分布](#单元测试与兼容测试分布)
- [安全与网络边界](#安全与网络边界)

## 仓库布局与模块职责

Raptim 为多 crate Cargo 工作区（含随仓 `vendor/cpui` 与 `vendor/cpui-render`）：核心纯逻辑与 Windows 平台/存储层隔离在零 UI 依赖的 `crates/raptim-core`，42 项系统功能矢量图标在 `crates/raptim-icons-vec` 中于编译期转为静态路径表（并离线光栅化关于页 Rust/CPUI 官方标志），桌面前端与离屏预览桥接位于 `crates/raptim-cpui`，根包 `raptim` 作为薄二进制与库重导出入口统一承接构建、测试与示例。

```mermaid
---
config:
  htmlLabels: false
  flowchart:
    wrappingWidth: 240
---
flowchart TB
  ROOT["根包 raptim<br/>src/main.rs -> raptim_cpui::run()<br/>src/lib.rs 重导出 core + cpui"]
  subgraph CPUI_LAYER["桌面前端 · crates/raptim-cpui"]
    SHELL["shell.rs · dock_loop/{child_windows,window_ops,library_ops} · state.rs<br/>Win32 桥接 / 0xD1A6 子类 / 主状态机与 ChildWindowSlot"]
    VIEWS["theme.rs · icons.rs · ui_helpers.rs<br/>views/{main,editor,settings,tools}_view<br/>offscreen 无头渲染"]
    SHELL <--> VIEWS
  end
  VENDOR["vendor/cpui · vendor/cpui-render<br/>CPUI 0.4.0 (Apache-2.0) · CPU 软件渲染<br/>Windows 补丁 · 零扫描字体 · &mut dyn 去单态化"]
  VEC["crates/raptim-icons-vec<br/>42 项 Lucide SVG -> 定点命令流 (6.15 KiB)<br/>+ 关于页 Rust / CPUI 官方标志"]
  subgraph CORE_LAYER["零 UI 核心库 · crates/raptim-core"]
    CORE["model · storage · paths · search · pinyin_table<br/>url_norm · zip_read · icons/{wic,resample,system}<br/>i18n · menus · policy · summon · docking · gestures<br/>hotkey · importing · launch · session · commands<br/>diagnostics · windowing"]
    PLAT["platform/{windows_impl,clipboard,instance,executor,monitors,window_frame}<br/>autostart · dialogs · discovery · drop_target · edge_watcher<br/>fluent_menu · frame_clock · hotkey_worker · launch_monitor<br/>mouse_hook · protection · release_check · shell_actions<br/>tray · updater · web_icon"]
    CORE --> PLAT
  end
  DB[("raptim.db<br/>SQLite WAL<br/>error-log.txt<br/>protection-log.csv")]

  ROOT --> CPUI_LAYER
  CPUI_LAYER --> VENDOR
  CPUI_LAYER --> VEC
  CPUI_LAYER --> CORE_LAYER
  VEC --> CORE_LAYER
  CORE_LAYER --> DB
```

| 路径 | 职责 |
| --- | --- |
| `src/main.rs` · `src/lib.rs` | 根包薄入口（`raptim_cpui::run()`）与重导出入口（`pub use raptim_core::*; pub use raptim_cpui;`），供根目录示例（`ui_preview` / `perf_bench`）与集成测试（`tests/compat_v023.rs`）统一引用 |
| `crates/raptim-cpui/src/lib.rs` | 启动参数解析（`--data-dir` / `--portable` / `--silent` 及内部更新参数 `--self-check` / `--wait-pid` / `--cleanup-old` / `--updated-from`）、更新交接/残留清理（`finish_in_place_update_handoff` / `sweep_leftover_update_files`）、单实例接入、`CpuiApp` 装配、`cpui::run_in_background` 启动、退出后同卷换包重启（`apply_staged_update_and_relaunch` / `relaunch_current_exe`）与 `offscreen` 离屏渲染导出 |
| `crates/raptim-cpui/src/shell.rs` | Win32 HWND 桥接、CPUI 窗口选项构造（关闭内置拖放/窗口框钩子、单窗口 `window_zoom`）、`RAPTIM_SCALE_FACTOR`（回退 `SLINT_SCALE_FACTOR`）解析与轻量 `0xD1A6` 子类（`WM_GETMINMAXINFO` / `WM_SYSCOMMAND` 录制期 `SC_KEYMENU` 与 `Alt+Space` 固定键拦截 / `WM_DPICHANGED` 防邻屏污染 / `WM_MOVE` / `WM_SIZE` / `InvalidateRect`） |
| `crates/raptim-cpui/src/dock_loop.rs` · `dock_loop/{child_windows,window_ops,library_ops}.rs` | 主循环协调器与领域子模块：顶层事件/命令泵（`dock_loop.rs`）、统一子窗口生命周期与退出/更新交接（`child_windows.rs`）、主窗贴边弹簧动画/多屏 DPI/保护策略/呼出与 `save_window`（`window_ops.rs`），以及库快照装载、搜索、多尺寸 `(id, edge)` 图标刷新、项目启动、OLE 外部拖放与关联文件夹异步同步（`library_ops.rs`） |
| `crates/raptim-cpui/src/state.rs` | `CpuiApp` 业务状态、`EventSink`（`mpsc` + `cpui::Waker` + 具名后台线程 `spawn_bg`/`spawn_callback`）、统一文件对话框执行器 `run_file_dialog`、基于 `AppControl::wake_at` 的零线程 `Scheduler`、`ChildWindowSlot`（`settings_window` / `editor_window` 首次点击建窗与阻尼/全量缩放记忆）、强类型 `UiCommand`（含 `ViewChange` / `EntryAction` / `LinkedFolderOp`）与各视图状态结构 |
| `crates/raptim-cpui/src/theme.rs` · `ui_helpers.rs` · `icons.rs` | Fluent 浅/深色 `Theme` 与 `FluentPalette`（`hairline` / 同心圆角 / `Segoe UI` 与 `Microsoft YaHei UI` 字体栈）、非泛型 `&mut dyn FnMut` UI 构件与跨主窗/编辑窗共用的分类树选择器（避免 `.text` 单态化膨胀），以及 `IconStore`（包装 `raptim_core::icons::Cache` 并记忆化零复制 `cpui::Bitmap` 与 `raptim-icons-vec` 系统图标位图） |
| `crates/raptim-cpui/src/views/{main,editor,settings,tools}_view` | 主窗口（`chrome`/`grid`/`input`/`overlays` 子模块与互斥弹窗枚举 `MainModal`）、独立编辑窗口（`logic`/`modals` 子模块，含 EXE/DLL 图标库、AUMID 选择与未保存保护）、按需创建的设置窗口（`general`/`summon_window`/`dnd`/`data_about`/`logic` 子模块，`0.80` 阻尼缩放、录制热键、在线备份恢复、检查更新与直连一键原地更新进度卡、离线 `LICENSE`/`THIRD_PARTY_NOTICES.md` 与 Rust/CPUI 归属）与工具浮层（扫描导入、失效巡检、路径转换、纯文字外部启动器数据导入 `import_open`） |
| `crates/raptim-icons-vec/` | 编译期纯 `std` 解析 42 项 `ui/icons/system/*.svg` 生成定点命令流静态表（**6,301 B / 6.15 KiB** `.rodata`，零 `resvg`），并离线光栅化关于页 Rust 官方标志（`ui/icons/rust.svg`）与 CPUI 官方等轴 3D「C」标志，通过无字体轻量 `cpui-render` `VectorRasterizer` 输出非预乘 RGBA |
| `vendor/cpui/` · `vendor/cpui-render/` | 随仓 vendored 的 **CPUI 0.4.0** 与 **cpui-render 0.4.0**（Apache-2.0，保留各自 `LICENSE` 与 `NOTICE`），经根 `Cargo.toml` `[patch.crates-io]` 接管，承载 Windows 集成补丁、`wake_at` 定时唤醒、被动 IME 锚点（`enable_passive_ime`）与单帧文本消费（`clear_text`）、零分配动效原语（`animate_length_with` / `snap_length` / `animate_enter`）、零扫描字体直连、空闲 DIB 释放、`focus_visible()`、14 DIP 全轨滚动条与 `&mut dyn` 去单态化优化（剔除 `i18n`、`cpui-icons`、`icu_segmenter*` 与 `png` 等未使用依赖） |
| `crates/raptim-core/src/model.rs` | 八类 `Target`（含 42 项 `SystemAction` 与 `Keystroke`）、经 `url_norm` 实现的网页与应用链接校验（`normalize_url` / `Target::Url::validate`）、`Entry`（旧 JSON Base64 图标）、强类型视图布局枚举 `LayoutMode`、5% 界面缩放步进、`Settings` 与 `Export` |
| `crates/raptim-core/src/storage.rs` · `storage/backup.rs` | SQLite 读写、WAL 事务、`DEFERRED` 快照 `PRAGMA data_version` 与覆盖索引 `dup_key` 校验、元数据懒加载与批量读图标、`save_settings` 权威 `linked_folders` 过滤、`save_always_on_top` 独立置顶持久化、SQLite 在线备份与旧 JSON v2 恢复 |
| `crates/raptim-core/src/icons.rs` · `icons/{wic,resample,system}.rs` | Windows 原生 **WIC** PNG/JPEG/ICO 解码与 PNG 编码（零 `image` 依赖）、纯 Rust SSE2 两遍分离预乘 Alpha 重采样器（`Lanczos3` / `CatmullRom`）、`STORE_MAX = 128` 入库编码、1:1 物理显示目标 `target_physical_edge`、惰性多线程解码池、单调 `generation` 防 ABA 与 16 MiB 多尺寸 `(id, edge)` LRU 缓存 |
| `crates/raptim-core/src/{paths,search,pinyin_table,url_norm,i18n,menus,policy,summon,docking,gestures,hotkey,importing,data_import/{mod,apply,portable,rolan,maye},launch,session,commands,diagnostics,windowing,zip_read}.rs` | 零 UI 纯业务模块：基准路径转换、懒初始化搜索索引与内嵌约 56 KiB 静态无声调拼音查表（`pinyin_plain.bin`，源自 `mozillazg/pinyin-data` v0.13.0，零 `pinyin` crate）、Win32 IDN URL 规范化（零 `url`/`idna` crate）、无锁双语 `i18n`、纯数据菜单树与区域路由、全屏/严格保护 `DisplayPolicy`、统一呼出触发语义与双击状态机/UIA 空白谓词 `summon`、边缘/四角 `DockAnchor` 停靠与阻尼动画、180 ms/12 DIP 拖拽与 IME 保护、热键/快捷键解析、外部拖放解析、通用外部启动器数据导入框架（`DataImporter` 注册表；`data_import/` 目录按职责拆分：`apply` 单事务落库、`portable` 共享编码检测/便携占位符/目标构造、`rolan` 解析 `.cfg`、`maye` 解析 `JDB.json`）、启动错误分类、主窗阶段状态机 `MainWindowPhase`、日志脱敏截断、分层缩放纯计算 `windowing` 与零 `unsafe` 纯 Rust ZIP/RFC 1951 DEFLATE/CRC-32 解包器 `zip_read` |
| `crates/raptim-core/src/platform/` | Win32 原生平台层：`windows_impl.rs` 枢纽与 `clipboard`（剪贴板）、`instance`（单实例互斥与唤醒）、`executor`（`ShellExecuteExW` / AUMID / 42 项系统动作 / `SendInput`）、`monitors`（显示器缓存、DPI、主题与工作区规划）、`window_frame`（`0xD1A5` `frame_proc` 子类与单一 `FrameState` HWND 状态、DWM 阴影/Cloak/圆角去重、`topmost`），以及 `autostart`、`dialogs`、`discovery`、`drop_target`、`edge_watcher`、`fluent_menu`、`frame_clock`、`hotkey_worker`、`launch_monitor`、`mouse_hook`、`protection`、`release_check`、`shell_actions`、`tray`、`updater`、`web_icon` |
| `tests/compat_v023.rs` · `tests/fixtures/` | v0.2.3 磁盘与序列化格式向后兼容回归测试套件（SQLite v2、快照恢复、旧 JSON v2、严格 `#[serde(deny_unknown_fields)]` 镜像校验与单实例/自启动路径契约） |
| `build.rs` · `.cargo/config.toml` | 编译期注入清单/图标资源（MSVC `rc.exe` / GNU `zig rc`）、`RAPTIM_RUST_VERSION` 及双目标 SQLite `CFLAGS` 裁剪 |

## 线程与事件模型

应用采用单 UI 线程持有全部可变业务状态（`CpuiApp`，运行于 `cpui::run_in_background` 的 `winit` 事件循环内），所有阻塞 I/O、Shell 枚举、全局消息泵与定时器均在独立后台线程运行，并通过 `EventSink`（`std::sync::mpsc::Sender<AppEvent>` + `cpui::Waker`）异步唤醒并投递回 UI 线程：

```mermaid
---
config:
  htmlLabels: false
  flowchart:
    nodeSpacing: 65
    wrappingWidth: 180
---
flowchart LR
  subgraph BG["后台线程与系统钩子"]
    HK["hotkey_worker<br/>独立消息泵 WM_HOTKEY"]
    MH["mouse_hook<br/>惰性 WH_MOUSE_LL 钩子"]
    EW["edge_watcher<br/>惰性 Raw Input 边缘感应<br/>+ RDP 定时器回退"]
    TRAY["tray<br/>托盘点击与原生菜单"]
    FG["ForegroundWatch<br/>WinEvent 前台窗口<br/>与显示变化"]
    INST["Instance<br/>按数据目录哈希隔离命名事件"]
    FC["FrameClock<br/>高分辨率 WaitableTimer<br/>+ DWM 时序"]
    SCHED["AppControl::wake_at<br/>零线程事件循环定时唤醒"]
    ICON["Icons / WebIcon / Discovery<br/>WIC + Shell 提取 · WinHTTP<br/>失效巡检"]
  end

  SINK["EventSink<br/>mpsc + cpui::Waker"]
  UI["UI 主线程 (CpuiApp)<br/>CPUI winit 事件循环<br/>SQLite 读写"]

  HK & MH & EW & TRAY & FG & INST & FC & SCHED -->|"NativeSignal / AppEvent"| SINK
  ICON -->|"AppEvent (epoch 校验)"| SINK
  SINK --> UI
```

- **单调防过期与非丢弃唤醒机制**：`EventSink` 将后台事件压入 `mpsc` 通道后调用 `cpui::Waker` 唤醒事件循环；来自平台监视的异步 `NativeSignal` 若可能产生窗体显示副作用，会携带调度当时的 `policy.ticket()`，进入 UI 线程后若保护等级或旁路状态已变更即直接丢弃。图标回填、应用图标提取、软件发现与失效检查同样绑定 `data_epoch` / `icon_epoch` / `editor_generation` / `discover_generation`，关联文件夹扫描按 `data_epoch` 与单调递增的分类代际 `linked_sync_gen` 校验（换绑、取消关联、删分类或恢复时立即失效旧代际），防止过期回调误清 `linked_sync_inflight` 或污染当前界面。
- **四层呼出体系、惰性鼠标钩子与异步 UIA 空白判定（`crates/raptim-core/src/summon.rs`、`crates/raptim-core/src/platform/mouse_hook.rs`）**：呼出链路拆分为「触发源 `SummonTrigger` → `DisplayPolicy::allows` 门控 → 定位/显式临时锚点 `summon_return_anchor` → 隐藏回收（常规 `hide_all` 与释焦 `hide_for_focus_release`）」四层。`MouseHook` 由统一 `MouseHookConfig` 驱动，仅在任一鼠标触发启用时惰性创建 `edge-mouse-hook` 工作线程（`128 KiB` 栈）并在其 `GetMessageW` 消息循环上安装 `WH_MOUSE_LL`；配置同步支持 `configure_checked` 同步确认 `SetWindowsHookExW` 结果并维护原子 `installed` 状态（失败不污染缓存），关闭、录制热键或进入 `Protection::Strict` 时立即 `UnhookWindowsHookEx`、清理计时器并重置状态。`hotkey_worker::Hotkey` 同样在注册冲突时保留旧生效绑定并在关闭后清空尝试标记。`mouse_hook_proc` 跳过自身 `RAPTIM_REPLAY_MAGIC` 与 `LLMHF_INJECTED` 输入并识别 `TargetKind`（`OwnWindow` / `Desktop` / `Taskbar` / `ElevatedApp` / `OtherApp`）：
  - **中键拦截长按（默认） / 单击模式**：长按模式除 `ElevatedApp` 直接透传外吞掉按下并启动 `240 ms` 世代计时器，满阈值触发并吞掉松开，取消时经 `RAPTIM_REPLAY_MAGIC` 回放原生点击/按下；单击模式按 `6 px` / `600 ms` 判定（自身窗/桌面/任务栏吞掉按键对，普通应用透传）。
  - **双击桌面/任务栏空白处（纯被动 + 异步 UIA）**：左键事件始终放行不吞，`DoubleClickMachine` 在钩子回调内仅做 O(1) 系统双击时间/容差与根窗口初筛；疑似命中后通过有界 `try_send(4)` 非阻塞投递给独立惰性线程 `edge-blank-hittest`（STA COM 复用单一 `IUIAutomation::ElementFromPoint`，绝不向 `explorer.exe` 跨进程写内存，彻底避免 `LowLevelHooksTimeout` 卸钩，且仅在 `MouseHook::drop` 且钩子线程退出后 join 防止 UI 线程死锁）。所有触发统一投递 `NativeSignal::Summon(trigger)` → `handle_summon` → `DisplayPolicy::allows`。
- **低功耗空闲与动画调度**：
  - 主窗口、设置与编辑窗口全部隐藏且保护态为 `Normal` 时，500 ms 常规评估停止轮询（`should_poll_tick` 返回 `false`），`Scheduler` 经 `AppControl::wake_at` 撤除事件循环截止时间唤醒，实现零线程隐藏态零轮询。当 `ForegroundChanged` 或 `DisplayChanged` 在 120 ms 冷却窗口内密集到达时，装填单次尾部防抖定时（投递 `AppEvent::EvaluateProtection`），避免轮询停机期间丢失快速切换进入严格/全屏游戏的保护判定。`protection::display_proc` 亦将携带 `SPI_SETWORKAREA` 的 `WM_SETTINGCHANGE` 路由为 `NativeSignal::DisplayChanged`，使任务栏自动隐藏、改高或移边能即时刷新停靠工作区。
  - 贴边收纳态由惰性 `EdgeWatcher`（`edge-dock-watcher`，`128 KiB` 栈）独立承担边缘感应：默认使用 Win32 Raw Input（`RIDEV_INPUTSINK` + `12 ms` 节流 + `16 ms` 尾部补采样 + `try_cursor()`），鼠标静止时 0 Hz 唤醒且不依赖 `WH_MOUSE_LL`（在 `SM_REMOTESESSION` 或注册失败时自动回退至同线程 `32 ms` `SetTimer`），CPUI 主循环在收起静止态不挂交互定时器；展开触发统一经过 `docking::should_reveal_edge` 校验驻留时间（`edge_reveal_delay_ms`，默认 `120 ms`）并结合 `platform::any_mouse_button_down()` 与 `drop_hover` 抑制按键拖拽期间误展开；开启系统动画且 `FrameClock` 可用时，贴边滑入/滑出与未贴边失焦淡出（`100 ms` 等待 + `130 ms` 二次缓出）均由 `FrameClock`（DWM VBlank）驱动（无 `FrameClock` 或关闭系统动画时回退 **8 ms** 交互定时器），且无收起条（`strip == 0`）滑出期间跳过中间帧 CPU 重绘。收纳态复用 500 ms 巡检校准工作区和感应带。
  - `Edge` 保留左、右、上编号 `0–2`，左上、右上、左下、右下使用 `3–6`。停靠态由 `MainWindowPhase` + `DockAnchor` 统一维护（区分 `Hidden { last_dock }`、`Floating`、`Docked { anchor, collapsed, waiting_hover_after_protection }`、`ProtectedSuspended { resume_anchor, last_dock }`），视觉露边宽度统一遵循设置值（`1–12 px`），悬停感应带则由复合结构 `RevealHotzone { primary, secondary }`（`reveal_hotzone_region`）独立维护并按 OS DPI 保证下限（四边 `>= 6 OS-DIP`、四角 `>= 14 OS-DIP`）：`DockAnchor::reveal_hotzone_for_scope` 为普通边和「仅角落」模式返回单个 `primary` 热区，角尖延伸至物理显示器边界 `rcMonitor`。「角落及相邻侧边」模式通过 `secondary` 补充与面板等高的左侧或右侧热区。切换四角范围时递增 `edge_watch_gen`，丢弃旧热区发出的延迟呼出请求。`tray.rs` 同步监听 `WM_ENDSESSION` 触发 `NativeSignal::SessionEnding` 在关机/注销前即时落盘窗口与停靠锚点。
  - 贴边滑动动画由专用线程 `FrameClock`（高分辨率可等待定时器配合 `DwmGetCompositionTimingInfo` 计算下一次 VBlank 时刻）按单帧未确认队列推进，不阻塞 UI 线程，静止或隐藏后立即休眠。

## 核心启动与唤出时序

```mermaid
---
config:
  sequence:
    actorMargin: 35
    mirrorActors: false
---
sequenceDiagram
  participant CLI as 启动入口 / 第二实例
  participant BG as 后台图标 / 监听线程
  participant UI as UI 主线程 (CpuiApp)
  participant INST as Instance · 命名事件
  participant STORE as Store (SQLite)

  CLI->>INST: 按 data_dir 哈希获取互斥锁
  alt 已有实例运行
    INST->>UI: 唤醒命名事件<br/>SecondaryInstanceSummon
    CLI-->>CLI: 直接退出新进程
  else 首个实例启动
    UI->>STORE: Store::open + ensure_categories
    STORE-->>UI: take_initial_state() 返回已校验元数据及图标存在标记
    UI->>UI: 应用语言与缩放配置<br/>启动 cpui::run_in_background
    UI->>BG: 启动 Hotkey / Tray / MouseHook<br/>ForegroundWatch / FrameClock / Scheduler
    alt --silent 且已停靠并开启贴边
      UI->>UI: 无焦点恢复露边收纳态（SW_SHOWNOACTIVATE）
    else 常规启动
      UI->>UI: DisplayPolicy::allows(Startup)<br/>门控后显示并刷新窗口
    end
    UI->>BG: 后台提取本地与关联应用图标<br/>跳过 HTTP(S) 网页
    BG-->>UI: BatchIconsReady<br/>save_icon + 刷新可见带 Bitmap
  end
```

## 数据存储与兼容边界

业务数据与设置保存在数据目录的 `raptim.db` 中。SQLite 使用 WAL 模式，设置 `synchronous = FULL`、`foreign_keys = ON` 和 `busy_timeout = 2s`。`tests/compat_v023.rs` 验证新版读取 v0.2.3 数据库、快照和旧 JSON 的能力，以及序列化字段兼容性。

### SQLite 表结构

| 表名 | 字段与用途 |
| --- | --- |
| `collections` | `id`, `parent_id`（外键自引用 `ON DELETE RESTRICT`）, `name`, `position` |
| `entries` | `id`, `collection_id`, `payload`（不含图标的条目 JSON）, `position`, `icon BLOB`, `dup_key TEXT` |
| `settings` | 单行配置表（`id=1`），存储 `Settings` JSON（含 `language`、`ui_scale_percent`、`hotkey_enabled`、`summon_position`、`middle_click_summon`、`middle_click_long_press`、`middle_click_scope`、`double_click_desktop_summon`、`double_click_taskbar_summon`、`show_icon_labels`、`single_line_icon_labels`、`tile_view`、`hide_workspace_frame`、`keep_dock_on_summon`、`edge_hover_reveal`、`corner_reveal_only`、`edge_reveal_delay_ms`、`launch_on_cursor_screen`、`skip_entry_delete_confirm`、`linked_folders` 子分类文件夹镜像绑定、`collection_views` 各分类独立视图覆盖及 `collection_icons` 分组/分类图标映射等）；保持 `user_version = 2` / `format_version = 2` 与 `collections` 4 列结构不变，缺失字段按默认值补齐（并通过 `effective_summon_position()` 向后兼容旧版 `summon_at_cursor`），拒绝未知字段；`collection_icons` 在 `validate_settings` 中校验预设 ID/16 KiB PNG 签名与数量上限并在删除/迁移/保存/恢复路径同步裁剪悬空 ID |
| `local_state` | 单行本机状态表（`id=1`），存储窗口坐标、尺寸、显示器名、贴边方向、`always_on_top`、最后分组/分类和瀑布流折叠分类 ID。快照包含本表，恢复时清空与原库 ID 绑定的折叠状态 |

最近使用仅在进程内保存最多 10 个项目 ID。单项、批量及失效移除通过同一 `IMMEDIATE` 事务将原记录、位置和图标存入 SQLite 连接的 `TEMP` 表，再删除原记录。撤销时校验原分类与目标冲突，遇到 ID 已被占用则重新分配。仅保留最近一次移除，8 秒后清除。临时表不进入在线备份，持久化 schema 仍为 v2。

### `dup_key` 统一去重与索引设计

1. **写入时物化**：`dup_key` 由 `Store::storage_key` 统一将目标按数据库目录转为绝对路径后计算 `Target::duplicate_key()`（网页保留路径与查询大小写，应用链接仅将协议名转为小写，冒号后的内容按原文比较，`Program` 包含路径、参数、工作目录、提权标志与打开方式，`Shortcut` 包含路径与打开方式），从而让相对路径与指向同一文件的绝对路径归一化到同一个键。
2. **全写入路径收敛**：新增、编辑保存、拖入、批量移动/复制、**重新定位与路径转换（`update_targets_checked`）** 以及恢复前预检均共用 `storage_key` / `slots_of` / `first_clash` 判定。单条新增用 `slot_taken` 查询覆盖索引。同一分类的批量追加只读该分类的已用键，跨分类追加和批量改写按原范围检查。普通拖入和外部导入复用 `ImportTx::add_entries_with_ids`。
3. **普通索引而非 `UNIQUE`**：`entries_collection(collection_id, dup_key)` 刻意保持普通非唯一索引而不加 `UNIQUE` 约束。原因有两点：其一，`batch_entries` 在事务内逐行改写或交换条目时可能出现短暂合法中间态，`UNIQUE` 会抢先中止事务并把可读中文错误变成不透明回滚；其二，保证数据库中已有历史重复记录时仍能正常打开，系统遵循「只防新增、不改已有撞车对」原则。

### SQLite 备份与旧 JSON 恢复

- `crates/raptim-core/src/storage/backup.rs` 使用 Online Backup API 备份只读事务的快照。恢复预检持有读事务直至确认或取消，按目标目录校验去重键。确认后逐条读取图标并在目标库的同一事务中替换业务数据；旧 JSON 在 `PreparedRestore::open` 与 `Store::replace_library` 中均将遗留 `hot_corner_enabled` 折叠进 `edge_hide` 后再落库。
- `Store::save_settings` 在 `IMMEDIATE` 事务内保留数据库权威 `linked_folders` 并按现存子分类（`parent_id IS NOT NULL`）过滤，防止删除关联子分类后内存旧设置回写悬空引用；`Store::save_collection` 在将子分类升格为顶层分组时同步裁剪其关联记录，删除分类后同步重载 `settings` 并清理关联同步运行态。`sync_linked_folder_entries` 通过 `FolderSyncReport::updated` 计入仅元信息变更（如文件名大小写改名或 `relative_paths` 切换），驱动界面及时刷新。
- 旧 JSON 格式固定携带 `format_version = 2`，`Entry.icon` 使用标准 Base64 字符串（相比整数数组约 3.6 字符/字节降至 1.33），结构体均启用 `#[serde(deny_unknown_fields)]`。
- 0.3.13 读取旧库时，缺少的 `font_family`、`text_scale_percent` 和 `center_category_names` 分别取空字符串、100 和 `false`。保存默认值时省略这三个字段，兼容 0.3.12 的严格设置校验。
- 新库通过 `Settings::for_new_library()` 写入 `corner_reveal_only = true`。旧库和旧 JSON 缺少此字段时取 `false`，沿用 0.3.11 的侧边感应。保存 `false` 时省略字段，便于回退。
- `Store::open` 和 `PreparedRestore::open` 读取已有 SQLite 数据库时都会检查 `PRAGMA user_version`、表结构、设置和项目内容。0.3.11 读取 0.3.10 的设置时为缺失字段补默认值。写入时，`Settings` 省略值为 `false` 的 `skip_entry_delete_confirm` 和 `single_line_icon_labels`，以及空的 `collection_icons`。`collection_views` 中的 `CollectionView.single_line_icon_labels` 仅在 `None` 时省略，显式的 `Some(false)` 也会写入。0.3.10 的 `Settings` 和 `CollectionView` 都启用 `deny_unknown_fields`，任一新增字段都会导致读取失败。
- 从 0.3.10 起，v2 的 `Target::Url` 可存储应用链接。0.3.9 的 `Target::validate` 只接受 HTTP(S) 网页，遇到 `steam://` 等链接会拒绝加载整个库。操作步骤见[回退到旧版](USAGE.md#回退到旧版)。

## 菜单树与命令路由

应用上下文菜单由纯数据模块 `raptim_core::menus`、CPUI 命令分发层与平台自绘层协作完成：

- `raptim_core::menus::build(kind, &MenuContext) -> BuiltMenu` 根据强类型 `MenuKind`（`More` 标题栏「更多」、`Entry` 项目、`Group` 分组、`Category` 分类、`Blank` 空白区）构建菜单项树与图标字形（禁用 `DEFAULT_ICON = '\u{e8a5}'` 漏配），并自动顺序分配 Win32 弹出菜单所需的 `u32` 命令号。
- 弹出菜单返回后经 `BuiltMenu::resolve(raw_id) -> Option<MenuCommand>` 一步还原为携带强类型 `i64` ID、`LayoutMode` 等载荷的 `MenuCommand` 枚举（彻底消除魔术命令号基数偏移运算），在 `crates/raptim-cpui/src/views/main_view/chrome.rs` 中穷尽匹配分发。空白右键与标题栏「更多」共享同一组批量入口、新增、视图切换、排序与关联文件夹操作构造方法。
- `platform::fluent_menu` 使用 Win32 Owner-Draw 弹出菜单按屏幕物理坐标呈现自绘图标、浅深色主题、`Segoe UI`/`Microsoft YaHei UI` 自适应字体与悬停圆角；内容字号与行高采用锚定 OS DPI 的阻尼缩放（`windowing::menu_scale_factor_for`），边框与分隔线厚度保持 OS DPI 比例，分隔线设置 `MFT_OWNERDRAW | MFT_SEPARATOR`（省略 `MIIM_STRING`）以确保 `TrackPopupMenuEx` 在键盘上下方向键与鼠标交互中自动跳过；系统负责菜单模态跟踪与多级子菜单翻转；「Windows 原生菜单」单独经 Shell `IContextMenu` / `IContextMenu2` / `IContextMenu3` 弹出。

## 显示策略与保护状态机

所有主动或被动的显示请求都必须经过 `DisplayPolicy::allows(source, ticket)` 闸门：

- **五级优先级判断（`policy::decide`）**：
  1. `bypass == true`（本次运行暂停游戏勿扰）→ `Normal`
  2. `strict_rule == true`（前台进程命中严格保护程序列表）→ `Strict`
  3. `auxiliary_open == true`（设置/编辑/内联改名/文件对话框已打开）→ `Normal`
  4. `fullscreen_geometry`、系统通知为 `PresentationMode`，或系统通知为 `RunningD3dFullScreen` 且前台既非普通最大化窗口也非明确桌面/壳层/普通窗口应用（`!signals.maximized_window && !signals.windowed_foreground`） → `Fullscreen`
  5. 其余情况 → `Normal`
- **防抖、保护恢复与三域自动隐藏门控**：保护升级立即生效并递增 `generation`（失效旧 `ticket`）；保护降级/解除时，同一候选状态需持续满足延迟（存在 `QUNS_BUSY` 信号时 3000 ms，否则 900 ms）；后台零轮询态收到 120 ms 冷却期内的前台/显示信号时由单次尾部定时补评。前台分类跳过 `NonRudeHWND` 与 `DWMWA_CLOAKED` 窗口，并在 `screen == work`（自动隐藏任务栏或无任务栏副屏）时将无边框最大化窗口（`IsZoomed`）识别为 `Maximized`。`MainWindowPhase::ProtectedSuspended` 在未固定的贴边窗口被保护挂起时（无论展开、收起后原生隐藏还是 `--silent` 启动即命中保护）保存 `DockAnchor`，保护解除后与 `--silent` 共用 `restore_dock_collapsed` 路径保持 `WINDOW_MAIN` 隐藏并重新布防 `EdgeWatcher`；托盘提示反映当前保护状态，诊断日志记录 `edge-hover-blocked` 原因。窗口自动隐藏由 `AutoHideGuard` 分三域控制：`blocks_edge_auto_collapse()` 保护辅助窗/搜索/多选/拖放/图钉，`blocks_focus_loss_hide()` 保护辅助窗/多选/拖放/图钉（允许搜索态失焦自动收起并关闭搜索浮层），`blocks_launch_hide()` 仅阻挡编辑/设置/文件框/图钉，确保在搜索、最近使用或主视图点击启动项目时「打开项目后隐藏」能于执行前即时生效（贴边态滑回边缘，浮动态隐藏到托盘，启动失败再经 `DisplayPolicy` 重显）。对于需要交出前台焦点的 `Target::Keystroke` 及 `SystemAction::needs_hide_before_run()`，固定走独立的 `hide_for_focus_release` 路径：记录 `restore_dock_after_launch`（兼容 `summon_return_anchor` 临时浮出态）并真正执行 `SW_HIDE` 释放 Win32 前台，启动成功后再经 `DisplayPolicy::allows(ShowSource::Restore, ticket)` 门控恢复边缘收纳态。关闭（`×` / `Alt+F4`）未固定的贴边窗口会收起回停靠边缘；0.3.14 起主动收起通过 `edge_dismiss_wait_for_exit` 阻止将静止指针误判为动画中重新进入，收起后 `EdgeWatcher` 的 `AwaitExit` 状态要求实际离开当前触发区；主动呼出、新的拖放悬停或真正离开重入不受此限制，被动收起仍可反转动画；普通 `hide_all` 则统一先清理搜索/焦点/录制态，若开启 `keep_dock_on_summon` 且存在显式 `summon_return_anchor`，在通过 `self.allowed(ShowSource::Restore, app)` 后归位收起。工作线程 `send_keystroke_target()` 在等待超时后若非全局媒体/壳层键且前台进程仍为自身 PID，则直接返回 `LaunchError` 而不向自身注入 `SendInput`。

## 窗口管理与 CPUI 渲染桥接

- **Vendored CPUI 0.4.0、`cpui-render 0.4.0`、Windows 补丁与 `&mut dyn` 去单态化（`vendor/cpui/`、`vendor/cpui-render/`、`crates/raptim-cpui/src/shell.rs`）**：
  - 根 `Cargo.toml` 通过 `[patch.crates-io]` 将 `cpui = "0.4.0"` 与 `cpui-render = "0.4.0"` 指向随仓 `vendor/cpui/` 与 `vendor/cpui-render/`（`Apache-2.0`，CPU 软件渲染，底层由 `winit` 0.30 + `softbuffer` + `AccessKit` + `harfrust`/`skrifa`/`zeno` 驱动），移除未使用的 `i18n`、`cpui-icons`、`icu_segmenter*` 与 `png` 等依赖，并维持以下定向补丁与交互改进：
    1. **原生钩子可选关闭**：`Options::native_drop_target(false)` 与 `Options::native_frame_hooks(false)` 使 CPUI 不安装自带 `IDropTarget` 与窗口框钩子，把 `RegisterDragDrop`（`drop_target.rs`，同时覆盖 `WINDOW_MAIN` 与 `WINDOW_EDITOR`，并在关闭/销毁前与 `WM_DESTROY` 兜底 `RevokeDragDrop`）与子类化控制权完整留给 Raptim。
    2. **单窗口缩放覆盖**：`Options::window_zoom(f32)` / `Context::set_window_zoom(Option<f32>)` 允许 `SettingsWindow` 按 `ScaleMode::Damped`（`0.80` OS 锚定阻尼曲线 `[0.84, 1.40]`）独立缩放，而 `MainWindow` 与 `EditorWindow` 共享 `ScaleMode::Full`。
    3. **无焦点显示与可靠隐藏**：`AppControl::show_unfocused`（经 Win32 `SW_SHOWNOACTIVATE`）与 `ensure_hidden` / `focus_window` 同步 `winit` 缓存可见位；子窗口通过 `ChildWindowSlot`（`settings_window` / `editor_window` 的 `open_pending` 与 `hwnd_initialized`）统一追踪待创建与首显装饰状态，避免 `on_update` 末尾 `ensure_child_windows_decorated` 在 `Runner::apply` 建窗前清空 `open`，确保首次点击即弹出且不抢主窗焦点。
    4. **原始窗口句柄与事件循环定时唤醒**：`AppControl::window_handle(Window)` 在隐藏或最小化期间提取实时 Win32 `HWND`（`raw-window-handle`）；`AppControl::wake_at` 提供零独立线程的截止时间唤醒。
    5. **默认字体直连、空闲缓冲释放与惰性触控板**：`FontSpec::PathIndex` 直读 `%SystemRoot%\Fonts\msyh.ttc` 集合索引、`known_windows_siblings` 与延迟等宽斜体查找消除启动期字体目录扫描；Win32 `softbuffer::Surface` 延迟至首帧创建且 `set_occluded(true)` 与应用唤醒（`request_app_frame`）空闲 2 秒后自动释放 DIB 缓冲；`DirectManipulation` 触控板支持延迟至首次 `DM_POINTERHITTEST` 初始化。
    6. **交互体验修整与零分配动效原语**：`Response::focus_visible()` 区分键盘焦点环与鼠标点击（点击标签页不残留蓝框）；滚动条采用 `14 DIP` 全轨交互热区（`BAR_MIN = 32 DIP`，0 稳态分配）并在主窗/设置/编辑滚动区预留独立槽位（主窗口分组栏与窄分类栏关闭内嵌滚动条 `Scrollbar::None`，改为外侧 `6 DIP` 间隙内按需淡入/拓宽的细滚动条）；新增零稳态分配动效原语 `animate_length_with` / `snap_length` / `animate_enter`，经 `platform::animations_enabled()` 同步 Windows 系统动画开关（关闭动画时即时切换）；新增 `Ui::topmost_widget_at` 命中查询支持网格空白起框判定；悬停提示延迟设为 `600 ms` 且在滚动条上、拖拽中与滚动后 `300 ms` 静默期内抑制。
    7. **界面字体与文字大小**　字体选择框首次获得焦点时，后台线程调用 `installed_fonts()` 并缓存字体列表。保存的字体以 `FontSpec::Name` 排在默认字体之前。切换字体、语言或恢复备份时，`AppControl::set_fonts` 在帧间替换共享字形缓存并刷新各窗口。`TextScale::Fixed` 独立控制文字大小，网格布局和图标预取共用缩放后的行高。文字大小超过 115% 时，设置和编辑表单将标签放在控件上方。
  - 此外，`vendor/cpui/` 与 `crates/raptim-cpui/src/ui_helpers.rs` 对容器/浮层闭包与高频控件实施了 `&mut dyn FnMut` / `&mut dyn App` 去单态化瘦身（零 API 变更、零堆分配，通过 `vendor/cpui` 的 `zero_alloc` 测试）。
- **分层界面缩放与环境变量覆盖（`crates/raptim-core/src/windowing.rs`、`crates/raptim-cpui/src/shell.rs`、`crates/raptim-cpui/src/theme.rs`）**：
  - 原子状态 `ACTIVE_UI_SCALE_PERCENT`（校验 `80%–175%`，界面精细调节 `80%–150%` 步进 `5%`）经 `effective_scale_factor_for_mode` 与 `shell::window_zoom_for` 计算 CPUI `zoom`（自动适配工作区并防止大档位顶出屏幕），通过 `reconcile_base_logical` 保留未被裁切的基线逻辑尺寸（同时拦截 `work < 160` 或 `rect < 100` 等极小瞬态几何）。`platform::fluent_menu` 按 `menu_scale_factor_for` 采用锚定 OS DPI 的 `0.45` 阻尼（`0.92×–1.24×`）；`FluentPalette` 计算 1 OS-DIP `hairline` 与同心圆角。
  - 若外部显式设置环境变量 **`RAPTIM_SCALE_FACTOR`**（优先）或兼容旧版的 **`SLINT_SCALE_FACTOR`**，`shell::forced_scale_factor()` 会解析并钳制至 `[0.5, 4.0]` 后覆盖自动缩放计算。
- **双层 Win32 子类、无边框创建与跨 DPI 一致性（`crates/raptim-cpui/src/shell.rs`、`crates/raptim-core/src/platform/window_frame.rs`）**：
  - 全部窗口均以 `decorations(false).skip_taskbar(false).visible(false).native_drop_target(false).native_frame_hooks(false)` 创建（Raptim 在首显前强制施加 `WS_EX_TOOLWINDOW` 排除任务栏，从而避免 `winit` 建窗期触发同步 `CLSID_TaskbarList` COM IPC）。
  - `0xD1A5`（`raptim-core` `frame_proc`）：将每窗外框、深色模式、圆角/HRGN 裁剪（含 `region_rect` 去重缓存与 `clip_work` 裁剪基准）、Cloak、分层透明度、缩放掩码与拖拽状态统一保存在经 `SetWindowSubclass` `dwRefData` 直连且在 `WM_NCDESTROY` 确定性释放的单一 `FrameState` 结构中（热路径零 `GetPropW` 原子查找）；在 `WM_SIZE`（跳过 `SIZE_MINIMIZED`）后经 `size_region_action` 按需刷新 `WorkAreaRegion` 或 Win10 `RegionFallback` 圆角 HRGN（Win11 `DwmRound` 非 `WorkAreaRegion` 零 `SetWindowRgn` 调用），并提供 `refresh_frame_region` 供 DPI 变更路径复用；拦截 `WM_STYLECHANGING` 防止 `winit` 抹除 `WS_EX_TOOLWINDOW`；原生接管 `WM_NCHITTEST`（按原生 DPI 提供 **`5 OS-DIP`** 左/右/底/顶缩放边与 **`16 OS-DIP`** L 形角落命中，与主/设置/编辑滚动条独立槽位互不冲突，按停靠边/收起态动态屏蔽无效边）及 `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE`（并在 `WM_CANCELMODE` 与隐藏时复位 `sizing`）；在贴边窗口外侧维持 `DOCK_OVERHANG_DIP = 10.0` 过伸使贴边侧系统圆角保持在屏幕外；`decorate()` 与 `topmost()` 写入前均核对当前 HWND 状态（严禁经 `winit::set_window_level` 或 CPUI 置顶标志改写层级）。
  - `0xD1A6`（`raptim-cpui` `shell_proc`）：通过 `WM_GETMINMAXINFO` 动态执行物理最小尺寸约束；在主窗口处于贴边收起或滑动时拦截 `WM_DPICHANGED` 屏蔽邻屏 DPI 污染并转为 `AppEvent::DockMonitorSync`，浮动/展开态及真实锚定 `WM_DPICHANGED` 在 `DefSubclassProc` 后调用 `refresh_frame_region` 刷新 `WorkAreaRegion`/`RegionFallback` HRGN 并发送 `AppEvent::ScaleChanged`（或 `DockMonitorSync`）重算缩放与最小物理尺寸；同步投递 `WM_MOVE` / `WM_SIZE` / `WM_EXITSIZEMOVE` 通知，并在解除 DWM Cloak 或透明度变更后直接 `InvalidateRect` 触发重绘。
  - **混合原生贴边监视与常驻滑动管线（`crates/raptim-core/src/platform/edge_watcher.rs`）**：常态停靠收起/展开保持 `WINDOW_MAIN` 常驻映射，通过 `DOCK_OVERHANG_DIP` + `move_clipped` + `finish_edge_motion` + `set_collapsed_appearance` 连续滑动并复用 `MainView` 内置露边条（不走 `SW_HIDE` / `SW_SHOWNOACTIVATE`，避免 DWM 重建圆角表面与跨窗切换闪跳）。惰性 `edge-dock-watcher` 线程（`128 KiB` 栈）维护隐藏的 `Raptim.EdgeSensor` 窗口（Win32 Raw Input `RIDEV_INPUTSINK` + 12 ms 节流 + 16 ms 尾部补采样 + `try_cursor()`，在 `SM_REMOTESESSION` 或注册失败时自动回退到 32 ms `SetTimer`）独立接管 0 Hz 静止边缘感应，按所选范围监听角尖或停靠边，并沿停靠方向延伸至物理 `rcMonitor` 边界。纯 GDI 穿透指示条 `Raptim.EdgeStrip` 仅在 `--silent` 懒建窗或保护隐藏期间 `WINDOW_MAIN` 尚未映射时兜底显示，冷唤醒首帧动画延后至 `PostShowSync` 启动。
  - 原生文件/文件夹选择框打开期间（`file_dialog_open()`），暂时降下主窗与可见设置/编辑窗的 Win32 `WS_EX_TOPMOST`，待对话框关闭后再恢复，避免遮挡无主文件框。
- **WIC 图像与零 `resvg` 图标管线（`crates/raptim-core/src/icons/`、`crates/raptim-icons-vec/`、`crates/raptim-cpui/src/icons.rs`）**：
  - PNG / JPEG / ICO 解码与入库/预览 PNG 编码全部走 Windows 原生 **WIC**（`wic.rs`），搭配纯 Rust 两遍分离预乘 Alpha 重采样器（`resample.rs`，降采样 >2× 及 128 px 入库采用 `Lanczos3`，其余采用 `CatmullRom`），消除暗边并彻底移除 `image` / `png` / `zune-jpeg` / `fdeflate` / `flate2`。
  - `raptim_core::icons::Cache` 以 `(id, edge)` 为键维护 16 MiB LRU 缓存与惰性多线程解码池（空闲 5 s 自动退出回收缓冲与句柄）；`IconStore` 将解码所得 `Arc<[u8]>` 零复制包装为带稳定键的 `cpui::Bitmap`，并在隐藏/收纳完成时收缩与清空系统动作位图。42 项内置 `SystemAction` 图标由 `raptim-icons-vec` 在编译期转为 **6,301 B (6.15 KiB)** 定点命令流静态表，运行期经无字体轻量 `VectorRasterizer` 按需光栅化并缓存，完全不依赖 `resvg`。
- **呼出定位与目标程序光标屏幕启动（`crates/raptim-core/src/platform/launch_monitor.rs`、`crates/raptim-cpui/src/dock_loop.rs`）**：
  - 全部可切换触发源（`Hotkey` / `MiddleClick` / `DesktopDoubleClick` / `TaskbarDoubleClick`）均经 `SummonTrigger::applies_summon_position` 与 `dismisses_search_on_toggle` 统一驱动：`settings.effective_summon_position()` 为 `0`（上次位置）时保留停靠并从原边缘展开；为 `1`（光标屏幕居中）或 `2`（跟随光标）时，默认解除贴边并经 `shell::move_to_cursor_screen` 跨屏定位与同步 DPI（对齐 `v0.2.2`）；若开启 `keep_dock_on_summon`，则将原锚点暂存到显式 `summon_return_anchor`（手动拖离边缘、重停靠、「恢复窗口位置」或关闭开关均立即清空）。启动外部项目始终携带 `SEE_MASK_HMONITOR`，开启 `launch_on_cursor_screen` 时在多屏下由 `edge-launch-relocate`（128 KiB 栈、3.5 s 超时、遇 D3D 全屏即退、规避提权/系统壳/保护进程）按跨屏 DPI 与工作区比例迁回目标显示器。
- **Shell 子 PIDL 内存安全、快捷方式与 OLE 拖放边界（`crates/raptim-core/src/platform/{shell_actions,drop_target,windows_impl}.rs`）**：
  - `SHBindToParent` 输出的 `ppidlLast`（`child`）为父级 `ITEMIDLIST` 块内偏移指针，绝不调用 `CoTaskMemFree`，父级 `Pidl` 持续存活至 `GetUIObjectOf` 完成。
  - `resolve_lnk_file()` 与 `effective_working_dir()` 展开 `.lnk` 工作目录中的 `%VAR%` 环境变量（无效目录回退到程序父目录）；`create_shortcut_in()` 对 `.url` 类型的 `Target::Shortcut` 直接写出校验后的 `.url` 副本。
  - 网页和应用链接共用 v2 的 `Target::Url`。`normalize_url_input` 区分显式链接和需要补全 HTTPS 的裸域名。`sanitized_url_for_shell` 同时用于 `ShellExecuteExW` 与 `.url` 导出，HTTP(S) 按网页规则规范化，应用链接按原文作为单个目标交给 Shell，保留重复斜杠、参数和百分号编码。
  - `drop_target` 按来源 `dwOKEffects` 协商效果（`DROPEFFECT_COPY` → `DROPEFFECT_LINK` → `DROPEFFECT_NONE`，绝不请求 `DROPEFFECT_MOVE`），并将 `text/x-moz-url` 结构化解析为 `ExternalDrop::BrowserUrl { url, title }`。
  - 磁盘快捷方式交给后台线程解析。普通 `.lnk` 可追踪一层本地 `.url`，优先读取 `IconFile` 和 `IconIndex` 指定的本地资源，缺失时只为实际新增的应用链接回填协议图标。松手时还可从 `FileGroupDescriptorW` 和 `FileContents`（`HGLOBAL` 或 `IStream`）读取单个虚拟 `.url`，仅提取文件名和链接。两种来源共用 64 KiB 上限和 `parse_url_shortcut`。
  - `Registration::with_file_hint` 在进入时用 `QueryGetData` 判断能否提供文件，悬停期间复用判断，松手时按实际解码结果和最终位置重新判定。只有可写分类中可见且可接收路径的程序卡片执行打开操作。每个路径单独引用后追加到本次启动的目标副本，复用已有的启动保护、隐藏和完成事件。分类和空白区域继续走导入队列。
  - 预览和松手共用程序、分类命中逻辑。主窗口只在可见的程序卡片、侧栏分类或瀑布流标题上绘制落点边框，吸顶标题优先。滚动期间即使鼠标静止，也会按当前布局重新判定。
  - 已创建的主窗口收到露边 OLE 悬停事件时，复用一次性调度和 `ShowSource::EdgeHover` 检查，按设置延迟无焦点展开。移出、松手或隐藏会取消计时，停靠代次变化使旧请求失效。

## 单元测试与兼容测试分布

`scripts/verify.ps1` 默认运行 **464 项测试**，覆盖 65 个含单元测试的源文件和集成测试 `tests/compat_v023.rs`。下表按默认运行的测试计数。本地 ZIP 和 GitHub 实网下载两项测试需单独运行。随仓 `vendor/cpui` 的 163 项测试（157 项单测和 6 项 `zero_alloc`）及 `vendor/cpui-render` 的 188 项单测和 169 项文档测试由各自的测试套件运行。

| 范围 | 测试数 | 模块路径 | 核心验证点 |
| --- | ---: | --- | --- |
| `crates/raptim-core` | **277** | 45 个源文件（`model` / `paths` / `storage/tests` / `search` / `pinyin_table` / `url_norm` / `zip_read` / `icons/{cache_tests,system}` / `importing` / `data_import/{mod,apply,portable,rolan,maye}` / `launch` / `i18n` / `menus` / `policy` / `summon` / `docking` / `windowing` / `gestures` / `hotkey` / `session/{tests,scheduling_tests}` / `diagnostics` / `platform/*`） | 网页与应用链接校验、快捷方式导入、纯 Rust ZIP/DEFLATE/CRC-32 解包、静态拼音查表一致性、`LayoutMode` 与窗口模式 `dup_key`、SQLite CRUD/覆盖索引/在线备份/旧 JSON 恢复/权威 `linked_folders`/导入单事务与受检图标批量写回、外部启动器数据导入与 Rolan 1.x / Maye 解析、拼音与多词排序、WIC 编解码与 SSE2 预乘 Alpha 重采样、16 MiB LRU 图标缓存与空闲退出、双语强类型 `BuiltMenu`/`MenuCommand` 路由、`DisplayPolicy` 与三域 `AutoHideGuard`、四层呼出与双击状态机、`DockAnchor` 四角防误吸、悬停范围与阻尼缩放、拖拽/IME/热键与别名、日志脱敏截断、SHA-256 与原地更新暂存/回滚/清理、`FrameState`/`IDataObject`/`MiddleClickMachine`/`launch_monitor`/`SPI_SETWORKAREA` 等全部 Win32 纯逻辑（另含 2 项 `#[ignore]` 实网与归档冒烟测试） |
| `crates/raptim-cpui` | **160** | 16 个源文件（`lib` / `shell` / `dock_loop/{tests,ui_flow}` / `state` / `theme` / `icons` / `ui_helpers` / `views/{mod,main_view/tests,editor_view/tests,settings_view/{tests,logic},tools_view/{tests,logic}}` / `offscreen`） | CLI 参数契约（含 `--self-check` / `--wait-pid` / `--cleanup-old` / `--updated-from`）、`RAPTIM_SCALE_FACTOR`/`SLINT_SCALE_FACTOR` 解析、CPUI Windows 补丁选项与 `0.80` 设置阻尼、`SC_KEYMENU` 拦截规则、`ChildWindowSlot` 子窗首次点击建窗多轮状态测试、四角呼出范围切换与过期事件过滤、贴边两拍预绘与 0 Hz 静止计划、具名工作线程回调 `spawn_callback`、Fluent 令牌、滑移导航指示条与外置自动隐藏导航滚动条、瀑布流滚动时的拖入落点、框选与整批拖拽冲突预检、零复制 `IconStore` 缓存、`.rsrc`/回退徽标加载、主窗相位守卫与 120 ms 节流/关联同步代际、`type_to_search` 被动 IME 提交与清空收起、编辑器快捷键录制与特殊键表、更新安装状态机、设置/编辑/工具视图纯逻辑与 `offscreen` 离屏渲染冒烟 |
| `examples/ui_preview` | **11** | 3 个源文件（`main` / `compose` / `scenes`） | 离屏预览 CLI 解析、画框合成、预乘 Lanczos3 总览缩图以及端到端 CPUI 离屏渲染 + WIC PNG 编码验证 |
| `tests/compat_v023.rs` | **7** | `tests/compat_v023.rs` + `tests/fixtures/` | 锁定 v0.2.3 磁盘库打开/非唯一 `dup_key` 索引、v0.2.3 快照与旧 JSON v2 恢复、严格 `#[serde(deny_unknown_fields)]` 反向反序列化校验与路径/单实例/自启动不变量 |
| `crates/raptim-icons-vec` | **9** | `crates/raptim-icons-vec/src/lib.rs` | 全部 42 项系统功能矢量几何唯一性与色值校验、Rust/CPUI 官方标志光栅化、`cpui-render` 输出检查与静态表体积上限校验（< 32 KiB） |

## 安全与网络边界

- **本地优先与按需联网**：除用户显式打开设置关于页点击官网外链、手动点击「检查更新」（只读 `GET https://api.github.com/repos/KHWLGH/Raptim/releases/latest`，响应上限 256 KiB，严格校验返回链接归属本仓库 Releases 命名空间，绝不自动/强制更新）及用户主动点击「立即更新」执行直连原地更新（仅允许 HTTPS 与 `github.com` / `*.githubusercontent.com` 终址域名并禁用 HTTPS→HTTP 重定向降级；纯 Rust FIPS 180-4 SHA-256 校验 `SHA256SUMS.txt`；`zip_read` 白名单解包 `raptim.exe` / `LICENSE` / `THIRD_PARTY_NOTICES.md`；`--self-check` 冒烟校验与自动备份 `raptim-pre-update-backup.db` 后，在事件循环退出释放 `Store`/`Instance` 锁后执行同卷 `MoveFileExW` 原子替换与失败自动回滚）、以及对 HTTP(S) 网页执行「保存新网页或更改网址、拖入新的网页链接、手动刷新图标缓存」时通过 WinHTTP `GET` 抓取页面图标外，应用不建立任何网络连接；启动回填跳过网页。应用链接通过 `AssocQueryStringW` 查询协议关联的本地程序，同一批次内按协议复用回退图标。主窗口的磁盘文件导入队列传入 `fetch_favicons = false`。浏览器链接、文本和虚拟 `.url` 仅为新加入且缺少图标的网页请求站点图标。其他启动器的批量导入仅使用本地资源。
- **网页抓取限制（`crates/raptim-core/src/platform/web_icon.rs`）**：仅接受 `http`/`https`，严格校验 HTTP `2xx` 响应（拒绝 404 错误页或门户页返回的图片/HTML），页面大小上限 256 KiB、图片下载上限 1 MiB、入库上限 200 KiB、单网址总预算 10 秒、尺寸限制 16 px – 4096 px（输出经 WIC 缩放编码为最长边 ≤ 128 px PNG）。
- **路径输入、网址净化与日志脱敏**：`Target::validate()` 拒绝空字符、超长字符串、脚本、内嵌数据和 `file:` 等受限协议及裸相对路径（允许驱动器绝对路径、UNC、同盘根相对 `\...` 与显式 `.\` / `..\` 相对路径）；`normalize_url()` 与 `Target::Url::validate()` 共同拦截空白、控制字符及 `"`、`<`、`>`、`\`，`launch_with_cursor_screen()` 在调用 `ShellExecuteExW` 前复核链接，网页域名通过 Win32 IDN 规范化。日志模块（`crates/raptim-core/src/diagnostics.rs`）按原始、长路径前缀与规范化变体由长到短依次替换用户主目录与数据目录为 `<用户>` / `<数据目录>`，即使 `--data-dir` 为主目录祖先路径也不会破坏脱敏。
