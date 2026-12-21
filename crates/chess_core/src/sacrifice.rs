//! Whether a move gives up material: it leaves a piece where the opponent can win it,
//! as when a piece is offered or a queen is left attacked.

use shakmaty::{Chess, Move, Position, Role, san::San};

use crate::material::piece_value;

/// Points a move must offer, beyond what it captures, to count as a sacrifice.
const SACRIFICE_POINTS: i32 = 2;

/// Whether `played` (SAN) is a sacrifice: afterwards the opponent can win at least two
/// points more than the move captured, by taking a piece (not a pawn) and trading on
/// that square. Whether the opponent should take, or what the engine expects next, does
/// not matter, so the answer is the same however the search went.
pub fn is_sacrifice(before: &Chess, played: &str) -> bool {
    let Some(mv) = parse(before, played) else {
        return false;
    };
    let taken = mv.capture().map_or(0, piece_value);
    let Ok(after) = before.clone().play(mv) else {
        return false;
    };
    after
        .legal_moves()
        .into_iter()
        .filter(|reply| reply.capture().is_some_and(|role| role != Role::Pawn))
        .any(|reply| exchange(&after, &reply) - taken >= SACRIFICE_POINTS)
}

/// What the side to move wins by starting with `capture` and trading on its square,
/// each side taking with its least valuable piece and stopping when that pays.
fn exchange(pos: &Chess, capture: &Move) -> i32 {
    let gained = capture.capture().map_or(0, piece_value);
    let Ok(next) = pos.clone().play(*capture) else {
        return 0;
    };
    let square = capture.to();
    let recapture = next
        .legal_moves()
        .into_iter()
        .filter(|mv| mv.to() == square && mv.is_capture())
        .min_by_key(|mv| attacker_cost(mv.role()));
    gained - recapture.map_or(0, |mv| exchange(&next, &mv).max(0))
}

/// The order pieces recapture in: the cheapest first, the king last.
fn attacker_cost(role: Role) -> i32 {
    match role {
        Role::King => 100,
        role => piece_value(role),
    }
}

/// The legal move a SAN string names in `pos`, ignoring check marks and annotations.
fn parse(pos: &Chess, san: &str) -> Option<Move> {
    let san = San::from_ascii(san.trim_end_matches(['+', '#', '!', '?']).as_bytes()).ok()?;
    san.to_move(pos).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameTree;

    fn chess(fen: &str) -> Chess {
        GameTree::from_fen(fen)
            .unwrap()
            .node(GameTree::ROOT)
            .pos
            .clone()
    }

    /// The position after the moves of a game from the start.
    fn after(moves: &str) -> Chess {
        let mut pos = Chess::default();
        for san in moves.split_whitespace() {
            let mv = parse(&pos, san).unwrap();
            pos = pos.play(mv).unwrap();
        }
        pos
    }

    /// The opening of Byrne–Fischer, New York 1956, up to Black's 11th move.
    const BYRNE_FISCHER: &str = "Nf3 Nf6 c4 g6 Nc3 Bg7 d4 O-O Bf4 d5 Qb3 dxc4 Qxc4 c6 \
        e4 Nbd7 Rd1 Nb6 Qc5 Bg4 Bg5";

    #[test]
    fn a_piece_offered_is_a_sacrifice_even_when_declined() {
        // 11...Na4 offers the knight; the engine's reply 12.Qa3 declines it.
        let pos = after(BYRNE_FISCHER);
        assert!(is_sacrifice(&pos, "Na4"));
    }

    #[test]
    fn a_queen_left_attacked_is_a_sacrifice() {
        // 17...Be6 leaves the queen to 18.Bxb6.
        let pos = after(&format!(
            "{BYRNE_FISCHER} Na4 Qa3 Nxc3 bxc3 Nxe4 Bxe7 Qb6 Bc4 Nxc3 Bc5 Rfe8+ Kf1"
        ));
        assert!(is_sacrifice(&pos, "Be6"));
        // 15...Nxc3 takes a pawn and leaves the knight to the queen.
        let pos = after(&format!(
            "{BYRNE_FISCHER} Na4 Qa3 Nxc3 bxc3 Nxe4 Bxe7 Qb6 Bc4"
        ));
        assert!(is_sacrifice(&pos, "Nxc3"));
    }

    #[test]
    fn a_bishop_given_for_the_king_attack_is_a_sacrifice() {
        // Greek gift: Bxh7+ Kxh7 Ng5+ Kg8 leaves White a bishop for a pawn down.
        let pos = chess("r1bq1rk1/pppn1ppp/4p3/3pP3/1b1P4/2NB1N2/PPP2PPP/R2QK2R w KQ - 0 8");
        assert!(is_sacrifice(&pos, "Bxh7+"));
    }

    #[test]
    fn trades_and_checks_are_not_sacrifices() {
        // Bxc6 dxc6 gives a bishop for a knight.
        let pos = chess("r1bqkbnr/pppp1ppp/2n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4");
        assert!(!is_sacrifice(&pos, "Bxc6"));
        // 12...Nxc3 trades knights.
        let pos = after(&format!("{BYRNE_FISCHER} Na4 Qa3"));
        assert!(!is_sacrifice(&pos, "Nxc3"));
    }

    #[test]
    fn an_illegal_move_is_not_a_sacrifice() {
        let pos = chess("r1bq1rk1/pppn1ppp/4p3/3pP3/1b1P4/2NB1N2/PPP2PPP/R2QK2R w KQ - 0 8");
        assert!(!is_sacrifice(&pos, "Qxh7"));
    }
}
