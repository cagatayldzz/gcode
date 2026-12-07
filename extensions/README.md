# Extensions

The app lists these in its Extensions view and installs them on request. An extension is a package published here: a `manifest.json`,
listed in `index.json` with the SHA-256 of the manifest (`shasum -a 256 <id>/manifest.json`). **Change a manifest and its hash in the same
commit**, and raise `version`: the app refuses a download that does not match the index.

**Versions are semantic** (`major.minor.patch`, as the app's own releases) and an extension starts at `0.1.0`. Raise the patch for a fix, the minor
for a new capability (a new agent in the manifest, say) and the major for a change that breaks what the extension did before. The index and the
manifest must say the same version (a test checks it), and the app offers an *Update* only when the index's version is higher than the installed one.
A draft stays at `0.0.0` until it has a package.

A package is a `manifest.json` and the files it lists (`files`, each with its SHA-256). An extension with code of its own has a `main` script
(Rhai, run by the app in a sandbox; see `docs/extensions.md`) and says in `contributes` where it shows in the interface and in
`permissions` what the script may use. Changing a file means updating its hash in the manifest, and the manifest's hash in `index.json`
(`shasum -a 256 <file>`); a test checks all of it. Each extension owns its code, resources, and dedicated tests in its own directory. Trusted native companions are compiled from
repository source and are never downloaded by the marketplace. The Simulator companion registers the fixed device operations for its
script. AI Agent has no script and contributes compiled commands, views, and commit generation from its own directory.
See [extension architecture](../docs/extensions.md) for the boundary between the shared host and its companions.

An entry with `"status": "draft"` and no `package`/`sha256` is listed as *Coming soon* and cannot be installed (Spotify, YouTube Music, Actions and Scanning are drafts).
