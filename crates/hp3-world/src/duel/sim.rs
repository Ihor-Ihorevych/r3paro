//! The wizard duel itself, as plain numbers: two duellists on a lane, the spells in flight between them, and the
//! opponent's mind. No script VM here; `glue` puts what this says onto the level's actors.
//!
//! The rules re-express HP2's duel (its `Duellist`, `harry` and `spellDuel*` scripts): three spells, a charge that
//! builds for a second while the cast key is held, damage that scales with the charge, a stun after every hit and a
//! shield that sends a spell back faster and stronger than it came. HP3 has neither Mimblewimble nor Expelliarmus,
//! so its own charms play the three parts (see `Spell`).
//!
//! The lane's frame: `x` runs from Harry's starting spot towards the opponent's, `y` across it. Harry starts at the
//! origin and the opponent at (`LANE`, 0).

use glam::Vec2;

/// The distance between the two starting spots.
pub const LANE: f32 = 520.0;
/// How far either duellist may step along the lane from their starting spot (HP2's `fLimitInXDirection`).
pub const STEP_LIMIT: f32 = 100.0;
/// Half the width of the floor the duel is fought on.
pub const HALF_WIDTH: f32 = 230.0;
/// Walking speeds: Harry's run and a character's walk in HP2.
pub const HARRY_SPEED: f32 = 240.0;
pub const OPPONENT_SPEED: f32 = 200.0;
/// A duellist's collision radius (both games give their characters 15).
pub const RADIUS: f32 = 15.0;
/// How close a spell's centre has to come to a duellist's axis to hit.
pub const HIT_RADIUS: f32 = RADIUS + 11.0;
/// Seconds of holding the cast key for a full charge.
pub const CHARGE_TIME: f32 = 1.0;
/// How long a spell flies before it fades.
pub const SPELL_LIFE: f32 = 8.0;
/// How long the shield stands once cast (the length of the shield spell itself).
pub const SHIELD_TIME: f32 = 0.9;
/// The health both sides start with.
pub const MAX_HEALTH: i32 = 100;
/// The opponent's cast: the spell leaves the wand this long into the swing, and the swing lasts this long.
pub const CAST_WINDUP: f32 = 0.45;
pub const CAST_TIME: f32 = 0.8;
/// How often a rival of no intellect sees Harry's spell coming; a perfect one always does.
pub const NOTICE_FLOOR: f32 = 0.35;
/// The breather a rival of no intellect takes after a cast; a perfect one takes none.
pub const REST_AFTER_CAST: f32 = 1.6;
/// Harry's own cast swing, during which he cannot start another, and how far into it the spell leaves the wand.
pub const HARRY_CAST_TIME: f32 = 0.4;
pub const HARRY_CAST_WINDUP: f32 = 0.14;
/// The longest a taunt lasts.
pub const TAUNT_TIME: f32 = 1.6;

/// The three duelling spells, by the part they play. The names are HP3's charms that play them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spell {
    /// The plain attack (HP2's duelling Rictusempra): damage by charge, a second's stun.
    Rictusempra,
    /// The freezing attack (HP2's Mimblewimble): a long stun, and damage only every other time.
    Glacius,
    /// The shield (HP2's Expelliarmus): nothing flies; while it stands, a spell that arrives is sent back.
    Depulso,
}

impl Spell {
    pub const ALL: [Spell; 3] = [Spell::Rictusempra, Spell::Glacius, Spell::Depulso];

