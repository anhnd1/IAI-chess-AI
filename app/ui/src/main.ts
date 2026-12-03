import { Chessground } from 'chessground';
import type { Api } from 'chessground/api';
import type { Key } from 'chessground/types';
import 'chessground/assets/chessground.base.css';
import 'chessground/assets/chessground.brown.css';
import 'chessground/assets/chessground.cburnett.css';
import type { DrawShape } from 'chessground/draw';
import './style.css';
import { classLabel, classSymbol, explanation, standing } from './explain';
import { PROTOCOL_VERSION } from './protocol';
import type {
  ClientMsg,
  ColorName,
  GameConfig,
  GameReview,
  GameView,
  MoveClass,
  Reason,
  Score,
  ServerMsg,
} from './protocol';

// ---------------------------------------------------------------- elements

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const boardEl = $<HTMLDivElement>('board');
const promotionEl = $<HTMLDivElement>('promotion');
const bannerEl = $<HTMLDivElement>('banner');
const movesEl = $<HTMLOListElement>('moves');
const thinkingEl = $<HTMLDivElement>('thinking');
const statusEl = $<HTMLSpanElement>('status');
const toastEl = $<HTMLDivElement>('toast');
const evalEl = $<HTMLDivElement>('eval');
const evalFill = $<HTMLDivElement>('eval-fill');
const evalLabel = $<HTMLSpanElement>('eval-label');
const rowTop = $<HTMLDivElement>('row-top');
const rowBottom = $<HTMLDivElement>('row-bottom');
const btnMoveNow = $<HTMLButtonElement>('btn-move-now');
const btnTakeback = $<HTMLButtonElement>('btn-takeback');
const btnResign = $<HTMLButtonElement>('btn-resign');
const chkEval = $<HTMLInputElement>('chk-eval');
const dlgNew = $<HTMLDialogElement>('dlg-new');
const formNew = $<HTMLFormElement>('form-new');
const btnReview = $<HTMLButtonElement>('btn-review');
const reviewEl = $<HTMLElement>('review');
const reviewSummaryEl = $<HTMLDivElement>('review-summary');
const reviewCardEl = $<HTMLDivElement>('review-card');
const reviewGraphEl = document.getElementById('review-graph') as unknown as SVGSVGElement;
const gameInfoEl = $<HTMLSpanElement>('game-info');
const viewingEl = $<HTMLDivElement>('viewing');
const viewingTextEl = $<HTMLSpanElement>('viewing-text');
const btnPlayHere = $<HTMLButtonElement>('btn-play-here');
const btnLive = $<HTMLButtonElement>('btn-live');
const btnSaved = $<HTMLButtonElement>('btn-saved');
const ngTitle = $<HTMLHeadingElement>('ng-title');
const ngContext = $<HTMLParagraphElement>('ng-context');

// ---------------------------------------------------------------- state

let game: GameView | null = null;
let evalBarOn = false;
let thinking: ColorName | null = null;
let pondering = false;
let canTakeback = false;
let orientation: ColorName = 'white';
/** Ply index being viewed, or null for the live position. */
let viewPly: number | null = null;
/** When the last clock snapshot arrived (performance.now()). */
let clockStamp = 0;
let lastEval: Score | null = null;
/** The review of this game's first `reviewPlies` moves, if one was made. */
let review: GameReview | null = null;
let reviewPlies = 0;
/** Review mode: the side panel explains moves and the board shows arrows. */
let reviewOpen = false;
let reviewing = false;
let reviewProgress = '';
/** The server holds a game set aside by "Play from here". */
let savedGame = false;
/** FEN of the position on the board right now (live, past, or reviewed). */
let shownFen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
/** Set while the new-game dialog starts from a chosen position. */
let playFrom: { fen: string; label: string } | null = null;

const arrowBrush: Record<MoveClass, string> = {
  book: 'paleGrey',
  forced: 'paleGrey',
  best: 'green',
  good: 'paleBlue',
  inaccuracy: 'yellow',
  mistake: 'red',
  blunder: 'red',
};

// ---------------------------------------------------------------- board

applyBoardTheme('#eeeed2', '#769656');

const cg: Api = Chessground(boardEl, {
  coordinates: true,
  animation: { enabled: true, duration: 200 },
  premovable: { enabled: false },
  draggable: { enabled: true, showGhost: true },
  movable: {
    free: false,
    showDests: true,
    events: { after: onBoardMove },
  },
});

window.addEventListener('resize', () => document.body.dispatchEvent(new Event('chessground.resize')));

