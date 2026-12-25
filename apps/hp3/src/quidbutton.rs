//! A "QUIDDITCH" button over the game's front-end menu: the way into a match for a player who has no keyboard (the F12 cheat list
//! is the desktop's door, and the phone has none). A tap or click on it sends the `quidditch` command, which asks the league whom
//! Gryffindor plays next and loads the match; the match's own menu takes the player back out.

use hp3_render::overlay::Quad;

use crate::levelmenu::{pixel, text};

const LABEL: &str = "QUIDDITCH";

/// Where the button starts, as a share of the width, when nothing of the menu's is in the way.
const LEFT: f32 = 0.03;

/// The button's rectangle (x, y, w, h) in render pixels and the font scale it is drawn at: a wide, thumb-sized box in the bottom-left
/// corner (beside Back on the pages that have it there).
fn layout(left: f32, width: u32, height: u32) -> ([f32; 4], f32) {
    let s = (height as f32 / 200.0).floor().max(2.0);
    let (w, h) = (LABEL.len() as f32 * 6.0 * s + 6.0 * s, 12.0 * s);
    ([width as f32 * left, height as f32 - h - height as f32 * 0.05, w, h], s)
}

/// The button's box in render pixels: left, top, right, bottom.
pub fn bounds(left: f32, width: u32, height: u32) -> [f32; 4] {
    let ([x, y, w, h], _) = layout(left, width, height);
    [x, y, x + w, y + h]
}

/// Where the button starts (a share of the width) with these controls on the page (`menu_items`): the corner, or beside the control
/// that is there already. Most pages have Back in that corner, and a click on it must not start a match.
pub fn place(items: &[([f32; 4], bool)], width: u32, height: u32) -> f32 {
    let [l, t, r, b] = bounds(LEFT, width, height);
    let under = items.iter().map(|(i, _)| i).filter(|i| i[0] < r && i[2] > l && i[1] < b && i[3] > t);
    under.map(|i| i[2] / width as f32 + 0.01).fold(LEFT, f32::max)
}

/// Whether the point (render pixels) is on the button.
pub fn hit(x: f32, y: f32, left: f32, width: u32, height: u32) -> bool {
    let ([bx, by, bw, bh], _) = layout(left, width, height);
    x >= bx && x <= bx + bw && y >= by && y <= by + bh
}

pub fn quads(left: f32, width: u32, height: u32) -> Vec<Quad> {
    let ([bx, by, bw, bh], s) = layout(left, width, height);
    let mut out = Vec::new();
    pixel(&mut out, bx - s, by - s, bw + 2.0 * s, bh + 2.0 * s, [0.0, 0.0, 0.0, 0.75]);
    pixel(&mut out, bx, by, bw, bh, [0.45, 0.07, 0.07, 0.95]);
    text(&mut out, LABEL, bx + 3.0 * s, by + 2.0 * s, s, [1.0, 0.9, 0.5, 1.0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beside_the_menus_own_back_button() {
        // the front page's lowest item, and the bottom corners of an options page (960x540)
        assert_eq!(place(&[([156.0, 393.0, 413.0, 420.0], false)], 960, 540), LEFT);
        let page = [([840.0, 450.0, 960.0, 540.0], false), ([0.0, 450.0, 120.0, 540.0], false)];
        let [l, _, r, _] = bounds(place(&page, 960, 540), 960, 540);
        assert!(l > 120.0 && r < 840.0);
    }
}
