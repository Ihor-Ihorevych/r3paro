//! Where a duel (`sim`) meets the level that is loaded: Harry's own pawn and the rival's are put where the duel has
//! them every frame, the spells in flight are shown with the game's own spell effects, the hits are heard, the view
//! is the duel's camera and the player's keys are the duel's keys.
//!
//! HP3's scripts know nothing of duelling. The duel therefore takes over what it needs for as long as it lasts and
//! hands it back at the end: the pawns' places (written after the level's own physics each frame), the camera
//! (`view`), the input (`feed_keys`, called by `input::apply`, which then gives the scripts none of it).

use glam::{Vec2, Vec3};
use hp3_script::fx::FxHashMap as HashMap;
use hp3_script::{ObjId, Value, Vm};

use super::ladder::{Prize, Rival};
use super::sim::{self, Duel, Event, Keys, Side, Spell};

/// The camera stands this far behind Harry and this far above his middle, looking up the lane and a little down
/// (HP2's duel camera: straight up the lane, pitched -3500). HP2's field of view of 50 was for a 4:3 screen; 64 shows
/// the same height of picture on a wide one, so both duellists fit from head to foot.
const CAM_BACK: f32 = 376.0;
const CAM_UP: f32 = 175.0;
const CAM_PITCH: i32 = -3500;
const CAM_FOV: f32 = 64.0;
/// Where the heroes who are not duelling stand to watch: beside the lane, this far along it and off its middle.
const WATCH_ALONG: [f32; 2] = [sim::LANE * 0.38, sim::LANE * 0.62];
const WATCH_ASIDE: f32 = sim::HALF_WIDTH + 70.0;
/// How high above a pawn's middle its wand hand is, where a spell starts and a shield glows.
const WAND_HEIGHT: f32 = 12.0;
/// The bone the wand is held on, and how far past the hand its tip is.
const WAND_BONE: &str = "body_rhand";
const WAND_REACH: f32 = 20.0;
/// The game's spell effects are made for a camera at Harry's shoulder: sparks 2 units across. From the duel's camera
/// they are drawn this many times larger: a spell in flight by its charge (none to full), the glow at a charging
/// wand likewise, a shield and a hit's burst at one size.
const BOLT_SCALE: (f32, f32) = (2.2, 5.0);
const GLOW_SCALE: (f32, f32) = (1.2, 4.0);
const SHIELD_SCALE: f32 = 7.0;
const BURST_SCALE: f32 = 3.0;
/// How long the result stays on screen before the duel hands the level back.
const LINGER: f32 = 4.5;
/// How long a hit's burst of particles is left to play.
const BURST_TIME: f32 = 1.6;

/// The game's spell class each duelling spell borrows its looks and sounds from.
fn spell_class(spell: Spell) -> &'static [&'static str] {
    match spell {
        Spell::Rictusempra => &["HGame.RictusempraSpell_Combat", "HGame.RictusempraSpell"],
        Spell::Glacius => &["HGame.GlaciusSpell"],
        Spell::Depulso => &["HGame.DepulsoSpell"],
    }
}

/// The looks and sounds of one spell, read from the game's own class.
#[derive(Clone, Default)]
struct SpellShow {
    fly: Option<ObjId>,
    hit: Option<ObjId>,
    charge: Option<ObjId>,
    cast_sound: Option<ObjId>,
    hit_sounds: Vec<ObjId>,
    icon: Option<ObjId>,
}

/// A duel being fought in the loaded level.
pub struct DuelMatch {
    pub sim: Duel,
    pub rival: Rival,
    /// Whether the result counts for the ladder (a duel started by hand for a look does not).
    pub ranked: bool,
    /// Harry's starting spot in the level and the lane's direction on the ground (a unit vector).
    origin: Vec3,
    axis: Vec2,
    pub(crate) harry: Option<ObjId>,
    /// The rivals' pawns, in the simulation's order, and the name of each for the HUD.
    opponents: Vec<Option<ObjId>>,
    pub names: Vec<String>,
    /// What each rival's physics was before the duel held it in place.
    opponent_physics: Vec<u8>,
    /// Rivals brought in for this duel only (a duel against several): they leave with it.
    extras: Vec<ObjId>,
    /// The effect actor of every spell in flight.
    bolts: HashMap<u32, ObjId>,
    /// The glow at each wand while a spell charges, and the shield while it stands (Harry, then each rival: every
    /// list of this kind is in `Side::index` order).
    glow: Vec<Option<(ObjId, Spell)>>,
    shield: Vec<Option<ObjId>>,
    /// The wands lent to the rivals for the duel (HP3's students carry none).
    lent_wands: Vec<ObjId>,
    /// Where each wand's tip was found last.
    tips: Vec<Vec3>,
    /// The sizes each effect's emitters were made with, to scale them from (`scale_fx`).
    fx_sizes: HashMap<ObjId, Vec<(ObjId, Value, Value)>>,
    /// Seconds each duellist's one-shot animation (a cast, a flinch) still runs; the stance comes back after it.
    acting: Vec<f32>,
    /// Bursts left to play, with the seconds each has left.
    bursts: Vec<(ObjId, f32)>,
    show: [SpellShow; 3],
    /// This frame's keys, from `input::apply`.
    keys: Option<Keys>,
    /// Keys a scripted pilot holds instead (the headless smoke run): they win over the player's.
    scripted: Option<Keys>,
    cam: (Vec3, [i32; 3]),
    pub font: Option<ObjId>,
    /// A larger font for the banners, and the game's own icon of each spell.
    pub big: Option<ObjId>,
    pub icons: [Option<ObjId>; 3],
    /// Harry's rank on the ladder as the duel began, for the opening banner.
    pub rank: usize,
    /// Who the player duels as (Harry, or whichever of the three is being played), for the HUD.
    pub hero: String,
    pub white: Option<ObjId>,
    /// Seconds since the duel ended, once it has.
    pub over_for: Option<f32>,
    /// What the win paid, for the banner.
    pub paid: Option<Prize>,
    /// Beans a win pays in a duel that is not for the ladder (a duel against several).
    pub bonus: i32,
    /// The last floor height found under each duellist.
    floor: Vec<f32>,
    /// The heroes watching from beside the lane, and the height each stands at.
    watchers: Vec<ObjId>,
    watch_floor: [f32; 2],
    pub frames: u64,
}

fn v3(v: Vec3) -> Value {
    Value::Struct(vec![Value::Float(v.x), Value::Float(v.y), Value::Float(v.z)].into())
}

