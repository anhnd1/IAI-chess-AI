//! `andy tune`: fit the evaluation weights to labeled positions (Texel tuning).
//!
//! Each input line is `fen;result;...;target` style, as written by
//! `tools/label_positions.py`: field 1 is the game result (1, 0.5, 0) and field 4
//! the labeling engine's expected score, both from White's view. The target is
//! `lambda * expected + (1 - lambda) * result`. The model is the engine's own
//! evaluation (exactly: features times weights, blended by phase) through a sigmoid,
//! `P = 1 / (1 + 10^(-K * eval / 400))`, and the loss is the mean squared error.
//! K is fitted first with the weights fixed; then Adam fits the weights on 90% of
//! the positions while the other 10% measure over-fitting.

use std::fmt::Write as _;
use std::time::Instant;

use andy_engine::Position;
use andy_engine::eval::{
    self, MOBILITY_BISHOP, MOBILITY_KNIGHT, MOBILITY_QUEEN, MOBILITY_ROOK, N_PARAMS, PSQT_BASE, S,
};

struct Data {
    /// Per position: index range into `params`/`counts`, phase share, target.
    spans: Vec<(u32, u16)>,
    params: Vec<u16>,
    counts: Vec<i8>,
    mg_share: Vec<f32>,
    target: Vec<f32>,
}

impl Data {
    fn len(&self) -> usize {
        self.target.len()
    }

    fn eval(&self, i: usize, w: &[[f64; 2]]) -> f64 {
        let (start, len) = self.spans[i];
        let (mut mg, mut eg) = (0.0, 0.0);
        for k in start as usize..start as usize + len as usize {
            let c = f64::from(self.counts[k]);
            let p = self.params[k] as usize;
            mg += c * w[p][0];
            eg += c * w[p][1];
        }
        let rho = f64::from(self.mg_share[i]);
        mg * rho + eg * (1.0 - rho)
    }
}

fn sigmoid(k: f64, e: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf(-k * e / 400.0))
}

struct Options {
    lambda: f64,
    epochs: usize,
    lr: f64,
    limit: usize,
    out: Option<String>,
    dump: Option<String>,
    only: Option<String>,
    threads: usize,
    /// L2 penalty pulling every weight except the piece values towards 0, so that
    /// rarely seen parameters stay small instead of fitting noise.
    l2: f64,
}

