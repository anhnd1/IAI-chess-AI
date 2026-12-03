// Plain-language text for review data. All wording lives here, so a translation
// (e.g. Vietnamese) is one more table with the same shape.

import type { ColorName, Eval, Fact, MoveClass } from './protocol';

export const classLabel: Record<MoveClass, string> = {
  book: 'Book move',
  forced: 'Only move',
  best: 'Best move',
  good: 'Good move',
  inaccuracy: 'Inaccuracy',
  mistake: 'Mistake',
  blunder: 'Blunder',
};

export const classSymbol: Record<MoveClass, string> = {
  book: '📖',
  forced: '',
  best: '★',
  good: '',
  inaccuracy: '?!',
  mistake: '?',
  blunder: '??',
};

const fallback: Record<MoveClass, string> = {
  book: 'A well-known opening move.',
  forced: 'This was the only legal move.',
  best: 'The strongest move here.',
  good: 'A solid move.',
  inaccuracy: 'Not the most accurate: there was a better move.',
  mistake: 'This makes the position noticeably worse.',
  blunder: 'This throws away a lot: look at what the opponent can do next.',
};

const numberWords = ['', 'a', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight'];

/** ["queen", "pawn", "pawn"] -> "a queen and two pawns" */
function pieces(names: string[]): string {
  const counts = new Map<string, number>();
  for (const n of names) counts.set(n, (counts.get(n) ?? 0) + 1);
  const parts = [...counts].map(([name, n]) => (n === 1 ? `a ${name}` : `${numberWords[n] ?? n} ${name}s`));
  return parts.length <= 1 ? (parts[0] ?? 'material') : `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}`;
}

function targets(names: string[]): string {
  return names.length <= 1 ? `the ${names[0]}` : `the ${names.slice(0, -1).join(', the ')} and the ${names.at(-1)}`;
}

function mateIn(n: number): string {
  return n === 1 ? 'checkmate in one move' : `checkmate in ${n} moves`;
}

export function factText(f: Fact): string {
  switch (f.kind) {
    case 'checkmate':
      return 'Checkmate! The game is over.';
    case 'finds_mate':
      return `Keeps a forced ${mateIn(f.moves)}.`;
    case 'missed_mate':
      return `There was a forced ${mateIn(f.moves)}: ${f.line.join(' ')}.`;
    case 'allows_mate':
      return `This allows ${mateIn(f.moves)}: ${f.line.join(' ')}.`;
    case 'hangs_piece':
      return `The ${f.piece} on ${f.square} is left unprotected: ${f.capture} simply takes it.`;
    case 'loses_material': {
      const forWhat = f.won.length ? ` for ${pieces(f.won)}` : '';
      return `This loses ${pieces(f.lost)}${forWhat} after ${f.reply}.`;
    }
    case 'wins_material': {
      const forWhat = f.lost.length ? ` for ${pieces(f.lost)}` : '';
      return `Wins ${pieces(f.won)}${forWhat}.`;
    }
    case 'missed_material':
      return `Missed a chance to win ${pieces(f.won)}: ${f.line.join(' ')}.`;
    case 'fork':
      return `A fork! The ${f.by} attacks ${targets(f.targets)} at the same time.`;
    case 'allows_fork':
      return `This allows ${f.reply}: the ${f.by} attacks ${targets(f.targets)} at the same time.`;
    case 'missed_fork':
      return `${f.best} was a fork: the ${f.by} would attack ${targets(f.targets)} at once.`;
    case 'castles':
      return 'Castling puts the king in safety and brings a rook toward the center.';
    case 'loses_castling':
      return 'Moving the king gives up castling. Keep it home until you can castle.';
    case 'early_queen':
      return 'Bringing the queen out early lets the opponent chase it while developing. Bring out knights and bishops first.';
    case 'repeated_move':
      return `Moving the same ${f.piece} twice in the opening costs time. Try to bring a new piece out instead.`;
    case 'develops':
      return `Develops the ${f.piece} toward the center.`;
    case 'center_pawn':
      return 'Puts a pawn in the center, where it controls important squares.';
  }
}

export function explanation(cls: MoveClass, facts: Fact[]): string[] {
  const lines = facts.map(factText);
  return lines.length ? lines : [fallback[cls]];
}

/** "White is winning", "About equal", ... from White's winning chances (0-100). */
export function standing(whiteWin: number, evaluation: Eval): string {
  if (evaluation.kind === 'won') return `${capitalize(evaluation.value)} has won.`;
  if (evaluation.kind === 'mate') {
    const side: ColorName = evaluation.value > 0 ? 'white' : 'black';
    return `${capitalize(side)} has a forced ${mateIn(Math.abs(evaluation.value))}.`;
  }
  const lead = whiteWin >= 50 ? 'White' : 'Black';
  const margin = Math.abs(whiteWin - 50);
  if (margin < 7) return 'The position is about equal.';
  if (margin < 20) return `${lead} is slightly better.`;
  if (margin < 35) return `${lead} is clearly better.`;
  return `${lead} is winning.`;
}

function capitalize(s: string) {
  return s[0].toUpperCase() + s.slice(1);
}