fn rot(r: [i32; 3]) -> Value {
    Value::Struct(vec![Value::Int(r[0]), Value::Int(r[1]), Value::Int(r[2])].into())
}

fn note(vm: &mut Vm<'_>, line: String) {
    println!("{line}");
    vm.log.push(line);
}

fn debug() -> bool {
    crate::envc::var_os("HP3_DUEL_DEBUG").is_some()
}

fn alive(vm: &Vm<'_>, a: Option<ObjId>) -> Option<ObjId> {
    a.filter(|&a| !vm.db.objects.get(a).deleted)
}

fn spell_index(s: Spell) -> usize {
    match s {
        Spell::Rictusempra => 0,
        Spell::Glacius => 1,
        Spell::Depulso => 2,
    }
}

fn side_index(s: Side) -> usize {
    s.index()
}

/// The yaw (65536ths of a turn) of a direction on the ground.
fn yaw_of(d: Vec2) -> i32 {
    (d.y.atan2(d.x) * 65536.0 / std::f32::consts::TAU).round() as i32
}

impl DuelMatch {
    /// The lane's sideways direction: to Harry's right as he faces up the lane.
    fn across(&self) -> Vec2 {
        Vec2::new(-self.axis.y, self.axis.x)
    }

    /// A point of the lane in the level, at the height `z`.
    fn to_world(&self, p: Vec2, z: f32) -> Vec3 {
        let flat = self.origin.truncate() + self.axis * p.x + self.across() * p.y;
        flat.extend(z)
    }

    fn dir_to_world(&self, d: Vec2) -> Vec3 {
        (self.axis * d.x + self.across() * d.y).extend(0.0)
    }

    fn actor(&self, side: Side) -> Option<ObjId> {
        match side {
            Side::Harry => self.harry,
            Side::Rival(k) => self.opponents.get(k as usize).copied().flatten(),
        }
    }

    /// Where a duellist's wand would be with no skeleton to ask: in front of them at hand height.
    fn wand_guess(&self, side: Side) -> Vec3 {
        let f = self.sim.fighter(side);
        let ahead = if side.is_harry() { Vec2::X } else { -Vec2::X };
        self.to_world(f.pos + ahead * 18.0, self.floor[side_index(side)] + WAND_HEIGHT)
    }

    /// Where the tip of a duellist's wand is, in the level.
    fn wand(&self, side: Side) -> Vec3 {
        self.tips[side_index(side)]
    }
}

/// The default value a class gives one of its properties.
fn class_default(vm: &mut Vm<'_>, class: ObjId, prop: &str) -> Option<Value> {
    let c = vm.class_of(class)?;
    let n = vm.db.names.find(prop)?;
    let slot = vm.db.get(c).prop(n)?.slot;
    vm.db.get(c).defaults.get(slot).cloned()
}

/// Reads one spell's effect classes and sounds from the game's class.
fn read_show(vm: &mut Vm<'_>, spell: Spell) -> SpellShow {
    let Some(class) = spell_class(spell).iter().find_map(|p| crate::find_object(vm, p)) else {
        note(vm, format!("duel: no spell class of {:?}, {} has no effects", spell_class(spell), spell.name()));
        return SpellShow::default();
    };
    let obj = |vm: &mut Vm<'_>, name: &str| class_default(vm, class, name).and_then(|v| v.as_obj());
    let hit_sounds = match class_default(vm, class, "fxHitSounds") {
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_obj).collect(),
        _ => Vec::new(),
    };
    let show = SpellShow {
        fly: obj(vm, "fxFlyParticleEffectClass"),
        hit: obj(vm, "fxHitParticleEffectClass"),
        charge: obj(vm, "fxChargeParticleEffectClass"),
        cast_sound: obj(vm, "CastSound"),
        hit_sounds,
        icon: obj(vm, "SpellIcon"),
    };
    if debug() {
        let name = |vm: &mut Vm<'_>, o: Option<ObjId>| o.map(|o| hp3_script::natives::object_path(vm, o)).unwrap_or_else(|| "none".into());
        let line = format!(
            "duel: {} looks: fly {}, hit {}, charge {}, cast sound {}, {} hit sounds",
            spell.name(),
            name(vm, show.fly),
            name(vm, show.hit),
            name(vm, show.charge),
            name(vm, show.cast_sound),
            show.hit_sounds.len()
        );
        note(vm, line);
    }
    show
}

fn scaled(v: &Value, k: f32) -> Value {
    match v {
        Value::Float(f) => Value::Float(f * k),
        Value::Struct(fields) => Value::Struct(fields.iter().map(|f| scaled(f, k)).collect::<Vec<_>>().into()),
        other => other.clone(),
    }
}

/// Draws an effect `k` times the size the game made it: its sparks, and the room they are born in.
fn scale_fx(vm: &mut Vm<'_>, m: &mut DuelMatch, a: ObjId, k: f32) {
    if vm.db.objects.get(a).deleted {
        return;
    }
    if !m.fx_sizes.contains_key(&a) {
        // Its emitters are its own from here on (the class's are shared by every spell cast in the game).
        crate::particles::own_emitters(vm, a);
        let Value::Array(list) = crate::get(vm, a, "Emitters") else { return };
        let base = list.iter().filter_map(Value::as_obj).map(|e| (e, crate::get(vm, e, "StartSizeRange"), crate::get(vm, e, "SphereRadiusRange"))).collect();
        m.fx_sizes.insert(a, base);
    }
    for (e, size, sphere) in m.fx_sizes[&a].clone() {
        crate::set(vm, e, "StartSizeRange", scaled(&size, k));
        crate::set(vm, e, "SphereRadiusRange", scaled(&sphere, k.sqrt()));
    }
}

/// Finds the tip of each wand from the hand that holds it.
fn find_tips(vm: &mut Vm<'_>, m: &mut DuelMatch) {
    for side in m.sim.sides() {
        let guess = m.wand_guess(side);
        let ahead = m.dir_to_world(if side.is_harry() { Vec2::X } else { -Vec2::X });
        let hand = alive(vm, m.actor(side)).and_then(|a| crate::anim::bone_matrix(vm, a, WAND_BONE)).map(|b| b.w_axis.truncate());
        m.tips[side_index(side)] = match hand {
            // The hand that has strayed absurdly far (a pose not yet computed) is not believed.
            Some(h) if h.distance(guess) < 120.0 => h + (ahead + Vec3::Z * 0.6).normalize() * WAND_REACH,
            _ => guess,
        };
    }
}

