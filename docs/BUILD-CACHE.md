# Managed build caches

Developer builds reuse one cache per worktree/component. Defaults are an 8 GiB reclaimable-cache budget and 3 idle days. Active, current, unverified and source-containing directories remain protected; this is not a hard disk quota. Failed builds retain their own diagnostics while applying the same budget to older inactive caches. Source, installed applications, frozen candidates and installation backups are excluded.

```sh
npm --prefix app run build:desktop -- --debug
scripts/dev/isolated-test.sh cargo test --locked
scripts/dev/isolated-test.sh cargo check --locked --all-targets --manifest-path app/src-tauri/Cargo.toml
scripts/dev/isolated-test.sh cargo test --locked --manifest-path remote/Cargo.toml
scripts/dev/isolated-test.sh scripts/dev/clippy.sh
python3 scripts/build-cache.py path --kind cli
python3 scripts/build-cache.py plan
```

In this Git checkout, the isolation script routes direct `cargo test`, `cargo check` and `cargo clippy` commands and the pinned Clippy script through the same cache as other builds. Run from the package directory or pass its `--manifest-path`. The three packages are the CLI at the root, the desktop app in `app/src-tauri` and the relay in `remote`. An isolated check has an hour, like a desktop build. Inspect `path --kind cli` (or `desktop`, `remote`) for a built test helper instead of assuming a local `target/debug`.

These isolated checks keep line information for backtraces and skip incremental compilation by default. This trades some rebuild speed after source edits for less disk use. For a debugger set `CARGO_PROFILE_DEV_DEBUG=full`. For incremental compilation set `CARGO_PROFILE_DEV_INCREMENTAL=true`.

The wrapper leaves output locations to Cargo when you specify a target directory, pass `--config`, or have a `config` or `config.toml` in Cargo's search path. This includes files that only configure a registry. Commands wrapped in `env` or a shell and Cargo outside the isolation script also keep their original behavior. To opt in explicitly, put the cache manager outside isolation, for example `python3 scripts/build-cache.py run --kind cli --timeout-seconds 5400 -- scripts/dev/isolated-test.sh cargo test --locked`. To run the smoke helper tests with a custom target, pass that directory in `CARGO_TARGET_DIR`.

Run the cache regression suite with `scripts/dev/isolated-test.sh python3 tests/test_build_cache.py`. When every cache is recent, still has a worktree and fits the budget, an automatic check skips the machine-wide open-file scan. Manual previews still check open files. Reclamation still checks each candidate again under its lock.

Only `prune --apply` explicitly applies the displayed cleanup plan; builds also reclaim eligible caches on exit. Legacy target directories are not automatically managed. Use the managed desktop entry rather than invoking `tauri build` directly. Test, candidate and backup app bundles belong beneath `.noindex` directories, so they do not add development copies to application search.

For `run`, the budget and idle time can only be lowered. Larger values are capped independently at 8 GiB and 3 days, with the effective settings printed to stderr. Manual `plan` and `prune` still accept custom values.

After acceptance and merge, save any needed evidence or candidates outside the cache before retiring a worktree. Once Git no longer lists its source and both the source path and its Git registration are gone, the next build or applied prune reclaims its eligible caches first (`retired-worktree`). A PR status alone does not trigger cleanup. Run `plan` from a remaining checkout to preview all removals.

开发构建默认按8 GiB预算、闲置3天回收受管缓存；构建失败也执行相同预算，保留本次诊断。活跃或不能核实的目录保留，旧 target 不自动纳管。正式App、源码和冻结交付不在回收范围内。测试、候选及备份App统一放在 `.noindex` 父目录。

在 Git 工作区用上面的隔离命令运行测试、检查和 Clippy 时，三个组件各自复用受管缓存，默认保留回溯行号、关闭增量编译，超时为 1 小时。需要调试变量时可设 `CARGO_PROFILE_DEV_DEBUG=full`，需要增量编译时可设 `CARGO_PROFILE_DEV_INCREMENTAL=true`。缓存都在预算内且没有过期或已撤销的工作区时，自动检查跳过全机文件占用扫描。手动预览和实际回收仍会检查占用。

指定输出位置、传入 `--config`、套用 `env` 或 shell、直接运行 Cargo，均沿用原先行为。Cargo 搜索路径中有 `config` 或 `config.toml` 时，即使只配置了镜像源，也沿用原先行为。此时可按上面的例子在隔离脚本外显式调用缓存管理器。用自定义目录运行 smoke helper 测试时，通过 `CARGO_TARGET_DIR` 指定该目录。

`run` 允许调低回收阈值。超出上限的参数分别压回 8 GiB 和 3 天，并提示实际生效值。手动 `plan` 和 `prune` 仍可自定义。合并、验收后先另存证据和候选程序，再按原流程移除工作区。只有源码路径和 Git 登记目录均已消失、工作区列表也不再包含原路径时，下次构建或执行回收才会优先处理其闲置缓存。仅合并 PR 不触发清理。
