//! The engine's environment: a chess position plus the game history needed for
//! repetition and move-rule draws. Rules and move generation come from shakmaty.

use std::fmt;

use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::zobrist::Zobrist64;
use shakmaty::{
    CastlingMode, Chess, Color, EnPassantMode, FromSetup, Move, MoveList, Position as _,
};

/// Why a game ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Termination {
    Checkmate,
    Stalemate,
    InsufficientMaterial,
    /// Adjudicated automatically on the third occurrence (no claim needed).
    ThreefoldRepetition,
    /// Adjudicated automatically after 100 plies without a capture or pawn move.
    FiftyMoveRule,
}

impl fmt::Display for Termination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Termination::Checkmate => "checkmate",
            Termination::Stalemate => "stalemate",
            Termination::InsufficientMaterial => "insufficient material",
            Termination::ThreefoldRepetition => "threefold repetition",
            Termination::FiftyMoveRule => "fifty-move rule",
        })
    }
}

/// Final result of a game: the winner (`None` for a draw) and the reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameEnd {
    pub winner: Option<Color>,
    pub reason: Termination,
}

/// Error for invalid FEN strings or moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionError(String);

impl fmt::Display for PositionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PositionError {}

/// A position with its history since the root (start position or loaded FEN).
///
/// Make/unmake is copy-make: [`play`](Self::play) pushes a copy of the position and
/// its Zobrist key, [`undo`](Self::undo) pops them. Keys are Polyglot-compatible and
/// include castling rights and a *legal* en passant square, so repetition detection
/// follows FIDE rules.
#[derive(Debug, Clone)]
pub struct Position {
    /// Invariant: never empty; the last element is the current position.
    stack: Vec<Chess>,
    /// Zobrist key of each entry in `stack`.
    keys: Vec<u64>,
}

impl Default for Position {
    fn default() -> Self {
        Self::startpos()
    }
}

impl Position {
    pub fn startpos() -> Self {
        Self::from_chess(Chess::default())
    }

    pub fn from_chess(chess: Chess) -> Self {
        let key = hash(&chess);
        Self {
            stack: vec![chess],
            keys: vec![key],
        }
    }

    pub fn from_fen(fen: &str) -> Result<Self, PositionError> {
        let chess = fen
            .parse::<Fen>()
            .map_err(|e| PositionError(format!("invalid FEN `{fen}`: {e}")))?
            .into_position::<Chess>(CastlingMode::Standard)
            .map_err(|e| PositionError(format!("illegal position `{fen}`: {e}")))?;
        Ok(Self::from_chess(chess))
    }

    /// The current position.
    pub fn chess(&self) -> &Chess {
        self.stack.last().expect("position stack is never empty")
    }

    /// Zobrist key (Polyglot-compatible) of the current position.
    pub fn key(&self) -> u64 {
        *self.keys.last().expect("key stack is never empty")
    }

    /// Plies played since the root.
    pub fn ply(&self) -> usize {
        self.stack.len() - 1
    }

    pub fn turn(&self) -> Color {
        self.chess().turn()
    }

    pub fn is_check(&self) -> bool {
        self.chess().is_check()
    }

    pub fn legal_moves(&self) -> MoveList {
        self.chess().legal_moves()
    }

    pub fn fen(&self) -> String {
        Fen::from_position(self.chess(), EnPassantMode::Legal).to_string()
    }

    /// Plays `m`, which must be legal in the current position.
    pub fn play(&mut self, m: Move) {
        let current = self.chess();
        let key = current
            .update_zobrist_hash::<Zobrist64>(Zobrist64(self.key()), m, EnPassantMode::Legal)
            .map(u64::from);
        let mut next = current.clone();
        next.play_unchecked(m);
        let key = key.unwrap_or_else(|| hash(&next));
        self.stack.push(next);
        self.keys.push(key);
    }

