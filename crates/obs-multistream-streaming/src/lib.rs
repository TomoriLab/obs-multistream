//! Stream lifetime, intent and retry policy, independent of OBS and GUI runtimes.
pub mod application;
pub mod domain;

pub use application::group::{Conflict, Effect, Group, Report, Ticket};
pub use domain::controller::{Action, Controller, Event, State};
pub use domain::retry::{Failure, InvalidRetryLimit, RetryPolicy};
