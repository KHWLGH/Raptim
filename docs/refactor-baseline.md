# 重构基线（refactor 分支）

[English](en/refactor-baseline.md)

本文件记录 `refactor` 分支开始重构前的验证门禁、性能与代码规模基线，供后续每一步重构与性能优化对照。完整原始数据（含逐次启动样本与 min/max）见 [refactor-baseline.json](refactor-baseline.json)。

## 采集环境与方法

| 项目 | 值 |
| --- | --- |
| 基线代码 | `cdd6279`（Raptim 0.2.3）；采集时 HEAD 为 `d19e7ea`（仅新增文档，产品代码相同） |
| 采集时间 | 2026-12-19 10:07（UTC+8） |
| 机器 | Intel Core Ultra 9 285H（16 逻辑核）· 31.4 GiB 内存 · Windows 11 build 26300 · 接通电源 |
| 工具链 | `rustc 1.98.1 (48a229cea 2026-09-01)` · `x86_64-pc-windows-msvc` |
| 目标目录 | `target/perf`（采集前清空，冷构建） |

```powershell
# 性能数据（构建耗时 + 5 轮 perf_bench + 产物体积 + 静默/可见启动各 6 次）
powershell -File scripts/perf-baseline.ps1 -Clean -BuildTimes -Visible -BenchRuns 5 -OutFile docs/refactor-baseline.json
# 验证门禁（同一目标目录）
powershell -File scripts/verify.ps1 -TargetDir target\perf
```

> [!IMPORTANT]
> 对比时请在同一台机器、接通电源、相同 `-TargetDir` 与参数下重跑上面的命令，只与本表比较。`docs/PERFORMANCE.md` 中的历史数字采集条件不同（例如 36 图标视口解码历史值 3.46 ms，本次 6.13 ms），不能直接对照。`raptim.exe` 体积也会随目标目录路径变化（`target/` 为 13,393,920 B，`target/perf/` 为 13,394,432 B）。

## 验证门禁

`scripts/verify.ps1` 全部通过：rustfmt、clippy（`-D warnings`）、test、release build。

| 测试目标 | 通过 / 总数 |
| --- | --- |
| `src/lib.rs` 单元测试 | 184 / 184 |
| `src/main.rs` 单元测试 | 6 / 6 |
| `examples/perf_bench.rs` | 0 / 0 |
| `examples/ui_preview/main.rs` | 9 / 9 |
| **合计** | **199 / 199** |

### 已知不稳定测试

`platform::windows_impl::discovery::tests::shell_icon_extracts_unframed_vbs_icon` 在首次冷构建门禁中失败过一次（`vbs icon should not be empty`，`src/platform/discovery.rs:752`），之后单独重跑与另外两次完整门禁均通过。推测与冷启动时 Windows Shell 图标提取在并行测试下的时序有关，属于**重构前即存在**的环境相关问题。重构期间若再次出现，先单独重跑确认。

## 构建耗时

| 场景 | 耗时 |
| --- | ---: |
| dev 冷构建 `cargo build` | 71.45 s |
| dev 无改动重建 | 0.69 s |
| dev 修改 `src/main.rs`（仅二进制） | 2.94 s |
| dev 修改 `src/storage.rs`（库 + 二进制） | 36.72 s |
| dev 修改 `ui/app.slint`（Slint 重新生成） | 39.01 s |
| release 冷构建 | 216.72 s |
| release 修改 `src/main.rs` | 77.56 s |
| clippy 冷检查（门禁内） | 54.46 s |
| test 冷构建（门禁内） | 56.76 s |

> 修改库内任一模块约 37 s，而仅改 `main.rs` 不到 3 s：`slint::include_modules!()` 在库 crate 中展开，库的任何改动都会重编译 Slint 生成的代码。

## 产物体积

| 产物 | 大小 |
| --- | ---: |
| `target/perf/release/raptim.exe` | 13,394,432 B（12.77 MiB） |
| Slint 生成 `app.rs` | 14,236,329 B · 133,894 行 |

## 无头热路径（`perf_bench`）

每轮 3 次预热 + 15 次计时；共 5 轮，取各轮中位数（p50）的中位数，括号内为 5 轮 p50 的最小–最大值。每条项目带 25,417 B 的 128×128 PNG 图标。

