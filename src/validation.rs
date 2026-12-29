//! Nasdaq TotalView-ITCH 5.0, September 14, 2026. Feed-wide sequencing,
//! trading calendars and order-book state belong to the consumer.
use crate::{MessageRef, ParseError, Result};

/// Field rules for all supported message types. Choose the policy from feed
/// provenance. Message timestamps do not identify a feed revision.
///
/// [Nasdaq's notice](https://www.nasdaqtrader.com/TraderNews.aspx?id=DTN2026-20)
/// retires participant state `E`. The default still accepts it in historical files.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum Validation {
    /// Accept current codes plus historical participant state E.
    #[default]
    Compatible,
    /// Apply the September 2026 participant codes A, W, S and D.
    Current,
    /// Apply compatible rules while preserving unlisted Stock Trading Action
    /// reasons made of uppercase ASCII letters or digits with optional space padding.
    /// Use [is_known_trading_reason] to flag these in the callback.
    AllowUnknownReasons,
}

// TotalView-ITCH 5.0 appendices C and E. These codes include wire padding.
const REASONS: &[&[u8; 4]] = &[
    b"    ", b"T1  ", b"T2  ", b"T5  ", b"T6  ", b"T8  ", b"T12 ", b"H4  ", b"H9  ", b"H10 ",
    b"H11 ", b"O1  ", b"LUDP", b"LUDS", b"MWC1", b"MWC2", b"MWC3", b"MWC0", b"IPO1", b"M1  ",
    b"M2  ", b"T3  ", b"T7  ", b"R4  ", b"R9  ", b"C3  ", b"C4  ", b"C9  ", b"C11 ", b"MWCQ",
    b"R1  ", b"R2  ", b"IPOQ", b"IPOE",
];

/// Whether an ITCH trading action reason is listed in Appendix C, including
/// four spaces (reason unavailable). The four bytes include wire padding.
pub fn is_known_trading_reason(reason: &[u8; 4]) -> bool {
    REASONS.contains(&reason)
}

// A reason is informational. Only accept new codes with the same shape as
// Appendix C entries, including space padding on the right.
fn valid_reason(reason: &[u8; 4], policy: Validation) -> bool {
    if policy != Validation::AllowUnknownReasons {
        return is_known_trading_reason(reason);
    }
    let mut padding = false;
    for &byte in reason {
        if byte == b' ' {
            padding = true;
        } else if padding || !(byte.is_ascii_uppercase() || byte.is_ascii_digit()) {
            return false;
        }
    }
    true
}

const SUBTYPES: &[&[u8; 2]] = &[
    b"A ", b"AI", b"B ", b"C ", b"CB", b"CF", b"CL", b"CM", b"CO", b"CT", b"CU", b"CW", b"D ",
    b"E ", b"EG", b"EI", b"EM", b"EN", b"EU", b"F ", b"FI", b"FL", b"G ", b"I ", b"IR", b"IW",
    b"IX", b"J ", b"L ", b"LL", b"M ", b"MF", b"ML", b"MT", b"N ", b"O ", b"P ", b"PP", b"PU",
    b"Q ", b"R ", b"RC", b"RF", b"RT", b"RU", b"S ", b"SC", b"SI", b"T ", b"TC", b"TU", b"U ",
    b"V ", b"W ", b"WC", b"X ", b"Y ", b"Z ",
];

fn check(valid: bool, field: &'static str) -> Result<()> {
    if valid {
        Ok(())
    } else {
        Err(ParseError::InvalidField { field })
    }
}
#[inline]
fn text(bytes: &[u8], field: &'static str) -> Result<()> {
    check(
        bytes.first().is_some_and(u8::is_ascii_graphic)
            && bytes.iter().all(|b| (b' '..=b'~').contains(b)),
        field,
    )
}
#[inline]
fn stock(bytes: &[u8; 8]) -> Result<()> {
    // Printable ASCII is 0x20..=0x7e. Test all eight bytes together.
    // In order of increasing significance, valid bytes cannot carry or borrow
    // across lanes. At the first invalid byte, the high bit is set in x for
    // 0x80..=0xff, in the difference below 0x20, or in the sum at 0x7f.
    let x = u64::from_ne_bytes(*bytes);
    let outside = x | x.wrapping_sub(0x2020_2020_2020_2020) | x.wrapping_add(0x0101_0101_0101_0101);
    check(
        bytes[0] != b' ' && outside & 0x8080_8080_8080_8080 == 0,
        "stock",
    )
}
#[inline]
fn prices(values: &[u32]) -> Result<()> {
    check(values.iter().all(|p| *p <= 2_000_000_000), "price (4)")
}