    /// Parses and plays a move in UCI notation (e.g. `e2e4`, `e7e8q`, `e1g1`).
    pub fn play_uci(&mut self, uci: &str) -> Result<Move, PositionError> {
        let m = uci
            .parse::<UciMove>()
            .map_err(|e| PositionError(format!("invalid move `{uci}`: {e}")))?
            .to_move(self.chess())
            .map_err(|e| PositionError(format!("illegal move `{uci}`: {e}")))?;
        self.play(m);
        Ok(m)
    }

    /// Passes the turn (a null move) for null-move pruning. Must not be called while
    /// in check. The key is recomputed from scratch, which keeps it exact (the legacy
    /// incremental null-move key was corrupt: L1). The halfmove clock is reset so
    /// repetition detection never looks across a null move.
    pub fn play_null(&mut self) {
        let mut setup = self.chess().to_setup(EnPassantMode::Legal);
        setup.swap_turn();
        setup.halfmoves = 0;
        let next = Chess::from_setup(setup, CastlingMode::Standard)
            .expect("null move is only played when not in check");
        let key = hash(&next);
        self.stack.push(next);
        self.keys.push(key);
    }

    /// Whether `color` has any piece besides pawns and the king. Null-move pruning
    /// is unsound without it (zugzwang in pawn endings: L4).
    pub fn has_non_pawn_material(&self, color: Color) -> bool {
        let board = self.chess().board();
        let pieces = board.knights() | board.bishops() | board.rooks() | board.queens();
        (pieces & board.by_color(color)).any()
    }

    /// Plies since the start of the game, derived from the fullmove number.
    pub fn game_ply(&self) -> u32 {
        let chess = self.chess();
        (chess.fullmoves().get() - 1) * 2 + u32::from(chess.turn() == Color::Black)
    }

    /// Takes back the last move. Returns `false` (and does nothing) at the root.
    pub fn undo(&mut self) -> bool {
        if self.stack.len() == 1 {
            return false;
        }
        self.stack.pop();
        self.keys.pop();
        true
    }

    /// How many times the current position has occurred, including now. Only
    /// positions since the last capture or pawn move (and since the root) count.
    pub fn repetitions(&self) -> usize {
        self.count_occurrences(usize::MAX)
    }

    /// Whether the current position occurred before. The search treats this as a
    /// draw, since the side that can repeat once can repeat again.
    pub fn is_repetition(&self) -> bool {
        self.count_occurrences(2) >= 2
    }

    fn count_occurrences(&self, stop_at: usize) -> usize {
        let current = self.keys.len() - 1;
        let key = self.keys[current];
        let lowest = current.saturating_sub(self.chess().halfmoves() as usize);
        let mut count = 1;
        let mut i = current;
        while i >= lowest + 2 && count < stop_at {
            i -= 2;
            if self.keys[i] == key {
                count += 1;
            }
        }
        count
    }

    /// The game result if the game is over in the current position.
    ///
    /// Checkmate takes precedence over the fifty-move rule (a mating move on the
    /// hundredth ply still wins). Threefold repetition and the fifty-move rule are
    /// adjudicated automatically.
    pub fn game_end(&self) -> Option<GameEnd> {
        let chess = self.chess();
        let draw = |reason| {
            Some(GameEnd {
                winner: None,
                reason,
            })
        };
        if chess.legal_moves().is_empty() {
            return if chess.is_check() {
                Some(GameEnd {
                    winner: Some(!chess.turn()),
                    reason: Termination::Checkmate,
                })
            } else {
                draw(Termination::Stalemate)
            };
        }
        if chess.is_insufficient_material() {
            return draw(Termination::InsufficientMaterial);
        }
        if self.count_occurrences(3) >= 3 {
            return draw(Termination::ThreefoldRepetition);
        }
        if chess.halfmoves() >= 100 {
            return draw(Termination::FiftyMoveRule);
        }
        None
    }
}

fn hash(chess: &Chess) -> u64 {
    u64::from(chess.zobrist_hash::<Zobrist64>(EnPassantMode::Legal))
}
