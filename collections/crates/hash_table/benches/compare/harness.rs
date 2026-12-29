//! A small A/B benchmark harness.
//!
//! Each case times the same workload on this crate's type and on a baseline.
//! The two sides are sampled in alternation, so that changes in clock speed
//! and noise from other processes hit both, and the result is the median of
//! the per-pair time ratios with a 95 % confidence interval.
//!
//! Options, after `cargo bench -p <crate> --`:
//!
//! - `<text>` runs only the cases whose name contains the text.
//! - `--quick` takes fewer samples.
//! - `--part <i>/<n>` runs only every `n`th case, starting with the `i`th.
//! - `--markdown <file>` also writes the results as a Markdown table.
//! - `--strict` exits with an error if any case is slower.

#![allow(dead_code)]

// ── Aliases ─────────────────────────────────────────────────────────────────
use std::{
    env,
    fmt::Write as _,
    fs,
    hint::black_box,
    process,
    time::{Duration, Instant},
};

// ── Constants ───────────────────────────────────────────────────────────────
/// Ratios up to this count as equal. Even two copies of the same code differ
/// by a few percent, because of where they end up in memory.
const TOLERANCE: f64 = 1.05;

/// The least time to measure per sample, not counting the setup.
const SAMPLE_TIME: Duration = Duration::from_millis(2);

// ── `struct Suite` ──────────────────────────────────────────────────────────
pub struct Suite {
    filter: Option<String>,
    samples: usize,
    part: (usize, usize),
    cases: usize,
    markdown: Option<String>,
    strict: bool,
    title: &'static str,
    ours: &'static str,
    theirs: &'static str,
    rows: Vec<Row>,
}

struct Row {
    name: String,
    ours: f64,
    theirs: f64,
    ratio: f64,
    low: f64,
    high: f64,
}

impl Suite {
    pub fn new(title: &'static str, ours: &'static str, theirs: &'static str) -> Self {
        let mut suite = Self {
            filter: None,
            samples: 41,
            part: (1, 1),
            cases: 0,
            markdown: None,
            strict: false,
            title,
            ours,
            theirs,
            rows: Vec::new(),
        };
        let mut args = env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--bench" => {}
                "--quick" => suite.samples = 11,
                "--part" => {
                    let part = args.next().expect("`--part` needs a value");
                    let (i, n) = part.split_once('/').expect("the part should be like `1/3`");
                    let number = |text: &str| text.parse().expect("the part should have numbers");
                    suite.part = (number(i), number(n));
                }
                "--strict" => suite.strict = true,
                "--markdown" => suite.markdown = args.next(),
                _ => suite.filter = Some(arg),
            }
        }
        println!("{:<44} {ours:>12} {theirs:>12}   ratio (95 % CI)", title);
        suite
    }

    /// Compares two routines that do `ops` operations each. The setups and
    /// the dropping of inputs and outputs aren't timed.
    pub fn case<S1, O1, S2, O2>(
        &mut self,
        name: impl Into<String>,
        ops: usize,
        ours: (impl Fn() -> S1, impl Fn(&mut S1) -> O1),
        theirs: (impl Fn() -> S2, impl Fn(&mut S2) -> O2),
    ) {
        let name = name.into();
        if self.filter.as_ref().is_some_and(|filter| !name.contains(filter)) {
            return;
        }
        self.cases += 1;
        if self.cases % self.part.1 != self.part.0 % self.part.1 {
            return;
        }

        // Warm up both, and find out how often to run each per sample.
        let runs = [calibrate(&ours.0, &ours.1), calibrate(&theirs.0, &theirs.1)];
        let runs = runs[0].max(runs[1]);

        let mut pairs = Vec::new();
        for i in 0..self.samples {
            let (a, b);
            if i % 2 == 0 {
                a = sample(runs, &ours.0, &ours.1);
                b = sample(runs, &theirs.0, &theirs.1);
            } else {
                b = sample(runs, &theirs.0, &theirs.1);
                a = sample(runs, &ours.0, &ours.1);
            }
            pairs.push((a, b));
        }

        let per_op = 1e9 / (runs * ops) as f64;
        let mut ratios: Vec<f64> = pairs.iter().map(|(a, b)| a / b).collect();
        ratios.sort_by(f64::total_cmp);
        // The ranks that bound the median with 95 % confidence, from the
        // normal approximation of the binomial distribution.
        let n = ratios.len() as f64;
        let margin = 0.98 * n.sqrt();
        let row = Row {
            name,
            ours: median(pairs.iter().map(|pair| pair.0)) * per_op,
            theirs: median(pairs.iter().map(|pair| pair.1)) * per_op,
            ratio: ratios[ratios.len() / 2],
            low: ratios[(n / 2.0 - margin).max(0.0) as usize],
            high: ratios[((n / 2.0 + margin) as usize).min(ratios.len() - 1)],
        };
        println!(
            "{:<44} {:>9.2} ns {:>9.2} ns   {:.2} ({:.2}-{:.2}) {}",
            row.name,
            row.ours,
            row.theirs,
            row.ratio,
            row.low,
            row.high,
            row.verdict()
        );
        self.rows.push(row);
    }

    /// Prints the summary, and writes the table if it was asked for.
    pub fn finish(self) {
        let count = |verdict| self.rows.iter().filter(|row| row.verdict() == verdict).count();
        let (faster, equal, slower) = (count("faster"), count("equal"), count("slower"));
        let summary = format!("{faster} faster, {equal} equal, {slower} slower");
        println!("{}: {summary}", self.title);

        if let Some(path) = &self.markdown {
            let mut text = format!(
                "| Workload | `{}` | `{}` | Ratio | 95 % CI | Result |\n|---|--:|--:|--:|--:|---|\n",
                self.ours, self.theirs
            );
            for row in &self.rows {
                let _ = writeln!(
                    text,
                    "| {} | {:.2} ns | {:.2} ns | {:.2} | {:.2}-{:.2} | {} |",
                    row.name,
                    row.ours,
                    row.theirs,
                    row.ratio,
                    row.low,
                    row.high,
                    row.verdict()
                );
            }
            let _ = writeln!(text, "\n{summary}.");
            fs::write(path, text).expect("the Markdown file should be writable");
        }
        if self.strict && slower > 0 {
            process::exit(1);
        }
    }
}

