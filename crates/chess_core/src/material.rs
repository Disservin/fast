//! The material balance shown beside each player, as on Lichess: per piece type, the
//! side with more of them shows the surplus (the opponent's pieces it is up on), and
//! the side ahead in points shows `+N`. Counting what is on the board, rather than
//! listing captures, makes trades cancel out and promotions count correctly.

use shakmaty::{Board, Chess, Color, Position, Role, san::San};

/// Lichess' order: pawns first, queen last.
const ORDER: [Role; 5] = [
    Role::Pawn,
    Role::Knight,
    Role::Bishop,
    Role::Rook,
    Role::Queen,
];

pub fn piece_value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialBalance {
    /// Opponent pieces White is up on (shown in Black's colour), pawns first.
    pub white_up: Vec<Role>,
    /// Opponent pieces Black is up on (shown in White's colour).
    pub black_up: Vec<Role>,
    /// Points, White minus Black.
    pub score: i32,
}

impl MaterialBalance {
    /// The pieces `side` is up on.
    pub fn up(&self, side: Color) -> &[Role] {
        match side {
            Color::White => &self.white_up,
            Color::Black => &self.black_up,
        }
    }

    /// `side`'s lead in points, if it is ahead.
    pub fn lead(&self, side: Color) -> Option<i32> {
        let lead = if side.is_white() {
            self.score
        } else {
            -self.score
        };
        (lead > 0).then_some(lead)
    }
}

pub fn material_balance(board: &Board) -> MaterialBalance {
    let mut balance = MaterialBalance::default();
    for role in ORDER {
        let count = |color: Color| (board.by_role(role) & board.by_color(color)).count() as i32;
        let diff = count(Color::White) - count(Color::Black);
        balance.score += diff * piece_value(role);
        let surplus = std::iter::repeat_n(role, diff.unsigned_abs() as usize);
        if diff > 0 {
            balance.white_up.extend(surplus);
        } else {
            balance.black_up.extend(surplus);
        }
    }
    balance
}

/// Points the mover must stay down for a move to count as a sacrifice.
const SACRIFICE_POINTS: i32 = 2;

/// Whether `played` gives up material for good: after it and the opponent's reply in
/// `line` (the engine's continuation, in SAN), the mover is at least two points down,
/// and still is after its own next two moves, or at the end of the line. A trade or a
/// fork that wins the material straight back is not a sacrifice.
pub fn is_sacrifice(before: &Chess, played: &str, line: &[String]) -> bool {
    let mover = before.turn();
    let points = |pos: &Chess| {
        let score = material_balance(pos.board()).score;
        if mover.is_white() { score } else { -score }
    };
    let start = points(before);
    let play = |pos: &Chess, san: &str| -> Option<Chess> {
        let san = San::from_ascii(san.trim_end_matches(['+', '#', '!', '?']).as_bytes()).ok()?;
        let mv = san.to_move(pos).ok()?;
        pos.clone().play(mv).ok()
    };
    let Some(mut pos) = play(before, played) else {
        return false;
    };
    let mut down = Vec::new();
    for san in line.iter().take(4) {
        let Some(next) = play(&pos, san) else { break };
        pos = next;
        down.push(start - points(&pos) >= SACRIFICE_POINTS);
    }
    // down[0] is after the reply, down[3] after the mover's next two moves.
    down.first().copied().unwrap_or(false) && down.last().copied().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameTree;

    fn board(fen: &str) -> Board {
        GameTree::from_fen(fen)
            .unwrap()
            .node(GameTree::ROOT)
            .pos
            .board()
            .clone()
    }

    #[test]
    fn the_start_is_balanced() {
        let balance = material_balance(&Board::default());
        assert_eq!(balance, MaterialBalance::default());
        assert_eq!(balance.lead(Color::White), None);
    }

    #[test]
    fn surplus_per_piece_type_and_points() {
        // White has an extra knight; Black has two extra pawns.
        let balance = material_balance(&board("4k3/pppp4/8/8/8/8/PP6/N3K3 w - - 0 1"));
        assert_eq!(balance.white_up, vec![Role::Knight]);
        assert_eq!(balance.black_up, vec![Role::Pawn, Role::Pawn]);
        assert_eq!(balance.score, 1);
        assert_eq!(balance.lead(Color::White), Some(1));
        assert_eq!(balance.lead(Color::Black), None);
        assert_eq!(balance.up(Color::Black).len(), 2);
    }

    #[test]
    fn a_promotion_counts_as_the_new_piece() {
        // Two white queens against one: White is up a queen but down the promoted pawn.
        let balance = material_balance(&board("3qk3/p7/8/8/8/8/8/QQ2K3 w - - 0 1"));
        assert_eq!(balance.white_up, vec![Role::Queen]);
        assert_eq!(balance.black_up, vec![Role::Pawn]);
        assert_eq!(balance.score, 8);
    }

    fn chess(fen: &str) -> Chess {
        GameTree::from_fen(fen)
            .unwrap()
            .node(GameTree::ROOT)
            .pos
            .clone()
    }

    fn line(moves: &str) -> Vec<String> {
        moves.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_bishop_given_for_the_king_attack_is_a_sacrifice() {
        // Greek gift: Bxh7+ Kxh7 Ng5+ Kg8 leaves White a bishop for a pawn down.
        let pos = chess("r1bq1rk1/pppn1ppp/4p3/3pP3/1b1P4/2NB1N2/PPP2PPP/R2QK2R w KQ - 0 8");
        assert!(is_sacrifice(&pos, "Bxh7+", &line("Kxh7 Ng5+ Kg8 Qh5")));
    }

    #[test]
    fn a_trade_is_not_a_sacrifice() {
        // Bxc6 dxc6 gives a bishop for a knight.
        let pos = chess("r1bqkbnr/pppp1ppp/2n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4");
        assert!(!is_sacrifice(&pos, "Bxc6", &line("dxc6 O-O f6")));
    }

    #[test]
    fn material_won_back_at_once_is_not_a_sacrifice() {
        // The fork trick: ...Nxe4 Nxe4 d5 wins the piece back with ...dxe4.
        let pos = chess("rnbqkb1r/pppp1ppp/5n2/4p3/2B1P3/2N5/PPPP1PPP/R1BQK1NR b KQkq - 3 3");
        assert!(!is_sacrifice(&pos, "Nxe4", &line("Nxe4 d5 Bd3 dxe4")));
    }

    #[test]
    fn no_reply_or_an_illegal_move_is_not_a_sacrifice() {
        let pos = chess("r1bq1rk1/pppn1ppp/4p3/3pP3/1b1P4/2NB1N2/PPP2PPP/R2QK2R w KQ - 0 8");
        assert!(!is_sacrifice(&pos, "Bxh7+", &[]));
        assert!(!is_sacrifice(&pos, "Qxh7", &line("Kxh7")));
    }
}
