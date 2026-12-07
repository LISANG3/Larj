#!/usr/bin/env python3
"""Larj Screenshot Plugin — supports keyword search, interactive page, and detached capture."""

from __future__ import annotations

import json
import os
import platform
import subprocess
import sys
from pathlib import Path
from typing import Any

from capture import copy_png_to_clipboard

SCRIPT_DIR = Path(__file__).resolve().parent


def history_file(data_dir: str) -> Path:
    return Path(data_dir) / "history.json"


def last_error_file(data_dir: str) -> Path:
    return Path(data_dir) / "last_error.txt"


def read_last_error(data_dir: str) -> str | None:
    err_path = last_error_file(data_dir)
    if err_path.is_file():
        text = err_path.read_text(encoding="utf-8").strip()
        if text:
            return text
    return None


def load_history(data_dir: str) -> list[dict[str, Any]]:
    path = history_file(data_dir)
    if not path.is_file():
        return []
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(raw, list):
            return []
        return [
            item
            for item in raw
            if isinstance(item, dict) and item.get("path") and Path(item["path"]).is_file()
        ]
    except Exception:
        return []


def save_history(data_dir: str, records: list[dict[str, Any]]) -> None:
    path = history_file(data_dir)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(records, ensure_ascii=False, indent=2), encoding="utf-8")
    os.replace(tmp, path)


def setting_bool(settings: dict[str, Any], key: str, default: bool) -> bool:
    val = settings.get(key, default)
    if isinstance(val, bool):
        return val
    if isinstance(val, str):
        return val.strip().lower() in ("1", "true", "yes", "on")
    return default


def setting_int(settings: dict[str, Any], key: str, default: int) -> int:
    try:
        return int(settings.get(key, default))
    except (TypeError, ValueError):
        return default


def setting_str(settings: dict[str, Any], key: str, default: str) -> str:
    val = settings.get(key)
    if isinstance(val, str) and val.strip():
        return val.strip()
    return default


def resolve_data_dir(context: dict[str, Any]) -> str:
    raw = context.get("data_dir") or str(SCRIPT_DIR / ".data")
    return str(Path(raw).resolve())


def spawn_capture_worker(
    data_dir: str,
    settings: dict[str, Any],
    mode: str,
    delay_ms: int,
    copy_clipboard: bool,
    save_file: bool,
) -> None:
    worker_script = str(SCRIPT_DIR / "capture.py")
    save_dir = setting_str(settings, "save_dir", "~/Pictures/Screenshots")
    prefix = setting_str(settings, "filename_prefix", "screenshot")
    notify = setting_bool(settings, "notify", True)
    custom_cmd = ""
    if mode == "region":
        custom_cmd = setting_str(settings, "region_command", "")
    elif mode == "full":
        custom_cmd = setting_str(settings, "full_command", "")

    cmd = [
        sys.executable,
        worker_script,
        "--mode",
        mode,
        "--delay-ms",
        str(max(100, delay_ms)),
        "--save-dir",
        save_dir,
        "--data-dir",
        data_dir,
        "--prefix",
        prefix,
    ]
    if custom_cmd:
        cmd.extend(["--custom-command", custom_cmd])
    if copy_clipboard:
        cmd.append("--copy-clipboard")
    if save_file:
        cmd.append("--save-file")
    if notify:
        cmd.append("--notify")

    log_dir = Path(data_dir)
    log_dir.mkdir(parents=True, exist_ok=True)
    log_file = open(log_dir / "worker.log", "w", encoding="utf-8")

    popen_kwargs: dict[str, Any] = {
        "stdin": subprocess.DEVNULL,
        "stdout": log_file,
        "stderr": log_file,
        "close_fds": True,
    }
    if platform.system() == "Windows":
        popen_kwargs["creationflags"] = 0x00000008 | 0x00000200 | 0x08000000
    else:
        popen_kwargs["start_new_session"] = True

    try:
        subprocess.Popen(cmd, **popen_kwargs)
    finally:
        log_file.close()


