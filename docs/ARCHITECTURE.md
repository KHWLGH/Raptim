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
    PLAT["platform/windows_impl.rs<br/>autostart · dialogs · discovery<br/>drop_target · fluent_menu · frame_clock<br/>hotkey_worker · protection · release_check<br/>shell_actions · tray · web_icon"]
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
| `src/app_editor.rs` | 添加/编辑窗口会话生命周期、图标提取防过期与未保存保护 |
| `src/app_events.rs` | 后台工作线程、原生钩子与 UI 线程之间的强类型事件分发（`AppEvent`，含 `StepUiScale` / `ScaleChanged`） |
| `src/app_input.rs` | winit 事件钩子、`ScaleFactorChanged` 有效缩放改写、OS 脏区消费、IME 组合态保护、拖拽防误触与键盘导航 |
| `src/app_session.rs` | 贴边保护恢复、外部拖放注册、可见带图标刷新、树形目标选择与批量整理 |
| `src/app_settings.rs` | 设置窗口按需创建、双语 `notice_items`、配置同步校验与注册表开机启动联动 |
| `src/app_tools.rs` | 已安装软件扫描导入、失效项目巡检与就地重定位 |
| `src/ui_commands.rs` | 右键/「更多」菜单上下文快照、命令路由及路径转换预览 |
| `src/i18n.rs` | `Locale::{ZhCn, EnUs}`、无锁 `ACTIVE_LOCALE`、BCP-47 标签解析与运行时 `t()` 双语文案查找 |
| `src/model.rs` | 六类 `Target`、网址归一化（`normalize_url`）、`Entry`（base64 图标字段）、界面缩放精细步进（`UI_SCALE_STEP_PERCENT = 5` / `step_ui_scale_percent`）、`Settings` 与 `Export` |
| `src/storage.rs` | SQLite 读写、WAL 事务管理、`DEFERRED` 快照 `PRAGMA data_version` 与覆盖索引 `dup_key` 校验、元数据懒加载与批量读图标（`take_initial_state` / `entries_meta` / `icon_bytes_batch`）及 JSON 导出恢复校验 |
| `src/paths.rs` | 基准路径规范化、长路径前缀剥离、零分配绝对路径/展示路径格式化与同盘相对/盘根相对（`\...`）转换 |
| `src/search.rs` | 基于 `pinyin`（无声调）的懒初始化增量搜索索引（单分配 NUL 字符区、惰性 `OnceCell` ID 索引、`u64` 指纹与 `query_filtered`），支持多词、全拼、首字母与驼峰匹配 |
| `src/icons.rs` | 128 px `Lanczos3` 入库编码、按显示尺寸分档（`32/48/64/96/128 px`）惰性多线程解码池、盒式减半/双线性运行期缩放、单调 `generation` 防 ABA 与 12 MiB LRU 缓存 |
| `src/menus.rs` | 纯数据双语菜单树（`tree` / `tree_for_locale`）与区域归属校验（`region`） |
| `src/policy.rs` | 全屏/严格应用保护决策、`DisplayPolicy` 延迟释放状态机与单调 `ticket` |
| `src/docking.rs` | 贴边吸附几何、贴边过伸（`DOCK_OVERHANG_DIP`）、临界阻尼动画与收起外观状态 |
| `src/gestures.rs` | `DragGuard`（180 ms / 12 DIP）与 `CompositionGuard`（IME preedit 游标区判定） |
| `src/hotkey.rs` | 全局热键字符串与物理键名解析校验 |
| `src/importing.rs` | 外部拖入文件路径展开与文本网址批量构造 |
| `src/launch.rs` | 启动错误分类映射（`LaunchError`）与可重定位性判定 |
| `src/session.rs` | 本机窗口状态（`WindowState`）、搜索范围、交互轮询间隔与 `NoticeQueue` |
| `src/commands.rs` | 路径转换预览与集合排序命令封装 |
| `src/diagnostics.rs` | 常开 `error-log.txt` 与按需 `protection-log.csv` 写入、路径脱敏与半段截断 |
| `src/windowing.rs` | Slint 1.18.0 软件渲染脏区刷新桥接、分层界面缩放计算与应用（`ACTIVE_UI_SCALE_PERCENT` / `ScaleMode` / `settings_scale_ratio` / `effective_scale_factor_for_mode` / `menu_scale_factor` / `dropdown_scale_ratio` / `reconcile_base_logical` / `sync_logical_size` / `apply_window_scale_with_mode` / `ChildScale` / `cursor_position`）、Tooltip 外框剥离与子窗口焦点交还 |
| `src/platform/windows_impl.rs` | Win32 HWND 子类化、DWM 属性、显示器原生缩放与最小物理尺寸更新（`os_scale_factor` / `monitor_work_and_scale_at` / `move_to_cursor` / `set_min_physical_size`）、单实例命名事件、原生剪贴板、窗口几何与子模块（含 `dialogs` / `tray` 等）统一重导出 |
| `ui/app.slint` · `ui/chrome.slint` | Fluent 风格主窗、编辑窗、设置窗、公共组件、全局 `I18n`（动态切换 `Segoe UI` / `Microsoft YaHei UI`）与 `Theme` 分层缩放令牌（`ui-scale` / `popup-scale` / `tooltip-scale` / `hairline` / 同心圆角） |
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
    TRAY["tray<br/>托盘点击与原生菜单"]
    FG["ForegroundWatch<br/>WinEvent 前台窗口<br/>与显示变化"]
    INST["Instance<br/>按数据目录哈希隔离命名事件"]
    FC["FrameClock<br/>高分辨率 WaitableTimer<br/>+ DWM 时序"]
    ICON["Icons / WebIcon / Discovery<br/>Shell 提取 · WinHTTP<br/>失效巡检"]
  end

  SINK["EventSink<br/>mpsc + flush_events"]
  UI["UI 主线程 (App)<br/>Slint winit 事件循环<br/>SQLite 读写"]

  HK & TRAY & FG & INST & FC -->|"NativeSignal + ticket"| SINK
  ICON -->|"AppEvent (epoch 校验)"| SINK
  SINK --> UI
