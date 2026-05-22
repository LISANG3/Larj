# Universal Rust Implementation Plan

## Goal

实现 `docs/universal-rust-design.md` 描述的 Windows + Linux 共享 Rust 版本。

首版交付核心对等能力:面板、搜索、应用启动、触发/切换、配置、打包。

## Stage 1 — 平台门面落地

把现有 Linux 专属代码迁入 `src/platform/linux/`,创建 Windows 子模块的 stub,
UI 改成只调 `crate::platform::*` 门面。

### 文件改动

- 新增 `src/platform/mod.rs`、`src/platform/linux/mod.rs`、
  `src/platform/windows/mod.rs`
- 迁移:
  - `src/clipboard.rs` → `src/platform/linux/clipboard.rs`
  - `src/compositor.rs` → `src/platform/linux/compositor.rs`
  - `src/external_click.rs` → `src/platform/linux/external_click.rs`
- 拆分 Linux 现有逻辑出 Linux 平台层:
  - `src/search.rs` 中 `plocate` / `fd` / `find` 调用迁入
    `src/platform/linux/search.rs`,`src/search.rs` 保留 `SearchResult` 类型
    和过滤逻辑(`filter_results` 等纯 Rust 部分)
  - `src/launcher.rs` 中 `.desktop` 解析与 `xdg-open` 调用迁入
    `src/platform/linux/launcher.rs`,顶层保留 `CustomApp` 渲染与
    `split_exec` 等共享逻辑
- 新增 Windows stub:
  - `src/platform/windows/{search,launcher,clipboard,compositor,external_click,trigger,activate,autostart}.rs`
  - 每个函数返回 `Err(anyhow!("Windows: not implemented yet"))` 或对应的
    "未启用"枚举值
- `src/platform/mod.rs` 用 `#[cfg(target_os = "linux")] pub use linux::*;` /
  `#[cfg(windows)] pub use windows::*;` 重导出
- `src/ui.rs`、`src/main.rs` 中所有跨平台调用点改成 `crate::platform::*`

### 验证

```bash
cargo test
cargo fmt -- --check
```

### 验收点

```bash
rg 'Command::new\("(plocate|fd|fdfind|find|hyprctl|cliphist|wl-copy|wtype|xdg-open)"' src/ | rg -v '^src/platform/linux/'
```

应输出 0 行。

```bash
rg '#\[cfg\(target_os' src/ | rg -v '^src/platform/'
```

应输出 0 行。

## Stage 2 — 配置升级 + 旧 JSON 导入

扩展 `Settings` 结构、翻转禁止 `[hotkey]` 的测试、新增导入子命令。

### 文件改动

- `src/config.rs`:
  - 新增 `HotkeySettings { trigger_key: String, fallback_keys: Vec<String>,
    enabled: bool }`,默认 `xbutton2` / `["ctrl+space"]` / `true`
  - 新增 `AutostartSettings { enabled: bool }`,默认 `false`
  - `Settings` 加 `hotkey: HotkeySettings` 和 `autostart: AutostartSettings`
    字段(都带 `#[serde(default)]`)
  - `CustomApp` 加 `prefer_activate_existing: bool`,带
    `#[serde(default, skip_serializing_if = "is_false")]`
- **翻转测试** `src/config.rs:294`:
  - 当前测试名
    `serialized_settings_use_launcher_layout_without_dead_window_size_or_hotkey`
    包含 `assert!(!raw.contains("[hotkey]"))`
  - 改名为
    `serialized_settings_use_launcher_layout_and_hotkey_block`,断言改为
    `assert!(raw.contains("[hotkey]"))`、
    `assert!(raw.contains("trigger_key = \"xbutton2\""))`、
    `assert!(raw.contains("[autostart]"))`、
    `assert!(raw.contains("enabled = false"))`
  - 同文件 line 248 那条 `default_settings_include_linux_search_fallbacks` 加
    对 `hotkey` 和 `autostart` 默认值的断言
- 新增 `src/config_import.rs`:
  - `pub fn import_from(path: &Path) -> Result<Settings>`
  - 读 `path/apps.json` 和 `path/settings.json`,按 design.md 映射表转换
  - 缺失文件按"无导入项"处理而非报错