    pub fn name(self) -> &'static str {
        match self {
            Spell::Rictusempra => "Rictusempra",
            Spell::Glacius => "Glacius",
            Spell::Depulso => "Depulso",
        }
    }

    /// The next spell of the cycle key.
    pub fn next(self) -> Spell {
        match self {
            Spell::Rictusempra => Spell::Glacius,
            Spell::Glacius => Spell::Depulso,
            Spell::Depulso => Spell::Rictusempra,
        }
    }

    /// How fast it leaves the wand.
    pub fn speed(self) -> f32 {
        match self {
            Spell::Rictusempra => 500.0,
            Spell::Glacius => 400.0,
            Spell::Depulso => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Harry,
    /// One of the rivals (there are one to three), by its place in `Duel::rivals`.
    Rival(u8),
}

impl Side {
    /// 0 for Harry, 1.. for the rivals: the place in a list of everyone on the floor.
    pub fn index(self) -> usize {
        match self {
            Side::Harry => 0,
            Side::Rival(k) => 1 + k as usize,
        }
    }

    pub fn is_harry(self) -> bool {
        self == Side::Harry
    }
}

/// The most rivals on the floor at once.
pub const MAX_RIVALS: usize = 3;
/// What Harry's health grows by for every rival past the first, as a share of `MAX_HEALTH`.
pub const HEALTH_PER_EXTRA_RIVAL: f32 = 0.6;

/// The health a hit takes. `on_harry`: the spell struck Harry. `intellect` is the opponent's (0..1): a cleverer
/// opponent is also a tougher one. A spell with no charge at all does nothing; Harry is never hit for less than a
/// full charge's worth; no hit takes more than half of all the health there is.
pub fn damage(on_harry: bool, spell: Spell, charge: f32, intellect: f32) -> i32 {
    if charge == 0.0 {
        return 0;
    }
    let max = MAX_HEALTH as f32;
    let pool = if spell == Spell::Rictusempra { max } else { max / 5.0 };
    let charge = if on_harry { charge.max(1.0) } else { charge };
    let share = if on_harry { 0.25 } else { 0.25 * intellect * intellect - 0.625 * intellect + 0.5 };
    (pool * share * charge).clamp(1.0, max / 2.0) as i32
}

/// What a shield gives a spell it turns round: a tenth of the way to a charge of 5, a quarter of the way to a
/// speed of 1000.
pub fn reflected(charge: f32, speed: f32) -> (f32, f32) {
    ((charge + (5.0 - charge) * 0.1).min(5.0), (speed + (1000.0 - speed) * 0.25).min(1000.0))
}

/// The stun a hit leaves on the one it struck.
pub fn stun_after(on_harry: bool, spell: Spell, intellect: f32) -> f32 {
    match (spell, on_harry) {
        (Spell::Glacius, true) => 2.0 + 2.0 * intellect,
        (Spell::Glacius, false) => 4.0 - 2.0 * intellect,
        _ => 1.0,
    }
}

/// A spell in flight.
#[derive(Clone, Copy, Debug)]
pub struct Bolt {
    pub id: u32,
    pub owner: Side,
    pub spell: Spell,
    pub pos: Vec2,
    pub dir: Vec2,
    pub speed: f32,
    pub charge: f32,
    pub life: f32,
    /// Which rivals have read this spell (Harry's only; a bit each): rolled once, when it is cast or sent back.
    pub noticed: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct Fighter {
    pub pos: Vec2,
    pub vel: Vec2,
    pub health: i32,
    /// The health they began with.
    pub max: i32,
    /// Seconds left of the last hit's stun: no casting meanwhile.
    pub stun: f32,
    /// The spell selected (Harry) or being readied (the opponent).
    pub spell: Spell,
    pub charging: bool,
    /// 0..1.
    pub charge: f32,
    /// Seconds the shield still stands.
    pub shield: f32,
    /// Seconds left of the cast swing.
    pub casting: f32,
}

impl Fighter {
    fn new(pos: Vec2) -> Fighter {
        Fighter { pos, vel: Vec2::ZERO, health: MAX_HEALTH, max: MAX_HEALTH, stun: 0.0, spell: Spell::Rictusempra, charging: false, charge: 0.0, shield: 0.0, casting: 0.0 }
    }

    fn stop_charging(&mut self) {
        self.charging = false;
        self.charge = 0.0;
    }
}

/// What the player's keys ask for this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Keys {
    /// -1..1 along the lane (towards the opponent is +) and across it.
    pub forward: f32,
    pub strafe: f32,
    /// The cast key, held.
    pub cast: bool,
    /// The cycle key went down this frame.
    pub cycle: bool,
    /// A spell picked directly.
    pub pick: Option<Spell>,
    /// The shield key went down this frame: the shield at once, whatever spell is chosen. (HP2 has no such key:
    /// there the shield spell is chosen first. Kept as well; this is for a touch screen and for a quick hand.)
    pub shield: bool,
}

/// What the opponent is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mind {
    /// The bow before the first spell.
    Opening(f32),
    /// Deciding (takes no time).
    Patrol,
    /// Standing for a moment.
    Stay(f32),
    /// Walking to a spot.
    Walk(Vec2),
    /// The cast swing: seconds into it, and whether the spell has left the wand.
    Shot(f32, bool),
    /// Behind the shield, seconds left.
    Defence(f32),
    Taunt(f32),
    /// The duel is over.
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A duellist began to charge a spell.
    Charging(Side, Spell),
    /// A duellist began the cast swing; the spell follows at its stroke.
    Swing(Side),
    Cast { by: Side, spell: Spell, bolt: u32 },
    Shield(Side),
    Reflected { by: Side, bolt: u32 },
    Hit { on: Side, spell: Spell, bolt: u32, damage: i32 },
    /// A spell ran out of time or left the floor.
    Faded { bolt: u32 },
    Selected(Spell),
    Taunt(Side),
    /// A rival is out of the duel (others may fight on).
    Down(Side),
    /// Harry tried to cast while stunned.
    Fumble,
    Over { winner: Side },
}

/// A small generator of its own, so a duel plays the same way from the same seed.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// 0..n.
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next() >> 24) % n.max(1) as u64) as u32
    }

    /// 0..1.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// One rival on the floor.
#[derive(Clone, Copy, Debug)]
pub struct RivalState {
    pub f: Fighter,
    pub mind: Mind,
    /// Its skill, 0..1.
    pub intellect: f32,
    /// Where across the floor it keeps to, measured from Harry: alone it faces him, in company each takes a side.
    pub offset: f32,
}

#[derive(Clone, Debug)]
pub struct Duel {
    pub harry: Fighter,
    pub rivals: Vec<RivalState>,
    pub bolts: Vec<Bolt>,
    pub winner: Option<Side>,
    pub time: f32,
    rng: Rng,
    next_bolt: u32,
    /// Whether the cast key was held last frame.
    cast_was_held: bool,
    /// Harry's spell that is on its way out of the wand: which, how charged, and the seconds until it flies.
    leaving: Option<(Spell, f32, f32)>,
}

fn clamp_to(side: Side, p: Vec2) -> Vec2 {
    let home = if side == Side::Harry { 0.0 } else { LANE };
    Vec2::new(p.x.clamp(home - STEP_LIMIT, home + STEP_LIMIT), p.y.clamp(-HALF_WIDTH, HALF_WIDTH))
}

/// Where across the floor each of `n` rivals keeps to, from Harry.
fn offsets(n: usize) -> &'static [f32] {
    match n {
        0 | 1 => &[0.0],
        2 => &[-75.0, 75.0],
        _ => &[0.0, -125.0, 125.0],
    }
}

impl Duel {
    /// A duel against one rival.
    pub fn new(intellect: f32, seed: u64) -> Duel {
        Duel::against(&[intellect], seed)
    }

