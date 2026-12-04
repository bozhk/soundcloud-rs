//! A column that scrolls with a list until its end shows, then stays, like a sticky sidebar.

use gpui_kit::*;

/// Placed at the top of the list's viewport. Positioned while painting, from the scroll offset
/// of this very frame, so it never lags behind the list.
pub struct Sticky {
    child: AnyElement,
    scroll: ScrollHandle,
    /// Where the column starts in the list's content.
    start: Pixels,
    /// Space kept above and below it.
    margin: Pixels,
}

pub fn sticky(child: impl IntoElement, scroll: &ScrollHandle, start: Pixels, margin: Pixels) -> Sticky {
    Sticky { child: child.into_any_element(), scroll: scroll.clone(), start, margin }
}

/// Top of a column of `height` in a viewport of `room`, scrolled by `scrolled` (zero or less).
fn top(start: Pixels, scrolled: Pixels, room: Pixels, height: Pixels, margin: Pixels) -> Pixels {
    // A short column stays below the top edge, a tall one above the bottom edge.
    let stop = if height + margin * 2. <= room { margin } else { room - height - margin };
    (start + scrolled).max(stop.min(start))
}

impl Element for Sticky {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let room = self.scroll.bounds().size.height;
        let y = top(self.start, self.scroll.offset().y, room, bounds.size.height, self.margin);
        window.with_element_offset(point(px(0.), y), |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::top;

    #[test]
    fn follows_then_stays() {
        let (m, room) = (px(24.), px(800.));
        // Short: scrolls with the page, then keeps to the top.
        assert_eq!(top(px(300.), px(0.), room, px(400.), m), px(300.));
        assert_eq!(top(px(300.), px(-100.), room, px(400.), m), px(200.));
        assert_eq!(top(px(300.), px(-1000.), room, px(400.), m), m);
        // Tall: scrolls until its end shows, then keeps to the bottom.
        assert_eq!(top(px(300.), px(-500.), room, px(1200.), m), px(-200.));
        assert_eq!(top(px(300.), px(-5000.), room, px(1200.), m), px(-424.));
    }
}
