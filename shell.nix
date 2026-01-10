{
  pkgs ? import <nixpkgs> { },
}:
let
  toolchain = pkgs.rust.packages.stable;
in
pkgs.mkShell rec {
  packages = with pkgs; [
    toolchain.cargo
    toolchain.rustc
    toolchain.rustfmt
    toolchain.clippy
    pkg-config
    alsa-lib
    udev
    xorg.libX11
    xorg.libXcursor
    xorg.libXi
    wayland
  ];

  LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [
    pkgs.vulkan-loader
    pkgs.libxkbcommon
    pkgs.wayland
    pkgs.udev
  ];

  RUST_SRC_PATH = toolchain.rustPlatform.rustLibSrc;
  RUST_TOOLCHAIN_PATH = pkgs.symlinkJoin {
    name = "pathing-toolchain";
    paths = packages;
  };

  LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";

  shellHook = with pkgs; ''
    export BINDGEN_CFLAGS="$(< ${stdenv.cc}/nix-support/libc-crt1-cflags) \
    $(< ${stdenv.cc}/nix-support/libc-cflags) \
    $(< ${stdenv.cc}/nix-support/cc-cflags) \
    $(< ${stdenv.cc}/nix-support/libcxx-cxxflags) \
    ${lib.optionalString stdenv.cc.isClang "-idirafter ${stdenv.cc.cc.lib}/lib/clang/${lib.getVersion stdenv.cc.cc}/include"} \
    ${lib.optionalString stdenv.cc.isGNU "-isystem ${lib.getDev stdenv.cc.cc}/include/c++/${lib.getVersion stdenv.cc.cc} -isystem ${stdenv.cc.cc}/include/c++/${lib.getVersion stdenv.cc.cc}/${stdenv.hostPlatform.config}"} \
    $NIX_CFLAGS_COMPILE"
  '';
}
