//! Checks what each service can do, and that every service's failures come out as the same typed errors with the same advice.

use std::{
  io::{Read, Write},
  net::TcpListener,
  thread,
  time::Duration,
};
use ws_hosting::{cancel_workflow_run, repositories, review_status, Account, Capability, Connection, ErrorKind, HostingError, Provider, RepoRef};

/// A server that answers every request with the same status, extra header lines and body.
fn serve(status: u16, extra: &'static str, body: &'static str) -> String {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      // Read the request head so the client is not reset while it still writes.
      let mut buffer = [0u8; 4096];
      let _ = stream.read(&mut buffer);
      let response =
        format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
      let _ = stream.write_all(response.as_bytes());
    }
  });
  base
}

/// An account of `provider` whose service is at `base`.
fn connection(provider: Provider, base: &str) -> Connection {
  let organization = (provider == Provider::AzureDevOps).then(|| "contoso".to_string());
  Connection { account: Account { provider, host: base.into(), organization, username: "me".into(), issue: None }, token: "pat".into() }
}

/// The failure of listing repositories on `provider` when the service answers with `status`.
fn failure(provider: Provider, status: u16, extra: &'static str) -> HostingError {
  let base = serve(status, extra, r#"{"message":"no"}"#);
  repositories(&connection(provider, &base)).unwrap_err()
}

#[test]
fn each_service_states_what_it_can_do() {
  // Everything has repositories, pull requests and renaming.
  for provider in Provider::ALL {
    for capability in [Capability::Repositories, Capability::PullRequests, Capability::RenameRepository] {
      assert!(provider.supports(capability), "{provider:?} {capability:?}");
    }
  }
  // Reviews, workflow runs and the browser sign-in are GitHub's only.
  for capability in [Capability::Reviews, Capability::WorkflowRuns, Capability::DeviceFlow, Capability::ProjectBoards] {
    assert!(Provider::GitHub.supports(capability));
    assert!(!Provider::GitLab.supports(capability));
    assert!(!Provider::AzureDevOps.supports(capability));
  }
  // Branch protection is read on GitHub and GitLab.
  assert!(Provider::GitLab.supports(Capability::BranchProtection));
  assert!(!Provider::AzureDevOps.supports(Capability::BranchProtection));
  // Every capability has words for a message.
  assert!(Capability::ALL.iter().all(|capability| !capability.label().is_empty()));
}

#[test]
fn an_unsupported_feature_is_refused_by_name_before_a_request_is_sent() {
  let refused = Provider::GitLab.require(Capability::Reviews).unwrap_err();
  assert_eq!(refused.kind, ErrorKind::Other);
  assert_eq!(refused.message, "Using reviews with GitLab is not available yet.");
  assert!(Provider::GitHub.require(Capability::Reviews).is_ok());
  // The same refusal comes from the functions, with no server to reach.
  let unreachable = connection(Provider::AzureDevOps, "http://127.0.0.1:9");
  let repository = RepoRef { provider: Provider::AzureDevOps, namespace: "contoso".into(), name: "r".into(), project: Some("p".into()) };
  assert_eq!(review_status(&unreachable, &repository, 1).unwrap_err().message, "Using reviews with Azure DevOps is not available yet.");
  assert_eq!(cancel_workflow_run(&unreachable, &repository, 1).unwrap_err().message, "Using workflow runs with Azure DevOps is not available yet.");
}

#[test]
fn every_service_fails_in_the_same_typed_way() {
  for provider in Provider::ALL {
    assert_eq!(failure(provider, 401, "").kind, ErrorKind::Auth, "{provider:?}");
    assert_eq!(failure(provider, 403, "").kind, ErrorKind::Permission, "{provider:?}");
    assert_eq!(failure(provider, 404, "").kind, ErrorKind::NotFound, "{provider:?}");
    assert_eq!(failure(provider, 422, "").kind, ErrorKind::Invalid, "{provider:?}");
    assert_eq!(failure(provider, 500, "").kind, ErrorKind::Other, "{provider:?}");
    // A service that asks to be left alone is told apart from one that refuses.
    let limited = failure(provider, 429, "Retry-After: 30\r\n");
    assert!(matches!(limited.kind, ErrorKind::RateLimited(wait) if wait >= Duration::from_secs(1)), "{provider:?} {limited:?}");
  }
}

#[test]
fn a_service_that_cannot_be_reached_is_a_network_failure() {
  // A port that was open a moment ago and is closed now.
  let closed = {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", listener.local_addr().unwrap())
  };
  for provider in Provider::ALL {
    let error = repositories(&connection(provider, &closed)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Network, "{provider:?}: {error}");
    assert!(error.user_message().ends_with("Check the connection and try again."), "{error}");
  }
}

#[test]
fn the_text_for_the_user_adds_advice_once() {
  // A credential failure gets the advice, unless the message already sends the user to the settings.
  let plain = HostingError::new(ErrorKind::Auth, "The token was refused.");
  assert_eq!(plain.user_message(), "The token was refused. Connect the account again with a new token in Settings → Git accounts.");
  let pointing = HostingError::new(ErrorKind::Auth, "Connect it again in Settings → Git accounts.");
  assert_eq!(pointing.user_message(), pointing.message);
  // Kinds without advice are shown as they are.
  assert_eq!(HostingError::new(ErrorKind::NotFound, "Gone.").user_message(), "Gone.");
  // The real failures carry the advice for their kind.
  for provider in Provider::ALL {
    let refused = failure(provider, 401, "");
    assert!(refused.user_message().contains("Settings"), "{provider:?}");
    assert!(refused.is_credential_problem());
  }
}
