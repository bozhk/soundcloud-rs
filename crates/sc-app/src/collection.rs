use std::{ops::Range, rc::Rc, sync::Arc};

use gpui_kit::{
    assets::IconName,
    base::{VirtualListScrollHandle, v_virtual_list},
    component::{
        Icon, Sizable, StyledExt as _,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use sc_core::{
    Command, Core,
    api::{Item, Listing, Page, Playlist, Post, Result, SearchKind, Track, User},
};

use crate::{
    app_state::{AppState, Toggle, activate, go},
    playlist_head::{self, MORE, OWNER},
    heads::{self, SEARCH_MENU, followers, search_menu},
    hover::{Hover, HoverExt as _, mix},
    route::{Route, Tab},
    side::small_follow,
    smooth::Smooth,
    sticky::sticky,
    text::{ago, count, time},
    theme::{BACKGROUND, Glyph, MUTED, ORANGE, SURFACE, TEXT},
    track_page::verified,
    widgets::{
        GRID_GAP, GRID_TEXT, Live, grid, is_liked, MARGIN, SIDEBAR, artwork, card, chip, comment_markers, container, content_width, describe, link, mini,
        opener, page_of, play_button, scrubber, side_heading, stats, waveform,
    },
};

const COVER: Pixels = px(160.);
const LIST_GAP: Pixels = px(40.);
const PREVIEW_ROW: Pixels = px(48.);
const ASIDE_GAP: Pixels = px(64.);
/// The title of a profile's list, and of one in the library.
const TITLE: Pixels = px(84.);
const SECTION: Pixels = px(88.);
/// The most tracks an opened playlist shows at once; the rest scroll.
const OPEN_ROWS: usize = 10;

/// What goes next to the list.
#[derive(Clone)]
pub enum Aside {
    /// Nothing, the list has all the room.
    None,
    /// The kinds of results, on the left.
    Search(SearchKind, String),
    /// Counts, likes and followings of this user.
    Profile(u64),
    /// New tracks, suggestions and likes, next to the feed.
    Feed,
    /// Who made the playlist on the left, related lists on the right.
    Playlist(Arc<Playlist>),
}

/// The line above each post of the feed.
const POSTER: Pixels = px(56.);
/// A line a reposter wrote above the post.
const CAPTION: Pixels = px(28.);

/// What scrolls away above the list, like the banner of a profile.
pub struct Header {
    pub view: AnyView,
    pub height: Pixels,
    /// Shown below the view, next to the aside.
    pub title: Option<&'static str>,
    pub tools: Tools,
}

/// What can be done with the list, to the right of its title.
#[derive(Clone, Copy, PartialEq)]
pub enum Tools {
    None,
    Filter,
    /// Also choose between a grid and rows.
    View,
    /// The filter is in the header, next to what was played recently.
    History,
    /// Also choose between the playlists made and the ones liked.
    Owner,
}

/// Whose playlists are listed in the library.
#[derive(Clone, Copy, PartialEq)]
enum Owner {
    All,
    Made,
    Liked,
}

impl Owner {
    fn label(self) -> &'static str {
        match self {
            Self::All => "Wszystkie",
            Self::Made => "Utworzono",
            Self::Liked => "Polubiono",
        }
    }
}

/// A line of the list.
#[derive(Clone, Copy)]
enum Row {
    Header,
    /// Cards of a grid, starting at this index into the visible items.
    Cards(usize),
    Item(usize),
    Line(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Listing(Listing),
    /// Playlist id.
    Playlist(String),
}

#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Grid,
    List,
    /// One short line per track.
    Lines,
}

/// Any list of things, as a grid or as rows with waveforms. Loads more while scrolling.
pub struct Collection {
    app: Entity<AppState>,
    source: Source,
    view: View,
    items: Vec<Item>,
    next_href: Option<String>,
    error: Option<String>,
    load: Option<Task<()>>,
    filter: Entity<InputState>,
    /// Whether the history is about to be cleared, after the first click.
    confirm_clear: bool,
    owner: Owner,
    reply: Entity<InputState>,
    scroll: VirtualListScrollHandle,
    smooth: Smooth,
    /// Changes with the source, which frees the covers of the old one.
    generation: usize,
    /// The user whose profile is shown next to the list.
    aside: Aside,
    header: Option<Header>,
    /// All tracks of playlists opened in place, by id; `None` while loading.
    opened: std::collections::HashMap<String, Option<Arc<[Arc<Track>]>>>,
    /// Whether the last frame had room for the aside.
    wide: bool,
    _subscriptions: [Subscription; 3],
}

impl Collection {
    pub fn new(app: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filtruj"));
        let reply = cx.new(|cx| InputState::new(window, cx).placeholder("Napisz komentarz"));
        let _subscriptions = [
            cx.subscribe_in(&reply, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.post(window, cx);
                }
            }),
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.subscribe(&filter, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            app,
            source: Source::Listing(Listing::Feed),
            view: View::List,
            items: Vec::new(),
            next_href: None,
            error: None,
            load: None,
            filter,
            confirm_clear: false,
            owner: Owner::All,
            reply,
            scroll: VirtualListScrollHandle::new(),
            smooth: Smooth::default(),
            generation: 0,
            aside: Aside::None,
            header: None,
            opened: Default::default(),
            wide: true,
            _subscriptions,
        }
    }

    pub fn show(
        &mut self,
        source: Source,
        view: View,
        (aside, header): (Aside, Header),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.source = source;
        (self.aside, self.header) = (aside, Some(header));
        self.view = view;
        self.generation += 1;
        self.next_href = None;
        self.error = None;
        self.load = None;
        self.items.clear();
        self.opened.clear();
        self.filter.update(cx, |filter, cx| filter.set_value("", window, cx));
        self.owner = Owner::All;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.load(cx);
        cx.notify();
    }

    /// Loads the first page, or the next one if there is any.
    fn load(&mut self, cx: &mut Context<Self>) {
        let core = self.app.read(cx).core.clone();
        let request = fetch(core.clone(), self.source.clone(), self.next_href.take());
        let request = core.runtime().spawn(request);
        self.load = Some(cx.spawn(async move |this, cx| {
            let page = request.await;
            let _ = this.update(cx, |this, cx| {
                this.load = None;
                match page {
                    Ok(Ok(page)) => {
                        let belongs = |item: &Item| match &this.source {
                            Source::Listing(listing) => listing.includes(item),
                            _ => true,
                        };
                        let items: Vec<_> = page.collection.into_iter().filter(belongs).collect();
                        this.items.extend(items);
                        this.next_href = page.next_href;
                        // A page may have had little for this list.
                        if this.items.len() < 12 && this.next_href.is_some() {
                            this.load(cx);
                        }
                    }
                    Ok(Err(e)) => this.error = Some(e.to_string()),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn is_feed(&self) -> bool {
        self.source == Source::Listing(Listing::Feed)
    }

    /// Indices of the items that match the filter.
    fn visible(&self, cx: &App) -> Vec<usize> {
        let filter = self.filter.read(cx).value().trim().to_lowercase();
        let hide_reposts = self.is_feed() && !self.app.read(cx).feed_reposts;
        let me = self.app.read(cx).account.user.as_ref().map(|u| u.id);
        let owner = self.owner;
        let shown = |item: &Item| {
            let own = match item {
                Item::Playlist(p) => Some(p.user.as_ref().map(|u| u.id) == me),
                _ => None,
            };
            let right = match (owner, own) {
                (Owner::Made, Some(own)) => own,
                (Owner::Liked, Some(own)) => !own,
                _ => true,
            };
            right && !(hide_reposts && post_of(item).is_some_and(|p| p.is_repost()))
        };
        let matches = |item: &Item| {
            let (_, title, subtitle) = describe(item, 100);
            title.to_lowercase().contains(&filter) || subtitle.to_lowercase().contains(&filter)
        };
        (0..self.items.len())
            .filter(|&i| shown(&self.items[i]) && (filter.is_empty() || matches(&self.items[i])))
            .collect()
    }

    fn activate(&self, index: usize, cx: &mut Context<Self>) {
        activate(&self.app, &self.items, index, cx);
    }

    fn load_more(&mut self, end: usize, total: usize, cx: &mut Context<Self>) {
        if self.next_href.is_some() && self.load.is_none() && end + 3 > total {
            self.load(cx);
        }
    }

    fn title_height(&self) -> Pixels {
        match self.header.as_ref().map(|h| (h.title, h.tools)) {
            Some((None, Tools::None)) | None => px(0.),
            Some((_, Tools::None)) => TITLE,
            Some((_, Tools::History)) => px(63.),
            Some(_) => SECTION,
        }
    }

    /// The title of the list, with the filter next to it.
    fn title_row(&self, header: &Header, window: &Window, cx: &Context<Self>) -> Div {
        let row = h_flex().h(self.title_height()).pr(self.insets(window).1);
        if header.tools == Tools::None {
            let title = div().text_size(px(22.)).line_height(px(28.)).font_semibold();
            return row.pt_2().children(header.title.map(|t| title.child(t)));
        }
        let view = |id, icon: IconName, view| {
            chip(id, icon, None, self.view == view).on_click(cx.listener(move |this, _, _, cx| {
                this.view = view;
                cx.notify();
            }))
        };
        row.gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(17.))
                    .line_height(px(24.))
                    .font_semibold()
                    .children(header.title),
            )
            .when(header.tools == Tools::View, |s| {
                s.child(div().text_color(rgb(MUTED)).child("Wyświetl"))
                    .child(view("grid", IconName::LayoutGrid, View::Grid))
                    .child(view("list", IconName::List, View::List))
            })
            .when(header.tools == Tools::Owner, |s| {
                let this = cx.entity();
                s.child(
                    Button::new("owner")
                        .ghost()
                        .h(px(36.))
                        .bg(rgb(SURFACE))
                        .label(self.owner.label())
                        .icon(IconName::ChevronDown)
                        .dropdown_menu(move |m, _, _| {
                            [Owner::All, Owner::Made, Owner::Liked].into_iter().fold(m, |m, owner| {
                                let this = this.clone();
                                m.item(PopupMenuItem::new(owner.label()).on_click(move |_, _, cx| {
                                    this.update(cx, |this, cx| {
                                        this.owner = owner;
                                        cx.notify();
                                    })
                                }))
                            })
                        }),
                )
            })
            .when(header.tools != Tools::History, |s| s.child(self.filter_field()))
            .when(header.tools == Tools::History, |s| s.pb_6())
    }

    fn filter_field(&self) -> Div {
        h_flex()
            .ml_2()
            .w(px(306.))
            .h(px(36.))
            .px_1()
            .rounded(px(4.))
            .bg(rgb(SURFACE))
            .child(Input::new(&self.filter).appearance(false).cleanable(true))
    }

    /// Next to the title above what was played recently.
    fn history_tools(&self, cx: &mut Context<Self>) -> Div {
        let label = if self.confirm_clear { "Na pewno? Kliknij jeszcze raz" } else { "Wyczyść całą historię" };
        let clear = link("clear-history", label, TEXT, MUTED).font_semibold().on_click(cx.listener(
            // Too much to lose to a stray click, so it takes two.
            |this, _, window, cx| {
                if !std::mem::replace(&mut this.confirm_clear, true) {
                    return cx.notify();
                }
                this.confirm_clear = false;
                this.items.clear();
                cx.notify();
                this.app.update(cx, |app, cx| app.clear_history(window, cx));
            },
        ));
        let tools = h_flex().h(heads::SECTION).justify_end().gap_3().child(clear).child(self.filter_field());
        div().absolute().top(heads::TABS).left_0().right_0().child(container().child(tools))
    }

    /// Room taken on the left and right of the rows.
    fn insets(&self, window: &Window) -> (Pixels, Pixels) {
        let none = px(0.);
        match self.aside {
            Aside::Profile(_) | Aside::Feed if has_aside(window) => (none, SIDEBAR + ASIDE_GAP),
            Aside::Playlist(_) if has_aside(window) => (OWNER, MORE),
            Aside::Playlist(_) => (OWNER, none),
            Aside::Search(..) if content_width(window) > px(900.) => (SEARCH_MENU, none),
            _ => (none, none),
        }
    }

    fn width(&self, window: &Window) -> Pixels {
        let (left, right) = self.insets(window);
        content_width(window) - left - right
    }

    /// The lines of the list with their heights.
    fn layout(&self, window: &Window, cx: &App) -> Vec<(Row, Pixels)> {
        let visible = self.visible(cx);
        let mut rows = Vec::new();
        if let Some(header) = &self.header {
            rows.push((Row::Header, header.height + self.title_height()));
        }
        match self.view {
            View::Grid => {
                let (columns, size) = grid(self.width(window));
                let height = size + GRID_TEXT;
                rows.extend((0..visible.len()).step_by(columns).map(|at| (Row::Cards(at), height)));
            }
            View::Lines => rows.extend(visible.iter().map(|&i| (Row::Line(i), PREVIEW_ROW))),
            View::List => rows.extend(visible.iter().map(|&i| (Row::Item(i), self.row_height(&self.items[i], cx)))),
        }
        rows
    }

    fn rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let layout = self.layout(window, cx);
        self.load_more(range.end, layout.len(), cx);
        let (visible, (columns, size)) = (self.visible(cx), grid(self.width(window)));
        layout[range.start.min(layout.len())..range.end.min(layout.len())]
            .iter()
            .map(|&(row, height)| match row {
                Row::Header => {
                    let header = self.header.as_ref().expect("a header row has a header");
                    let view = header.view.clone();
                    div()
                        .relative()
                        .w_full()
                        .h(height)
                        .child(div().h(header.height).child(view))
                        .child(container().child(self.title_row(header, window, cx)))
                        .when(header.tools == Tools::History, |s| s.child(self.history_tools(cx)))
                }
                Row::Cards(at) => {
                    let cards = visible.iter().skip(at).take(columns).map(|&i| {
                        card(("card", i), &self.items[i], size, true, &self.app, cx)
                            .on_click(cx.listener(move |this, _, _, cx| this.activate(i, cx)))
                    });
                    self.list_row(height, window, h_flex().items_start().gap(GRID_GAP).children(cards.collect::<Vec<_>>()))
                }
                Row::Line(i) => {
                    let line = self.items[i].track().map(|track| {
                        let current = self.app.read(cx).is_current(&self.items[i]);
                        track_line(SharedString::from(format!("line-{i}")), i, track, current, &self.app)
                            .on_click(cx.listener(move |this, _, _, cx| this.activate(i, cx)))
                    });
                    self.list_row(height, window, div().children(line))
                }
                Row::Item(i) => self.list_row(height, window, self.row(i, cx)),
            })
            .collect()
    }

    /// Plays the item, or one track of it if it is a playlist.
    fn play(&self, index: usize, track: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        match &self.items[index] {
            Item::Playlist(playlist) => {
                let chosen = self.tracks_of(playlist).iter().find(|t| Some(t.id) == track).cloned();
                if let Some(locked) = chosen.filter(|t| !t.is_playable()) {
                    return cx.open_url(&locked.permalink_url);
                }
                self.app.update(cx, |app, cx| app.play_playlist(playlist, track, window, cx));
            }
            _ => self.activate(index, cx),
        }
    }

    /// Whether a row has the field for a comment, as the track that plays does.
    fn has_reply(&self, item: &Item, cx: &App) -> bool {
        let app = self.app.read(cx);
        item.track().is_some() && app.account.user.is_some() && app.is_current(item)
    }

    fn post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.reply.read(cx).value().trim().to_owned();
        let Some(track) = self.app.read(cx).player.track().cloned().filter(|_| !body.is_empty()) else { return };
        self.reply.update(cx, |input, cx| input.set_value("", window, cx));
        self.app.update(cx, |app, cx| app.post_comment(&track, body, window, cx));
    }

    fn reply(&self, cx: &Context<Self>) -> Div {
        let me = self.app.read(cx).account.user.clone();
        h_flex()
            .h(px(36.))
            .mt_5()
            .mb_2()
            .gap_2()
            .children(me.map(|me| artwork(me.avatar(100), px(32.), true)))
            .child(
                h_flex()
                    .flex_1()
                    .h_full()
                    .px_1()
                    .rounded(px(3.))
                    .bg(rgb(SURFACE))
                    .child(Input::new(&self.reply).appearance(false)),
            )
            .child(
                h_flex()
                    .id("send-reply")
                    .w(px(48.))
                    .h_full()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .child(Icon::new(IconName::Send).with_size(px(20.)).text_color(rgb(MUTED)))
                    .fade(|s, at| s.bg(mix(0x1c1c1c, SURFACE, at)))
                    .on_click(cx.listener(|this, _, window, cx| this.post(window, cx))),
            )
    }

    /// A person among search results.
    fn person(&self, user: &Arc<User>, cx: &Context<Self>) -> Div {
        let (id, app) = (user.id, self.app.clone());
        let following = self.app.read(cx).account.followings.contains(&id);
        h_flex()
            .h(COVER)
            .gap_4()
            .child(
                artwork(user.avatar(300), COVER, true)
                    .id(("person-avatar", id))
                    .cursor_pointer()
                    .on_click(opener(&self.app, Route::user(user))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_1()
                    .child(
                        h_flex()
                            .max_w_full()
                            .gap_1()
                            .child(
                                link(("person", id), user.username.clone(), TEXT, MUTED)
                                    .font_semibold()
                                    .on_click(opener(&self.app, Route::user(user))),
                            )
                            .when(user.verified, |s| s.child(verified())),
                    )
                    .children(
                        user.about().map(|a| div().font_semibold().text_color(rgb(MUTED)).child(a.to_owned())),
                    )
                    .children(followers(user.followers_count)),
            )
            .child(small_follow(SharedString::from(format!("person-follow-{id}")), following).on_click(
                move |_, window, cx| app.update(cx, |app, cx| app.toggle(Toggle::Follow, id, window, cx)),
            ))
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let item = &self.items[i];
        if let Item::User(user) = item {
            return self.person(user, cx);
        }
        let app = self.app.read(cx);
        let (cover, title, subtitle) = describe(item, 300);
        let track = item.track().cloned();
        let locked = track.as_ref().is_some_and(|t| !t.is_playable());
        let current = app.is_current(item);
        let playing = current && app.is_playing();
        let (artist, preview, post) = match item {
            Item::Track(track) => (Some(track.user.clone()), &[][..], track.post.clone()),
            Item::Playlist(playlist) => (playlist.user.clone(), self.tracks_of(playlist), playlist.post.clone()),
            Item::User(_) => (None, &[][..], None),
        };
        let feed = self.is_feed();
        // The feed says who reposted it above the row.
        let poster = post.clone().filter(|_| feed).map(|post| self.poster(i, &post));
        let repost = post.filter(|p| p.is_repost() && !feed).map(|post| self.reposter(i, &post));
        // A playlist shows the waveform of its track that is playing.
        let wave = match item {
            Item::Playlist(_) if current => app.player.track().cloned(),
            _ => track.clone().or(preview.iter().find(|t| t.is_playable()).or(preview.first()).cloned()),
        };
        let wave = wave.map(|track| self.wave(i, &track, cx));
        let reply = self.has_reply(item, cx).then(|| self.reply(cx));
        let actions = match item {
            Item::Track(track) => Some(self.actions(track, !feed || self.wide, cx)),
            Item::Playlist(playlist) => Some(playlist_actions(playlist, true, &self.app, cx)),
            Item::User(_) => None,
        };
        let preview: Vec<_> = preview.iter().enumerate().map(|(n, t)| self.preview(i, n, t, cx)).collect();
        // Opens the whole playlist in place, as on the site.
        let (open, total) = match item {
            Item::Playlist(p) => (self.opened.get(&p.id).map(Option::is_some), p.track_count),
            _ => (None, 0),
        };
        let total = match open {
            None if !preview.is_empty() && total as usize > preview.len() => {
                Some(link(("all", i), format!("Wyświetl utwory: {total}"), TEXT, MUTED).font_semibold().into_any_element())
            }
            Some(false) => Some(Spinner::new().into_any_element()),
            _ => None,
        };
        let shown = preview.len().min(OPEN_ROWS);
        let preview = (!preview.is_empty()).then(|| match open {
            Some(true) => div()
                .id(("tracks", i))
                .h(PREVIEW_ROW * shown as f32)
                .overflow_y_scroll()
                .child(v_flex().children(preview))
                .into_any_element(),
            _ => v_flex().children(preview).into_any_element(),
        });
        let app = self.app.clone();
        // A genre below the date pushes the waveform down a little, closer to the buttons.
        let tagged = track.as_ref().is_some_and(|t| t.genre.as_ref().is_some_and(|g| !g.is_empty()));
        let tag = if tagged && !locked && !feed { px(2.) } else { px(0.) };

        let row = h_flex()
            .items_start()
            .gap_6()
            .when(locked, |s| s.opacity(0.5))
            .child(
                artwork(cover, COVER, matches!(item, Item::User(_)))
                    .id(("cover", i))
                    .cursor_pointer()
                    .fade(|s, at| s.opacity(1. - at * 0.2))
                    // Like on the site, the cover is a link; only the round button plays.
                    .when_some(page_of(item), |s, route| s.on_click(opener(&self.app, route))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(
                        h_flex()
                            .h(px(44.) + tag)
                            .items_start()
                            .gap_3()
                            .when(!matches!(item, Item::User(_)), |s| {
                                s.child(play_button(("play", i), playing, px(40.)).on_click(
                                    cx.listener(move |this, _, window, cx| this.play(i, None, window, cx)),
                                ))
                            })
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_start()
                                    .child(
                                        h_flex()
                                            .max_w_full()
                                            .gap_1()
                                            .child(
                                                link(("artist", i), subtitle, MUTED, TEXT)
                                                    .font_semibold()
                                                    .when_some(artist, |s, artist| {
                                                        s.on_click(move |_, _, cx| {
                                                            go(&app, Route::user(&artist), cx)
                                                        })
                                                    }),
                                            )
                                            .children(repost),
                                    )
                                    .child(
                                        link(("title", i), title, TEXT, MUTED)
                                            .max_w_full()
                                            .font_semibold()
                                            .when_some(page_of(item), |s, route| {
                                                s.on_click(opener(&self.app, route))
                                            }),
                                    ),
                            )
                            .children(match item {
                                Item::Track(track) => {
                                    Some(details(track.posted_at(), track.genre.as_ref(), locked, !feed))
                                }
                                Item::Playlist(p) if matches!(self.aside, Aside::Search(..)) => Some(details(p.made_at(), p.genre.as_ref(), false, true)),
                                _ => None,
                            }),
                    )
                    .children(wave.map(|wave| div().mb(-tag).child(wave)))
                    .children(reply)
                    .children(preview)
                    .children(total.map(|total| {
                        let open = cx.listener(move |this, _, _, cx| this.open(i, cx));
                        div().id(("open", i)).h(px(24.)).child(total).on_click(open)
                    }))
                    .children(actions),
            );
        v_flex().children(poster).child(row)
    }

    /// The tracks a playlist shows: all of them once opened, else the few that came along.
    fn tracks_of<'a>(&'a self, playlist: &'a sc_core::api::Playlist) -> &'a [Arc<Track>] {
        match self.opened.get(&playlist.id) {
            Some(Some(all)) => all,
            _ => &playlist.preview,
        }
    }

    /// Loads all tracks of the playlist at `i` to show them in place.
    fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        let Item::Playlist(playlist) = &self.items[i] else { return };
        let id = playlist.id.clone();
        if self.opened.contains_key(&id) {
            return;
        }
        self.opened.insert(id.clone(), None);
        let core = self.app.read(cx).core.clone();
        let request = core.runtime().clone().spawn({
            let id = id.clone();
            async move { core.api().playlist_tracks(&id).await }
        });
        cx.spawn(async move |this, cx| {
            let tracks = request.await;
            let _ = this.update(cx, |this, cx| {
                match tracks {
                    Ok(Ok(tracks)) => {
                        this.opened.insert(id, Some(tracks.into_iter().map(Arc::new).collect()));
                    }
                    _ => {
                        this.opened.remove(&id);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// "Użytkownik name ↻ udostępnił utwór 2 godziny temu", above a post of the feed.
    fn poster(&self, i: usize, post: &Post) -> Div {
        let (app, user) = (self.app.clone(), post.user.clone());
        let what = match (post.is_repost(), post.kind.starts_with("playlist")) {
            (true, false) => "udostępnił utwór",
            (true, true) => "udostępnił playlistę",
            (false, false) => "opublikował utwór",
            (false, true) => "opublikował playlistę",
        };
        let when = ago(&post.created_at).unwrap_or_default();
        let caption = post.caption.clone().filter(|c| !c.trim().is_empty());
        let header = h_flex()
            .h(POSTER)
            .pb_2()
            .gap_1()
            .text_color(rgb(MUTED))
            .child(artwork(post.user.avatar(100), px(32.), true).mr_3())
            .child("Użytkownik")
            .child(
                link(("poster", i), post.user.username.clone(), TEXT, MUTED)
                    .flex_shrink_0()
                    .font_semibold()
                    .on_click(move |_, _, cx| go(&app, Route::user(&user), cx)),
            )
            .when(post.is_repost(), |s| s.child(Icon::new(Glyph::Repost).with_size(px(16.))))
            .child(div().flex_none().child(format!("{what} {when}")));
        v_flex().child(header).when_some(caption, |s, text| {
            s.child(div().h(CAPTION).overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(rgb(TEXT)).child(text))
        })
    }

    /// "↻ name" after the artist of something a user reposted.
    fn reposter(&self, i: usize, post: &Post) -> Div {
        let (app, user) = (self.app.clone(), post.user.clone());
        h_flex()
            .flex_none()
            .max_w(px(240.))
            .gap_1()
            .text_color(rgb(MUTED))
            .child(Icon::new(Glyph::Repost).with_size(px(16.)))
            .child(
                link(("reposter", i), post.user.username.clone(), MUTED, TEXT)
                    .on_click(move |_, _, cx| go(&app, Route::user(&user), cx)),
            )
    }

    /// One of the tracks listed below a playlist.
    fn preview(&self, i: usize, n: usize, track: &Arc<Track>, cx: &Context<Self>) -> Hover {
        let id = track.id;
        let current = self.app.read(cx).is_current(&Item::Track(track.clone()));
        track_line(SharedString::from(format!("preview-{i}-{n}")), n, track, current, &self.app)
            .on_click(cx.listener(move |this, _, window, cx| this.play(i, Some(id), window, cx)))
    }
    /// The waveform of a track that belongs to item `i`.
    fn wave(&self, i: usize, track: &Arc<Track>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let samples = self.app.update(cx, |app, cx| app.waveform(track, cx));
        let (id, duration) = (track.id, track.duration());
        let comments = self.app.update(cx, |app, cx| app.comments(id, cx)).unwrap_or_default();
        let app = self.app.read(cx);
        let playing = app.is_playing();
        let position = app.core.position().as_secs_f32() / duration.as_secs_f32().max(1.);
        let progress = app.is_current(&Item::Track(track.clone())).then_some(position);
        let live = progress.map(|_| Live { core: app.core.clone(), duration });
        let this = cx.entity();
        scrubber(("wave", i), waveform(samples, progress.unwrap_or(0.), live), move |at, window, cx| {
            this.update(cx, |this, cx| match progress {
                Some(_) if playing => this.app.read(cx).send(Command::Seek(duration.mul_f32(at))),
                Some(_) => this.app.read(cx).send(Command::Toggle),
                None => this.play(i, Some(id), window, cx),
            });
        })
        .h(px(60.))
        .w_full()
        .children(comment_markers(&comments, duration, px(8.), 0.7))
        // Where it plays, in orange, once it was started.
        .children(progress.filter(|p| *p > 0.).map(|p| {
            badge(time(duration.mul_f32(p.min(1.))), px(19.)).left_0().text_color(rgb(0xff6500))
        }))
        .child(badge(time(duration), px(19.)).right_0().text_color(rgb(MUTED)))
    }

    /// Without `counts`, as in a narrow feed, the buttons are only icons.
    fn actions(&self, track: &Arc<Track>, counts: bool, cx: &Context<Self>) -> Div {
        let account = &self.app.read(cx).account;
        let toggle = |what| {
            let (app, id) = (self.app.clone(), track.id);
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                app.update(cx, |app, cx| app.toggle(what, id, window, cx));
            }
        };
        let count = |n: Option<u64>| n.filter(|_| counts).map(crate::text::count);
        let (link, open) = (track.permalink_url.clone(), track.permalink_url.clone());
        let (app, queued) = (self.app.clone(), track.clone());
        h_flex()
            .gap_4()
            .child(
                chip(
                    ("like", track.id),
                    Glyph::Heart,
                    count(track.likes_count),
                    account.likes.contains(&track.id),
                )
                .on_click(toggle(Toggle::Like)),
            )
            .child(
                chip(
                    ("repost", track.id),
                    Glyph::Repost,
                    count(track.reposts_count),
                    account.reposts.contains(&track.id),
                )
                .on_click(toggle(Toggle::Repost)),
            )
            .child(
                chip(("share", track.id), Glyph::Share, None, false)
                    .on_click(move |_, _, cx| cx.open_url(&open)),
            )
            .child(chip(("copy", track.id), Glyph::Copy, None, false).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
            }))
            .child(Button::new(("more", track.id)).ghost().w(px(40.)).h(px(32.)).bg(rgb(SURFACE)).icon(Icon::new(Glyph::More).with_size(px(16.))).dropdown_menu(
                move |menu, _, _| {
                    let (app, queued) = (app.clone(), queued.clone());
                    menu.item(PopupMenuItem::new("Dodaj do kolejki").on_click(move |_, _, cx| {
                        app.read(cx).send(Command::Enqueue(queued.clone()));
                    }))
                },
            ))
            .children(track.purchase_url.clone().filter(|u| !u.is_empty()).map(|url| {
                h_flex()
                    .id(("buy", track.id))
                    .px_2()
                    .h(px(32.))
                    .cursor_pointer()
                    .child(Icon::new(Glyph::Cart).small())
                    .fade(|s, at| s.text_color(mix(TEXT, MUTED, at)))
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }))
            .child(div().flex_1())
            .child(stats(track, false))
    }

    fn row_height(&self, item: &Item, cx: &App) -> Pixels {
        let content = match item {
            // Header, waveform, tracks and the link below them, with gaps in between.
            Item::Playlist(p) if !p.preview.is_empty() => {
                let (rows, link) = match self.opened.get(&p.id) {
                    Some(Some(all)) => (all.len().min(OPEN_ROWS), px(0.)),
                    _ if p.track_count as usize > p.preview.len() => (p.preview.len(), px(12. + 24.)),
                    _ => (p.preview.len(), px(0.)),
                };
                // The buttons come last.
                px(44. + 12. + 60. + 12. + 12. + 32.) + link + PREVIEW_ROW * rows as f32
            }
            _ => COVER,
        };
        // Posts of the feed are a little closer together.
        let poster = if self.is_feed() && post_of(item).is_some() { POSTER - px(8.) } else { px(0.) };
        let caption = post_of(item).filter(|p| self.is_feed() && p.caption.as_ref().is_some_and(|c| !c.trim().is_empty()));
        let poster = poster + if caption.is_some() { CAPTION } else { px(0.) };
        // The field, its margins and the gap.
        let reply = if self.has_reply(item, cx) { px(36. + 20. + 8. + 12.) } else { px(0.) };
        content.max(COVER) + LIST_GAP + poster + reply
    }

    /// Auto margins do not work on the list's direct children, hence the wrapper.
    fn list_row(&self, height: Pixels, window: &Window, child: impl IntoElement) -> Div {
        let (left, right) = self.insets(window);
        div().w_full().h(height).child(container().child(div().pl(left).pr(right).child(child)))
    }

    fn aside(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        match &self.aside {
            Aside::Profile(id) if has_aside(window) => self.profile_aside(*id, cx),
            Aside::Feed if has_aside(window) => Some(self.feed_aside(cx)),
            Aside::Playlist(playlist) if has_aside(window) => Some(playlist_head::more(playlist, &self.app, cx)),
            _ => None,
        }
    }

    /// The same column as next to the home page.
    fn feed_aside(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let blocks = crate::side::discovery(&self.app, cx);
        v_flex().id("aside").w(SIDEBAR).flex_none().gap_4().children(blocks.into_iter().map(|b| b.flex_none()))
    }

    /// Counts, bio, a few likes and followings of the user whose page this is.
    fn profile_aside(&self, id: u64, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let user = self.app.update(cx, |app, cx| app.user_details(id, cx))?;
        let me = self.app.read(cx).account.user.as_ref().is_some_and(|u| u.id == id);
        let likes = self.app.update(cx, |app, cx| app.preview(Listing::Likes(id), cx)).unwrap_or_default();
        let followings =
            self.app.update(cx, |app, cx| app.preview(Listing::Followings(id), cx)).unwrap_or_default();
        let stat = |label: &'static str, n: Option<u64>| {
            v_flex()
                .flex_1()
                .child(div().font_semibold().text_color(rgb(MUTED)).child(label))
                .child(div().text_size(px(28.)).font_bold().child(n.map(count).unwrap_or_default()))
        };
        let all = |tab: Tab| {
            let (app, user) = (self.app.clone(), user.clone());
            let route = if me { Route::Library(tab) } else { Route::User(user, tab) };
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| go(&app, route.clone(), cx)
        };
        let liked = (!likes.is_empty()).then(|| {
            let total = user.likes_count.unwrap_or(likes.len() as u64);
            v_flex()
                .gap_4()
                .child(side_heading("all-likes", format!("POLUBIENIA: {}", count(total)), all(Tab::Likes)))
                .children((0..likes.len().min(3)).map(|n| mini(("aside-like", n), likes.clone(), n, &self.app, cx)))
        });
        let followed = (!followings.is_empty()).then(|| {
            let total = user.followings_count.unwrap_or(followings.len() as u64);
            let heading = format!("OBSERWOWANI: {}", count(total));
            v_flex()
                .gap_4()
                .child(side_heading("all-followings", heading, all(Tab::Following)))
                .children(followings.iter().take(3).enumerate().filter_map(|(n, item)| match item {
                    Item::User(user) => Some(crate::side::user_row(("aside-user", n), user, &self.app, cx)),
                    _ => None,
                }))
        });
        Some(
            v_flex()
                .id("aside")
                .w(SIDEBAR)
                .flex_none()
                .gap_8()

                .child(
                    v_flex()
                        .flex_none()
                        .gap_4()
                        .child(
                            h_flex()
                                .child(stat("Obserwujący", user.followers_count))
                                .child(stat(if me { "Obserwujesz" } else { "Obserwowani" }, user.followings_count))
                                .child(stat("Utwory", user.track_count)),
                        )
                        .children(user.description.clone().filter(|d| !d.is_empty())),
                )
                // In a scrolling column the blocks must keep their height.
                .children(liked.map(|s| s.flex_none()))
                .children(followed.map(|s| s.flex_none())),
        )
    }

    fn placeholder(&self) -> Option<AnyElement> {
        let text = match &self.error {
            Some(error) => {
                return Some(div().text_color(rgb(ORANGE)).child(error.clone()).into_any_element());
            }
            None if !self.items.is_empty() => return None,
            None if self.load.is_some() => return Some(Spinner::new().into_any_element()),
            None => "Nic tu nie ma",
        };
        Some(div().text_color(rgb(MUTED)).child(text).into_any_element())
    }
}

/// One line of a playlist: cover, number, artist, title and plays.
pub fn track_line(
    id: SharedString,
    n: usize,
    track: &Arc<Track>,
    current: bool,
    app: &Entity<AppState>,
) -> Hover {
    let dot = || div().flex_none().text_color(rgb(MUTED)).child("·");
    h_flex()
        .id(id)
        .h(PREVIEW_ROW)
        .gap_2()
        .font_semibold()
        .cursor_pointer()
        .when(!track.is_playable(), |s| s.opacity(0.5))
        .child(artwork(track.artwork(100), px(32.), false).mr_2())
        .child(div().flex_none().text_color(rgb(MUTED)).child(format!("{} ·", n + 1)))
        .child(
            link("line-artist", track.artist().to_owned(), MUTED, TEXT)
                .flex_none()
                .max_w(px(240.))
                .on_click(opener(app, Route::user(&track.user))),
        )
        .child(dot())
        .child(
            h_flex().flex_1().min_w_0().child(
                link("line-title", track.title.clone(), if current { ORANGE } else { TEXT }, MUTED)
                    .on_click(opener(app, Route::Track(track.clone()))),
            ),
        )
        .children(track.playback_count.map(|n| {
            h_flex()
                .flex_none()
                .gap(px(2.))
                .text_xs()
                .font_normal()
                .text_color(rgb(MUTED))
                .child(Icon::new(Glyph::Play).with_size(px(16.)))
                .child(count(n))
        }))
        .fade(|s, at| s.bg(mix(BACKGROUND, 0x1c1c1c, at)))
}

/// Like, share, copy and queue a playlist. Its own page has the `counts` elsewhere.
pub fn playlist_actions(playlist: &Arc<Playlist>, counts: bool, app: &Entity<AppState>, cx: &App) -> Div {
    let key = playlist.id.clone();
    let id = move |what: &str| SharedString::from(format!("{what}-{key}"));
    let liked = is_liked(&Item::Playlist(playlist.clone()), app.read(cx));
    let (like, number, queue) = (app.clone(), playlist.id.parse::<u64>().ok(), app.clone());
    let reposted = number.is_some_and(|n| app.read(cx).account.playlist_reposts.contains(&n));
    let repost = app.clone();
    let (open, copy) = (playlist.permalink_url.clone(), playlist.permalink_url.clone());
    let queued = playlist.id.clone();
    h_flex()
        .gap_4()
        .child(chip(id("like"), Glyph::Heart, playlist.likes_count.filter(|n| counts && *n > 0).map(count), liked).on_click(
            move |_, window, cx| {
                if let Some(id) = number {
                    like.update(cx, |app, cx| app.toggle(Toggle::LikePlaylist, id, window, cx));
                }
            },
        ))
        .child(
            chip(id("repost"), Glyph::Repost, playlist.reposts_count.filter(|n| counts && *n > 0).map(count), reposted)
                .on_click(move |_, window, cx| {
                    if let Some(id) = number {
                        repost.update(cx, |app, cx| app.toggle(Toggle::RepostPlaylist, id, window, cx));
                    }
                }),
        )
        .child(chip(id("share"), Glyph::Share, None, false).on_click(move |_, _, cx| cx.open_url(&open)))
        .child(chip(id("copy"), Glyph::Copy, None, false).on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
        }))
        .child(chip(id("queue"), Glyph::Enqueue, None, false).on_click(move |_, _, cx| {
            queue.update(cx, |app, _| app.enqueue_playlist(queued.clone()));
        }))
}

/// A time on a waveform, sitting on the line between the bars and their reflection.
pub fn badge(text: String, bottom: Pixels) -> Div {
    let label = div().absolute().bottom(bottom).px(px(2.)).text_size(px(10.)).line_height(px(14.));
    label.bg(rgb(0x000000)).child(text)
}

/// Date, genre and whether the track only plays in the browser.
fn details(when: Option<&str>, genre: Option<&String>, locked: bool, date: bool) -> Div {
    let genre = genre.filter(|g| !g.is_empty());
    v_flex()
        .items_end()
        .gap_1()
        .text_xs()
        .text_color(rgb(MUTED))
        .children(when.and_then(ago).filter(|_| date))
        .when(locked, |s| {
            s.child(h_flex().gap_1().child(Icon::new(IconName::Lock).xsmall()).child("tylko w przeglądarce"))
        })
        .children(genre.filter(|_| !locked).map(|genre| {
            let tag = div()
                .max_w(px(152.))
                .px_2()
                .text_size(px(14.))
                .line_height(px(24.))
                .text_color(rgb(TEXT))
                .truncate()
                .rounded_full()
                .bg(rgb(SURFACE));
            tag.child(format!("# {genre}"))
        }))
}


impl Render for Collection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.wide = has_aside(window);
        let sizes = self.layout(window, cx).into_iter().map(|(_, height)| size(px(0.), height));
        let list = v_virtual_list(cx.entity(), "list", Rc::new(sizes.collect()), Self::rows)
            .track_scroll(&self.scroll)
            .size_full();
        // Level with the title below the header.
        let start = match (&self.header, &self.aside) {
            // Next to the feed it starts at the top, beside the title.
            (_, Aside::Feed) => px(24.),
            (Some(h), Aside::Profile(_)) => h.height + px(40.),
            (Some(h), Aside::Playlist(_)) => h.height - px(95.),
            (Some(h), _) => h.height - px(44.),
            (None, _) => px(0.),
        };
        let column = |child: Stateful<Div>, start: Pixels, left: Option<Pixels>| {
            let column = sticky(child, &self.scroll, start, px(24.));
            let place = div().absolute().top_0();
            let place = match left {
                Some(left) => place.left(left),
                None => place.right(MARGIN),
            };
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .child(container().relative().h_full().child(place.child(column)))
        };
        let left = match &self.aside {
            Aside::Search(kind, query) if self.insets(window).0 > px(0.) => {
                Some(column(search_menu(&self.app, *kind, query).id("menu"), start, px(0.).into()))
            }
            Aside::Playlist(playlist) => {
                playlist_head::owner(playlist, &self.app, cx).map(|o| column(o, start + px(68.), MARGIN.into()))
            }
            _ => None,
        };
        let right = self.aside(window, cx).map(|aside| column(aside, start, None));
        let placeholder = self.placeholder().map(|p| h_flex().p_8().justify_center().child(p));
        v_flex()
            .size_full()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(self.smooth.element(&self.scroll))
                    .child(image_cache(retain_all(("covers", self.generation))).size_full().child(list))
                    .children(left)
                    .children(right)
                    .children(placeholder.map(|p| {
                        let top = self.header.as_ref().map_or(px(0.), |h| h.height) + self.title_height();
                        p.absolute().top(top).left_0().right_0()
                    })),
            )
    }
}

async fn fetch(core: Core, source: Source, next: Option<String>) -> Result<Page<Item>> {
    let api = core.api();
    match (source, next) {
        (_, Some(next)) => api.more(&next).await,
        (Source::Listing(listing), None) => api.list(&listing).await,
        (Source::Playlist(id), None) => {
            let tracks = api.playlist_tracks(&id).await?;
            let collection = tracks.into_iter().map(|t| Item::Track(t.into())).collect();
            Ok(Page { collection, next_href: None })
        }
    }
}

fn post_of(item: &Item) -> Option<&Arc<Post>> {
    match item {
        Item::Track(t) => t.post.as_ref(),
        Item::Playlist(p) => p.post.as_ref(),
        Item::User(_) => None,
    }
}

/// Whether a user's counts fit next to their list.
fn has_aside(window: &Window) -> bool {
    content_width(window) > px(1000.)
}
