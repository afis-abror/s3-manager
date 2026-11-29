#!/usr/bin/env bash
# Delete old image tags from a Docker Hub repository.
#
#   prune-docker-tags.sh <namespace/repository> <tag-regex> <keep>
#
# Tags matching <tag-regex> are ordered newest first by their last push, and
# all but the first <keep> are deleted. Tags that do not match, `latest`
# included, are never touched, so a hand-pushed tag survives.
#
# DOCKER_USERNAME and DOCKER_TOKEN authenticate the deletes; the token needs
# the Delete scope. With DRY_RUN=1 the script only prints what it would delete
# and needs no credentials, since listing a public repository is anonymous.
set -euo pipefail

repo="$1"
pattern="$2"
keep="$3"
api="https://hub.docker.com/v2/namespaces/${repo%%/*}/repositories/${repo#*/}/tags"

tags=()
url="${api}?page_size=100"
while [[ -n "$url" && "$url" != null ]]; do
  page="$(curl -fsS "$url")"
  mapfile -t -O "${#tags[@]}" tags < <(jq -r '.results[] | "\(.last_updated)\t\(.name)"' <<<"$page")
  url="$(jq -r '.next' <<<"$page")"
done

mapfile -t stale < <(
  printf '%s\n' "${tags[@]}" | sort -r | cut -f2 | grep -E -- "$pattern" | tail -n "+$((keep + 1))" || true
)

if [[ ${#stale[@]} -eq 0 ]]; then
  echo "nothing to prune in $repo"
  exit 0
fi

if [[ "${DRY_RUN:-0}" == 1 ]]; then
  for tag in "${stale[@]}"; do
    echo "would delete $repo:$tag"
  done
  exit 0
fi

token="$(
  jq -n --arg u "$DOCKER_USERNAME" --arg p "$DOCKER_TOKEN" '{username: $u, password: $p}' |
    curl -fsS -H 'Content-Type: application/json' -d @- https://hub.docker.com/v2/users/login |
    jq -r '.token'
)"

for tag in "${stale[@]}"; do
  curl -fsS -X DELETE -H "Authorization: Bearer $token" "${api}/${tag}" >/dev/null
  echo "deleted $repo:$tag"
done
