# Universal Rust Design

## Goal

让 `Larj-rust` 成为 Larj 在 Windows 和 Linux 上的同一份实现。

首版交付以下核心能力,达到与旧 Windows Python 版、当前 Linux Rust 版的能力对
齐:

- 面板 UI(搜索、应用快捷方式、设置、状态)
- 文件搜索
- 应用与文件夹启动
- 全局触发/切换
- 持久化配置
- 平台特定打包

旧 Windows 项目位置:`/home/lis/Larj/Larj`。该项目在 Rust 化期间保持只读,仅
作行为参考。

## Scope

### In Scope

- Windows 10/11 和 Linux 桌面
- 共享 `eframe`/`egui` 面板 UI
- 共享 TOML 配置,由 Rust 应用唯一拥有
- 平台后端:搜索、应用发现、启动、触发/切换、剪贴板、窗口放置、激活已有窗
  口、开机自启
- Windows 文件搜索通过随包 Everything CLI + 本地 SQLite FTS5 索引
- Linux 文件搜索沿用 `plocate` → `fd`/`fdfind` → `find` 链
- 旧 Windows `config/apps.json` 与 `config/settings.json` 部分字段的一次性导入
- Linux/Windows 各自的安装包脚本

### Out of Scope(首版)

- 移植 Python 插件系统
- 移植应用自动更新器
- 移植 Tencent OCR / 翻译插件
- 跨平台剪贴板历史完全对齐(Windows 端首版仅 stub)
- 复用 Python 运行时文件

## Architecture

一个共享 app core,所有 OS 特定行为隔离在 `src/platform/` 下。

```
src
  main.rs                       larj-rust 面板入口(保留)
  bin/larj-trigger.rs           larj-trigger daemon 入口(新增)
  ui.rs                         面板 UI(保留)
  config.rs                     配置模型(扩展 [hotkey]、[autostart]、CustomApp.prefer_activate_existing)
  config_import.rs              旧 Windows JSON 导入(新增)
  search.rs                     共享搜索 facade(瘦身,调用 platform 层)
  launcher.rs                   共享 launcher facade(瘦身)
  icons.rs                      图标解析(保留)
  fonts.rs                      字体候选(保留)
  layout.rs                     面板尺寸计算(保留)
  panel_state.rs                面板状态枚举(保留)
  desktop_entry.rs              .desktop 解析(保留)
  platform/
    mod.rs                      按 #[cfg(target_os)] 重导出当前 OS 的实现
    linux/
      mod.rs                    重导出 Linux 各能力
      search.rs                 plocate / fd / find
      launcher.rs               .desktop + xdg-open
      clipboard.rs              迁自 src/clipboard.rs
      compositor.rs             迁自 src/compositor.rs
      external_click.rs         迁自 src/external_click.rs
      trigger.rs                X11 XGrabKey + Wayland IPC 服务端
      activate.rs               prefer_activate_existing(Hyprland 尽力而为)
      autostart.rs              ~/.config/autostart/*.desktop 读写
    windows/
      mod.rs                    重导出 Windows 各能力
      search.rs                 Everything CLI + SQLite FTS5
      launcher.rs               ShellExecuteW
      clipboard.rs              stub(首版未启用)
      compositor.rs             stub
      external_click.rs         stub
      trigger.rs                Win32 低层键鼠 hook + 命名管道 IPC
      activate.rs               FindWindowW + SetForegroundWindow
      autostart.rs              HKCU\...\Run 读写
```

UI、`search.rs`、`launcher.rs` 这一层只调用 `crate::platform::*` 门面入口,
**绝不**在 UI 层出现 OS 命令字符串(`xdg-open`、`hyprctl`、`wl-copy`、
`Everything.exe`、`xbutton2` 等)或 Win32 调用。

平台抽象采用"按 OS 拆模块的门面":`src/platform/linux/` 和
`src/platform/windows/` 各自暴露相同签名的 `pub fn`,`src/platform/mod.rs`
用 `#[cfg(target_os = ...)]` 重导出当前 OS。不引入 trait,不在 `mod.rs` 里
写 `cfg!` 分支体。

## Platform Backends

### Linux

| 能力 | 首版行为 |
|------|----------|
| 搜索 | `plocate` → `fd`/`fdfind` → `find`,带 3 秒超时与回退 |
| 应用发现 | XDG `applications/` 目录的 `.desktop` 条目 |
| 文件/文件夹打开 | `xdg-open` |
| 剪贴板历史 | `cliphist list` / `wl-copy` / `wtype` |
| 合成器集成 | Hyprland(`hyprctl`),其它桌面降级为无 |
| 全局热键 | X11 用 `XGrabKey`(`x11rb`);Wayland 不抓,依赖桌面环境 bind 转发到 IPC |
| 激活已有窗口 | `compositor_integration = "hyprland"` 时 `hyprctl dispatch focuswindow` 按 class 包含匹配;其它环境配置接收但不生效 |
| 开机自启 | 读写 `~/.config/autostart/larj-trigger.desktop` |

可选工具(`plocate`、`fd`、`cliphist`、`wtype`、`hyprctl`)缺失时降级为对应
能力不可用,不崩溃。

