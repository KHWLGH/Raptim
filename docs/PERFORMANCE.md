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

以下产物体积与依赖收敛数据来自当前 CPUI 工作区在 `x86_64-pc-windows-gnu`（Zig CC）下执行 `scripts/verify.ps1` 的无头发布构建实测（`opt-level = "z"`、`lto = true`、`codegen-units = 1`、`panic = "abort"`、`strip = true`，仅 `base64` 与 `serde_json` 2 个计算热点依赖启用 `opt-level = 3`）：

| 产物 / 指标 | Slint 历史基线 | 当前 CPUI 实测 | 变化 |
| --- | ---: | ---: | --- |
| `target/release/raptim.exe`（vs. GNU Slint 基线） | 14,020,608 B（13.37 MiB） | **4,920,320 B（4.69 MiB）** | ↓ **64.9%**（-8.68 MiB） |
| `target/release/raptim.exe`（vs. `0.2.3` MSVC Slint 正式版） | 13,393,920 B（12.77 MiB） | **4,920,320 B（4.69 MiB）** | ↓ **63.3%**（-8.08 MiB） |
| PE `.text` 段 | — | **3,837,440 B（3.66 MiB）** | — |
| PE `.rdata` 段 | ~5.60 MiB | **883,200 B（862.5 KiB）** | 移除 `parley` `icu_segmenter` 大表、`pinyin`、`url`/`idna` 与 `resvg` |
| PE `.rsrc` 段 | 68,096 B（66.5 KiB） | **67,584 B（66.0 KiB）** | 保持嵌入式 `raptim.ico` 与 `raptim.manifest` |
| 7z（`-mx=9`）压缩包体积 | ~4.71 MiB | **1,838,339 B（1.75 MiB）** | ↓ **62.8%** |
| `Cargo.lock` 锁定包总数 | 562 | **300** | **-262 包（↓ 46.6%）**（Windows x64 第三方依赖 90 个） |
| 系统动作矢量表（`raptim-icons-vec`） | 内嵌 SVG + `resvg` | 静态 `PathCmd` 表（约 **22.1 KiB** `.rodata`） | 零 `resvg` / `usvg` / `roxmltree` |

体积收敛的核心来源：

1. **前端迁移、双 crate vendored 裁剪与 `&mut dyn` 去单态化**：以随仓 vendored 的 **CPUI 0.4.0** 与 **cpui-render 0.4.0** 取代 Slint 1.18.0（消除约 14.2 MB 生成代码 `app.rs` 与 `parley` / `resvg` 栈）；在 `vendor/cpui/` 中通过 `&mut dyn FnMut` / `&mut dyn App` 适配并配合 `crates/raptim-cpui/src/ui_helpers.rs` 抽取非泛型构件（保持 0 稳态帧分配），同时将 `cpui-icons` 收敛为 37 项内置子集、用零分配 UAX#14/CJK 换行器替代 `icu_segmenter*`、在 `vendor/cpui-render/` 中关闭 `skrifa` 自动微调、合并 4× `zeno::stroke` 单态化并将 `png` 解码设为默认关闭特性（移除 `miniz_oxide` / `adler2`）。
2. **核心业务去依赖替换**：以 Windows 原生 **WIC**（`Win32_Graphics_Imaging`）与纯 Rust SSE2 预乘 Alpha 重采样器（`crates/raptim-core/src/icons/resample.rs`）替代 `image` / `png` / `zune-jpeg` / `fdeflate` / `flate2`；以内嵌约 56 KiB 的 `mozillazg/pinyin-data` 静态查表（`pinyin_table.rs` / `pinyin_plain.bin`）替代 `pinyin`；以 Win32 IDN 规范化器（`url_norm.rs`）替代 `url` / `idna`。
3. **编译期静态矢量路径与 64×64 徽标提取**：`crates/raptim-icons-vec/build.rs` 在编译期以纯 `std` 将 42 项 Lucide SVG 降为静态路径表（约 22.1 KiB `.rodata`）；`crates/raptim-cpui/build.rs` 仅提取 `ui/icons/raptim.ico` 中的 64×64 PNG 帧（4,204 B）用于界面绘制，避免将 65.5 KiB 多帧 `.ico` 重复打入 `.rdata`。
4. **保持 SQLite 编译裁剪**：`.cargo/config.toml` 继续按 MSVC / GNU 双目标裁剪 FTS3/FTS5/RTree/JSON1/动态扩展。