```

- **单调防过期与非丢弃唤醒机制**：`EventSink` 使用 `SeqCst` 原子标志合并冗余唤醒并在 UI 借用冲突时以零延迟定时器重试（不丢弃排队事件）。来自平台监视的异步 `NativeSignal` 若可能产生窗体显示副作用，会携带调度当时的 `policy.ticket()`，进入 UI 线程后若保护等级或旁路状态已变更即直接丢弃。图标回填、应用图标提取、软件发现与失效检查同样绑定 `data_epoch` / `icon_epoch` / `editor_generation` / `discover_generation`，防止旧会话回调污染当前界面。
- **低功耗空闲与动画调度**：
  - 主窗口、设置与编辑窗口全部隐藏且保护态为 `Normal` 时，500 ms 常规评估停止轮询（`should_poll_tick` 返回 `false`），后台完全零轮询等待系统唤醒信号。
  - 贴边收纳态使用 `collapsed_probe` 检测鼠标与停靠揭示带的距离：鼠标位于 96 px 接近带（`APPROACH_MARGIN_PX`）外时降频至 **32 ms**，进入接近带内恢复 **16 ms**；未贴边失焦淡出期间为 **8 ms**。收纳态复用 500 ms 巡检校准工作区和感应带。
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
| `settings` | 单行配置表（`id=1`），存储 `Settings` JSON（含 `language`、`ui_scale_percent` 等）；缺失字段按默认值补齐，拒绝未知字段 |
| `local_state` | 单行本机状态表（`id=1`），存储窗口坐标、尺寸、显示器名、贴边方向、`always_on_top` 及最后分组/分类；**不随 JSON 导出** |

### `dup_key` 统一去重与索引设计

1. **写入时物化**：`dup_key` 由 `Store::storage_key` 统一将目标按数据库目录转为绝对路径后计算 `Target::duplicate_key()`（网址保留路径与查询大小写，`Program` 包含路径、参数、工作目录、提权标志与打开方式，`Shortcut` 包含路径与打开方式），从而让相对路径与指向同一文件的绝对路径归一化到同一个键。
2. **全写入路径收敛**：新增、编辑保存、拖入、批量移动/复制、**重新定位与路径转换（`update_targets_checked`）** 以及恢复前预检均共用 `storage_key` / `slots_of` / `first_clash` 判定。
3. **普通索引而非 `UNIQUE`**：`entries_collection(collection_id, dup_key)` 刻意保持普通非唯一索引而不加 `UNIQUE` 约束。原因有两点：其一，`batch_entries` 在事务内逐行改写或交换条目时可能出现短暂合法中间态，`UNIQUE` 会抢先中止事务并把可读中文错误变成不透明回滚；其二，保证数据库中已有历史重复记录时仍能正常打开，系统遵循「只防新增、不改已有撞车对」原则。

### JSON 导出与 schema 校验边界

- 导出格式固定携带 `format_version = 2`，`Entry.icon` 使用标准 Base64 字符串（相比整数数组约 3.6 字符/字节降至 1.33），结构体均启用 `#[serde(deny_unknown_fields)]`。
- 打开数据库时校验内部 `PRAGMA user_version == 2` 与预期表结构；若遇到无法识别的库文件或非空不兼容表结构，直接返回明确中文错误并保持原文件字节零修改，不做静默迁移或覆盖。

