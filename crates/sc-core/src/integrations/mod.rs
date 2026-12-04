//! Parts that follow the player from outside: each one gets a [`Core`] and nothing else.

mod discord;
mod media_keys;

pub use discord::DiscordStatus;

use crate::Core;

pub fn start(core: &Core) {
    core.runtime().spawn(media_keys::run(core.clone()));
    let core = core.clone();
    // The Discord IPC client blocks.
    std::thread::spawn(move || discord::run(core));
}
