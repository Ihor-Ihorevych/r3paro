//! The duelling ladder: who Harry fights next, how clever they are, and what beating them pays. Plain data and
//! text, no script VM; `club` keeps it in a file beside the save slots.
//!
//! HP2 ranks its duellists and lets Harry climb by beating the one of his own rank for a wager of beans. Here the
//! ladder is HP3's own schoolmates, each cleverer than the last, and the prize grows with the rung. Once the top
//! is beaten the champion can be fought again, for a smaller prize.

/// One rung of the ladder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rival {
    /// The name on the health bar and in the talk box.
    pub name: &'static str,
    /// The game's class the opponent is spawned as.
    pub class: &'static str,
    /// 0..1: how well they shield, how soon they shoot, how little a hit takes off them.
    pub intellect: f32,
    /// What the first win over them pays.
    pub prize: Prize,
}

/// What a won duel pays: Bertie Bott's beans, cauldron cakes and pumpkin pasties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prize {
    pub beans: i32,
    pub cakes: i32,
    pub pasties: i32,
}

// The intellects are spread so that a player who steps out of a spell's way most of the time wins nearly always at
// the bottom and about every other duel at the top (`sim::tests::balance` prints the table); above 0.8 a rival
// shields everything it sees and only a freeze-and-strike gets through.
pub const RIVALS: [Rival; 5] = [
    Rival { name: "Neville", class: "HGame.Neville", intellect: 0.25, prize: Prize { beans: 20, cakes: 1, pasties: 0 } },
    Rival { name: "Crabbe", class: "HGame.Crabbe", intellect: 0.4, prize: Prize { beans: 30, cakes: 1, pasties: 1 } },
    Rival { name: "Goyle", class: "HGame.Goyle", intellect: 0.55, prize: Prize { beans: 40, cakes: 2, pasties: 1 } },
    Rival { name: "Draco", class: "HGame.Draco", intellect: 0.68, prize: Prize { beans: 60, cakes: 2, pasties: 2 } },
    Rival { name: "Draco, the champion", class: "HGame.Draco", intellect: 0.75, prize: Prize { beans: 100, cakes: 5, pasties: 5 } },
];

/// What beating the champion again pays.
pub const REMATCH_PRIZE: Prize = Prize { beans: 25, cakes: 0, pasties: 0 };

/// How far up the ladder the player is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ladder {
    /// Rivals beaten so far, from the bottom (0..=RIVALS.len()).
    pub beaten: usize,
    pub wins: u32,
    pub losses: u32,
}

impl Ladder {
    /// The rung that is fought next: the first one not beaten, the champion again once all are.
    pub fn rung(&self) -> usize {
        self.beaten.min(RIVALS.len() - 1)
    }

    pub fn rival(&self) -> Rival {
        RIVALS[self.rung()]
    }

    /// Whether every rival has been beaten.
    pub fn champion(&self) -> bool {
        self.beaten >= RIVALS.len()
    }

    /// What a win now would pay.
    pub fn prize(&self) -> Prize {
        if self.champion() { REMATCH_PRIZE } else { self.rival().prize }
    }

    /// Harry's rank, HP2's way: it starts at the number of rivals plus one and a win over the rival of his rank
    /// takes it down by one, to 1.
    pub fn rank(&self) -> usize {
        RIVALS.len() + 1 - self.beaten.min(RIVALS.len())
    }

    /// Records a duel's end and gives back what it pays (nothing for a loss).
    pub fn record(&mut self, won: bool) -> Option<Prize> {
        if !won {
            self.losses += 1;
            return None;
        }
        let prize = self.prize();
        self.wins += 1;
        self.beaten = (self.beaten + 1).min(RIVALS.len());
        Some(prize)
    }

    pub fn to_text(&self) -> String {
        format!("duel 1\nbeaten {}\nwins {}\nlosses {}\n", self.beaten, self.wins, self.losses)
    }

    pub fn from_text(text: &str) -> Option<Ladder> {
        let mut lines = text.lines();
        if lines.next()?.trim() != "duel 1" {
            return None;
        }
        let mut l = Ladder::default();
        for line in lines {
            let mut w = line.split_whitespace();
            match (w.next(), w.next().and_then(|v| v.parse::<u32>().ok())) {
                (Some("beaten"), Some(v)) => l.beaten = (v as usize).min(RIVALS.len()),
                (Some("wins"), Some(v)) => l.wins = v,
                (Some("losses"), Some(v)) => l.losses = v,
                _ => {}
            }
        }
        Some(l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wins_climb_the_ladder_and_losses_do_not() {
        let mut l = Ladder::default();
        assert_eq!(l.rival().name, "Neville");
        assert_eq!(l.rank(), 6);
        assert_eq!(l.record(false), None);
        assert_eq!(l.rung(), 0);
        assert_eq!(l.record(true), Some(RIVALS[0].prize));
        assert_eq!(l.rival().name, "Crabbe");
        for _ in 0..4 {
            l.record(true);
        }
        assert!(l.champion());
        assert_eq!(l.rank(), 1);
        // The champion stays to be fought again, for the smaller prize.
        assert_eq!(l.rival().intellect, RIVALS[RIVALS.len() - 1].intellect);
        assert_eq!(l.record(true), Some(REMATCH_PRIZE));
        assert_eq!(l.beaten, RIVALS.len());
    }

    #[test]
    fn the_ladder_survives_its_file() {
        let l = Ladder { beaten: 3, wins: 4, losses: 2 };
        assert_eq!(Ladder::from_text(&l.to_text()), Some(l));
        assert_eq!(Ladder::from_text("something else"), None);
    }

    #[test]
    fn every_rung_is_cleverer_than_the_last() {
        for w in RIVALS.windows(2) {
            assert!(w[1].intellect > w[0].intellect);
            assert!(w[1].prize.beans > w[0].prize.beans);
        }
    }
}
