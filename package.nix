{
  lib,
  rustPlatform,
  gtk4,
  gtk4-layer-shell,
  libpulseaudio,
  libglvnd,
  mesa,
  pavucontrol,
  pkg-config,
  wrapGAppsHook4,
}:

rustPlatform.buildRustPackage {
  pname = "waybar-audio-control";
  version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ pkg-config wrapGAppsHook4 ];
  buildInputs = [ gtk4 gtk4-layer-shell libpulseaudio libglvnd ];
  preFixup = ''
    # Fall back to a compatible EGL vendor if the host driver requires a newer glibc.
    gappsWrapperArgs+=(--set-default __EGL_VENDOR_LIBRARY_DIRS /run/opengl-driver/share/glvnd/egl_vendor.d:${mesa}/share/glvnd/egl_vendor.d)
    gappsWrapperArgs+=(--prefix PATH : ${lib.makeBinPath [ pavucontrol ]})
  '';

  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck
    test -x "$out/bin/audio-control"
    grep -aFq '${pavucontrol}/bin' "$out/bin/audio-control"
    runHook postInstallCheck
  '';

  meta = {
    description = "egui audio control popup for Waybar";
    homepage = "https://github.com/mattwend/waybar-audio-control";
    license = lib.licenses.mit;
    mainProgram = "audio-control";
    platforms = lib.platforms.linux;
  };
}
