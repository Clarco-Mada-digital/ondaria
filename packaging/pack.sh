#!/usr/bin/env bash
# Ondaria — fabrication des paquets d'installation.
#
#   ./packaging/pack.sh                 tout ce que la machine permet
#   ./packaging/pack.sh deb tar         seulement ces formats
#   ./packaging/pack.sh all             idem sans argument
#
# Formats : deb, rpm, appimage, flatpak, tar, zip, msi, dmg
# Les fichiers sont écrits dans target/dist/.
#
# En local, les formats impossibles à fabriquer sur la machine sont ignorés
# avec un message (et la commande à lancer pour les activer). Sur GitHub, le
# workflow appelle ce script sur chaque système : tout est produit.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

OUT=${OUT:-$ROOT/target/dist}
TOOLS=$ROOT/target/pack-tools
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
OS=$(uname -s)
MACHINE=$(uname -m)
TARGET=${TARGET:-}

BIN=$ROOT/target/release/ondaria
[[ -n "$TARGET" ]] && BIN=$ROOT/target/$TARGET/release/ondaria
[[ "$OS" == "Windows" || "$OS" == "MINGW"* || "$OS" == "MSYS"* ]] && BIN=$BIN.exe

# En compilation croisée (Mac Intel construit sur un Mac Apple…), c'est la cible
# qui compte, pas la machine : sinon les fichiers des deux Mac portent le même nom.
case "${TARGET%%-*}" in
  x86_64)  MACHINE=x86_64 ;;
  aarch64) MACHINE=aarch64 ;;
esac
case "$MACHINE" in
  x86_64|amd64)  DEBARCH=amd64;   APPARCH=x86_64;  RPMARCH=x86_64 ;;
  aarch64|arm64) DEBARCH=arm64;   APPARCH=aarch64; RPMARCH=aarch64 ;;
  *)             DEBARCH=$MACHINE; APPARCH=$MACHINE; RPMARCH=$MACHINE ;;
esac

say()  { printf '\033[1m%s\033[0m\n' "$*"; }
note() { printf '  ℹ  %s\n' "$*"; }
warn() { printf '  ⚠  %s\n' "$*"; }
skip() { printf '  –  %s ignoré : %s\n' "$1" "$2"; }

have() { command -v "$1" >/dev/null 2>&1; }

# Sous Git Bash, les outils Windows (WiX) attendent des chemins C:\…
winpath() { if have cygpath; then cygpath -w "$1"; else printf '%s' "$1"; fi; }

is_linux()   { [[ "$OS" == "Linux" ]]; }
is_macos()   { [[ "$OS" == "Darwin" ]]; }
is_windows() { [[ "$OS" == "Windows" || "$OS" == "MINGW"* || "$OS" == "MSYS"* || "$OS" == "CYGWIN"* ]]; }

# ── préparation ──────────────────────────────────────────────────────────────
prepare() {
  mkdir -p "$OUT" "$TOOLS"

  if [[ ! -x "$BIN" ]]; then
    say "▸ Compilation de la version release"
    local args=(build --release)
    [[ -n "$TARGET" ]] && args+=(--target "$TARGET")
    cargo "${args[@]}"
  fi

  # Les recettes deb/rpm désignent « target/release/ondaria » : en compilation
  # croisée, on y place une copie pour qu'elles la trouvent.
  if [[ -n "$TARGET" && "$BIN" != "$ROOT/target/release/"* ]]; then
    mkdir -p "$ROOT/target/release"
    cp "$BIN" "$ROOT/target/release/$(basename "$BIN")"
  fi

  # L'interface est embarquée dans le binaire : elle doit être à jour.
  if [[ ! -f ui/dist/index.html ]]; then
    say "▸ Compilation de l'interface"
    (cd ui && { [[ -d node_modules ]] || npm ci --no-audit --no-fund; npm run build; })
  fi
}

