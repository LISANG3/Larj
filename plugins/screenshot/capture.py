#!/usr/bin/env python3
"""Detached screenshot capture worker for the Larj screenshot plugin.

Runs in its own session after the Larj popup panel closes so the panel itself
never appears in screenshots and region selection (slurp / custom tool) gets
clean focus.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from datetime import datetime
from pathlib import Path
from typing import Any, Optional

MAX_HISTORY_ITEMS = 25


def ensure_wayland_env() -> None:
    """If WAYLAND_DISPLAY is missing on Linux, try discovering an active socket."""
    if platform.system() != "Linux" or os.environ.get("WAYLAND_DISPLAY"):
        return
    runtime_dir = os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
    runtime_path = Path(runtime_dir)
    if not runtime_path.is_dir():
        return
    for entry in sorted(runtime_path.glob("wayland-*")):
        if entry.name.endswith(".lock"):
            continue
        if entry.is_socket():
            os.environ["WAYLAND_DISPLAY"] = entry.name
            os.environ.setdefault("XDG_RUNTIME_DIR", runtime_dir)
            return


def wait_for_larj_window_closed(max_wait_sec: float = 1.2) -> None:
    """On Hyprland, wait briefly until larj-rust closes so slurp/grim has clean focus."""
    hyprctl = shutil.which("hyprctl")
    if not hyprctl:
        return
    deadline = time.monotonic() + max_wait_sec
    while time.monotonic() < deadline:
        try:
            proc = subprocess.run(
                [hyprctl, "clients", "-j"],
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                check=False,
                timeout=1.5,
            )
            if proc.returncode != 0 or not proc.stdout.strip():
                return
            clients = json.loads(proc.stdout)
            still_open = any(
                (c.get("class") == "larj-rust" or c.get("initialClass") == "larj-rust")
                for c in clients
                if isinstance(c, dict)
            )
            if not still_open:
                return
        except Exception:
            return
        time.sleep(0.05)


def write_worker_status(data_dir: Path, error_msg: Optional[str]) -> None:
    err_file = data_dir / "last_error.txt"
    try:
        data_dir.mkdir(parents=True, exist_ok=True)
        if error_msg:
            err_file.write_text(error_msg, encoding="utf-8")
        elif err_file.exists():
            err_file.unlink()
    except OSError:
        pass


def send_notification(
    title: str, body: str, icon_path: Optional[str] = None, enabled: bool = True
) -> None:
    if not enabled:
        return
    if platform.system() != "Linux":
        return
    notify_bin = shutil.which("notify-send")
    if not notify_bin:
        return
    cmd = [notify_bin, "-a", "Larj 截图"]
    if icon_path and Path(icon_path).is_file():
        cmd.extend(["-i", icon_path])
    cmd.extend([title, body])
    try:
        subprocess.run(
            cmd,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
            timeout=3,
        )
    except Exception:
        pass


def parse_png_dimensions(data: bytes) -> Optional[tuple[int, int]]:
    if len(data) >= 24 and data[:8] == b"\x89PNG\r\n\x1a\n" and data[12:16] == b"IHDR":
        width, height = struct.unpack(">II", data[16:24])
        return int(width), int(height)
    return None


def format_size(size_bytes: int) -> str:
    if size_bytes < 1024:
        return f"{size_bytes} B"
    if size_bytes < 1024 * 1024:
        return f"{size_bytes / 1024:.1f} KB"
    return f"{size_bytes / (1024 * 1024):.2f} MB"


def copy_png_to_clipboard(png_bytes: bytes) -> None:
    ensure_wayland_env()
    system = platform.system()
    if system == "Linux":
        if os.environ.get("WAYLAND_DISPLAY") and shutil.which("wl-copy"):
            # Do NOT pipe stdout/stderr: wl-copy forks a background helper to serve clipboard data.
            subprocess.run(
                ["wl-copy", "--type", "image/png"],
                input=png_bytes,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=True,
                timeout=5,
            )
            return
        if shutil.which("xclip"):
            subprocess.run(
                ["xclip", "-selection", "clipboard", "-t", "image/png", "-i"],
                input=png_bytes,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=True,
                timeout=5,
            )
            return
        raise RuntimeError("未找到 wl-copy 或 xclip，无法写入图片剪贴板")
    if system == "Windows":
        with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as tmp:
            tmp.write(png_bytes)
            tmp_path = tmp.name
        try:
            ps = (
                "Add-Type -AssemblyName System.Windows.Forms; "
                "Add-Type -AssemblyName System.Drawing; "
                f"$img = [System.Drawing.Image]::FromFile('{tmp_path}'); "
                "[System.Windows.Forms.Clipboard]::SetImage($img); "
                "$img.Dispose()"
            )
            subprocess.run(
                ["powershell", "-NoProfile", "-Command", ps],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=True,
                timeout=10,
            )
        finally:
            try:
                os.unlink(tmp_path)
            except OSError:
                pass
        return
    raise RuntimeError(f"当前平台 {system} 暂不支持写入图片剪贴板")


def hyprland_active_window_geometry() -> Optional[str]:
    hyprctl = shutil.which("hyprctl")
    if not hyprctl:
        return None
    proc = subprocess.run(
        [hyprctl, "activewindow", "-j"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        check=False,
        timeout=3,
    )
    if proc.returncode != 0 or not proc.stdout.strip():
        return None
    try:
        info = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None
    at = info.get("at")
    size = info.get("size")
    if (
        isinstance(at, list)
        and len(at) == 2
        and isinstance(size, list)
        and len(size) == 2
        and int(size[0]) > 0
        and int(size[1]) > 0
    ):
        return f"{int(at[0])},{int(at[1])} {int(size[0])}x{int(size[1])}"
    return None


def run_custom_command(template: str, out_path: Path) -> str:
    """Run user-configured external screenshot tool.

    Returns:
      - 'captured': command wrote a non-empty file to out_path
      - 'launched': standalone GUI command ran without {output}
      - 'cancelled': command exited non-zero or produced empty output
    """
    uses_output = "{output}" in template
    if uses_output:
        quoted = shlex.quote(str(out_path)) if platform.system() != "Windows" else f'"{out_path}"'
        rendered = template.replace("{output}", quoted)
    else:
        rendered = template

    res = subprocess.run(
        rendered,
        shell=True,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        check=False,
    )
    if uses_output:
        if out_path.is_file() and out_path.stat().st_size > 0:
            return "captured"
        if res.returncode != 0 and res.stderr.strip():
            raise RuntimeError(res.stderr.strip())
        return "cancelled"
    if res.returncode != 0 and res.stderr.strip():
        raise RuntimeError(res.stderr.strip())
    return "launched"


def capture_linux_wayland(mode: str, out_path: Path) -> Optional[bool]:
    """Return True if captured, False if cancelled by user, None if Wayland tools missing."""
    grim = shutil.which("grim")
    if not grim:
        return None

    if mode == "region":
        slurp = shutil.which("slurp")
        if not slurp:
            raise RuntimeError("区域截图需要安装 slurp")
        sel = subprocess.run(
            [slurp],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
        )
        geometry = sel.stdout.strip()
        if sel.returncode != 0 or not geometry:
            if sel.stderr.strip() and "selection cancelled" not in sel.stderr.lower():
                raise RuntimeError(sel.stderr.strip())
            return False
        res = subprocess.run(
            [grim, "-g", geometry, str(out_path)],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
            timeout=15,
        )
        if res.returncode != 0:
            raise RuntimeError(res.stderr.strip() or "grim 区域截图失败")
        return True

    if mode == "window":
        geometry = hyprland_active_window_geometry()
        if not geometry:
            if shutil.which("slurp"):
                return capture_linux_wayland("region", out_path)
            raise RuntimeError("无法获取当前活动窗口坐标（仅 Hyprland 支持自动定位）")
        res = subprocess.run(
            [grim, "-g", geometry, str(out_path)],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
            timeout=15,
        )
        if res.returncode != 0:
            raise RuntimeError(res.stderr.strip() or "grim 窗口截图失败")
        return True

    # Fullscreen
    res = subprocess.run(
        [grim, str(out_path)],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        check=False,
        timeout=15,
    )
    if res.returncode != 0:
        raise RuntimeError(res.stderr.strip() or "grim 全屏截图失败")
    return True


def capture_linux_x11(mode: str, out_path: Path) -> bool:
    import_bin = shutil.which("import")
    if not import_bin:
        raise RuntimeError("未找到 grim（Wayland）或 ImageMagick import（X11）截图工具")

    cmd = [import_bin]
    if mode == "full":
        cmd.extend(["-window", "root"])
    elif mode == "window":
        cmd.extend(["-frame"])
    cmd.append(str(out_path))
    res = subprocess.run(
        cmd,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        check=False,
    )
    if res.returncode != 0 or not out_path.is_file():
        return False
    return True


def capture_windows(mode: str, out_path: Path) -> bool:
    if mode == "region":
        subprocess.Popen(
            ["cmd", "/c", "start", "", "ms-screenclip:"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        return False
    ps = (
        "Add-Type -AssemblyName System.Windows.Forms; "
        "Add-Type -AssemblyName System.Drawing; "
        "$bounds = [System.Windows.Forms.SystemInformation]::VirtualScreen; "
        "$bmp = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height; "
        "$g = [System.Drawing.Graphics]::FromImage($bmp); "
        "$g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size); "
        f"$bmp.Save('{out_path}', [System.Drawing.Imaging.ImageFormat]::Png); "
        "$g.Dispose(); $bmp.Dispose()"
    )
    res = subprocess.run(
        ["powershell", "-NoProfile", "-Command", ps],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        check=False,
        timeout=15,
    )
    if res.returncode != 0 or not out_path.is_file():
        raise RuntimeError(res.stderr.strip() or "Windows 全屏截图失败")
    return True


def capture_to_file(mode: str, out_path: Path) -> bool:
    ensure_wayland_env()
    system = platform.system()
    if system == "Linux":
        if os.environ.get("WAYLAND_DISPLAY"):
            res = capture_linux_wayland(mode, out_path)
            if res is not None:
                return res
        return capture_linux_x11(mode, out_path)
    if system == "Windows":
        return capture_windows(mode, out_path)
    raise RuntimeError(f"不支持的操作系统：{system}")


def append_history(data_dir: Path, entry: dict[str, Any]) -> None:
    history_path = data_dir / "history.json"
    records: list[dict[str, Any]] = []
    if history_path.is_file():
        try:
            loaded = json.loads(history_path.read_text(encoding="utf-8"))
            if isinstance(loaded, list):
                records = loaded
        except Exception:
            records = []
    records.insert(0, entry)
    records = records[:MAX_HISTORY_ITEMS]
    data_dir.mkdir(parents=True, exist_ok=True)
    tmp_path = history_path.with_suffix(".json.tmp")
    tmp_path.write_text(json.dumps(records, ensure_ascii=False, indent=2), encoding="utf-8")
    os.replace(tmp_path, history_path)


def mode_label(mode: str) -> str:
    return {
        "region": "区域截图",
        "full": "全屏截图",
        "window": "窗口截图",
    }.get(mode, "截图")


def run_capture(args: argparse.Namespace) -> int:
    data_dir = Path(args.data_dir)
    write_worker_status(data_dir, None)

    ensure_wayland_env()
    wait_for_larj_window_closed(1.2)
    delay_ms = max(0, int(args.delay_ms))
    if delay_ms > 0:
        time.sleep(delay_ms / 1000.0)

    save_dir = Path(os.path.expanduser(args.save_dir))
    prefix = "".join(c for c in args.prefix if c.isalnum() or c in ("-", "_")) or "screenshot"
    timestamp = datetime.now().strftime("%Y%m%d-%H%M%S")

    if args.save_file:
        save_dir.mkdir(parents=True, exist_ok=True)
        out_path = save_dir / f"{prefix}-{timestamp}.png"
        counter = 1
        while out_path.exists():
            out_path = save_dir / f"{prefix}-{timestamp}-{counter}.png"
            counter += 1
        cleanup_temp = False
    else:
        fd, tmp_name = tempfile.mkstemp(prefix="larj-shot-", suffix=".png")
        os.close(fd)
        out_path = Path(tmp_name)
        cleanup_temp = True

    try:
        custom_cmd = (args.custom_command or "").strip()
        if custom_cmd:
            outcome = run_custom_command(custom_cmd, out_path)
            if outcome == "launched":
                return 0
            captured = outcome == "captured"
        else:
            captured = capture_to_file(args.mode, out_path)

        if not captured:
            if out_path.exists():
                out_path.unlink(missing_ok=True)
            send_notification("截图已取消", "未选择有效截图区域", enabled=args.notify)
            return 0

        png_bytes = out_path.read_bytes()
        dims = parse_png_dimensions(png_bytes)
        dim_text = f"{dims[0]}×{dims[1]}" if dims else "PNG"
        size_text = format_size(len(png_bytes))

        copied = False
        clipboard_err: Optional[str] = None
        if args.copy_clipboard:
            try:
                copy_png_to_clipboard(png_bytes)
                copied = True
            except Exception as exc:
                clipboard_err = str(exc)

        if args.save_file:
            append_history(
                data_dir,
                {
                    "id": f"{timestamp}-{int(time.time() * 1000) % 1000}",
                    "path": str(out_path),
                    "filename": out_path.name,
                    "mode": args.mode,
                    "mode_label": mode_label(args.mode),
                    "dimensions": dim_text,
                    "size": size_text,
                    "created_at": datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
                },
            )

        summary_parts = [f"{dim_text} · {size_text}"]
        if copied:
            summary_parts.append("已复制到剪贴板")
        elif clipboard_err:
            summary_parts.append(f"剪贴板失败({clipboard_err})")
        if args.save_file:
            summary_parts.append(f"已保存：{out_path.name}")

        send_notification(
            f"{mode_label(args.mode)}完成",
            " | ".join(summary_parts),
            icon_path=str(out_path) if args.save_file else None,
            enabled=args.notify,
        )
        return 0
    except Exception as exc:
        if out_path.exists() and cleanup_temp:
            out_path.unlink(missing_ok=True)
        write_worker_status(data_dir, str(exc))
        send_notification("截图失败", str(exc), enabled=args.notify)
        print(f"screenshot capture error: {exc}", file=sys.stderr)
        return 1
    finally:
        if cleanup_temp and out_path.exists():
            out_path.unlink(missing_ok=True)


def main() -> int:
    parser = argparse.ArgumentParser(description="Larj detached screenshot worker")
    parser.add_argument("--mode", choices=["region", "full", "window"], default="region")
    parser.add_argument("--delay-ms", type=int, default=350)
    parser.add_argument("--save-dir", default="~/Pictures/Screenshots")
    parser.add_argument("--data-dir", required=True)
    parser.add_argument("--prefix", default="screenshot")
    parser.add_argument("--custom-command", default="")
    parser.add_argument("--save-file", action="store_true")
    parser.add_argument("--copy-clipboard", action="store_true")
    parser.add_argument("--notify", action="store_true")
    return run_capture(parser.parse_args())


if __name__ == "__main__":
    raise SystemExit(main())
