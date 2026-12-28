//! What a duel puts on screen over the game's own HUD: the two health bars, the three spells with the chosen one lit
//! and its charge, a line of help, and the result. Drawn through the canvas, like the game's HUD items.

use hp3_script::{ObjId, Vm};

use super::sim::{self, Side, Spell};
use crate::canvas;

const GOLD: [u8; 4] = [255, 205, 70, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const DIM: [u8; 4] = [0, 0, 0, 150];

fn bar(vm: &mut Vm<'_>, white: Option<ObjId>, r: [f32; 4], color: [u8; 4]) {
    canvas::tile(vm, white, r, [0.0, 0.0, -1.0, -1.0], color, canvas::STY_ALPHA);
}

fn centered(vm: &mut Vm<'_>, font: ObjId, line: &str, cx: f32, y: f32, color: [u8; 4]) {
    let tw = canvas::measure(vm, font, line).0;
    canvas::text(vm, font, line, cx - tw * 0.5, y, cx + tw + 400.0, color);
}

/// The colour each spell is shown in, after its own sparks: Rictusempra's pink, Glacius's ice blue, Depulso's amber.
fn tint(s: Spell) -> [u8; 4] {
    match s {
        Spell::Rictusempra => [240, 80, 190, 255],
        Spell::Glacius => [110, 200, 255, 255],
        Spell::Depulso => [255, 140, 60, 255],
    }
}

/// One health bar: a frame, what is left (flashing white while the duellist is stunned), and the name over it.
#[allow(clippy::too_many_arguments)]
fn health(vm: &mut Vm<'_>, white: Option<ObjId>, font: Option<ObjId>, r: [f32; 4], s: f32, share: f32, stunned: bool, name: &str, right: bool, frames: u64) {
    let [x, y, w, h] = r;
    bar(vm, white, [x - 3.0 * s, y - 3.0 * s, w + 6.0 * s, h + 6.0 * s], DIM);
    let share = share.clamp(0.0, 1.0);
    let fill = if stunned && frames / 6 % 2 == 0 { WHITE } else if share > 0.3 { [70, 200, 90, 255] } else { [230, 60, 50, 255] };
    // The rival's bar empties towards the edge of the screen, as Harry's does.
    let fx = if right { x + w * (1.0 - share) } else { x };
    bar(vm, white, [fx, y, w * share, h], fill);
    if let Some(f) = font {
        if right {
            let tw = canvas::measure(vm, f, name).0;
            canvas::text(vm, f, name, x + w - tw, y - 24.0 * s, x + w + 400.0, WHITE);
        } else {
            canvas::text(vm, f, name, x, y - 24.0 * s, x + w + 400.0, WHITE);
        }
    }
}

/// Draws the duel's HUD in screen pixels. Called from `canvas::render`; a no-op while no duel is being fought.
pub fn draw(vm: &mut Vm<'_>, width: u32, height: u32) {
    let Some(m) = crate::world(vm).duel.as_ref() else { return };
    let (font, white, frames) = (m.font, m.white, m.frames);
    let (big, icons, rank, time) = (m.big.or(m.font), m.icons, m.rank, m.sim.time);
    let harry = m.sim.harry;
    let rivals: Vec<(sim::Fighter, String)> = m.sim.rivals.iter().zip(m.names.iter()).map(|(r, n)| (r.f, n.to_ascii_uppercase())).collect();
    let name = rivals.iter().map(|r| r.1.as_str()).collect::<Vec<_>>().join(" & ");
    let several = rivals.len() > 1;
    let hero = m.hero.clone();
    let winner = m.sim.winner;
    let paid = m.paid;
    let ranked = m.ranked;
    // (`HP3_DUEL_TOUCH`: the phone's wording on a computer, to look at it.)
    let touch = cfg!(target_os = "android") || crate::envc::var_os("HP3_DUEL_TOUCH").is_some();
    let (w, h) = (width as f32, height as f32);
    // Laid out against a 720-high screen and scaled, so the HUD keeps its share of any window.
    let s = (h / 720.0).clamp(0.5, 4.0);

    // Health: Harry's on the left, the rival's on the right, both along the top.
    let (bw, bh) = (w * 0.3, 18.0 * s);
    let top = 52.0 * s;
    health(vm, white, font, [w * 0.06, top, bw, bh], s, harry.health as f32 / harry.max.max(1) as f32, harry.stun > 0.0, &hero, false, frames);
    // (Several rivals: a bar each, one under the other.)
    for (k, (r, n)) in rivals.iter().enumerate() {
        let y = top + k as f32 * (bh + 30.0 * s);
        health(vm, white, font, [w * 0.94 - bw, y, bw, bh], s, r.health as f32 / r.max.max(1) as f32, r.stun > 0.0, n, true, frames);
    }

    // The three spells along the bottom, each with the game's own icon; the chosen one is lit and carries the charge.
    let (cw, ch, gap) = (214.0 * s, 44.0 * s, 12.0 * s);
    let total = cw * 3.0 + gap * 2.0;
    let x0 = (w - total) * 0.5;
    let y0 = h - 104.0 * s;
    for (i, spell) in Spell::ALL.iter().enumerate() {
        if winner.is_some() {
            break;
        }
        let x = x0 + i as f32 * (cw + gap);
        let chosen = harry.spell == *spell;
        let c = tint(*spell);
        bar(vm, white, [x - 2.0 * s, y0 - 2.0 * s, cw + 4.0 * s, ch + 4.0 * s], if chosen { GOLD } else { DIM });
        bar(vm, white, [x, y0, cw, ch], if chosen { [c[0] / 2, c[1] / 2, c[2] / 2, 235] } else { [20, 20, 28, 200] });
        if chosen {
            // The charge fills the box; a standing shield fills it whole and drains.
            let fill = if *spell == Spell::Depulso { (harry.shield / sim::SHIELD_TIME).clamp(0.0, 1.0) } else { harry.charge };
            bar(vm, white, [x, y0, cw * fill, ch], c);
        }
        let pad = 4.0 * s;
        let side = ch - pad * 2.0;
        let icon = icons[i];
        if icon.is_some() {
            canvas::tile(vm, icon, [x + pad, y0 + pad, side, side], [0.0, 0.0, -1.0, -1.0], if chosen { WHITE } else { [150, 150, 150, 255] }, canvas::STY_ALPHA);
        }
        if let Some(f) = font {
            let label = if touch { spell.name().to_ascii_uppercase() } else { format!("{} {}", i + 1, spell.name().to_ascii_uppercase()) };
            let left = if icon.is_some() { side + pad } else { 0.0 };
            centered(vm, f, &label, x + left + (cw - left) * 0.5, y0 + ch * 0.28, if chosen { WHITE } else { [170, 170, 170, 255] });
        }
    }
    let Some(f) = font else { return };
    if harry.stun > 0.0 && winner.is_none() {
        let line = format!("STUNNED! {:.1}", harry.stun);
        centered(vm, f, &line, w * 0.5, y0 - 30.0 * s, [255, 120, 100, 255]);
    }
    if winner.is_none() && frames < 60 * 14 {
        let help = if touch {
            "STICK: STEP   HOLD CAST: CHARGE, LET GO: CAST   JUMP: NEXT SPELL   SWITCH BUTTON: SHIELD"
        } else {
            "MOVE: STEP   HOLD FIRE: CHARGE, LET GO: CAST   JUMP OR 1-3: SPELL   Q: SHIELD (SENDS A SPELL BACK)"
        };
        centered(vm, f, help, w * 0.5, h - 46.0 * s, [215, 215, 215, 255]);
    }
    // The opening: who it is against, while the two take their marks.
    if winner.is_none() && time < 1.6 {
        bar(vm, white, [0.0, h * 0.43 - 18.0 * s, w, 96.0 * s], DIM);
        if let Some(b) = big {
            centered(vm, b, &format!("{hero}  VS  {name}"), w * 0.5, h * 0.43 - 6.0 * s, GOLD);
        }
        let line = if ranked {
            format!("YOUR RANK: {rank}   WANDS AT THE READY!")
        } else if several {
            format!("{} AGAINST ONE   WANDS AT THE READY!", if rivals.len() == 2 { "TWO" } else { "THREE" })
        } else {
            "A PRACTICE DUEL   WANDS AT THE READY!".to_string()
        };
        centered(vm, f, &line, w * 0.5, h * 0.43 + 44.0 * s, WHITE);
    }
    if let Some(side) = winner {
        let won = side == Side::Harry;
        bar(vm, white, [0.0, h * 0.42 - 18.0 * s, w, 104.0 * s], DIM);
        let line = if won { format!("YOU BEAT {name}!") } else if several { "THEY WON THE DUEL".to_string() } else { format!("{name} WON THE DUEL") };
        centered(vm, big.unwrap_or(f), &line, w * 0.5, h * 0.42 - 6.0 * s, if won { GOLD } else { WHITE });
        let second = match (won, paid, ranked) {
            (true, Some(p), _) => {
                let mut parts = vec![format!("{} BEANS", p.beans)];
                if p.cakes > 0 {
                    parts.push(format!("{} CAULDRON CAKE{}", p.cakes, if p.cakes == 1 { "" } else { "S" }));
                }
                if p.pasties > 0 {
                    parts.push(format!("{} PUMPKIN PAST{}", p.pasties, if p.pasties == 1 { "Y" } else { "IES" }));
                }
                format!("YOUR PRIZE: {}", parts.join(", "))
            }
            (true, None, _) => "A PRACTICE DUEL: NO PRIZE".to_string(),
            (false, _, _) => "TALK TO THEM AGAIN FOR ANOTHER TRY".to_string(),
        };
        centered(vm, f, &second, w * 0.5, h * 0.42 + 48.0 * s, WHITE);
    }
}
