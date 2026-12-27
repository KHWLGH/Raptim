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

以下产物体积与依赖收敛数据来自当前 `0.3.10` 工作区在 `x86_64-pc-windows-gnu`（Zig CC）下执行 `scripts/verify.ps1 -Release`（含动态 `--remap-path-prefix`）的无头发布构建实测（`opt-level = "z"`、`lto = true`、`codegen-units = 1`、`panic = "abort"`、`strip = true`，仅 `base64` 与 `serde_json` 2 个计算热点依赖启用 `opt-level = 3`）：

| 产物 / 指标 | 对照基线 | `0.3.10` CPUI 实测 | 变化 |
| --- | ---: | ---: | --- |
| `raptim.exe`（vs. GNU Slint 基线） | 14,020,608 B（13.37 MiB） | **5,173,760 B（4.93 MiB）** | ↓ **63.1%**（-8.44 MiB） |
| `raptim.exe`（vs. `0.2.3` MSVC Slint 正式版） | 13,393,920 B（12.77 MiB） | **5,173,760 B（4.93 MiB）** | ↓ **61.4%**（-7.84 MiB） |
| `raptim.exe`（与 `0.3.9` 对比） | 5,157,888 B（4.92 MiB） | **5,173,760 B（4.93 MiB）** | **增加 15.5 KiB（15,872 B）** |
| Windows x64 发布 ZIP（与 `0.3.9` 对比） | 2,639,973 B | **2,649,752 B（2.53 MiB）** | 增加 9,779 B，含许可证与第三方声明 |
| PE `.text` 段 | — | **4,121,088 B（3.93 MiB）** | — |
| PE `.rdata` 段 | ~5.60 MiB | **848,896 B（829.0 KiB）** | 移除 `unicode-properties`、定点压缩矢量表、`.rsrc` 徽标去重与 `--remap-path-prefix` |
| PE `.pdata` 段 | — | **103,936 B（101.5 KiB）** | Windows x64 展开表 |
| PE `.rsrc` 段 | 68,096 B（66.5 KiB） | **65,536 B（64.0 KiB）** | `raptim.ico` PNG 帧无损重压缩 + 嵌入式 `raptim.manifest` |
| 仅压缩 EXE（7z `-mx=9`） | ~4.71 MiB | **1,940,249 B（1.85 MiB）** | ↓ **60.7%**（`d2646b9` 迁移初期基线为 1,838,339 B） |
| `Cargo.lock` 锁定包总数 | 562 | **299** | **-263 包（↓ 46.8%）**（Windows x64 第三方依赖 89 个） |
| 系统动作矢量表（`raptim-icons-vec`） | 内嵌 SVG + `resvg` | 定点命令流（**6,301 B / 6.15 KiB** `.rodata`） | 由 22.1 KiB `PathCmd` 进一步压缩，零 `resvg` |

体积收敛的核心来源：

