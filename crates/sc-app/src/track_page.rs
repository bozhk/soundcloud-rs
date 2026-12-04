//! A track's own page: the big header, the comments and what belongs to the track.

use crate::theme::ORANGE;
use std::sync::Arc;

use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use sc_core::{
    Command,
    api::{Comment, Item, Listing, Track},
};

use crate::{
    app_state::{AppState, Toggle, activate},
    hover::{Hover, HoverExt as _, mix},
    route::Route,
    side::heading,
    text::{ago, count, plays, time},
    theme::{BACKGROUND, Glyph, MUTED, SURFACE, TEXT},
    widgets::{Live, artwork, describe, link, opener, page_of, play_button, scrubber, split_waveform},
};

/// The page is a little wider than the others.
const WIDTH: Pixels = px(1240.);
const SIDE: Pixels = px(336.);
const COMMENTS: usize = 25;
const CARD: u32 = 0x212121;
const DIM: u32 = 0x808080;
/// Lines on the colored header.
const OUTLINE: u32 = 0xfafafa3d;

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Newest,
    Oldest,
    /// By the moment in the track.
    Time,
}

impl Order {
    fn label(self) -> &'static str {
        match self {
            Self::Newest => "Najnowsze",
            Self::Oldest => "Najstarsze",
            Self::Time => "Czas utworu",
        }
    }
}

pub struct TrackPage {
    app: Entity<AppState>,
    track: Option<Arc<Track>>,
    scroll: crate::smooth::Scroll,
    reply: Entity<InputState>,
    order: Order,
    /// Shows the fans of the first days instead of the biggest ones.
    first_fans: bool,
    /// How many comments are on the page; more come while scrolling.
    shown: usize,
    _subscriptions: [Subscription; 2],
}

