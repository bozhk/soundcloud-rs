//! The header of a playlist's page and the columns next to its tracks.

use std::sync::Arc;

use gpui_kit::{
    component::{Icon, Sizable, StyledExt as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use sc_core::{
    Command,
    api::{Item, Listing, Playlist},
};

use crate::{
    app_state::{AppState, Toggle, go},
    collection::{badge, playlist_actions},
    hover::{HoverExt as _, mix},
    route::{Route, Tab},
    side::{heading, small_follow},
    text::{ago, count, time},
    theme::{BACKGROUND, Glyph, MUTED, TEXT},
    track_page::verified,
    widgets::{Live, artwork, container, link, mini, opener, scrubber, tally, waveform},
};

/// The colored part, the buttons and the space above the first track.
pub const PLAYLIST_HEIGHT: Pixels = px(500.);
/// Room for the owner on the left of the tracks and for the rest on the right.
pub const OWNER: Pixels = px(168.);
pub const MORE: Pixels = px(376.);

pub fn header(playlist: &Arc<Playlist>, wide: bool, app: &Entity<AppState>, cx: &mut App) -> Div {
    let state = app.read(cx);
    let current = state.is_current(&Item::Playlist(playlist.clone()));
    let playing = current && state.is_playing();
    let track = match current {
        true => state.player.track().cloned(),
        false => playlist.preview.iter().find(|t| t.is_playable()).or(playlist.preview.first()).cloned(),
    };
    // The header goes with the track it would play, like the waveform.
    let cover = |size| track.as_ref().and_then(|t| t.artwork(size)).or_else(|| playlist.artwork(size));
    let (large, small) = (cover(500), cover(100));
    let tint = small.and_then(|url| app.update(cx, |app, cx| app.tint(url, cx)));
    let wave = track.map(|track| {
        let samples = app.update(cx, |app, cx| app.waveform(&track, cx));
        let duration = track.duration();
        let core = app.read(cx).core.clone();
        let progress = if current { core.position().as_secs_f32() / duration.as_secs_f32().max(1.) } else { 0. };
        let live = current.then_some(Live { core, duration });
        let (app, list) = (app.clone(), playlist.clone());
        scrubber("playlist-wave", waveform(samples, progress, live), move |at, window, cx| match current {
            true => app.read(cx).send(Command::Seek(duration.mul_f32(at))),
            false => app.update(cx, |app, cx| app.play_playlist(&list, None, window, cx)),
        })
        .h(px(100.))
        .mb_8()
        .w_full()
        .child(badge(time(duration), px(31.)).right_0().text_color(rgb(MUTED)))
    });
    let label = |size: f32| {
        div().max_w_full().px_2().truncate().bg(rgb(BACKGROUND)).text_size(px(size)).font_semibold()
    };
    let tint = tint.unwrap_or(0x1b1b1b);
    // The site's gradient is lighter than the one behind a track.
    let lighter = |by: u32| {
        let part = |shift: u32| (((tint >> shift) & 255) * by / 10 + 20).min(200);
        rgb(part(16) << 16 | part(8) << 8 | part(0))
    };
    let (play, list) = (app.clone(), playlist.clone());
    let owner = playlist.user.clone();
    let left = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(
            h_flex()
                .items_start()
                .gap_4()
                .child(
                    h_flex()
                        .id("playlist-play")
                        .flex_none()
                        .size(px(64.))
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .child(Icon::new(if playing { Glyph::Pause } else { Glyph::PlayLarge }).with_size(px(40.)))
                        .fade(|s, at| s.bg(mix(BACKGROUND, 0x333333, at)))
                        .on_click(move |_, window, cx| {
                            play.update(cx, |app, cx| app.play_playlist(&list, None, window, cx));
                        }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(label(28.).line_height(px(52.)).child(playlist.title().to_owned()))
                        .children(owner.map(|user| {
                            label(17.).line_height(px(27.)).child(
                                link("playlist-owner", user.username.clone(), MUTED, TEXT)
                                    .on_click(opener(app, Route::user(&user))),
                            )
                        })),
                )
                .children(
                    playlist.updated_at().and_then(ago).map(|a| div().flex_none().child(format!("Zaktualizowano: {a}"))),
                ),
        )
        .child(div().flex_1())
        .children(wave);
    container()
        .child(
            h_flex()
                .h(px(384.))
                .p_8()
                .gap(px(40.))
                .bg(linear_gradient(135., linear_color_stop(lighter(54), 0.), linear_color_stop(lighter(32), 1.)))
                .child(left)
                .when(wide, |s| s.child(artwork(large, px(320.), false))),
        )
        .child(
            h_flex()
                .pt(px(25.))
                .gap_4()
                .when(wide, |s| s.pr(MORE))
                .child(playlist_actions(playlist, false, app, cx))
                .child(div().flex_1())
                .children(playlist.likes_count.filter(|n| *n > 0).map(|n| tally(Glyph::Heart, n)))
                .children(playlist.reposts_count.filter(|n| *n > 0).map(|n| tally(Glyph::Repost, n))),
        )
}

/// Who made the playlist.
pub fn owner(playlist: &Playlist, app: &Entity<AppState>, cx: &mut App) -> Option<Stateful<Div>> {
    let id = playlist.user.as_ref()?.id;
    let user = app.update(cx, |app, cx| app.user_details(id, cx))?;
    let account = &app.read(cx).account;
    let (following, me) = (account.followings.contains(&id), account.user.as_ref().is_some_and(|u| u.id == id));
    let follow = app.clone();
    Some(
        v_flex()
            .id("owner")
            .w(px(120.))
            .items_center()
            .gap_1()
            .child(
                artwork(user.avatar(200), px(120.), true)
                    .id("owner-avatar")
                    .cursor_pointer()
                    .on_click(opener(app, Route::user(&user))),
            )
            .child(
                h_flex()
                    .mt_1()
                    .max_w_full()
                    .gap_1()
                    .child(
                        link("owner-name", user.username.clone(), TEXT, MUTED)
                            .font_semibold()
                            .on_click(opener(app, Route::user(&user))),
                    )
                    .when(user.verified, |s| s.child(verified())),
            )
            .children(user.followers_count.map(|n| {
                h_flex()
                    .gap(px(2.))
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(Icon::new(Glyph::User).with_size(px(16.)))
                    .child(count(n))
            }))
            .when(!me, |s| {
                s.child(small_follow("owner-follow".into(), following).mt_2().w_full().justify_center().on_click(
                    move |_, window, cx| follow.update(cx, |app, cx| app.toggle(Toggle::Follow, id, window, cx)),
                ))
            }),
    )
}

/// Other playlists of the same user, and who liked and reposted this one.
pub fn more(playlist: &Playlist, app: &Entity<AppState>, cx: &mut App) -> Stateful<Div> {
    let preview = |listing, cx: &mut App| app.update(cx, |app, cx| app.preview(listing, cx)).unwrap_or_default();
    let mut blocks = Vec::new();
    if let Some(user) = &playlist.user {
        let others: Arc<[Item]> = preview(Listing::Playlists(user.id), cx)
            .iter()
            .filter(|i| !matches!(i, Item::Playlist(p) if p.id == playlist.id))
            .take(3)
            .cloned()
            .collect();
        if !others.is_empty() {
            let (open, user) = (app.clone(), Arc::new(user.clone()));
            let all = Box::new(move |cx: &mut App| go(&open, Route::User(user.clone(), Tab::Playlists), cx));
            let title = heading("PLAYLISTY TEGO UŻYTKOWNIKA".into(), Some(("owner-all", "Wyświetl wszystko", all)));
            let rows = (0..others.len())
                .map(|n| div().h(px(80.)).child(mini(("owner-playlist", n), others.clone(), n, app, cx)));
            blocks.push(v_flex().child(title).children(rows.collect::<Vec<_>>()));
        }
    }
    // Generated playlists have no number and no such lists.
    if playlist.id.parse::<u64>().is_ok() {
        let id = || playlist.id.clone();
        for (name, total, listing) in [
            ("POLUBIENIA", playlist.likes_count, Listing::PlaylistLikers(id())),
            ("UDOSTĘPNIENIA", playlist.reposts_count, Listing::PlaylistReposters(id())),
        ] {
            let users = preview(listing, cx);
            if users.is_empty() {
                continue;
            }
            let pictures = users.iter().take(9).enumerate().filter_map(|(n, item)| {
                let Item::User(user) = item else { return None };
                let picture = artwork(user.avatar(100), px(48.), true).when(n > 0, |s| s.ml(px(-14.)));
                let id = SharedString::from(format!("{name}-{n}"));
                Some(picture.id(id).cursor_pointer().on_click(opener(app, Route::user(user))))
            });
            let title = format!("{name}: {}", count(total.unwrap_or(users.len() as u64)));
            blocks.push(v_flex().child(heading(title, None)).child(h_flex().children(pictures.collect::<Vec<_>>())));
        }
    }
    v_flex().id("more").w(px(328.)).gap_6().children(blocks)
}
