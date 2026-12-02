// mmr-api-v2 automatically disconnects from psynet to not always be connected, meaning the
// first few requests take longer. so sending a "wake-up" will connect it that way subsequent
// requests complete faster

use std::thread;

pub fn wake_up_api() {
    thread::spawn(|| {
        if let Err(error) = ureq::get("https://mmr.kmdw.dev/warm-up").call() {
            eprintln!("[wake up] error: {error:#?}");
        }
    });
}
