//! Stateless pieces several views are built from.

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use sc_core::{
    Command,
    api::{Comment, Item, Track, User},
};

use crate::{
    app_state::{AppState, Toggle, activate, go},
    hover::{Hover, HoverExt as _, mix},
    route::Route,
    text::count,
    theme::{BACKGROUND, Glyph, MUTED, ORANGE, SURFACE, TEXT},
};

/// The widest the content gets.
pub const WIDTH: Pixels = px(1208.);
pub const SIDEBAR: Pixels = px(328.);
pub const MARGIN: Pixels = px(16.);

/// Centers the content like the site does.
pub fn container() -> Div {
    div().w_full().max_w(WIDTH + MARGIN * 2.).mx_auto().px(MARGIN)
}

/// Content width inside a [`container`].
pub fn content_width(window: &Window) -> Pixels {
    (window.viewport_size().width - MARGIN * 2.).min(WIDTH)
}

/// Behind every picture, and in place of missing ones.
fn placeholder(url: Option<&str>) -> Background {
    const COLORS: [u32; 4] = [0x70929c, 0x8e8485, 0xe6846e, 0x846170];
    let sum = url.unwrap_or_default().bytes().fold(0usize, |sum, b| sum * 31 % 10007 + b as usize);
    let (from, to) = (sum % 4, (sum / 4 % 3 + sum + 1) % 4);
    let to = if to == from { (to + 1) % 4 } else { to };
    linear_gradient(135., linear_color_stop(rgb(COLORS[from]), 0.), linear_color_stop(rgb(COLORS[to]), 1.))
}

pub fn artwork(url: Option<String>, size: Pixels, round: bool) -> Div {
    let radius = if round { size / 2. } else { px(4.) };
    div()
        .flex_none()
        .size(size)
        .rounded(radius)
        .bg(placeholder(url.as_deref()))
        .children(url.filter(|url| !url.contains("default_avatar")).map(|url| img(url).size_full().rounded(radius).object_fit(ObjectFit::Cover)))
}

/// The gap between the cards of a grid, and the height of what is below the covers.
pub const GRID_GAP: Pixels = px(25.6);
pub const GRID_TEXT: Pixels = px(105.);

/// How many cards fit next to each other, and their size. Six at full width, as on the site.
pub fn grid(width: Pixels) -> (usize, Pixels) {
    let columns = ((width + GRID_GAP) / px(205.6)).round().max(1.);
    (columns as usize, (width - GRID_GAP * (columns - 1.)) / columns)
}

/// Whether the user liked a track or playlist.
pub fn is_liked(item: &Item, app: &AppState) -> bool {
    match item {
        Item::Track(t) => app.account.likes.contains(&t.id),
        Item::Playlist(p) => match p.id.parse() {
            Ok(id) => app.account.playlist_likes.contains(&id),
            // Mixes have no number; the library says which ones are liked.
            Err(_) => p.post.as_ref().is_some_and(|p| p.is_like()),
        },
        Item::User(_) => false,
    }
}

/// Cover, title and subtitle of any item.
pub fn describe(item: &Item, size: u32) -> (Option<String>, SharedString, SharedString) {
    match item {
        Item::Track(t) => (t.artwork(size), t.title.clone().into(), t.artist().to_owned().into()),
        Item::Playlist(p) => (p.artwork(size), p.title().to_owned().into(), p.subtitle().into()),
        Item::User(u) => {
            let followers = u.followers_count.map(|n| format!("{} obserwujących", count(n)));
            (u.avatar(size), u.username.clone().into(), followers.unwrap_or_default().into())
        }
    }
}

