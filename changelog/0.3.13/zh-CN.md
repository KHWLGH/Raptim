# 0.3.13 - 2026-12-31

**简体中文** | [English](en-US.md)

[Windows x64 便携版](https://github.com/KHWLGH/Raptim/releases/download/v0.3.13/Raptim-0.3.13-windows-x64.zip) · [SHA-256 校验清单](https://github.com/KHWLGH/Raptim/releases/download/v0.3.13/SHA256SUMS.txt) · [源码包](https://github.com/KHWLGH/Raptim/releases/download/v0.3.13/Raptim-0.3.13-source.zip)

## 新增

- 在「设置 → 常规 → 外观」中搜索并选用本机安装的界面字体。换到缺少该字体的电脑时，Raptim 会自动使用后备字体（#31）。
- 「文字大小」可在 80%–150% 之间以 5% 为步长调节，与「界面大小」独立。点击百分比即可恢复到 100%。
- 左侧分类名称可选左对齐或居中，支持多行名称和带图标的分类。

[主窗口截图](../../docs/previews/light/main-typography.png) · [外观设置截图](../../docs/previews/light/settings-typography.png) · [版本对比](https://github.com/KHWLGH/Raptim/compare/v0.3.12...v0.3.13)

## 升级与回退

0.3.13 可直接打开 0.3.12 的数据库。升级前请备份。0.3.5 至 0.3.12 可在「设置 → 数据与关于」检查更新并选择「立即更新」。手动升级时，先从托盘退出，再替换 `raptim.exe`。

如需回退，请使用升级前的备份，或先用 0.3.13 在副本上[恢复默认字体、100% 文字大小和左对齐](../../docs/USAGE.md#回退到旧版)。

## 性能与维护

- 首次使用字体选择框时在后台加载字体列表。大字号下，设置和编辑表单会将标签放到控件上方。
- 新增 GitHub Actions 发布流程。手动运行生成测试包，推送稳定版标签时自动核对版本、构建、验证发布包并发布双语说明。
