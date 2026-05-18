# Larj Rust

Larj Rust 是一个 Linux 桌面快捷面板，用 Rust + egui 编写。它可以作为应用启动器、文件搜索入口和剪贴板历史面板使用；在 Hyprland 下可以通过脚本按鼠标位置弹出。

## 功能

- 应用面板：按配置显示常用应用，支持从系统 `.desktop` 条目添加应用。
- 文件搜索：优先使用 `plocate`，失败时降级到 `fd`/`fdfind`，最后使用 `find`。
- 剪贴板历史：读取 `cliphist` 历史，支持文本和截图图片预览。
- 自动粘贴：选中剪贴板项后，用 `wl-copy` 恢复内容，并可通过 `wtype` 自动发送 `Ctrl+V`。
- 布局配置：不直接设置窗口宽高，而是通过启动器列数、行数计算面板尺寸。
- Hyprland 集成：项目脚本负责浮动、定位、二次触发关闭和焦点跟随恢复。

## 依赖

基础运行：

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

## 运行

普通桌面环境可以直接运行：

```bash
cargo run
```

Hyprland 下推荐使用项目脚本：

```bash
/home/lis/Larj/Larj-rust/scripts/larj-hypr-popup.sh
```

脚本会：

- 如果二次触发时面板已打开，则关闭面板。
- 如果面板未打开，则构建缺失的 debug binary 并启动。
- 按 `[launcher]` 的 `columns` 和 `rows` 计算窗口尺寸。
- 使用 Hyprland window rules 让窗口以浮动面板方式出现。
- 根据 `[window].placement` 决定居中或跟随鼠标。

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

本项目不会自动改 Hyprland 配置。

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

## 排查

窗口没有出现：

```bash
tail -n 80 logs/larj-hypr-popup.log
tail -n 80 logs/larj-rust.stderr.log
tail -n 80 logs/larj-rust.log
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
