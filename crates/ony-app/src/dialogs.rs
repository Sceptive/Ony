// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A question with several answers, as a dialog: mRemoteNXT's "Save and close / Close /
//! Cancel" and the like, which an alert's two buttons cannot hold.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::Dialog;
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
    // Return gives the answer whose button has the keyboard, and the keyboard starts on the
    // default answer, as in a Mac's alerts: the primary one, or else the one that changes
    // nothing. Never the first button as such, which is often Delete or Trust. (Without
    // this, Return went to the dialog, which closed with no answer at all.)
    let handles: Rc<Vec<FocusHandle>> = Rc::new(choices.iter().map(|_| cx.focus_handle()).collect());
    let default = default_answer(&choices);
    let choices: Rc<Vec<Choice>> = Rc::new(choices);
    {
        let (handles, choices) = (handles.clone(), choices.clone());
        window.open_dialog(cx, move |dialog, _, _| {
            let (focus, answers) = (handles.clone(), choices.clone());
            let on_ok = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let at = focus.iter().position(|h| h.is_focused(window)).or(default);
                window.close_dialog(cx);
                if let Some(c) = at.and_then(|i| answers.get(i)) {
                    (c.run)(window, cx);
                }
                // Closed above, before the answer, which may open another dialog.
                false
            };
            question(dialog, title.clone(), body.clone(), &choices, &handles, on_escape.clone()).on_ok(on_ok)
        });
    }
    if let Some(h) = default.and_then(|i| handles.get(i)).cloned() {
        // After the dialog has put the keyboard where it puts it on opening.
        window.defer(cx, move |window, cx| window.focus(&h, cx));
    }
}

/// The answer Return gives while the keyboard is on no button: the primary one, else the one
/// Escape gives, else the only one.
fn default_answer(choices: &[Choice]) -> Option<usize> {
    choices
        .iter()
        .position(|c| c.style == Style::Primary)
        .or_else(|| choices.iter().position(|c| c.escape))
        .or(if choices.len() == 1 { Some(0) } else { None })
}

fn question(
    dialog: Dialog,
    title: SharedString,
    body: SharedString,
    choices: &[Choice],
    handles: &[FocusHandle],
    on_escape: Option<Choice>,
) -> Dialog {
    {
        let buttons = choices.iter().enumerate().map(|(i, c)| {
            let c = c.clone();
            let b = Button::new(("choice", i)).label(c.label.clone()).track_focus(&handles[i]);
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
    }
}

/// What a pick does with the index picked.
type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Asks the person to pick one of `items` (one per line, a scrolling list when there are
/// many), with Cancel below; `pick` gets the index picked.
pub fn pick(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    items: Vec<SharedString>,
    cancel: impl Into<SharedString>,
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) {
    let (title, body, cancel) = (title.into(), body.into(), cancel.into());
    let pick: Pick = Rc::new(pick);
    let items = Rc::new(items);
    window.open_dialog(cx, move |dialog, _, _| {
        let rows = items.iter().enumerate().map(|(i, label)| {
            let pick = pick.clone();
            Button::new(("pick", i)).ghost().w_full().justify_start().label(label.clone()).on_click(
                move |_, window, cx| {
                    window.close_dialog(cx);
                    pick(i, window, cx);
                },
            )
        });
        dialog.w(px(460.)).close_button(false).overlay_closable(false).on_cancel(|_, _, _| true).child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                .child(Label::new(body.clone()).text_sm())
                .child(div().id("pick-list").flex().flex_col().max_h(px(320.)).overflow_y_scroll().children(rows))
                .child(div().flex().justify_end().pt_2().child(
                    Button::new("pick-cancel").label(cancel.clone()).on_click(|_, window, cx| window.close_dialog(cx)),
                )),
        )
    });
}
