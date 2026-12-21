//! How much worse a candidate is than the best line, for colouring MultiPV arrows.

use crate::Score;

/// Candidate quality relative to the best line, Lichess-style thresholds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quality {
    Best,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
}

/// Winning chances in [-1, 1] for the side the score belongs to (Lichess' curve).
pub fn winning_chances(score: Score) -> f64 {
    let cp = match score {
        Score::Cp(cp) => f64::from(cp.clamp(-1000, 1000)),
        Score::Mate(mate) if mate > 0 => 1000.0,
        Score::Mate(_) => -1000.0,
    };
    2.0 / (1.0 + (-0.003_682_08 * cp).exp()) - 1.0
}

/// Grades `score` against `best`; both are from the side to move's point of view.
pub fn classify(best: Score, score: Score) -> Quality {
    if score.sort_key() >= best.sort_key() {
        return Quality::Best;
    }
    let drop = winning_chances(best) - winning_chances(score);
    match drop {
        d if d < 0.025 => Quality::Best,
        d if d < 0.1 => Quality::Good,
        d if d < 0.2 => Quality::Inaccuracy,
        d if d < 0.3 => Quality::Mistake,
        _ => Quality::Blunder,
    }
}

/// A move worth praising beyond being the engine's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Praise {
    /// A best move that gives up material.
    Brilliant,
    /// The only move: every other one loses at least a mistake's worth.
    Great,
}

/// Above these winning chances the position is already won, and nothing is praised.
const ALREADY_WON: f64 = 0.85;

/// Praises a move the engine agrees with. `best` is the best eval before the move,
/// `played` the eval after it and `alternative` the best eval of any other move, all
/// from the mover's point of view; `sacrifice` says the move gives up material. In a
/// position already won, or when the move leaves its side losing, nothing is praised.
pub fn praise(
    best: Score,
    played: Score,
    alternative: Option<Score>,
    sacrifice: bool,
) -> Option<Praise> {
    if classify(best, played) != Quality::Best
        || winning_chances(best) >= ALREADY_WON
        || winning_chances(played) <= -0.2
    {
        return None;
    }
    if sacrifice {
        return Some(Praise::Brilliant);
    }
    alternative
        .filter(|alt| classify(best, *alt) >= Quality::Mistake)
        .map(|_| Praise::Great)
}

/// Continuous arrow size based on lost winning chances, from the mover's view.
/// Equal evaluations stay full size; losing alternatives remain visible/clickable.
pub fn secondary_arrow_scale(best: Score, score: Score) -> f32 {
    let loss = (winning_chances(best) - winning_chances(score)).max(0.0);
    (1.0 - loss * 1.5).clamp(0.3, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades_by_lost_winning_chances() {
        assert_eq!(classify(Score::Cp(40), Score::Cp(40)), Quality::Best);
        assert_eq!(classify(Score::Cp(40), Score::Cp(35)), Quality::Best);
        assert_eq!(classify(Score::Cp(40), Score::Cp(0)), Quality::Good);
        assert_eq!(classify(Score::Cp(40), Score::Cp(-30)), Quality::Inaccuracy);
        assert_eq!(classify(Score::Cp(40), Score::Cp(-80)), Quality::Mistake);
        assert_eq!(classify(Score::Cp(40), Score::Cp(-200)), Quality::Blunder);
        assert_eq!(classify(Score::Mate(3), Score::Cp(-600)), Quality::Blunder);
        // In a won position small differences barely matter.
        assert_eq!(classify(Score::Cp(900), Score::Cp(700)), Quality::Good);
    }

    #[test]
    fn praises_only_moves_and_sound_sacrifices() {
        let cp = Score::Cp;
        // Every other move loses a lot: the only move.
        assert_eq!(
            praise(cp(30), cp(30), Some(cp(-150)), false),
            Some(Praise::Great)
        );
        // Several moves keep the balance: nothing special.
        assert_eq!(praise(cp(30), cp(30), Some(cp(10)), false), None);
        // No other line known: cannot tell.
        assert_eq!(praise(cp(30), cp(30), None, false), None);
        // A best move that gives up material.
        assert_eq!(
            praise(cp(30), cp(25), Some(cp(20)), true),
            Some(Praise::Brilliant)
        );
        // Not the best move, even with a sacrifice.
        assert_eq!(praise(cp(30), cp(-80), None, true), None);
        // Already winning: nothing to praise.
        assert_eq!(praise(cp(900), cp(900), Some(cp(0)), true), None);
        assert_eq!(
            praise(Score::Mate(3), Score::Mate(2), Some(cp(0)), false),
            None
        );
        // The best move of a lost position.
        assert_eq!(
            praise(cp(-300), cp(-300), Some(Score::Mate(-2)), false),
            None
        );
    }

    #[test]
    fn chances_are_symmetric_and_bounded() {
        assert!((winning_chances(Score::Cp(0))).abs() < 1e-9);
        let up = winning_chances(Score::Cp(300));
        assert!((up + winning_chances(Score::Cp(-300))).abs() < 1e-9);
        assert!(winning_chances(Score::Mate(1)) < 1.0);
    }

    #[test]
    fn secondary_arrows_shrink_continuously_with_eval_loss() {
        let best = Score::Cp(40);
        let scale = |cp| secondary_arrow_scale(best, Score::Cp(cp));
        assert_eq!(scale(40), 1.0);
        assert_eq!(scale(50), 1.0);
        assert!(scale(20) > scale(0));
        assert!(scale(0) > scale(-100));
        assert_eq!(secondary_arrow_scale(Score::Mate(2), Score::Mate(-2)), 0.3);
    }
}