## 菜单树与命令路由

应用上下文菜单由纯数据模块 `raptim::menus` 与平台自绘层协作完成：

- `raptim::menus::tree(kind, &MenuContext)` 根据菜单类型（`0` 标题栏「更多」、`1` 项目、`2` 分组、`3` 分类、`4` 空白区）构建菜单项树与图标字形（禁用 `DEFAULT_ICON = '\u{e8a5}'` 漏配）。
- `raptim::menus::region(kind, command)` 与 `src/ui_commands.rs` 双向核验命令号归属（`Region::{Manage, App, Item, Collection}`）；`MANAGE` 段（批量入口 `BATCH_BASE = 30` 与新增/视图/排序 `VIEW_BASE = 40..=48`）在空白右键与「更多」间共享一份构建与分发逻辑。
- `platform::fluent_menu` 使用 Win32 Owner-Draw 弹出菜单按屏幕物理坐标呈现自绘图标、浅深色主题、`Segoe UI`/`Microsoft YaHei UI` 自适应字体与悬停圆角；内容字号与行高采用锚定 OS DPI 的阻尼缩放（`windowing::menu_scale_factor`），边框与分隔线厚度保持 OS DPI 比例，分隔线为 9 逻辑像素高禁用项以保证键盘和鼠标自动跳过；系统负责菜单模态跟踪与多级子菜单翻转；「Windows 原生菜单」单独经 Shell `IContextMenu` / `IContextMenu2` / `IContextMenu3` 弹出。

## 显示策略与保护状态机

所有主动或被动的显示请求都必须经过 `DisplayPolicy::allows(source, ticket)` 闸门：

- **五级优先级判断（`policy::decide`）**：
  1. `bypass == true`（本次运行暂停游戏勿扰）→ `Normal`
  2. `strict_rule == true`（前台进程命中严格保护程序列表）→ `Strict`
  3. `auxiliary_open == true`（设置/编辑/内联改名/文件对话框已打开）→ `Normal`
  4. `fullscreen_geometry`、系统通知为 `PresentationMode`，或系统通知为 `RunningD3dFullScreen` 且前台未识别为普通最大化窗口 → `Fullscreen`
  5. 其余情况 → `Normal`
- **防抖与恢复**：保护升级立即生效并递增 `generation`（失效旧 `ticket`）；保护降级/解除需持续满足延迟（存在 `QUNS_BUSY` 信号时 3000 ms，否则 900 ms）。`ProtectionResume` 仅在进入保护前窗口本身可见、未固定且处于贴边状态时记录快照，保护解除后通过 `show_without_activation` 仅恢复边缘收纳条而绝不自动展开抢焦点。

## 窗口管理与渲染桥接