/// A cover with two lines below it, as on the home page and in grids.
pub fn card(
    id: impl Into<ElementId>,
    item: &Item,
    size: Pixels,
    show_like: bool,
    app: &Entity<AppState>,
    cx: &App,
) -> Stateful<Div> {
    let (cover, title, subtitle) = describe(item, 300);
    let locked = item.track().is_some_and(|t| !t.is_playable());
    let liked = is_liked(item, app.read(cx));
    let round = matches!(item, Item::User(_));
    let playing = app.read(cx).is_current(item) && app.read(cx).is_playing();
    let user = match item {
        Item::User(user) => Some(user.clone()),
        _ => None,
    };
    let overlay = (!locked).then(|| CoverButtons { item: item.clone(), size, app: app.clone() });
    v_flex()
        .id(id)
        .flex_none()
        .w(size)
        .cursor_pointer()
        .when(locked, |s| s.opacity(0.5))
        .child(artwork(cover, size, round).id("cover").relative().fade(move |s, at| {
            // What is playing keeps its button.
            let at = if playing { 1. } else { at };
            s.when_some(overlay.filter(|_| at > 0.), |s, overlay| {
                s.child(div().absolute().inset_0().opacity(at).child(overlay))
            })
        }))
        .when_some(user, |s, user| {
            // People have their name centered below the picture.
            s.items_center()
                .child(
                    h_flex()
                        .mt_4()
                        .max_w_full()
                        .gap_1()
                        .child(
                            link("name", user.username.clone(), TEXT, MUTED)
                                .font_semibold()
                                .on_click(opener(app, Route::user(&user))),
                        )
                        .when(user.verified, |s| s.child(crate::track_page::verified())),
                )
                .children(crate::heads::followers(user.followers_count))
        })
        .when(!round, |s| s.child(
            h_flex()
                .mt_2()
                .gap_1()
                .when(liked && show_like, |s| {
                    s.child(Icon::new(Glyph::Heart).with_size(px(16.)).text_color(rgb(MUTED)))
                })
                .when(locked, |s| s.child(Icon::new(IconName::Lock).xsmall()))
                .child(
                    link("title", title, TEXT, MUTED)
                        .font_semibold()
                        .when_some(page_of(item), |s, route| s.on_click(opener(app, route))),
                ),
        )
        .child(
            link("subtitle", subtitle, MUTED, TEXT)
                .font_semibold()
                .when_some(artist_of(item), |s, user| s.on_click(opener(app, Route::user(user)))),
        ))
}

/// The page of an item itself.
pub fn page_of(item: &Item) -> Option<Route> {
    Some(match item {
        Item::Track(track) => Route::Track(track.clone()),
        Item::Playlist(playlist) => Route::Playlist(playlist.clone()),
        Item::User(user) => Route::user(user),
    })
}

/// Who made an item.
pub fn artist_of(item: &Item) -> Option<&User> {
    match item {
        Item::Track(track) => Some(&track.user),
        Item::Playlist(playlist) => playlist.user.as_ref(),
        Item::User(_) => None,
    }
}

/// A click handler that opens `route` and nothing else.
pub fn opener(app: &Entity<AppState>, route: Route) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let app = app.clone();
    move |_, _, cx| {
        cx.stop_propagation();
        go(&app, route.clone(), cx);
    }
}

/// Play, like and follow on top of a cover. Only put together once shown.
#[derive(IntoElement)]
struct CoverButtons {
    item: Item,
    size: Pixels,
    app: Entity<AppState>,
}

impl RenderOnce for CoverButtons {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        cover_buttons(&self.item, self.size, &self.app, cx)
    }
}