/// Puts a wand in the rival's hand: a copy of the one Harry holds, on the same bone.
fn lend_wand(vm: &mut Vm<'_>, harry: ObjId, opponent: ObjId) -> Option<ObjId> {
    let held: Vec<(ObjId, ObjId)> = crate::world(vm).anim.attachments.iter().map(|(k, v)| (*k, v.0)).collect();
    let theirs = held.iter().any(|&(thing, on)| on == opponent && crate::get(vm, thing, "Mesh").as_obj().is_some());
    if theirs {
        return None;
    }
    let wand = held.iter().find(|&&(thing, on)| on == harry && crate::get(vm, thing, "Mesh").as_obj().is_some()).map(|w| w.0)?;
    let class = vm.db.objects.get(wand).class.map(|c| vm.db.get(c).object)?;
    let at = crate::rd_vec(vm, opponent, "Location");
    let args = [Value::Object(Some(class)), Value::Object(None), Value::Empty, v3(at), rot([0, 0, 0])];
    let a = crate::natives::spawn(vm, None, &args).ok()?.as_obj()?;
    for prop in ["Mesh", "DrawType", "DrawScale", "RelativeLocation", "RelativeRotation", "Skins"] {
        let v = crate::get(vm, wand, prop);
        crate::set(vm, a, prop, v);
    }
    crate::set(vm, a, "Physics", Value::Byte(crate::physics::PHYS_NONE));
    crate::set(vm, a, "bHidden", Value::Bool(false));
    crate::set(vm, a, "Base", Value::Object(Some(opponent)));
    let bone = vm.db.names.intern(WAND_BONE);
    crate::set(vm, a, "AttachmentBone", Value::Name(bone));
    crate::world(vm).ever_base.insert(opponent);
    crate::world(vm).anim.attachments.insert(a, (opponent, WAND_BONE.to_string()));
    Some(a)
}

/// Spawns an effect actor of `class` at `at`.
fn spawn_fx(vm: &mut Vm<'_>, class: Option<ObjId>, at: Vec3, yaw: i32) -> Option<ObjId> {
    let class = class?;
    let args = [Value::Object(Some(class)), Value::Object(None), Value::Empty, v3(at), rot([0, yaw, 0])];
    let a = crate::natives::spawn(vm, None, &args).ok()?.as_obj()?;
    // The duel moves it; nothing else may (an effect class can come with a physics of its own).
    crate::set(vm, a, "Physics", Value::Byte(crate::physics::PHYS_NONE));
    crate::set(vm, a, "LifeSpan", Value::Float(0.0));
    Some(a)
}

fn remove(vm: &mut Vm<'_>, a: ObjId) {
    if !vm.db.objects.get(a).deleted {
        crate::set(vm, a, "bNoDelete", Value::Bool(false));
        crate::destroy_actor(vm, a);
    }
}

/// Queues one sound at `at` for the mixer (the duel has no script to call `PlaySound`).
fn play(vm: &mut Vm<'_>, s: Option<ObjId>, at: Vec3, volume: f32) {
    let Some(key) = s.and_then(|s| vm.db.objects.get(s).key.as_ref().map(|(p, i)| (p.to_string(), *i))) else { return };
    crate::world(vm).audio.events.push(crate::audio::Event::Play {
        sound: key,
        emitter: None,
        location: at,
        // No slot: a cast and a hit a moment apart are both heard out.
        slot: 0,
        volume,
        pitch: 1.0,
        radius: 3000.0,
        no_override: false,
        attenuate: false,
        no_3d: true,
        who: "duel".into(),
    });
}

/// Plays the first of `names` the actor's animation set has, once, over its movement. Returns how long it lasts.
fn act(vm: &mut Vm<'_>, actor: Option<ObjId>, names: &[&'static str]) -> Option<f32> {
    act_at(vm, actor, names, 1.0)
}

/// As `act`, at `rate` times the animation's own speed.
fn act_at(vm: &mut Vm<'_>, actor: Option<ObjId>, names: &[&'static str], rate: f32) -> Option<f32> {
    let actor = alive(vm, actor)?;
    let set = crate::anim::set_of(vm, actor)?;
    let (found, si) = names.iter().find_map(|n| set.find(n).map(|si| (*n, si)))?;
    let name = vm.db.names.intern(found);
    crate::anim::play(vm, actor, name, rate, 0.08, 0, false);
    let seq = &set.sequences[si];
    Some(seq.frames.max(1) as f32 / seq.rate.max(1.0) / rate.max(0.1))
}

/// Keeps the first of `names` the actor has looping (a stance); nothing new is started while it already loops.
fn hold(vm: &mut Vm<'_>, actor: Option<ObjId>, names: &[&'static str]) {
    let Some(actor) = alive(vm, actor) else { return };
    let Some(set) = crate::anim::set_of(vm, actor) else { return };
    let Some(found) = names.iter().find(|n| set.find(n).is_some()).copied() else { return };
    let name = vm.db.names.intern(found);
    crate::anim::play(vm, actor, name, 1.0, 0.2, 0, true);
}

/// Lends `actor` the animation set `donor` plays from. HP3's students can walk and talk but only the three heroes
/// can swing a wand; they are all built on one skeleton, so a rival duels with Harry's wand work. Returns how many
/// of the actor's bones the borrowed set drives, of how many it has.
fn lend_animations(vm: &mut Vm<'_>, actor: ObjId, donor: ObjId) -> Option<(usize, usize)> {
    let set = crate::anim::set_of(vm, donor)?;
    let mesh = crate::get(vm, actor, "Mesh").as_obj()?;
    let skel = crate::anim::skeleton_of(vm, mesh)?;
    let map = set.bone_map(&skel.skeleton);
    let driven = map.iter().filter(|b| b.is_some()).count();
    // A set that fits less than most of the skeleton would leave the rival half in its rest pose: it keeps its own.
    if driven * 4 < map.len() * 3 {
        return Some((driven, map.len()));
    }
    crate::world(vm).anim.actors.entry(actor).or_default().set = Some(set);
    Some((driven, map.len()))
}

