//! Checks on the shipped opening book.

use andy_engine::{Book, Position};

fn book() -> Book {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/books/andy-book.bin"
    );
    Book::open(path).expect("assets/books/andy-book.bin is missing")
}

fn after(moves: &str) -> Position {
    let mut pos = Position::startpos();
    for m in moves.split_whitespace() {
        pos.play_uci(m).unwrap();
    }
    pos
}

fn book_moves(book: &Book, pos: &Position) -> Vec<String> {
    book.moves(pos)
        .iter()
        .map(|(m, _)| {
            m.to_uci(andy_engine::shakmaty::CastlingMode::Standard)
                .to_string()
        })
        .collect()
}

#[test]
fn unsound_gambit_reply_is_not_in_the_book() {
    // 1.e4 Nf6 2.Nc3 e5 3.f4 d5 4.d3 exf4: the old book's only move here was 5.e5?,
    // from a handful of games. The cleaned book leaves this position to the search.
    let book = book();
    let pos = after("e2e4 g8f6 b1c3 e7e5 f2f4 d7d5 d2d3 e5f4");
    assert!(!book_moves(&book, &pos).contains(&"e4e5".to_owned()));
}

#[test]
fn book_keeps_variety_among_sound_openings() {
    let book = book();
    let first = book_moves(&book, &Position::startpos());
    for m in ["e2e4", "d2d4", "g1f3", "c2c4"] {
        assert!(first.contains(&m.to_owned()), "{m} missing from {first:?}");
    }
    // The Vienna (1.e4 e5 2.Nc3) stays.
    let vienna = book_moves(&book, &after("e2e4 e7e5"));
    assert!(vienna.contains(&"b1c3".to_owned()), "{vienna:?}");
}
