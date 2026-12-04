//! The column on the right of the home page and the feed, as on the site.

use std::sync::Arc;

use gpui_kit::{
    component::{Icon, Sizable, StyledExt as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use sc_core::api::{Item, Listing, User};

use crate::{
    app_state::{AppState, Toggle, go},
    hover::HoverExt as _,
    route::{Route, Tab},
    text::count,
    theme::{BACKGROUND, Glyph, MUTED, ORANGE, SURFACE, TEXT},
    track_page::verified,
    widgets::{artwork, link, mini},
};

/// The gray of the links next to the block titles.
pub const DIM: u32 = 0x757575;

/// The small caps title of a block, with a link on the right.
#[allow(clippy::type_complexity)]
pub fn heading(title: String, link_to: Option<(&'static str, &'static str, Box<dyn Fn(&mut App)>)>) -> Div {
    h_flex()
        .h(px(36.))
        .pb_2()
        .justify_between()
        .text_xs()
        .child(div().font_semibold().child(title))
        .children(link_to.map(|(id, label, on)| {
            link(id, label, DIM, TEXT).on_click(move |_, _, cx| on(cx))
        }))
}

/// New tracks of followed artists, suggestions, likes and the history.
pub fn discovery(app: &Entity<AppState>, cx: &mut App) -> Vec<Div> {
    let Some(me) = app.read(cx).account.user.clone() else { return Vec::new() };
    let preview = |listing, cx: &mut App| app.update(cx, |app, cx| app.preview(listing, cx)).unwrap_or_default();
    let new = preview(Listing::Shortcuts, cx);
    let suggested = preview(Listing::WhoToFollow, cx);
    let likes = preview(Listing::Likes(me.id), cx);
    let history = preview(Listing::History, cx);
    let mut blocks = Vec::new();

    if !new.is_empty() {
        let circles = new.iter().take(4).enumerate().filter_map(|(n, item)| {
            let Item::User(user) = item else { return None };
            Some(shortcut(n, user, app))
        });
        blocks.push(
            v_flex()
                .child(heading("NOWE UTWORY".into(), None))
                .child(h_flex().items_start().gap_2().children(circles.collect::<Vec<_>>())),
        );
    }
    if !suggested.is_empty() {
        let refresh = {
            let app = app.clone();
            Box::new(move |cx: &mut App| app.update(cx, |app, cx| app.forget_preview(&Listing::WhoToFollow, cx)))
                as Box<dyn Fn(&mut App)>
        };
        blocks.push(
            v_flex()
                .child(heading("ARTYŚCI, KTÓRYCH WARTO OBSERWOWAĆ".into(), Some(("wtf-refresh", "Odśwież", refresh))))
                .children(suggested.iter().take(3).enumerate().filter_map(|(n, item)| match item {
                    Item::User(user) => Some(user_row(("wtf", n), user, app, cx)),
                    _ => None,
                })),
        );
    }
    for (tab, title, items) in [
        (Tab::Likes, format!("POLUBIENIA: {}", count(me.likes_count.unwrap_or(likes.len() as u64))), likes),
        (Tab::History, "HISTORIA SŁUCHANIA".to_owned(), history),
    ] {
        if items.is_empty() {
            continue;
        }
        let open = {
            let app = app.clone();
            Box::new(move |cx: &mut App| go(&app, Route::Library(tab), cx)) as Box<dyn Fn(&mut App)>
        };
        let id = SharedString::from(format!("side-{}", tab.label()));
        blocks.push(
            v_flex()
                .child(heading(title, Some((tab.label(), "Wyświetl wszystko", open))))
                .children((0..items.len().min(3)).map(|n| {
                    div().h(px(80.)).child(mini((id.clone(), n), items.clone(), n, app, cx))
                })),
        );
    }
    blocks
}

/// A followed artist with new tracks: a round picture with an orange mark.
fn shortcut(n: usize, user: &Arc<User>, app: &Entity<AppState>) -> Stateful<Div> {
    let (app, route) = (app.clone(), Route::user(user));
    v_flex()
        .id(("shortcut", n))
        .w(px(64.))
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_click(move |_, _, cx| go(&app, route.clone(), cx))
        .child(
            div().relative().child(artwork(user.avatar(100), px(64.), true)).child(
                h_flex()
                    .absolute()
                    .top_0()
                    .right_0()
                    .size(px(16.))
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(ORANGE))
                    .border_2()
                    .border_color(rgb(BACKGROUND))
                    .child(Icon::new(Glyph::Tracks).with_size(px(8.))),
            ),
        )
        .child(div().max_w_full().truncate().line_height(px(16.)).child(user.username.clone()))
}

/// An artist with their counts and a small follow button.
pub fn user_row(id: impl Into<ElementId>, user: &Arc<User>, app: &Entity<AppState>, cx: &App) -> Div {
    let id: ElementId = id.into();
    let user_id = user.id;
    let following = app.read(cx).account.followings.contains(&user_id);
    let stat = |icon: Icon, n: Option<u64>| n.map(|n| h_flex().gap(px(2.)).child(icon.with_size(px(16.))).child(count(n)));
    let (open, follow, route) = (app.clone(), app.clone(), Route::user(user));
    h_flex()
        .h(px(66.))
        .gap_4()
        .child(
            h_flex()
                .id(id.clone())
                .flex_1()
                .min_w_0()
                .gap_4()
                .cursor_pointer()
                .on_click(move |_, _, cx| go(&open, route.clone(), cx))
                .child(artwork(user.avatar(100), px(48.), true))
                .child(
                    v_flex()
                        .min_w_0()
                        .child(
                            h_flex()
                                .gap_1()
                                .child(div().truncate().font_semibold().child(user.username.clone()))
                                .when(user.verified, |s| s.child(verified())),
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .children(stat(Icon::new(Glyph::User), user.followers_count))
                                .children(stat(Icon::new(Glyph::Tracks), user.track_count)),
                        ),
                ),
        )
        .child(small_follow(SharedString::from(format!("{id:?}-follow")), following).on_click(move |_, window, cx| {
            follow.update(cx, |app, cx| app.toggle(Toggle::Follow, user_id, window, cx));
        }))
}

/// The compact white "Obserwuj" of the side column; gray once followed.
pub fn small_follow(id: SharedString, following: bool) -> crate::hover::Hover {
    h_flex()
        .id(id)
        .flex_none()
        .h(px(32.))
        .px_4()
        .rounded(px(4.))
        .font_semibold()
        .cursor_pointer()
        .child(if following { "Obserwujesz" } else { "Obserwuj" })
        .fade(move |s, at| match following {
            true => s.bg(rgb(SURFACE)).text_color(rgb(TEXT)).opacity(1. - at * 0.2),
            false => s.bg(rgb(TEXT)).text_color(rgb(BACKGROUND)).opacity(1. - at * 0.2),
        })
}
