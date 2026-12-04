//! The title of the feed, with the switch that hides reposts.

use gpui_kit::{
    component::{StyledExt as _, h_flex, switch::Switch},
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    app_state::AppState,
    theme::MUTED,
    widgets::{SIDEBAR, container, content_width},
};

/// Padding and the title.
pub const FEED_TITLE_HEIGHT: Pixels = px(32. + 28. + 24.);

pub struct FeedTitle {
    app: Entity<AppState>,
    _observe: Subscription,
}

impl FeedTitle {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let _observe = cx.observe(&app, |_, _, cx| cx.notify());
        Self { app, _observe }
    }
}

impl Render for FeedTitle {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reposts = self.app.read(cx).feed_reposts;
        // The column next to the feed starts level with the title.
        let aside = content_width(window) > px(1000.);
        container().h(FEED_TITLE_HEIGHT).pt_8().child(
            h_flex()
                .when(aside, |s| s.pr(SIDEBAR + px(64.)))
                .justify_between()
                .gap_8()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(22.))
                        .line_height(px(28.))
                        .font_semibold()
                        .child("Posłuchaj najnowszej twórczości obserwowanych osób:"),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .text_color(rgb(MUTED))
                        .child("Udostępnienia")
                        .child(Switch::new("feed-reposts").checked(reposts).on_change(cx.listener(
                            |this, on: &bool, _, cx| {
                                let on = *on;
                                this.app.update(cx, |app, cx| {
                                    app.feed_reposts = on;
                                    cx.notify();
                                });
                            },
                        ))),
                ),
        )
    }
}
