//! `aether-ui`: thin native Direct2D widget kit shared across AetherRS 0.8.0+ applications.
//!
//! Architecture highlights:
//! - Single `ID2D1RenderTarget` drawing surface (`HwndTarget` GPU, `ExternalTarget` for
//!   Media Player's D3D11 video context, and `MemoryTarget` for headless tests).
//! - Zero `RefCell` panics: `AetherWindow` owns app state in `GWLP_USERDATA` and executes
//!   Win32/COM side-effects strictly via a deferred `Effect` queue.
//! - Unified `ThemeTokens` (from `aether-theme`), `ScrollArea` (3 modes, 0% idle CPU),
//!   centralized `IconId` vector paths, `GlassMenu`, and 8-10 core widgets.

#![deny(clippy::undocumented_unsafe_blocks)]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod caption;
#[cfg(feature = "controls")]
pub mod controls;
pub mod dock_picture;
pub mod field;
pub mod focus;
pub mod icons;
pub mod layout;
pub mod render;
pub mod scroll;
#[cfg(feature = "tab-strip")]
pub mod tab_strip;
pub mod theme;
pub mod widgets;
pub mod window;

pub use caption::{
    draw_caption_buttons, draw_caption_buttons_d2d, CaptionButton, CaptionRects, D2DCaptionStyle,
    CAPTION_BTN_W, CAPTION_STRIP_W, CAPTION_TITLE_H,
};
#[cfg(feature = "controls")]
pub use controls::{
    draw_badge, draw_dialog_frame, draw_dropdown_trigger, draw_list_row, draw_section_header,
    draw_toggle, BadgeTone, ControlStyle,
};
pub use field::Field;
pub use icons::IconId;
pub use layout::{GridLayout, HStack, Insets, JustifiedItem, JustifiedRect, Rect, Size, VStack};
pub use render::{Color, DrawCtx, FontSpec, TextAlign, UiSurface};
pub use scroll::{ScrollArea, ScrollMode};
#[cfg(feature = "tab-strip")]
pub use tab_strip::{TabDragPhase, TabDragState, TabSlideAnim, TabStripConfig};
pub use theme::ThemeTokens;
pub use widgets::{
    ButtonKind, FocusState, GlassMenu, MenuEntry, SearchBoxState, SidebarItem, SliderState,
    StepperState,
};
pub use window::{
    AetherApp, CursorKind, Effect, MouseBtn, UiEvent, WindowConfig, WindowCtx, run_window,
};
