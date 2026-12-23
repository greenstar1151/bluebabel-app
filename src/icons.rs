use std::borrow::Cow;
#[cfg(target_os = "linux")]
use std::sync::Arc;

use bluebabel_ui::Tooltip;
use gpui_kit::*;

/// Monochrome vector icons rendered via GPUI's anti-aliased SVG pipeline.
#[cfg_attr(not(bluetooth), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Headphones,
    Speaker,
    Device,
    Refresh,
    Check,
    Return,
    Question,
    Ban,
    LinkBroken,
    History,
    ViewOnly,
    Alert,
    Info,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    WindowMinimize,
    WindowMaximize,
    WindowRestore,
    WindowClose,
}

impl Icon {
    #[cfg(test)]
    const ALL: [Self; 20] = [
        Self::Headphones,
        Self::Speaker,
        Self::Device,
        Self::Refresh,
        Self::Check,
        Self::Return,
        Self::Question,
        Self::Ban,
        Self::LinkBroken,
        Self::History,
        Self::ViewOnly,
        Self::Alert,
        Self::Info,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::ChevronDown,
        Self::WindowMinimize,
        Self::WindowMaximize,
        Self::WindowRestore,
        Self::WindowClose,
    ];

    fn path(self) -> &'static str {
        match self {
            Self::Headphones => "icons/headphones.svg",
            Self::Speaker => "icons/speaker.svg",
            Self::Device => "icons/device.svg",
            Self::Refresh => "icons/refresh.svg",
            Self::Check => "icons/check.svg",
            Self::Return => "icons/return.svg",
            Self::Question => "icons/question.svg",
            Self::Ban => "icons/ban.svg",
            Self::LinkBroken => "icons/link-broken.svg",
            Self::History => "icons/history.svg",
            Self::ViewOnly => "icons/view-only.svg",
            Self::Alert => "icons/alert.svg",
            Self::Info => "icons/info.svg",
            Self::ChevronLeft => "icons/chevron-left.svg",
            Self::ChevronRight => "icons/chevron-right.svg",
            Self::ChevronDown => "icons/chevron-down.svg",
            Self::WindowMinimize => "icons/window-minimize.svg",
            Self::WindowMaximize => "icons/window-maximize.svg",
            Self::WindowRestore => "icons/window-restore.svg",
            Self::WindowClose => "icons/window-close.svg",
        }
    }

    pub(crate) fn render(self, px_size: f32, color: Hsla) -> impl IntoElement {
        svg()
            .path(self.path())
            .flex_none()
            .size(px(px_size))
            .text_color(color)
    }
}

/// The app's icon for a window on X11, for desktops that take the icon from the window.
/// GNOME takes it from the desktop entry alone.
#[cfg(target_os = "linux")]
pub(crate) fn window_icon() -> Option<Arc<image::RgbaImage>> {
    let png =
        include_bytes!("../packaging/linux/share/icons/hicolor/128x128/apps/dev.bluebabel.app.png");
    let icon = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    Some(Arc::new(icon.into_rgba8()))
}

/// The app's icon in its colors, for [`img`]. It is large enough for the About window on a
/// display that doubles every pixel.
pub(crate) const APP_ICON: &str = "app-icon.png";

/// Embedded asset source for [`Icon`] and [`APP_ICON`].
pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == APP_ICON {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../packaging/linux/share/icons/hicolor/256x256/apps/dev.bluebabel.app.png"
            ))));
        }
        Ok(svg_markup(path).map(|markup| Cow::Borrowed(markup.as_bytes())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        if path == "icons" || path.is_empty() {
            Ok(vec![
                "icons/headphones.svg".into(),
                "icons/speaker.svg".into(),
                "icons/device.svg".into(),
                "icons/refresh.svg".into(),
                "icons/check.svg".into(),
                "icons/return.svg".into(),
                "icons/question.svg".into(),
                "icons/ban.svg".into(),
                "icons/link-broken.svg".into(),
                "icons/history.svg".into(),
                "icons/view-only.svg".into(),
                "icons/alert.svg".into(),
                "icons/info.svg".into(),
                "icons/chevron-left.svg".into(),
                "icons/chevron-right.svg".into(),
                "icons/chevron-down.svg".into(),
                "icons/window-minimize.svg".into(),
                "icons/window-maximize.svg".into(),
                "icons/window-restore.svg".into(),
                "icons/window-close.svg".into(),
            ])
        } else {
            Ok(Vec::new())
        }
    }
}

