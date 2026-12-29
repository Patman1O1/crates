# Benchmarks of `b_tree`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `b_tree` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p b_tree` in `collections/`.

| Workload | `b_tree::BTree` | `std::collections::BTreeMap` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| get, 100 pairs | 12.48 ns | 30.16 ns | 0.41 | 0.41-0.41 | faster |
| get, 10000 pairs | 28.99 ns | 75.95 ns | 0.38 | 0.38-0.38 | faster |
| get, 1000000 pairs | 146.65 ns | 282.64 ns | 0.52 | 0.48-0.53 | faster |
| get, absent | 29.90 ns | 79.59 ns | 0.38 | 0.37-0.38 | faster |
| get, one after another | 67.14 ns | 86.96 ns | 0.77 | 0.77-0.78 | faster |
| get, String | 162.88 ns | 166.77 ns | 0.97 | 0.96-0.98 | equal |
| insert, random, 100 pairs | 23.75 ns | 34.72 ns | 0.68 | 0.68-0.69 | faster |
| insert, random, 10000 pairs | 66.67 ns | 105.13 ns | 0.64 | 0.63-0.64 | faster |
| insert, random, 300000 pairs | 139.99 ns | 187.46 ns | 0.73 | 0.72-0.74 | faster |
| insert, ascending | 27.05 ns | 70.38 ns | 0.38 | 0.38-0.39 | faster |
| insert, descending | 43.00 ns | 39.90 ns | 1.07 | 1.05-1.09 | slower |
| insert, existing keys | 32.78 ns | 86.14 ns | 0.38 | 0.38-0.39 | faster |
| insert, random, String | 238.16 ns | 244.94 ns | 0.97 | 0.96-0.98 | equal |
| entry, counting | 36.50 ns | 68.86 ns | 0.53 | 0.52-0.54 | faster |
| collect, random | 32.51 ns | 34.02 ns | 0.94 | 0.92-0.96 | faster |
| collect, ascending | 3.95 ns | 5.15 ns | 0.77 | 0.75-0.78 | faster |
| remove all, random | 73.36 ns | 111.90 ns | 0.65 | 0.65-0.66 | faster |
| remove and insert | 58.04 ns | 111.16 ns | 0.52 | 0.51-0.53 | faster |
| pop_first until empty | 14.38 ns | 28.34 ns | 0.51 | 0.50-0.51 | faster |
| pop_last until empty | 7.89 ns | 26.41 ns | 0.30 | 0.29-0.30 | faster |
| pop_first and insert | 69.91 ns | 126.29 ns | 0.56 | 0.55-0.56 | faster |
| retain half | 6.47 ns | 19.57 ns | 0.33 | 0.33-0.33 | faster |
| extract_if, half | 7.95 ns | 19.72 ns | 0.41 | 0.40-0.41 | faster |
| iter, for loop | 2.24 ns | 3.44 ns | 0.64 | 0.63-0.65 | faster |
| iter, for loop, collected | 1.03 ns | 1.73 ns | 0.58 | 0.57-0.60 | faster |
| iter, reversed | 1.55 ns | 2.74 ns | 0.56 | 0.56-0.56 | faster |
| values, sum | 0.41 ns | 1.87 ns | 0.22 | 0.22-0.22 | faster |
| into_iter | 3.21 ns | 16.29 ns | 0.20 | 0.20-0.20 | faster |
| range, 1000 of 10 pairs | 5.55 ns | 7.77 ns | 0.73 | 0.71-0.74 | faster |
| clone | 2.85 ns | 4.40 ns | 0.65 | 0.64-0.66 | faster |
| clear, String | 15.23 ns | 38.63 ns | 0.39 | 0.29-0.41 | faster |
| append, overlapping | 5.52 ns | 21.84 ns | 0.25 | 0.25-0.25 | faster |
| split_off, half | 0.13 ns | 0.27 ns | 0.47 | 0.46-0.48 | faster |
| compare | 2.83 ns | 3.57 ns | 0.79 | 0.79-0.79 | faster |

31 faster, 2 equal, 1 slower.