- 新增 `tests/config_import.rs`:
  - 用 `tempdir` 准备一份 fixture(对照旧
    `/home/lis/Larj/Larj/config/apps.json` 真实样本的精简版)
  - 测试导入产出包含 `prefer_activate_existing = true` 的 Weixin 条目
  - 测试 `usage_count` / `created_at` / `last_used` / `id` 被丢弃
  - 测试 `window.width` / `height` 被丢弃
- `src/main.rs` 加子命令解析:
  - 无参 → 启动面板(当前行为)
  - `larj-rust import --from <path>` → 调 `config_import::import_from`,把
    结果合并到 `config/settings.toml` 后退出

### 验证

```bash
cargo test config
cargo test --test config_import
cargo fmt -- --check
```

### 验收点

- `cargo run -- import --from /tmp/larj-test-config`(用 fixture)成功,
  生成的 `config/settings.toml` 通过 round-trip 测试
- `grep '\[hotkey\]' config/settings.toml` 命中(默认配置序列化后包含
  `[hotkey]`)

## Stage 3 — `larj-trigger` daemon 骨架

把 daemon 进程立起来,IPC 跑通,先不接全局热键。

### 文件改动

- 新增 `src/bin/larj-trigger.rs`:
  - `main()` 解析子命令(`toggle` / `show` / `hide` / `status` / `quit` /
    无参 daemon 模式)
  - 子命令模式:连 IPC,发命令,打印响应
  - daemon 模式:抢占 IPC 端点,起服务线程,跑事件循环
- `src/platform/linux/trigger.rs` 实现:
  - `pub fn ipc_listen(handler: impl Fn(Command) -> Response) -> Result<()>`
  - `pub fn ipc_send(cmd: Command) -> Result<Response>`
  - socket 路径按 design.md 规则(`XDG_RUNTIME_DIR` 优先)
  - 用 `flock` 在 socket 旁的 `.lock` 文件做单实例
  - 全局热键部分先留 stub,Stage 4 填
- `src/platform/windows/trigger.rs` 实现:
  - 同样的 `ipc_listen` / `ipc_send`,基于命名管道
    `\\.\pipe\larj-trigger`
  - 单实例由"创建命名管道失败"自然形成
  - hook 部分留 stub,Stage 4 填
- 面板侧加 IPC 客户端:
  - `src/main.rs` 在启动时连 daemon,注册自己的 PID
  - 面板异步监听 `hide` 命令(可以是连接保持式,daemon 在该连接上推送)
  - 面板退出时主动发 `panel-exiting` 通知 daemon(可选,daemon 也用进程监听
    兜底)
- 共享 IPC 协议定义:
  - 新增 `src/ipc.rs`(顶层共享文件,不属于 platform 层,因为协议本身是跨平
    台契约)
  - `pub enum Command { Show, Hide, Toggle, Status, Quit, PanelExiting { pid: u32 } }`
  - `pub enum Response { Ok, Err(String), Status { panel_visible: bool, pid: Option<u32> } }`
  - `pub fn write_command(w: &mut impl Write, cmd: &Command) -> io::Result<()>`
    把命令序列化为协议中的行文本
  - `pub fn read_command(r: &mut impl BufRead) -> io::Result<Command>`,
    `read_response` 同理

### 验证

```bash
cargo test --test trigger_ipc      # 新增集成测试
cargo build --bin larj-trigger
cargo fmt -- --check
```

新增 `tests/trigger_ipc.rs`(Linux only,用 `#[cfg(target_os = "linux")]`):
- 起 daemon(在临时 socket 路径上),发 `status`,期望 `panel_visible=false`
- 发 `toggle`,daemon 拉起一个 mock 面板进程(测试里用
  `Command::new("sleep").arg("60")` 替代真面板),再发 `status` 期望
  `panel_visible=true`
- 发 `quit`,期望 ok 并且子进程被回收

### 验收点