/** Green/white board as an inline SVG checkerboard. */
function applyBoardTheme(light: string, dark: string) {
  let path = '';
  for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) if ((x + y) % 2 === 1) path += `M${x} ${y}h1v1h-1z`;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8" shape-rendering="crispEdges"><rect width="8" height="8" fill="${light}"/><path fill="${dark}" d="${path}"/></svg>`;
  document.documentElement.style.setProperty('--board-image', `url("data:image/svg+xml,${encodeURIComponent(svg)}")`);
  document.documentElement.style.setProperty('--board-light', light);
  document.documentElement.style.setProperty('--board-dark', dark);
}

function onBoardMove(orig: Key, dest: Key) {
  const piece = cg.state.pieces.get(dest);
  if (piece?.role === 'pawn' && (dest[1] === '8' || dest[1] === '1')) {
    askPromotion(orig, dest, piece.color);
  } else {
    send({ type: 'move', uci: orig + dest });
  }
}

function askPromotion(orig: Key, dest: Key, color: ColorName) {
  promotionEl.replaceChildren();
  for (const [role, letter] of [['queen', 'q'], ['knight', 'n'], ['rook', 'r'], ['bishop', 'b']] as const) {
    const btn = document.createElement('button');
    btn.className = 'promo-choice';
    btn.title = role;
    const piece = document.createElement('piece');
    piece.className = `${role} ${color}`;
    btn.append(piece);
    btn.onclick = (e) => {
      e.stopPropagation();
      promotionEl.hidden = true;
      send({ type: 'move', uci: orig + dest + letter });
    };
    promotionEl.append(btn);
  }
  promotionEl.onclick = () => {
    promotionEl.hidden = true;
    renderBoard(); // cancelled: put the pawn back
  };
  promotionEl.hidden = false;
}

function humanColor(g: GameView): ColorName | null {
  if (g.white === 'human' && g.black === 'engine') return 'white';
  if (g.black === 'human' && g.white === 'engine') return 'black';
  return null;
}

function renderBoard() {
  drawBoard();
  renderMaterial();
  renderViewing();
}

function drawBoard() {
  if (!game) {
    shownFen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
    cg.set({ fen: 'start', lastMove: undefined, check: false, movable: { color: undefined, dests: new Map() } });
    return;
  }
  const g = game;
  cg.setAutoShapes([]);
  // Review mode: the position *before* the selected move, with arrows for the move
  // played and the engine's choice.
  if (reviewOpen && review && viewPly !== null && viewPly < reviewPlies) {
    const m = review.moves[viewPly];
    const before = viewPly === 0 ? g.start_fen : g.history[viewPly - 1].fen;
    shownFen = before;
    const prev = viewPly > 0 ? g.history[viewPly - 1].uci : null;
    cg.set({
      fen: before,
      orientation,
      lastMove: prev ? ([prev.slice(0, 2), prev.slice(2, 4)] as Key[]) : undefined,
      check: false,
      movable: { color: undefined, dests: new Map() },
    });
    const arrow = (uci: string, brush: string): DrawShape => ({
      orig: uci.slice(0, 2) as Key,
      dest: uci.slice(2, 4) as Key,
      brush,
    });
    const shapes = [arrow(m.uci, arrowBrush[m.class])];
    if (m.best && m.best.uci[0] !== m.uci) shapes.push(arrow(m.best.uci[0], 'green'));
    cg.setAutoShapes(shapes);
    return;
  }
  const live = viewPly === null || viewPly === g.history.length - 1;
  if (!live && viewPly !== null) {
    const ply = g.history[viewPly];
    shownFen = ply.fen;
    cg.set({
      fen: ply.fen,
      orientation,
      lastMove: [ply.uci.slice(0, 2), ply.uci.slice(2, 4)] as Key[],
      check: false,
      movable: { color: undefined, dests: new Map() },
    });
    return;
  }
  shownFen = g.fen;
  const humanToMove = (g.turn === 'white' ? g.white : g.black) === 'human' && !g.result;
  const dests = new Map<Key, Key[]>();
  if (humanToMove) for (const [from, tos] of Object.entries(g.dests)) dests.set(from as Key, tos as Key[]);
  cg.set({
    fen: g.fen,
    orientation,
    turnColor: g.turn,
    lastMove: g.last_move ? (g.last_move as Key[]) : undefined,
    check: g.check ? g.turn : false,
    movable: { color: humanToMove ? g.turn : undefined, dests },
  });
}

// ---------------------------------------------------------------- material

const PIECE_VALUE: Record<string, number> = { q: 9, r: 5, b: 3, n: 3, p: 1 };
// U+FE0E asks for the text (not emoji) form of the chess symbols.
const PIECE_GLYPH: Record<string, string> = { q: '♛︎', r: '♜︎', b: '♝︎', n: '♞︎', p: '♟︎' };

