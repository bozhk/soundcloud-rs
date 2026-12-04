use std::sync::Arc;

use gpui_kit::{
    component::{StyledExt as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use sc_core::api::User;

use crate::{
    app_state::{AppState, Toggle, go},
    route::{Route, Tab},
    theme::{BACKGROUND, Glyph, MUTED},
    track_page::{follow_button, verified},
    widgets::{artwork, chip, container, content_width, tab},
};

/// A 1240×260 banner scaled to the header's height.
const BANNER: Size<Pixels> = size(px(1240. * 254. / 260.), px(254.));
/// Banner and tabs.
pub const PROFILE_HEIGHT: Pixels = px(254. + 16. + 50.);

/// The banner and the tabs of an artist's page.
pub struct Profile {
    app: Entity<AppState>,
    /// `None` until the first profile is opened.
    user: Option<Arc<User>>,
    tab: Tab,
    _observe: Subscription,
}

impl Profile {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let _observe = cx.observe(&app, |_, _, cx| cx.notify());
        Self { app, user: None, tab: Tab::All, _observe }
    }

    pub fn show(&mut self, user: Arc<User>, tab: Tab, cx: &mut Context<Self>) {
        (self.user, self.tab) = (Some(user), tab);
        cx.notify();
    }

    /// The header of an artist's page.
    fn header(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(user) = &self.user else { return div() };
        let active = self.tab;
        // Below this the buttons lose their labels, as on the site.
        let wide = content_width(window) > px(1100.);
        let id = user.id;
        let full = self.app.update(cx, |app, cx| app.user_details(id, cx));
        let user = full.unwrap_or_else(|| user.clone());
        let following = self.app.read(cx).account.followings.contains(&id);
        let me = self.app.read(cx).account.user.as_ref().is_some_and(|u| u.id == id);
        let edit = user.permalink_url.clone();
        let label = |text: String, size: f32| {
            div()
                .px_2()
                .bg(rgb(BACKGROUND))
                .text_size(px(size))
                .line_height(px(size * 1.57))
                .font_semibold()
                .child(text)
        };
        let banner = div()
            .relative()
            .h(px(254.))
            .w_full()
            .overflow_hidden()
            .bg(linear_gradient(
                135.,
                linear_color_stop(rgb(0x8a8a8a), 0.),
                linear_color_stop(rgb(0x3d3d3d), 1.),
            ))
            .children(user.banner().map(|url| {
                // Like the site: as high as the header, from the top left, never cropped to
                // the middle. Artists line their avatar up with the picture.
                img(url).absolute().left_0().top_0().h(BANNER.height).w(BANNER.width)
            }))
            .child({
                let (app, large) = (self.app.clone(), user.avatar(500));
                div().absolute().left(px(28.)).top(px(28.)).child(
                    artwork(user.avatar(500), px(198.), true)
                        .id("avatar")
                        .cursor_pointer()
                        .on_click(move |_, _, cx| app.update(cx, |app, cx| app.zoom(large.clone(), cx))),
                )
            })
            .child(
                v_flex()
                    .absolute()
                    .left(px(258.))
                    .top(px(101.))
                    .items_start()
                    .gap_2()
                    .child(
                        h_flex()
                            .bg(rgb(BACKGROUND))
                            .pr_2()
                            .child(label(user.username.clone(), 28.))
                            .when(user.verified, |s| s.child(verified())),
                    )
                    .children(
                        user.city
                            .clone()
                            .filter(|c| !c.is_empty())
                            .map(|city| label(city, 17.).text_color(rgb(MUTED))),
                    ),
            );
        let tabs = Tab::USER.iter().map(|&t| {
            let (app, to) = (self.app.clone(), Route::User(user.clone(), t));
            tab(t.label(), t.label(), t == active)
                .h(px(48.))
                .on_click(move |_, _, cx| go(&app, to.clone(), cx))
        });
        let (station, follow, share) = (self.app.clone(), self.app.clone(), user.permalink_url.clone());
        container().h(PROFILE_HEIGHT).child(
            v_flex().child(banner).child(
                h_flex()
                    .pt_4()
                    .gap_4()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .overflow_hidden()
                            .children(tabs.collect::<Vec<_>>()),
                    )
                    .when(!me, |s| {
                        s.child(chip("station", Glyph::Station, wide.then(|| "Stacja".into()), false).on_click(
                            move |_, window, cx| station.update(cx, |app, cx| app.play_station(id, window, cx)),
                        ))
                        .child(follow_button("follow-user", following).on_click(move |_, window, cx| {
                            follow.update(cx, |app, cx| app.toggle(Toggle::Follow, id, window, cx));
                        }))
                    })
                    .child(
                        chip("share-user", Glyph::Share, wide.then(|| "Udostępnij".into()), false)
                            .on_click(move |_, _, cx| cx.open_url(&share)),
                    )
                    // Editing the profile is only possible on the site.
                    .when(me, |s| {
                        s.child(
                            chip("edit-user", Glyph::Pencil, Some("Edytuj".into()), false)
                                .on_click(move |_, _, cx| cx.open_url(&edit)),
                        )
                    }),
            ),
        )
    }

}

impl Render for Profile {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.header(window, cx)
    }
}

