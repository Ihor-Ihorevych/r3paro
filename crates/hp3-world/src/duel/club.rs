//! The duelling club: the rival who waits in the Grounds hub for Harry to walk up and ask for a duel, the ladder
//! file beside the save slots, and the prize a win pays.
//!
//! HP2 has a duelling room with a kiosk and a vendor; HP3's castle has neither, so the door to a duel is a person
//! (as the Quidditch captain is the door to a match): the next rival of the ladder stands on the lawn, and the app
//! shows a talk box when the player is near (`near`, `offer`) and calls `begin` on a yes.

use std::cell::Cell;
use std::path::PathBuf;

use glam::Vec3;
use hp3_script::{ObjId, Value, Vm};

use super::ladder::{Ladder, Prize, RIVALS, Rival};
use super::sim;

/// The one level the club meets in.
pub const MAP: &str = "HP3_GroundsHub";
/// Where the rival waits, and the way they face: down the lane, at the spot Harry duels from.
const SPOT: Vec3 = Vec3::new(-1323.0, -6747.0, 876.0);
const YAW: i32 = 16384;
/// The `Tag` the rival carries, so a loaded save's rival is found again.
const TAG: &str = "DuelRival";
/// How close the player has to be to talk.
pub const TALK_RANGE: f32 = 170.0;
/// Poses the waiting rival tries to stand in, best first.
const STAND_ANIMS: [&str; 6] = ["Idle", "Stand", "idle_stand", "LookAround", "Idle01", "Walk_Idle"];

thread_local! {
    static HOST: Cell<Option<ObjId>> = const { Cell::new(None) };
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

/// Where the rival waits between duels and the yaw they face: with their back to the south wall of the court, out of
/// the way of who walks through (`HP3_DUEL_WAIT=x,y,z,yaw` tries other places). The duel is fought on the court
/// itself: see `spot`.
const WAIT: Vec3 = Vec3::new(-1323.0, -7195.0, 876.0);

pub fn waiting() -> (Vec3, i32) {
    crate::envc::var("HP3_DUEL_WAIT")
        .ok()
        .and_then(|v| {
            let n: Vec<f32> = v.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            (n.len() >= 3).then(|| (Vec3::new(n[0], n[1], n[2]), n.get(3).map_or(YAW, |y| *y as i32)))
        })
        .unwrap_or((WAIT, YAW))
}

/// Where the rival duels from and the yaw they face: `SPOT` and `YAW`, or `HP3_DUEL_AT=x,y,z,yaw` (to try other places).
pub fn spot() -> (Vec3, i32) {
    crate::envc::var("HP3_DUEL_AT")
        .ok()
        .and_then(|v| {
            let n: Vec<f32> = v.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            (n.len() >= 3).then(|| (Vec3::new(n[0], n[1], n[2]), n.get(3).map_or(YAW, |y| *y as i32)))
        })
        .unwrap_or((SPOT, YAW))
}

/// Debugging: how far the level's walls are from a point, every 22.5 degrees, and the floor under each end (to pick a
/// place to stand someone).
pub fn scan_walls(vm: &mut Vm<'_>, from: Vec3) -> Vec<String> {
    let col = &crate::world(vm).collision;
    (0..16)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 16.0;
            let dir = Vec3::new(a.cos(), a.sin(), 0.0);
            let eye = from + Vec3::Z * 20.0;
            let hit = col.trace_static(eye, eye + dir * 4000.0, Vec3::ZERO);
            let reach = hit.as_ref().map_or(4000.0, |h| h.time * 4000.0);
            let end = eye + dir * (reach - 60.0).max(0.0);
            let floor = col.trace_static(end, end - Vec3::Z * 600.0, Vec3::ZERO).map(|h| h.location.z);
            format!("{:5.1} deg: wall at {reach:6.0}, normal {:?}, 60 short of it ({:.0}, {:.0}) floor {floor:?}", i as f32 * 22.5, hit.map(|h| (h.normal * 100.0).round() / 100.0), end.x, end.y)
        })
        .collect()
}