def make_history_result_item(entry: dict[str, Any]) -> dict[str, Any]:
    file_path = str(entry["path"])
    parent_dir = str(Path(file_path).parent)
    meta = " · ".join(
        part
        for part in [
            entry.get("mode_label", "截图"),
            entry.get("dimensions", ""),
            entry.get("size", ""),
            entry.get("created_at", ""),
        ]
        if part
    )
    return {
        "id": f"his-{entry.get('id', file_path)}",
        "title": entry.get("filename") or Path(file_path).name,
        "subtitle": meta,
        "badge": "PNG",
        "primary_action": {"type": "open_path", "path": file_path, "close_panel": True},
        "secondary_actions": [
            {
                "id": "copy_img",
                "label": "复制图片到剪贴板",
                "type": "callback",
                "action_id": "copy_image_file",
                "payload": {"path": file_path},
                "close_panel": True,
            },
            {
                "id": "copy_path",
                "label": "复制文件路径",
                "type": "copy",
                "text": file_path,
                "close_panel": True,
            },
            {
                "id": "open_dir",
                "label": "打开所在文件夹",
                "type": "open_path",
                "path": parent_dir,
                "close_panel": True,
            },
            {
                "id": "delete_entry",
                "label": "删除截图文件",
                "type": "callback",
                "action_id": "delete_history_file",
                "payload": {"path": file_path},
                "close_panel": False,
            },
        ],
    }


