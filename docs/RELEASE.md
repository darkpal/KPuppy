# Releasing KPuppy (webOS / Homebrew)

Feed used by Homebrew Channel:

`https://raw.githubusercontent.com/darkpal/KPuppy/main/homebrew/apps.json`

That file’s `manifestUrl` must point at the **current** release manifest. Updating only the GitHub Release is not enough if `apps.json` still pins an older tag.

KPuppy Native is the feed's second entry and has its own release workflow:
see [native/README.md](../native/README.md#releasing). The steps below are
the web app's.

## Steps (automated)

`.github/workflows/release.yml` publishes the release. One commit on `main` is
enough:

1. Bump `version` in `package.json` to `0.1.X`.
2. In `homebrew/apps.json` set `manifestUrl` to
   `https://github.com/darkpal/KPuppy/releases/download/v0.1.X/com.kpuppy.app.manifest.json`.
3. Commit as `Release v0.1.X: …` and push / merge to `main`.

The workflow then runs the tests, builds, packages the IPK, writes the manifest
(`ipkHash` as `{ "sha256": "..." }`) and creates the GitHub Release `v0.1.X`
with both files. It skips versions that already have a release and can also be
started by hand from the Actions tab. Until it finishes (a couple of minutes)
the feed points at a manifest that does not exist yet.

Optional repository secrets used by the build: `VITE_SENTRY_DSN`,
`VITE_CLIENT_SECRET`.

## Steps (manual fallback)

```bash
npm run test:run
npm run build
rm -f com.kpuppy.app_*.ipk
ares-package dist -o .

IPK=com.kpuppy.app_0.1.X_all.ipk
SHA=$(shasum -a 256 "$IPK" | cut -d' ' -f1)
# write com.kpuppy.app.manifest.json with version, ipkUrl, ipkHash.sha256

gh release create v0.1.X "$IPK" com.kpuppy.app.manifest.json \
  --repo darkpal/KPuppy --target main --title "v0.1.X" --notes "…"
```

## Common failure

`Invalid file checksum (undefined expected, got …)` → manifest has string `ipkHash` instead of `{ "sha256": "…" }`.

## Distinguish Homebrew checksum errors from LG installer errors

There are two separate verification stages:

1. Homebrew Channel downloads the IPK and compares it with
   `manifest.ipkHash.sha256`.
2. LG `com.webos.appInstallService/dev/install` verifies and installs that
   already-downloaded IPK.

`Invalid file checksum (<expected> expected, got <actual>)` is stage 1. Fix the
manifest or uploaded asset.

`-5: ipk verified failed` is stage 2. Do not rotate the manifest hash blindly.
First prove the public artifact is intact:

```bash
curl -L -o /tmp/kpuppy.ipk \
  https://github.com/darkpal/KPuppy/releases/download/v0.0.X/com.kpuppy.app_0.0.X_all.ipk
shasum -a 256 /tmp/kpuppy.ipk
ares-package -c dist
ares-package -I /tmp/kpuppy.ipk
```

If the downloaded SHA matches the manifest and `ares-package` accepts the IPK,
the failure is device-side. Check automatic TV date/time, an active/extended
Developer Mode session on unrooted setups, or Homebrew Channel root/elevation
state after reboot. A cold TV reboot may be required after correcting that
state. Repacking identical content does not address device signature/session
verification.

## History: v0.1.9 – v0.1.11 assets

Before the release workflow existed, v0.1.9, v0.1.10 and v0.1.11 were served
from the `release-assets` branch (`v0.1.X/` folders). v0.1.11 was later also
published as a GitHub Release, and the feed points there again. The branch is
no longer referenced and can be deleted.
