← 返回 [README](../README.md) · **简体中文** | [English](en/PERFORMANCE.md)

# 性能基准与边界

本文记录 Raptim 在二进制体积与依赖精简、存储格式、图标加载、渲染调度以及 Windows 贴边窗口帧写入方面的实测基线、设计决策与已知边界。

- [CPUI 迁移后的发布体积与依赖实测](#cpui-迁移后的发布体积与依赖实测)
- [存储与启动实测（历史基线）](#存储与启动实测历史基线)
- [图标管线与内存控制](#图标管线与内存控制)
- [事件循环、窗口生命周期与渲染调度](#事件循环窗口生命周期与渲染调度)
- [贴边改框写入与合成器边界](#贴边改框写入与合成器边界)
- [已验证并否决的方案](#已验证并否决的方案)

## CPUI 迁移后的发布体积与依赖实测

以下产物体积与依赖收敛数据来自当前 4-crate CPUI 工作区在 `x86_64-pc-windows-gnu`（Zig CC）下执行 `scripts/verify.ps1` 的无头发布构建实测（`opt-level = "z"`、`lto = true`、`codegen-units = 1`、`panic = "abort"`、`strip = true`，仅 `miniz_oxide`、`base64`、`serde_json`、`pinyin` 4 个计算热点依赖启用 `opt-level = 3`）：

| 产物 / 指标 | Slint 历史基线 | 当前 CPUI 实测 | 变化 |
| --- | ---: | ---: | --- |
| `target/release/raptim.exe`（vs. GNU Slint 基线） | 14,020,608 B（13.37 MiB） | **5,458,432 B（5.21 MiB）** | ↓ **61.1%**（-8.16 MiB） |
| `target/release/raptim.exe`（vs. `0.2.3` MSVC Slint 正式版） | 13,393,920 B（12.77 MiB） | **5,458,432 B（5.21 MiB）** | ↓ **59.3%**（-7.57 MiB） |
| PE `.text` 段 | — | **3,991,040 B（3.81 MiB）** | — |
| PE `.rdata` 段 | ~5.60 MiB | **1,258,496 B（1.20 MiB）** | 移除 `parley` `icu_segmenter` 大表与 `resvg` |
| PE `.rsrc` 段 | 68,096 B（66.5 KiB） | **68,096 B（66.5 KiB）** | 保持嵌入式 `raptim.ico` 与 `raptim.manifest` |
| 7z（`-mx=9`）压缩包体积 | ~4.71 MiB | **1,957,236 B（1.87 MiB）** | ↓ **60.4%** |
| `Cargo.lock` 锁定包总数 | 562 | **328** | **-234 包（↓ 41.6%）** |
| 系统动作矢量表（`raptim-icons-vec`） | 内嵌 SVG + `resvg` | 静态 `PathCmd` 表（约 **22.1 KiB** `.rodata`） | 零 `resvg` / `usvg` / `roxmltree` |

体积收敛的核心来源：

1. **前端迁移与 `&mut dyn` 去单态化**：以随仓 vendored 的 **CPUI 0.4.0** 取代 Slint 1.18.0（消除约 14.2 MB 生成代码 `app.rs` 与 `parley` / `resvg` 栈）；在 `vendor/cpui/` 中将容器与浮层闭包链路通过栈上 `&mut dyn FnMut` / `&mut dyn App` 适配并在 `crates/raptim-cpui/src/ui_helpers.rs` 抽取非泛型 Fluent 构件（Wave 4 阶段单就 `raptim-cpui.exe` 即减少 1.66 MiB / 22.8%，同时通过 `zero_alloc` 验证保持 0 稳态帧分配）。
2. **Windows 原生 WIC 与零 `image` 依赖**：移除 `image`、`png`、`zune-jpeg`、`fdeflate`、`flate2`，改用 Windows 原生 WIC（`Win32_Graphics_Imaging`）完成 PNG/JPEG/ICO 解码与 PNG 编码，并配以紧凑的纯 Rust 两遍分离预乘 Alpha 重采样器（`crates/raptim-core/src/icons/resample.rs`）。
3. **编译期静态矢量路径与 64×64 徽标提取**：`crates/raptim-icons-vec/build.rs` 在编译期以纯 `std` 将 42 项 Lucide SVG 降为静态路径表（约 22.1 KiB `.rodata`）；`crates/raptim-cpui/build.rs` 仅提取 `ui/icons/raptim.ico` 中的 64×64 PNG 帧（4,204 B）用于界面绘制，避免将 65.5 KiB 多帧 `.ico` 重复打入 `.rdata`。
4. **保持 SQLite 编译裁剪**：`.cargo/config.toml` 继续按 MSVC / GNU 双目标裁剪 FTS3/FTS5/RTree/JSON1/动态扩展。

> [!NOTE]
> **真机运行期验收边界**：上述数据均来自无头自动化门禁与发布构建实测。新 CPUI 完整二进制的**真实桌面运行期冷启动首帧、空闲 Private 内存、浏览器 OLE 拖放、混合 DPI 显示器热插拔、讲述人/高对比度及全屏游戏勿扰**尚未在真机桌面环境重新采集，需人工真机验收（可在真机执行 `powershell -File scripts/perf-baseline.ps1 -Visible` 采集完整运行期样本）。

## 存储与启动实测（历史基线）

当前存储结构将项目图标从 `entries.payload` JSON 文本拆出到独立 `icon BLOB` 列，SQLite 快照直接保存图标 BLOB，旧 JSON v2 使用 Base64 编码，并在写入时保存去重键 `dup_key`（避免每次重复校验都扫描并反序列化全表）。该存储架构在 CPUI 迁移中完整保留并由 `tests/compat_v023.rs` 回归锁定。

以下运行期与存储历史对照均在 **CPUI 迁移前的 Slint 版本** 上同机采集，保留作存储与索引设计依据；其中运行期启动耗时与 Private 内存不代表新 CPUI 二进制的实机数值。

在同机同一组 **300 条项目 / 7.34 MB 合成图标** 数据集上的存储重构前后对比（提交 `764b608` 记录）：

| 指标 | 重构前（图标以 JSON 整数数组内嵌于 `payload`） | 重构后（独立 `icon BLOB` + 物化 `dup_key`） | 变化 |
| --- | ---: | ---: | --- |
| `Store::open` 全表读耗时 | 187.8 ms | 27.8 ms | ↓ 85.2% |
| 启动到首帧呈现耗时（历史 Slint） | 294.6 ms | 161.4 ms | ↓ 45.2% |
| 300 条数据铺库写入耗时 | 33.9 s | 0.35 s | ↓ 99.0% |
| 空闲状态 Private 内存（历史 Slint） | 23,970 KB | 19,466 KB | ↓ 18.8% |

同一存储方案在 **300 条 / 2.98 MB 真实图标** 样本库上（历史 Slint 版本）实测启动到首帧为 **138.8 ms**，空闲 Private 内存为 **17.2 MB**。

### 按需图标读取与懒搜索索引（历史基线）

在独立 `icon BLOB` 基础上，启动与元数据刷新仅读取条目元数据与 `has_icon` 标记（`Store::take_initial_state` / `entries_meta`），视口缓存缺失时按主键 `icon_bytes_batch` / `icon_bytes` 按需读取，并将 `SearchIndex` 改为首次非空搜索时懒初始化、以 `u64` 哈希指纹替代源字符串克隆。

在同机 **300 条 / 7.34 MiB 合成图标** 数据集（release 构建，15 次中位数，迁移前采集）上的核心路径对比如下：

| 指标 | 旧路径（全量读图标 + 启动建索引） | 优化后（元数据懒加载 + 视口按需读） | 变化 |
| --- | ---: | ---: | --- |
| 刷新全部条目（300 条） | 21.14 ms（7.34 MiB 图标入内存） | 0.57 ms（0 B 图标入内存） | ↓ 97.3% |
| 启动库读取 + 视口 16 项图标 / 懒索引 | 24.76 ms（含 0.88 ms 冷建索引） | 2.99 ms（`open` 2.74 ms + 16 项 0.25 ms） | ↓ 87.9% |
| 未变更 `SearchIndex::sync` | — | 0.043 ms（`u64` 指纹直判） | — |
| 300 条拼音多词查询 `query` | — | 0.052 ms | — |

### 可复现无头热路径历史对比（`v0.1.4` vs. 迁移前 `0.2.x`）

使用仓库内置的无头基准程序 `cargo run --release --locked --example perf_bench`（300 / 1,000 条覆盖全部目标类型、每条附带确定性 25,417 B 128×128 RGBA PNG 图标，3 次预热 + 15 次计时中位数；Intel Core Ultra 9 285H · Rust 1.98.1 · `x86_64-pc-windows-msvc`）历史对比如下：

| 指标 | `v0.1.4` 中位数 | 迁移前 `0.2.x` 中位数 | 变化 |
| --- | ---: | ---: | --- |
| `Store::open` + 初始状态（300 / 1,000 项） | 1.803 ms / 4.169 ms | 1.578 ms / 3.912 ms | ↓ 12.5% / ↓ 6.2% |
| 元数据热刷新 `entries_meta`（300 / 1,000 项） | 0.322 ms / 1.026 ms | 0.274 ms / 0.892 ms | ↓ 14.9% / ↓ 13.1% |
| 批量写入 300 项 `add_entries` | 42.536 ms | 30.857 ms | ↓ 27.5% |
| 搜索索引冷同步 `sync`（300 / 1,000 项） | 0.674 ms / 2.275 ms | 0.303 ms / 1.006 ms | ↓ 55.0% / ↓ 55.8% |
| 搜索索引无变更 `sync`（300 / 1,000 项） | 96.5 µs / 117.9 µs | 19.1 µs / 66.1 µs | ↓ 80.2% / ↓ 43.9% |
| 6 组搜索总耗时 `query`（300 / 1,000 项） | 235.9 µs / 828.7 µs | 91.8 µs / 315.6 µs | ↓ 61.1% / ↓ 61.9% |
| 36 图标视口解码 48 px（300 / 1,000 项，旧 `image` 解码） | 9.944 ms / 12.132 ms | 3.463 ms / 3.103 ms | ↓ 65.2% / ↓ 74.4% |
| 36 图标视口解码 64 px（300 / 1,000 项，旧 `image` 解码） | 9.873 ms / 12.659 ms | 2.521 ms / 2.425 ms | ↓ 74.5% / ↓ 80.8% |
| 列表显示路径与详情投影（300 / 1,000 项） | 93.9 µs / 303.7 µs | 28.6 µs / 95.5 µs | ↓ 69.5% / ↓ 68.6% |
| 1,000 项导出 JSON 往返 + 校验 | 187.085 ms | 179.087 ms | ↓ 4.3% |

> 同库 300 项 `--silent` 静默启动静置 3 秒后，历史 Slint 实现进程 Private 内存约 **5.75 MiB**（5,852–5,908 KiB；在 [refactor-baseline.md](refactor-baseline.md) 的冷构建夹具上为 4,570 KiB）。重构前 5 轮 `perf-baseline.ps1` 完整基线记录见 [refactor-baseline.md](refactor-baseline.md)。

## 图标管线与内存控制

- **Windows WIC 编解码与缩略入库（`STORE_MAX = 128`）**：本地图标提取按优先级依次从 PE（`.exe` / `.dll` 等）`RT_GROUP_ICON` 与 `.ico` 文件直取最高分辨率帧（包含 `.lnk` 自定义图标定位，并兼容嵌入 RGB/调色板 PNG 帧）、通过 `IShellItemImageFactory` 请求 256 px 壳层图像（含 UWP / MSIX 应用高分 Logo），最后回退 `SHGetImageList(SHIL_JUMBO)` 并自动裁去小图标左上角 256 px 透明留白；所有 PNG / JPEG / ICO 解码与入库 PNG 编码均经 Windows 原生 **WIC**（`crates/raptim-core/src/icons/wic.rs`）完成，落库前通过纯 Rust 预乘 Alpha `Lanczos3` 重采样器（`resample.rs`）降采样至最大边 **128 px** 的 PNG（项目网格最大逻辑尺寸 48 px，足够覆盖高 DPI 显示）。
- **分离的元数据与去重索引扫描**：启动校验在单次 `DEFERRED` 只读事务快照内读取 `payload`、图标长度、图标类型与 `PRAGMA data_version`，不选择 `icon` BLOB 或尾随的 `dup_key`；去重键通过 `entries_collection` 覆盖索引单独校验。`PRAGMA data_version` 未变化时元数据刷新走轻量快路径，外部连接写入后再执行完整校验、坏键修复并触发全量图标失效。启动和列表刷新只读取元数据与图标存在标记，视口缓存缺失时批量读取 BLOB 并通过 `request_owned_for` 移交解码线程。
- **1:1 物理尺寸解码、多尺寸 16 MiB LRU 缓存与零复制 `cpui::Bitmap` 记忆化**：
  - 主网格与搜索结果仅对当前视口及上下预留带按 `target_physical_edge` 请求后台解码（同时保留 `decode_bucket` 供兼容调用）；运行期重采样在预乘 Alpha 空间执行（降采样 >2× 用 `Lanczos3`，其余用 `CatmullRom`），消除透明边缘暗边。
  - `raptim_core::icons::Cache` 首次请求时惰性启动 2–4 个 `256 KiB` 栈解码工作线程（每线程复用独立 COM/WIC 会话），最多排队 64 项；显示尺寸变化时递增单调 `generation` 令牌并清空旧队列，过期任务在解码前静默跳过。缓存以 `(id, edge)` 为键并维护 **16 MiB** 字节上限，超出时优先淘汰非可见项。
  - `crates/raptim-cpui/src/icons.rs` 中的 `IconStore` 将已解码的 `Arc<[u8]>` 直接包装为带稳定单调键的 `cpui::Bitmap`（零像素复制），使 CPUI 的脏矩形损伤跟踪器跨帧跳过未变化图标；42 项内置 `SystemAction` 图标则由 `raptim-icons-vec` 按需光栅化并按 `(action, edge)` 缓存（上限 256 项），完全不依赖 `resvg`。

## 事件循环、窗口生命周期与渲染调度

- **搜索索引懒初始化与紧凑文档**：`SearchIndex` 在首次非空搜索时才构建拼音/首字母文档（启动零开销）；`SearchIndex::sync` 用 `(name, aliases, notes)` 的长度前缀 `u64` 指纹、顺序文档向量与惰性 `OnceCell` ID 索引复用未变化项目，无变化同步会提前返回。每个文档把名称、拼音、首字母与备注压入单次堆分配的 NUL 分隔字符串区（`[names]\0[full]\0[initials]\0[notes]`），配合可复用构建草稿缓冲、ASCII 罗马化/去重快路径、单次 `str::find` 早剪枝与作用域过滤查询显著压低分配与扫描成本。
- **CPUI 稳态零分配与按需销毁辅助状态**：`vendor/cpui` 通过 `zero_alloc` 测试保证稳态帧零堆分配并采用脏矩形局部重绘；设置窗口与编辑窗口关闭时直接销毁对应 CPUI 窗口释放帧缓冲（设置窗记住上次分页），GPL-3.0 许可证全文与 `THIRD_PARTY_NOTICES.md` 文本行仅在打开法律声明弹窗时按需切分，关闭弹窗或恢复确认/工具面板时同步清空并 `shrink_to_fit()` 回收临时缓冲（`pending_import`、`discovered_apps`、`broken_items`、`installed_apps`、`conversion_preview`）。
- **轻量后台线程与系统调用缓存**：`system_dark_mode()` 结果缓存在 `AtomicU8` 中并在 `WM_SETTINGCHANGE`（`SystemThemeChanged`）时失效，避免每次唤出/贴边重复读注册表；`ensure_custom_frame` 以窗口属性守卫 `SetWindowSubclass` 避免重复挂载；`classify_foreground` 先比对本进程 PID 再查询类名；`FrameClock` 延迟至首次贴边动画启动时才创建系统定时器与后台线程；纯等待线程（`FrameClock`、热键、单实例监听、鼠标钩子、`Scheduler`）使用紧凑栈空间（128 KiB），前台监听与图标解码线程使用 256 KiB 栈空间。
- **按状态自适应唤醒**：
  - 主窗口、设置与编辑窗口均隐藏且保护态正常时，500 ms 常规巡检与交互定时器全部停止（`should_poll_tick` 返回 `false`），`Scheduler` 与第二实例均静默阻塞等待系统唤醒信号，实现隐藏态零轮询。
  - 贴边收纳态开启「悬停呼出」时，鼠标在揭示带外 96 px 接近区之外时探测间隔为 **32 ms**，靠近边缘后切回 **16 ms**；关闭「悬停呼出」时收纳态停止高频光标轮询，仅静待热键/中键/托盘主动呼出。未贴边失焦淡出阶段为 **8 ms**；贴边滑入/滑出动画交由高分辨率 `FrameClock` 对齐显示刷新节拍推进，动画结束即停止调度。

## 贴边改框写入与合成器边界

贴边展开瞬间曾出现圆角或阴影跳变，定位并清理了以下应用侧根因（提交 `740ea15`、`9483e39`、`54457f0`、`e486eab`，并在 CPUI `shell.rs` 中严格延续该不变量）：

1. `decorate()` 与 `topmost()` 曾无条件重写 `GWL_EXSTYLE`、经由 winit 重设窗口层级/按钮掩码（导致 `WS_EX_TOOLWINDOW` 被抹掉并在下次显示时触发重新装饰）以及反复调用 `SetWindowRgn(NULL)`，不仅引起滑动期重建非客户区，还导致贴边一轮后窗体重新现身任务栏/Alt+Tab。
2. 现已将全部样式、区域、DWM 属性与层级改写改为对着 HWND 当前实时状态按需判重，拦截 `WM_STYLECHANGING` 阻止 winit 抹除工具窗口标记，并在贴边窗口外侧引入 `DOCK_OVERHANG_DIP = 10.0` 过伸使贴边侧系统圆角保持在屏幕外。

在真机窗口链路上实测改框计数结果如下（历史真机实测）：

| 窗口状态 | 收起改框写入 | 展开改框写入 | 说明 |
| --- | ---: | ---: | --- |
| 默认非置顶层级 | 1 笔 | 1 笔 | 仅动画起点临时升置顶与展开结束交回层级两次 |
| 开启「窗口始终置顶」 | **0 笔** | **0 笔** | 整个收起与展开滑动全程无任何样式、区域或层级写回 |

由于开启「窗口始终置顶」后本进程在滑动期间已实现 **0 笔** 改框写入，但桌面上在高速逐帧挪动窗口时仍可偶发观测到单帧圆角遮罩错拍，因此确认残余现象属于 **Windows DWM 合成器圆角遮罩与逐帧窗口位移动作之间的同步错帧**。本项目明确不与合成器逐帧对抗，仅保证应用侧在滑动期间除必要层级切换外不重建窗口框。

## 已验证并否决的方案

以下优化方案已在同机夹具上经实测否定并写入代码结论（提交 `764b608`），后续维护不应重复引入：

- **将整个 release profile 提高至 `opt-level = 2`**：历史测试中仅换取约 1.2 ms 收益却令二进制体积暴涨 +6.45 MB 且单帧耗时变差；当前默认维持 `opt-level = "z"`，仅将 `miniz_oxide`、`base64`、`serde_json` 与 `pinyin` 4 个小型计算热点依赖设为 `opt-level = 3`。
- **隐藏态调用 `EmptyWorkingSet`**：仅将任务管理器显示的 Working Set 表面压低至 ~435 KB，而实际 Private 提交内存纹丝不动，无助于降低真实内存占用，且唤醒后引发额外缺页中断。
- **限制 SQLite 页缓存 `PRAGMA cache_size = -4000`（4 MiB）**：由于图标 BLOB 列体积已超出 4 MiB，限制页缓存反而使 `Store::open` 全表读耗时翻倍（27.8 → 56.5 ms）；继续保持 SQLite 默认约 12.5 MiB 页缓存。
- **动画期主动设置 `SetWindowRgn` 裁剪**：对完全位于可见工作区内的窗口强制安装 HRGN 会关闭 DWM 抗锯齿圆角并造成高 DPI 锯齿边缘；现仅在多屏跨界会漏出邻屏像素时才按工作区矩形裁剪。
