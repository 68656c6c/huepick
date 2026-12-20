{
  description = "huepick: a screen colour picker with colour names and colour-blind simulation";

  inputs.nixpkgs.url = "https://channels.nixos.org/nixos-26.11/nixexprs.tar.zst";

  outputs =
    { self, nixpkgs }:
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
            '';
      });

      formatter = forAll (pkgs: pkgs.nixfmt);
    };
}
