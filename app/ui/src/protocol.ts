// Messages exchanged with the andy-app backend over the WebSocket.
// Mirrors crates/app/src/session.rs and crates/app/src/game.rs.

/** Must equal `PROTOCOL_VERSION` in crates/app/src/session.rs. */
export const PROTOCOL_VERSION = 3;

export type ColorName = 'white' | 'black';
export type Player = 'human' | 'engine';

export type TimeMode =
  | { kind: 'timed'; base_ms: number; increment_ms: number }
  | { kind: 'endless'; think_ms: number };

export interface GameConfig {
  white: Player;
  black: Player;
  time: TimeMode;
  fen?: string;
}

export type Reason =
  | 'checkmate'
  | 'stalemate'
  | 'insufficient_material'
  | 'threefold_repetition'
  | 'fifty_move_rule'
  | 'timeout'
  | 'timeout_vs_insufficient_material'
  | 'resignation';

export interface Ply {
  san: string;
  uci: string;
  fen: string;
}

export interface GameView {
  fen: string;
  start_fen: string;
  turn: ColorName;
  dests: Record<string, string[]>;
  last_move: [string, string] | null;
  check: boolean;
  history: Ply[];
  white: Player;
  black: Player;
  time: TimeMode;
  clock: {
    white_ms: number;
    black_ms: number;
    increment_ms: number;
    running: ColorName | null;
  } | null;
  result: { winner: ColorName | null; reason: Reason } | null;
}

export type Score = { kind: 'cp'; value: number } | { kind: 'mate'; value: number };

// ---------------------------------------------------------------- review (crates/coach)

export type MoveClass = 'book' | 'forced' | 'best' | 'good' | 'inaccuracy' | 'mistake' | 'blunder';

/** White's point of view; `won` means checkmate on the board. */
export type Eval =
  | { kind: 'cp'; value: number }
  | { kind: 'mate'; value: number }
  | { kind: 'won'; value: ColorName };

export type Fact =
  | { kind: 'checkmate' }
  | { kind: 'finds_mate'; moves: number }
  | { kind: 'missed_mate'; moves: number; line: string[] }
  | { kind: 'allows_mate'; moves: number; line: string[] }
  | { kind: 'hangs_piece'; piece: string; square: string; capture: string }
  | { kind: 'loses_material'; lost: string[]; won: string[]; reply: string }
  | { kind: 'wins_material'; won: string[]; lost: string[] }
  | { kind: 'missed_material'; won: string[]; lost: string[]; line: string[] }
  | { kind: 'fork'; by: string; targets: string[] }
  | { kind: 'allows_fork'; by: string; targets: string[]; reply: string }
  | { kind: 'missed_fork'; by: string; targets: string[]; best: string }
  | { kind: 'castles' }
  | { kind: 'loses_castling' }
  | { kind: 'early_queen' }
  | { kind: 'repeated_move'; piece: string }
  | { kind: 'develops'; piece: string }
  | { kind: 'center_pawn' };

export interface MoveReview {
  ply: number;
  color: ColorName;
  san: string;
  uci: string;
  class: MoveClass;
  eval: Eval;
  white_win: number;
  win_loss: number;
  accuracy: number;
  best: { san: string[]; uci: string[] } | null;
  facts: Fact[];
}

export interface SideSummary {
  accuracy: number;
  best: number;
  good: number;
  book: number;
  inaccuracies: number;
  mistakes: number;
  blunders: number;
}

export interface GameReview {
  start_eval: Eval;
  start_white_win: number;
  moves: MoveReview[];
  white: SideSummary;
  black: SideSummary;
}

export type ServerMsg =
  | {
      type: 'state';
      /** Missing on servers older than the version check. */
      protocol?: number;
      game: GameView | null;
      eval_bar: boolean;
      thinking: ColorName | null;
      pondering: boolean;
      can_takeback: boolean;
      reviewing: boolean;
      /** A game was set aside to play on from one of its positions. */
      saved: boolean;
    }
  | { type: 'review_progress'; done: number; total: number }
  | { type: 'review'; start_fen: string; plies: number; review: GameReview }
  | { type: 'thinking'; color: ColorName; depth: number; score: Score | null; nodes: number; nps: number; pv: string[] }
  | { type: 'eval'; score: Score; depth: number; pv: string[] }
  | { type: 'error'; message: string };

export type ClientMsg =
  | { type: 'new_game'; config: GameConfig; keep_current?: boolean }
  | { type: 'return_to_saved' }
  | { type: 'move'; uci: string }
  | { type: 'takeback' }
  | { type: 'resign' }
  | { type: 'move_now' }
  | { type: 'eval_bar'; enabled: boolean }
  | { type: 'review' };
