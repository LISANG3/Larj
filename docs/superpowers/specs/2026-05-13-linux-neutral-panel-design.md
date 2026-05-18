# Linux 通用面板改进设计

## 背景

当前 Rust 版 Larj 可以在 Linux 上启动，但 UI 仍是早期原型：

- 不搜索时也同时展示文件结果区和应用区，没有参考原 Python 版的空闲态。
- 界面文案仍有英文。
- 在结果或应用列表中可能出现 egui 重复 widget ID 警告，例如 `first use of widget ID ... second...`。
- Hyprland 下希望窗口像启动器一样在鼠标附近浮动，但 Rust 版不能强依赖 Hyprland，否则会降低普通 Linux 桌面的可用性。

## 目标

将 Larj-rust 改成 Linux 通用优先的面板体验：

- 默认界面使用中文。
- 不搜索时显示空闲态：顶部搜索框、设置按钮、中间应用网格、底部快捷键/状态提示。
- 搜索时切换到搜索结果页；清空输入后回到应用网格。
- 修复 egui 重复 widget ID 警告。
- 窗口定位做分层适配：通用 Linux 可用，X11/Hyprland 能力存在时再增强。

## 非目标

- 不在本次实现完整设置页。
- 不在本次实现全局热键。
- 不强依赖 `hyprctl`。
- 不为所有 Wayland compositor 实现强制鼠标跟随，因为通用 Wayland 协议不允许应用随意读取全局鼠标位置或移动顶层窗口。

## UI 设计

### 空闲态

空闲态参考 Python 版 `MainPanel`：

- 顶部为搜索输入框，placeholder 为 `搜索文件或输入命令...`。
- 右侧保留设置按钮，第一版可显示为禁用/占位状态。
- 中间显示应用网格，按 4 列排列。
- 应用项使用图标块 + 名称；没有图标时用名称首字母生成彩色方块。
- 底部显示 `Esc 隐藏 · ↓/↑ 选择 · Enter 打开` 和当前状态。

### 搜索态

- 输入框有内容并按 Enter 或点击搜索后执行文件搜索。
- 搜索态显示文件结果列表。
- 清空输入后立即返回空闲态。
- 搜索失败时保持搜索态并显示中文错误。

### 视觉风格

第一版采用接近 Python 版的浅色现代面板：

- 背景：`#f8fafc`。
- 主文本：`#0f172a`。
- 次级文本：`#64748b`。
- 强调色：靛蓝 `#6366f1`。
- 控件圆角控制在 8-10px。
- 避免复杂装饰和大面积渐变。

## Linux 窗口适配

窗口定位分为三层：

1. 通用 Linux 基线：
   - 不依赖 compositor 私有工具。
   - 默认居中或交给窗口管理器决定。
   - 所有桌面环境都可以打开和使用。

2. X11 增强：
   - 如果后续检测到 X11 环境，可以尝试通过跨平台窗口 API 或 X11 工具获取鼠标位置并移动窗口。
   - 如果失败，静默降级到通用模式。

3. Hyprland 可选增强：
   - 仅在 `compositor_integration = "auto"` 或 `"hyprland"` 且 `hyprctl` 可用时启用。
   - 通过 `hyprctl cursorpos -j` 和 `hyprctl monitors -j` 计算鼠标所在显示器和窗口位置。
   - 通过 Hyprland dispatch 将窗口设为 floating 并移动到鼠标附近。
   - 如果任一步失败，记录日志并继续使用通用模式。

配置建议：

```toml
[window]
width = 600
height = 400
placement = "auto" # auto | center | mouse
compositor_integration = "auto" # auto | none | hyprland
```

## 重复 Widget ID 修复

根因判断：

- egui 默认用 widget 可见文本和所在 UI 层级生成 ID。
- 多个文件结果、同名应用或相同按钮文本可能生成重复 ID。

修复方式：

- 文件结果按钮使用唯一 ID 作用域：`file-result-{index}-{path}`。
- 应用按钮使用唯一 ID 作用域：`app-{index}-{exec}`。
- 设置按钮、搜索按钮等固定控件使用显式稳定 ID。

## 测试策略

新增或调整测试覆盖：

- 默认配置包含 `placement` 和 `compositor_integration`。
- 空闲态状态机：空输入显示应用页，提交搜索后显示结果页，清空后回应用页。
- Widget ID 生成函数对重复名称生成不同 ID。
- Hyprland 解析函数可解析 `cursorpos` 和 `monitors` JSON 样例。
- 无 `hyprctl` 或解析失败时返回降级结果而不是 panic。

## 验收标准

- `cargo fmt -- --check` 通过。
- `cargo test` 通过。
- UI 文案为中文。
- 不搜索时默认显示应用网格。
- 搜索后显示文件结果，清空输入返回应用网格。
- 不再出现重复 widget ID 警告。
- 在非 Hyprland 环境不调用或不强依赖 `hyprctl`。
- Hyprland 可用时可以作为可选增强定位窗口，失败时不影响程序启动。