    /// A duel against one to three rivals at once, of these skills. Harry starts with more health for each one
    /// past the first.
    pub fn against(intellects: &[f32], seed: u64) -> Duel {
        let n = intellects.len().clamp(1, MAX_RIVALS);
        let rivals = (0..n)
            .map(|k| {
                let offset = offsets(n)[k];
                RivalState { f: Fighter::new(Vec2::new(LANE, offset)), mind: Mind::Opening(1.2 + 0.5 * k as f32), intellect: intellects.get(k).copied().unwrap_or(0.5).clamp(0.0, 1.0), offset }
            })
            .collect();
        let mut harry = Fighter::new(Vec2::ZERO);
        harry.max = (MAX_HEALTH as f32 * (1.0 + HEALTH_PER_EXTRA_RIVAL * (n - 1) as f32)) as i32;
        harry.health = harry.max;
        Duel { harry, rivals, bolts: Vec::new(), winner: None, time: 0.0, rng: Rng::new(seed), next_bolt: 1, cast_was_held: false, leaving: None }
    }

    pub fn fighter(&self, side: Side) -> &Fighter {
        match side {
            Side::Harry => &self.harry,
            Side::Rival(k) => &self.rivals[(k as usize).min(self.rivals.len() - 1)].f,
        }
    }

    fn fighter_mut(&mut self, side: Side) -> &mut Fighter {
        match side {
            Side::Harry => &mut self.harry,
            Side::Rival(k) => {
                let k = (k as usize).min(self.rivals.len() - 1);
                &mut self.rivals[k].f
            }
        }
    }

    /// Everyone on the floor: Harry, then the rivals.
    pub fn sides(&self) -> Vec<Side> {
        std::iter::once(Side::Harry).chain((0..self.rivals.len()).map(|k| Side::Rival(k as u8))).collect()
    }

    /// Whether a rival still fights.
    pub fn standing(&self, k: usize) -> bool {
        self.rivals.get(k).is_some_and(|r| r.f.health > 0)
    }

    /// Which rivals read a spell Harry sends their way (a bit each). HP2's duellist always does, and gets hit only by
    /// a spell that grazes it or arrives while it is stunned or swinging; at 60 frames a second that leaves the
    /// dimmest rival as hard to hit as the cleverest, so here a rival's intellect also decides how often it sees a
    /// spell coming.
    fn notices(&mut self) -> u8 {
        let mut bits = 0;
        for k in 0..self.rivals.len() {
            if self.rng.unit() < NOTICE_FLOOR + (1.0 - NOTICE_FLOOR) * self.rivals[k].intellect {
                bits |= 1 << k;
            }
        }
        bits
    }

    fn spawn_bolt(&mut self, owner: Side, spell: Spell, charge: f32, dir: Vec2, events: &mut Vec<Event>) {
        let from = self.fighter(owner).pos;
        let dir = dir.try_normalize().unwrap_or(if owner == Side::Harry { Vec2::X } else { -Vec2::X });
        let id = self.next_bolt;
        self.next_bolt += 1;
        // It starts just outside the caster, so it cannot strike them.
        let noticed = if owner.is_harry() { self.notices() } else { 0 };
        self.bolts.push(Bolt { id, owner, spell, pos: from + dir * (RADIUS + 8.0), dir, speed: spell.speed(), charge, life: SPELL_LIFE, noticed });
        events.push(Event::Cast { by: owner, spell, bolt: id });
    }

    /// One frame of the duel.
    pub fn step(&mut self, dt: f32, keys: Keys) -> Vec<Event> {
        let mut events = Vec::new();
        if self.winner.is_some() {
            self.harry.vel = Vec2::ZERO;
            for r in &mut self.rivals {
                r.f.vel = Vec2::ZERO;
            }
            return events;
        }
        self.time += dt;
        self.step_harry(dt, keys, &mut events);
        for k in 0..self.rivals.len() {
            if self.standing(k) {
                self.step_rival(k, dt, &mut events);
            } else {
                self.rivals[k].f.vel = Vec2::ZERO;
            }
        }
        self.step_bolts(dt, &mut events);
        if self.winner.is_none() {
            let winner = if self.rivals.iter().all(|r| r.f.health <= 0) {
                Some(Side::Harry)
            } else if self.harry.health <= 0 {
                // Whoever of them still stands and is first in the list takes the bow.
                Some(Side::Rival((0..self.rivals.len()).find(|&k| self.standing(k)).unwrap_or(0) as u8))
            } else {
                None
            };
            if let Some(w) = winner {
                self.winner = Some(w);
                self.harry.stop_charging();
                for r in &mut self.rivals {
                    r.mind = Mind::Done;
                    r.f.stop_charging();
                }
                self.bolts.clear();
                events.push(Event::Over { winner: w });
            }
        }
        events
    }

