**简体中文** | [English](en-US.md)

# 0.3.8 - 2026-12-26

## 变更

- **设置「常规」页拆分「外观」与「视图」版块**：将原「外观」卡片中的项目视图选项独立拆分为「视图」卡片（包含默认视图模式、默认图标大小、显示图标名称、瀑布流显示及各分类独立视图说明与重置按钮），「外观」卡片聚焦外观主题、界面语言、界面大小与隐藏内容区边框（一体背景）；顶部页签仍保持 4 项且不改变设置项语义或存储格式。
- **混合重构贴边隐藏与悬停呼出架构**：保留 `0.3.7` 已验证无圆角跳变的单窗口常驻滑动管线（`DOCK_OVERHANG_DIP = 10.0`、`move_clipped`、`finish_edge_motion`、`set_collapsed_appearance`、`MainView` 内置条带过渡与 `shell.rs` 停靠 DPI 过滤），常态停靠收起与展开不再执行 `SW_HIDE` / `SW_SHOWNOACTIVATE`，避免 DWM 重建圆角表面、CPUI DIB 反复重建及提示条跨窗切换闪跳；同时新增惰性原生 `EdgeWatcher`（`edge-dock-watcher`，`128 KiB` 栈），默认使用 Win32 Raw Input（`RIDEV_INPUTSINK` + `12 ms` 节流 + `16 ms` 尾部补采样 + `try_cursor()`），鼠标静止时 0 Hz 唤醒且不依赖 `WH_MOUSE_LL`，在远程桌面（`SM_REMOTESESSION`）或注册失败时自动回退至同线程 `32 ms` `SetTimer`；独立纯 GDI 穿透提示条 `Raptim.EdgeStrip` 仅在 `--silent` 懒建窗或保护隐藏期间兜底显示，冷唤醒首帧动画延后至 `PostShowSync` 启动。
- **统一贴边态热区与收起语义**：保留面板所在跨度的悬停热区（侧边最小厚度提升至 `6 OS-DIP`），并沿停靠边方向延伸至物理显示器边界 `rcMonitor`，消除底角及邻近任务栏区域的感应死区；未固定且已贴边时点击窗口关闭按钮 `×` 或按 `Alt+F4` 改为收回到停靠边缘并保持边缘感应就绪（浮动或固定状态仍隐藏至托盘）。

## 修复

- **修复贴边滑帧闪烁、任务栏底角误收起与动画/缩放异常**：`set_opacity` 清除透明重绘去掉 `RDW_ERASE | RDW_FRAME` 以消除闪跳；悬停在底角任务栏延伸热区期间防止展开面板被立刻误收起；`FrameClock` 启动失败时自动回退至 `8 ms` 调度器避免动画卡死；`WM_CANCELMODE` 与隐藏时强制复位 `sizing` 标志。
- **修复全屏 / 游戏勿扰静默误杀贴边呼出**：`protection.rs` 跳过标记为 `NonRudeHWND` 与 `DWMWA_CLOAKED` 的桌面、壁纸与虚拟桌面窗口，并修复 `screen == work`（自动隐藏任务栏或无任务栏副屏）下无边框应用最大化（`IsZoomed`）被误判为非最大化的问题；`policy::decide` 新增 `windowed_foreground` 门控，防止系统残留的 `QUNS_RUNNING_D3D_FULL_SCREEN` 在前台明显是桌面/壳窗或普通窗口化应用时静默封禁贴边呼出；托盘提示文本同步显示全屏/游戏勿扰状态，并在诊断日志记录 `edge-hover-blocked` 原因。
