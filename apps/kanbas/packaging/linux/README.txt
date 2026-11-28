Kanbas @VERSION@ for Linux (x86_64)
==================================

Run without installing:

    ./kanbas

Install for the current user (binary in ~/.local/bin, menu entry and icon
in ~/.local/share):

    ./install.sh

Remove it again:

    ./install.sh --uninstall

Your boards are stored in ~/.local/share/kanbas (uninstalling keeps them).

Runtime requirements
--------------------
glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 or later).
Windowing and the GPU are loaded at runtime, so install:

  Debian/Ubuntu:
    sudo apt install libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 \
      libx11-6 libx11-xcb1 libxcb1 libxcursor1 libxi6 libvulkan1 \
      mesa-vulkan-drivers libegl1 libfontconfig1 xdg-desktop-portal

  Arch (CachyOS, Omarchy):
    sudo pacman -S --needed vulkan-icd-loader libxkbcommon wayland libx11       libxcursor libxi fontconfig xdg-desktop-portal
    (+ vulkan-radeon / vulkan-intel / nvidia-utils, and a portal backend such
    as xdg-desktop-portal-hyprland, -kde or -gtk)

  Fedora:
    sudo dnf install libxkbcommon libxkbcommon-x11 libwayland-client \
      libX11 libX11-xcb libxcb libXcursor libXi vulkan-loader \
      mesa-vulkan-drivers mesa-libEGL fontconfig xdg-desktop-portal

The GPU needs a Vulkan driver, or OpenGL ES through EGL as a fallback.
File open/save dialogs use xdg-desktop-portal (plus a backend such as
xdg-desktop-portal-gtk, -gnome or -kde).
