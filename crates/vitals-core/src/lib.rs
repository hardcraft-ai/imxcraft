// SPDX-License-Identifier: Apache-2.0
//! Vital-sign model and alarm engine for demonstrations. NOT a medical device.
//!
//! The crate has no dependencies and needs only `alloc`, so that the same code can later run on a
//! microcontroller of its own. Requirement numbers (ALM-xx, DAT-xx) refer to the project's requirement list.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod alarm;
pub mod model;
pub use alarm::*;
pub use model::*;
