# Unreleased

## 性能与维护

- 新增 `scripts/perf-baseline.ps1` 性能基线采集脚本：在独立目标目录中测量冷/增量构建耗时、多轮 `perf_bench` 热路径、产物体积，以及基于夹具库的静默/可见启动耗时、内存、句柄与空闲 CPU，并可输出 JSON 供重构前后对比。
- 新增重构基线记录 `docs/refactor-baseline.md`（及英文版与原始数据 `docs/refactor-baseline.json`）。
