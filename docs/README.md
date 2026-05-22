# Larj Rust Docs

This directory records the current Rust-first direction for Larj.

## Current Direction

Larj Rust is the shared mainline for Windows and Linux. The first cross-platform
milestone targets the core desktop workflow:

- Open a lightweight floating panel.
- Search files quickly.
- Launch configured apps and folders.
- Trigger or toggle the panel from a global shortcut.
- Keep configuration in one Rust-owned format.
- Build distributable binaries for Windows and Linux.

The old Python/PyQt Windows project at `/home/lis/Larj/Larj` is reference
material only. Do not modify it as part of the Rust unification work.

## Documents

- [Universal Rust Design](universal-rust-design.md)
- [Universal Rust Implementation Plan](universal-rust-implementation-plan.md)

Older task-specific design notes are under `docs/superpowers/`.
