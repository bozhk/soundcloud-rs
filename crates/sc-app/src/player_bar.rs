use std::time::Duration;

use gpui_kit::{
    component::{
        Icon, Sizable, StyledExt as _,
        button::{Button, ButtonVariants},
        h_flex,
        popover::Popover,
        slider::{Slider, SliderEvent, SliderState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use sc_core::{Command, Repeat, Status};

use crate::{
    app_state::{AppState, Toggle},
    hover::{Hover, HoverExt as _},
    route::Route,
    text::time,
    theme::{Glyph, MUTED, ORANGE, SURFACE, TEXT},
    widgets::{artwork, container, link, opener, play_button},
};

pub struct PlayerBar {
    app: Entity<AppState>,
    volume: Entity<SliderState>,
    /// Where the progress handle is being dragged to, as a fraction.
    drag: Option<f32>,
    _subscriptions: [Subscription; 2],
    _tick: Task<()>,
}

impl PlayerBar {
    pub fn new(app: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let level = app.read(cx).player.volume;
        let volume = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.01).default_value(level));
        let _subscriptions = [
            cx.observe_in(&app, window, |this, app, window, cx| {
                // Media keys can change the volume too.
                let level = app.read(cx).player.volume;
                if (this.volume.read(cx).value().end() - level).abs() > 0.005 {
                    this.volume.update(cx, |slider, cx| slider.set_value(level, window, cx));
                }
                cx.notify();
            }),
            cx.subscribe(&volume, |this, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    this.app.read(cx).send(Command::SetVolume(value.end()));
                }
            }),
        ];
        // Redraws the progress here and on the waveforms.
        let _tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let alive = this.update(cx, |this, cx| {
                    if this.app.read(cx).player.status == Status::Playing {
                        this.app.update(cx, |_, cx| cx.notify());
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        Self { app, volume, drag: None, _subscriptions, _tick }
    }

    /// A 16 pixel icon, like shuffle and repeat.
    fn small(&self, id: &'static str, icon: impl Into<Icon>, on: bool, command: Command) -> Hover {
        let app = self.app.clone();
        icon_button(id, icon, on).relative().on_click(move |_, _, cx| app.read(cx).send(command.clone()))
    }

    /// A 24 pixel icon, like previous and next.
    fn button(&self, id: &'static str, icon: impl Into<Icon>, on: bool, command: Command) -> Hover {
        let app = self.app.clone();
        sized_button(id, icon, on, px(24.)).on_click(move |_, _, cx| app.read(cx).send(command.clone()))
    }
}

/// A 16 pixel icon in a 32 pixel button.
fn icon_button(id: &'static str, icon: impl Into<Icon>, on: bool) -> Hover {
    sized_button(id, icon, on, px(16.))
}

fn sized_button(id: &'static str, icon: impl Into<Icon>, on: bool, size: Pixels) -> Hover {
    h_flex()
        .id(id)
        .h(px(32.))
        .min_w(size)
        .justify_center()
        .cursor_pointer()
        .text_color(rgb(if on { ORANGE } else { TEXT }))
        .child(icon.into().with_size(size))
        .fade(|s, at| s.opacity(1. - at * 0.4))
}

impl Render for PlayerBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let dragging = self.drag;
        let app = self.app.read(cx);
        let player = &app.player;
        let track = player.track().cloned();
        let duration = track.as_ref().map(|t| t.duration()).unwrap_or_default();
        let position = match player.status {
            Status::Stopped => player.resume.unwrap_or_default(),
            _ => app.core.position(),
        }
        .min(duration);
        // While dragging, the time and the bar follow the mouse; the seek waits for the release.
        let position = dragging.map_or(position, |at| duration.mul_f32(at));
        let progress = position.as_secs_f32() / duration.as_secs_f32().max(1.);
        let playing = matches!(player.status, Status::Playing | Status::Loading);
        let next_repeat = match player.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
        let shuffled = player.queue.is_shuffled();
        let error = player.error.clone();
        let (state, volume) = (self.app.clone(), self.volume.clone());
        let line = h_flex().id("line").h(px(24.)).w_full().fade(move |s, at| {
            // A ring, as on the site.
            let handle = div()
                .absolute()
                .right(px(-4.))
                .top(px(-3.))
                .size(px(8.))
                .rounded_full()
                .border(px(1.5))
                .border_color(rgb(ORANGE))
                .bg(rgb(0x121212))
                .opacity(if dragging.is_some() { 1. } else { at });
            let played = div().relative().h_full().w(relative(progress)).bg(rgb(ORANGE)).child(handle);
            s.child(div().h(px(2.)).w_full().bg(rgba(0xffffff26)).child(played))
        });
        let seek = {
            let (this, state) = (this.clone(), state.clone());
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let at = move |x: Pixels| ((x - bounds.left()) / bounds.size.width).clamp(0., 1.);
                    let set = {
                        let this = this.clone();
                        move |drag: Option<f32>, cx: &mut App| {
                            let _ = this.update(cx, |this, cx| {
                                this.drag = drag;
                                cx.notify();
                            });
                        }
                    };
                    window.on_mouse_event({
                        let set = set.clone();
                        move |e: &MouseDownEvent, phase, _, cx| {
                            if phase.bubble() && e.button == MouseButton::Left && bounds.contains(&e.position) {
                                set(Some(at(e.position.x)), cx);
                            }
                        }
                    });
                    window.on_mouse_event({
                        let (set, this) = (set.clone(), this.clone());
                        move |e: &MouseMoveEvent, phase, _, cx| {
                            let held = this.upgrade().is_some_and(|this| this.read(cx).drag.is_some());
                            if phase.bubble() && held && e.dragging() {
                                set(Some(at(e.position.x)), cx);
                            }
                        }
                    });
                    window.on_mouse_event({
                        let (this, state) = (this.clone(), state.clone());
                        move |e: &MouseUpEvent, phase, _, cx| {
                            let Some(this) = this.upgrade() else { return };
                            let Some(_) = this.read(cx).drag.filter(|_| phase.bubble()) else { return };
                            let to = at(e.position.x);
                            state.read(cx).send(Command::Seek(duration.mul_f32(to)));
                            set(None, cx);
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        };
        let clock = |text: String| div().flex_none().text_xs().font_semibold().child(text);

        div().flex_none().w_full().h(px(48.)).bg(rgb(SURFACE)).child(
            container().child(
                h_flex()
                    .h(px(48.))
                    .child(self.button("previous", Glyph::Previous, false, Command::Previous).w(px(24.)))
                    .child({
                        let app = self.app.clone();
                        div().mx_4().child(
                            play_button("toggle", playing, px(32.))
                                .on_click(move |_, _, cx| app.read(cx).send(Command::Toggle)),
                        )
                    })
                    .child(self.button("next", Glyph::Next, false, Command::Next).w(px(24.)))
                    .child(
                        self.small("shuffle", Glyph::Shuffle, shuffled, Command::SetShuffle(!shuffled))
                            .ml_6()
                            .w(px(48.)),
                    )
                    .child(
                        self.small(
                            "repeat",
                            Glyph::Repeat,
                            player.repeat != Repeat::Off,
                            Command::SetRepeat(next_repeat),
                        )
                        .w(px(24.))
                        .when(player.repeat == Repeat::One, |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .top(px(2.))
                                    .right(px(1.))
                                    .text_size(px(8.))
                                    .font_bold()
                                    .child("1"),
                            )
                        }),
                    )
                    .child(
                        h_flex()
                            .ml_6()
                            .flex_1()
                            .min_w_0()
                            .child(clock(time(position)))
                            .child(
                                div().relative().flex_1().mx_2().cursor_pointer().child(line).child(seek),
                            )
                            .child(clock(time(duration))),
                    )
                    .child(
                        div().ml_2().child(
                            Popover::new("volume")
                                .anchor(Anchor::BottomCenter)
                                .trigger(
                                    Button::new("volume-button")
                                        .ghost()
                                        .opacity(if player.volume > 0. { 1. } else { 0.5 })
                                        .icon(Icon::new(Glyph::Volume).small()),
                                )
                                .content(move |_, _, _| {
                                    div().h(px(120.)).child(Slider::new(&volume).vertical())
                                }),
                        ),
                    )
                    .child(h_flex().ml_6().w(px(288.)).flex_none().when_some(track, |s, track| {
                        let liked = app.account.likes.contains(&track.id);
                        let followed = app.account.followings.contains(&track.user.id);
                        let toggle = |what, id| {
                            let app = self.app.clone();
                            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                app.update(cx, |app, cx| app.toggle(what, id, window, cx));
                            }
                        };
                        let artist = match error {
                            Some(error) => link("badge-artist", error, ORANGE, ORANGE),
                            None => link("badge-artist", track.artist().to_owned(), MUTED, TEXT)
                                .on_click(opener(&self.app, Route::user(&track.user))),
                        };
                        s.child(
                            artwork(track.artwork(100), px(32.), false)
                                .id("badge-cover")
                                .cursor_pointer()
                                .on_click(opener(&self.app, Route::Track(track.clone()))),
                        )
                        .child(
                            v_flex()
                                .ml_4()
                                .flex_1()
                                .min_w_0()
                                .items_start()
                                .text_xs()
                                .line_height(px(16.))
                                .child(artist.max_w_full())
                                .child(
                                    link("badge-title", track.title.clone(), TEXT, MUTED)
                                        .max_w_full()
                                        .font_semibold()
                                        .on_click(opener(&self.app, Route::Track(track.clone()))),
                                ),
                        )
                        .child(
                            icon_button("like", Glyph::Heart, liked)
                                .ml_4()
                                .w(px(40.))
                                .on_click(toggle(Toggle::Like, track.id)),
                        )
                        .child(
                            icon_button("follow", Glyph::Follow, followed)
                                .w(px(40.))
                                .on_click(toggle(Toggle::Follow, track.user.id)),
                        )
                    }))
                    .child({
                        let app = self.app.clone();
                        icon_button("queue", Glyph::Queue, app.read(cx).queue_open)
                            .w(px(40.))
                            .on_click(move |_, _, cx| {
                                app.update(cx, |app, cx| {
                                    app.queue_open = !app.queue_open;
                                    cx.notify();
                                })
                            })
                    }),
            ),
        )
    }
}
