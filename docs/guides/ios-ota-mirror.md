---
description: Read when you publish a second private iPhone install site from one or two Macs while keeping the tailnet site.
---

# Mirror Codync Dev for iPhone

Use this optional developer tool when a phone can reach a private HTTPS service but cannot use the tailnet. The [normal install](development.md) still packages the signed build and serves its own page. The mirror reads the finished `~/.codync-ota/app.ipa` on each Mac. It cannot publish from an unpackaged app or fix a failed build. A failed mirror transfer leaves the original site alone.

## Set up the receiving Mac

Use Python 3.9 or newer. Copy the tool from a trusted checkout to a stable location on **both** Macs. Repeat after updating the tool.

```sh
mkdir -p -m 700 ~/.codync-ota-mirror
cp tools/ios-ota-mirror.py ~/.codync-ota-mirror/
```

On the receiver, give the service its own DNS name and a certificate trusted by the iPhone. Substitute your own hostname and local paths in these examples. Keep your DNS credentials, SSH configuration, VPN rules and certificate files out of Git.

```sh
python3 ~/.codync-ota-mirror/ios-ota-mirror.py serve \
  --host ota.example.org --cert /path/to/fullchain.pem --key /path/to/key.pem
```

Keep this process running while the phone downloads. It listens only on IPv4 loopback, port 19443 by default, and reads the current certificate on each connection. Use an authenticated private tunnel such as HY2 to forward the phone's requests for that hostname on TCP 443 to the listener, preserving TLS. Restrict access to the intended devices. Anyone who can reach the listener can read the builds. Never forward the port from the internet. Signing still restricts installation to devices in the provisioning profile.

## Publish

Run the first command on the receiver for builds made there. Run the second on the other Mac, replacing `mirror` with an SSH alias defined on that Mac. SSH needs noninteractive access to the receiving account, a verified host key and python3 on the remote path. Check with `ssh mirror python3 --version` first.

```sh
python3 ~/.codync-ota-mirror/ios-ota-mirror.py publish mac-mini
python3 ~/.codync-ota-mirror/ios-ota-mirror.py publish macbook --ssh mirror
```

The labels select independent slots. Use one writer per slot and keep both clocks in sync. The receiver checks the transfer digest, Dev bundle identifier and size (up to 512 MiB). It leaves signing and device eligibility to Xcode and iOS. It rejects an older source timestamp. Use `--force` to resend an unchanged file after restoring the receiver. An interrupted transfer can be retried with the same command.

To automate publication, add `--agent` to the appropriate publish command and save its output as a LaunchAgent. For example, on the sending Mac:

```sh
job="$HOME/Library/LaunchAgents/dev.codync.ota-mirror.macbook.plist"
python3 ~/.codync-ota-mirror/ios-ota-mirror.py publish macbook --ssh mirror --agent > "$job"
launchctl bootstrap "gui/$(id -u)" "$job"
```

On the receiver use `mac-mini` for both the label suffix and the source, and omit `--ssh mirror`. The agent runs at login, on IPA changes and every 90 seconds. It skips an unchanged file after success. Check `~/.codync-ota-mirror/publish.log` for errors. To stop, run `launchctl bootout "gui/$(id -u)" "$job"`, move that plist out of LaunchAgents, and stop the mirror server. Keep the original OTA service running.

## Install

Use `https://ota.example.org/macbook`, `/mac-mini` or `/latest` in Safari. Latest compares the source IPA modification times. Each install page pins the selected package by SHA-256. On publication the tool prunes packages superseded more than a day ago for that source.

For Shortcuts, paste this into an Open URLs action, changing the hostname and optionally replacing `latest` with a source label:

```text
itms-services://?action=download-manifest&url=https://ota.example.org/latest/manifest.plist
```

Keep the tunnel connected through the system download. If the system doesn't open that URL, use the Safari page. The iOS confirmation and app install still need an eligible real phone.

Run `python3 tools/ios-ota-mirror-test.py` for the isolated publisher and download tests.
