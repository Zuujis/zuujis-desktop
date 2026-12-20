# The Zuujis folder in Finder

A File Provider extension that shows each attached storage as its own line in Finder's sidebar, and a helper the
Zuujis app runs to manage it. Both are built with `swiftc`; no Xcode project.

| Folder | What is in it |
|---|---|
| `Shared/` | API client, sign-in and refresh, storage actions, large uploads and resumed downloads |
| `Provider/` | the File Provider extension |
| `Host/` | the helper (`ZuujisFinder.app`), including sign-in through the system browser |
| `Tests/` | tests with a fake API in the same process |

## Build and test

```sh
finder/test.sh
finder/compile.sh /some/output/folder   # link both programs without signing
APP_GROUP=TEAMID.com.zuujis.desktop CODESIGN_ID="…" finder/build.sh path/to/Zuujis.app 1.2.3
```

`build.sh` needs a real signing identity (not ad hoc) and writes `Zuujis.app/Contents/Helpers/ZuujisFinder.app`.
Run it before the containing app is signed.

## Helper

Run `Zuujis.app/Contents/Helpers/ZuujisFinder.app/Contents/MacOS/ZuujisFinder` with one command:

| Arguments | What it does |
|---|---|
| `sign-in` | Opens the system browser and waits up to 5 minutes. Fails with `busy` if already signed in. |
| `state` | Reports the saved state, without asking the server. |
| `refresh` | Asks the server for the list of storage again, then reports the state. |
| `add <connection-id>` | Adds that storage's sidebar line, or renames it. |
| `remove <connection-id>` | Removes the line, keeping files that were not uploaded. |
| `sign-out` | Removes every line, keeping files that were not uploaded, then revokes the sign-in. |

It prints one line of JSON and exits 0, or 1 when `ok` is false:

```json
{
  "ok": true,
  "signedIn": true,
  "connections": [
    { "id": "c-example", "name": "Holiday photos", "can": { "write": true, "upload_in_parts": true }, "folders": null }
  ],
  "domains": [ { "connection": "c-example", "name": "Holiday photos", "enabled": true } ],
  "preserved": []
}
```

- `signedIn`, `connections` and `domains` are left out when the command does not report them.
- `preserved` lists folders that hold files never uploaded. Tell the person where they are.
- `enabled: false` means the person still has to click **Enable** in Finder.
- `error` is a short code: `busy` (another command is running, or already signed in), `cancelled`, `unauthorized`,
  `not_found`, `usage`, `unavailable`, or an error code of the API.

### How the app should use it

1. `sign-in`, then `add` for each storage the person turns on. The extension moves the sign-in from the app group to
   the keychain when its first line is added, so add one straight away. If the person adds none, run `sign-out`.
2. `refresh` when the app starts and when the list is opened; `add` again for a renamed storage and `remove` one that
   is gone.
3. `refresh` answers `unauthorized` when the saved token has expired and the extension has not renewed it, or when
   the sign-in ended. Only the extension renews tokens. Run `state` for the saved list, and offer to sign out and in
   again if Finder also says to sign in.

## Not covered by the tests

Signing, registering with macOS, the Enable click, the keychain, the browser sign-in and Finder itself. Those need a
signed build on a Mac.
