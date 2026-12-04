use futures_util::future::join_all;
use gpui_kit::{
    assets::IconName,
    component::{Icon, Sizable, StyledExt as _, h_flex, spinner::Spinner, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use sc_core::{
    Core,
    api::{Listing, Result, Shelf},
};

use crate::{
    app_state::{AppState, activate, go},
    heads::{Head, TABS},
    hover::{HoverExt as _, mix},
    route::{Route, Tab},
    text::LOCALE,
    theme::{MUTED, ORANGE, SURFACE, TEXT},
    widgets::{GRID_GAP, GRID_TEXT, grid, link, SIDEBAR, card, container, content_width},
};

/// The parts of the library's overview.
const OVERVIEW: [Tab; 6] =
    [Tab::History, Tab::Likes, Tab::Playlists, Tab::Albums, Tab::Stations, Tab::Following];
const CARD: Pixels = px(159.);
const STEP: Pixels = px(191.);
/// From the bottom of one shelf's cards to the next title.
const SHELF_GAP: Pixels = px(73.);
/// A card with the two lines below its cover.
const CARD_HEIGHT: Pixels = px(207.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Home,
    /// Overview of the library of this user.
    Library(u64),
}

/// Titled rows of cards: the home page and the library overview.
pub struct Shelves {
    app: Entity<AppState>,
    source: Option<Source>,
    shelves: Vec<Shelf>,
    scroll: crate::smooth::Scroll,
    /// First visible card of each shelf.
    offsets: Vec<usize>,
    /// What each shelf of the library shows.
    tabs: Vec<Tab>,
    head: Entity<Head>,
    error: Option<String>,
    load: Option<Task<()>>,
    _observe: Subscription,
}

impl Shelves {
    pub fn new(app: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let head = cx.new(|cx| Head::new(app.clone(), cx));
        head.update(cx, |head, cx| head.show(Route::Library(Tab::Overview), cx));
        let _observe = cx.observe(&app, |_, _, cx| cx.notify());
        Self {
            app,
            source: None,
            shelves: Vec::new(),
            scroll: Default::default(),
            offsets: Vec::new(),
            tabs: Vec::new(),
            head,
            error: None,
            load: None,
            _observe,
        }
    }

    pub fn show(&mut self, source: Source, cx: &mut Context<Self>) {
        self.scroll.to_top();
        self.source = Some(source);
        self.shelves.clear();
        self.error = None;
        let core = self.app.read(cx).core.clone();
        let shelves = core.runtime().spawn(fetch(core.clone(), source));
        self.load = Some(cx.spawn(async move |this, cx| {
            let shelves = shelves.await;
            let _ = this.update(cx, |this, cx| {
                match shelves {
                    Ok(Ok(shelves)) => {
                        let tabs = OVERVIEW.into_iter().zip(&shelves);
                        this.tabs = tabs.filter(|(_, s)| !s.items.is_empty()).map(|(tab, _)| tab).collect();
                        this.shelves = shelves.into_iter().filter(|s| !s.items.is_empty()).collect();
                        this.offsets = vec![0; this.shelves.len()];
                    }
                    Ok(Err(e)) => this.error = Some(e.to_string()),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The shelves on screen, with empty boxes in place of the others.
    fn visible_shelves(&self, width: Pixels, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
        // Above the first one.
        let mut top = px(32.);
        let shelves = self.shelves.iter().enumerate().map(|(row, shelf)| {
            let line = if shelf.description.is_some() { px(20.) } else { px(0.) };
            let height = px(28. + 16.) + line + CARD_HEIGHT;
            let shown = self.scroll.shows(top, height, window);
            top += height + SHELF_GAP;
            match shown {
                true => self.shelf(row, width, cx).into_any_element(),
                false => div().flex_none().h(height).into_any_element(),
            }
        });
        shelves.collect()
    }

    fn shelf(&self, row: usize, width: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let shelf = &self.shelves[row];
        let offset = self.offsets[row];
        // Full cards; one more peeks in from the right.
        let fit = ((width / STEP) as usize).max(1);
        let arrow = |id: &'static str, icon, to: usize| {
            h_flex()
                .id((id, row))
                .absolute()
                .top((CARD - px(32.)) / 2.)
                .size(px(32.))
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .child(Icon::new(icon).small())
                .fade(|s, at| s.bg(mix(SURFACE, 0x555555, at)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.offsets[row] = to;
                    cx.notify();
                }))
        };
        let cards = shelf.items.iter().enumerate().skip(offset).take(fit + 1).map(|(i, item)| {
            card(SharedString::from(format!("{row}-{i}")), item, CARD, false, &self.app, cx).h(CARD_HEIGHT).on_click(
                cx.listener(move |this, _, _, cx| activate(&this.app, &this.shelves[row].items, i, cx)),
            )
        });
        v_flex()
            .child(div().text_size(px(22.)).line_height(px(28.)).font_semibold().child(shelf.title.clone()))
            .children(shelf.description.clone().map(|d| {
                div().line_height(px(20.)).text_color(rgb(MUTED)).truncate().child(d)
            }))
            .child(div().h_4())
            .child(
            div()
                .relative()
                .w(width)
                .child(h_flex().items_start().gap(STEP - CARD).overflow_hidden().w_full().children(cards))
                .when(offset > 0, |s| {
                    s.child(arrow("back", IconName::ChevronLeft, offset.saturating_sub(fit)).left(px(8.)))
                })
                .when(offset + fit < shelf.items.len(), |s| {
                    s.child(arrow("forward", IconName::ChevronRight, offset + fit).right(px(8.)))
                }),
        )
    }

}

impl Shelves {
    /// The library's overview: up to four rows of cards under each title.
    fn overview(&self, window: &Window, cx: &Context<Self>) -> Div {
        let (columns, size) = grid(content_width(window));
        let loading = self.shelves.is_empty() && self.error.is_none();
        let mut top = TABS;
        let sections = self.shelves.iter().enumerate().map(|(at, shelf)| {
            let (all, tab) = (self.app.clone(), self.tabs[at]);
            let rows = match tab {
                Tab::Likes => 4,
                Tab::Following => 2,
                _ => 1,
            };
            // Where the site's own links lead.
            let (label, to) = match tab {
                Tab::Playlists | Tab::Albums => ("Wszystkie", Route::Library(tab)),
                _ => ("Przeglądaj popularne playlisty", Route::Home),
            };
            let shown = shelf.items.len().min(rows * columns);
            let title = px(if at == 0 { 88. } else { 64. });
            let start = top + title;
            let height = size + GRID_TEXT;
            top = start + height * shown.div_ceil(columns) as f32;
            let cards = (0..shown).map(|i| {
                if !self.scroll.shows(start + height * (i / columns) as f32, height, window) {
                    return div().w(size).h(height).into_any_element();
                }
                card(SharedString::from(format!("{at}-{i}")), &shelf.items[i], size, true, &self.app, cx)
                    .h(height)
                    .on_click(cx.listener(move |this, _, _, cx| activate(&this.app, &this.shelves[at].items, i, cx)))
                    .into_any_element()
            });
            v_flex()
                .child(
                    h_flex()
                        .h(title)
                        .when(at > 0, |s| s.pb_6())
                        .justify_between()
                        .child(
                            div().text_size(px(17.)).line_height(px(24.)).font_semibold().child(shelf.title.clone()),
                        )
                        .when(at > 0, |s| {
                            s.child(
                                link(("all", at), label, TEXT, MUTED)
                                    .on_click(move |_, _, cx| go(&all, to.clone(), cx)),
                            )
                        }),
                )
                .child(h_flex().flex_wrap().items_start().gap_x(GRID_GAP).children(cards))
        });
        div().child(self.head.clone()).child(
            container()
                .pb_8()
                .when(loading, |s| s.child(h_flex().p_8().justify_center().child(Spinner::new())))
                .children(self.error.clone().map(|e| div().text_color(rgb(ORANGE)).child(e)))
                .children(sections.collect::<Vec<_>>()),
        )
    }
}

impl Render for Shelves {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if matches!(self.source, Some(Source::Library(_))) {
            return self.scroll.view("overview", self.overview(window, cx));
        }
        let content = content_width(window);
        let side = match self.source {
            Some(Source::Home) if content > px(900.) => crate::side::discovery(&self.app, cx),
            _ => Vec::new(),
        };
        let sidebar = !side.is_empty();
        let width = if sidebar { content - SIDEBAR - px(48.) } else { content };
        let loading = self.shelves.is_empty() && self.error.is_none();
        self.scroll.view("shelves", 
            container().pt_6().pb_8().child(
                h_flex()
                    .items_start()
                    .gap(px(48.))
                    .child(
                        v_flex()
                            .pt_2()
                            .w(width)
                            .gap(SHELF_GAP)
                            .when(loading, |s| s.child(h_flex().justify_center().child(Spinner::new())))
                            .children(self.error.clone().map(|e| div().text_color(rgb(ORANGE)).child(e)))
                            .children(self.visible_shelves(width, window, cx)),
                    )
                    .when(sidebar, |s| {
                        s.child(v_flex().flex_none().w(SIDEBAR).gap_4().children(side.into_iter().map(|b| b.flex_none())))
                    }),
            ),
        )
    }
}

async fn fetch(core: Core, source: Source) -> Result<Vec<Shelf>> {
    let user = match source {
        Source::Home => return core.api().home(LOCALE).await,
        Source::Library(user) => user,
    };
    let listings = OVERVIEW.map(|tab| match tab {
        Tab::History => Listing::Contexts,
        tab => tab.library(user),
    });
    let pages = join_all(listings.iter().map(|listing| core.api().list(listing))).await;
    let mut shelves = Vec::new();
    for ((tab, listing), page) in OVERVIEW.into_iter().zip(&listings).zip(pages) {
        let items = page?.collection.into_iter().filter(|item| listing.includes(item)).collect();
        let title = match tab {
            Tab::History => "Ostatnio odtworzone",
            Tab::Stations => "Polubione stacje",
            _ => tab.label(),
        };
        shelves.push(Shelf { title: title.into(), description: None, items });
    }
    Ok(shelves)
}
