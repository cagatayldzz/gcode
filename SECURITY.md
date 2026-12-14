# Security policy

## Reporting a vulnerability

Please **do not open a public issue** for a security problem. Report it privately with GitHub's
[private vulnerability reporting](https://github.com/cagatayldzz/gcode/security/advisories/new) (the **Security** tab of the repository →
**Report a vulnerability**). Include what you found, the version, the steps to reproduce it and what an attacker could do with it.

What you can expect:

| Step | Target |
| --- | --- |
| Acknowledgement that the report arrived | within 3 working days |
| First assessment (accepted, needs more information, or not a vulnerability) | within 7 days |
| A fix or a mitigation for a confirmed high or critical problem | within 30 days |
| Public advisory | after the fix is released, with credit to you unless you prefer otherwise |

These are targets of a small project, not guarantees. Please give us the time to fix the problem before you publish it.

## Supported versions

Only the latest release receives security fixes. Update from **Settings → About**; updates are checked before they are installed.

## What is in scope

The application, its command line tool and the release process: handling of tokens and stored secrets, workspace trust, requests to hosting
services, updates, and the files the app writes. How these are protected, and what is assumed about each, is in the
[threat model](docs/security.md#threat-model). Problems in a dependency are in scope when the app is affected; report others to that project.

## How we look for problems ourselves

CI checks the Rust dependencies against the RustSec advisory database and the history for secrets on every change and every week. The process
is in [docs/security.md](docs/security.md).
