# KPuppy Mirror+

This optional ARMv7 package uses a website session for users whose personal KinoPub site supports the catalogue API but does not expose the OAuth device endpoints. Standard builds keep the device flow.

Follow the Linux build prerequisites in [README](README.md). From native/ run

```sh
cargo test --locked
cargo test --locked --features mirror-plus
bash scripts/build-webos.sh --mirror
```

Install the com.kpuppy.session IPK from dist/. This variant has its own ID and does not publish an update manifest. Its sign-in UI is in Russian.

1. Enter the hostname from your own account, up to 38 ASCII characters. Verify it carefully before confirming twice. HTTPS verifies the hostname, but a valid certificate alone cannot establish that a site belongs to KinoPub. The site you choose receives your credentials.
2. Enter your username and password using the on-screen QWERTY keyboard. Enter the email code if requested. This supports a single-field HTML confirmation form. JavaScript challenges, CAPTCHA and third-party sign-in are unsupported.
3. Use CH+ from the catalogue or the change button on the sign-in screen to edit the hostname. Back cancels editing. Changing the host requires signing in again.

The client checks the selected origin before submitting credentials and restricts confirmation navigation to that origin. Authenticated API calls use the site's /v1/ routes. Persistent cookies reside in a local per-host file with Unix mode 0600. These files are sensitive and are not encrypted. Do not share the application data directory. Sign out before giving away the TV. The website controls expiration and revocation. Website changes may break sign-in.