/** Pieces each side has beyond the other's, and White's lead in pawns (a display
 *  tally of the FEN, like Lichess shows under the players). */
function materialDiff(fen: string): { white: string; black: string; lead: number } {
  const count = { white: new Map<string, number>(), black: new Map<string, number>() };
  for (const ch of fen.split(' ')[0]) {
    const role = ch.toLowerCase();
    if (!(role in PIECE_VALUE)) continue;
    const side = ch === role ? count.black : count.white;
    side.set(role, (side.get(role) ?? 0) + 1);
  }
  let white = '';
  let black = '';
  let lead = 0;
  for (const role of ['q', 'r', 'b', 'n', 'p']) {
    const d = (count.white.get(role) ?? 0) - (count.black.get(role) ?? 0);
    lead += d * PIECE_VALUE[role];
    if (d > 0) white += PIECE_GLYPH[role].repeat(d);
    if (d < 0) black += PIECE_GLYPH[role].repeat(-d);
  }
  return { white, black, lead };
}

function renderMaterial() {
  const diff = materialDiff(shownFen);
  for (const row of [rowTop, rowBottom]) {
    const el = row.querySelector<HTMLSpanElement>('.material')!;
    const color = row.dataset.color as ColorName | undefined;
    el.replaceChildren();
    if (!game || !color) continue;
    el.textContent = color === 'white' ? diff.white : diff.black;
    const ahead = color === 'white' ? diff.lead : -diff.lead;
    if (ahead > 0) {
      const score = document.createElement('span');
      score.className = 'score';
      score.textContent = `+${ahead}`;
      el.append(score);
    }
    el.title = ahead > 0 ? `Ahead by ${ahead} in material` : '';
  }
}

// ---------------------------------------------------------------- side panel

function timeLabel(g: GameView): string {
  if (g.time.kind === 'timed') {
    return `${formatMinutes(g.time.base_ms)}+${g.time.increment_ms / 1000}`;
  }
  return g.time.think_ms ? `Endless · Andy thinks ${g.time.think_ms / 1000}s` : 'Endless';
}

function formatMinutes(ms: number): string {
  const minutes = ms / 60000;
  return Number.isInteger(minutes) ? String(minutes) : minutes.toFixed(1);
}

function renderGameInfo() {
  if (!game) {
    gameInfoEl.textContent = 'No game yet';
    return;
  }
  const mode =
    game.white === 'human' && game.black === 'human'
      ? 'Two players'
      : game.white === 'engine' && game.black === 'engine'
        ? 'Andy vs Andy'
        : 'You vs Andy';
  const fromPosition = game.start_fen.split(' ')[0] !== 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR';
  gameInfoEl.textContent = `${mode} · ${timeLabel(game)}${fromPosition ? ' · from a position' : ''}`;
}

/** The bar under the move list when the board shows something other than the
 *  live position: what is shown, and "Play from here". */
function renderViewing() {
  if (!game) {
    viewingEl.hidden = true;
    return;
  }
  const g = game;
  const pastLive = viewPly !== null && viewPly < g.history.length - 1;
  if (reviewOpen) {
    viewingTextEl.textContent =
      viewPly === null || viewPly >= reviewPlies
        ? 'Final position'
        : `Before ${moveNumber(viewPly)} ${g.history[viewPly].san}`;
  } else if (pastLive && viewPly !== null) {
    viewingTextEl.textContent = `After ${moveNumber(viewPly)} ${g.history[viewPly].san}`;
  }
  viewingEl.hidden = !(reviewOpen || pastLive);
  btnLive.hidden = reviewOpen;
}

function openPlayFromHere() {
  playFrom = { fen: shownFen, label: viewingTextEl.textContent ?? '' };
  openNewGame(playFrom);
}

function playerName(g: GameView, color: ColorName): string {
  const player = color === 'white' ? g.white : g.black;
  if (player === 'engine') return g.white === g.black ? `Andy (${color})` : 'Andy';
  return g.white === g.black ? capitalize(color) : 'You';
}

function capitalize(s: string) {
  return s[0].toUpperCase() + s.slice(1);
}

function renderPlayers() {
  const bottom = orientation;
  const top: ColorName = bottom === 'white' ? 'black' : 'white';
  for (const [row, color] of [[rowTop, top], [rowBottom, bottom]] as const) {
    row.querySelector('.player-name')!.textContent = game ? playerName(game, color) : '';
    row.dataset.color = color;
    row.classList.toggle('to-move', !!game && !game.result && game.turn === color);
  }
  renderClocks();
  renderMaterial();
}

