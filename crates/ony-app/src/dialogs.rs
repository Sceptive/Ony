// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A question with several answers, as a dialog: mRemoteNXT's "Save and close / Close /
//! Cancel" and the like, which an alert's two buttons cannot hold.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::component::*;
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Primary,
    Danger,
    Plain,
}

/// One answer: its button, and what it does once the dialog has closed.
type Run = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct Choice {
    label: SharedString,
    style: Style,
    run: Run,
    /// What Escape does: the dialog's way of saying no.
    escape: bool,
}

impl Choice {
    pub fn new(label: impl Into<SharedString>, style: Style, run: impl Fn(&mut Window, &mut App) + 'static) -> Choice {
        Choice { label: label.into(), style, run: Rc::new(run), escape: false }
    }

    /// An answer that only closes the dialog. Escape gives it too.
    pub fn cancel(label: impl Into<SharedString>) -> Choice {
        Choice { escape: true, ..Choice::new(label, Style::Plain, |_, _| {}) }
    }

    /// Escape gives this answer, running it as a click would.
    pub fn on_escape(self) -> Choice {
        Choice { escape: true, ..self }
    }
}

/// Asks `title`, explained by `body`, with the answers from left to right.
pub fn ask(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    choices: Vec<Choice>,
) {
    let (title, body) = (title.into(), body.into());
    // Escape is the answer that changes nothing (Cancel, Keep read-only), or the only one
    // there is (OK). A dialog with neither just closes on Escape.
    let on_escape =
        choices.iter().find(|c| c.escape).or(if choices.len() == 1 { choices.first() } else { None }).cloned();
    window.open_dialog(cx, move |dialog, _, _| {
        let on_escape = on_escape.clone();
        let buttons = choices.iter().enumerate().map(|(i, c)| {
            let c = c.clone();
            let b = Button::new(("choice", i)).label(c.label.clone());
            let b = match c.style {
                Style::Primary => b.primary(),
                Style::Danger => b.danger(),
                Style::Plain => b,
            };
            b.on_click(move |_, window, cx| {
                window.close_dialog(cx);
                (c.run)(window, cx);
            })
        });
        dialog
            .w(px(460.))
            .close_button(false)
            .overlay_closable(false)
            .on_cancel(move |_, window, cx| {
                if let Some(c) = &on_escape {
                    (c.run)(window, cx);
                }
                true
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                    .child(Label::new(body.clone()).text_sm())
                    // Answers that do not fit on one line go on to the next, rather than past
                    // the dialog's edge.
                    .child(div().flex().flex_wrap().justify_end().gap_2().pt_2().children(buttons)),
            )
    });
}
