//! The Store and what was added.

use crate::aether_settings::model::kinds::{act, Act, Item, item, keep, Kind, Page, t};

pub(crate) fn page_addons() -> Page {
    Page {
        id: "addons",
        icon: '\u{E719}',
        tint: (86, 156, 214),
        section: 1,
        title: "Store & Add-ons",
        subtitle: "Discover themes, icon packs, widgets, and automation rules — offline-first and sandboxed",
        items: addon_items(),
    }
}

/// Rows of Add-ons: master toggle, grouped built-in modules with clear purpose/permissions/resources,
/// and connected external IPC programs with placement permissions & Remove button.
pub fn addon_items() -> Vec<Item> {
    use aether_shell_core::addons::{addon_store, Extra};
    let safe_on = aether_shell_core::addons::is_safe_mode();
    let store = crate::aether_settings::model::store::Store::new();
    let cur_icons = store.get("shell", "iconpack").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Windows / Theme default".into());
    let cur_cursors = store.get("shell", "cursorpack").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Windows / Theme default".into());
    let cur_font = store.get("shell", "uifont").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Segoe UI Variable (Default)".into());
    let installed = addon_store::list_installed_in(&addon_store::addons_root());
    let mut v = vec![
        act(
            Act::Parity("open_aether_store"),
            "Open AetherRS Store (Preview \u{00B7} In Development)",
            "Launch the standalone AetherRS Store app to browse themes, icons, cursors, widgets, and notch styles",
        )
        .i('\u{E719}')
        .g("AetherRS Store"),
        act(
            Act::OpenPage("themes"),
            "Active personalization packs",
            keep(&format!("Icons: {cur_icons} \u{00B7} Pointers: {cur_cursors} \u{00B7} Font: {cur_font}")),
        )
        .i('\u{E771}')
        .g("Active personalization"),
        act(
            Act::ConvertIconTheme,
            "Add icon pack from folder (SVG/PNG)",
            "Import any local icon theme folder into an installable .aetherpack with author & license info",
        )
        .i('\u{E74C}')
        .g("Active personalization"),
        act(
            Act::ResetThemeDefault,
            "Reset personalization to default",
            "Restores clean default theme, icon pack, cursor pack, and colors (keeps a backup)",
        )
        .i('\u{E777}')
        .g("Active personalization"),
        act(
            Act::StoreInstallFile,
            "Install local package (.aetheraddon)",
            "Verifies SHA-256 hashes, path safety, license metadata, and revocation list before installing (works 100% offline)",
        )
        .i('\u{E896}')
        .g("Store — Install & Discover"),
    ];
    for (i, c) in addon_store::STORE_CATALOG.iter().enumerate() {
        let is_inst = installed.iter().any(|(m, _)| m.id.eq_ignore_ascii_case(c.id) || m.name.eq_ignore_ascii_case(c.name));
        let desc = format!(
            "{}{} \u{00B7} {} \u{00B7} {} \u{00B7} {} \u{00B7} {}",
            if is_inst { "[Installed] " } else { "" },
            c.category.label(),
            c.kind.label(),
            c.author,
            c.license,
            c.summary
        );
        v.push(
            act(Act::StoreInstallCatalog(i), keep(c.name), keep(&desc))
                .i(match c.category {
                    addon_store::AddonCategory::GlobalTheme => '\u{E771}',
                    addon_store::AddonCategory::IconTheme => '\u{E74C}',
                    addon_store::AddonCategory::CursorTheme => '\u{E8B0}',
                    addon_store::AddonCategory::SoundTheme => '\u{E767}',
                    addon_store::AddonCategory::WidgetPack => '\u{EA86}',
                    addon_store::AddonCategory::RulesPack => '\u{E945}',
                    addon_store::AddonCategory::AddonProgram => '\u{E756}',
                })
                .g("Store — Install & Discover"),
        );
    }

    // X9: Data-only "If X, then Y" automation rules (zero code execution).
    let rules = addon_store::load_rules(&addon_store::rules_path());
    for (i, r) in rules.iter().enumerate() {
        let state = if r.enabled { "Active" } else { "Off" };
        let desc = format!(
            "{} \u{00B7} {} \u{2192} {}",
            crate::lang::tr(state),
            crate::lang::tr(&r.trigger.human_label()),
            crate::lang::tr(&r.action.human_label())
        );
        v.push(
            act(Act::RuleToggle(i), keep(&r.name), keep(&desc))
                .i('\u{E945}')
                .g("Automation rules (If X \u{2192} Y)"),
        );
    }

    // X4: Installed .aetheraddon packages with Rollback, Report, and Clean Uninstall.
    if installed.is_empty() {
        v.push(
            act(
                Act::Tell,
                "No .aetheraddon packages installed yet",
                "Install a local .aetheraddon package above or create one with `aether addon new` and `aether addon pack`.",
            )
            .i('\u{E7B8}')
            .g("Installed packages"),
        );
    } else {
        for (i, (m, has_rb)) in installed.iter().enumerate() {
            let desc = format!(
                "v{} \u{00B7} {} \u{00B7} {} \u{00B7} {} \u{00B7} {}",
                m.version,
                m.category.label(),
                m.kind.label(),
                m.author,
                m.license
            );
            v.push(
                act(Act::StoreUninstallPkg(i), keep(&m.name), keep(&desc))
                    .i('\u{E74D}')
                    .g("Installed packages"),
            );
            if *has_rb {
                v.push(
                    act(
                        Act::StoreRollbackPkg(i),
                        keep(&format!("Roll back {}", m.name)),
                        "Restores the previous installed version of this package",
                    )
                    .i('\u{E7A7}')
                    .g("Installed packages"),
                );
            }
            v.push(
                act(
                    Act::StoreReportPkg(i),
                    keep(&format!("Report {}", m.name)),
                    "Opens a GitHub issue report page in your browser without sending any personal data",
                )
                .i('\u{E7BA}')
                .g("Installed packages"),
            );
        }
    }

    // X10 & X5: Safety net, circuit breaker, Safe Mode, and AppContainer containment probe.
    v.push(
        act(
            Act::AddonSafeModeToggle,
            "Add-ons Safe Mode",
            if safe_on {
                "Active: all external add-ons are paused (0 processes, 0 IPC). Click to resume normal operation"
            } else {
                "Off: click to pause all external add-ons immediately without uninstalling them (also available via aethershell --safe-mode)"
            },
        )
        .i('\u{E72E}')
        .g("Safety net & permissions"),
    );
    v.push(
        t(
            "addons",
            "on",
            "External live info add-ons",
            "Allows external programs to publish v1/v2 widgets and Notch cards over local IPC (rate limited to 60 msgs / 10 s, circuit breaker trips at 3 errors / 5 min)",
            true,
        )
        .i('\u{EA86}')
        .g("Safety net & permissions"),
    );
    v.push(
        act(
            Act::AddonSandboxProbe,
            "AppContainer sandbox check (Stage 2)",
            "Verifies whether Windows AppContainer profile isolation is available on this PC for optional external program add-ons",
        )
        .i('\u{EA18}')
        .g("Safety net & permissions"),
    );

    for m in aether_shell_core::addons::BUILTIN_MODULES {
        v.push(act(Act::OpenPage(m.page), m.title, m.desc).i(m.icon).g(m.category));
    }
    let all = aether_shell_core::addons::programs(&aether_shell_core::addons::file());
    if all.is_empty() {
        v.push(
            act(
                Act::Tell,
                "No external add-on connected yet",
                "When a compatible program sends a widget or Notch live card over \\\\.\\pipe\\aether-widgets or \\\\.\\pipe\\aether-island, it appears here with granular permissions and a Remove button.",
            )
            .i('\u{E946}')
            .g("Connected external add-ons"),
        );
    } else {
        for (i, p) in all.iter().enumerate() {
            v.push(
                item("addons", keep(&p.key()), keep(&p.name), keep(&p.path), Kind::Choice { def: "1", opts: aether_shell_core::addons::CHOICES })
                    .i('\u{E71D}')
                    .g("Connected external add-ons")
                    .req("addons", "on", "1", "1"),
            );
            for (what, icon, title, desc) in [
                (Extra::Links, '\u{E71B}', "Its links open", "A click on its widget or card opens a web page, a page of Settings, or a program"),
                (Extra::Alerts, '\u{EA8F}', "It announces its news", "The notch opens for a moment when something new arrives. Without it the card is just there"),
            ] {
                v.push(t("addons", keep(&what.key(p)), title, desc, true).i(icon).g("Connected external add-ons").req("addons", keep(&p.key()), "!0", "1"));
            }
            v.push(
                act(Act::AddonRemove(i), keep(&format!("Remove {}", p.name)), "Forgets this add-on from AetherRS and removes its permission entry (does not uninstall the program)")
                    .i('\u{E74D}')
                    .g("Connected external add-ons"),
            );
        }
    }
    v
}
