#!/usr/bin/env bash
# Gera um executável local do OpenCAD para testes manuais, sem empacotá-lo
# como AppImage. O binário roda nesta máquina com as bibliotecas gráficas do
# sistema; não é um artefato de release.
#
# Uso: scripts/build-test-executable.sh [pasta-de-saida]
# Saída padrão: ../dist, ao lado do repositório.
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-"$repo/../dist"}"
features="${OCD_FEATURES:-electrical-project}"

cd "$repo"
cargo build --release --locked --features "$features" --bin OpenCADStudio

mkdir -p "$out"
exe="$out/OpenCAD-teste"
cp -f target/release/OpenCADStudio "$exe.tmp"
mv -f "$exe.tmp" "$exe"
chmod +x "$exe"

rev="$(git rev-parse --short HEAD)"
dirty=""
git diff --quiet HEAD -- 2>/dev/null || dirty=" (com alterações locais)"
{
    "$exe" --version 2>/dev/null | head -n 1 || true
    echo "commit: $rev$dirty"
    echo "features: $features"
    echo "compilado: $(TZ=America/Sao_Paulo date '+%Y-%m-%d %H:%M:%S %Z')"
    (cd "$out" && sha256sum "$(basename "$exe")")
} > "$exe.txt"

cat "$exe.txt"
echo "Executável: $exe"