function formatClock(ms: number): string {
  const total = Math.max(0, ms);
  const minutes = Math.floor(total / 60000);
  const seconds = Math.floor((total % 60000) / 1000);
  if (total < 10000) return `${minutes}:${String(seconds).padStart(2, '0')}.${Math.floor((total % 1000) / 100)}`;
  return `${minutes}:${String(seconds).padStart(2, '0')}`;
}

function renderClocks() {
  for (const row of [rowTop, rowBottom]) {
    const clockEl = row.querySelector<HTMLSpanElement>('.clock')!;
    const clock = game?.clock;
    if (!clock) {
      clockEl.hidden = true;
      continue;
    }
    const color = row.dataset.color as ColorName;
    let ms = color === 'white' ? clock.white_ms : clock.black_ms;
    if (clock.running === color) ms -= performance.now() - clockStamp;
    clockEl.hidden = false;
    clockEl.textContent = formatClock(ms);
    clockEl.classList.toggle('running', clock.running === color);
    clockEl.classList.toggle('low', ms < 20000);
  }
}

function clockLoop() {
  if (game?.clock?.running) renderClocks();
  requestAnimationFrame(clockLoop);
}
requestAnimationFrame(clockLoop);

function renderMoves() {
  movesEl.replaceChildren();
  if (!game) return;
  const history = game.history;
  const firstBlack = game.start_fen.split(' ')[1] === 'b';
  const startMove = Number(game.start_fen.split(' ')[5] ?? '1');
  let li: HTMLLIElement | null = null;
  history.forEach((ply, i) => {
    const whiteMove = firstBlack ? i % 2 === 1 : i % 2 === 0;
    if (whiteMove || li === null) {
      li = document.createElement('li');
      const n = startMove + Math.floor((i + (firstBlack ? 1 : 0)) / 2);
      li.dataset.n = `${n}.`;
      if (!whiteMove) li.append(placeholder());
      movesEl.append(li);
    }
    const span = document.createElement('span');
    span.className = 'ply';
    span.textContent = ply.san;
    const reviewed = review && i < reviewPlies ? review.moves[i] : null;
    if (reviewed) {
      span.classList.add(`cls-${reviewed.class}`);
      span.title = classLabel[reviewed.class];
      const symbol = classSymbol[reviewed.class];
      if (symbol) {
        const badge = document.createElement('span');
        badge.className = 'badge';
        badge.textContent = symbol;
        span.append(badge);
      }
    }
    const current = viewPly === null ? !reviewOpen && i === history.length - 1 : i === viewPly;
    span.classList.toggle('current', current);
    span.onclick = () => viewAt(i);
    li!.append(span);
  });
  movesEl.querySelector('.current')?.scrollIntoView({ block: 'nearest' });
}

function placeholder() {
  const span = document.createElement('span');
  span.className = 'ply empty';
  span.textContent = '…';
  return span;
}

function viewAt(ply: number | null) {
  if (!game) return;
  // In review mode every move can be selected (null = the final position);
  // otherwise selecting the last move is the live position.
  const limit = reviewOpen ? game.history.length : game.history.length - 1;
  if (ply !== null && (ply < 0 || ply >= limit)) ply = null;
  viewPly = ply;
  renderBoard();
  renderMoves();
  renderReview();
}

// ---------------------------------------------------------------- review

function moveNumber(ply: number): string {
  if (!game) return '';
  const firstBlack = game.start_fen.split(' ')[1] === 'b';
  const start = Number(game.start_fen.split(' ')[5] ?? '1');
  const n = start + Math.floor((ply + (firstBlack ? 1 : 0)) / 2);
  const white = firstBlack ? ply % 2 === 1 : ply % 2 === 0;
  return white ? `${n}.` : `${n}...`;
}