1. **前端迁移、双 crate vendored 裁剪与 `&mut dyn` 去单态化**：以随仓 vendored 的 **CPUI 0.4.0** 与 **cpui-render 0.4.0** 取代 Slint 1.18.0（消除约 14.2 MB 生成代码 `app.rs` 与 `parley` / `resvg` 栈）；在 `vendor/cpui/` 中通过 `&mut dyn FnMut` / `&mut dyn App` 适配并配合 `crates/raptim-cpui/src/ui_helpers.rs` 抽取非泛型构件（`0.3.9` 进一步对 `Renderer::draw_frame` / `draw_transparent`、`CpuiApp::run_file_dialog` 12× 线程闭包与 `Container` 交互样式去单态化，保持 0 稳态帧分配），剔除 `i18n`、`cpui-icons`、`icu_segmenter*`、`png` 与 `unicode-properties`（替换为 2,452 B 紧凑区间二分表 + `char::is_alphanumeric()`），在 `vendor/cpui-render/` 中删除 `-Oz` 下无效的 12 组 `avx2` 标量克隆体并改用显式 SSE2 混合，非微调轮廓绕开 `ScalerFont` 直连 `read-fonts`（注：上游 `skrifa 0.50` 将 `glyf`/`cff` 解释器设为 `pub(crate)`，未新增 vendored `skrifa` 前微调分支仍保留 `autohint`）。
2. **核心业务去依赖替换与排序收敛**：以 Windows 原生 **WIC**（`Win32_Graphics_Imaging`）与纯 Rust SSE2 预乘 Alpha 重采样器（`crates/raptim-core/src/icons/resample.rs`）替代 `image` / `png` / `zune-jpeg` / `fdeflate` / `flate2`；以内嵌约 56 KiB 的 `mozillazg/pinyin-data` 静态查表（`pinyin_table.rs` / `pinyin_plain.bin`）替代 `pinyin`；以 Win32 IDN 规范化器（`url_norm.rs`）替代 `url` / `idna`；`0.3.9` 另将 Maye 导入器去除 `HashMap` 中转，并收敛多处 `core::slice::sort` 为非稳定或索引排序。
3. **编译期定点矢量命令流、`.rsrc` 徽标直读与路径脱敏**：`crates/raptim-icons-vec/build.rs` 在编译期以纯 `std` 将 42 项 Lucide SVG 降为 `u8` 操作码 + Q6.9 `i16` 定点坐标表（**6,301 B / 6.15 KiB** `.rodata`）；Windows 下 `app_logo_bitmap()` 直接经 `FindResourceW`/`LoadResource`/`LockResource` 读取 `.rsrc` 中的 64×64 PNG 帧（不再在 `.rdata` 重复嵌入 `app_logo.png`，仅在无 `.rsrc` 的测试/`ui_preview` 环境回退读取磁盘 `.ico`），并无损重压缩 `raptim.ico` PNG 帧；`scripts/verify.ps1` 发布构建动态注入 `--remap-path-prefix`（剥离本机绝对路径，体积减约 10 KiB）。
4. **保持 SQLite 编译裁剪**：`.cargo/config.toml` 继续按 MSVC / GNU 双目标裁剪 FTS3/FTS5/RTree/JSON1/动态扩展。

### 同机前后实测对照（`scripts/perf-baseline.ps1`）

以下对照在同一台机器接通电源条件下通过 `scripts/perf-baseline.ps1` 采集：Slint 基线为 [refactor-baseline.md](refactor-baseline.md)（`d19e7ea`，`x86_64-pc-windows-msvc`，`rustc 1.98.1`），迁移初期为 `d2646b9`（`x86_64-pc-windows-gnu` / Zig CC，`rustc 1.100.1`），`0.3.9` 为独立目录 `target/perf-0.3.9`（`BenchRuns = 5`，无 `-Visible` 无头采集，未带 `--remap-path-prefix` 时产物 `5,168,128 B`）。`0.3.9` 列的 `-Visible` 项未重新运行，保留 `d2646b9` 实测供参考并显式标注：

