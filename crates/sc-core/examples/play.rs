//! Plays the first search result without the UI:
//! `cargo run -p sc-core --example play -- [--volume 0.5] [--at 60] <query>`

use std::time::Duration;

use sc_core::{
    Command, Core, Status,
    api::{Item, Listing, SearchKind},
};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info,sc_core=debug,sc_player=debug").init();
    let (mut volume, mut at, mut query) = (0.5, 0, Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--volume" => volume = args.next().unwrap_or_default().parse()?,
            "--at" => at = args.next().unwrap_or_default().parse()?,
            _ => query.push(arg),
        }
    }

    let runtime = tokio::runtime::Runtime::new()?;
    let core = Core::start(Core::default_dir()?, runtime.handle().clone())?;
    core.start_integrations();
    core.send(Command::SetVolume(volume));
    runtime.block_on(async {
        let page = core.api().list(&Listing::Search(SearchKind::Tracks, query.join(" "))).await?;
        let tracks: Vec<_> = page.collection.iter().filter_map(Item::track).cloned().collect();
        for track in tracks.iter().take(10) {
            println!("{:?}\t{} - {}", track.playability(), track.user.username, track.title);
        }
        let index = tracks.iter().position(|t| t.is_playable()).unwrap_or(0);
        core.send(Command::Play { tracks, index });

        let mut sought = at == 0;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let state = core.state().borrow().clone();
            let title = state.track().map_or("", |t| &t.title);
            println!("{:?} {:.1?} {title}", state.status, core.position());
            if let Some(error) = state.error {
                anyhow::bail!(error);
            }
            if !sought && state.status == Status::Playing {
                sought = true;
                core.send(Command::Seek(Duration::from_secs(at)));
            }
        }
    })
}
