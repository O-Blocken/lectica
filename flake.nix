{
  description = "Lectica — an unofficial, local-first Studica desktop client (dev shell and Linux package)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];

      lib = nixpkgs.lib;

      mkPkgs =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };

      forAllSystems = f: lib.genAttrs systems (system: f (mkPkgs system));

      # The Android SDK is unfree and needs its licence accepted, so it gets its own
      # package set; the default shell and the Linux package stay free.
      mkAndroidPkgs =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
          config = {
            allowUnfree = true;
            android_sdk.accept_license = true;
          };
        };

      # Android ABIs the app is built for: x86_64 for the emulator, arm64-v8a for phones.
      androidRustTargets = [
        "x86_64-linux-android"
        "aarch64-linux-android"
      ];

      # SDK platform, build-tools (aapt2, d8, zipalign, apksigner), NDK, emulator and an
      # x86_64 system image, matching what `scripts/android.sh` and Rune's Android host
      # expect (minSdk 26, targetSdk 35).
      androidSdk =
        pkgs:
        (pkgs.androidenv.composeAndroidPackages {
          platformVersions = [ "35" ];
          buildToolsVersions = [ "35.0.0" ];
          includeNDK = true;
          includeEmulator = true;
          includeSystemImages = true;
          systemImageTypes = [ "google_apis" ];
          abiVersions = [ "x86_64" ];
        }).androidsdk;

      # The repository pins its toolchain in `rust-toolchain.toml` (channel plus the
      # clippy/rustfmt components). Reading that file instead of naming a version here
      # keeps `nix develop` and the package on exactly the toolchain `cargo` uses on
      # every other platform.
      toolchain = pkgs: pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;

      # Rune (through winit, wgpu and parley/fontique) loads these with `dlopen` at run
      # time and asks `pkg-config` for them at build time, so they belong in both the
      # dev shell and the runtime wrapper.
      runLibs =
        pkgs: with pkgs; [
          # wgpu: the Vulkan loader is the primary backend, GL is the fallback.
          vulkan-loader
          libGL
          # winit: Wayland, X11 and xkbcommon (plus libxkbcommon-x11 for X11 sessions).
          wayland
          libxkbcommon
          libxcb
          libx11
          libxcursor
          libxi
          libxrandr
          libxext
          # parley/fontique resolve installed system fonts through fontconfig.
          fontconfig
          freetype
        ];
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          name = "lectica";

          # The toolchain supplies cargo, rustc, clippy and rustfmt.
          packages = [
            (toolchain pkgs)
            pkgs.cargo-deny
            pkgs.cargo-nextest # `cargo nextest run --workspace` (see .config/nextest.toml)
            pkgs.cargo-machete # finds unused dependencies
            pkgs.cargo-bloat # shows what takes the space in a release binary
            pkgs.cargo-insta # `cargo insta review` for the UI tree snapshots
            pkgs.nixfmt
            pkgs.python3 # scripts/har_tool.py and scripts/tests need Python 3.11+
          ];

          nativeBuildInputs = [ pkgs.pkg-config ];
          buildInputs = runLibs pkgs ++ [
            # Mesa's software Vulkan driver (lavapipe) so `--snap` scene rendering works
            # on machines without a GPU driver of their own.
            pkgs.mesa
          ];

          env = {
            LD_LIBRARY_PATH = lib.makeLibraryPath (runLibs pkgs);
            RUST_BACKTRACE = "1";
            # jiff (the schedule's time handling) needs a zone-info database; without
            # this it only looks at `/usr/share/zoneinfo`, which Nix does not provide.
            TZDIR = "${pkgs.tzdata}/share/zoneinfo";
          };

          # Put the shell's Mesa on the Vulkan loader's search path without hiding the
          # data directories the rest of the session provides.
          shellHook = ''
            export XDG_DATA_DIRS=${pkgs.mesa}/share''${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}
          '';
        };

        # `nix develop .#android`: the Android SDK, NDK, emulator, JDK and Kotlin, plus the
        # pinned Rust toolchain with the Android targets. See `docs/ANDROID.md`.
        android =
          let
            apkgs = mkAndroidPkgs pkgs.stdenv.hostPlatform.system;
            sdk = androidSdk apkgs;
            sdkRoot = "${sdk}/libexec/android-sdk";
          in
          apkgs.mkShell {
            name = "lectica-android";
            packages = [
              ((toolchain apkgs).override { targets = androidRustTargets; })
              sdk
              apkgs.jdk17
              apkgs.kotlin
              apkgs.python3
              apkgs.zip
            ];
            env = {
              ANDROID_HOME = sdkRoot;
              ANDROID_SDK_ROOT = sdkRoot;
              ANDROID_NDK_LATEST_HOME = "${sdkRoot}/ndk-bundle";
              JAVA_HOME = "${apkgs.jdk17}";
              RUST_BACKTRACE = "1";
            };
          };

        # `nix develop .#windows`: cross-compiles the Windows exe from Linux
        # (`cargo build -p lectica --release --target x86_64-pc-windows-gnu`) with MinGW-w64,
        # and packages it with NSIS (`packaging/windows/package.py`). The nightly workflow
        # builds the Windows release with it.
        windows =
          let
            mingw = pkgs.pkgsCross.mingw-msvcrt-x86_64;
            cc = mingw.stdenv.cc;
          in
          pkgs.mkShell {
            name = "lectica-windows";
            packages = [
              ((toolchain pkgs).override { targets = [ "x86_64-pc-windows-gnu" ]; })
              cc
              # dlltool (the wrapper leaves it out): windows-sys links its import libraries with it.
              cc.bintools.bintools
              pkgs.nsis
              pkgs.python3
            ];
            env = {
              CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "${cc}/bin/${cc.targetPrefix}cc";
              CC_x86_64_pc_windows_gnu = "${cc}/bin/${cc.targetPrefix}cc";
              CXX_x86_64_pc_windows_gnu = "${cc}/bin/${cc.targetPrefix}c++";
              AR_x86_64_pc_windows_gnu = "${cc}/bin/${cc.targetPrefix}ar";
              # The cross compiler's setup hook exports CC=x86_64-w64-mingw32-gcc for
              # everything, so build scripts' C code for the Linux host needs its own.
              CC_x86_64_unknown_linux_gnu = "${pkgs.stdenv.cc}/bin/cc";
              CXX_x86_64_unknown_linux_gnu = "${pkgs.stdenv.cc}/bin/c++";
              AR_x86_64_unknown_linux_gnu = "${pkgs.stdenv.cc.bintools.bintools}/bin/ar";
              # aws-lc's jitterentropy includes <sched.h>, which MinGW ships with winpthreads.
              CFLAGS_x86_64_pc_windows_gnu = "-I${mingw.windows.pthreads}/include";
              # Rust's std links libpthread on windows-gnu.
              CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-L native=${mingw.windows.pthreads}/lib";
              RUST_BACKTRACE = "1";
            };
          };
      });

      packages = forAllSystems (
        pkgs:
        let
          rust = toolchain pkgs;
          rustPlatform = pkgs.makeRustPlatform {
            cargo = rust;
            rustc = rust;
          };
          libs = runLibs pkgs ++ [
            # nixpkgs' cargo setup hook points the "-sys" crates at system libraries
            # (AWS_LC_SYS_USE_SYSTEM=1 for rustls' aws-lc-rs, and
            # LIBSQLITE3_SYS_USE_PKG_CONFIG=1, which overrides `rusqlite`'s "bundled"
            # feature), so both libraries have to be in the inputs.
            pkgs.aws-lc
            pkgs.sqlite
          ];

          # Rune comes from a git revision pinned in Cargo.lock; read the revision from
          # there so `flake.nix` never carries a second pin. `importCargoLock` keys an
          # output hash by revision, so one entry covers every crate of that revision
          # (`rune`, `rune-notify`, `rune-i18n` and the `[patch.crates-io]` entries).
          # After bumping the pin, take the new hash from the `got:` line of a build:
          #   nix build --no-link 2>&1 | grep 'got:'
          runeHash = "sha256-Pkln4wUBfOd9A+PHyIr0gAtIQ56cEwOee+LmSce2dfs=";

          runeRev =
            let
              pinned = lib.findFirst (package: package.name == "rune") {
                source = "";
              } (lib.importTOML ./Cargo.lock).package;
              match = builtins.match ".*#([0-9a-f]{40})$" pinned.source;
            in
            if match == null then
              throw "flake.nix: the Rune git revision could not be read from Cargo.lock"
            else
              builtins.head match;

          runeSource = pkgs.fetchgit {
            url = "https://github.com/anomalyco/rune";
            rev = runeRev;
            hash = runeHash;
          };

          # `importCargoLock` vendors each crate of Rune's workspace on its own, but
          # `rune-text` embeds the workspace fonts through a path that walks out of its
          # crate directory (`../../../rune/assets`). Re-create that directory where the
          # vendored crate resolves it instead of patching the crate. The crates
          # themselves are linked, not copied.
          vendoredDeps = rustPlatform.importCargoLock {
            lockFile = ./Cargo.lock;
            outputHashes = {
              "rune-0.0.1" = runeHash;
            };
          };

          cargoDeps = pkgs.runCommand "cargo-vendor-dir" { } ''
            mkdir -p $out
            cp -as ${vendoredDeps}/. $out/
            chmod u+w $out
            mkdir -p $out/rune
            cp -r ${runeSource}/crates/rune/assets $out/rune/assets
          '';
        in
        {
          default = rustPlatform.buildRustPackage {
            pname = "lectica";
            version = (lib.importTOML ./Cargo.toml).workspace.package.version;

            src = lib.cleanSource ./.;
            inherit cargoDeps;

            # The workspace's `default-members` skip the Rune app, so ask for it.
            cargoBuildFlags = [
              "--package"
              "lectica"
            ];

            # Same feature set as `packaging/linux/package.py`, which builds the AppImage
            # with `rune/tooling`: it enables Rune's `--snap` headless scene rendering.
            buildFeatures = [ "rune/tooling" ];

            # The suite binds loopback sockets (wiremock) and builds the Rune app; run it
            # from the dev shell instead (`cargo test --workspace`).
            doCheck = false;

            nativeBuildInputs = [
              pkgs.pkg-config
              pkgs.makeWrapper
              # Fixes DT_NEEDED/RPATH for everything the binary links directly
              # (fontconfig, freetype, aws-lc), since a Nix build has no `/usr/lib`.
              pkgs.autoPatchelfHook
              # Points the binary at the driving GPU stack (`/run/opengl-driver`) of the
              # machine it runs on, which is how Vulkan ICDs are found on NixOS.
              pkgs.addDriverRunpath
            ];
            buildInputs = libs;

            postInstall = ''
              install -Dm644 packaging/linux/dk.lectica.app.desktop $out/share/applications/dk.lectica.app.desktop
              install -Dm644 packaging/linux/dk.lectica.app.metainfo.xml $out/share/metainfo/dk.lectica.app.metainfo.xml
              install -Dm644 assets/icons/lectica.svg $out/share/icons/hicolor/scalable/apps/dk.lectica.app.svg
              for icon in assets/icons/lectica-*.png; do
                size=$(basename "$icon" .png)
                install -Dm644 "$icon" "$out/share/icons/hicolor/''${size#lectica-}x''${size#lectica-}/apps/dk.lectica.app.png"
              done
            '';

            # Everything Rune `dlopen`s (Vulkan, Wayland, X11, xkbcommon) has to be on the
            # library path, because a Nix build has no `/usr/lib` to fall back on.
            postFixup = ''
              addDriverRunpath $out/bin/lectica
              wrapProgram $out/bin/lectica \
                --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath libs} \
                --set-default TZDIR ${pkgs.tzdata}/share/zoneinfo
            '';

            meta = {
              description = "Unofficial, local-first Studica desktop client";
              homepage = "https://github.com/O-Blocken/lectica";
              license = lib.licenses.gpl3Only;
              mainProgram = "lectica";
              platforms = lib.platforms.linux;
            };
          };
        }
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt);

      # `nix flake check` covers the gates that build without network access and without a
      # full Rune compile. The Rust gates run from the dev shell:
      #   nix develop -c bash -c 'cargo check --workspace && cargo test --workspace &&
      #     cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all -- --check'
      checks = forAllSystems (pkgs: {
        fmt =
          pkgs.runCommand "lectica-cargo-fmt"
            {
              nativeBuildInputs = [ (toolchain pkgs) ];
            }
            ''
              cp -r ${./.} source
              chmod -R u+w source
              cd source
              export CARGO_HOME=$PWD/.cargo-home
              cargo fmt --all -- --check
              touch $out
            '';

        har-tool-tests =
          pkgs.runCommand "lectica-har-tool-tests"
            {
              nativeBuildInputs = [ pkgs.python3 ];
              PYTHONDONTWRITEBYTECODE = "1";
            }
            ''
              cp -r ${./.} source
              chmod -R u+w source
              cd source
              python -I -m unittest discover -s scripts/tests
              touch $out
            '';
      });
    };
}