| 类别 / 指标 | Slint 基线（`d19e7ea`） | CPUI 迁移基线（`d2646b9`） | `0.3.9` 实测 | 相对 `d2646b9` |
| --- | ---: | ---: | ---: | --- |
| `--silent`：首窗 / 首次输入空闲 | 19.6 / 41.5 ms | 22.1 / 35.0 ms | 32.7 / 55.1 ms | +10.6 / +20.1 ms |
| `--silent`：Private 内存 / 工作集 | 4,570 / 22,584 KiB | 2,988 / 13,776 KiB | **2,996 / 13,928 KiB** | 持平（10 s 空闲后仍 2,996 KiB） |
| `--silent`：句柄 / 线程 / GDI / USER | 256 / 14 / 11 / 19 | 173 / 8 / 7 / 12 | **173 / 8 / 7 / 12** | 持平 |
| `--silent`：启动至静置 CPU / 空闲 10 s CPU | 46.9 / 0 ms | 31.2 / 0 ms | 39.1 / **0 ms** | +7.9 / 保持 0 ms |
| `-Visible`：首窗 / 可见 / 首次输入空闲 | 24.3 / 25.3 / 50.0 ms | 27.1 / 28.9 / 39.6 ms | *未重跑* | — |
| `-Visible`：Private / 工作集 / 峰值工作集 | 11,668 / 32,780 / 33,020 KiB | 6,702 / 25,644 / 28,988 KiB | *未重跑* | — |
| `-Visible`：句柄 / 线程 / GDI / USER / CPU | 281 / 18 / 16 / 28 / 164.1 ms | 284 / 18 / 13 / 28 / 101.6 ms | *未重跑* | — |
| `perf_bench`：`Store::open`（300 / 1,000 项） | 1.458 / 3.213 ms | 1.456 / 3.415 ms | **1.422 / 3.214 ms** | ↓ 2.3% / ↓ 5.9% |
| `perf_bench`：`entries_meta`（300 / 1,000 项） | 267.5 / 870.9 µs | 244.4 / 860.6 µs | 253.4 / **823.2 µs** | +3.7% / ↓ 4.3% |
| `perf_bench`：`search_sync_cold`（300 / 1,000 项） | 306.3 / 1,033 µs | 306.3 / 1,028 µs | **289.9 / 941.5 µs** | ↓ 5.4% / ↓ 8.4% |
| `perf_bench`：`search_sync_noop`（300 / 1,000 项） | 19.8 / 63.2 µs | 17.5 / 63.5 µs | **7.9 / 25.8 µs** | **↓ 54.9% / ↓ 59.4%** |
| `perf_bench`：`search_query` 6 组总耗时（300 / 1,000 项） | 92.0 / 323.5 µs | 88.2 / 307.5 µs | **55.4 / 188.0 µs** | **↓ 37.2% / ↓ 38.9%** |
| `perf_bench`：36 图标视口解码 48 px（300 / 1,000 项） | 6.126 / 5.264 ms | 1.256 / 1.281 ms | 1.342 / **1.005 ms** | +6.8% / **↓ 21.5%** |
| `perf_bench`：36 图标视口解码 64 px（300 / 1,000 项） | 8.573 / 8.145 ms | 1.290 / 1.269 ms | 1.317 / **0.951 ms** | +2.1% / **↓ 25.0%** |
| `perf_bench`：列表显示路径投影（300 / 1,000 项） | 27.6 / 92.6 µs | 4.2 / 13.9 µs | 4.6 / 14.8 µs | 持平 |
| `perf_bench`：`add_entries`（300 项） / `export_validate`（1,000 项） | 42.98 / 174.68 ms | 2.46 / 4.63 ms | **2.30 / 4.60 ms** | ↓ 6.5% / ↓ 0.7% |

> 说明：`perf_bench` 夹具中合成图标全像素不透明（`alpha = 255`）且每轮重建 `Cache::new`，因此未覆盖 `0.3.9` 新增的半透明图标 SSE2 反预乘提速与空闲解码线程回收收益。`add_entries` 与 `export_validate` 相对 Slint 基线的大幅下降仍主要来自 WIC PNG 编码把确定性合成夹具图标由 `25,417 B` 压缩至 `837 B`（`raptim.db` 由 `7,823,360 B` 降至 `450,560 B`）。`--silent` 10 s 空闲后 Private 内存保持 `2,996 KiB` 无增长，`runs_without_tray` 为 `0`。

> [!NOTE]
> **真机运行期验收边界**：同机 300 项夹具 `--silent` 与 `perf_bench` 已于 `0.3.9` 完成重采；**`0.3.9` `-Visible` 桌面探针、贴边久置 >2 s 无闪展开观感、个人真实大库长期驻留、真实浏览器 OLE 拖放、混合 DPI 显示器热插拔、精确触控板双指缩放、讲述人/高对比度及全屏游戏勿扰**仍需人工真机验收。

### 0.3.10 搜索和瀑布流优化

在同一台 Windows 机器上使用 `rustc 1.100.1`、`x86_64-pc-windows-gnu` 和 Release 配置，对比本轮优化前后的合成数据。

| 场景 | 优化前 | 优化后 |
| --- | ---: | ---: |
| 300 项，全库搜索每次均摊 | 8.63 µs | 5.50–5.67 µs |
| 1,000 项，全库搜索每次均摊 | 29.80 µs | 20.03–22.63 µs |
| 10,000 项，50 个有内容的分类，瀑布流离屏重绘每帧 | 1.25–1.32 ms | 0.098–0.102 ms |
| `scripts/verify.ps1` 搜索优化阶段构建 | 5,157,888 B | 5,166,592 B |

