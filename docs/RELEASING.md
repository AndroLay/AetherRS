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
   machine, compare the checksum.
7. **Sign it, then publish.** `.\scripts\sign-release.ps1 -Tag v0.x.y -Key <your key file>` adds `SHA256SUMS.sig` to the
   draft. Only then press **Publish**. See "The key for updates".
8. **Keep the symbols.** Download `symbols-x64` and `symbols-arm64` from the same run into `local/symbols/`, because GitHub
   deletes them after 90 days: `gh run download <run> -p "symbols-*" -D local/symbols`. Never attach them to the release.
9. `packaging/`: the new version, address, and checksum for winget and Scoop.

## The key for updates

An installed AetherRS takes an update only when the maintainer has signed it, so a stolen GitHub account is not enough
to send people something else. GitHub never sees the private key.

Once:

1. `.\scripts\sign-release.ps1 -NewKey <file outside the project>`, for example on a USB stick. It prints the public key.
2. Make a second key the same way and keep it somewhere else. It is for the day the first one is lost.
3. On GitHub, under Settings > Secrets and variables > Actions > Variables: `AETHER_PUBKEY_K1_HEX` and
   `AETHER_PUBKEY_K2_HEX` with the two public keys.

**From the first release that was built with these variables, every release needs `SHA256SUMS.sig`.** Without it the
installed programs refuse the update. The same is true for the lists the Store reads from GitHub: each needs a `.sig` next
to it, made with `aether sign <file> <key file>`. If both keys are lost, people have to install the next version by hand.

## Reading a crash

Every program writes one line into `logs\crash.log` when it ends by a fault:

- `panic at src\...\tabs.rs:40:9`: the place in the code is there already.
- `exception 0xC0000005 rva=0x1A3F40 in aethershell.exe`: the place in that file. If it names a library of Windows or of
  somebody else, look at `own=` instead: the places in our own program that led there, the nearest first.

The symbols of that very build turn such a number into a function and a line: unpack them, then open the program from the
same folder in WinDbg.

```powershell
windbgx -z aethershell.exe -y .
```

- An address: `.lines -e; ln aethershell+0x1A3F40`
- A frozen shell: open `logs\frozen.dmp` instead of the program, then `~*k`

`scripts/pack-installer.ps1` keeps the symbols of installers made on your own PC in `local/symbols/`.

A published release is never changed. Something is wrong with it? Make the next one.
