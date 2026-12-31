#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 5 ]]; then
    echo "Usage: apply-revision.sh STARRY CONFIG_REPO REVISION HOST PROJECT" >&2
    exit 2
fi

starry=$(realpath -- "$1")
repository=$(realpath -- "$2")
revision=$(git -C "$repository" rev-parse --verify --end-of-options "$3^{commit}")
host=$4
project=$5
config=$(mktemp -d)
trap 'find "$config" -depth -delete' EXIT

git -C "$repository" archive --format=tar "$revision" | tar -xf - -C "$config"
"$starry" -c "$config" config validate >/dev/null
plan=$("$starry" -c "$config" docker plan "$host" --project "$project")
printf '%s\n' "$plan"
token=$(printf '%s\n' "$plan" | awk '/^plan / { print $2 }')
[[ $token =~ ^[0-9a-f]{64}$ ]] || { echo "Starry did not return a valid plan token" >&2; exit 1; }
"$starry" -c "$config" docker apply "$host" --project "$project" --expect-plan "$token"
printf 'Applied revision %s on %s\n' "$revision" "$host"
