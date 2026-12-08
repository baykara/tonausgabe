# tonausgabe

A small macOS command-line tool that reads, switches and safely restores the default sound output.

- No sudo, no dependencies: it talks to CoreAudio directly.
- Output is JSON, so scripts can use it.
- A watchdog switches the output back if the program that changed it crashes. Useful when you route sound to a
  virtual device such as BlackHole for a call or a recording and do not want the Mac to stay silent afterwards.

"Tonausgabe" is German for "sound output". The commands are German words.

## Build

```sh
cargo build --release
```

The binary is `target/release/tonausgabe`. macOS only.

## Use

```sh
tonausgabe liste                 # all output devices
tonausgabe jetzt                 # current default output
tonausgabe echt                  # best real (non-virtual) device
tonausgabe setze "BlackHole 2ch" # switch by UID or name
tonausgabe zurueck <UID>         # switch back; falls back to the best real device
```

Watchdog:

```sh
tonausgabe wache --zurueck <UID> --nur-wenn <UID> --puls /tmp/alive [--frist 20] [--max 21600]
```

While the file `/tmp/alive` exists and is touched at least every `--frist` seconds, nothing happens. When it goes
stale or disappears, the output is switched back to `--zurueck`, but only if it is still on `--nur-wenn`.

## License

MIT
