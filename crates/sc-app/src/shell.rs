use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable, StyledExt as _, TitleBar,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use sc_core::{
    Command,
    api::Listing,
};

use crate::{
    app_state::{AppState, go},
    collection::{self, Aside, Collection, Header, Tools, View},
    heads::Head,
    feed::{FEED_TITLE_HEIGHT, FeedTitle},
    profile::{PROFILE_HEIGHT, Profile},
    hover::{HoverExt as _, mix},
    player_bar::PlayerBar,
    queue_panel::QueuePanel,
    route::{Route, Tab},
    search_box::SearchBox,
    settings::Settings,
    shelves::{self, Shelves},
    theme::{Glyph, MUTED, TEXT},
    track_page::TrackPage,
    widgets::{artwork, container, content_width, sign_in_button, tab},
};

actions!(soundcloud, [TogglePlay, FocusSearch, Back, Forward, Reload, Close]);

const CONTEXT: &str = "Shell";
const SITE: &str = "https://soundcloud.com";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("space", TogglePlay, Some("Shell && !Input")),
        KeyBinding::new("ctrl-f", FocusSearch, Some(CONTEXT)),
        KeyBinding::new("alt-left", Back, Some(CONTEXT)),
        KeyBinding::new("alt-right", Forward, Some(CONTEXT)),
        KeyBinding::new("ctrl-r", Reload, Some(CONTEXT)),
        KeyBinding::new("escape", Close, Some(CONTEXT)),
    ]);
}

