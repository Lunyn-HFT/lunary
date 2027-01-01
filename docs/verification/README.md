# Verify a revision

Use a clean Linux checkout with stable Rust, a linker, Git, Bash and GNU coreutils. Set `REVISION` to the full commit SHA you want to check.

```bash
(
  set -euo pipefail
  git clone https://github.com/Lunyn-HFT/lunary.git
  cd lunary
  git checkout --detach "${REVISION:?set REVISION to a full commit SHA}"
  test "$(git rev-parse HEAD)" = "$REVISION"
  bash tools/verify.sh
)
```

The command prints the revision, tree and toolchain. Synthetic tests cover all 23 tags, wire offsets, fragmentation, invalid fields, [retries](../delivery.md) and packet ordering. The report lists body lengths and comparisons by tag. No market files are required.

For complete uncompressed frames, `bash tools/reference/check.sh sample.itch` compares decoded fields with explicit wire offsets and [itch5](https://docs.rs/itch5/0.1.5/itch5/). [itchy](https://docs.rs/itchy/0.3.4/itchy/) checks the shared order and trade subset. A zero count means the tag was absent. `N/A` means the second decoder was outside scope.

## Release reports

The Publish crate workflow runs the synthetic checks on the exact checkout and uploads `verification.txt` as a `lunary-verification-<commit>-<attempt>` Actions artifact. The report records the version, commit, tree, toolchain, fixture digest, tests and decoder counts. Look for the final line confirming the same commit passed. Expected failures inside negative tests can appear in the test output. The historical sessions below are separate evidence.

To reproduce the report locally, run `bash tools/verify.sh > /tmp/verification.txt` in a clean checkout of the same revision. Check the command's exit status. Times and toolchain details can vary. The protected release tag must match the version. After main CI, the packaging dry run and report generation pass, crate publication and CLI builds can proceed independently. Each CLI archive requires its own native tests to pass.

## Optional historical checks

Obtain the permitted files from [Nasdaq's archive](https://emi.nasdaq.com/ITCH/Nasdaq%20ITCH/) and keep them outside Git. Select one file and decompress it in a directory with enough space for the full day, up to 28 GB. The links below give the expected SHA-256 of the decompressed input, counts and results by tag.

| Session | Nasdaq filename | Verification ID |
|---|---|---|
| [2019-10-30](10302019.txt) | `10302019.NASDAQ_ITCH50.gz` | `10302019` |
| [2020-01-30](01302020.txt) | `01302020.NASDAQ_ITCH50.gz` | `01302020` |
| [2025-12-18](12182025.txt) | `S121825-v50.txt.gz` | `12182025` |

```bash
(
  set -euo pipefail
  scratch=$(mktemp -d)
  trap 'rm -rf -- "$scratch"' EXIT
  gzip -dc -- "${ITCH_DIR:?set ITCH_DIR}/S121825-v50.txt.gz" > "$scratch/day.itch"
  bash tools/verify.sh --archive 12182025 "$scratch/day.itch"
)
```

The checker verifies the input digest, regular-day events `O S Q M E C`, framed bytes and decoder results. For a new day, use `bash tools/reference/day.sh day.itch new-report`. Verify the report with `(cd new-report && sha256sum -c SHA256SUMS)`. If a trusted source supplies the SHA-256 of the **uncompressed** file, pass it as the third argument to `day.sh`. A mismatch stops the run before decoding. The report records the expected digest and the compatible validation policy. Keep the input immutable throughout the run and any later Trusted reads. A digest computed from an incomplete file cannot establish feed completeness.

## Optional capture check

Filter an authorized capture to one downstream flow. Set `SESSION` and `NEXT` from a trusted checkpoint. Preserve all ten session bytes, including spaces.

```bash
set -euo pipefail
tshark -n -r "$CAPTURE" -Y "${FLOW:?select one flow}" -T fields \
  -e frame.number -e udp.length -e udp.payload |
  cargo run --quiet --locked --release --example verify_capture -- "$SESSION" "$NEXT"
```

Add `--require-end` after `"$NEXT"` to reject captures missing the matching MoldUDP64 end marker. By default a contiguous prefix can pass with `end_marker=false`. Check the starting checkpoint, capture drops and filter exclusions separately. Synthetic packets cannot establish live receiver behavior.
