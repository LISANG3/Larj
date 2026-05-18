# Linux Neutral Panel Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn Larj-rust into a Linux-neutral Chinese launcher panel with Python-version-style idle state, search-result state, stable egui IDs, and optional compositor integration.

**Architecture:** Keep UI state decisions testable in small helper modules. Extend config for window placement and compositor integration, add a compositor module that detects optional Hyprland capability without making it required, and refactor `ui.rs` to render either idle app grid or search results.

**Tech Stack:** Rust 2021, eframe/egui, serde/toml, std::process for optional compositor commands, existing cargo test suite.

---

## File Structure

- Modify `src/config.rs`: add `WindowPlacement` and `CompositorIntegration` config enums.
- Create `src/panel_state.rs`: testable state machine for idle/search mode and stable widget ID helpers.
- Create `src/compositor.rs`: optional Linux compositor detection and Hyprland JSON parsing helpers.
- Modify `src/lib.rs`: export new modules.
- Modify `src/ui.rs`: render Chinese idle/search states, app grid, result list, stable IDs, and optional compositor hook.
- Modify `README.md`: document Linux-neutral behavior and optional Hyprland enhancement.

## Task 1: Config Extensions

**Files:**
- Modify: `src/config.rs`

- [ ] **Step 1: Write failing tests**

Add tests that assert default config includes:

```rust
assert_eq!(settings.window.placement, WindowPlacement::Auto);
assert_eq!(
    settings.window.compositor_integration,
    CompositorIntegration::Auto
);
```

- [ ] **Step 2: Run RED**

Run:

```bash
cargo test config::tests -- --nocapture
```

Expected: FAIL because the new enums and fields do not exist.

- [ ] **Step 3: Implement config**

Add:

```rust
pub enum WindowPlacement { Auto, Center, Mouse }
pub enum CompositorIntegration { Auto, None, Hyprland }
```

and fields on `WindowSettings`.

- [ ] **Step 4: Run GREEN**

Run:

```bash
cargo test config::tests -- --nocapture
```

Expected: PASS.

## Task 2: Panel State and Stable IDs

**Files:**
- Create: `src/panel_state.rs`
- Modify: `src/lib.rs`

- [ ] **Step 1: Write failing tests**

Create tests for:

```rust
assert_eq!(PanelMode::from_query(""), PanelMode::Idle);
assert_eq!(PanelMode::after_submit("abc"), PanelMode::Search);
assert_ne!(file_result_id(0, "/tmp/a"), file_result_id(1, "/tmp/a"));
assert_ne!(app_button_id(0, "same"), app_button_id(1, "same"));
```

- [ ] **Step 2: Run RED**

Run:

```bash
cargo test panel_state::tests -- --nocapture
```

Expected: FAIL because module is missing.

- [ ] **Step 3: Implement module**

Implement `PanelMode`, `file_result_id`, and `app_button_id`.

- [ ] **Step 4: Run GREEN**

Run:

```bash
cargo test panel_state::tests -- --nocapture
```

Expected: PASS.

## Task 3: Optional Compositor Module

**Files:**
- Create: `src/compositor.rs`
- Modify: `src/lib.rs`

- [ ] **Step 1: Write failing tests**

Create tests for parsing Hyprland cursor JSON and monitor JSON:

```rust
let cursor = parse_cursor_pos(r#"{"x":2366,"y":842}"#).unwrap();
assert_eq!(cursor.x, 2366);
let monitors = parse_monitors(r#"[{"x":1920,"y":0,"width":1920,"height":1080}]"#).unwrap();
assert_eq!(monitors[0].width, 1920);
```

- [ ] **Step 2: Run RED**

Run:

```bash
cargo test compositor::tests -- --nocapture
```

Expected: FAIL because module is missing.

- [ ] **Step 3: Implement parser and no-op integration facade**

Use `serde::Deserialize` to parse JSON. Provide `try_apply_startup_placement(settings)` that returns `Ok(())` when integration is unavailable.

- [ ] **Step 4: Run GREEN**

Run:

```bash
cargo test compositor::tests -- --nocapture
```

Expected: PASS.

## Task 4: UI Refactor

**Files:**
- Modify: `src/ui.rs`

- [ ] **Step 1: Add UI helper tests where practical**

Tests remain in `panel_state`; avoid display-dependent UI tests.

- [ ] **Step 2: Refactor rendering**

Render:

- top search row with Chinese placeholder
- idle app grid when mode is idle
- search results when mode is search
- footer with Chinese hints/status
- stable ID scopes for app and result buttons

- [ ] **Step 3: Run focused tests**

Run:

```bash
cargo test panel_state::tests compositor::tests config::tests -- --nocapture
```

Expected: PASS.

## Task 5: Docs and Full Verification

**Files:**
- Modify: `README.md`

- [ ] **Step 1: Update README**

Document Linux-neutral default behavior and optional Hyprland support.

- [ ] **Step 2: Run verification**

Run:

```bash
cargo fmt -- --check
cargo test
timeout 8s cargo run
```

Expected: format and tests pass. GUI smoke should start under a graphical session; if run in sandbox, use elevated GUI permission.

## Self-Review Notes

- Spec coverage: Chinese UI, idle/search state, stable IDs, config placement, optional Hyprland integration, and Linux-neutral fallback are covered.
- Scope: full settings UI and global hotkeys remain excluded.
- Type consistency: module and function names match planned call sites.