fn cover_buttons(item: &Item, size: Pixels, app: &Entity<AppState>, cx: &App) -> Div {
    let state = app.read(cx);
    let playing = state.is_current(item) && state.is_playing();
    let button = |id, icon: Icon, on: bool, what, target| {
        let app = app.clone();
        div()
            .id(id)
            .cursor_pointer()
            .text_color(rgb(if on { ORANGE } else { TEXT }))
            .child(icon.small())
            .fade(|s, at| s.opacity(1. - at * 0.3))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                app.update(cx, |app, cx| app.toggle(what, target, window, cx));
            })
    };
    let user = match item {
        Item::Track(track) => Some(&track.user),
        Item::Playlist(playlist) => playlist.user.as_ref(),
        Item::User(user) => Some(&**user),
    };
    let follow = user.map(|user| {
        let on = state.account.followings.contains(&user.id);
        button("follow", Icon::new(Glyph::Follow), on, Toggle::Follow, user.id)
    });
    let like = item.track().map(|track| {
        let on = state.account.likes.contains(&track.id);
        button("like", Icon::new(Glyph::Heart), on, Toggle::Like, track.id)
    });
    let radius = if matches!(item, Item::User(_)) { size / 2. } else { px(4.) };
    let playlist = match item {
        Item::Playlist(playlist) => Some((playlist.clone(), app.clone())),
        _ => None,
    };
    h_flex()
        .absolute()
        .inset_0()
        .justify_center()
        .rounded(radius)
        .bg(rgba(0xffffff33))
        .when(!matches!(item, Item::User(_)), |s| {
            // For a track the card itself plays.
            s.child(play_button("play", playing, size * 0.35).when_some(playlist, |s, (playlist, app)| {
                s.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    app.update(cx, |app, cx| app.play_playlist(&playlist, None, window, cx));
                })
            }))
        })
        .child(
            h_flex()
                .absolute()
                .bottom(size * 0.07)
                .w_full()
                .justify_center()
                .gap_6()
                .children(like)
                .children(follow),
        )
}

/// A small cover with the artist, the title and the counts, as in the side columns.
/// Under the mouse the cover gets a play button and the row a like and a menu button;
/// anywhere else a click opens the item's page.
pub fn mini(id: impl Into<ElementId>, items: Arc<[Item]>, index: usize, app: &Entity<AppState>, cx: &App) -> Hover {
    let item = &items[index];
    let (cover, title, subtitle) = describe(item, 100);
    let state = app.read(cx);
    let playing = state.is_current(item) && state.is_playing();
    let liked = item.track().is_some_and(|t| state.account.likes.contains(&t.id));
    let play = {
        let (app, items) = (app.clone(), items.clone());
        play_button("mini-play", playing, px(34.)).on_click(move |_, _, cx| {
            cx.stop_propagation();
            activate(&app, &items, index, cx);
        })
    };
    let actions = item.track().map(|track| {
        let (like, menu, queued) = (app.clone(), app.clone(), track.clone());
        let id = track.id;
        move || {
        h_flex()
            .absolute()
            .top_0()
            .right_0()
            .gap_2()
            .child(chip("mini-like", Glyph::Heart, None, liked).on_click(move |_, window, cx| {
                cx.stop_propagation();
                like.update(cx, |app, cx| app.toggle(Toggle::Like, id, window, cx));
            }))
            .child(Button::new("mini-more").ghost().icon(Icon::new(Glyph::More)).dropdown_menu(
                move |m, _, _| {
                    let (app, queued) = (menu.clone(), queued.clone());
                    m.item(PopupMenuItem::new("Dodaj do kolejki").on_click(move |_, _, cx| {
                        app.read(cx).send(Command::Enqueue(queued.clone()));
                    }))
                },
            ))
        }
    });
    let texts = v_flex()
        .flex_1()
        .min_w_0()
        .child(link("mini-artist", subtitle, MUTED, TEXT).font_semibold().when_some(artist_of(item), |s, user| {
            s.on_click(opener(app, Route::user(user)))
        }))
        .child(div().truncate().font_semibold().child(title))
        .children(item.track().map(|t| stats(t, true)))
        .children(match item {
            Item::Playlist(p) => p.likes_count.filter(|n| *n > 0).map(|n| tally(Glyph::Heart, n)),
            _ => None,
        });
    let page = page_of(item).map(|route| opener(app, route));
    h_flex()
        .id(id)
        .relative()
        .gap_4()
        .cursor_pointer()
        .when_some(page, |s, open| s.on_click(open))
        .fade(move |s, at| {
            // What is playing keeps its button.
            let shown = if playing { 1. } else { at };
            let cover = artwork(cover, px(48.), matches!(&items[index], Item::User(_)))
                .relative()
                .when(shown > 0. && !matches!(&items[index], Item::User(_)), |c| {
                    c.child(h_flex().absolute().inset_0().justify_center().opacity(shown).child(play))
                });
            s.child(cover).child(texts).when(at > 0., |s| s.children(actions.map(|a| a().opacity(at))))
        })
}

