# Zuujis desktop

zuujis.com in its own window, built with Tauri 2. This is a Mac prototype; nothing is released.

Pages get no access to the computer: no Tauri command is registered and no capability is granted. Only
`zuujis.com` and its subdomains (and Cloudflare's human check) load in the app. Host, WoW, and other external
sites open in your browser.

Choose **Sign in with your browser** and confirm in the system browser. Use your password, two-factor code, or
passkey there. The browser hands a one-time code back on a local port. The app checks the state and exchanges
the code and its secret for its own hub session. The listener closes after five minutes or when a new sign-in starts.
If the attempt expires, click the sign-in button again.

Registration, password recovery, account security, and admin pages also open in your browser. You can still update
your name in the app. Change your email address in the browser.

MIT licensed.

To try it, build it and then run `scripts/bundle-mac.sh <built binary>`, which makes `dist/Zuujis.app`. The version comes from `Cargo.toml`.

Closing the window leaves the app running, with an icon in the menu bar, so music carries on; quit with ⌘Q or
from that icon. The window opens where it was. **Open at Login** in the app menu starts it when you log in. If
there is no network when it starts, it says so and loads the site once it can.

Settings are in the app menu (Zuujis > Settings…, ⌘,) and open in their own window; the page's own Settings
buttons are hidden in the app.

A team-signed Mac build also carries the Finder folder in `finder/`: **Files in Finder** in the menu bar
icon's menu signs in through the browser and shows each storage you tick as its own line in Finder's sidebar.
Nothing runs until you sign in there.

`bundle-mac.sh` also builds the Mac widgets in `widgets/` (needs Xcode). So far
there is one test Weather widget. It shows the weather where the Mac is, after "Use My Location for
Widgets…" in the Zuujis menu has been allowed; the place is rounded to about a kilometre before it
is sent to the Weather site, and Apple's geocoder names it. The app itself asks
(through `robius-location`, so our code has no `unsafe`); the widget can take five minutes to follow.

The Radio and Player widgets show what the desktop's media bars are playing and have play, pause and
(Player) previous and next buttons. They work only while the app is open, and need a build signed with a
team (`CODESIGN_ID`): the app and widgets share an app group folder. The app asks the page what is
playing once a second; the page is given no way to call the app.

macOS refuses these widgets' redraw requests from the app (`ChronoCoreErrorDomain` 10, cause unknown), so a
widget redraws after its own button press and otherwise looks again every two minutes or later. The app
reaches the shared folder only through `containerURLForSecurityApplicationGroupIdentifier`; a path built by
hand is denied.

## Uploading from the file manager

On a Mac, use "Open With" → Zuujis or drop files on the Dock icon. The app asks which storage and
folder, shows the files and waits for you to confirm; it never replaces what is already there. On
Linux, `scripts/zuujis-upload.desktop` adds the same to "Open With" (needs `zenity`). On Windows, a
shortcut in the `shell:sendto` folder to `zuujis-desktop.exe --upload` adds it to "Send to".

The `zuujis` command and its server for AI apps are in [cli/](cli/README.md).
