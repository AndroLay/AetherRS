//! AetherRS Settings (`aethersettings.exe`): aplikasi pengaturan khusus shell AetherRS.
//! Terpisah dari Settings Windows; hanya membaca/menulis konfigurasi AetherRS lalu meminta shell
//! memuat ulang lewat pesan terdaftar `AetherRS.SettingsChanged`.

mod canvas;
pub mod model;
pub mod ui;

pub use ui::run;