- `target/debug/larj-trigger status` 在 daemon 运行时输出当前状态
- `target/debug/larj-trigger toggle` 弹出真面板(`larj-rust`)
- 第二次 `toggle` 关闭面板
- 同时跑两个 `larj-trigger`(无参)时,第二个立刻退出并报"already running"

### 不在本 Stage 做的事

- X11 `XGrabKey`(Stage 4)
- Win32 `SetWindowsHookExW`(Stage 4)
- 改 `scripts/larj-hypr-popup.sh`(Stage 4)

## Stage 4 — 热键监听

接入两端真实的全局热键源。

### 文件改动

- `src/platform/linux/trigger.rs` 补全:
  - 启动时检测 `WAYLAND_DISPLAY` 与 `DISPLAY`:
    - Wayland 模式:不做 grab,只跑 IPC 服务端
    - X11 模式:用 `x11rb` 调 `XGrabKey` 注册 `[hotkey].trigger_key` 和
      `fallback_keys` 每一项
  - 热键回调触发 daemon 内部 `handle_toggle()`(直接走 IPC 同一码路径,不开
    新连接)
- `src/platform/windows/trigger.rs` 补全:
  - daemon 模式启动时 `SetWindowsHookExW(WH_MOUSE_LL, ...)` 和
    `SetWindowsHookExW(WH_KEYBOARD_LL, ...)`
  - 回调里识别 `WM_XBUTTONDOWN` (xbutton2) 和组合键
  - 触发后等价于 `handle_toggle()`
- 共享键解析:
  - 新增 `src/platform/key_spec.rs`(顶层,因为键名字符串规则跨平台)
  - `pub fn parse_key_spec(s: &str) -> Result<KeySpec>` —— 把
    `"ctrl+space"` / `"xbutton2"` / `"alt+f1"` 等解析成中间结构
  - `KeySpec` 在 Linux/Windows 平台层各自转换成 X11 keysym + modifier mask
    或 Win32 vk + modifier
- `scripts/larj-hypr-popup.sh` 改写为薄壳:
  - 原文件内部那套 hyprctl 浮动 / focus 跟随 / second-trigger close 等逻辑
    **删除**
  - 改为调用 `larj-trigger toggle`,release 目标不存在时退回 debug 路径
  - 如果 IPC 不可用,脚本先后台启动 daemon,等待 `status` 可用后再发送 `toggle`
  - 保留头部注释说明这是给 Hyprland bind 用的快捷别名,真实窗口生命周期由 daemon 拥有

### 验证

```bash
cargo test --test key_spec   # 新增,覆盖键名解析
cargo test
cargo fmt -- --check
bash -n scripts/larj-hypr-popup.sh
```

### 手测清单(写进 doc README 排查节)

| 环境 | 操作 | 期望 |
|------|------|------|
| X11 桌面(任意) | 启动 `larj-trigger`(daemon),按 `Ctrl+Space` | 面板出现 |
| X11 同上 | 再按一次 | 面板消失 |
| Hyprland | `bind = SUPER, SPACE, exec, larj-trigger toggle`,按 Super+Space | 面板出现 |
| Hyprland | 再按 | 面板消失 |
| Windows | 启动 `larj-trigger.exe`,按 xbutton2 | 面板出现 |
| Windows | 再按 | 面板消失 |

## Stage 5 — Windows 搜索(Everything + FTS5)

实现 Windows 搜索后端,接入 UI 状态。

### 文件改动

- `Cargo.toml` 新增依赖(在 `[target.'cfg(windows)'.dependencies]` 段):
  - `windows = { version = "0.x", features = ["Win32_Storage_FileSystem",
    "Win32_System_SystemInformation", ...] }`
  - 跨平台依赖段加 `rusqlite = { version = "0.31", features = ["bundled", "blob"] }`
    (bundled FTS5 在 rusqlite 默认就有)
