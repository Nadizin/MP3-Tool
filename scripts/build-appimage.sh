#!/usr/bin/env bash
set -euo pipefail

APP_NAME="OrganizadorMP3"
BIN_NAME="organizador-de-mp3"
APPDIR="build/${APP_NAME}.AppDir"

echo "1) Compilando binário release para Linux..."
cargo build --release

echo "2) Montando AppDir..."
rm -rf "${APPDIR}"
mkdir -p "${APPDIR}/usr/bin" \
         "${APPDIR}/usr/share/applications" \
         "${APPDIR}/usr/share/icons/hicolor/scalable/apps"

cp "target/release/${BIN_NAME}" "${APPDIR}/usr/bin/${BIN_NAME}"
cp "packaging/${BIN_NAME}.desktop" "${APPDIR}/${BIN_NAME}.desktop"
cp "packaging/${BIN_NAME}.desktop" "${APPDIR}/usr/share/applications/${BIN_NAME}.desktop"
cp "packaging/icon.svg" "${APPDIR}/${BIN_NAME}.svg"
cp "packaging/icon.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/${BIN_NAME}.svg"

cat > "${APPDIR}/AppRun" << 'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "${0}")")"
exec "${HERE}/usr/bin/organizador-de-mp3" "$@"
EOF
chmod +x "${APPDIR}/AppRun"

echo "3) Baixando appimagetool (se necessário) e gerando .AppImage..."
if ! command -v appimagetool >/dev/null 2>&1; then
    mkdir -p build
    if [ ! -f build/appimagetool-x86_64.AppImage ]; then
        curl -fSL -o build/appimagetool-x86_64.AppImage \
            "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
        chmod +x build/appimagetool-x86_64.AppImage
    fi
    APPIMAGETOOL="./build/appimagetool-x86_64.AppImage"
else
    APPIMAGETOOL="appimagetool"
fi

ARCH=x86_64 "${APPIMAGETOOL}" --appimage-extract-and-run "${APPDIR}" "${APP_NAME}-x86_64.AppImage"
echo "Pronto! Gerado: ${APP_NAME}-x86_64.AppImage"
