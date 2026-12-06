//! The counter on the pure-Rust core: an Emscripten executable whose `main`
//! starts the app and returns, leaving the page's event loop to drive it.

fn main() {
    let code = browser_sample::rustolonia_main();
    if code != 0 {
        std::process::exit(code);
    }
}
