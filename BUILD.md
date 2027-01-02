# dblitz - Build Instructions

> **Distribution model:** **macOS release builds are signed with a Developer ID
> identity and notarized by Apple** (since 26.7.6) — users open them normally.
> **Windows release builds are signed with a Certum Open Source Code Signing
> certificate** (releases after 26.10.0), by the two Windows legs of `release.yml` —
> see [Windows code signing](#windows-code-signing). A local Windows build is
> unsigned. Local and fork macOS builds stay ad-hoc signed
> (`"signingIdentity": "-"` in `tauri.conf.json`) unless you export
> `APPLE_SIGNING_IDENTITY` yourself — see
> [macOS code signing and notarization](#macos-code-signing-and-notarization).

## Prerequisites

- **Node.js** 26 (for frontend tooling). Pinned in `.nvmrc`; every CI
  `setup-node` step reads that file via `node-version-file`, so there is one
  source of truth. `@types/node` is held on the matching major deliberately —
  type-checking against a newer API surface than the runtime CI ships on passes
  locally and fails at runtime. Bump `.nvmrc` and `@types/node` together.
- **Rust** (latest stable via [rustup](https://rustup.rs/))
- **Python 3** on PATH as `python` on Windows or `python3` on macOS and Linux.
  The frontend test suite uses it to exercise the release workflow.
- **ripgrep** (`rg`) for release checklist verification commands
- **Windows**: Git Bash on PATH ahead of the WSL bash stub for the hook and release tests, and Visual Studio Build Tools with "Desktop development with C++" workload

## Development

### Install Dependencies

```bash
npm install
```

### Run in Development Mode

```bash
npm run tauri dev
```

Starts the Tauri dev server with hot-reload for frontend changes. Rust backend changes trigger automatic recompilation.

### Code Quality Commands

`npm run quality` runs all of the below in the order CI does. Use it before a
release; use the individual commands while iterating.

```bash
# Everything CI runs, in one command
npm run quality

# Frontend gate: typecheck (svelte-check --tsgo), lint (ESLint, type-aware,
# --max-warnings 0), format:check (Prettier) and deadcode (knip)
npm run check

# Apply Prettier
npm run format

# Rust fmt check and clippy, exactly as CI runs them
npm run check:rust

# Frontend unit tests
npm test

# Rust check (no full build)
cd src-tauri && cargo check

# Rust linter
cd src-tauri && cargo clippy --all-targets --all-features -- -D warnings

# Rust unit tests
cd src-tauri && cargo test

# Rust formatter (apply)
cd src-tauri && cargo fmt

# Rust formatter (CI-style, fails on diff)
cd src-tauri && cargo fmt --check
```

**There is no Windows cross-check from macOS.**
`cargo check --target x86_64-pc-windows-msvc` cannot run there: `ring` and
`libsqlite3-sys` have C build scripts and the MSVC toolchain does not exist on
macOS. `cfg(windows)` code edited on a Mac is verified by reading plus the
two Windows legs of `.github/workflows/checks.yml` (`windows-latest` and
`windows-11-arm`), and nothing else - push the branch and read those jobs
before tagging. On Windows, WSL covers the Linux leg
the same way (see AGENTS.md).

## Build Output

### Windows

**Portable executable** (recommended):
- `src-tauri/target/release/dblitz.exe`

**Installer** (in `src-tauri/target/release/bundle/`):
- `nsis/dblitz_x.y.z_<arch>-setup.exe` - NSIS installer (registers file associations)

`<arch>` is the architecture of the machine that built it: `x64`, or `arm64` on
Windows on ARM. CI builds ARM natively on `windows-11-arm` and uploads its
portable exe as `dblitz-arm64.exe`.

No MSI is built: `src-tauri/tauri.windows.conf.json` limits the Windows bundle
to `nsis`, and [Windows code signing](#windows-code-signing) has the reason.
The other platforms still build everything (`"targets": "all"`).

### macOS

In `src-tauri/target/release/bundle/`:
- `macos/dblitz.app` - the application bundle (what gets signed, notarized and stapled)
- `dmg/dblitz_x.y.z_<arch>.dmg` - the disk image users download
- `macos/dblitz.app.tar.gz` (+ `.sig`) - the updater payload, from `createUpdaterArtifacts`

`<arch>` is `aarch64` or `x64`. CI builds each arch with an explicit
`--target`, which inserts the triple into the path:
`src-tauri/target/<triple>/release/bundle/...`. A local build with no `--target`
uses the plain `release/` path above.

### Linux

In `src-tauri/target/release/bundle/`, one x86_64 artifact per subdirectory:
- `deb/*.deb`
- `rpm/*.rpm`
- `appimage/*.AppImage`

Only the AppImage can self-update; `.deb` and `.rpm` are owned by the package
manager.

## Updater

### Updater signing key

Every update payload is signed with a **minisign** keypair (Tauri's updater
format). Clients verify it against `plugins.updater.pubkey` in
`tauri.conf.json` before installing anything. This is independent of Apple/
Windows code signing and is *not* fixed by adding a Developer ID.

- **Private key + password: the maintainer's password manager**, and mirrored
  into the repo secrets `TAURI_SIGNING_PRIVATE_KEY` (the key file's
  **contents**) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
- **Public key: committed** in `tauri.conf.json`. Public by design.
- **This is a dblitz-only key.** Do not reuse screenpick's, or any other app's —
  one compromised or lost key would then orphan two installed bases.
- **Losing the private key permanently orphans the installed base.** A new key
  cannot sign for clients that already hold the old public key, so every existing
  user would have to find and reinstall dblitz by hand. There is no recovery
  path. Keep the password manager's store backed up.

Generating it (only ever for a *new* app, never to "fix" a lost key). Create the
entry in your password manager and generate the password there **first**, then
copy it to the clipboard — the commands below read it from there so it never
lands in shell history, a transcript, or an agent's tool log. `<key file>` is
a path outside the repository; the key file goes into the password manager
with the password:

```sh
npx tauri signer generate -w <key file> -p "$(pbpaste)" --ci
# Signed in to gh with an account that can set this repository's secrets.
gh secret set TAURI_SIGNING_PRIVATE_KEY --repo tstone-1/dblitz < <key file>
printf '%s' "$(pbpaste)" | gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo tstone-1/dblitz
```

> **The interactive form needs a real TTY.** Plain
> `npx tauri signer generate -w <key file>` prompts for the password,
> and in any non-interactive shell — an agent tool call, a CI step, a piped
> command — that prompt **panics** rather than falling back:
> `called Result::unwrap() on an Err value: PError { kind: Io, ... message: "Device not configured" }`.
> That is a missing terminal, not a broken install. Use the `-p "$(pbpaste)" --ci`
> form above, or run the interactive command in a real terminal.
>
> On Windows, `Get-Clipboard` replaces `pbpaste`; note PowerShell's `$(...)` has
> the same "expanded before exec" property, so the password still stays out of
> the command text you typed.

Then paste the contents of `<key file>.pub` into `plugins.updater.pubkey`
in `tauri.conf.json`. `src/lib/updaterConfig.test.ts` fails until you do — a build
with the committed placeholder produces artifacts no client can verify.

> Use `printf '%s'`, not `echo` — a trailing newline becomes part of the secret
> and surfaces later as a bogus "wrong password" signing failure in CI. And note
> `gh secret set` has **no** `--body-file` flag (that's `gh release`); it takes
> `-b`, `-f`, or stdin.

**Gotchas that cost time once already:**

- **The bundler reads `TAURI_SIGNING_PRIVATE_KEY` (contents), not
  `TAURI_SIGNING_PRIVATE_KEY_PATH`.** The `_PATH` form works only for the
  `tauri signer sign` CLI. With just `_PATH` set, the build runs all the way to
  the end and *then* fails with "A public key has been found, but no private
  key".
- **An updater asset can be missing even when the build succeeds.**
  The publish job checks the draft manifest's version, matches every URL to the
  release's asset inventory, and verifies each payload's Minisign signature and
  signed version against the configured public key. When a published release
  exists, its key must also match. A missing platform or failed check leaves
  the release in draft.
- **Updater endpoints must be `https`.** Tauri validates this while
  deserializing the config, so a plain-`http` endpoint makes the packaged app
  **panic on startup** rather than merely warn.
  `dangerousInsecureTransportProtocol: true` is the documented escape hatch, and
  is only ever acceptable in a throwaway local test build.
  `src/lib/updaterConfig.test.ts` asserts both the https endpoint and the absence
  of that flag.
- **Only the two Windows builds share the Certum signing queue.** Both Macs
  and Linux can build alongside them. Leave `retryAttempts` unset. Since
  [tauri-action v1.0.1](https://github.com/tauri-apps/tauri-action/pull/1358)
  the action retries a conflicting manifest merge three times by default.
  An explicit retry count also retries failed builds, including signing.
  Before publishing, verify all twelve entries and seven signed payloads on
  the draft. A successful upload alone does not prove the merge is complete.

### Verifying the updater locally

Do this after any change to the updater wiring, and before trusting a release to
reach real users. It exercises signature verification, download, in-place bundle
replacement and relaunch without publishing anything or burning a tag.

Use a **throwaway keypair** so the real private key never leaves the password
manager and CI:

```sh
SCRATCH=$(mktemp -d)
npx tauri signer generate -w "$SCRATCH/test.key" -p "" --ci -f

# In tauri.conf.json, TEMPORARILY: swap in "$SCRATCH/test.key.pub"'s contents as
# `pubkey`, point `endpoints` at http://127.0.0.1:8787/latest.json, and add
# "dangerousInsecureTransportProtocol": true

# Export the key BEFORE the first build, not just the second: with
# `createUpdaterArtifacts: true`, every build tries to sign, so an unexported
# key makes even the throwaway "old" build fail with "A public key has been
# found, but no private key" and exit 1 — after it has already written the
# bundle, which makes it look like a real failure when it is only the signing
# step. Exporting up front avoids the confusion entirely.
export TAURI_SIGNING_PRIVATE_KEY="$(cat "$SCRATCH/test.key")"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""

# 1. Build the "old" app at the current version and keep it aside.
npx tauri build --bundles app
mkdir -p "$SCRATCH/installed"
cp -R src-tauri/target/release/bundle/macos/dblitz.app "$SCRATCH/installed/"

# 2. Bump the version everywhere, rebuild -> this is the update payload.
#    Both builds need the same temporary config, or the updated app panics on
#    relaunch against a config it cannot deserialize.
npx tauri build --bundles app

# 3. Put only the archive and manifest under the HTTP root. Keep the key
#    outside it. Write "$SCRATCH/public/latest.json" with darwin-aarch64 and
#    darwin-x86_64 entries using the contents of dblitz.app.tar.gz.sig as
#    signature and http://127.0.0.1:8787/dblitz.app.tar.gz as the URL.
mkdir "$SCRATCH/public" &&
cp src-tauri/target/release/bundle/macos/dblitz.app.tar.gz "$SCRATCH/public/"
# After writing the manifest, run in a separate terminal with SCRATCH set.
python3 -m http.server 8787 --bind 127.0.0.1 --directory "$SCRATCH/public"

# 4. Launch "$SCRATCH/installed/dblitz.app"; the bar appears ~10 s later.
```

`--bundles app` is enough to produce updater artifacts on macOS (`.app.tar.gz` +
`.sig`); no DMG build required, which turns a re-test into a ~20 s incremental
build.

The server log alone proves most of the chain, and is more reliable than
eyeballing the window title:

| Signal | What it proves |
|---|---|
| `GET /latest.json` ~10 s after launch | the startup check fired |
| `GET /dblitz.app.tar.gz` after you click **Install and restart** | the updater requested the archive. Verify successful installation by reading the installed version after restart. |
| a *second* `GET /latest.json` seconds later | another update check reached the server |
| `defaults read "$SCRATCH/installed/dblitz.app/Contents/Info.plist" CFBundleShortVersionString` now reads the NEW version | the in-place bundle swap succeeded |
| `last_run_version` in the real `app.json` is the new version | the post-update transition was recorded |

In the UI: the update bar offers the new version, the "dblitz was updated to vX"
bar appears once after the relaunch, and a follow-up manual check reports up to
date.

> **Clicking the button is manual.** The bar is inside the webview and resists
> scripting — synthetic clicks are blocked without Accessibility trust, and the
> button does not respond to `AXPress` despite appearing in the accessibility
> tree. Do not sink time into automating it.

> **Afterwards, revert `tauri.conf.json` and every version file**, re-run
> `cargo check` to refresh `Cargo.lock`, and clear `last_run_version` from
> `~/Library/Application Support/dblitz/app.json` — the test build shares the real
> app's bundle identifier (`com.tstone.dblitz`), so it writes its version into the
> *real* config file and would otherwise make the next real launch believe it had
> just been updated.

## macOS code signing and notarization

**Status: enabled 2026-07-25, ships from 26.7.6.** macOS release builds are
signed with a Developer ID identity and notarized by Apple, so the `.dmg` opens
and the app launches with no Gatekeeper bypass. This replaced the tap cask's
`postflight` quarantine strip (removed 2026-07-25), which only ever helped
Homebrew users and did nothing for a direct `.dmg` download.

This is **independent of the updater's minisign key** — different key, different
purpose, different failure mode. Apple's signature authenticates the bundle to
Gatekeeper; the minisign key authenticates an update payload to an already
installed dblitz. See [Updater signing key](#updater-signing-key).

### The identity is shared with screenpick, and that has a consequence

dblitz signs with the **same** Developer ID Application certificate and the same
App Store Connect notarization key as `screenpick`:

| Thing | Value |
|---|---|
| Signing identity | `Developer ID Application: Timo Stein (NVX72G8SJ8)` |
| Team ID | `NVX72G8SJ8`, G2 sub-CA, valid to 2031-07-26 |
| Notarization key | One App Store Connect API key (`.p8`), the same in both repos; its Key ID is the `APPLE_API_KEY` secret |
| Certificate backup | One `.p12`, kept with the maintainer's credentials: team-scoped on purpose, since it signs both apps |

That is the normal model, not a shortcut: a Developer ID Application certificate
certifies a *team*, never an app — nothing in it names a bundle — and Apple caps
an account at five of them precisely because they are not meant to be minted
per-app. What is per-app is the bundle identifier (`com.tstone.dblitz`), not the
signing material.

The consequence to remember: **certificate rotation is a two-repo event.** On
expiry, revocation, or compromise, reissue once and then update
`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` and `APPLE_SIGNING_IDENTITY`
in **both** `tstone-1/dblitz` and `tstone-1/screenpick`. A repo left behind does
not fail loudly at rotation time — it fails at its next release, and only if the
CI verification gate below is intact.

Already-published releases survive a rotation: notarization tickets stay valid
after the signing certificate expires.

Where the credentials live, how the certificate was issued, and the import traps
hit while setting it up (`errSecNoSuchKeychain` on a GUI `.cer` import, the
missing G2 intermediate, `errSecInternalComponent` from the private key's ACL)
are documented once, in
[`screenpick/BUILD.md` → macOS code signing and notarization](https://github.com/tstone-1/screenpick/blob/main/BUILD.md#macos-code-signing-and-notarization).
They are properties of the machine and the Apple account, not of either app, so
they are not duplicated here.

### Building signed locally

`APPLE_SIGNING_IDENTITY` (env) **overrides** `bundle.macOS.signingIdentity` in
`tauri.conf.json`, so the committed `"-"` can stay: plain dev builds remain
ad-hoc, and exporting the identity switches a build to signed. Hardened runtime
is on by default and is required for notarization — do not turn it off.

```sh
export APPLE_SIGNING_IDENTITY="Developer ID Application: Timo Stein (NVX72G8SJ8)"
export APPLE_API_KEY=<KEY_ID>
export APPLE_API_ISSUER=<ISSUER-UUID>
export APPLE_API_KEY_PATH="<path to the .p8>"   # outside the repository
npx tauri build --target aarch64-apple-darwin   # and/or x86_64-apple-darwin
```

Note dblitz builds **two separate per-arch bundles**, not one universal binary
like screenpick — so a local signed build notarizes whichever target you named,
and CI submits `aarch64` and `x64` independently.

**Budget real time, and keep the machine awake.** Apple's notary service is not
fast or predictable — minutes on a good day, the better part of an hour on a bad
one. `notarytool --wait` holds an open poll for the whole duration, and idle
sleep drops it (on a laptop, default battery idle sleep can be 1 minute):

```sh
npx tauri build --target aarch64-apple-darwin &
caffeinate -dimsu -w $!     # releases itself when the build exits
```

Once the payload has uploaded, the submission survives on Apple's side
regardless — a lost poll costs a `stapler staple`, not a rebuild.

### Verify — the build does NOT fail if notarization is skipped

When the credentials are missing or malformed the bundler logs `skipping app
notarization` and **exits 0**. The result is a signed, un-notarized app that
Gatekeeper still rejects on any machine that has never seen it: the same
looks-green failure shape as a release with no `latest.json`. Always check the
artifact:

```sh
APP=src-tauri/target/aarch64-apple-darwin/release/bundle/macos/dblitz.app
codesign -dv --verbose=4 "$APP" 2>&1 | grep -E 'Authority|TeamIdentifier|flags'
xcrun stapler validate "$APP"   # "The validate action worked!"
spctl -a -vvv -t exec "$APP"    # "source=Notarized Developer ID"
```

Expect `Authority=Developer ID Application: …` and `flags=…(runtime)`.

> **The bundler notarizes the `.app`, not the `.dmg`.** After a signed build the
> DMG carries a Developer ID signature but no ticket, and
> `spctl -a -t open --context context:primary-signature <dmg>` rejects it as
> `Unnotarized Developer ID`. Since the DMG is what users download — directly
> and through the Homebrew cask — opening it would still raise "Apple cannot
> check it for malicious software": most of the benefit lost, on an artifact
> that verifies clean if you only ever check the `.app`. `release.yml`
> therefore notarizes and staples the DMG in a separate step, **per matrix
> leg**, and re-uploads it over the asset `tauri-action` published
> (`gh release upload --clobber`, which resolves the still-draft release by
> tag). Verify a release DMG with the `-t open` form above, not just `-t exec`
> on the app.

Ordering that has to hold: the staple happens in the `build` job, and
`update-tap` hashes the DMG only after `publish` — so the cask's `sha256` is of
the stapled bytes. Move the staple later, or the hash earlier, and the cask ends
up with a checksum that never matches the published asset.

**Updates inherit the signature.** The app bundler signs → notarizes → staples
the `.app`, and the updater bundler tars *that* already-stapled bundle without
re-signing. The staple ticket lives at `Contents/CodeResources`, an ordinary file
rather than an extended attribute, which is why it survives being tarred.

### CI

Six repo secrets, consumed by the two macOS legs only:

| Secret | Value |
|---|---|
| `APPLE_CERTIFICATE` | base64 of the `.p12` (`openssl base64 -A -in …`) |
| `APPLE_CERTIFICATE_PASSWORD` | the `.p12` export password |
| `APPLE_SIGNING_IDENTITY` | `Developer ID Application: Timo Stein (NVX72G8SJ8)` |
| `APPLE_API_KEY` | the Key ID of the App Store Connect API key |
| `APPLE_API_ISSUER` | the Issuer UUID |
| `APPLE_API_KEY_P8` | the `.p8` contents; the workflow writes it to `$RUNNER_TEMP` and points `APPLE_API_KEY_PATH` at it |

Set them with `printf '%s' … | gh secret set …` — `echo` appends a newline, and a
trailing newline in `APPLE_CERTIFICATE_PASSWORD` surfaces at the *end* of a
release build as a wrong-password error that reads like a corrupt certificate.

The Tauri CLI imports the certificate itself from `APPLE_CERTIFICATE` /
`APPLE_CERTIFICATE_PASSWORD` — no manual `security create-keychain` step, and it
sets the key partition list so `codesign` never blocks on a prompt.

> **The signing vars must be exported via `$GITHUB_ENV`, never listed in the
> build step's `env:` block.** A fork has none of these secrets; `env:` would
> then pass an **empty** `APPLE_SIGNING_IDENTITY`, which the CLI reads as "sign
> with this identity" and fails on. A conditional export step leaves them
> genuinely unset, so the CLI falls back to the ad-hoc `"-"` and the fork builds.

Each macOS leg ends with a verification step that greps for
`Authority=Developer ID Application`, the `runtime` flag, a successful
`stapler validate`, and `source=Notarized Developer ID` — because a skipped
notarization exits 0 (see above), and without that gate an unnotarized release
ships looking green.

## Windows code signing

**Status: wired up 2026-10-08, first used by the release after 26.10.0.** The
installer, the uninstaller it writes, `dblitz.exe` inside it and the portable
`dblitz.exe` on the release page are signed by the Windows legs of
`release.yml`: `windows-latest` builds x64, `windows-11-arm` builds Windows on
ARM natively. The ARM portable exe is uploaded as `dblitz-arm64.exe`, so the
two legs do not overwrite each other's file. 26.10.0 and everything before it is unsigned.

This is **independent of the updater's minisign key**, like the Apple
signature: Windows reads the code signature, an installed dblitz reads the
minisign signature and nothing else. A stolen signing login lets somebody sign
their own program under this name; it does not let them update anybody's
dblitz.

### The certificate is shared with tpdf and screenpick

| Thing | Value |
|---|---|
| Certificate | Certum *Open Source Code Signing in the Cloud* |
| Subject | `CN=Open Source Developer Timo Stein` |
| Issuer | *Certum Code Signing 2021 CA* |
| Valid until | 2027-10-07 |
| Key | In Certum's SimplySign service. It cannot be exported |

The certificate names a person, not an application, so the same one signs
`tpdf` and `screenpick`. The method below was worked out in `tpdf`, whose
[`BUILD.md` → Signing with the Certum certificate](https://github.com/tstone-1/tpdf/blob/main/BUILD.md#signing-with-the-certum-certificate)
records the measurements: the runs, the four rehearsal tags that each failed
one step later than the last, and the release that shipped an unsigned
uninstaller. They are not repeated here. What follows from sharing:

- **Renewal in October 2027 is a three-repository event**, like the Apple
  certificate. The login does not change with a renewal, but the subject may,
  and each repository's `Verify the Windows build is signed` step names it.
- **A concurrency group ends at the repository.** Every job in this repository
  that signs is in the group `certum-signing`, but a release of `tpdf` or
  `screenpick` is invisible to it. Do not push a tag or start a rehearsal here
  while one of theirs is signing: see the three rules below.

### How a release is signed

Certum supports one way to use the key: log in to its desktop program with the
account's e-mail address and a six-digit code, after which the certificate
appears in the user's certificate store. A hosted runner has no person and no
phone, so the login is done by [`ssign`](https://github.com/Le-Syl21/ssign)
(MIT), an **unofficial** client for the SimplySign service. Each Windows leg:

1. Fails at once if either secret is empty.
2. Takes `ssign` v0.1.7, built from the pinned commit
   `5fd4daf22155b19b645aef3dd467f3c4c9e440b3`, out of a cache whose key is
   that commit, and builds it with `cargo install --locked` when the cache has
   none. It is built outside the checkout and into a folder of its own under
   `RUNNER_TEMP`, so the Rust cache of the build, whose keys do not name that
   commit, never holds the program that reads the login. See
   [The cache of the signing client](#the-cache-of-the-signing-client).
3. Gives Tauri `src-tauri/tauri.signing.conf.json`, an overlay that sets
   `bundle.windows.signCommand` to `sign-windows.cmd`. Tauri then calls it for
   `dblitz.exe`, for the NSIS plugin DLLs, for the uninstaller (from inside
   makensis) and for the installer. The first call logs in and the later ones
   reuse the session, so one build is one login.
4. Signs the portable `dblitz.exe` in a step of its own, with the same
   wrapper and inside the session the build opened. Tauri signs
   `target\release\dblitz.exe`, packs it into the installer, and then puts
   the unsigned file back, so the file left in that folder is never the
   signed one.
   Then removes the session `ssign` leaves behind and prints the signing log,
   both also when the build failed.
5. Reads the signatures back with `scripts/verify-signature.ps1` and fails
   unless each is valid, timestamped and by the signer: the installer and the
   portable `dblitz.exe`, then, after running the installer silently, every
   executable file in the folder it installed to, the uninstaller among them.
6. Uploads the portable exe, which is the file step 5 read: as `dblitz.exe`
   from the x64 leg and as `dblitz-arm64.exe` from the ARM leg.

The login is two secrets of the GitHub environment `signing`, and of no other
place: `CERTUM_EMAIL`, and `CERTUM_OTP_URI`, the whole `otpauth://` address
Certum shows once at activation. Keep the whole address and not only its
`secret`: `ssign` reads `algorithm`, `digits` and `period` from it, and an
authenticator that assumes SHA-1 shows six digits that are refused. Only the
Windows legs name the environment, so the Linux and macOS legs cannot read the
secrets. The environment accepts the `main` branch and `v*` tags.

Setting it up, once (not yet done for this repository on 2026-10-08):

```sh
# Signed in to gh with an account that administers this repository.
gh api -X PUT repos/tstone-1/dblitz/environments/signing --input - <<'JSON'
{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}
JSON
gh api -X POST repos/tstone-1/dblitz/environments/signing/deployment-branch-policies -f name=main -f type=branch
gh api -X POST repos/tstone-1/dblitz/environments/signing/deployment-branch-policies -f name='v*' -f type=tag

# Each value from the clipboard, so it is never in the command text.
pbpaste | gh secret set CERTUM_EMAIL --env signing --repo tstone-1/dblitz
pbpaste | gh secret set CERTUM_OTP_URI --env signing --repo tstone-1/dblitz

# Read back: two policies, `main branch` and `v* tag`, and two secret names.
gh api repos/tstone-1/dblitz/environments/signing/deployment-branch-policies \
  --jq '.branch_policies[] | "\(.name) \(.type)"'
gh secret list --env signing --repo tstone-1/dblitz
```

A job that names an environment which does not exist creates it, empty and
open to every branch. The first step of the Windows leg then fails on the
missing secrets, so nothing is signed, but delete such an environment and
create it as above.

### Five things a build like this got wrong before

Four were paid for in `tpdf`, and the code here started from the fixed state.
The fifth was found here, by the first tag. `src/lib/windowsSigning.test.ts`
holds each in place.

| What went wrong | What prevents it here |
|---|---|
| The overlay's path was put together in the job matrix, where `github.workspace` is empty, so Tauri was given `/src-tauri/tauri.signing.conf.json` | The matrix carries the flag `signs-windows`; the path is built in the step |
| `failed to run ssign` and no reason: Tauri shows nothing of a sign command that failed | `scripts/sign-windows.ps1` writes everything `ssign` prints to a log, and the leg prints it |
| `atomically replacing ...: Access is denied. (os error 5)` on the application's executable, a fraction of a second after Tauri had written to it. `ssign` replaces a file by renaming a signed copy over it | `ssign` signs into a folder of its own and the script copies the bytes back, again for up to thirty seconds |
| An unsigned `uninstall.exe` in a release whose other files were signed. makensis starts the sign command by its quoted name through `PATH` from its own folder, the wrapper looked for its script beside itself (`%~dp0`), and makensis printed `UninstFinalize command returned 64` and went on | The wrapper takes the script's path from `DBLITZ_SIGN_SCRIPT`, and the leg installs what it built and reads `uninstall.exe` where it lands |
| The portable `dblitz.exe` read `NotSigned` although the signing log said it was written. The first tag `v26.10.1` (run 37758696265, 2026-10-08) stopped there and published nothing. Tauri's bundler copies the executable before it packs, signs the file in place, packs it, and restores the copy: "Restore unsigned and unpatched binary" | The step `Sign the portable exe` signs the restored file after the build, inside the build's session, and the verification reads it before it is uploaded |

### Three rules the login brings

One code is good for one login, so two jobs that log in within the same 30
seconds make the second fail, and repeated failed logins can lock the account:

- Everything here that signs is in the concurrency group `certum-signing`.
- Do not log in to the desktop program while a signing job runs.
- Do not let two of the three repositories sign at the same time.

`ssign` keeps its session for twenty minutes in a file, under `%TEMP%\ssign`
or `.cache\ssign` in the home folder; both workflows remove it.

### The rehearsal

`sign-rehearsal.yml` proves the build of `ssign` and the login without
building dblitz and without a tag: it signs a plain executable and the
installer of a published, unsigned release (26.10.0 by default), starts the
wrapper the way makensis does, holds one of the files open so the copy has to
wait, reads both signatures back and installs from the signed installer. It
uploads nothing.

```sh
gh workflow run sign-rehearsal.yml --ref main
gh run list --workflow sign-rehearsal.yml --limit 1
```

Run it on `main` after the environment is first set up, whenever `SSIGN_REV`
changes, and when a release leg fails in the build step with a login error. It
also saves the built client for the next release, as the next section says. It
does **not** cover the release leg itself: the conditional environment, the overlay
reaching Tauri, and a real signature on the uninstaller are first seen on a
tag.

### The cache of the signing client

Both workflows keep the built `ssign` in a cache of GitHub Actions, so that it
is compiled once for each commit of `ssign` and not in every run. The key is
`ssign-<os>-<arch>-<SSIGN_REV>`, there is no fallback key, and the cached
folder holds this one program. `SSIGN_REV` is written once in each workflow;
the cache key and the build both read it.

Which cache a release reads is decided by GitHub, not by the workflow: a run
on a tag can restore only caches saved on the default branch, and on its own
ref. So the cache that releases use is the one `sign-rehearsal.yml` saves when
it is run on `main`. A tag that finds none builds the client as before and is
just as green; the copy it then saves belongs to that tag, and no other tag
can read it.

- After changing `SSIGN_REV`, run the rehearsal on `main` once. The key names
  the commit, so the first run after the change builds the client and saves
  it.
- A cache that is not read for 7 days is removed. The next run then builds the
  client again, and a rehearsal on `main` saves it again.
- The cached file is the program that reads the Certum login. Only a workflow
  run on `main` can replace the copy a release reads: a pull request from a
  fork cannot write a cache that `main` or a tag reads. A saved cache is never
  overwritten, so replacing it means deleting it first
  (`gh cache delete <key>`).
- Every run starts the restored client (`ssign --version`) before anything is
  signed, and copies `scripts/sign-windows.cmd` from the checkout over the
  copy the cache restored.

### There is no `.msi` any more

`ssign` signs executables only and refuses an MSI (`not a PE (no MZ
signature)`), and a release with a signed installer beside an unsigned package
is worse than one without the package. Of the eight releases 26.9.0 to 26.10.0
the `.msi` was downloaded once in total (read from the release assets'
download counts on 2026-10-08).

What it costs somebody who did install from it: a copy installed from the
`.msi` is not offered an in-app update. `windows_install_provenance` in
`platform/windows.rs` recognises an installed copy by the registry key the NSIS installer
writes, which an MSI install does not have, so such a copy counts as portable
and is told to download the new version. Running the `-setup.exe` over it
leaves two installed copies, the MSI's and the new one. The release notes say
to uninstall the `.msi` once. This is read from the code and was not tried on
a Windows computer.

### The fallback by hand

When the workflow cannot sign, a file can be signed on a Windows computer with
Certum's SimplySign Desktop program logged in:

```
signtool sign /sha1 <thumbprint> /fd sha256 /tr http://time.certum.pl /td sha256 <file>
scripts/verify-signature.ps1 -Signer 'Open Source Developer Timo Stein' -Path <file>
```

A signature changes the file's bytes, so an installer signed this way no
longer matches the updater `.sig` made for the unsigned bytes. Sign first, then
make the `.sig`.

### What the login is worth to somebody who steals it

The two secrets are enough to sign any file as *Open Source Developer Timo
Stein* until the certificate is revoked or expires. `release.yml` and
`sign-rehearsal.yml` are the two workflows that name the environment, and
neither runs for a pull request. `ssign` is built from one pinned commit; its
dependencies are pinned by its own lock file and nothing else. A release runs
the copy of it that a run on `main` built and saved
([The cache of the signing client](#the-cache-of-the-signing-client)), so
whoever can run a workflow on `main` decides which program reads the login,
as was already true of the workflow files themselves. Its protocol is
reverse-engineered, so Certum can end it without notice; the cost of that is a
release that fails to build, not one that ships unsigned, because the Windows
leg verifies the installer, portable executable, installed application and uninstaller signatures.

## Release Procedure

### 1. Pre-release Checklist

**Update toolchains and dependencies:**
- [ ] Update Rust toolchain: `rustup update stable`
- [ ] Update Rust dependencies: `cd src-tauri && cargo update`
  - **Run it unfiltered and read its exit code.** A failed `cargo update`
    writes nothing and prints no `Updating` lines, so a `grep` or `tail` over
    its output reads as "nothing to update". That happened on 2026-10-16 with
    38 crates behind, `rustls` with four advisories among them.
  - **Then confirm the lockfile changed:** whenever cargo printed `Updating`
    lines, `git diff --stat -- src-tauri/Cargo.lock` must list it. On
    2026-09-30 `cargo update` printed 55 updates and exited 0 three times in a
    row without writing the file.
  - Check `Downgrading` lines for security regressions. The three-day age
    limit can roll back a recent security fix. Restore that crate with
    `cargo update -p <crate> --precise <fixed-version>` under
    `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow`, then run `cargo audit`.
  - Review output for major version bumps — check changelogs before proceeding.
    **The `duckdb` crate hides DuckDB's major in its minor:** `1.10505` is
    DuckDB 1.5.5 and `1.20000` is DuckDB 2.0, so cargo treats an engine major
    as a compatible update and takes it without asking. Read the `duckdb`
    line of the output as a possible major.
- [ ] Update npm dependencies: `npm update && npm outdated`
  - `npm outdated` shows remaining major-version updates. Review individually.
- [ ] No Rust vulnerabilities: `cd src-tauri && cargo audit` (install: `cargo install cargo-audit`).
  The weekly `Audit` workflow checks `main` against the allowed list in
  `.github/workflows/audit.yml`; this line checks the lockfile about to be
  tagged. Anything outside that list (`docs/agent-notes.md`, "Expected `cargo
  audit` noise") is fixed before the tag.
- [ ] No npm vulnerabilities: `npm audit`

**Code quality:**
- [ ] Full quality gate passes (frontend type-check, unit tests, build, Rust
  fmt check, tests, clippy — the same checks CI runs after tagging): `npm run
  quality`
- [ ] All changes tested and working: `npm run tauri dev`

**Version & documentation:**
- [ ] Write the release's notes under its `## [YY.M.MICRO] - Unreleased` heading
  in `CHANGELOG.md`.
- [ ] Bump all five version files and date that heading in one step:
  ```bash
  node scripts/bump-version.mjs next --release     # or an explicit YY.M.MICRO
  ```
  `next` is the next CalVer for today's date. The script edits `package.json`,
  both `package-lock.json` sites, `src-tauri/Cargo.toml`, the crate's own entry
  in `src-tauri/Cargo.lock` and `src-tauri/tauri.conf.json`, then runs the same
  check as CI's `preflight` job on what it wrote, so `[OK]` means the tag will
  not be rejected. Without `--release` it bumps the files and leaves the heading
  `Unreleased`. Check the result any time with
  `node scripts/release-preflight.mjs vYY.M.MICRO`.
- [ ] Run `npm run quality` again on the bumped tree. The gate above ran before
  the bump, and the tag points at this tree: 26.10.4's first tag failed CI's
  `quality` job on tests that passed until the CHANGELOG heading was dated.
- [ ] Read the release notes written out in `release.yml` (`create-release`,
  the `NOTES` block). They are a literal, so nothing fails when a sentence in
  them has become false.

**Windows signing** (see [Windows code signing](#windows-code-signing)):
- [ ] If `SSIGN_REV` changed since the last release, the rehearsal has passed
  on `main`, which also saves the built client for the release:
  `gh workflow run sign-rehearsal.yml --ref main`
- [ ] No release or rehearsal of `tpdf` or `screenpick` is running, and nobody
  is logged in to the SimplySign desktop program

### 2. Build Release

On Windows, build the portable executable and check its embedded product version:

```powershell
pwsh -NoProfile -File scripts/build-local-windows.ps1
```

The script moves the previous executable aside, runs `tauri build --no-bundle`
and requires a successful exit and a matching version on the new executable.
If verification fails it restores the previous copy. The tagged workflow builds
and verifies the signed installers. On other platforms, `npx tauri build --no-bundle`
checks the local release binary without requiring updater signing credentials.

### 3. Git Commit and Tag

```bash
# Look at the WHOLE worktree first. A release commit in a public repo is a bad
# place to discover that something unrelated came along for the ride.
git status --porcelain
git diff --stat

# Stage by explicit pathspec, never `git add -A` / `git add .`. Blanket staging
# sweeps in every untracked file in the tree - scratch scripts, a database you
# were testing against, work written for another branch - and this repository is
# public. Add any file the release genuinely touched to the list below.
git add package.json package-lock.json src-tauri/Cargo.toml src-tauri/Cargo.lock \
        src-tauri/tauri.conf.json CHANGELOG.md

# Read what is actually staged before committing it.
git diff --cached --stat
git status --porcelain   # check for unintended staged files or unstaged changes
```

Check the staged diff and substitute the actual version before publishing.

```bash
(
  set -e
  test "$(git branch --show-current)" = main
  git commit -m "Release vYY.M.MICRO: Brief description"
  sha=$(git rev-parse HEAD)
  git push origin "${sha}:refs/heads/main" || exit 1
  echo "Release commit $sha"
)
```

Keep the braces in `"${sha}:refs/heads/main"`. In zsh, `"$sha:r..."` applies the
`:r` modifier, so the push names a ref that does not exist and fails. On
26.12.3 the block also went on to print "Release commit" after that failure, so
the push carries its own `|| exit 1` instead of relying on `set -e` alone.

Wait for Checks on that push. Use the printed full commit ID below. If the run
is absent, still running or failed, stop and check again before tagging. The
release preflight alone does not run the Windows and packaged smoke checks.

```bash
(
  set -e
  sha=FULL_COMMIT_ID
  test "$(git rev-parse HEAD)" = "$sha"
  run=$(gh run list --workflow checks.yml --event push --branch main --commit "$sha" \
    --limit 1 --json databaseId --jq '.[0].databaseId // empty')
  test -n "$run"
  result=$(gh run view "$run" --json status,conclusion,jobs \
    --jq '[.status,.conclusion,(.jobs | length),([.jobs[].conclusion] | unique | join(","))] | @tsv')
  printf '%s\n' "$result"
  # Frontend, four backend platforms and the packaged smoke test.
  test "$result" = $'completed\tsuccess\t6\tsuccess'
  git tag vYY.M.MICRO "$sha"
  git push origin vYY.M.MICRO
)
```

> **Push the tag by name, never `--tags`.** `--tags` pushes *every* local tag,
> including any left over from an experiment or a throwaway updater test build.
> Each `v*` tag that reaches the remote starts its own release workflow, so one
> stray tag publishes a release for a version that was never meant to ship.
> Pushing the one tag by name cannot do that.

Pushing the `vYY.M.MICRO` tag triggers `.github/workflows/release.yml`, which
runs the quality gate, creates a draft release, builds and uploads every
platform artifact (Windows x64 + ARM, macOS `aarch64` + `x64` DMGs, Linux), verifies
the signed updater payloads for all five platforms, flips the
release to published, then auto-bumps the Homebrew cask in
`tstone-1/homebrew-dblitz`. You do **not** build the cross-platform artifacts
locally — CI does. `npx tauri build` is only for a local desktop artifact.

**Release hygiene checks:**
- [ ] Local tag matches the version files exactly: `git describe --tags --exact-match`
- [ ] GitHub has the pushed tag: `git ls-remote --tags origin vYY.M.MICRO`
- [ ] Release workflow succeeded end-to-end: `gh run watch <run-id> --exit-status`.
  `gh run watch` can fail with an HTTP 401 from the annotations API while the
  run itself is healthy; treat that as no answer and poll
  `gh run view <run-id> --json status,conclusion,jobs` until `status` is
  `completed`, then check `conclusion` and every job.
- [ ] Published (not draft) GitHub release exists for the tag: `gh release view vYY.M.MICRO --json isDraft`

> **Gotcha — notarization returns HTTP 403 "A required agreement is missing
> or has expired".** Apple has published an updated Developer Program License
> Agreement, and notarization stops until the **Account Holder** accepts it on
> https://developer.apple.com/account (a banner at the top of the page). The
> macOS legs fail at the notarize step; Windows and Linux succeed, `publish`
> and `update-tap` are skipped, and the release stays a draft, so nothing
> reaches users. After accepting, wait for the run to finish and run
> `gh run rerun <run-id> --failed`: only the failed legs rebuild. A leg that
> reaches notarization after the agreement is accepted passes in the same run.
> The identity is shared with `screenpick`, which is blocked the same way.
> (Seen on `26.10.0`, 2026-10-01.)

> **Gotcha — local `npx tauri build` fails with `LNK1114: cannot overwrite the
> original file '...libduckdb.a'; error code 5`.** Another process (typically
> the virus scanner) had the freshly written DuckDB archive open while `lib.exe`
> appended to it. Rerun the build; nothing needs cleaning. (Seen once, 26.10.0,
> right after `cargo update` moved `libduckdb-sys`.)

> **Gotcha — `Checks` fails on Windows with `unpacking bundled DuckDB sources:
> Os { code: 145, kind: DirectoryNotEmpty }`.** The restored Rust cache held
> DuckDB's source folder without its `.complete` marker.
> `scripts/drop-incomplete-duckdb-sources.sh` removes that folder after the
> restore, so this should not come back. If it does, delete the
> `v0-rust-backend-Windows_NT-*` caches with `gh cache delete <key>`, then
> `gh run rerun <run-id> --failed`. (Seen on `26.10.5`, 2026-10-30, after the
> `Cargo.lock` update; the release legs were not affected. Full account in
> `docs/agent-notes.md`.)

> **Transient publish-job cancellation.** The job that verifies the manifest and
> publishes the draft is occasionally **cancelled** by a
> GitHub Actions infra flake even when all five build legs succeed; `update-tap`
> then shows `skipped` and the release is left as a draft with all assets
> present. This is not a code failure. Re-run just the tail jobs — the builds are
> not rebuilt: `gh run rerun <run-id> --failed`, then re-watch. (Seen on both
> `26.7.1` publish attempts, 2026-07-09.)

### 4. Deploy locally

**Windows** — nothing to copy. An installed copy picks the release up through
the in-app updater; a fresh machine installs from the release's
`dblitz_<version>_x64-setup.exe`, or `dblitz_<version>_arm64-setup.exe` on
Windows on ARM.

**macOS** — deploy the just-released build to this machine through the
Homebrew cask. Run `brew update` first so brew's tap clone
picks up the `update-tap` commit CI just pushed:

```bash
osascript -e 'quit app "dblitz"'      # if running, so the app bundle can be replaced
brew update                            # refresh the tap clone to the new cask version
brew upgrade --cask dblitz             # or: brew install --cask dblitz (first time)
```

First use of the tap on a machine needs `brew trust --cask tstone-1/dblitz/dblitz`.
To overwrite a pre-existing non-brew install, use `brew install --cask --force dblitz`.

### 5. Post-release Verification

- [ ] Confirm GitHub Latest is the highest published version with `gh release list --limit 5`. An older retry keeps the newer release current.
- [ ] Confirm the cask and both SHA-256 values match the newest published version, including after an older retry.
- [ ] **The published updater manifest is accessible and covers every platform.**
      Expect `darwin-aarch64`, `darwin-x86_64`, `windows-x86_64`,
      `windows-aarch64` and `linux-x86_64` keys, and a non-empty `signature` on
      each. The `publish` job refuses to publish without all five; this reads the
      published file:
      ```sh
      curl -fsSL "https://github.com/tstone-1/dblitz/releases/download/${TAG:?set TAG to the release tag}/latest.json" \
        | python3 -m json.tool
      ```
- [ ] An older install offers the newest published version:
      launch a previous build and confirm the bar appears within ~10 s
- **Windows:**
  - [ ] The release has `_x64-setup.exe` and `_arm64-setup.exe`, their `.sig`
        files, `dblitz.exe` and `dblitz-arm64.exe`, and no `.msi`:
        `gh release view vYY.M.MICRO --json assets -q '.assets[].name'`
  - [ ] The published files are signed. CI gates this on the files it built;
        this reads the ones users download. On a Windows computer, after
        downloading both installers and both portable executables, expect
        `Valid` and the signer for all four files:
        ```powershell
        Get-AuthenticodeSignature .\dblitz.exe, .\dblitz-arm64.exe, .\dblitz_*-setup.exe |
          Format-List Path, Status, @{n='Signer';e={$_.SignerCertificate.Subject}}
        ```
  - [ ] Install and start the published setup, and start the portable exe, in
        Windows Sandbox, which has no Visual C++ Redistributable. CI reads the
        import tables of both programs and opens the installed one, but its
        runner has the runtime installed already.
  - [ ] Open a .sqlite file via double-click (file association test)
  - [ ] Open a new `.sqlite` fixture outside `%TEMP%` with the installed copy
        and check its jump list. Windows omits files opened from `%TEMP%`, and
        a portable copy can have a separate jump list.
- **macOS:**
  - [ ] Installed version matches: `defaults read /Applications/dblitz.app/Contents/Info.plist CFBundleShortVersionString`
  - [ ] **The published DMG is notarized, not just the app inside it** — CI gates
        this, but verify the artifact users actually download, for both arches:
        ```sh
        gh release download "v${VERSION}" --pattern "dblitz_${VERSION}_*.dmg" -D /tmp/dmgcheck
        for d in /tmp/dmgcheck/*.dmg; do
          spctl -a -vvv -t open --context context:primary-signature "$d"
        done   # expect "source=Notarized Developer ID" for each
        ```
  - [ ] Mount the downloaded, quarantined DMG. Quit any running copy and launch the
        bundle by its full path with `open -n "/Volumes/<mounted volume>/dblitz.app"`.
        In Activity Monitor, inspect dblitz under **Open Files and Ports** and verify
        the executable belongs to the mounted bundle. If its path contains
        `AppTranslocation`, use `mount` to confirm that the translocation's
        `nullfs` source is `dblitz.app` on that exact DMG. Confirm it opens without a
        "damaged" error.
  - [ ] Open a database, then right-click the dblitz Dock icon and confirm that
        the database appears among the recent documents.

### 6. winget

dblitz is submitted to `microsoft/winget-pkgs` as `tstone-1.dblitz`, from the
fork `tstone-1/winget-pkgs`. The first submission was 26.11.1, pull request
489131, opened 2026-11-25; until it is merged, do not push later versions onto it. Each push restarts
validation and the moderator review: tpdf's first submission was updated for
27 releases and waited from 2026-10-02 to 2026-11-24. After the merge, each
release is a new pull request of its own.

A version is three files under `manifests/t/tstone-1/dblitz/<version>/`,
copied from the previous version with `PackageVersion`, both `InstallerUrl`
and `InstallerSha256` values (x64 and arm64 `-setup.exe`) and
`ReleaseNotesUrl` changed. Title the pull request
`Update: tstone-1.dblitz to <version>`.

- **The folder must match `PackageVersion`.** Validation rejects
  `.../26.11.2/` holding files that still say `26.11.1`.
- **The repository retires old manifest schemas.** Before each submission,
  compare `ManifestVersion` with the newest folder under
  `schemas/JSON/manifests` in `microsoft/winget-cli`, and update it in all
  three files, in both the `ManifestVersion` line and the `$schema` comment on
  line 1.
- **Run `winget validate --manifest <folder>` before opening the pull request.**
- **Hash the downloaded release asset**, not a local build:
  `(Get-FileHash <file> -Algorithm SHA256).Hash`. The installers are signed in
  CI, so a local build has a different hash.
- **`AppsAndFeaturesEntries` declares `Publisher: tstone`**, the value the
  installer writes to the uninstall key. It comes from the bundle identifier
  `com.tstone.dblitz` because `tauri.conf.json` sets no `publisher`, and it
  must stay that way: see "The NSIS publisher must not change" in
  `docs/agent-notes.md`.
- **Use the REST API for the fork, not git.** The fork is a copy of a very
  large repository, and git fetches from it have been refused with HTTP 429.
  Create the branch and write the three files through the `git/trees`,
  `git/commits` and `git/refs` endpoints.

## Quick Reference

Run the preparation block from the repository root. Stop on any failure.
Review outstanding dependency updates before bumping the version.

```bash
(
  set -euo pipefail
  rustup update stable
  (cd src-tauri && cargo update)
  git diff --stat -- src-tauri/Cargo.lock
  npm update
  npm outdated
  npm audit
  (cd src-tauri && cargo audit)
  npm run quality
)
```

After the checks pass, write the pending release notes and follow steps 1 to 3
above for the version bump, final quality gate, local build and staged diff review.
If the version is already prepared, use its explicit number with `--release`.
Check the published release after the workflow finishes.

```bash
git describe --tags --exact-match
git ls-remote --tags origin vYY.M.MICRO
gh release view vYY.M.MICRO
gh release list --limit 5
```

## Version Management

Versions follow [CalVer](https://calver.org/) using the `YY.M.MICRO` format:

| Segment | Meaning | Example |
|---------|---------|---------|
| **YY** | Two-digit year | 26 = 2026 |
| **M** | Month (no zero-padding) | 4 = April |
| **MICRO** | Sequential release within that month, starting at 0 | 0, 1, 2... |

Examples: `26.4.0` (first April 2026 release), `26.4.1` (second), `26.5.0` (first May release).

Version must be updated in five files; `node scripts/bump-version.mjs` does all
of them (see the release checklist), and the list is why it exists:
- `src-tauri/Cargo.toml` - Rust package version
- `src-tauri/Cargo.lock` - the crate's own entry. The bump script edits only
  that entry's `version` line, the change `cargo check` would make. Nothing
  fails when it drifts, because the next build regenerates it - which is how it
  was still on 26.8.1 while 26.8.2 was being staged.
- `src-tauri/tauri.conf.json` - Tauri app version
- `package.json` - npm package version
- `package-lock.json` - npm lockfile, in **two** places (top-level `"version"`
  and `packages[""].version`). Nothing fails when this drifts, which is why it
  drifted: `npm install` silently rewrites it, so a stale lockfile version
  surfaces as an unrelated dirty file in some later session's diff.

Before publishing, the exact same `YY.M.MICRO` value must appear in all five
files, the local tag must be `vYY.M.MICRO`, and the GitHub release must point to
that tag. Do not leave a tag, release, or version file behind on an older patch.
`node scripts/release-preflight.mjs vYY.M.MICRO` checks all five plus a dated
`CHANGELOG.md` heading, and CI runs the same script before it creates the draft
release.

## Icons

Application icons are in `src-tauri/icons/`. **The source is
`src-tauri/icons/sqlite.svg`**, not one of the generated PNGs - `.gitignore`
says so, and regenerating from a raster output would resample it:

```bash
npx tauri icon src-tauri/icons/sqlite.svg
```

That writes every size plus `icon.ico` and `icon.icns`. The Android and iOS
output and `64x64.png` are gitignored, since no build target uses them.

## Troubleshooting

### Rust Compilation Errors

```bash
rustup update
cd src-tauri && cargo clean
npx tauri build
```

### WebView2 Issues (Windows)

WebView2 runtime ships with Windows 11 and recent Windows 10 updates. For older systems, download from [Microsoft](https://developer.microsoft.com/en-us/microsoft-edge/webview2/).

### Port 1420 Already in Use

```bash
npx kill-port 1420
```

## File Structure

```
dblitz/
├── src/                          # Svelte frontend
│   ├── routes/
│   │   ├── +layout.ts            # prerender = true, ssr = false
│   │   └── +page.svelte          # App shell
│   ├── lib/
│   │   ├── store.svelte.ts       # Global reactive state
│   │   ├── ipc.ts                # Every Tauri command wrapper + its DTOs
│   │   ├── updateState.svelte.ts # Updater UI state
│   │   ├── updaterCommands.ts    # Updater plugin calls
│   │   ├── openOutcome.ts        # "Did this open succeed?" predicate
│   │   └── components/           # UI components plus tested feature helpers
│   │       ├── browseQuery.svelte.ts     # Browse tab query state machine
│   │       ├── virtualRows.svelte.ts     # Chunked virtual row source
│   │       ├── cellSelection.svelte.ts   # Grid selection rectangles
│   │       ├── sqlEditorExtensions.ts    # CodeMirror setup (keymaps, dialect)
│   │       ├── sqlCompletion.ts          # Context-aware autocomplete
│   │       ├── sqlLint.ts                # Live error check + pre-run guards
│   │       ├── sqlExecution.ts           # Session-owned SQL execution
│   │       ├── clipboardTable.ts         # HTML + RFC 4180 clipboard payloads
│   │       └── platformKeys.ts           # Cmd vs Ctrl labels
│   ├── app.css                   # Global styles + theme vars
│   └── app.html                  # HTML template
├── src-tauri/                    # Rust backend
│   ├── src/
│   │   ├── main.rs               # Entry point
│   │   ├── lib.rs                # Setup, plugins, command registration
│   │   ├── commands.rs           # The #[tauri::command] functions
│   │   ├── launch.rs             # Launch argument + OS document-open handoff
│   │   ├── platform/             # windows.rs, macos.rs, open_with.rs: OS-only glue
│   │   ├── db.rs                 # Database facade + db::bench_api
│   │   ├── db/                   # schema, query, filters, sql, export, types, util
│   │   ├── pq/                   # Parquet through embedded DuckDB
│   │   ├── config.rs             # Per-DB and app config persistence
│   │   └── updates.rs            # Pure update/provenance logic
│   ├── examples/                 # rowid_seek + filtered_scroll benchmarks
│   ├── capabilities/             # Tauri capability declarations
│   ├── icons/                    # App icons (source: sqlite.svg)
│   ├── Cargo.toml                # Rust dependencies
│   ├── Cargo.lock                # Carries the crate's own version
│   ├── tauri.conf.json           # Tauri config
│   ├── tauri.windows.conf.json   # Windows only: bundle the NSIS installer, no MSI
│   ├── tauri.macos.conf.json     # macOS only: CSV/JSON as an alternate viewer
│   ├── windows/hooks.nsh         # Uninstaller removes the CSV/JSON "Open with" entries
│   └── tauri.signing.conf.json   # Release overlay: the Windows sign command
├── scripts/                      # bump-version.mjs, release-preflight.mjs, smoke-test.mjs,
│                                 # sign-windows.{cmd,ps1}, verify-signature.ps1
├── .github/                      # Workflows, dependabot, tauri-linux-deps.txt
├── package.json                  # npm config; `imports` maps #lib to src/lib
├── vite.config.js                # Vite + SvelteKit config (there is no svelte.config.js)
├── AGENTS.md                     # Architecture and project conventions
├── SECURITY.md                   # Reporting policy
├── CHANGELOG.md                  # Version history
└── BUILD.md                      # This file
```
