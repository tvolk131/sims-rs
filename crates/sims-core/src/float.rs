//! The simulation float model.
//!
//! The original game stores quantities such as motives as 32-bit floats but
//! computes with the x87 FPU, whose registers hold a 64-bit significand.
//! Results are rounded to 32 bits only when stored back to memory. Two types
//! model that split:
//!
//! - [`F32`] is the stored 32-bit form: plain bits with NaNs normalized, so it
//!   compares, hashes and serializes identically on every machine. It also
//!   provides IEEE-754 single-precision arithmetic (`+`, `-`, `*`, `/`, unary
//!   `-`, [`F32::abs`], [`F32::sqrt`], [`F32::to_i32_truncate`]) that rounds to
//!   24-bit significand precision after every operation, using hardware `f32`
//!   instructions with exact NaN canonicalization and [`Ext`] fallback on
//!   subnormals so every result is bit-exact with `(a.ext() <op> b.ext()).to_f32()`.
//! - [`Ext`] is an FPU register: a 64-bit significand with round-to-nearest-
//!   even after every operation, implemented with integer arithmetic only.
//!
//! Use [`F32`] operators when the original routine runs under single-precision
//! FPU control (rounding after every operation and every operand fits in
//! 32-bit float); retain [`Ext`] whenever intermediate values stay in 80-bit
//! FPU registers across multiple operations or exceed 24-bit exact integer
//! precision, converting back explicitly with [`Ext::to_f32`] or
//! [`Ext::single`]. Whether a particular original routine kept a value in a
//! register or rounded it in between is something the reference oracle decides;
//! this module is the single place where that behavior is defined.
//!
//! Exceptions are masked, as in a default Windows process: invalid operations
//! give NaN, division by zero gives infinity, and overflow gives infinity.
//! NaN payloads are not modeled. Every NaN is the x87 "real indefinite"
//! pattern, because scripts can't observe payloads. Values below the x87
//! normal range (around 2^-16382) flush to zero instead of becoming x87
//! denormals; no sequence of operations on game data reaches that range.

use core::cmp::Ordering;
use core::ops::{Add, Div, Mul, Neg, Sub};
use serde::{Deserialize, Serialize};

/// The bits every NaN is normalized to: the x87 "real indefinite" (negative
/// quiet NaN) that the FPU produces for invalid operations.
pub const CANONICAL_NAN_BITS: u32 = 0xffc0_0000;

/// A stored 32-bit float.
///
/// Equality and hashing compare bits, so `+0` and `-0` differ. That is right
/// for state comparison and fingerprints. Numeric comparison goes through
/// [`Ext`]. The default is `+0`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "u32", into = "u32")]
pub struct F32(u32);

impl F32 {
    pub const ZERO: Self = Self(0);

    /// Creates a value from IEEE single-precision bits, normalizing NaNs.
    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        if bits & 0x7f80_0000 == 0x7f80_0000 && bits & 0x007f_ffff != 0 {
            Self(CANONICAL_NAN_BITS)
        } else {
            Self(bits)
        }
    }

    #[inline]
    pub const fn to_bits(self) -> u32 {
        self.0
    }

    /// Converts a host `f32`, such as a constant written in source code.
    #[inline]
    pub fn from_f32(value: f32) -> Self {
        Self::from_bits(value.to_bits())
    }

    /// The host `f32` with the same bits, for presentation only. Never do
    /// simulation arithmetic on the result.
    #[inline]
    pub fn to_f32(self) -> f32 {
        f32::from_bits(self.0)
    }

    /// Loads the value into an FPU register (exact).
    #[inline]
    pub fn ext(self) -> Ext {
        Ext::from_f32(self)
    }

    #[inline]
    pub const fn is_nan(self) -> bool {
        self.0 == CANONICAL_NAN_BITS
    }

    #[inline]
    const fn is_subnormal(self) -> bool {
        (self.0 & 0x7f80_0000) == 0 && (self.0 & 0x007f_ffff) != 0
    }

    /// Exact conversion from an `i32` when `|value| <= 2^24` (lossless in a
    /// 24-bit significand); returns `None` when `Ext::from_i32` would keep
    /// more than 24 significant bits.
    #[inline]
    pub const fn try_from_i32(value: i32) -> Option<Self> {
        if value.unsigned_abs() <= (1 << 24) {
            Some(Self::from_bits((value as f32).to_bits()))
        } else {
            None
        }
    }

    /// Absolute value matching `self.ext().abs().to_f32()` (NaN stays canonical).
    #[inline]
    pub const fn abs(self) -> Self {
        if self.is_nan() {
            Self(CANONICAL_NAN_BITS)
        } else {
            Self(self.0 & 0x7fff_ffff)
        }
    }

    /// Hardware single-precision square root, bit-exact with
    /// `self.ext().sqrt().to_f32()`.
    #[inline]
    pub fn sqrt(self) -> Self {
        if self.is_subnormal() {
            return self.ext().sqrt().to_f32();
        }
        let res = Self::from_f32(self.to_f32().sqrt());
        if res.is_subnormal() {
            return self.ext().sqrt().to_f32();
        }
        res
    }

    /// Truncates toward zero like [`Ext::to_i32_truncate`] (MSVC `__ftol`).
    #[inline]
    pub fn to_i32_truncate(self) -> i32 {
        let f = self.to_f32();
        if (-2_147_483_648.0..2_147_483_648.0).contains(&f) {
            f as i32
        } else {
            self.ext().to_i32_truncate()
        }
    }
}

