Vendored from official TDLib commit `ba53e6aefe05047ca11c476bfad519c5d580e7d5` (`td/generate/scheme/td_api.tl`).

- CMake version: 1.8.72
- Size: 1,301,111 bytes
- SHA-256: `c162f299bafd9e1ef43e33894b7be641e00d4a5c850aa839d4f9feb7c4d00a6d`
- Upstream: https://raw.githubusercontent.com/tdlib/td/ba53e6aefe05047ca11c476bfad519c5d580e7d5/td/generate/scheme/td_api.tl
- License: Boost Software License 1.0 (see TDLib `LICENSE_1_0.txt`)

Refresh with `bash scripts/vendor-td-schema.sh`. Do not mix this file with a different tdjson binary. A 1,000,001-byte copy is truncated and invalid (`vector<T>` parameters get stripped).
