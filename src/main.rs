#![windows_subsystem = "windows"]
mod auth;
mod badges;
mod catalog;
mod chat;
mod emote_disk;
mod emotes;
mod kick_emotes;
mod library;
mod metrics;
mod selection;
mod trend;
mod ui;
mod update;
fn main() {
    unsafe { ui::run() }
}
#[test]
#[ignore]
fn live() {
    use chat::*;
    for (site, name) in [(Site::Twitch, "caseoh_"), (Site::Kick, "xqc")] {
        let (tx, ev) = std::sync::mpsc::sync_channel(100);
        let (_cmd, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            Session {
                site,
                room: name.into(),
                tx,
                rx,
                login: Default::default(),
            }
            .run()
        });
        let mut lines = 0;
        let mut icons = 0;
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 35 {
            match ev.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(Event::Chat(l)) if !l.name.is_empty() => {
                    lines += 1;
                }
                Ok(Event::Emotes(m)) => {
                    icons += m.len();
                    println!("{site:?} icons {icons}");
                }
                Ok(Event::Status(t)) => println!("{site:?} {t}"),
                _ => {}
            }
            if lines >= 3 && (site == Site::Kick || icons > 200) {
                break;
            }
        }
        println!("{site:?} messages {lines}");
        assert!(lines > 0);
    }
}