/// The animations tried for each thing a duellist does, best first (Harry's set; a rival borrows it, and one that
/// could not falls back on a student's own few).
const CAST_ANIMS: [&str; 5] = ["battlecast", "cast1", "wandcastcombat", "wandflick", "followme"];
const HURT_ANIMS: [&str; 5] = ["attackhitstand", "attackhithard", "spellhitexpelliarmus", "nipped", "conversationdunno"];
const TAUNT_ANIMS: [&str; 4] = ["fidgetwandswish", "wandflick", "conversationtalk01", "joy1"];
const WIN_ANIMS: [&str; 4] = ["fidgetwandswish", "wandflick", "conversationagree", "joy1"];
const LOSE_ANIMS: [&str; 4] = ["collapse", "attackhithardfall", "attackhithard", "sad"];
/// The stances: wand raised while a spell charges, held out behind the shield, hunched while stunned, the fighting
/// stance otherwise.
const CHARGE_STANCE: [&str; 3] = ["castaim", "battleidle", "idle"];
const SHIELD_STANCE: [&str; 4] = ["wandmaintainexpelliarmus", "castaim", "battleidle", "idle"];
const STUN_STANCE: [&str; 3] = ["idlehunched", "disgustedidle", "idle"];
const READY_STANCE: [&str; 2] = ["battleidle", "idle"];
/// Harry's swing is played this much faster than the animation's own speed, so its stroke falls where his spell
/// leaves the wand (`sim::HARRY_CAST_WINDUP`); the rival's is played as it is (`sim::CAST_WINDUP`).
const HARRY_SWING_RATE: f32 = 2.2;

/// The floor under a point of the lane, looked for from `from_z` down; `None` where there is none within reach.
fn floor_at(vm: &mut Vm<'_>, at: Vec2, from_z: f32, ignore: Option<ObjId>) -> Option<f32> {
    let top = at.extend(from_z + 60.0);
    let hit = crate::world(vm).collision.trace(top, top - Vec3::Z * 400.0, Vec3::new(10.0, 10.0, 1.0), ignore)?;
    Some(hit.location.z)
}

/// Starts a duel against `rival`: `opponent` is the rival's pawn, already standing at the far end of the lane, and
/// the lane runs from `harry_spot` to it. A duel already running is stopped first.
pub fn start(vm: &mut Vm<'_>, rival: Rival, opponent: ObjId, harry_spot: Vec3, ranked: bool) -> bool {
    start_group(vm, rival, &[(opponent, rival.intellect, rival.name.to_string())], &[], harry_spot, ranked)
}

