use std::borrow::Cow;

use gpui_kit::{
    assets::{AllAssets, IconNamed},
    component::theme::{Theme, ThemeMode},
    *,
};

pub const ORANGE: u32 = 0xff5500;
pub const BACKGROUND: u32 = 0x121212;
pub const SURFACE: u32 = 0x303030;
pub const TEXT: u32 = 0xffffff;
pub const MUTED: u32 = 0x999999;

/// SoundCloud's dark theme.
pub fn apply(cx: &mut App) {
    let fonts: [&'static [u8]; 4] = [
        include_bytes!("../assets/fonts/Inter-Regular.ttf"),
        include_bytes!("../assets/fonts/Inter-Medium.ttf"),
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
        include_bytes!("../assets/fonts/Inter-Bold.ttf"),
    ];
    if let Err(e) = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).to_vec()) {
        tracing::warn!("loading the font: {e:#}");
    }
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        let c = |hex: u32| Hsla::from(rgb(hex));
        theme.font_family = "Inter".into();
        theme.radius = px(4.);
        // The unit of `gap_4` and the like; the text itself is 14 px, see the shell.
        theme.font_size = px(16.);
        theme.background = c(BACKGROUND);
        theme.foreground = c(TEXT);
        theme.title_bar = c(BACKGROUND);
        theme.title_bar_border = c(BACKGROUND);
        theme.popover = c(BACKGROUND);
        theme.popover_foreground = c(TEXT);
        theme.border = c(SURFACE);
        theme.input = c(SURFACE);
        theme.muted = c(SURFACE);
        theme.muted_foreground = c(MUTED);
        theme.accent = c(SURFACE);
        theme.accent_foreground = c(TEXT);
        theme.primary = c(ORANGE);
        theme.button_primary = c(ORANGE);
        theme.button_primary_hover = c(0xff6a1f);
        theme.button_primary_active = c(0xe04a00);
        theme.button_primary_foreground = c(TEXT);
        theme.ring = c(MUTED);
        theme.switch = c(0x555555);
        theme.slider_bar = c(ORANGE);
        theme.slider_thumb = c(TEXT);
    });
}

/// SoundCloud's own icons.
macro_rules! glyphs {
    ($($name:ident => $file:literal,)*) => {
        #[derive(Clone, Copy)]
        pub enum Glyph {
            $($name,)*
        }

        impl IconNamed for Glyph {
            fn path(self) -> SharedString {
                match self {
                    $(Self::$name => concat!("app/", $file),)*
                }
                .into()
            }
        }

        fn glyph(path: &str) -> Option<&'static [u8]> {
            $(if path == concat!("app/", $file) {
                return Some(include_bytes!(concat!("../assets/", $file)));
            })*
            None
        }
    };
}

glyphs! {
    Cart => "cart.svg",
    Comment => "comment.svg",
    Copy => "copy.svg",
    Enqueue => "enqueue.svg",
    Follow => "follow.svg",
    Grip => "grip.svg",
    Hd => "hd.svg",
    Heart => "heart.svg",
    Logo => "logo.svg",
    More => "more.svg",
    Next => "next.svg",
    Pause => "pause.svg",
    Pencil => "pencil.svg",
    Play => "play.svg",
    PlayLarge => "play-large.svg",
    Previous => "previous.svg",
    Queue => "queue.svg",
    Repeat => "repeat.svg",
    Repost => "repost.svg",
    Search => "search.svg",
    Share => "share.svg",
    Shuffle => "shuffle.svg",
    Station => "station.svg",
    Tracks => "tracks.svg",
    User => "user.svg",
    Verified => "verified.svg",
    Volume => "volume.svg",
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match glyph(path) {
            Some(icon) => Ok(Some(icon.into())),
            None => AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        AllAssets.list(path)
    }
}
