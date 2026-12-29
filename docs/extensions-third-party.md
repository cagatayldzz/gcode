# Third-party extensions: design

**Status: a design, not built.** Today every extension is a crate compiled into the app ([Extensions](./extensions.md)). A third
party can write one against the versioned contract and offer it as a change to this repository; the app cannot load code it was
not built with. This page is the design for when it can.

## Isolation

An extension from outside runs as a **WebAssembly component** inside the app (Wasmtime), one instance per panel and window, on a
background thread as panels already run.

- The guest gets no WASI filesystem, network, environment or process access. Its only imports are the functions of `Host`.
- The host limits memory and stops a call that runs too long; a trapped or stopped instance shows an error in its panel and is
  started again only on request.
- The contract already fits: a panel is a state machine that takes an `Event` and field texts and returns `Effect`s and a
  declarative `View`. These become a WIT interface with the same version number. `Task` and native views such as
  `ShowDevice` are not offered to guests.

| Alternative | Why not |
| --- | --- |
| Native dynamic libraries | no isolation, no stable Rust ABI |
| A child process per extension | isolation needs a sandbox per platform; heavier |
| An embedded script engine | one language for authors, and a second contract to keep |

## Permissions

The manifest of a package lists what it asks for; nothing else is granted, and the user sees the list before installing.

| Permission | Capability | Rule |
| --- | --- | --- |
| `own-data` | `OwnData` | always granted |
| `repository-read` | `Network`, `GET` only | trusted projects, shown on the extension's page |
| `repository-write` | `Network`, other methods | separate consent, trusted projects |
| `project-files` | `ProjectFiles` | read only, trusted projects |
| `open-url` | `Effect::OpenUrl` | the address is shown before it opens for hosts not listed in the manifest |

Processes (`Process`) are never granted to a third-party extension. Account tokens and the secrets list are never passed to a
guest; `Host::request` signs requests itself. An update that asks for more is not installed until the user agrees.

## Distribution

- A package is an archive of `extension.toml` (id, name, publisher, version, `contract = "1.0"`, permissions, settings), the
  component and an icon, at most a few megabytes.
- An index is a Git repository of this project: one entry per package version with its download address, SHA-256 and the
  publisher's Ed25519 public key. Adding or changing an entry is a reviewed pull request. No marketplace server and no accounts.
- The app verifies digest and signature before unpacking, refuses another publisher key for a known id, and keeps packages under
  the data directory. A revoked version is listed in the index and switched off at the next refresh.
- Installing from a local file is a developer setting with the same permission prompt.

## Built-in integrations first

A third-party runtime is a large surface to keep secure, so integrations that are wanted by many are built in first, in this
order:

1. **Actions** (the `planned` entry): runs of the repository's CI. Uses only `repository-read`, so it also proves the contract
   against a second service integration.
2. **Scanning**: needs processes and project files, which only a built-in extension may have.
3. **YouTube Music**: remains announced; it needs an account flow that no capability offers yet and does not serve the core work
   of the app. **Spotify** is built in and signs in with the user's own app registration ([Extensions](./extensions.md#spotify)).

The runtime is worth building when someone needs an integration that should not live in this repository. Before that: publish
the WIT file, move one built-in (Notes, which only needs `own-data`) onto it, and measure the cost in size and start time.
