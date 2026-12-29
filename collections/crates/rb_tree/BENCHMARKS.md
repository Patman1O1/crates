# Benchmarks of `rb_tree`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `rb_tree` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p rb_tree` in `collections/`.

| Workload | `rb_tree::RbTree` | `std::collections::BTreeMap` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| get, 100 pairs | 17.13 ns | 31.79 ns | 0.54 | 0.54-0.54 | faster |
| get, 10000 pairs | 74.49 ns | 105.11 ns | 0.70 | 0.69-0.71 | faster |
| get, 1000000 pairs | 372.65 ns | 284.81 ns | 1.30 | 1.28-1.32 | slower |
| get, absent | 54.04 ns | 79.09 ns | 0.68 | 0.68-0.68 | faster |
| get, one after another | 102.56 ns | 81.65 ns | 1.26 | 1.25-1.26 | slower |
| get, String | 233.89 ns | 156.65 ns | 1.50 | 1.48-1.51 | slower |
| insert, random, 100 pairs | 34.09 ns | 34.20 ns | 1.00 | 0.99-1.01 | equal |
| insert, random, 10000 pairs | 88.90 ns | 105.45 ns | 0.83 | 0.81-0.84 | faster |
| insert, random, 300000 pairs | 291.83 ns | 189.54 ns | 1.52 | 1.48-1.55 | slower |
| insert, ascending | 127.32 ns | 95.53 ns | 1.33 | 1.32-1.34 | slower |
| insert, descending | 141.65 ns | 50.30 ns | 2.82 | 2.80-2.85 | slower |
| insert, existing keys | 78.51 ns | 116.73 ns | 0.68 | 0.67-0.68 | faster |
| insert, random, String | 308.37 ns | 249.74 ns | 1.24 | 1.22-1.24 | slower |
| entry, counting | 45.78 ns | 82.95 ns | 0.55 | 0.55-0.56 | faster |
| collect, random | 49.88 ns | 49.57 ns | 1.00 | 0.99-1.02 | equal |
| collect, ascending | 8.23 ns | 7.26 ns | 1.13 | 1.12-1.14 | slower |
| remove all, random | 142.77 ns | 153.76 ns | 0.91 | 0.90-0.92 | faster |
| remove and insert | 118.69 ns | 145.45 ns | 0.82 | 0.81-0.82 | faster |
| pop_first until empty | 26.31 ns | 40.73 ns | 0.65 | 0.64-0.65 | faster |
| pop_last until empty | 26.74 ns | 38.76 ns | 0.69 | 0.69-0.70 | faster |
| pop_first and insert | 160.31 ns | 176.21 ns | 0.91 | 0.90-0.92 | faster |
| retain half | 8.00 ns | 26.44 ns | 0.30 | 0.30-0.30 | faster |
| extract_if, half | 14.03 ns | 26.93 ns | 0.52 | 0.52-0.53 | faster |
| iter, for loop | 3.09 ns | 2.06 ns | 1.50 | 1.49-1.52 | slower |
| iter, for loop, collected | 2.41 ns | 1.63 ns | 1.48 | 1.46-1.49 | slower |
| iter, reversed | 3.15 ns | 2.67 ns | 1.18 | 1.18-1.19 | slower |
| values, sum | 2.80 ns | 1.87 ns | 1.50 | 1.49-1.51 | slower |
| into_iter | 3.92 ns | 16.37 ns | 0.24 | 0.23-0.24 | faster |
| range, 1000 of 10 pairs | 8.34 ns | 6.70 ns | 1.25 | 1.23-1.26 | slower |
| clone | 5.99 ns | 4.57 ns | 1.31 | 1.30-1.31 | slower |
| clear, String | 23.01 ns | 36.68 ns | 0.63 | 0.62-0.63 | faster |
| append, overlapping | 5.50 ns | 21.92 ns | 0.25 | 0.24-0.25 | faster |
| split_off, half | 9.19 ns | 0.28 ns | 32.41 | 31.15-32.76 | slower |
| compare | 3.94 ns | 3.96 ns | 0.99 | 0.98-1.00 | equal |

16 faster, 3 equal, 15 slower.