### 同机迁移前后实测对照（`scripts/perf-baseline.ps1`）

以下对照在同一台机器接通电源条件下通过 `scripts/perf-baseline.ps1` 采集：重构前基线为 [refactor-baseline.md](refactor-baseline.md)（`d19e7ea`，`x86_64-pc-windows-msvc`，`rustc 1.98.1`），重构后为提交 `d2646b9`（`x86_64-pc-windows-gnu` / Zig CC，`rustc 1.100.1`）。两轮构建工具链 ABI 与编译器版本不同，跨轮次对比主要反映架构与优化的综合结果：

| 类别 / 指标 | Slint 基线（`d19e7ea`） | CPUI 实测（`d2646b9`） | 变化 |
| --- | ---: | ---: | --- |
| `dev` 冷构建 / 改 UI 视图 / 改 `storage.rs` | 71.45 / 39.01 / 36.72 s | **43.14 / 4.12 / 7.36 s** | ↓ 39.6% / **↓ 89.4%** / **↓ 80.0%** |
| `release` 冷构建 / 改 `main.rs` | 216.72 / 77.56 s | **84.57 / 36.68 s** | **↓ 61.0%** / **↓ 52.7%** |
| `--silent`：首窗 / 首次输入空闲 | 19.6 / 41.5 ms | 22.1 / **35.0 ms** | +12.8% / **↓ 15.7%** |
| `--silent`：Private 内存 / 工作集 | 4,570 / 22,584 KiB | **2,988 / 13,776 KiB** | **↓ 34.6%** / **↓ 39.0%** |
| `--silent`：句柄 / 线程 / GDI / USER | 256 / 14 / 11 / 19 | **173 / 8 / 7 / 12** | 全面下降 |
| `--silent`：启动至静置 CPU / 空闲 10 s CPU | 46.9 / 0 ms | **31.2 / 0 ms** | ↓ 33.5% / 保持 0 ms |
| `-Visible`：首窗 / 可见 / 首次输入空闲 | 24.3 / 25.3 / 50.0 ms | 27.1 / 28.9 / **39.6 ms** | +11.5% / +14.2% / **↓ 20.8%** |
| `-Visible`：Private 内存 / 工作集 / 峰值工作集 | 11,668 / 32,780 / 33,020 KiB | **6,702 / 25,644 / 28,988 KiB** | **↓ 42.6%** / ↓ 21.8% / ↓ 12.2% |
| `-Visible`：句柄 / 线程 / GDI / USER / CPU | 281 / 18 / 16 / 28 / 164.1 ms | 284 / 18 / **13** / 28 / **101.6 ms** | GDI ↓ 3 · CPU **↓ 38.1%** |
| `perf_bench`：`Store::open`（300 / 1,000 项） | 1.458 / 3.213 ms | 1.456 / 3.415 ms | 持平 / +6.3% |
| `perf_bench`：`entries_meta`（300 / 1,000 项） | 267.5 / 870.9 µs | **244.4 / 860.6 µs** | ↓ 8.6% / ↓ 1.2% |
| `perf_bench`：`search_sync_cold`（300 / 1,000 项） | 306.3 / 1,033 µs | 306.3 / 1,028 µs | 持平 |
| `perf_bench`：`search_sync_noop`（300 / 1,000 项） | 19.8 / 63.2 µs | **17.5** / 63.5 µs | ↓ 11.6% / 持平 |
| `perf_bench`：`search_query` 6 组总耗时（300 / 1,000 项） | 92.0 / 323.5 µs | **88.2 / 307.5 µs** | ↓ 4.1% / ↓ 4.9% |
| `perf_bench`：36 图标视口解码 48 px（300 / 1,000 项） | 6.126 / 5.264 ms | **1.256 / 1.281 ms** | **↓ 79.5% / ↓ 75.7%** |
| `perf_bench`：36 图标视口解码 64 px（300 / 1,000 项） | 8.573 / 8.145 ms | **1.290 / 1.269 ms** | **↓ 85.0% / ↓ 84.4%** |
| `perf_bench`：列表显示路径投影（300 / 1,000 项） | 27.6 / 92.6 µs | **4.2 / 13.9 µs** | **↓ 84.8% / ↓ 85.0%** |

