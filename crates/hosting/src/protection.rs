//! Branch protection, as far as a service says it: whether a branch is protected and what that asks of a change. Reading only.

use crate::{api::encode, Connection, ErrorKind, HostingError, Provider, RepoRef};
use serde_json::Value;

/// What a service says about one branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchProtection {
  pub protected: bool,
  /// What a change to the branch has to go through, in words. Empty when the service did not say or hides it from this token.
  pub rules: Vec<String>,
}

/// Reads how a branch is protected. `None` when the service offers no answer the app understands (Azure DevOps) or the branch is
/// not on the service yet.
pub fn branch_protection(connection: &Connection, repository: &RepoRef, branch: &str) -> Result<Option<BranchProtection>, HostingError> {
  let api = connection.api();
  let found = |result: Result<Value, HostingError>| match result {
    Ok(value) => Ok(Some(value)),
    Err(error) if error.kind == ErrorKind::NotFound => Ok(None),
    Err(error) => Err(error),
  };
  match connection.account.provider {
    Provider::GitHub => {
      let base = format!("{api}/repos/{}/{}", repository.namespace, repository.name);
      let Some(answer) = found(connection.get(&format!("{base}/branches/{}", encode(branch))))? else { return Ok(None) };
      let protected = answer["protected"].as_bool().unwrap_or(false);
      let mut rules = Vec::new();
      for check in answer["protection"]["required_status_checks"]["contexts"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        rules.push(format!("The check “{check}” has to pass."));
      }
      // Rulesets are listed apart from classic protection; a token that may not read them still gets the answer above.
      let rulesets = connection.get(&format!("{base}/rules/branches/{}", encode(branch))).unwrap_or_default();
      for rule in rulesets.as_array().into_iter().flatten() {
        rules.push(match rule["type"].as_str().unwrap_or_default() {
          "pull_request" => match rule["parameters"]["required_approving_review_count"].as_u64().unwrap_or(0) {
            0 => "Changes go through a pull request.".into(),
            count => format!("Changes go through a pull request with {count} approving review(s)."),
          },
          "non_fast_forward" => "Force pushes are refused.".into(),
          "deletion" => "The branch cannot be deleted.".into(),
          "required_signatures" => "Commits have to be signed.".into(),
          "required_linear_history" => "Merge commits are refused.".into(),
          "required_status_checks" => "Status checks have to pass.".into(),
          "update" => "Updates are restricted.".into(),
          _ => continue,
        });
      }
      Ok(Some(BranchProtection { protected: protected || !rules.is_empty(), rules }))
    }
    Provider::GitLab => {
      let url = format!("{api}/projects/{}/repository/branches/{}", encode(&repository.full_name()), encode(branch));
      let Some(answer) = found(connection.get(&url))? else { return Ok(None) };
      let protected = answer["protected"].as_bool().unwrap_or(false);
      let mut rules = Vec::new();
      if protected && answer["can_push"].as_bool() == Some(false) {
        rules.push("You cannot push to it directly; open a merge request.".into());
      }
      Ok(Some(BranchProtection { protected, rules }))
    }
    Provider::AzureDevOps => Ok(None),
  }
}
