//! The menus' keys on the game's own front end. Set `HP3_TEST_ROOT` to an HP3 game folder to run this (see `game_data.rs`);
//! without it the test passes without doing anything.

use std::path::PathBuf;

use hp3_package::PackageSet;
use hp3_script::{ClassDb, ObjId, Value, Vm};
use hp3_world::{get, gui, world};

const ENTER: u8 = 0x0d;
const UP: u8 = 0x26;
const DOWN: u8 = 0x28;

fn frames(vm: &mut Vm<'_>, n: usize) {
    for _ in 0..n {
        hp3_world::tick(vm, 1.0 / 60.0);
        // Drawing lays the controls out, which is what gives them their boxes.
        hp3_world::canvas::render(vm, 960, 540);
    }
}

fn press(vm: &mut Vm<'_>, key: u8) {
    gui::key(vm, key, 1, 0.0);
    frames(vm, 2);
    gui::key(vm, key, 3, 0.0);
    frames(vm, 2);
}

fn highlighted(vm: &mut Vm<'_>) -> Option<ObjId> {
    let gui = world(vm).viewport.gui.expect("a menu controller");
    get(vm, gui, "ActiveControl").as_obj()
}

#[test]
fn arrows_and_enter_work_the_front_end() {
    let Some(root) = std::env::var_os("HP3_TEST_ROOT").map(PathBuf::from) else {
        eprintln!("skipped: HP3_TEST_ROOT is not set");
        return;
    };
    let set = PackageSet::open(&root).expect("game folder");
    let mut db = ClassDb::new(&set);
    db.load_all_classes();
    let mut vm = Vm::new(db);
    let map = set.get("HP_Preamble").expect("map");
    hp3_world::load(&mut vm, &map, hp3_core::Config::load(&root)).expect("load");
    let vm = &mut vm;
    frames(vm, 300);
    let page = gui::top_menu(vm).expect("the front end is open");

    // Down through the entries: each press highlights another one, until the last keeps it.
    let mut entries = Vec::new();
    for _ in 0..12 {
        press(vm, DOWN);
        let at = highlighted(vm).expect("an entry is highlighted");
        if entries.last() == Some(&at) {
            break;
        }
        assert!(!entries.contains(&at), "went back to an earlier entry");
        entries.push(at);
    }
    assert_eq!(entries.len(), 4, "New Game, Load Game, Options, Quit Game");

    // The list the phone's gamepad mapping steps through has the same entries, on the canvas.
    let items = gui::menu_items(vm);
    assert_eq!(items.len(), 4);
    assert!(items.iter().all(|(b, slider)| !slider && b[0] >= 0.0 && b[1] >= 0.0 && b[2] <= 960.0 && b[3] <= 540.0 && b[0] < b[2] && b[1] < b[3]));

    // And back up to Options, which Enter opens.
    press(vm, UP);
    assert_eq!(highlighted(vm), Some(entries[2]));
    assert_eq!(gui::top_menu(vm), Some(page), "moving the highlight opened something");
    press(vm, ENTER);
    frames(vm, 30);
    let opened = gui::top_menu(vm).expect("a page is open");
    assert_ne!(opened, page, "Enter did not open Options");

    // A slider there moves both ways, and only it.
    let items = gui::menu_items(vm);
    let slider = items.iter().position(|(_, slider)| *slider).expect("the options have a slider");
    let b = items[slider].0;
    gui::mouse_move(vm, (b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let control = highlighted(vm).expect("the slider is highlighted");
    let value = |vm: &mut Vm<'_>| get(vm, control, "Value").as_float();
    // From one end to the other every step counts, however the slider rounds.
    for right in [false, true, false] {
        let mut steps = 0;
        loop {
            let before = value(vm);
            gui::menu_adjust(vm, slider, right);
            let now = value(vm);
            if now == before {
                break;
            }
            assert_eq!(now > before, right, "{before} -> {now}");
            steps += 1;
        }
        let end = get(vm, control, if right { "MaxValue" } else { "MinValue" }).as_float();
        assert!((value(vm) - end).abs() < 0.11, "stuck at {} after {steps} steps", value(vm));
    }

    // The New Game page's save slots can be reached: they have no click handler of their own.
    assert!(hp3_world::interactions::open_menu(vm, "HGame.HPPageNewGame"));
    frames(vm, 30);
    let page = gui::top_menu(vm).expect("the New Game page");
    let Value::Array(controls) = get(vm, page, "Controls") else { panic!("a page has controls") };
    let items = gui::menu_items(vm);
    for i in 0..6 {
        let slot = controls
            .iter()
            .filter_map(Value::as_obj)
            .find(|&c| vm.db.names.get(vm.db.objects.get(c).name).eq_ignore_ascii_case(&format!("cBtnGame{i}Mask")))
            .expect("a save slot");
        let at = hp3_world::slot(vm, slot, "Bounds").expect("a box");
        let left_top: Vec<f32> = (0..2).map(|k| vm.db.objects.values(slot).expect("values")[at + k].as_float()).collect();
        assert!(items.iter().any(|(b, _)| b[..2] == left_top[..]), "slot {i} cannot be reached");
    }
}
