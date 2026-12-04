use std::time::Duration;

use gpui_kit::{
    base::{Transition, transition},
    *,
};

type Effect = Box<dyn FnOnce(Stateful<Div>, f32) -> Stateful<Div>>;

/// An element that fades between its normal and its hovered look.
#[derive(IntoElement)]
pub struct Hover {
    base: Stateful<Div>,
    effect: Effect,
}

pub trait HoverExt {
    /// `effect` styles the element; its argument goes from 0 to 1 as the mouse enters.
    fn fade(self, effect: impl FnOnce(Stateful<Div>, f32) -> Stateful<Div> + 'static) -> Hover;
}

impl HoverExt for Stateful<Div> {
    fn fade(self, effect: impl FnOnce(Stateful<Div>, f32) -> Stateful<Div> + 'static) -> Hover {
        Hover { base: self, effect: Box::new(effect) }
    }
}

impl RenderOnce for Hover {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.base.interactivity().element_id.clone().unwrap_or("hover".into());
        let hovered = window.use_keyed_state((id.clone(), "hovered"), cx, |_, _| false);
        let target = if *hovered.read(cx) { 1. } else { 0. };
        let policy = Transition::new(Duration::from_millis(150));
        let at: f32 = transition((id, "fade"), target, policy, window, cx);
        (self.effect)(self.base, at).on_hover(move |on, _, cx| {
            hovered.update(cx, |hovered, cx| {
                *hovered = *on;
                cx.notify();
            });
        })
    }
}

impl Styled for Hover {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for Hover {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Hover {}

impl ParentElement for Hover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.base.extend(elements);
    }
}

/// A color between `from` and `to`.
pub fn mix(from: u32, to: u32, at: f32) -> Rgba {
    let (from, to) = (rgb(from), rgb(to));
    let lerp = |a: f32, b: f32| a + (b - a) * at;
    Rgba { r: lerp(from.r, to.r), g: lerp(from.g, to.g), b: lerp(from.b, to.b), a: 1. }
}