impl Neg for F32 {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        if self.is_nan() {
            Self(CANONICAL_NAN_BITS)
        } else {
            Self(self.0 ^ 0x8000_0000)
        }
    }
}

impl Add for F32 {
    type Output = Self;

    #[inline]
    fn add(self, other: Self) -> Self {
        if self.is_subnormal() || other.is_subnormal() {
            return (self.ext() + other.ext()).to_f32();
        }
        let res = Self::from_f32(self.to_f32() + other.to_f32());
        if res.is_subnormal() {
            return (self.ext() + other.ext()).to_f32();
        }
        res
    }
}

impl Sub for F32 {
    type Output = Self;

    #[inline]
    fn sub(self, other: Self) -> Self {
        if self.is_subnormal() || other.is_subnormal() {
            return (self.ext() - other.ext()).to_f32();
        }
        let res = Self::from_f32(self.to_f32() - other.to_f32());
        if res.is_subnormal() {
            return (self.ext() - other.ext()).to_f32();
        }
        res
    }
}

impl Mul for F32 {
    type Output = Self;

    #[inline]
    fn mul(self, other: Self) -> Self {
        if self.is_subnormal() || other.is_subnormal() {
            return (self.ext() * other.ext()).to_f32();
        }
        let res = Self::from_f32(self.to_f32() * other.to_f32());
        if res.is_subnormal() {
            return (self.ext() * other.ext()).to_f32();
        }
        res
    }
}

impl Div for F32 {
    type Output = Self;

    #[inline]
    fn div(self, other: Self) -> Self {
        if self.is_subnormal() || other.is_subnormal() {
            return (self.ext() / other.ext()).to_f32();
        }
        let res = Self::from_f32(self.to_f32() / other.to_f32());
        if res.is_subnormal() {
            return (self.ext() / other.ext()).to_f32();
        }
        res
    }
}

impl From<u32> for F32 {
    fn from(bits: u32) -> Self {
        Self::from_bits(bits)
    }
}

impl From<F32> for u32 {
    fn from(value: F32) -> Self {
        value.0
    }
}

impl core::fmt::Debug for F32 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "F32({:?})", self.to_f32())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Zero,
    Finite,
    Infinite,
    Nan,
}

/// An x87 extended-precision register value.
///
/// A finite value is `mantissa * 2^exponent`, with `mantissa` normalized so
/// its top bit is set.
#[derive(Clone, Copy, Debug)]
pub struct Ext {
    class: Class,
    negative: bool,
    mantissa: u64,
    exponent: i32,
}

/// Largest and smallest unbiased exponents of the leading bit in the x87
/// extended format's normal range.
const MAX_LEADING_EXPONENT: i32 = 16383;
const MIN_LEADING_EXPONENT: i32 = -16382;

