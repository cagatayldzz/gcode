//! The version of the contract between the app and its extensions (docs/extensions.md, "Contract version").

use std::fmt;

/// A version of the contract. A new `major` changes or removes something extensions rely on; a new `minor` only adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContractVersion {
  pub major: u16,
  pub minor: u16,
}

/// The first published contract, which an extension is taken to need when it says nothing else.
pub const FIRST_CONTRACT: ContractVersion = ContractVersion::new(1, 0);

/// The contract this build of the app offers. Raise it with every change of the public items of this crate.
pub const CONTRACT: ContractVersion = ContractVersion::new(1, 4);

impl ContractVersion {
  /// The version `major.minor`.
  pub const fn new(major: u16, minor: u16) -> Self {
    Self { major, minor }
  }

  /// Whether an app offering this version can run an extension that needs `required`: the same major version, and every
  /// addition the extension uses.
  pub const fn supports(self, required: Self) -> bool {
    self.major == required.major && self.minor >= required.minor
  }
}

impl fmt::Display for ContractVersion {
  /// `major.minor`.
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(formatter, "{}.{}", self.major, self.minor)
  }
}