/// As `start`, against one to three rivals at once: each one's pawn, skill and name, the first standing at the far
/// end of the lane. `extras` are the pawns that were brought in for this duel and leave with it.
pub fn start_group(vm: &mut Vm<'_>, rival: Rival, against: &[(ObjId, f32, String)], extras: &[ObjId], harry_spot: Vec3, ranked: bool) -> bool {
    let Some(&(opponent, ..)) = against.first() else { return false };
    let against = &against[..against.len().min(sim::MAX_RIVALS)];
    stop(vm);
    let Some(harry) = crate::world(vm).player.and_then(|pc| crate::get(vm, pc, "Pawn").as_obj()) else {
        note(vm, "duel: no player pawn, no duel".into());
        return false;
    };
    let there = crate::rd_vec(vm, opponent, "Location");
    let lane = (there - harry_spot).truncate();
    let Some(axis) = lane.try_normalize() else { return false };
    // Harry's spot is as far down the lane as the duel wants, whatever the two points' distance was.
    let origin = (there.truncate() - axis * sim::LANE).extend(harry_spot.z);
    let seed = crate::envc::var("HP3_DUEL_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or_else(|| {
        // Each duel differs: the frame counter is as good a seed as any.
        crate::world(vm).frame ^ 0x9e37_79b9_7f4a_7c15
    });
    let passive = crate::envc::var_os("HP3_DUEL_PASSIVE").is_some();
    let forced: Option<f32> = crate::envc::var("HP3_DUEL_INTELLECT").ok().and_then(|v| v.parse().ok());
    let intellects: Vec<f32> = against.iter().map(|a| forced.unwrap_or(a.1)).collect();
    let intellect = intellects[0];
    let pawns: Vec<ObjId> = against.iter().map(|a| a.0).collect();
    let mut opponent_physics = Vec::new();
    for &a in &pawns {
        opponent_physics.push(crate::get(vm, a, "Physics").as_byte());
        // A rival stands where the duel puts it; the level's physics leaves it alone.
        crate::set(vm, a, "Physics", Value::Byte(crate::physics::PHYS_NONE));
    }
    let n = 1 + pawns.len();
    let half = crate::get(vm, harry, "CollisionHeight").as_float().max(20.0);
    let show = [read_show(vm, Spell::Rictusempra), read_show(vm, Spell::Glacius), read_show(vm, Spell::Depulso)];
    let rank = super::club::read_ladder(vm).rank();
    let mut m = DuelMatch {
        sim: Duel::against(&intellects, seed),
        rival,
        ranked,
        origin,
        axis,
        harry: Some(harry),
        opponents: pawns.iter().map(|&a| Some(a)).collect(),
        names: against.iter().map(|a| a.2.clone()).collect(),
        opponent_physics,
        extras: extras.to_vec(),
        bolts: HashMap::default(),
        glow: vec![None; n],
        shield: vec![None; n],
        lent_wands: Vec::new(),
        tips: vec![Vec3::ZERO; n],
        fx_sizes: HashMap::default(),
        acting: vec![0.0; n],
        bursts: Vec::new(),
        icons: [show[0].icon, show[1].icon, show[2].icon],
        show,
        big: crate::fonts::create(vm, "Arial", 34),
        rank,
        hero: {
            let class = vm.db.objects.get(harry).class.map(|c| vm.db.names.get(vm.db.get(c).name).to_ascii_uppercase()).unwrap_or_default();
            if ["RON", "HERMIONE"].contains(&class.as_str()) { class } else { "HARRY".to_string() }
        },
        keys: None,
        scripted: None,
        cam: (Vec3::ZERO, [0; 3]),
        font: crate::fonts::create(vm, "Arial", 18),
        white: crate::find_object_of(vm, "Engine.WhiteSquareTexture", Some("Texture")),
        over_for: None,
        paid: None,
        bonus: 0,
        floor: std::iter::once(harry_spot.z).chain(pawns.iter().map(|_| there.z)).collect(),
        watchers: find_watchers(vm, harry, &pawns),
        watch_floor: [harry_spot.z; 2],
        frames: 0,
    };
    for (k, &a) in pawns.iter().enumerate() {
        match lend_animations(vm, a, harry) {
            Some((driven, of)) => note(vm, format!("duel: {} duels with Harry's wand work: {driven} of {of} bones fit", m.names[k])),
            None => note(vm, format!("duel: {} has no skeleton to lend Harry's wand work to", m.names[k])),
        }
        if let Some(w) = lend_wand(vm, harry, a) {
            m.lent_wands.push(w);
        }
    }
    if debug() {
        let held: Vec<(ObjId, ObjId, String)> = crate::world(vm).anim.attachments.iter().map(|(k, v)| (*k, v.0, v.1.clone())).collect();
        for (thing, on, bone) in held {
            if on == harry || pawns.contains(&on) {
                let line = format!("duel: {} holds {} on bone {bone} (mesh {:?}, static mesh {:?}, drawtype {}, scale {})", hp3_script::natives::object_path(vm, on), hp3_script::natives::object_path(vm, thing),
                    crate::get(vm, thing, "Mesh").as_obj().map(|o| hp3_script::natives::object_path(vm, o)), crate::get(vm, thing, "StaticMesh").as_obj().map(|o| hp3_script::natives::object_path(vm, o)), crate::get(vm, thing, "DrawType").as_byte(), crate::get(vm, thing, "DrawScale").as_float());
                note(vm, line);
                let c = vm.db.objects.get(thing).class.map(|c| vm.db.names.get(vm.db.get(c).name).to_string());
                let rel = (crate::get(vm, thing, "RelativeLocation"), crate::get(vm, thing, "RelativeRotation"));
                note(vm, format!("duel:   class {c:?} relative {rel:?}"));
            }
        }
    }
    if debug() {
        let names: Vec<String> = (0..4).map(|i| { let n = crate::anim::get_indexed(vm, harry, "MovementAnims", i).as_name(); vm.db.names.get(n).to_string() }).collect();
        note(vm, format!("duel: the player's movement animations are {names:?}"));
    }
    if debug() && let Some(set) = crate::anim::set_of(vm, harry) {
        let mut line = String::from("duel: animation lengths:");
        for n in ["wandcastcombat", "battlecast", "battlecastxx", "battlecastaimxx", "cast", "cast1", "cast2", "castaim", "wandflick", "wandcastexpelliarmus", "wandmaintainexpelliarmus", "spellhitexpelliarmus", "attackhitstand", "attackhithard", "attackhithardfall", "attackhitfall", "collapse", "collapsed", "collapsestand", "battleidle", "fidgetwandswish", "stumble", "faint", "getup", "joy", "wandcastflipendo", "wandcastflipendofast", "wandcastincendio", "wandcastlumos", "stand_rdy", "fidgetwarmup", "sheepish", "trapleapback", "iknewicould"] {
            if let Some(i) = set.find(n) {
                let q = &set.sequences[i];
                line += &format!(" {n} {}f@{:.0}={:.2}s", q.frames, q.rate, q.frames as f32 / q.rate.max(1.0));
            }
        }
        note(vm, line);
    }
    // Both on their marks, on the floor that is there.
    for side in m.sim.sides() {
        let p = m.sim.fighter(side).pos;
        let flat = m.to_world(p, 0.0).truncate();
        let guess = if side == Side::Harry { harry_spot.z } else { there.z };
        let z = floor_at(vm, flat, guess, m.actor(side)).map_or(guess, |f| f + half);
        m.floor[side_index(side)] = z;
    }
    for i in 0..m.watchers.len().min(2) {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let flat = m.to_world(Vec2::new(WATCH_ALONG[i], side * WATCH_ASIDE), 0.0).truncate();
        m.watch_floor[i] = floor_at(vm, flat, harry_spot.z, None).map_or(harry_spot.z, |f| f + half);
    }
    m.cam = camera(&m, None, 1.0);
    place(vm, &m);
    place_watchers(vm, &m);
    crate::anim::update_attachments(vm);
    find_tips(vm, &mut m);
    let line = format!(
        "duel: against {} (intellect {:.2}{}), lane from ({:.0}, {:.0}, {:.0}) heading {}",
        m.names.join(" and "),
        intellect,
        if ranked { "" } else { ", not ranked" },
        origin.x,
        origin.y,
        origin.z,
        yaw_of(axis)
    );
    note(vm, line);
    if passive {
        // Debugging: a rival that only stands there.
        for r in &mut m.sim.rivals {
            r.mind = sim::Mind::Opening(1.0e6);
        }
    }
    crate::world(vm).duel = Some(m);
    true
}

/// The duel's camera: behind Harry, looking up the lane and a little down. `from` is last frame's place, which this
/// one eases away from by `blend` (1 jumps).
fn camera(m: &DuelMatch, from: Option<Vec3>, blend: f32) -> (Vec3, [i32; 3]) {
    // It follows Harry across the floor only part of the way, so the rival stays in the picture.
    let h = m.sim.harry.pos;
    let want = m.to_world(Vec2::new(h.x * 0.5 - CAM_BACK, h.y * 0.75), m.floor[0] + CAM_UP);
    let at = match from {
        Some(f) => f + (want - f) * blend.clamp(0.0, 1.0),
        None => want,
    };
    (at, [CAM_PITCH, yaw_of(m.axis), 0])
}

/// The heroes who came along and are not duelling (Ron and Hermione follow Harry everywhere, and would stand in the
/// lane and in front of the camera).
fn find_watchers(vm: &mut Vm<'_>, harry: ObjId, opponents: &[ObjId]) -> Vec<ObjId> {
    let classes: Vec<_> = ["harry", "Ron", "Hermione"].iter().filter_map(|c| vm.db.find(c)).collect();
    let actors = crate::world(vm).actors.clone();
    let mut out = Vec::new();
    for a in actors {
        if a == harry || opponents.contains(&a) || vm.db.objects.get(a).deleted {
            continue;
        }
        let Some(class) = vm.db.objects.get(a).class else { continue };
        if classes.iter().any(|&c| vm.is_child_of(class, c)) && !crate::get(vm, a, "bHidden").as_bool() {
            out.push(a);
        }
    }
    out.truncate(WATCH_ALONG.len());
    out
}

