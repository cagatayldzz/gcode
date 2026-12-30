//! Checks provider requests, authentication headers, and response parsing through a local HTTP server.

use std::{
  io::{Read, Write},
  net::TcpListener,
  sync::mpsc,
  thread,
};
use ws_hosting::{
  branch_protection, check_access, close_pull_request, create_pull_request, current_name, default_branch, merge_pull_request, pull_requests,
  repositories, repository_request, verify, Account, Connection, NewPullRequest, Provider, RepoRef, TokenAccess,
};

struct Request {
  method: String,
  target: String,
  headers: String,
  body: String,
}

/// Answers every request with what `route` says and reports each request it saw.
fn serve(route: impl Fn(&str, &str) -> (u16, String) + Send + 'static) -> (String, mpsc::Receiver<Request>) {
  serve_with_headers(move |method, target| {
    let (status, body) = route(method, target);
    (status, Vec::new(), body)
  })
}

/// Like [`serve`], with response headers.
fn serve_with_headers(
  route: impl Fn(&str, &str) -> (u16, Vec<(&'static str, &'static str)>, String) + Send + 'static,
) -> (String, mpsc::Receiver<Request>) {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let base = format!("http://{}", listener.local_addr().unwrap());
  let (sender, receiver) = mpsc::channel();
  thread::spawn(move || {
    for stream in listener.incoming() {
      let Ok(mut stream) = stream else { break };
      let mut data = Vec::new();
      let mut buffer = [0u8; 4096];
      loop {
        let read = stream.read(&mut buffer).unwrap_or(0);
        data.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&data).to_string();
        if let Some((head, rest)) = text.split_once("\r\n\r\n") {
          let length = head
            .lines()
            .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|value| value.trim().parse::<usize>().unwrap_or(0)))
            .unwrap_or(0);
          if rest.len() >= length {
            break;
          }
        }
        if read == 0 {
          break;
        }
      }
      let text = String::from_utf8_lossy(&data).to_string();
      let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
      let mut first = head.lines().next().unwrap_or("").split(' ');
      let (method, target) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
      let (status, extra, answer) = route(&method, &target);
      let _ = sender.send(Request { method, target, headers: head.to_ascii_lowercase(), body: body.to_string() });
      let extra: String = extra.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
      let response = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        answer.len()
      );
      let _ = stream.write_all(response.as_bytes());
    }
  });
  (base, receiver)
}

fn connection(provider: Provider, base: &str, organization: Option<&str>) -> Connection {
  Connection {
    account: Account { provider, host: base.into(), organization: organization.map(str::to_string), username: "me".into(), issue: None },
    token: "pat".into(),
  }
}

fn github_repo() -> RepoRef {
  RepoRef { provider: Provider::GitHub, namespace: "octo".into(), name: "app".into(), project: None }
}

