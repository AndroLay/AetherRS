//! Settings pages that change Windows itself: power, privacy, Wi-Fi. Nothing here writes to Windows.

use aether_rs::aether_settings::model::{allowed, has_battery, pages, power_index, Kind, LiveChoiceId, PowerValue, BUTTON_OPTS, IDLE_OPTS};
use aether_shell_core::devices::wifi::*;

fn net(name: &str, lock: Lock) -> Net {
    Net { name: name.into(), ssid: name.as_bytes().to_vec(), signal: 50, lock, profile: String::new(), connected: false }
}

#[test]
fn power_values_find_their_label() {
    assert_eq!(IDLE_OPTS[power_index(IDLE_OPTS, Some(600))].1, "10 minutes");
    assert_eq!(IDLE_OPTS[power_index(IDLE_OPTS, Some(0))].1, "Never");
    assert_eq!(BUTTON_OPTS[power_index(BUTTON_OPTS, Some(1))].1, "Sleep");
    // Another program's choice, or no answer: nothing is selected.
    assert_eq!(power_index(IDLE_OPTS, Some(420)), IDLE_OPTS.len());
    assert_eq!(power_index(IDLE_OPTS, None), IDLE_OPTS.len());
}

#[test]
fn battery_rows_need_a_battery() {
    let all = pages();
    let system = all.iter().find(|p| p.id == "system").expect("the page exists");
    let on_battery = |k: &Kind| matches!(k, Kind::LiveChoice { id: LiveChoiceId::Power(PowerValue::SleepBattery | PowerValue::ScreenBattery), .. });
    assert_eq!(system.items.iter().filter(|i| on_battery(&i.kind)).count(), if has_battery() { 2 } else { 0 });
}

#[test]
fn a_missing_privacy_value_means_allowed() {
    assert!(allowed(None));
    assert!(allowed(Some("Allow")));
    assert!(!allowed(Some("Deny")));
    assert!(!allowed(Some("deny ")));
}

#[test]
fn wifi_protection() {
    assert_eq!(lock_of(false, 1), Lock::Open);
    assert_eq!(lock_of(true, 7), Lock::Password { wpa3: false });
    assert_eq!(lock_of(true, 9), Lock::Password { wpa3: true });
    assert_eq!(lock_of(true, 10), Lock::OpenEncrypted);
    assert_eq!(lock_of(true, 6), Lock::Other, "company networks go to Windows");
}

#[test]
fn wifi_passwords() {
    assert!(!password_fits("1234567"));
    assert!(password_fits("12345678"));
    assert!(password_fits(&"a".repeat(63)));
    assert!(password_fits(&"0f".repeat(32)), "the key itself");
    assert!(!password_fits(&"xy".repeat(32)));
    assert!(!password_fits("passwörter"));
}

#[test]
fn wifi_profile() {
    let x = profile_xml(&net("Tom & Jerry <5G>", Lock::Password { wpa3: false }), "a<b>&\"c'12").unwrap();
    assert!(x.contains("<name>Tom &amp; Jerry &lt;5G&gt;</name>"), "{x}");
    assert!(x.contains("<keyMaterial>a&lt;b&gt;&amp;&quot;c&apos;12</keyMaterial>"));
    assert!(x.contains("<authentication>WPA2PSK</authentication>") && x.contains("passPhrase"));
    assert!(x.contains("<hex>546F6D"));
    assert!(profile_xml(&net("n", Lock::Password { wpa3: true }), &"0f".repeat(32)).unwrap().contains("networkKey"));
    let open = profile_xml(&net("Cafe", Lock::Open), "").unwrap();
    assert!(!open.contains("sharedKey") && open.contains("<connectionMode>manual</connectionMode>"));
    assert_eq!(profile_xml(&net("Office", Lock::Other), "x"), None);
}

#[test]
fn one_row_for_each_network() {
    let mut all = Vec::new();
    merge(&mut all, net("Home", Lock::Password { wpa3: false }));
    merge(&mut all, Net { profile: "Home".into(), connected: true, signal: 80, ..net("Home", Lock::Password { wpa3: false }) });
    merge(&mut all, net("Cafe", Lock::Open));
    assert_eq!(all.len(), 2);
    assert!(all[0].connected && all[0].profile == "Home" && all[0].signal == 80);
}

#[test]
fn wrong_password_is_recognised() {
    assert!(is_password_reason(294932)); // PSK mismatch suspected
    assert!(!is_password_reason(0));
    assert!(!is_password_reason(294928)); // the adapter failed
}