| 指标 | 300 项 p50 | 1,000 项 p50 |
| --- | ---: | ---: |
| `Store::open` + 初始状态 | 1.458 ms（1.372–1.494） | 3.213 ms（2.886–3.465） |
| 元数据刷新 `entries_meta` | 0.268 ms（0.261–0.281） | 0.871 ms（0.866–0.905） |
| 搜索索引冷同步 `sync` | 0.306 ms（0.303–0.327） | 1.033 ms（1.029–1.036） |
| 搜索索引无变更 `sync` | 19.8 µs（18.2–22.3） | 63.2 µs（54.9–67.5） |
| 6 组搜索总耗时 `query` | 92.0 µs（91.7–98.3） | 323.5 µs（318.3–459.8） |
| 单次搜索 `query` | 15.3 µs | 53.9 µs |
| 36 图标视口解码 48 px | 6.126 ms（5.928–6.246） | 5.264 ms（5.081–5.483） |
| 36 图标视口解码 64 px | 8.573 ms（8.444–8.907） | 8.145 ms（8.121–8.325） |
| 列表显示路径与详情投影 | 27.6 µs（27.3–28.0） | 92.6 µs（91.6–96.9） |
| 导出 JSON 往返 + 校验 | 52.81 ms（49.07–53.05） | 174.68 ms（163.51–180.88） |
| 批量写入 `add_entries` | 42.98 ms（37.70–53.75） | — |

> `add_entries` 与 `export_validate` 涉及磁盘写入与大块分配，轮间波动较大（±15% 左右），对比时应关注量级变化。

## 运行期（夹具库实测）

夹具：`perf_bench --export-fixture` 生成的 300 项 / 20 分类库（`raptim.db` 7,823,360 B），以 `--data-dir` 启动 `target/perf/release/raptim.exe`。每组首次启动作为预热丢弃，表中为其后 6 次的中位数（最小–最大）。

| 指标 | 静默启动 `--silent` | 可见启动 |
| --- | ---: | ---: |
| 进程启动 → 首个顶层窗口 | 19.6 ms（18.1–22.9） | 24.3 ms（23.1–26.8） |
| 进程启动 → 主窗口可见 | — | 25.3 ms（24.0–27.5） |
| 进程启动 → 首次输入空闲 | 41.5 ms（38.5–45.2） | 50.0 ms（47.4–53.3） |
| 静置 3 s 后 Private 内存 | 4,570 KiB（4,552–4,696） | 11,668 KiB（11,356–12,084） |
| 静置 3 s 后工作集 | 22,584 KiB | 32,780 KiB |
| 峰值工作集 | 22,584 KiB | 33,020 KiB |
| 句柄 / 线程 | 256 / 14 | 281 / 18 |
| GDI / USER 对象 | 11 / 19 | 16 / 28 |
| 启动至静置累计 CPU | 46.9 ms（15.6–62.5） | 164.1 ms（140.6–203.1） |
| 隐藏态空闲 10 s CPU | 0 ms（6 次均为 0） | — |
| 空闲 10 s 后 Private 内存 | 4,570 KiB（无增长） | — |

指标口径：

- **首个顶层窗口 / 主窗口可见**：从 `Process.Start` 起，轮询 `EnumWindows` 找到该进程的首个顶层窗口 / 首个可见且有面积的窗口。“可见”指窗口已显示，不代表首帧已绘制完成。
- **首次输入空闲**：`Process.WaitForInputIdle` 返回的时刻，即主线程消息循环首次空闲，最接近“启动完成”。可见启动时它包含首帧渲染。
- **CPU 时间**：Windows 进程时间统计粒度约 15.6 ms，单次值只能看量级，应以中位数与范围对比。

## 代码规模（非空行）

| 范围 | 非空行 |
| --- | ---: |
| `src/**/*.rs` | 35,663 |
| `ui/**/*.slint` | 3,920 |
| `src/` 中 `#[test]` 标注数 | 190 |
| `Cargo.lock` 包数 | 562 |

| 最大的 10 个文件 | 非空行 |
| --- | ---: |
| `src/main.rs` | 4,866 |
| `src/storage.rs` | 3,810 |
| `ui/app.slint` | 2,928 |
| `src/platform/windows_impl.rs` | 2,725 |
| `src/icons.rs` | 1,860 |
| `src/model.rs` | 1,450 |
| `src/windowing.rs` | 1,336 |
| `src/session.rs` | 1,231 |
| `src/app_settings.rs` | 1,228 |
| `src/app_session.rs` | 1,155 |

> 行数由 PowerShell `Measure-Object -Line` 统计，不计空行。