/// The window: the site's header, the current page and the player.
pub struct Shell {
    app: Entity<AppState>,
    /// Visited pages and the one we are on.
    history: Vec<Route>,
    at: usize,
    search: Entity<SearchBox>,
    shelves: Entity<Shelves>,
    collection: Entity<Collection>,
    settings: Entity<Settings>,
    track: Entity<TrackPage>,
    profile: Entity<Profile>,
    feed: Entity<FeedTitle>,
    head: Entity<Head>,
    queue: Entity<QueuePanel>,
    player: Entity<PlayerBar>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl Shell {
    pub fn new(app: Entity<AppState>, start: Route, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut user = app.read(cx).account.user.as_ref().map(|u| u.id);
        let _subscriptions = [
            // Likes and follows may have changed on the website or the phone.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.app.update(cx, |app, _| app.refresh_account());
                }
            }),
            cx.subscribe_in(&app, window, |this, _, route: &Route, window, cx| {
                this.history.truncate(this.at + 1);
                this.history.push(route.clone());
                this.at += 1;
                this.open(window, cx);
            }),
            cx.observe_in(&app, window, move |this, app, window, cx| {
                // Signing in or out changes what the pages show.
                let now = app.read(cx).account.user.as_ref().map(|u| u.id);
                if std::mem::replace(&mut user, now) != now && !matches!(this.route(), Route::Settings) {
                    this.open(window, cx);
                }
                cx.notify();
            }),
        ];
        let mut this = Self {
            search: cx.new(|cx| SearchBox::new(app.clone(), window, cx)),
            shelves: cx.new(|cx| Shelves::new(app.clone(), cx)),
            collection: cx.new(|cx| Collection::new(app.clone(), window, cx)),
            settings: cx.new(|cx| Settings::new(app.clone(), window, cx)),
            track: cx.new(|cx| TrackPage::new(app.clone(), window, cx)),
            profile: cx.new(|cx| Profile::new(app.clone(), cx)),
            feed: cx.new(|cx| FeedTitle::new(app.clone(), cx)),
            head: cx.new(|cx| Head::new(app.clone(), cx)),
            queue: cx.new(|cx| QueuePanel::new(app.clone(), cx)),
            player: cx.new(|cx| PlayerBar::new(app.clone(), window, cx)),
            app,
            history: vec![start],
            at: 0,
            focus: cx.focus_handle(),
            _subscriptions,
        };
        this.open(window, cx);
        this
    }

    fn route(&self) -> &Route {
        &self.history[self.at]
    }

    fn travel(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if to < self.history.len() {
            self.at = to;
            self.open(window, cx);
        }
    }

    /// Loads the current page.
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = self.app.read(cx).account.user.as_ref().map(|u| u.id);
        self.app.update(cx, |app, _| app.forget_previews());
        let listing = collection::Source::Listing;
        let (source, view, title, tools) = match self.route().clone() {
            Route::Home => {
                self.shelves.update(cx, |s, cx| s.show(shelves::Source::Home, cx));
                return self.opened(window, cx);
            }
            Route::Library(Tab::Overview) => {
                if let Some(me) = me {
                    self.shelves.update(cx, |s, cx| s.show(shelves::Source::Library(me), cx));
                }
                return self.opened(window, cx);
            }
            Route::Library(_) if me.is_none() => return self.opened(window, cx),
            Route::Library(tab) => {
                let view = if tab == Tab::History { View::List } else { View::Grid };
                let tools = match tab {
                    Tab::Likes => Tools::View,
                    Tab::History => Tools::History,
                    Tab::Playlists => Tools::Owner,
                    _ => Tools::Filter,
                };
                (listing(tab.library(me.unwrap_or_default())), view, Some(tab.intro()), tools)
            }
            Route::Settings => return self.opened(window, cx),
            Route::Track(track) => {
                self.track.update(cx, |page, cx| page.show(track, cx));
                return self.opened(window, cx);
            }
            Route::Feed if me.is_none() => return self.opened(window, cx),
            Route::Feed => {
                let header = Header { view: self.feed.clone().into(), height: FEED_TITLE_HEIGHT, title: None, tools: Tools::None };
                let page = (Aside::Feed, header);
                self.collection.update(cx, |c, cx| c.show(listing(Listing::Feed), View::List, page, window, cx));
                return self.opened(window, cx);
            }
            Route::User(user, tab) => {
                let view = if matches!(tab, Tab::Albums | Tab::Playlists) { View::Grid } else { View::List };
                let source = listing(tab.listing(user.id));
                let title = Some(if tab == Tab::All { "Ostatnie" } else { tab.label() });
                self.profile.update(cx, |p, cx| p.show(user.clone(), tab, cx));
                let header = Header { view: self.profile.clone().into(), height: PROFILE_HEIGHT, title, tools: Tools::None };
                let page = (Aside::Profile(user.id), header);
                self.collection.update(cx, |c, cx| c.show(source, view, page, window, cx));
                return self.opened(window, cx);
            }
            Route::Playlist(playlist) => {
                (collection::Source::Playlist(playlist.id.clone()), View::Lines, None, Tools::None)
            }
            Route::Search(kind, query) => (listing(Listing::Search(kind, query)), View::List, None, Tools::None),
        };
        let route = self.route().clone();
        let height = Head::height(&route, window);
        let aside = match &route {
            Route::Search(kind, query) => Aside::Search(*kind, query.clone()),
            Route::Playlist(playlist) => Aside::Playlist(playlist.clone()),
            _ => Aside::None,
        };
        self.head.update(cx, |head, cx| head.show(route, cx));
        let page = (aside, Header { view: self.head.clone().into(), height, title, tools });
        self.collection.update(cx, |c, cx| c.show(source, view, page, window, cx));
        self.opened(window, cx);
    }

    fn opened(&self, window: &mut Window, cx: &mut Context<Self>) {
        // So that the space bar plays instead of typing into the last field.
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn title_bar(&self, cx: &Context<Self>) -> TitleBar {
        let button =
            |id, icon, enabled: bool| {
                h_flex().id(id).p_2().cursor_pointer().child(Icon::new(icon).small()).fade(move |s, at| {
                    s.text_color(if enabled { mix(TEXT, MUTED, at) } else { rgb(0x555555) })
                })
            };
        TitleBar::new().child(
            h_flex()
                .child(button("back", IconName::ChevronLeft, self.at > 0).on_click(
                    cx.listener(|this, _, window, cx| this.travel(this.at.wrapping_sub(1), window, cx)),
                ))
                .child(
                    button("forward", IconName::ChevronRight, self.at + 1 < self.history.len())
                        .on_click(cx.listener(|this, _, window, cx| this.travel(this.at + 1, window, cx))),
                )
                .child(
                    button("reload", IconName::RotateCw, true)
                        .on_click(cx.listener(|this, _, window, cx| this.open(window, cx))),
                ),
        )
    }

    fn header(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let route = self.route();
        let nav = |id, label, active, to: Route| {
            let app = self.app.clone();
            tab(id, label, active).h(px(46.)).on_click(move |_, _, cx| go(&app, to.clone(), cx))
        };
        let link = |id: &'static str, label: &'static str, path: &'static str| {
            div()
                .id(id)
                .flex_none()
                .mr_2()
                .font_semibold()
                .cursor_pointer()
                .child(label)
                .fade(|s, at| s.text_color(mix(MUTED, TEXT, at)))
                .on_click(move |_, _, cx| cx.open_url(&format!("{SITE}{path}")))
        };
        let icon = |id: &'static str, icon, path: &'static str| {
            h_flex()
                .id(id)
                .flex_none()
                .w(px(30.))
                .justify_center()
                .cursor_pointer()
                .child(Icon::new(icon).with_size(px(20.)))
                .fade(|s, at| s.text_color(mix(MUTED, TEXT, at)))
                .on_click(move |_, _, cx| cx.open_url(&format!("{SITE}{path}")))
        };
        container().child(
            h_flex()
                .h(px(46.))
                .gap_2()
                .child({
                    let app = self.app.clone();
                    div()
                        .id("logo")
                        .mr_4()
                        .cursor_pointer()
                        .child(Icon::new(Glyph::Logo).with_size(px(48.)))
                        .on_click(move |_, _, cx| go(&app, Route::Home, cx))
                })
                .child(nav("home", "Główna", matches!(route, Route::Home), Route::Home))
                .child(nav("feed", "Kanał", matches!(route, Route::Feed), Route::Feed))
                .child(nav(
                    "library",
                    "Biblioteka",
                    matches!(route, Route::Library(_)),
                    Route::Library(Tab::Overview),
                ))
                .child(div().flex_1().min_w(px(120.)).mx_4().child(self.search.clone()))
                .when(content_width(window) > px(1000.), |s| {
                    s.child(link("studio", "Studio wykonawcy", "/you/tracks")).child(link(
                        "upload",
                        "Prześlij",
                        "/upload",
                    ))
                })
                .child(self.profile_menu(cx))
                .child(icon("notifications", IconName::Bell, "/notifications"))
                .child(icon("messages", IconName::Mail, "/messages"))
                .child(self.more_menu()),
        )
    }

    fn profile_menu(&self, cx: &Context<Self>) -> AnyElement {
        let app = self.app.clone();
        let Some(user) = self.app.read(cx).account.user.clone() else {
            return sign_in_button("account", &app, cx).into_any_element();
        };
        Button::new("profile")
            .ghost()
            .child(
                h_flex()
                    .gap_2()
                    .child(artwork(user.avatar(100), px(26.), true))
                    .child(Icon::new(IconName::ChevronDown).with_size(px(20.)).text_color(rgb(MUTED))),
            )
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let entries = [
                    ("Profil", IconName::User, Route::user(&user)),
                    ("Polubienia", IconName::Heart, Route::Library(Tab::Likes)),
                    ("Playlisty", IconName::ListMusic, Route::Library(Tab::Playlists)),
                    ("Stacje", IconName::Radio, Route::Library(Tab::Stations)),
                    ("Obserwujesz", IconName::UserCheck, Route::Library(Tab::Following)),
                    ("Utwory", IconName::AudioLines, Route::user(&user)),
                ];
                entries.into_iter().fold(menu, |menu, (label, icon, route)| {
                    let app = app.clone();
                    menu.item(
                        PopupMenuItem::new(label)
                            .icon(Icon::new(icon))
                            .on_click(move |_, _, cx| go(&app, route.clone(), cx)),
                    )
                })
            })
            .into_any_element()
    }

    fn more_menu(&self) -> impl IntoElement {
        let app = self.app.clone();
        Button::new("menu").ghost().text_color(rgb(MUTED)).icon(Icon::new(IconName::Ellipsis).with_size(px(20.))).dropdown_menu(move |menu, _, _| {
            let app = app.clone();
            menu.item(
                PopupMenuItem::new("Ustawienia")
                    .icon(Icon::new(IconName::Settings))
                    .on_click(move |_, _, cx| go(&app, Route::Settings, cx)),
            )
        })
    }

    fn page(&self, cx: &App) -> AnyElement {
        let signed_out = self.app.read(cx).account.user.is_none();
        match self.route() {
            Route::Settings => self.settings.clone().into_any_element(),
            Route::Track(_) => self.track.clone().into_any_element(),
            Route::Library(_) | Route::Feed if signed_out => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_4()
                .child("Zaloguj się, aby zobaczyć tę stronę")
                .child(sign_in_button("go-sign-in", &self.app, cx).primary())
                .into_any_element(),
            Route::Home | Route::Library(Tab::Overview) => self.shelves.clone().into_any_element(),
            _ => self.collection.clone().into_any_element(),
        }
    }
}

