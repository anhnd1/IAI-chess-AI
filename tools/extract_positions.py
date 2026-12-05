"""Sample training positions from Lichess games (.parquet, .pgn.zst or .pgn).

Keeps rated non-bullet games that ended normally, with an average rating of at
least --min-elo, and samples a few positions from each game (not from the opening
plies, never in check, never game over). Output, one position per line:

    <fen>;<result from White's view: 1, 0.5 or 0>;<average rating>;<ply>

Parquet input is the Lichess Elite Database as published on Hugging Face
(nuriyev/lichess-elite, CC0); its row groups are processed in parallel. PGN input
is any Lichess database file (CC0), streamed.
Requires `pip install chess pyarrow zstandard`.

    python tools/extract_positions.py train-00000.parquet positions.txt --min-elo 2400
"""

import argparse
import io
import multiprocessing as mp
import random
import sys
import time

import chess
import chess.pgn

RESULT = {"1-0": "1", "0-1": "0", "1/2-1/2": "0.5"}
SLOW_ENOUGH = ("Blitz", "Rapid", "Classical", "Correspondence")


def keep(event, result, termination, elo, min_elo):
    return (
        result in RESULT
        and "Rated" in event
        and any(kind in event for kind in SLOW_ENOUGH)
        and termination == "Normal"
        and elo >= min_elo
    )


def sample_positions(movetext, result, elo, rng, per_game, min_ply):
    """Up to `per_game` output lines from one game's movetext."""
    game = chess.pgn.read_game(io.StringIO(movetext))
    if game is None or game.errors:
        return []
    boards = []
    board = game.board()
    for ply, move in enumerate(game.mainline_moves(), start=1):
        board.push(move)
        if ply >= min_ply and not board.is_check() and not board.is_game_over():
            boards.append((ply, board.fen()))
    picked = rng.sample(boards, min(per_game, len(boards)))
    return [f"{fen};{RESULT[result]};{elo};{ply}\n" for ply, fen in picked]


def parquet_row_group(task):
    path, group, min_elo, per_game, min_ply, seed = task
    import pyarrow.parquet as pq

    columns = ["event", "result", "whiteelo", "blackelo", "termination", "moves"]
    table = pq.ParquetFile(path).read_row_group(group, columns=columns)
    rng = random.Random(seed * 1_000_003 + group)
    lines, games = [], 0
    for row in table.to_pylist():
        elo = (row["whiteelo"] + row["blackelo"]) // 2
        if not keep(row["event"], row["result"], row["termination"], elo, min_elo):
            continue
        out = sample_positions(row["moves"], row["result"], elo, rng, per_game, min_ply)
        if out:
            games += 1
            lines.extend(out)
    return group, games, lines


def split_pgn(lines):
    """Yields (headers, movetext) per game of a Lichess PGN stream."""
    headers, movetext = {}, []
    for line in lines:
        line = line.strip().lstrip("﻿")
        if line.startswith("["):
            if movetext:
                yield headers, " ".join(movetext)
                headers, movetext = {}, []
            key, _, rest = line[1:].partition(" ")
            headers[key] = rest.rstrip("]").strip('"')
        elif line:
            movetext.append(line)
    if movetext:
        yield headers, " ".join(movetext)


def run_pgn(args, out):
    raw = open(args.input, "rb")
    if args.input.endswith(".zst"):
        import zstandard

        raw = zstandard.ZstdDecompressor().stream_reader(raw, read_size=1 << 20)
    rng = random.Random(args.seed)
    games = 0
    for headers, movetext in split_pgn(io.TextIOWrapper(raw, encoding="utf-8", errors="replace")):
        try:
            elo = (int(headers.get("WhiteElo", "0")) + int(headers.get("BlackElo", "0"))) // 2
        except ValueError:
            continue
        result = headers.get("Result", "*")
        if not keep(headers.get("Event", ""), result, headers.get("Termination", ""), elo, args.min_elo):
            continue
        lines = sample_positions(movetext, result, elo, rng, args.per_game, args.min_ply)
        if lines:
            out.writelines(lines)
            games += 1
            if games >= args.games:
                break
    return games


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("input")
    ap.add_argument("out")
    ap.add_argument("--min-elo", type=int, default=2400, help="minimum average rating")
    ap.add_argument("--per-game", type=int, default=6, help="positions per game")
    ap.add_argument("--min-ply", type=int, default=10, help="skip the opening plies")
    ap.add_argument("--games", type=int, default=10**9, help="PGN input: stop after this many games")
    ap.add_argument("--workers", type=int, default=max(1, (mp.cpu_count() or 2) - 2))
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()

    start = time.monotonic()
    games = positions = 0
    with open(args.out, "w", encoding="utf-8", newline="\n") as out:
        if args.input.endswith(".parquet"):
            import pyarrow.parquet as pq

            groups = pq.ParquetFile(args.input).num_row_groups
            tasks = [(args.input, g, args.min_elo, args.per_game, args.min_ply, args.seed) for g in range(groups)]
            with mp.Pool(args.workers) as pool:
                # imap keeps the output in row-group order, so runs are reproducible.
                for group, n, lines in pool.imap(parquet_row_group, tasks):
                    out.writelines(lines)
                    games += n
                    positions += len(lines)
                    print(f"row group {group + 1}/{groups}: {games} games, {positions} positions, "
                          f"{time.monotonic() - start:.0f}s", flush=True)
        else:
            games = run_pgn(args, out)
    print(f"done: {games} games, {positions or 'see file'} positions", flush=True)


if __name__ == "__main__":
    sys.exit(main())
