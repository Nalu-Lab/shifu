# Managed build caches

Developer builds reuse one cache per worktree/component. Defaults are an 8 GiB reclaimable-cache budget and 3 idle days. Active, current, unverified and source-containing directories remain protected; this is not a hard disk quota. Failed builds retain their own diagnostics while applying the same budget to older inactive caches. Source, installed applications, frozen candidates and installation backups are excluded.

```sh
npm --prefix app run build:desktop -- --debug
python3 scripts/build-cache.py run --kind cli -- cargo test --locked
python3 scripts/build-cache.py run --kind desktop -- cargo check --locked --manifest-path app/src-tauri/Cargo.toml
python3 scripts/build-cache.py plan
```

Only `prune --apply` explicitly applies the displayed cleanup plan; builds also reclaim eligible caches on exit. Legacy target directories are not automatically managed. Use the managed desktop entry rather than invoking `tauri build` directly. Test, candidate and backup app bundles belong beneath `.noindex` directories, so they do not add development copies to application search.

For `run`, the budget and idle time can only be lowered. Larger values are capped independently at 8 GiB and 3 days, with the effective settings printed to stderr. Manual `plan` and `prune` still accept custom values.

After acceptance and merge, save any needed evidence or candidates outside the cache before retiring a worktree. Once Git no longer lists its source and both the source path and its Git registration are gone, the next build or applied prune reclaims its eligible caches first (`retired-worktree`). A PR status alone does not trigger cleanup. Run `plan` from a remaining checkout to preview all removals.

开发构建默认按8 GiB预算、闲置3天回收受管缓存；构建失败也执行相同预算，保留本次诊断。活跃或不能核实的目录保留，旧 target 不自动纳管。正式App、源码和冻结交付不在回收范围内。测试、候选及备份App统一放在 `.noindex` 父目录。

`run` 允许调低回收阈值。超出上限的参数分别压回 8 GiB 和 3 天，并提示实际生效值。手动 `plan` 和 `prune` 仍可自定义。合并、验收后先另存证据和候选程序，再按原流程移除工作区。只有源码路径和 Git 登记目录均已消失、工作区列表也不再包含原路径时，下次构建或执行回收才会优先处理其闲置缓存。仅合并 PR 不触发清理。
