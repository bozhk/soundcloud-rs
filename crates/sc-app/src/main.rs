mod app_state;
mod collection;
mod feed;
mod heads;
mod hover;
mod player_bar;
mod playlist_head;
mod profile;
mod queue_panel;
mod route;
mod search_box;
mod settings;
mod shell;
mod shelves;
mod side;
mod smooth;
mod sticky;
mod text;
mod theme;
mod track_page;
mod widgets;

use std::sync::Arc;

use anyhow::Result;
use gpui_kit::{component::TitleBar, *};
use sc_core::Core;

use crate::{
    app_state::AppState,
    route::{Link, Route, Tab},
    shell::Shell,
};

/// For testing: opens every soundcloud.com link written to the named pipe at `path`.
fn follow_links(
    path: std::path::PathBuf,
    runtime: &'static tokio::runtime::Runtime,
    core: Core,
    app: Entity<AppState>,
    cx: &mut App,
) {
    let (send, mut routes) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        loop {
            // Opening blocks until a writer comes; each writer may send several lines.
            let Ok(pipe) = std::fs::File::open(&path) else { return };
            for line in std::io::BufReader::new(pipe).lines().map_while(Result::ok) {
                let route = match Link::parse(&line) {
                    Some(Link::Page(route)) => route,
                    Some(Link::Resolve(url, tab)) => resolve(runtime, &core, &url, tab),
                    None => Route::search(line),
                };
                if send.send(route).is_err() {
                    return;
                }
            }
        }
    });
    cx.spawn(async move |cx| {
        while let Some(route) = routes.recv().await {
            let _ = app.update(cx, |_, cx| cx.emit(route));
        }
    })
    .detach();
}

/// The page of a user, track or playlist link; a search for it if it cannot be found.
fn resolve(runtime: &tokio::runtime::Runtime, core: &Core, url: &str, tab: Tab) -> Route {
    match runtime.block_on(core.api().resolve(url)) {
        Ok(sc_core::api::Item::User(user)) => Route::User(user, tab),
        Ok(sc_core::api::Item::Track(track)) => Route::Track(track),
        Ok(sc_core::api::Item::Playlist(playlist)) => Route::Playlist(playlist),
        Err(e) => {
            tracing::warn!("opening {url}: {e}");
            Route::search(url.rsplit('/').next().unwrap_or(url).to_owned())
        }
    }
}

fn main() -> Result<()> {
    // The web view that makes changes on the account is this same program, started again.
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == sc_webview::FLAG) {
        sc_webview::run(args.next().expect("a profile directory").into());
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
            "warn,symphonia=error,symphonia_core=error,sc_core=info,sc_player=info".into()
        }))
        .init();

    // Never dropped: the integrations use it until the process ends.
    let runtime = Box::leak(Box::new(tokio::runtime::Runtime::new()?));
    let core = Core::start(Core::default_dir()?, runtime.handle().clone())?;

    // `sc-app <query>` starts with a search, `sc-app @<name>` on a profile, and a
    // soundcloud.com link on its page.
    let query = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let start = match (query.strip_prefix('@'), Link::parse(&query)) {
        _ if query.is_empty() => Route::Home,
        (Some(name), _) => resolve(runtime, &core, &format!("https://soundcloud.com/{name}"), Tab::All),
        (None, Some(Link::Page(route))) => route,
        (None, Some(Link::Resolve(url, tab))) => resolve(runtime, &core, &url, tab),
        (None, None) => Route::search(query),
    };
    core.start_integrations();
    let session = core.clone();
    runtime.spawn(async move {
        if let Err(e) = session.restore_session().await {
            tracing::warn!("restoring the session: {e:#}");
        }
        if let Err(e) = session.restore_playback().await {
            tracing::warn!("restoring the queue: {e:#}");
        }
    });
    let images = Arc::new(gpui_http::ReqwestClient::user_agent("soundcloud-rs")?);

    gpui_kit::application().with_assets(theme::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        shell::bind_keys(cx);
        cx.set_http_client(images);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.on_app_quit({
            let core = core.clone();
            move |_| {
                core.save();
                async {}
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1300.), px(820.)), cx);
        let options = WindowOptions {
            app_id: Some("soundcloud-rs".into()),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(800.), px(480.))),
            // The wheel also works over a window without focus, which would get 30 frames a second.
            inactive_frame_interval: None,
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            let app = cx.new(|cx| AppState::new(core.clone(), cx));
            if let Some(path) = std::env::var_os("SC_CONTROL") {
                follow_links(path.into(), runtime, core, app.clone(), cx);
            }
            shell::warm_up_fonts(window);
            cx.new(|cx| Shell::new(app, start, window, cx))
        })
        .expect("open the window");
    });
    Ok(())
}
