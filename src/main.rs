mod ax;
mod config;
mod display;
mod eventtap;
mod hotkeys;

pub static DEBUG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

macro_rules! debug {
    ($($arg:tt)*) => {
        if crate::DEBUG.load(std::sync::atomic::Ordering::Relaxed) {
            eprintln!($($arg)*);
        }
    }
}

pub(crate) use debug;

fn main() {
    if std::env::args().any(|a| a == "--debug") {
        DEBUG.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    match config::load() {
        Ok(config) => hotkeys::set_config(config),
        Err(e) => {
            eprintln!("Invalid config: {e}");
            std::process::exit(1);
        }
    }

    eventtap::run();
}
