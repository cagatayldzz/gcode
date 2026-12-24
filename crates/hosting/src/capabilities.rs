//! What each hosting service can do here, stated once. Features ask [`Provider::supports`] instead of matching on the provider, and
//! a request that a service cannot serve is refused with the same sentence everywhere, before anything is sent.

use crate::{accounts::Provider, error::ErrorKind, error::HostingError};

/// One thing the app can ask of a hosting service.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability {
  /// List the repositories of the account, for cloning.
  Repositories,
  /// List and open pull requests (merge requests on GitLab).
  PullRequests,
  /// Read the reviews and checks of a pull request, and send a review.
  Reviews,
  /// List, rerun and cancel workflow runs, and read job logs.
  WorkflowRuns,
  /// Read the rules that protect a branch.
  BranchProtection,
  /// Rename a repository on the service.
  RenameRepository,
  /// Connect an account by signing in in the browser instead of pasting a token.
  DeviceFlow,
  /// Read GitHub Projects boards.
  ProjectBoards,
}

impl Capability {
  /// Every capability, in the order they are documented.
  pub const ALL: [Capability; 8] = [
    Capability::Repositories,
    Capability::PullRequests,
    Capability::Reviews,
    Capability::WorkflowRuns,
    Capability::BranchProtection,
    Capability::RenameRepository,
    Capability::DeviceFlow,
    Capability::ProjectBoards,
  ];

  /// The feature as a user would name it in a sentence, for a message that says it is not available.
  pub fn label(self) -> &'static str {
    match self {
      Self::Repositories => "repository lists",
      Self::PullRequests => "pull requests",
      Self::Reviews => "reviews",
      Self::WorkflowRuns => "workflow runs",
      Self::BranchProtection => "branch protection",
      Self::RenameRepository => "renaming a repository",
      Self::DeviceFlow => "signing in in the browser",
      Self::ProjectBoards => "project boards",
    }
  }
}

// What each provider serves.
impl Provider {
  /// Whether the app can use `capability` with this service.
  pub fn supports(self, capability: Capability) -> bool {
    match capability {
      Capability::Repositories | Capability::PullRequests | Capability::RenameRepository => true,
      // Only GitHub has these APIs wired up here.
      Capability::Reviews | Capability::WorkflowRuns | Capability::DeviceFlow | Capability::ProjectBoards => self == Provider::GitHub,
      // Azure DevOps keeps branch policies in a different API that is not read yet.
      Capability::BranchProtection => self != Provider::AzureDevOps,
    }
  }

  /// Refuses with a message that names the feature and the service when the service cannot do it.
  pub fn require(self, capability: Capability) -> Result<(), HostingError> {
    if self.supports(capability) {
      Ok(())
    } else {
      Err(HostingError::new(ErrorKind::Other, format!("Using {} with {} is not available yet.", capability.label(), self.label())))
    }
  }
}