- `src/platform/windows/search.rs` 实现:
  - `fn fixed_drives() -> Result<Vec<char>>` — 用 `GetLogicalDrives` +
    `GetDriveTypeW`
  - `fn run_everything_export(drive: char) -> Result<PathBuf>` — 调
    `everything/Everything.exe -create-filelist <out.efu> <drive>:\`,
    生成的 EFU 路径
  - `fn parse_efu(reader: impl BufRead) -> impl Iterator<Item = EfuRow>`
  - `fn rebuild_index(rows: impl Iterator<Item = EfuRow>) -> Result<PathBuf>`
    — 写 `config/search_index.sqlite.new`,跑 `CREATE TABLE` + 大事务插
    入,完成 `fs::rename` 到目标
  - `fn search(query: &str, max_results: usize) -> Result<Vec<SearchResult>>`
    — `SELECT path FROM files JOIN files_fts ON ...` 按 design.md 的排序公
    式
- `src/search.rs` 顶层 facade 加状态机:
  - `pub enum SearchIndexState { Idle, Building { started_at },
    Ready { last_built_at }, Error { msg } }`
  - `pub fn index_state() -> SearchIndexState` — 跨平台,Linux 始终返回
    `Idle`,Windows 读取后台线程共享状态
  - 后台线程在 daemon 或面板首次启动时检测索引是否需要重建(文件不存在,或
    用户主动触发),拉起 `rebuild_index`
- `src/ui.rs` 在搜索框下方加状态行:
  - 仅 `Building` 和 `Error` 显示
  - `Error` 状态加一个"重试"按钮

### 验证

```bash
cargo test --test windows_everything
cargo test
cargo fmt -- --check
```

新增 `tests/windows_everything.rs`(用 `#[cfg(target_os = "windows")]` 跑
端到端,其余 SQLite/EFU 解析部分用 `cfg(any(unix, windows))` 在 Linux 也跑):

- EFU fixture(几行预制 CSV)喂 `parse_efu`,验证列拆分正确
- 调 `rebuild_index` 写到 `tempdir`,验证生成的 SQLite 包含预期行数
- 跑几个查询,验证排序:精确名 > 前缀 > 子串;优先扩展名加分;降权目录扣分

### 验收点

- 在 Windows 上首次启动面板,索引状态从 `Building` 切到 `Ready`
- 索引 `Ready` 后,在搜索框输入字符,300ms 内出结果
- 删除 `config/search_index.sqlite` 后,面板下次启动自动重建

## Stage 6 — Windows launcher + activation

启用应用启动和已有窗口激活。

### 文件改动

- `Cargo.toml` `[target.'cfg(windows)'.dependencies]` 加 `windows` 的
  `Win32_UI_Shell` 和 `Win32_UI_WindowsAndMessaging` feature,跨平台依赖段
  加 `rfd = "0.14"`(用 `default-features = false, features = ["xdg-portal"]`
  之类避免 GTK 依赖,Windows/Linux 各自选合适后端)
- `src/platform/windows/launcher.rs`:
  - `pub fn open_path(path: &str) -> Result<()>` — 调 `ShellExecuteW`,动词
    `open`
  - `pub fn launch_exe(exec: &str, args: Option<&str>) -> Result<()>` —
    `CreateProcessW` 或 `ShellExecuteW`(args 拼到 lpParameters)
- `src/platform/windows/activate.rs`:
  - `pub fn activate_existing(window_title_substr: &str) -> Result<bool>`
    — `EnumWindows` 遍历,`GetWindowTextW` 取标题,包含匹配则
    `SetForegroundWindow` 并返回 true;未找到返回 false
- `src/launcher.rs` 顶层:
  - 调度逻辑:`prefer_activate_existing == true` 时先调
    `platform::activate_existing(&app.name)`,返回 false 时再 launch
  - Linux 端 `activate_existing` 在 Hyprland 集成开时尝试
    `hyprctl dispatch focuswindow class:^.*<name>.*`,其它情况直接返回
    `Ok(false)`
- UI 添加应用流程(`src/ui.rs` 的 settings 页"添加自定义应用"按钮):
  - 现有 Linux 流程基于 `.desktop` 候选不变
  - Windows 上换成 `rfd::FileDialog` 选 exe 或文件夹,直接写入
    `custom_apps[]`

### 验证

```bash
cargo test launcher
cargo test
cargo fmt -- --check
```

### 手测清单

