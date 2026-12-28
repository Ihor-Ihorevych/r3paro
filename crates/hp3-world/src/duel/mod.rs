//! The wizard duel: HP2's duelling, fought in HP3 with HP3's own charms. `sim` (the duel's rules and the rival's
//! mind) and `ladder` (who is fought next and for what) are pure Rust with no script VM dependency; `glue` is where
//! a duel meets the level that is loaded, `hud` (called only from `canvas::render`) is what it puts on screen, and
//! `club` is the rival who waits in the Grounds hub, the ladder's file and the prize.

pub mod club;
pub mod glue;
pub mod hud;
pub mod ladder;
pub mod sim;
