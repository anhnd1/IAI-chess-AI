//! A (middlegame, endgame) score pair, blended by game phase.

use std::ops::{Add, AddAssign, Mul, Neg, Sub, SubAssign};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct S {
    pub mg: i32,
    pub eg: i32,
}

impl S {
    pub const ZERO: S = S { mg: 0, eg: 0 };

    pub const fn new(mg: i32, eg: i32) -> Self {
        Self { mg, eg }
    }

    /// Blends the pair by `phase` (0 = pure endgame, [`super::MAX_PHASE`] = pure
    /// middlegame).
    pub fn taper(self, phase: i32) -> i32 {
        (self.mg * phase + self.eg * (super::MAX_PHASE - phase)) / super::MAX_PHASE
    }
}

impl Add for S {
    type Output = S;
    fn add(self, o: S) -> S {
        S::new(self.mg + o.mg, self.eg + o.eg)
    }
}

impl Sub for S {
    type Output = S;
    fn sub(self, o: S) -> S {
        S::new(self.mg - o.mg, self.eg - o.eg)
    }
}

impl Neg for S {
    type Output = S;
    fn neg(self) -> S {
        S::new(-self.mg, -self.eg)
    }
}

impl Mul<i32> for S {
    type Output = S;
    fn mul(self, n: i32) -> S {
        S::new(self.mg * n, self.eg * n)
    }
}

impl AddAssign for S {
    fn add_assign(&mut self, o: S) {
        *self = *self + o;
    }
}

impl SubAssign for S {
    fn sub_assign(&mut self, o: S) {
        *self = *self - o;
    }
}
