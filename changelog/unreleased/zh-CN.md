**简体中文** | [English](en-US.md)

# Unreleased

## 新增

- **启用呼出热键开关与防冲突鼠标中键呼出/隐藏**：在「设置 → 呼出方式」新增「启用呼出热键」（默认开启，关闭时注销全局热键并收起快捷键行），以及「鼠标中键呼出与隐藏」（默认关闭）配套的「触发方式」（默认**长按（推荐）**，也可切换**单击**）与「生效范围」（**全局** / **仅桌面与任务栏**）。底层由惰性创建的 `edge-mouse-hook` 线程（`128 KiB` 栈、`WH_MOUSE_LL`）与纯状态机 `MiddleClickMachine` 驱动：长按模式下按住约 `240 ms` 且移动 `<= 6 px` 即直接拦截呼出并吞掉按下与松开，浏览器零自动滚屏与关标签冲突，短按或拖动/滚轮取消时自动以带 `RAPTIM_REPLAY_MAGIC` 标识的 `SendInput` 回放原生点击或拖动（遇管理员权限窗口受 UIPI 限制自动直接透传）；「仅桌面与任务栏」模式只在桌面、任务栏或已打开的 Raptim 窗口响应中键。录制热键或「游戏勿扰」严格保护（`Protection::Strict`）下自动卸载钩子，关闭热键且启用中键时托盘提示回退显示「鼠标中键」。
- **三种呼出位置模式（呼出位置）**：将「呼出时跟随光标」升级为「呼出位置」下拉选项（`记住上次位置` / `光标所在屏幕居中` / `跟随光标位置`），同时作用于全局热键与鼠标中键呼出并支持贴边状态下无闪烁脱离边缘及混合 DPI 适配，同时通过 `effective_summon_position()` 向后兼容旧版 `summon_at_cursor` 配置。
- **可调贴边呼出延迟与按键误触抑制**：在「设置 → 贴边与窗口」新增「贴边呼出延迟」（预设 `24 ms` / `120 ms` 默认 / `240 ms` / `400 ms`，底层校验 `0–1000 ms`），并在按住鼠标按键期间自动抑制边缘展开（向露边拖入外部文件时例外）。

## 变更

- **设置窗口分栏与 Fluent 分组卡片重组**：将设置窗口重整为 **常规 / 呼出方式 / 贴边与窗口 / 游戏勿扰 / 数据 / 关于** 六个标签页，新增可复用的 `SettingsSection` 分组卡片并将热键、鼠标中键与贴边收纳的从属项随开关按需展开/收起，同步更新对应菜单与预览场景页码。
- **设置窗口阻尼缩放曲线与预缩放尺寸**：将 `settings_scale_ratio` 调整为锚定系统 DPI 的 `0.50` 阻尼曲线（限幅 `0.90×–1.25×`），并在创建 `SettingsWindow` 时以 `initial_child_logical_size(..., ScaleMode::Damped)` 预设初始逻辑尺寸，消除首次打开设置时短暂以 100% 尺寸闪烁的问题。

## 修复

- **1:1 物理像素图标重采样与整数像素字号对齐**：运行期图标显示改用 `target_physical_edge` 对齐 1:1 物理显示边长，并以预乘 Alpha `Rgba<u16>` 空间重采样（降采样超过 `2×` 使用 `Lanczos3`，其余包括轻度放大使用 `CatmullRom`，`36×36` 拖拽缩略图同步复用）消除非预乘缩放的暗边与边缘裁切；同时将 `ui/app.slint` 与 `ui/chrome.slint` 中所有分数字号（`11.5px` / `12.5px` / `14.5px`）及弹出/提示字号（`round(...) * 1px`）对齐至整数像素，防止软件渲染器截断文字。
- **停靠/脱离停靠与跨 DPI 切换窗口防回缩**：将 `MainWindow` 最小尺寸固定为静态 `320px × 360px`（移除随停靠过伸变化的动态 `layout_constraints()` 抖动）；在 winit `ScaleFactorChanged` 中通过 `dpi_changed_physical_size`、`inner_size_writer.request_inner_size` 与 `sync_logical_size` 保持逻辑尺寸不缩水；在 `reconcile_base_logical` 与 `save_window` 中屏蔽极小/瞬态几何（`work < 160` 或 `rect < 100`）；并更新 `clamp_to_work_area` 与 `sync_dock_geometry_with` 读取实时 HWND 几何坐标，修复 `stay_hidden` 状态下依据旧尺寸错算的问题。

## 性能与维护

- **多尺寸 `(id, edge)` 图标缓存与配置结构兼容**：将 `icons::Cache` 升级为按 `(id, edge)` 双键缓存（上限 `16 MiB` LRU），使主网格与 24 DIP 搜索结果列表的图标尺寸各自清晰并存而不互相驱逐；新增 `Settings` 字段保持 `user_version = 2` 与 `format_version = 2` 不变，并补充单测覆盖中键拦截/回放状态机、桌面任务栏识别、预乘重采样、多尺寸缓存、窗口防回缩及兼容配置校验。
