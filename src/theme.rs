//! Semantic color palettes for Drift's Dark and Light TUI themes.
//!
//! Instead of hardcoding RGB values inside widget renderers, [`crate::ui`] and
//! [`crate::markdown`] read semantic roles from [`Theme`]. Palettes are derived
//! directly from Drift's original slate + indigo visual language using 24-bit
//! [`Color::Rgb`] values.

use ratatui::style::Color;

/// Active UI color scheme, toggled interactively at runtime via `T`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    /// Deep charcoal canvas (`#0f1115`) with slate surfaces and indigo accents.
    Dark,
    /// Soft off-white canvas (`#f8f9fb`) with white cards and indigo accents.
    Light,
}

impl ThemeMode {
    /// Switch between [`ThemeMode::Dark`] and [`ThemeMode::Light`].
    pub fn toggle(self) -> Self {
        match self {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        }
    }

    /// Short display label rendered in the header theme badge and toast notice.
    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Dark",
            ThemeMode::Light => "Light",
        }
    }
}

/// Resolved semantic colors consumed by the Markdown renderer and TUI widgets.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Full-terminal backdrop color.
    pub canvas: Color,
    /// Default background for cards, input boxes, and modals.
    pub surface: Color,
    /// Highlighted surface color for the selected card and header icon chip.
    pub elevated: Color,
    /// Background fill for fenced Markdown code blocks.
    pub code_bg: Color,
    /// Default border stroke for cards and inactive inputs.
    pub border: Color,
    /// Border stroke for the selected card, focused inputs, and active modals.
    pub border_selected: Color,
    /// Subtle indigo border accent for pinned note cards and code rails.
    pub border_pinned: Color,
    /// Primary note body text color.
    pub text: Color,
    /// High-contrast foreground for headings, bold text, and active editors.
    pub text_strong: Color,
    /// Secondary metadata foreground (relative timestamps, inactive pills).
    pub text_muted: Color,
    /// Tertiary foreground (exact timestamps, placeholders, footer hints).
    pub text_dim: Color,
    /// Primary indigo accent foreground for icons, bullets, and key highlights.
    pub accent: Color,
    /// Solid accent background for active filter pills and modal selections.
    pub accent_bg: Color,
    /// Foreground paired with [`Theme::accent_bg`].
    pub accent_fg: Color,
    /// Subtle pill background for inline `#tag` spans.
    pub tag_bg: Color,
    /// Foreground for inline `#tag` spans and counts inside active pills.
    pub tag_fg: Color,
    /// Background fill for inline `` `code` `` spans.
    pub inline_code_bg: Color,
    /// Foreground color for inline `` `code` `` spans.
    pub inline_code_fg: Color,
    /// Foreground for underlined Markdown links and auto-linked URLs.
    pub link: Color,
    /// Accent color for the `★ Pinned` indicator on note cards.
    pub pin_fg: Color,
    /// Destructive action foreground (used on the `[d]el` card action hint).
    pub danger: Color,
    /// High-contrast inverted background for floating toast banners.
    pub toast_bg: Color,
    /// High-contrast inverted text color for floating toast banners.
    pub toast_fg: Color,
}

impl Theme {
    /// Construct the resolved [`Theme`] palette for `mode`.
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                canvas: Color::Rgb(15, 17, 21),         // #0f1115
                surface: Color::Rgb(22, 25, 32),        // #161920
                elevated: Color::Rgb(29, 33, 43),       // #1d212b
                code_bg: Color::Rgb(13, 15, 19),        // #0d0f13
                border: Color::Rgb(42, 49, 64),         // slate-800
                border_selected: Color::Rgb(129, 140, 248), // indigo-400
                border_pinned: Color::Rgb(99, 102, 241),    // indigo-500
                text: Color::Rgb(226, 232, 240),        // slate-200
                text_strong: Color::Rgb(248, 250, 252), // slate-50
                text_muted: Color::Rgb(148, 163, 184),  // slate-400
                text_dim: Color::Rgb(100, 116, 139),    // slate-500
                accent: Color::Rgb(129, 140, 248),      // indigo-400
                accent_bg: Color::Rgb(79, 70, 229),     // indigo-600
                accent_fg: Color::Rgb(255, 255, 255),
                tag_bg: Color::Rgb(35, 39, 68),
                tag_fg: Color::Rgb(165, 180, 252),      // indigo-300
                inline_code_bg: Color::Rgb(29, 33, 43),
                inline_code_fg: Color::Rgb(165, 180, 252),
                link: Color::Rgb(129, 140, 248),
                pin_fg: Color::Rgb(129, 140, 248),
                danger: Color::Rgb(244, 63, 94),        // rose-500
                toast_bg: Color::Rgb(241, 245, 249),    // slate-100
                toast_fg: Color::Rgb(15, 23, 42),       // slate-900
            },
            ThemeMode::Light => Self {
                canvas: Color::Rgb(248, 249, 251),      // #f8f9fb
                surface: Color::Rgb(255, 255, 255),     // #ffffff
                elevated: Color::Rgb(241, 243, 246),    // #f1f3f6
                code_bg: Color::Rgb(241, 245, 249),     // slate-100
                border: Color::Rgb(203, 213, 225),      // slate-300
                border_selected: Color::Rgb(79, 70, 229), // indigo-600
                border_pinned: Color::Rgb(129, 140, 248), // indigo-400
                text: Color::Rgb(30, 41, 59),           // slate-800
                text_strong: Color::Rgb(15, 23, 42),    // slate-900
                text_muted: Color::Rgb(100, 116, 139),  // slate-500
                text_dim: Color::Rgb(148, 163, 184),    // slate-400
                accent: Color::Rgb(79, 70, 229),        // indigo-600
                accent_bg: Color::Rgb(79, 70, 229),     // indigo-600
                accent_fg: Color::Rgb(255, 255, 255),
                tag_bg: Color::Rgb(238, 242, 255),      // indigo-50
                tag_fg: Color::Rgb(79, 70, 229),        // indigo-600
                inline_code_bg: Color::Rgb(241, 245, 249),
                inline_code_fg: Color::Rgb(79, 70, 229),
                link: Color::Rgb(79, 70, 229),
                pin_fg: Color::Rgb(79, 70, 229),
                danger: Color::Rgb(225, 29, 72),        // rose-600
                toast_bg: Color::Rgb(15, 23, 42),       // slate-900
                toast_fg: Color::Rgb(248, 250, 252),    // slate-50
            },
        }
    }
}
