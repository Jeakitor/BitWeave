# Making a release

GitHub builds the programs. Nothing is public until step 5.

1. Set the version in `bitweave/__init__.py` and `rust/Cargo.toml` (such as `0.2.0`) and run `cargo check` in `rust` and then in `rust/gui`, which updates both `Cargo.lock` files.
2. In `CHANGELOG.md`, give that version its own heading, such as `## 0.2.0 (2027-01-15)`. The text below it becomes the release notes. In `README.md`, change the version and the file names.
3. Commit and push. Wait until the tests on GitHub are green.
4. Tag that commit and push the tag: `git tag v0.2.0`, then `git push origin v0.2.0`.
5. After a few minutes there is a draft on the releases page. Download a file, try it, then press Publish.

macOS jobs are sometimes cancelled because GitHub has no free machine. Then no draft is made. Open the run on the Actions page and choose *Re-run failed jobs*.

If something is wrong, delete the draft and the tag, fix it and start again. Never replace the files of a published release: make a new version.

Do not upload programs built on your own computer. They contain the names of your folders, including your user name.

[release.yml](../../.github/workflows/release.yml) does the work. It also runs, without making a draft, when a push to `main` changes that file, `rust/package.py` or the Rust packages. The programs are then attached to the run for testing.
