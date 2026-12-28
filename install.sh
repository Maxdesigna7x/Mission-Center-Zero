#!/usr/bin/env bash
# Per-user installation, from a source checkout or the extracted release.
set -euo pipefail
cd "$(dirname "$0")"
app=mission-center-zero
if [[ -f Cargo.toml && ${1:-} != --prebuilt ]]; then
  cargo build --release --workspace --locked
  src="${CARGO_TARGET_DIR:-target}/release"
else
  src=.
fi
for file in "$app" zero-icons; do
  [[ -x "$src/$file" ]] || { echo "Falta el ejecutable $src/$file" >&2; exit 1; }
done
bin="$HOME/.local/bin"
lib="$HOME/.local/lib/$app"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
icons="$data/icons/hicolor"
desktop="$data/applications/$app.desktop"
mkdir -p "$bin" "$lib" "$icons/scalable/apps" "$data/applications"
if [[ -e "$bin/$app" && $(readlink "$bin/$app" || true) != "$lib/$app" ]]; then
  echo "Hay otro ejecutable en $bin/$app. No se ha sustituido." >&2
  exit 1
fi
tmp=$(mktemp -d "$lib/.install-XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
for file in "$app" zero-icons; do
  install -m755 "$src/$file" "$tmp/$file"
done
executable="$bin/$app"
if [[ "$executable" == *" "* ]]; then executable="\"$executable\""; fi
cat > "$tmp/$app.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Mission Center Zero
GenericName=Monitor de recursos
Comment=Rendimiento, aplicaciones, procesos y servicios del sistema
Exec=$executable
Icon=$app
Terminal=false
Categories=System;Monitor;
Keywords=CPU;GPU;RAM;Zero;procesos;monitor;
StartupWMClass=$app
DESKTOP
if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$tmp/$app.desktop"
fi
install -m644 "$app.svg" "$icons/scalable/apps/$app.svg"
mv -f "$tmp/zero-icons" "$lib/zero-icons"
mv -f "$tmp/$app" "$lib/$app"
ln -sfnT "$lib/$app" "$bin/$app"
install -m644 "$tmp/$app.desktop" "$desktop"
touch "$icons"
if command -v gtk-update-icon-cache >/dev/null; then
  gtk-update-icon-cache -qtf "$icons" || true
fi
if command -v update-desktop-database >/dev/null; then
  update-desktop-database "$data/applications" || true
fi
printf 'Mission Center Zero instalado en %s\n' "$bin/$app"