impl TrackPage {
    pub fn new(app: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let reply = cx.new(|cx| InputState::new(window, cx).placeholder("Napisz komentarz"));
        let _subscriptions = [
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.subscribe_in(&reply, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.post(window, cx);
                }
            }),
        ];
        Self { app, track: None, scroll: Default::default(), reply, order: Order::Newest, first_fans: false, shown: COMMENTS, _subscriptions }
    }

    pub fn show(&mut self, track: Arc<Track>, cx: &mut Context<Self>) {
        self.scroll.to_top();
        self.shown = COMMENTS;
        self.track = Some(track);
        cx.notify();
    }

    fn post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.reply.read(cx).value().trim().to_owned();
        let Some(track) = self.track.clone().filter(|_| !body.is_empty()) else { return };
        self.reply.update(cx, |input, cx| input.set_value("", window, cx));
        self.app.update(cx, |app, cx| app.post_comment(&track, body, window, cx));
    }

    fn play(&self, cx: &mut App) {
        let Some(track) = self.track.clone() else { return };
        activate(&self.app, &[Item::Track(track)], 0, cx);
    }

    fn hero(&self, track: &Arc<Track>, wide: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let tint = track.artwork(100).and_then(|url| self.app.update(cx, |app, cx| app.tint(url, cx)));
        let app = self.app.read(cx);
        let current = app.is_current(&Item::Track(track.clone()));
        let playing = current && app.is_playing();
        let duration = track.duration();
        let position = if current { app.core.position().min(duration) } else { Default::default() };
        let progress = position.as_secs_f32() / duration.as_secs_f32().max(1.);
        let live = current.then(|| Live { core: app.core.clone(), duration });
        let samples = self.app.update(cx, |app, cx| app.waveform(track, cx));
        let comments = self.app.update(cx, |app, cx| app.comments(track.id, cx)).unwrap_or_default();
        let this = cx.entity();
        let wave = scrubber("hero-wave", split_waveform(samples, progress, live), move |at, _, cx| {
            this.update(cx, |this, cx| match current {
                true => this.app.read(cx).send(Command::Seek(duration.mul_f32(at))),
                false => this.play(cx),
            })
        })
        .flex_1()
        .h_full()
        .children(crate::widgets::comment_markers(&comments, duration, px(24.), 0.55));

        let hd = self.app.update(cx, |app, cx| app.extras(track, cx)).is_some_and(|e| e.hd);
        let soft = rgba(0xfafafa99);
        let dot = || div().child("·");
        let genre = track.genre.clone().filter(|g| !g.is_empty());
        let title = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .truncate()
                    .text_size(px(28.))
                    .line_height(px(34.))
                    .font_semibold()
                    .child(track.title.clone()),
            )
            .child(
                h_flex()
                    .gap_1()
                    .text_xs()
                    .text_color(soft)
                    .child(
                        div()
                            .id("hero-artist")
                            .cursor_pointer()
                            .child(track.artist().to_owned())
                            .on_click(opener(&self.app, Route::user(&track.user)))
                            .fade(move |s, at| s.text_color(if at > 0.5 { rgb(TEXT) } else { soft })),
                    )
                    .children(genre.map(|g| h_flex().gap_1().child(dot()).child(g)))
                    .children(track.created_at.as_deref().and_then(ago).map(|a| h_flex().gap_1().child(dot()).child(a)))
                    .when(hd, |s| {
                        s.child(dot()).child(Icon::new(Glyph::Hd).h(px(16.)).w(px(26.)))
                    }),
            );
        let left = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(
                        round("hero-play", px(64.))
                            .child(
                                Icon::new(if playing { Glyph::Pause } else { Glyph::PlayLarge })
                                    .with_size(px(40.)),
                            )
                            .fade(glow)
                            .on_click(cx.listener(|this, _, _, cx| this.play(cx))),
                    )
                    .child(title),
            )
            .child(
                h_flex()
                    .mt(px(51.))
                    .h(px(130.))
                    .items_start()
                    .child(wave)
                    .child(
                        v_flex()
                            .w(px(40.))
                            .pt(px(41.))
                            .items_end()
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .border_color(rgba(0xfafafa99))
                            .child(div().font_semibold().child(time(position)))
                            .child(div().w_full().mt(px(7.)).mb_3().h(px(1.)).bg(rgba(0xfafafa99)))
                            .child(time(duration)),
                    ),
            )
            .child(div().flex_1())
            .child(self.actions(track, position, cx));

        h_flex()
            .items_start()
            .h(px(384.))
            .p_6()
            .gap_8()
            .rounded(px(16.))
            .bg(rgb(tint.unwrap_or(0x1b1b1b)))
            .child(left)
            .when(wide, |s| s.child(artwork(track.artwork(500), SIDE, false).rounded(px(12.))))
    }

    /// Like, comment, share and the rest, on the colored header.
    fn actions(&self, track: &Arc<Track>, position: std::time::Duration, cx: &Context<Self>) -> Div {
        let account = &self.app.read(cx).account;
        let toggle = |what, id| {
            let app = self.app.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                app.update(cx, |app, cx| app.toggle(what, id, window, cx));
            }
        };
        let (liked, reposted) = (account.likes.contains(&track.id), account.reposts.contains(&track.id));
        let button = |id: &'static str, icon: Icon| round(id, px(40.)).child(icon.with_size(px(20.)));
        let (open, copy) = (track.permalink_url.clone(), track.permalink_url.clone());
        let (queue, menu, queued) = (self.app.clone(), self.app.clone(), track.clone());
        h_flex()
            .gap_2()
            .child(
                pill("hero-like")
                    .px_2()
                    .child(
                        Icon::new(if liked { Icon::new(Glyph::Heart) } else { Icon::new(IconName::Heart) })
                            .with_size(px(22.)),
                    )
                    .children(track.likes_count.map(|n| div().pr_1().child(count(n))))
                    .when(liked, |s| s.bg(rgba(OUTLINE)))
                    .on_click(toggle(Toggle::Like, track.id)),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h(px(42.))
                    .px_2()
                    .gap_2()
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(OUTLINE))
                    .bg(rgba(0x121212aa))
                    .children(account.user.as_ref().map(|me| artwork(me.avatar(100), px(24.), true)))
                    .child(div().flex_1().child(Input::new(&self.reply).appearance(false)))
                    .when(!position.is_zero(), |s| {
                        s.child(div().flex_none().text_xs().text_color(rgba(0xfafafa99)).child(time(position)))
                    })
                    .child(
                        div()
                            .id("hero-send")
                            .cursor_pointer()
                            .child(Icon::new(IconName::Send).with_size(px(20.)))
                            .fade(|s, at| s.opacity(0.5 + at * 0.5))
                            .on_click(cx.listener(|this, _, window, cx| this.post(window, cx))),
                    ),
            )
            .child(
                button("hero-share", Icon::new(Glyph::Share)).fade(glow).on_click(move |_, _, cx| cx.open_url(&open)),
            )
            .child(button("hero-copy", Icon::new(IconName::Link)).fade(glow).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
            }))
            .child(
                button("hero-repost", Icon::new(Glyph::Repost))
                    .when(reposted, |s| s.bg(rgba(OUTLINE)))
                    .on_click(toggle(Toggle::Repost, track.id)),
            )
            .child(
                button("hero-queue", Icon::new(IconName::Plus))
                    .fade(glow)
                    .on_click(move |_, _, cx| queue.read(cx).send(Command::Enqueue(queued.clone()))),
            )
            .children(track.purchase_url.clone().filter(|u| !u.is_empty()).map(|url| {
                button("hero-buy", Icon::new(IconName::ShoppingCart)).fade(glow).on_click(move |_, _, cx| cx.open_url(&url))
            }))
            .child({
                let user = track.user.id;
                Button::new("hero-more")
                    .ghost()
                    .size(px(40.))
                    .rounded(px(20.))
                    .border_1()
                    .border_color(rgba(OUTLINE))
                    .icon(Icon::new(Glyph::More).with_size(px(16.)))
                    .dropdown_menu(move |m, _, _| {
                        let app = menu.clone();
                        m.item(PopupMenuItem::new("Stacja").on_click(move |_, window, cx| {
                            app.update(cx, |app, cx| app.play_station(user, window, cx));
                        }))
                    })
            })
    }

    fn comments(&self, track: &Track, cx: &mut Context<Self>) -> Div {
        let total = format!("KOMENTARZE: {}", count(track.comment_count.unwrap_or_default()));
        let comments = self.app.update(cx, |app, cx| app.comments(track.id, cx));
        let list = match &comments {
            None => vec![h_flex().p_4().justify_center().child(Spinner::new()).into_any_element()],
            Some(comments) => {
                let mut sorted: Vec<_> = comments.iter().collect();
                match self.order {
                    Order::Newest => {}
                    Order::Oldest => sorted.reverse(),
                    Order::Time => sorted.sort_by_key(|c| c.timestamp),
                }
                let extras = self.track.clone().and_then(|t| self.app.update(cx, |app, cx| app.extras(&t, cx)));
                let likes = |c: &Comment| extras.as_ref().and_then(|e| e.comment_likes.get(&c.id)).copied().unwrap_or(0);
                sorted.into_iter().take(self.shown).map(|c| self.comment(c, likes(c), cx).into_any_element()).collect()
            }
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .child(
                h_flex()
                    .h(px(20.))
                    .justify_between()
                    .text_xs()
                    .font_semibold()
                    .border_b_1()
                    .border_color(rgb(SURFACE))
                    .pb_2()
                    .h(px(28.))
                    .child(total)
                    .child(
                        h_flex()
                            .id("order")
                            .gap_2()
                            .cursor_pointer()
                            .child(Icon::new(IconName::ListFilter).with_size(px(16.)))
                            .child(self.order.label())
                            .fade(|s, at| s.text_color(mix(DIM, TEXT, at)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.order = match this.order {
                                    Order::Newest => Order::Oldest,
                                    Order::Oldest => Order::Time,
                                    Order::Time => Order::Newest,
                                };
                                cx.notify();
                            })),
                    ),
            )
            .children(list)
    }

    fn comment(&self, comment: &Comment, likes: u64, cx: &Context<Self>) -> Div {
        let (name, body) = (comment.user.username.clone(), comment.body.clone());
        let current = self.track.as_ref().is_some_and(|t| self.app.read(cx).is_current(&Item::Track(t.clone())));
        let at = comment.timestamp.map(std::time::Duration::from_millis);
        let dot = || div().child("·");
        let mine = self.app.read(cx).account.user.as_ref().is_some_and(|u| u.id == comment.user.id);
        let (app, track_id, comment_id) = (self.app.clone(), self.track.as_ref().map(|t| t.id), comment.id);
        let liked = self.app.read(cx).liked_comments.contains(&comment.id);
        let likes = likes + u64::from(liked);
        let like_app = self.app.clone();
        h_flex()
            .items_start()
            .gap_1()
            .pt(px(9.))
            .pb(px(14.))
            .child(
                artwork(comment.user.avatar(100), px(40.), true)
                    .id(("c-avatar", comment.id))
                    .cursor_pointer()
                    .on_click(opener(&self.app, Route::user(&comment.user))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(rgb(DIM))
                            .child(
                                link(("c-user", comment.id), comment.user.username.clone(), TEXT, MUTED)
                                    .text_size(px(14.))
                                    .font_semibold()
                                    .on_click(opener(&self.app, Route::user(&comment.user))),
                            )
                            .children(at.map(|at| {
                                h_flex().gap_1().child("o").child(dot()).child(
                                    div()
                                        .id(("c-at", comment.id))
                                        .px_1()
                                        .rounded_full()
                                        .bg(rgb(SURFACE))
                                        .text_size(px(11.))
                                        .line_height(px(16.))
                                        .font_semibold()
                                        .text_color(rgb(0x5590fc))
                                        .cursor_pointer()
                                        .child(time(at))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if !current {
                                                this.play(cx);
                                            }
                                            this.app.read(cx).send(Command::Seek(at));
                                        })),
                                )
                            }))
                            .child(dot())
                            .children(ago(&comment.created_at)),
                    )
                    .child(div().mt(px(6.)).child(comment.body.clone()))
                    .child(
                        h_flex().h(px(24.)).mt_2().gap_3().child(
                            link(("c-reply", comment.id), "Odpowiedz", TEXT, MUTED)
                                .text_xs()
                                .font_semibold()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let text = format!("@{name}: ");
                                    this.reply.update(cx, |input, cx| {
                                        input.set_value(text, window, cx);
                                        input.focus(window, cx);
                                    });
                                    this.scroll.to_top();
                                })),
                        )
                        .child(
                            Button::new(("c-more", comment.id))
                                .ghost()
                                .size(px(24.))
                                .icon(Icon::new(Glyph::More).with_size(px(16.)))
                                .dropdown_menu(move |m, _, _| {
                                    let body = body.clone();
                                    let menu = m.item(PopupMenuItem::new("Kopiuj komentarz").on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(body.clone()));
                                    }));
                                    let (app, Some(track_id)) = (app.clone(), track_id) else { return menu };
                                    if !mine {
                                        return menu;
                                    }
                                    menu.item(PopupMenuItem::new("Usuń komentarz").on_click(move |_, window, cx| {
                                        app.update(cx, |app, cx| app.delete_comment(track_id, comment_id, window, cx));
                                    }))
                                }),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .id(("c-like", comment.id))
                    .flex_none()
                    .w_6()
                    .mt(px(26.))
                    .items_center()
                    .text_xs()
                    .font_bold()
                    .cursor_pointer()
                    .when(liked, |s| s.text_color(rgb(ORANGE)))
                    .child(h_flex().h_6().child(Icon::new(IconName::Heart).with_size(px(16.))))
                    .when(likes > 0, |s| s.child(div().mt_1().child(count(likes))))
                    .on_click(move |_, window, cx| {
                        if let Some(track) = track_id {
                            like_app.update(cx, |app, cx| app.like_comment(track, comment_id, window, cx));
                        }
                    }),
            )
    }

    /// The artist, the counts, who liked it and similar tracks.
    fn side(&self, track: &Arc<Track>, cx: &mut Context<Self>) -> Div {
        let preview = |listing, cx: &mut Context<Self>| {
            self.app.update(cx, |app, cx| app.preview(listing, cx)).unwrap_or_default()
        };
        let likers = preview(Listing::Likers(track.id), cx);
        let related = preview(Listing::Related(track.id), cx);
        let lists = preview(Listing::In(track.id), cx);
        // The whole lists are only on the site.
        let all = |what: &str| {
            let url = format!("{}/{what}", track.permalink_url);
            Box::new(move |cx: &mut App| cx.open_url(&url)) as Box<dyn Fn(&mut App)>
        };
        let box_of = |n: Option<u64>, label: &'static str| {
            v_flex()
                .flex_1()
                .h(px(72.))
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(rgb(CARD))
                .child(div().text_size(px(20.)).line_height(px(24.)).font_semibold().children(n.map(count)))
                .child(div().text_size(px(11.)).line_height(px(16.)).text_color(rgb(DIM)).child(label))
        };
        v_flex()
            .w(SIDE)
            .flex_none()
            .gap_2()
            .child(self.artist(track, cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(box_of(track.playback_count, "ODTWORZEŃ"))
                    .child(box_of(track.likes_count, "POLUBIENIA"))
                    .child(box_of(track.reposts_count, "UDOSTĘPNIENIA")),
            )
            .children(self.likers(track, &likers))
            .children(self.fans(track, cx))
            .when(!related.is_empty(), |s| {
                s.child(
                    v_flex().mt(px(30.)).child(heading("PODOBNE UTWORY".into(), Some(("all-related", "Wyświetl wszystko", all("recommended"))))).children(
                        (0..related.len().min(3)).map(|n| {
                            div().h(px(56.)).children(title_first(("related", n), related.clone(), n, &self.app, cx))
                        }),
                    ),
                )
            })
            .when(!lists.is_empty(), |s| {
                let cards = (0..lists.len().min(3)).map(|n| {
                    let (cover, title, subtitle) = describe(&lists[n], 300);
                    v_flex()
                        .id(("in", n))
                        .w(px(106.6))
                        .cursor_pointer()
                        .child(artwork(cover, px(106.6), false))
                        .child(div().mt_2().truncate().font_semibold().child(title))
                        .child(div().truncate().text_xs().line_height(px(16.)).child(subtitle))
                        .when_some(page_of(&lists[n]), |s, route| s.on_click(opener(&self.app, route)))
                });
                s.child(
                    v_flex()
                        .mt(px(22.))
                        .child(heading("NA PLAYLISTACH".into(), Some(("all-lists", "Wyświetl wszystko", all("sets")))))
                        .child(h_flex().items_start().gap_2().children(cards.collect::<Vec<_>>())),
                )
            })
    }

    /// Who played the track the most, ever or in its first days.
    fn fans(&self, track: &Arc<Track>, cx: &mut Context<Self>) -> Option<Div> {
        let extras = self.app.update(cx, |app, cx| app.extras(track, cx))?;
        if extras.top_fans.is_empty() && extras.first_fans.is_empty() {
            return None;
        }
        let (fans, intro) = match self.first_fans {
            true => (&extras.first_fans, "FANI, KTÓRZY ODTWORZYLI TEN UTWÓR W CIĄGU PIERWSZYCH 7 DNI:"),
            false => (&extras.top_fans, "FANI, KTÓRZY NAJCZĘŚCIEJ ODTWARZALI TEN UTWÓR:"),
        };
        let tab = |id: &'static str, label: &'static str, first: bool| {
            let on = self.first_fans == first;
            h_flex()
                .id(id)
                .h(px(34.))
                .border_b_2()
                .border_color(if on { rgb(TEXT) } else { rgba(0) })
                .font_weight(if on { FontWeight::BOLD } else { FontWeight::MEDIUM })
                .text_color(if on { rgb(TEXT) } else { rgba(0xfafafa99) })
                .cursor_pointer()
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.first_fans = first;
                    cx.notify();
                }))
        };
        let rows = fans.iter().enumerate().map(|(n, fan)| {
            h_flex()
                .id(("fan", n))
                .h(px(36.))
                .gap_2()
                .cursor_pointer()
                .child(div().w_4().child(format!("{}", n + 1)))
                .child(artwork(fan.user.avatar(100), px(24.), true))
                .child(div().flex_1().min_w_0().truncate().font_semibold().child(fan.user.username.clone()))
                .child(div().flex_none().text_color(rgba(0xfafafa99)).child(plays(fan.plays)))
                .on_click(opener(&self.app, Route::user(&fan.user)))
        });
        Some(
            v_flex()
                .mt(px(28.))
                .text_xs()
                .line_height(px(16.))
                .child(div().font_semibold().child("FANI"))
                .child(
                    h_flex()
                        .mt_1()
                        .gap_8()
                        .border_b_1()
                        .border_color(rgba(0xffffff1f))
                        .child(tab("top-fans", "Najwięksi fani", false))
                        .child(tab("first-fans", "Pierwsi fani", true)),
                )
                .child(div().mt_1().text_size(px(11.)).text_color(rgba(0xfafafa99)).child(intro))
                .children(rows.collect::<Vec<_>>()),
        )
    }

    fn likers(&self, track: &Track, likers: &[Item]) -> Option<Div> {
        let users: Vec<_> = likers.iter().filter_map(|i| if let Item::User(u) = i { Some(u) } else { None }).collect();
        let names: Vec<_> = users.iter().take(2).map(|u| u.username.as_str()).collect();
        let others = track.likes_count?.saturating_sub(names.len() as u64);
        if users.is_empty() {
            return None;
        }
        let pictures = users.iter().take(2).enumerate().map(|(n, user)| {
            artwork(user.avatar(100), px(40.), true)
                .when(n > 0, |s| s.ml(px(-20.)))
                .id(("liker", n))
                .cursor_pointer()
                .on_click(opener(&self.app, Route::user(user)))
        });
        let names = names.join(", ");
        let text = match others {
            0 => format!("{names} lubi ten utwór."),
            n => format!("{names}, i {n} innych osób lubi ten utwór."),
        };
        let text = StyledText::new(text).with_highlights([(0..names.len(), FontWeight::SEMIBOLD.into())]);
        Some(
            h_flex()
                .mt_6()
                .gap_2()
                .text_xs()
                .line_height(px(16.))
                .child(h_flex().flex_none().children(pictures))
                .child(div().flex_1().min_w_0().child(text)),
        )
    }

    fn artist(&self, track: &Arc<Track>, cx: &mut Context<Self>) -> Div {
        let id = track.user.id;
        let user = self.app.update(cx, |app, cx| app.user_details(id, cx));
        let user = user.unwrap_or_else(|| Arc::new(track.user.clone()));
        let account = &self.app.read(cx).account;
        let (following, me) = (account.followings.contains(&id), account.user.as_ref().is_some_and(|u| u.id == id));
        let app = self.app.clone();
        let counts = [
            user.followers_count.map(|n| format!("{} obserwujących", count(n))),
            user.track_count.map(|n| format!("{} utworów", count(n))),
        ];
        let counts: Vec<_> = counts.into_iter().flatten().collect();
        let open = user.permalink_url.clone();
        v_flex()
            .p_4()
            .gap_4()
            .rounded(px(8.))
            .bg(rgb(CARD))
            .child(
                h_flex()
                    .id("artist")
                    .gap_4()
                    .cursor_pointer()
                    .on_click(opener(&self.app, Route::user(&user)))
                    .child(artwork(user.avatar(200), px(64.), true))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .text_xs()
                            .line_height(px(16.))
                            .text_color(rgb(DIM))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_size(px(16.))
                                    .line_height(px(24.))
                                    .font_semibold()
                                    .text_color(rgb(TEXT))
                                    .child(div().truncate().child(user.username.clone()))
                                    .when(user.verified, |s| s.child(verified())),
                            )
                            .children(user.about().map(|a| div().truncate().child(a.to_owned())))
                            .child(counts.join(" · ")),
                    ),
            )
            .when(!me, |s| {
                s.child(
                    h_flex()
                        .pt_4()
                        .gap_2()
                        .border_t_1()
                        .border_color(rgb(SURFACE))
                        .child(
                            small_pill("t-follow", if following { "Obserwowani" } else { "Obserwuj" }, !following)
                                .on_click(move |_, window, cx| {
                                    app.update(cx, |app, cx| app.toggle(Toggle::Follow, id, window, cx));
                                }),
                        )
                        .child(small_pill("t-message", "Wiadomość", false).on_click(move |_, _, cx| cx.open_url(&open))),
                )
            })
    }
}

