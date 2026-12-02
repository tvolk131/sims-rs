//! Unit tests for sell refunds.

use super::SellRefund;

/// `0x487e88..0x487eac` and `0x50cd60..0x50cd6f`: `ftol(value * factor +
/// 0.5f)`, truncating toward zero, with the single-precision 0.8.
#[test]
fn sell_refunds_scale_and_round_like_the_original() {
    assert_eq!(SellRefund::Full.refund(125), 125);
    assert_eq!(SellRefund::Scaled.refund(125), 100);
    assert_eq!(SellRefund::Scaled.refund(1), 1);
    assert_eq!(SellRefund::Scaled.refund(3), 2);
    assert_eq!(SellRefund::Scaled.refund(-5), -3);
    assert_eq!(SellRefund::Nothing.refund(900), 0);
    // The prompt rounds every mode, a fully refunded negative value too.
    assert_eq!(SellRefund::Full.shown(125), 125);
    assert_eq!(SellRefund::Full.shown(-5), -4);
    assert_eq!(SellRefund::Scaled.shown(125), 100);
    assert_eq!(SellRefund::Nothing.shown(900), 0);
}