/// Debugging: puts Harry a few steps in front of the rival, facing them.
pub fn walk_up(vm: &mut Vm<'_>) {
    let Some(pawn) = crate::world(vm).player.and_then(|pc| crate::get(vm, pc, "Pawn").as_obj()) else { return };
    let (at, _) = waiting();
    let towards = (harry_spot() - at).normalize_or_zero();
    let here = at + towards * 110.0;
    crate::set(vm, pawn, "Location", Value::Struct(vec![Value::Float(here.x), Value::Float(here.y), Value::Float(here.z)].into()));
    let yaw = ((-towards.y).atan2(-towards.x) * 65536.0 / std::f32::consts::TAU) as i32;
    let facing = Value::Struct(vec![Value::Int(-1500), Value::Int(yaw), Value::Int(0)].into());
    let pc = crate::world(vm).player;
    for a in [Some(pawn), pc].into_iter().flatten() {
        crate::set(vm, a, "Rotation", facing.clone());
    }
    if let Some(cam) = pc.and_then(|pc| crate::get(vm, pc, "Camera").as_obj()) {
        for name in ["rDestRotation", "rCurrRotation"] {
            crate::set(vm, cam, name, facing.clone());
        }
    }
}

/// The spot Harry duels from: a lane's length in front of the rival.
pub fn harry_spot() -> Vec3 {
    let (at, yaw) = spot();
    let a = yaw as f32 * std::f32::consts::TAU / 65536.0;
    at + Vec3::new(a.cos(), a.sin(), 0.0) * sim::LANE
}

/// Where the ladder is saved: beside the save slots, one file per New Game profile (as the Quidditch league is).
pub fn ladder_path(vm: &mut Vm<'_>) -> PathBuf {
    let profile = crate::world(vm).viewport.gui.map_or(0, |g| crate::get(vm, g, "CurUserID").as_int());
    let file = if profile > 0 { format!("Duel{profile}.txt") } else { "Duel.txt".to_string() };
    crate::save::save_dir(vm).join(file)
}

pub fn read_ladder(vm: &mut Vm<'_>) -> Ladder {
    // `HP3_DUEL_RUNG=<n>` (debugging): the ladder as it is with `n` rivals beaten, whatever the file says.
    if let Some(beaten) = crate::envc::var("HP3_DUEL_RUNG").ok().and_then(|v| v.parse::<usize>().ok()) {
        return Ladder { beaten: beaten.min(RIVALS.len()), ..Ladder::default() };
    }
    std::fs::read_to_string(ladder_path(vm)).ok().and_then(|t| Ladder::from_text(&t)).unwrap_or_default()
}

fn write_ladder(vm: &mut Vm<'_>, l: &Ladder) -> bool {
    let path = ladder_path(vm);
    let Some(dir) = path.parent().map(PathBuf::from) else { return false };
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let part = path.with_extension("tmp");
    std::fs::write(&part, l.to_text()).and_then(|_| std::fs::rename(&part, &path)).is_ok()
}

/// What the rival says when asked: who they are, Harry's rank, what a win pays, whether the ladder is already won.
pub struct Offer {
    pub rival: Rival,
    pub rank: usize,
    pub prize: Prize,
    pub champion: bool,
}

pub fn offer(vm: &mut Vm<'_>) -> Offer {
    let l = read_ladder(vm);
    Offer { rival: l.rival(), rank: l.rank(), prize: l.prize(), champion: l.champion() }
}

/// A duel's end goes into the ladder, and a win is paid on the spot: beans, cauldron cakes and pumpkin pasties.
pub fn record(vm: &mut Vm<'_>, won: bool) -> Option<Prize> {
    let mut l = read_ladder(vm);
    let prize = l.record(won);
    let saved = write_ladder(vm, &l);
    let line = format!(
        "duel: ladder {} ({}): {} beaten of {}, {} wins, {} losses",
        if saved { "saved" } else { "could NOT be saved" },
        ladder_path(vm).display(),
        l.beaten,
        RIVALS.len(),
        l.wins,
        l.losses
    );
    note(vm, line);
    let prize = prize?;
    let pc = crate::world(vm).player?;
    let before = crate::gifts::collection_counts(vm);
    if prize.beans > 0 {
        crate::fire(vm, pc, "GiveBeans", &mut [Value::Int(prize.beans)]);
    }
    if prize.cakes > 0 {
        crate::fire(vm, pc, "GiveCakes", &mut [Value::Int(prize.cakes)]);
    }
    if prize.pasties > 0 {
        crate::gifts::give_pasties(vm, prize.pasties);
    }
    let after = crate::gifts::collection_counts(vm);
    note(vm, format!("duel: prize paid (before: {before}; after: {after})"));
    Some(prize)
}

