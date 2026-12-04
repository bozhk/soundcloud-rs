//! What is above the lists of the library and the search results. It scrolls away with them.

use gpui_kit::{
    component::{Icon, Sizable, StyledExt as _, h_flex, v_flex},
    *,
};
use sc_core::api::{Listing, SearchKind};

use crate::{
    app_state::{AppState, activate, go},
    hover::{HoverExt as _, mix},
    playlist_head::{self, PLAYLIST_HEIGHT},
    route::{Route, Tab},
    theme::{BACKGROUND, Glyph, MUTED, SURFACE, TEXT},
    widgets::{GRID_GAP, GRID_TEXT, card, container, content_width, grid, tab},
};

/// Where the results start, next to the menu of kinds.
pub const SEARCH_MENU: Pixels = px(376.);
pub const TABS: Pixels = px(70.);
pub const SECTION: Pixels = px(88.);

pub struct Head {
    app: Entity<AppState>,
    route: Route,
    _observe: Subscription,
}

impl Head {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let _observe = cx.observe(&app, |_, _, cx| cx.notify());
        Self { app, route: Route::Home, _observe }
    }

    pub fn show(&mut self, route: Route, cx: &mut Context<Self>) {
        self.route = route;
        cx.notify();
    }

    /// The list needs to know before anything is drawn.
    pub fn height(route: &Route, window: &Window) -> Pixels {
        match route {
            Route::Library(Tab::History) => TABS + SECTION + grid(content_width(window)).1 + GRID_TEXT,
            Route::Library(_) => TABS,
            Route::Search(..) => px(128.),
            _ => PLAYLIST_HEIGHT,
        }
    }

    fn recent(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let items = self.app.update(cx, |app, cx| app.preview(Listing::Contexts, cx)).unwrap_or_default();
        let (columns, size) = grid(content_width(window));
        let cards = (0..items.len().min(columns)).map(|i| {
            let (app, list) = (self.app.clone(), items.clone());
            card(("recent", i), &items[i], size, true, &self.app, cx)
                .on_click(move |_, _, cx| activate(&app, &list, i, cx))
        });
        v_flex().child(section("Ostatnio odtworzone:")).child(h_flex().items_start().gap(GRID_GAP).children(cards))
    }

    fn counts(&self, kind: SearchKind, query: &str, cx: &mut Context<Self>) -> String {
        let kinds = match kind {
            SearchKind::All => &[SearchKind::Playlists, SearchKind::Tracks, SearchKind::People][..],
            _ => &[kind],
        };
        let counts = kinds.iter().filter_map(|&kind| {
            let listing = Listing::Search(kind, query.to_owned());
            let total = self.app.update(cx, |app, cx| app.total(listing, cx))?;
            let total = if total > 500 { "500+".to_owned() } else { total.to_string() };
            Some(format!("{}: {total}", kind_label(kind)))
        });
        let counts: Vec<_> = counts.collect();
        if counts.is_empty() { String::new() } else { format!("Znaleziono: {}", counts.join(", ")) }
    }
}

/// The title of a part of the library.
pub fn section(title: &'static str) -> Div {
    h_flex().h(SECTION).text_size(px(17.)).line_height(px(24.)).font_semibold().child(title)
}

fn kind_label(kind: SearchKind) -> &'static str {
    match kind {
        SearchKind::All => "Wszystko",
        SearchKind::Tracks => "Utwory",
        SearchKind::People => "Osoby",
        SearchKind::Albums => "Albumy",
        SearchKind::Playlists => "Playlisty",
    }
}

/// The menu on the left of the search results.
pub fn search_menu(app: &Entity<AppState>, active: SearchKind, query: &str) -> Div {
    let kinds =
        [SearchKind::All, SearchKind::Tracks, SearchKind::People, SearchKind::Albums, SearchKind::Playlists];
    v_flex().w(px(224.)).gap_1().children(kinds.map(|kind| {
        let (app, to, on) = (app.clone(), Route::Search(kind, query.to_owned()), kind == active);
        h_flex()
            .id(kind_label(kind))
            .h(px(28.))
            .px_4()
            .rounded(px(4.))
            .font_semibold()
            .cursor_pointer()
            .child(kind_label(kind))
            .on_click(move |_, _, cx| go(&app, to.clone(), cx))
            .fade(move |s, at| match on {
                true => s.bg(rgb(TEXT)).text_color(rgb(BACKGROUND)),
                false => s.bg(mix(BACKGROUND, SURFACE, at)),
            })
    }))
}

impl Render for Head {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = |text: String| {
            div().pt_6().text_size(px(22.)).line_height(px(28.)).font_semibold().truncate().child(text)
        };
        match self.route.clone() {
            Route::Library(active) => {
                let tabs = Tab::LIBRARY.map(|t| {
                    let app = self.app.clone();
                    tab(t.label(), t.label(), t == active)
                        .h(px(46.))
                        .text_size(px(22.))
                        .on_click(move |_, _, cx| go(&app, Route::Library(t), cx))
                });
                container()
                    // The first label starts in the margin.
                    .child(h_flex().ml(px(-16.)).pt_6().gap_4().children(tabs))
                    .children((active == Tab::History).then(|| self.recent(window, cx)))
            }
            Route::Search(kind, query) => {
                let counts = self.counts(kind, &query, cx);
                container().child(title(format!("Wyniki wyszukiwania: „{query}”"))).child(
                    div()
                        .pl(if content_width(window) > px(900.) { SEARCH_MENU } else { px(0.) })
                        .pt_6()
                        .font_semibold()
                        .text_color(rgb(MUTED))
                        .child(counts),
                )
            }
            Route::Playlist(playlist) => {
                let full = self.app.update(cx, |app, cx| app.playlist_details(&playlist.id, cx));
                let wide = content_width(window) > px(1000.);
                playlist_head::header(&full.unwrap_or(playlist), wide, &self.app, cx)
            }
            _ => div(),
        }
    }
}

/// "Obserwujący: 45,7K" with the little person in front.
pub fn followers(n: Option<u64>) -> Option<Div> {
    let n = crate::text::count(n?);
    Some(
        h_flex()
            .gap(px(2.))
            .text_xs()
            .text_color(rgb(MUTED))
            .child(Icon::new(Glyph::User).with_size(px(16.)))
            .child(format!("Obserwujący: {n}")),
    )
}