    fn step_harry(&mut self, dt: f32, keys: Keys, events: &mut Vec<Event>) {
        let h = &mut self.harry;
        let was_stunned = h.stun > 0.0;
        h.stun = (h.stun - dt).max(0.0);
        h.shield = (h.shield - dt).max(0.0);
        h.casting = (h.casting - dt).max(0.0);
        // He walks and sidesteps freely, always facing up the lane.
        let want = Vec2::new(keys.forward, keys.strafe);
        h.vel = want.clamp_length_max(1.0) * HARRY_SPEED;
        let to = clamp_to(Side::Harry, h.pos + h.vel * dt);
        h.vel = (to - h.pos) / dt.max(1e-4);
        h.pos = to;
        // The spell is changed only while none is being charged.
        if !h.charging {
            let picked = keys.pick.or(keys.cycle.then(|| h.spell.next()));
            if let Some(s) = picked.filter(|s| *s != h.spell) {
                h.spell = s;
                events.push(Event::Selected(s));
            }
        }
        let pressed = keys.cast && !self.cast_was_held;
        let released = !keys.cast && self.cast_was_held;
        self.cast_was_held = keys.cast;
        let h = &mut self.harry;
        if h.stun > 0.0 || was_stunned {
            // A stunned wizard gets no spell out, not even the one his swing had begun.
            if pressed || (released && h.charging) {
                events.push(Event::Fumble);
            }
            h.stop_charging();
            self.leaving = None;
            return;
        }
        // The swing reaches its stroke: the spell flies, straight up the lane from where he stands now.
        if let Some((spell, charge, left)) = self.leaving {
            if left - dt <= 0.0 {
                self.leaving = None;
                self.spawn_bolt(Side::Harry, spell, charge, Vec2::X, events);
            } else {
                self.leaving = Some((spell, charge, left - dt));
            }
        }
        let h = &mut self.harry;
        if keys.shield && h.casting == 0.0 {
            // The shield key: whatever was being charged is given up for it.
            h.stop_charging();
            self.leaving = None;
            h.shield = SHIELD_TIME;
            h.casting = SHIELD_TIME;
            events.push(Event::Shield(Side::Harry));
            return;
        }
        if h.spell == Spell::Depulso {
            // The shield is not charged: the key raises it at once.
            if pressed && h.casting == 0.0 {
                h.shield = SHIELD_TIME;
                h.casting = SHIELD_TIME;
                events.push(Event::Shield(Side::Harry));
            }
            return;
        }
        if keys.cast && !h.charging && h.casting == 0.0 {
            h.charging = true;
            h.charge = 0.0;
            events.push(Event::Charging(Side::Harry, h.spell));
        }
        if h.charging {
            if keys.cast {
                h.charge = (h.charge + dt / CHARGE_TIME).min(1.0);
            } else {
                // Let go: the swing begins, and the spell leaves the wand at its stroke with the charge it has.
                let (spell, charge) = (h.spell, h.charge);
                h.stop_charging();
                h.casting = HARRY_CAST_TIME;
                self.leaving = Some((spell, charge, HARRY_CAST_WINDUP));
                events.push(Event::Swing(Side::Harry));
            }
        }
    }

    /// Whether a spell of Harry's is on a line that passes rival `k` (HP2's `HarrySpellGoesInMyDirection`).
    fn spell_coming(&self, k: usize) -> bool {
        let r = &self.rivals[k];
        let o = &r.f;
        if o.stun > 0.0 || o.spell == Spell::Depulso {
            return false;
        }
        self.bolts.iter().filter(|b| b.owner == Side::Harry && b.noticed & (1 << k) != 0).any(|b| {
            let v = b.dir * b.speed;
            if v.x == 0.0 {
                return false;
            }
            let t = (o.pos.x - b.pos.x) / v.x;
            t >= 0.0 && (b.pos.y + v.y * t - o.pos.y).abs() < RADIUS * (1.0 + r.intellect * 0.5)
        })
    }

    /// Whether a spell of Harry's is about to strike rival `k` (HP2's `HarrySpellAboutToHitMe`).
    fn spell_at_hand(&self, k: usize) -> bool {
        let r = &self.rivals[k];
        r.f.stun == 0.0 && self.bolts.iter().filter(|b| b.owner == Side::Harry).any(|b| b.pos.distance(r.f.pos) < RADIUS * (2.0 + 3.0 * r.intellect))
    }

    /// Rival `k` picks its next attack and starts to charge it (HP2's `StartCharging`).
    fn rival_charges(&mut self, k: usize, events: &mut Vec<Event>) {
        if self.winner.is_some() || self.rivals[k].f.stun > 0.0 {
            return;
        }
        // A stunned Harry is finished off with the plain attack; otherwise it is one of the two.
        let spell = if self.harry.stun > 0.0 || self.rng.below(2) == 0 { Spell::Rictusempra } else { Spell::Glacius };
        let o = &mut self.rivals[k].f;
        o.spell = spell;
        o.charging = true;
        o.charge = 0.0;
        events.push(Event::Charging(Side::Rival(k as u8), spell));
    }

