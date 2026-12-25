#!/usr/bin/env bash
set -euo pipefail

token="${GITHUB_TOKEN1:-${GITHUB_TOKEN:-}}"
if [[ -z "$token" ]]; then
  echo "Ошибка: не задана переменная окружения GITHUB_TOKEN1 или GITHUB_TOKEN" >&2
  exit 1
fi

branch="${1:-$(git rev-parse --abbrev-ref HEAD)}"
remote_url="$(git remote get-url origin)"

# Подставляем токен только на время вызова git push, не сохраняя его в .git/config.
if [[ "$remote_url" == https://* ]]; then
  repo_path="${remote_url#https://}"
  push_url="https://x-access-token:${token}@${repo_path}"
else
  echo "Ошибка: ожидается HTTPS origin, получено: $remote_url" >&2
  exit 1
fi

git -c credential.helper= -c 'http.https://github.com/.extraheader=' push "$push_url" "$branch"
