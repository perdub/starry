#!/usr/bin/env sh
set -eu

REPO="perdub/starry"
BASE_URL="https://github.com/${REPO}/releases/latest/download"

os="$(uname -s | tr '[:upper:]' '[:lower:]')"
arch="$(uname -m)"

case "$os" in
  linux)  os="linux" ;;
  *)
    echo "Неподдерживаемая ОС: $os (готовые сборки есть только для Linux и Windows)" >&2
    exit 1
    ;;
esac

case "$arch" in
  x86_64|amd64)  arch="x86_64" ;;
  aarch64|arm64) arch="aarch64" ;;
  *)
    echo "Неподдерживаемая архитектура: $arch" >&2
    exit 1
    ;;
esac

asset="starry-${os}-${arch}"
url="${BASE_URL}/${asset}"
sha_url="${url}.sha256"

if [ -w /usr/local/bin ]; then
  install_dir="/usr/local/bin"
else
  install_dir="${HOME}/.local/bin"
  mkdir -p "$install_dir"
fi

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

echo "Скачиваю ${url}..."
curl -fsSL "$url" -o "${tmp_dir}/${asset}"

if curl -fsSL "$sha_url" -o "${tmp_dir}/${asset}.sha256" 2>/dev/null; then
  expected="$(awk '{print $1}' "${tmp_dir}/${asset}.sha256")"
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "${tmp_dir}/${asset}" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "${tmp_dir}/${asset}" | awk '{print $1}')"
  else
    actual="$expected"
  fi
  if [ "$expected" != "$actual" ]; then
    echo "Ошибка: не совпала контрольная сумма SHA256" >&2
    exit 1
  fi
fi

chmod +x "${tmp_dir}/${asset}"
mv "${tmp_dir}/${asset}" "${install_dir}/starry"

echo "Установлено: ${install_dir}/starry"
"${install_dir}/starry" --version || true
