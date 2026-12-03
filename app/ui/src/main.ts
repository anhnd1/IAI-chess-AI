import { Chessground } from 'chessground';
import type { Api } from 'chessground/api';
import type { Key } from 'chessground/types';
import 'chessground/assets/chessground.base.css';
import 'chessground/assets/chessground.brown.css';
import 'chessground/assets/chessground.cburnett.css';
import './style.css';
import type { ClientMsg, ColorName, GameConfig, GameView, Reason, Score, ServerMsg } from './protocol';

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
  if (!game) {
    cg.set({ fen: 'start', lastMove: undefined, check: false, movable: { color: undefined, dests: new Map() } });
    return;
  }
  const g = game;
  const live = viewPly === null || viewPly === g.history.length - 1;
  if (!live && viewPly !== null) {
    const ply = g.history[viewPly];
    cg.set({
      fen: ply.fen,
      orientation,
      lastMove: [ply.uci.slice(0, 2), ply.uci.slice(2, 4)] as Key[],
      check: false,
      movable: { color: undefined, dests: new Map() },
    });
    return;
  }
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

// ---------------------------------------------------------------- side panel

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
    const current = viewPly === null ? i === history.length - 1 : i === viewPly;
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
  if (ply !== null && (ply < 0 || ply >= game.history.length - 1)) ply = null;
  viewPly = ply;
  renderBoard();
  renderMoves();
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
  if (!game || !result) {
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
  evalEl.hidden = !evalBarOn;
  if (!thinking) thinkingEl.textContent = '';
  statusEl.textContent = !game
    ? ''
    : game.result
      ? 'Game over'
      : thinking
        ? 'Andy is thinking…'
        : `${capitalize(game.turn)} to move${pondering ? ' · Andy is pondering' : ''}`;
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

function connect() {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  const ws = new WebSocket(`${proto}://${location.host}/ws`);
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
      const previousPlies = game?.history.length ?? -1;
      const newGame = !game || !msg.game || msg.game.start_fen !== game.start_fen || msg.game.history.length < previousPlies - 2;
      game = msg.game;
      evalBarOn = msg.eval_bar;
      thinking = msg.thinking;
      pondering = msg.pondering;
      canTakeback = msg.can_takeback;
      clockStamp = performance.now();
      if (game && game.history.length !== previousPlies) viewPly = null;
      if (newGame && game) {
        orientation = humanColor(game) ?? 'white';
        lastEval = null;
      }
      if (game?.history.length === 0) lastEval = null;
      renderBoard();
      renderPlayers();
      renderMoves();
      renderBanner();
      renderControls();
      renderEval();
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
    case 'error':
      toast(msg.message);
      renderBoard();
      break;
  }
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
  $<HTMLLabelElement>('opt-ponder').hidden = mode !== 'engine';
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

function openNewGame() {
  loadSettings();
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
    ponder: mode === 'engine' && (formNew.elements.namedItem('ponder') as HTMLInputElement).checked,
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
  game = null; // treat the next state as a new game (orientation, eval reset)
  send({ type: 'eval_bar', enabled: evalBox.checked });
  send({ type: 'new_game', config });
});

// ---------------------------------------------------------------- controls

$<HTMLButtonElement>('btn-new').onclick = openNewGame;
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
  const last = game.history.length - 1;
  const current = viewPly ?? last;
  if (e.key === 'ArrowLeft') viewAt(Math.max(-1, current - 1) === -1 ? 0 : current - 1);
  else if (e.key === 'ArrowRight') viewAt(current + 1);
  else if (e.key === 'f' || e.key === 'F') flip();
  else return;
  e.preventDefault();
});

renderControls();
connect();
