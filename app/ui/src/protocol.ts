// Messages exchanged with the andy-app backend over the WebSocket.
// Mirrors crates/app/src/session.rs and crates/app/src/game.rs.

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
  /** Andy thinks on the human's time. */
  ponder?: boolean;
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

export type ServerMsg =
  | {
      type: 'state';
      game: GameView | null;
      eval_bar: boolean;
      thinking: ColorName | null;
      pondering: boolean;
      can_takeback: boolean;
    }
  | { type: 'thinking'; color: ColorName; depth: number; score: Score | null; nodes: number; nps: number; pv: string[] }
  | { type: 'eval'; score: Score; depth: number; pv: string[] }
  | { type: 'error'; message: string };

export type ClientMsg =
  | { type: 'new_game'; config: GameConfig }
  | { type: 'move'; uci: string }
  | { type: 'takeback' }
  | { type: 'resign' }
  | { type: 'move_now' }
  | { type: 'eval_bar'; enabled: boolean };