    fn step_rival(&mut self, k: usize, dt: f32, events: &mut Vec<Event>) {
        let side = Side::Rival(k as u8);
        let i = self.rivals[k].intellect;
        let was_stunned = self.rivals[k].f.stun > 0.0;
        {
            let o = &mut self.rivals[k].f;
            o.stun = (o.stun - dt).max(0.0);
            o.shield = (o.shield - dt).max(0.0);
            if o.charging {
                o.charge = (o.charge + dt / CHARGE_TIME).min(1.0);
            }
        }
        // The stun wears off: back to the attack.
        if was_stunned && self.rivals[k].f.stun == 0.0 {
            self.rival_charges(k, events);
            self.rivals[k].mind = Mind::Patrol;
        }
        let busy = matches!(self.rivals[k].mind, Mind::Opening(_) | Mind::Shot(..) | Mind::Defence(_) | Mind::Done);
        if !busy {
            // A shield readied for a whole second that nothing came for is dropped for an attack.
            if self.rivals[k].f.spell == Spell::Depulso && self.rivals[k].f.charge >= 1.0 {
                self.rivals[k].f.stop_charging();
                self.rivals[k].f.spell = Spell::Rictusempra;
                self.rival_charges(k, events);
                self.rivals[k].mind = Mind::Patrol;
            }
            // A spell on its way: the attack is dropped and the shield readied.
            if self.spell_coming(k) {
                let o = &mut self.rivals[k].f;
                o.spell = Spell::Depulso;
                o.charging = true;
                o.charge = 0.0;
                events.push(Event::Charging(side, Spell::Depulso));
            }
            // The shield is ready enough and the spell is nearly here: up it goes.
            if self.rivals[k].f.spell == Spell::Depulso && self.rivals[k].f.charge > 0.2 * (1.0 - i) && self.spell_at_hand(k) {
                let o = &mut self.rivals[k].f;
                o.stop_charging();
                o.shield = SHIELD_TIME;
                o.vel = Vec2::ZERO;
                self.rivals[k].mind = Mind::Defence(SHIELD_TIME);
                events.push(Event::Shield(side));
            }
        }
        // Decisions take no time: a few may follow one another in a frame, a walk or a wait ends the chain.
        for _ in 0..4 {
            if self.rivals[k].mind != Mind::Patrol {
                break;
            }
            self.rivals[k].mind = self.decide(k, events);
        }
        let mut vel = Vec2::ZERO;
        match self.rivals[k].mind {
            Mind::Opening(t) => {
                if t - dt <= 0.0 {
                    self.rival_charges(k, events);
                    self.rivals[k].mind = Mind::Patrol;
                } else {
                    self.rivals[k].mind = Mind::Opening(t - dt);
                }
            }
            Mind::Stay(t) => self.rivals[k].mind = if t - dt <= 0.0 { Mind::Patrol } else { Mind::Stay(t - dt) },
            Mind::Walk(target) => {
                let o = &self.rivals[k].f;
                let to = target - o.pos;
                let step = OPPONENT_SPEED * dt;
                if to.length() <= step {
                    vel = to / dt.max(1e-4);
                    self.rivals[k].mind = Mind::Patrol;
                } else {
                    vel = to.normalize() * OPPONENT_SPEED;
                }
            }
            Mind::Shot(t, fired) => {
                let t = t + dt;
                let mut fired = fired;
                if !fired && t >= CAST_WINDUP {
                    fired = true;
                    let (spell, charge) = (self.rivals[k].f.spell, self.rivals[k].f.charge);
                    self.rivals[k].f.stop_charging();
                    let aim = self.harry.pos - self.rivals[k].f.pos;
                    self.spawn_bolt(side, spell, charge, aim, events);
                }
                if t >= CAST_TIME {
                    // The next spell is readied at once, but a dimmer rival takes a breather before it looks for
                    // its shot. (HP2's script leaves what follows a cast to its animations; this is our reading.)
                    self.rival_charges(k, events);
                    self.rivals[k].mind = Mind::Stay(REST_AFTER_CAST * (1.0 - i));
                } else {
                    self.rivals[k].mind = Mind::Shot(t, fired);
                }
            }
            Mind::Defence(t) => {
                if t - dt <= 0.0 {
                    self.rivals[k].f.spell = Spell::Rictusempra;
                    self.rival_charges(k, events);
                    self.rivals[k].mind = Mind::Patrol;
                } else {
                    self.rivals[k].mind = Mind::Defence(t - dt);
                }
            }
            Mind::Taunt(t) => {
                if t - dt <= 0.0 {
                    self.rival_charges(k, events);
                    self.rivals[k].mind = Mind::Patrol;
                } else {
                    self.rivals[k].mind = Mind::Taunt(t - dt);
                }
            }
            Mind::Patrol | Mind::Done => {}
        }
        let r = &mut self.rivals[k];
        let to = clamp_to(side, r.f.pos + vel * dt);
        // A walk the floor's edge stops is over.
        if matches!(r.mind, Mind::Walk(_)) && to.distance(r.f.pos) < vel.length() * dt * 0.5 {
            r.mind = Mind::Patrol;
        }
        r.f.vel = (to - r.f.pos) / dt.max(1e-4);
        r.f.pos = to;
    }

    /// Where across the floor rival `k` wants to stand: facing Harry when alone, to its own side of him in company.
    fn post(&self, k: usize) -> f32 {
        (self.harry.pos.y + self.rivals[k].offset).clamp(-HALF_WIDTH, HALF_WIDTH)
    }

    /// A rival's next move (HP2's `statePatrol` and the states it hands on to).
    fn decide(&mut self, k: usize, events: &mut Vec<Event>) -> Mind {
        let side = Side::Rival(k as u8);
        let i = self.rivals[k].intellect;
        let (o, h) = (self.rivals[k].f, self.harry);
        let post = self.post(k);
        if o.stun > 0.0 {
            // Stunned, it gets out of Harry's line: a sidestep to one side of him, unless it is clear already.
            let clear = 25.0 * (1.0 + i);
            if (h.pos.y - o.pos.y).abs() > clear {
                return Mind::Stay(0.05);
            }
            let y = if h.pos.y > 0.0 { h.pos.y - clear } else { h.pos.y + clear };
            return Mind::Walk(clamp_to(side, Vec2::new(o.pos.x, y)));
        }
        if (post - o.pos.y).abs() >= RADIUS {
            // Not at its post: it follows Harry across the floor.
            return Mind::Walk(clamp_to(side, Vec2::new(o.pos.x, post)));
        }
        // In place. A Harry who will be stunned for a good while yet is laughed at.
        if h.stun >= 1.0 + 4.0 * i {
            self.rivals[k].f.stop_charging();
            events.push(Event::Taunt(side));
            return Mind::Taunt(TAUNT_TIME);
        }
        if o.spell != Spell::Depulso && o.charging && o.charge > 0.25 * (2.0 - i) {
            events.push(Event::Swing(side));
            return Mind::Shot(0.0, false);
        }
        if self.rng.below(5) == 0 {
            // A step along the lane: towards Harry from the starting spot or behind it, back from in front of it.
            let step = STEP_LIMIT * (0.5 + 0.5 * self.rng.unit());
            let x = if o.pos.x >= LANE { o.pos.x - step } else { o.pos.x + step };
            return Mind::Walk(clamp_to(side, Vec2::new(x, o.pos.y)));
        }
        Mind::Stay(0.05)
    }