pub fn run(args: &[String]) -> Result<(), String> {
    let usage = "usage: andy tune <labeled.txt> [--lambda 0.75] [--epochs 2000] [--lr 1.0] \
                 [--limit N] [--l2 1e-9] [--only <param name prefix>] [--out weights.rs] [--dump weights.csv]";
    let input = args.first().ok_or(usage)?;
    let mut o = Options {
        lambda: 0.75,
        epochs: 2000,
        lr: 1.0,
        limit: 0,
        out: None,
        dump: None,
        only: None,
        threads: std::thread::available_parallelism().map_or(4, |n| n.get()),
        l2: 1e-9,
    };
    let mut it = args[1..].iter();
    while let Some(flag) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{flag} needs a value"));
        let num = |v: String| v.parse::<f64>().map_err(|e| format!("{flag}: {e}"));
        match flag.as_str() {
            "--lambda" => o.lambda = num(value()?)?,
            "--epochs" => o.epochs = num(value()?)? as usize,
            "--lr" => o.lr = num(value()?)?,
            "--l2" => o.l2 = num(value()?)?,
            "--limit" => o.limit = num(value()?)? as usize,
            "--threads" => o.threads = (num(value()?)? as usize).max(1),
            "--out" => o.out = Some(value()?),
            "--dump" => o.dump = Some(value()?),
            "--only" => o.only = Some(value()?),
            _ => return Err(format!("unknown option {flag}; {usage}")),
        }
    }

    let start = Instant::now();
    let text = std::fs::read_to_string(input).map_err(|e| format!("{input}: {e}"))?;
    let mut lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if o.limit > 0 {
        lines.truncate(o.limit);
    }
    // Every tenth position is held out to measure over-fitting.
    let (train_lines, valid_lines): (Vec<_>, Vec<_>) =
        lines.iter().enumerate().partition(|(i, _)| i % 10 != 9);
    let train = load(train_lines.iter().map(|(_, l)| **l), o.lambda, o.threads)?;
    let valid = load(valid_lines.iter().map(|(_, l)| **l), o.lambda, o.threads)?;
    println!(
        "{} training and {} validation positions loaded in {:.1}s",
        train.len(),
        valid.len(),
        start.elapsed().as_secs_f64()
    );

    let initial: Vec<[f64; 2]> = eval::weights()
        .iter()
        .map(|s| [f64::from(s.mg), f64::from(s.eg)])
        .collect();
    let k = fit_k(&train, &initial, o.threads);
    println!(
        "K = {k:.4}; loss train {:.6}, validation {:.6}",
        loss(&train, &initial, k, o.threads),
        loss(&valid, &initial, k, o.threads)
    );

    // Which parameters may move: the king's value is fixed at 0 (it is always on
    // the board), and --only restricts tuning to parameters whose name starts so.
    let free: Vec<bool> = (0..N_PARAMS)
        .map(|p| {
            let name = eval::param_name(p);
            name != "value king"
                && o.only
                    .as_ref()
                    .is_none_or(|prefix| name.starts_with(prefix))
        })
        .collect();

    let mut w = initial.clone();
    let (mut m, mut v) = (vec![[0.0; 2]; N_PARAMS], vec![[0.0; 2]; N_PARAMS]);
    let (beta1, beta2, eps) = (0.9, 0.999, 1e-8);
    let mut best = (f64::INFINITY, w.clone(), 0);
    for epoch in 1..=o.epochs {
        let mut g = gradient(&train, &w, k, o.threads);
        for (p, gp) in g.iter_mut().enumerate().skip(PSQT_BASE) {
            gp[0] += 2.0 * o.l2 * w[p][0];
            gp[1] += 2.0 * o.l2 * w[p][1];
        }
        for p in 0..N_PARAMS {
            if !free[p] {
                continue;
            }
            for h in 0..2 {
                m[p][h] = beta1 * m[p][h] + (1.0 - beta1) * g[p][h];
                v[p][h] = beta2 * v[p][h] + (1.0 - beta2) * g[p][h] * g[p][h];
                let m_hat = m[p][h] / (1.0 - beta1.powi(epoch as i32));
                let v_hat = v[p][h] / (1.0 - beta2.powi(epoch as i32));
                w[p][h] -= o.lr * m_hat / (v_hat.sqrt() + eps);
            }
        }
        if epoch % 50 == 0 || epoch == o.epochs {
            let vl = loss(&valid, &w, k, o.threads);
            println!(
                "epoch {epoch:5}: train {:.6}, validation {vl:.6}  ({:.0}s)",
                loss(&train, &w, k, o.threads),
                start.elapsed().as_secs_f64()
            );
            if vl < best.0 {
                best = (vl, w.clone(), epoch);
            }
        }
    }
    let (best_loss, mut w, best_epoch) = best;
    println!("best validation loss {best_loss:.6} at epoch {best_epoch}");

    recenter(&mut w);
    let tuned: Vec<S> = w
        .iter()
        .map(|[mg, eg]| S::new(mg.round() as i32, eg.round() as i32))
        .collect();
    report(&initial, &tuned);
    if let Some(path) = &o.out {
        std::fs::write(path, eval::weights_source(&tuned)).map_err(|e| format!("{path}: {e}"))?;
        println!("weights written to {path} (run cargo fmt)");
    }
    if let Some(path) = &o.dump {
        let mut csv = String::from("param,name,mg,eg\n");
        for (p, s) in tuned.iter().enumerate() {
            let _ = writeln!(csv, "{p},{},{},{}", eval::param_name(p), s.mg, s.eg);
        }
        std::fs::write(path, csv).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}

fn load<'a>(
    lines: impl Iterator<Item = &'a str>,
    lambda: f64,
    threads: usize,
) -> Result<Data, String> {
    let lines: Vec<&str> = lines.collect();
    let chunk = lines.len().div_ceil(threads).max(1);
    type Parsed = Vec<(eval::Features, f32)>;
    let parts: Vec<Result<Parsed, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = lines
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .map(|line| {
                            let f: Vec<&str> = line.split(';').collect();
                            let bad = || format!("bad line: {line}");
                            let pos =
                                Position::from_fen(f[0]).map_err(|e| format!("{e}: {line}"))?;
                            let result: f64 =
                                f.get(1).ok_or_else(bad)?.parse().map_err(|_| bad())?;
                            let expected: f64 =
                                f.get(4).ok_or_else(bad)?.parse().map_err(|_| bad())?;
                            let target = lambda * expected + (1.0 - lambda) * result;
                            Ok((eval::features(pos.chess()), target as f32))
                        })
                        .collect()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .map_err(|_| "a loader thread panicked".to_owned())?
            })
            .collect()
    });
    let mut data = Data {
        spans: Vec::new(),
        params: Vec::new(),
        counts: Vec::new(),
        mg_share: Vec::new(),
        target: Vec::new(),
    };
    for part in parts {
        for (features, target) in part? {
            data.spans
                .push((data.params.len() as u32, features.counts.len() as u16));
            for (p, n) in features.counts {
                data.params.push(p as u16);
                data.counts.push(n.clamp(-127, 127) as i8);
            }
            data.mg_share
                .push(features.phase as f32 / eval::MAX_PHASE as f32);
            data.target.push(target);
        }
    }
    Ok(data)
}