/// A similar track: its title above the artist, as only this page has it.
fn title_first(id: impl Into<ElementId>, items: Arc<[Item]>, index: usize, app: &Entity<AppState>, cx: &App) -> Option<Stateful<Div>> {
    let item = &items[index];
    let track = item.track()?.clone();
    let state = app.read(cx);
    let playing = state.is_current(item) && state.is_playing();
    let liked = state.account.likes.contains(&track.id);
    let (_, title, artist) = describe(item, 100);
    let (play, like) = (app.clone(), app.clone());
    let id_of = track.id;
    let list = items.clone();
    Some(
        h_flex()
            .id(id)
            .gap_2()
            .child(
                artwork(track.artwork(100), px(48.), false).relative().child(
                    h_flex().absolute().inset_0().justify_center().child(
                        play_button("play", playing, px(32.)).on_click(move |_, _, cx| activate(&play, &list, index, cx)),
                    ),
                ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        link("title", title, TEXT, MUTED)
                            .font_semibold()
                            .on_click(opener(app, Route::Track(track.clone()))),
                    )
                    .child(
                        link("artist", artist, TEXT, MUTED)
                            .text_xs()
                            .line_height(px(16.))
                            .on_click(opener(app, Route::user(&track.user))),
                    ),
            )
            .child(
                div()
                    .id("like")
                    .cursor_pointer()
                    .child(if liked { Icon::new(Glyph::Heart) } else { Icon::new(IconName::Heart) }.with_size(px(20.)))
                    .on_click(move |_, window, cx| {
                        like.update(cx, |app, cx| app.toggle(Toggle::Like, id_of, window, cx));
                    }),
            )
            .child(Button::new("more").ghost().size(px(24.)).icon(Icon::new(Glyph::More).with_size(px(16.))).dropdown_menu({
                let app = app.clone();
                move |m, _, _| {
                    let (app, track) = (app.clone(), track.clone());
                    m.item(PopupMenuItem::new("Dodaj do kolejki").on_click(move |_, _, cx| {
                        app.read(cx).send(Command::Enqueue(track.clone()));
                    }))
                }
            })),
    )
}

