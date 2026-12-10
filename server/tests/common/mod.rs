//! Shared integration/functional test harness.
//!
//! Lives in `tests/common/` (not `tests/common.rs`) so Cargo does not treat it
//! as a standalone test binary. Every harness item is `pub` because each test
//! target compiles its own copy of this module; `allow(dead_code)` keeps the
//! targets that use only part of the harness warning-free.
//!
//! Contents:
//! - `app` — application/router harness (in-process and over-the-wire);
//! - `db` — isolated libSQL file harness for repository tests;
//! - `containers` — opt-in Docker mock-upstream harness.

#![allow(dead_code)]

pub mod app;
pub mod containers;
pub mod db;