- **Slint 1.18.0 渲染桥接与全局缩放（`src/windowing.rs`）**：
  - 精确锁定 `slint` / `i-slint-core` / `slint-build = "=1.18.0"`。在 Windows 下，winit 软件渲染表面在窗口隐藏再重显或切换分层属性后可能复用了已清空的像素缓冲，因此通过 `WindowInner` + `mark_dirty_region` 在显示、缩放、DWM 合成/DPI 变化及 `WM_PAINT` 时同步补标逻辑脏区。
  - 全局界面缩放采用**主界面与设置/瞬态浮层分层缩放**设计：原子状态 `ACTIVE_UI_SCALE_PERCENT`（`80%–175%` 校验范围，UI 精细调节 `80%–150%` 步进 `5%`）经 `effective_scale_factor_for_mode(os_scale, percent, work, mode)` 计算有效缩放因子（自动适配当前显示器工作区，避免大档位把最小布局顶出屏幕），派发 Slint `ScaleFactorChanged` 后同步关闭过期弹出层并显式派发 `WindowEvent::Resized`（`sync_logical_size`），确保工作区贴边限幅时逻辑几何不滞后；各窗口通过 `reconcile_base_logical` 保留未被工作区裁切的基线逻辑尺寸，使放大后切回默认档位无损还原。其中主窗口与编辑窗口按 `ScaleMode::Full` 跟随用户缩放比例，设置窗口按 `ScaleMode::Damped` 自动衍生锚定系统 DPI 的自然阻尼缩放（`settings_scale_ratio`，`0.93×–1.18×`，无独立手动参数），且在 `sync_theme_scale_for` 中仍以全局缩放比例计算设置窗内下拉弹层与提示缩放以避免双重阻尼。对于瞬态浮层，`platform::fluent_menu` 与 `HintSurface` 锚定系统原生 DPI 并施加阻尼（`menu_scale_ratio`，相对 OS DPI 限幅在 `0.95×–1.12×`），`SettingsSelect` / `ScrollSelect` 下拉弹层采用 `dropdown_scale_ratio`（`0.96×–1.16×`）并支持按视口自动向上翻转与右对齐（长列表由 `ScrollSelect` 提供滚动回退）；`Theme.hairline` 与 `chrome-ratio` 将主要分割线/浮层描边稳定在 1 OS-DIP、将大卡片圆角与阴影压回 DWM 8 DIP 同心视觉边界，窄窗下的设置页同步启用紧凑双行排布；若外部显式设置 `SLINT_SCALE_FACTOR` 环境变量则尊重外部覆盖。
  - **热键呼出跟随光标**：开启 `settings.summon_at_cursor` 后，`show_main(ShowSource::Hotkey)` 在通过 `DisplayPolicy` 门控且无辅助窗口/拖拽/改框时，通过 `platform::move_to_cursor` 查询光标所在显示器工作区与原生 DPI（`GetDpiForMonitor`），经 `windowing::cursor_position` 居中定位并钳制在工作区内（若原处于贴边态先无闪烁脱离边缘与过伸），混合 DPI 跨屏时同步刷新有效缩放因子与最小物理尺寸。
  - `prepare_tooltips` 在绘制前移除 Slint 1.18 `ToolTipImpl` 外部冗余边框矩形，使全局提示统一由 `HintSurface` 控制表面与紧凑圆角。
  - `close_child` 关闭前台子窗口时先将焦点返还主窗口并刷新重绘，后台关闭则不抢焦点也不唤出已隐藏主窗口。
- **贴边过伸与不重建框原则（`src/docking.rs`、`src/platform/windows_impl.rs`）**：
  - 贴边窗口通过 `DOCK_OVERHANG_DIP = 10.0` 按显示器原生缩放（`os_scale_factor`）将紧贴屏幕边缘一侧的窗口矩形延伸出工作区，配合 Slint `inset-left/right/top` 与按原生 DPI 计算的裁切圆角，确保该侧固定的 8 DIP 系统圆角在整个停靠和滑动过程中始终位于屏幕外，而内侧保留完整系统圆角与阴影。
  - 窗口子类化 `frame_proc` 拦截 `WM_STYLECHANGING` 阻止 winit 重写覆盖 `WS_CAPTION` / `WS_EX_TOOLWINDOW`，并直接接管 `WM_NCHITTEST`（按原生 DPI 提供 `8 OS-DIP` 侧/底边、`6 OS-DIP` 顶边与 `18 OS-DIP` L 形角落缩放命中，按停靠边/收起态动态屏蔽无效边）与 `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` 追踪；缩放期间暂停贴边自动收起与动态矩形回写，松手后基于实时 HWND 坐标提交新尺寸并给予短暂缓冲，贴边展开态还在自由边缘外侧保留 `16 OS-DIP` 防误收起外扩缓冲带。`decorate()` 与 `topmost()` 在每次写入前检查当前 HWND 真实状态（绝不调用会抹除工具窗口属性的 `winit::set_window_level`），只在真正切换 `TOP` 层级或确实装有自定义区域时操作。
- **Shell 子 PIDL 内存安全（`src/platform/shell_actions.rs`）**：
  - Windows 11 上实测 `SHBindToParent` 输出的 `ppidlLast`（`child`）为父级 `ITEMIDLIST` 块内的偏移指针，而非独立堆分配；对其调用 `CoTaskMemFree` 会触发 `STATUS_HEAP_CORRUPTION`。代码中刻意保留父级 `Pidl` 生命周期覆盖整个上下文菜单查询过程，不对 `child` 执行单独释放。

## 单元测试分布

全仓库共在 **32 个源文件**（`src/` 29 个、`examples/ui_preview/` 3 个）中维护了 **34 个 `#[cfg(test)]` 单元测试模块**（`src/` 31 个、`examples/ui_preview/` 3 个），全部聚焦于不依赖真机图形窗口的纯逻辑与核心不变量：

