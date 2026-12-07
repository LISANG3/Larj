# Larj Rust

Larj Rust 是一个 Rust + egui 编写的桌面快捷面板，目标是在 Linux 和 Windows 上共用同一套核心实现。它可以作为应用启动器、文件搜索入口和剪贴板历史面板使用；在 Hyprland 下可以通过脚本按鼠标位置弹出。

## 功能

- 应用面板：按配置显示常用应用，支持从系统 `.desktop` 条目添加应用。
- 添加应用：面板分“从已安装添加 / 手动填写”两个标签页；“从已安装添加”提供专用搜索框（打开即聚焦、回车直接添加第一个匹配）和带真实图标的列表，每行“添加”按钮一键入库，可连续添加多个；点击列表行则预填表单进入“手动填写”微调。设置、添加应用等子页面会自动加宽窗口，返回启动器时恢复。
- 文件搜索：Linux 优先使用 `plocate`，失败时降级到 `fd`/`fdfind`，最后使用 `find`；Windows 使用 Everything EFU 导出和本地 SQLite FTS5 索引。
- 实时搜索：在搜索框输入即自动搜索（220ms 防抖），同时匹配面板应用名称，结果分“应用/文件”两组展示；`↑↓` 选择、`Enter` 打开、`Esc` 清空。实时搜索仅在检测到 `plocate` 时启用（索引查询毫秒级返回）；未检测到 plocate 时按 `Enter` 手动搜索，避免全盘遍历型后端拖垮 CPU。
- 搜索结果操作：右键结果可选择“打开 / 打开所在文件夹 / 复制路径”；点击启动应用或打开文件后面板自动收起。
- 剪贴板历史：Linux 读取 `cliphist` 历史，支持文本和截图图片预览，支持关键字筛选；右键条目可“粘贴并关闭 / 仅复制 / 删除该条”，数字键 `1-9` 快速粘贴对应条目；Windows 端首版暂不启用剪贴板历史。
- 自动粘贴：Linux 选中剪贴板项后，用 `wl-copy` 恢复内容，并可通过 `wtype` 自动发送 `Ctrl+V`。
- 状态反馈：面板底部常驻状态栏，显示操作结果（启动失败、结果数量等）与当前页面的快捷键提示。
- 插件系统：支持清单驱动（`plugin.toml`）+ 进程外 JSON 协议的自定义插件，可用任意语言（Python / Shell / PowerShell / Node / Rust / 可执行文件）编写；支持关键词搜索扩展、声明式交互页面、一键动作与独立窗口，可在“偏好设置 → 插件管理”中开关、固定到主页、配置参数、导入目录或使用内置“新建脚本插件向导”一键生成插件。
- 布局配置：不直接设置窗口宽高，而是通过启动器列数、行数计算面板尺寸。
- Trigger daemon：`larj-trigger` 负责全局热键、IPC、面板生命周期和二次触发关闭。
- Hyprland 集成：项目脚本负责确保 trigger daemon 运行并转发 toggle；daemon 负责浮动、定位和二次触发关闭。兼容 Hyprland 0.57 的 Lua dispatch（`hl.dsp.*`）并自动回退旧版 dispatcher 语法；适配过的调用：exec 预映射、float/resize/move 定位、closewindow、focuswindow、movecursor。

## 依赖

Linux 基础运行：

```bash
rustup
xdg-open
fc-match
```

搜索功能建议安装：

```bash
plocate
fd 或 fdfind
find
```

剪贴板功能需要：

```bash
cliphist
wl-clipboard
wtype
```

截图进入剪贴板历史还需要截图工具，例如：

```bash
grim
slurp
```

Windows 运行：

```powershell
rustup
everything\Everything.exe   # 可选；用于首次建立 Windows 搜索索引
```

Windows 安装包构建还需要 Inno Setup 的 `ISCC.exe` 在 `PATH` 中。

## 运行

直接打开面板：

```bash
cargo run --bin larj-rust
```

启动 trigger daemon：

```bash
cargo run --bin larj-trigger
```

daemon 运行后，可以用同一个二进制作为 IPC 客户端：

```bash
target/debug/larj-trigger status
target/debug/larj-trigger toggle
target/debug/larj-trigger hide
target/debug/larj-trigger quit
```

Hyprland 下推荐使用项目脚本：

```bash
/home/lis/Larj/Larj-rust/scripts/larj-hypr-popup.sh
```

脚本会：

- 优先使用 release `larj-trigger`，不存在时退回 debug `larj-trigger`。
- 在项目目录中启动 daemon，确保读取同一份 `config/settings.toml`。
- 如果 daemon 未运行，则先后台启动 daemon 并等待 IPC 可用。
- 把 `toggle` 发送给 daemon；二次触发时由 daemon 关闭面板。
- daemon 按 `[launcher]` 的 `columns` 和 `rows` 计算窗口尺寸，并根据 `[window].placement` 决定居中或跟随鼠标。

Linux X11 下，daemon 会按 `[hotkey]` 注册全局热键。Linux Wayland 下不抓全局热键，需要桌面环境绑定命令转发到 daemon。Windows 下，daemon 使用低层键鼠 hook 监听 `xbutton2`、`ctrl+space` 等配置项。

## Hyprland 绑定

在 `~/.config/hypr/hyprland.conf` 中手动添加绑定：

```ini
bind = , mouse:276, exec, /home/lis/Larj/Larj-rust/scripts/larj-hypr-popup.sh
```