function renderReview() {
  reviewEl.hidden = !(reviewOpen && review && game);
  if (reviewEl.hidden || !review || !game) return;
  const g = game;
  const r = review;

  // Summary per side.
  reviewSummaryEl.replaceChildren();
  for (const color of ['white', 'black'] as const) {
    const s = r[color];
    const row = document.createElement('div');
    row.className = 'summary-row';
    const name = document.createElement('strong');
    name.textContent = playerName(g, color);
    const acc = document.createElement('span');
    acc.className = 'accuracy';
    acc.textContent = `${Math.round(s.accuracy)}%`;
    acc.title = 'Accuracy';
    const counts = document.createElement('span');
    counts.className = 'counts';
    for (const [cls, n] of [['blunder', s.blunders], ['mistake', s.mistakes], ['inaccuracy', s.inaccuracies]] as const) {
      const c = document.createElement('span');
      c.className = `count cls-${cls}`;
      c.textContent = `${n} ${classSymbol[cls]}`;
      c.title = `${n} × ${classLabel[cls]}`;
      counts.append(c);
    }
    row.append(name, acc, counts);
    reviewSummaryEl.append(row);
  }

  // Explanation of the selected move.
  reviewCardEl.replaceChildren();
  if (viewPly === null || viewPly >= reviewPlies) {
    const p = document.createElement('p');
    p.className = 'hint';
    const errors = r.moves.filter((m) => m.class === 'mistake' || m.class === 'blunder').length;
    p.textContent = errors
      ? `Click a move, or use ← →, to see why it was good or bad. ${errors} big ${errors === 1 ? 'error is' : 'errors are'} marked with ? and ??.`
      : 'Click a move, or use ← →, to see why it was good or bad.';
    reviewCardEl.append(p);
  } else {
    const m = r.moves[viewPly];
    const head = document.createElement('div');
    head.className = `card-head cls-${m.class}`;
    head.textContent = `${moveNumber(viewPly)} ${m.san}  ·  ${classLabel[m.class]}`;
    reviewCardEl.append(head);
    for (const line of explanation(m.class, m.facts)) {
      const p = document.createElement('p');
      p.textContent = line;
      reviewCardEl.append(p);
    }
    if (m.best) {
      const p = document.createElement('p');
      p.className = 'best';
      p.textContent = `Better: ${m.best.san[0]}`;
      if (m.best.san.length > 1) p.title = m.best.san.join(' ');
      reviewCardEl.append(p);
    }
    const after = document.createElement('p');
    after.className = 'standing';
    after.textContent = `After ${m.san}: ${standing(m.white_win, m.eval)}`;
    reviewCardEl.append(after);
  }

  renderGraph(r);
}