/// Pays a bean prize that is not the ladder's (a duel against several).
pub fn pay_beans(vm: &mut Vm<'_>, beans: i32) -> Prize {
    if let Some(pc) = crate::world(vm).player {
        crate::fire(vm, pc, "GiveBeans", &mut [Value::Int(beans)]);
    }
    note(vm, format!("duel: {beans} beans paid for the win"));
    Prize { beans, cakes: 0, pasties: 0 }
}

/// Spawns a duellist of the club at a spot: tagged as the club's, and without a bystander's own manners.
fn spawn_duellist(vm: &mut Vm<'_>, rival: &Rival, at: Vec3, yaw: i32) -> Option<ObjId> {
    let Some(class) = crate::find_object(vm, rival.class) else {
        note(vm, format!("duel: class {} not found", rival.class));
        return None;
    };
    let args = [Value::Object(Some(class)), Value::Object(None), Value::Empty, v3(at), rot([0, yaw, 0])];
    let a = crate::natives::spawn(vm, None, &args).ok().and_then(|v| v.as_obj())?;
    let tag = vm.db.names.intern(TAG);
    crate::set(vm, a, "Tag", Value::Name(tag));
    // A bystander's own script would have them greet Harry and turn after him; a duellist just waits.
    crate::set(vm, a, "bUseBumpLine", Value::Bool(false));
    crate::set(vm, a, "bTurnToPlayer", Value::Bool(false));
    crate::physics::stand_on_floor(vm, a, 30.0);
    Some(a)
}

/// Spawns the rival who is next on the ladder at the club's spot.
fn spawn_host(vm: &mut Vm<'_>) -> Option<ObjId> {
    let rival = read_ladder(vm).rival();
    let (at, yaw) = waiting();
    let host = spawn_duellist(vm, &rival, at, yaw)?;
    if let Some(set) = crate::anim::set_of(vm, host)
        && let Some(found) = STAND_ANIMS.iter().find(|a| set.find(a).is_some()).copied()
    {
        let name = vm.db.names.intern(found);
        crate::anim::play(vm, host, name, 1.0, 0.2, 0, true);
    }
    let at = crate::rd_vec(vm, host, "Location");
    note(vm, format!("duel: {} waits in {MAP} at ({:.0}, {:.0}, {:.0})", rival.name, at.x, at.y, at.z));
    Some(host)
}

/// Every rival the level holds: the ones carrying the club's tag.
fn tagged(vm: &mut Vm<'_>) -> Vec<ObjId> {
    let tag = vm.db.names.intern(TAG);
    let actors = crate::world(vm).actors.clone();
    actors.into_iter().filter(|&a| !vm.db.objects.get(a).deleted && crate::get(vm, a, "Tag").as_name() == tag).collect()
}

/// Puts the rival into the loaded level when it is the club's (called once the level has begun, after a saved level
/// was put over it, and after every duel). Whoever stood there before goes: the ladder may have moved on, and a save
/// brings its own copy.
pub fn refresh(vm: &mut Vm<'_>) {
    HOST.with(|h| h.set(None));
    for a in tagged(vm) {
        crate::set(vm, a, "bNoDelete", Value::Bool(false));
        crate::destroy_actor(vm, a);
    }
    if !crate::world(vm).map.name.eq_ignore_ascii_case(MAP) {
        return;
    }
    let host = spawn_host(vm);
    HOST.with(|h| h.set(host));
}

fn host(vm: &mut Vm<'_>) -> Option<ObjId> {
    HOST.with(|h| h.get()).filter(|&a| !vm.db.objects.get(a).deleted)
}

