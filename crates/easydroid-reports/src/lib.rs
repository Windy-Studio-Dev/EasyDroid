// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Native report generation API. See `schemas/report.schema.json` for the
//! serialized contract.

mod analyzer;
mod classify;
mod model;
mod redact;

pub use analyzer::{analyze, Analysis};
pub use model::*;
