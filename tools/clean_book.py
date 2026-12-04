"""Remove unsound moves from a Polyglot opening book, checked by a strong UCI engine.

Walks the book from the start position, following book moves that were played often
enough, up to a maximum ply. In every position it reaches, each book move with enough
games is compared with the engine's best move; a book move more than `--max-loss`
centipawns worse is dropped. Moves played too rarely are dropped as noise. Positions
the walk does not reach are left out, so the engine plays by search there.

The output keeps the original weights of the kept moves, so variety is preserved among
sound moves. This is a development tool: the analysis engine is only used here, never
by Andy or the app. Requires `pip install chess`.

    python tools/clean_book.py --engine D:/tools/stockfish/stockfish.exe \
        assets/books/final-book.bin assets/books/andy-book.bin
"""

import argparse
import json
import os
import struct
import sys
import time
from collections import deque

import chess
import chess.engine
import chess.polyglot

ENTRY = struct.Struct(">QHHI")


def book_moves(reader, board):
    """Book entries for `board`, merged by move (some books repeat a move)."""
    merged = {}
    for e in reader.find_all(board):
        if e.move in merged:
            prev = merged[e.move]
            merged[e.move] = prev._replace(weight=prev.weight + e.weight)
        else:
            merged[e.move] = e
    return list(merged.values())


def walk(reader, max_ply, min_move, min_position):
    """Breadth-first walk over well-known book positions. Returns
    {key: (fen, ply, [entries with enough games])}."""
    seen = {}
    queue = deque([(chess.Board(), 0)])
    while queue:
        board, ply = queue.popleft()
        key = chess.polyglot.zobrist_hash(board)
        if key in seen or ply >= max_ply:
            continue
        entries = book_moves(reader, board)
        total = sum(e.weight for e in entries)
        if total < min_position:
            continue
        known = [e for e in entries if e.weight >= min_move]
        if not known:
            continue
        seen[key] = (board.fen(), ply, known)
        for e in known:
            child = board.copy(stack=False)
            child.push(e.move)
            queue.append((child, ply + 1))
    return seen


def score_cp(info, turn):
    """Centipawns from the side to move's view; mates map to ±(100000 - distance)."""
    return info["score"].pov(turn).score(mate_score=100000)


def analyse(engine, board, moves, limit):
    """Engine score of the best move overall and of each move in `moves`."""
    best = engine.analyse(board, limit)
    best_cp = score_cp(best, board.turn)
    best_move = best["pv"][0] if best.get("pv") else None
    infos = engine.analyse(board, limit, multipv=len(moves), root_moves=moves)
    per_move = {}
    for info in infos:
        if info.get("pv"):
            per_move[info["pv"][0]] = score_cp(info, board.turn)
    # A restricted search can find the best move a little better than the free one.
    best_cp = max([best_cp, *per_move.values()])
    return best_cp, best_move, per_move


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("book")
    ap.add_argument("out", nargs="?")
    ap.add_argument("--engine", help="UCI engine used to check the moves")
    ap.add_argument("--max-ply", type=int, default=20, help="deepest position to keep (plies)")
    ap.add_argument("--min-move", type=int, default=10, help="minimum weight of a book move")
    ap.add_argument("--min-position", type=int, default=40, help="minimum total weight of a position")
    ap.add_argument("--max-loss", type=int, default=70, help="drop moves this many cp worse than best")
    ap.add_argument("--min-score", type=int, default=-100,
                    help="drop moves that leave the mover worse than this (cp, mover's view)")
    ap.add_argument("--nodes", type=int, default=3_000_000, help="engine nodes per analysis")
    ap.add_argument("--threads", type=int, default=max(1, (os.cpu_count() or 2) - 2))
    ap.add_argument("--hash", type=int, default=1024)
    ap.add_argument("--cache", help="JSON file caching analyses, so runs can resume")
    ap.add_argument("--report", help="write every dropped move here (one per line)")
    ap.add_argument("--count", action="store_true", help="only count the positions to analyse")
    args = ap.parse_args()

    with chess.polyglot.open_reader(args.book) as reader:
        positions = walk(reader, args.max_ply, args.min_move, args.min_position)
    moves_total = sum(len(p[2]) for p in positions.values())
    print(f"{len(positions)} positions, {moves_total} book moves to check", flush=True)
    if args.count:
        return
    if not args.engine or not args.out:
        ap.error("--engine and an output file are required (or use --count)")

    cache = {}
    if args.cache and os.path.exists(args.cache):
        with open(args.cache) as f:
            cache = json.load(f)

    engine = chess.engine.SimpleEngine.popen_uci(args.engine)
    engine.configure({"Threads": args.threads, "Hash": args.hash})
    limit = chess.engine.Limit(nodes=args.nodes)
    kept, dropped = [], []
    start = time.monotonic()
    try:
        for i, (key, (fen, ply, entries)) in enumerate(sorted(positions.items(), key=lambda kv: kv[1][1])):
            board = chess.Board(fen)
            moves = [e.move for e in entries]
            ck = f"{fen}|{args.nodes}|{' '.join(sorted(m.uci() for m in moves))}"
            if ck in cache:
                best_cp, best_uci, per = cache[ck]
            else:
                best_cp, best_move, per_move = analyse(engine, board, moves, limit)
                best_uci = best_move.uci() if best_move else None
                per = {m.uci(): cp for m, cp in per_move.items()}
                cache[ck] = (best_cp, best_uci, per)
                if args.cache and i % 25 == 0:
                    with open(args.cache, "w") as f:
                        json.dump(cache, f)
            for e in entries:
                cp = per.get(e.move.uci())
                loss = None if cp is None else best_cp - cp
                if loss is not None and loss <= args.max_loss and cp >= args.min_score:
                    kept.append(e)
                else:
                    san = board.san(e.move)
                    dropped.append((ply, fen, san, e.weight, loss, best_uci, cp))
            if i % 50 == 0:
                rate = (i + 1) / max(time.monotonic() - start, 1e-9)
                left = (len(positions) - i - 1) / rate
                print(f"  {i + 1}/{len(positions)} positions, kept {len(kept)}, dropped {len(dropped)}, "
                      f"~{left / 60:.0f} min left", flush=True)
    finally:
        engine.quit()
        if args.cache:
            with open(args.cache, "w") as f:
                json.dump(cache, f)

    kept.sort(key=lambda e: (e.key, -e.weight))
    with open(args.out, "wb") as f:
        for e in kept:
            f.write(ENTRY.pack(e.key, e.raw_move, min(e.weight, 0xFFFF), e.learn))
    print(f"wrote {len(kept)} entries to {args.out}; dropped {len(dropped)} moves")
    if args.report:
        with open(args.report, "w", encoding="utf-8") as f:
            for ply, fen, san, weight, loss, best, cp in sorted(dropped, key=lambda d: (d[0], d[1])):
                why = "no score" if loss is None else f"score {cp:+}, -{loss} cp vs best {best}"
                f.write(f"ply {ply:2}  {san:7} weight {weight:5}  {why}  {fen}\n")


if __name__ == "__main__":
    sys.exit(main())
