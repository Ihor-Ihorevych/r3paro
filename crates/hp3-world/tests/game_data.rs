//! Behaviour that needs the game's own scripts and maps. Set `HP3_TEST_ROOT` to an HP3 game folder to run these
//! (they write save slot 90 there: use a scratch copy); without it they pass without doing anything.

use std::path::PathBuf;

use glam::Vec3;
use hp3_package::PackageSet;
use hp3_script::{ClassDb, ObjId, Value, Vm};
use hp3_world::physics::{value, vec};
use hp3_world::{fire, get, set, world};

const MAP: &str = "HP3_Ch3Glacius";
const DT: f32 = 1.0 / 60.0;

fn root() -> Option<PathBuf> {
    let root = std::env::var_os("HP3_TEST_ROOT").map(PathBuf::from);
    if root.is_none() {
        eprintln!("skipped: HP3_TEST_ROOT is not set");
    }
    root
}

/// The level loaded and played for a couple of seconds, so the player stands in it.
fn with_level(test: impl FnOnce(&mut Vm<'_>)) {
    let Some(root) = root() else { return };
    let set = PackageSet::open(&root).expect("game folder");
    let mut db = ClassDb::new(&set);
    db.load_all_classes();
    let mut vm = Vm::new(db);
    let map = set.get(MAP).expect("map");
    hp3_world::load(&mut vm, &map, hp3_core::Config::load(&root)).expect("load");
    for _ in 0..120 {
        hp3_world::tick(&mut vm, DT);
    }
    test(&mut vm);
}

fn player(vm: &mut Vm<'_>) -> (ObjId, ObjId) {
    let pc = world(vm).player.expect("a player controller");
    let pawn = get(vm, pc, "Pawn").as_obj().expect("a player pawn");
    (pc, pawn)
}

#[test]
fn the_pause_menu_opens_after_loading_a_save() {
    with_level(|vm| {
        const SLOT: i32 = 90;
        // A save from another session can number its controller differently from the one a load logs in (the level
        // had spawned more or fewer actors by then), so the saved controller does not take the new one's place by name.
        let first = player(vm).0;
        vm.db.objects.get_mut(first).name = vm.db.names.intern("HarryController1999");
        // Twice: the second save is of a loaded game.
        for round in 1..=2 {
            assert!(hp3_world::save::write(vm, SLOT), "round {round}: slot not written");
            hp3_world::save::console(vm, &format!("OPEN ?LOAD={SLOT}"));
            let url = world(vm).pending_travel.take().expect("a load was asked for");
            hp3_world::travel(vm, &url).expect("travel");
            hp3_world::save::delete(vm, SLOT);
            for _ in 0..30 {
                hp3_world::tick(vm, DT);
            }

            let (pc, _) = player(vm);
            let viewport = get(vm, pc, "Player").as_obj().expect("the player's controller has a viewport");
            assert_eq!(get(vm, viewport, "Actor").as_obj(), Some(pc), "round {round}: the viewport looks at another controller");

            vm.log.clear();
            fire(vm, pc, "ShowMenu", &mut []);
            let failed: Vec<&String> = vm.log.iter().filter(|l| l.contains("accessed none")).collect();
            assert!(failed.is_empty(), "round {round}: opening the menu failed: {failed:?}");
            let gui = get(vm, viewport, "GUIController").as_obj().expect("a menu controller");
            let page = get(vm, gui, "ActivePage").as_obj().expect("a menu page is open");
            // Closed again, as Escape would, so the game is not saved paused.
            fire(vm, gui, "CloseMenu", &mut [Value::Bool(false)]);
            assert_ne!(get(vm, gui, "ActivePage").as_obj(), Some(page), "round {round}: the menu did not close");
        }
    });
}
