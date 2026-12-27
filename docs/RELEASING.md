# Making a release

For maintainers. AetherRS is in beta: versions are `0.x.y` until it has proved itself in daily use.

- `0.x.0`: something new. `0.x.y`: only fixes.
- Settings and files people made themselves must survive every update.

## Steps

1. **Everything is tested**, including installing over the last release and removing it again.
   - Run the full CI gate locally:
     ```powershell
     cargo test --workspace --no-fail-fast --tests
     cargo clippy --workspace --all-targets -- -A clippy::all -D clippy::correctness -D clippy::suspicious
     ```
   - Run the repeatable headless VMware release checklist (`V28`: silent install, 3-sample shell RAM & version check, compact Settings & `R3` fast exit, core app screenshots, `aether addon` CLI & AppContainer probe, `V35` universal Open With in `AetherRS only`, and `V5` clean silent uninstall with zero crash log) against the packed installer.
2. **The version** in `Cargo.toml` (`[workspace.package]`), then `cargo check` so that `Cargo.lock` follows.
3. **`CHANGELOG.md`**: give `[Unreleased]` the version and the date, and start a new empty `[Unreleased]`.
4. **`docs/releases/v0.x.y.md`**: the text people see on the release page. Short: what is new, what is known not to work,
   how to go back. Without this file the release can't be built.
5. Commit as `release: AetherRS 0.x.y`, wait for the checks on GitHub, then tag that commit:

   ```powershell
   git tag -a v0.x.y -m "AetherRS 0.x.y"
   git push origin v0.x.y
   ```

6. GitHub builds the installer and prepares the release **as a draft**. Download it, install it on a clean virtual
   machine, compare the checksum, and only then press **Publish**.
7. `packaging/`: the new version, address, and checksum for winget and Scoop.

A published release is never changed. Something is wrong with it? Make the next one.