/// The small caps title of a side column block, with a link to the whole list.
pub fn side_heading(id: &'static str, title: String, on_all: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Div {
    h_flex()
        .justify_between()
        .text_xs()
        .child(div().font_semibold().child(title))
        .child(link(id, "Wyświetl wszystko", MUTED, TEXT).on_click(on_all))
}

/// One line of text that changes color under the mouse.
pub fn link(id: impl Into<ElementId>, text: impl Into<SharedString>, from: u32, to: u32) -> Hover {
    div()
        .id(id)
        .min_w_0()
        .truncate()
        .cursor_pointer()
        .child(title_text(text.into()))
        .fade(move |s, at| s.text_color(mix(from, to, at)))
}

/// Text that may have letters of rare scripts. Their fonts have no bold, and asking for it makes
/// the text system try every installed font, 4 ms per letter, whenever the text appears.
pub fn title_text(text: SharedString) -> StyledText {
    let mut plain: Vec<std::ops::Range<usize>> = Vec::new();
    for (at, c) in text.char_indices().filter(|(_, c)| is_rare(*c)) {
        let end = at + c.len_utf8();
        match plain.last_mut() {
            Some(last) if last.end == at => last.end = end,
            _ => plain.push(at..end),
        }
    }
    StyledText::new(text).with_highlights(plain.into_iter().map(|range| (range, FontWeight::NORMAL.into())))
}

/// Symbols and scripts apart from punctuation, Chinese, Japanese and Korean.
fn is_rare(c: char) -> bool {
    matches!(c as u32, 0x2190..=0x2fff | 0xa000..=0xabff | 0x10000..)
}

/// Opens the sign-in window.
pub fn sign_in_button(id: &'static str, app: &Entity<AppState>, cx: &App) -> Button {
    let app = app.clone();
    Button::new(id)
        .label("Zaloguj się")
        .loading(app.read(cx).is_signing_in())
        .on_click(move |_, window, cx| app.update(cx, |app, cx| app.sign_in(None, window, cx)))
}

/// A small gray icon with a number.
pub fn tally(icon: Glyph, n: u64) -> Div {
    h_flex().gap(px(2.)).text_xs().text_color(rgb(MUTED)).child(Icon::new(icon).with_size(px(16.))).child(count(n))
}

/// Plays and comments; `all` adds likes and reposts.
pub fn stats(track: &Track, all: bool) -> Div {
    let stat = |icon: Icon, n: Option<u64>| n.map(|n| h_flex().gap(px(2.)).child(icon.with_size(px(16.))).child(count(n)));
    h_flex()
        .gap(px(if all { 8. } else { 16. }))
        .text_xs()
        .text_color(rgb(MUTED))
        .children(stat(Icon::new(Glyph::Play), track.playback_count))
        .children(stat(Icon::new(Glyph::Heart), track.likes_count.filter(|_| all)))
        .children(stat(Icon::new(Glyph::Repost), track.reposts_count.filter(|_| all)))
        // The site leaves out a count of no comments.
        .children(stat(Icon::new(Glyph::Comment), track.comment_count.filter(|n| *n > 0)))
}