/// Whether the player is close enough to talk to the rival. Never while a duel is being fought.
pub fn near(vm: &mut Vm<'_>) -> bool {
    if crate::world(vm).duel.is_some() {
        return false;
    }
    let Some(host) = host(vm) else { return false };
    let Some(pawn) = crate::world(vm).player.and_then(|pc| crate::get(vm, pc, "Pawn").as_obj()) else { return false };
    crate::rd_vec(vm, host, "Location").distance(crate::rd_vec(vm, pawn, "Location")) <= TALK_RANGE
}

/// Starts the duel against the rival who waits. `ranked`: the result counts for the ladder and a win is paid.
pub fn begin(vm: &mut Vm<'_>, ranked: bool) -> bool {
    if host(vm).is_none() {
        refresh(vm);
    }
    let Some(host) = host(vm) else {
        note(vm, format!("duel: nobody to duel here (the club meets in {MAP})"));
        return false;
    };
    let rival = read_ladder(vm).rival();
    // From the wall onto the court.
    let (court, yaw) = spot();
    crate::set(vm, host, "Location", v3(court));
    crate::set(vm, host, "Rotation", rot([0, yaw, 0]));
    crate::physics::stand_on_floor(vm, host, 30.0);
    super::glue::start(vm, rival, host, harry_spot(), ranked)
}

/// How much of its own skill a rival fights with when it has company (three at full skill leave no way through).
const GROUP_SKILL: f32 = 0.8;
/// Beans for beating two or three at once: this much for each of them, times how many they were.
const GROUP_BEANS: i32 = 15;

/// Starts a duel against `count` rivals at once (2 or 3): the one who waits and others of the club beside them.
/// It is not for the ladder; a win pays beans.
pub fn begin_group(vm: &mut Vm<'_>, count: usize) -> bool {
    let count = count.clamp(1, sim::MAX_RIVALS);
    if count < 2 {
        return begin(vm, false);
    }
    if host(vm).is_none() {
        refresh(vm);
    }
    let Some(host) = host(vm) else {
        note(vm, format!("duel: nobody to duel here (the club meets in {MAP})"));
        return false;
    };
    let first = read_ladder(vm).rival();
    let (court, yaw) = spot();
    crate::set(vm, host, "Location", v3(court));
    crate::set(vm, host, "Rotation", rot([0, yaw, 0]));
    crate::physics::stand_on_floor(vm, host, 30.0);
    // Company: the club's other members, the nearest in skill first, nobody twice.
    let mut others: Vec<Rival> = Vec::new();
    let mut by_skill: Vec<&Rival> = RIVALS.iter().collect();
    by_skill.sort_by(|a, b| (a.intellect - first.intellect).abs().total_cmp(&(b.intellect - first.intellect).abs()));
    for r in by_skill {
        if r.class != first.class && others.iter().all(|o| o.class != r.class) && others.len() + 1 < count {
            others.push(*r);
        }
    }
    let short = |r: &Rival| r.name.split(',').next().unwrap_or(r.name).to_string();
    let mut against = vec![(host, first.intellect * GROUP_SKILL, short(&first))];
    let mut extras = Vec::new();
    for r in &others {
        if let Some(a) = spawn_duellist(vm, r, court, yaw) {
            against.push((a, r.intellect * GROUP_SKILL, short(r)));
            extras.push(a);
        }
    }
    let n = against.len() as i32;
    let started = super::glue::start_group(vm, first, &against, &extras, harry_spot(), false);
    if started && let Some(m) = crate::world(vm).duel.as_mut() {
        m.bonus = GROUP_BEANS * n * n;
    }
    started
}

/// The ladder as lines for the log (`duel ladder`).
pub fn report(vm: &mut Vm<'_>) -> Vec<String> {
    let l = read_ladder(vm);
    let mut out = vec![format!("ladder: {} (rank {}, {} wins, {} losses)", ladder_path(vm).display(), l.rank(), l.wins, l.losses)];
    for (i, r) in RIVALS.iter().enumerate() {
        let state = if i < l.beaten { "beaten" } else if i == l.rung() { "next" } else { "" };
        out.push(format!("  {}: {:<20} intellect {:.2}  {} beans  {state}", i + 1, r.name, r.intellect, r.prize.beans));
    }
    out
}