    /// Whom a spell in flight is touching: Harry for a rival's, any rival still standing for Harry's.
    fn struck_by(&self, b: &Bolt) -> Option<Side> {
        if b.owner.is_harry() {
            (0..self.rivals.len()).find(|&k| self.standing(k) && b.pos.distance(self.rivals[k].f.pos) < HIT_RADIUS).map(|k| Side::Rival(k as u8))
        } else {
            (b.pos.distance(self.harry.pos) < HIT_RADIUS).then_some(Side::Harry)
        }
    }

    fn step_bolts(&mut self, dt: f32, events: &mut Vec<Event>) {
        let mut n = 0;
        while n < self.bolts.len() {
            let mut b = self.bolts[n];
            b.pos += b.dir * b.speed * dt;
            b.life -= dt;
            if let Some(target) = self.struck_by(&b) {
                let t = *self.fighter(target);
                // The skill that sets how hard the hit is: the struck rival's, or (on Harry) the caster's.
                let i = match (target, b.owner) {
                    (Side::Rival(k), _) | (Side::Harry, Side::Rival(k)) => self.rivals[(k as usize).min(self.rivals.len() - 1)].intellect,
                    _ => 0.5,
                };
                if t.shield > 0.0 {
                    // Sent back at whoever cast it, stronger and faster. (A caster who has since fallen: straight back.)
                    let (charge, speed) = reflected(b.charge, b.speed);
                    let back = self.fighter(b.owner).pos - b.pos;
                    b.owner = target;
                    b.noticed = if target.is_harry() { self.notices() } else { 0 };
                    b.charge = charge;
                    b.speed = speed;
                    b.dir = back.try_normalize().unwrap_or(-b.dir);
                    b.life = SPELL_LIFE;
                    b.pos = t.pos + b.dir * (HIT_RADIUS + 1.0);
                    self.bolts[n] = b;
                    events.push(Event::Reflected { by: target, bolt: b.id });
                    n += 1;
                    continue;
                }
                let on_harry = target == Side::Harry;
                // The freezing spell only hurts every other time.
                let hurts = b.spell == Spell::Rictusempra || self.rng.below(2) == 0;
                let dmg = if hurts { damage(on_harry, b.spell, b.charge, i) } else { 0 };
                let stun = stun_after(on_harry, b.spell, i);
                let f = self.fighter_mut(target);
                f.health = (f.health - dmg).max(0);
                // A plain hit never shortens a longer stun Harry is already under.
                f.stun = if on_harry && b.spell == Spell::Rictusempra { f.stun.max(stun) } else { stun };
                f.stop_charging();
                f.vel = Vec2::ZERO;
                let down = !on_harry && f.health == 0;
                if !on_harry {
                    // Whatever it was doing is knocked out of it; `step_rival` runs it away while the stun lasts.
                    f.spell = Spell::Rictusempra;
                    f.shield = 0.0;
                }
                if let Side::Rival(k) = target {
                    self.rivals[k as usize].mind = if down { Mind::Done } else { Mind::Patrol };
                }
                events.push(Event::Hit { on: target, spell: b.spell, bolt: b.id, damage: dmg });
                if down {
                    events.push(Event::Down(target));
                }
                self.bolts.swap_remove(n);
                continue;
            }
            // Past the ends of the floor (with room to spare) or out of time.
            if b.life <= 0.0 || b.pos.x < -STEP_LIMIT - 300.0 || b.pos.x > LANE + STEP_LIMIT + 300.0 || b.pos.y.abs() > HALF_WIDTH + 300.0 {
                events.push(Event::Faded { bolt: b.id });
                self.bolts.swap_remove(n);
                continue;
            }
            self.bolts[n] = b;
            n += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;
    const OPP: Side = Side::Rival(0);

    #[test]
    fn damage_follows_the_original_formula() {
        // Harry: a quarter of the pool, never less than a full charge's worth, never more than half of everything.
        assert_eq!(damage(true, Spell::Rictusempra, 0.2, 1.0), 25);
        assert_eq!(damage(true, Spell::Rictusempra, 5.0, 1.0), 50);
        assert_eq!(damage(true, Spell::Glacius, 1.0, 0.0), 5);
        // The opponent: half the pool at no intellect, an eighth at full; scaled by the charge.
        assert_eq!(damage(false, Spell::Rictusempra, 1.0, 0.0), 50);
        assert_eq!(damage(false, Spell::Rictusempra, 1.0, 1.0), 12);
        assert_eq!(damage(false, Spell::Rictusempra, 0.5, 0.0), 25);
        assert_eq!(damage(false, Spell::Rictusempra, 0.001, 1.0), 1);
        assert_eq!(damage(false, Spell::Rictusempra, 0.0, 0.0), 0);
    }

    #[test]
    fn a_shield_sends_a_spell_back_stronger() {
        let (c, s) = reflected(1.0, 500.0);
        assert!((c - 1.4).abs() < 1e-5 && (s - 625.0).abs() < 1e-3);
        assert_eq!(reflected(5.0, 1000.0), (5.0, 1000.0));
    }

    #[test]
    fn the_cycle_key_goes_round_the_three_spells() {
        assert_eq!(Spell::Rictusempra.next().next().next(), Spell::Rictusempra);
    }

    /// Harry holds the cast key for a second and lets go: a fully charged spell flies up the lane.
    #[test]
    fn a_held_key_charges_and_a_release_casts() {
        let mut d = Duel::new(1.0, 7);
        d.rivals[0].mind = Mind::Done; // the opponent stands still
        let hold = Keys { cast: true, ..Keys::default() };
        for _ in 0..70 {
            d.step(DT, hold);
        }
        assert!(d.harry.charging && d.harry.charge == 1.0);
        let mut ev = d.step(DT, Keys::default());
        assert!(ev.contains(&Event::Swing(Side::Harry)));
        // The spell leaves at the stroke of the swing, a moment later.
        for _ in 0..12 {
            ev.extend(d.step(DT, Keys::default()));
        }
        assert!(ev.iter().any(|e| matches!(e, Event::Cast { by: Side::Harry, spell: Spell::Rictusempra, .. })));
        assert_eq!(d.bolts.len(), 1);
        assert_eq!(d.bolts[0].charge, 1.0);
        assert!(d.bolts[0].dir.x > 0.99);
    }

    /// The spell strikes a standing opponent: health lost by the formula, a second of stun.
    #[test]
    fn a_spell_that_arrives_hurts_and_stuns() {
        let mut d = Duel::new(0.0, 7);
        d.rivals[0].mind = Mind::Done;
        for _ in 0..61 {
            d.step(DT, Keys { cast: true, ..Keys::default() });
        }
        let mut hit = None;
        for _ in 0..200 {
            for e in d.step(DT, Keys::default()) {
                if let Event::Hit { on, damage, .. } = e {
                    hit = Some((on, damage));
                }
            }
            // (The stand-still mind is kept: a hit hands the opponent back to its patrol.)
            d.rivals[0].mind = Mind::Done;
        }
        assert_eq!(hit, Some((OPP, 50)));
        assert_eq!(d.rivals[0].f.health, 50);
    }

    /// Harry's shield turns the opponent's spell round, and it then strikes the opponent.
    #[test]
    fn harrys_shield_reflects() {
        let mut d = Duel::new(1.0, 3);
        d.rivals[0].mind = Mind::Done;
        d.harry.spell = Spell::Depulso;
        let mut ev = Vec::new();
        d.spawn_bolt(OPP, Spell::Rictusempra, 1.0, -Vec2::X, &mut ev);
        let mut reflected_seen = false;
        let mut hit = None;
        for n in 0..400 {
            // The shield goes up as the spell closes in.
            let near = d.bolts.iter().any(|b| b.owner == OPP && b.pos.x < 120.0);
            let keys = Keys { cast: near && n % 2 == 0, ..Keys::default() };
            for e in d.step(DT, keys) {
                match e {
                    Event::Reflected { by: Side::Harry, .. } => reflected_seen = true,
                    Event::Hit { on, .. } => hit = Some(on),
                    _ => {}
                }
            }
            d.rivals[0].mind = Mind::Done;
        }
        assert!(reflected_seen);
        assert_eq!(hit, Some(OPP));
        assert_eq!(d.harry.health, MAX_HEALTH);
    }

    /// The shield key raises the shield whatever spell is chosen, and gives up the charge in hand.
    #[test]
    fn the_shield_key_shields_at_once() {
        let mut d = Duel::new(1.0, 3);
        d.rivals[0].mind = Mind::Done;
        for _ in 0..30 {
            d.step(DT, Keys { cast: true, ..Keys::default() });
        }
        assert!(d.harry.charging);
        let ev = d.step(DT, Keys { cast: true, shield: true, ..Keys::default() });
        assert!(ev.contains(&Event::Shield(Side::Harry)));
        assert!(d.harry.shield > 0.0 && !d.harry.charging && d.harry.spell == Spell::Rictusempra);
        // Stunned, it does nothing.
        let mut d = Duel::new(1.0, 3);
        d.harry.stun = 1.0;
        d.step(DT, Keys { shield: true, ..Keys::default() });
        assert_eq!(d.harry.shield, 0.0);
    }

    #[test]
    fn a_stunned_harry_cannot_cast() {
        let mut d = Duel::new(1.0, 3);
        d.rivals[0].mind = Mind::Done;
        d.harry.stun = 2.0;
        let ev = d.step(DT, Keys { cast: true, ..Keys::default() });
        assert!(ev.contains(&Event::Fumble));
        assert!(!d.harry.charging);
    }

    /// Left alone the opponent walks into line, charges and shoots, and a Harry who only stands there loses.
    #[test]
    fn an_idle_harry_is_beaten() {
        let mut d = Duel::new(0.6, 11);
        let mut casts = 0;
        for _ in 0..60 * 120 {
            for e in d.step(DT, Keys::default()) {
                if matches!(e, Event::Cast { by: OPP, .. }) {
                    casts += 1;
                }
            }
            if d.winner.is_some() {
                break;
            }
        }
        assert!(casts >= 2, "the opponent cast {casts} spells");
        assert_eq!(d.winner, Some(OPP));
    }

    /// A Harry who sidesteps, lines up and shoots full charges beats a dim opponent; nobody ever leaves the floor.
    #[test]
    fn a_fighting_harry_beats_a_dim_opponent() {
        let mut d = Duel::new(0.0, 5);
        let mut frame = 0u32;
        while d.winner.is_none() && frame < 60 * 240 {
            frame += 1;
            let dy = d.rivals[0].f.pos.y - d.harry.pos.y;
            // Dodge whatever is flying at him, else line up; hold the key for a second, let go for a few frames.
            let danger = d.bolts.iter().any(|b| b.owner == OPP && (b.pos.y - d.harry.pos.y).abs() < 40.0);
            let strafe = if danger { if d.harry.pos.y > 0.0 { -1.0 } else { 1.0 } } else { dy.clamp(-1.0, 1.0) };
            let keys = Keys { strafe, cast: frame % 70 < 64, ..Keys::default() };
            d.step(DT, keys);
            for f in [d.harry, d.rivals[0].f] {
                assert!(f.pos.y.abs() <= HALF_WIDTH + 0.01);
            }
            assert!((d.rivals[0].f.pos.x - LANE).abs() <= STEP_LIMIT + 0.01);
        }
        assert_eq!(d.winner, Some(Side::Harry));
    }

    /// A stand-in for a player. `skill` 0..1: how often it sees a spell coming in time to step aside or shield.
    fn pilot(d: &Duel, frame: u32, skill: f32, mood: &mut (f32, u32, Rng)) -> Keys {
        let dy = d.rivals[0].f.pos.y - d.harry.pos.y;
        // The spell that will pass closest, and where it crosses Harry's line.
        let threat = d
            .bolts
            .iter()
            .filter(|b| b.owner == OPP && b.dir.x < 0.0)
            .map(|b| {
                let t = (b.pos.x - d.harry.pos.x) / (b.speed * -b.dir.x);
                (b.id, t, b.pos.y + b.dir.y * b.speed * t)
            })
            .filter(|(_, t, _)| *t > -0.05 && *t < 1.3)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let mut strafe = dy.clamp(-1.0, 1.0);
        if let Some((id, _, y)) = threat {
            // Each new spell is noticed or not, once.
            if mood.1 != id {
                mood.1 = id;
                mood.0 = if mood.2.unit() < skill { 1.0 } else { 0.0 };
            }
            if mood.0 != 0.0 {
                let off = d.harry.pos.y - y;
                // Out of its way, and no coming back until it has gone by.
                strafe = if off.abs() < 55.0 { if off >= 0.0 { 1.0 } else { -1.0 } } else { 0.0 };
                if (d.harry.pos.y + strafe * 30.0).abs() > HALF_WIDTH {
                    strafe = -strafe;
                }
            }
        }
        // Shoots when in line and charged; a poorer player lets go early.
        let want = 0.45 + 0.55 * skill;
        let cast = !(d.harry.charging && d.harry.charge >= want && dy.abs() < 14.0) && frame % 97 != 0;
        Keys { strafe, cast, ..Keys::default() }
    }

    /// Not a check: prints how duels go for players of three skills against each rung of the ladder.
    /// `cargo test -p hp3-world duel::sim::tests::balance -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn balance() {
        for r in crate::duel::ladder::RIVALS.iter() {
            let (name, intellect) = (r.name, r.intellect);
            for skill in [0.5f32, 0.8, 0.95] {
                let (mut wins, mut time, mut left) = (0, 0.0, 0);
                let n = 300;
                for seed in 0..n {
                    let mut d = Duel::new(intellect, 1000 + seed * 7919);
                    let mut mood = (0.0, 0, Rng::new(seed + 5));
                    let mut frame = 0;
                    while d.winner.is_none() && frame < 60 * 600 {
                        frame += 1;
                        let k = pilot(&d, frame, skill, &mut mood);
                        d.step(DT, k);
                    }
                    if d.winner == Some(Side::Harry) {
                        wins += 1;
                        left += d.harry.health;
                    }
                    time += d.time;
                }
                println!("{name:9} intellect {intellect:.2} skill {skill:.2}: Harry wins {:3}% in {:5.1} s on average, {:3} health left when he does", wins * 100 / n, time / n as f32, if wins > 0 { left / wins as i32 } else { 0 });
            }
        }
    }

    /// Three at once: each keeps to its own side of Harry, all of them shoot, and the duel is won only when the
    /// last of them is down.
    #[test]
    fn three_rivals_fight_at_once() {
        let mut d = Duel::against(&[0.5, 0.5, 0.5], 21);
        assert_eq!(d.rivals.len(), 3);
        assert!(d.harry.max > MAX_HEALTH && d.harry.health == d.harry.max);
        let mut cast_by = [false; 3];
        for _ in 0..60 * 60 {
            for e in d.step(DT, Keys::default()) {
                if let Event::Cast { by: Side::Rival(k), .. } = e {
                    cast_by[k as usize] = true;
                }
            }
            let ys: Vec<f32> = d.rivals.iter().map(|r| r.f.pos.y).collect();
            assert!(ys.iter().all(|y| y.abs() <= HALF_WIDTH + 0.01));
            if d.winner.is_some() {
                break;
            }
        }
        assert_eq!(cast_by, [true; 3]);
        assert!(matches!(d.winner, Some(Side::Rival(_))));
        // One down, two standing: no winner yet, and the fallen one takes no more part.
        let mut d = Duel::against(&[0.0, 0.0], 4);
        d.rivals[0].f.health = 1;
        d.rivals[0].mind = Mind::Done;
        d.rivals[1].mind = Mind::Done;
        let mut ev = Vec::new();
        d.spawn_bolt(Side::Harry, Spell::Rictusempra, 1.0, d.rivals[0].f.pos - d.harry.pos, &mut ev);
        let mut down = false;
        for _ in 0..300 {
            for e in d.step(DT, Keys::default()) {
                down |= e == Event::Down(Side::Rival(0));
            }
            d.rivals[1].mind = Mind::Done;
        }
        assert!(down && d.winner.is_none() && !d.standing(0) && d.standing(1));
        d.rivals[1].f.health = 0;
        d.step(DT, Keys::default());
        assert_eq!(d.winner, Some(Side::Harry));
    }

    /// The same seed plays the same duel.
    #[test]
    fn a_seed_fixes_the_duel() {
        let run = |seed| {
            let mut d = Duel::new(0.5, seed);
            for _ in 0..3000 {
                d.step(DT, Keys { cast: true, ..Keys::default() });
            }
            (d.harry.health, d.rivals[0].f.pos.y.to_bits(), d.bolts.len())
        };
        assert_eq!(run(42), run(42));
    }
}
