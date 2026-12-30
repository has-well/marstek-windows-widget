//! Everything in Marstek Widget that does not depend on Windows: the protocol of the battery, calculations,
//! storage and texts.
//!
//! The crate shows nothing and keeps no threads. [`monitor::Monitor`] decides what to ask one battery and when,
//! [`fleet::Fleet`] keeps the monitors of all batteries, [`protocol`] does the asking, and [`display`] turns the result into texts for the interface.
#![forbid(unsafe_code)]

pub mod analysis;
pub mod battery;
pub mod clock;
pub mod diagnostics;
pub mod display;
pub mod fleet;
pub mod format;
pub mod history;
pub mod monitor;
pub mod overview;
pub mod power_events;
pub mod protocol;
pub mod reading;
pub mod requests;
pub mod settings;
pub mod texts;

#[cfg(test)]
mod testing;