- Windows 上启动一个配置的 `.exe`,期望进程启动
- 打开一个配置的文件夹,期望资源管理器开
- 配置 Weixin 并设 `prefer_activate_existing = true`,先手动启动 Weixin,
  再在面板点击,期望已有 Weixin 被前置而非启动新实例

## Stage 7 — 开机自启

落地两端的 autostart 写入,接入面板开关。

### 文件改动

- `src/platform/linux/autostart.rs`:
  - `pub fn set_enabled(enabled: bool) -> Result<()>`:
    - true:写 `~/.config/autostart/larj-trigger.desktop`,内容包含
      `Exec=/path/to/larj-trigger`、`Hidden=false`、`X-GNOME-Autostart-enabled=true`
    - false:删该文件(已不存在则忽略)
  - `pub fn is_enabled() -> Result<bool>`:检测文件存在与否
- `src/platform/windows/autostart.rs`:
  - 用 `windows` crate 的 `Win32_System_Registry`:
    - `RegOpenKeyExW(HKEY_CURRENT_USER, ...)`
    - `RegSetValueExW` 写 `LarjTrigger = <full exe path>`
    - 关闭 → `RegDeleteValueW`
- `src/ui.rs` 在设置页加"开机自启"checkbox:
  - 渲染时读 `settings.autostart.enabled`(配置态)
  - 用户改动时:更新 `settings.autostart.enabled` → 写盘 →
    `platform::autostart::set_enabled(...)`
  - 写盘失败时:还原 checkbox,显示 `Err` 文案

### 验证

```bash
cargo test autostart
cargo test
cargo fmt -- --check
```

新增 `tests/autostart.rs`:
- Linux:用 `tempdir` 替 `HOME`,测开/关产出 / 删除 .desktop 文件
- Windows:用 `windows-registry` 的临时 key 或 mock,测开/关后值存在与否
  (该测试用 `#[cfg(windows)]` gating,Linux CI 跳过)

### 验收点

- Linux 桌面用户:开启开关后,`~/.config/autostart/` 出现 .desktop;关闭后
  消失
- Windows 用户:开启开关后,`reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
  能看到 `LarjTrigger`;关闭消失

## Stage 8 — 打包

生成两端可分发的原生安装包。

### 文件改动

- `scripts/build-linux.sh`(新增,bash):
  - `cargo build --release`
  - 收集到 `dist/larj-rust-<version>-linux-x86_64/`:
    - `bin/larj-rust`、`bin/larj-trigger`
    - `share/larj-rust/settings.default.toml`(从 `Settings::default()` 序
      列化产出)
    - `share/applications/larj-trigger.desktop`(autostart 模板,但 Hidden=true
      可作为菜单项)
  - 打成 `dist/larj-rust-<version>-linux-x86_64.tar.gz`
- `packaging/arch/PKGBUILD`(新增):
  - 基于上一步的 tar.gz
  - `pkgver`、`pkgrel`、`depends=('plocate' 'wl-clipboard' 'wtype'
    'xdg-utils')`(全部为软依赖标注在文档中)
  - `package()` 函数把内容铺到 `$pkgdir/usr/bin` / `/usr/share` 等
- `scripts/build-windows.ps1`(新增,在 Windows 上跑):
  - `cargo build --release`
  - 复制 `target/release/larj-rust.exe`、`larj-trigger.exe`、
    `everything/Everything.exe`、默认 settings.toml 到 `dist/windows-staging/`
  - 调 `ISCC.exe packaging/windows/larj-rust.iss` 生成 `dist/larj-rust-<version>-setup.exe`
- `packaging/windows/larj-rust.iss`(新增,Inno Setup script):
  - `[Files]` 段铺二进制和资源
  - `[Registry]` 段在安装时写 `HKCU\...\Run\LarjTrigger`(可选,装时不自启,
    由用户从面板开;但提供安装选项)
  - `[Run]` 段在安装结束启动 `larj-trigger`
  - `[Icons]` 段建开始菜单和桌面快捷方式

### 验证

```bash
bash scripts/build-linux.sh
ls -lh dist/larj-rust-*-linux-x86_64.tar.gz
tar tzf dist/larj-rust-*-linux-x86_64.tar.gz | head -20
```

Windows 上(手测一次即可):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
ls dist\larj-rust-*-setup.exe
```

