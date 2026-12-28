//! `hp3-run duel-smoke <HP3 folder> [seed]`: a headless duel at the club, fought by a scripted Harry who sidesteps
//! spells, lines up and casts full charges, until someone wins or the tick cap. Not ranked: no ladder file is
//! touched and no prize is paid.
//!
//! `hp3-run duel-scan <HP3 folder> [x y z radius]`: looks for flat, open ground for the club's lane around a point of
//! the Grounds hub and prints the best places (the rival's spot and the yaw they face).

use std::path::Path;
use std::process::ExitCode;

use glam::{Vec2, Vec3};

use hp3_package::PackageSet;
use hp3_script::ClassDb;
use hp3_world::duel::sim::{self, Keys, Side};
use hp3_world::duel::{club, glue};

const TICK_CAP: u32 = 60 * 300;

fn load<'a>(root: &Path, set: &'a PackageSet) -> Result<hp3_script::Vm<'a>, Box<dyn std::error::Error>> {
    let mut db = ClassDb::new(set);
    db.load_all_classes();
    let mut vm = hp3_script::Vm::new(db);
    let pkg = set.get(club::MAP)?;
    hp3_world::load(&mut vm, &pkg, hp3_core::Config::load(root))?;
    // The level settles (the arrival cutscene's first frames, the pawn finds its floor).
    for _ in 0..180 {
        hp3_world::tick(&mut vm, 1.0 / 60.0);
    }
    // The courtyard's arrival cutscene holds Harry for its length: wait until the player has him back.
    for _ in 0..6000 {
        let held = hp3_world::world(&mut vm).player.and_then(|pc| hp3_world::get(&mut vm, pc, "Pawn").as_obj()).is_none();
        if !held {
            break;
        }
        hp3_world::tick(&mut vm, 1.0 / 60.0);
    }
    Ok(vm)
}

