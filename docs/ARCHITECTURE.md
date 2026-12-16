← 返回 [README](../README.md) · **简体中文** | [English](en/ARCHITECTURE.md)

# 技术架构

本文说明 Raptim 的模块分层、并发与事件模型、SQLite 存储设计、Windows 平台集成以及安全与兼容边界。操作说明见 [使用指南](USAGE.md)，构建与验证见 [开发与构建](DEVELOPMENT.md)。

- [仓库布局与模块职责](#仓库布局与模块职责)
- [线程与事件模型](#线程与事件模型)
- [核心启动与唤出时序](#核心启动与唤出时序)
- [数据存储与兼容边界](#数据存储与兼容边界)
- [菜单树与命令路由](#菜单树与命令路由)
- [显示策略与保护状态机](#显示策略与保护状态机)
- [窗口管理与渲染桥接](#窗口管理与渲染桥接)
- [单元测试分布](#单元测试分布)
- [安全与网络边界](#安全与网络边界)

## 仓库布局与模块职责

Raptim 为单 crate 工程，核心纯逻辑与平台/存储基础设施集中在库目标 `raptim`（`src/lib.rs` 统一调用 `slint::include_modules!()`），UI 装配与交互状态由二进制入口及子模块驱动。

```mermaid
---
config:
  htmlLabels: false
  flowchart:
    wrappingWidth: 240
---
flowchart TB
  UI["ui/app.slint · ui/chrome.slint<br/>Slint 1.18.0 Fluent 界面 · 全局 I18n"]
  subgraph BIN["应用层 · src/main.rs 与应用子模块"]
    APP["main.rs<br/>主循环 / 窗口停靠与生命周期"]
    MODS["app_editor · app_events · app_input<br/>app_session · app_settings<br/>app_tools · ui_commands"]
    APP <--> MODS
  end
  subgraph LIB["核心库 · src/lib.rs"]
    CORE["model · storage · paths · search<br/>icons · i18n · menus · policy<br/>docking · gestures · hotkey<br/>importing · launch · session<br/>commands · diagnostics · windowing"]
    PLAT["platform/windows_impl.rs<br/>autostart · dialogs · discovery<br/>drop_target · fluent_menu · frame_clock<br/>hotkey_worker · launch_monitor · mouse_hook<br/>protection · release_check · shell_actions<br/>tray · web_icon"]
    CORE --> PLAT
  end
  DB[("raptim.db<br/>SQLite WAL<br/>error-log.txt<br/>protection-log.csv")]

  UI <-->|"Slint 模型与回调"| APP
  MODS --> CORE
  CORE --> DB
  PLAT ~~~ DB
```

| 路径 | 职责 |
| --- | --- |
| `src/lib.rs` | 导出 18 个核心/平台模块并集中展开 `slint::include_modules!()` |
| `src/main.rs` | 启动参数解析、单实例接入、`App` 状态机、语言热切换（`apply_language`）、全局界面缩放同步（`apply_ui_scale` / `step_ui_scale`）与 500 ms 常规巡检 |
| `src/app_editor.rs` | 添加/编辑窗口会话生命周期、实时校验非关联子分类、所有浮层打开时阻断后台保存、网址校验后再抓取网页图标及未保存保护 |
| `src/app_events.rs` | 后台工作线程、原生钩子与 UI 线程之间的强类型事件分发（`AppEvent`，含 `StepUiScale` / `ScaleChanged` / `DockDpiChanged` / `DockMonitorSync` / `EvaluateProtection`、带 `epoch`/`generation` 校验的 `LinkedFolderScanned` 及 `NativeSignal::DisplayChanged` / `SessionEnding` 处理） |
| `src/app_input.rs` | winit 事件钩子、`ScaleFactorChanged` 有效缩放与 `inner_size_writer.request_inner_size` / `dpi_changed_physical_size` 重算（贴边收起或滑动时屏蔽邻屏 DPI 污染并转为 `DockMonitorSync`）、OS 脏区消费、IME 组合态保护、拖拽防误触与键盘导航（受 `non-grid-control-focused` 约束不劫持非网格焦点控件，`Delete` 跳过只读镜像项） |
| `src/app_session.rs` | 贴边保护恢复（统一经 `restore_dock_collapsed`）、外部拖放注册与 `ExternalDrop::BrowserUrl` 入口、多尺寸 `(id, edge)` 可见带图标刷新（网格与搜索 24 DIP 并存）、`save_window` 生命周期相位（`can_save_window_phase` 跳过 `Hidden`/`ProtectedSuspended`）与极小/瞬态几何保护（基于 `DockAnchor` 持久化）、树形目标选择与批量整理 |
| `src/app_settings.rs` | 设置窗口按需创建（`initial_child_logical_size` 阻尼预缩放）、单字段 typed 回调（`set-bool-setting` / `set-int-setting`）、统一幂等运行时协调器 `reconcile_settings`（含列表/紧凑/图标尺寸变更网格重建，供备份恢复复用）、独立 `save_always_on_top` 持久化、双语 `notice_items`、托盘提示回退、配置原子回滚及录制期暂停热键与鼠标钩子联动 |
| `src/app_tools.rs` | 已安装软件扫描导入、失效项目巡检与就地重定位 |
| `src/ui_commands.rs` | 右键/「更多」菜单上下文快照、命令路由、删除分类后同步重载 `settings` 并清理关联文件夹运行态，以及路径转换预览 |
| `src/i18n.rs` | `Locale::{ZhCn, EnUs}`、无锁 `ACTIVE_LOCALE`、BCP-47 标签解析与运行时 `t()` 双语文案查找 |
| `src/model.rs` | 八类 `Target`（新增 `SystemAction` 42 项原生系统动作与 `Keystroke` 模拟快捷键）、网址归一化与非法字符拦截（`normalize_url` / `Target::Url::validate`）、`Entry`（base64 图标字段）、界面缩放精细步进（`UI_SCALE_STEP_PERCENT = 5` / `step_ui_scale_percent`）、`Settings`（含 `hotkey_enabled` / `pin_shortcut_enabled` / `pin_shortcut` / `wheel_switch_tabs` / `hide_category_rail` / `hot_corner_enabled` / `hot_corners` / `hot_corner_delay_ms` / `summon_position` / `middle_click_summon` / `middle_click_long_press` / `edge_reveal_delay_ms` 与 `effective_edge_hide` / `effective_summon_position` 兼容映射）与 `Export` |
| `src/storage.rs` | SQLite 读写、WAL 事务管理、`DEFERRED` 快照 `PRAGMA data_version` 与覆盖索引 `dup_key` 校验、元数据懒加载与批量读图标（`take_initial_state` / `entries_meta` / `icon_bytes_batch`）、`save_settings` `IMMEDIATE` 事务保留权威 `linked_folders` 与 `save_collection` 升格分组清理、`FolderSyncReport::updated` 元数据更新计数、`save_always_on_top` 独立置顶持久化、`validate_settings`（含 `summon_position <= 2` 与 `edge_reveal_delay_ms <= 1000`）及 SQLite 备份和旧 JSON 恢复校验（含 `hot_corner_enabled` 折叠迁移） |
| `src/paths.rs` | 基准路径规范化、长路径前缀剥离、零分配绝对路径/展示路径格式化与同盘相对/盘根相对（`\...`）转换 |
| `src/search.rs` | 基于 `pinyin`（无声调）的懒初始化增量搜索索引（单分配 NUL 字符区、惰性 `OnceCell` ID 索引、`u64` 指纹与 `query_filtered`），支持多词、全拼、首字母与驼峰匹配 |
| `src/icons.rs` | 128 px `Lanczos3` 入库编码、1:1 物理显示目标（`target_physical_edge`，保留 `decode_bucket` 兼容）、预乘 Alpha `Rgba<u16>` 重采样（>2× 降采样 `Lanczos3`，其余 `CatmullRom`）与 `36×36` 拖拽缩略图、惰性多线程解码池、单调 `generation` 防 ABA 及多尺寸 `(id, edge)` 16 MiB LRU 缓存 |
| `src/menus.rs` | 纯数据双语菜单树（`tree` / `tree_for_locale`）与区域归属校验（`region`） |
| `src/policy.rs` | 全屏/严格应用保护决策、`DisplayPolicy` 延迟释放状态机、`AutoHideGuard` 三域分流（`blocks_edge_auto_collapse` / `blocks_focus_loss_hide` / `blocks_launch_hide`）、`hotkey_enabled()`（非 `Strict`）、`ShowSource`（含 `MiddleClick` / `HotCorner`）与单调 `ticket` |
| `src/docking.rs` | `DockAnchor` 单一停靠真值、边缘与四角防误吸（`dock` / `dock_at_drag_end`）、拖动脱离阈值（`DRAG_THRESHOLD_DIP`）、双轴过伸（`DOCK_OVERHANG_DIP`）、视觉露边与 DPI 感应带解耦（`reveal_hotzone` / `hotzone_thickness_px`）、`should_reveal_edge` 悬停/按键抑制判定、临界阻尼动画与收起外观状态 |
| `src/gestures.rs` | `DragGuard`（180 ms / 12 DIP）与 `CompositionGuard`（IME preedit 游标区判定） |
| `src/icons/system.rs` | 以 `SystemAction` 映射内嵌的 Lucide SVG，在界面线程缓存。内置图标不写入 SQLite；项目的自定义图标优先，清空后恢复当前功能的默认图标。 |
| `src/hotkey.rs` | 全局热键、窗口内临时固定快捷键与模拟按键解析校验及扩展虚拟键判定。快捷键项目由 `KeystrokeInput` 在修饰键按钮、主键文本与存储的组合键之间转换，沿用 `parse_keystroke` 校验，不安装键盘钩子。 |
| `src/importing.rs` | 外部拖入文件路径展开、结构化 `ExternalDrop::BrowserUrl`（保留 `text/x-moz-url` 含点号/`#` 标题）与文本网址批量构造 |
| `src/launch.rs` | 启动错误分类映射（`LaunchError`）与可重定位性判定 |
| `src/session.rs` | 本机窗口状态（`WindowState`）、主窗口显式生命周期状态机（`MainWindowPhase` / `DragState`）、分段瀑布流/网格预切行模型与跨段键盘导航（`GridLayout` / `GridNav`）、搜索范围、交互轮询间隔与 `NoticeQueue` |
| `src/commands.rs` | 路径转换预览与集合排序命令封装 |
| `src/diagnostics.rs` | 常开 `error-log.txt` 与按需 `protection-log.csv` 写入、路径脱敏与半段截断 |
| `src/windowing.rs` | Slint 1.18.0 软件渲染脏区刷新桥接、分层界面缩放计算与应用（`ACTIVE_UI_SCALE_PERCENT` / `ScaleMode` / `settings_scale_ratio` `0.80` 阻尼 `[0.84, 1.40]` / `initial_child_logical_size` / `dpi_changed_physical_size` / `work_center_position` / `effective_scale_factor_for_mode` / `menu_scale_factor` / `dropdown_scale_ratio` / `reconcile_base_logical` / `sync_logical_size` / `clamp_to_work_area` / `apply_window_scale_with_mode` / `ChildScale` / `cursor_position`）、Tooltip 外框剥离与子窗口焦点交还 |
| `src/platform/windows_impl.rs` | Win32 HWND 子类化、DWM 属性、显示器原生缩放与最小物理尺寸更新（`os_scale_factor` / `monitor_work_and_scale_at` / `move_to_cursor_screen` / `launch_with_cursor_screen` / `any_mouse_button_down` / `set_min_physical_size`）、单实例命名事件、原生剪贴板、窗口几何及子模块（含 `launch_monitor` / `mouse_hook` / `dialogs` / `tray` 等）统一重导出 |
| `ui/app.slint` · `ui/chrome.slint` | Fluent 风格主窗（静态最小尺寸 `320px × 360px`）、编辑窗、设置窗（呼出与隐藏新控件）、`ModalScrim` 焦点围栏与 `MainWindow.non-grid-control-focused` 导出、公共组件、像素整数对齐字号（`12px`/`13px`/`14px` 与 `round(...) * 1px`）、全局 `I18n`（动态切换 `Segoe UI` / `Microsoft YaHei UI`）与 `Theme` 分层缩放令牌（`ui-scale` / `popup-scale` / `tooltip-scale` / `hairline` / 同心圆角） |
| `build.rs` · `.cargo/config.toml` | 编译期注入清单/图标资源、`RAPTIM_RUST_VERSION` 及裁剪 SQLite 非必需扩展 |

## 线程与事件模型

应用采用单 UI 线程持有全部可变业务状态（`Rc<RefCell<App>>`），所有阻塞 I/O、Shell 枚举、全局消息泵与定时器均在独立后台线程运行，并通过 `EventSink`（`std::sync::mpsc::Sender<AppEvent>` + `Weak<MainWindow>::upgrade_in_event_loop`）异步投递回 UI 线程：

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
    TRAY["tray<br/>托盘点击与原生菜单"]
    FG["ForegroundWatch<br/>WinEvent 前台窗口<br/>与显示变化"]
    INST["Instance<br/>按数据目录哈希隔离命名事件"]
    FC["FrameClock<br/>高分辨率 WaitableTimer<br/>+ DWM 时序"]
    ICON["Icons / WebIcon / Discovery<br/>Shell 提取 · WinHTTP<br/>失效巡检"]
  end

  SINK["EventSink<br/>mpsc + flush_events"]
  UI["UI 主线程 (App)<br/>Slint winit 事件循环<br/>SQLite 读写"]

  HK & MH & TRAY & FG & INST & FC -->|"NativeSignal + ticket"| SINK
  ICON -->|"AppEvent (epoch 校验)"| SINK
  SINK --> UI
```

- **单调防过期与非丢弃唤醒机制**：`EventSink` 使用 `SeqCst` 原子标志合并冗余唤醒并在 UI 借用冲突时以零延迟定时器重试（不丢弃排队事件）。来自平台监视的异步 `NativeSignal` 若可能产生窗体显示副作用，会携带调度当时的 `policy.ticket()`，进入 UI 线程后若保护等级或旁路状态已变更即直接丢弃。图标回填、应用图标提取、软件发现与失效检查同样绑定 `data_epoch` / `icon_epoch` / `editor_generation` / `discover_generation`，关联文件夹扫描按 `data_epoch` 与单调递增的分类代际 `linked_sync_gen` 校验（换绑、取消关联、删分类或恢复时立即失效旧代际），防止过期回调误清 `linked_sync_inflight` 或污染当前界面。
- **惰性鼠标中键钩子、同步确认与防冲突拦截（`src/platform/mouse_hook.rs`）**：`MouseHook` 仅在首次启用中键呼出时惰性创建 `edge-mouse-hook` 工作线程（`128 KiB` 栈），在其独立的 Win32 `GetMessageW` 消息循环上安装全局 `WH_MOUSE_LL` 钩子；配置同步支持 `configure_checked` 同步确认 `SetWindowsHookExW` 结果并维护原子 `installed` 状态（失败不污染缓存，下次保存或恢复时自动重试），当关闭该功能、正在录制热键或进入 `Protection::Strict` 时立即 `UnhookWindowsHookEx`、清理计时器并重置状态。`hotkey_worker::Hotkey` 同样在注册冲突时保留旧生效绑定并在关闭后清空尝试标记，确保重新启用或解除严格保护后能重新注册。`mouse_hook_proc` 读取线程局部 `HOOK_STATE` 并以纯状态机 `MiddleClickMachine` 决策，跳过自身 `RAPTIM_REPLAY_MAGIC` 与 `LLMHF_INJECTED` 注入输入，在 `WM_MBUTTONDOWN` 按下时识别目标窗口 `TargetKind`（`OwnWindow` / `DesktopOrTaskbar` / `ElevatedApp` UIPI 检测 / `OtherApp`）并应用 `middle_click_scope`（全局或仅桌面与任务栏）：
  - **拦截长按模式**（默认）：除 UIPI 保护的高完整性进程 `ElevatedApp` 直接透传外，立即吞掉按下（`LRESULT(1)`）并在工作线程以世代计数启动 `240 ms` `SetTimer`；按住满 `240 ms` 且位移 ≤ `6 px` 时直接发送 `MOUSE_HOOK_TRIGGER` 并吞掉后续 `WM_MBUTTONUP`（浏览器全程无自动滚屏与关标签冲突）；若未到期松开或出现超过 `6 px` 位移/滚轮/左右键/修饰键取消，则立即停止计时器并通过带 `RAPTIM_REPLAY_MAGIC` 标记的 `SendInput` 回放完整点击或按下事件。
  - **单击模式**：按 `6 px` 位移与 `600 ms` 时限识别单击；若光标在自身窗口、桌面或任务栏则吞掉按键对避免点穿，普通应用内透传放行；所有触发均投递 `NativeSignal::MiddleClickSummon` → `toggle_summon_visibility(ShowSource::MiddleClick)` → `DisplayPolicy::allows` 门控。
- **低功耗空闲与动画调度**：
  - 主窗口、设置与编辑窗口全部隐藏且保护态为 `Normal` 时，500 ms 常规评估停止轮询（`should_poll_tick` 返回 `false`），后台完全零轮询等待系统唤醒信号。当 `ForegroundChanged` 或 `DisplayChanged` 在 120 ms 冷却窗口内密集到达时，`evaluate_suggested()` 会装填单次尾部防抖定时器 `eval_debounce_timer`（投递 `AppEvent::EvaluateProtection`），避免轮询停机期间丢失快速切换进入严格/全屏游戏的保护判定。`protection::display_proc` 亦将携带 `SPI_SETWORKAREA` 的 `WM_SETTINGCHANGE` 路由为 `NativeSignal::DisplayChanged`，使任务栏自动隐藏、改高或移边能即时刷新停靠工作区。
  - 悬停探测定时器在界面线程暂时忙碌时保留下一次检测机会。窗口滑动或收纳时，根据展开位置确定停靠屏幕和感应带。允许唤出后若 Windows 仍将原生窗口标记为隐藏，则重新显示窗口。
  - 贴边收纳态使用 `collapsed_probe` 检测鼠标与停靠揭示带的距离：鼠标位于 96 px 接近带（`APPROACH_MARGIN_PX`）外时降频至 **32 ms**，进入接近带内恢复 **16 ms**；展开触发在 `tick_window` 与 `collapsed_probe` 两处统一经过 `docking::should_reveal_edge` 校验驻留时间（`edge_reveal_delay_ms`，默认 `120 ms`）并结合 `platform::any_mouse_button_down()` 与 `drop_hover` 抑制按键拖拽期间误展开；未贴边失焦淡出期间为 **8 ms**。收纳态复用 500 ms 巡检校准工作区和感应带。
  - `Edge` 保留左、右、上编号 `0–2`，左上、右上、左下、右下使用 `3–6`。停靠态由 `MainWindowPhase` + `DockAnchor` 统一维护（区分 `Hidden { last_dock }`、`Floating`、`Docked { anchor, collapsed, waiting_hover_after_protection }`、`ProtectedSuspended { resume_anchor, last_dock }`），视觉露边宽度统一遵循设置值（`1–12 px`），悬停感应带则经 `reveal_hotzone` 独立按 OS DPI 保证下限（四边 `>= 4 OS-DIP`、四角 `>= 14 OS-DIP` 且裁切在目标屏幕工作区内）。`tray.rs` 同步监听 `WM_ENDSESSION` 触发 `NativeSignal::SessionEnding` 在关机/注销前即时落盘窗口与停靠锚点。沿用贴边的 `EdgeHover` 策略与延迟，不启用全局鼠标钩子。旧配置中的独立角落触发字段仅供读取兼容。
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
  participant UI as UI 主线程 (App)
  participant INST as Instance · 命名事件
  participant STORE as Store (SQLite)

  CLI->>INST: 按 data_dir 哈希获取互斥锁
  alt 已有实例运行
    INST->>UI: 唤醒命名事件<br/>SecondaryInstanceSummon
    CLI-->>CLI: 直接退出新进程
  else 首个实例启动
    UI->>STORE: Store::open + ensure_categories
    STORE-->>UI: take_initial_state() 返回已校验元数据及图标存在标记
    UI->>BG: 启动 Hotkey / Tray<br/>ForegroundWatch / FrameClock
    alt --silent 且已停靠并开启贴边
      UI->>UI: 无焦点恢复露边收纳态
    else 常规启动
      UI->>UI: DisplayPolicy::allows(Startup)<br/>门控后显示并标全帧脏区
    end
    UI->>BG: 仅针对非 Url 空图标项目<br/>发起后台 Shell/App 图标回填
    BG-->>UI: BatchIconsReady<br/>save_icon + 就地更新可见带
  end
```

## 数据存储与兼容边界

业务数据与设置保存在数据目录的 `raptim.db`（开启 `WAL`、`synchronous = FULL`、`foreign_keys = ON`，`busy_timeout = 2s`）。

### SQLite 表结构

| 表名 | 字段与用途 |
| --- | --- |
| `collections` | `id`, `parent_id`（外键自引用 `ON DELETE RESTRICT`）, `name`, `position` |
| `entries` | `id`, `collection_id`, `payload`（不含图标的条目 JSON）, `position`, `icon BLOB`, `dup_key TEXT` |
| `settings` | 单行配置表（`id=1`），存储 `Settings` JSON（含 `language`、`ui_scale_percent`、`hotkey_enabled`、`summon_position`、`middle_click_summon`、`middle_click_long_press`、`middle_click_scope`、`edge_reveal_delay_ms`、`linked_folders` 子分类文件夹镜像绑定等）；保持 `user_version = 2` / `format_version = 2` 不变，缺失字段按默认值补齐（并通过 `effective_summon_position()` 向后兼容旧版 `summon_at_cursor`），拒绝未知字段 |
| `local_state` | 单行本机状态表（`id=1`），存储窗口坐标、尺寸、显示器名、贴边方向、`always_on_top`、最后分组/分类和瀑布流折叠分类 ID。快照包含本表，恢复时清空与原库 ID 绑定的折叠状态 |

最近使用仅在进程内保存最多 10 个项目 ID。单项、批量及失效移除通过同一 `IMMEDIATE` 事务将原记录、位置和图标存入 SQLite 连接的 `TEMP` 表，再删除原记录。撤销时校验原分类与目标冲突，遇到 ID 已被占用则重新分配。仅保留最近一次移除，8 秒后清除。临时表不进入在线备份，持久化 schema 仍为 v2。

### `dup_key` 统一去重与索引设计

1. **写入时物化**：`dup_key` 由 `Store::storage_key` 统一将目标按数据库目录转为绝对路径后计算 `Target::duplicate_key()`（网址保留路径与查询大小写，`Program` 包含路径、参数、工作目录、提权标志与打开方式，`Shortcut` 包含路径与打开方式），从而让相对路径与指向同一文件的绝对路径归一化到同一个键。
2. **全写入路径收敛**：新增、编辑保存、拖入、批量移动/复制、**重新定位与路径转换（`update_targets_checked`）** 以及恢复前预检均共用 `storage_key` / `slots_of` / `first_clash` 判定。
3. **普通索引而非 `UNIQUE`**：`entries_collection(collection_id, dup_key)` 刻意保持普通非唯一索引而不加 `UNIQUE` 约束。原因有两点：其一，`batch_entries` 在事务内逐行改写或交换条目时可能出现短暂合法中间态，`UNIQUE` 会抢先中止事务并把可读中文错误变成不透明回滚；其二，保证数据库中已有历史重复记录时仍能正常打开，系统遵循「只防新增、不改已有撞车对」原则。

### SQLite 备份与旧 JSON 恢复

- `src/storage/backup.rs` 使用 Online Backup API 备份只读事务的快照。恢复预检持有读事务直至确认或取消，按目标目录校验去重键。确认后逐条读取图标并在目标库的同一事务中替换业务数据；旧 JSON 在 `PreparedRestore::open` 与 `Store::replace_library` 中均将遗留 `hot_corner_enabled` 折叠进 `edge_hide` 后再落库。
- `Store::save_settings` 在 `IMMEDIATE` 事务内保留数据库权威 `linked_folders` 并按现存子分类（`parent_id IS NOT NULL`）过滤，防止删除关联子分类后内存旧设置回写悬空引用；`Store::save_collection` 在将子分类升格为顶层分组时同步裁剪其关联记录，`on_finish_delete` 则重载 `settings` 并清理关联同步运行态。`sync_linked_folder_entries` 通过 `FolderSyncReport::updated` 计入仅元信息变更（如文件名大小写改名或 `relative_paths` 切换），驱动界面及时刷新。
- 旧 JSON 格式固定携带 `format_version = 2`，`Entry.icon` 使用标准 Base64 字符串（相比整数数组约 3.6 字符/字节降至 1.33），结构体均启用 `#[serde(deny_unknown_fields)]`。
- 打开数据库时校验内部 `PRAGMA user_version == 2` 与预期表结构；若遇到无法识别的库文件或非空不兼容表结构，直接返回明确中文错误并保持原文件字节零修改，不做静默迁移或覆盖。

## 菜单树与命令路由

应用上下文菜单由纯数据模块 `raptim::menus` 与平台自绘层协作完成：

- `raptim::menus::tree(kind, &MenuContext)` 根据菜单类型（`0` 标题栏「更多」、`1` 项目、`2` 分组、`3` 分类、`4` 空白区）构建菜单项树与图标字形（禁用 `DEFAULT_ICON = '\u{e8a5}'` 漏配）。
- `raptim::menus::region(kind, command)` 与 `src/ui_commands.rs` 双向核验命令号归属（`Region::{Manage, App, Item, Collection}`）。`MANAGE` 段（批量入口 `BATCH_BASE = 30` 与新增/视图/排序 `VIEW_BASE = 40..=52`，空白区在关联文件夹分类下额外提供刷新/打开 `53..=54`）在空白右键与「更多」间共享一份构建与分发逻辑。
- `platform::fluent_menu` 使用 Win32 Owner-Draw 弹出菜单按屏幕物理坐标呈现自绘图标、浅深色主题、`Segoe UI`/`Microsoft YaHei UI` 自适应字体与悬停圆角；内容字号与行高采用锚定 OS DPI 的阻尼缩放（`windowing::menu_scale_factor`），边框与分隔线厚度保持 OS DPI 比例，分隔线设置 `MFT_OWNERDRAW | MFT_SEPARATOR`（省略 `MIIM_STRING`）以确保 `TrackPopupMenuEx` 在键盘上下方向键与鼠标交互中自动跳过；系统负责菜单模态跟踪与多级子菜单翻转；「Windows 原生菜单」单独经 Shell `IContextMenu` / `IContextMenu2` / `IContextMenu3` 弹出。

## 显示策略与保护状态机

所有主动或被动的显示请求都必须经过 `DisplayPolicy::allows(source, ticket)` 闸门：

- **五级优先级判断（`policy::decide`）**：
  1. `bypass == true`（本次运行暂停游戏勿扰）→ `Normal`
  2. `strict_rule == true`（前台进程命中严格保护程序列表）→ `Strict`
  3. `auxiliary_open == true`（设置/编辑/内联改名/文件对话框已打开）→ `Normal`
  4. `fullscreen_geometry`、系统通知为 `PresentationMode`，或系统通知为 `RunningD3dFullScreen` 且前台未识别为普通最大化窗口 → `Fullscreen`
  5. 其余情况 → `Normal`
- **防抖、保护恢复与三域自动隐藏门控**：保护升级立即生效并递增 `generation`（失效旧 `ticket`）；保护降级/解除时，同一候选状态需持续满足延迟（存在 `QUNS_BUSY` 信号时 3000 ms，否则 900 ms）；后台零轮询态收到 120 ms 冷却期内的前台/显示信号时由 `eval_debounce_timer` 尾部补评。`MainWindowPhase::ProtectedSuspended` 在进入保护前窗口可见且未固定、或 `--silent` 启动即命中保护且有有效停靠记录时保存 `DockAnchor`，保护解除后与 `--silent` 共用 `restore_dock_collapsed` 路径，通过 `show_without_activation` 恢复边缘收纳态而不抢焦点。窗口自动隐藏由 `AutoHideGuard` 分三域控制：`blocks_edge_auto_collapse()` 保护辅助窗/搜索/多选/拖放/图钉，`blocks_focus_loss_hide()` 保护辅助窗/多选/拖放/图钉（允许搜索态失焦自动收起并关闭搜索浮层），`blocks_launch_hide()` 仅阻挡编辑/设置/文件框/图钉，确保在搜索、最近使用或主视图点击启动项目时「打开项目后隐藏」能于执行前即时生效（贴边态滑回边缘，浮动态隐藏到托盘，启动失败再经 `DisplayPolicy` 重显）。对于需要交出前台焦点的 `Target::Keystroke` 及 `SystemAction::needs_hide_before_run()`，未固定贴边态会先记录 `restore_dock_after_launch` 并调用 `hide_all()` 立即释放 Win32 前台窗口，启动成功后再经 `DisplayPolicy::allows(ShowSource::Restore, ticket)` 门控无焦点恢复贴边收纳条；工作线程 `send_keystroke_target()` 在等待超时后若非全局媒体/壳层键且前台进程仍为自身 PID，则直接返回 `LaunchError` 而不向自身注入 `SendInput`。

## 窗口管理与渲染桥接

- **Slint 1.18.0 渲染桥接与全局缩放（`src/windowing.rs`）**：
  - 精确锁定 `slint` / `i-slint-core` / `slint-build = "=1.18.0"`。在 Windows 下，winit 软件渲染表面在窗口隐藏再重显或切换分层属性后可能复用了已清空的像素缓冲，因此通过 `WindowInner` + `mark_dirty_region` 在显示、缩放、DWM 合成/DPI 变化及 `WM_PAINT` 时同步补标逻辑脏区。
  - 全局界面缩放采用**主界面与设置/瞬态浮层分层缩放**设计：原子状态 `ACTIVE_UI_SCALE_PERCENT`（`80%–175%` 校验范围，UI 精细调节 `80%–150%` 步进 `5%`）经 `effective_scale_factor_for_mode(os_scale, percent, work, mode)` 计算有效缩放因子（自动适配当前显示器工作区，避免大档位把最小布局顶出屏幕），派发 Slint `ScaleFactorChanged` 后同步关闭过期弹出层并显式派发 `WindowEvent::Resized`（`sync_logical_size`），确保工作区贴边限幅时逻辑几何不滞后；各窗口通过 `reconcile_base_logical` 保留未被工作区裁切的基线逻辑尺寸（同时拦截 `work < 160` 或 `rect < 100` 等极小/最小化瞬态几何，与 `app_session::save_window` 协同防止状态污染），使放大后切回默认档位无损还原。其中主窗口与编辑窗口按 `ScaleMode::Full` 跟随用户缩放比例，设置窗口按 `ScaleMode::Damped` 自动衍生锚定系统 DPI 的 `0.80` 阻尼缩放曲线（`settings_scale_ratio`，限幅 `0.84×–1.40×`，无独立手动参数），并在 `create_settings` 时即以 `initial_child_logical_size` 预置初始逻辑尺寸避免首次呈现时以 100% 闪烁；`sync_theme_scale_for` 中仍以全局缩放比例计算设置窗内下拉弹层与提示缩放以避免双重阻尼。对于瞬态浮层，`platform::fluent_menu` 与 `HintSurface` 锚定系统原生 DPI 并施加阻尼（`menu_scale_ratio` `0.45` 阻尼，相对 OS DPI 限幅在 `0.92×–1.24×`），`SettingsSelect` / `ScrollSelect` 下拉弹层采用 `dropdown_scale_ratio`（`0.70` 阻尼，限幅 `0.92×–1.35×`）并支持按视口自动向上翻转与右对齐（长列表由 `ScrollSelect` 提供滚动回退）；`Theme.hairline` 与 `chrome-ratio` 将主要分割线/浮层描边稳定在 1 OS-DIP、将大卡片圆角与阴影压回 DWM 8 DIP 同心视觉边界，窄窗下的设置页同步启用紧凑双行排布；若外部显式设置 `SLINT_SCALE_FACTOR` 环境变量则尊重外部覆盖。
  - **窗口防回缩、无边框创建与跨 DPI 一致性（`ui/app.slint`、`src/app_input.rs`、`src/windowing.rs`、`src/main.rs`）**：Slint winit 窗口创建钩子显式设置 `.with_decorations(false)`，消除首次初始化前 Win32 非客户区装饰带来的坐标/尺寸偏移；`MainWindow` 使用静态 `min-width: 320px; min-height: 360px;` 避免停靠切换时 `layout_constraints()` 触发逻辑尺寸回缩；`windowing::show_with_clamp(window, false)` 避免已停靠满高窗口重显时被强制裁回工作区。`app_input` 在收到 `WindowEvent::ScaleFactorChanged` 时，若主窗口正处于贴边收起或滑动中则不采用邻屏 DPI，而是派发 `AppEvent::DockMonitorSync` 重新按停靠锚点对齐；浮动或展开态则结合 `dpi_changed_physical_size` 调用 `inner_size_writer.request_inner_size`、`sync_logical_size` 与 `set_min_physical_size`。`move_clipped` 与 `sync_dock_overhang_force` 统一读取 `platform::outer_size_of` / `platform::geometry` 实时 HWND 尺寸而非滞后的 `window.size()`；`NativeSignal::DisplayChanged`（含 `SPI_SETWORKAREA`）驱动 `sync_dock_geometry_with()`，当工作区、原生 DPI 或有效缩放漂移（`scale_drifted`）时统一转交 `reconcile_dock_monitor_scale()` 同步 Slint 缩放、物理尺寸、`Theme` 与图标，不再因 0 px 坐标漂移误清除停靠态。原生文件/文件夹选择框打开期间（`file_dialog_open()`），`wants_topmost()` / `child_topmost()` / `apply_main_topmost()` 暂时降下主窗与可见设置/编辑窗的 Win32 `WS_EX_TOPMOST`，待对话框确认或取消后再恢复，避免置顶窗口遮挡无主文件对话框。
  - **模态焦点围栏与输入边界（`ui/app.slint`、`ui/chrome.slint`、`src/app_input.rs`、`src/app_editor.rs`、`src/main.rs`）**：主窗口与编辑窗口的全部模态浮层均由 `ModalScrim` 围栏管理并在打开时自动获取初始焦点；`MainWindow` 导出 `non-grid-control-focused` 属性，使 `app_input.rs` 的前置键盘拦截在焦点位于导航项、瀑布流分组头、搜索筛选控件或工具栏/批量按钮时放行 `Enter`/`F2`/`Delete`、搜索方向键与无修饰键的固定快捷键，同时 `on_add`/`on_edit`/`launch_entry`/`save_editor` 均强制校验遮罩/浮层门控。
  - **图标与文本锐度管线（`src/icons.rs`、`src/app_session.rs`、`src/main.rs`、`ui/chrome.slint`、`ui/app.slint`）**：`update_visible_icons` 与 `display_item` 通过 `icons::target_physical_edge` 按逻辑尺寸与窗口缩放比计算 1:1 目标物理边长（网格 `26/34/44` DIP、常规列表 `24` DIP、紧凑列表 `18` DIP、搜索结果 `24` DIP）；`downscale_for_display` 与 `resample_premultiplied` 将解码图转入预乘 Alpha `Rgba<u16>` 空间后重采样（降采样超过 2× 时使用 `Lanczos3`，其余含轻度放大使用 `CatmullRom`，`36×36` 拖拽缩略图复用同一重采样器），消除非预乘缩放导致的边缘暗边与半透明锯齿；`icons::Cache` 以 `(id, edge)` 为键缓存并维护 `16 MiB` LRU 上限（最多追踪 256 个可见 `(id, edge)` 对），使主网格与搜索列表的不同尺寸图标并存而不互相淘汰。界面字体同步消除分数像素：`ui/chrome.slint` 将 `popup-font`、`tip-font`、`tip-title-font` 通过 `round(...) * 1px` 对齐整数像素并将 `SettingRow` 描述设为 `12px`，`ui/app.slint` 将所有 `11.5px`/`12.5px`/`14.5px` 统一收敛为 `12px`/`13px`/`14px`，防止软件渲染器出现不均裁切。
  - **热键/中键呼出与目标程序光标屏幕启动（`src/windowing.rs`、`src/platform/windows_impl.rs`、`src/platform/launch_monitor.rs`、`src/main.rs`）**：通过 `ShowSource::Hotkey` 或 `ShowSource::MiddleClick` 唤出主窗口且无辅助窗口/拖拽/改框时，若主窗口当前处于贴边态（或带着已记忆停靠锚点从托盘唤出且开启了 `edge_hide`），保留停靠并直接从原停靠边缘展开；仅在未贴边的浮动窗口下应用 `settings.effective_summon_position()`（`0` 记住上次位置 / `1` 光标所在屏幕居中 / `2` 跟随光标位置），经 `position_main_for_summon` → `platform::move_to_cursor_screen` 查询光标所在显示器工作区与 `GetDpiForMonitor` 原生 DPI，按 `centered_position` 或 `windowing::cursor_position` 定位并钳制在工作区内，混合 DPI 跨屏时同步刷新有效缩放因子与最小物理尺寸。启动外部项目时，主线程采集当前光标坐标传入 `platform::launch_with_cursor_screen` 并在 `SHELLEXECUTEINFOW` 中始终携带 `SEE_MASK_HMONITOR` 指向光标所在显示器；当开启 `launch_on_cursor_screen` 且系统处于多屏环境（跳过最小化/显式提权目标）时，启动前记录可见顶层窗口快照与目标匹配线索，启动后在独立线程 `edge-launch-relocate`（`128 KiB` 栈、`LAUNCH_WATCH_GEN` 防重入并发覆盖、最长 `3.5 s`、遇 `QUNS_RUNNING_D3D_FULL_SCREEN` 立即退出）匹配同 PID、`.lnk` 解析程序、UWP `ApplicationFrameWindow` 子窗口 PID 或文件夹启动对应的 Explorer 新窗，超时则结束监测，剔除系统壳类、无边框溅射窗、全屏窗与 `protected_apps` 进程，通过 `compute_relocated_rect` 按跨屏 DPI 缩放尺寸与工作区比例迁回目标显示器（最大化窗口先 `SW_RESTORE` 再恢复 `SW_SHOWMAXIMIZED`，遇 UIPI 拒绝访问则静默放弃，迁移后约 `180 ms` 校正一次应用自记位置覆盖）。
  - `prepare_tooltips` 在绘制前移除 Slint 1.18 `ToolTipImpl` 外部冗余边框矩形，使全局提示统一由 `HintSurface` 控制表面与紧凑圆角。
  - `close_child` 关闭前台子窗口时先将焦点返还主窗口并刷新重绘，后台关闭则不抢焦点也不唤出已隐藏主窗口。
- **贴边过伸与不重建框原则（`src/docking.rs`、`src/platform/windows_impl.rs`）**：
  - 贴边窗口通过 `DOCK_OVERHANG_DIP = 10.0` 按显示器原生缩放（`os_scale_factor`）将紧贴屏幕边缘一侧的窗口矩形延伸出工作区，配合 Slint `inset-left/right/top` 与按原生 DPI 计算的裁切圆角，确保该侧固定的 8 DIP 系统圆角在整个停靠和滑动过程中始终位于屏幕外，而内侧保留完整系统圆角与阴影。
  - 窗口子类化 `frame_proc` 拦截 `WM_STYLECHANGING` 阻止 winit 重写覆盖 `WS_CAPTION` / `WS_EX_TOOLWINDOW`，并直接接管 `WM_NCHITTEST`（按原生 DPI 提供 `8 OS-DIP` 侧/底边、`6 OS-DIP` 顶边与 `18 OS-DIP` L 形角落缩放命中，按停靠边/收起态动态屏蔽无效边）与 `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` 追踪；缩放期间暂停贴边自动收起与动态矩形回写，松手后基于实时 HWND 坐标提交新尺寸并给予短暂缓冲，贴边展开态还在自由边缘外侧保留 `16 OS-DIP` 防误收起外扩缓冲带。`decorate()` 与 `topmost()` 在每次写入前检查当前 HWND 真实状态（绝不调用会抹除工具窗口属性的 `winit::set_window_level`）；`launcher_window()` 与 `refresh_geometry()` 保留生效中的 `Raptim.EdgeClip` 裁切区（仅显式取消停靠的 `decorate()` 清除区域），停靠展开/对齐路径均在 `move_clipped()`/`animate_edge()` 之前调用 `launcher_window()`/`decorate()`，避免跨屏共享边裁切失效。
- **Shell 子 PIDL 内存安全、快捷方式与 OLE 拖放边界（`src/platform/shell_actions.rs`、`src/platform/drop_target.rs`、`src/platform/windows_impl.rs`）**：
  - Windows 11 上实测 `SHBindToParent` 输出的 `ppidlLast`（`child`）为父级 `ITEMIDLIST` 块内的偏移指针，而非独立堆分配；对其调用 `CoTaskMemFree` 会触发 `STATUS_HEAP_CORRUPTION`。代码中刻意保留父级 `Pidl` 生命周期覆盖整个上下文菜单查询过程，不对 `child` 执行单独释放。
  - `resolve_lnk_file()` 与 `effective_working_dir()` 均展开 `.lnk` 工作目录中的 `%VAR%` 环境变量（无效目录回退到程序父目录）；`create_shortcut_in()` 对 `.url` 类型的 `Target::Shortcut` 直接写出校验后的 `.url` 副本而不交由 `CLSID_ShellLink::IPersistFile::Load`。
  - `drop_target` 在 `DragEnter`/`DragOver`/`Drop` 中空指针保护并按来源 `dwOKEffects` 协商效果（`DROPEFFECT_COPY` → `DROPEFFECT_LINK` → `DROPEFFECT_NONE`，绝不请求 `DROPEFFECT_MOVE`），并将 `text/x-moz-url` 结构化解析为 `ExternalDrop::BrowserUrl { url, title }`。

## 单元测试分布

全仓库共在 **34 个源文件**（`src/` 31 个、`examples/ui_preview/` 3 个）中维护了 **38 个 `#[cfg(test)]` 单元测试模块**（`src/` 35 个、`examples/ui_preview/` 3 个），全部聚焦于不依赖真机图形窗口的纯逻辑与核心不变量：

| 范围 | 模块路径 | 核心验证点 |
| --- | --- | --- |
| 模型、路径与存储 | `src/model.rs`、`src/paths.rs`、`src/storage.rs` | 网址规范化与非法字符拦截、窗口模式参与 `dup_key`、界面缩放档位步进、呼出位置/中键/贴边延迟/目标程序迁屏默认值及 `summon_at_cursor` 兼容映射、无文件系统探测校验、跨盘与相对路径往返、条目 CRUD/查重/覆盖索引/外部 `data_version` 校验/批量读图标、`save_settings` 权威 `linked_folders` 过滤与升格分组裁剪、`FolderSyncReport::updated` 元数据同步、`save_always_on_top` 独立置顶持久化与空态种子、SQLite 快照与旧 JSON 恢复事务（含 `hot_corner_enabled` 折叠）、设置越界拒绝及冲突库兼容打开 |
| 检索、导入与启动 | `src/search.rs`、`src/icons.rs`、`src/importing.rs`、`src/launch.rs` | 全拼/首字母/驼峰/多词与作用域过滤排序、排除文件路径、`target_physical_edge` 1:1 计算、预乘 Alpha 无暗边重采样、多尺寸 `(id, edge)` 缓存并存与 16 MiB LRU 淘汰、单调 `generation` 防 ABA 与队列清理、拖拽文件/`BrowserUrl` 标题保留（点号与 `#` 前缀）与网址分类、OS 错误码映射与可重定位性分类 |
| 双语、菜单、策略与窗口几何 | `src/i18n.rs`、`src/menus.rs`、`src/policy.rs`、`src/docking.rs`、`src/windowing.rs` | BCP-47 语言标签解析与无全局副作用解析、五类双语菜单树命令号唯一性及与 `Region` 双向映射、`bypass`/`Strict`/`Fullscreen` 优先级与延迟降级、`AutoHideGuard` 三域隐藏门控、`ShowSource::MiddleClick` 与 `ticket` 过期过滤、`DockAnchor` 对齐/过伸与阻尼动画、四角防误吸与光标角落停靠、视觉露边与 DPI 感应带解耦、拖动脱离阈值、L 形角落缩放命中与贴边外扩缓冲、`should_reveal_edge` 驻留与按键抑制、物理脏区逻辑坐标转换、阻尼浮层（`0.92–1.24` / `0.92–1.35`）与 `0.84–1.40` 设置缩放、`work_center_position` / `initial_child_logical_size` / `dpi_changed_physical_size`、工作区限幅及 `reconcile_base_logical` 瞬态极小矩形保护 |
| 输入、会话、事件与工具 | `src/gestures.rs`、`src/hotkey.rs`、`src/session.rs`、`src/diagnostics.rs`、`src/app_events.rs`、`src/main.rs` | 180 ms/12 DIP 拖拽防误触与快滑取消、IME preedit 组合状态、热键解析规范化、`MainWindowPhase` 生命周期流转与 `save_window` 相位守卫、120 ms 尾部评估节流与关联扫描代际校验、搜索范围与跨平台 `NoticeQueue` 合并/截断、最长前缀优先日志脱敏与行边界半段截断、`EventSink` 唤醒合并及可打印搜索字符过滤 |
| Windows 原生平台与预览工具 | `src/platform/{discovery,drop_target,fluent_menu,frame_clock,hotkey_worker,launch_monitor,mouse_hook,protection,release_check,shell_actions,web_icon,windows_impl}.rs`、`examples/ui_preview/{main,compose,scenes}.rs` | 已安装软件图标提取与过滤、模拟 `IDataObject` 解析 Unicode/`text/x-moz-url` 与 `dwOKEffects` 协商、`fluent_menu` `MFT_SEPARATOR` 标记、`FrameClock` 帧同步代际、热键冲突保留旧绑定与禁用后再启用重试、目标窗口跨屏 DPI/工作区坐标重映射与类/样式过滤、`MiddleClickMachine` 拦截长按与 `SendInput` 回放状态转换、桌面/任务栏类名识别、6 px 拖动/滚轮/按键/修饰键取消、时间戳回绕与 `MouseHook` 惰性初始化/失败后重试逻辑、全屏/严格保护与 `SPI_SETWORKAREA` → `DisplayChanged` 路由、GitHub Releases 语义版本比对与发布链接校验、`.lnk` `%VAR%` 工作目录展开与 `.url` 快捷方式导出、`<link>` 大小写与 PNG 缩略解析、`ShellExecuteExW` 前网址净化与工作目录回退、子窗口 Z 序与 OS 脏区合并、无头预览 CLI 与窗口画框合成 |

## 安全与网络边界

- **本地优先与按需联网**：除用户显式打开设置关于页点击官网外链或手动点击「检查更新」（只读 `GET https://api.github.com/repos/KHWLGH/Raptim/releases/latest`，响应上限 256 KiB，严格校验返回链接归属本仓库 Releases 命名空间，绝不自动/强制更新，新版本提示不落库且随点击/切页/关窗/15 秒自动消退）、以及对 `Url` 类型项目执行「新增保存 / 外部拖入 / 手动刷新图标缓存」时通过 WinHTTP `GET` 抓取页面图标外，应用不建立任何网络连接；启动阶段对空图标的后台回填明确跳过 `Target::Url`，避免启动暗中联网。
- **网页抓取限制（`src/platform/web_icon.rs`）**：仅接受 `http`/`https`，严格校验 HTTP `2xx` 响应（拒绝 404 错误页或门户页返回的图片/HTML），页面大小上限 256 KiB、图片下载上限 1 MiB、入库上限 200 KiB、单网址总预算 10 秒、尺寸限制 16 px – 4096 px（输出缩放至最长边 ≤ 128 px PNG）。
- **路径输入、网址净化与日志脱敏**：`Target::validate()` 拒绝空字符、超长字符串、非 http(s) 协议及裸相对路径（允许驱动器绝对路径、UNC、同盘根相对 `\...` 与显式 `.\` / `..\` 相对路径）；`normalize_url()` 与 `Target::Url::validate()` 共同拦截空白、控制字符及 `"`、`<`、`>`、`\`，`launch_with_cursor_screen()` 在调用 `ShellExecuteExW` 前亦经 `url::Url::parse` 复核规范化。日志模块（`src/diagnostics.rs`）按原始、长路径前缀与规范化变体由长到短依次替换用户主目录与数据目录为 `<用户>` / `<数据目录>`，即使 `--data-dir` 为主目录祖先路径也不会破坏脱敏。