/// Keeps the watchers beside the lane, turned to it and standing still, whatever their own following wants.
fn place_watchers(vm: &mut Vm<'_>, m: &DuelMatch) {
    for (i, &a) in m.watchers.iter().enumerate() {
        if vm.db.objects.get(a).deleted {
            continue;
        }
        // One on each side of the lane.
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let at = Vec2::new(WATCH_ALONG[i % WATCH_ALONG.len()], side * WATCH_ASIDE);
        let z = m.watch_floor[i.min(1)];
        crate::set(vm, a, "Location", v3(m.to_world(at, z)));
        let facing = m.across() * -side;
        crate::set(vm, a, "Rotation", rot([0, yaw_of(facing), 0]));
        crate::set(vm, a, "DesiredRotation", rot([0, yaw_of(facing), 0]));
        crate::set(vm, a, "Velocity", v3(Vec3::ZERO));
        crate::set(vm, a, "Acceleration", v3(Vec3::ZERO));
    }
}

/// Writes both duellists onto their pawns: where they stand, which way they face and how they are moving (the
/// engine blends a pawn's walk and sidestep animations from its velocity against its facing).
fn place(vm: &mut Vm<'_>, m: &DuelMatch) {
    for side in m.sim.sides() {
        let Some(a) = alive(vm, m.actor(side)) else { continue };
        let f = *m.sim.fighter(side);
        let facing = if side.is_harry() { m.axis } else { -m.axis };
        let vel = m.dir_to_world(f.vel);
        crate::set(vm, a, "Location", v3(m.to_world(f.pos, m.floor[side_index(side)])));
        crate::set(vm, a, "Rotation", rot([0, yaw_of(facing), 0]));
        crate::set(vm, a, "DesiredRotation", rot([0, yaw_of(facing), 0]));
        crate::set(vm, a, "Velocity", v3(vel));
        crate::set(vm, a, "Acceleration", v3(vel.normalize_or_zero() * 2048.0));
    }
}

/// Ends the duel and hands the level back: the effects go, the rival gets its physics back. A no-op with no duel.
pub fn stop(vm: &mut Vm<'_>) {
    if end(vm) {
        // Whoever stands at the club now is the one to fight next.
        super::club::refresh(vm);
    }
}

/// Ends the duel because the level itself is being left: as `stop`, but nobody new is put at the club.
pub fn abandon(vm: &mut Vm<'_>) {
    end(vm);
}

/// Takes the duel out of the level; false when there was none.
fn end(vm: &mut Vm<'_>) -> bool {
    let Some(m) = crate::world(vm).duel.take() else { return false };
    for (_, a) in m.bolts.iter() {
        remove(vm, *a);
    }
    for &w in &m.lent_wands {
        crate::world(vm).anim.attachments.remove(&w);
        remove(vm, w);
    }
    for a in m.glow.iter().flatten().map(|g| g.0).chain(m.shield.iter().flatten().copied()).chain(m.bursts.iter().map(|b| b.0)) {
        remove(vm, a);
    }
    for a in std::iter::once(m.harry).chain(m.opponents.iter().copied()).flatten() {
        if alive(vm, Some(a)).is_some() {
            // Out of the duelling stance (or up off the floor), back to how they stand in the level.
            hold(vm, Some(a), &["idle"]);
            crate::set(vm, a, "Velocity", v3(Vec3::ZERO));
            crate::set(vm, a, "Acceleration", v3(Vec3::ZERO));
        }
    }
    for (k, o) in m.opponents.iter().enumerate() {
        if let Some(o) = alive(vm, *o) {
            crate::set(vm, o, "Physics", Value::Byte(m.opponent_physics[k]));
        }
    }
    for &a in &m.extras {
        remove(vm, a);
    }
    let theirs: Vec<String> = m.sim.rivals.iter().enumerate().map(|(k, r)| format!("{} {} health", m.names[k], r.f.health)).collect();
    let line = format!("duel: against {} over after {:.1} s: Harry {} health, {}, winner {:?}", m.names.join(" and "), m.sim.time, m.sim.harry.health, theirs.join(", "), m.sim.winner);
    note(vm, line);
    true
}

/// This frame's keys, from `input::apply`.
pub fn feed_keys(vm: &mut Vm<'_>, keys: Keys) {
    if let Some(m) = crate::world(vm).duel.as_mut() {
        // A tap that came and went between two duel frames is not lost.
        let mut k = keys;
        if let Some(old) = m.keys {
            k.cycle |= old.cycle;
            k.shield |= old.shield;
            k.pick = k.pick.or(old.pick);
        }
        m.keys = Some(k);
    }
}

/// Fights this frame with `keys` whatever the player's own are (a scripted pilot, for the headless smoke run).
/// Nothing in the game calls it.
pub fn feed_scripted(vm: &mut Vm<'_>, keys: Keys) {
    if let Some(m) = crate::world(vm).duel.as_mut() {
        m.scripted = Some(keys);
    }
}

/// Debugging: both duellists play the animation `name` once, so it can be looked at in the duel's own camera.
pub fn preview(vm: &mut Vm<'_>, name: &str) {
    let Some(all) = crate::world(vm).duel.as_ref().map(|m| std::iter::once(m.harry).chain(m.opponents.iter().copied()).flatten().collect::<Vec<_>>()) else { return };
    let n = vm.db.names.intern(&name.to_ascii_lowercase());
    for a in all {
        crate::anim::play(vm, a, n, 1.0, 0.1, 0, false);
    }
    if let Some(m) = crate::world(vm).duel.as_mut() {
        m.acting.iter_mut().for_each(|t| *t = 30.0);
    }
}

/// The view a duel shows, for `crate::player_view`. `None` when no duel is being fought.
pub fn view(vm: &mut Vm<'_>) -> Option<(Vec3, [i32; 3], f32)> {
    let m = crate::world(vm).duel.as_ref()?;
    Some((m.cam.0, m.cam.1, CAM_FOV))
}

/// One frame of the duel. A no-op while none is being fought.
pub fn tick(vm: &mut Vm<'_>, dt: f32) {
    let Some(mut m) = crate::world(vm).duel.take() else { return };
    let done = tick_duel(vm, &mut m, dt);
    crate::world(vm).duel = Some(m);
    if done {
        stop(vm);
    }
}