/// `value / 2^shift`, rounded to nearest with ties to even.
#[inline]
fn round_shift(value: u128, shift: u32) -> u128 {
    match shift {
        0 => value,
        1..=127 => {
            let quotient = value >> shift;
            let remainder = value & ((1u128 << shift) - 1);
            let half = 1u128 << (shift - 1);
            quotient + u128::from(remainder > half || remainder == half && quotient & 1 != 0)
        }
        128 => u128::from(value > 1u128 << 127),
        _ => 0,
    }
}

/// Floor of the square root.
fn isqrt(value: u128) -> u128 {
    let mut remainder = value;
    let mut root = 0u128;
    let mut bit = 1u128 << 126;
    while bit > remainder {
        bit >>= 2;
    }
    while bit != 0 {
        if remainder >= root + bit {
            remainder -= root + bit;
            root = (root >> 1) + bit;
        } else {
            root >>= 1;
        }
        bit >>= 2;
    }
    root
}

impl Ext {
    pub const ZERO: Self = Self::zero(false);
    const NAN: Self = Self {
        class: Class::Nan,
        negative: true,
        mantissa: 0,
        exponent: 0,
    };

    const fn zero(negative: bool) -> Self {
        Self {
            class: Class::Zero,
            negative,
            mantissa: 0,
            exponent: 0,
        }
    }

    const fn infinity(negative: bool) -> Self {
        Self {
            class: Class::Infinite,
            negative,
            mantissa: 0,
            exponent: 0,
        }
    }

    /// Rounds `magnitude * 2^exponent` to a 64-bit significand.
    #[inline]
    fn finite(negative: bool, magnitude: u128, exponent: i32) -> Self {
        if magnitude == 0 {
            return Self::zero(negative);
        }
        let bits = 128 - magnitude.leading_zeros();
        let (mut mantissa, mut exponent) = if bits > 64 {
            (
                round_shift(magnitude, bits - 64),
                exponent + (bits - 64) as i32,
            )
        } else {
            (magnitude << (64 - bits), exponent - (64 - bits) as i32)
        };
        if mantissa == 1u128 << 64 {
            mantissa >>= 1;
            exponent += 1;
        }
        let leading = exponent.saturating_add(63);
        if leading > MAX_LEADING_EXPONENT {
            return Self::infinity(negative);
        }
        if leading < MIN_LEADING_EXPONENT {
            return Self::zero(negative);
        }
        Self {
            class: Class::Finite,
            negative,
            mantissa: mantissa as u64,
            exponent,
        }
    }

    /// Loads an integer (`FILD`, exact).
    #[inline]
    pub fn from_i32(value: i32) -> Self {
        Self::finite(value < 0, u128::from(value.unsigned_abs()), 0)
    }

    /// Loads a stored float (`FLD m32`, exact).
    #[inline]
    pub fn from_f32(value: F32) -> Self {
        let bits = value.to_bits();
        let negative = bits >> 31 != 0;
        let biased = (bits >> 23) & 0xff;
        let fraction = bits & 0x007f_ffff;
        match biased {
            0xff if fraction == 0 => Self::infinity(negative),
            0xff => Self::NAN,
            0 => Self::finite(negative, u128::from(fraction), -149),
            _ => Self::finite(
                negative,
                u128::from(fraction | 0x0080_0000),
                biased as i32 - 150,
            ),
        }
    }

    /// Loads a stored 64-bit float (`FLD m64`, exact), given as its IEEE
    /// double-precision bits. The original keeps a few constants as
    /// doubles.
    pub fn from_f64_bits(bits: u64) -> Self {
        let negative = bits >> 63 != 0;
        let biased = ((bits >> 52) & 0x7ff) as i32;
        let fraction = bits & 0x000f_ffff_ffff_ffff;
        match biased {
            0x7ff if fraction == 0 => Self::infinity(negative),
            0x7ff => Self::NAN,
            0 => Self::finite(negative, u128::from(fraction), -1074),
            _ => Self::finite(
                negative,
                u128::from(fraction | 0x0010_0000_0000_0000),
                biased - 1075,
            ),
        }
    }

