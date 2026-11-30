//! A room joined for real: `NOCTORIUM_LISTEN_URL=… ROOM_TOKEN=… ROOM_CODE=… cargo test --test together -- --ignored --nocapture`.

use noctorium::together::{News, Rooms, Sync, Doing, now_ms};
use std::time::{Duration, Instant};

#[test]
#[ignore]
fn joins_hears_presses_and_leaves() {
    let token = std::env::var("ROOM_TOKEN").unwrap();
    let (tell, news) = std::sync::mpsc::channel();
    let rooms = Rooms::enter(token, std::env::var("ROOM_CODE").ok(), move |n| drop(tell.send(n)));
    let mut sync = Sync::default();
    let mut version = 0;
    let started = Instant::now();
    let mut pressed = None;
    while started.elapsed() < Duration::from_secs(30) {
        match news.recv_timeout(Duration::from_millis(300)) {
            Ok(News::View(v)) => {
                version = v.version;
                let todo = sync.follow(&v.room, now_ms(), rooms.server_now(), Doing::Other, 0);
                println!("{:>5} ms v{version} {} members, playing {}, {todo:?}", started.elapsed().as_millis(), v.members.len(), v.room.playing);
                if pressed.is_none() {
                    pressed = Some(Instant::now());
                    rooms.act(serde_json::json!({ "type": "pause" }));
                }
            }
            Ok(other) => println!("{:>5} ms {other:?}", started.elapsed().as_millis()),
            Err(_) => {}
        }
    }
    assert!(version > 0, "never heard from the room");
    drop(rooms);
    std::thread::sleep(Duration::from_secs(2));
}
