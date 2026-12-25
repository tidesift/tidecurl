<div align="center">

<h1>tidecurl</h1>

[![GitHub][github-badge]][github-url]
[![Crates.io][crates-badge]][crates-url]
[![Docs.rs][docs-badge]][docs-url]
[![CI][ci-badge]][ci-url]
[![Coverage][codecov-badge]][codecov-url]
[![License][license-badge]](#license)

**Umbrella Rust SDK for the TideSift `*curl` perpetual DEX client family.**

</div>

---

## Overview

`tidecurl` is the top-level umbrella facade for the TideSift `*curl` family. In `0.0.2`, it re-exports [`tidecurl-utils`] as `tidecurl::utils` and optional [`tidecurl-transport`] as `tidecurl::transport`. Future releases will re-export individual venue SDKs (`hypercurl`, `lightercurl`, `xtencurl`, `varcurl`, `phoenixcurl`, `astercurl`, `grvtcurl`, `nadocurl`, `ostiumcurl`, `pacificacurl`, `edgecurl`) behind per-venue feature flags.

## License

Dual-licensed under `MIT OR Apache-2.0`.

[`tidecurl-utils`]: https://crates.io/crates/tidecurl-utils
[`tidecurl-transport`]: https://crates.io/crates/tidecurl-transport
[github-badge]: https://img.shields.io/badge/github-tidesift%2Ftidecurl-164E63?style=flat-square&logo=github&logoColor=67E8F9&labelColor=09121F
[crates-badge]: https://img.shields.io/crates/v/tidecurl?style=flat-square&logo=rust&logoColor=67E8F9&label=crates.io&labelColor=09121F&color=0891B2
[docs-badge]: https://img.shields.io/docsrs/tidecurl?style=flat-square&logo=docsdotrs&logoColor=67E8F9&label=docs.rs&labelColor=09121F&color=0E7490
[ci-badge]: https://img.shields.io/github/actions/workflow/status/tidesift/tidecurl/ci.yml?branch=main&style=flat-square&logo=githubactions&logoColor=67E8F9&label=ci&labelColor=09121F
[codecov-badge]: https://img.shields.io/codecov/c/github/tidesift/tidecurl?style=flat-square&logo=codecov&logoColor=22D3EE&label=coverage&labelColor=09121F
[license-badge]: https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-1E3548?style=flat-square&labelColor=09121F

[github-url]: https://github.com/tidesift/tidecurl
[crates-url]: https://crates.io/crates/tidecurl
[docs-url]: https://docs.rs/tidecurl
[ci-url]: https://github.com/tidesift/tidecurl/actions/workflows/ci.yml
[codecov-url]: https://app.codecov.io/gh/tidesift/tidecurl