    /// The value rounded to a 24-bit significand: what an operation
    /// leaves in a register while the FPU's precision control is set to
    /// single precision, as Direct3D sets it. Apply it to the result of
    /// each add, subtract, multiply or divide of code that runs in that
    /// mode. Loads are exact in every mode and need no rounding.
    ///
    /// This rounds a result that [`Ext`]'s operators already rounded to
    /// 64 bits. For operands of up to 32 significant bits that is the same
    /// as rounding the exact result once: a sum or product of such values
    /// is exact in 64 bits, and a quotient cannot lie within 2^-64 of a
    /// 24-bit tie without being that tie. Outside the range of a float the
    /// FPU keeps a wider exponent than this does; no game value gets
    /// there.
    #[inline]
    pub fn single(self) -> Self {
        self.to_f32().ext()
    }

    /// Stores to 32 bits (`FSTP m32`), rounding to nearest even. Overflow
    /// gives infinity and tiny values become subnormal or zero.
    #[inline]
    pub fn to_f32(self) -> F32 {
        let sign = u32::from(self.negative) << 31;
        match self.class {
            Class::Nan => F32(CANONICAL_NAN_BITS),
            Class::Zero => F32(sign),
            Class::Infinite => F32(sign | 0x7f80_0000),
            Class::Finite => {
                let mut leading = self.exponent + 63;
                if leading < -126 {
                    // Subnormal: the significand is value / 2^-149. Rounding
                    // up to 2^23 yields the smallest normal bit pattern.
                    let shift = (-149i64 - i64::from(self.exponent)).min(129) as u32;
                    let m = round_shift(u128::from(self.mantissa), shift) as u32;
                    return F32(sign | m);
                }
                let mut m = round_shift(u128::from(self.mantissa), 40);
                if m == 1 << 24 {
                    m >>= 1;
                    leading += 1;
                }
                if leading > 127 {
                    return F32(sign | 0x7f80_0000);
                }
                F32(sign | (((leading + 127) as u32) << 23) | (m as u32 & 0x007f_ffff))
            }
        }
    }

    /// Converts like MSVC's `__ftol`, which C casts such as `(int)x` compile
    /// to: truncate toward zero to a 64-bit integer and keep the low 32
    /// bits. Out-of-range values and NaN produce the 64-bit "integer
    /// indefinite", whose low word is 0.
    pub fn to_i32_truncate(self) -> i32 {
        if self.class != Class::Finite {
            return 0;
        }
        let integer_bits = self.exponent + 64;
        if !(1..=64).contains(&integer_bits) {
            return 0;
        }
        let magnitude = u128::from(self.mantissa >> (-self.exponent) as u32);
        if magnitude > 1u128 << 63 || magnitude == 1u128 << 63 && !self.negative {
            return 0;
        }
        let low = magnitude as u32;
        if self.negative {
            low.wrapping_neg() as i32
        } else {
            low as i32
        }
    }

    /// Converts like `FISTP m32` in the default rounding mode: round to
    /// nearest even. Out-of-range values and NaN give `i32::MIN`, the 32-bit
    /// "integer indefinite".
    pub fn to_i32_round(self) -> i32 {
        match self.class {
            Class::Zero => return 0,
            Class::Nan | Class::Infinite => return i32::MIN,
            Class::Finite => {}
        }
        if self.exponent >= 0 {
            return i32::MIN;
        }
        let shift = (-i64::from(self.exponent)).min(129) as u32;
        let magnitude = round_shift(u128::from(self.mantissa), shift);
        if self.negative {
            if magnitude > 1u128 << 31 {
                i32::MIN
            } else {
                (magnitude as i64).wrapping_neg() as i32
            }
        } else if magnitude > i32::MAX as u128 {
            i32::MIN
        } else {
            magnitude as i32
        }
    }

    /// The C runtime's `floor` (0x636ac9): the largest integer not above
    /// the value, exact. Zeros, infinities and NaN come back as they are;
    /// a value between 0 and 1 gives +0, one between -1 and 0 gives -1.
    /// The runtime takes a double; a value a double holds exactly, as any
    /// stored float is, floors the same either way.
    pub fn floor(self) -> Self {
        if self.class != Class::Finite || self.exponent >= 0 {
            return self;
        }
        let shift = (-i64::from(self.exponent)).min(64) as u32;
        let (integer, fraction) = if shift >= 64 {
            (0, self.mantissa != 0)
        } else {
            (
                self.mantissa >> shift,
                self.mantissa & ((1u64 << shift) - 1) != 0,
            )
        };
        let magnitude = u128::from(integer) + u128::from(self.negative && fraction);
        Self::finite(self.negative, magnitude, 0)
    }

