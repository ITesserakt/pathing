{ pkgs ? import <nixpkgs> { } }: let
    toolchain = pkgs.rust.packages.stable;
in pkgs.mkShell rec {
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
}