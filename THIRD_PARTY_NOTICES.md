# Third-party notices

The project's own code is licensed under the MIT License (see [LICENSE](LICENSE)). The material below is distributed with it and keeps its own
license.

## Assets built into the application

| Asset | License | Text |
| --- | --- | --- |
| Geist and Geist Mono fonts | SIL Open Font License 1.1 | [GEIST-OFL.txt](crates/ui/assets/fonts/GEIST-OFL.txt) |
| Inter font | SIL Open Font License 1.1 | [INTER-OFL.txt](crates/ui/assets/fonts/INTER-OFL.txt) |
| Seti file icons and theme mappings | MIT | [LICENSE.txt](crates/ui/assets/seti/LICENSE.txt) |
| Lucide interface icons, from `gpui-kit-assets` | ISC | `LICENSE-LUCIDE` in `DEPENDENCIES.txt` |
| Lucide icons of the iOS app's tabs and menus | ISC | [LICENSE-LUCIDE](apps/gcode-ios/LICENSE-LUCIDE) |

## Rust dependencies

Every packaged build carries `DEPENDENCIES.txt`, generated from `Cargo.lock` by `scripts/build/licenses.sh`: each crate with its version,
declared license and the license files its authors ship. The licenses a dependency may have are listed in `deny.toml`, and CI fails on any
other.

Some crates compile C libraries into the application. Their license files are in the same file, among them libgit2 (GPL-2.0 with a
linking exception that allows linking it into a program under another license), zlib, FreeType and AWS-LC.

The application also carries the TypeScript compiler and its declaration files (Apache-2.0), with the license that ships with them.
