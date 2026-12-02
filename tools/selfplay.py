"""Self-play stress test: Andy vs Andy over UCI with real clocks.

Checks that the engine never plays an illegal move, never crashes, and never loses
on time. Requires `pip install chess`.

    python tools/selfplay.py --engine target/release/andy.exe --games 20 --tc 10+0.1
"""

import argparse
import os
import sys
import time

import chess
import chess.engine
import chess.pgn


def play_game(engine_path, base, inc, overhead_ms):
    engines = [chess.engine.SimpleEngine.popen_uci(engine_path) for _ in range(2)]
    try:
        for e in engines:
            e.configure({"Move Overhead": overhead_ms})
        board = chess.Board()
        clocks = {chess.WHITE: base, chess.BLACK: base}
        while not board.is_game_over(claim_draw=True):
            engine = engines[0] if board.turn == chess.WHITE else engines[1]
            limit = chess.engine.Limit(
                white_clock=clocks[chess.WHITE],
                black_clock=clocks[chess.BLACK],
                white_inc=inc,
                black_inc=inc,
            )
            start = time.perf_counter()
            result = engine.play(board, limit)  # raises on illegal moves
            used = time.perf_counter() - start
            clocks[board.turn] -= used
            if clocks[board.turn] < 0:
                side = "white" if board.turn == chess.WHITE else "black"
                return board, f"{side} lost on time ({used * 1000:.0f} ms on the last move)"
            clocks[board.turn] += inc
            board.push(result.move)
        outcome = board.outcome(claim_draw=True)
        return board, f"{board.result(claim_draw=True)} ({outcome.termination.name.lower()})"
    finally:
        for e in engines:
            e.quit()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--engine", required=True)
    parser.add_argument("--games", type=int, default=10)
    parser.add_argument("--tc", default="10+0.1", help="base+increment in seconds")
    parser.add_argument("--overhead", type=int, default=50, help="Move Overhead (ms)")
    args = parser.parse_args()
    args.engine = os.path.abspath(args.engine)
    base, inc = (float(x) for x in args.tc.split("+"))

    failures = 0
    for i in range(1, args.games + 1):
        try:
            board, result = play_game(args.engine, base, inc, args.overhead)
        except chess.engine.EngineError as e:
            failures += 1
            print(f"game {i}: ENGINE ERROR {e}")
            continue
        if "time" in result:
            failures += 1
        opening = " ".join(m.uci() for m in board.move_stack[:6])
        print(f"game {i}: {result}, {len(board.move_stack)} plies, opening {opening}")
    print(f"{args.games} games, {failures} failures")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