/// The white circle that plays or pauses.
pub fn play_button(id: impl Into<ElementId>, playing: bool, size: Pixels) -> Hover {
    let icon = match playing {
        true => Glyph::Pause,
        false if size > px(36.) => Glyph::PlayLarge,
        false => Glyph::Play,
    };
    h_flex()
        .id(id)
        .flex_none()
        .size(size)
        .justify_center()
        .rounded_full()
        .bg(rgb(TEXT))
        .text_color(rgb(BACKGROUND))
        .cursor_pointer()
        .child(Icon::new(icon).with_size(size * if size > px(36.) { 0.55 } else { 0.45 }))
        .fade(|s, at| s.bg(mix(TEXT, 0xcccccc, at)))
}

/// A gray button like the ones below a waveform.
pub fn chip(id: impl Into<ElementId>, icon: impl Into<Icon>, label: Option<String>, on: bool) -> Hover {
    h_flex()
        .id(id)
        .h(px(32.))
        .px_3()
        .gap_2()
        .rounded(px(4.))
        .font_semibold()
        .cursor_pointer()
        .when(on, |s| s.text_color(rgb(ORANGE)))
        .child(icon.into().with_size(px(16.)))
        .children(label)
        .fade(|s, at| s.bg(mix(SURFACE, 0x4a4a4a, at)))
}

/// A tab with the white line under the active one.
pub fn tab(id: &'static str, label: &'static str, active: bool) -> Hover {
    h_flex()
        .id(id)
        .px_2()
        .border_b_2()
        .border_color(if active { rgb(TEXT) } else { rgba(0) })
        .font_semibold()
        .cursor_pointer()
        .child(label)
        .fade(move |s, at| s.text_color(mix(MUTED, TEXT, if active { 1. } else { at })))
}

/// Makes `child` clickable to seek; `on_seek` gets a fraction of the width.
pub fn scrubber(
    id: impl Into<ElementId>,
    child: impl IntoElement,
    on_seek: impl Fn(f32, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let measured = bounds.clone();
    div()
        .id(id)
        .relative()
        .cursor_pointer()
        // The waveform shows where the mouse is.
        .on_mouse_move(|_, window, _| window.refresh())
        .on_hover(|_, window, _| window.refresh())
        .on_click(move |event, window, cx| {
            let bounds = bounds.get();
            let at = (event.position().x - bounds.left()) / bounds.size.width;
            on_seek(at.clamp(0., 1.), window, cx);
        })
        .child(canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {}).absolute().size_full())
        .child(child)
}

/// Commenters' avatars along the bottom of a waveform, at the moment they commented.
/// Under the mouse, one shows its comment above it, as on the site.
pub fn comment_markers(comments: &[Comment], duration: std::time::Duration, size: Pixels, top: f32) -> Vec<Div> {
    const MARKERS: usize = 80;
    let length = duration.as_millis().max(1) as f32;
    let mut taken = [false; MARKERS];
    let mut markers = Vec::new();
    // Oldest first, so newer ones are drawn on top.
    for comment in comments.iter().rev() {
        let Some(at) = comment.timestamp else { continue };
        let at = (at as f32 / length).clamp(0., 0.99);
        let slot = (at * MARKERS as f32) as usize;
        if std::mem::replace(&mut taken[slot], true) {
            continue;
        }
        let (name, body) = (comment.user.username.clone(), comment.body.clone());
        let popup = move || {
            h_flex()
                .absolute()
                .bottom(px(20.))
                .left_0()
                .max_w(px(360.))
                .text_xs()
                .line_height(px(16.))
                .child(
                    div().flex_none().px_1().rounded_l(px(4.)).bg(rgb(SURFACE)).font_semibold().child(name),
                )
                .child(div().min_w_0().px_1().truncate().rounded_r(px(4.)).bg(rgb(BACKGROUND)).child(body))
        };
        markers.push(
            div().absolute().top(relative(top)).left(relative(at)).child(
                artwork(comment.user.avatar(100), size, true)
                    .id(("comment", comment.id))
                    .relative()
                    .fade(move |s, at| s.when(at > 0., |s| s.child(popup().opacity(at)))),
            ),
        );
    }
    markers
}

