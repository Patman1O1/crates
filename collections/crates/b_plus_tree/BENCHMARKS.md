# Benchmarks of `b_plus_tree`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `b_plus_tree` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p b_plus_tree` in `collections/`.

| Workload | `b_plus_tree::BPlusTree` | `std::collections::BTreeMap` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| get, 100 pairs | 9.97 ns | 29.92 ns | 0.33 | 0.33-0.33 | faster |
| get, 10000 pairs | 29.51 ns | 75.18 ns | 0.39 | 0.39-0.40 | faster |
| get, 1000000 pairs | 152.45 ns | 290.20 ns | 0.52 | 0.49-0.54 | faster |
| get, absent | 30.78 ns | 77.76 ns | 0.40 | 0.39-0.40 | faster |
| get, one after another | 69.96 ns | 82.58 ns | 0.85 | 0.84-0.86 | faster |
| get, String | 159.71 ns | 154.56 ns | 1.04 | 1.02-1.06 | equal |
| insert, random, 100 pairs | 25.64 ns | 34.80 ns | 0.74 | 0.73-0.74 | faster |
| insert, random, 10000 pairs | 66.97 ns | 105.35 ns | 0.63 | 0.63-0.64 | faster |
| insert, random, 300000 pairs | 130.55 ns | 178.55 ns | 0.73 | 0.73-0.74 | faster |
| insert, ascending | 26.53 ns | 70.03 ns | 0.38 | 0.38-0.38 | faster |
| insert, descending | 31.65 ns | 38.83 ns | 0.82 | 0.81-0.82 | faster |
| insert, existing keys | 32.02 ns | 85.02 ns | 0.38 | 0.37-0.38 | faster |
| insert, random, String | 169.55 ns | 180.08 ns | 0.94 | 0.93-0.95 | faster |
| entry, counting | 23.46 ns | 56.98 ns | 0.41 | 0.40-0.42 | faster |
| collect, random | 28.66 ns | 29.65 ns | 0.96 | 0.94-1.00 | equal |
| collect, ascending | 4.04 ns | 4.92 ns | 0.82 | 0.81-0.83 | faster |
| remove all, random | 72.98 ns | 112.68 ns | 0.65 | 0.64-0.65 | faster |
| remove and insert | 55.76 ns | 106.68 ns | 0.52 | 0.52-0.53 | faster |
| pop_first until empty | 12.39 ns | 28.54 ns | 0.43 | 0.43-0.45 | faster |
| pop_last until empty | 5.32 ns | 26.83 ns | 0.20 | 0.19-0.20 | faster |
| pop_first and insert | 65.50 ns | 124.55 ns | 0.53 | 0.52-0.53 | faster |
| retain half | 6.32 ns | 19.70 ns | 0.32 | 0.32-0.32 | faster |
| extract_if, half | 8.04 ns | 24.98 ns | 0.34 | 0.33-0.34 | faster |
| iter, for loop | 1.16 ns | 3.38 ns | 0.35 | 0.34-0.35 | faster |
| iter, for loop, collected | 1.07 ns | 2.93 ns | 0.38 | 0.37-0.38 | faster |
| iter, reversed | 1.31 ns | 4.13 ns | 0.32 | 0.31-0.32 | faster |
| values, sum | 0.37 ns | 2.26 ns | 0.16 | 0.16-0.18 | faster |
| into_iter | 2.64 ns | 16.60 ns | 0.16 | 0.16-0.16 | faster |
| range, 1000 of 10 pairs | 4.54 ns | 7.99 ns | 0.57 | 0.56-0.59 | faster |
| clone | 2.81 ns | 4.64 ns | 0.60 | 0.60-0.62 | faster |
| clear, String | 12.28 ns | 39.38 ns | 0.31 | 0.31-0.32 | faster |
| append, overlapping | 5.31 ns | 21.67 ns | 0.24 | 0.24-0.25 | faster |
| split_off, half | 0.18 ns | 0.27 ns | 0.66 | 0.65-0.67 | faster |
| compare | 1.87 ns | 3.53 ns | 0.53 | 0.53-0.54 | faster |

32 faster, 2 equal, 0 slower.
