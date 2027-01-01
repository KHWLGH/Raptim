← 返回 [README](../README.md) · **简体中文** | [English](en/DEVELOPMENT.md)

# 开发与构建

本文档说明 Raptim 的开发环境、编译配置、验证脚本、测试边界与版本/更新日志维护流程。

- [环境要求](#环境要求)
- [构建与运行](#构建与运行)
- [质量检查与验证门禁](#质量检查与验证门禁)
- [界面预览生成工具](#界面预览生成工具)
- [测试与回归边界](#测试与回归边界)
- [提交与协作规范](#提交与协作规范)
- [版本与更新日志流程](#版本与更新日志流程)
- [第三方组件与许可维护](#第三方组件与许可维护)

## 环境要求

| 组件 | 要求 | 说明 |
| --- | --- | --- |
| 操作系统 | Windows 10 / 11 (x64) | 仅支持 Windows 目标平台，Manifest 启用 PerMonitorV2 DPI |
| Rust 工具链 | Rust 1.92+（Edition 2024） | `Cargo.toml` 声明 `rust-version = "1.92"`；工程已于 Rust 1.98.1（MSVC）与 Rust 1.100.1（GNU/Zig）验证 |
| C/C++ 工具链 | GNU ABI：Zig 0.17+（`zig cc` + cargo-zigbuild 参数过滤）；或 MSVC ABI：Visual Studio C++ Build Tools + Windows SDK | `x86_64-pc-windows-gnu` 由 `zig cc` 编译 `libsqlite3-sys` 并链接，`zig rc`（缺失时回退 MinGW `windres`）编译 `raptim.rc`；`x86_64-pc-windows-msvc` 需 MSVC 链接器与 `rc.exe` |
| 依赖锁 | `Cargo.lock`（使用 `--locked`） | 全工作区共 299 个包（Windows x64 第三方依赖 89 个）；`cpui = "0.4.0"` 与 `cpui-render = "0.4.0"` 经根 `Cargo.toml` `[patch.crates-io]` 指向随仓 `vendor/cpui` 与 `vendor/cpui-render`（零 Slint / `image` / `resvg` / `pinyin` / `url` / `idna` / `cpui-icons` / `icu_segmenter*` / `unicode-properties` / `miniz_oxide`） |

## 构建与运行

```powershell
git clone https://github.com/KHWLGH/Raptim.git
cd Raptim

# 运行 release 版本（使用默认 EXE 同级目录数据）
cargo run --release --locked

# 隔离数据目录运行，避免污染日常工作数据
cargo run --release --locked -- --data-dir C:\Temp\RaptimTrial
```

仅编译可发布二进制：

```powershell
cargo build --release --locked
```

产物位于 `target/release/raptim.exe`。发布配置启用 `opt-level = "z"`、`lto = true`、`codegen-units = 1`、`panic = "abort"`、`strip = true` 与 `debug = false`（仅对 `base64` 与 `serde_json` 2 个计算热点依赖启用 `opt-level = 3`），并在 MSVC 发布链接时启用 `/OPT:REF`、`/OPT:ICF` 与 `/DEBUG:NONE`；GNU 目标沿用 rustc 默认的 `--gc-sections` 与 Cargo `strip`。

为避免本地开发期产生庞大的增量缓存与 MSVC `.pdb` 符号文件，`[profile.dev]` 默认设置 `debug = false`、`incremental = false`、`strip = "debuginfo"`（并对全部依赖与构建脚本禁用 `debug`），同时 `.cargo/config.toml` 在 `x86_64-pc-windows-msvc` 目标上默认传入 `-C link-arg=/DEBUG:NONE`（构建脚本、过程宏、测试与示例均实现 0 个 `.pdb` 文件）。如需单次会话开启源码行号调试或增量编译，可通过环境变量按需覆盖：

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = 'line-tables-only'
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = ''
$env:CARGO_INCREMENTAL = '1'
```

日常只验证单一 profile 时可运行 `cargo test --locked` 或 `cargo build --release --locked`。`scripts/verify.ps1 -Prune` 在验证成功后删除所选构建目录下的整个 `debug/`、`tmp/` 和指定的 Release 中间产物，保留 `release/raptim.exe`。清理前检查构建目录是否还存有运行数据。

> **不要把运行目录当成纯缓存。** Raptim 默认在 EXE 旁保存 `raptim.db`。如果 `target/` 中还有数据库、日志或 `dist/` 历史包，不要直接执行 `cargo clean`；`cargo clean --profile release` 也可能连同 `release/` 下的数据一起删除。发版时采用[独立目录冷构建](#独立目录冷构建)。

### 构建配置说明

- **`.cargo/config.toml`（必须保留）**：通过按目标限定的 `[env] CFLAGS_x86_64_pc_windows_msvc`（cl 语法 `/USQLITE_ENABLE_FTS5 ... /DSQLITE_OMIT_LOAD_EXTENSION`）与 `CFLAGS_x86_64_pc_windows_gnu`（同一裁剪集的 GCC/Clang 语法 `-U` / `-D`）裁剪 SQLite 未使用的全文检索、RTree、JSON1 与动态扩展模块，显著减小二进制体积。cc-rs 会合并 `CFLAGS_<target>` 与无后缀 `CFLAGS`，因此两种语法必须分别限定目标，不要改回无后缀 `CFLAGS`；同时通过 `[target.x86_64-pc-windows-msvc]` 传入 `-C link-arg=/DEBUG:NONE` 消除数百 MB 冗余 PDB 文件。删除或修改裁剪集会静默改变出厂产物。
- **根 `build.rs` 与子 crate 构建脚本**：
  - 根 `build.rs`：MSVC 目标自动探测 Windows SDK `rc.exe` 编译 `raptim.rc`（嵌入 `ui/icons/raptim.ico`）并通过链接参数嵌入 `raptim.manifest`；GNU 目标在 `OUT_DIR` 生成追加 `RT_MANIFEST` 条目的 `raptim-gnu.rc`，用 `zig rc`（可用 `ZIG` 环境变量指定路径，缺失时回退 MinGW `windres`）编译后作为链接输入，图标与 manifest 同样嵌入；同时抓取本机 `rustc --version` 写入 `RAPTIM_RUST_VERSION` 供根包及 `perf_bench` 使用。
  - `crates/raptim-cpui/build.rs`：仅写入编译期 `RAPTIM_RUST_VERSION` 供关于页使用（`0.3.9` 起界面徽标直接经 Win32 `FindResourceW` 从 `.rsrc` 读取 64×64 PNG 帧，无 `.rsrc` 的测试与 `ui_preview` 环境回退读取磁盘 `ui/icons/raptim.ico`，不再向 `.rdata` 重复嵌入 `app_logo.png`；`raptim-cpui` 为纯库 crate）。
  - `crates/raptim-icons-vec/build.rs`：纯 `std` 解析 42 项 `ui/icons/system/*.svg`，在编译期生成 `OUT_DIR/system_icons_data.rs` 定点命令流静态表（**6,301 B / 6.15 KiB** `.rodata`，零 `resvg`）。

## 质量检查与验证门禁

仓库提供全程无头（无需前台窗口）的一键验证脚本 `scripts/verify.ps1`（文件保持纯 ASCII，确保兼容 Windows PowerShell 5.1）：

```powershell
# 默认门禁：fmt 检查 + clippy(-D warnings) + debug 单元测试 + release 构建 + exe 体积输出
powershell -File scripts/verify.ps1

# 同一组门禁，clippy 与单元测试也走 release profile
powershell -File scripts/verify.ps1 -Release

# 仅在确认 debug/ 和 tmp/ 不含运行数据后使用
powershell -File scripts/verify.ps1 -Prune
```

> 若系统 PowerShell 执行策略禁止运行未签名本地脚本，请改用 `powershell -ExecutionPolicy Bypass -File scripts/verify.ps1`。

脚本逐行显示 Cargo 输出，任一环节失败时保留原始诊断并中止。MSVC 目标按 SDK 数字版本探测资源编译器，缺少 `rc.exe` 会使构建失败；GNU 目标缺少 `zig` 与 `windres` 时同样失败。门禁按以下顺序执行。

1. `cargo fmt --check`
2. `cargo clippy --workspace --all-targets --locked -- -D warnings`
3. `cargo test --workspace --all-targets --locked`
4. `cargo build --release --locked`（完成后打印 `raptim.exe` 大小与构建时间）

### GitHub Actions CI

仓库在 [.github/workflows/ci.yml](../.github/workflows/ci.yml) 提供面向 Windows x64 的持续集成工作流（在 `windows-2025` runner 上复用 `scripts/verify.ps1`，触发于 `main` 分支 `push` / `pull_request` 及手动 `workflow_dispatch`）：

- **`verify-msvc`**：stable MSVC 工具链运行 `scripts/verify.ps1 -Release`、`raptim.exe --self-check` 与离屏 `ui_preview` 冒烟渲染（输出至 `$env:RUNNER_TEMP\ci-preview`，不污染 Cargo 缓存）。
- **`verify-gnu`**：`stable-x86_64-pc-windows-gnu` 配合 runner 预装 MinGW (`gcc` / `windres`) 运行 `scripts/verify.ps1` 与 `raptim.exe --self-check`（清理 Strawberry Perl 路径并避免误用 `zig rc` 生成 `.res`）。
- **`msrv`**：使用 `Cargo.toml` 声明的 Rust `1.92.0` 执行 `cargo check --workspace --all-targets --locked`。

> CI 不做逐字节 PNG 截图比对，避免 Windows Server 与桌面端字体微差引入假阳性噪音。

### 自动发布

[Release 工作流](../.github/workflows/release.yml) 在 Windows x64 上使用 Rust 1.100.1 GNU、Zig 0.17.1 和 cargo-zigbuild 0.25.1。工具下载后会校验 SHA-256。构建任务使用只读权限，运行 Release 门禁、`raptim.exe --self-check` 和更新器的真实 ZIP 解包测试。

- **试打包**　在 GitHub 的 **Actions → Release → Run workflow** 选择分支，完成后从 **Artifacts** 下载测试包。产物保留 14 天。
- **正式发布**　按[版本与更新日志流程](#版本与更新日志流程)准备并推送提交，再推送指向该提交的 `vX.Y.Z` 标签。工作流核对四个包的版本、锁文件、manifest、双语 README、使用指南、更新日志索引与归档日期，并确认两份未发布草稿都已重置。
- **发布与重试**　只有正式标签的发布任务有写权限。它核对标签对应的提交，在草稿中上传程序 ZIP、源码 ZIP 和 `SHA256SUMS.txt`，检查文件名、长度、SHA-256 和最新版本后，才将带有双语说明的草稿公开为 Latest。发布后用只读任务从 GitHub 下载并校验新版本。上传中断时可选择 **Re-run failed jobs**，复用同一次运行的产物并补传缺失文件。遇到摘要冲突、其他草稿或已移动的标签时，先检查该次运行日志和草稿。

本地复用打包脚本需要 PowerShell 7.4+。从仓库根目录运行，传入已验证的构建目录和空输出目录。源码 ZIP 读取 Git 跟踪的工作区文件，新文件需先纳入版本管理。

```powershell
pwsh -NoProfile -File scripts/package.ps1 -TargetDir target/verify-0.3.14 -OutDir target/dist/0.3.14
```

### 独立目录冷构建

在仓库根目录执行。`-TargetDir` 指定 Cargo 构建目录，`-OutDir` 指定预览输出目录。两种语言分开生成，避免相互覆盖。

```powershell
$build = 'target/verify-0.3.14'
if (Test-Path -LiteralPath $build) { throw '请选择尚不存在的构建目录' }
powershell -NoProfile -File scripts/verify.ps1 -Release -TargetDir $build
if ($LASTEXITCODE) { throw 'Release 验证失败' }
foreach ($lang in 'zh', 'en') {
    powershell -NoProfile -File scripts/preview.ps1 -TargetDir $build -Preset all -Theme both -Lang $lang -OutDir "$build/preview-$lang" -NoGallery
    if ($LASTEXITCODE) { throw "预览失败：$lang" }
}
```

1. 对照 `docs/previews/` 和 `docs/previews/en/` 检查截图。每种语言生成 38 个场景的浅色、深色图和两张总览，共 78 张；仓库只收录 README 引用的子集（共 76 张）。检查文档链接、版本号和 `git diff --check`。
2. 在构建目录之外的 `target/dist/<version>/` 准备发布包。Windows x64 ZIP 根目录只放本次生成的 `$build/release/raptim.exe`、`LICENSE` 和 `THIRD_PARTY_NOTICES.md`。源码 ZIP 使用 `Raptim-<version>/` 前缀，包含本次构建对应的源码、资源、`Cargo.lock`、`.cargo/config.toml` 和双语文档。排除构建目录、运行数据和日志。
3. 重新打开两份 ZIP，比对文件清单和各项内容，尤其是程序哈希。将两份 ZIP 的 SHA-256 写入 `SHA256SUMS.txt` 并复核。确认发布包和需保留的程序已放在 `$build` 之外，检查 `$build` 的绝对路径及内容后，才可用 `cargo clean --locked --target-dir $build` 回收该次构建。验证脚本不会自动打包、提交或发布。

打包完成后，可在冷构建所用的 PowerShell 会话中运行以下命令，用 Raptim 的解包逻辑校验 Windows 发布包。

```powershell
$env:RAPTIM_TEST_ZIP = (Resolve-Path 'target/dist/0.3.14/Raptim-0.3.14-windows-x64.zip').Path
$env:RAPTIM_TEST_EXE = (Resolve-Path "$build/release/raptim.exe").Path
cargo test --target-dir $build --release --locked -p raptim-core --lib -- --ignored --exact zip_read::tests::real_release_zip_smoke_from_env

# 联网验证 GitHub 当前稳定版的下载、校验与解包
cargo test --target-dir $build --release --locked -p raptim-core --lib -- --ignored --exact platform::windows_impl::updater::tests::live_github_latest_release_download_smoke --nocapture
```

**0.3.14 发布构建核对（2027-01-01，GNU/Zig，Rust 1.100.1）**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.14` 通过格式检查、Clippy、测试和发布构建。**470 项测试通过**（`raptim-core` 279 项、`raptim-cpui` 164 项、`ui_preview` 11 项、`raptim-icons-vec` 9 项、`compat_v023` 7 项），0 项失败，默认跳过 2 项。新增覆盖主动收起后静止指针、真实离开重入、两种四角呼出范围和主动呼出的回归测试。
- 本地验证构建的 `raptim.exe` 为 **5,248,000 B（5.00 MiB）**，清单版本 `0.3.14.0`，`--self-check` 输出 `raptim 0.3.14`（退出码 0）；官方打包脚本校验了两份 ZIP（Windows x64 ZIP **2,777,810 B / 2.65 MiB**），单独运行 `zip_read::tests::real_release_zip_smoke_from_env` 确认解包后的程序与构建产物逐字节一致。
- 此次修复只修改窗口状态机，不改变视觉布局。全场景离屏渲染测试通过，沿用现有文档截图；真实 Windows 物理鼠标、混合 DPI 跨屏和 OLE 拖放仍需实机确认。

**0.3.13 发布构建核对（2026-12-31，GNU/Zig，Rust 1.100.1）**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.13` 通过格式检查、Clippy、测试和发布构建。**468 项测试通过**（`raptim-core` 278 项、`raptim-cpui` 163 项、`ui_preview` 11 项、`raptim-icons-vec` 9 项、`compat_v023` 7 项），其中包含 30 项 `ui_flow` 测试。0 项失败，默认跳过 2 项。
- 本地验证构建的 `raptim.exe` 为 **5,248,000 B（5.00 MiB）**，清单版本 `0.3.13.0`。`--self-check` 输出 `raptim 0.3.13` 并以 `0` 退出。`scripts/package.ps1` 逐项校验了程序包和源码包。单独运行 `zip_read::tests::real_release_zip_smoke_from_env`，解包后的程序与构建产物逐字节一致。
- 中英文各生成 78 张离屏预览。两份 README 引用的 76 张图片中，新增 8 张字体、字号和分类对齐示例，更新 4 张总览。跨显示器切换 DPI 和运行中切换本机字体仍需真机验收。

**0.3.12 发布构建核对（2026-12-30，GNU/Zig，Rust 1.100.1）**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.12` 通过格式检查、Clippy、测试和发布构建。**464 项测试通过**（`raptim-core` 277 项、`raptim-cpui` 160 项、`ui_preview` 11 项、`raptim-icons-vec` 9 项、`compat_v023` 7 项），0 项失败，默认跳过 2 项。28 项 `ui_flow` 测试覆盖了切换四角呼出范围、保存设置和丢弃旧侧边悬停事件的流程。
- `raptim.exe` 体积 **5,218,304 B（4.98 MiB）**，清单版本 `0.3.12.0`，`--self-check` 输出 `raptim 0.3.12`（退出码 `0`）。Windows x64 ZIP 体积 **2,668,997 B（2.55 MiB）**，单独运行 `zip_read::tests::real_release_zip_smoke_from_env` 确认解包后的程序与发布构建逐字节一致。
- 离屏生成中英文、浅深色预览图 148 张。两份 README 引用的 68 张图中，更新了 `settings-edge` 和 `settings-summon` 的 8 张图。Windows 10/11 真实鼠标悬停、任务栏防误触及混合 DPI 跨屏仍需实机验收。

**0.3.11 发布构建核对（2026-12-29，GNU/Zig，Rust 1.100.1）**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.11` 通过格式检查、Clippy、测试和发布构建。**463 项测试通过**，含 27 项 `ui_flow`（`raptim-core` 4 项、`raptim-cpui` 23 项），0 项失败，默认跳过 2 项。其中 `raptim-core` 277 项、`raptim-cpui` 159 项、`ui_preview` 11 项、`raptim-icons-vec` 9 项、`compat_v023` 7 项。
- `raptim.exe` 体积 **5,214,720 B（4.97 MiB）**，清单版本 `0.3.11.0`，`--self-check` 输出 `raptim 0.3.11`（退出码 `0`）；Windows x64 发布 ZIP 体积 **2,667,934 B（2.54 MiB）**，`zip_read::tests::real_release_zip_smoke_from_env` 校验解包字节一致。`Cargo.lock` 仅更新 4 个工作区包版本（仍为 **299** 个包，Windows x64 第三方依赖 **89** 个）。
- 离屏生成双语预览图 148 张（36 个场景）。两份 README 共引用 68 张，新增单行标题与分类图标、分类图标选择器截图 8 张，更新双语总览 4 张，其余 56 张与上版逐字节一致；已目视核对双语 `overview-light.png`、浅深色 `main-single-line-icons.png` 及双语浅色 `main-collection-icon-picker.png`，无重叠、裁切或缺失图标。
- Win10 真实拖拽/DPI 缩放与混合 DPI 跨屏（#29）、Win10/11 四角贴边悬停与任务栏防误触（#25）、免确认删除及 8 秒撤销（#28）、真实高 DPI 分类栏与原生自定义图标选择框（#27）及其他[真机回归项目](#测试与回归边界)仍需实机验收。

**0.3.10 发布构建核对（2026-12-27，GNU/Zig，Rust 1.100.1）**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.10 -Jobs 2` 通过格式检查、Clippy、测试和发布构建。**452 项测试通过**，含 27 项 `ui_flow`，0 项失败，默认跳过 2 项。其中 `raptim-core` 269 项、`raptim-cpui` 156 项、`ui_preview` 11 项、`raptim-icons-vec` 9 项、`compat_v023` 7 项。
- 另用 Rust 1.92.0（Windows x64 GNU）运行 `cargo check --workspace --all-targets --locked`，通过最低支持版本检查。独立目录 `target/release-check-0.3.10` 的第二次 Release 构建与发布 EXE 仅 PE 时间戳不同。
- 分别使用随仓锁文件运行 `cargo test --locked --offline`。`cpui` 通过 157 项单元测试和 6 项 `zero_alloc` 测试，`cpui-render` 通过 188 项单元测试和 169 项文档测试。
- 两项默认跳过的测试均已单独通过。本地测试从 0.3.10 的 Windows x64 ZIP（2,649,752 B）解出 `raptim.exe`，与发布程序（5,173,760 B）逐字节一致。清单版本为 `0.3.10.0`，`--self-check` 输出 `raptim 0.3.10`，退出码为 0。实网测试通过 GitHub 下载了当时的稳定版 `v0.3.9`，核对 SHA-256 并按白名单解包。
- 离屏生成双语预览图 140 张。两份 README 共引用 60 张，新增拖放和 Steam 链接截图 8 张，更新 14 张，其余 38 张与上版逐字节一致。
- 在临时目录用 0.3.9 更新器、模拟的 GitHub 发布信息和本地 0.3.10 发布包验证版本识别、校验、解包、自检、在线备份、同卷换包及模拟启动失败后的回滚。成功路径以 `--self-check` 代替界面重启。0.3.10 可读取 0.3.9 的测试库并保存 Steam 链接，0.3.9 可重新打开升级前的备份，详见[回退步骤](USAGE.md#数据备份与导出恢复)。
- 真实桌面拖放、启动 Steam 游戏、图形界面原地更新及其他[真机回归项目](#测试与回归边界)仍需实机验收。

**0.3.9 发布构建核对（2026-12-26，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.9`（含动态 `--remap-path-prefix`）全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **417 项测试全部通过**（`raptim-core` 257〔另 2 项 `#[ignore]`〕、`raptim-cpui` 133、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7；另随仓 `vendor/cpui` **163** 项〔157 项单测 + 6 项 `zero_alloc`〕与 `vendor/cpui-render` **188** 项单测通过），`raptim.exe` 体积 **5,157,888 B（4.92 MiB）**（7z `-mx=9` 为 `1,933,445 B`），`--self-check` 输出 `raptim 0.3.9`（退出码 `0`），`Cargo.lock` 移除 `unicode-properties` 并更新 4 个工作区包版本（共 **299** 个包、Windows x64 第三方依赖 **89** 个）。另在独立目录 `target/perf-0.3.9` 运行 `scripts/perf-baseline.ps1 -BenchRuns 5` 采集 300/1,000 项热路径与 `--silent` 基线（详见 [0.3.9 历史记录](PERFORMANCE.md#历史基线)）。已无头重新生成双语 66+66 张全场景预览并刷新 README 引用的 52 张双语预览截图（其中 32 张更新、20 张与基线逐字节一致；已人工目视核对双语 `overview-light.png`、`overview-dark.png`、`settings-about.png` 及 `main-search-wide.png`、`main-tiles.png`、`main-waterfall.png`、`main-batch.png`、`editor-system-action.png`，应用徽标、定点矢量图标、圆角外框与虚拟化搜索列表均无重叠或裁切）；贴边久置 >2 s 无闪展开、`0.3.9` `-Visible` 探针及[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.8 发布构建核对（2026-12-26，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.8` 全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **407 项测试全部通过**（`raptim-core` 253〔另 2 项 `#[ignore]`〕、`raptim-cpui` 127、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7），`raptim.exe` 体积 **5,238,784 B（5.00 MiB）**，`--self-check` 输出 `raptim 0.3.8`（退出码 `0`），`Cargo.lock` 仅更新 4 个工作区包版本（仍为 **300** 个包）。已无头重新生成双语 66+66 张全场景预览并刷新 README 引用的 52 张双语预览截图（其中 4 张总览图更新、48 张与基线逐字节一致；已人工目视核对双语 `overview-light.png`、`overview-dark.png` 及中英文浅色 `settings-general.png`，拆分后的「外观 / 视图」卡片、分隔线与文字无重叠或异常裁切）；[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.7 发布构建核对（2026-12-25，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.7` 全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **402 项测试全部通过**（`raptim-core` 252〔另 2 项 `#[ignore]`〕、`raptim-cpui` 123、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7；另随仓 `vendor/cpui` **162** 项〔156 项单测 + 6 项 `zero_alloc`〕通过），`raptim.exe` 体积 **5,224,960 B（4.98 MiB）**，`--self-check` 输出 `raptim 0.3.7`（退出码 `0`），`Cargo.lock` 仅更新 4 个工作区包版本（仍为 **300** 个包）。已无头重新生成双语 66+66 张全场景预览并刷新 README 引用的 52 张双语预览截图（其中 28 张更新、24 张与基线逐字节一致；已人工目视核对中英文 `overview-light.png`、`settings-summon.png`、`settings-edge.png` 与深色 `settings-edge.png`，无裁切或重叠）；[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.6 发布构建核对（2026-12-24，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release` 全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **364 项测试全部通过**（`raptim-core` 239〔另 2 项 `#[ignore]`〕、`raptim-cpui` 98、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7），`raptim.exe` 体积 **5,194,752 B（4.95 MiB）**，`Cargo.lock` 仅更新 4 个工作区包版本（仍为 **300** 个包）。已无头重新生成双语 66+66 张全场景预览并刷新 README 引用的 52 张双语预览截图（其中 4 张总览图随设置页新增开关更新，其余 48 张与基线逐字节一致；已人工目视核对中英文 `overview-light.png` 中设置页新增开关的排版与分隔线无裁切或重叠）；[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.5 发布构建核对（2026-12-23，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release`（以及先期隔离冷构建 `-TargetDir target/verify-0.3.5`，更新内嵌 `THIRD_PARTY_NOTICES.md` 后复验重编）全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **361 项测试全部通过**（`raptim-core` 238〔另 2 项 `#[ignore]`〕、`raptim-cpui` 96、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7；另随仓 `vendor/cpui` **162** 项〔156 项单测 + 6 项 `zero_alloc`〕通过），`raptim.exe` 体积 **5,193,728 B（4.95 MiB）**，`Cargo.lock` 未新增或修改依赖（仍为 **300** 个包）。已无头重新生成双语 66+66 张全场景预览并刷新 README 引用的 52 张双语预览截图（覆盖统一 Fluent 导航外壳、工作区卡片与外置滚动条）；另已完成针对真实 GitHub Release `v0.3.4` 的下载/SHA-256/解包实网冒烟测试及本地 `--self-check` 与交接清理冒烟测试。完整 GUI 原地更新换包闭环与[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.4 发布构建核对（2026-12-22，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.4` 全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **342 项测试全部通过**（`raptim-core` 222、`raptim-cpui` 93、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7；另随仓 `vendor/cpui` **162** 项〔156 项单测 + 6 项 `zero_alloc`〕通过），`raptim.exe` 体积 **5,047,808 B（4.81 MiB）**，`Cargo.lock` 仅更新 4 个工作区包版本（仍为 **300** 个包）。已无头重新生成双语 66+66 张全场景预览并刷新 README 引用的 52 张双语预览截图（含新版 `editor-keystroke`、`main-import` 与对齐 `472 × 492` 的编辑窗截图及双语总览）；[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.3 发布构建核对（2026-12-22，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.3` 全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **319 项测试全部通过**（`raptim-core` 205、`raptim-cpui` 87、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7），`raptim.exe` 体积 **4,983,808 B（4.75 MiB）**，`Cargo.lock` 仅更新 4 个工作区包版本（仍为 **300** 个包）。已无头重新生成双语 66+66 张全场景预览并刷新 README 引用的 52 张双语预览截图（新增 `main-import` 与 `settings-edge`）；[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.2 发布构建核对（2026-12-21，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.2` 全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **310 项测试全部通过**（`raptim-core` 197、`raptim-cpui` 86、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7），`raptim.exe` 体积 **4,933,632 B（4.71 MiB）**，`Cargo.lock` 仅更新 4 个工作区包版本（仍为 **300** 个包）。本次为交互与稳定性修复，README 引用的 44 张双语预览截图无视觉变化故未重新刷新；[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.1 发布构建核对（2026-12-21，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.1` 全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **305 项测试全部通过**（`raptim-core` 196、`raptim-cpui` 82、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7），`raptim.exe` 体积 **4,933,120 B（4.70 MiB）**，`Cargo.lock` 仅更新 4 个工作区包版本（仍为 **300** 个包）。已无头重新生成双语 64+64 张全场景预览并刷新 README 引用的 44 张双语预览截图（含新增 `main-tiles` 与 `main-search-wide`）；[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.3.0 发布构建核对（2026-12-21，`Apache-2.0`，GNU/Zig）**：`x86_64-pc-windows-gnu`（Zig CC，Rust 1.100.1）下 `scripts/verify.ps1 -Release` 全套无头门禁通过——`rustfmt`、`clippy --workspace --release --all-targets --locked -- -D warnings`（0 告警）、`test --workspace --release --all-targets --locked` 共 **301 项测试全部通过**（`raptim-core` 195、`raptim-cpui` 79、`examples/ui_preview` 11、`raptim-icons-vec` 9、`tests/compat_v023` 7；另随仓 `vendor/cpui` **157** 项〔151 项单测 + 6 项 `zero_alloc`〕与 `vendor/cpui-render` **184** 项单测〔+ 169 项文档测试〕通过），`raptim.exe` 体积 **4,923,392 B（4.70 MiB）**，`Cargo.lock` 共 **300** 个包（Windows x64 第三方依赖 90 个）。迁移期的 300 项运行记录与 7z 压缩样本见 [CPUI 历史基线](PERFORMANCE.md#历史基线)；个人真实大库长期驻留及[真机回归项目](#测试与回归边界)尚需人工实机验收。

**0.2.3 发布构建核对（2026-12-16，历史 Slint/MSVC 正式版）**：Rust 1.98.1、Windows x64 MSVC。格式检查、Clippy（`-D warnings`）、Release 单元测试与 Release 构建全部通过，共 199 项测试通过（库 184、主程序 6、预览工具 9），`raptim.exe` 体积 `13,393,920 B`（`12.77 MiB`）。已重新无头生成双语 60+60 张全场景预览并刷新 README 引用的 36 张双语预览截图（其中编辑弹窗、批量选择栏与双语总览共 20 张随界面布局修复更新，其余 16 张与基线逐字节一致）。本次仅做无头验证，未执行[真机回归项目](#测试与回归边界)。

### 定向单元测试与本地调试

日常仅改动单个工作区 crate 或业务模块时，可先运行定向测试加速反馈，交付前再运行 `scripts/verify.ps1`：

```powershell
# 日常交互回归。verify.ps1 和 CI 已包含这组测试
cargo test --workspace --locked --lib ui_flow

# 仅运行核心库或指定模块测试
cargo test -p raptim-core --locked
cargo test -p raptim-core --locked storage::
cargo test -p raptim-core --locked menus::
cargo test -p raptim-core --locked i18n::

# 仅运行 CPUI 前端、矢量图标或 v0.2.3 磁盘兼容套件测试
cargo test -p raptim-cpui --locked
cargo test -p raptim-icons-vec --locked
cargo test --test compat_v023 --locked

# 运行可复现的无头核心热路径性能基准（300 / 1,000 项）
cargo run --release --locked --example perf_bench
```

### 性能基线采集

在同一台机器上运行 `scripts/perf-baseline.ps1` 复测改动前后的性能。脚本直接用 Cargo 构建 Release 探针。发布体积以 `scripts/verify.ps1 -Release` 开启路径映射后打包的文件为准。

```powershell
# 复测 0.3.10 基线，5 轮核心操作与 6 次静默启动。原始采集使用 CARGO_BUILD_JOBS=2
powershell -NoProfile -File scripts/perf-baseline.ps1 -TargetDir target/perf-0.3.10 -BenchRuns 5 -StartupRuns 6 -SettleSeconds 3 -IdleSeconds 10 -OutFile target/perf-0.3.10.json

# 可选完整采集，清空 target/perf 后加测冷构建、增量构建和可见启动
powershell -File scripts/perf-baseline.ps1 -Clean -BuildTimes -Visible -BenchRuns 5 -OutFile target/perf-full.json
```

- 运行期探针用 `perf_bench --export-fixture` 生成 300 项夹具库，并以 `--data-dir` 启动 `raptim.exe`，**不读写真实数据**；每组首次启动作为预热丢弃，结束时向本进程 `Raptim.TrayHost` 窗口发送 `WM_CLOSE` 移除托盘图标后终止进程。
- `-Visible` 会让启动器窗口短暂弹出并获取焦点（默认 7 次，每次约 4 秒），采集期间请勿操作键鼠。
- `-OutFile` 保存环境、指标汇总与逐次启动样本。复测时对齐构建参数、夹具、启动模式和采样次数。参见[当前 CPUI 基线](PERFORMANCE.md#无头基线)与 [0.2.3 Slint 归档](refactor-baseline.md)。

### Windows 实时防护拦截处理

若构建或运行 `scripts/verify.ps1` 期间遇到 `os error 32` / `Access is denied`（常见于杀毒软件实时扫描 `build-script-build.exe`），脚本会自动捕获并给出提示。可通过以下任一方式处理：

- 将仓库 `target` 目录、`~/.cargo` 与 `~/.rustup` 加入安全软件排除列表；或
- 使用独立目标目录与单并发参数重试：

```powershell
powershell -File scripts/verify.ps1 -TargetDir C:\Temp\raptim-target -Jobs 1
```

## 界面预览生成工具

仓库提供完全离屏、不创建真实系统窗口也不抢占前台焦点的界面预览生成器（`examples/ui_preview/`，经 `raptim_cpui::offscreen::render_rgb` 调用 `cpui::Offscreen` 软件渲染器直接渲染到内存像素缓冲，再由 Windows WIC 编码 PNG）：

```powershell
# 生成默认精选场景（浅色 + 深色，2x DPI，带 Windows 11 圆角与阴影）及本地图库
powershell -File scripts/preview.ps1

# 生成全部 38 个场景的浅色和深色截图，包括自定义字体和居中分类名称。加 -Lang en 可渲染英文界面
powershell -File scripts/preview.ps1 -Preset all -Theme both
powershell -File scripts/preview.ps1 -Preset all -Lang en -Theme both

# 使用展示卡片底色导出，或只渲染指定场景
powershell -File scripts/preview.ps1 -Frame card -Scenes "main-typography,settings-typography"

# 基于已有数据目录或旧版导出 JSON 渲染真实项目列表（不新建空库）
powershell -File scripts/preview.ps1 -DataDir C:\Temp\RaptimTrial
powershell -File scripts/preview.ps1 -ImportJson C:\Temp\raptim-export.json
```

也可直接通过 Cargo 运行并查看全部 CLI 参数与场景列表：

```powershell
cargo run --release --locked --example ui_preview -- --list --lang zh
cargo run --release --locked --example ui_preview -- --help
```

- 默认输出目录为 `target/ui-previews`（不污染工作区 Git 状态），包含 `light/<scene>.png`、`dark/<scene>.png`、`overview-light.png` / `overview-dark.png`、`manifest.json` 与自包含图库页面 `index.html`（支持浅/深色切换、分组筛选、大图灯箱预览与路径/Markdown 一键复制）。
- `scripts/preview.ps1` 保持纯 ASCII 编码并默认不自动打开浏览器，仅在显式传入 `-Open` 时打开 `index.html`。

## 测试与回归边界

当前自动化测试聚焦于**核心纯逻辑与关键数据不变量**，不在 CI/常规提交中维护脆弱的界面坐标、像素色值或静态文案断言；`raptim-core`、`raptim-cpui` 的大型测试模块已外置为同级 `tests.rs` / `cache_tests.rs` / `scheduling_tests.rs` 文件，`raptim-cpui` 通过仅测试期编译的统一无头 harness（`crates/raptim-cpui/src/test_harness.rs`，支持 `cpui::Offscreen`、AccessKit 语义查询/动作、布局几何不变量校验以及 `on_update` 跨窗口闭环驱动）复用测试脚手架：

- **自动化单元测试覆盖范围**：
  - 快捷方式拖入覆盖临时 Steam `.url`、指向它的 `.lnk`、本地图标、跨格式查重、分类落点，以及编辑器中延迟到达的读取结果与手动修改。虚拟快捷方式通过内存描述符和内容流验证。
  - `ui_flow` 通过 CPUI 离屏输入、应用事件队列和内存 SQLite 检查搜索选中、结果快捷操作、输入法确认、最近使用、快捷键录制、分类切换与折叠、链接去重和只读分类。按键只送到测试视图，复制和定位操作检查命令队列，启动请求记录项目 ID 和实际目标，再于下一轮返回完成事件。
  - `ui_flow` 向空白名称框注入粘贴事件，并通过 AccessKit 向目标框写入 Steam 链接，检查自动命名、保存回填和从搜索启动的目标。内存 `IDataObject` 覆盖三种 Unicode 拖入格式。核心层还验证 `.url` 文件往返、协议关联错误、Rolan / Maye 导入、v2 恢复和跨分类去重。Windows 向外部客户端实际分发链接的结果需在安装对应应用的桌面验收。
  - 测试用内存 `IDataObject` 驱动原生 OLE 文件拖入，另用离屏布局返回的项目和分类边界模拟松手位置。覆盖拖入露边延迟与取消、程序间快速移位、中文及带空格的路径、目录尾部反斜杠、原启动参数和添加分支。
  - `ui_flow` 模拟屏幕、任务栏、全屏和游戏勿扰信号，检查贴边位置、收纳恢复、延迟到达的呼出请求及启动中途进入保护。另用两个始终隐藏的 `WS_EX_NOACTIVATE` 窗口验证 Win32 置顶切换、主子窗口层级、`WS_EX_TOOLWINDOW` 和前台状态。
  - `model` / `paths` / `storage`：目标校验、网址补全与非法字符拦截、界面缩放档位步进与 `ui_scale_percent` 校验、相对路径往返、`dup_key` 统一查重、已含撞车库兼容打开、权威 `linked_folders` 过滤与升格分组清理、`FolderSyncReport::updated` 元数据同步、超过 32 MiB 的 SQLite 在线备份、事务恢复与旧 JSON 兼容（含 `hot_corner_enabled` 折叠）及设置校验。
  - `search` / `importing`：排除文件路径、全拼/首字母/驼峰/多词匹配与增量更新；拖拽文件分类及 `BrowserUrl` 保留含点号/`#` 前缀标题。
  - `docking` / `windowing` / `policy` / `session`：停靠过伸几何、阻尼动画与失焦淡出曲线、物理更新矩形转换与界面缩放尺寸限幅/居中计算、保护决策优先级、轮询间隔与 `NoticeQueue` 合并规则。
  - `menus` / `i18n`：五类双语菜单树命令号唯一性及与 `region()` 双向路由一致性；BCP-47 语言标签解析与无全局状态副作用的语言解析测试。
  - `raptim-icons-vec` / `raptim-cpui` / `tests/compat_v023` / `examples/ui_preview`：42 项系统功能矢量路径构建与 `cpui-render` 光栅化检验、CPUI 壳层缩放与 4 项 Windows 补丁参数校验、视图逻辑与离屏渲染冒烟、v0.2.3 SQLite v2 / 旧 JSON v2 / 严格 `deny_unknown_fields` / OS 路径回归契约，以及无头预览 CLI、WIC 编码与画框合成。
  - `gestures` / `diagnostics` / `platform` / `zip_read`：180 ms/12 DIP 拖拽防误触、IME 组合保护、最长前缀优先日志脱敏与按行半段截断、WIC 编解码与预乘 Alpha 重采样、纯 Rust ZIP/DEFLATE/CRC-32 解包与白名单校验、SHA-256 与原地更新按次暂存隔离/回滚/精确进程名清理、软件发现/图标提取、`IDropTarget` 效果协商与 `text/x-moz-url` 解析、Fluent 菜单 `MFT_SEPARATOR` 标记、保护判定与 `SPI_SETWORKAREA` → `DisplayChanged` 路由、`.lnk` `%VAR%` 工作目录展开与 `.url` 快捷方式导出、网页图标标签解析与状态校验、`ShellExecuteExW` 前网址净化、`save_window` 相位守卫、120 ms 保护评估尾部节流与关联同步代际校验。
- **需人工真机验收的边界**：
  - 混合贴边隐藏与 Raw Input 悬停呼出：验证常态收起/展开无圆角跳变与提示条闪跳、未固定贴边态点击 `×` 或 `Alt+F4` 收回停靠边缘、四角停靠时「仅角落」只在对应角尖展开、「角落及相邻侧边」也可在原面板高度中点贴边展开，任务栏邻近底角（`14 OS-DIP` 延伸至 `rcMonitor`）悬停展开且不误收起、`NonRudeHWND`/无边框最大化不再误触发全屏拦截，以及远程桌面（RDP）下 `32 ms` `SetTimer` 回退与 `--silent` 兜底提示条表现。
  - 双击桌面空白处与双击任务栏空白处呼出/隐藏：验证桌面图标、任务栏按钮与系统托盘双击均不受拦截影响，且严格保护态与热键录制期间鼠标钩子及后台 UIA 线程状态正常。
  - 「保持贴边/四角收纳位置」开关：配合「屏幕居中 / 跟随光标」呼出并常规隐藏后应经保护策略门控回到原收纳边或角；贴边态执行「快捷键」等需释焦项目应先真正隐藏交还前台焦点、完成后无焦点恢复收纳条；手动拖离边缘、重停靠或关闭开关应更新/清除停靠锚点。
  - 网格框选多选、整批拖拽与独立视图：卡片缝隙/空白处左键框选（`Ctrl` 叠加、`Esc` 取消、`Delete` 批量确认、瀑布流吸顶标题不穿透）、跨分组/跨分类整批原子移动（`Ctrl` 复制及重名冲突回滚）、非网格空白区左键拖窗与窗口缩放边互不冲突，以及各分类独立视图记忆与「重置各分类独立视图」。
  - 直连原地更新 GUI 端到端闭环（需高于当前版本且支持 `--self-check` 的测试 Release）：点击「立即更新」验证进度条、取消/重试、退出同卷换包、重启提示及 Windows Defender / SmartScreen 对落盘新 EXE 的拦截或延迟表现，并人工复核 `0.3.5` 新 Fluent 导航外壳、滑移动效（含关闭系统动画即时切换）与外置自动隐藏滚动条观感。
  - 真实桌面的冷启动首帧与个人项目库长期驻留的资源占用。`--silent` 夹具探针测量输入空闲、内存和进程计数器，`-Visible` 另测窗口首次可见时间。
  - 在编辑窗和设置页实测长按 `Alt+Space`、`Ctrl+Alt+*`、系统菜单抑制和全局热键注册。通过「选择按键」面板与修饰键开关组合单独的 `Win` 和 `Win+D`，检查配置时系统动作是否被误触发。贴边启动快捷键、截图或剪贴板历史时，核对前台应用实际收到的按键、焦点交还、收纳条恢复和 UAC/UIPI 拦截。
  - 置顶状态下的原生文件/文件夹选择框：开启「始终置顶」或图钉固定后，从设置/编辑/主界面打开备份、恢复、浏览等原生选择器，验证对话框稳定位于 Raptim 窗口前方且关闭后正确恢复置顶层级。
  - 真实浏览器（Edge / Chrome / Firefox 等）OLE 拖入交互、仅允许 `DROPEFFECT_LINK` 的拖源以及含点号/`#` 标题的 `text/x-moz-url` 标签页拖入。
  - 多显示器共享边贴边 `HRGN` 裁切、收起态混合 DPI 显示器热插拔、任务栏自动隐藏/改高/移边后的工作区重对齐，以及隐藏到托盘/进入保护/退出重启后的停靠态持久化。
  - Windows Narrator（讲述人）、系统高对比度主题、Fluent 右键菜单方向键跨越分隔线导航及设置页 Apache-2.0 许可正文横向滚动。
  - 各类全屏游戏（如 `osu!lazer`、独占全屏与无边框全屏）下游戏勿扰保护的实机触发与解除恢复（含隐藏到托盘后 120 ms 内快速 Alt+Tab 或启动器切入游戏的严格保护与 `WH_MOUSE_LL` 卸载）。

## 提交与协作规范

- **提交前缀**：沿用 `feat:`、`fix:`、`docs:`、`perf:`、`refactor:`、`test:`、`chore:` 简洁前缀描述改动意图。
- **交付前自检**：
  - 核对 `git diff` 与 `git status`，确保未误提交测试数据或 `target/` 之外的临时产物（`.gitignore` 仅忽略 `/target`）。
  - 行为、设置项、快捷键、存储结构或验证方式发生变化时，同步更新 `docs/` 与 `docs/en/` 对应文档、`README.md` / `README.en.md` 以及 `changelog/unreleased/{zh-CN,en-US}.md`。
  - 遵循「先改原因或边界再交付」，交付报告中明确区分已运行的自动化检查与尚未真机实测的路径。

## 版本与更新日志流程

仓库遵循「单索引 + 分版本正文」的更新日志组织方式：

- **日常开发**：同时更新 [changelog/unreleased/zh-CN.md](../changelog/unreleased/zh-CN.md) 与 [changelog/unreleased/en-US.md](../changelog/unreleased/en-US.md)，按 `新增` / `Added`、`变更` / `Changed`、`修复` / `Fixed`、`性能与维护` / `Performance & Maintenance` 记录用户可感知的变更及重大技术边界调整；正文中的仓库内链接以文件所在目录为基准（例如 `../../docs/USAGE.md`）。
- **准备正式版本**：
  1. 整理校对 `changelog/unreleased/{zh-CN,en-US}.md`，将其分别归档至 `changelog/<version>/{zh-CN,en-US}.md`（首行标题使用 `# <version> - YYYY-MM-DD`）。
  2. 在根目录 [CHANGELOG.md](../CHANGELOG.md) 的 `<!-- releases:start -->` 下方插入新版本入口并链接到双语归档文件，同时保留 `[Unreleased]` 入口并将 `changelog/unreleased/{zh-CN,en-US}.md` 重置为 `# Unreleased`。
  3. 同步更新根 [Cargo.toml](../Cargo.toml) 和 `crates/` 下三个工作区包的 `version`、[Cargo.lock](../Cargo.lock) 中的包版本、[raptim.manifest](../raptim.manifest) 的 `assemblyIdentity version`、双语使用指南（[中文](USAGE.md) / [英文](en/USAGE.md)）顶部版本标注与双语 README 的下载文件名和更新日志链接。「设置 → 数据与关于」与环境信息复制自动读取 `CARGO_PKG_VERSION`。
  4. 运行 `powershell -File scripts/verify.ps1 -Release` 验证全套门禁通过并复核相关文档链接后，再提交发布或打 Tag。

> 普通功能开发与文档整理不自动升版或归档日志，仅在明确准备发版时执行上述归档步骤。

## 第三方组件与许可维护

- 本项目自有代码与整体分发自 **0.3.0** 起采用 **Apache License 2.0（`Apache-2.0`）**（`v0.2.3` 及更早历史版本仍为 `GPL-3.0-only`），根目录 [LICENSE](../LICENSE) 保留完整 Apache-2.0 原文。随仓 vendored 的 **CPUI 0.4.0**（`vendor/cpui/` 与 `vendor/cpui-render/`，即 `cpui` / `cpui-render`）同样采用 `Apache-2.0`，必须保留两者各自的 `LICENSE` 与 `NOTICE` 归属声明并在「设置 → 数据与关于」展示 Rust 与 CPUI 技术归属。
- 新增或升级 Cargo 依赖时，需使用 `cargo metadata --locked --offline --filter-platform x86_64-pc-windows-gnu`（及 `x86_64-pc-windows-msvc`）核对传递依赖许可证与 `Apache-2.0` 的兼容性，并同步更新 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。
- 公开分发编译好的二进制产物时，应按 Apache-2.0 第 4(a) 与 4(d) 条随附 [LICENSE](../LICENSE) 与 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)（含 CPUI/Winc `NOTICE`）；分发源码时应保留锁定 `Cargo.lock`、`vendor/cpui/` 与 `vendor/cpui-render/`。

