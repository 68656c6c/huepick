{
  description = "huepick: a screen colour picker with colour names and colour-blind simulation";

  inputs.nixpkgs.url = "https://channels.nixos.org/nixos-26.11/nixexprs.tar.zst";
  # a Rust that can build for Android, which nixpkgs' own cannot
  inputs.fenix = {
    url = "github:nix-community/fenix";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    {
      self,
      nixpkgs,
      fenix,
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (s: f nixpkgs.legacyPackages.${s});
    in
    {
      packages = forAll (pkgs: rec {
        huepick = pkgs.rustPlatform.buildRustPackage {
          pname = "huepick";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = self;
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = [
            pkgs.pkg-config
            pkgs.makeWrapper
          ];
          buildInputs = [ pkgs.libxkbcommon ];
          # tests/headless.rs runs the picker on a sway that draws to memory,
          # and has grim say what was on screen; the wrapped sway starts a
          # session bus, which a build has none of
          nativeCheckInputs = [
            pkgs.sway-unwrapped
            pkgs.swaybg
            pkgs.grim
            pkgs.dbus
          ];
          preCheck = "export HUEPICK_HEADLESS=1";
          postInstall = ''
            wrapProgram $out/bin/huepick --prefix PATH : ${
              pkgs.lib.makeBinPath [
                pkgs.wl-clipboard
                pkgs.fontconfig
              ]
            }
            install -Dm644 theme.conf.template $out/share/huepick/theme.conf.template
            id=io.github._68656c6c.huepick
            install -Dm644 packaging/linux/$id.desktop -t $out/share/applications
            install -Dm644 packaging/linux/$id.metainfo.xml -t $out/share/metainfo
            install -Dm644 packaging/linux/$id.svg -t $out/share/icons/hicolor/scalable/apps
            mkdir -p $out/share/noctalia-plugins
            cp -r plugin/. $out/share/noctalia-plugins/
          '';
          meta.mainProgram = "huepick";
        };
        default = huepick;
      });

      # Renders the overlay offline for every vision mode, for a look without a display.
      checks = forAll (pkgs: {
        preview =
          let
            huepick = self.packages.${pkgs.stdenv.hostPlatform.system}.huepick;
          in
          pkgs.runCommand "huepick-preview"
            {
              FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.atkinson-hyperlegible-next ]; };
            }
            ''
              mkdir -p $out
              export HOME=$TMPDIR
              for v in normal protan deutan tritan achroma; do
                ${huepick}/bin/huepick demo $out/$v.png --vision $v \
                  --theme ${./examples/theme.conf} --font "Atkinson Hyperlegible Next"
              done
              ${huepick}/bin/huepick describe '#3a7bd5' > $out/describe.json
              ${huepick}/bin/huepick chip '#a1873a' $out/chip.png \
                --theme ${./examples/theme.conf} --font "Atkinson Hyperlegible Next"
              ${huepick}/bin/huepick keycard $out/keys.png \
                --theme ${./examples/theme.conf} --font "Atkinson Hyperlegible Next"
              ${huepick}/bin/huepick panel '#e0845b' $out/window.png \
                --theme ${./examples/theme.conf} --font "Atkinson Hyperlegible Next"
            '';
      });

      # For the Android app in android/: `nix develop .#android`, then
      # `cd android && gradle assembleDebug`. The SDK is unfree, and its
      # licence is accepted here on behalf of whoever enters the shell.
      devShells.x86_64-linux.android =
        let
          system = "x86_64-linux";
          pkgs = import nixpkgs {
            inherit system;
            config = {
              allowUnfree = true;
              android_sdk.accept_license = true;
            };
          };
          buildTools = "36.0.0";
          android = pkgs.androidenv.composeAndroidPackages {
            platformVersions = [ "36" ];
            buildToolsVersions = [ buildTools ];
            includeNDK = true;
            includeEmulator = true;
            includeSystemImages = true;
            systemImageTypes = [ "default" ];
            abiVersions = [ "x86_64" ];
          };
          sdk = "${android.androidsdk}/libexec/android-sdk";
          rust = fenix.packages.${system};
        in
        pkgs.mkShell {
          packages = [
            (rust.combine [
              rust.stable.cargo
              rust.stable.rustc
              rust.targets.aarch64-linux-android.stable.rust-std
              rust.targets.x86_64-linux-android.stable.rust-std
            ])
            pkgs.cargo-ndk
            pkgs.gradle
            pkgs.jdk17
            android.androidsdk
          ];
          ANDROID_HOME = sdk;
          ANDROID_SDK_ROOT = sdk;
          ANDROID_NDK_HOME = "${sdk}/ndk-bundle";
          JAVA_HOME = pkgs.jdk17.home;
          # the aapt2 that Gradle would fetch is built for another Linux
          GRADLE_OPTS = "-Dorg.gradle.project.android.aapt2FromMavenOverride=${sdk}/build-tools/${buildTools}/aapt2";
        };

      formatter = forAll (pkgs: pkgs.nixfmt);
    };
}