/// Runs `f(range)` on `threads` contiguous slices of the positions and returns the
/// per-slice results.
fn par<T: Send>(
    n: usize,
    threads: usize,
    f: impl Fn(std::ops::Range<usize>) -> T + Sync,
) -> Vec<T> {
    let chunk = n.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let f = &f;
        let handles: Vec<_> = (0..n)
            .step_by(chunk)
            .map(|lo| scope.spawn(move || f(lo..(lo + chunk).min(n))))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

fn loss(d: &Data, w: &[[f64; 2]], k: f64, threads: usize) -> f64 {
    let sums = par(d.len(), threads, |range| {
        range
            .map(|i| (f64::from(d.target[i]) - sigmoid(k, d.eval(i, w))).powi(2))
            .sum::<f64>()
    });
    sums.iter().sum::<f64>() / d.len().max(1) as f64
}

fn gradient(d: &Data, w: &[[f64; 2]], k: f64, threads: usize) -> Vec<[f64; 2]> {
    let parts = par(d.len(), threads, |range| {
        let mut g = vec![[0.0; 2]; N_PARAMS];
        for i in range {
            let s = sigmoid(k, d.eval(i, w));
            let de =
                2.0 * (s - f64::from(d.target[i])) * s * (1.0 - s) * std::f64::consts::LN_10 * k
                    / 400.0;
            let rho = f64::from(d.mg_share[i]);
            let (start, len) = d.spans[i];
            for j in start as usize..start as usize + len as usize {
                let c = f64::from(d.counts[j]) * de;
                let p = d.params[j] as usize;
                g[p][0] += c * rho;
                g[p][1] += c * (1.0 - rho);
            }
        }
        g
    });
    let mut g = vec![[0.0; 2]; N_PARAMS];
    for part in parts {
        for (acc, x) in g.iter_mut().zip(part) {
            acc[0] += x[0];
            acc[1] += x[1];
        }
    }
    let n = d.len().max(1) as f64;
    for x in &mut g {
        x[0] /= n;
        x[1] /= n;
    }
    g
}

/// The K that best fits the current weights: a coarse scan, then refinement.
fn fit_k(d: &Data, w: &[[f64; 2]], threads: usize) -> f64 {
    let (mut lo, mut hi, mut step) = (0.0_f64, 3.0_f64, 0.1_f64);
    let mut best = 1.0;
    for _ in 0..4 {
        let mut best_loss = f64::INFINITY;
        let mut k = lo;
        while k <= hi + 1e-12 {
            let l = loss(d, w, k, threads);
            if l < best_loss {
                (best_loss, best) = (l, k);
            }
            k += step;
        }
        (lo, hi, step) = ((best - step).max(0.0), best + step, step / 10.0);
    }
    best
}

/// Moves the average of each piece's square table, and of its mobility table, into
/// its value, so the tables only say "better or worse than average". Every piece
/// has exactly one entry in each, so every evaluation is unchanged.
fn recenter(w: &mut [[f64; 2]]) {
    let mobility = [
        (1, MOBILITY_KNIGHT, 9),
        (2, MOBILITY_BISHOP, 14),
        (3, MOBILITY_ROOK, 15),
        (4, MOBILITY_QUEEN, 28),
    ];
    for (role, base, len) in mobility {
        for h in 0..2 {
            let mean = (base..base + len).map(|p| w[p][h]).sum::<f64>() / len as f64;
            w[role][h] += mean;
            for entry in &mut w[base..base + len] {
                entry[h] -= mean;
            }
        }
    }
    for role in 0..5 {
        // Pawns never stand on the first or last rank: average over the others.
        let squares: Vec<usize> = if role == 0 {
            (8..56).collect()
        } else {
            (0..64).collect()
        };
        for h in 0..2 {
            let mean = squares
                .iter()
                .map(|&i| w[PSQT_BASE + role * 64 + i][h])
                .sum::<f64>()
                / squares.len() as f64;
            w[role][h] += mean;
            for &i in &squares {
                w[PSQT_BASE + role * 64 + i][h] -= mean;
            }
        }
    }
}

fn report(initial: &[[f64; 2]], tuned: &[S]) {
    const ROLES: [&str; 5] = ["pawn", "knight", "bishop", "rook", "queen"];
    println!("piece values (mg/eg): before -> after");
    for (r, name) in ROLES.iter().enumerate() {
        println!(
            "  {name:7} {:4.0}/{:<4.0} -> {:4}/{:<4}",
            initial[r][0], initial[r][1], tuned[r].mg, tuned[r].eg
        );
    }
    let changes: Vec<f64> = initial
        .iter()
        .zip(tuned)
        .flat_map(|(a, b)| {
            [
                (f64::from(b.mg) - a[0]).abs(),
                (f64::from(b.eg) - a[1]).abs(),
            ]
        })
        .collect();
    let mean = changes.iter().sum::<f64>() / changes.len() as f64;
    let max = changes.iter().copied().fold(0.0, f64::max);
    println!("weight change vs current: mean {mean:.1} cp, max {max:.0} cp");
}