impl Shell {
    /// The picture the user clicked, over everything; any click closes it.
    fn zoomed(&self, window: &Window, cx: &App) -> Option<impl IntoElement + use<>> {
        let url = self.app.read(cx).zoomed.clone()?;
        let side = (window.viewport_size().height - px(120.)).min(px(500.));
        let app = self.app.clone();
        Some(
            h_flex()
                .id("zoomed")
                .absolute()
                .inset_0()
                .justify_center()
                .bg(rgba(0x000000d9))
                .occlude()
                .cursor_pointer()
                .on_click(move |_, _, cx| app.update(cx, |app, cx| app.zoom(None, cx)))
                .child(img(url).size(side).object_fit(ObjectFit::Contain)),
        )
    }
}

/// For letters Inter lacks; otherwise a serif font may step in. A short list, as it is compared
/// for every text of every frame.
const FALLBACKS: [&str; 6] = [
    "Noto Sans",
    "Noto Sans CJK JP",
    "Noto Color Emoji",
    "DejaVu Sans",
    "Noto Sans Symbols 2",
    "Noto Sans Yi",
];

fn text_font() -> Font {
    static FONT: std::sync::LazyLock<Font> = std::sync::LazyLock::new(|| Font {
        fallbacks: Some(FontFallbacks::from_fonts(FALLBACKS.map(String::from).to_vec())),
        ..font("Inter")
    });
    FONT.clone()
}

