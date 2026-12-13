# Carl's fork of ytm-rs

Branch `carl` on top of `upstream/main`. Fork code lives in `src/fork/` and
`locales/en-US/fork.ftl`; upstream files only get the hooks below. Keep this
list current: it is the merge checklist.

| Upstream file | Hook |
|---|---|
| src/main.rs | `mod fork;` |
| src/ui/mod.rs | `updatable()` returns false when `fork::NO_SELF_UPDATE` |
