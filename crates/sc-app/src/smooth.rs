//! Smooth scrolling for mouse wheels, which otherwise jump a few lines at a time.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::*;

/// How long the glide takes to cover most (63 %) of what is left.
const PACE: Duration = Duration::from_millis(55);

/// Put the element it makes in front of the scrolling one, in the same parent: the list still
/// handles the wheel itself (so nested lists keep working), and this then turns the jump into
/// a glide. Touchpads already scroll smoothly and are left alone.
#[derive(Clone, Default)]
pub struct Smooth {
    /// Where the glide is heading.
    target: Rc<Cell<Option<Pixels>>>,
    /// The offset before the list handled the wheel.
    before: Rc<Cell<Pixels>>,
    /// When the glide last moved.
    moved: Rc<Cell<Option<Instant>>>,
}

impl Smooth {
    pub fn element(&self, handle: &ScrollHandle) -> impl IntoElement + use<> {
        let (this, scroll, handle) = (self.clone(), handle.clone(), handle.clone());
        canvas(
            // Before the list is laid out, so that it moves in this very frame.
            move |_, window, _| this.glide(&scroll, window),
            {
                let smooth = self.clone();
                move |bounds, _, window, _| {
                    window.on_mouse_event(move |e: &ScrollEvent, phase, window, _| {
                        if !bounds.contains(&e.position) {
                            return;
                        }
                        if e.delta.precise() {
                            smooth.target.set(None);
                            return;
                        }
                        let offset = handle.offset();
                        if phase.capture() {
                            smooth.before.set(offset.y);
                            return;
                        }
                        let before = smooth.before.get();
                        let moved = offset.y - before;
                        if moved == px(0.) {
                            return;
                        }
                        // A wheel notch moves about as far as in a browser.
                        let lowest = -handle.max_offset().y;
                        let from = smooth.target.get().unwrap_or(before);
                        smooth.target.set(Some((from + moved * 1.6).clamp(lowest, px(0.))));
                        handle.set_offset(point(offset.x, before));
                        window.refresh();
                    });
                }
            },
        )
        .absolute()
        .size_full()
    }

    /// Moves towards the target by as much as the time since the last frame asks for.
    fn glide(&self, handle: &ScrollHandle, window: &mut Window) {
        let Some(target) = self.target.get() else { return self.moved.set(None) };
        let now = Instant::now();
        // The first frame has no last one, and a hiccup should not turn into a jump.
        let passed = self.moved.get().map_or(Duration::from_millis(8), |at| now - at).min(Duration::from_millis(34));
        let offset = handle.offset();
        let left = target - offset.y;
        let next = if left.abs() < px(0.5) {
            self.target.set(None);
            self.moved.set(None);
            target
        } else {
            self.moved.set(Some(now));
            // A refresh would be ignored here, in the middle of drawing.
            window.request_animation_frame();
            offset.y + left * share(passed)
        };
        handle.set_offset(point(offset.x, next));
    }
}

/// The share of the way left that is covered in this time, the same at any refresh rate.
fn share(passed: Duration) -> f32 {
    1. - (-passed.as_secs_f32() / PACE.as_secs_f32()).exp()
}

/// A page that scrolls smoothly.
#[derive(Clone, Default)]
pub struct Scroll {
    handle: ScrollHandle,
    smooth: Smooth,
}

impl Scroll {
    pub fn view(&self, id: &'static str, child: impl IntoElement) -> Div {
        div().relative().size_full().child(self.smooth.element(&self.handle)).child(
            div().id(id).size_full().overflow_y_scroll().track_scroll(&self.handle).child(child),
        )
    }

    /// Whether a part of the page is on screen, or about to be.
    pub fn shows(&self, top: Pixels, height: Pixels, window: &Window) -> bool {
        const AHEAD: Pixels = px(400.);
        let seen = -self.handle.offset().y;
        top + height > seen - AHEAD && top < seen + window.viewport_size().height + AHEAD
    }

    pub fn moved(&self) -> bool {
        self.handle.offset().y < px(0.)
    }

    /// How much of the page is left below.
    pub fn left(&self) -> Pixels {
        self.handle.max_offset().y + self.handle.offset().y
    }

    pub fn to_top(&self) {
        self.handle.set_offset(Point::default());
        self.smooth.target.set(None);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::share;

    #[test]
    fn same_pace_at_any_refresh_rate() {
        let left = |hz: u32| (0..hz / 10).fold(1., |left, _| left * (1. - share(Duration::from_secs(1) / hz)));
        assert!((left(60) - left(160)).abs() < 0.01);
    }
}