/// Where a waveform is while its track plays, read again on every frame.
#[derive(Clone)]
pub struct Live {
    pub core: sc_core::Core,
    pub duration: std::time::Duration,
}

impl Live {
    fn playing(&self) -> bool {
        self.core.state().borrow().status == sc_core::Status::Playing
    }

    fn progress(&self) -> f32 {
        self.core.position().as_secs_f32() / self.duration.as_secs_f32().max(1.)
    }
}

/// SoundCloud's waveform, drawn the way its website draws it (the "inverted" theme of its
/// waveform module, at 75 % opacity unless it plays or is under the mouse): one sample per bar, made more
/// dynamic, a translucent fill between the bars, and an orange progress that fades into the bar
/// it is on. With `live`, the progress is read again on every frame.
///
/// The site draws it without regard for the screen's scale and lets the browser stretch it, which
/// softens the edges of the bars. So it is a picture here too, stretched by the GPU.
pub fn waveform(samples: Arc<[f32]>, progress: f32, live: Option<Live>) -> impl IntoElement {
    div().id("waveform").size_full().fade(move |s, glow| {
        let playing = live.as_ref().is_some_and(Live::playing);
        let opacity = 0.75 + 0.25 * if playing { 1. } else { glow };
        s.child(div().size_full().opacity(opacity).child(bars(samples, progress, live)))
    })
}

const BAR: u32 = 2;
const STEP: u32 = 3;
/// Around the picture of a waveform, so that nothing else bleeds in where it is stretched. Four
/// units are whole pixels at any usual scale.
const EDGE: u32 = 4;

fn bars(samples: Arc<[f32]>, progress: f32, live: Option<Live>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let playing = live.as_ref().is_some_and(Live::playing);
            let width = f32::from(bounds.size.width);
            let progress = live.as_ref().map_or(progress, Live::progress).clamp(0., 1.);
            let step = STEP as f32;
            let played = progress * width;
            // The bar the progress is on fades in, in tenths.
            let filled = (played / step).floor() * step;
            let fade = ((played - filled) / step * 10.).ceil() as u8;
            // Each bar comes with the gap before it.
            let mut parts = match fade {
                0 => vec![(0., filled, Shade::Played(10)), (filled, width, Shade::Played(0))],
                fade => vec![
                    (0., filled, Shade::Played(10)),
                    (filled, filled + step, Shade::Played(fade)),
                    (filled + step, width, Shade::Played(0)),
                ],
            };
            // Under the mouse: orange ahead of the progress, white behind it.
            let mouse = window.mouse_position();
            if playing && bounds.contains(&mouse) {
                let pointer = (f32::from(mouse.x - bounds.left()) / step).ceil() * step;
                parts = match pointer > filled {
                    true => vec![
                        (0., filled, Shade::Played(10)),
                        (filled, pointer, Shade::Ahead),
                        (pointer, width, Shade::Played(0)),
                    ],
                    false => vec![
                        (0., pointer, Shade::Played(10)),
                        (pointer, filled, Shade::Behind),
                        (filled, width, Shade::Played(0)),
                    ],
                };
            }
            for (from, to, shade) in parts.into_iter().filter(|(from, to, _)| to > from) {
                let gap = (STEP - BAR) as f32;
                let left = bounds.left() + px(if from > 0. { from - gap } else { -gap });
                let right = bounds.left() + px(if to < width { to - gap } else { width + gap });
                let part = Bounds::from_corners(
                    point(left, bounds.top() - px(1.)),
                    point(right, bounds.bottom() + px(1.)),
                );
                window.with_content_mask(Some(ContentMask { bounds: part, ..Default::default() }), |window| {
                    paint_picture(&samples, shade, bounds, window);
                });
            }
            refresh_while_playing(&live, width, window, cx);
        },
    )
    .size_full()
}

