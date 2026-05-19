$ErrorActionPreference = "Stop"

$Root = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $Root

$Version = (Select-String -Path "Cargo.toml" -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$Stage = Join-Path $Root "dist\windows-staging"

cargo build --release

Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $Stage | Out-Null
Copy-Item "target\release\larj-rust.exe" $Stage
Copy-Item "target\release\larj-trigger.exe" $Stage

$Everything = Join-Path $Root "everything\Everything.exe"
if (Test-Path $Everything) {
    New-Item -ItemType Directory -Force (Join-Path $Stage "everything") | Out-Null
    Copy-Item $Everything (Join-Path $Stage "everything\Everything.exe")
}

@"
[window]
placement = "auto"
compositor_integration = "auto"

[search]
max_results = 50
provider_preference = "auto"
fd_roots = ["~"]
kind = "all"
include_hidden = true
match_file_name_only = false
exclude_dirs = ["node_modules", "target", ".git"]
include_extensions = []
exclude_extensions = []

[launcher]
columns = 5
rows = 3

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
"@ | Set-Content -Encoding UTF8 (Join-Path $Stage "settings.default.toml")

if (-not (Get-Command ISCC.exe -ErrorAction SilentlyContinue)) {
    throw "ISCC.exe was not found on PATH"
}

& ISCC.exe "packaging\windows\larj-rust.iss" /DMyAppVersion=$Version
