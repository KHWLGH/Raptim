**简体中文** | [English](en-US.md)

# 0.3.4 - 2026-12-22

## 新增

- **添加/编辑快捷键体验强化**：编辑器「快捷键」类型精简为双行布局——第一行为键帽式一键录制框（暂停全局呼出热键、持续屏蔽 `SC_KEYMENU` 系统菜单与蜂鸣提示直到松开 `Alt`）、可搜索的 107 键「选择按键」面板（常用控制、方向与翻页、字母与数字、标点符号、`F1–F24` 与小键盘、媒体控制，含「清除主键」）与清空按钮，第二行为与录制结果双向同步的 `Win/Ctrl/Alt/Shift` 修饰键开关及内置「系统功能」温和提示；移除冗余的「主键」自由文本框。`hotkey` 解析同时支持常用中文与简写别名（如 `回车`、`退格`、`删除`、`ins`、`截图`、`上/下/左/右`、`静音`、`播放暂停` 等）。
- **Maye / Maye Lite 数据导入**：读取 `JDB.json`（通常与 `Maye.exe` 同级），支持 `%mp%`（数据文件所在目录）与 `%mr%`（所在磁盘分区根目录）便携占位符及环境变量展开，保留分类名与 `order` 排序、条目 `o` 排序（同值按数字 ID 稳定排序）、启动参数、运行目录、管理员运行（兼容布尔与 `0/1`）、备注及 JSON `null` 字段容错；`shell:AppsFolder\…`（大小写不敏感）映射为 `App` 目标，不支持的协议按警告跳过。导入浮层现同时列出 Rolan 1.x 与 Maye / Maye Lite。
- **「获焦后直接打字搜索」原生中文输入法支持**：在随仓 CPUI 增加零分配被动 IME 锚点（`enable_passive_ime`），未输入时保持现有极简标题栏外观且不抢占默认 `Space` 临时固定与方向键导航；组合期间在搜索位轻柔显示拼音预编辑并在选词提交时无缝展开搜索结果，将关键词删空后自动收起回到主视图（`Ctrl+F`/点击搜索框仍保持显式搜索与「最近使用」）。

## 变更

- **编辑窗口默认尺寸与设置窗口对齐**：将编辑窗口默认逻辑尺寸由 `480 × 560` 调整为 `472 × 492`，最小逻辑尺寸由 `420 × 440` 调整为 `420 × 380`，与设置窗口保持一致。

## 修复

