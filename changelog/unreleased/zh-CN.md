# Unreleased

## 变更

- 构建支持 GNU ABI（`x86_64-pc-windows-gnu`）与 Zig 工具链：`build.rs` 在 GNU 目标下用 `zig rc`（缺失时回退 MinGW `windres`）编译带 `RT_MANIFEST` 的资源并随链接嵌入图标与 manifest；`.cargo/config.toml` 的 SQLite 裁剪集改为按目标限定的 `CFLAGS_x86_64_pc_windows_msvc`（cl 语法）与 `CFLAGS_x86_64_pc_windows_gnu`（GCC/Clang 语法），裁剪内容不变，MSVC 构建路径保持原样。

## 性能与维护

- 新增 `scripts/perf-baseline.ps1` 性能基线采集脚本：在独立目标目录中测量冷/增量构建耗时、多轮 `perf_bench` 热路径、产物体积，以及基于夹具库的静默/可见启动耗时、内存、句柄与空闲 CPU，并可输出 JSON 供重构前后对比。
- 新增重构基线记录 `docs/refactor-baseline.md`（及英文版与原始数据 `docs/refactor-baseline.json`）。
- 简化原生菜单保护判定闭包，消除 Rust 1.100 Clippy `needless_bool` 告警（行为不变）。
