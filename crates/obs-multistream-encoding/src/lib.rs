//! Hardware encoder selection, media sharing identity and capacity planning.
pub mod application;
pub mod domain;

pub use application::capacity::{Totals, totals};
pub use domain::route::{Audio, Plan, PlanError, Route, Video};
