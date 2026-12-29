# Contributing to Lunary

Use a feature branch and run `cargo test --locked`. Add a regression test for a fix. For a validation change, cite the applicable exchange specification. Document public API changes in [CHANGELOG.md](CHANGELOG.md).

Open a pull request using the repository template. CI checks formatting, Clippy, feature combinations, reference decoding and performance using synthetic data. You do not need market files. To reproduce a specific check, see [CI](.github/workflows/ci.yml) and [verification](docs/verification/README.md).

For public bug reports include the Rust version, platform and a minimal synthetic example. Report suspected security or data-integrity issues [privately](SECURITY.md).

By submitting a contribution, you agree to license it under both [MIT](LICENSE-MIT) and [Apache-2.0](LICENSE-APACHE), so recipients can choose either license.