- 搜索使用 `cargo run --release --locked --example perf_bench`，预热 3 轮后取 15 轮的六词组合耗时中位数，再除以 6。优化前测一次，优化后列出最终代码连续四次的范围。全库查询优先扫描紧凑索引，单词查询把首个匹配器放在栈上，匹配到完整名称或别名时可直接确定最高排名。
- 瀑布流用临时 `ViewHarness` 测量，窗口为 396 × 540 DIP、缩放 100%，项目为按分类交错排列的合成网址，视口固定。预热 24 帧后测 31 组，每组 10 帧，列出两次运行的每帧中位数范围。这里测量离屏重复绘制，桌面合成、冷启动和实际滑动动画需单独测量。
- 每次载入项目快照时按分类建立有序 ID 列表，每个项目额外保存一个 `i64`，另有容器开销。重绘复用当前行布局和导航顺序，数据刷新、切换范围、列数或行高变化、折叠分类和切换多选模式时重建。首屏预取按需遍历分类，达到图标预算即停止。

### 0.3.10 链接处理优化

在同一台 Windows 机器上用 `rustc 1.100.1` 和 `x86_64-pc-windows-gnu` 运行 `cargo run --release --locked --example perf_bench`。优化前后各取三次运行，每次预热 3 轮、计时 15 轮。下表列出三次中位数的范围，系统负载会影响短耗时测量。

| 场景 | 优化前 | 优化后 |
| --- | ---: | ---: |
| 解析 500 条含查询和片段的 HTTPS 文本链接 | 1.523–1.794 ms | 0.652–0.675 ms |
| 300 项库中重复添加 1 条已有链接 | 80.6–102.9 µs | 8.0–14.2 µs |
| 1,000 项库中重复添加 1 条已有链接 | 282.0–305.6 µs | 8.2–9.7 µs |
| `scripts/verify.ps1` 阶段构建（已支持快捷方式，修复拖入高亮前） | 5,166,592 B | 5,174,272 B |

`url_drop_parse_500` 计量文本解析和构造项目的开销。`duplicate_link_300` 和 `duplicate_link_1000` 计量已打开的本地 SQLite 库中 `Store::add_entries` 的事务耗时。单项查重直接查询分类与目标键，全部重复时跳过位置计算和界面刷新。图标提取、OLE 交互、客户端启动和桌面绘制另行验收。

<a name="存储与启动实测"></a>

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
  - 主网格与搜索结果仅对当前视口及上下预留带按 `target_physical_edge` 请求后台解码（初始预取收紧为 **48–64 项**，同时保留 `decode_bucket` 供兼容调用）；运行期重采样在预乘 Alpha 空间执行（降采样 >2× 用 `Lanczos3`，其余用 `CatmullRom`），`0.3.9` 对半透明图标启用 4 像素 SSE2 掩码反预乘并改用按 `v_taps` 窗口的 L1d 环形缓冲，消除透明边缘暗边与全高矩阵溢出；WIC 解码非 32bpp 帧优先转原生 `32bppBGRA`，壳层透明边裁切消除除法并外圈早退。
  - `raptim_core::icons::Cache` 首次请求时惰性启动 2–4 个 `256 KiB` 栈解码工作线程（每线程复用独立 COM/WIC 会话），最多排队 64 项；**空闲 5 秒且队列为空时自动释放 `decode_buf`/`ResampleScratch` 并退出线程回收句柄**（由 `ensure_workers` 按需拉起）。显示尺寸变化时递增单调 `generation` 令牌并清空旧队列，缓存以 `(id, edge)` 为键并维护 **16 MiB** 字节上限。
  - `crates/raptim-cpui/src/icons.rs` 中的 `IconStore` 将已解码的 `Arc<[u8]>` 直接包装为带稳定单调键的 `cpui::Bitmap`（零像素复制），主窗隐藏或贴边收纳完成时同步收缩并清空 `system_bitmaps`；42 项内置 `SystemAction` 图标则由 `raptim-icons-vec` 按需经无字体轻量 `VectorRasterizer` 光栅化并按 `(action, edge)` 缓存（上限 256 项），完全不依赖 `resvg` 也不常驻 `FontSystem`。

## 事件循环、窗口生命周期与渲染调度