/// How the bars are colored.
#[derive(Clone, Copy, PartialEq)]
enum Shade {
    /// From white to the orange of what was played, in tenths.
    Played(u8),
    /// Between the progress and the mouse, on either side.
    Ahead,
    Behind,
}

fn paint_picture(samples: &Arc<[f32]>, shade: Shade, bounds: Bounds<Pixels>, window: &mut Window) {
    type Picture = (Arc<[f32]>, Shade, (u32, u32), Arc<RenderImage>);
    const KEPT: usize = 64;
    thread_local!(static PICTURES: std::cell::RefCell<Vec<Picture>> = Default::default());
    let size = (f32::from(bounds.size.width).round() as u32, f32::from(bounds.size.height).round() as u32);
    if samples.is_empty() || size.0 == 0 || size.1 == 0 {
        return;
    }
    let picture = PICTURES.with_borrow_mut(|pictures| {
        let known = |(s, c, at, _): &Picture| Arc::ptr_eq(s, samples) && *c == shade && *at == size;
        let picture = match pictures.iter().position(known) {
            Some(at) => pictures.remove(at),
            None => {
                let frame = image::Frame::new(draw_bars(samples, size, shade));
                (samples.clone(), shade, size, Arc::new(RenderImage::new(vec![frame])))
            }
        };
        // The ones not shown for longest come first.
        let shown = picture.3.clone();
        pictures.push(picture);
        if pictures.len() > KEPT {
            let _ = window.drop_image(pictures.remove(0).3);
        }
        shown
    });
    let bounds = window.pixel_snap_bounds(bounds).dilate(px(EDGE as f32));
    let _ = window.paint_image(bounds, bounds, Corners::default(), picture, 0, false);
}

/// One pixel per unit of the layout, whatever the scale of the screen, plus an empty edge.
fn draw_bars(samples: &[f32], (width, height): (u32, u32), shade: Shade) -> image::RgbaImage {
    let upper = (height as f32 * 0.7).floor();
    let lower = height as f32 - upper;
    let mix = |from: [f32; 3], to: [f32; 3], at: f32| [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * at);
    const WHITE: [f32; 3] = [255.; 3];
    let amount = match shade {
        Shade::Played(tenths) => tenths.min(10) as f32 / 10.,
        Shade::Ahead => 0.,
        Shade::Behind => 1.,
    };
    // Colors by height, as the site's gradients run over the whole canvas.
    let color = |y: f32, gap: bool| {
        if y >= upper {
            return mix(if gap { WHITE } else { [229.; 3] }, [255., 191., 153.], amount);
        }
        // 255,119,0 at the top to 255,51,0 where the reflection starts.
        let orange = [255., 119. - 68. * (y / upper), 0.];
        let base = mix(WHITE, orange, amount);
        match shade {
            Shade::Ahead if !gap => mix(base, [255., 85., 0.], 0.5),
            Shade::Behind if !gap => mix(base, WHITE, 0.5),
            _ => base,
        }
    };
    let gap_alpha = |y: f32| {
        let t = y / height as f32;
        match t {
            _ if y >= upper => 0.125,
            t if t < 0.28 => t / 0.28 * 0.3,
            t => 0.3 + (t - 0.28) / 0.42 * 0.2,
        }
    };
    // From the top of a bar to its end in the reflection.
    let tops = (0..=width / STEP + 1).map(|i| {
        let at = (i * STEP) as f32 / width as f32;
        let sample = samples.get((at * samples.len() as f32) as usize).copied().unwrap_or(0.);
        let quiet = sample_height(sample);
        ((quiet * upper).floor(), ((1. - quiet) * lower + upper).floor())
    });
    let tops: Vec<_> = tops.collect();
    image::RgbaImage::from_fn(width + EDGE * 2, height + EDGE * 2, |x, y| {
        let inside = (EDGE..EDGE + width).contains(&x) && (EDGE..EDGE + height).contains(&y);
        let (x, y) = (x.saturating_sub(EDGE).min(width), y.saturating_sub(EDGE) as f32);
        let (i, gap) = (x / STEP, x % STEP >= BAR);
        let (mut top, mut bottom) = tops[i as usize];
        if gap {
            // As high as the lower of the two bars next to it.
            let next = tops[i as usize + 1];
            (top, bottom) = (top.max(next.0), bottom.min(next.1));
        }
        // The line between the halves stays empty.
        let filled = inside && y >= top && y < bottom && y != upper - 1.;
        let alpha = match (filled, gap) {
            (false, _) => 0.,
            (true, false) => 1.,
            (true, true) => gap_alpha(y),
        };
        // Empty pixels keep the color, or the edges would get darker when stretched. Blue comes first.
        let [r, g, b] = color(y, gap).map(|c| c.round() as u8);
        image::Rgba([b, g, r, (alpha * 255.) as u8])
    })
}

