# Release checklist

1. Confirm the scope, target commit, workspace version, changelog, maintained platforms and outstanding hardware limitations. Check free disk space, the working tree and the destination application. Preserve existing installs and user data.
2. Run the checks in CONTRIBUTING.md including both test profiles. Inspect the native UI, try an invalid destination and exercise MCP with generated input. Review CI on the exact commit. Distinguish native runner tests, desktop launches and real tapes.
3. On macOS, run `scripts/package-macos.sh` from the workspace. Use the native toolchain, Apple command-line tools and Python 3.9+. The script builds the default release without the preview feature. It creates a new staging folder under target, embeds the command-line tools, docs, notices and icon in the application, signs it ad hoc, verifies it, and writes a ZIP plus SHA-256 sidecar under dist. The ZIP targets the build Mac's architecture. A local signature provides neither Developer ID distribution nor notarization.
4. Check the notices against the native Cargo tree, including packages using shared terms and bundled font licenses. Unpack into a new directory. Check `codesign --verify --deep --strict`, the bundle version, the binary's version and the SHA-256 sidecar. Scan the entire candidate for personal paths and credentials. Do not ship the preview render executable, private evidence or build caches.
5. For an authorized release tag the exact reviewed commit with `vX.Y.Z`. Push the tag and publish the verified asset and checksums from that tag. Download or stream back the assets and compare digests. Record any target without a published package. Do not move an existing release tag.
6. Install the verified bundle under Applications only if authorized. Exit prior instances first. For an update move the previous app aside for rollback. Recheck signing and run the installed CLI and MCP. To revert, quit, restore the previous bundle and check its version. Archives stay in the operator's chosen folders.
7. Update the handoff. Document any format break and add rejection or migration tests. Preserve readers for previously published formats. Remove isolated build output after verification. Never remove an operator's data, shared caches or an active build.

The binary distribution is for Apple silicon. Windows and Linux source builds and tests use the same Rust lockfile. No other OS installer is part of this release.

## Built-in updater

The application queries the [latest stable release](https://docs.github.com/en/rest/releases/releases#get-the-latest-release). Use a tag of the form v1.2.3 and publish the exact ZIP name the packaging script produces. The metadata must advertise its SHA-256 digest. Check the installed application's `run check_update` after publication. The official repository and GitHub's HTTPS distribution are the trust boundary for this ad hoc build. A digest from the same channel cannot independently authenticate the publisher.

On Apple silicon the operator approves a specific newer version locally. The installer checks the latest version again, uses bounded HTTPS requests, verifies the digest, extracts a restricted file set in Applications and checks version, architecture, bundle ID and code signature. An existing Apple signing team and a passing Gatekeeper assessment must be preserved. The replacement uses an atomic exchange and attempts rollback if the launch request fails. It cannot detect crashes after Launch Services accepts that request. Only the installed application can be replaced. The source-build workflow remains available on all platforms.

With a freshly produced package, exercise the actual ZIP extractor, identity checks and code signature validation without replacing the running application.

```sh
TC_TEST_ZIP="$PWD/dist/TapeCraft-0.1.4-macos-arm64.zip" cargo test --locked -p tapecraft-update packaged_app_validation -- --ignored
```
