#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
format="${1:-all}"
case "$format" in
    all|deb|rpm|tar|arch) ;;
    *) printf 'Usage: %s [all|deb|rpm|tar|arch]\n' "$0" >&2; exit 2 ;;
esac
cargo_target="${CARGO_TARGET_DIR:-target}"
version=$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)
binary="$cargo_target/release/agl-rust"
if [[ ! -x "$binary" ]]; then
    printf 'Build with cargo build --release --locked first.\n' >&2
    exit 1
fi
if [[ "$(uname -m)" != x86_64 ]]; then
    printf 'Release packages currently target x86_64.\n' >&2
    exit 1
fi
output="$PWD/dist"
mkdir -p "$output"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
desktop=packaging/io.github.gadgetn1k.ArizonaLinuxLauncher.desktop
icon="${desktop%.desktop}.png"

if [[ "$format" == all || "$format" == deb ]]; then
    root="$work/deb"
    install -Dm755 "$binary" "$root/usr/bin/agl-rust"
    install -Dm644 "$desktop" "$root/usr/share/applications/${desktop##*/}"
    install -Dm644 "$icon" "$root/usr/share/icons/hicolor/256x256/apps/${icon##*/}"
    install -Dm644 README.md "$root/usr/share/doc/agl-rust/README.md"
    install -Dm644 CHANGELOG.md "$root/usr/share/doc/agl-rust/CHANGELOG.md"
    install -Dm644 vendor/roboto/LICENSE "$root/usr/share/doc/agl-rust/Roboto-LICENSE"
    install -Dm644 vendor/roboto/NOTICE "$root/usr/share/doc/agl-rust/Roboto-NOTICE"
    install -Dm644 vendor/fira/OFL.txt "$root/usr/share/doc/agl-rust/Fira-OFL.txt"
    mkdir -p "$root/DEBIAN"
    glibc_version=$(readelf --version-info "$binary" |
        sed -nE 's/.*Name: GLIBC_([0-9.]+) .*/\1/p' | sort -V | tail -n 1)
    if [[ -z "$glibc_version" ]]; then
        printf 'Could not determine the minimum glibc version.\n' >&2
        exit 1
    fi
    cat > "$root/DEBIAN/control" <<CONTROL
Package: agl-rust
Version: $version
Section: games
Priority: optional
Architecture: amd64
Maintainer: GADGETN1K <GADGETN1K@users.noreply.github.com>
Depends: libc6 (>= $glibc_version), libgtk-4-1 (>= 4.8), libfontconfig1, python3 (>= 3.11), bash
Homepage: https://github.com/GADGETN1K/agl-rust
Description: Native Linux launcher for Arizona RP and Rodina
 Unofficial GTK launcher with game updates and server selection.
 Windows game clients run through Wine or Proton via umu.
CONTROL
    deb="$output/agl-rust_${version}_amd64.deb"
    if command -v dpkg-deb >/dev/null; then
        dpkg-deb --root-owner-group --build "$root" "$deb"
    else
        mkdir "$work/deb-ar"
        printf '2.0\n' > "$work/deb-ar/debian-binary"
        tar --sort=name --owner=0 --group=0 -czf "$work/deb-ar/control.tar.gz" -C "$root/DEBIAN" ./control
        tar --sort=name --owner=0 --group=0 -czf "$work/deb-ar/data.tar.gz" -C "$root" ./usr
        (cd "$work/deb-ar" && ar rc agl-rust.deb debian-binary control.tar.gz data.tar.gz)
        mv "$work/deb-ar/agl-rust.deb" "$deb"
    fi
fi

if [[ "$format" == all || "$format" == rpm ]]; then
    if ! command -v rpmbuild >/dev/null; then
        printf 'The RPM build requires rpmbuild.\n' >&2
        exit 1
    fi
    rpm_root="$work/rpm"
    install -Dm755 "$binary" "$rpm_root/SOURCES/agl-rust"
    install -Dm644 "$desktop" "$rpm_root/SOURCES/${desktop##*/}"
    install -Dm644 "$icon" "$rpm_root/SOURCES/${icon##*/}"
    install -Dm644 README.md "$rpm_root/SOURCES/README.md"
    install -Dm644 CHANGELOG.md "$rpm_root/SOURCES/CHANGELOG.md"
    install -Dm644 vendor/roboto/LICENSE "$rpm_root/SOURCES/Roboto-LICENSE"
    install -Dm644 vendor/roboto/NOTICE "$rpm_root/SOURCES/Roboto-NOTICE"
    install -Dm644 vendor/fira/OFL.txt "$rpm_root/SOURCES/Fira-OFL.txt"
    rpmbuild -bb --target x86_64 \
        --define "_topdir $rpm_root" \
        --define "agl_version $version" \
        --define "dist %{nil}" \
        packaging/agl-rust.spec
    install -m644 "$rpm_root/RPMS/x86_64/agl-rust-$version-1.x86_64.rpm" "$output/"
fi

if [[ "$format" == all || "$format" == tar ]]; then
    archive="agl-rust-$version-linux-x86_64"
    install -Dm755 "$binary" "$work/$archive/agl-rust"
    install -Dm644 "$desktop" "$work/$archive/${desktop##*/}"
    install -Dm644 "$icon" "$work/$archive/${icon##*/}"
    install -Dm644 README.md "$work/$archive/README.md"
    install -Dm644 CHANGELOG.md "$work/$archive/CHANGELOG.md"
    install -Dm644 vendor/roboto/LICENSE "$work/$archive/Roboto-LICENSE"
    install -Dm644 vendor/roboto/NOTICE "$work/$archive/Roboto-NOTICE"
    install -Dm644 vendor/fira/OFL.txt "$work/$archive/Fira-OFL.txt"
    tar --sort=name --owner=0 --group=0 -C "$work" -czf "$output/$archive.tar.gz" "$archive"
fi

if [[ "$format" == arch ]]; then
    if ! command -v makepkg >/dev/null; then
        printf 'The Arch package requires makepkg.\n' >&2
        exit 1
    fi
    arch_root="$work/arch"
    mkdir "$arch_root"
    sed "s/@VERSION@/$version/" packaging/PKGBUILD > "$arch_root/PKGBUILD"
    install -m755 "$binary" "$arch_root/agl-rust"
    install -m644 -t "$arch_root" "$desktop" "$icon" README.md CHANGELOG.md
    install -m644 vendor/roboto/LICENSE "$arch_root/Roboto-LICENSE"
    install -m644 vendor/roboto/NOTICE "$arch_root/Roboto-NOTICE"
    install -m644 vendor/fira/OFL.txt "$arch_root/Fira-OFL.txt"
    (
        cd "$arch_root"
        PKGDEST="$output" PKGEXT='.pkg.tar.zst' makepkg --force --nodeps --noconfirm
    )
fi