#[test]
fn github_verifies_lists_and_opens_pull_requests() {
  let (base, requests) = serve(|method, target| {
    match (method, target) {
    ("GET", "/api/v3/user") => (200, r#"{"login":"octocat"}"#.into()),
    ("GET", t) if t.starts_with("/api/v3/user/repos") => (200, r#"[{"full_name":"octo/app","clone_url":"https://h/octo/app.git","private":true,"description":"An app"}]"#.into()),
    ("GET", t) if t.starts_with("/api/v3/repos/octo/app/pulls") => (
      200,
      r#"[{"number":7,"title":"Fix it","user":{"login":"octocat"},"html_url":"https://h/octo/app/pull/7","draft":true,"head":{"ref":"fix"},"base":{"ref":"main"}}]"#.into(),
    ),
    ("POST", "/api/v3/repos/octo/app/pulls") => (201, r#"{"number":8,"title":"New","user":{"login":"octocat"},"html_url":"https://h/octo/app/pull/8","head":{"ref":"feature"},"base":{"ref":"main"}}"#.into()),
    ("GET", "/api/v3/repos/octo/app") => (200, r#"{"default_branch":"develop"}"#.into()),
    _ => (404, "{}".into()),
  }
  });
  let github = connection(Provider::GitHub, &base, None);
  assert_eq!(verify(&github).unwrap(), "octocat");
  let first = requests.recv().unwrap();
  assert!(first.headers.contains("authorization: bearer pat") && first.headers.contains(&format!("user-agent: {}", ws_product::slug())));

  let found = repositories(&github).unwrap();
  assert_eq!((found[0].name.as_str(), found[0].clone_url.as_str(), found[0].private), ("octo/app", "https://h/octo/app.git", true));

  let open = pull_requests(&github, &github_repo()).unwrap();
  assert_eq!((open[0].number, open[0].title.as_str(), open[0].author.as_str(), open[0].draft), (7, "Fix it", "octocat", true));
  assert_eq!((open[0].source.as_str(), open[0].target.as_str()), ("fix", "main"));

  assert_eq!(default_branch(&github, &github_repo()).unwrap(), "develop");
  let created = create_pull_request(
    &github,
    &github_repo(),
    &NewPullRequest {
      title: "New".into(),
      description: "Body".into(),
      source: "feature".into(),
      target: "main".into(),
      draft: false,
      work_item: Some(5),
    },
  )
  .unwrap();
  assert_eq!((created.number, created.url.as_str()), (8, "https://h/octo/app/pull/8"));
  let post = std::iter::from_fn(|| requests.try_recv().ok()).find(|request| request.method == "POST").unwrap();
  let body: serde_json::Value = serde_json::from_str(&post.body).unwrap();
  assert_eq!(
    (body["head"].as_str(), body["base"].as_str(), body["title"].as_str(), body["draft"].as_bool()),
    (Some("feature"), Some("main"), Some("New"), Some(false))
  );
  // GitHub links the issue through the description.
  assert_eq!(body["body"], "Body\n\nCloses #5");
}

#[test]
fn gitlab_names_the_project_by_its_encoded_path_and_marks_drafts() {
  let (base, requests) = serve(|method, target| match (method, target) {
    ("GET", "/api/v4/user") => (200, r#"{"username":"gl"}"#.into()),
    ("GET", t) if t.starts_with("/api/v4/projects?") => (
      200,
      r#"[{"path_with_namespace":"grp/sub/app","http_url_to_repo":"https://h/grp/sub/app.git","visibility":"private","description":null}]"#.into(),
    ),
    ("POST", "/api/v4/projects/grp%2Fsub%2Fapp/merge_requests") => (
      201,
      r#"{"iid":3,"title":"Draft: Work","author":{"username":"gl"},"web_url":"https://h/mr/3","source_branch":"w","target_branch":"main"}"#.into(),
    ),
    ("GET", t) if t.starts_with("/api/v4/projects/grp%2Fsub%2Fapp/merge_requests") => (
      200,
      r#"[{"iid":3,"title":"Work","author":{"username":"gl"},"web_url":"https://h/mr/3","draft":false,"source_branch":"w","target_branch":"main"}]"#
        .into(),
    ),
    _ => (404, "{}".into()),
  });
  let gitlab = connection(Provider::GitLab, &base, None);
  let repository = RepoRef { provider: Provider::GitLab, namespace: "grp/sub".into(), name: "app".into(), project: None };
  assert_eq!(verify(&gitlab).unwrap(), "gl");
  assert!(requests.recv().unwrap().headers.contains("private-token: pat"));
  assert_eq!(repositories(&gitlab).unwrap()[0].name, "grp/sub/app");
  assert_eq!(pull_requests(&gitlab, &repository).unwrap()[0].number, 3);
  let created = create_pull_request(
    &gitlab,
    &repository,
    &NewPullRequest { title: "Work".into(), description: String::new(), source: "w".into(), target: "main".into(), draft: true, work_item: None },
  )
  .unwrap();
  assert_eq!(created.number, 3);
  let post = std::iter::from_fn(|| requests.try_recv().ok()).find(|request| request.method == "POST").unwrap();
  let body: serde_json::Value = serde_json::from_str(&post.body).unwrap();
  assert_eq!((body["title"].as_str(), body["source_branch"].as_str()), (Some("Draft: Work"), Some("w")));
  assert_eq!(post.target, "/api/v4/projects/grp%2Fsub%2Fapp/merge_requests");
}

#[test]
fn azure_devops_signs_in_with_a_basic_header_and_builds_pull_request_links() {
  let (base, requests) = serve(|method, target| {
    match (method, target) {
    ("GET", t) if t.starts_with("/contoso/_apis/projects") => (200, r#"{"count":1,"value":[{"name":"Shop"}]}"#.into()),
    ("GET", t) if t.starts_with("/contoso/_apis/git/repositories?") => (
      200,
      r#"{"value":[{"name":"shop","remoteUrl":"https://contoso@dev.azure.com/contoso/Shop/_git/shop","project":{"name":"Shop","visibility":"private"}}]}"#.into(),
    ),
    ("POST", t) if t.starts_with("/contoso/Shop/_apis/git/repositories/shop/pullrequests") => {
      (201, r#"{"pullRequestId":12,"title":"T","createdBy":{"displayName":"Me"},"sourceRefName":"refs/heads/f","targetRefName":"refs/heads/main"}"#.into())
    }
    ("GET", t) if t.starts_with("/contoso/Shop/_apis/git/repositories/shop?") => (200, r#"{"defaultBranch":"refs/heads/main"}"#.into()),
    _ => (404, "{}".into()),
  }
  });
  let azure = connection(Provider::AzureDevOps, &base, Some("contoso"));
  let repository = RepoRef { provider: Provider::AzureDevOps, namespace: "contoso".into(), name: "shop".into(), project: Some("Shop".into()) };
  assert_eq!(verify(&azure).unwrap(), "contoso");
  assert!(requests.recv().unwrap().headers.contains("authorization: basic onbhda=="), "the token is sent as the password, with no user name");
  let listed = repositories(&azure).unwrap();
  assert_eq!(
    (listed[0].name.as_str(), listed[0].clone_url.as_str(), listed[0].private),
    ("Shop/shop", "https://dev.azure.com/contoso/Shop/_git/shop", true)
  );
  assert_eq!(default_branch(&azure, &repository).unwrap(), "main");
  let created = create_pull_request(
    &azure,
    &repository,
    &NewPullRequest {
      title: "T".into(),
      description: String::new(),
      source: "f".into(),
      target: "main".into(),
      draft: false,
      work_item: Some(11287),
    },
  )
  .unwrap();
  assert_eq!((created.number, created.source.as_str(), created.target.as_str()), (12, "f", "main"));
  assert_eq!(created.url, format!("{base}/contoso/Shop/_git/shop/pullrequest/12"));
  let post = std::iter::from_fn(|| requests.try_recv().ok()).find(|request| request.method == "POST").unwrap();
  let body: serde_json::Value = serde_json::from_str(&post.body).unwrap();
  assert_eq!((body["sourceRefName"].as_str(), body["targetRefName"].as_str()), (Some("refs/heads/f"), Some("refs/heads/main")));
  // The work item is linked by the request itself, not by words in its description.
  assert_eq!((body["workItemRefs"][0]["id"].as_str(), body["description"].as_str()), (Some("11287"), Some("")));
}

#[test]
fn a_rejected_token_and_a_missing_organization_say_what_is_wrong() {
  let (base, _) = serve(|_, _| (401, r#"{"message":"Bad credentials"}"#.into()));
  assert_eq!(verify(&connection(Provider::GitHub, &base, None)).unwrap_err().kind, ws_hosting::ErrorKind::Auth);
  // Azure DevOps answers a bad token with a sign-in page and status 200.
  let (page, _) = serve(|_, _| (200, "<html>Sign in</html>".into()));
  assert_eq!(verify(&connection(Provider::AzureDevOps, &page, Some("contoso"))).unwrap_err().kind, ws_hosting::ErrorKind::Auth);
  assert!(verify(&connection(Provider::AzureDevOps, &page, None)).unwrap_err().message.contains("organization"));
  let (forbidden, _) = serve(|_, _| (403, r#"{"message":"Resource not accessible"}"#.into()));
  assert!(verify(&connection(Provider::GitHub, &forbidden, None)).unwrap_err().message.contains("lacks a permission"));
}

#[test]
fn a_classic_github_token_reports_its_scopes_and_expiry() {
  let (full, _) = serve_with_headers(|_, _| {
    (200, vec![("X-OAuth-Scopes", "repo, read:org"), ("github-authentication-token-expiration", "2027-03-01 00:00:00 UTC")], "{}".into())
  });
  let access = check_access(&connection(Provider::GitHub, &full, None));
  assert_eq!(access, TokenAccess { read: Some(true), write: Some(true), pull_requests: Some(true), expires: Some("2027-03-01 00:00:00 UTC".into()) });
  assert!(access.warnings(Provider::GitHub).is_empty() && access.unchecked(Provider::GitHub).is_none());

  let (narrow, _) = serve_with_headers(|_, _| (200, vec![("X-OAuth-Scopes", "read:user")], "{}".into()));
  let access = check_access(&connection(Provider::GitHub, &narrow, None));
  assert_eq!((access.read, access.write, access.pull_requests), (Some(false), Some(false), Some(false)));
  let warnings = access.warnings(Provider::GitHub);
  assert!(warnings.iter().any(|warning| warning.contains("cannot push") && warning.contains("`repo`")), "{warnings:?}");
}

#[test]
fn a_fine_grained_github_token_can_only_be_tried_for_reading() {
  let (base, _) = serve(|_, target| if target.starts_with("/api/v3/user/repos") { (200, "[]".into()) } else { (200, "{}".into()) });
  let access = check_access(&connection(Provider::GitHub, &base, None));
  assert_eq!((access.read, access.write, access.pull_requests), (Some(true), None, None));
  assert!(access.warnings(Provider::GitHub).is_empty(), "nothing is known to be missing");
  assert!(access.unchecked(Provider::GitHub).unwrap().contains("not checked"));
}

#[test]
fn a_gitlab_token_reports_whether_it_has_the_api_scope() {
  let (api, _) = serve(|_, _| (200, r#"{"scopes":["api"],"expires_at":"2027-01-01"}"#.into()));
  let access = check_access(&connection(Provider::GitLab, &api, None));
  assert_eq!((access.read, access.write, access.pull_requests, access.expires.as_deref()), (Some(true), Some(true), Some(true), Some("2027-01-01")));

  let (git_only, _) = serve(|_, _| (200, r#"{"scopes":["read_repository","write_repository"]}"#.into()));
  let access = check_access(&connection(Provider::GitLab, &git_only, None));
  assert_eq!((access.read, access.write, access.pull_requests), (Some(true), Some(true), Some(false)));
  assert!(access.warnings(Provider::GitLab).iter().any(|warning| warning.contains("pull requests") && warning.contains("`api`")));

  let (old, _) = serve(|_, _| (404, "{}".into()));
  assert_eq!(check_access(&connection(Provider::GitLab, &old, None)), TokenAccess::default());
}

#[test]
fn an_azure_devops_token_is_tried_for_reading_and_the_rest_stays_unknown() {
  let (base, _) =
    serve(|_, target| if target.starts_with("/contoso/_apis/git/repositories") { (200, r#"{"value":[]}"#.into()) } else { (404, "{}".into()) });
  let access = check_access(&connection(Provider::AzureDevOps, &base, Some("contoso")));
  assert_eq!((access.read, access.write, access.pull_requests), (Some(true), None, None));
  assert!(access.warnings(Provider::AzureDevOps).is_empty());
  assert!(access.unchecked(Provider::AzureDevOps).unwrap().contains("Code: Read & write"));
}

#[test]
fn a_refused_request_names_the_permission_the_service_needs() {
  let (base, _) = serve(|_, _| (403, r#"{"message":"nope"}"#.into()));
  let error = create_pull_request(
    &connection(Provider::AzureDevOps, &base, Some("contoso")),
    &RepoRef { provider: Provider::AzureDevOps, namespace: "contoso".into(), name: "r".into(), project: Some("p".into()) },
    &NewPullRequest { title: "t".into(), description: String::new(), source: "a".into(), target: "b".into(), draft: false, work_item: None },
  )
  .unwrap_err();
  assert!(error.message.contains("Code: Read & write"), "{error}");
}

#[test]
fn permissions_are_probed_without_changing_anything() {
  use ws_hosting::verify_permissions;
  // A token that may push and open pull requests: the push advertisement is given, the empty pull request is "unprocessable".
  let (base, requests) = serve(|method, target| match (method, target) {
    ("GET", t) if t.starts_with("/o/r.git/info/refs?service=git-receive-pack") => (200, "001e# service=git-receive-pack\n".into()),
    ("POST", "/api/v3/repos/octo/app/pulls") => (422, r#"{"message":"Validation Failed"}"#.into()),
    _ => (404, "{}".into()),
  });
  let github = connection(Provider::GitHub, &base, None);
  let report = verify_permissions(&github, &github_repo(), &format!("{base}/o/r.git"));
  assert_eq!(report, report_of(Some(true), Some(true)));
  assert!(report.missing(Provider::GitHub).is_empty());
  let probe = requests.recv().unwrap();
  assert_eq!(probe.method, "GET");
  assert!(probe.headers.contains("authorization: basic bwu6cgf0"), "the token is the password of a Basic login: {}", probe.headers);
  let post = requests.recv().unwrap();
  assert_eq!((post.method.as_str(), post.body.replace(char::is_whitespace, "").as_str()), ("POST", "{}"), "the pull request probe is empty");

  // A read-only token: the push advertisement and pull requests are refused.
  let (read_only, _) = serve(|_, _| (403, r#"{"message":"Resource not accessible by personal access token"}"#.into()));
  let github = connection(Provider::GitHub, &read_only, None);
  let report = verify_permissions(&github, &github_repo(), &format!("{read_only}/o/r.git"));
  assert_eq!(report, report_of(Some(false), Some(false)));
  let missing = report.missing(Provider::GitHub);
  assert!(missing[0].contains("push") && missing[0].contains("Contents: Read and write"), "{missing:?}");
  assert!(missing[1].contains("pull requests") && missing[1].contains("Pull requests: Read and write"), "{missing:?}");

  // An answer that says nothing (the service is down) leaves it unknown instead of blaming the token.
  let (down, _) = serve(|_, _| (500, "{}".into()));
  let github = connection(Provider::GitHub, &down, None);
  let report = verify_permissions(&github, &github_repo(), &format!("{down}/o/r.git"));
  assert_eq!(report, report_of(None, None));
  assert!(report.missing(Provider::GitHub).is_empty());
}

fn report_of(push: Option<bool>, pull_requests: Option<bool>) -> ws_hosting::PermissionReport {
  ws_hosting::PermissionReport { push, pull_requests }
}

#[test]
fn errors_say_whether_the_account_is_the_problem() {
  use std::time::Duration;
  use ws_hosting::{ErrorKind, HostingError};
  let credential = [ErrorKind::Auth, ErrorKind::Permission];
  let others = [ErrorKind::NotFound, ErrorKind::RateLimited(Duration::ZERO), ErrorKind::Network, ErrorKind::Invalid, ErrorKind::Other];
  for kind in credential {
    let error = HostingError::new(kind, "refused");
    assert!(error.is_credential_problem() && error.advice().is_some(), "{kind:?}");
  }
  assert!(others.iter().all(|kind| !HostingError::new(*kind, "failed").is_credential_problem()));
  assert_eq!(String::from(HostingError::new(ErrorKind::Other, "as it was")), "as it was");
}

#[test]
fn a_repository_is_renamed_on_each_service_and_the_name_it_ends_up_with_is_returned() {
  use ws_hosting::rename_repository;

  let (base, requests) = serve(|method, target| match (method, target) {
    ("PATCH", "/api/v3/repos/octo/app") => (200, r#"{"name":"new-name"}"#.into()),
    ("PUT", "/api/v4/projects/group%2Fsub%2Fapp") => (200, r#"{"name":"New Name","path":"New-Name"}"#.into()),
    ("PATCH", t) if t.starts_with("/org/_apis/git/repositories/Proj/app") || t.starts_with("/org/Proj/_apis/git/repositories/app") => {
      (200, r#"{"name":"New Name"}"#.into())
    }
    _ => (404, r#"{"message":"Not Found"}"#.into()),
  });

  let github = connection(Provider::GitHub, &base, None);
  assert_eq!(rename_repository(&github, &github_repo(), "new name").unwrap(), "new-name", "GitHub's own spelling comes back");
  let request = requests.recv().unwrap();
  assert_eq!((request.method.as_str(), request.target.as_str()), ("PATCH", "/api/v3/repos/octo/app"));
  let body: serde_json::Value = serde_json::from_str(&request.body).unwrap();
  assert_eq!(body["name"], "new name");

  let gitlab = connection(Provider::GitLab, &base, None);
  let repository = RepoRef { provider: Provider::GitLab, namespace: "group/sub".into(), name: "app".into(), project: None };
  assert_eq!(rename_repository(&gitlab, &repository, "New Name").unwrap(), "New-Name", "GitLab's address uses the path");
  let request = requests.recv().unwrap();
  assert_eq!(request.method, "PUT");
  let body: serde_json::Value = serde_json::from_str(&request.body).unwrap();
  assert_eq!((body["path"].as_str(), body["name"].as_str()), (Some("New-Name"), Some("New Name")));

  let azure = connection(Provider::AzureDevOps, &base, Some("org"));
  let repository = RepoRef { provider: Provider::AzureDevOps, namespace: "org".into(), name: "app".into(), project: Some("Proj".into()) };
  assert_eq!(rename_repository(&azure, &repository, "New Name").unwrap(), "New Name");
  assert_eq!(requests.recv().unwrap().method, "PATCH");
}

#[test]
fn renaming_a_repository_refuses_unusable_names_and_reports_the_services_refusal() {
  use ws_hosting::rename_repository;

  let (base, requests) = serve(|_, _| (403, r#"{"message":"Must have admin rights to Repository."}"#.into()));
  let github = connection(Provider::GitHub, &base, None);

  assert!(rename_repository(&github, &github_repo(), "  ").is_err());
  assert!(rename_repository(&github, &github_repo(), "a/b").is_err());
  assert!(requests.try_recv().is_err(), "nothing was sent for an unusable name");

  let error = rename_repository(&github, &github_repo(), "fine").unwrap_err();
  assert!(error.message.contains("renaming a repository needs") && error.message.contains("Administration"), "{error}");
}

#[test]
fn a_renamed_repository_is_found_through_the_redirect_of_its_old_name() {
  let (base, _requests) = serve_with_headers(|method, target| match (method, target) {
    ("GET", "/api/v3/repos/octo/app") => (301, vec![("Location", "/api/v3/repositories/42")], "{}".into()),
    ("GET", "/api/v3/repositories/42") => (200, Vec::new(), r#"{"name":"tool"}"#.into()),
    _ => (404, Vec::new(), "{}".into()),
  });
  let github = connection(Provider::GitHub, &base, None);
  assert_eq!(current_name(&github, &github_repo()).unwrap(), "tool");
}

#[test]
fn an_extension_can_only_reach_the_open_repository_with_the_accounts_token() {
  let (base, requests) = serve(|method, target| match (method, target) {
    ("GET", "/api/v3/repos/octo/app/issues?state=open") => (200, "[]".into()),
    ("PATCH", "/api/v3/repos/octo/app/issues/3") => (200, r#"{"number":3}"#.into()),
    _ => (404, "{}".into()),
  });
  let github = connection(Provider::GitHub, &base, None);
  let repo = github_repo();
  assert!(repository_request(&github, &repo, "GET", "/repos/octo/app/issues?state=open", None).is_ok());
  let sent = requests.recv().unwrap();
  assert!(sent.headers.contains("authorization: bearer pat"));
  assert!(repository_request(&github, &repo, "PATCH", "/repos/octo/app/issues/3", Some(serde_json::json!({"state": "closed"}))).is_ok());
  for (method, path) in [
    ("GET", "/repos/octo/other/issues"),
    ("GET", "/repos/octo/app2/issues"),
    ("GET", "/repos/octo/app/../other/issues"),
    ("GET", "/user"),
    ("GET", "/repos/octo/app//issues"),
    ("TRACE", "/repos/octo/app/issues"),
  ] {
    assert!(repository_request(&github, &repo, method, path, None).is_err(), "{method} {path} is refused");
  }
  assert!(requests.try_recv().is_ok(), "only the two allowed requests reached the service");
  assert!(requests.try_recv().is_err());
  let azure = connection(Provider::AzureDevOps, &base, Some("org"));
  assert!(repository_request(&azure, &repo, "GET", "/x", None).is_err());
}

/// A label or milestone with a space in its name can be asked for with a `%20`, but an escape that could hide a way out of the repository is refused.
#[test]
fn an_extension_may_escape_names_but_not_paths() {
  let (base, requests) = serve(|_, _| (200, "[]".into()));
  let github = connection(Provider::GitHub, &base, None);
  let repo = github_repo();
  for path in
    ["/repos/octo/app/issues?labels=good%20first%20issue", "/repos/octo/app/labels/good%20first", "/repos/octo/app/issues?labels=%C3%A9t%C3%A9"]
  {
    assert!(repository_request(&github, &repo, "GET", path, None).is_ok(), "{path} is allowed");
  }
  for path in [
    "/repos/octo/app/%2e%2e/other",
    "/repos/octo/app/%2E%2E/other",
    "/repos/octo/app/issues%2F1",
    "/repos/octo/app/issues%5c1",
    "/repos/octo/app/issues?x=%25",
    "/repos/octo/app/issues?x=%0a",
    "/repos/octo/app/issues?x=%zz",
    "/repos/octo/app/issues?x=%2",
  ] {
    assert!(repository_request(&github, &repo, "GET", path, None).is_err(), "{path} is refused");
  }
  assert_eq!(std::iter::from_fn(|| requests.try_recv().ok()).count(), 3, "only the harmless escapes reached the service");
}

#[test]
fn an_extension_reaches_only_the_work_items_of_the_open_azure_project() {
  let (base, requests) = serve(|method, target| match (method, target) {
    ("POST", "/contoso/Shop%20Board/_apis/wit/workitems/$Task?api-version=7.1") => (200, r#"{"id":1}"#.into()),
    _ => (404, "{}".into()),
  });
  let azure = connection(Provider::AzureDevOps, &base, Some("contoso"));
  let repository = RepoRef { provider: Provider::AzureDevOps, namespace: "contoso".into(), name: "shop".into(), project: Some("Shop Board".into()) };
  let patch = serde_json::json!([{"op": "add", "path": "/fields/System.Title", "value": "T"}]);
  assert!(repository_request(&azure, &repository, "POST", "/Shop%20Board/_apis/wit/workitems/$Task?api-version=7.1", Some(patch)).is_ok());
  let sent = requests.recv().unwrap();
  assert!(sent.headers.contains("content-type: application/json-patch+json"), "work items are changed with patch operations: {}", sent.headers);
  for path in [
    "/Shop%20Board/_apis/git/repositories/shop",
    "/Shop%20Board/_apis/wit/../git/x",
    "/Other/_apis/wit/workitems/1",
    "/Shop%20Board/_apis/wit/%2e%2e/git",
    "/_apis/projects",
  ] {
    assert!(repository_request(&azure, &repository, "GET", path, None).is_err(), "{path} is refused");
  }
  assert!(requests.try_recv().is_err(), "nothing else reached the service");
}

/// A GitHub account with more than 300 repositories and 100 PRs returns every page in provider order.
#[test]
fn github_lists_repositories_and_pull_requests_beyond_the_first_pages() {
  let (base, requests) = serve_with_headers(|_, target| {
    let (path, query) = target.split_once('?').unwrap();
    let page = query.split('&').find_map(|parameter| parameter.strip_prefix("page=")).unwrap_or("1").parse::<usize>().unwrap();
    let repositories = path.ends_with("/repos");
    let total = if repositories { 345 } else { 112 };
    let start = (page - 1) * 100;
    let rows: Vec<_> = (start..(start + 100).min(total))
      .map(|index| {
        if repositories {
          serde_json::json!({"full_name": format!("octo/repo-{index}"), "clone_url": format!("https://example.com/octo/repo-{index}")})
        } else {
          serde_json::json!({"number": index + 1, "title": format!("PR {index}")})
        }
      })
      .collect();
    let next = match (repositories, page) {
      (true, 1) => Some("</api/v3/user/repos?page=2>; rel=\"next\""),
      (true, 2) => Some("</api/v3/user/repos?page=3>; rel=\"next\""),
      (true, 3) => Some("</api/v3/user/repos?page=4>; rel=\"next\""),
      (false, 1) => Some("<?page=2>; rel=\"next\""),
      _ => None,
    };
    (200, next.map(|value| vec![("Link", value)]).unwrap_or_default(), serde_json::to_string(&rows).unwrap())
  });
  let connection = connection(Provider::GitHub, &base, None);
  let found = repositories(&connection).unwrap();
  assert_eq!(found.len(), 345);
  assert_eq!(found.last().unwrap().name, "octo/repo-344");
  let found = pull_requests(&connection, &github_repo()).unwrap();
  assert_eq!(found.len(), 112);
  assert_eq!(found.last().unwrap().number, 112);
  assert_eq!(requests.try_iter().count(), 6);
}

/// GitLab's page header works without Link and cache reuse is surfaced to the caller.
#[test]
fn gitlab_continues_using_the_next_page_header_and_reports_cache_reuse() {
  let (base, _) = serve_with_headers(|_, target| {
    if target.ends_with("&page=2") {
      (200, Vec::new(), r#"[{"path_with_namespace":"group/second"}]"#.into())
    } else {
      (200, vec![("X-Next-Page", "2")], r#"[{"path_with_namespace":"group/first"}]"#.into())
    }
  });
  let connection = connection(Provider::GitLab, &base, None);
  let first = ws_hosting::repository_page(&connection, None).unwrap();
  let next = ws_hosting::repository_page(&connection, first.next.as_ref()).unwrap();
  assert_eq!(next.items[0].name, "group/second");
  assert!(next.next.is_none());
  assert!(ws_hosting::repository_page(&connection, None).unwrap().status.unwrap().contains("cached"));
}

/// Azure DevOps PR lists use the documented offset after a full page.
#[test]
fn azure_devops_fetches_the_next_pull_request_offset() {
  let (base, requests) = serve(|_, target| {
    let numbers = if target.ends_with("&$skip=100") { 101..104 } else { 1..101 };
    let rows: Vec<_> = numbers.map(|number| serde_json::json!({"pullRequestId": number})).collect();
    (200, serde_json::json!({"value": rows}).to_string())
  });
  let connection = connection(Provider::AzureDevOps, &base, Some("org"));
  let repo = RepoRef { provider: Provider::AzureDevOps, namespace: "project".into(), name: "app".into(), project: Some("project".into()) };
  assert_eq!(pull_requests(&connection, &repo).unwrap().len(), 103);
  assert!(requests.try_iter().last().unwrap().target.ends_with("&$skip=100"));
}

/// A provider cannot use a continuation to send the account token to a different origin.
#[test]
fn a_cross_origin_pagination_link_is_refused() {
  let (base, _) = serve_with_headers(|_, _| (200, vec![("Link", "<https://example.com/other>; rel=\"next\"")], "[]".into()));
  let connection = connection(Provider::GitHub, &base, None);
  let error = repositories(&connection).unwrap_err();
  assert!(error.message.contains("different address"), "{error}");
}

#[test]
fn github_lists_runs_jobs_and_changes_a_run() {
  let (base, requests) = serve(|method, target| {
    match (method, target) {
    ("GET", t) if t.starts_with("/api/v3/repos/octo/app/actions/runs/9/jobs") => (
      200,
      r#"{"jobs":[{"id":5,"name":"test","status":"completed","conclusion":"failure","steps":[{"name":"build","status":"completed","conclusion":"failure"}]}]}"#.into(),
    ),
    ("GET", t) if t.starts_with("/api/v3/repos/octo/app/actions/runs") => (
      200,
      r#"{"workflow_runs":[{"id":9,"name":"CI","display_title":"Fix it","status":"completed","conclusion":"failure","head_branch":"main","event":"push","html_url":"https://h/r/9"},{"id":10,"status":"queued","conclusion":null}]}"#.into(),
    ),
    ("POST", "/api/v3/repos/octo/app/actions/runs/9/rerun") => (201, "{}".into()),
    ("POST", "/api/v3/repos/octo/app/actions/runs/10/cancel") => (403, r#"{"message":"Resource not accessible"}"#.into()),
    _ => (404, "{}".into()),
  }
  });
  let github = connection(Provider::GitHub, &base, None);
  let page = ws_hosting::workflow_run_page(&github, &github_repo(), None).unwrap();
  assert_eq!(page.items.len(), 2);
  assert_eq!((page.items[0].name.as_str(), page.items[0].conclusion.as_deref(), page.items[0].branch.as_str()), ("CI", Some("failure"), "main"));
  assert_eq!((page.items[1].status.as_str(), page.items[1].conclusion.clone()), ("queued", None));
  let jobs = ws_hosting::workflow_jobs(&github, &github_repo(), 9).unwrap();
  assert_eq!((jobs[0].id, jobs[0].steps[0].name.as_str()), (5, "build"));
  ws_hosting::rerun_workflow_run(&github, &github_repo(), 9).unwrap();
  let refused = ws_hosting::cancel_workflow_run(&github, &github_repo(), 10).unwrap_err();
  assert_eq!(refused.kind, ws_hosting::ErrorKind::Permission);
  let seen: Vec<_> = std::iter::from_fn(|| requests.try_recv().ok()).map(|request| (request.method, request.target)).collect();
  assert!(seen.contains(&("POST".into(), "/api/v3/repos/octo/app/actions/runs/9/rerun".into())));
}

#[test]
fn other_services_have_no_workflow_runs() {
  let gitlab = connection(Provider::GitLab, "http://127.0.0.1:9", None);
  let error = ws_hosting::workflow_run_page(&gitlab, &github_repo(), None).err().unwrap();
  assert!(error.message.contains("not available"), "{error}");
}

#[test]
fn a_job_log_is_read_from_the_signed_address_without_the_token_and_bounded() {
  // The log host sees no credential; the API host answers with a redirect to it.
  let (logs, log_requests) =
    serve(|_, _| (200, format!("{}\nAPI_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789ab\nend", "x".repeat(ws_hosting::LOG_LIMIT + 100))));
  let target = format!("{logs}/signed");
  let (base, _) =
    serve_with_headers(move |_, _| (302, vec![("Location", Box::leak(target.clone().into_boxed_str()) as &'static str)], String::new()));
  let log = ws_hosting::job_log(&connection(Provider::GitHub, &base, None), &github_repo(), 5).unwrap();
  assert!(log.truncated);
  assert!(log.text.len() <= ws_hosting::LOG_LIMIT);
  let request = log_requests.recv().unwrap();
  assert!(!request.headers.contains("authorization"), "{}", request.headers);
}

#[test]
fn a_missing_log_permission_is_reported_as_one() {
  let (base, _) = serve(|_, _| (403, "{}".into()));
  let error = ws_hosting::job_log(&connection(Provider::GitHub, &base, None), &github_repo(), 5).unwrap_err();
  assert_eq!(error.kind, ws_hosting::ErrorKind::Permission);
}

#[test]
fn review_status_keeps_the_latest_verdict_and_reads_the_checks() {
  let (base, _) = serve(|method, target| {
    match (method, target) {
    ("GET", "/api/v3/repos/octo/app/pulls/7") => (200, r#"{"head":{"sha":"abc123"}}"#.into()),
    ("GET", t) if t.starts_with("/api/v3/repos/octo/app/pulls/7/reviews") => (
      200,
      r#"[{"user":{"login":"ann"},"state":"CHANGES_REQUESTED"},{"user":{"login":"bob"},"state":"APPROVED"},{"user":{"login":"ann"},"state":"APPROVED"},{"user":{"login":"bob"},"state":"COMMENTED"}]"#.into(),
    ),
    ("GET", t) if t.starts_with("/api/v3/repos/octo/app/commits/abc123/check-runs") => (
      200,
      r#"{"check_runs":[{"name":"build","status":"completed","conclusion":"success"},{"name":"lint","status":"in_progress","conclusion":null}]}"#.into(),
    ),
    _ => (404, "{}".into()),
  }
  });
  let status = ws_hosting::review_status(&connection(Provider::GitHub, &base, None), &github_repo(), 7).unwrap();
  assert_eq!(status.head, "abc123");
  let verdicts: Vec<_> = status.reviews.iter().map(|review| (review.author.as_str(), review.state.as_str())).collect();
  assert!(verdicts.len() == 2 && verdicts.contains(&("ann", "APPROVED")) && verdicts.contains(&("bob", "APPROVED")));
  assert_eq!((status.checks[0].conclusion.as_deref(), status.checks[1].conclusion.as_deref()), (Some("success"), None));
}

#[test]
fn a_review_is_sent_against_a_commit_and_asking_for_changes_needs_words() {
  let (base, requests) = serve(|method, target| match (method, target) {
    ("GET", "/api/v3/repos/octo/app/pulls/7") => (200, r#"{"head":{"sha":"abc123"}}"#.into()),
    ("POST", "/api/v3/repos/octo/app/pulls/7/reviews") => (200, "{}".into()),
    _ => (404, "{}".into()),
  });
  let github = connection(Provider::GitHub, &base, None);
  let line = ws_hosting::LineComment { path: "src/a.rs".into(), line: 12, old_side: false, body: "Why?".into() };
  ws_hosting::submit_review(&github, &github_repo(), 7, "abc123", ws_hosting::Verdict::RequestChanges, "Please fix", &[line]).unwrap();
  assert_eq!(requests.recv().unwrap().method, "GET");
  let sent = requests.recv().unwrap();
  let body: serde_json::Value = serde_json::from_str(&sent.body).unwrap();
  assert_eq!(
    (body["commit_id"].as_str(), body["event"].as_str(), body["comments"][0]["line"].as_u64()),
    (Some("abc123"), Some("REQUEST_CHANGES"), Some(12))
  );
  let silent = ws_hosting::submit_review(&github, &github_repo(), 7, "abc123", ws_hosting::Verdict::RequestChanges, "  ", &[]).unwrap_err();
  assert_eq!(silent.kind, ws_hosting::ErrorKind::Invalid);
  assert!(requests.try_recv().is_err(), "nothing is sent for a review that is refused locally");
}

#[test]
fn line_comments_are_read_from_text_and_unsafe_places_are_refused() {
  let comment = ws_hosting::LineComment::parse(" src/a.rs:12  Why is this needed? ").unwrap();
  assert_eq!((comment.path.as_str(), comment.line, comment.body.as_str()), ("src/a.rs", 12, "Why is this needed?"));
  for bad in ["", "src/a.rs:12", "src/a.rs Why", "src/a.rs:0 x", "src/a.rs:x y", "../etc/passwd:1 x", "/abs:1 x", ":3 x"] {
    assert!(ws_hosting::LineComment::parse(bad).is_err(), "{bad:?} should be refused");
  }
}

#[test]
fn a_review_of_an_outdated_diff_says_to_refresh() {
  let (base, _) = serve(|method, _| match method {
    "GET" => (200, r#"{"head":{"sha":"old"}}"#.into()),
    _ => (422, r#"{"message":"Line could not be resolved"}"#.into()),
  });
  let line = ws_hosting::LineComment { path: "a".into(), line: 1, old_side: false, body: "x".into() };
  let error =
    ws_hosting::submit_review(&connection(Provider::GitHub, &base, None), &github_repo(), 7, "old", ws_hosting::Verdict::Comment, "", &[line])
      .unwrap_err();
  assert!(error.message.contains("refresh"), "{}", error.message);
  let gitlab = connection(Provider::GitLab, "http://127.0.0.1:9", None);
  assert!(ws_hosting::review_status(&gitlab, &github_repo(), 7).unwrap_err().message.contains("not available"));
}

#[test]
fn the_device_flow_hands_out_a_code_then_waits_slows_down_and_returns_the_token() {
  let polls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
  let counter = polls.clone();
  let (base, requests) = serve(move |method, target| match (method, target) {
    ("POST", "/login/device/code") => (
      200,
      r#"{"device_code":"dc","user_code":"ABCD-1234","verification_uri":"https://github.com/login/device","interval":5,"expires_in":900}"#.into(),
    ),
    ("POST", "/login/oauth/access_token") => match counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
      0 => (200, r#"{"error":"authorization_pending"}"#.into()),
      1 => (200, r#"{"error":"slow_down","interval":10}"#.into()),
      2 => (200, r#"{"access_token":"gho_secret","token_type":"bearer"}"#.into()),
      3 => (200, r#"{"error":"access_denied"}"#.into()),
      _ => (200, r#"{"error":"expired_token"}"#.into()),
    },
    _ => (404, "{}".into()),
  });
  let code = ws_hosting::start_device_flow(&base, "client-1", "repo").unwrap();
  assert_eq!((code.user_code.as_str(), code.interval.as_secs()), ("ABCD-1234", 5));
  let sent: serde_json::Value = serde_json::from_str(&requests.recv().unwrap().body).unwrap();
  assert_eq!((sent["client_id"].as_str(), sent["scope"].as_str()), (Some("client-1"), Some("repo")));
  let poll = || ws_hosting::poll_device_flow(&base, "client-1", &code).unwrap();
  assert_eq!(poll(), ws_hosting::Poll::Pending);
  assert_eq!(poll(), ws_hosting::Poll::SlowDown(std::time::Duration::from_secs(10)));
  assert_eq!(poll(), ws_hosting::Poll::Token("gho_secret".into()));
  assert_eq!(poll(), ws_hosting::Poll::Denied);
  assert_eq!(poll(), ws_hosting::Poll::Expired);
  assert!(ws_hosting::start_device_flow(&base, " ", "repo").is_err());
}

#[test]
fn branch_protection_is_read_with_its_rules_and_left_unknown_where_there_is_none() {
  let (base, requests) = serve(|_, target| match target {
    target if target.contains("/repository/branches/main") => (200, r#"{"protected":true,"can_push":false}"#.into()),
    target if target.contains("/rules/branches/main") => {
      (200, r#"[{"type":"pull_request","parameters":{"required_approving_review_count":2}},{"type":"non_fast_forward"}]"#.into())
    }
    target if target.contains("/branches/main") => {
      (200, r#"{"protected":true,"protection":{"required_status_checks":{"contexts":["build"]}}}"#.into())
    }
    _ => (404, r#"{"message":"Not Found"}"#.into()),
  });
  let repository = |provider| RepoRef { provider, namespace: "octo".into(), name: "tool".into(), project: None };
  let github = connection(Provider::GitHub, &base, None);
  let found = branch_protection(&github, &repository(Provider::GitHub), "main").unwrap().unwrap();
  assert!(found.protected);
  assert_eq!(
    found.rules,
    ["The check “build” has to pass.", "Changes go through a pull request with 2 approving review(s).", "Force pushes are refused."]
  );
  assert_eq!(branch_protection(&github, &repository(Provider::GitHub), "gone").unwrap(), None);
  let gitlab = connection(Provider::GitLab, &base, None);
  let found = branch_protection(&gitlab, &repository(Provider::GitLab), "main").unwrap().unwrap();
  assert_eq!(found.rules, ["You cannot push to it directly; open a merge request."]);
  let azure = connection(Provider::AzureDevOps, &base, Some("octo"));
  assert_eq!(branch_protection(&azure, &repository(Provider::AzureDevOps), "main").unwrap(), None);
  drop(requests);
}

#[test]
fn a_pull_request_diff_keeps_renames_omits_binaries_and_marks_outdated_comments() {
  let (base, _) = serve(|_, target| match target {
    t if t.starts_with("/api/v3/repos/octo/app/pulls/7/files") => (
      200,
      r#"[{"filename":"new.rs","previous_filename":"old.rs","status":"renamed","patch":"@@ -1 +1 @@\n-a\n+b"},
          {"filename":"logo.png","status":"added"},
          {"filename":"gone.rs","status":"removed","patch":"@@ -1 +0,0 @@\n-x"}]"#
        .into(),
    ),
    t if t.starts_with("/api/v3/repos/octo/app/pulls/7/comments") => (
      200,
      r#"[{"user":{"login":"ann"},"path":"new.rs","line":1,"body":"ok"},{"user":{"login":"bob"},"path":"new.rs","line":null,"body":"old"}]"#.into(),
    ),
    _ => (404, "{}".into()),
  });
  let diff = ws_hosting::pull_request_diff(&connection(Provider::GitHub, &base, None), &github_repo(), 7).unwrap();
  assert!(diff.patch.contains("rename from old.rs\nrename to new.rs\n--- a/old.rs\n+++ b/new.rs\n@@ -1 +1 @@\n-a\n+b\n"), "{}", diff.patch);
  assert!(diff.patch.contains("--- a/gone.rs\n+++ /dev/null\n"));
  assert_eq!(diff.omitted, ["logo.png"]);
  assert_eq!((diff.comments[0].line, diff.comments[1].line), (Some(1), None));
}

#[test]
fn a_review_the_token_may_not_send_says_so_and_a_removed_line_is_on_the_left() {
  let (base, requests) = serve(|method, _| match method {
    "GET" => (200, r#"{"head":{"sha":"abc"}}"#.into()),
    _ => (403, r#"{"message":"Resource not accessible by personal access token"}"#.into()),
  });
  let line = ws_hosting::LineComment { path: "a".into(), line: 2, old_side: true, body: "why removed?".into() };
  let error =
    ws_hosting::submit_review(&connection(Provider::GitHub, &base, None), &github_repo(), 7, "abc", ws_hosting::Verdict::Comment, "", &[line])
      .unwrap_err();
  assert_eq!(error.kind, ws_hosting::ErrorKind::Permission);
  assert_eq!(requests.recv().unwrap().method, "GET");
  let body: serde_json::Value = serde_json::from_str(&requests.recv().unwrap().body).unwrap();
  assert_eq!(body["comments"][0]["side"], "LEFT");
  let azure = connection(Provider::AzureDevOps, "http://127.0.0.1:9", Some("octo"));
  assert!(ws_hosting::pull_request_diff(&azure, &github_repo(), 7).unwrap_err().message.contains("not available"));
}

/// A merge asks for one commit of the pushed head, and falls back to a merge commit where squashing is turned off.
#[test]
fn github_merges_a_pull_request_at_the_pushed_commit() {
  let tries = std::sync::atomic::AtomicUsize::new(0);
  let (base, requests) = serve(move |method, target| match (method, target) {
    ("PUT", "/api/v3/repos/octo/app/pulls/8/merge") => match tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
      0 => (405, r#"{"message":"Squash merges are not allowed on this repository."}"#.into()),
      _ => (200, r#"{"merged":true}"#.into()),
    },
    _ => (404, "{}".into()),
  });
  let github = connection(Provider::GitHub, &base, None);

  merge_pull_request(&github, &github_repo(), 8, "abc123").unwrap();

  let (first, second) = (requests.recv().unwrap(), requests.recv().unwrap());
  assert!(first.body.contains(r#""merge_method": "squash""#) && first.body.contains(r#""sha": "abc123""#), "{}", first.body);
  assert!(second.body.contains(r#""merge_method": "merge""#), "{}", second.body);
}

/// Closing a request only changes its state.
#[test]
fn github_closes_a_pull_request() {
  let (base, requests) = serve(|method, target| match (method, target) {
    ("PATCH", "/api/v3/repos/octo/app/pulls/8") => (200, "{}".into()),
    _ => (404, "{}".into()),
  });

  close_pull_request(&connection(Provider::GitHub, &base, None), &github_repo(), 8).unwrap();

  let body = requests.recv().unwrap().body;
  assert!(body.contains(r#""state": "closed""#), "{body}");
}

#[test]
fn write_access_is_asked_once_without_changing_anything() {
  use ws_hosting::write_access;
  // A token that may open pull requests but not issues.
  let (base, requests) = serve(|method, target| match (method, target) {
    ("POST", "/api/v3/repos/octo/app/pulls") => (422, r#"{"message":"Validation Failed"}"#.into()),
    ("POST", "/api/v3/repos/octo/app/issues") => (403, r#"{"message":"Resource not accessible by personal access token"}"#.into()),
    _ => (404, "{}".into()),
  });
  let github = connection(Provider::GitHub, &base, None);
  let access = write_access(&github, &github_repo());
  assert_eq!((access.issues, access.pull_requests), (Some(false), Some(true)));
  for _ in 0..2 {
    assert_eq!(requests.recv().unwrap().body.replace(char::is_whitespace, ""), "{}");
  }
  // The answer is kept, until the user asks for a fresh one.
  assert_eq!(write_access(&github, &github_repo()), access);
  assert!(requests.try_recv().is_err());
  github.expire();
  write_access(&github, &github_repo());
  assert_eq!(requests.recv().unwrap().method, "POST");
}

#[test]
fn a_rate_limit_is_not_taken_for_a_missing_permission() {
  use ws_hosting::write_access;
  let (base, _) = serve_with_headers(|_, _| (403, vec![("x-ratelimit-remaining", "0")], "{}".into()));
  let access = write_access(&connection(Provider::GitHub, &base, None), &github_repo());
  assert_eq!((access.issues, access.pull_requests), (None, None));
}

#[test]
fn azure_work_item_access_is_asked_with_validation_only() {
  use ws_hosting::write_access;
  let (base, requests) = serve(|_, target| if target.contains("/wit/workitems/") { (400, "{}".into()) } else { (401, "{}".into()) });
  let azure = connection(Provider::AzureDevOps, &base, Some("contoso"));
  let repository = RepoRef { provider: Provider::AzureDevOps, namespace: "contoso".into(), name: "app".into(), project: Some("web".into()) };
  let access = write_access(&azure, &repository);
  assert_eq!((access.issues, access.pull_requests), (Some(true), Some(false)));
  let probe = [requests.recv().unwrap(), requests.recv().unwrap()].into_iter().find(|request| request.body.trim() == "[]").unwrap();
  assert!(probe.headers.contains("content-type: application/json-patch+json"), "{}", probe.headers);
}
