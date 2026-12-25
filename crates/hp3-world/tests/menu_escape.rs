//! Escape on the in-game menu's pages. Set `HP3_TEST_ROOT` to an HP3 game folder to run this (see `game_data.rs`); without it the
//! test passes without doing anything.

use std::path::PathBuf;

use hp3_package::PackageSet;
use hp3_script::{ClassDb, Vm};
use hp3_world::gui;

const ESCAPE: u8 = 0x1b;

fn frames(vm: &mut Vm<'_>, n: usize) {
    for _ in 0..n {
        hp3_world::tick(vm, 1.0 / 60.0);
        hp3_world::canvas::render(vm, 960, 540);
    }
}

#[test]
fn one_escape_closes_the_in_game_menu() {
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
    // Its first page and a tab.
    for name in ["HGame.HPPageMainMenu", "HGame.Tab_Stats"] {
        let before = gui::top_menu_class(vm);
        assert!(hp3_world::interactions::open_menu(vm, name));
        frames(vm, 10);
        assert_ne!(gui::top_menu_class(vm), before);
        gui::key(vm, ESCAPE, 1, 0.0);
        gui::key(vm, ESCAPE, 3, 0.0);
        frames(vm, 2);
        assert_eq!(gui::top_menu_class(vm), before, "{name} is still open");
    }
}
