# Benchmarks of `circ_list`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `circ_list` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p circ_list` in `collections/`.

| Workload | `circ_list::CircList` | `std::collections::LinkedList` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push_back | 7.43 ns | 7.31 ns | 1.01 | 1.00-1.02 | equal |
| push_front | 7.99 ns | 7.56 ns | 1.04 | 1.03-1.05 | equal |
| pop_front | 6.78 ns | 7.32 ns | 0.96 | 0.95-0.97 | equal |
| pop_back | 12.88 ns | 13.35 ns | 0.96 | 0.95-0.97 | equal |
| queue with 100 values | 20.71 ns | 20.16 ns | 1.02 | 1.01-1.04 | equal |
| stack with 100 values | 20.58 ns | 19.50 ns | 1.07 | 1.06-1.09 | slower |
| push_back String | 29.65 ns | 23.91 ns | 1.24 | 1.23-1.27 | slower |
| collect | 7.39 ns | 8.12 ns | 0.92 | 0.91-0.92 | faster |
| clone | 8.60 ns | 8.48 ns | 1.01 | 1.00-1.02 | equal |
| drop | 6.42 ns | 6.47 ns | 1.00 | 0.99-1.00 | equal |
| sum by reference | 1.98 ns | 1.99 ns | 0.99 | 0.98-0.99 | equal |
| add to each | 1.99 ns | 1.99 ns | 1.00 | 1.00-1.01 | equal |
| into_iter | 6.43 ns | 6.63 ns | 0.97 | 0.96-0.97 | equal |
| contains | 2.41 ns | 2.41 ns | 1.00 | 1.00-1.00 | equal |
| compare | 2.74 ns | 2.77 ns | 0.99 | 0.98-1.00 | equal |
| extract_if | 10.90 ns | 10.50 ns | 1.03 | 1.02-1.05 | equal |
| split_off and append | 1.45 ns | 1.09 ns | 1.35 | 1.32-1.35 | slower |
| rotate by one, 100 values | 1.81 ns | 4.30 ns | 0.42 | 0.42-0.42 | faster |

2 faster, 13 equal, 3 slower.
