# Building from source

[All documents](README.md)

The core and the command line are an ordinary Rust workspace. The window is [Tauri 2](https://tauri.app) (`app/src-tauri`)
around a web interface in Svelte (`app/`).

**For every system:** Git, [Rust](https://rustup.rs) stable, [Node.js](https://nodejs.org) 24, pnpm 12
(`npm install -g pnpm@12`).

```sh
git clone https://github.com/dsavdevtr/omnimea.git
cd omnimea/app
pnpm install
```

- [Trying the interface in a browser](#trying-the-interface-in-a-browser)
- [Linux](#linux)
- [Windows](#windows)
- [Android](#android)
- [macOS and iOS](#macos-and-ios)
- [Checks and tests](#checks-and-tests)

## Trying the interface in a browser

`pnpm dev` in `app/` opens the interface with made-up data. No Rust, no servers: handy for work on the look.

## Linux

Packages on Debian and Ubuntu:

```sh
sudo apt install build-essential pkg-config libssl-dev libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev \
  libayatana-appindicator3-dev libxdo-dev
```

In `app/`:

```sh
pnpm tauri dev                       # run from the source
pnpm tauri build --bundles deb       # target/release/bundle/deb/ (also: appimage, rpm)
```

The release build uses link-time optimisation: it takes several minutes and about 2 GB of memory. `CARGO_BUILD_JOBS=2`
keeps a small machine usable. A package runs on systems whose glibc is at least as new as the one it was built on.

## Windows

1. [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development with
   C++".
2. Rust with the default toolchain (`stable-x86_64-pc-windows-msvc`), Node.js and pnpm as above. WebView2 is already part of
   Windows 10 and 11.

In `app/`: `pnpm tauri build`. The installers are in `target\release\bundle\nsis\` and `target\release\bundle\msi\`.

## Android

1. Java 17 and the Android SDK with `platform-tools`, `platforms;android-37.0`, `build-tools;36.1.0` and
   `ndk;28.2.13676358`.
2. `rustup target add aarch64-linux-android`
3. `ANDROID_HOME` set to the SDK, `NDK_HOME` to `$ANDROID_HOME/ndk/28.2.13676358`.

In `app/`:

```sh
pnpm tauri android build --debug --apk --target aarch64
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

**A release build** (`--apk` without `--debug`) is signed with your own key. Write a properties file *outside the
repository* and point `OMNIMEA_KEYSTORE` to it:

```properties
storeFile=/absolute/path/to/release.jks
keyAlias=omnimea
password=…
```

Without it, the release APK is left unsigned. Android does not install an app over one signed with another key, so your
build cannot update the one from Releases.

## macOS and iOS

These need a Mac with Xcode (26 or newer for iOS). We build them on GitHub's machines only, and **have not tried them on real
devices yet**.

macOS, in `app/`:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
pnpm tauri build --target universal-apple-darwin --bundles app,dmg
```

The `.dmg` is not signed. macOS blocks it at first: open it, then allow it in **System Settings** → **Privacy & Security**.

iOS, for the simulator. The Xcode project is not kept in the repository; the first command makes it.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
pnpm tauri ios init
pnpm tauri ios build --debug --target aarch64-sim --no-sign
```

[`apple.yml`](../.github/workflows/apple.yml) has the complete steps, including the privacy manifest and icons. With these
repository secrets it also signs, notarizes and uploads to TestFlight: `APPLE_TEAM_ID`, `ASC_KEY_ID`, `ASC_ISSUER_ID`,
`ASC_KEY_P8_BASE64` (an App Store Connect API key with the Admin role), `MACOS_CERTIFICATE_P12_BASE64`,
`MACOS_CERTIFICATE_PASSWORD` (a "Developer ID Application" certificate). The signed path has not been tried.

## Checks and tests

From the root of the repository:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test
```

The connection tests start their own `sshd` as your user. Install `openssh-server` (the service itself need not run); without
it they are skipped.

In `app/`:

```sh
pnpm check                                          # types
pnpm exec playwright-core install chromium          # once
pnpm test:ui                                        # the interface, in Chromium with made-up data
pnpm licenses --check                               # the list of licences is up to date
```

On Windows, `UI_TEST_CHANNEL=msedge` runs the interface tests in the installed Edge.

**Screenshots** for the documents: `pnpm build`, then `node scripts/screenshots.cjs`.

GitHub's workflows ([`ci.yml`](../.github/workflows/ci.yml), `windows.yml`, `apple.yml`) are started by hand, not on every
push.
