# Benchmarks of `avl_tree`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `avl_tree` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p avl_tree` in `collections/`.

| Workload | `avl_tree::AvlTree` | `std::collections::BTreeMap` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| get, 100 pairs | 17.12 ns | 30.12 ns | 0.57 | 0.56-0.57 | faster |
| get, 10000 pairs | 54.12 ns | 75.71 ns | 0.71 | 0.71-0.72 | faster |
| get, 1000000 pairs | 400.23 ns | 312.48 ns | 1.30 | 1.28-1.35 | slower |
| get, absent | 54.59 ns | 78.98 ns | 0.69 | 0.68-0.69 | faster |
| get, one after another | 103.17 ns | 85.49 ns | 1.21 | 1.21-1.22 | slower |
| get, String | 235.25 ns | 157.45 ns | 1.49 | 1.48-1.52 | slower |
| insert, random, 100 pairs | 42.54 ns | 34.53 ns | 1.22 | 1.21-1.24 | slower |
| insert, random, 10000 pairs | 129.84 ns | 107.04 ns | 1.21 | 1.20-1.21 | slower |
| insert, random, 300000 pairs | 359.34 ns | 188.21 ns | 1.90 | 1.88-1.93 | slower |
| insert, ascending | 59.44 ns | 70.42 ns | 0.84 | 0.84-0.85 | faster |
| insert, descending | 78.79 ns | 37.98 ns | 2.07 | 2.06-2.08 | slower |
| insert, existing keys | 84.74 ns | 109.28 ns | 0.71 | 0.64-0.78 | faster |
| insert, random, String | 288.74 ns | 246.34 ns | 1.17 | 1.16-1.18 | slower |
| entry, counting | 50.57 ns | 71.01 ns | 0.70 | 0.67-0.75 | faster |
| collect, random | 42.71 ns | 43.09 ns | 0.99 | 0.98-1.00 | equal |
| collect, ascending | 6.88 ns | 6.68 ns | 1.02 | 1.00-1.04 | equal |
| remove all, random | 142.50 ns | 148.66 ns | 0.96 | 0.94-0.97 | equal |
| remove and insert | 132.68 ns | 134.52 ns | 0.98 | 0.97-0.99 | equal |
| pop_first until empty | 22.99 ns | 36.59 ns | 0.61 | 0.60-0.62 | faster |
| pop_last until empty | 17.48 ns | 26.01 ns | 0.64 | 0.63-0.65 | faster |
| pop_first and insert | 153.41 ns | 170.54 ns | 0.90 | 0.90-0.90 | faster |
| retain half | 7.70 ns | 26.00 ns | 0.30 | 0.29-0.30 | faster |
| extract_if, half | 14.75 ns | 26.21 ns | 0.56 | 0.56-0.57 | faster |
| iter, for loop | 3.29 ns | 3.48 ns | 0.94 | 0.93-0.96 | faster |
| iter, for loop, collected | 2.49 ns | 3.03 ns | 0.82 | 0.82-0.83 | faster |
| iter, reversed | 3.36 ns | 4.39 ns | 0.77 | 0.76-0.78 | faster |
| values, sum | 3.01 ns | 3.35 ns | 0.90 | 0.88-0.92 | faster |
| into_iter | 4.03 ns | 20.19 ns | 0.21 | 0.20-0.23 | faster |
| range, 1000 of 10 pairs | 8.32 ns | 7.92 ns | 1.05 | 1.04-1.05 | slower |
| clone | 5.68 ns | 4.48 ns | 1.27 | 1.26-1.28 | slower |
| clear, String | 23.40 ns | 38.06 ns | 0.62 | 0.61-0.63 | faster |
| append, overlapping | 6.39 ns | 21.94 ns | 0.29 | 0.27-0.30 | faster |
| split_off, half | 10.25 ns | 0.42 ns | 24.36 | 23.88-24.74 | slower |
| compare | 3.50 ns | 6.45 ns | 0.55 | 0.54-0.55 | faster |

19 faster, 4 equal, 11 slower.
