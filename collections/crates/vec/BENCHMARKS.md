# Benchmarks of `vec`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `vec` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p vec` in `collections/`.

| Workload | `vec::Vec` | `std::vec::Vec` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push u64 | 0.48 ns | 1.05 ns | 0.45 | 0.44-0.48 | faster |
| push u64, reserved | 1.41 ns | 1.48 ns | 0.95 | 0.94-0.96 | faster |
| push String | 9.77 ns | 9.22 ns | 1.06 | 1.04-1.08 | slower |
| push and pop | 0.36 ns | 0.45 ns | 0.79 | 0.79-0.80 | faster |
| collect a range | 0.19 ns | 0.19 ns | 1.01 | 1.01-1.01 | equal |
| collect map | 0.23 ns | 0.25 ns | 0.91 | 0.90-0.92 | faster |
| collect filter | 0.74 ns | 1.62 ns | 0.46 | 0.44-0.48 | faster |
| extend_from_slice u64 | 0.21 ns | 0.21 ns | 1.00 | 0.99-1.00 | equal |
| extend_from_slice String | 18.54 ns | 18.64 ns | 0.99 | 0.99-1.00 | equal |
| fill with vec![7; n] | 0.19 ns | 0.20 ns | 1.00 | 0.99-1.00 | equal |
| clone u64 | 0.22 ns | 0.22 ns | 0.99 | 0.99-1.00 | equal |
| sum by reference | 0.13 ns | 0.13 ns | 0.97 | 0.96-0.98 | equal |
| sum by index | 0.13 ns | 0.13 ns | 0.99 | 0.98-1.00 | equal |
| into_iter u64 | 0.13 ns | 0.13 ns | 1.00 | 1.00-1.01 | equal |
| into_iter String | 11.99 ns | 11.72 ns | 1.02 | 1.02-1.02 | equal |
| insert at the front | 36.35 ns | 35.48 ns | 1.02 | 1.01-1.03 | equal |
| remove from the front | 35.13 ns | 34.61 ns | 1.02 | 1.01-1.02 | equal |
| swap_remove | 0.75 ns | 0.76 ns | 0.99 | 0.99-0.99 | equal |
| retain half, u64 | 0.37 ns | 0.70 ns | 0.52 | 0.52-0.52 | faster |
| retain half, String | 3.97 ns | 3.95 ns | 1.00 | 0.99-1.01 | equal |
| dedup | 0.71 ns | 0.87 ns | 0.81 | 0.79-0.84 | faster |
| drain the middle | 0.20 ns | 0.21 ns | 0.96 | 0.96-0.97 | equal |
| splice | 0.32 ns | 1.53 ns | 0.21 | 0.21-0.21 | faster |
| extract_if | 3.41 ns | 3.76 ns | 0.91 | 0.90-0.92 | faster |
| drop String | 11.65 ns | 11.68 ns | 1.00 | 0.99-1.00 | equal |

9 faster, 15 equal, 1 slower.