pub(crate) fn svg_markup(path: &str) -> Option<&'static str> {
    match path {
        "icons/headphones.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 18 0v7a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3"/>"##,
            r##"</svg>"##
        )),
        "icons/speaker.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<rect width="16" height="20" x="4" y="2" rx="2"/>"##,
            r##"<circle cx="12" cy="14" r="4"/>"##,
            r##"<circle cx="12" cy="6.5" r="1" fill="#000" stroke="none"/>"##,
            r##"</svg>"##
        )),
        "icons/device.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="m7 7 10 10-5 5V2l5 5L7 17"/>"##,
            r##"</svg>"##
        )),
        "icons/refresh.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="M21 12a9 9 0 1 1-2.26-6.26L21 8"/>"##,
            r##"<path d="M21 3v5h-5"/>"##,
            r##"</svg>"##
        )),
        "icons/check.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="M20 6 9 17l-5-5"/>"##,
            r##"</svg>"##
        )),
        "icons/return.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="M9 14 4 9l5-5"/>"##,
            r##"<path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5 5.5 5.5 0 0 1-5.5 5.5H11"/>"##,
            r##"</svg>"##
        )),
        "icons/question.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<circle cx="12" cy="12" r="9" stroke-dasharray="3.2 2.8"/>"##,
            r##"<path d="M9.5 9.5a2.5 2.5 0 0 1 4.8.8c0 1.7-2.3 2.1-2.3 3.4"/>"##,
            r##"<circle cx="12" cy="17.2" r="1" fill="#000" stroke="none"/>"##,
            r##"</svg>"##
        )),
        "icons/ban.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<circle cx="12" cy="12" r="9"/>"##,
            r##"<path d="m5.64 5.64 12.72 12.72"/>"##,
            r##"</svg>"##
        )),
        "icons/link-broken.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="m18.84 12.25 1.72-1.71a5 5 0 0 0-7.07-7.07l-1.72 1.71"/>"##,
            r##"<path d="m5.17 11.75-1.71 1.71a5 5 0 0 0 7.07 7.07l1.71-1.71"/>"##,
            r##"<line x1="8" x2="8" y1="2" y2="5"/>"##,
            r##"<line x1="2" x2="5" y1="8" y2="8"/>"##,
            r##"<line x1="16" x2="16" y1="19" y2="22"/>"##,
            r##"<line x1="19" x2="22" y1="16" y2="16"/>"##,
            r##"</svg>"##
        )),
        "icons/history.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="M3 12a9 9 0 1 0 3-6.7L3 8"/>"##,
            r##"<path d="M3 3v5h5"/>"##,
            r##"<path d="M12 7v5l3.5 2"/>"##,
            r##"</svg>"##
        )),
        "icons/view-only.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="M2.5 12s3.5-7 9.5-7 9.5 7 9.5 7-3.5 7-9.5 7-9.5-7-9.5-7Z"/>"##,
            r##"<circle cx="12" cy="12" r="3"/>"##,
            r##"</svg>"##
        )),
        "icons/alert.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<circle cx="12" cy="12" r="9"/>"##,
            r##"<line x1="12" x2="12" y1="8" y2="12.5"/>"##,
            r##"<circle cx="12" cy="16.2" r="1" fill="#000" stroke="none"/>"##,
            r##"</svg>"##
        )),
        "icons/info.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<circle cx="12" cy="12" r="9"/>"##,
            r##"<line x1="12" x2="12" y1="11.5" y2="16"/>"##,
            r##"<circle cx="12" cy="7.8" r="1" fill="#000" stroke="none"/>"##,
            r##"</svg>"##
        )),
        "icons/chevron-left.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="m15 18-6-6 6-6"/>"##,
            r##"</svg>"##
        )),
        "icons/chevron-right.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="m9 6 6 6-6 6"/>"##,
            r##"</svg>"##
        )),
        "icons/chevron-down.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="m6 9 6 6 6-6"/>"##,
            r##"</svg>"##
        )),
        "icons/window-minimize.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="M6 16h12"/>"##,
            r##"</svg>"##
        )),
        "icons/window-maximize.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<rect width="11" height="11" x="6.5" y="6.5" rx="1.5"/>"##,
            r##"</svg>"##
        )),
        "icons/window-restore.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<rect width="9" height="9" x="6" y="9" rx="1.5"/>"##,
            r##"<path d="M9.5 6h7A1.5 1.5 0 0 1 18 7.5v7"/>"##,
            r##"</svg>"##
        )),
        "icons/window-close.svg" => Some(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<path d="m6.5 6.5 11 11"/>"##,
            r##"<path d="m17.5 6.5-11 11"/>"##,
            r##"</svg>"##
        )),
        _ => None,
    }
}

/// Compact icon badge with hover/focus tooltip and live status semantics.
pub(crate) fn status_mark(
    id: impl Into<ElementId>,
    icon: Icon,
    description: impl Into<SharedString>,
    ink: Hsla,
    background: Option<Hsla>,
    border: Option<Hsla>,
    alert: bool,
) -> impl IntoElement {
    let id = id.into();
    let description = description.into();
    let role = if alert { Role::Alert } else { Role::Status };
    let mut badge = div()
        .id(id.clone())
        .role(role)
        .aria_label(description.clone())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_full()
        .child(icon.render(16., ink));
    if let Some(bg) = background {
        badge = badge.bg(bg);
    }
    if let Some(outline) = border {
        badge = badge.border_1().border_color(outline);
    }
    Tooltip::new((id, "tooltip"), description, badge)
}

#[cfg(test)]
mod tests {
    use super::{Assets, Icon};
    use gpui_kit::AssetSource as _;

    #[test]
    fn every_icon_resolves_to_an_embedded_svg() {
        for icon in Icon::ALL {
            let bytes = Assets
                .load(icon.path())
                .unwrap()
                .unwrap_or_else(|| panic!("missing SVG asset for {}", icon.path()));
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.starts_with("<svg ") && text.ends_with("</svg>"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_window_icon_decodes() {
        let icon = super::window_icon().expect("the embedded image is a PNG");
        assert_eq!(icon.dimensions(), (128, 128));
    }
}
