use gpui_kit::{
    component::{
        StyledExt as _,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        switch::Switch,
        v_flex,
    },
    *,
};
use sc_core::DiscordStatus;

use crate::{
    app_state::AppState,
    theme::MUTED,
    widgets::{artwork, container, sign_in_button},
};

pub struct Settings {
    app: Entity<AppState>,
    token: Entity<InputState>,
    scroll: crate::smooth::Scroll,
    _observe: Subscription,
}

impl Settings {
    pub fn new(app: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let token = cx.new(|cx| InputState::new(window, cx).placeholder("oauth_token").masked(true));
        let _observe = cx.observe(&app, |_, _, cx| cx.notify());
        Self { app, token, scroll: Default::default(), _observe }
    }

    fn submit_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.token.read(cx).value().to_string();
        self.token.update(cx, |input, cx| input.set_value("", window, cx));
        if !token.trim().is_empty() {
            self.app.update(cx, |app, cx| app.sign_in(Some(token), window, cx));
        }
    }

    fn account(&self, cx: &Context<Self>) -> Div {
        let Some(user) = &self.app.read(cx).account.user else {
            return section("Konto")
                .child(hint("Otworzy się okno logowania SoundCloud. Zamknie się samo, gdy skończysz."))
                .child(h_flex().child(sign_in_button("sign-in", &self.app, cx).primary()))
                .child(hint("Albo wklej „oauth_token” z plików cookie soundcloud.com. To jak hasło."))
                .child(
                    h_flex().gap_2().child(Input::new(&self.token).id("token")).child(
                        Button::new("submit-token")
                            .label("Użyj")
                            .on_click(cx.listener(|this, _, window, cx| this.submit_token(window, cx))),
                    ),
                );
        };
        section("Konto").child(
            h_flex()
                .gap_3()
                .child(artwork(user.avatar(100), px(40.), true))
                .child(div().flex_1().font_semibold().child(user.username.clone()))
                .child(
                    Button::new("sign-out")
                        .label("Wyloguj się")
                        .on_click(cx.listener(|this, _, _, cx| this.app.read(cx).core.sign_out())),
                ),
        )
    }

    fn discord(&self, cx: &Context<Self>) -> Div {
        let app = self.app.read(cx);
        let status = match &app.discord {
            DiscordStatus::Off => "Wyłączone".into(),
            DiscordStatus::Waiting => "Discord nie jest uruchomiony".into(),
            DiscordStatus::Connected => "Połączono".into(),
            DiscordStatus::Error(e) => format!("Błąd: {e}"),
        };
        section("Discord Rich Presence")
            .child(h_flex().justify_between().child("Pokazuj na Discordzie, czego słucham").child(
                Switch::new("discord").checked(app.config.discord_presence).on_change(cx.listener(
                    |this, on: &bool, _, cx| {
                        let on = *on;
                        this.app.read(cx).core.update_config(|c| c.discord_presence = on);
                    },
                )),
            ))
            .child(hint(status))
    }
}

fn section(title: &'static str) -> Div {
    v_flex().gap_3().child(div().text_size(px(22.)).font_bold().child(title))
}

fn hint(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(MUTED)).child(text.into())
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let autoplay = self.app.read(cx).config.autoplay;
        self.scroll.view("settings", container().py_6().child(
            v_flex().max_w(px(560.)).gap_8().child(self.account(cx)).child(self.discord(cx)).child(
                section("Odtwarzanie").child(
                    h_flex().justify_between().child("Po końcu kolejki graj podobne utwory").child(
                        Switch::new("autoplay").checked(autoplay).on_change(cx.listener(
                            |this, on: &bool, _, cx| {
                                let on = *on;
                                this.app.read(cx).core.update_config(|c| c.autoplay = on);
                            },
                        )),
                    ),
                ),
            ),
        ))
    }
}