- **快捷键录制系统菜单与长按干扰**：在设置窗与编辑窗录制快捷键期间拦截 `WM_SYSCOMMAND(SC_KEYMENU)`（覆盖 `Alt+Space`、`Alt+<字母>` 及单按 `Alt`），并在录制结束时若 `Alt` 仍按住则锁存抑制至 `Alt` 抬起（同时在 `on_update` 之前即时同步标志并忽略该按住期间反弹的 `HotkeyPressed`），修复长按 `Alt+Space` 仍弹出系统菜单的问题；当局部临时固定快捷键设为 `Alt+Space` 时，主窗口仅在对应命令下抑制系统菜单。
- **录制快捷键期间误报「当前呼出热键未注册」**：在 `Hotkey` 新增 `is_registration_failed` 区分主动暂停/关闭与真实注册失败，并在设置页录制任意快捷键期间抑制未注册红字提示。
- **无法录制 `Ctrl+Alt+<按键>` 快捷键**：Windows 下 `winit` 将 `Ctrl+Alt` 视为 AltGr，字符键的 `logical_key` 会报告为 `Unidentified`；在随仓 CPUI 的 `shortcut_code_for_key` 中，当按下修饰键遇到 `Unidentified`/`Dead` 时回退到 `key_without_modifiers`（不影响 `NamedKey::Process` 等 IME 键与无修饰键事件），使设置页与编辑页均可正常录制和触发 `Ctrl+Alt+*` 组合键。
- **微软拼音输入法下「获焦后直接打字搜索」失效**：允许非文本控件（按钮、分类/分组标签）持焦时继续保持被动窗口 IME 启用；在随仓 CPUI 增加 `ime_committed` 标志并在首次显示前与窗口重新获焦时重申 `set_ime_allowed(true)`；返回主窗口时主动清理残留工具栏焦点并请求重绘，支持直出短语（含空格）提交搜索且组合取消时的 `Escape` 不会误收起窗口；窄窗下拼音预编辑以圆角药丸展示并贴靠候选窗锚点。
- **打字触发搜索重复字符**：在随仓 CPUI 增加 `clear_text`，修复通过 `type_to_search`（中文 IME 提交与 ASCII 首字）唤出搜索框时，焦点切换重放同一帧文本导致首字/提交词重复（如 `"笔记笔记"`、`"vv"`）的问题。
- **搜索态呼出热键快速隐藏**：搜索浮层打开时，再次按下全局呼出热键现在可直接清空搜索并隐藏或贴边收起主窗口，并完整复位 `search_input_focused`、`search_from_typing` 等瞬态焦点标志。
- **Rolan 1.x 便携路径与参数解析修复**：新增 `%rp%`（`Rolan.cfg` 所在目录，兼容旧写法 `%rolan%`）与 `%rr%`（所在分区/UNC 根）占位符，解析阶段将相对路径统一绝对化；修正 `push_placeholder` 分隔符去重方向以消除参数中的 `D:\\` 双反斜杠、保留参数引号并正常展开含冒号前缀参数内的占位符、避免将不存在的裸文件名（如 `notepad.exe`、`shell32.dll,21`）误拼成失效目录路径，并将 `shell:AppsFolder\…` 映射为 `App` 目标（其他不支持协议按警告跳过）。
- **全面代码审查缺陷修复（30 项）**：
  - **窗口生命周期、焦点与保护策略**：在随仓 CPUI 中使 `hide_window`/`show_window_unfocused`/`close_window` 清理同窗口待执行 `focus` 请求；在 `close_settings`/`close_editor` 中先执行 `evaluate` 且仅在 `Protection::Normal` 时聚焦主窗，并在 `show_main_after_allowed` 中保持已打开子窗口焦点；非「上次位置」呼出模式从隐藏态呼出后正确脱离 `Hidden` 阶段以恢复窗口状态持久化；`reveal_hovered_edge` 一并恢复已打开的设置/编辑子窗；混合 DPI 多屏贴边时 `sync_zoom_targets` 锚定 `anchor.os_scale`。
  - **输入法、按键与拖拽交互**：在随仓 CPUI 中让 `clear_text` 归零 `held_keys` 偏移并清理 `held_focus` 文本以防多键突发越界崩溃；为 `Shortcut::editing`/`pastes` 排除 `Alt`（及 A/C/X/V/Y 的 `Shift`）避免 `Ctrl+Alt` 误触发剪贴板/编辑动作；Windows 下 `View::key` 放行 `AltGr` 可打印字符，且 `shortcut_key` 支持无修饰死键；对齐编辑窗、设置窗、工具浮层的跨帧 IME `Escape` 保护；`platform::mouse_down` 适配左手鼠标主副键交换（`SM_SWAPBUTTON`）；修复瀑布流尾部兜底劫持冲突/关联/自身拖放、末行右侧空位同分类拖移、拖拽光标 `NotAllowed`/`Grabbing` 反馈、批量浮层与拖拽预览图标回退、虚拟滚动高度骤减时 `scroll_offset` 未夹紧跳顶，以及主界面与「失效项目」双撤销横幅/记录冲突。
  - **录制、编辑、设置与工具弹窗**：关闭热键/临时固定开关、弹窗打开或重开编辑窗时正确停止快捷键录制并恢复全局热键与中键；恢复备份弹窗内联显示错误，法律声明弹窗显示复制结果；编辑窗切换项目类型不再污染 `target`/默认动作名/自动提取图标，空快捷键保存优先提示目标错误，图标库弹窗正确展示 `.ico`/提取错误；扫描导入筛选后显示总项目数作为分母；`Alt+F4` 关闭编辑窗同步释放临时缓存。
  - **数据导入、存储与平台边界**：修复 `app_aumid` 非 ASCII `shell:` URI 的 UTF-8 切片崩溃；修复 `expand_portable_vars` 贪婪 `%...%` 配对（并统一 `discovery.rs` 复用 `shell_actions::expand_env_vars`）、`portable_target` 对带扩展名/离线斜杠目录与自定义 URI 的误分类，以及 `apply_import` 的 Unicode 大小写匹配与 200 字后缀截断；`sync_linked_folder_entries` 标记删除/复用 ID 的 `dirty_icons`，改绑关联目录前清除节流/进行中标志；`ImportApplied` 在并发修改后回退全量刷新；`.lnk` 图标提取保留空 `IconLocation` 下的非零 `IconIndex` 并探测 `%SystemRoot%` 裸文件名；收紧 `validate_release_url` 的端口/`userinfo` 校验；`drop_target::read` 在空 `CF_HDROP` 时继续探测后续格式。

## 性能与维护

- **导入器模块拆分**：将 `raptim_core::data_import` 由单文件拆分为 `data_import/{mod,apply,portable,rolan,maye}.rs`，`mod` 保留注册表与公共类型，`apply` 承载单事务落库管线，`portable` 承载共享的编码检测、便携占位符（按来源隔离）与目标构造，`rolan` 与 `maye` 各自独立。
