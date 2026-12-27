#!/bin/bash
# Подписывает собранный .app сертификатом FairSave и упаковывает его: .dmg — людям, .app.tar.gz — обновлению.
# Сертификат тот же, что у `pnpm build:mac`: по нему macOS узнаёт приложение и помнит, к каким папкам его пустили.
#
#   scripts/sign-mac.sh <FairSave.app> <версия> <куда>
#
# MAC_CERTIFICATE — .p12 в base64, MAC_CERTIFICATE_PASSWORD — его пароль.
set -euo pipefail

app=$1 version=$2 out=$3
# SHA-1 сертификата «FairSave Code Signing»: другим не подписать
identity=${MAC_IDENTITY:-17759DDA6D56A97246514D3F676D310877E78653}

work=$(mktemp -d)
keychain=$work/release.keychain-db
trap 'security delete-keychain "$keychain" 2>/dev/null || true; rm -rf "$work"' EXIT

password=$(openssl rand -hex 16)
printf '%s' "$MAC_CERTIFICATE" | base64 -d >"$work/certificate.p12"
security create-keychain -p "$password" "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$work/certificate.p12" -k "$keychain" -f pkcs12 -P "$MAC_CERTIFICATE_PASSWORD" -T /usr/bin/codesign
# Без этого codesign спросил бы пароль связки в окне
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null

codesign --force --options runtime --keychain "$keychain" --sign "$identity" "$app"
codesign --verify --deep --strict --verbose=2 "$app"

name=FairSave_${version}_universal
mkdir -p "$out"
# Обновление снимает с путей первую часть (FairSave.app/), а файлов ._* в приложении быть не должно
COPYFILE_DISABLE=1 tar --no-xattrs -czf "$out/$name.app.tar.gz" -C "$(dirname "$app")" "$(basename "$app")"

"$(dirname "$0")/dmg.py" "$app" "$out/$name.dmg"