/// The waveform of a track's page: white, with both halves as tall, and a line where it plays.
pub fn split_waveform(samples: Arc<[f32]>, progress: f32, live: Option<Live>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (width, half) = (f32::from(bounds.size.width), f32::from(bounds.size.height) / 2.);
            let progress = live.as_ref().map_or(progress, Live::progress).clamp(0., 1.) * width;
            let white = |a: f32| Hsla { a, ..Hsla::white() };
            let mut paint = |x: f32, y: f32, w: f32, h: f32, color: Hsla| {
                let at = point(bounds.left() + px(x), bounds.top() + px(y));
                window.paint_quad(fill(Bounds::new(at, size(px(w), px(h))), color));
            };
            for i in 0..(width / 3.) as usize {
                let x = i as f32 * 3.;
                let sample = samples.get((x / width * samples.len() as f32) as usize).copied().unwrap_or(0.);
                let bar = ((1. - sample_height(sample)) * (half - 4.)).max(1.);
                // The part of the bar that was played.
                let played = (progress - x).clamp(0., 2.);
                for (x, w, top, low) in [(x, played, 1., 0.3), (x + played, 2. - played, 0.6, 0.16)] {
                    if w > 0. {
                        paint(x, half - bar, w, bar, white(top));
                        paint(x, half + 1., w, bar, white(low));
                    }
                }
            }
            paint(0., half, width, 1., white(0.6));
            if progress > 0. {
                paint(progress, 0., 1., half * 2., Hsla::white());
            }
            refresh_while_playing(&live, width, window, cx);
        },
    )
    .size_full()
}

/// Draws again once the progress has moved by about a third of a pixel.
fn refresh_while_playing(live: &Option<Live>, width: f32, window: &Window, cx: &mut App) {
    let Some(live) = live.as_ref().filter(|live| live.playing()) else { return };
    let wait = live.duration.as_secs_f32() / width.max(1.) * 0.3;
    let wait = std::time::Duration::from_secs_f32(wait.clamp(1. / 60., 0.5));
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        let _ = handle.update(cx, |_, window, _| window.refresh());
    })
    .detach();
}

/// How much of a half stays empty above a bar, from a sample between 0 and 1. The site
/// raises the quiet part to the power of 2/3, which makes quiet passages lower.
fn sample_height(sample: f32) -> f32 {
    (1. - sample.clamp(0., 1.)).powf(1. / 1.5)
}

#[cfg(test)]
mod tests {
    use super::sample_height;

    #[test]
    fn quiet_parts_get_lower() {
        assert_eq!(sample_height(1.), 0.);
        assert_eq!(sample_height(0.), 1.);
        // Half a sample leaves 63 % empty, not 50 %.
        assert!((sample_height(0.5) - 0.63).abs() < 0.01);
    }
}