> 说明：`add_entries`（`42.98 → 2.46 ms`）与 `export_validate`（`52.81 / 174.68 → 1.34 / 4.63 ms`）的降幅主要来自 WIC PNG 编码把确定性合成夹具图标由 `25,417 B` 压缩至 `837 B`（`raptim.db` 由 `7,823,360 B` 降至 `450,560 B`），不应单纯解读为 SQLite 写入提速。`--silent` 10 s 空闲后 Private 内存保持 `2,988 KiB` 无增长，两轮探针 `runs_without_tray` 均为 `0`。

> [!NOTE]
> **真机运行期验收边界**：同机 300 项夹具运行期探针（`scripts/perf-baseline.ps1`）已完成采集；但**个人真实大库长期驻留、真实浏览器 OLE 拖放、混合 DPI 显示器热插拔、精确触控板双指缩放、讲述人/高对比度及全屏游戏勿扰**仍需人工真机验收。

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

- **Windows WIC 编解码与缩略入库（`STORE_MAX = 128`）**：本地图标提取按优先级依次从 PE（`.exe` / `.dll` 等）`RT_GROUP_ICON` 与 `.ico` 文件直取最高分辨率帧（包含 `.lnk` 自定义图标定位，并兼容嵌入 RGB/调色板 PNG 帧）、通过 `IShellItemImageFactory` 请求 256 px 壳层图像（含 UWP / MSIX 应用高分 Logo），最后回退 `SHGetImageList(SHIL_JUMBO)` 并自动裁去小图标左上角 256 px 透明留白；所有 PNG / JPEG / ICO 解码与入库 PNG 编码均经 Windows 原生 **WIC**（`crates/raptim-core/src/icons/wic.rs`）完成，落库前通过纯 Rust 预乘 Alpha `Lanczos3` 重采样器（`resample.rs`）降采样至最大边 **128 px** 的 PNG（项目网格最大逻辑尺寸 44 px，足够覆盖高 DPI 显示）。
- **分离的元数据与去重索引扫描**：启动校验在单次 `DEFERRED` 只读事务快照内读取 `payload`、图标长度、图标类型与 `PRAGMA data_version`，不选择 `icon` BLOB 或尾随的 `dup_key`；去重键通过 `entries_collection` 覆盖索引单独校验。`PRAGMA data_version` 未变化时元数据刷新走轻量快路径，外部连接写入后再执行完整校验、坏键修复并触发全量图标失效。启动和列表刷新只读取元数据与图标存在标记，视口缓存缺失时批量读取 BLOB 并通过 `request_owned_for` 移交解码线程。
- **1:1 物理尺寸解码、多尺寸 16 MiB LRU 缓存与零复制 `cpui::Bitmap` 记忆化**：
  - 主网格与搜索结果仅对当前视口及上下预留带按 `target_physical_edge` 请求后台解码（同时保留 `decode_bucket` 供兼容调用）；运行期重采样在预乘 Alpha 空间执行（降采样 >2× 用 `Lanczos3`，其余用 `CatmullRom`），消除透明边缘暗边。
  - `raptim_core::icons::Cache` 首次请求时惰性启动 2–4 个 `256 KiB` 栈解码工作线程（每线程复用独立 COM/WIC 会话），最多排队 64 项；显示尺寸变化时递增单调 `generation` 令牌并清空旧队列，过期任务在解码前静默跳过。缓存以 `(id, edge)` 为键并维护 **16 MiB** 字节上限，超出时优先淘汰非可见项。
  - `crates/raptim-cpui/src/icons.rs` 中的 `IconStore` 将已解码的 `Arc<[u8]>` 直接包装为带稳定单调键的 `cpui::Bitmap`（零像素复制），使 CPUI 的脏矩形损伤跟踪器跨帧跳过未变化图标；42 项内置 `SystemAction` 图标则由 `raptim-icons-vec` 按需光栅化并按 `(action, edge)` 缓存（上限 256 项），完全不依赖 `resvg`。

