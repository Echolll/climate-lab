pkgname=climate-lab
pkgver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$startdir/Cargo.toml")
pkgrel=1
pkgdesc='Climate station analysis laboratory'
arch=('x86_64')
depends=('glibc' 'curl' 'ttf-liberation' 'libglvnd' 'libx11' 'libxkbcommon' 'wayland' 'xdg-desktop-portal')
makedepends=('cargo' 'pkgconf')
optdepends=('xdg-desktop-portal-gtk: GTK file chooser' 'xdg-desktop-portal-kde: KDE file chooser')

build() {
    if [[ -z ${CLIMATE_PREBUILT_BINARY:-} ]]; then
        cargo build --manifest-path "$startdir/Cargo.toml" --target-dir "$srcdir/target" --release --locked
    fi
}

package() {
    install -Dm755 "${CLIMATE_PREBUILT_BINARY:-$srcdir/target/release/climate-lab}" "$pkgdir/usr/bin/climate-lab"
    install -Dm644 "$startdir/packaging/climate-lab.desktop" "$pkgdir/usr/share/applications/climate-lab.desktop"
    install -Dm644 "$startdir/assets/climate-lab.png" "$pkgdir/usr/share/icons/hicolor/256x256/apps/climate-lab.png"
}
