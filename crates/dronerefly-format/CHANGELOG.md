# Changelog

Changes of `dronerefly-format`. Its versions are its own, with `dronerefly-format-v*` tags.

## [0.1.0] - 2026-12-25

First version.

- Read and write `.refly` 1.0, one flight in a plain Parquet file
- Files of a later minor version open without what they have that is new
- Read files compressed in gzip or Snappy, or not compressed, whatever tool wrote them