## 事件循环、窗口生命周期与渲染调度

- **搜索索引懒初始化与紧凑文档**：`SearchIndex` 在首次非空搜索时才构建拼音/首字母文档（启动零开销）；`SearchIndex::sync` 用 `(name, aliases, notes)` 的长度前缀 `u64` 指纹、顺序文档向量与惰性 `OnceCell` ID 索引复用未变化项目，无变化同步会提前返回。每个文档把名称、拼音、首字母与备注压入单次堆分配的 NUL 分隔字符串区（`[names]\0[full]\0[initials]\0[notes]`），配合可复用构建草稿缓冲、ASCII 罗马化/去重快路径、单次 `str::find` 早剪枝与作用域过滤查询显著压低分配与扫描成本。
- **CPUI 稳态零分配与按需销毁辅助状态**：`vendor/cpui` 通过 `zero_alloc` 测试保证稳态帧零堆分配并采用脏矩形局部重绘；设置窗口与编辑窗口关闭时直接销毁对应 CPUI 窗口释放帧缓冲（设置窗记住上次分页），Apache-2.0 许可证全文与 `THIRD_PARTY_NOTICES.md` 文本行仅在打开法律声明弹窗时按需切分，关闭弹窗或恢复确认/工具面板时同步清空并 `shrink_to_fit()` 回收临时缓冲（`pending_import`、`discovered_apps`、`broken_items`、`installed_apps`、`conversion_preview`）。
- **轻量后台线程、零扫描字体与按需初始化**：`system_dark_mode()` 结果缓存在 `AtomicU8` 中并在 `WM_SETTINGCHANGE`（`SystemThemeChanged`）时失效；`ensure_custom_frame` 以窗口属性守卫 `SetWindowSubclass` 避免重复挂载；`classify_foreground` 先比对本进程 PID 再查询类名；启动期直连 `%SystemRoot%\Fonts`（含 `FontSpec::PathIndex` 直读 `msyh.ttc` 索引与常见 Windows 字体粗细快速路径、延迟等宽斜体查找），彻底消除 683 文件字体目录扫描；`--silent` 按需延迟创建 `WINDOW_MAIN`，`WS_EX_TOOLWINDOW` 建窗路径避免 `winit` 同步 `CLSID_TaskbarList` COM IPC，可见启动首帧后再初始化托盘/钩子与 OLE 拖放；`FrameClock` 与 `DirectManipulation` 触控板分别延迟至首次贴边动画与首次 `DM_POINTERHITTEST` 触控板手势时初始化；`Scheduler` 改经 `AppControl::wake_at` 在事件循环内定时唤醒（零独立调度线程），应用唤醒走 `request_app_frame` 路径使空闲 2 秒后 `softbuffer` 自动释放 DIB 缓冲（`set_occluded(true)` 同步释放）；其余纯等待线程（`FrameClock`、热键、单实例监听、鼠标钩子）使用 128 KiB 紧凑栈，前台监听与图标解码线程使用 256 KiB 栈。
- **按状态自适应唤醒**：
  - 主窗口、设置与编辑窗口均隐藏且保护态正常时，500 ms 常规巡检与交互定时器全部停止（`should_poll_tick` 返回 `false`），`AppControl::wake_at` 不挂起定时且第二实例静默阻塞等待系统唤醒信号，实现隐藏态零轮询。
  - 贴边收纳态下 CPUI 事件循环不挂载任何交互定时器（保持 `WINDOW_MAIN` 常驻映射以杜绝圆角跳变）；边缘感应由惰性 `EdgeWatcher`（`edge-dock-watcher`，128 KiB 栈）通过 Raw Input `RIDEV_INPUTSINK`（鼠标静止 0 Hz，移动 12 ms 节流 + 16 ms 尾部补采样；RDP/注册失败自动回退 32 ms `SetTimer`）独立接管。开启系统动画且 `FrameClock` 可用时，贴边滑入/滑出与未贴边失焦淡出（`100 ms` 等待 + `130 ms` 二次缓出）由高分辨率 `FrameClock` 对齐 DWM VBlank 节拍推进（`FrameClock` 启动失败或关闭动画时回退 **8 ms** 交互定时器），动画结束即停止调度。

