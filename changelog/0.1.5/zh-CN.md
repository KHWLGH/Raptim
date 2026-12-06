**简体中文** | [English](en-US.md)

# 0.1.5 - 2026-12-06

## 修复

- **设置与窗口回调稳定性**：移除 `SettingsWindow` `changed page` 的同步回调并将软件发现/已安装程序筛选输入框改为 `edited`，彻底消除打开设置分页或同步筛选文本时的 `RefCell` 借用重入崩溃与界面卡死；事件队列改为 `SeqCst` 合并唤醒并在 `App` 借用冲突时以零延迟重试而不丢弃事件；关闭设置/编辑器窗口时延迟释放 Slint 窗口，设置文件对话框打开期间禁止关闭设置窗口，为编辑器拖放安装加设一次性完成标记避免逐帧事件风暴，保护 `MainPanelClosed` 免受重新打开后的迟到清理影响，并在定时器、主题变更、原生菜单与窗口关闭回调中安全处理嵌套消息循环。
- **导出、失效检查、热键与缩放修复**：JSON 导出改为后台线程序列化并以同目录临时文件 + `MoveFileExW` 原子替换，支持安全覆盖已有文件；热键冲突时停止 500 ms 轮询重试并在用户主动重置/修改时立即重试，自启动或配置保存失败时完整回滚热键；修复失效项目编辑面板提前关闭、raw `shell:` / `::{` / `PATH` 命令失效误报、软件发现扫描过期或目标分类变更、系统主题变更未清缓存、缩放步进器边界钳制，以及受保护贴边恢复/界面缩放变化后视口图标未刷新的问题；错误弹窗补充 `MB_TOPMOST`。

## 性能与维护

- **存储与覆盖索引校验优化**：`Store::open` 与元数据刷新在单次 `DEFERRED` 只读事务快照内读取条目元数据与 `PRAGMA data_version`，并通过 `entries_collection` 覆盖索引单独校验 `dup_key`（避开尾随 25 KiB 图标 BLOB 溢出页）；`data_version` 未变化时元数据刷新走轻量快路径，外部连接写入后再触发全量校验、坏键修复与全量图标失效；SQLite JSON 读写改为借用零拷贝解析与零克隆 `EntryPayload` 序列化，批量写入单次计算位置，视口图标缺失按批读取。
- **搜索索引与图标解码管线提速**：`SearchIndex` 改用单次堆分配 NUL 分隔字符串区（`[names]\0[full]\0[initials]\0[notes]`）、惰性 `OnceCell` ID 索引、可复用构建草稿缓冲、ASCII 罗马化/去重快路径、单次 `str::find` 早剪枝与作用域过滤查询；`icons::Cache` 按显示尺寸分档解码（`32/48/64/96/128 px`）、`<= 48 px` 复用拖拽缩略图、零拷贝 `request_owned` 投递与 `12 MiB` LRU 上限，首次请求时惰性启动 2–4 个 `256 KiB` 栈解码线程，使用单调 `generation` 令牌消除尺寸切换 ABA 空白覆盖并在解码前丢弃过期任务，运行期缩放改为 2×2 盒式减半 + 双线性插值（入库仍保留 `Lanczos3`）。
- **路径分配、Slint 组件去重与发布编译配置**：规范化数据库基准路径并新增无分配绝对路径、`Cow` 显示目标/列表详情与单趟重复键快路径，Base64 编解码复用缓冲；将 `IconButton`、`SettingsSelect`、`ScrollSelect`、`BatchActionButton`、`SelectOption`、`Tile`、`NavNode`、`ToastBar` 的根动画/透明度移至内层容器并引入无 `@children` 的 `SwitchRow` / `SelectRow` 与单行 `SimpleHint`，移除冗余 `backend-winit` 特性；发布配置维持默认 `opt-level = "z"` 且仅对 8 个计算热点依赖（`png`/`fdeflate`/`flate2`/`miniz_oxide`/`simd-adler32`/`base64`/`serde_json`/`pinyin`）启用 `opt-level = 3`。生成代码 `app.rs` 缩减 19.5%，`target/release/raptim.exe` 从 `12.19 MiB` 降至 `11.70 MiB`（`-500 KiB`），`Cargo.lock` 锁定包减至 562 个。
- **运行态内存与开发目录减容**：关闭设置窗口时销毁 `SettingsWindow` 并懒加载许可证/第三方清单，取消恢复或关闭浮层/编辑器时立即释放大缓冲；隐藏静默启动延迟读取视口图标直到窗口首次显示；缓存 `system_dark_mode()`、守卫 `SetWindowSubclass`、托盘提示去重、前台检测先判本进程 PID、延迟启动 `FrameClock`，为纯等待线程（`FrameClock`/热键/单实例监听）设置 `128 KiB` 栈并为前台监听设置 `256 KiB` 栈；关闭 `slint-build` 未使用的默认 `renderer-software` 特性并在 `.cargo/config.toml` 默认抑制 MSVC `.pdb` 生成，`scripts/verify.ps1` 新增 `-Prune` 选项；新增可复现性能基准程序 `examples/perf_bench.rs` 并更新及无损压缩 `docs/` 全部 52 张双语预览截图（`7.13 MiB -> 5.27 MiB`）。
