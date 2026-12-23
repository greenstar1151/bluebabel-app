use gpui_kit::AnyWindowHandle;

/// A window the app has at most one of. GPUI opens a window only after the call that asks
/// for it has returned.
#[derive(Clone, Copy, Default)]
pub(crate) enum SingleWindow {
    #[default]
    Closed,
    Opening,
    Open(AnyWindowHandle),
}

impl SingleWindow {
    /// Whether the window was open and is no longer one of the app's `open` windows.
    pub(crate) fn has_closed(self, open: &[AnyWindowHandle]) -> bool {
        matches!(self, Self::Open(window) if !open.contains(&window))
    }
}
