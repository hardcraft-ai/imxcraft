// SPDX-License-Identifier: Apache-2.0
//! Measurements, whether they can be trusted, and the alarm engine. A demonstration: nothing here has been approved for any
//! use where somebody or something could come to harm.
//!
//! The crate has no dependencies and needs only `alloc`, so that the same code can later run on a
//! microcontroller of its own. Requirement numbers (ALM-xx, DAT-xx) refer to `docs/requirements.md`.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod alarm;
pub mod model;
pub use alarm::*;
pub use model::*;
