- CI 和发布构建遇到 GitHub 的 macOS 机器一直没空、作业没开始就被取消时，会自动重跑（最多四次），不再显示成失败；真的失败、或已经被新提交取代的运行不会重跑。

---

- When GitHub's macOS machines are all busy and a CI or release job is cancelled before it starts, it is re-run automatically (up to four attempts) instead of ending as a failure. Real failures and runs superseded by a newer commit are not re-run.