### Windows

| 能力 | 首版行为 |
|------|----------|
| 搜索 | 随包 `everything/Everything.exe -create-filelist` 生成 EFU,导入本地 SQLite FTS5 索引,bm25 + boost 排序 |
| 应用发现 | 不做自动发现,仅 `custom_apps` 配置 + 添加流程支持文件/文件夹路径 |
| 文件/文件夹打开 | `ShellExecuteW`,根据 `is_folder` 走不同分支 |
| 剪贴板历史 | 首版 stub(panel 中此入口显示"Windows 暂未启用") |
| 合成器集成 | stub |
| 全局热键 | `SetWindowsHookExW` 安装 `WH_MOUSE_LL` + `WH_KEYBOARD_LL`,识别 `xbutton2`、`Ctrl+Space` 等 |
| 激活已有窗口 | `FindWindowW` + `SetForegroundWindow`,按窗口标题包含匹配;失败回退为正常启动 |
| 开机自启 | 读写注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\LarjTrigger` |

Windows 不需要 Python、PyQt 或 PyInstaller。

Win32 调用一律通过 `windows-rs` crate,不混用老 `winapi` crate。依赖在
`Cargo.toml` 的 `[target.'cfg(windows)'.dependencies]` 段声明,按需启用
feature。

## `larj-trigger` 二进制

`larj-trigger` 是常驻后台守护进程,负责全局热键监听和面板生命周期管理。

### 进程模型

- 单实例:启动时尝试占用 IPC 端点,占用失败说明已有实例运行,直接退出
- 面板由 daemon 通过 `Command::spawn` 拉起,daemon 跟踪面板 PID
- 面板退出时通过 IPC 通知 daemon
- daemon 自身退出时回收面板(`hide` 命令或杀进程兜底)

### IPC 端点

- Windows:命名管道 `\\.\pipe\larj-trigger`
- Linux:Unix socket `$XDG_RUNTIME_DIR/larj-trigger.sock`,`XDG_RUNTIME_DIR`
  缺失时退回 `/tmp/larj-trigger-$UID.sock`

### IPC 协议

行分隔文本命令,每条命令以 `\n` 结束。

| 客户端发送 | daemon 应答 | 含义 |
|------------|-------------|------|
| `show\n` | `ok\n` 或 `err <msg>\n` | 显示面板,若已显示则保持 |
| `hide\n` | `ok\n` 或 `err <msg>\n` | 隐藏面板,若未显示则保持 |
| `toggle\n` | `ok\n` 或 `err <msg>\n` | 切换面板可见状态 |
| `status\n` | `panel=<visible\|hidden> pid=<n>\n` | 查询当前状态 |
| `quit\n` | `ok\n` | 关闭 daemon(同时回收面板) |

协议一旦在实施 Stage 3 落地即冻结,后续新增命令允许,既有命令含义不允许变。

### 热键监听路径

**Linux X11**:daemon 检测到 `DISPLAY` 存在且无 `WAYLAND_DISPLAY` 时,使用
`x11rb` 调 `XGrabKey` 注册 `[hotkey]` 配置中的键,触发后等价于本地发送
`toggle`。

**Linux Wayland**:daemon 检测到 `WAYLAND_DISPLAY` 存在时不抓全局热键,只跑
IPC 服务端。桌面环境的 bind(如 Hyprland `bind = SUPER, SPACE, exec,
larj-trigger toggle`)在按键时调用 `larj-trigger toggle` 子命令,子命令作
为客户端连接 IPC 把命令转给常驻 daemon。

**Windows**:daemon 调 `SetWindowsHookExW` 安装 `WH_MOUSE_LL` 和
`WH_KEYBOARD_LL`,在回调里识别 `xbutton2`、`Ctrl+Space` 等,触发后等价于本
地 `toggle`。

### 子命令客户端

`larj-trigger` 二进制同时支持作为客户端运行:

- `larj-trigger toggle` / `show` / `hide` / `status` / `quit` —— 把命令发到
  正在运行的 daemon
- `larj-trigger`(无参)—— 以 daemon 模式启动

子命令实现就是一次 IPC 连接,主要给 Wayland 桌面 bind 用。

## Configuration

`config/settings.toml` 是配置的唯一来源。

### 新增 section

```toml
[hotkey]
trigger_key = "xbutton2"
fallback_keys = ["ctrl+space"]
enabled = true

[autostart]
enabled = false
```

字段语义:

- `hotkey.trigger_key`:首选触发键。Windows 上识别 `xbutton2`、
  `ctrl+space` 等;Linux X11 上对应 `XGrabKey` 注册的键
- `hotkey.fallback_keys`:第二/第三热键,顺序尝试注册
- `hotkey.enabled`:整体开关,关闭时 daemon 不抓热键但仍接受 IPC
- `autostart.enabled`:开机自启总开关。开 → 写入平台资源;关 → 删除

### `CustomApp` 新字段

```toml
[[custom_apps]]
name = "Weixin"
exec = "D:/APP/Weixin/Weixin.exe"
prefer_activate_existing = true
```

`prefer_activate_existing: bool`,默认 `false`,序列化时 `false` 省略
(`#[serde(default, skip_serializing_if = "is_false")]`)。

