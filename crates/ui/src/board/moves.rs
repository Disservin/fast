//! Move rules the board needs on its own: premove targets, piece animations and check.

use super::*;

/// Where a piece could be premoved: anywhere it could reach on an empty board, as on
/// Lichess, since the position will have changed by the time the move is played.
/// Squares of the player's own pieces count, as those may be captured first.
pub fn premove_targets(pos: &Chess, from: Square) -> Vec<Square> {
    premove_targets_after(pos, &[], from)
}

/// Where a piece could be premoved once the moves already queued are played: pieces
/// stand where the queue puts them, and a king or rook the queue moves cannot castle.
pub fn premove_targets_after(
    pos: &Chess,
    queued: &[(Square, Square)],
    from: Square,
) -> Vec<Square> {
    use chess_core::shakmaty::{Bitboard, CastlingSide, attacks};
    let board = premoved_board(pos, queued);
    let Some(piece) = board.piece_at(from) else {
        return Vec::new();
    };
    let moved = |square: Square| queued.iter().any(|&(start, _)| start == square);
    let empty = Bitboard::EMPTY;
    let mut targets = match piece.role {
        Role::Pawn => {
            let mut squares = attacks::pawn_attacks(piece.color, from);
            let forward = if piece.color.is_white() { 1 } else { -1 };
            let start = if piece.color.is_white() {
                Rank::Second
            } else {
                Rank::Seventh
            };
            if let Some(one) = from.offset(8 * forward) {
                squares.add(one);
                if from.rank() == start
                    && let Some(two) = from.offset(16 * forward)
                {
                    squares.add(two);
                }
            }
            squares
        }
        Role::Knight => attacks::knight_attacks(from),
        Role::Bishop => attacks::bishop_attacks(from, empty),
        Role::Rook => attacks::rook_attacks(from, empty),
        Role::Queen => attacks::queen_attacks(from, empty),
        Role::King => {
            let mut squares = attacks::king_attacks(from);
            let castles = pos.castles();
            for (side, file) in [
                (CastlingSide::KingSide, File::G),
                (CastlingSide::QueenSide, File::C),
            ] {
                if castles.has(piece.color, side)
                    && pos.board().king_of(piece.color) == Some(from)
                    && !moved(from)
                    && let Some(rook) = castles.rook(piece.color, side)
                    && !moved(rook)
                {
                    squares.add(Square::from_coords(file, from.rank()));
                    squares.add(rook);
                }
            }
            squares
        }
    };
    targets.discard(from);
    targets.into_iter().collect()
}

/// The pieces as they stand once the queued premoves are played, as the board shows
/// them while they wait: a king moved two squares or onto its own rook castles, and a
/// pawn reaching the last rank becomes a queen.
pub fn premoved_board(pos: &Chess, queued: &[(Square, Square)]) -> Board {
    let mut board = pos.board().clone();
    for &(from, to) in queued {
        let Some(mut piece) = board.remove_piece_at(from) else {
            continue;
        };
        let onto_own_rook = board.piece_at(to)
            == Some(Piece {
                color: piece.color,
                role: Role::Rook,
            });
        let files_apart = (from.file() as i32 - to.file() as i32).abs();
        if piece.role == Role::King
            && from.rank() == to.rank()
            && (files_apart > 1 || onto_own_rook)
        {
            let king_side = to.file() > from.file();
            let side = if king_side {
                chess_core::shakmaty::CastlingSide::KingSide
            } else {
                chess_core::shakmaty::CastlingSide::QueenSide
            };
            let rook_from = if onto_own_rook {
                Some(to)
            } else {
                pos.castles().rook(piece.color, side)
            };
            let rank = from.rank();
            if let Some(rook_from) = rook_from
                && let Some(rook) = board.remove_piece_at(rook_from)
            {
                let file = if king_side { File::F } else { File::D };
                board.set_piece_at(Square::from_coords(file, rank), rook);
            }
            let file = if king_side { File::G } else { File::C };
            board.set_piece_at(Square::from_coords(file, rank), piece);
            continue;
        }
        if piece.role == Role::Pawn && matches!(to.rank(), Rank::First | Rank::Eighth) {
            piece.role = Role::Queen;
        }
        board.set_piece_at(to, piece);
    }
    board
}

/// The legal move a queued premove stands for in `pos`, if any. Castling may be
/// queued on the king's square or the rook's; a promotion becomes a queen.
pub fn premove_move(pos: &Chess, from: Square, to: Square) -> Option<Move> {
    let candidates: Vec<Move> = pos
        .legal_moves()
        .into_iter()
        .filter(|mv| mv.from() == Some(from) && unambiguous_target(pos, mv, to))
        .collect();
    candidates
        .iter()
        .find(|mv| mv.promotion() == Some(Role::Queen))
        .or_else(|| candidates.first())
        .copied()
}

/// Animates both castling pieces to their final squares, including a stationary king.
pub(super) fn move_transitions(
    before: &Chess,
    after: &Chess,
    last: Option<(Square, Square)>,
) -> Vec<(Square, Square)> {
    if let Some((from, to)) = last {
        for mv in before.legal_moves() {
            let Move::Castle { king, rook } = mv else {
                continue;
            };
            if king != from || (rook != to && board_target(&mv) != to) {
                continue;
            }
            let mut played = before.clone();
            played.play_unchecked(mv);
            if played.board() == after.board() && played.turn() == after.turn() {
                let king_to = board_target(&mv);
                let rook_to = Square::from_coords(
                    if rook.file() > king.file() {
                        File::F
                    } else {
                        File::D
                    },
                    king.rank(),
                );
                return vec![(king, king_to), (rook, rook_to)];
            }
        }
    }
    last.into_iter().collect()
}

/// Prefers an ordinary king step when its destination could also mean castling.
pub(super) fn unambiguous_target(pos: &Chess, mv: &Move, to: Square) -> bool {
    makes_move(mv, to)
        && (!matches!(mv, Move::Castle { rook, .. } if *rook != to)
            || !pos.legal_moves().iter().any(|other| {
                other.from() == mv.from()
                    && !matches!(other, Move::Castle { .. })
                    && other.to() == to
            }))
}

/// Whether dropping a piece on `to` makes this move. Castling is entered either by
/// moving the king two squares or by dropping it on its rook, as on Lichess.
pub(super) fn makes_move(mv: &Move, to: Square) -> bool {
    board_target(mv) == to || matches!(mv, Move::Castle { rook, .. } if *rook == to)
}

pub(super) fn board_target(mv: &Move) -> Square {
    // Castling is entered by moving the king two squares.
    if let Move::Castle { king, rook } = mv {
        let file = if rook.file() > king.file() {
            File::G
        } else {
            File::C
        };
        Square::from_coords(file, king.rank())
    } else {
        mv.to()
    }
}

/// Only the side to move can be in check in a legal position.
pub(super) fn checked_king(pos: &Chess) -> Option<Square> {
    if pos.is_check() {
        pos.board().king_of(pos.turn())
    } else {
        None
    }
}
