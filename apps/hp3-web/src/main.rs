//! Entry of the browser build: the desktop runner, on the web's Emscripten target (see `docs/web.md`).

fn main() -> std::process::ExitCode {
    hp3app::desktop_main()
}

/// A mouse movement the page measured itself (a finger dragging on the touch look area): fed to the game as the relative motion of
/// the mouse, like a locked mouse's.
#[cfg(target_os = "emscripten")]
#[unsafe(no_mangle)]
pub extern "C" fn flipendo_raw_mouse(dx: i32, dy: i32) {
    use sdl3::sys::events::{SDL_EVENT_MOUSE_MOTION, SDL_Event, SDL_MouseMotionEvent, SDL_PushEvent};
    // SAFETY: a plain value event handed to SDL's queue, which copies it.
    unsafe {
        let mut event: SDL_Event = std::mem::zeroed();
        event.motion = SDL_MouseMotionEvent { r#type: SDL_EVENT_MOUSE_MOTION, xrel: dx as f32, yrel: dy as f32, ..std::mem::zeroed() };
        SDL_PushEvent(&mut event);
    }
}

/// The page's touch movement stick, which steers the broom and the creatures the player flies: `x` to the right and `y` upwards,
/// each -1..=1, and whether a finger is on it.
#[cfg(target_os = "emscripten")]
#[unsafe(no_mangle)]
pub extern "C" fn flipendo_set_stick(x: f32, y: f32, down: i32) {
    hp3app::web_stick(x, y, down != 0);
}

/// The page's frame rate slider.
#[cfg(target_os = "emscripten")]
#[unsafe(no_mangle)]
pub extern "C" fn flipendo_set_fps_limit(fps: i32) {
    hp3app::set_fps_limit(fps.max(0) as u32);
}

/// The game's state for the touch controls (see `hp3app::web_state` for the bits).
#[cfg(target_os = "emscripten")]
#[unsafe(no_mangle)]
pub extern "C" fn flipendo_state() -> i32 {
    hp3app::web_state()
}

/// A game command from the page (the Carpe button sends `cheat spellswitch`).
#[cfg(target_os = "emscripten")]
#[unsafe(no_mangle)]
pub extern "C" fn flipendo_command(text: *const std::ffi::c_char) {
    if text.is_null() {
        return;
    }
    // SAFETY: the page passes a NUL-terminated string it allocated for the call.
    let text = unsafe { std::ffi::CStr::from_ptr(text) }.to_string_lossy();
    hp3app::web_command(&text);
}
