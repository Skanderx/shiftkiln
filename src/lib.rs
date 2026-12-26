//! Shiftkiln's CLI and native app share the same queue, dispatch policy and worker.
mod activity;
mod agents;
pub use agents::{AgentSettings, ChangeRisk, ReviewMode};
mod decisions;
mod design;
mod evidence;
pub use decisions::*;
pub use evidence::{CheckAlert, CheckRecord, Verification};
mod capture;
mod check;
mod claude;
mod codex;
mod factory;
pub use factory::{Assignment, Benchmark, Factory, ReplayPlan, Route};
mod foreman;
pub use foreman::{Answer, Brief, Foreman};
mod harness;
mod hold;
mod launch;
pub mod memory;
mod model;
pub use launch::Trial;
mod provider;
mod review;
mod store;
mod worker;
mod worktree;

pub use activity::*;
pub use harness::REVIEWER;
pub use model::*;
pub use provider::Meter;
pub use review::*;
pub use store::{Store, Submission};
pub use worker::Worker;

#[cfg(feature = "desktop")]
pub mod desktop;
