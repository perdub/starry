#!/usr/bin/env bash
set -euo pipefail

token="${GITHUB_TOKEN1:-${GITHUB_TOKEN:-}}"
if [[ -z "$token" ]]; then
  echo "Error: set GITHUB_TOKEN1 or GITHUB_TOKEN" >&2
  exit 1
fi

branch="${1:-$(git rev-parse --abbrev-ref HEAD)}"
remote_url="$(git remote get-url origin)"

# Use the token for this push without saving it in .git/config.
if [[ "$remote_url" == https://* ]]; then
  repo_path="${remote_url#https://}"
  push_url="https://x-access-token:${token}@${repo_path}"
else
  echo "Error: origin must use HTTPS" >&2
  exit 1
fi

git -c credential.helper= -c 'http.https://github.com/.extraheader=' push "$push_url" "$branch"