/** White's winning chances over the game; click to jump to a move. */
function renderGraph(r: GameReview) {
  const W = 300;
  const H = 70;
  const values = [r.start_white_win, ...r.moves.map((m) => m.white_win)];
  const n = Math.max(1, values.length - 1);
  const x = (i: number) => (i / n) * W;
  const y = (v: number) => H - (v / 100) * H;
  const line = values.map((v, i) => `${x(i).toFixed(1)},${y(v).toFixed(1)}`).join(' ');
  const svgNs = 'http://www.w3.org/2000/svg';
  const el = (tag: string, attrs: Record<string, string>) => {
    const e = document.createElementNS(svgNs, tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    return e;
  };
  reviewGraphEl.replaceChildren(
    el('rect', { x: '0', y: '0', width: String(W), height: String(H), class: 'graph-black' }),
    el('polygon', { points: `0,${H} ${line} ${W},${H}`, class: 'graph-white' }),
    el('line', { x1: '0', y1: String(H / 2), x2: String(W), y2: String(H / 2), class: 'graph-mid' }),
  );
  r.moves.forEach((m, i) => {
    if (m.class === 'mistake' || m.class === 'blunder' || m.class === 'inaccuracy') {
      reviewGraphEl.append(el('circle', { cx: x(i + 1).toFixed(1), cy: y(m.white_win).toFixed(1), r: '2.6', class: `dot cls-${m.class}` }));
    }
  });
  if (viewPly !== null && viewPly < r.moves.length) {
    const cx = x(viewPly + 1).toFixed(1);
    reviewGraphEl.append(el('line', { x1: cx, y1: '0', x2: cx, y2: String(H), class: 'graph-cursor' }));
  }
  reviewGraphEl.onclick = (e) => {
    const box = reviewGraphEl.getBoundingClientRect();
    const i = Math.round(((e.clientX - box.left) / box.width) * n) - 1;
    viewAt(Math.max(0, Math.min(r.moves.length - 1, i)));
  };
}

function toggleReview() {
  if (!game || reviewing) return;
  if (review && reviewPlies === game.history.length) {
    reviewOpen = !reviewOpen;
    viewPly = null;
    renderAll();
  } else {
    send({ type: 'review' });
  }
}

function renderAll() {
  renderPlayers();
  renderBoard();
  renderGameInfo();
  renderMoves();
  renderBanner();
  renderControls();
  renderEval();
  renderReview();
}

const reasonText: Record<Reason, string> = {
  checkmate: 'by checkmate',
  stalemate: 'Stalemate',
  insufficient_material: 'Insufficient material',
  threefold_repetition: 'Threefold repetition',
  fifty_move_rule: 'Fifty-move rule',
  timeout: 'on time',
  timeout_vs_insufficient_material: 'Time out vs insufficient material',
  resignation: 'by resignation',
};

function renderBanner() {
  const result = game?.result;
  if (!game || !result || reviewOpen) {
    bannerEl.hidden = true;
    return;
  }
  let title: string;
  let detail: string;
  if (result.winner) {
    const name = playerName(game, result.winner);
    title = name === 'You' ? 'You win' : `${name} wins`;
    detail = reasonText[result.reason];
  } else {
    title = 'Draw';
    detail = reasonText[result.reason];
  }
  const score = result.winner === 'white' ? '1–0' : result.winner === 'black' ? '0–1' : '½–½';
  bannerEl.innerHTML = '';
  const h = document.createElement('strong');
  h.textContent = title;
  const p = document.createElement('span');
  p.textContent = `${detail} · ${score}`;
  bannerEl.append(h, p);
  bannerEl.hidden = false;
}

function renderControls() {
  const playing = !!game && !game.result;
  const anyHuman = !!game && (game.white === 'human' || game.black === 'human');
  btnMoveNow.hidden = !thinking;
  btnTakeback.disabled = !canTakeback || !anyHuman;
  btnTakeback.title = game?.clock ? 'No takebacks in timed games' : 'Take back';
  btnResign.disabled = !playing || !anyHuman;
  chkEval.checked = evalBarOn;
  evalEl.hidden = !evalBarOn || reviewOpen;
  if (!thinking) thinkingEl.textContent = '';
  const moves = game?.history.length ?? 0;
  btnReview.disabled = !game || moves === 0 || reviewing;
  btnReview.textContent = reviewing
    ? `Analyzing… ${reviewProgress}`
    : reviewOpen
      ? 'Back to game'
      : 'Review game';
  btnReview.classList.toggle('accent', !!game?.result && !reviewOpen && !reviewing);
  btnSaved.hidden = !savedGame;
  const clocksWaiting = !!game?.clock && !game.clock.running && !game.result && game.history.length === 0;
  statusEl.textContent = !game
    ? 'Start a new game'
    : reviewOpen
      ? 'Game review'
      : game.result
        ? 'Game over'
        : thinking
          ? 'Andy is thinking…'
          : `${capitalize(game.turn)} to move${clocksWaiting ? ' · the clocks start with the first move' : ''}${pondering ? ' · Andy is pondering' : ''}`;
}

// ---------------------------------------------------------------- eval bar

function formatScore(score: Score): string {
  if (score.kind === 'mate') return score.value === 0 ? '#' : `${score.value > 0 ? '' : '−'}M${Math.abs(score.value)}`;
  const pawns = score.value / 100;
  return `${pawns > 0 ? '+' : pawns < 0 ? '−' : ''}${Math.abs(pawns).toFixed(1)}`;
}

/** White's winning chances in [0, 1], using Lichess's logistic mapping. */
function whiteShare(score: Score): number {
  if (score.kind === 'mate') return score.value > 0 ? 1 : score.value < 0 ? 0 : 0.5;
  const chances = 2 / (1 + Math.exp(-0.00368208 * score.value)) - 1;
  return 0.5 + chances / 2;
}

function renderEval() {
  evalEl.classList.toggle('flipped', orientation === 'black');
  const result = game?.result;
  let share = 0.5;
  let label = '';
  if (result) {
    share = result.winner === 'white' ? 1 : result.winner === 'black' ? 0 : 0.5;
    label = result.winner === 'white' ? '1–0' : result.winner === 'black' ? '0–1' : '½';
  } else if (lastEval) {
    share = whiteShare(lastEval);
    label = formatScore(lastEval);
  }
  evalFill.style.height = `${(share * 100).toFixed(1)}%`;
  evalLabel.textContent = label;
  evalLabel.classList.toggle('on-white', share >= 0.5);
}

// ---------------------------------------------------------------- connection

let socket: WebSocket | null = null;

/** Identifies this browser's game on the server, so a reload resumes it. */
const CLIENT_ID = (() => {
  const key = 'andy.client';
  try {
    const saved = localStorage.getItem(key);
    if (saved && /^[A-Za-z0-9-]{8,64}$/.test(saved)) return saved;
  } catch {
    /* storage unavailable: a fresh id per page load */
  }
  // getRandomValues works on plain-http LAN addresses (randomUUID does not).
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  const id = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
  try {
    localStorage.setItem(key, id);
  } catch {
    /* ignore */
  }
  return id;
})();

function connect() {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  const ws = new WebSocket(`${proto}://${location.host}/ws?client=${CLIENT_ID}`);
  socket = ws;
  ws.onopen = () => toast('');
  ws.onmessage = (e) => handle(JSON.parse(e.data) as ServerMsg);
  ws.onclose = () => {
    toast('Disconnected from Andy, reconnecting…', 0);
    setTimeout(connect, 1000);
  };
}

function send(msg: ClientMsg) {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(msg));
}