或用键盘快捷键：

```ini
bind = SUPER, SPACE, exec, /home/lis/Larj/Larj-rust/scripts/larj-hypr-popup.sh
```

修改后执行：

```bash
hyprctl reload
```

不要再额外添加 `exec-once = .../target/release/larj-trigger &`。脚本会自动启动 daemon，直接固定 release 路径容易继续运行旧版本或从错误目录读取配置。

本项目不会自动改 Hyprland 配置。

## Windows

Windows 端使用同一份 `config/settings.toml`：

- 文件搜索：`everything/Everything.exe -create-filelist` 导出 EFU，导入 `config/search_index.sqlite` 后查询。
- 应用启动：通过 `ShellExecuteW` 打开 exe、文件或文件夹。
- Trigger：`larj-trigger.exe` 使用命名管道 `\\.\pipe\larj-trigger` 接收 `toggle/status/hide/quit`，并使用低层键鼠 hook 处理热键。
- 开机自启：写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\LarjTrigger`。

Windows 剪贴板历史首版未启用，面板中的剪贴板入口会显示不可用状态。

## 剪贴板

启动 `cliphist` 监听：

```ini
exec-once = wl-paste --type text --watch cliphist store
exec-once = wl-paste --type image --watch cliphist store
```

截图复制到剪贴板建议显式指定 PNG 类型：

```ini
bind = SHIFT SUPER, S, exec, grim -g "$(slurp)" - | wl-copy --type image/png
bind = SUPER, Print, exec, grim - | wl-copy --type image/png
```

打开 Larj 后点击内置“剪贴板”项，可以选择历史文本或截图。选择后：

- 文本会恢复为文本剪贴板。
- 图片会以 `image/png` 等 MIME 类型恢复到剪贴板。
- 如果 `auto_paste = true`，Larj 会关闭后用 `wtype` 自动粘贴到当前窗口。

目标应用必须支持对应内容类型的粘贴。例如聊天、文档、图片编辑类应用通常支持图片粘贴；普通终端通常不支持图片粘贴。

## 配置

配置文件：

```bash
config/settings.toml
```

主要配置：

```toml
[window]
placement = "center"              # auto | center | mouse
compositor_integration = "auto"   # auto | none | hyprland

[launcher]
columns = 3
rows = 4

[clipboard]
enabled = true
max_items = 30
auto_paste = true

[hotkey]
trigger_key = "xbutton2"
fallback_keys = ["ctrl+space"]
enabled = true

[autostart]
enabled = false

[search]
max_results = 50
provider_preference = "auto"      # auto | plocate | fd
fd_roots = ["~"]
kind = "all"                      # all | files | folders
include_hidden = true
match_file_name_only = false
exclude_dirs = ["node_modules", "target", ".git"]
include_extensions = []
exclude_extensions = []
```

常用应用配置：

```toml
[[custom_apps]]
name = "kitty"
exec = "kitty"
icon = "kitty"

[[custom_apps]]
name = "项目目录"
exec = "/home/lis/Projects"
icon = "folder"
is_folder = true
```

`exec` 可以是命令，也可以是文件夹路径。`icon` 可以是图标主题名称，也可以是绝对路径。

导入旧 Windows Python 配置：

```bash
cargo run --bin larj-rust -- import --from /path/to/old/Larj/config
```

## 插件系统

插件默认放在 `plugins/<plugin_id>/` 目录下，也可通过 `config/settings.toml` 中的 `[plugins]` 段配置额外插件目录与超时时间：

```toml
[plugins]
enabled = true
dirs = ["plugins"]
disabled = []
pinned = []
default_timeout_ms = 5000
```

在面板中进入“偏好设置”→ 顶部切换到“插件管理”，即可：

- 点击 **+ 新建脚本** 使用内置向导快速生成 Python 搜索/交互页或 Shell 动作/搜索插件并直接编辑脚本。
- 点击 **导入** 将包含 `plugin.toml` 的本地插件目录导入到 `plugins/`。
- 启用/禁用插件、固定到主页网格、动态配置插件参数（`secret` 类型参数独立隔离存储，不写入普通配置和日志）。

命令行调试工具：

```bash
cargo run --bin larj-rust -- plugin list
cargo run --bin larj-rust -- plugin init my_tool --template page-python --name "我的工具" --keyword mt
cargo run --bin larj-rust -- plugin test my_tool "hello"
```

## 本地验证

构建：

```bash
cargo build
```

测试：

```bash
cargo test
```

格式检查：

```bash
cargo fmt -- --check
```

脚本语法检查：

```bash
bash -n scripts/larj-hypr-popup.sh
```

Lint：

```bash
cargo clippy --all-targets -- -D warnings
```

## 排查

窗口没有出现：

```bash
tail -n 80 logs/larj-rust.log
target/debug/larj-trigger status
```

截图不出现在剪贴板历史：

```bash
pgrep -af "wl-paste|cliphist"
cliphist list | sed -n '1,10p'
wl-paste --list-types
```

需要同时看到文本监听和图片监听：

```text
wl-paste --type text --watch cliphist store
wl-paste --type image --watch cliphist store
```

图片历史能看到但无法粘贴时，先确认当前应用是否支持图片粘贴，再检查 Wayland 剪贴板类型：

```bash
wl-paste --list-types
```

中文显示方块：

```bash
fc-match 'Noto Sans CJK SC'
```

Arch 系常用包是：

```bash
sudo pacman -S noto-fonts-cjk
```
