# Benchmarks of `bst`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `bst` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p bst` in `collections/`.

| Workload | `bst::Bst` | `std::collections::BTreeMap` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| get, 100 pairs | 18.55 ns | 29.98 ns | 0.62 | 0.62-0.62 | faster |
| get, 10000 pairs | 53.99 ns | 75.92 ns | 0.71 | 0.71-0.72 | faster |
| get, 1000000 pairs | 388.77 ns | 293.78 ns | 1.32 | 1.30-1.35 | slower |
| get, absent | 54.74 ns | 81.07 ns | 0.68 | 0.67-0.69 | faster |
| get, one after another | 105.22 ns | 83.66 ns | 1.25 | 1.24-1.28 | slower |
| get, String | 304.88 ns | 226.19 ns | 1.38 | 1.35-1.41 | slower |
| insert, random, 100 pairs | 40.65 ns | 43.88 ns | 0.93 | 0.92-0.94 | faster |
| insert, random, 10000 pairs | 87.96 ns | 144.20 ns | 0.61 | 0.61-0.62 | faster |
| insert, random, 300000 pairs | 198.15 ns | 182.47 ns | 1.09 | 1.08-1.12 | slower |
| insert, ascending | 277.92 ns | 70.41 ns | 3.94 | 3.92-3.97 | slower |
| insert, descending | 320.51 ns | 39.15 ns | 8.18 | 8.10-8.25 | slower |
| insert, existing keys | 56.24 ns | 85.45 ns | 0.66 | 0.65-0.66 | faster |
| insert, random, String | 228.98 ns | 179.52 ns | 1.27 | 1.27-1.28 | slower |
| entry, counting | 34.09 ns | 55.78 ns | 0.60 | 0.60-0.61 | faster |
| collect, random | 29.94 ns | 30.52 ns | 0.97 | 0.95-0.99 | equal |
| collect, ascending | 4.37 ns | 4.47 ns | 0.98 | 0.97-0.99 | equal |
| remove all, random | 104.42 ns | 137.53 ns | 0.75 | 0.74-0.76 | faster |
| remove and insert | 97.10 ns | 144.70 ns | 0.68 | 0.67-0.69 | faster |
| pop_first until empty | 9.67 ns | 38.61 ns | 0.26 | 0.25-0.27 | faster |
| pop_last until empty | 9.97 ns | 37.73 ns | 0.26 | 0.26-0.27 | faster |
| pop_first and insert | 190.36 ns | 170.81 ns | 1.12 | 1.11-1.12 | slower |
| retain half | 7.87 ns | 25.89 ns | 0.30 | 0.30-0.31 | faster |
| extract_if, half | 4.52 ns | 20.12 ns | 0.23 | 0.22-0.23 | faster |
| iter, for loop | 3.47 ns | 1.84 ns | 1.88 | 1.87-1.90 | slower |
| iter, for loop, collected | 3.02 ns | 1.62 ns | 1.87 | 1.85-1.87 | slower |
| iter, reversed | 3.19 ns | 2.60 ns | 1.23 | 1.22-1.24 | slower |
| values, sum | 2.92 ns | 1.79 ns | 1.63 | 1.62-1.64 | slower |
| into_iter | 3.33 ns | 16.31 ns | 0.20 | 0.20-0.21 | faster |
| range, 1000 of 10 pairs | 8.87 ns | 8.03 ns | 1.11 | 1.09-1.13 | slower |
| clone | 5.40 ns | 4.38 ns | 1.23 | 1.23-1.24 | slower |
| clear, String | 23.03 ns | 39.49 ns | 0.59 | 0.58-0.60 | faster |
| append, overlapping | 10.27 ns | 30.70 ns | 0.33 | 0.33-0.34 | faster |
| split_off, half | 10.63 ns | 0.40 ns | 27.59 | 26.84-29.75 | slower |
| compare | 4.11 ns | 3.97 ns | 1.04 | 1.02-1.05 | equal |

16 faster, 3 equal, 15 slower.
