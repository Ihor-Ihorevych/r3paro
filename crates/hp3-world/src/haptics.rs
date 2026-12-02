//! What the phone should make the player feel: a hit that costs health, a hard landing.
//!
//! The engine only says that something happened and how strongly; a platform (the Android activity) polls [`current`] and
//! turns it into vibration of the phone or the gamepad. Nothing here depends on the platform, so a desktop build just never reads it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use hp3_script::Vm;

use crate::{get, world};

/// A hit that cost the player health.
pub const KIND_DAMAGE: u32 = 1;
/// The player landed hard after a fall.
pub const KIND_LANDED: u32 = 2;

/// The latest event: `sequence << 20 | kind << 16 | strength` (strength 0..=1000). The sequence changes with every event, so a
/// poller that sees a new number knows there is one more to feel (events between two polls merge into the last).
static EVENT: AtomicU32 = AtomicU32::new(0);

/// Falling speed (units per second) below which a landing is not felt, and the speed that feels the strongest.
const LAND_MIN: f32 = 650.0;
const LAND_MAX: f32 = 1500.0;

/// Says that something happened, `strength` from 0 to 1.
pub fn push(kind: u32, strength: f32) {
    let strength = (strength.clamp(0.0, 1.0) * 1000.0) as u32;
    let next = ((EVENT.load(Ordering::Relaxed) >> 20) + 1) & 0xFFF;
    EVENT.store((next << 20) | ((kind & 0xF) << 16) | strength, Ordering::Relaxed);
}

/// The latest event, as `push` packed it (0 before any).
pub fn current() -> u32 {
    EVENT.load(Ordering::Relaxed)
}

/// The player touched the ground at `fall_speed` (units per second, downwards): a hard landing is felt.
pub fn landed(fall_speed: f32) {
    if fall_speed >= LAND_MIN {
        push(KIND_LANDED, (fall_speed - LAND_MIN) / (LAND_MAX - LAND_MIN));
    }
}

struct Watch {
    /// The player's pawn that `health` belongs to: another pawn (a new level, a transformation) starts the watch again.
    pawn: Option<hp3_script::ObjId>,
    health: i32,
    /// The most health seen: a hit is felt in proportion to it.
    most: i32,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch { pawn: None, health: 0, most: 1 });

/// Looks at the player's health once a tick: a drop is a hit.
pub fn tick(vm: &mut Vm<'_>) {
    let Some(pawn) = world(vm).player.and_then(|pc| get(vm, pc, "Pawn").as_obj()) else { return };
    let health = get(vm, pawn, "Health").as_int();
    let Ok(mut w) = WATCH.lock() else { return };
    if w.pawn != Some(pawn) {
        *w = Watch { pawn: Some(pawn), health, most: health.max(1) };
        return;
    }
    w.most = w.most.max(health);
    if health < w.health {
        let lost = (w.health - health) as f32 / w.most.max(1) as f32;
        push(KIND_DAMAGE, 0.35 + lost * 2.0);
    }
    w.health = health;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_landing_is_not_felt_and_a_hard_one_is() {
        let before = current();
        landed(400.0);
        assert_eq!(current(), before, "an ordinary jump's landing makes no event");
        landed(LAND_MAX + 500.0);
        let e = current();
        assert_ne!(e >> 20, before >> 20, "a hard landing makes a new event");
        assert_eq!((e >> 16) & 0xF, KIND_LANDED);
        assert_eq!(e & 0xFFFF, 1000, "strength is capped at the strongest");
    }
}