- **搜索索引懒初始化与单一连续文本 Arena**：`SearchIndex` 在首次非空搜索时才构建拼音/首字母文档（启动零开销）；`SearchIndex::sync` 用轻量 64-bit 分块指纹与惰性 `OnceCell` ID 索引复用未变化项目，所有文档压缩至单一连续 `String` Arena + 紧凑偏移（千项冷同步堆分配由 1,001 次降至 2 次），配合提升式 SSE2 子串过滤与延迟触碰 `Entry`。
- **CPUI 稳态零分配、滚动搬移与渲染缓存回收**：`vendor/cpui` 通过 `zero_alloc` 测试保证稳态帧零堆分配并采用脏矩形局部重绘；`0.3.9` 打通无阴影不透明滚动区的像素搬移（主网格外层圆角框与内层直角滚动裁剪解耦）、对未命中脏区的裁剪子树整棵跳过、在 `cpui-render` 采用显式 SSE2 混合与 `0`/`255` 覆盖率及全透明像素短路，并将窗内搜索与批量路径转换预览表改用 `ui.list` 视口虚拟化；多窗输入时后台未受损窗口改走 `request_app_frame(false)` 跳过全窗呈现；所有打开窗口均隐藏或遮挡时回收共享 `GlyphCache`/`LineCache`/`StrokeCache`；设置与编辑窗关闭时直接销毁释放帧缓冲，法律声明文本按需切分并在关闭后回收临时缓冲。
- **轻量后台线程、零扫描字体与两拍无闪展开**：`system_dark_mode()` 与 `system_locale()` 结果均缓存在 `AtomicU8` 中并在 `WM_SETTINGCHANGE`（`SystemThemeChanged`）时失效；`mouse_hook_proc` 左键路径实现零堆分配与免 UIPI 令牌探测；`.lnk` 解析移除 80–128 KiB 巨型栈帧并在扫描中复用同一 `IShellLinkW`；启动期直连 `%SystemRoot%\Fonts`（含 `FontSpec::PathIndex` 直读 `msyh.ttc` 索引与常见 Windows 字体粗细快速路径），消除字体目录扫描；`--silent` 按需延迟创建 `WINDOW_MAIN`，`WS_EX_TOOLWINDOW` 建窗避免 `winit` 同步 `CLSID_TaskbarList` COM IPC；`FrameClock` 与 `DirectManipulation` 延迟按需初始化；`Scheduler` 改经 `AppControl::wake_at` 定时唤醒（零独立调度线程），`softbuffer` 空闲 2 秒释放 DIB 时同步标记 `stale`；贴边收纳超过 2 秒后再展开时，先在遮挡/停靠态经 `AppControl::paint_window_now` 同步预绘完整界面（冷唤醒首帧亦跳过空白收纳快路径），下一拍再解除遮挡、启动滑出动画并在需要时聚焦。其余纯等待线程（`FrameClock`、热键、单实例监听、鼠标钩子、`EdgeWatcher`）使用 128 KiB 紧凑栈，`Tray` 显式设为 256 KiB 栈（安全适配 `TrackPopupMenuEx`），前台监听与按需图标解码线程使用 256 KiB 栈。
- **按状态自适应唤醒**：
  - 主窗口、设置与编辑窗口均隐藏且保护态正常时，500 ms 常规巡检与交互定时器全部停止（`should_poll_tick` 返回 `false`），`AppControl::wake_at` 不挂起定时且第二实例静默阻塞等待系统唤醒信号，实现隐藏态零轮询。
  - 贴边展开且静止、已固定或有弹窗/子窗打开时停用 62.5 Hz 空转轮询（指针离窗倒计时期间单次 `wake_at` 唤醒，指针在窗内仅 250 ms 兜底且无变更不标脏，配合 `update_needs_redraw()` 与 `WM_MOUSELEAVE` 即时响应）。贴边收纳态下 CPUI 事件循环不挂载任何交互定时器，无露边条（`strip == 0`）收纳时停止 500 ms 巡检并标记 `WINDOW_MAIN` 遮挡释放缓冲，有露边条时保留轻量 500 ms 全屏矩形检测（无变更不触发渲染）。边缘感应由惰性 `EdgeWatcher`（`edge-dock-watcher`，128 KiB 栈）通过 Raw Input `RIDEV_INPUTSINK`（鼠标静止 0 Hz，移动 12 ms 节流 + 16 ms 尾部补采样；RDP/注册失败自动回退 32 ms `SetTimer`）独立接管。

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
