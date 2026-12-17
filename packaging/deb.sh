#!/bin/bash
# Builds the .deb package from an already compiled executable.
#
#   cargo build --release --locked -p olaria && packaging/deb.sh
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
architecture=$(dpkg --print-architecture)
binary=${CARGO_TARGET_DIR:-target}/release/olaria
output=${CARGO_TARGET_DIR:-target}/debian
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root=$work/olaria

install -Dm755 "$binary" "$root/usr/bin/olaria"
install -Dm644 packaging/olaria.desktop "$root/usr/share/applications/olaria.desktop"
install -Dm644 packaging/olaria.svg "$root/usr/share/icons/hicolor/scalable/apps/olaria.svg"
install -Dm644 packaging/olaria.xml "$root/usr/share/mime/packages/olaria.xml"
doc=$root/usr/share/doc/olaria
install -Dm644 packaging/copyright "$doc/copyright"
install -Dm644 LICENSE-MIT "$doc/LICENSE.mit"
install -Dm644 LICENSE-APACHE "$doc/LICENSE.apache"
install -Dm644 crates/olaria/assets/icons/LICENSE "$doc/LICENSE.fluent-icons"
install -Dm644 crates/olaria/assets/fonts/Inter-OFL.txt "$doc/LICENSE.inter"
install -Dm644 crates/olaria/assets/fonts/CascadiaCode-OFL.txt "$doc/LICENSE.cascadia-code"

# Dependencies on libraries linked into the executable come from the executable itself. The others are only loaded at runtime.
mkdir -p "$work/debian" && touch "$work/debian/control"
linked=$(cd "$work" && dpkg-shlibdeps -O olaria/usr/bin/olaria 2>/dev/null | sed -n 's/^shlibs:Depends=//p')

mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: olaria
Version: $version
Architecture: $architecture
Maintainer: ThiagoNascBarros <ThiagoNascBarros@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $linked, libwayland-client0, libvulkan1, curl, util-linux
Recommends: dotnet-sdk-10.0, git, mesa-vulkan-drivers
Section: devel
Priority: optional
Homepage: https://github.com/ThiagoNascBarros/olaria
Description: IDE para C# e .NET
 Editor com inteligência de C#, compilação, depuração, testes, NuGet, Git,
 requisições HTTP e Hot Reload. Precisa de uma sessão Wayland com Vulkan.
CONTROL

mkdir -p "$output"
package=$output/olaria_${version}_$architecture.deb
dpkg-deb --root-owner-group --build "$root" "$package" >/dev/null
echo "$package"