# Télécharge un outil dans target/pack-tools (sans rien installer sur le système).
fetch() {
  local url=$1 name=$2
  [[ -x "$TOOLS/$name" ]] && return 0
  say "▸ Téléchargement de $name"
  curl -fsSL --retry 3 -o "$TOOLS/$name" "$url"
  chmod +x "$TOOLS/$name"
}

# ── archives portables ───────────────────────────────────────────────────────
pack_tar() {
  local stage=$OUT/pkg/ondaria
  rm -rf "$OUT/pkg" && mkdir -p "$stage"
  cp "$BIN" "$stage/"
  cp README.md packaging/ondaria.service packaging/ondaria.desktop "$stage/"
  # macOS et Linux ARM ont la même architecture : le système doit être dans le nom
  local sys=linux; is_macos && sys=macos
  tar -C "$OUT/pkg" -czf "$OUT/ondaria-v$VERSION-$sys-$APPARCH.tar.gz" ondaria
  say "✓ ondaria-v$VERSION-$sys-$APPARCH.tar.gz"
}

pack_zip() {
  local stage=$OUT/pkg/ondaria name="ondaria-v$VERSION-windows-$APPARCH.zip"
  rm -rf "$OUT/pkg" && mkdir -p "$stage"
  cp "$BIN" "$stage/"
  cp README.md "$stage/"
  : > "$stage/ondaria.portable.exemple"
  # Chemins relatifs pour Python : sous Windows (Git Bash), il ne comprend pas « /d/a/… »
  (cd "$OUT/pkg" && { have zip && zip -qr "../$name" ondaria || python3 -c "
import shutil; shutil.make_archive('../${name%.zip}', 'zip', '.')"; })
  say "✓ $name"
}

# ── Linux : .deb ─────────────────────────────────────────────────────────────
pack_deb() {
  is_linux || { skip deb "système non Linux"; return; }
  have dpkg-deb || { skip deb "dpkg-deb absent"; return; }
  have cargo-deb || { note "installation de cargo-deb…"; cargo install cargo-deb --locked -q; }
  local args=(deb --no-build -o "$OUT/ondaria_${VERSION}-1_${DEBARCH}.deb")
  [[ -n "$TARGET" ]] && args+=(--target "$TARGET")
  cargo "${args[@]}" >/dev/null
  say "✓ ondaria_${VERSION}-1_${DEBARCH}.deb"
}

# ── Linux : .rpm ─────────────────────────────────────────────────────────────
pack_rpm() {
  is_linux || { skip rpm "système non Linux"; return; }
  if ! have rpmbuild; then
    skip rpm "rpmbuild absent (Debian/Ubuntu : sudo apt install rpm ; Fedora : sudo dnf install rpm-build)"
    return
  fi
  have cargo-generate-rpm || { note "installation de cargo-generate-rpm…"; cargo install cargo-generate-rpm --locked -q; }
  local args=(generate-rpm -o "$OUT/ondaria-$VERSION-1.$RPMARCH.rpm")
  [[ -n "$TARGET" ]] && args+=(--target "$TARGET")
  cargo "${args[@]}" >/dev/null
  say "✓ ondaria-$VERSION-1.$RPMARCH.rpm"
}

# ── Linux : AppImage ─────────────────────────────────────────────────────────
pack_appimage() {
  is_linux || { skip appimage "système non Linux"; return; }

  local appdir=$OUT/Ondaria.AppDir
  rm -rf "$appdir"
  mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications" \
           "$appdir/usr/share/icons/hicolor/256x256/apps"

  cp "$BIN" "$appdir/usr/bin/ondaria"
  cp packaging/ondaria.desktop "$appdir/usr/share/applications/ondaria.desktop"
  cp packaging/ondaria.desktop "$appdir/ondaria.desktop"
  cp packaging/icons/ondaria-256.png "$appdir/ondaria.png"
  cp packaging/icons/ondaria-256.png "$appdir/usr/share/icons/hicolor/256x256/apps/ondaria.png"
  cp packaging/icons/ondaria-512.png "$appdir/usr/share/icons/hicolor/512x512/apps/ondaria.png" 2>/dev/null || {
    mkdir -p "$appdir/usr/share/icons/hicolor/512x512/apps"
    cp packaging/icons/ondaria-512.png "$appdir/usr/share/icons/hicolor/512x512/apps/ondaria.png"; }
  cp ui/public/icon.svg "$appdir/usr/share/icons/hicolor/scalable/apps/ondaria.svg" 2>/dev/null || {
    mkdir -p "$appdir/usr/share/icons/hicolor/scalable/apps"
    cp ui/public/icon.svg "$appdir/usr/share/icons/hicolor/scalable/apps/ondaria.svg"; }

  cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
# Les bibliothèques embarquées passent avant celles du système.
export LD_LIBRARY_PATH="$HERE/usr/lib:$HERE/usr/lib/x86_64-linux-gnu:$LD_LIBRARY_PATH"
# WebKit cherche ses programmes annexes à « ././/lib/…/webkit2gtk-4.1 » (chemin
# corrigé dans la bibliothèque embarquée) : on se place donc dans « usr ».
# Le dossier d'origine reste connu d'Ondaria pour les chemins relatifs (--data).
export ONDARIA_CWD="$PWD"
# GStreamer (le son dans la fenêtre : écoute des voix, aperçus…) : uniquement
# celui de l'AppImage et ses greffons. Mélanger son cœur avec les greffons du
# système, d'une autre version, fait planter WebKit dès qu'un son est lu.
if [ -d "$HERE/usr/lib/gstreamer-1.0" ]; then
  export GST_PLUGIN_SYSTEM_PATH_1_0="$HERE/usr/lib/gstreamer-1.0"
  export GST_PLUGIN_PATH_1_0="$HERE/usr/lib/gstreamer-1.0"
  export GST_PLUGIN_SCANNER_1_0="$HERE/usr/lib/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner"
  export GST_REGISTRY_1_0="${XDG_CACHE_HOME:-$HOME/.cache}/ondaria/gstreamer-1.0-registre.bin"
  mkdir -p "$(dirname "$GST_REGISTRY_1_0")" 2>/dev/null
fi
cd "$HERE/usr" || exit 1
exec "$HERE/usr/bin/ondaria" "$@"
EOF
  chmod +x "$appdir/AppRun"

  # WebKitGTK lance des processus annexes (WebProcess, NetworkProcess…) :
  # ils doivent voyager avec l'application.
  local wkdir
  wkdir=$(dirname "$(ldconfig -p 2>/dev/null | awk '/libwebkit2gtk-4\.1\.so\.0/{print $NF; exit}')")
  if [[ -n "$wkdir" && -d "$wkdir/webkit2gtk-4.1" ]]; then
    mkdir -p "$appdir/usr/lib/$MACHINE-linux-gnu"
    cp -a "$wkdir/webkit2gtk-4.1" "$appdir/usr/lib/$MACHINE-linux-gnu/"
  else
    warn "dossier webkit2gtk-4.1 introuvable : l'AppImage dépendra du WebKit du système"
  fi

  # GStreamer : WebKit embarque son cœur, mais pas ses greffons. Sans eux, il
  # chargerait ceux du système (autre version) et planterait à la lecture d'un
  # son. On embarque ceux qui servent à lire de l'audio ; leurs dépendances
  # sont rassemblées par linuxdeploy avec le reste.
  local gstdir="$wkdir/gstreamer-1.0" gsthelp="$wkdir/gstreamer1.0/gstreamer-1.0"
  if [[ -d "$gstdir" && -x "$gsthelp/gst-plugin-scanner" ]]; then
    mkdir -p "$appdir/usr/lib/gstreamer-1.0" "$appdir/usr/lib/gstreamer1.0/gstreamer-1.0"
    local p n=0
    for p in coreelements typefindfunctions playback app autodetect audioconvert audioresample volume \
             audioparsers id3demux apetag wavparse mpg123 ogg vorbis opus opusparse flac isomp4 \
             pulseaudio alsa gio videoconvertscale videoconvert videoscale; do
      [[ -f "$gstdir/libgst$p.so" ]] && cp "$gstdir/libgst$p.so" "$appdir/usr/lib/gstreamer-1.0/" && n=$((n + 1))
    done
    cp "$gsthelp/gst-plugin-scanner" "$appdir/usr/lib/gstreamer1.0/gstreamer-1.0/"
    note "GStreamer : $n greffon(s) audio embarqué(s)"
    for p in playback typefindfunctions audioconvert autodetect; do
      [[ -f "$appdir/usr/lib/gstreamer-1.0/libgst$p.so" ]] || warn "greffon GStreamer « $p » absent : le son de la fenêtre risque de ne pas marcher"
    done
  else
    warn "greffons GStreamer introuvables ($gstdir) : le son de la fenêtre dépendra du système"
  fi

  local ld=$TOOLS/linuxdeploy
  fetch "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$APPARCH.AppImage" linuxdeploy
  if [[ ! -x "$TOOLS/linuxdeploy-plugin-gtk.sh" ]]; then
    say "▸ Téléchargement du greffon GTK"
    curl -fsSL --retry 3 -o "$TOOLS/linuxdeploy-plugin-gtk.sh" \
      https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/master/linuxdeploy-plugin-gtk.sh
    chmod +x "$TOOLS/linuxdeploy-plugin-gtk.sh"
  fi

  say "▸ Assemblage de l'AppImage (GTK + WebKit)"
  (
    cd "$OUT"
    export PATH="$TOOLS:$PATH"
    export DEPLOY_GTK_VERSION=3
    export APPIMAGE_EXTRACT_AND_RUN=1
    export OUTPUT
    # 1. on rassemble les bibliothèques…
    "$ld" --appdir "$appdir" --plugin gtk >"$OUT/appimage.log" 2>&1 || {
      tail -30 "$OUT/appimage.log"; return 1; }
    # 2. …on corrige le chemin des programmes annexes de WebKit, écrit en dur
    #    (« /usr/lib/…/webkit2gtk-4.1 ») : sinon la bibliothèque embarquée lance
    #    ceux du système, d'une autre version, et la fenêtre reste vide.
    #    Même longueur : « /usr » → « ././ », relatif au dossier « usr » (voir AppRun).
    local lib; lib=$(readlink -f "$appdir/usr/lib/libwebkit2gtk-4.1.so.0")
    [[ -f "$lib" ]] || { warn "libwebkit2gtk-4.1 absente de l'AppImage"; return 1; }
    python3 - "$lib" "$MACHINE" <<'PY'
import sys
p, arch = sys.argv[1], sys.argv[2]
old = f"/usr/lib/{arch}-linux-gnu/webkit2gtk-4.1".encode()
new = f"././/lib/{arch}-linux-gnu/webkit2gtk-4.1".encode()
assert len(old) == len(new)
b = open(p, "rb").read()
n = b.count(old)
if n == 0:
    sys.exit("chemin WebKit introuvable dans " + p)
open(p, "wb").write(b.replace(old, new))
print(f"  WebKit : {n} chemin(s) corrigé(s)")
PY
    # 3. …puis on fabrique l'AppImage, et on vérifie que la correction est restée.
    "$ld" --appdir "$appdir" --output appimage >>"$OUT/appimage.log" 2>&1 || {
      tail -30 "$OUT/appimage.log"; return 1; }
    if grep -qa "/usr/lib/$MACHINE-linux-gnu/webkit2gtk-4.1" "$lib"; then
      warn "la bibliothèque WebKit a été remplacée : AppImage non fiable"; return 1
    fi
  )
  local produced
  produced=$(find "$OUT" -maxdepth 1 -name '*.AppImage' -newer "$appdir/AppRun" | head -1)
  [[ -n "$produced" ]] || { warn "AppImage non produite (voir $OUT/appimage.log)"; return 0; }
  mv -f "$produced" "$OUT/ondaria-v$VERSION-linux-$APPARCH.AppImage"
  say "✓ ondaria-v$VERSION-linux-$APPARCH.AppImage"
}

# ── Linux : Flatpak ──────────────────────────────────────────────────────────
pack_flatpak() {
  is_linux || { skip flatpak "système non Linux"; return; }
  # De préférence le flatpak-builder de Flathub (toujours à jour) : celui des
  # distributions anciennes (Ubuntu 22.04…) appelle encore « appstream-compose »,
  # absent des environnements GNOME récents.
  local builder=()
  if have flatpak && { flatpak info --user org.flatpak.Builder >/dev/null 2>&1 || flatpak info org.flatpak.Builder >/dev/null 2>&1; }; then
    builder=(flatpak run org.flatpak.Builder)
  elif have flatpak-builder; then
    builder=(flatpak-builder)
  elif have flatpak; then
    skip flatpak "flatpak-builder absent (flatpak install --user flathub org.flatpak.Builder)"
    return
  else
    skip flatpak "Flatpak non installé"
    return
  fi
  local repo=$OUT/flatpak-repo build=$OUT/flatpak-build
  local src=$OUT/flatpak-src manifest=$OUT/org.ondaria.Ondaria.yml
  rm -rf "$repo" "$build" "$src"

  # Copie propre : flatpak-builder ne doit pas voir target/, .git ni
  # node_modules (des gigaoctets inutiles qui seraient archivés tels quels).
  mkdir -p "$src"
  cp -a Cargo.toml Cargo.lock README.md src ui packaging "$src/"
  rm -rf "$src/ui/node_modules"

  python3 - "$manifest" "$src" <<'PY'
import sys
manifest, src = sys.argv[1], sys.argv[2]
text = open('packaging/flatpak/org.ondaria.Ondaria.yml', encoding='utf-8').read()
open(manifest, 'w', encoding='utf-8').write(text.replace('__SOURCE_DIR__', src))
PY
  cp packaging/flatpak/cargo-sources.json "$OUT/"

  local extra=()
  if flatpak remotes 2>/dev/null | grep -q '^flathub'; then
    if [[ "${builder[0]}" == flatpak ]]; then
      # Le flatpak-builder de Flathub ne peut pas installer lui-même
      # l'environnement sans session D-Bus (serveur, CI) : on le fait avant.
      local rt sdkext
      rt=$(sed -n "s/^runtime-version: *'\{0,1\}\([0-9.]*\).*/\1/p" packaging/flatpak/org.ondaria.Ondaria.yml)
      sdkext=$(flatpak remote-info --user flathub "org.gnome.Sdk//$rt" 2>/dev/null | sed -n 's/.*Sdk: *org.freedesktop.Sdk\/[^/]*\/\([0-9.]*\).*/\1/p')
      say "▸ Environnement GNOME $rt"
      flatpak install --user -y --noninteractive flathub "org.gnome.Platform//$rt" "org.gnome.Sdk//$rt" \
        "org.freedesktop.Sdk.Extension.rust-stable//${sdkext:-25.08}" >/dev/null
    else
      extra+=(--install-deps-from=flathub)
    fi
  fi

  say "▸ Assemblage du Flatpak (télécharge l'environnement GNOME au premier passage)"
  "${builder[@]}" --user --force-clean --repo="$repo" "${extra[@]}" "$build" "$manifest"
  flatpak build-bundle "$repo" "$OUT/ondaria-v$VERSION-linux-$APPARCH.flatpak" org.ondaria.Ondaria
  say "✓ ondaria-v$VERSION-linux-$APPARCH.flatpak"
}

# ── Windows : .msi ───────────────────────────────────────────────────────────
pack_msi() {
  is_windows || { skip msi "système non Windows"; return; }

  local candle="" light=""
  for d in "/c/Program Files (x86)/WiX Toolset v3.14/bin" "/c/Program Files (x86)/WiX Toolset v3.11/bin"; do
    [[ -x "$d/candle.exe" ]] && { candle=$d/candle.exe; light=$d/light.exe; break; }
  done
  have candle.exe && { candle=candle.exe; light=light.exe; }
  [[ -n "$candle" ]] || { skip msi "WiX Toolset absent (choco install wixtoolset)"; return; }

  ( cd "$ROOT" && "$candle" -nologo -dVersion="$VERSION" -dBinary="$(winpath "$BIN")" \
      -out "$(winpath "$OUT/ondaria.wixobj")" packaging/windows/ondaria.wxs )
  # ICE38, ICE43, ICE57 : fausses alertes connues pour un raccourci dans une
  # installation « pour toute la machine » (ces règles visent les installations par utilisateur)
  ( cd "$ROOT" && "$light" -nologo -sice:ICE38 -sice:ICE43 -sice:ICE57 -b "$(winpath "$ROOT")" \
      -out "$(winpath "$OUT/ondaria-v$VERSION-windows-$APPARCH.msi")" \
      "$(winpath "$OUT/ondaria.wixobj")" )
  rm -f "$OUT/ondaria.wixobj"
  say "✓ ondaria-v$VERSION-windows-$APPARCH.msi"
}

# ── macOS : .dmg ─────────────────────────────────────────────────────────────
pack_dmg() {
  is_macos || { skip dmg "système non macOS"; return; }
  have hdiutil || { skip dmg "hdiutil absent"; return; }

  local app=$OUT/Ondaria.app
  rm -rf "$app" "$OUT/dmg"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$BIN" "$app/Contents/MacOS/ondaria"
  cp ui/public/icon.svg "$app/Contents/Resources/ondaria.svg"
  cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Ondaria</string>
  <key>CFBundleDisplayName</key><string>Ondaria</string>
  <key>CFBundleIdentifier</key><string>org.ondaria.Ondaria</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>ondaria</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
  # Signature ad hoc : sans elle, macOS refuse de lancer l'application.
  codesign --force --deep --sign - "$app" 2>/dev/null || warn "signature ad hoc impossible"
  mkdir -p "$OUT/dmg"
  cp -a "$app" "$OUT/dmg/"
  ln -sfn /Applications "$OUT/dmg/Applications"
  hdiutil create -quiet -volname "Ondaria $VERSION" -srcfolder "$OUT/dmg" \
    -ov -format UDZO "$OUT/ondaria-v$VERSION-macos-$APPARCH.dmg"
  rm -rf "$OUT/dmg" "$app"
  say "✓ ondaria-v$VERSION-macos-$APPARCH.dmg"
}

# ── chef d'orchestre ─────────────────────────────────────────────────────────
wanted=("$@")
if [[ ${#wanted[@]} -eq 0 || "${wanted[0]}" == "all" ]]; then
  if is_windows; then wanted=(zip msi); elif is_macos; then wanted=(tar dmg); else wanted=(deb rpm appimage flatpak tar); fi
fi

say "Ondaria $VERSION — paquets pour $OS $MACHINE"
prepare

for f in "${wanted[@]}"; do
  case "$f" in
    deb) pack_deb ;;
    rpm) pack_rpm ;;
    appimage|app) pack_appimage ;;
    flatpak) pack_flatpak ;;
    tar|tgz) pack_tar ;;
    zip) pack_zip ;;
    msi) pack_msi ;;
    dmg) pack_dmg ;;
    *) echo "Format inconnu : $f (deb rpm appimage flatpak tar zip msi dmg)"; exit 1 ;;
  esac
done

say "Terminé — fichiers dans ${OUT#$ROOT/}"
ls -1sh "$OUT" 2>/dev/null | grep -Ei '\.(deb|rpm|AppImage|flatpak|tar\.gz|zip|msi|dmg)$' || true
