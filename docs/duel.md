# Wizard duel (HP2's duel, in HP3)

HP3 has no duel. This is HP2's duel (`Duellist.uc`, `harry.uc`, `baseWand.uc`, `spellDuel*.uc`) rebuilt natively in
`crates/hp3-world/src/duel/`, with HP3's own charms.

## Where
- A rival waits in `HP3_GroundsHub` by the south wall of the court (`club::WAIT`, `HP3_DUEL_WAIT=x,y,z,yaw`) and the duel is
  fought on the paving (`club::SPOT`, `HP3_DUEL_AT`). Walk up, E (phone: TALK), then Y to duel, 2 or 3 to fight that many at
  once, N to leave. The rival is stood on the floor when placed (`physics::stand_on_floor`); a pawn at rest does not look for
  its floor often enough to settle by itself.
- Commands: `duel`, `duel practice` (no ladder, no prize), `duel 2`, `duel 3`, `duel stop`, `duel ladder`, `duel near`,
  `duel walls` (distances to the walls around the court). Also in the F12 Settings list.

## Rules kept from HP2
- Camera straight up the lane from behind Harry, pitch -3500.
- Harry always faces the rival and strafes freely; no jump. Hold fire to charge for up to 1 s, let go to cast.
- Three spells, cycled with the jump key or picked with 1/2/3:
  - Rictusempra = HP2's Rictusempra (damage, 1 s stun).
  - Glacius = HP2's Mimblewimble (long stun, a fifth of the damage, and that only half the time).
  - Depulso = HP2's Expelliarmus (not charged; a short shield that sends a spell back stronger and faster).
- Damage, stun lengths, reflection growth and the rival's decisions (follow Harry across, shoot when in line and
  charged, taunt a long-stunned Harry, run aside when stunned, shield against a spell on course) follow HP2's
  formulas, all scaled by the rival's `Intellect` 0..1. See `sim.rs`.

## Ours (HP2 leaves it open, or HP3 needs it)
- After a cast the rival rests `1.6 * (1 - intellect)` s. HP2 leaves this to animation timing.
- The rival reads Harry's spell with chance `0.35 + 0.65 * intellect`; HP2's always does, which made Neville block like Draco.
- Harry's spell leaves the wand 0.14 s after the key is let go (the stroke of the swing), not on the same frame.
- HP3's students have no wand animations and no wand: the rival borrows the player's animation set (same skeleton,
  98 of 98 bones) and a copy of the player's wand on `body_rhand`.
- Animations picked by eye (`duel anim:<name>` plays one on both): `battlecast` for the swing (Harry's at 2.2x so the
  stroke meets the spell), `castaim` while charging, `wandmaintainexpelliarmus` behind the shield, `idlehunched` while
  stunned, `attackhitstand` on a hit, `collapse` for the loser. `wandcastcombat` is a floor-level lunge: not used.
