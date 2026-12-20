# zuujis

Your Zuujis account and storage from a terminal, or from an AI app. It uses only the public API.

```
zuujis signin                      # read only
zuujis signin --write storage      # also add, move and delete
zuujis files list
zuujis files list "Photos:trips/"
zuujis files download "Photos:trips/a.jpg" .
zuujis files upload a.jpg "Photos:trips/"
zuujis help --json
```

A place in storage is written `connection:path`; the connection is its name or id, and a folder's
path ends in `/`. `--json` answers with one JSON object. Exit statuses: 0 done, 1 failed, 2 wrong
usage, 3 not signed in, 4 not allowed, 5 not found, 6 exists or changed, 7 network or server trouble.

Nothing is replaced, moved or deleted by accident: replacing needs `--replace`, moving and renaming
need `--move`, deleting needs `--delete`, and a folder with files in it also `--recursive`. Downloads
and large uploads carry on when the same command is run again. Sharing is not offered yet.

The sign-in is kept in the Mac Keychain, or where that cannot be used in a file only you can read.

## For AI apps

```
zuujis mcp --folder ~/Downloads
```

The app talks to it over standard input and output. It offers tools that change things only when
writing was granted, and reads and saves files on this computer only inside the folders you name.

## Build

`cargo build --release` builds it beside the desktop app; on a Mac, `scripts/bundle-mac.sh` puts it at
`Zuujis.app/Contents/Helpers/zuujis`.
