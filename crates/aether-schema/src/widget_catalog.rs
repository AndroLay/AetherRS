//! Built-in desktop widget catalog metadata shared between Settings and Desktop Studio / Shell.

use aether_widget_sdk::WidgetSize;

/// Built-in widget catalog metadata.
pub struct BuiltinWidgetDef {
    pub id: &'static str,
    pub label: &'static str,
    pub default_enabled: bool,
    pub size: WidgetSize,
    pub cat: Cat,
    pub glyph: u16,
    pub desc: &'static str,
}

/// Gallery sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cat {
    Clock,
    Calendar,
    System,
    Work,
    Media,
    World,
}

pub const BUILTIN_WIDGETS: &[BuiltinWidgetDef] = &[
    BuiltinWidgetDef { id: "clock", label: "Digital Clock", default_enabled: false, size: WidgetSize::Custom(300, 142), cat: Cat::Clock, glyph: 0xE823, desc: "Time, date and time zone" },
    BuiltinWidgetDef { id: "flipclock", label: "Flip Clock", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Clock, glyph: 0xE823, desc: "Split-flap clock with optional seconds" },
    BuiltinWidgetDef { id: "analog", label: "Analog Clock", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Clock, glyph: 0xE917, desc: "A clock face with a second hand" },
    BuiltinWidgetDef { id: "worldclock", label: "World Clocks", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Clock, glyph: 0xE909, desc: "Four cities at a glance" },
    BuiltinWidgetDef { id: "timer", label: "Focus Timer", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Clock, glyph: 0xE916, desc: "Start and pause a focus session" },
    BuiltinWidgetDef { id: "calendar", label: "Monthly Calendar", default_enabled: true, size: WidgetSize::Custom(300, 234), cat: Cat::Calendar, glyph: 0xE787, desc: "The whole month" },
    BuiltinWidgetDef { id: "today", label: "Today", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Calendar, glyph: 0xE8BF, desc: "Date and your next event" },
    BuiltinWidgetDef { id: "week", label: "This Week", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Calendar, glyph: 0xE8C0, desc: "The next seven days" },
    BuiltinWidgetDef { id: "agenda", label: "Upcoming Agenda", default_enabled: false, size: WidgetSize::Custom(316, 214), cat: Cat::Calendar, glyph: 0xE8FD, desc: "Events from your calendars" },
    BuiltinWidgetDef { id: "nextup", label: "Up Next", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Calendar, glyph: 0xE121, desc: "Time until your next event" },
    BuiltinWidgetDef { id: "year", label: "Year Progress", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Calendar, glyph: 0xE9D2, desc: "One dot for every day" },
    BuiltinWidgetDef { id: "system", label: "System Monitor", default_enabled: true, size: WidgetSize::Custom(300, 138), cat: Cat::System, glyph: 0xE9D9, desc: "CPU, memory and GPU" },
    BuiltinWidgetDef { id: "cpu", label: "CPU", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xE950, desc: "Processor load with a graph" },
    BuiltinWidgetDef { id: "memory", label: "Memory", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xEEA0, desc: "Memory use with a graph" },
    BuiltinWidgetDef { id: "gpu", label: "GPU", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xE7F4, desc: "Graphics load with a graph" },
    BuiltinWidgetDef { id: "topapps", label: "Busiest Apps", default_enabled: false, size: WidgetSize::Custom(300, 180), cat: Cat::System, glyph: 0xE9D9, desc: "What uses the processor and memory most" },
    BuiltinWidgetDef { id: "network", label: "Network", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::System, glyph: 0xEC05, desc: "Download and upload speed" },
    BuiltinWidgetDef { id: "storage", label: "Storage", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::System, glyph: 0xEDA2, desc: "Free space on your disks" },
    BuiltinWidgetDef { id: "battery", label: "Battery & Power", default_enabled: false, size: WidgetSize::Custom(280, 132), cat: Cat::System, glyph: 0xE83F, desc: "Charge level and power state" },
    BuiltinWidgetDef { id: "batteryring", label: "Battery Ring", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xEBA6, desc: "Charge as a ring" },
    BuiltinWidgetDef { id: "pc", label: "This PC", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::System, glyph: 0xE977, desc: "Time since the last restart" },
    BuiltinWidgetDef { id: "devinfo", label: "Developer Info", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::System, glyph: 0xE943, desc: "OS build, load and quick tools" },
    BuiltinWidgetDef { id: "todo", label: "To Do", default_enabled: false, size: WidgetSize::Custom(316, 214), cat: Cat::Work, glyph: 0xE73A, desc: "Tick tasks off on the desktop" },
    BuiltinWidgetDef { id: "search", label: "Quick Search", default_enabled: false, size: WidgetSize::Custom(316, 68), cat: Cat::Work, glyph: 0xE721, desc: "Search apps, files and settings" },
    BuiltinWidgetDef { id: "notes", label: "Quick Notes", default_enabled: false, size: WidgetSize::Custom(300, 186), cat: Cat::Work, glyph: 0xE70B, desc: "The notes from the notch" },
    BuiltinWidgetDef { id: "sticky", label: "Sticky Note", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Work, glyph: 0xE70F, desc: "One yellow note" },
    BuiltinWidgetDef { id: "shortcuts", label: "Quick Launch", default_enabled: false, size: WidgetSize::Custom(300, 152), cat: Cat::Work, glyph: 0xE71D, desc: "Buttons for AetherRS tools" },
    BuiltinWidgetDef { id: "folders", label: "Folders", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Work, glyph: 0xE8B7, desc: "Jump to your folders" },
    BuiltinWidgetDef { id: "recent", label: "Recent Files", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Work, glyph: 0xE81C, desc: "The last files you opened" },
    BuiltinWidgetDef { id: "bin", label: "Recycle Bin", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Work, glyph: 0xE74D, desc: "How full the bin is" },
    BuiltinWidgetDef { id: "notifs", label: "Notifications", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Work, glyph: 0xEA8F, desc: "The three latest" },
    BuiltinWidgetDef { id: "media", label: "Now Playing", default_enabled: false, size: WidgetSize::Custom(316, 154), cat: Cat::Media, glyph: 0xE8D6, desc: "Song, lyrics and controls" },
    BuiltinWidgetDef { id: "mini", label: "Mini Player", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Media, glyph: 0xE768, desc: "Cover art with one button" },
    BuiltinWidgetDef { id: "photo", label: "Photos", default_enabled: false, size: WidgetSize::Custom(316, 316), cat: Cat::Media, glyph: 0xE8B9, desc: "Pictures from your folder" },
    BuiltinWidgetDef { id: "sound", label: "Sound", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::Media, glyph: 0xE767, desc: "Volume and mute" },
    BuiltinWidgetDef { id: "toggles", label: "Quick Controls", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::Media, glyph: 0xE713, desc: "Wi-Fi, Bluetooth, night light, dark mode" },
    BuiltinWidgetDef { id: "weather", label: "Weather", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE753, desc: "Now and the next five days" },
    BuiltinWidgetDef { id: "news", label: "News", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE900, desc: "Headlines from a source you choose" },
    BuiltinWidgetDef { id: "stocks", label: "Markets", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE9D2, desc: "Stocks, indexes, currencies or crypto" },
    BuiltinWidgetDef { id: "sports", label: "Sports", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE805, desc: "Scores and upcoming games" },
    BuiltinWidgetDef { id: "moon", label: "Moon Phase", default_enabled: false, size: WidgetSize::Custom(150, 150), cat: Cat::World, glyph: 0xE708, desc: "Tonight's moon" },
    BuiltinWidgetDef { id: "quote", label: "Daily Thought", default_enabled: false, size: WidgetSize::Custom(316, 150), cat: Cat::World, glyph: 0xE8BD, desc: "A short line every day" },
];

pub const BUILTIN_IDS: &[&str] = &[
    "clock", "flipclock", "analog", "worldclock", "timer", "calendar", "today", "week", "agenda",
    "nextup", "year", "system", "cpu", "memory", "gpu", "topapps", "network", "storage", "battery",
    "batteryring", "pc", "devinfo", "todo", "search", "notes", "sticky", "shortcuts", "folders",
    "recent", "bin", "notifs", "media", "mini", "photo", "sound", "toggles", "weather", "news",
    "stocks", "sports", "moon", "quote",
];
