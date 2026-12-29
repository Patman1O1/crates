# Benchmarks of `hash_table`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `hash_table` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p hash_table` in `collections/`.

| Workload | `hash_table::HashTable` | `std::collections::HashMap` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| get, 100 pairs | 4.00 ns | 4.50 ns | 0.92 | 0.91-0.93 | faster |
| get, missing, 100 pairs | 2.11 ns | 2.19 ns | 0.96 | 0.95-0.97 | equal |
| get, 10000 pairs | 2.52 ns | 2.70 ns | 0.94 | 0.93-0.94 | faster |
| get, missing, 10000 pairs | 2.33 ns | 2.40 ns | 0.97 | 0.97-0.98 | equal |
| get, 1000000 pairs | 25.74 ns | 26.77 ns | 0.94 | 0.84-1.05 | equal |
| get, missing, 1000000 pairs | 7.70 ns | 8.04 ns | 0.97 | 0.92-1.01 | equal |
| get, SipHash | 22.25 ns | 22.56 ns | 0.99 | 0.98-1.00 | equal |
| get, String, SipHash | 41.21 ns | 40.98 ns | 0.98 | 0.97-1.04 | equal |
| get_mut | 6.12 ns | 5.78 ns | 1.06 | 1.05-1.06 | slower |
| insert, growing | 21.71 ns | 23.84 ns | 0.90 | 0.89-0.93 | faster |
| insert, reserved | 8.71 ns | 10.49 ns | 0.83 | 0.83-0.83 | faster |
| insert, growing, SipHash | 63.49 ns | 68.52 ns | 0.93 | 0.92-0.93 | faster |
| insert, existing keys | 6.28 ns | 8.26 ns | 0.76 | 0.75-0.76 | faster |
| remove all | 10.55 ns | 11.98 ns | 0.88 | 0.87-0.88 | faster |
| remove and insert | 12.15 ns | 13.89 ns | 0.87 | 0.85-0.90 | faster |
| entry, counting | 9.21 ns | 8.96 ns | 1.03 | 1.02-1.03 | equal |
| iter, for loop | 1.85 ns | 2.12 ns | 0.88 | 0.84-0.91 | faster |
| values, sum | 1.75 ns | 1.71 ns | 1.03 | 1.01-1.04 | equal |
| into_iter | 1.65 ns | 1.71 ns | 0.95 | 0.94-0.98 | faster |
| drain | 1.82 ns | 1.74 ns | 1.04 | 1.03-1.06 | equal |
| retain half | 9.62 ns | 8.86 ns | 1.08 | 1.07-1.11 | slower |
| extract_if, half | 10.44 ns | 9.39 ns | 1.09 | 1.05-1.14 | slower |
| collect | 11.05 ns | 10.72 ns | 1.03 | 1.03-1.04 | equal |
| clone | 1.75 ns | 0.90 ns | 1.94 | 1.92-1.96 | slower |
| clone, String | 39.74 ns | 38.12 ns | 1.05 | 1.03-1.05 | equal |
| clear, String | 16.77 ns | 16.94 ns | 0.99 | 0.99-1.00 | equal |
| compare | 6.87 ns | 7.20 ns | 0.95 | 0.95-0.96 | equal |

10 faster, 13 equal, 4 slower.
