{
  lib,
  rustPlatform,
  gtk4,
  gtk4-layer-shell,
  libpulseaudio,
  pavucontrol,
  pkg-config,
  wrapGAppsHook4,
}:

rustPlatform.buildRustPackage {
  pname = "waybar-audio-control";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ pkg-config wrapGAppsHook4 ];
  buildInputs = [ gtk4 gtk4-layer-shell libpulseaudio ];
  preFixup = ''
    gappsWrapperArgs+=(--prefix PATH : ${lib.makeBinPath [ pavucontrol ]})
  '';

  meta = {
    mainProgram = "audio-control";
    platforms = lib.platforms.linux;
  };
}