impl Row {
    /// `faster` and `slower` need the whole confidence interval on that side,
    /// and `slower` also needs to exceed the tolerance.
    fn verdict(&self) -> &'static str {
        if self.ratio > TOLERANCE && self.low > 1.0 {
            "slower"
        } else if self.high < 1.0 && self.ratio < 1.0 / TOLERANCE {
            "faster"
        } else {
            "equal"
        }
    }
}

// ── Measuring ───────────────────────────────────────────────────────────────
/// Runs a routine `runs` times and returns the total time in seconds.
fn sample<S, O>(runs: usize, setup: &impl Fn() -> S, routine: &impl Fn(&mut S) -> O) -> f64 {
    let mut total = Duration::ZERO;
    for _ in 0..runs {
        let mut input = black_box(setup());
        let start = Instant::now();
        let output = black_box(routine(&mut input));
        // Count the input as used, or work on it could be optimized away.
        black_box(&mut input);
        total += start.elapsed();
        drop(output);
    }
    total.as_secs_f64()
}

/// Finds how many runs take at least `SAMPLE_TIME`.
fn calibrate<S, O>(setup: &impl Fn() -> S, routine: &impl Fn(&mut S) -> O) -> usize {
    let mut runs = 1;
    loop {
        let start = Instant::now();
        let time = sample(runs, setup, routine);
        // Don't spend too long if the setup takes most of the time.
        if time >= SAMPLE_TIME.as_secs_f64() || start.elapsed() >= 10 * SAMPLE_TIME {
            return runs;
        }
        runs *= 2;
    }
}

fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

// ── Inputs ──────────────────────────────────────────────────────────────────
/// A small deterministic random number generator (SplitMix64).
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `bound`.
    pub fn below(&mut self, bound: usize) -> usize {
        ((u128::from(self.next()) * bound as u128) >> 64) as usize
    }

    pub fn shuffle<T>(&mut self, values: &mut [T]) {
        for i in (1..values.len()).rev() {
            values.swap(i, self.below(i + 1));
        }
    }
}

/// `n` distinct keys in random order.
pub fn random_keys(n: usize) -> Vec<u64> {
    let mut keys: Vec<u64> = (0..n as u64).map(|i| i * 7919).collect();
    Rng(n as u64).shuffle(&mut keys);
    keys
}