### 验收点

- Linux tar.gz 解压后,两个二进制可执行,默认配置可加载
- Windows .exe 安装器能装、能启动、能从开始菜单运行 Larj
- 卸载干净(Inno Setup 自带 uninstaller)

## Acceptance Criteria

实施完成的判定标准:

- [ ] `cargo test` 在 Linux 全绿
- [ ] `cargo fmt -- --check` 通过
- [ ] `rg 'Command::new\("(plocate|fd|fdfind|find|hyprctl|cliphist|wl-copy|wtype|xdg-open|Everything)"' src/ | rg -v '^src/platform/'`
      命中 0 行
- [ ] `rg 'windows::' src/ | rg -v '^src/platform/windows/'` 命中 0 行
- [ ] `rg '#\[cfg\(target_os' src/ | rg -v '^src/platform/'` 命中 0 行
- [ ] `larj-trigger toggle` 在 X11、Hyprland 上能弹/收面板
- [ ] `cargo test config` 覆盖 `[hotkey]`、`[autostart]`、
      `custom_apps[].prefer_activate_existing`
- [ ] `larj-rust import --from <旧 Larj config 目录>` 成功,生成的
      `settings.toml` 通过 round-trip 测试
- [ ] Windows 端手测:`everything/Everything.exe` 存在时索引能建并搜索;面
      板能启动 `.exe` 和文件夹;`prefer_activate_existing=true` 的 Weixin 能
      被前置激活
- [ ] `dist/larj-rust-*-linux-x86_64.tar.gz` 和
      `dist/larj-rust-*-setup.exe`(后者手测过)存在
- [ ] `/home/lis/Larj/Larj`(旧 Python 项目)全程未被改动:`git -C
      /home/lis/Larj/Larj status`(若是 git 仓)显示无变化,或目录的
      `find /home/lis/Larj/Larj -newer <实施起点标记文件>` 命中 0 行

## 严格边界(Strict Boundaries)

下面是红线,违反就停下来问用户,不要绕过。

### 范围红线

- **只改本仓库** `/home/lis/Larj/Larj-rust`。`/home/lis/Larj/Larj`(旧 Python
  项目)整个实施期保持只读,即使发现 bug 也不动。
- **不引入新依赖**,除非该依赖明确出现在本计划里(`windows-rs`、`rusqlite`、
  `rfd` 允许;其它 crate 要加必须先问用户)。
- **不引入 workspace**:继续单 crate,`Cargo.toml` 的 `[workspace]` 节不允许
  出现。
- **不动既有公共字段名**:`Settings`、`SearchSettings`、`CustomApp` 等结构
  体的现有字段名一律保持。新增字段允许,改名/删字段不允许(除非用户答应)。
- **不动既有测试断言**,除非该测试在本计划里被显式列为需要翻转(目前仅
  `src/config.rs:294` 一处,Stage 2 处理)。其它测试改了即视为回归。
- **每个 Stage 只做该 Stage 范围内的事**。Stage 1 落地门面时不顺手实现
  Windows 搜索;Stage 5 写搜索时不顺手重写 launcher。跨 Stage 的"看到了就
  改"必须留 TODO 注释挂掉(注释里写明"Stage N 处理")。

### 不可改的契约

- `SearchResult { path: String }` 跨平台返回形状不动。Windows 想附带的额外
  元数据(name、ext、score 等)用同结构体内 `#[serde(default)]` 字段扩展,
  不允许另开 `WindowsSearchResult`。
- `larj-trigger` IPC 协议(行命令 `show/hide/toggle/status/quit`,应答
  `ok/err <msg>`)在 Stage 3 落地后冻结。Stage 4-8 加新命令允许,改既有命令
  含义不允许。
- `settings.toml` 的 section 名(`[window]` `[search]` `[launcher]`
  `[clipboard]` `[hotkey]` `[autostart]` `[[custom_apps]]`)冻结。

### 路径/命名红线

