//! Window-scoped confirmation and transient feedback.

use std::{rc::Rc, time::Duration};

use gpui::{
    App, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Task, Window, black, div, px,
};
use gpui_base::{DialogChangeReason, DialogPopup, Root, RootPlugin};

use crate::{Button, ButtonVariant, ControlSize, Radius, Space, Surface, Text, Theme};

type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// A short message at the bottom of a window. A plain message disappears after
/// five seconds. A message with an action stays available until it is used,
/// dismissed, or replaced by another snackbar in the same window.
pub struct Snackbar {
    message: SharedString,
    action: Option<(SharedString, Action)>,
    dismiss_label: SharedString,
}

impl Snackbar {
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self { message: message.into(), action: None, dismiss_label: "Dismiss".into() }
    }

    /// Adds one optional response, such as undoing the change just announced.
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        callback: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(callback)));
        self
    }

    pub fn dismiss_label(mut self, label: impl Into<SharedString>) -> Self {
        self.dismiss_label = label.into();
        self
    }

    /// Shows the message in this window, replacing any visible snackbar.
    ///
    /// # Panics
    ///
    /// Panics if the window has no [`gpui_base::Root`] or if its root was
    /// created before [`crate::init`] or [`Theme::set`] installed the theme.
    pub fn show(self, window: &mut Window, cx: &mut App) {
        layer(window, cx).update(cx, |host, cx| {
            host.snack_timer = None;
            host.restore_snack_focus(window, cx);
            host.serial += 1;
            let id = host.serial;
            if self.action.is_none() {
                host.snack_timer = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    let _ = this.update_in(cx, |host, _, cx| {
                        if host.snack.as_ref().is_some_and(|snack| snack.id == id) {
                            host.snack = None;
                            cx.notify();
                        }
                    });
                }));
            }
            host.snack = Some(ActiveSnack { id, content: self, restore: window.focused(cx) });
            cx.notify();
        });
    }
}

/// A modal prompt for a consequential action. Cancel receives initial focus.
/// Escape and Cancel dismiss the prompt. Only confirmation runs the callback.
/// Closing the prompt returns focus to the control that opened it.
pub struct ConfirmDialog {
    title: SharedString,
    description: SharedString,
    confirm_label: SharedString,
    cancel_label: SharedString,
}

impl ConfirmDialog {
    pub fn new(
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        confirm_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            confirm_label: confirm_label.into(),
            cancel_label: "Cancel".into(),
        }
    }

    pub fn cancel_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel_label = label.into();
        self
    }

    /// Opens the prompt in this window and focuses its cancel button.
    ///
    /// # Panics
    ///
    /// Panics if the window has no [`gpui_base::Root`] or if its root was
    /// created before [`crate::init`] or [`Theme::set`] installed the theme.
    pub fn show(
        self,
        window: &mut Window,
        cx: &mut App,
        confirm: impl Fn(&mut Window, &mut App) + 'static,
    ) {
        layer(window, cx).update(cx, |host, cx| {
            // Replacing an open prompt retains the focus destination outside the modal.
            let restore = match host.dialog.take() {
                Some(dialog) => dialog.restore,
                None => window.focused(cx),
            };
            host.serial += 1;
            host.dialog = Some(ActiveDialog {
                id: host.serial,
                content: self,
                confirm: Rc::new(confirm),
                restore,
            });
            host.cancel_focus.focus(window, cx);
            cx.notify();
        });
    }
}

struct ActiveSnack {
    id: u64,
    content: Snackbar,
    restore: Option<FocusHandle>,
}
struct ActiveDialog {
    id: u64,
    content: ConfirmDialog,
    confirm: Action,
    restore: Option<FocusHandle>,
}

struct FeedbackLayer {
    serial: u64,
    snack: Option<ActiveSnack>,
    snack_timer: Option<Task<()>>,
    snack_focus: FocusHandle,
    dialog: Option<ActiveDialog>,
    dialog_focus: FocusHandle,
    cancel_focus: FocusHandle,
    confirm_focus: FocusHandle,
}

pub(crate) fn register(cx: &mut App) {
    Root::register_plugin(cx, |_, cx| FeedbackLayer {
        serial: 0,
        snack: None,
        snack_timer: None,
        dialog: None,
        snack_focus: cx.focus_handle().tab_stop(false),
        dialog_focus: cx.focus_handle().tab_stop(false),
        cancel_focus: cx.focus_handle(),
        confirm_focus: cx.focus_handle(),
    });
}