let firstState = true;

function handle(msg: ServerMsg) {
  switch (msg.type) {
    case 'state': {
      if (msg.protocol !== PROTOCOL_VERSION) {
        showOutdated();
        return;
      }
      const previousPlies = game?.history.length ?? -1;
      const newGame = !game || !msg.game || msg.game.start_fen !== game.start_fen || msg.game.history.length < previousPlies - 2;
      game = msg.game;
      evalBarOn = msg.eval_bar;
      thinking = msg.thinking;
      pondering = msg.pondering;
      canTakeback = msg.can_takeback;
      reviewing = msg.reviewing;
      savedGame = msg.saved;
      clockStamp = performance.now();
      if (game && game.history.length !== previousPlies) viewPly = null;
      if (newGame && game) {
        orientation = humanColor(game) ?? 'white';
        lastEval = null;
      }
      if (game?.history.length === 0) lastEval = null;
      // A review only stays valid while its moves are still the game's moves.
      if (!game || newGame || game.history.length < reviewPlies) {
        review = null;
        reviewPlies = 0;
        reviewOpen = false;
      }
      if (reviewOpen && game && game.history.length !== reviewPlies) reviewOpen = false;
      renderAll();
      if (firstState && !game) openNewGame();
      firstState = false;
      break;
    }
    case 'thinking': {
      if (msg.color !== thinking) return;
      const score = msg.score ? formatScore(msg.score) : '';
      const nps = msg.nps >= 1e6 ? `${(msg.nps / 1e6).toFixed(1)}M nps` : `${Math.round(msg.nps / 1000)}k nps`;
      thinkingEl.textContent = `Andy · depth ${msg.depth} · ${score} · ${nps} — ${msg.pv.join(' ')}`;
      break;
    }
    case 'eval':
      lastEval = msg.score;
      evalEl.title = `Depth ${msg.depth}: ${msg.pv.join(' ')}`;
      renderEval();
      break;
    case 'review_progress':
      reviewProgress = `${msg.done}/${msg.total}`;
      renderControls();
      break;
    case 'review':
      if (!game || msg.start_fen !== game.start_fen || msg.plies > game.history.length) return;
      review = msg.review;
      reviewPlies = msg.plies;
      reviewProgress = '';
      if (msg.plies === game.history.length) {
        reviewOpen = true;
        viewPly = null;
      }
      renderAll();
      break;
    case 'error':
      toast(msg.message);
      renderBoard();
      break;
  }
}

/** The page and the running server come from different builds. */
function showOutdated() {
  if (document.getElementById('outdated')) return;
  const note = document.createElement('div');
  note.id = 'outdated';
  note.className = 'outdated';
  const title = document.createElement('strong');
  title.textContent = 'Andy was updated';
  const text = document.createElement('p');
  text.textContent =
    'The Andy program that is running is older than this page. Close the Andy window, start Andy again (double-click play.cmd), then reload this page.';
  note.append(title, text);
  document.body.append(note);
}

let toastTimer = 0;
function toast(text: string, ms = 3500) {
  clearTimeout(toastTimer);
  toastEl.textContent = text;
  toastEl.hidden = !text;
  if (text && ms) toastTimer = window.setTimeout(() => (toastEl.hidden = true), ms);
}

// ---------------------------------------------------------------- new game dialog

const SETTINGS_KEY = 'andy.newgame';

function loadSettings() {
  try {
    const saved = JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? 'null') as Record<string, string> | null;
    if (!saved) return;
    for (const [name, value] of Object.entries(saved)) {
      const field = formNew.elements.namedItem(name);
      if (field instanceof RadioNodeList) field.value = value;
      else if (field instanceof HTMLInputElement && field.type === 'checkbox') field.checked = value === 'true';
      else if (field instanceof HTMLInputElement || field instanceof HTMLSelectElement) field.value = value;
    }
  } catch {
    /* storage unavailable or corrupt: keep defaults */
  }
}

function saveSettings() {
  const data: Record<string, string> = {};
  for (const el of Array.from(formNew.elements)) {
    if (!(el instanceof HTMLInputElement || el instanceof HTMLSelectElement) || !el.name) continue;
    if (el instanceof HTMLInputElement && el.type === 'radio') {
      if (el.checked) data[el.name] = el.value;
    } else if (el instanceof HTMLInputElement && el.type === 'checkbox') data[el.name] = String(el.checked);
    else data[el.name] = el.value;
  }
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(data));
  } catch {
    /* ignore */
  }
}

