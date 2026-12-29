# Benchmarks of `circ_slist`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `circ_slist` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p circ_slist` in `collections/`.

| Workload | `circ_slist::CircSList` | `std::collections::LinkedList` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push_back | 11.70 ns | 11.48 ns | 1.01 | 1.00-1.02 | equal |
| push_front | 12.46 ns | 12.25 ns | 1.02 | 1.02-1.04 | equal |
| pop_front | 11.51 ns | 11.80 ns | 0.97 | 0.97-0.98 | equal |
| queue with 100 values | 18.60 ns | 18.75 ns | 0.99 | 0.99-1.00 | equal |
| stack with 100 values | 18.79 ns | 18.26 ns | 1.03 | 1.02-1.04 | equal |
| push_back String | 38.81 ns | 39.10 ns | 0.99 | 0.98-1.01 | equal |
| collect | 7.36 ns | 7.32 ns | 1.00 | 0.99-1.01 | equal |
| clone | 7.41 ns | 7.31 ns | 1.01 | 1.01-1.02 | equal |
| drop | 6.38 ns | 6.42 ns | 1.00 | 0.99-1.00 | equal |
| sum by reference | 2.29 ns | 2.13 ns | 1.07 | 1.05-1.10 | slower |
| add to each | 2.42 ns | 2.29 ns | 1.07 | 1.04-1.08 | slower |
| into_iter | 11.73 ns | 12.02 ns | 0.98 | 0.97-0.99 | equal |
| contains | 2.82 ns | 2.54 ns | 1.12 | 1.11-1.13 | slower |
| compare | 3.32 ns | 2.96 ns | 1.12 | 1.09-1.13 | slower |
| extract_if | 16.33 ns | 15.48 ns | 1.06 | 1.05-1.07 | slower |
| split_off and append | 1.22 ns | 1.20 ns | 1.01 | 1.00-1.03 | equal |
| rotate by one, 100 values | 1.84 ns | 4.20 ns | 0.44 | 0.43-0.44 | faster |

1 faster, 11 equal, 5 slower.
