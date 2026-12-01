#!/usr/bin/env bash
# Screenshot UI pages at desktop and phone width and upload them to S3
# (Cloudflare R2), under s3://afisme/s3-manager-screenshots-dev/ui/<date>/<commit>/.
#
#   scripts/ui-screenshots.sh /dashboard /admin/users /admin/roles
#   BASE_URL=http://localhost:3000 scripts/ui-screenshots.sh "/browse?server=<id>"
#
# BASE_URL defaults to the local stack (http://localhost:8080). The pages are
# opened logged in as SCREENSHOT_USER / SCREENSHOT_PASSWORD (default the local
# admin/admin). The R2 keys come from the git-ignored .auth file and are never
# printed. Needs curl, python3, and npx (Playwright runs through npx).
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

BASE_URL="${BASE_URL:-http://localhost:8080}"
BASE_URL="${BASE_URL%/}"
SCREENSHOT_USER="${SCREENSHOT_USER:-admin}"
# The dev compose stack seeds `admin-dev` (the server refuses the default
# `admin` on a non-loopback bind); override for other environments.
SCREENSHOT_PASSWORD="${SCREENSHOT_PASSWORD:-${S3M_BOOTSTRAP__ADMIN_PASSWORD:-admin-dev}}"
PLAYWRIGHT="playwright@1.64.1"
BUCKET="afisme"
PREFIX="s3-manager-screenshots-dev/ui/$(date -u +%F)/$(git rev-parse --short HEAD)"
# A dirty tree shows changes the commit does not have yet.
if [ -n "$(git status --porcelain -- web-ui)" ]; then
  PREFIX="${PREFIX}-dirty"
fi

if [ "$#" -eq 0 ]; then
  echo "usage: scripts/ui-screenshots.sh <route> [<route>...]   e.g. /dashboard" >&2
  exit 2
fi
if [ ! -f .auth ]; then
  echo ".auth is missing: it holds the R2 keys" >&2
  exit 1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# R2 keys and endpoint from .auth, into shell variables only.
eval "$(python3 - <<'PY'
import shlex
keys = {}
for line in open(".auth", encoding="utf-8").read().splitlines():
    text = line.strip()
    for name, var in (("Access Key ID", "R2_KEY"), ("Secret Access Key", "R2_SECRET")):
        if text.startswith(name) and ":" in text:
            keys[var] = text.split(":", 1)[1].strip()
    if text.startswith("https://") and "r2.cloudflarestorage.com" in text:
        keys["R2_ENDPOINT"] = text.rstrip("/")
missing = {"R2_KEY", "R2_SECRET", "R2_ENDPOINT"} - keys.keys()
if missing:
    raise SystemExit(f".auth lacks the R2 entries: {sorted(missing)}")
for var, value in keys.items():
    print(f"{var}={shlex.quote(value)}")
PY
)"

# Log in and hand the token to the browser the way the UI stores it.
token="$(python3 -c 'import json,sys; print(json.dumps({"username": sys.argv[1], "password": sys.argv[2]}))' \
  "$SCREENSHOT_USER" "$SCREENSHOT_PASSWORD" \
  | curl -sf -X POST "$BASE_URL/auth/login" -H 'content-type: application/json' --data-binary @- \
  | python3 -c 'import sys,json; print(json.load(sys.stdin)["token"])')"
python3 - "$BASE_URL" "$token" > "$work/state.json" <<'PY'
import json, sys
base, token = sys.argv[1], sys.argv[2]
print(json.dumps({"cookies": [], "origins": [{"origin": base, "localStorage": [{"name": "s3m.token", "value": token}]}]}))
PY

for route in "$@"; do
  slug="$(printf '%s' "$route" | sed -e 's#^/##' -e 's#[^A-Za-z0-9]\+#-#g')"
  slug="${slug:-dashboard}"
  for view in "desktop 1440,900" "mobile 390,844"; do
    name="${view%% *}"
    size="${view#* }"
    file="$work/${slug}-${name}.png"
    npx -y "$PLAYWRIGHT" screenshot --browser chromium --load-storage "$work/state.json" \
      --viewport-size "$size" --full-page --wait-for-timeout 2500 \
      "$BASE_URL$route" "$file" >/dev/null
    key="$PREFIX/${slug}-${name}.png"
    curl -sf --aws-sigv4 "aws:amz:auto:s3" --user "$R2_KEY:$R2_SECRET" \
      -H 'content-type: image/png' --upload-file "$file" \
      "$R2_ENDPOINT/$BUCKET/$key" >/dev/null
    echo "s3://$BUCKET/$key"
  done
done