def handle_query(req: dict[str, Any]) -> dict[str, Any]:
    raw_q = (req.get("query") or "").strip()
    q = raw_q.lower()
    settings = req.get("settings") or {}
    data_dir = resolve_data_dir(req.get("context") or {})
    default_delay = setting_int(settings, "default_delay_ms", 350)

    delay_override_sec = None
    cleaned_num = q.rstrip("s秒").strip()
    if cleaned_num.isdigit():
        delay_override_sec = max(1, min(30, int(cleaned_num)))

    if q in ("his", "history", "历史", "最近"):
        history = load_history(data_dir)
        if not history:
            return {
                "items": [
                    {
                        "id": "empty-his",
                        "title": "暂无截图历史",
                        "subtitle": "打开截图页面执行一次截图后将在此显示",
                        "badge": "历史",
                        "primary_action": {"type": "open_page"},
                    }
                ],
                "status": "暂无截图历史",
            }
        return {
            "items": [make_history_result_item(item) for item in history[:8]],
            "status": f"最近 {len(history)} 张截图",
        }

    if delay_override_sec is not None:
        delay_ms = delay_override_sec * 1000
        return {
            "items": [
                {
                    "id": "delay-region",
                    "title": f"延时 {delay_override_sec} 秒 · 区域截图",
                    "subtitle": "关闭面板并在倒计时后框选屏幕区域",
                    "badge": f"{delay_override_sec}s",
                    "primary_action": {
                        "type": "callback",
                        "action_id": "capture_region",
                        "payload": {"delay_ms": delay_ms},
                        "close_panel": True,
                    },
                },
                {
                    "id": "delay-full",
                    "title": f"延时 {delay_override_sec} 秒 · 全屏截图",
                    "subtitle": "关闭面板并在倒计时后截取整个屏幕",
                    "badge": f"{delay_override_sec}s",
                    "primary_action": {
                        "type": "callback",
                        "action_id": "capture_full",
                        "payload": {"delay_ms": delay_ms},
                        "close_panel": True,
                    },
                },
                {
                    "id": "delay-window",
                    "title": f"延时 {delay_override_sec} 秒 · 当前窗口截图",
                    "subtitle": "关闭面板并在倒计时后截取活动窗口",
                    "badge": f"{delay_override_sec}s",
                    "primary_action": {
                        "type": "callback",
                        "action_id": "capture_window",
                        "payload": {"delay_ms": delay_ms},
                        "close_panel": True,
                    },
                },
            ],
            "status": f"延时 {delay_override_sec} 秒截图",
        }

    candidates = [
        (
            "region 区域 框选 选区",
            {
                "id": "cap-region",
                "title": "区域截图",
                "subtitle": "收起面板后用鼠标框选屏幕区域（slurp + grim / 自定义命令）",
                "badge": "区域",
                "primary_action": {
                    "type": "callback",
                    "action_id": "capture_region",
                    "payload": {"delay_ms": default_delay},
                    "close_panel": True,
                },
                "secondary_actions": [
                    {
                        "id": "region-3s",
                        "label": "延时 3 秒区域截图",
                        "type": "callback",
                        "action_id": "capture_region",
                        "payload": {"delay_ms": 3000},
                        "close_panel": True,
                    }
                ],
            },
        ),
        (
            "full 全屏 屏幕 screen",
            {
                "id": "cap-full",
                "title": "全屏截图",
                "subtitle": "收起面板后立即截取整个屏幕",
                "badge": "全屏",
                "primary_action": {
                    "type": "callback",
                    "action_id": "capture_full",
                    "payload": {"delay_ms": default_delay},
                    "close_panel": True,
                },
                "secondary_actions": [
                    {
                        "id": "full-3s",
                        "label": "延时 3 秒全屏截图",
                        "type": "callback",
                        "action_id": "capture_full",
                        "payload": {"delay_ms": 3000},
                        "close_panel": True,
                    }
                ],
            },
        ),
        (
            "win window 窗口 当前",
            {
                "id": "cap-window",
                "title": "当前窗口截图",
                "subtitle": "收起面板后截取活动窗口（Hyprland）",
                "badge": "窗口",
                "primary_action": {
                    "type": "callback",
                    "action_id": "capture_window",
                    "payload": {"delay_ms": default_delay},
                    "close_panel": True,
                },
            },
        ),
        (
            "page panel 面板 历史 预览",
            {
                "id": "open-studio",
                "title": "打开截图面板与历史预览",
                "subtitle": "查看最近截图缩略图、调整延时和保存选项",
                "badge": "页面",
                "primary_action": {"type": "open_page"},
            },
        ),
    ]

    if not q:
        items = [item for _, item in candidates]
    else:
        items = [item for tags, item in candidates if q in tags or q in item["title"].lower()]
        if not items:
            items = [item for _, item in candidates]

    return {
        "items": items,
        "status": "选择截图模式（可输入数字设置延时秒数，或输入 his 查看历史）",
    }