/// An outlined circle on the colored header.
fn round(id: &'static str, size: Pixels) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .size(size)
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(rgba(OUTLINE))
        .cursor_pointer()
}

fn pill(id: &'static str) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .h(px(40.))
        .gap_2()
        .rounded_full()
        .border_1()
        .border_color(rgba(OUTLINE))
        .font_bold()
        .cursor_pointer()
}

fn glow(s: Stateful<Div>, at: f32) -> Stateful<Div> {
    s.bg(Hsla { a: at * 0.12, ..Hsla::white() })
}

fn small_pill(id: &'static str, label: &'static str, strong: bool) -> Hover {
    h_flex()
        .id(id)
        .flex_1()
        .h(px(32.))
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(rgb(if strong { TEXT } else { 0x4d4d4d }))
        .text_xs()
        .font_semibold()
        .cursor_pointer()
        .child(label)
        .fade(move |s, at| match strong {
            true => s.bg(mix(TEXT, 0xcccccc, at)).text_color(rgb(BACKGROUND)),
            false => s.bg(mix(CARD, SURFACE, at)),
        })
}

pub fn verified() -> Icon {
    Icon::new(Glyph::Verified).with_size(px(16.)).text_color(rgb(0x699fff))
}

/// The white button that follows a user.
pub fn follow_button(id: impl Into<ElementId>, following: bool) -> Hover {
    let label = if following { "Obserwujesz" } else { "Obserwuj" };
    h_flex()
        .id(id)
        .h(px(32.))
        .px_3()
        .gap_2()
        .justify_center()
        .rounded(px(4.))
        .font_semibold()
        .cursor_pointer()
        .child(Icon::new(Glyph::Follow).with_size(px(16.)))
        .child(label)
        .fade(move |s, at| match following {
            true => s.bg(mix(SURFACE, 0x4a4a4a, at)).text_color(rgb(TEXT)),
            false => s.bg(mix(TEXT, 0xdddddd, at)).text_color(rgb(BACKGROUND)),
        })
}

impl Render for TrackPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(track) = self.track.clone() else { return div().into_any_element() };
        let wide = window.viewport_size().width > px(1000.);
        if self.scroll.left() < px(600.) && self.scroll.moved() {
            self.shown += COMMENTS;
        }
        self.scroll
            .view(
                "track-page",
                v_flex()
                    .w_full()
                    .max_w(WIDTH)
                    .mx_auto()
                    .pb_8()
                    .child(self.hero(&track, wide, cx))
                    .child(
                        h_flex()
                            .items_start()
                            .px_6()
                            .pt_8()
                            .gap_8()
                            .child(self.comments(&track, cx))
                            .when(wide, |s| s.child(self.side(&track, cx))),
                    ),
            )
            .into_any_element()
    }
}