/// The first symbol that none of the fonts above has makes the text system open every installed
/// font, which takes a tenth of a second. Better at the start than while scrolling.
pub fn warm_up_fonts(window: &Window) {
    for weight in [FontWeight::NORMAL, FontWeight::SEMIBOLD] {
        let text = SharedString::from("\u{12199}\u{10900}");
        let font = Font { weight, ..text_font() };
        let run = TextRun {
            len: text.len(),
            font,
            color: Hsla::white(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(text, px(14.), &[run], None);
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &TogglePlay, _, cx| this.app.read(cx).send(Command::Toggle)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.search.update(cx, |search, cx| search.focus(window, cx));
            }))
            .on_action(
                cx.listener(|this, _: &Back, window, cx| this.travel(this.at.wrapping_sub(1), window, cx)),
            )
            .on_action(cx.listener(|this, _: &Forward, window, cx| this.travel(this.at + 1, window, cx)))
            .on_action(cx.listener(|this, _: &Reload, window, cx| this.open(window, cx)))
            .on_action(cx.listener(|this, _: &Close, _, cx| this.app.update(cx, |app, cx| app.zoom(None, cx))))
            .size_full()
            .bg(rgb(crate::theme::BACKGROUND))
            .text_color(rgb(TEXT))
            .font(text_font())
            .text_size(px(14.))
            .line_height(px(20.))
            .child(self.title_bar(cx))
            .child(self.header(window, cx))
            .child(div().flex_1().min_h_0().child(self.page(cx)))
            // Kept as it is while only the page scrolls.
            .child(self.player.clone().cached(StyleRefinement::default().flex_none().w_full().h(px(48.))))
            .when(self.app.read(cx).queue_open, |s| {
                let height = (window.viewport_size().height - px(160.)).min(px(533.));
                let right = ((window.viewport_size().width - px(1240.)) / 2.).max(px(0.)) + px(8.);
                let panel = div().absolute().bottom(px(48.)).right(right).w(px(480.)).h(height);
                s.child(panel.child(self.queue.clone()))
            })
            .children(self.zoomed(window, cx))
    }
}