- HP3's spell sparks are 2 units across (made for a camera at Harry's shoulder). The duel draws its effects larger
  (`scale_fx`: the emitter copies' `StartSizeRange`), a flying spell and the wand glow by their charge.
- Camera 376 back, 175 up, FOV 64 (HP2: 50 on a 4:3 screen), so both stand whole above the HUD.
- A shield key (Q, C or Shift; the phone's character-switch button sends C) raises the shield at once whatever
  spell is chosen. HP2 has none: there the shield spell is chosen first, which still works here.
- Sidesteps use HP3's own `Run_Left`/`Run_Right`, which turn the body toward the way it runs (`strafe_*` and
  `lumosstrafe*` look the same). In a duel `anim::hang_correction` turns the drawn player back by up to 42 degrees
  as the sidestep blends in, so the duellist keeps facing the rival (`HP3_DUEL_SQUARE=<degrees>` tries others,
  `HP3_DUEL_BONES=1` logs channels and bone headings). `anim::drive_movement` also rounds a near-zero forward share
  to zero there, else a full forward run is blended into every sidestep.
- The cast flash has its light switched off (it lit the whole court); a flying spell keeps its own.
- Sounds go out on slot 0 so a cast and a hit overlap. Checked in `logs/audio.log` (`PLAY ... by duel`).
- Output level check: `HP3_AUDIO_DEBUG=1` prints the mixer's rms each second: 0.0000 while nothing is cast, 0.03 to
  0.15 in the seconds with a cast, a hit or a shield.
- Android: `cargo check --target aarch64-linux-android -p hp3` passes (with `CC_aarch64_linux_android` set to the
  NDK's clang); no APK was built for it and it was not run on a device.
- Phone: CAST is LeftMouse, JUMP is RightMouse (bound to Jump: next spell), the stick sends the arrow keys, TALK
  sends E next to the rival. The same keys were driven on PC with `keydown`; not run on a phone.
- Ron and Hermione are parked beside the lane as spectators for the duel.
- Whoever the player is at the time (Harry, Ron, Hermione) duels; the HUD names them.

## Ladder and prizes (`ladder.rs`, `club.rs`)
Neville 0.25, Crabbe 0.4, Goyle 0.55, Draco 0.68, Draco the champion 0.75 (intellect; raised on 2026-12-28, the first
set was 0.1 to 0.7 and too easy). Tuned with
`cargo test --release -p hp3-world duel::sim::tests::balance -- --ignored --nocapture`, which plays 300 duels per
rival and player skill: above 0.8 a rival shields nearly everything it sees and a dodge-and-shoot player never wins
(at 0.75 a near-perfect one wins a third).
A first win pays beans, cauldron cakes and pumpkin pasties (20/1/0 up to 100/5/5) and moves Harry up; rematches with
the champion pay 25 beans. Saved per profile in `Save/Duel.txt` (`Duel<profile>.txt`).

## Testing
- `cargo test -p hp3-world duel`
- `HP3_GAMESTATE=GState010 hp3-run duel-smoke <root> [seed]` (add `HP3_DUEL_RANKED=1` only in a scratch root).
- Env: `HP3_DUEL_DEBUG`, `HP3_DUEL_SEED`, `HP3_DUEL_INTELLECT`, `HP3_DUEL_RUNG=<beaten>`, `HP3_DUEL_AT=x,y,z,yaw`.
- More env: `HP3_DUEL_PASSIVE` (the rival only stands), `HP3_DUEL_FX` (effect emitters to the log).
- In the app: `HP3_COMMANDS="duel practice@300;keydown LeftMouse@390;keyup LeftMouse@455"` with
  `HP3_SHOT=<file>@f1,f2,...` (several frames in one run). Also `duel near` (Harry put in front of the rival),
  `talk` (what E does there), `duel anim:<sequence>`.

## Two or three at once (`sim::Duel::against`, `club::begin_group`)
- `Side::Rival(k)`, up to `MAX_RIVALS` 3. Harry's health is 100 plus 60 for each rival beyond the first. The rivals stand
  across the floor from each other (offsets from Harry's line: two at -75 and 75, three at 0, -125, 125), each keeps to its
  own post, and Harry's spell hits whichever standing rival it reaches. A rival at 0 health falls and stays down; Harry
  wins when all are down.
- Not for the ladder. The rivals fight at 0.8 of their skill and a win pays `15 * n * n` beans (60 for two, 135 for three).
  The extra rivals are other classes of the ladder, spawned for the duel and removed after it.
- The HUD shows a bar for each rival; `HP3_DUEL_COUNT=2|3` makes `duel-smoke` fight a group.

## Engine fixes found on the way (2026-12-28)
- **Grounds hub arrival**: the level-start cutscene's last lines start the courtyard cutscene, and its own exit command
  (`Neville LeadActor Harry ...`) reached Neville after the courtyard cutscene had taken him. `LeadActor` then moved the
  cutscene's own controller out of `Scripting`: Neville stood still and Harry was never walked in. Two changes in
  `hp3-script/src/states.rs`: a cutscene started from a line of another cutscene's thread waits for its own turn (it was
  run at once), and a cutscene thread that moves to another state goes on with that state's code in the same turn, as the
  original does (the original does it for every actor; here only for `KWCutController`, the rest is untested).
- **Fades through teal**: the game's fades drive `FlashScale.X` only. `screen_flash` darkens all three channels by it when
  Y and Z are 1.
- **Feet in the floor**: a walking pawn of the original rests 1.9 to 2.4 above the floor and ours 0.45. Meshes of walking
  actors are drawn 1.7 higher, the bottom-align drop is the original's 2.5 (was 5), and Harry, Ron and Hermione (`PrePivot`
  -42 under a cylinder of 38) go no deeper than the others (`mesh_offset` in `hp3-world/src/lib.rs`).
- The front-end menu has no QUIDDITCH button (the in-game menus keep it). The phone's overlay, the options button
  included, is hidden while a gamepad is in use (`padHides` in `FlipendoActivity.java`); not checked with a real pad.
