//! What plays next, in a panel above the player.

use gpui_kit::{
    assets::IconName,
    component::{Icon, Sizable, StyledExt as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use sc_core::Command;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use crate::{
    app_state::{AppState, Toggle},
    hover::{HoverExt as _, mix},
    text::time,
    theme::{BACKGROUND, Glyph, MUTED, ORANGE, SURFACE, TEXT},
    widgets::{artwork, link},
};

const ROW: Pixels = px(56.);

/// The place in the queue of a row that is being dragged.
#[derive(Clone)]
struct Dragged(usize);

/// What follows the pointer while a row is dragged.
struct Ghost(String);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px_3().py_2().bg(rgb(0xb3b3b3)).text_color(rgb(0x000000)).child(self.0.clone())
    }
}

pub struct QueuePanel {
    app: Entity<AppState>,
    scroll: UniformListScrollHandle,
    /// The row under the pointer.
    hovered: Option<usize>,
    _observe: Subscription,
}

impl QueuePanel {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let mut open = false;
        let _observe = cx.observe(&app, move |this: &mut Self, app, cx| {
            let app = app.read(cx);
            // Starts where it plays.
            if app.queue_open && !open {
                this.scroll.scroll_to_item(app.player.queue.index(), ScrollStrategy::Top);
            }
            open = app.queue_open;
            cx.notify();
        });
        Self { app, scroll: UniformListScrollHandle::new(), hovered: None, _observe }
    }

    fn row(&self, i: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let app = self.app.read(cx);
        let track = app.player.queue.tracks().get(i)?;
        let current = i == app.player.queue.index();
        let (playing, liked, id) = (current && app.is_playing(), app.account.likes.contains(&track.id), track.id);
        let hovered = self.hovered == Some(i);
        let cover = div()
            .relative()
            .flex_none()
            .size(px(32.))
            .child(artwork(track.artwork(100), px(32.), false))
            .when(current, |s| {
                let icon = if playing { Glyph::Pause } else { Glyph::PlayLarge };
                s.child(
                    h_flex()
                        .absolute()
                        .inset_0()
                        .justify_center()
                        .rounded(px(4.))
                        .bg(rgba(0x000000a0))
                        .child(Icon::new(icon).with_size(px(16.))),
                )
            })
            .when(!current && hovered && track.is_playable(), |s| {
                s.child(
                    h_flex()
                        .absolute()
                        .inset_0()
                        .justify_center()
                        
                        .child(
                            h_flex()
                                .size(px(28.))
                                .justify_center()
                                .rounded_full()
                                .bg(rgb(0xffffff))
                                .text_color(rgb(0x000000))
                                .child(Icon::new(Glyph::Play).with_size(px(14.))),
                        ),
                )
            });
        let actions = h_flex()
            .flex_none()
            .gap_2()
            .child(
                Button::new(("queue-like", i))
                    .ghost()
                    .size(px(32.))
                    .icon(Icon::new(Glyph::Heart).with_size(px(16.)).text_color(rgb(if liked { ORANGE } else { TEXT })))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.app.update(cx, |app, cx| app.toggle(Toggle::Like, id, window, cx));
                    })),
            )
            .child(Icon::new(Glyph::More).with_size(px(16.)));
        let tail = if current || hovered {
            actions.into_any_element()
        } else {
            h_flex()
                .flex_none()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        
                        .child(time(track.duration())),
                )
                .child(actions)
                .into_any_element()
        };
        let handle = (current || hovered).then(|| {
            div().absolute().left(px(16.)).top(px(20.)).text_color(rgb(MUTED)).child(Icon::new(Glyph::Grip).with_size(px(16.)))
        });
        let title = track.title.clone();
        let row = h_flex()
            .id(("queued", i))
            .relative()
            .h(ROW)
            .w_full()
            .pl(px(56.))
            .pr_4()
            .gap_4()
            .rounded(px(4.))
            .cursor_pointer()
            .when(!track.is_playable(), |s| s.opacity(0.5))
            .children(handle)
            .child(cover)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .font_semibold()
                    .child(div().truncate().text_color(rgb(MUTED)).child(track.artist().to_owned()))
                    .child(div().truncate().child(track.title.clone())),
            )
            .child(tail)
            .on_drag(Dragged(i), move |_, _, _, cx| cx.new(|_| Ghost(title.clone())))
            .drag_over::<Dragged>(|s, _, _, _| s.border_t_2().border_color(rgb(ORANGE)))
            .on_drop(cx.listener(move |this, from: &Dragged, _, cx| {
                // The line shows above the row it was dropped on.
                let to = if from.0 < i { i - 1 } else { i };
                this.app.read(cx).send(Command::MoveInQueue { from: from.0, to });
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                let app = this.app.read(cx);
                let current = i == app.player.queue.index();
                app.send(if current { Command::Toggle } else { Command::Jump(i) });
            }))
            .bg(mix(BACKGROUND, SURFACE, if current { 1. } else if hovered { 0.6 } else { 0. }))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                if *on {
                    this.hovered = Some(i);
                } else if this.hovered == Some(i) {
                    this.hovered = None;
                }
                cx.notify();
            }));
        Some(div().w_full().px_4().child(row).into_any_element())
    }
}

impl Render for QueuePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.app.read(cx).player.queue.tracks().len();
        let close = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.app.update(cx, |app, cx| {
                app.queue_open = false;
                cx.notify();
            });
        });
        let rows = cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
            range.filter_map(|i| this.row(i, cx)).collect::<Vec<_>>()
        });
        v_flex()
            .size_full()
            .occlude()
            .rounded_t(px(6.))
            .border_1()
            .border_color(rgba(0xffffff26))
            .bg(rgb(BACKGROUND))
            .child(
                h_flex()
                    .flex_none()
                    .h(px(62.))
                    .px_4()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .pl_4()
                            .text_size(px(22.))
                            .line_height(px(28.))
                            .font_semibold()
                            .child("W kolejce"),
                    )
                    .child(link("clear", "Wyczyść", TEXT, MUTED).font_semibold().on_click(cx.listener(
                        |this, _, _, cx| this.app.read(cx).send(Command::ClearQueue),
                    )))
                    .child(
                        h_flex()
                            .id("close-queue")
                            .size(px(36.))
                            .justify_center()
                            .rounded_full()
                            .cursor_pointer()
                            .child(Icon::new(IconName::X).with_size(px(20.)))
                            .fade(|s, at| s.bg(mix(SURFACE, 0x4a4a4a, at)))
                            .on_click(close),
                    ),
            )
            .child(uniform_list("queue", total, rows).track_scroll(&self.scroll).flex_1().min_h_0())
    }
}
