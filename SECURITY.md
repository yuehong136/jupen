# Security

Please report vulnerabilities privately through [GitHub security advisories](https://github.com/yuehong136/jupen/security/advisories/new), not in a public issue. Include the version (`jupen --version`) and the steps to reproduce.

Only the latest release gets fixes. The app updates itself.

We especially want to hear about:

- an API key reaching an address it was not entered for, or being written to a file or log
- text from a password field being read
- a way to make the app install an update we did not sign
- text on a web page or in a message changing what Jupen does, beyond what it writes

## How updates are checked

The app looks for a new version when it starts and every four hours. The update list is signed with Ed25519, and the public key is built into the app. It also checks the size and SHA-256 of the file, and runs it once to see that it starts, before switching over.

It switches when nobody is using the computer, and tells you afterwards what changed. The version before is kept until you have seen that, so you can go back. A version you left, or one that would not start, is not installed again.

Releases are built by GitHub Actions with a build provenance attestation. You can check a download with:

```sh
gh attestation verify Jupen-Setup.exe --repo yuehong136/jupen
```

The Mac app is the exception. GitHub builds it, and a maintainer then signs it on their own computer with a certificate that never leaves it (`scripts/sign.mjs`), so the attestation does not match the file you download. `SHA256SUMS` and the signed update list do. We made that certificate ourselves. It tells macOS that a new version is still Jupen, so the permission you gave carries over, but it is not an Apple Developer ID, and macOS still warns you if you download the app in a browser.

When a Mac updates itself, the old version hands your keys to the new one through a pipe, and the new one saves them in the Keychain under its own name. Nothing is written to disk on the way.

The Windows installer is not code-signed yet.