## 贴边改框写入与合成器边界

贴边展开瞬间曾出现圆角或阴影跳变，定位并清理了以下应用侧根因（提交 `740ea15`、`9483e39`、`54457f0`、`e486eab`，并在 CPUI `shell.rs` 中严格延续该不变量）：

1. `decorate()` 与 `topmost()` 曾无条件重写 `GWL_EXSTYLE`、经由 winit 重设窗口层级/按钮掩码（导致 `WS_EX_TOOLWINDOW` 被抹掉并在下次显示时触发重新装饰）以及反复调用 `SetWindowRgn(NULL)`，不仅引起滑动期重建非客户区，还导致贴边一轮后窗体重新现身任务栏/Alt+Tab。
2. 现已将全部样式、区域、DWM 属性与层级改写改为对着 HWND 当前实时状态按需判重，拦截 `WM_STYLECHANGING` 阻止 winit 抹除工具窗口标记，并在混合架构中继续保留 `DOCK_OVERHANG_DIP = 10.0`、`move_clipped`、`finish_edge_motion`、`set_collapsed_appearance` 与停靠 `WM_DPICHANGED` 过滤（常态收起/展开不走 `SW_HIDE` / `SW_SHOWNOACTIVATE`），同时由解耦的 `EdgeWatcher` 接管 0 Hz 静止边缘感应。

在真机窗口链路上实测改框计数结果如下（历史真机实测）：

| 窗口状态 | 收起改框写入 | 展开改框写入 | 说明 |
| --- | ---: | ---: | --- |
| 默认非置顶层级 | 1 笔 | 1 笔 | 仅动画起点临时升置顶与展开结束交回层级两次 |
| 开启「窗口始终置顶」 | **0 笔** | **0 笔** | 整个收起与展开滑动全程无任何样式、区域或层级写回 |

由于开启「窗口始终置顶」后本进程在滑动期间已实现 **0 笔** 改框写入，但桌面上在高速逐帧挪动窗口时仍可偶发观测到单帧圆角遮罩错拍，因此确认残余现象属于 **Windows DWM 合成器圆角遮罩与逐帧窗口位移动作之间的同步错帧**。本项目明确不与合成器逐帧对抗，仅保证应用侧在滑动期间除必要层级切换外不重建窗口框。

## 已验证并否决的方案

以下优化方案已在同机夹具上经实测否定并写入代码结论（提交 `764b608`），后续维护不应重复引入：

- **将整个 release profile 提高至 `opt-level = 2`**：历史测试中仅换取约 1.2 ms 收益却令二进制体积暴涨 +6.45 MB 且单帧耗时变差；当前默认维持 `opt-level = "z"`，仅将 `base64` 与 `serde_json` 2 个小型计算热点依赖设为 `opt-level = 3`。
- **隐藏态调用 `EmptyWorkingSet`**：仅将任务管理器显示的 Working Set 表面压低至 ~435 KB，而实际 Private 提交内存纹丝不动，无助于降低真实内存占用，且唤醒后引发额外缺页中断。
- **限制 SQLite 页缓存 `PRAGMA cache_size = -4000`（4 MiB）**：由于图标 BLOB 列体积已超出 4 MiB，限制页缓存反而使 `Store::open` 全表读耗时翻倍（27.8 → 56.5 ms）；继续保持 SQLite 默认约 12.5 MiB 页缓存。
- **动画期主动设置 `SetWindowRgn` 裁剪**：对完全位于可见工作区内的窗口强制安装 HRGN 会关闭 DWM 抗锯齿圆角并造成高 DPI 锯齿边缘；现仅在多屏跨界会漏出邻屏像素时才按工作区矩形裁剪。