    /// `FSQRT`. Negative inputs give NaN; `-0` stays `-0`.
    pub fn sqrt(self) -> Self {
        match self.class {
            Class::Nan => Self::NAN,
            Class::Zero => self,
            _ if self.negative => Self::NAN,
            Class::Infinite => self,
            Class::Finite => {
                // Scale to a radicand in [2^126, 2^128) with an even exponent,
                // so the integer root has exactly 64 bits.
                let (radicand, exponent) = if self.exponent % 2 == 0 {
                    (u128::from(self.mantissa) << 64, (self.exponent - 64) / 2)
                } else {
                    (u128::from(self.mantissa) << 63, (self.exponent - 63) / 2)
                };
                let root = isqrt(radicand);
                // The exact root lies in (root, root + 1). It is nearer the
                // upper bound exactly when radicand - root^2 > root, and a
                // tie is impossible for an integer radicand.
                let round_up = radicand - root * root > root;
                Self::finite(false, root + u128::from(round_up), exponent)
            }
        }
    }

    /// `FPATAN` on two stored floats: the angle of the point (`x`, `y`)
    /// from the positive x axis, in radians from -pi to pi. The
    /// instruction computes with the register's full 64-bit significand
    /// whatever the precision control says (the control only rounds add,
    /// subtract, multiply, divide and square root), so the result is kept
    /// as an [`Ext`]. The code ported here runs it inline (0x5920ce in the
    /// heading 0x5920c6, 0x59068a and 0x5906e9 in the head's), never
    /// through the C runtime. Signed zeros and infinities follow the
    /// instruction's table, which is C's `atan2`'s.
    ///
    /// The value is libm's double-precision `atan2`, which is within about
    /// one unit in the last place of a double. Code that rounds the result
    /// to 24 bits gets the FPU's value unless the exact angle lies within
    /// about 2^-52 of a rounding midpoint, and code that uses it unrounded
    /// (0x5906e9's quotient, a heading's added turn) holds 53 of its 64
    /// bits. With two float inputs the cases cannot be enumerated, so
    /// that no game input meets either is **unverified**. The harness's
    /// QEMU 7.2 computes `FPATAN` in extended precision (its binary
    /// imports no `atan2`), so it shows the FPU's value here, not libm's.
    pub fn atan2(y: F32, x: F32) -> Self {
        let value = libm::atan2(f64::from(y.to_f32()), f64::from(x.to_f32()));
        Self::from_f64_bits(value.to_bits())
    }

