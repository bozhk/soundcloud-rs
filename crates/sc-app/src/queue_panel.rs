//! What plays next, in a panel above the player.

use gpui_kit::{
    assets::IconName,
    component::{Icon, Sizable, StyledExt as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use sc_core::Command;

use crate::{
    app_state::AppState,
    hover::{HoverExt as _, mix},
    text::time,
    theme::{BACKGROUND, MUTED, SURFACE, TEXT},
    widgets::{artwork, link},
};

const ROW: Pixels = px(56.);

pub struct QueuePanel {
    app: Entity<AppState>,
    scroll: UniformListScrollHandle,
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
        Self { app, scroll: UniformListScrollHandle::new(), _observe }
    }

    fn row(&self, i: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let app = self.app.read(cx);
        let track = app.player.queue.tracks().get(i)?;
        let current = i == app.player.queue.index();
        let row = h_flex()
            .id(("queued", i))
            .h(ROW)
            .mx_4()
            .pl(px(56.))
            .pr_4()
            .gap_4()
            .rounded(px(4.))
            .cursor_pointer()
            .when(!track.is_playable(), |s| s.opacity(0.5))
            .child(artwork(track.artwork(100), px(32.), false))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .font_semibold()
                    .child(div().truncate().text_color(rgb(MUTED)).child(track.artist().to_owned()))
                    .child(div().truncate().child(track.title.clone())),
            )
            .child(div().flex_none().text_xs().text_color(rgb(MUTED)).child(time(track.duration())))
            .fade(move |s, at| s.bg(mix(BACKGROUND, SURFACE, if current { 1. } else { at * 0.6 })))
            .on_click(cx.listener(move |this, _, _, cx| {
                let app = this.app.read(cx);
                let current = i == app.player.queue.index();
                app.send(if current { Command::Toggle } else { Command::Jump(i) });
            }));
        Some(row.into_any_element())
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
