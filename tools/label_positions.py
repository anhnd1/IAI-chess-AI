"""Label training positions with a strong engine's win/draw/loss estimate.

Reads `fen;...` lines and appends `;<expected score>;<cp>` to each, both from
White's point of view: the expected score is W + D/2 from the engine's WDL model
(UCI_ShowWDL), cp its centipawn score (mates clamped to +-10000). Runs one
single-threaded engine per worker. The output can be extended later: lines already
written are skipped, so an interrupted run resumes where it stopped.

A development tool: the labels only train Andy's evaluation weights; Andy never
runs the labeling engine. Requires `pip install chess`.

    python tools/label_positions.py quiet.txt labeled.txt \
        --engine D:/tools/stockfish/stockfish.exe --depth 10 --workers 10
"""

import argparse
import multiprocessing as mp
import os
import sys
import time

import chess
import chess.engine

_engine = None
_limit = None


def init_worker(engine_path, depth):
    global _engine, _limit
    _engine = chess.engine.SimpleEngine.popen_uci(engine_path)
    _engine.configure({"Threads": 1, "Hash": 16, "UCI_ShowWDL": True})
    _limit = chess.engine.Limit(depth=depth)


def label(line):
    fen = line.split(";", 1)[0]
    board = chess.Board(fen)
    info = _engine.analyse(board, _limit)
    wdl = info["wdl"].white()
    expected = (wdl.wins + wdl.draws / 2) / (wdl.wins + wdl.draws + wdl.losses)
    cp = info["score"].white().score(mate_score=10000)
    return f"{line};{expected:.4f};{cp}\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("input")
    ap.add_argument("out")
    ap.add_argument("--engine", required=True)
    ap.add_argument("--depth", type=int, default=10)
    ap.add_argument("--workers", type=int, default=max(1, (os.cpu_count() or 2) - 2))
    ap.add_argument("--limit", type=int, default=0, help="label at most this many positions (0 = all)")
    args = ap.parse_args()

    with open(args.input, encoding="utf-8") as f:
        lines = [line.rstrip("\n") for line in f if line.strip()]
    done = 0
    if os.path.exists(args.out):
        with open(args.out, encoding="utf-8") as f:
            done = sum(1 for _ in f)
    todo = lines[done:]
    if args.limit:
        todo = todo[: max(0, args.limit - done)]
    print(f"{len(lines)} positions, {done} already labeled, {len(todo)} to go", flush=True)

    start = time.monotonic()
    with open(args.out, "a", encoding="utf-8", newline="\n") as out, mp.Pool(
        args.workers, initializer=init_worker, initargs=(args.engine, args.depth)
    ) as pool:
        # imap keeps the input order, so the output can be resumed by line count.
        for i, result in enumerate(pool.imap(label, todo, chunksize=64), start=1):
            out.write(result)
            if i % 20_000 == 0:
                out.flush()
                rate = i / (time.monotonic() - start)
                left = (len(todo) - i) / rate
                print(f"{done + i} labeled, {rate:.0f}/s, ~{left / 60:.0f} min left", flush=True)
    print(f"done: {done + len(todo)} labeled", flush=True)


if __name__ == "__main__":
    sys.exit(main())