/// The frame itself; true once the duel is over and its result has been on screen long enough.
fn tick_duel(vm: &mut Vm<'_>, m: &mut DuelMatch, dt: f32) -> bool {
    m.frames += 1;
    // A duellist that is gone (the level's script removed it, the player was switched) ends the duel.
    if alive(vm, m.harry).is_none() || m.opponents.clone().into_iter().any(|o| alive(vm, o).is_none()) {
        note(vm, "duel: a duellist left the level, the duel is called off".into());
        return true;
    }
    let dt = dt.clamp(1.0 / 240.0, 0.1);
    let played = m.keys.take().unwrap_or_default();
    let keys = m.scripted.take().unwrap_or(played);
    let events = m.sim.step(dt, keys);
    // The floor under each, so a duel on uneven ground keeps both on it.
    let half = m.harry.map_or(38.0, |h| crate::get(vm, h, "CollisionHeight").as_float().max(20.0));
    for side in m.sim.sides() {
        let i = side_index(side);
        let flat = m.to_world(m.sim.fighter(side).pos, 0.0).truncate();
        if let Some(z) = floor_at(vm, flat, m.floor[i], m.actor(side)) {
            m.floor[i] = z + half;
        }
    }
    place(vm, m);
    place_watchers(vm, m);
    find_tips(vm, m);
    for e in &events {
        show(vm, m, *e);
    }
    // The spells in flight ride their effects.
    let flying: Vec<(u32, Vec3)> = m
        .sim
        .bolts
        .iter()
        .map(|b| {
            // It flies at wand height, sloping between the two floors on uneven ground.
            let t = (b.pos.x / sim::LANE).clamp(0.0, 1.0);
            (b.id, m.to_world(b.pos, m.floor[0] + (m.floor[1] - m.floor[0]) * t + WAND_HEIGHT))
        })
        .collect();
    for (id, at) in flying {
        if let Some(a) = m.bolts.get(&id).copied().filter(|&a| !vm.db.objects.get(a).deleted) {
            crate::set(vm, a, "Location", v3(at));
        }
    }
    // A spell a shield sent back is stronger than it came, and looks it.
    let sizes: Vec<(ObjId, f32)> = m.sim.bolts.iter().filter_map(|b| Some((*m.bolts.get(&b.id)?, bolt_scale(b.charge)))).collect();
    for (a, k) in sizes {
        scale_fx(vm, m, a, k);
    }
    // The glow at a charging wand, the shield while it stands.
    for side in m.sim.sides() {
        let i = side_index(side);
        let f = *m.sim.fighter(side);
        let at = m.wand(side);
        let want = f.charging.then_some(f.spell);
        if m.glow[i].map(|g| g.1) != want {
            if let Some((old, _)) = m.glow[i].take() {
                remove(vm, old);
            }
            if let Some(s) = want {
                let class = m.show[spell_index(s)].charge.or(m.show[spell_index(s)].fly);
                m.glow[i] = spawn_fx(vm, class, at, 0).map(|a| (a, s));
            }
        }
        if let Some((a, _)) = m.glow[i] {
            crate::set(vm, a, "Location", v3(at));
            scale_fx(vm, m, a, GLOW_SCALE.0 + (GLOW_SCALE.1 - GLOW_SCALE.0) * f.charge.clamp(0.0, 1.0));
        }
        if f.shield > 0.0 && m.shield[i].is_none() {
            let look = &m.show[spell_index(Spell::Depulso)];
            let class = look.fly.or(look.charge);
            m.shield[i] = spawn_fx(vm, class, at, 0);
            if let Some(a) = m.shield[i] {
                scale_fx(vm, m, a, SHIELD_SCALE);
            }
        } else if f.shield == 0.0
            && let Some(a) = m.shield[i].take()
        {
            remove(vm, a);
        }
        if let Some(a) = m.shield[i] {
            // The shield stands in front of the duellist, between the two raised hands.
            let ahead = if side.is_harry() { Vec2::X } else { -Vec2::X };
            let front = m.to_world(f.pos + ahead * 26.0, m.floor[i] + WAND_HEIGHT + 6.0);
            crate::set(vm, a, "Location", v3(front));
        }
    }
    // The stance each stands in when no cast or flinch is playing. Once the duel is over the last animation (the
    // winner's flourish, the loser's fall) is left as it ended.
    for side in m.sim.sides() {
        let i = side_index(side);
        m.acting[i] = (m.acting[i] - dt).max(0.0);
        // (A rival who is down stays as the fall left them.)
        let out = matches!(side, Side::Rival(k) if !m.sim.standing(k as usize));
        if m.acting[i] == 0.0 && m.over_for.is_none() && !out {
            let f = m.sim.fighter(side);
            let stance: &[&'static str] = if f.shield > 0.0 {
                &SHIELD_STANCE
            } else if f.stun > 0.0 {
                &STUN_STANCE
            } else if f.charging {
                &CHARGE_STANCE
            } else {
                &READY_STANCE
            };
            hold(vm, m.actor(side), stance);
        }
    }
    if crate::envc::var_os("HP3_DUEL_BONES").is_some() && m.frames % 10 == 0 {
        if let Some(h) = m.harry {
            let twist = crate::anim::root_twist(vm, h);
            let heads = crate::anim::bone_headings(vm, h);
            let set = crate::anim::set_of(vm, h);
            let chans: Vec<String> = crate::world(vm).anim.actors.get(&h).map(|x| x.channels.iter().enumerate().filter(|(_, c)| c.alpha > 0.01 || c.target_alpha > 0.01).map(|(i, c)| format!("{i}:{}@{:.2}", c.sequence.and_then(|q| set.as_ref().and_then(|t| t.sequences.get(q))).map_or("-".to_string(), |q| q.name.clone()), c.alpha)).collect()).unwrap_or_default();
            println!("duel bones {:.2} y {:.0} chans {chans:?} root {twist:?}{heads}", m.sim.time, m.sim.harry.pos.y);
        }
    }
    if crate::envc::var_os("HP3_DUEL_FX").is_some() && m.frames % 10 == 0 {
        let list: Vec<(&str, ObjId)> = m.bolts.values().map(|&a| ("bolt", a)).chain(m.glow.iter().flatten().map(|g| ("glow", g.0))).chain(m.shield.iter().flatten().map(|&a| ("shield", a))).chain(m.bursts.iter().map(|b| ("burst", b.0))).collect();
        for (what, a) in list {
            let line = crate::particles::debug_emitter(vm, a);
            let light = (crate::get(vm, a, "LightType").as_byte(), crate::get(vm, a, "LightBrightness").as_float(), crate::get(vm, a, "LightRadius").as_float());
            println!("duel fx {:.2} {what} {} light {light:?} {line}", m.sim.time, hp3_script::natives::object_path(vm, a));
        }
    }
    m.bursts.retain_mut(|(a, left)| {
        *left -= dt;
        if *left <= 0.0 {
            remove(vm, *a);
        }
        *left > 0.0
    });
    m.fx_sizes.retain(|a, _| !vm.db.objects.get(*a).deleted);
    m.cam = camera(m, Some(m.cam.0), dt * 5.0);
    if let Some(t) = m.over_for.as_mut() {
        *t += dt;
        return *t >= LINGER;
    }
    if crate::envc::var_os("HP3_DUEL_TRACE").is_some() && m.frames % 30 == 0 {
        let s = &m.sim;
        print!("duel: t {:.1} harry ({:.0},{:.0}) hp {} stun {:.1}", s.time, s.harry.pos.x, s.harry.pos.y, s.harry.health, s.harry.stun);
        for (k, r) in s.rivals.iter().enumerate() {
            print!(" | {} ({:.0},{:.0}) hp {} stun {:.1} {:?} {} {:.2}", m.names[k], r.f.pos.x, r.f.pos.y, r.f.health, r.f.stun, r.mind, r.f.spell.name(), r.f.charge);
        }
        println!(" | {} bolts", s.bolts.len());
    }
    false
}