function field(name: string): string {
  const el = formNew.elements.namedItem(name);
  return el instanceof RadioNodeList || el instanceof HTMLInputElement || el instanceof HTMLSelectElement ? el.value : '';
}

function syncDialog() {
  const mode = field('mode');
  $<HTMLFieldSetElement>('fs-side').hidden = mode !== 'engine';
  const timed = field('time') === 'timed';
  $<HTMLDivElement>('opt-timed').hidden = !timed;
  $<HTMLDivElement>('opt-endless').hidden = timed;
  $<HTMLSpanElement>('custom-time').hidden = field('preset') !== 'custom';
}

formNew.addEventListener('change', (e) => {
  const target = e.target as HTMLInputElement;
  // Sensible eval-bar default whenever the opponent or time mode changes.
  if (target.name === 'time' || target.name === 'mode') {
    const evalBox = formNew.elements.namedItem('evalbar') as HTMLInputElement;
    evalBox.checked = !(field('time') === 'timed' && field('mode') !== 'human');
  }
  syncDialog();
});

/** Opens the new-game dialog, optionally starting from a chosen position. */
function openNewGame(from: { fen: string; label: string } | null = null) {
  playFrom = from;
  loadSettings();
  ngTitle.textContent = from ? 'Play from this position' : 'New game';
  ngContext.hidden = !from;
  if (from) {
    const toMove = from.fen.split(' ')[1] === 'b' ? 'black' : 'white';
    ngContext.textContent = `${from.label}: ${capitalize(toMove)} to move. The game you are on is kept; you can go back to it.`;
    // Default to playing the side to move.
    (formNew.elements.namedItem('side') as RadioNodeList).value = toMove;
  }
  syncDialog();
  dlgNew.showModal();
}

dlgNew.addEventListener('close', () => {
  if (dlgNew.returnValue !== 'start') return;
  saveSettings();
  const mode = field('mode');
  let side = field('side') as ColorName | 'random';
  if (side === 'random') side = Math.random() < 0.5 ? 'white' : 'black';
  const config: GameConfig = {
    white: mode === 'selfplay' || (mode === 'engine' && side === 'black') ? 'engine' : 'human',
    black: mode === 'selfplay' || (mode === 'engine' && side === 'white') ? 'engine' : 'human',
    time: { kind: 'endless', think_ms: Number(field('think')) },
  };
  if (field('time') === 'timed') {
    let minutes: number;
    let increment: number;
    if (field('preset') === 'custom') {
      minutes = Number(field('minutes')) || 10;
      increment = Number(field('increment')) || 0;
    } else {
      [minutes, increment] = field('preset').split('+').map(Number);
    }
    config.time = { kind: 'timed', base_ms: Math.round(minutes * 60000), increment_ms: increment * 1000 };
  }
  const evalBox = formNew.elements.namedItem('evalbar') as HTMLInputElement;
  const from = playFrom;
  if (from) config.fen = from.fen;
  playFrom = null;
  game = null; // treat the next state as a new game (orientation, eval reset)
  send({ type: 'eval_bar', enabled: evalBox.checked });
  send({ type: 'new_game', config, keep_current: !!from });
});

// ---------------------------------------------------------------- controls

$<HTMLButtonElement>('btn-new').onclick = () => openNewGame();
btnReview.onclick = toggleReview;
btnPlayHere.onclick = openPlayFromHere;
btnLive.onclick = () => viewAt(null);
btnSaved.onclick = () => {
  game = null; // the restored game is a different game: reset orientation and eval
  send({ type: 'return_to_saved' });
};
$<HTMLButtonElement>('btn-flip').onclick = flip;
btnMoveNow.onclick = () => send({ type: 'move_now' });
btnTakeback.onclick = () => send({ type: 'takeback' });
btnResign.onclick = () => {
  if (confirm('Resign this game?')) send({ type: 'resign' });
};
chkEval.onchange = () => send({ type: 'eval_bar', enabled: chkEval.checked });

function flip() {
  orientation = orientation === 'white' ? 'black' : 'white';
  renderBoard();
  renderPlayers();
  renderEval();
}

document.addEventListener('keydown', (e) => {
  if (dlgNew.open || e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
  if (!game) return;
  // Live view: "current" is the last move. Review: null is the final position,
  // one step past the last move.
  const current = viewPly ?? (reviewOpen ? game.history.length : game.history.length - 1);
  if (e.key === 'ArrowLeft') viewAt(Math.max(0, current - 1));
  else if (e.key === 'ArrowRight') viewAt(current + 1);
  else if (e.key === 'f' || e.key === 'F') flip();
  else if (e.key === 'Escape' && reviewOpen) toggleReview();
  else return;
  e.preventDefault();
});

renderControls();
connect();