def build_page(
    data_dir: str,
    settings: dict[str, Any],
    delay_sec: str = "0",
    copy_clipboard: bool | None = None,
    save_file: bool | None = None,
    status: str = "就绪",
    close_panel: bool = False,
    action: dict[str, Any] | None = None,
) -> dict[str, Any]:
    if copy_clipboard is None:
        copy_clipboard = setting_bool(settings, "copy_to_clipboard", True)
    if save_file is None:
        save_file = setting_bool(settings, "save_to_file", True)

    save_dir = os.path.expanduser(setting_str(settings, "save_dir", "~/Pictures/Screenshots"))
    history = load_history(data_dir)
    last_error = read_last_error(data_dir)

    blocks: list[dict[str, Any]] = [
        {
            "type": "row",
            "children": [
                {"type": "button", "id": "capture_region", "label": "区域截图", "style": "primary"},
                {"type": "button", "id": "capture_full", "label": "全屏截图", "style": "secondary"},
                {"type": "button", "id": "capture_window", "label": "当前窗口", "style": "secondary"},
            ],
        },
        {
            "type": "row",
            "children": [
                {
                    "type": "select",
                    "id": "delay_sec",
                    "label": "延时",
                    "value": delay_sec,
                    "options": [
                        ["0", "立即 (自动避开面板)"],
                        ["3", "延时 3 秒"],
                        ["5", "延时 5 秒"],
                        ["10", "延时 10 秒"],
                    ],
                },
                {
                    "type": "toggle",
                    "id": "copy_clipboard",
                    "label": "复制到剪贴板",
                    "value": copy_clipboard,
                },
                {
                    "type": "toggle",
                    "id": "save_file",
                    "label": "保存文件",
                    "value": save_file,
                },
            ],
        },
        {"type": "divider"},
    ]

    if history:
        latest = history[0]
        latest_path = str(latest["path"])
        caption = " · ".join(
            part
            for part in [
                latest.get("filename", ""),
                latest.get("mode_label", ""),
                latest.get("dimensions", ""),
                latest.get("size", ""),
                latest.get("created_at", ""),
            ]
            if part
        )
        blocks.append({"type": "heading", "text": "最新截图预览"})
        blocks.append(
            {
                "type": "image",
                "path": latest_path,
                "caption": caption,
                "max_height": 200.0,
            }
        )
        blocks.append(
            {
                "type": "row",
                "children": [
                    {"type": "button", "id": "copy_latest_image", "label": "复制图片", "style": "primary"},
                    {"type": "button", "id": "open_latest_file", "label": "打开图片", "style": "secondary"},
                    {"type": "button", "id": "open_save_dir", "label": "打开截图目录", "style": "secondary"},
                    {"type": "button", "id": "clear_history", "label": "清空记录", "style": "danger"},
                ],
            }
        )

        if len(history) > 1:
            blocks.append({"type": "divider"})
            blocks.append({"type": "heading", "text": f"最近记录（{len(history)}）"})
            blocks.append(
                {
                    "type": "list",
                    "items": [make_history_result_item(item) for item in history[:8]],
                }
            )
    else:
        blocks.append(
            {
                "type": "text",
                "text": f"点击上方“区域截图”将在收起面板后进入框选模式（可在右上角齿轮配置自定义截图命令）。默认保存目录：{save_dir}",
                "muted": True,
            }
        )
        blocks.append(
            {
                "type": "row",
                "children": [
                    {"type": "button", "id": "open_save_dir", "label": "打开截图目录", "style": "secondary"},
                ],
            }
        )

    resp: dict[str, Any] = {
        "title": "截图工具",
        "subtitle": f"保存目录：{save_dir}",
        "status": status,
        "blocks": blocks,
        "close_panel": close_panel,
    }
    if last_error and not close_panel:
        resp["error"] = f"上次截图出错：{last_error}"
    if action is not None:
        resp["action"] = action
    return resp


def handle_execute(req: dict[str, Any]) -> dict[str, Any]:
    action_id = req.get("action_id") or "capture_region"
    payload = req.get("payload") or {}
    settings = req.get("settings") or {}
    data_dir = resolve_data_dir(req.get("context") or {})

    if action_id in ("capture_region", "capture_full", "capture_window"):
        mode = action_id.replace("capture_", "")
        default_delay = setting_int(settings, "default_delay_ms", 350)
        delay_ms = (
            int(payload.get("delay_ms", default_delay))
            if isinstance(payload, dict)
            else default_delay
        )
        copy_cb = setting_bool(settings, "copy_to_clipboard", True)
        save_file = setting_bool(settings, "save_to_file", True)
        spawn_capture_worker(data_dir, settings, mode, delay_ms, copy_cb, save_file)
        return {"status": "即将开始截图…"}

    if action_id == "copy_image_file":
        file_path = payload.get("path", "") if isinstance(payload, dict) else ""
        if not file_path or not Path(file_path).is_file():
            return {"error": "截图文件不存在"}
        try:
            copy_png_to_clipboard(Path(file_path).read_bytes())
            return {"status": "已复制图片到剪贴板"}
        except Exception as exc:
            return {"error": f"复制图片失败：{exc}"}

    if action_id == "delete_history_file":
        file_path = payload.get("path", "") if isinstance(payload, dict) else ""
        if file_path:
            Path(file_path).unlink(missing_ok=True)
            records = [item for item in load_history(data_dir) if item.get("path") != file_path]
            save_history(data_dir, records)
            return {
                "status": "已删除截图文件",
                "page": build_page(data_dir, settings, status="已删除截图文件"),
            }
        return {"status": "未指定文件"}

    return {"error": f"未知截图动作：{action_id}"}


