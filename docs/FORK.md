# Fork hooks

Fork logic lives in `src/fork/`. Upstream files get only these hooks.

| File | Hook | Feature |
| --- | --- | --- |
| `src/main.rs` | `mod fork;` | fork module root |
| `src/ui/mod.rs` | `Page::Replay` variant, `fork: ForkState` field on `App`, `fork_listen_tick()` (called after `sync_scrobbles`), flush in `on_exit`, `replay` deep link, `fork_kit` re-exports | Replay |
| `src/ui/pages.rs` | `Page::Replay` dispatch arm; `page_title`, `section_label`, `settings_card`, `setting_row`, `divider`, `toggle` widened to `pub(crate)` | Replay |
| `src/ui/shell.rs` | sidebar `nav(...)` row for Replay | Replay |
