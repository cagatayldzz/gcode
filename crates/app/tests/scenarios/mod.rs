//! The screens of the catalog: the data each starts with and what is done to reach it.

use super::{Start, Step};

/// One screen: group, title, starting data and steps.
pub type Scenario = (&'static str, &'static str, Start, Vec<Step>);

/// Every screen of the catalog.
pub fn all() -> Vec<Scenario> {
  vec![("Code", "Explorer", Start::Full, vec![]), ("Start", "Empty", Start::Empty, vec![]), ("Start", "Welcome", Start::Welcome, vec![])]
}