def handle_page_event(req: dict[str, Any]) -> dict[str, Any]:
    event_id = req.get("event_id") or ""
    form = req.get("form_values") or {}
    settings = req.get("settings") or {}
    data_dir = resolve_data_dir(req.get("context") or {})

    delay_sec = str(form.get("delay_sec", "0"))
    copy_cb = bool(form.get("copy_clipboard", setting_bool(settings, "copy_to_clipboard", True)))
    save_file = bool(form.get("save_file", setting_bool(settings, "save_to_file", True)))

    if event_id in ("capture_region", "capture_full", "capture_window"):
        mode = event_id.replace("capture_", "")
        default_delay = setting_int(settings, "default_delay_ms", 350)
        try:
            sec = int(delay_sec)
        except ValueError:
            sec = 0
        delay_ms = sec * 1000 if sec > 0 else default_delay
        spawn_capture_worker(data_dir, settings, mode, delay_ms, copy_cb, save_file)
        return build_page(
            data_dir,
            settings,
            delay_sec=delay_sec,
            copy_clipboard=copy_cb,
            save_file=save_file,
            status="面板关闭后开始截图…",
            close_panel=True,
        )

    if event_id == "copy_latest_image":
        history = load_history(data_dir)
        if not history:
            return build_page(data_dir, settings, delay_sec, copy_cb, save_file, status="暂无可复制截图")
        try:
            copy_png_to_clipboard(Path(history[0]["path"]).read_bytes())
            return build_page(
                data_dir,
                settings,
                delay_sec,
                copy_cb,
                save_file,
                status="已复制最新截图到剪贴板",
                close_panel=True,
            )
        except Exception as exc:
            resp = build_page(data_dir, settings, delay_sec, copy_cb, save_file, status="复制失败")
            resp["error"] = f"复制图片失败：{exc}"
            return resp

    if event_id == "open_latest_file":
        history = load_history(data_dir)
        if not history:
            return build_page(data_dir, settings, delay_sec, copy_cb, save_file, status="暂无截图")
        return build_page(
            data_dir,
            settings,
            delay_sec,
            copy_cb,
            save_file,
            status="已打开最新截图",
            action={"type": "open_path", "path": str(history[0]["path"]), "close_panel": True},
        )

    if event_id == "open_save_dir":
        save_dir = Path(os.path.expanduser(setting_str(settings, "save_dir", "~/Pictures/Screenshots")))
        save_dir.mkdir(parents=True, exist_ok=True)
        return build_page(
            data_dir,
            settings,
            delay_sec,
            copy_cb,
            save_file,
            status="已打开截图目录",
            action={"type": "open_path", "path": str(save_dir), "close_panel": True},
        )

    if event_id == "clear_history":
        save_history(data_dir, [])
        return build_page(
            data_dir,
            settings,
            delay_sec,
            copy_cb,
            save_file,
            status="已清空历史记录（磁盘图片保留）",
        )

    return build_page(data_dir, settings, delay_sec, copy_cb, save_file)


def main() -> None:
    raw = sys.stdin.read()
    req = json.loads(raw) if raw.strip() else {}
    kind = req.get("type", "query")

    if kind == "query":
        resp = handle_query(req)
    elif kind == "execute":
        resp = handle_execute(req)
    elif kind == "render_page":
        settings = req.get("settings") or {}
        data_dir = resolve_data_dir(req.get("context") or {})
        resp = build_page(data_dir, settings)
    elif kind == "page_event":
        resp = handle_page_event(req)
    else:
        resp = {"status": "ok"}

    print(json.dumps(resp, ensure_ascii=False))


if __name__ == "__main__":
    main()