    /// `FCOS` of a stored float, in radians: libm's double-precision
    /// `cos`, the value the original's code holds after either of its two
    /// forms.
    ///
    /// - Inline (0x5c3a38 in the rotation matrix 0x5c3a20, which the
    ///   facings use), the instruction keeps a 64-bit significand whatever
    ///   the precision control says.
    /// - The C runtime's `cos` (0x637154) loads the control word 0x27f
    ///   (0x63716c, from 0x689558) unless the caller's is that word, runs
    ///   `FCOS`, and with its fast flag (0x703b3c) clear returns through
    ///   0x641bcb (set, 0x641bbe only restores the word). For a caller
    ///   whose word is not 0x27f, with the precision exception masked (bit
    ///   0x20, 0x641bd5) and flagged in the status word (0x641bdc..0x641be2),
    ///   it stores the result as a double and loads it back (0x641ad7:
    ///   0x641ae0, 0x641b03). The game's single-precision word masks every
    ///   exception and `FCOS` flags any inexact result, so this form returns
    ///   a double, as libm does; a result it does not flag is exact anyway.
    ///
    /// Rounded to a float, as callers do, libm's value is the FPU's at
    /// every float angle of magnitude 32768 or less but one. That covers
    /// a facing word of any 16-bit value times pi/4 (0x455070 multiplies
    /// the raw word, up to about 25736), the arc tangents, and directions
    /// in eighths of a turn within about 41700. It was checked exhaustively
    /// (every such float, both signs, both functions): libm's double lies
    /// more than 4 double units from every float rounding midpoint, plus
    /// the larger of 2^-62 and |x| / 2^64 beyond pi/4, where the FPU
    /// reduces the argument by its 66-bit pi, except for 19 inputs a sign.
    /// For those, the exact value (160 digits) and the value with the
    /// argument reduced by pi rounded to 66 bits were worked out, and glibc
    /// 2.36's double (the host libm of the harness's QEMU 7.2, which
    /// imports `sin`, `sincos` and `tan`) was found identical to libm's.
    /// 18 round to libm's float in every form
    /// (`sin_and_cos_round_like_the_exact_value_at_the_hard_floats`), and
    /// one of them, 0x4623ae90, is the angle of facings 13338 and -13338.
    /// The one that does not is `sin` at 0x46199998 (about 9830.4): libm's double lies on
    /// the midpoint and rounds to 0xbeb1fa5e, where the exact value and
    /// the FPU give 0xbeb1fa5d (the QEMU oracle would show libm's). No
    /// facing or arc tangent is that angle, and no direction in 0 to 8 is;
    /// a direction that is a stored float (a person's saved heading, a
    /// raw animator direction) is not bounded by the game, so one of
    /// about 12510.45 eighths would meet it, and one past about 41700
    /// leaves the checked range: those are **unverified**. A value used
    /// unrounded (the inline form, as the sidestep's 0x58f431 does) keeps
    /// 53 of the FPU's 64 bits, which is **unverified** at rounding
    /// boundaries.
    ///
    /// Not modelled: at 2^63 and above `FCOS` leaves its operand and sets
    /// C2. The runtime then reduces by 2*pi rounded to 64 bits with
    /// `FPREM1` (0x637197..0x6371a9, constant 0x68955a), and inline code
    /// keeps the operand. libm reduces exactly. No caller gets near that.
    /// An infinity or NaN gives NaN in every form (the runtime's 0x6371b4
    /// path returns its indefinite, 0x6dd3c0).
    pub fn cos(x: F32) -> Self {
        let value = libm::cos(f64::from(x.to_f32()));
        Self::from_f64_bits(value.to_bits())
    }

    /// `FSIN` of a stored float, in radians, as [`Ext::cos`]: the inline
    /// form (0x5c3a3c) keeps 64 bits, and the C runtime's `sin` (0x636de4,
    /// the same code as `cos` from 0x636e02, reducing at 0x636e27..0x636e39)
    /// returns a double through 0x641bcb. The same exhaustive check and
    /// the same caveats apply. A negative zero stays negative, as `FSIN`
    /// leaves it.
    pub fn sin(x: F32) -> Self {
        let value = libm::sin(f64::from(x.to_f32()));
        Self::from_f64_bits(value.to_bits())
    }

    #[inline]
    pub fn abs(self) -> Self {
        match self.class {
            Class::Nan => Self::NAN,
            _ => Self {
                negative: false,
                ..self
            },
        }
    }

    #[inline]
    pub fn is_nan(self) -> bool {
        self.class == Class::Nan
    }

    #[inline]
    pub fn is_zero(self) -> bool {
        self.class == Class::Zero
    }

    /// True for values below zero (not `-0`, not NaN).
    #[inline]
    pub fn is_negative(self) -> bool {
        self.negative && matches!(self.class, Class::Finite | Class::Infinite)
    }

    #[inline]
    fn magnitude_cmp(self, other: Self) -> Ordering {
        let rank = |c: Class| match c {
            Class::Zero => 0,
            Class::Finite => 1,
            Class::Infinite | Class::Nan => 2,
        };
        rank(self.class).cmp(&rank(other.class)).then_with(|| {
            if self.class == Class::Finite {
                (self.exponent, self.mantissa).cmp(&(other.exponent, other.mantissa))
            } else {
                Ordering::Equal
            }
        })
    }
}

impl Neg for Ext {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        match self.class {
            Class::Nan => Self::NAN,
            _ => Self {
                negative: !self.negative,
                ..self
            },
        }
    }
}

