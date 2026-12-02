//! Unit tests for the structured lifter.

use super::*;
use crate::compile::compile_antics;
use crate::verify::{EquivOptions, EquivResult, check_bhav_equivalent};

mod comments;
mod padding;
mod primitives;
mod regressions;
mod roundtrip;
