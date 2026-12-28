# ITCH 5.0 coverage

The wire contract is the [September 2026 TotalView-ITCH specification](https://assets.ctfassets.net/mx0rke14e5yt/5Uz6MGJxbo4wRPou8KveFs/0c3143e52b4e9e586db7d9194c444326/9-14-26_TVITCH_5.0.pdf). Sizes include the type and common header. Each file frame adds two big-endian length bytes. Keep prices in their original integer scales and retain fixed-width padding for exact comparisons.

Every row has a synthetic example in `tests/data/mixed.itch`, an explicit wire-offset comparison in `src/bench/wire.rs` and a typed [itch5](https://docs.rs/itch5/0.1.5/itch5/) comparison. The last column marks the additional [itchy](https://docs.rs/itchy/0.3.4/itchy/) comparison. Its different revision rules limit this check to common order and trade fields.

| Tag | Body bytes | Meaning | itchy |
|---|---:|---|---|
| A | 36 | Add order | yes |
| B | 19 | Broken trade | yes |
| C | 36 | Execution with price | yes |
| D | 19 | Order delete | yes |
| E | 31 | Order executed | yes |
| F | 40 | Add order with MPID | yes |
| H | 25 | Stock trading action | — |
| I | 50 | Net order imbalance | — |
| J | 35 | Limit up / limit down auction collar | — |
| K | 28 | IPO quoting period update | — |
| L | 26 | Market participant position | — |
| N | 20 | Retail price improvement indicator | — |
| O | 48 | Direct listing price discovery | — |
| P | 44 | Non-cross trade | yes |
| Q | 40 | Cross trade | yes |
| R | 39 | Stock directory | — |
| S | 12 | System event | — |
| U | 35 | Order replace | yes |
| V | 35 | Market-wide circuit breaker thresholds | — |
| W | 12 | Market-wide circuit breaker status | — |
| X | 23 | Order cancel | yes |
| Y | 20 | Regulation SHO restriction | — |
| h | 21 | Operational halt | — |

## Revision policy

Both policies check known types, exact lengths, timestamps and supported field rules. The [additional listing market code F](https://www.nasdaqtrader.com/TraderNews.aspx?id=DTN2026-10) applies to directory messages. [Retirement of the participant state E](https://www.nasdaqtrader.com/TraderNews.aspx?id=DTN2026-20) applies to a field in `L`. The execution tag `E` remains valid. The default accepts historical participants, while `Validation::Current` rejects their retired state. The revision switch covers this specific difference. It does not infer a trading date or model every prior revision. See `src/validation.rs` for the implemented checks.

Both policies require side `B` on non-cross trades (`P`). Nasdaq [began posting historical 5.0 files in April 2014](https://www.nasdaqtrader.com/TraderNews.aspx?id=dtn2014-26) and [required B from July 14, 2014](https://www.nasdaqtrader.com/TraderNews.aspx?id=dtn2014-17). A pre-change `P` with side `S` fails validation. The compatibility exception only concerns the historical participant state. Do not infer trade direction from the fixed `B` value.

## Reading the evidence

- `cargo test --locked --test agreement -- --nocapture` compares every split and prefix and every single-bit mutation of the fixture. It compares ordered typed output, progress and the first error across delivery modes. A changed price may still be valid. Decoders that share code can share mistakes.
- A second agreement test permutes six differently sized data packets and one session end in all 5,040 orders. At each prefix it checks the cursor, delivered records and closed state. An ordered retry must recover the complete sequence without redelivering accepted records.
- A [whole-day report](../tools/README.md) requires ordered system events `O S Q M E C` and matching totals from independently executed checks. In `coverage.csv` a zero means that no example occurred. `N/A` means that the second comparison was outside scope. No claim about a rare event follows from an absent tag.
- A day can lose an interior frame and still pass the boundary checks. [MoldUDP64](https://nasdaqtrader.com/content/technicalsupport/specifications/dataproducts/moldudp64.pdf) can expose a missing range when the expected session and sequence are known. Synthetic datagrams establish the tested state transitions. Only an original capture can test what a receiver actually observed.
- The library does not authenticate data, verify an exchange calendar or reconcile order-book state. Consumers must supply trusted session state, control retries and make writes safe to repeat. See [security boundaries](../SECURITY.md).

Record the input digest, exact source manifest, compiler, results by tag and any divergence. Keep exchange data private. Agreement on these cases is empirical evidence. Formal verification, live capture validation and independent human review require separate evidence.
