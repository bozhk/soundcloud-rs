use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable, StyledExt as _, h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use sc_core::api::{Item, Listing, SearchKind, Suggestion};

use crate::{
    app_state::{AppState, activate, go},
    hover::{HoverExt as _, mix},
    route::Route,
    theme::{BACKGROUND, Glyph, MUTED, SURFACE},
    widgets::{artwork, describe},
};

/// The search field with its suggestions.
pub struct SearchBox {
    app: Entity<AppState>,
    input: Entity<InputState>,
    open: bool,
    items: Vec<Item>,
    queries: Vec<Suggestion>,
    load: Option<Task<()>>,
    _subscription: Subscription,
}

impl SearchBox {
    pub fn new(app: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Szukaj"));
        let _subscription = cx.subscribe(&input, |this, _, event, cx| match event {
            InputEvent::Change => this.suggest(cx),
            InputEvent::PressEnter { .. } => this.search(this.query(cx), cx),
            InputEvent::Blur => this.close(cx),
            _ => {}
        });
        Self { app, input, open: false, items: Vec::new(), queries: Vec::new(), load: None, _subscription }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_owned()
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.load = None;
        cx.notify();
    }

    fn search(&mut self, query: String, cx: &mut Context<Self>) {
        self.close(cx);
        if !query.is_empty() {
            go(&self.app, Route::search(query), cx);
        }
    }

    fn suggest(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if query.is_empty() {
            return self.close(cx);
        }
        let core = self.app.read(cx).core.clone();
        self.load = Some(cx.spawn(async move |this, cx| {
            // Wait for a pause in typing; a new key drops this task.
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let request = core.clone().runtime().spawn(async move {
                let search = Listing::Search(SearchKind::All, query.clone());
                tokio::join!(core.api().list(&search), core.api().suggestions(&query))
            });
            let Ok((items, queries)) = request.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.items = items.map(|p| p.collection).unwrap_or_default();
                this.items.truncate(3);
                this.queries = queries.unwrap_or_default();
                this.open = true;
                cx.notify();
            });
        }));
    }

    fn suggestions(&self, cx: &Context<Self>) -> impl IntoElement {
        let query = self.query(cx);
        // Mouse down, because the click would come after the field has lost its focus.
        let row = |id: SharedString, color: u32| {
            h_flex()
                .id(id)
                .px_4()
                .py_2()
                .gap_4()
                .cursor_pointer()
                .fade(move |s, at| s.bg(mix(color, SURFACE, at)))
        };
        let text = |id: String, label: String, query: String| {
            row(id.clone().into(), if id == "query" { SURFACE } else { BACKGROUND })
                .font_semibold()
                .child(label)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| this.search(query.clone(), cx)),
                )
        };
        v_flex()
            .occlude()
            .w(px(336.))
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(SURFACE))
            .bg(rgb(BACKGROUND))
            .child(text("query".into(), format!("Wyszukaj: „{query}”"), query))
            .children(self.items.iter().enumerate().map(|(i, item)| {
                let (cover, title, _) = describe(item, 100);
                let icon = match item {
                    Item::Track(_) => IconName::AudioLines,
                    Item::Playlist(_) => IconName::ListMusic,
                    Item::User(_) => IconName::User,
                };
                row(format!("item-{i}").into(), BACKGROUND)
                    .child(artwork(cover, px(34.), matches!(item, Item::User(_))))
                    .child(div().flex_1().min_w_0().truncate().font_semibold().child(title))
                    .child(Icon::new(icon).small())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            activate(&this.app, &this.items, i, cx);
                            this.close(cx);
                        }),
                    )
            }))
            .children(
                self.queries
                    .iter()
                    .enumerate()
                    .map(|(i, s)| text(format!("query-{i}"), s.query.clone(), s.query.clone())),
            )
    }
}

impl Render for SearchBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .w_full()
            .child(
                // The component has a height of its own, so the box is drawn around it.
                h_flex().h(px(36.)).px_1().rounded(px(4.)).bg(rgb(SURFACE)).child(
                    Input::new(&self.input)
                        .id("search")
                        .appearance(false)
                        .suffix(Icon::new(Glyph::Search).with_size(px(20.)).text_color(rgb(MUTED))),
                ),
            )
            .when(self.open, |s| {
                s.child(deferred(div().absolute().top(px(40.)).left_0().child(self.suggestions(cx))))
            })
    }
}