pub fn run(root: &Path, seed: u64) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let set = PackageSet::open(root)?;
    let mut vm = load(root, &set)?;
    let errors_before = hp3_world::world(&mut vm).errors.len();
    // `HP3_DUEL_RANKED=1`: the duel counts (the ladder file is written and a win is paid). Only for a scratch data root.
    let ranked = std::env::var_os("HP3_DUEL_RANKED").is_some();
    // `HP3_DUEL_COUNT=2|3`: against that many at once.
    let count: usize = std::env::var("HP3_DUEL_COUNT").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    if !(if count > 1 { club::begin_group(&mut vm, count) } else { club::begin(&mut vm, ranked) }) {
        println!("duel-smoke: the duel did not start");
        return Ok(ExitCode::FAILURE);
    }
    let mut ticks = 0u32;
    let mut winner = None;
    let (mut casts, mut hits, mut reflects) = ((0u32, 0u32), (0u32, 0u32), 0u32);
    let mut bolts_before: Vec<u32> = Vec::new();
    while ticks < TICK_CAP {
        let plan = hp3_world::world(&mut vm).duel.as_ref().map(|m| {
            let d = &m.sim;
            // (Against several: whoever still stands, first in the list.)
            let aim = d.rivals.iter().find(|r| r.f.health > 0).map_or(d.harry.pos.y, |r| r.f.pos.y);
            let dy = aim - d.harry.pos.y;
            let danger = d.bolts.iter().any(|b| !b.owner.is_harry() && (b.pos.y - d.harry.pos.y).abs() < 40.0);
            let strafe = if danger { if d.harry.pos.y > 0.0 { -1.0 } else { 1.0 } } else { (dy / 20.0).clamp(-1.0, 1.0) };
            // With the seed's parity the pilot shields now and then instead, so the reflection is played too.
            let shield = seed % 2 == 0 && d.bolts.iter().any(|b| !b.owner.is_harry() && b.pos.distance(d.harry.pos) < 130.0);
            if shield {
                Keys { cast: ticks % 2 == 0, pick: Some(sim::Spell::Depulso), ..Keys::default() }
            } else {
                Keys { strafe, cast: ticks % 70 < 64, pick: Some(if ticks / 700 % 2 == 0 { sim::Spell::Rictusempra } else { sim::Spell::Glacius }), ..Keys::default() }
            }
        });
        let Some(keys) = plan else { break };
        glue::feed_scripted(&mut vm, keys);
        hp3_world::tick(&mut vm, 1.0 / 60.0);
        ticks += 1;
        let Some(m) = hp3_world::world(&mut vm).duel.as_ref() else { break };
        let now: Vec<u32> = m.sim.bolts.iter().map(|b| b.id).collect();
        for b in m.sim.bolts.iter().filter(|b| !bolts_before.contains(&b.id)) {
            match b.owner {
                Side::Harry => casts.0 += 1,
                Side::Rival(_) => casts.1 += 1,
            }
        }
        // A spell that changed sides was sent back by a shield.
        reflects += m.sim.bolts.iter().filter(|b| b.charge > 1.0).filter(|b| !bolts_before.contains(&(b.id | 0x8000_0000))).count() as u32;
        bolts_before = now.iter().copied().chain(m.sim.bolts.iter().filter(|b| b.charge > 1.0).map(|b| b.id | 0x8000_0000)).collect();
        hits = (m.sim.rivals.iter().map(|r| (r.f.max - r.f.health) as u32).sum::<u32>(), (m.sim.harry.max - m.sim.harry.health) as u32);
        if winner.is_none() {
            winner = m.sim.winner;
        }
    }
    // The result lingers and the duel then ends itself: the level is handed back.
    let handed_back = hp3_world::world(&mut vm).duel.is_none();
    let w = hp3_world::world(&mut vm);
    let errors = w.errors.len() - errors_before;
    for e in w.errors.iter().skip(errors_before).take(10) {
        println!("script error: {e}");
    }
    println!(
        "duel-smoke seed {seed}: winner {winner:?}, {ticks} ticks, casts Harry {} rival {}, health taken from rival {} from Harry {}, {reflects} reflections, handed back {handed_back}, {errors} script errors",
        casts.0, casts.1, hits.0, hits.1
    );
    Ok(if winner.is_some() && handed_back && errors == 0 && casts.0 > 0 && casts.1 > 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// The floor under a point, looked for from well above it down; `None` over a hole.
fn floor(vm: &mut hp3_script::Vm<'_>, at: Vec2, from_z: f32) -> Option<f32> {
    let top = at.extend(from_z);
    hp3_world::world(vm).collision.trace(top, top - Vec3::Z * 700.0, Vec3::new(10.0, 10.0, 1.0), None).map(|h| h.location.z)
}

/// How good a lane is: `None` when it has a hole, a wall across it or something over it; else how uneven its floor
/// is (the less the better) and the floor's height at the rival's spot.
fn rate(vm: &mut hp3_script::Vm<'_>, rival: Vec2, yaw: f32, z: f32) -> Option<(f32, f32)> {
    let axis = Vec2::new(yaw.cos(), yaw.sin());
    let across = Vec2::new(-axis.y, axis.x);
    let harry = rival + axis * sim::LANE;
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    let mut zs = Vec::new();
    // The whole floor the two can step on, and a camera's length behind Harry.
    let mut x = -(sim::STEP_LIMIT + 320.0);
    while x <= sim::LANE + sim::STEP_LIMIT + 40.0 {
        let mut y = -(sim::HALF_WIDTH + 30.0);
        while y <= sim::HALF_WIDTH + 30.0 {
            let p = harry - axis * x + across * y;
            let f = floor(vm, p, z + 250.0)?;
            lo = lo.min(f);
            hi = hi.max(f);
            zs.push((p, f));
            y += 46.0;
        }
        x += 60.0;
    }
    // Nothing standing on it: a pawn-sized box swept along and across at chest height meets nothing.
    let mid = (lo + hi) * 0.5 + 50.0;
    let ext = Vec3::new(15.0, 15.0, 30.0);
    for y in [-sim::HALF_WIDTH, -sim::HALF_WIDTH * 0.5, 0.0, sim::HALF_WIDTH * 0.5, sim::HALF_WIDTH] {
        let a = (harry + axis * (sim::STEP_LIMIT + 300.0) + across * y).extend(mid);
        let b = (rival - axis * sim::STEP_LIMIT + across * y).extend(mid);
        if hp3_world::world(vm).collision.trace(a, b, ext, None).is_some() {
            return None;
        }
    }
    for x in [-sim::STEP_LIMIT, 0.0, sim::LANE * 0.5, sim::LANE, sim::LANE + sim::STEP_LIMIT] {
        let a = (harry - axis * x - across * sim::HALF_WIDTH).extend(mid);
        let b = (harry - axis * x + across * sim::HALF_WIDTH).extend(mid);
        if hp3_world::world(vm).collision.trace(a, b, ext, None).is_some() {
            return None;
        }
    }
    let at_rival = floor(vm, rival, z + 250.0)?;
    Some((hi - lo, at_rival))
}

pub fn scan(root: &Path, args: &[String]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let set = PackageSet::open(root)?;
    let mut vm = load(root, &set)?;
    let n: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let pawn = hp3_world::world(&mut vm).player.and_then(|pc| hp3_world::get(&mut vm, pc, "Pawn").as_obj());
    let here = pawn.map(|p| hp3_world::rd_vec(&mut vm, p, "Location"));
    println!("duel-scan: the player stands at {here:?}");
    let centre = if n.len() >= 3 { Vec3::new(n[0], n[1], n[2]) } else { here.unwrap_or(Vec3::new(-1223.0, -5147.0, 870.0)) };
    let radius = n.get(3).copied().unwrap_or(2500.0);
    let mut found: Vec<(f32, Vec3, i32)> = Vec::new();
    let step = 150.0;
    let mut x = centre.x - radius;
    while x <= centre.x + radius {
        let mut y = centre.y - radius;
        while y <= centre.y + radius {
            let p = Vec2::new(x, y);
            // The ground's own height here first, from high above (the lawn rolls).
            if let Some(ground) = floor(&mut vm, p, centre.z + 600.0) {
                for q in 0..8 {
                    let yaw = q as f32 * std::f32::consts::TAU / 8.0;
                    if let Some((rough, z)) = rate(&mut vm, p, yaw, ground) {
                        found.push((rough, Vec3::new(x, y, z), q * 8192));
                    }
                }
            }
            y += step;
        }
        x += step;
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!("duel-scan: {} open lanes within {radius} of ({:.0}, {:.0}, {:.0}); the flattest:", found.len(), centre.x, centre.y, centre.z);
    for (rough, at, yaw) in found.iter().take(25) {
        let d = at.truncate().distance(centre.truncate());
        println!("  floor uneven by {rough:6.1}: rival at ({:.0}, {:.0}, {:.0}) yaw {yaw}, {d:.0} from the centre", at.x, at.y, at.z);
    }
    Ok(ExitCode::SUCCESS)
}