- 平台代码只允许出现在 `src/platform/linux/` 和 `src/platform/windows/`。
  其它路径下出现 `#[cfg(target_os = ...)]` 或 OS 命令字符串
  (`plocate`、`hyprctl`、`wl-copy`、`wtype`、`xdg-open`、`Everything.exe`、
  `xbutton2` 等)视为越界。
- 二进制名固定:`larj-rust`(面板)、`larj-trigger`(daemon)。不允许临时改
  成 `larj-daemon` / `larj-panel`。
- 配置文件路径固定:`config/settings.toml`、`config/search_index.sqlite`。
  不允许 Stage 中途换路径(如 `~/.config/larj/`),需要换必须做成单独提案。

## AI 编码纪律(Vibe Coding Rules)

事后审计按这套规则检查 diff,任何一条违反都要求回滚。

### 不要做

1. **不"顺便清理"**:看到旧代码风格不喜欢、变量名不顺眼、函数太长,不要
   重构。`git diff` 里出现与当前 Stage 主题无关的改动即为越界。
2. **不写防御性 fallback**:不为"万一未来某天改成 X"写代码路径。系统边界
   (用户输入、文件 I/O、子进程退出码、IPC 反序列化)以外的内部调用不加冗
   余校验。
3. **不写解释 WHAT 的注释**:函数名/类型名表达意图。注释只在存在隐藏约束
   (子进程超时、SQLite WAL 模式选择原因、Win32 API 怪坑)时写。
4. **不为想象中的扩展抽象**:不在第一处使用就抽出 trait;不为"以后可能多
   一个 search provider" 提前加 enum 变体。三处重复才考虑抽出。
5. **不引入 emoji**(代码、注释、commit message、文档):除非用户明确点名要。
6. **不写额外 README 或文档**(除本计划列出的两份 docs),除非用户点名要。
   实施 Stage 期间不要"顺便补 ARCHITECTURE.md"。
7. **不跨 Stage 改文件**:每个 PR / commit 的范围必须能被一句话概括为单个
   Stage 主题。
8. **不在 commit message 写 AI 标记**(`Co-Authored-By: Claude` 等),除非
   用户明确要求。
9. **不绕过测试**:`cargo fmt -- --check` 失败时格式化,不要 `--no-verify`;
   测试失败时调查根因,不要 `#[ignore]`。
10. **不删用户文件**:`logs/`、`config/settings.toml`(已存在用户数据)、
    `config/apps.json` 等真实数据文件实施中只读,绝不 `rm`。

### 必须做

1. **每个 Stage 开始前先 `git status` 确认工作区干净**。脏的工作区先问用户
   要不要先 stash。
2. **每个 Stage 结束前跑 `cargo test` 和 `cargo fmt -- --check`**,失败修
   到通过再宣告完成。
3. **遇到"和计划不符的现实"就停下来问**(示例):
   - `x11rb` 在目标发行版编译失败
   - `windows-rs` 某 feature 不存在或语义和文档不符
   - Everything CLI 输出格式和旧 Python 解析逻辑不一致
   - Hyprland `hyprctl dispatch focuswindow` 行为变了

   不要"自己拍脑袋绕过",列出选项问用户。
4. **每个 Stage 产出一个独立 git commit**(或一组高度相关 commit)。commit
   message 标题对应 Stage 名,正文列出本 Stage 改了什么、为什么、跳过了什么。
5. **改文档时,验收命令必须当场可跑**:文档写"运行 `cargo test config`",
   当前仓库状态下这条命令就要能跑(测试模块名对得上)。
6. **Stage 1 落地后,先独立验证再开 Stage 2**:不要 Stage 1+2+3 一锅端。

### 计划只能改不能漂

如果发现"已锁定决策"里某条事后看不可行(比如 SQLite FTS5 在目标 Windows 上
缺扩展),正确做法:

1. 停下当前 Stage
2. 在 `/home/lis/.claude/plans/synchronous-splashing-squid.md` 把那条决策划
   掉、写新决策、写改动理由
3. 让用户过目新决策
4. 通过后再继续 Stage

不允许"先在代码里改成 FTS4、稍后回头更新计划"——计划永远先于代码动。
