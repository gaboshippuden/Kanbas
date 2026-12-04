# Building Kanbas on Linux

Work in progress on the `linux-release` branch. Kanbas needs no Linux-specific code changes
(windowing, GPU, fonts and clipboard load their system libraries at runtime; file dialogs use the
xdg portal; SQLite is bundled; HTTPS uses rustls), but this has not been compiled on Linux yet.

## Arch-based (CachyOS, Omarchy)

```sh
# Toolchain and build deps
sudo pacman -S --needed base-devel git rustup
rustup default stable

# Runtime deps (usually already there on a desktop install)
sudo pacman -S --needed vulkan-icd-loader libxkbcommon wayland libx11 libxcursor libxi \
    fontconfig xdg-desktop-portal
#   + a Vulkan driver: vulkan-radeon (AMD), vulkan-intel (Intel) or nvidia-utils (NVIDIA)
#   + a portal backend for file dialogs: xdg-desktop-portal-hyprland (Omarchy) or
#     xdg-desktop-portal-kde / -gnome / -gtk (CachyOS, by desktop)

# Get the code (private repo: sign in first with `gh auth login`, or use an SSH key)
git clone -b linux-release https://github.com/gaboshippuden/Kanbas.git
cd Kanbas

# Build (first build compiles the whole workspace: ~10-15 min)
cargo build --release -p kanbas

# Try it
./target/release/kanbas

# Package and install for your user (~/.local, no sudo)
sh apps/kanbas/packaging/linux/package.sh
cd target/linux-release && tar xzf Kanbas-*-linux-x86_64.tar.gz && cd Kanbas-*-linux-x86_64 && ./install.sh
```

Omarchy runs Hyprland (Wayland only): Kanbas uses Wayland natively. If the window doesn't open,
try `WINIT_UNIX_BACKEND=x11 ./kanbas` (needs XWayland) and check `RUST_LOG=warn ./kanbas` output.

Data lives in `~/.local/share/kanbas`. Boards export and import as JSON (avatar menu). `install.sh`
also installs the MCP server: `claude mcp add --scope user kanbas -- ~/.local/bin/kanbas-mcp`.

## Files here

| File | What |
| --- | --- |
| `package.sh` | Builds `target/linux-release/Kanbas-<version>-linux-x86_64.tar.gz` (+ AppImage if `appimagetool` is available) |
| `install.sh` | Per-user install into `~/.local` (`--uninstall` removes it, keeps your data) |
| `kanbas.desktop` | Launcher entry (`StartupWMClass=Kanbas`) |
| `README.txt` | Goes in the tarball: run/install steps and runtime packages |
| `../linux-build.yml` | GitHub Actions workflow (ubuntu-22.04); copy into `.github/workflows/` to use |

## Ideas for next steps

- A `PKGBUILD` so it installs with `makepkg -si` / pacman (and uninstalls with `pacman -R kanbas`)
- Hyprland window rules for Omarchy if needed (class `Kanbas`)