impl Add for Ext {
    type Output = Self;
    #[inline]
    fn add(self, other: Self) -> Self {
        use Class::*;
        match (self.class, other.class) {
            (Nan, _) | (_, Nan) => Self::NAN,
            (Infinite, Infinite) if self.negative != other.negative => Self::NAN,
            (Infinite, _) => self,
            (_, Infinite) => other,
            (Zero, Zero) => Self::zero(self.negative && other.negative),
            (Zero, _) => other,
            (_, Zero) => self,
            (Finite, Finite) => {
                let base = self.exponent.max(other.exponent);
                // Three guard bits plus a jammed sticky bit keep enough of
                // any discarded tail to round correctly, including after
                // cancellation.
                let aligned = |v: Self| -> u128 {
                    let distance = (base - v.exponent) as u32;
                    if distance <= 3 {
                        return u128::from(v.mantissa) << (3 - distance);
                    }
                    let shift = distance - 3;
                    if shift >= 64 {
                        return 1;
                    }
                    let sticky = v.mantissa & ((1u64 << shift) - 1) != 0;
                    u128::from((v.mantissa >> shift) | u64::from(sticky))
                };
                let (a, b) = (aligned(self), aligned(other));
                if self.negative == other.negative {
                    Self::finite(self.negative, a + b, base - 3)
                } else if a >= b {
                    // Exact cancellation gives +0 in round-to-nearest.
                    Self::finite(self.negative && a != b, a - b, base - 3)
                } else {
                    Self::finite(other.negative, b - a, base - 3)
                }
            }
        }
    }
}

impl Sub for Ext {
    type Output = Self;
    #[inline]
    fn sub(self, other: Self) -> Self {
        self + -other
    }
}

impl Mul for Ext {
    type Output = Self;
    #[inline]
    fn mul(self, other: Self) -> Self {
        use Class::*;
        let negative = self.negative ^ other.negative;
        match (self.class, other.class) {
            (Nan, _) | (_, Nan) => Self::NAN,
            (Infinite, Zero) | (Zero, Infinite) => Self::NAN,
            (Infinite, _) | (_, Infinite) => Self::infinity(negative),
            (Zero, _) | (_, Zero) => Self::zero(negative),
            (Finite, Finite) => Self::finite(
                negative,
                u128::from(self.mantissa) * u128::from(other.mantissa),
                self.exponent + other.exponent,
            ),
        }
    }
}

impl Div for Ext {
    type Output = Self;
    fn div(self, other: Self) -> Self {
        use Class::*;
        let negative = self.negative ^ other.negative;
        match (self.class, other.class) {
            (Nan, _) | (_, Nan) => Self::NAN,
            (Infinite, Infinite) | (Zero, Zero) => Self::NAN,
            (Infinite, _) => Self::infinity(negative),
            (_, Infinite) => Self::zero(negative),
            (_, Zero) => Self::infinity(negative),
            (Zero, _) => Self::zero(negative),
            (Finite, Finite) => {
                let shift = if self.mantissa >= other.mantissa {
                    63
                } else {
                    64
                };
                let numerator = u128::from(self.mantissa) << shift;
                let denominator = u128::from(other.mantissa);
                let mut quotient = numerator / denominator;
                let remainder = numerator % denominator;
                quotient += u128::from(
                    remainder * 2 > denominator
                        || remainder * 2 == denominator && quotient & 1 != 0,
                );
                Self::finite(negative, quotient, self.exponent - other.exponent - shift)
            }
        }
    }
}

impl PartialEq for Ext {
    fn eq(&self, other: &Self) -> bool {
        self.partial_cmp(other) == Some(Ordering::Equal)
    }
}

impl PartialOrd for Ext {
    /// Numeric order, like `FCOM`: NaN is unordered and `-0 == +0`.
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        if self.is_nan() || other.is_nan() {
            return None;
        }
        if self.is_zero() && other.is_zero() {
            return Some(Ordering::Equal);
        }
        let below = |v: &Self| v.negative && !v.is_zero();
        Some(match (below(self), below(other)) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => self.magnitude_cmp(*other),
            (true, true) => other.magnitude_cmp(*self),
        })
    }
}

#[cfg(test)]
mod tests;
