#!/usr/bin/env bash
# Build both release executables and stage the portable ZIP in dist/.
# No credentials are compiled in: each user enters their own Google OAuth client in Settings.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/shell-common.sh"
cd -- "$repository_root"

package_directory="dist/brief-windows-x64"

if [[ -e "$package_directory" ]]; then
    printf 'Package directory already exists. Remove dist/ before packaging.\n' >&2
    exit 1
fi

cargo_command build --locked --release -p brief-ui -p brief-tray

mkdir -p "$package_directory/third-party-licenses"
release_directory="${CARGO_TARGET_DIR:-target}/release"
cp -- "$release_directory/brief-ui.exe" "$release_directory/brief.exe" "$package_directory/"
cp -- installer/windows/Run-Brief.cmd assets/brand/brief.ico LICENSE README.md docs/google.md "$package_directory/"
cp -- assets/fonts/OFL.txt "$package_directory/third-party-licenses/"

rm -f dist/brief-windows-x64.zip
powershell.exe -NoProfile -Command "Compress-Archive -Force -Path '$(cygpath -w "$PWD/$package_directory")\\*' -DestinationPath '$(cygpath -w "$PWD/dist/brief-windows-x64.zip")'"
printf 'Created dist/brief-windows-x64.zip (no local state or credentials included).\n'