### 不重新引入的字段

- `window.width` / `window.height`:首版 Rust 沿用 `[launcher] columns` 和
  `rows` 推导面板尺寸,不重新引入显式宽高字段(旧 Linux 测试明确禁止)

### 旧 Windows JSON 导入映射

`larj-rust import --from <path>` 子命令一次性导入。映射表:

| 旧 `apps[]` 字段 | 新 `custom_apps[]` 字段 | 处理 |
|------------------|-------------------------|------|
| `name` | `name` | 直拷 |
| `path` | `exec` | 直拷 |
| `icon_path` | `icon` | 空字符串丢弃,非空作 `Some(...)` |
| `args` | `args` | 空字符串丢弃,非空作 `Some(...)` |
| `is_folder` | `is_folder` | 直拷 |
| `prefer_activate_existing` | `prefer_activate_existing` | 直拷,缺失默认 false |
| `id` | — | 丢弃 |
| `usage_count` | — | 丢弃 |
| `created_at` | — | 丢弃 |
| `last_used` | — | 丢弃 |

| 旧 `settings.json` 路径 | 新 TOML 路径 | 处理 |
|-------------------------|--------------|------|
| `hotkey.trigger_key` | `[hotkey].trigger_key` | 直拷 |
| `hotkey.fallback_keys` | `[hotkey].fallback_keys` | 直拷 |
| `hotkey.enabled` | `[hotkey].enabled` | 直拷,缺失默认 true |
| `search.max_results` | `[search].max_results` | 直拷 |
| `window.width` / `window.height` | — | **丢弃** |
| `window.follow_mouse` | `[window].placement = "mouse"` | 仅当 true 时转 |
| `window.hide_on_focus_loss` | — | 行为已硬编码,字段忽略 |
| 其余字段(plugin 密钥、updater、wallpaper、`search.everything_exe_path`、`search.index.*`) | — | 忽略 |

导入是一次性 CLI,不在面板 UI 里做交互。

### 配置升级行为

已有 `config/settings.toml` 升级到新版本时:

- 缺失 `[hotkey]` / `[autostart]` 用默认值补
- 不强制写盘,只在用户主动改设置时回写

## Windows 搜索索引

### 表结构

```sql
CREATE TABLE files (
  rowid    INTEGER PRIMARY KEY,
  path     TEXT NOT NULL,
  name     TEXT NOT NULL,
  parent   TEXT NOT NULL,
  ext      TEXT,
  is_dir   INTEGER NOT NULL,
  size     INTEGER,
  boost    REAL NOT NULL DEFAULT 0
);

CREATE VIRTUAL TABLE files_fts USING fts5(
  name,
  path,
  content='files',
  content_rowid='rowid',
  tokenize='unicode61 remove_diacritics 1'
);
```

`files` ↔ `files_fts` 通过 INSERT / UPDATE / DELETE 触发器同步。

### Boost 计算

`boost` 列在重建时一次性计算入库:

- 精确名匹配候选词 +3.0
- 名称前缀匹配 +1.5
- 路径包含匹配 +0.5
- 优先扩展名(`.exe`, `.lnk`, `.app`)+ 1.0
- 降权目录段(`/build/`, `/cache/`, `/node_modules/`, `/Windows/System32/` 等)
  每命中 -1.0

实际匹配在查询时按用户输入再加权一次,综合得分:
`final_score = -bm25(files_fts) + boost + per_query_boost(query, name, path)`

### 重建策略

- 用户首次启动或索引 TTL 过期时触发
- 写到 `config/search_index.sqlite.new`,完成后 `fs::rename` 替换
- 整个过程在后台线程跑,UI 不阻塞

### 状态机

```
enum SearchIndexState {
    Idle,
    Building { started_at: Instant },
    Ready { last_built_at: SystemTime },
    Error { msg: String },
}
```

UI 在搜索框下方一行显示状态:

- `Idle` / `Ready`:无文字
- `Building`:`正在建立 Windows 搜索索引...`
- `Error`:`索引建立失败:{msg}`,加重试按钮

## UX Consistency

Rust 应用在两个系统上感觉是同一个产品:

- 相同的面板布局、相同的中文 UI 文案
- 相同的设置模型(差异通过同一 section 里的字段可用性表达)
- 平台特定不可用的能力,在面板里显示明确状态文字,不崩溃
- 搜索和启动错误,既在面板可见也写入 `logs/`

## Compatibility Rules

- 实施期间 `/home/lis/Larj/Larj`(旧 Python Windows 项目)保持只读
- 现有 Linux 测试和工作流必须继续通过
- 现有 `config/settings.toml` 在加载新版本时,缺失新 section/字段使用默认
  值,不强制回写
- Windows 专属代码必须放在 `src/platform/windows/` 下
- Linux 专属代码必须放在 `src/platform/linux/` 下
- 其它路径下不允许出现 `#[cfg(target_os = ...)]` 或 OS 命令字符串