| 范围 | 模块路径 | 核心验证点 |
| --- | --- | --- |
| 模型、路径与存储 | `src/model.rs`、`src/paths.rs`、`src/storage.rs` | 网址规范化、窗口模式参与 `dup_key`、界面缩放档位步进、无文件系统探测校验、跨盘与相对路径往返、条目 CRUD/查重/覆盖索引/外部 `data_version` 校验/批量读图标、JSON 导出恢复事务及冲突库兼容打开 |
| 检索、导入与启动 | `src/search.rs`、`src/icons.rs`、`src/importing.rs`、`src/launch.rs` | 全拼/首字母/驼峰/多词与作用域过滤排序、排除文件路径、12 MiB LRU 淘汰、单调 `generation` 防 ABA 与队列清理、拖拽文件与网址分类、OS 错误码映射与可重定位性分类 |
| 双语、菜单、策略与窗口几何 | `src/i18n.rs`、`src/menus.rs`、`src/policy.rs`、`src/docking.rs`、`src/windowing.rs` | BCP-47 语言标签解析与无全局副作用解析、五类双语菜单树命令号唯一性及与 `Region` 双向映射、`bypass`/`Strict`/`Fullscreen` 优先级与延迟降级、`ticket` 过期过滤、停靠过伸与阻尼动画、L 形角落缩放命中与贴边外扩缓冲、物理脏区逻辑坐标转换、阻尼浮层缩放、工作区限幅与基线逻辑尺寸保持 |
| 输入、会话、事件与工具 | `src/gestures.rs`、`src/hotkey.rs`、`src/session.rs`、`src/diagnostics.rs`、`src/app_events.rs`、`src/app_tools.rs`、`src/main.rs` | 180 ms/12 DIP 拖拽防误触与快滑取消、IME preedit 组合状态、热键解析规范化、搜索范围与跨平台 `NoticeQueue` 合并/截断、日志脱敏与行边界半段截断、`EventSink` 唤醒合并、`shell:`/`::{`/`PATH` 失效判定及可打印搜索字符过滤 |
| Windows 原生平台与预览工具 | `src/platform/{dialogs,discovery,drop_target,frame_clock,hotkey_worker,protection,release_check,shell_actions,web_icon,windows_impl}.rs`、`examples/ui_preview/{main,compose,scenes}.rs` | 临时文件原子替换导出、已安装软件图标提取与过滤、模拟 `IDataObject` 解析 Unicode/`text/x-moz-url`/取消不入库、`FrameClock` 帧同步代际、热键冲突不重复轮询与显式重试、全屏/严格保护判定、GitHub Releases 语义版本比对与发布链接校验、`.lnk`/`.url` 往返读写、`<link>` 大小写与 PNG 缩略解析、工作目录回退、子窗口 Z 序与 OS 脏区合并、无头预览 CLI 与窗口画框合成 |

## 安全与网络边界

- **本地优先与按需联网**：除用户显式打开设置关于页点击官网外链或手动点击「检查更新」（只读 `GET https://api.github.com/repos/KHWLGH/Raptim/releases/latest`，响应上限 256 KiB，严格校验返回链接归属本仓库 Releases 命名空间，绝不自动/强制更新，新版本提示不落库且随点击/切页/关窗/15 秒自动消退）、以及对 `Url` 类型项目执行「新增保存 / 外部拖入 / 手动刷新图标缓存」时通过 WinHTTP `GET` 抓取页面图标外，应用不建立任何网络连接；启动阶段对空图标的后台回填明确跳过 `Target::Url`，避免启动暗中联网。
- **网页抓取限制（`src/platform/web_icon.rs`）**：仅接受 `http`/`https`，严格校验 HTTP `2xx` 响应（拒绝 404 错误页或门户页返回的图片/HTML），页面大小上限 256 KiB、图片下载上限 1 MiB、入库上限 200 KiB、单网址总预算 10 秒、尺寸限制 16 px – 4096 px（输出缩放至最长边 ≤ 128 px PNG）。
- **路径输入与日志脱敏**：`Target::validate()` 拒绝空字符、超长字符串、非 http(s) 协议及裸相对路径（允许驱动器绝对路径、UNC、同盘根相对 `\...` 与显式 `.\` / `..\` 相对路径）；日志模块（`src/diagnostics.rs`）写入 `error-log.txt` 与 `protection-log.csv` 前自动将用户主目录及数据目录替换为 `<用户>` 与 `<数据目录>`。