/// How large a spell in flight is drawn for its charge (a reflected one carries more than a full charge).
fn bolt_scale(charge: f32) -> f32 {
    BOLT_SCALE.0 + (BOLT_SCALE.1 - BOLT_SCALE.0) * charge.clamp(0.0, 2.0)
}

/// What one of the duel's events looks and sounds like.
fn show(vm: &mut Vm<'_>, m: &mut DuelMatch, e: Event) {
    if debug() {
        note(vm, format!("duel: {:.2} {e:?}", m.sim.time));
    }
    match e {
        Event::Cast { by, spell, bolt } => {
            let look = m.show[spell_index(spell)].clone();
            let at = m.wand(by);
            if let Some(a) = spawn_fx(vm, look.fly, at, yaw_of(if by.is_harry() { m.axis } else { -m.axis })) {
                m.bolts.insert(bolt, a);
                let charge = m.sim.bolts.iter().find(|b| b.id == bolt).map_or(1.0, |b| b.charge);
                scale_fx(vm, m, a, bolt_scale(charge));
            }
            // A flash at the wand as it leaves.
            if let Some(a) = spawn_fx(vm, look.hit, at, 0) {
                // (Its sparks only: the burst's own light would flash the whole court at every cast.)
                crate::set(vm, a, "LightType", Value::Byte(0));
                scale_fx(vm, m, a, 1.2);
                m.bursts.push((a, 0.5));
            }
            play(vm, look.cast_sound, at, 1.0);
        }
        Event::Swing(side) => {
            let rate = if side == Side::Harry { HARRY_SWING_RATE } else { 1.0 };
            m.acting[side_index(side)] = act_at(vm, m.actor(side), &CAST_ANIMS, rate).unwrap_or(0.0);
        }
        Event::Shield(side) => {
            // The stance behind the shield is held for as long as it stands (see `tick_duel`).
            let look = m.show[spell_index(Spell::Depulso)].clone();
            play(vm, look.cast_sound, m.wand(side), 1.0);
            m.acting[side_index(side)] = 0.0;
        }
        Event::Reflected { by, bolt } => {
            // The shield's own burst where the spell met it, and the spell flies on with its effect.
            let look = m.show[spell_index(Spell::Depulso)].clone();
            let at = m.wand(by);
            if let Some(a) = spawn_fx(vm, look.hit, at, 0) {
                scale_fx(vm, m, a, BURST_SCALE);
                m.bursts.push((a, BURST_TIME));
            }
            let n = look.hit_sounds.len();
            let s = (n > 0).then(|| look.hit_sounds[(bolt as usize) % n]);
            play(vm, s.or(look.cast_sound), at, 1.0);
        }
        Event::Hit { on, spell, bolt, damage } => {
            if let Some(a) = m.bolts.remove(&bolt) {
                remove(vm, a);
            }
            let look = m.show[spell_index(spell)].clone();
            let f = m.sim.fighter(on).pos;
            let at = m.to_world(f, m.floor[side_index(on)] + WAND_HEIGHT);
            if let Some(a) = spawn_fx(vm, look.hit, at, 0) {
                scale_fx(vm, m, a, BURST_SCALE);
                m.bursts.push((a, BURST_TIME));
            }
            let n = look.hit_sounds.len();
            play(vm, (n > 0).then(|| look.hit_sounds[(bolt as usize) % n]), at, 1.0);
            m.acting[side_index(on)] = act(vm, m.actor(on), &HURT_ANIMS).unwrap_or(0.0).min(1.0);
            if on == Side::Harry && damage > 0 {
                crate::haptics::push(crate::haptics::KIND_DAMAGE, 0.6);
            }
        }
        Event::Faded { bolt } => {
            if let Some(a) = m.bolts.remove(&bolt) {
                remove(vm, a);
            }
        }
        Event::Taunt(side) => {
            m.acting[side_index(side)] = act(vm, m.actor(side), &TAUNT_ANIMS).unwrap_or(0.0).min(sim::TAUNT_TIME);
        }
        Event::Down(side) => {
            // Out of the duel: the fall is left as it ends (see the stances in `tick_duel`).
            act(vm, m.actor(side), &LOSE_ANIMS);
        }
        Event::Over { winner } => {
            let ids: Vec<ObjId> = m.bolts.drain().map(|(_, a)| a).collect();
            for a in ids {
                remove(vm, a);
            }
            m.over_for = Some(0.0);
            let won = winner == Side::Harry;
            // The winners flourish; Harry falls if he lost (a beaten rival fell when it went down).
            for side in m.sim.sides() {
                match side {
                    Side::Harry if won => drop(act(vm, m.actor(side), &WIN_ANIMS)),
                    Side::Harry => drop(act(vm, m.actor(side), &LOSE_ANIMS)),
                    Side::Rival(k) if !won && m.sim.standing(k as usize) => drop(act(vm, m.actor(side), &WIN_ANIMS)),
                    Side::Rival(_) => {}
                }
            }
            m.paid = if m.ranked {
                super::club::record(vm, won)
            } else if won && m.bonus > 0 {
                Some(super::club::pay_beans(vm, m.bonus))
            } else {
                None
            };
            let line = format!("duel: {} the duel against {}{}", if won { "Harry won" } else { "Harry lost" }, m.names.join(" and "), match m.paid {
                Some(p) => format!(", paid {} beans, {} cauldron cakes, {} pumpkin pasties", p.beans, p.cakes, p.pasties),
                None => String::new(),
            });
            note(vm, line);
        }
        Event::Charging(..) | Event::Selected(_) | Event::Fumble => {}
    }
}
