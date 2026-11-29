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

/// The page's frame rate slider.
#[cfg(target_os = "emscripten")]
#[unsafe(no_mangle)]
pub extern "C" fn flipendo_set_fps_limit(fps: i32) {
    hp3app::set_fps_limit(fps.max(0) as u32);
}