fn layer(window: &Window, cx: &App) -> Entity<FeedbackLayer> {
    Root::read(window, cx)
        .plugin()
        .expect("install the bluebabel-ui theme before creating the Base Root")
}

impl FeedbackLayer {
    fn restore_snack_focus(&self, window: &mut Window, cx: &mut App) {
        if self.snack_focus.contains_focused(window, cx)
            && let Some(restore) = self.snack.as_ref().and_then(|s| s.restore.as_ref())
        {
            restore.focus(window, cx);
        }
    }

    fn finish_snack(id: u64, activate: bool, window: &mut Window, cx: &mut App) {
        let action = layer(window, cx).update(cx, |host, cx| {
            if host.snack.as_ref()?.id != id {
                return None;
            }
            host.restore_snack_focus(window, cx);
            let snack = host.snack.take()?;
            host.snack_timer = None;
            cx.notify();
            snack.content.action.map(|(_, run)| run)
        });
        if activate && let Some(run) = action {
            run(window, cx);
        }
    }

    fn finish_dialog(id: u64, confirm: bool, window: &mut Window, cx: &mut App) {
        let action = layer(window, cx).update(cx, |host, cx| {
            if host.dialog.as_ref()?.id != id {
                return None;
            }
            let dialog = host.dialog.take()?;
            if let Some(focus) = dialog.restore {
                focus.focus(window, cx);
            }
            cx.notify();
            Some(dialog.confirm)
        });
        // The callback may open another prompt or snackbar in this layer.
        if confirm && let Some(run) = action {
            run(window, cx);
        }
    }

    fn render_snack(
        &self,
        snack: &ActiveSnack,
        window: &mut Window,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let theme = Theme::get(cx);
        let margin = theme.space(Space::Large);
        let id = snack.id;
        let content = &snack.content;
        let mut row = Surface::floating()
            .padding(Space::Medium)
            .radius(Radius::Medium)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.space(Space::Small))
            .child(div().flex_1().min_w(px(80.)).child(Text::body(content.message.clone()).wrap()));
        if let Some((label, _)) = &content.action {
            row = row.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme.space(Space::ExtraSmall))
                    .child(
                        Button::new("snackbar-action")
                            .size(ControlSize::Compact)
                            .label(label.clone())
                            .on_click(move |_, window, cx| {
                                Self::finish_snack(id, true, window, cx)
                            }),
                    )
                    .child(
                        Button::new("snackbar-dismiss")
                            .size(ControlSize::Compact)
                            .variant(ButtonVariant::Text)
                            .label(content.dismiss_label.clone())
                            .on_click(move |_, window, cx| {
                                Self::finish_snack(id, false, window, cx)
                            }),
                    ),
            );
        }
        div().absolute().bottom(margin).left_0().right_0().flex().justify_center().child(
            gpui_base::Toast::new(("snackbar", id as usize))
                .aria_label(content.message.clone())
                .occlude()
                .track_focus(&self.snack_focus)
                .w((window.viewport_size().width - margin * 2.).max(px(1.)).min(px(480.)))
                .child(row),
        )
    }

    fn render_dialog(
        &self,
        dialog: &ActiveDialog,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        let theme = *Theme::get(cx);
        let id = dialog.id;
        let content = &dialog.content;
        let gap = theme.space(Space::Medium);
        let viewport = window.viewport_size();
        let actions = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(gap)
            .child(
                Button::new("dialog-cancel")
                    .label(content.cancel_label.clone())
                    .track_focus(&self.cancel_focus)
                    .on_click(move |_, window, cx| Self::finish_dialog(id, false, window, cx)),
            )
            .child(
                Button::new("dialog-confirm")
                    .track_focus(&self.confirm_focus)
                    .label(content.confirm_label.clone())
                    .variant(ButtonVariant::Filled)
                    .on_click(move |_, window, cx| Self::finish_dialog(id, true, window, cx)),
            );
        let body = Surface::floating()
            .flex()
            .flex_col()
            .gap(gap)
            .child(Text::title(content.title.clone()).id("confirm-title").wrap())
            .child(Text::body(content.description.clone()).id("confirm-description").muted().wrap())
            .child(actions);
        let confirm_focus = self.confirm_focus.clone();
        gpui_base::Dialog::new(cx)
            .accessibility_label(content.title.clone())
            .focus_handle(self.dialog_focus.clone())
            .close_on_backdrop_press(false)
            .on_open_change(move |open, reason, window, cx| {
                if !open {
                    Self::finish_dialog(
                        id,
                        reason == DialogChangeReason::Confirm && confirm_focus.is_focused(window),
                        window,
                        cx,
                    );
                }
            })
            .backdrop(div().size_full().occlude().bg(black().opacity(0.44)))
            .popup(
                DialogPopup::new().child(
                    div()
                        .id("dialog-scroll")
                        .overflow_y_scroll()
                        .max_h((viewport.height - gap * 2.).max(px(1.)))
                        .w((viewport.width - gap * 2.).max(px(1.)).min(px(420.)))
                        .child(body),
                ),
            )
    }
}