impl MessageRef<'_> {
    /// Check time, text encoding, price bounds and message-specific codes.
    #[inline(always)]
    pub fn validate(&self) -> Result<()> {
        self.validate_with(Validation::Compatible)
    }

    /// Apply an explicit field policy, including to a raw borrowed message.
    #[inline(always)]
    pub fn validate_with(&self, policy: Validation) -> Result<()> {
        if self.timestamp() >= 86_400_000_000_000 {
            return Err(ParseError::InvalidTimestamp {
                value: self.timestamp(),
            });
        }
        let global = matches!(
            self,
            Self::SystemEvent(_)
                | Self::MwcbStatus(_)
                | Self::MwcbDeclineLevel(_)
                | Self::IpoQuotingPeriod(_)
        );
        check((self.stock_locate() == 0) == global, "stock locate")?;
        match self {
            Self::SystemEvent(m) => check("OSQMEC".contains(m.event_code), "event code"),
            Self::StockDirectory(m) => {
                stock(m.stock)?;
                check("QGSNAPMZVF ".contains(m.market_category), "market category")?;
                let (fsi_allowed, ipo_allowed) = match m.market_category {
                    'Q' | 'G' | 'S' => ("DEQSGHJKCN", "YNZ"),
                    'N' | 'A' | 'P' | 'M' | 'Z' | 'V' | 'F' => (" ", " "),
                    _ => ("DEQSGHJKCN ", "YNZ "),
                };
                check(
                    fsi_allowed.contains(m.financial_status_indicator),
                    "financial status",
                )?;
                check("YN".contains(m.round_lots_only), "round lots only")?;
                check(
                    "ABCFILNOPQRSTUVW".contains(m.issue_classification),
                    "issue classification",
                )?;
                check(SUBTYPES.contains(&m.issue_sub_type), "issue sub-type")?;
                check("PT".contains(m.authenticity), "authenticity")?;
                check(
                    "YN ".contains(m.short_sale_threshold_indicator),
                    "short sale threshold",
                )?;
                check(ipo_allowed.contains(m.ipo_flag), "IPO flag")?;
                if m.market_category == ' ' {
                    check(
                        (m.financial_status_indicator == ' ') == (m.ipo_flag == ' '),
                        "IPO flag",
                    )?;
                }
                check("12 ".contains(m.luld_reference_price_tier), "LULD tier")?;
                check("YN ".contains(m.etp_flag), "ETP flag")?;
                check("YN".contains(m.inverse_indicator), "inverse indicator")
            }
            Self::StockTradingAction(m) => {
                stock(m.stock)?;
                check("HPQT".contains(m.trading_state), "trading state")?;
                // ITCH specifies an Alpha byte here without assigning a value.
                check(m.reserved.is_ascii(), "reserved")?;
                check(valid_reason(m.reason, policy), "reason")
            }
            Self::RegShoRestriction(m) => {
                stock(m.stock)?;
                check("012".contains(m.reg_sho_action), "Reg SHO action")
            }
            Self::MarketParticipantPosition(m) => {
                stock(m.stock)?;
                text(m.mpid, "MPID")?;
                check(
                    matches!(m.primary_market_maker, 'Y' | 'N'),
                    "primary market maker",
                )?;
                check(
                    matches!(m.market_maker_mode, 'N' | 'P' | 'S' | 'R' | 'L'),
                    "market maker mode",
                )?;
                // Preserve E (Excused/Withdrawn) from earlier ITCH 5.0 archives.
                check(
                    matches!(m.market_participant_state, 'A' | 'W' | 'S' | 'D')
                        || (matches!(
                            policy,
                            Validation::Compatible | Validation::AllowUnknownReasons
                        ) && m.market_participant_state == 'E'),
                    "market participant state",
                )
            }
            Self::MwcbStatus(m) => check("123".contains(m.breached_level), "breached level"),
            Self::IpoQuotingPeriod(m) => {
                stock(m.stock)?;
                check(
                    m.ipo_quotation_release_time < 86_400,
                    "IPO quotation release time",
                )?;
                check(
                    "AC".contains(m.ipo_quotation_release_qualifier),
                    "IPO release qualifier",
                )?;
                if m.ipo_quotation_release_qualifier == 'C' {
                    check(
                        m.ipo_quotation_release_time == 0,
                        "IPO quotation release time",
                    )?;
                    check(m.ipo_price == 0, "IPO price")?;
                }
                prices(&[m.ipo_price])
            }
            Self::OperationalHalt(m) => {
                stock(m.stock)?;
                check("QBX".contains(m.market_code), "market code")?;
                check(
                    "HT".contains(m.operational_halt_action),
                    "operational halt action",
                )
            }
            Self::AddOrder(m) => {
                stock(m.stock)?;
                check(matches!(m.buy_sell_indicator, 'B' | 'S'), "side")?;
                prices(&[m.price])
            }
            Self::AddOrderWithMpid(m) => {
                stock(m.stock)?;
                text(m.attribution, "attribution")?;
                check(matches!(m.buy_sell_indicator, 'B' | 'S'), "side")?;
                prices(&[m.price])
            }
            Self::OrderExecutedWithPrice(m) => {
                check(matches!(m.printable, 'Y' | 'N'), "printable")?;
                prices(&[m.execution_price])
            }
            Self::OrderReplace(m) => prices(&[m.price]),
            Self::Trade(m) => {
                stock(m.stock)?;
                check(m.order_reference_number == 0, "trade order reference")?;
                check(m.buy_sell_indicator == 'B', "trade side")?;
                prices(&[m.price])
            }
            Self::CrossTrade(m) => {
                stock(m.stock)?;
                check(matches!(m.cross_type, 'O' | 'C' | 'H'), "cross type")?;
                prices(&[m.cross_price])
            }
            Self::NetOrderImbalance(m) => {
                stock(m.stock)?;
                check(
                    matches!(m.imbalance_direction, 'B' | 'S' | 'N' | 'O' | 'P'),
                    "imbalance direction",
                )?;
                check(matches!(m.cross_type, 'O' | 'C' | 'H' | 'A'), "cross type")?;
                check(
                    matches!(m.price_variation_indicator, 'L' | '1'..='9' | 'A'..='C' | ' '),
                    "price variation",
                )?;
                prices(&[m.far_price, m.near_price, m.current_reference_price])
            }
            Self::RetailPriceImprovement(m) => {
                stock(m.stock)?;
                check("BSAN".contains(m.interest_flag), "interest flag")
            }
            Self::LuldAuctionCollar(m) => {
                stock(m.stock)?;
                prices(&[
                    m.auction_collar_reference_price,
                    m.upper_auction_collar_price,
                    m.lower_auction_collar_price,
                ])
            }
            Self::DirectListing(m) => {
                stock(m.stock)?;
                check(
                    "YN".contains(m.open_eligibility_status),
                    "open eligibility status",
                )?;
                prices(&[
                    m.minimum_allowable_price,
                    m.maximum_allowable_price,
                    m.near_execution_price,
                    m.lower_price_range_collar,
                    m.upper_price_range_collar,
                ])
            }
            Self::MwcbDeclineLevel(_)
            | Self::OrderExecuted(_)
            | Self::OrderCancel(_)
            | Self::OrderDelete(_)
            | Self::BrokenTrade(_) => Ok(()),
        }
    }
}
