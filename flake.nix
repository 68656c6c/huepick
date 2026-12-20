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
          postInstall = ''
            wrapProgram $out/bin/huepick --prefix PATH : ${
              pkgs.lib.makeBinPath [
                pkgs.grim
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
        preview = pkgs.runCommand "huepick-preview" { } ''
          mkdir -p $out
          for v in normal protan deutan tritan achroma; do
            ${
              self.packages.${pkgs.stdenv.hostPlatform.system}.huepick
            }/bin/huepick demo $out/$v.png --vision $v
          done
          ${
            self.packages.${pkgs.stdenv.hostPlatform.system}.huepick
          }/bin/huepick describe '#3a7bd5' > $out/describe.json
        '';
      });

      formatter = forAll (pkgs: pkgs.nixfmt);
    };
}