impl RootPlugin for FeedbackLayer {}

impl Render for FeedbackLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .children(self.snack.as_ref().map(|s| self.render_snack(s, window, cx)))
            .children(self.dialog.as_ref().map(|d| self.render_dialog(d, window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Stage;
    use gpui::{Role, TestAppContext};

    struct Harness {
        focus: FocusHandle,
        confirmations: usize,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().track_focus(&self.focus).child(Button::new("launch").label("Remove").on_click(
                cx.listener(|_, _, window, cx| {
                    let view = cx.weak_entity();
                    ConfirmDialog::new("Remove file?", "The file will leave the list.", "Remove")
                        .show(window, cx, move |window, cx| {
                            let _ = view.update(cx, |this, _| this.confirmations += 1);
                            Snackbar::new("File removed").show(window, cx);
                        });
                }),
            ))
        }
    }

    #[gpui::test]
    fn confirm_traps_focus_cancels_and_restores_the_launcher(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Harness { focus, confirmations: 0 });
        stage.key("tab");
        stage.key("enter");
        assert_eq!(stage.semantics_of(Role::Dialog).label(), Some("Remove file?"));
        assert_eq!(stage.semantics("dialog-cancel").focused(), Some(true));
        stage.key("shift-tab");
        assert_eq!(stage.semantics("dialog-confirm").focused(), Some(true));
        stage.key("tab");
        assert_eq!(stage.semantics("dialog-cancel").focused(), Some(true));
        stage.key("enter");
        assert_eq!(stage.read(|view| view.confirmations), 0);
        assert_eq!(stage.semantics("launch").focused(), Some(true));

        stage.key("enter");
        stage.key("escape");
        assert_eq!(stage.read(|view| view.confirmations), 0);
        assert_eq!(stage.semantics("launch").focused(), Some(true));

        stage.key("enter");
        stage.key("tab");
        stage.key("enter");
        assert_eq!(stage.read(|view| view.confirmations), 1);
        assert_eq!(stage.semantics("launch").focused(), Some(true));
        assert_eq!(stage.semantics_of(Role::Alert).label(), Some("File removed"));
    }

    #[gpui::test]
    fn replacement_owns_its_timeout_and_actions_persist_for_keyboard_use(cx: &mut TestAppContext) {
        let mut stage = Stage::open(cx, |focus| Harness { focus, confirmations: 0 });
        stage.cx.update(|window, cx| Snackbar::new("First").show(window, cx));
        stage.cx.executor().advance_clock(Duration::from_secs(3));
        stage.cx.update(|window, cx| Snackbar::new("Second").show(window, cx));
        stage.cx.executor().advance_clock(Duration::from_secs(3));
        stage.draw();
        assert_eq!(stage.semantics_of(Role::Alert).label(), Some("Second"));
        stage.cx.executor().advance_clock(Duration::from_secs(3));
        stage.draw();
        assert!(stage.cx.update(|window, cx| layer(window, cx).read(cx).snack.is_none()));

        let actions = Rc::new(std::cell::Cell::new(0));
        stage.key("tab");
        stage.cx.update(|window, cx| {
            let actions = actions.clone();
            Snackbar::new("Removed")
                .action("Undo", move |_, _| actions.set(actions.get() + 1))
                .show(window, cx);
        });
        stage.cx.executor().advance_clock(Duration::from_secs(30));
        stage.key("tab");
        assert_eq!(stage.semantics("snackbar-action").focused(), Some(true));
        stage.key("space");
        assert_eq!(actions.get(), 1);
        assert_eq!(stage.semantics("launch").focused(), Some(true));
    }
}
